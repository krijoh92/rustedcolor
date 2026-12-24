use anyhow::{Result, bail};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tracing::{info, warn};

use crate::color::RgbColor;
use crate::controller::RgbController;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedProfile {
    pub profile_name: String,
    pub profile_version: u32,
    pub controllers: Vec<SavedController>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedController {
    pub name: String,
    #[serde(default)]
    pub vendor: String,
    #[serde(default)]
    pub location: String,
    #[serde(default)]
    pub serial: String,
    pub active_mode: usize,
    #[serde(default)]
    pub zone_sizes: Vec<u32>,
    pub colors: Vec<RgbColor>,
}

/// What tells one controller from another when a profile is loaded.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct ControllerIdentity {
    name: String,
    location: String,
    serial: String,
}

impl ControllerIdentity {
    fn of(state: &crate::controller::ControllerState) -> Self {
        Self {
            name: state.name.clone(),
            location: state.location.clone(),
            serial: state.serial.clone(),
        }
    }
}

/// Which live controller each saved entry belongs to; no controller is given out twice.
///
/// Identical devices (four DIMMs, two hubs) share a name, so the name alone would give every
/// saved entry to the first of them. Entries whose location or serial still matches a
/// controller are settled first. The rest are handed out in order among what is left of that
/// name, which is right as long as detection order has not changed.
fn assign_saved_controllers(
    saved: &[ControllerIdentity],
    live: &[ControllerIdentity],
) -> Vec<Option<usize>> {
    let same = |a: &str, b: &str| !a.is_empty() && a == b;
    let mut used = vec![false; live.len()];
    let mut assigned = vec![None; saved.len()];
    for exact in [true, false] {
        for (slot, wanted) in assigned.iter_mut().zip(saved) {
            if slot.is_some() {
                continue;
            }
            let hit = (0..live.len()).find(|&i| {
                let candidate = &live[i];
                !used[i]
                    && candidate.name == wanted.name
                    && (!exact
                        || same(&candidate.location, &wanted.location)
                        || same(&candidate.serial, &wanted.serial))
            });
            if let Some(i) = hit {
                used[i] = true;
                *slot = Some(i);
            }
        }
    }
    assigned
}

/// Manages OpenRGB profiles under `<config_dir>/profiles/*.json`.
#[derive(Clone, Debug)]
pub struct ProfileManager {
    profiles_dir: PathBuf,
    active_profile: Option<String>,
}

impl ProfileManager {
    pub fn new(config_dir: &Path) -> Self {
        let profiles_dir = config_dir.join("profiles");
        Self {
            profiles_dir,
            active_profile: None,
        }
    }

    pub fn active_profile(&self) -> Option<&str> {
        self.active_profile.as_deref()
    }

    pub fn list_profiles(&self) -> Vec<String> {
        let mut names = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&self.profiles_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) == Some("json")
                    && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
                {
                    names.push(stem.to_string());
                }
            }
        }
        names.sort();
        names
    }

    pub fn save_profile(
        &mut self,
        name: &str,
        controllers: &[Arc<Mutex<Box<dyn RgbController>>>],
    ) -> Result<PathBuf> {
        std::fs::create_dir_all(&self.profiles_dir)?;
        let saved: Vec<SavedController> = controllers
            .iter()
            .map(|c| {
                let guard = c.lock();
                let st = guard.state();
                SavedController {
                    name: st.name.clone(),
                    vendor: st.vendor.clone(),
                    location: st.location.clone(),
                    serial: st.serial.clone(),
                    active_mode: st.active_mode,
                    zone_sizes: st.zones.iter().map(|z| z.leds_count).collect(),
                    colors: st.colors.clone(),
                }
            })
            .collect();

        let profile = SavedProfile {
            profile_name: name.to_string(),
            profile_version: 6,
            controllers: saved,
        };
        let path = self.profiles_dir.join(format!("{}.json", name));
        let json = serde_json::to_string_pretty(&profile)?;
        std::fs::write(&path, json)?;
        self.active_profile = Some(name.to_string());
        info!("Saved profile '{}' to {}", name, path.display());
        Ok(path)
    }

    pub fn load_profile(
        &mut self,
        name: &str,
        controllers: &[Arc<Mutex<Box<dyn RgbController>>>],
    ) -> Result<()> {
        let path = self.profiles_dir.join(format!("{}.json", name));
        if !path.exists() {
            bail!("profile '{}' not found at {}", name, path.display());
        }
        let raw = std::fs::read_to_string(&path)?;
        let val: serde_json::Value = serde_json::from_str(&raw)?;
        let Some(saved_list) = val.get("controllers").and_then(|v| v.as_array()) else {
            bail!("invalid profile JSON: missing 'controllers'");
        };

        let live: Vec<ControllerIdentity> = controllers
            .iter()
            .map(|c| ControllerIdentity::of(c.lock().state()))
            .collect();
        let wanted: Vec<ControllerIdentity> = saved_list
            .iter()
            .map(|saved| {
                let field = |key: &str| saved.get(key).and_then(|v| v.as_str()).unwrap_or("").to_string();
                ControllerIdentity { name: field("name"), location: field("location"), serial: field("serial") }
            })
            .collect();
        let assigned = assign_saved_controllers(&wanted, &live);

        for ((saved, wanted), assigned) in saved_list.iter().zip(&wanted).zip(assigned) {
            let saved_name = wanted.name.as_str();
            let Some(idx) = assigned else {
                continue;
            };
            let mut ctrl = controllers[idx].lock();
            // Resize zones if specified in our format or C++ OpenRGB format.
            if let Some(sizes) = saved.get("zone_sizes").and_then(|v| v.as_array()) {
                for (z_idx, sz) in sizes.iter().enumerate() {
                    if let Some(n) = sz.as_u64() {
                        let _ = ctrl.resize_zone(z_idx, n as u32);
                    }
                }
            } else if let Some(zones) = saved.get("zones").and_then(|v| v.as_array()) {
                for (z_idx, z) in zones.iter().enumerate() {
                    if let Some(n) = z.get("leds_count").and_then(|v| v.as_u64()) {
                        let _ = ctrl.resize_zone(z_idx, n as u32);
                    }
                }
            }

            if let Some(mode_idx) = saved.get("active_mode").and_then(|v| v.as_u64()) {
                let idx = mode_idx as usize;
                if idx < ctrl.state().modes.len() {
                    ctrl.state_mut().active_mode = idx;
                }
            }

            if let Some(colors_arr) = saved.get("colors").and_then(|v| v.as_array()) {
                let parsed: Vec<RgbColor> = colors_arr
                    .iter()
                    .filter_map(|v| v.as_u64().map(|n| RgbColor::from_raw(n as u32)))
                    .collect();
                let st = ctrl.state_mut();
                let len = parsed.len().min(st.colors.len());
                st.colors[..len].copy_from_slice(&parsed[..len]);
            }

            if let Err(e) = ctrl.device_update_mode() {
                warn!("Failed to update mode for '{}': {e}", saved_name);
            }
            if let Err(e) = ctrl.device_update_leds() {
                warn!("Failed to update LEDs for '{}': {e}", saved_name);
            }
        }

        self.active_profile = Some(name.to_string());
        info!("Loaded profile '{}'", name);
        Ok(())
    }

    pub fn delete_profile(&mut self, name: &str) -> Result<()> {
        let path = self.profiles_dir.join(format!("{}.json", name));
        if path.exists() {
            std::fs::remove_file(&path)?;
        }
        if self.active_profile.as_deref() == Some(name) {
            self.active_profile = None;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(name: &str, location: &str) -> ControllerIdentity {
        ControllerIdentity { name: name.into(), location: location.into(), serial: String::new() }
    }

    fn resolve(saved: &[ControllerIdentity], live: &[ControllerIdentity]) -> Vec<Option<usize>> {
        assign_saved_controllers(saved, live)
    }

    #[test]
    fn identical_devices_each_get_their_own_saved_entry() {
        let live = [id("ENE DRAM", "I2C 0x70"), id("ENE DRAM", "I2C 0x71"), id("Hub", "HID 1"), id("ENE DRAM", "I2C 0x72")];

        // Saved in another order: the location decides.
        let saved = [id("ENE DRAM", "I2C 0x72"), id("ENE DRAM", "I2C 0x70"), id("ENE DRAM", "I2C 0x71")];
        assert_eq!(resolve(&saved, &live), [Some(3), Some(0), Some(1)]);

        // A profile whose locations are missing or written differently (one saved by C++
        // OpenRGB): each entry still gets a controller of its own, in order.
        let saved = [id("ENE DRAM", ""), id("ENE DRAM", "address 0x71"), id("ENE DRAM", "")];
        assert_eq!(resolve(&saved, &live), [Some(0), Some(1), Some(3)]);

        // An entry with a matching location keeps its controller even when a vaguer entry
        // comes first: exact matches are settled before the rest are handed out.
        let saved = [id("ENE DRAM", ""), id("ENE DRAM", "I2C 0x70"), id("ENE DRAM", "")];
        assert_eq!(resolve(&saved, &live), [Some(1), Some(0), Some(3)]);

        // More saved entries than devices, and unknown names, find nothing.
        let saved = [id("Hub", ""), id("Hub", ""), id("Gone", "")];
        assert_eq!(resolve(&saved, &live), [Some(2), None, None]);
    }

    #[test]
    fn a_serial_number_identifies_a_device_that_moved_ports() {
        let with_serial = |name: &str, location: &str, serial: &str| ControllerIdentity {
            name: name.into(),
            location: location.into(),
            serial: serial.into(),
        };
        let live = [with_serial("Hub", "HID: /dev/hidraw3", "AAA"), with_serial("Hub", "HID: /dev/hidraw7", "BBB")];
        let saved = [with_serial("Hub", "HID: /dev/hidraw1", "BBB"), with_serial("Hub", "HID: /dev/hidraw2", "AAA")];
        assert_eq!(resolve(&saved, &live), [Some(1), Some(0)]);
    }
}
