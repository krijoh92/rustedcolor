//! Writes controllers to their devices off the render thread, each at its own pace.
//!
//! A device update is blocking I/O and its cost varies a lot between devices: a couple of
//! milliseconds for a DRAM stick, 60 ms and more for a hub or header with over a hundred LEDs.
//! Written one after another from the thread that renders the frames, every device ends up
//! at the frame rate of all of them together. Here each controller gets a writer thread of
//! its own, so a slow device only slows itself.
//!
//! The render thread sets colours in the controller's state and calls [`DeviceFlusher::flush`].
//! While a write is in progress the writer holds the controller's lock, so the render thread
//! should take it with `try_lock` and skip that controller for the frame. A flush requested
//! during a write is not lost: the writer goes round again with the newest colours.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::thread;
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex};
use tracing::{debug, warn};

use crate::controller::RgbController;

type SharedController = Arc<Mutex<Box<dyn RgbController>>>;

/// How often an idle writer checks whether its controller or its flusher has gone away.
const IDLE_CHECK: Duration = Duration::from_millis(500);
/// How often a busy writer reports its rate in the debug log.
const STATS_INTERVAL: Duration = Duration::from_secs(5);

struct Slot {
    dirty: Mutex<bool>,
    wake: Condvar,
}

struct Inner {
    label: &'static str,
    alive: AtomicBool,
    slots: Mutex<HashMap<usize, Arc<Slot>>>,
}

pub struct DeviceFlusher {
    inner: Arc<Inner>,
}

impl DeviceFlusher {
    /// `label` names the owner in the warning logged when a device update fails.
    pub fn new(label: &'static str) -> Self {
        Self {
            inner: Arc::new(Inner {
                label,
                alive: AtomicBool::new(true),
                slots: Mutex::new(HashMap::new()),
            }),
        }
    }

    /// Write `ctrl`'s current colours to its device soon, without waiting for it.
    pub fn flush(&self, ctrl: &SharedController) {
        let key = Arc::as_ptr(ctrl) as *const () as usize;
        let slot = self
            .inner
            .slots
            .lock()
            .entry(key)
            .or_insert_with(|| spawn_writer(self.inner.clone(), key, Arc::downgrade(ctrl)))
            .clone();
        *slot.dirty.lock() = true;
        slot.wake.notify_one();
    }
}

impl Drop for DeviceFlusher {
    fn drop(&mut self) {
        self.inner.alive.store(false, Ordering::SeqCst);
        for slot in self.inner.slots.lock().values() {
            slot.wake.notify_one();
        }
    }
}

fn spawn_writer(
    inner: Arc<Inner>,
    key: usize,
    ctrl: Weak<Mutex<Box<dyn RgbController>>>,
) -> Arc<Slot> {
    let slot = Arc::new(Slot {
        dirty: Mutex::new(false),
        wake: Condvar::new(),
    });
    let writer_slot = slot.clone();
    let spawned = thread::Builder::new()
        .name("rustedcolor-device-writer".into())
        .spawn(move || {
            write_loop(&inner, &writer_slot, &ctrl);
            // Only forget this slot: a new controller may have taken the same address since.
            let mut slots = inner.slots.lock();
            if slots
                .get(&key)
                .is_some_and(|s| Arc::ptr_eq(s, &writer_slot))
            {
                slots.remove(&key);
            }
        });
    if let Err(e) = spawned {
        warn!("could not start a device writer thread: {e}");
    }
    slot
}

fn write_loop(inner: &Inner, slot: &Slot, ctrl: &Weak<Mutex<Box<dyn RgbController>>>) {
    // For the debug log: how fast this device is actually being written.
    let mut window_start = Instant::now();
    let (mut writes, mut busy) = (0u32, Duration::ZERO);
    loop {
        {
            let mut dirty = slot.dirty.lock();
            while !*dirty {
                if !inner.alive.load(Ordering::SeqCst) || ctrl.strong_count() == 0 {
                    return;
                }
                slot.wake.wait_for(&mut dirty, IDLE_CHECK);
            }
            *dirty = false;
        }
        let Some(ctrl) = ctrl.upgrade() else {
            return;
        };
        let mut guard = ctrl.lock();
        let started = Instant::now();
        if let Err(e) = guard.device_update_leds() {
            warn!("{} LED update failed: {e}", inner.label);
        }
        busy += started.elapsed();
        writes += 1;
        let window = window_start.elapsed();
        if window >= STATS_INTERVAL {
            debug!(
                "{}: '{}' written {:.1} times/s, {:.1} ms per write",
                inner.label,
                guard.state().name,
                writes as f64 / window.as_secs_f64(),
                busy.as_secs_f64() * 1000.0 / writes as f64,
            );
            (window_start, writes, busy) = (Instant::now(), 0, Duration::ZERO);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::RgbColor;
    use crate::controller::ControllerState;
    use std::sync::atomic::AtomicUsize;

    /// A device whose update takes `cost`, recording how often it was written and with what.
    struct SlowDevice {
        state: ControllerState,
        cost: Duration,
        writes: Arc<AtomicUsize>,
        last_written: Arc<Mutex<RgbColor>>,
    }

    impl RgbController for SlowDevice {
        fn state(&self) -> &ControllerState {
            &self.state
        }
        fn state_mut(&mut self) -> &mut ControllerState {
            &mut self.state
        }
        fn device_update_leds(&mut self) -> anyhow::Result<()> {
            thread::sleep(self.cost);
            *self.last_written.lock() = self.state.colors[0];
            self.writes.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
        fn device_update_mode(&mut self) -> anyhow::Result<()> {
            Ok(())
        }
    }

    type Probe = (SharedController, Arc<AtomicUsize>, Arc<Mutex<RgbColor>>);

    fn device(cost_ms: u64) -> Probe {
        let writes = Arc::new(AtomicUsize::new(0));
        let last_written = Arc::new(Mutex::new(RgbColor::BLACK));
        let ctrl: Box<dyn RgbController> = Box::new(SlowDevice {
            state: ControllerState {
                colors: vec![RgbColor::BLACK],
                ..Default::default()
            },
            cost: Duration::from_millis(cost_ms),
            writes: writes.clone(),
            last_written: last_written.clone(),
        });
        (Arc::new(Mutex::new(ctrl)), writes, last_written)
    }

    /// Render frames for `frames` ticks of 5 ms the way the engines do: skip a controller
    /// that is being written, otherwise set its colour and ask for a flush.
    fn render(flusher: &DeviceFlusher, devices: &[&Probe], frames: u32) -> RgbColor {
        let mut colour = RgbColor::BLACK;
        for frame in 1..=frames {
            colour = RgbColor::from_raw(frame);
            for (ctrl, _, _) in devices {
                let Some(mut guard) = ctrl.try_lock() else {
                    continue;
                };
                guard.state_mut().colors[0] = colour;
                drop(guard);
                flusher.flush(ctrl);
            }
            thread::sleep(Duration::from_millis(5));
        }
        colour
    }

    #[test]
    fn a_slow_device_does_not_hold_a_fast_one_back() {
        let (slow, fast) = (device(60), device(1));
        let flusher = DeviceFlusher::new("test");
        let started = Instant::now();
        render(&flusher, &[&slow, &fast], 80);
        let elapsed = started.elapsed();
        thread::sleep(Duration::from_millis(150));

        let (slow_writes, fast_writes) =
            (slow.1.load(Ordering::SeqCst), fast.1.load(Ordering::SeqCst));
        // Written one after the other, each round costs 61 ms: about 7 writes each in 400 ms.
        assert!(
            elapsed < Duration::from_millis(1500),
            "rendering was held up: {elapsed:?}"
        );
        assert!(
            (3..=12).contains(&slow_writes),
            "slow device written {slow_writes} times"
        );
        assert!(
            fast_writes >= 40,
            "fast device written only {fast_writes} times"
        );
    }

    #[test]
    fn the_last_colours_set_reach_the_device() {
        let dev = device(40);
        let flusher = DeviceFlusher::new("test");
        let last = render(&flusher, &[&dev], 30);
        // The final frames may have been skipped while a write was in progress, as an engine's
        // would be: what must hold is that the device ends on the state's colours.
        let in_state = {
            let mut guard = dev.0.lock();
            guard.state_mut().colors[0] = last;
            last
        };
        flusher.flush(&dev.0);
        thread::sleep(Duration::from_millis(200));
        assert_eq!(*dev.2.lock(), in_state);
    }

    #[test]
    fn writers_stop_when_the_flusher_or_the_controller_goes_away() {
        let dev = device(1);
        let flusher = DeviceFlusher::new("test");
        flusher.flush(&dev.0);
        thread::sleep(Duration::from_millis(50));
        assert_eq!(dev.1.load(Ordering::SeqCst), 1);
        let inner = flusher.inner.clone();
        assert_eq!(inner.slots.lock().len(), 1);

        drop(flusher);
        thread::sleep(Duration::from_millis(100));
        assert!(
            inner.slots.lock().is_empty(),
            "the writer outlived its flusher"
        );

        // A controller that is dropped takes its writer with it at the next idle check.
        let flusher = DeviceFlusher::new("test");
        let gone = device(1);
        flusher.flush(&gone.0);
        thread::sleep(Duration::from_millis(50));
        drop(gone);
        thread::sleep(IDLE_CHECK + Duration::from_millis(200));
        assert!(
            flusher.inner.slots.lock().is_empty(),
            "the writer outlived its controller"
        );
    }
}
