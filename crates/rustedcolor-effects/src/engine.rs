use anyhow::Result;
use rustedcolor_core::{DeviceFlusher, ResourceManager, RgbColor};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tracing::info;

use crate::audio::AudioCapture;
use crate::effect::{EffectParams, RgbEffect, ZoneTarget};
use crate::effects::create_effect;
use crate::legacy_import::parse_legacy_effect_settings;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedEffectEntry {
    pub custom_name: String,
    pub class_name: String,
    pub params: EffectParams,
    pub targets: Vec<ZoneTarget>,
    pub select_all: bool,
}

pub struct EffectInstance {
    pub id: u64,
    pub custom_name: String,
    pub class_name: String,
    pub running: bool,
    pub select_all: bool,
    pub params: EffectParams,
    pub targets: Vec<ZoneTarget>,
    pub preview: Vec<RgbColor>,
    effect: Box<dyn RgbEffect>,
    last_tick: Instant,
}

/// How long the render loop sleeps: until the next frame is due, so that a frame is not up
/// to a whole fixed tick late (an 8 ms tick turned 60 fps into 41), but never spinning, and
/// rarely when nothing is running.
fn pause_until(next_due: Option<Instant>, any_running: bool) -> Duration {
    if !any_running {
        return Duration::from_millis(50);
    }
    let wait = next_due.map_or(Duration::from_millis(8), |due| due.saturating_duration_since(Instant::now()));
    wait.clamp(Duration::from_millis(1), Duration::from_millis(8))
}

/// Longest a controller goes without a device write while something drives it.
const KEEPALIVE: Duration = Duration::from_secs(1);

impl EffectInstance {
    pub fn slider2_label(&self) -> Option<&'static str> {
        self.effect.slider2_label()
    }
}

pub struct EffectsEngine {
    rm: Arc<ResourceManager>,
    instances: Arc<Mutex<Vec<EffectInstance>>>,
    next_id: Mutex<u64>,
    alive: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    settings_path: PathBuf,
}

impl EffectsEngine {
    pub fn new(rm: Arc<ResourceManager>) -> Self {
        let settings_path = rm
            .settings
            .read()
            .plugins_settings_dir()
            .join("RustEffects.json");
        let engine = Self {
            rm,
            instances: Arc::new(Mutex::new(Vec::new())),
            next_id: Mutex::new(1),
            alive: Arc::new(AtomicBool::new(false)),
            worker: None,
            settings_path,
        };
        let _ = engine.load_settings();
        engine
    }

    pub fn start_worker(&mut self) {
        if self.alive.swap(true, Ordering::SeqCst) {
            return;
        }
        let alive = self.alive.clone();
        let instances = self.instances.clone();
        let rm = self.rm.clone();

        let handle = thread::Builder::new()
            .name("rustedcolor-effects-engine".into())
            .spawn(move || {
                info!("Embedded OpenRGB Effects engine thread started");
                let mut audio = AudioCapture::new();
                // Device writes happen on a thread per controller, so a slow device limits
                // its own frame rate and not everyone's.
                let flusher = DeviceFlusher::new("Effects");
                let mut last_flush: HashMap<usize, Instant> = HashMap::new();
                while alive.load(Ordering::SeqCst) {
                    let now = Instant::now();
                    let mut dirty_controllers: HashSet<usize> = HashSet::new();
                    let mut unchanged_controllers: HashSet<usize> = HashSet::new();
                    let controllers = rm.controllers();
                    let mut any_audio_running = false;
                    let any_running;
                    // When the next frame of any running effect is due.
                    let mut next_due: Option<Instant> = None;

                    {
                        let mut guard = instances.lock();
                        any_running = guard.iter().any(|inst| inst.running);
                        for inst in guard.iter_mut() {
                            if !inst.running {
                                inst.last_tick = now;
                                continue;
                            }
                            if inst.effect.uses_audio() {
                                any_audio_running = true;
                                audio.ensure_started();
                            }
                            let fps = inst.params.fps.clamp(1, 120) as f32;
                            let min_interval = Duration::from_secs_f32(1.0 / fps);
                            let elapsed = now.saturating_duration_since(inst.last_tick);
                            if elapsed < min_interval {
                                let due = inst.last_tick + min_interval;
                                next_due = Some(next_due.map_or(due, |d| d.min(due)));
                                continue;
                            }
                            inst.last_tick = now;
                            let due = now + min_interval;
                            next_due = Some(next_due.map_or(due, |d| d.min(due)));
                            let dt = elapsed.as_secs_f32().min(0.25);

                            // Always update 32-LED preview buffer
                            if inst.preview.len() != 32 {
                                inst.preview.resize(32, RgbColor::BLACK);
                            }
                            if inst.effect.uses_audio() {
                                let spec = audio.snapshot();
                                inst.effect.step_with_audio(dt, &inst.params, &spec, &mut inst.preview);
                            } else {
                                inst.effect.step(dt, &inst.params, &mut inst.preview);
                            }
                            for c in &mut inst.preview {
                                *c = inst.params.post_process(*c);
                            }

                            // Push to assigned controller zones (or all if select_all)
                            for (c_idx, ctrl_arc) in controllers.iter().enumerate() {
                                // Held by its writer while the device is being updated: this
                                // controller sits the frame out and takes the next one.
                                let Some(mut ctrl) = ctrl_arc.try_lock() else {
                                    continue;
                                };
                                let ctrl_name = ctrl.state().name.clone();
                                let zone_count = ctrl.state().zones.len();
                                for z_idx in 0..zone_count {
                                    let matched_target = if inst.select_all {
                                        Some(false)
                                    } else {
                                        inst.targets
                                            .iter()
                                            .find(|t| t.controller_name == ctrl_name && t.zone_idx == z_idx)
                                            .map(|t| t.reverse)
                                    };
                                    let Some(reverse) = matched_target else {
                                        continue;
                                    };
                                    let leds_count = ctrl.state().zones[z_idx].leds_count as usize;
                                    if leds_count == 0 {
                                        continue;
                                    }
                                    let mut buf = vec![RgbColor::BLACK; leds_count];
                                    // Sample from preview or step directly for exact LED count
                                    for (i, slot) in buf.iter_mut().enumerate() {
                                        let sample_idx = if leds_count <= 1 {
                                            0
                                        } else {
                                            (i * (inst.preview.len() - 1)) / (leds_count - 1)
                                        };
                                        let idx = if reverse {
                                            inst.preview.len() - 1 - sample_idx
                                        } else {
                                            sample_idx
                                        };
                                        *slot = inst.preview[idx];
                                    }
                                    let changed = ctrl.state().zone_colors(z_idx) != Some(&buf[..]);
                                    if ctrl.state_mut().set_zone_colors(z_idx, &buf).is_ok() {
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

                    if !any_audio_running && audio.is_running() {
                        audio.stop();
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
                info!("Embedded OpenRGB Effects engine thread stopped");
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

    pub fn add_effect(&self, class_name: &str) -> Option<u64> {
        let effect = create_effect(class_name)?;
        let display = effect.display_name().to_string();
        let mut id_guard = self.next_id.lock();
        let id = *id_guard;
        *id_guard += 1;

        self.instances.lock().push(EffectInstance {
            id,
            custom_name: display,
            class_name: class_name.to_string(),
            running: false,
            select_all: true,
            params: EffectParams::default(),
            targets: Vec::new(),
            preview: vec![RgbColor::BLACK; 32],
            effect,
            last_tick: Instant::now(),
        });
        Some(id)
    }

    pub fn remove_effect(&self, id: u64) {
        self.instances.lock().retain(|e| e.id != id);
    }

    pub fn set_running(&self, id: u64, running: bool) {
        if running {
            // Ensure controllers are in Direct mode when starting an effect
            for ctrl_arc in self.rm.controllers() {
                let _ = ctrl_arc.lock().set_custom_mode();
            }
        }
        if let Some(inst) = self.instances.lock().iter_mut().find(|e| e.id == id) {
            inst.running = running;
        }
    }

    pub fn stop_all(&self) {
        for inst in self.instances.lock().iter_mut() {
            inst.running = false;
        }
    }

    pub fn with_instances<F, R>(&self, f: F) -> R
    where
        F: FnOnce(&mut Vec<EffectInstance>) -> R,
    {
        let mut guard = self.instances.lock();
        f(&mut guard)
    }

    pub fn save_settings(&self) -> Result<()> {
        if let Some(parent) = self.settings_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let saved: Vec<SavedEffectEntry> = self
            .instances
            .lock()
            .iter()
            .map(|e| SavedEffectEntry {
                custom_name: e.custom_name.clone(),
                class_name: e.class_name.clone(),
                params: e.params.clone(),
                targets: e.targets.clone(),
                select_all: e.select_all,
            })
            .collect();
        std::fs::write(&self.settings_path, serde_json::to_string_pretty(&saved)?)?;
        Ok(())
    }

    pub fn load_settings(&self) -> Result<()> {
        if self.settings_path.exists() {
            let raw = std::fs::read_to_string(&self.settings_path)?;
            let entries: Vec<SavedEffectEntry> = serde_json::from_str(&raw)?;
            for entry in entries {
                if let Some(id) = self.add_effect(&entry.class_name)
                    && let Some(inst) = self.instances.lock().iter_mut().find(|e| e.id == id)
                {
                    inst.custom_name = entry.custom_name;
                    inst.running = entry.params.auto_start;
                    inst.params = entry.params;
                    inst.targets = entry.targets;
                    inst.select_all = entry.select_all;
                }
            }
            return Ok(());
        }

        if let Some(legacy_path) = self.settings_path.parent().map(|p| p.join("EffectSettings.json"))
            && legacy_path.exists()
        {
            self.import_legacy_effect_settings(&legacy_path)?;
        }
        Ok(())
    }

    pub fn import_legacy_effect_settings(&self, path: &Path) -> Result<usize> {
        let raw = std::fs::read_to_string(path)?;
        let entries = parse_legacy_effect_settings(&raw)?;
        let mut imported = 0usize;
        for entry in entries {
            if let Some(id) = self.add_effect(&entry.class_name)
                && let Some(inst) = self.instances.lock().iter_mut().find(|e| e.id == id)
            {
                inst.custom_name = entry.custom_name;
                inst.running = entry.params.auto_start;
                inst.params = entry.params;
                inst.targets = entry.targets;
                inst.select_all = entry.select_all;
                imported += 1;
            }
        }
        Ok(imported)
    }
}

impl Drop for EffectsEngine {
    fn drop(&mut self) {
        self.stop_worker();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_settings_falls_back_to_legacy_effect_settings_json() {
        let dir = std::env::temp_dir().join(format!(
            "rustedcolor_effects_engine_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let plugins_dir = dir.join("plugins").join("settings");
        std::fs::create_dir_all(&plugins_dir).unwrap();

        let legacy_json = r#"{
            "version": 2,
            "Effects": [
                {
                    "EffectClassName": "Shaders",
                    "CustomName": "Skipped Shader"
                },
                {
                    "EffectClassName": "GIFPlayer",
                    "CustomName": "Imported GIF",
                    "AutoStart": true,
                    "CustomSettings": { "fileName": "/tmp/demo.gif" }
                }
            ]
        }"#;
        let legacy_path = plugins_dir.join("EffectSettings.json");
        std::fs::write(&legacy_path, legacy_json).unwrap();

        let rm = ResourceManager::new(Some(dir.clone()));
        let engine = EffectsEngine::new(rm.clone());

        engine.with_instances(|insts| {
            assert_eq!(insts.len(), 1);
            assert_eq!(insts[0].class_name, "GifPlayer");
            assert_eq!(insts[0].custom_name, "Imported GIF");
            assert!(insts[0].running);
            assert_eq!(
                insts[0].params.gif_path,
                Some(PathBuf::from("/tmp/demo.gif"))
            );
        });

        // Direct import API returns count of imported effects
        let imported = engine
            .import_legacy_effect_settings(&legacy_path)
            .expect("import should succeed");
        assert_eq!(imported, 1);

        // Save RustEffects.json and verify it takes precedence over EffectSettings.json
        engine.save_settings().unwrap();
        let engine2 = EffectsEngine::new(rm);
        engine2.with_instances(|insts| {
            assert_eq!(insts.len(), 2);
        });

        let _ = std::fs::remove_dir_all(&dir);
    }
}
