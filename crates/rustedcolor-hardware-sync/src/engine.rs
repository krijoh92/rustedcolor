use anyhow::Result;
use rustedcolor_core::{DeviceFlusher, ResourceManager, RgbColor};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tracing::info;

use crate::color_map::{ColorStop, MeasureColor};
use crate::providers::{HardwareDevice, HardwareMonitor};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SyncZoneTarget {
    pub controller_name: String,
    pub zone_idx: usize,
    pub is_percentage_fill: bool,
    pub brightness: u32,
    pub reverse: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MeasureEntry {
    pub id: u64,
    pub name: String,
    pub hardware_idx: usize,
    pub feature_idx: usize,
    pub refresh_interval_ms: u64,
    pub fps: u32,
    pub brightness: u32,
    pub auto_start: bool,
    pub running: bool,
    pub select_all: bool,
    pub measure_color: MeasureColor,
    pub targets: Vec<SyncZoneTarget>,
    #[serde(skip)]
    pub current_value: f64,
    #[serde(skip)]
    pub smoothed_value: f64,
    #[serde(skip)]
    pub current_color: RgbColor,
    #[serde(skip)]
    last_poll: Option<Instant>,
    #[serde(skip)]
    last_frame: Option<Instant>,
}

/// How long the render loop sleeps: until the next frame is due, so that a frame is not up
/// to a whole fixed tick late, but never spinning, and rarely when nothing is running.
fn pause_until(next_due: Option<Instant>, any_running: bool) -> Duration {
    if !any_running {
        return Duration::from_millis(50);
    }
    let wait = next_due.map_or(Duration::from_millis(10), |due| due.saturating_duration_since(Instant::now()));
    wait.clamp(Duration::from_millis(1), Duration::from_millis(10))
}

/// Longest a controller goes without a device write while something drives it.
const KEEPALIVE: Duration = Duration::from_secs(1);

impl Default for MeasureEntry {
    fn default() -> Self {
        Self {
            id: 0,
            name: "New Measure".into(),
            hardware_idx: 0,
            feature_idx: 0,
            refresh_interval_ms: 500,
            fps: 30,
            brightness: 100,
            auto_start: false,
            running: false,
            select_all: true,
            measure_color: MeasureColor::default(),
            targets: Vec::new(),
            current_value: 0.0,
            smoothed_value: 0.0,
            current_color: RgbColor::BLACK,
            last_poll: None,
            last_frame: None,
        }
    }
}

pub struct HardwareSyncEngine {
    rm: Arc<ResourceManager>,
    monitor: Arc<HardwareMonitor>,
    measures: Arc<Mutex<Vec<MeasureEntry>>>,
    next_id: Mutex<u64>,
    alive: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    settings_path: PathBuf,
}

impl HardwareSyncEngine {
    pub fn new(rm: Arc<ResourceManager>) -> Self {
        let settings_path = rm
            .settings
            .read()
            .plugins_settings_dir()
            .join("MeasureSettings.json");
        let monitor = Arc::new(HardwareMonitor::discover());
        info!(
            "Hardware Sync discovered {} telemetry device(s)",
            monitor.devices().len()
        );

        let engine = Self {
            rm,
            monitor,
            measures: Arc::new(Mutex::new(Vec::new())),
            next_id: Mutex::new(1),
            alive: Arc::new(AtomicBool::new(false)),
            worker: None,
            settings_path,
        };
        let _ = engine.load_settings();
        engine
    }

    pub fn devices(&self) -> &[HardwareDevice] {
        self.monitor.devices()
    }

    pub fn start_worker(&mut self) {
        if self.alive.swap(true, Ordering::SeqCst) {
            return;
        }
        let alive = self.alive.clone();
        let measures = self.measures.clone();
        let monitor = self.monitor.clone();
        let rm = self.rm.clone();

        let handle = thread::Builder::new()
            .name("rustedcolor-hardware-sync".into())
            .spawn(move || {
                info!("Embedded OpenRGB Hardware Sync thread started");
                // Device writes happen on a thread per controller, so a slow device limits
                // its own frame rate and not everyone's.
                let flusher = DeviceFlusher::new("Hardware Sync");
                let mut last_flush: HashMap<usize, Instant> = HashMap::new();
                while alive.load(Ordering::SeqCst) {
                    let now = Instant::now();
                    let controllers = rm.controllers();
                    let mut dirty_controllers: HashSet<usize> = HashSet::new();
                    let mut unchanged_controllers: HashSet<usize> = HashSet::new();

                    let any_running;
                    // When the next frame of any running measure is due.
                    let mut next_due: Option<Instant> = None;
                    {
                        let mut guard = measures.lock();
                        any_running = guard.iter().any(|m| m.running);
                        for m in guard.iter_mut() {
                            if !m.running {
                                continue;
                            }

                            // 1. Poll hardware telemetry on refresh_interval_ms
                            let should_poll = m
                                .last_poll
                                .map(|t| now.saturating_duration_since(t) >= Duration::from_millis(m.refresh_interval_ms.max(50)))
                                .unwrap_or(true);
                            if should_poll {
                                if let Some(v) = monitor.read_value(m.hardware_idx, m.feature_idx) {
                                    if m.last_poll.is_none() {
                                        m.smoothed_value = v;
                                    }
                                    m.current_value = v;
                                }
                                m.last_poll = Some(now);
                            }

                            // 2. Smooth and render at fps
                            let fps = m.fps.clamp(1, 120) as f32;
                            let frame_interval = Duration::from_secs_f32(1.0 / fps);
                            let should_render = m
                                .last_frame
                                .map(|t| now.saturating_duration_since(t) >= frame_interval)
                                .unwrap_or(true);
                            if !should_render {
                                let due = m.last_frame.unwrap_or(now) + frame_interval;
                                next_due = Some(next_due.map_or(due, |d| d.min(due)));
                                continue;
                            }
                            m.last_frame = Some(now);
                            let due = now + frame_interval;
                            next_due = Some(next_due.map_or(due, |d| d.min(due)));

                            let alpha = (4.0 / fps as f64).clamp(0.05, 1.0);
                            m.smoothed_value += (m.current_value - m.smoothed_value) * alpha;
                            m.current_color = m
                                .measure_color
                                .sample(m.smoothed_value)
                                .scale((m.brightness.min(100) as f32) / 100.0);

                            for (c_idx, ctrl_arc) in controllers.iter().enumerate() {
                                // Held by its writer while the device is being updated: this
                                // controller sits the frame out and takes the next one.
                                let Some(mut ctrl) = ctrl_arc.try_lock() else {
                                    continue;
                                };
                                let ctrl_name = ctrl.state().name.clone();
                                let zone_count = ctrl.state().zones.len();
                                for z_idx in 0..zone_count {
                                    let target_cfg = if m.select_all {
                                        Some((false, m.brightness, false))
                                    } else {
                                        m.targets
                                            .iter()
                                            .find(|t| t.controller_name == ctrl_name && t.zone_idx == z_idx)
                                            .map(|t| (t.is_percentage_fill, (t.brightness * m.brightness) / 100, t.reverse))
                                    };
                                    let Some((pct_fill, br, reverse)) = target_cfg else {
                                        continue;
                                    };
                                    let leds_count = ctrl.state().zones[z_idx].leds_count as usize;
                                    if leds_count == 0 {
                                        continue;
                                    }
                                    let rendered = m.measure_color.render_zone(
                                        m.smoothed_value,
                                        leds_count,
                                        pct_fill,
                                        reverse,
                                        br,
                                    );
                                    let changed = ctrl.state().zone_colors(z_idx) != Some(&rendered[..]);
                                    if ctrl.state_mut().set_zone_colors(z_idx, &rendered).is_ok() {
                                        if changed {
                                            dirty_controllers.insert(c_idx);
                                        } else {
                                            unchanged_controllers.insert(c_idx);
                                        }
                                    }
                                }
                            }
                        }
                    }

                    // A frame that changed nothing is not written again, except once a second:
                    // some devices fall back to their own effect when updates stop.
                    for c_idx in unchanged_controllers {
                        let stale = last_flush.get(&c_idx).is_none_or(|t| now.duration_since(*t) >= KEEPALIVE);
                        if stale {
                            dirty_controllers.insert(c_idx);
                        }
                    }
                    for c_idx in dirty_controllers {
                        if let Some(ctrl_arc) = controllers.get(c_idx) {
                            last_flush.insert(c_idx, now);
                            flusher.flush(ctrl_arc);
                        }
                    }

                    thread::sleep(pause_until(next_due, any_running));
                }
                info!("Embedded OpenRGB Hardware Sync thread stopped");
            })
            .ok();

        self.worker = handle;
    }

    pub fn stop_worker(&mut self) {
        self.alive.store(false, Ordering::SeqCst);
        if let Some(h) = self.worker.take() {
            let _ = h.join();
        }
    }

    pub fn add_measure(&self, name: impl Into<String>) -> u64 {
        let mut id_g = self.next_id.lock();
        let id = *id_g;
        *id_g += 1;
        let mut entry = MeasureEntry::default();
        entry.id = id;
        entry.name = name.into();
        self.measures.lock().push(entry);
        id
    }

    pub fn remove_measure(&self, id: u64) {
        self.measures.lock().retain(|m| m.id != id);
    }

    pub fn set_running(&self, id: u64, running: bool) {
        if running {
            for ctrl_arc in self.rm.controllers() {
                let _ = ctrl_arc.lock().set_custom_mode();
            }
        }
        if let Some(m) = self.measures.lock().iter_mut().find(|m| m.id == id) {
            m.running = running;
        }
    }

    pub fn stop_all(&self) {
        for m in self.measures.lock().iter_mut() {
            m.running = false;
        }
    }

    pub fn with_measures<F, R>(&self, f: F) -> R
    where
        F: FnOnce(&mut Vec<MeasureEntry>) -> R,
    {
        let mut guard = self.measures.lock();
        f(&mut guard)
    }

    /// Load existing `MeasureSettings.json` (compatible with C++ `OpenRGBHardwareSyncPlugin`).
    pub fn load_settings(&self) -> Result<()> {
        if !self.settings_path.exists() {
            return Ok(());
        }
        let raw = std::fs::read_to_string(&self.settings_path)?;
        let val: serde_json::Value = serde_json::from_str(&raw)?;
        let Some(arr) = val.as_array() else {
            return Ok(());
        };

        let mut loaded = Vec::new();
        for item in arr {
            let mut id_g = self.next_id.lock();
            let id = *id_g;
            *id_g += 1;
            drop(id_g);

            let name = item
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("Measure")
                .to_string();
            let hw_idx = item
                .get("hardware")
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as usize;
            let feat_idx = item
                .get("hardware_feature")
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as usize;
            let refresh_interval_ms = item
                .get("refresh_interval")
                .and_then(|v| v.as_u64())
                .unwrap_or(500);
            let fps = item.get("fps").and_then(|v| v.as_u64()).unwrap_or(30) as u32;
            let brightness = item
                .get("brightness")
                .and_then(|v| v.as_u64())
                .unwrap_or(100) as u32;
            let auto_start = item
                .get("auto_start")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);

            let mut stops = Vec::new();
            if let Some(stop_arr) = item
                .get("measure_color")
                .and_then(|v| v.get("color_stops"))
                .and_then(|v| v.as_array())
            {
                for pair in stop_arr {
                    if let Some(p) = pair.as_array()
                        && p.len() >= 2
                        && let (Some(val), Some(col_u)) = (p[0].as_f64(), p[1].as_u64())
                    {
                        // Qt QRgb is 0xAARRGGBB
                        let r = ((col_u >> 16) & 0xFF) as u8;
                        let g = ((col_u >> 8) & 0xFF) as u8;
                        let b = (col_u & 0xFF) as u8;
                        stops.push(ColorStop {
                            value: val,
                            color: RgbColor::from_rgb(r, g, b),
                        });
                    }
                }
            }
            let measure_color = if stops.is_empty() {
                MeasureColor::default()
            } else {
                MeasureColor { stops }
            };

            let mut targets = Vec::new();
            if let Some(dev_arr) = item.get("devices").and_then(|v| v.as_array()) {
                for d in dev_arr {
                    if let Some(ctrl_name) = d.get("name").and_then(|v| v.as_str()) {
                        targets.push(SyncZoneTarget {
                            controller_name: ctrl_name.to_string(),
                            zone_idx: d.get("zone_idx").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
                            is_percentage_fill: d
                                .get("is_percentage_fill")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false),
                            brightness: d.get("brightness").and_then(|v| v.as_u64()).unwrap_or(100) as u32,
                            reverse: d.get("reverse").and_then(|v| v.as_bool()).unwrap_or(false),
                        });
                    }
                }
            }

            let clamped_hw = hw_idx.min(self.monitor.devices().len().saturating_sub(1));
            let clamped_feat = self
                .monitor
                .devices()
                .get(clamped_hw)
                .map(|d| feat_idx.min(d.features.len().saturating_sub(1)))
                .unwrap_or(0);

            loaded.push(MeasureEntry {
                id,
                name,
                hardware_idx: clamped_hw,
                feature_idx: clamped_feat,
                refresh_interval_ms,
                fps,
                brightness,
                auto_start,
                running: auto_start,
                select_all: targets.is_empty(),
                measure_color,
                targets,
                current_value: 0.0,
                smoothed_value: 0.0,
                current_color: RgbColor::BLACK,
                last_poll: None,
                last_frame: None,
            });
        }

        if !loaded.is_empty() {
            info!(
                "Loaded {} Hardware Sync measure(s) from {}",
                loaded.len(),
                self.settings_path.display()
            );
            *self.measures.lock() = loaded;
        }
        Ok(())
    }

    pub fn save_settings(&self) -> Result<()> {
        if let Some(parent) = self.settings_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let guard = self.measures.lock();
        let arr: Vec<serde_json::Value> = guard
            .iter()
            .map(|m| {
                let stops: Vec<serde_json::Value> = m
                    .measure_color
                    .stops
                    .iter()
                    .map(|s| {
                        let qrgb: u32 = 0xFF00_0000
                            | ((s.color.r() as u32) << 16)
                            | ((s.color.g() as u32) << 8)
                            | (s.color.b() as u32);
                        serde_json::json!([s.value, qrgb])
                    })
                    .collect();
                let devices: Vec<serde_json::Value> = m
                    .targets
                    .iter()
                    .map(|t| {
                        serde_json::json!({
                            "name": t.controller_name,
                            "zone_idx": t.zone_idx,
                            "is_percentage_fill": t.is_percentage_fill,
                            "brightness": t.brightness,
                            "reverse": t.reverse,
                            "is_segment": false,
                            "segment_idx": 0
                        })
                    })
                    .collect();
                serde_json::json!({
                    "name": m.name,
                    "hardware": m.hardware_idx,
                    "hardware_feature": m.feature_idx,
                    "refresh_interval": m.refresh_interval_ms,
                    "fps": m.fps,
                    "brightness": m.brightness,
                    "auto_start": m.auto_start,
                    "running": m.running,
                    "measure_color": { "color_stops": stops },
                    "devices": devices
                })
            })
            .collect();
        std::fs::write(&self.settings_path, serde_json::to_string_pretty(&arr)?)?;
        Ok(())
    }
}

impl Drop for HardwareSyncEngine {
    fn drop(&mut self) {
        self.stop_worker();
    }
}
