use anyhow::Result;
use parking_lot::Mutex;
use rustedcolor_controllers::VirtualController;
use rustedcolor_core::{ControllerState, ResourceManager, RgbColor};
use rustedcolor_effects::{EffectParams, EffectsEngine, ZoneTarget};
use rustedcolor_hardware_sync::{HardwareSyncEngine, MeasureColor, SyncZoneTarget};
use rustedcolor_sdk::SdkServer;
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::Sender;
use tracing::{info, warn};

use crate::tray::TrayCommand;

pub fn ipc_socket_path() -> PathBuf {
    if let Ok(dir) = std::env::var("XDG_RUNTIME_DIR")
        && !dir.is_empty()
    {
        return PathBuf::from(dir).join("rustedcolor.sock");
    }
    std::env::temp_dir().join("rustedcolor.sock")
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EffectView {
    pub id: u64,
    pub custom_name: String,
    pub class_name: String,
    pub running: bool,
    pub select_all: bool,
    pub params: EffectParams,
    pub targets: Vec<ZoneTarget>,
    pub preview: Vec<RgbColor>,
    pub slider2_label: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HwFeatureView {
    pub name: String,
    pub unit: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HwDeviceView {
    pub name: String,
    pub features: Vec<HwFeatureView>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MeasureView {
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
    pub current_value: f64,
    pub smoothed_value: f64,
    pub current_color: RgbColor,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SdkClientView {
    pub addr: String,
    pub name: String,
    pub protocol_version: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct UiSnapshot {
    pub controllers: Vec<ControllerState>,
    pub effects: Vec<EffectView>,
    pub measures: Vec<MeasureView>,
    pub hw_devices: Vec<HwDeviceView>,
    pub profiles: Vec<String>,
    pub startup_profile: Option<String>,
    pub sdk_running: bool,
    pub sdk_host: String,
    pub sdk_port: u16,
    pub sdk_clients: Vec<SdkClientView>,
    pub config_dir: String,
    pub theme: String,
    pub minimize_to_tray: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum IpcRequest {
    Ping,
    ShowWindow,
    ToggleWindow,
    QuitDaemon,
    GetSnapshot,
    RescanDevices,
    AddVirtualStrip,
    SetAllLeds { device: usize, color: RgbColor },
    SetZoneLeds { device: usize, zone: usize, color: RgbColor },
    SetSingleLed { device: usize, led: usize, color: RgbColor },
    SetMode { device: usize, mode_idx: usize, brightness: Option<u32>, speed: Option<u32> },
    SetCustomMode { device: usize },
    SaveMode { device: usize },
    ResizeZone { device: usize, zone: usize, size: u32 },
    AllOff,
    AddEffect { class_name: String },
    RemoveEffect { id: u64 },
    SetEffectRunning { id: u64, running: bool },
    UpdateEffect {
        id: u64,
        custom_name: String,
        select_all: bool,
        params: EffectParams,
        targets: Vec<ZoneTarget>,
    },
    StopAllEffects,
    SaveEffects,
    AddMeasure { name: String },
    RemoveMeasure { id: u64 },
    SetMeasureRunning { id: u64, running: bool },
    UpdateMeasure {
        id: u64,
        name: String,
        hardware_idx: usize,
        feature_idx: usize,
        refresh_interval_ms: u64,
        fps: u32,
        brightness: u32,
        auto_start: bool,
        select_all: bool,
        measure_color: MeasureColor,
        targets: Vec<SyncZoneTarget>,
    },
    StopAllMeasures,
    SaveMeasures,
    LoadProfile { name: String },
    SaveProfile { name: String },
    DeleteProfile { name: String },
    SetStartupProfile { name: Option<String> },
    StartSdk,
    StopSdk,
    SetTheme { theme: String },
    SetMinimizeToTray { enabled: bool },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum IpcResponse {
    Ok { message: String },
    Id { id: u64 },
    Snapshot(Box<UiSnapshot>),
    Err(String),
}

pub struct DaemonContext {
    pub rm: Arc<ResourceManager>,
    pub effects: Mutex<EffectsEngine>,
    pub hw_sync: Mutex<HardwareSyncEngine>,
    pub sdk: Mutex<SdkServer>,
    pub tray_tx: Sender<TrayCommand>,
}

impl DaemonContext {
    pub fn snapshot(&self) -> UiSnapshot {
        let controllers = self
            .rm
            .controllers()
            .into_iter()
            .map(|c| c.lock().state().clone())
            .collect();

        let effects = self.effects.lock().with_instances(|list| {
            list.iter()
                .map(|e| EffectView {
                    id: e.id,
                    custom_name: e.custom_name.clone(),
                    class_name: e.class_name.clone(),
                    running: e.running,
                    select_all: e.select_all,
                    params: e.params.clone(),
                    targets: e.targets.clone(),
                    preview: e.preview.clone(),
                    slider2_label: e.slider2_label().map(|s| s.to_string()),
                })
                .collect()
        });

        let (measures, hw_devices) = {
            let hw = self.hw_sync.lock();
            let ms = hw.with_measures(|list| {
                list.iter()
                    .map(|m| MeasureView {
                        id: m.id,
                        name: m.name.clone(),
                        hardware_idx: m.hardware_idx,
                        feature_idx: m.feature_idx,
                        refresh_interval_ms: m.refresh_interval_ms,
                        fps: m.fps,
                        brightness: m.brightness,
                        auto_start: m.auto_start,
                        running: m.running,
                        select_all: m.select_all,
                        measure_color: m.measure_color.clone(),
                        targets: m.targets.clone(),
                        current_value: m.current_value,
                        smoothed_value: m.smoothed_value,
                        current_color: m.current_color,
                    })
                    .collect()
            });
            let devs = hw
                .devices()
                .iter()
                .map(|d| HwDeviceView {
                    name: d.name.clone(),
                    features: d
                        .features
                        .iter()
                        .map(|f| HwFeatureView {
                            name: f.name.clone(),
                            unit: f.unit.clone(),
                        })
                        .collect(),
                })
                .collect();
            (ms, devs)
        };

        let profiles = self.rm.profiles.read().list_profiles();
        let (startup_profile, config_dir, theme, minimize_to_tray) = {
            let s = self.rm.settings.read();
            let sp = s
                .get_section("ProfileManager")
                .and_then(|pm| pm.get("open_profile"))
                .and_then(|v| v.as_str())
                .filter(|p| !p.trim().is_empty())
                .map(|v| v.to_string());
            let dir = s.config_dir().display().to_string();
            let th = s
                .get_section("RustedColorTheme")
                .and_then(|v| v.as_str())
                .unwrap_or("dark")
                .to_string();
            let mtt = s
                .get_section("MinimizeToTray")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            (sp, dir, th, mtt)
        };

        let (sdk_running, sdk_host, sdk_port, sdk_clients) = {
            let sdk = self.sdk.lock();
            let clients = sdk
                .clients()
                .into_iter()
                .map(|c| SdkClientView {
                    addr: c.addr.to_string(),
                    name: c.name,
                    protocol_version: c.protocol_version,
                })
                .collect();
            (sdk.is_running(), sdk.host().to_string(), sdk.port(), clients)
        };

        UiSnapshot {
            controllers,
            effects,
            measures,
            hw_devices,
            profiles,
            startup_profile,
            sdk_running,
            sdk_host,
            sdk_port,
            sdk_clients,
            config_dir,
            theme,
            minimize_to_tray,
        }
    }

    pub fn handle(&self, req: IpcRequest) -> IpcResponse {
        match req {
            IpcRequest::Ping => IpcResponse::Ok { message: "pong".into() },
            IpcRequest::ShowWindow => {
                let _ = self.tray_tx.send(TrayCommand::ShowWindow);
                IpcResponse::Ok { message: "showing window".into() }
            }
            IpcRequest::ToggleWindow => {
                let _ = self.tray_tx.send(TrayCommand::ToggleWindow);
                IpcResponse::Ok { message: "toggled window".into() }
            }
            IpcRequest::QuitDaemon => {
                let _ = self.tray_tx.send(TrayCommand::Quit);
                IpcResponse::Ok { message: "quitting daemon".into() }
            }
            IpcRequest::GetSnapshot => IpcResponse::Snapshot(Box::new(self.snapshot())),
            IpcRequest::RescanDevices => match self.rm.detect_devices() {
                Ok(n) => IpcResponse::Ok { message: format!("Detected {} device(s)", n) },
                Err(e) => IpcResponse::Err(format!("Detection error: {e}")),
            },
            IpcRequest::AddVirtualStrip => {
                self.rm
                    .add_controller(Box::new(VirtualController::new("Virtual Strip", 20)));
                IpcResponse::Ok { message: "Added Virtual 20-LED Strip".into() }
            }
            IpcRequest::SetAllLeds { device, color } => {
                self.effects.lock().stop_all();
                self.hw_sync.lock().stop_all();
                if let Some(ctrl_arc) = self.rm.get_controller(device) {
                    let mut ctrl = ctrl_arc.lock();
                    ctrl.state_mut().set_all_leds(color);
                    match ctrl.device_update_leds() {
                        Ok(()) => IpcResponse::Ok { message: format!("Applied {}", color.to_hex()) },
                        Err(e) => IpcResponse::Err(format!("Update failed: {e}")),
                    }
                } else {
                    IpcResponse::Err("Device index out of range".into())
                }
            }
            IpcRequest::SetZoneLeds { device, zone, color } => {
                self.effects.lock().stop_all();
                self.hw_sync.lock().stop_all();
                if let Some(ctrl_arc) = self.rm.get_controller(device) {
                    let mut ctrl = ctrl_arc.lock();
                    if ctrl.state_mut().set_zone_leds(zone, color).is_ok() {
                        match ctrl.device_update_zone_leds(zone) {
                            Ok(()) => IpcResponse::Ok { message: format!("Applied {} to zone {}", color.to_hex(), zone) },
                            Err(e) => IpcResponse::Err(format!("Zone update failed: {e}")),
                        }
                    } else {
                        IpcResponse::Err("Zone index out of range".into())
                    }
                } else {
                    IpcResponse::Err("Device index out of range".into())
                }
            }
            IpcRequest::SetSingleLed { device, led, color } => {
                self.effects.lock().stop_all();
                self.hw_sync.lock().stop_all();
                if let Some(ctrl_arc) = self.rm.get_controller(device) {
                    let mut ctrl = ctrl_arc.lock();
                    if ctrl.state_mut().set_led(led, color).is_ok() {
                        match ctrl.device_update_single_led(led) {
                            Ok(()) => IpcResponse::Ok { message: format!("Painted LED {} -> {}", led + 1, color.to_hex()) },
                            Err(e) => IpcResponse::Err(format!("LED update failed: {e}")),
                        }
                    } else {
                        IpcResponse::Err("LED index out of range".into())
                    }
                } else {
                    IpcResponse::Err("Device index out of range".into())
                }
            }
            IpcRequest::SetMode { device, mode_idx, brightness, speed } => {
                if let Some(ctrl_arc) = self.rm.get_controller(device) {
                    let mut ctrl = ctrl_arc.lock();
                    if mode_idx < ctrl.state().modes.len() {
                        ctrl.state_mut().active_mode = mode_idx;
                        if let Some(b) = brightness {
                            ctrl.state_mut().modes[mode_idx].brightness = b;
                        }
                        if let Some(s) = speed {
                            ctrl.state_mut().modes[mode_idx].speed = s;
                        }
                        let _ = ctrl.device_update_mode();
                        IpcResponse::Ok { message: "Updated mode".into() }
                    } else {
                        IpcResponse::Err("Mode index out of range".into())
                    }
                } else {
                    IpcResponse::Err("Device index out of range".into())
                }
            }
            IpcRequest::SetCustomMode { device } => {
                if let Some(ctrl_arc) = self.rm.get_controller(device) {
                    let _ = ctrl_arc.lock().set_custom_mode();
                    IpcResponse::Ok { message: "Switched to Direct mode".into() }
                } else {
                    IpcResponse::Err("Device index out of range".into())
                }
            }
            IpcRequest::SaveMode { device } => {
                if let Some(ctrl_arc) = self.rm.get_controller(device) {
                    match ctrl_arc.lock().device_save_mode() {
                        Ok(()) => IpcResponse::Ok { message: "Saved mode to device flash".into() },
                        Err(e) => IpcResponse::Err(format!("Save failed: {e}")),
                    }
                } else {
                    IpcResponse::Err("Device index out of range".into())
                }
            }
            IpcRequest::ResizeZone { device, zone, size } => {
                if let Some(ctrl_arc) = self.rm.get_controller(device) {
                    // The guard must be gone before save_zone_sizes(), which locks every
                    // controller: as the scrutinee of the match it would live to the end of it.
                    let resized = ctrl_arc.lock().resize_zone(zone, size);
                    match resized {
                        Ok(()) => {
                            let _ = self.rm.save_zone_sizes();
                            IpcResponse::Ok { message: format!("Resized zone {} -> {} LEDs", zone, size) }
                        }
                        Err(e) => IpcResponse::Err(format!("Resize failed: {e}")),
                    }
                } else {
                    IpcResponse::Err("Device index out of range".into())
                }
            }
            IpcRequest::AllOff => {
                self.effects.lock().stop_all();
                self.hw_sync.lock().stop_all();
                for ctrl_arc in self.rm.controllers() {
                    let mut ctrl = ctrl_arc.lock();
                    ctrl.state_mut().set_all_leds(RgbColor::BLACK);
                    let _ = ctrl.device_update_leds();
                }
                IpcResponse::Ok { message: "All LEDs turned off".into() }
            }
            IpcRequest::AddEffect { class_name } => match self.effects.lock().add_effect(&class_name) {
                Some(id) => IpcResponse::Id { id },
                None => IpcResponse::Err(format!("Unknown effect '{}'", class_name)),
            },
            IpcRequest::RemoveEffect { id } => {
                self.effects.lock().remove_effect(id);
                IpcResponse::Ok { message: "Removed effect".into() }
            }
            IpcRequest::SetEffectRunning { id, running } => {
                if running {
                    self.hw_sync.lock().stop_all();
                }
                self.effects.lock().set_running(id, running);
                IpcResponse::Ok { message: if running { "Started effect" } else { "Stopped effect" }.into() }
            }
            IpcRequest::UpdateEffect { id, custom_name, select_all, params, targets } => {
                self.effects.lock().with_instances(|list| {
                    if let Some(inst) = list.iter_mut().find(|e| e.id == id) {
                        inst.custom_name = custom_name;
                        inst.select_all = select_all;
                        inst.params = params;
                        inst.targets = targets;
                    }
                });
                IpcResponse::Ok { message: "Updated effect".into() }
            }
            IpcRequest::StopAllEffects => {
                self.effects.lock().stop_all();
                IpcResponse::Ok { message: "Stopped all effects".into() }
            }
            IpcRequest::SaveEffects => match self.effects.lock().save_settings() {
                Ok(()) => IpcResponse::Ok { message: "Saved Effects settings".into() },
                Err(e) => IpcResponse::Err(format!("Save failed: {e}")),
            },
            IpcRequest::AddMeasure { name } => {
                let id = self.hw_sync.lock().add_measure(name);
                IpcResponse::Id { id }
            }
            IpcRequest::RemoveMeasure { id } => {
                self.hw_sync.lock().remove_measure(id);
                IpcResponse::Ok { message: "Removed measure".into() }
            }
            IpcRequest::SetMeasureRunning { id, running } => {
                if running {
                    self.effects.lock().stop_all();
                }
                self.hw_sync.lock().set_running(id, running);
                IpcResponse::Ok { message: if running { "Started measure" } else { "Stopped measure" }.into() }
            }
            IpcRequest::UpdateMeasure {
                id,
                name,
                hardware_idx,
                feature_idx,
                refresh_interval_ms,
                fps,
                brightness,
                auto_start,
                select_all,
                measure_color,
                targets,
            } => {
                self.hw_sync.lock().with_measures(|list| {
                    if let Some(m) = list.iter_mut().find(|m| m.id == id) {
                        m.name = name;
                        m.hardware_idx = hardware_idx;
                        m.feature_idx = feature_idx;
                        m.refresh_interval_ms = refresh_interval_ms;
                        m.fps = fps;
                        m.brightness = brightness;
                        m.auto_start = auto_start;
                        m.select_all = select_all;
                        m.measure_color = measure_color;
                        m.targets = targets;
                    }
                });
                IpcResponse::Ok { message: "Updated measure".into() }
            }
            IpcRequest::StopAllMeasures => {
                self.hw_sync.lock().stop_all();
                IpcResponse::Ok { message: "Stopped all measures".into() }
            }
            IpcRequest::SaveMeasures => match self.hw_sync.lock().save_settings() {
                Ok(()) => IpcResponse::Ok { message: "Saved MeasureSettings.json".into() },
                Err(e) => IpcResponse::Err(format!("Save failed: {e}")),
            },
            IpcRequest::LoadProfile { name } => {
                let ctrls = self.rm.controllers();
                match self.rm.profiles.write().load_profile(&name, &ctrls) {
                    Ok(()) => IpcResponse::Ok { message: format!("Loaded profile '{}'", name) },
                    Err(e) => IpcResponse::Err(format!("Load failed: {e}")),
                }
            }
            IpcRequest::SaveProfile { name } => {
                let ctrls = self.rm.controllers();
                match self.rm.profiles.write().save_profile(&name, &ctrls) {
                    Ok(p) => IpcResponse::Ok { message: format!("Saved profile to {}", p.display()) },
                    Err(e) => IpcResponse::Err(format!("Save failed: {e}")),
                }
            }
            IpcRequest::DeleteProfile { name } => match self.rm.profiles.write().delete_profile(&name) {
                Ok(()) => IpcResponse::Ok { message: format!("Deleted profile '{}'", name) },
                Err(e) => IpcResponse::Err(format!("Delete failed: {e}")),
            },
            IpcRequest::SetStartupProfile { name } => {
                let mut s = self.rm.settings.write();
                let mut pm = s
                    .get_section("ProfileManager")
                    .and_then(|v| v.as_object())
                    .cloned()
                    .unwrap_or_default();
                match name {
                    Some(n) if !n.trim().is_empty() => {
                        pm.insert("open_profile".into(), serde_json::json!(n.trim()));
                        pm.insert("load_profile_on_start".into(), serde_json::json!(true));
                    }
                    _ => {
                        pm.remove("open_profile");
                        pm.insert("load_profile_on_start".into(), serde_json::json!(false));
                    }
                }
                s.set_section("ProfileManager", serde_json::Value::Object(pm));
                match s.save() {
                    Ok(()) => IpcResponse::Ok { message: "Updated startup profile".into() },
                    Err(e) => IpcResponse::Err(format!("Save failed: {e}")),
                }
            }
            IpcRequest::StartSdk => match self.sdk.lock().start() {
                Ok(()) => IpcResponse::Ok { message: "SDK server started".into() },
                Err(e) => IpcResponse::Err(format!("SDK start error: {e}")),
            },
            IpcRequest::StopSdk => {
                self.sdk.lock().stop();
                IpcResponse::Ok { message: "SDK server stopped".into() }
            }
            IpcRequest::SetTheme { theme } => {
                let mut s = self.rm.settings.write();
                s.set_section("RustedColorTheme", serde_json::json!(theme));
                let _ = s.save();
                IpcResponse::Ok { message: "Theme updated".into() }
            }
            IpcRequest::SetMinimizeToTray { enabled } => {
                let mut s = self.rm.settings.write();
                s.set_section("MinimizeToTray", serde_json::json!(enabled));
                let _ = s.save();
                IpcResponse::Ok { message: "Updated tray setting".into() }
            }
        }
    }
}

/// Start the daemon Unix domain socket server on a background thread.
#[cfg(unix)]
pub fn start_ipc_server(sock_path: PathBuf, daemon: Arc<DaemonContext>) -> Result<()> {
    use std::os::unix::net::UnixListener;

    let _ = std::fs::remove_file(&sock_path);
    let listener = UnixListener::bind(&sock_path)?;
    info!("RustedColor daemon IPC listening on {}", sock_path.display());

    std::thread::Builder::new()
        .name("rustedcolor-ipc-server".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let d = daemon.clone();
                let _ = std::thread::Builder::new()
                    .name("rustedcolor-ipc-conn".into())
                    .spawn(move || {
                        let mut reader = BufReader::new(match stream.try_clone() {
                            Ok(s) => s,
                            Err(_) => return,
                        });
                        let mut writer = stream;
                        let mut line = String::new();
                        loop {
                            line.clear();
                            match reader.read_line(&mut line) {
                                Ok(0) | Err(_) => break,
                                Ok(_) => {
                                    let trimmed = line.trim();
                                    if trimmed.is_empty() {
                                        continue;
                                    }
                                    let resp = match serde_json::from_str::<IpcRequest>(trimmed) {
                                        Ok(req) => d.handle(req),
                                        Err(e) => IpcResponse::Err(format!("Invalid IPC request: {e}")),
                                    };
                                    if let Ok(mut encoded) = serde_json::to_string(&resp) {
                                        encoded.push('\n');
                                        if writer.write_all(encoded.as_bytes()).is_err() {
                                            break;
                                        }
                                    }
                                }
                            }
                        }
                    });
            }
        })?;
    Ok(())
}

#[cfg(not(unix))]
const WINDOWS_IPC_ADDR: &str = "127.0.0.1:6743";

/// Start the daemon loopback TCP IPC server on non-Unix platforms (Windows).
#[cfg(not(unix))]
pub fn start_ipc_server(_sock_path: PathBuf, daemon: Arc<DaemonContext>) -> Result<()> {
    use std::net::TcpListener;

    let listener = TcpListener::bind(WINDOWS_IPC_ADDR)?;
    info!("RustedColor daemon IPC listening on {}", WINDOWS_IPC_ADDR);

    std::thread::Builder::new()
        .name("rustedcolor-ipc-server".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let d = daemon.clone();
                let _ = std::thread::Builder::new()
                    .name("rustedcolor-ipc-conn".into())
                    .spawn(move || {
                        let mut reader = BufReader::new(match stream.try_clone() {
                            Ok(s) => s,
                            Err(_) => return,
                        });
                        let mut writer = stream;
                        let mut line = String::new();
                        loop {
                            line.clear();
                            match reader.read_line(&mut line) {
                                Ok(0) | Err(_) => break,
                                Ok(_) => {
                                    let trimmed = line.trim();
                                    if trimmed.is_empty() {
                                        continue;
                                    }
                                    let resp = match serde_json::from_str::<IpcRequest>(trimmed) {
                                        Ok(req) => d.handle(req),
                                        Err(e) => IpcResponse::Err(format!("Invalid IPC request: {e}")),
                                    };
                                    if let Ok(mut encoded) = serde_json::to_string(&resp) {
                                        encoded.push('\n');
                                        if writer.write_all(encoded.as_bytes()).is_err() {
                                            break;
                                        }
                                    }
                                }
                            }
                        }
                    });
            }
        })?;
    Ok(())
}

/// Persistent client used by the `--window` GUI process.
pub struct IpcClient {
    #[cfg(unix)]
    sock_path: PathBuf,
    #[cfg(not(unix))]
    _sock_path: PathBuf,
}

impl IpcClient {
    pub fn new(sock_path: PathBuf) -> Self {
        Self {
            #[cfg(unix)]
            sock_path,
            #[cfg(not(unix))]
            _sock_path: sock_path,
        }
    }

    #[cfg(unix)]
    pub fn call(&self, req: &IpcRequest) -> Result<IpcResponse> {
        use std::os::unix::net::UnixStream;
        let mut stream = UnixStream::connect(&self.sock_path)?;
        stream.set_read_timeout(Some(std::time::Duration::from_secs(5)))?;
        let mut encoded = serde_json::to_string(req)?;
        encoded.push('\n');
        stream.write_all(encoded.as_bytes())?;
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let resp: IpcResponse = serde_json::from_str(line.trim())?;
        Ok(resp)
    }

    #[cfg(not(unix))]
    pub fn call(&self, req: &IpcRequest) -> Result<IpcResponse> {
        use std::net::TcpStream;
        let mut stream = TcpStream::connect(WINDOWS_IPC_ADDR)?;
        stream.set_read_timeout(Some(std::time::Duration::from_secs(5)))?;
        let mut encoded = serde_json::to_string(req)?;
        encoded.push('\n');
        stream.write_all(encoded.as_bytes())?;
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let resp: IpcResponse = serde_json::from_str(line.trim())?;
        Ok(resp)
    }
}

pub fn try_send_ipc(sock_path: &Path, req: &IpcRequest) -> Option<IpcResponse> {
    let client = IpcClient::new(sock_path.to_path_buf());
    match client.call(req) {
        Ok(r) => Some(r),
        Err(e) => {
            warn!("IPC call failed ({}): {e}", sock_path.display());
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(unix)]
    fn ipc_server_roundtrips_ping_and_snapshot() {
        let path = std::env::temp_dir().join(format!(
            "rustedcolor-daemon-ipc-test-{}.sock",
            std::process::id()
        ));
        let rm = ResourceManager::new(Some(std::env::temp_dir().join("rustedcolor-ipc-cfg")));
        let effects = EffectsEngine::new(rm.clone());
        let hw_sync = HardwareSyncEngine::new(rm.clone());
        let sdk = SdkServer::new(rm.clone(), "127.0.0.1", 0);
        let (tx, _rx) = std::sync::mpsc::channel();

        let daemon = Arc::new(DaemonContext {
            rm,
            effects: Mutex::new(effects),
            hw_sync: Mutex::new(hw_sync),
            sdk: Mutex::new(sdk),
            tray_tx: tx,
        });
        start_ipc_server(path.clone(), daemon).expect("bind test socket");

        let client = IpcClient::new(path.clone());
        match client.call(&IpcRequest::Ping).expect("ping") {
            IpcResponse::Ok { message } => assert_eq!(message, "pong"),
            other => panic!("unexpected response: {:?}", other),
        }
        match client.call(&IpcRequest::GetSnapshot).expect("snapshot") {
            IpcResponse::Snapshot(snap) => assert!(snap.controllers.is_empty()),
            other => panic!("unexpected response: {:?}", other),
        }
        let _ = std::fs::remove_file(&path);
    }

    /// Resizing a zone used to hang: the handler still held the controller's lock when it
    /// saved the zone sizes, which locks every controller.
    #[test]
    fn resizing_a_zone_returns_and_saves_the_size() {
        let cfg = std::env::temp_dir().join(format!("rustedcolor-resize-cfg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&cfg);
        let rm = ResourceManager::new(Some(cfg.clone()));
        rm.add_controller(Box::new(VirtualController::new("Virtual Strip", 20)));
        let (tx, _rx) = std::sync::mpsc::channel();
        let daemon = Arc::new(DaemonContext {
            effects: Mutex::new(EffectsEngine::new(rm.clone())),
            hw_sync: Mutex::new(HardwareSyncEngine::new(rm.clone())),
            sdk: Mutex::new(SdkServer::new(rm.clone(), "127.0.0.1", 0)),
            rm,
            tray_tx: tx,
        });

        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let worker = daemon.clone();
        std::thread::spawn(move || {
            let _ = done_tx.send(worker.handle(IpcRequest::ResizeZone { device: 0, zone: 0, size: 33 }));
        });
        let resp = done_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("ResizeZone did not return: it deadlocked");
        assert!(matches!(resp, IpcResponse::Ok { .. }), "unexpected response: {resp:?}");

        let ctrl = daemon.rm.get_controller(0).unwrap();
        assert_eq!(ctrl.lock().state().zones[0].leds_count, 33);
        assert_eq!(ctrl.lock().state().colors.len(), 33);
        let saved = daemon.rm.settings.read().load_zone_sizes();
        assert_eq!(saved["Virtual Strip"].values().copied().collect::<Vec<_>>(), [33]);
        let _ = std::fs::remove_dir_all(&cfg);
    }
}
