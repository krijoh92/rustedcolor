mod autostart;
mod cli;
mod gui;
mod gui_worker;
mod icons;
mod ipc;
mod theme;
mod tray;

use anyhow::Result;
use clap::Parser;
use parking_lot::Mutex;
use rustedcolor_controllers::{VirtualController, register_all_detectors};
use rustedcolor_core::ResourceManager;
use rustedcolor_effects::EffectsEngine;
use rustedcolor_hardware_sync::HardwareSyncEngine;
use rustedcolor_sdk::SdkServer;
use std::process::{Child, Command};
use std::sync::Arc;
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;

use crate::cli::{CliArgs, handle_udev_rules_cli, run_cli_actions};
use crate::gui::RustedColorGui;
use crate::ipc::{DaemonContext, IpcClient, IpcRequest};
use crate::tray::TrayCommand;

pub(crate) fn should_load_startup_profile(args: &CliArgs) -> bool {
    args.profile.is_none() && (!args.has_cli_actions() || args.gui || args.server)
}

pub(crate) fn read_startup_profile_name(rm: &ResourceManager) -> Option<String> {
    let settings = rm.settings.read();
    let pm = settings.get_section("ProfileManager")?;
    let open = pm.get("open_profile")?;
    let enabled = open.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false);
    if !enabled {
        return None;
    }
    let name = open.get("name").and_then(|v| v.as_str())?.trim();
    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

pub(crate) fn maybe_load_startup_profile(args: &CliArgs, rm: &ResourceManager) {
    if !should_load_startup_profile(args) {
        return;
    }
    let Some(name) = read_startup_profile_name(rm) else {
        return;
    };
    let controllers = rm.controllers();
    match rm.profiles.write().load_profile(&name, &controllers) {
        Ok(()) => info!("Loaded startup profile '{}'", name),
        Err(e) => warn!("Failed to load startup profile '{}': {e}", name),
    }
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let args = CliArgs::parse();
    let sock_path = ipc::ipc_socket_path();

    // Native Wayland GUI child process: connects to running daemon over Unix socket,
    // never probes hardware directly, and exits cleanly when closed to hide to tray.
    if args.window {
        return run_window_process(sock_path);
    }

    // If launching normally and a daemon is already running, ask it to open its window and exit.
    let will_launch_gui = args.gui || (!args.has_cli_actions() && !args.server);
    if will_launch_gui && !args.startminimized && ipc::try_send_ipc(&sock_path, &IpcRequest::ShowWindow).is_some() {
        info!("RustedColor daemon already running — requested window");
        return Ok(());
    }

    let rm = ResourceManager::new(args.config.clone());
    register_all_detectors(&rm);

    if handle_udev_rules_cli(&args, &rm)? {
        return Ok(());
    }

    if !args.nodetect {
        match rm.detect_devices() {
            Ok(count) => info!("Detected {} RGB controller(s)", count),
            Err(e) => warn!("Hardware detection error: {e}"),
        }
    }

    if args.virtual_device {
        rm.add_controller(Box::new(VirtualController::new("Virtual Strip", 20)));
    }

    if args.autostart_check {
        println!(
            "Autostart: {}",
            if autostart::is_autostart_enabled() { "enabled" } else { "disabled" }
        );
    }
    if let Some(ref extra) = args.autostart_enable {
        let path = autostart::enable_autostart(extra)?;
        println!("Autostart enabled: {}", path.display());
    }
    if args.autostart_disable {
        autostart::disable_autostart()?;
        println!("Autostart disabled.");
    }

    if args.has_cli_actions() {
        run_cli_actions(&args, &rm)?;
        if !args.gui && !args.server {
            return Ok(());
        }
    }

    if let Err(e) = autostart::refresh_autostart_if_appimage() {
        warn!("Failed to refresh autostart entry: {e}");
    }

    maybe_load_startup_profile(&args, &rm);

    let mut sdk = SdkServer::new(rm.clone(), args.server_host.clone(), args.server_port);
    if args.server {
        sdk.start()?;
        if !args.gui && !args.has_cli_actions() {
            info!("Running in headless SDK server mode (Ctrl+C to stop)...");
            loop {
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
        }
    }

    let mut effects = EffectsEngine::new(rm.clone());
    let mut hw_sync = HardwareSyncEngine::new(rm.clone());
    effects.start_worker();
    hw_sync.start_worker();

    let tray_handle = tray::TrayHandle::spawn();
    let daemon = Arc::new(DaemonContext {
        rm,
        effects: Mutex::new(effects),
        hw_sync: Mutex::new(hw_sync),
        sdk: Mutex::new(sdk),
        tray_tx: tray_handle.tx.clone(),
    });

    ipc::start_ipc_server(sock_path.clone(), daemon.clone())?;

    let mut gui_child: Option<Child> = None;
    if !args.startminimized {
        gui_child = spawn_window_child();
    }

    info!("RustedColor daemon running (native Wayland tray mode)");
    while let Ok(cmd) = tray_handle.rx.recv() {
        // Reap exited GUI child if user closed it with X
        if let Some(child) = gui_child.as_mut()
            && matches!(child.try_wait(), Ok(Some(_)))
        {
            gui_child = None;
        }

        match cmd {
            TrayCommand::ShowWindow => {
                if gui_child.is_none() {
                    gui_child = spawn_window_child();
                }
            }
            TrayCommand::ToggleWindow => {
                if let Some(mut child) = gui_child.take() {
                    let _ = child.kill();
                    let _ = child.wait();
                } else {
                    gui_child = spawn_window_child();
                }
            }
            TrayCommand::AllOff => {
                let _ = daemon.handle(IpcRequest::AllOff);
            }
            TrayCommand::Quit => {
                if let Some(mut child) = gui_child.take() {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                daemon.effects.lock().stop_worker();
                daemon.hw_sync.lock().stop_worker();
                daemon.sdk.lock().stop();
                let _ = std::fs::remove_file(&sock_path);
                info!("RustedColor daemon exiting cleanly");
                break;
            }
        }
    }

    Ok(())
}

fn spawn_window_child() -> Option<Child> {
    let exe = std::env::current_exe().ok()?;
    match Command::new(exe).arg("--window").spawn() {
        Ok(child) => Some(child),
        Err(e) => {
            warn!("Failed to spawn RustedColor GUI window: {e}");
            None
        }
    }
}

fn run_window_process(sock_path: std::path::PathBuf) -> Result<()> {
    let client = IpcClient::new(sock_path);
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_inner_size([1180.0, 740.0])
        .with_min_inner_size([880.0, 560.0])
        .with_title("RustedColor");
    if let Some(icon) = tray::load_window_icon() {
        viewport = viewport.with_icon(icon);
    }
    let native_options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "RustedColor",
        native_options,
        Box::new(move |cc| Ok(Box::new(RustedColorGui::new(cc, client)))),
    )
    .map_err(|e| anyhow::anyhow!("eframe error: {e}"))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustedcolor_core::RgbColor;

    fn parse(args: &[&str]) -> CliArgs {
        CliArgs::try_parse_from(args).unwrap()
    }

    #[test]
    fn startup_profile_guard_respects_cli_and_mode_flags() {
        assert!(should_load_startup_profile(&parse(&["rustedcolor"])));
        assert!(should_load_startup_profile(&parse(&["rustedcolor", "--gui"])));
        assert!(should_load_startup_profile(&parse(&["rustedcolor", "--server"])));
        assert!(should_load_startup_profile(&parse(&[
            "rustedcolor",
            "--list-devices",
            "--gui"
        ])));

        assert!(!should_load_startup_profile(&parse(&[
            "rustedcolor",
            "--profile",
            "gaming"
        ])));
        assert!(!should_load_startup_profile(&parse(&[
            "rustedcolor",
            "--profile",
            "gaming",
            "--gui"
        ])));
        assert!(!should_load_startup_profile(&parse(&[
            "rustedcolor",
            "--profile",
            "gaming",
            "--server"
        ])));
        assert!(!should_load_startup_profile(&parse(&[
            "rustedcolor",
            "--list-devices"
        ])));
        assert!(!should_load_startup_profile(&parse(&[
            "rustedcolor",
            "--list-detailed"
        ])));
        assert!(!should_load_startup_profile(&parse(&[
            "rustedcolor",
            "--save-profile",
            "snap"
        ])));
        assert!(!should_load_startup_profile(&parse(&[
            "rustedcolor",
            "--print-udev-rules"
        ])));
        assert!(!should_load_startup_profile(&parse(&[
            "rustedcolor",
            "--generate-udev-rules",
            "/tmp/rules"
        ])));
    }

    #[test]
    fn maybe_load_startup_profile_applies_only_when_enabled_and_guarded() {
        let dir = std::env::temp_dir().join(format!(
            "rustedcolor_startup_prof_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();

        let rm = ResourceManager::new(Some(dir.clone()));
        rm.add_controller(Box::new(VirtualController::new("StartupTestStrip", 4)));

        // Save a profile with crimson red
        {
            let ctrls = rm.controllers();
            ctrls[0].lock().state_mut().set_all_leds(RgbColor::RED);
            rm.profiles.write().save_profile("boot", &ctrls).unwrap();
            ctrls[0].lock().state_mut().set_all_leds(RgbColor::BLACK);
        }

        // Configure ProfileManager.open_profile in settings
        {
            let mut settings = rm.settings.write();
            settings.set_section(
                "ProfileManager",
                serde_json::json!({
                    "open_profile": {
                        "enabled": true,
                        "name": "boot"
                    }
                }),
            );
            settings.save().unwrap();
        }

        // One-shot CLI command must NOT auto-load startup profile
        maybe_load_startup_profile(&parse(&["rustedcolor", "--list-devices"]), &rm);
        assert_eq!(rm.controllers()[0].lock().state().colors[0], RgbColor::BLACK);

        // Explicit --profile must NOT auto-load startup profile
        maybe_load_startup_profile(
            &parse(&["rustedcolor", "--profile", "other", "--gui"]),
            &rm,
        );
        assert_eq!(rm.controllers()[0].lock().state().colors[0], RgbColor::BLACK);

        // Launching GUI with no --profile loads startup profile
        maybe_load_startup_profile(&parse(&["rustedcolor"]), &rm);
        assert_eq!(rm.controllers()[0].lock().state().colors[0], RgbColor::RED);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
