//! Background IPC for the GUI window.
//!
//! Requests that make the daemon write to hardware (painting LEDs, changing a mode, resizing a
//! zone) can take tens of milliseconds each on a large device, and the snapshot poll waits for
//! every controller lock. Doing either on the UI thread stalls the window, so both run here:
//! the UI queues requests and picks up the newest snapshot on its next frame.
//!
//! Requests queued faster than the daemon handles them are merged (see [`coalesce`]), so a
//! drag across a strip or along a slider costs one device write per round, not one per frame.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

use eframe::egui;
use parking_lot::Mutex;

use crate::ipc::{IpcClient, IpcRequest, IpcResponse, UiSnapshot};

/// How often the snapshot is refreshed while nothing is queued.
const POLL_INTERVAL: Duration = Duration::from_millis(80);

struct Queued {
    seq: u64,
    req: IpcRequest,
}

/// A snapshot the worker fetched, and what it reflects.
pub struct Published {
    /// The UI's epoch when the fetch started. The UI bumps its epoch whenever it replaces the
    /// snapshot itself, and ignores anything older.
    pub epoch: u64,
    /// Every queued request up to this sequence number had been handled before the fetch.
    pub done_seq: u64,
    /// `None` when nothing has changed since the snapshot published before.
    pub snapshot: Option<UiSnapshot>,
}

#[derive(Default)]
struct Shared {
    published: Option<Published>,
    status: Option<String>,
}

pub struct GuiWorker {
    tx: Sender<Queued>,
    shared: Arc<Mutex<Shared>>,
    epoch: Arc<AtomicU64>,
}

impl GuiWorker {
    pub fn spawn(client: IpcClient, ctx: egui::Context) -> Self {
        let (tx, rx) = mpsc::channel();
        let shared = Arc::new(Mutex::new(Shared::default()));
        let epoch = Arc::new(AtomicU64::new(0));
        let (worker_shared, worker_epoch) = (shared.clone(), epoch.clone());
        let _ = thread::Builder::new()
            .name("rustedcolor-gui-ipc".into())
            .spawn(move || run(client, ctx, rx, worker_shared, worker_epoch));
        Self { tx, shared, epoch }
    }

    /// Queue a request; `seq` must grow with every call.
    pub fn submit(&self, seq: u64, req: IpcRequest) {
        let _ = self.tx.send(Queued { seq, req });
    }

    /// Snapshots whose fetch started before this call are ignored from now on.
    pub fn bump_epoch(&self) -> u64 {
        self.epoch.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub fn current_epoch(&self) -> u64 {
        self.epoch.load(Ordering::SeqCst)
    }

    /// The newest snapshot and status line since the last call, if any.
    pub fn take(&self) -> (Option<Published>, Option<String>) {
        let mut shared = self.shared.lock();
        (shared.published.take(), shared.status.take())
    }
}

fn run(
    client: IpcClient,
    ctx: egui::Context,
    rx: Receiver<Queued>,
    shared: Arc<Mutex<Shared>>,
    epoch: Arc<AtomicU64>,
) {
    let mut done_seq = 0u64;
    let mut last_raw = String::new();
    // The newest request a published snapshot has accounted for.
    let mut published_seq = 0u64;
    loop {
        let first = match rx.recv_timeout(POLL_INTERVAL) {
            Ok(msg) => Some(msg),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        let mut queued = Vec::new();
        let mut newest_seq = done_seq;
        for Queued { seq, req } in first.into_iter().chain(rx.try_iter()) {
            newest_seq = newest_seq.max(seq);
            queued.push(req);
        }

        let mut status = None;
        for req in coalesce(queued) {
            status = Some(match client.call(&req) {
                Ok(IpcResponse::Ok { message }) => message,
                Ok(IpcResponse::Err(err)) => err,
                Ok(_) => continue,
                Err(e) => format!("Daemon IPC error: {e}"),
            });
        }
        done_seq = newest_seq;

        let fetch_epoch = epoch.load(Ordering::SeqCst);
        // An idle daemon returns the same snapshot every time. Parsing it, publishing it and
        // repainting the window for it 12 times a second kept an idle window busy, so an
        // unchanged reply is dropped here. After requests have run a snapshot is always
        // published: the UI has shown their effect in advance and needs the daemon's word.
        let owes_snapshot = done_seq > published_seq;
        let fetched = match client.call_raw(&IpcRequest::GetSnapshot) {
            Ok(raw) if !owes_snapshot && raw == last_raw => None,
            Ok(raw) => match serde_json::from_str(raw.trim()) {
                Ok(IpcResponse::Snapshot(s)) => {
                    last_raw = raw;
                    Some(*s)
                }
                _ => None,
            },
            Err(_) => None,
        };

        if fetched.is_none() && status.is_none() {
            continue;
        }
        let mut guard = shared.lock();
        if let Some(snapshot) = fetched {
            published_seq = done_seq;
            guard.published = Some(Published {
                epoch: fetch_epoch,
                done_seq,
                snapshot: Some(snapshot),
            });
        }
        if status.is_some() {
            guard.status = status;
        }
        drop(guard);
        ctx.request_repaint();
    }
}

/// Merge queued requests that would only repeat or overwrite each other.
///
/// Only neighbours are merged, so the order of everything else is kept.
pub fn coalesce(queued: Vec<IpcRequest>) -> Vec<IpcRequest> {
    let mut out: Vec<IpcRequest> = Vec::with_capacity(queued.len());
    for req in queued {
        let req = match req {
            IpcRequest::SetSingleLed { device, led, color } => IpcRequest::SetLeds {
                device,
                leds: vec![led],
                color,
            },
            other => other,
        };
        match (out.last_mut(), &req) {
            (
                Some(IpcRequest::SetLeds {
                    device: d0,
                    leds: l0,
                    color: c0,
                }),
                IpcRequest::SetLeds {
                    device,
                    leds,
                    color,
                },
            ) if d0 == device && c0 == color => {
                for led in leds {
                    if !l0.contains(led) {
                        l0.push(*led);
                    }
                }
            }
            (
                Some(IpcRequest::SetMode {
                    device: d0,
                    mode_idx: m0,
                    brightness: b0,
                    speed: s0,
                }),
                IpcRequest::SetMode {
                    device,
                    mode_idx,
                    brightness,
                    speed,
                },
            ) if d0 == device && m0 == mode_idx => {
                *b0 = (*brightness).or(*b0);
                *s0 = (*speed).or(*s0);
            }
            (
                Some(IpcRequest::ResizeZone {
                    device: d0,
                    zone: z0,
                    size: s0,
                }),
                IpcRequest::ResizeZone { device, zone, size },
            ) if d0 == device && z0 == zone => *s0 = *size,
            (
                Some(IpcRequest::SetAllLeds {
                    device: d0,
                    color: c0,
                }),
                IpcRequest::SetAllLeds { device, color },
            ) if d0 == device => *c0 = *color,
            (
                Some(IpcRequest::SetZoneLeds {
                    device: d0,
                    zone: z0,
                    color: c0,
                }),
                IpcRequest::SetZoneLeds {
                    device,
                    zone,
                    color,
                },
            ) if d0 == device && z0 == zone => *c0 = *color,
            _ => out.push(req),
        }
    }
    out
}

/// Whether the daemon writes to hardware (or rescans it) to handle `req`.
pub fn touches_hardware(req: &IpcRequest) -> bool {
    matches!(
        req,
        IpcRequest::RescanDevices
            | IpcRequest::SetAllLeds { .. }
            | IpcRequest::SetZoneLeds { .. }
            | IpcRequest::SetSingleLed { .. }
            | IpcRequest::SetLeds { .. }
            | IpcRequest::SetMode { .. }
            | IpcRequest::SetCustomMode { .. }
            | IpcRequest::SaveMode { .. }
            | IpcRequest::ResizeZone { .. }
            | IpcRequest::AllOff
            | IpcRequest::LoadProfile { .. }
    )
}

/// Show in `snap` what `req` will do, so the window doesn't wait for the device to confirm it.
pub fn apply_optimistic(snap: &mut UiSnapshot, req: &IpcRequest) {
    match req {
        IpcRequest::SetSingleLed { device, led, color } => {
            if let Some(slot) = snap
                .controllers
                .get_mut(*device)
                .and_then(|c| c.colors.get_mut(*led))
            {
                *slot = *color;
            }
        }
        IpcRequest::SetLeds {
            device,
            leds,
            color,
        } => {
            if let Some(ctrl) = snap.controllers.get_mut(*device) {
                for led in leds {
                    if let Some(slot) = ctrl.colors.get_mut(*led) {
                        *slot = *color;
                    }
                }
            }
        }
        IpcRequest::SetAllLeds { device, color } => {
            if let Some(ctrl) = snap.controllers.get_mut(*device) {
                ctrl.colors.fill(*color);
            }
        }
        IpcRequest::SetZoneLeds {
            device,
            zone,
            color,
        } => {
            if let Some(ctrl) = snap.controllers.get_mut(*device) {
                let _ = ctrl.set_zone_leds(*zone, *color);
            }
        }
        IpcRequest::AllOff => {
            for ctrl in &mut snap.controllers {
                ctrl.colors.fill(rustedcolor_core::RgbColor::BLACK);
            }
        }
        IpcRequest::SetMode {
            device,
            mode_idx,
            brightness,
            speed,
        } => {
            if let Some(ctrl) = snap.controllers.get_mut(*device)
                && *mode_idx < ctrl.modes.len()
            {
                ctrl.active_mode = *mode_idx;
                if let Some(b) = brightness {
                    ctrl.modes[*mode_idx].brightness = *b;
                }
                if let Some(s) = speed {
                    ctrl.modes[*mode_idx].speed = *s;
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustedcolor_core::{ControllerState, Mode, RgbColor, Zone};

    const RED: RgbColor = RgbColor::RED;
    const BLUE: RgbColor = RgbColor::BLUE;

    #[test]
    fn a_drag_becomes_one_write_per_device_and_colour() {
        let merged = coalesce(vec![
            IpcRequest::SetSingleLed {
                device: 0,
                led: 3,
                color: RED,
            },
            IpcRequest::SetLeds {
                device: 0,
                leds: vec![3, 4, 5],
                color: RED,
            },
            IpcRequest::SetSingleLed {
                device: 0,
                led: 6,
                color: RED,
            },
            IpcRequest::SetSingleLed {
                device: 0,
                led: 7,
                color: BLUE,
            },
            IpcRequest::SetSingleLed {
                device: 1,
                led: 7,
                color: BLUE,
            },
        ]);
        assert_eq!(merged.len(), 3);
        assert!(matches!(
            &merged[0],
            IpcRequest::SetLeds { device: 0, leds, color } if leds == &[3, 4, 5, 6] && *color == RED
        ));
        assert!(matches!(&merged[1], IpcRequest::SetLeds { device: 0, leds, .. } if leds == &[7]));
        assert!(matches!(&merged[2], IpcRequest::SetLeds { device: 1, .. }));
    }

    #[test]
    fn slider_updates_keep_only_the_latest_value_and_the_order_of_the_rest() {
        let merged = coalesce(vec![
            IpcRequest::SetMode {
                device: 0,
                mode_idx: 2,
                brightness: Some(10),
                speed: None,
            },
            IpcRequest::SetMode {
                device: 0,
                mode_idx: 2,
                brightness: None,
                speed: Some(7),
            },
            IpcRequest::SetMode {
                device: 0,
                mode_idx: 2,
                brightness: Some(40),
                speed: None,
            },
            IpcRequest::SaveMode { device: 0 },
            IpcRequest::ResizeZone {
                device: 0,
                zone: 1,
                size: 20,
            },
            IpcRequest::ResizeZone {
                device: 0,
                zone: 1,
                size: 31,
            },
            IpcRequest::SetMode {
                device: 0,
                mode_idx: 3,
                brightness: None,
                speed: None,
            },
        ]);
        assert_eq!(merged.len(), 4);
        assert!(matches!(
            merged[0],
            IpcRequest::SetMode {
                mode_idx: 2,
                brightness: Some(40),
                speed: Some(7),
                ..
            }
        ));
        assert!(matches!(merged[1], IpcRequest::SaveMode { .. }));
        assert!(matches!(merged[2], IpcRequest::ResizeZone { size: 31, .. }));
        assert!(matches!(merged[3], IpcRequest::SetMode { mode_idx: 3, .. }));
    }

    #[test]
    fn optimistic_updates_match_what_the_daemon_will_do() {
        let mut state = ControllerState {
            zones: vec![
                Zone {
                    name: "A".into(),
                    leds_count: 2,
                    ..Default::default()
                },
                Zone {
                    name: "B".into(),
                    leds_count: 3,
                    ..Default::default()
                },
            ],
            modes: vec![Mode::default(), Mode::default()],
            ..Default::default()
        };
        state.setup_colors();
        let mut snap = UiSnapshot {
            controllers: vec![state],
            ..Default::default()
        };

        apply_optimistic(
            &mut snap,
            &IpcRequest::SetLeds {
                device: 0,
                leds: vec![0, 4, 99],
                color: RED,
            },
        );
        assert_eq!(
            snap.controllers[0].colors,
            [RED, RgbColor::BLACK, RgbColor::BLACK, RgbColor::BLACK, RED]
        );

        apply_optimistic(
            &mut snap,
            &IpcRequest::SetZoneLeds {
                device: 0,
                zone: 1,
                color: BLUE,
            },
        );
        assert_eq!(
            snap.controllers[0].colors,
            [RED, RgbColor::BLACK, BLUE, BLUE, BLUE]
        );

        let set_mode = IpcRequest::SetMode {
            device: 0,
            mode_idx: 1,
            brightness: Some(55),
            speed: None,
        };
        apply_optimistic(&mut snap, &set_mode);
        assert_eq!(snap.controllers[0].active_mode, 1);
        assert_eq!(snap.controllers[0].modes[1].brightness, 55);

        // Out-of-range targets are ignored rather than panicking.
        apply_optimistic(
            &mut snap,
            &IpcRequest::SetAllLeds {
                device: 9,
                color: RED,
            },
        );
        let bad_mode = IpcRequest::SetMode {
            device: 0,
            mode_idx: 9,
            brightness: None,
            speed: None,
        };
        apply_optimistic(&mut snap, &bad_mode);
        assert_eq!(snap.controllers[0].active_mode, 1);
    }

    #[test]
    fn only_hardware_requests_go_to_the_background() {
        assert!(touches_hardware(&IpcRequest::SetLeds {
            device: 0,
            leds: vec![1],
            color: RED
        }));
        assert!(touches_hardware(&IpcRequest::RescanDevices));
        assert!(!touches_hardware(&IpcRequest::AddEffect {
            class_name: "RainbowWave".into()
        }));
        assert!(!touches_hardware(&IpcRequest::GetSnapshot));
    }
}
