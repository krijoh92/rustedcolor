//! Glorious Model O 3 Wireless, through its 2.4 GHz receiver or on a USB cable.
//!
//! Protocol (from <https://github.com/andrewandneil/glorious-model-o3-tools>): vendor HID
//! interface, 64-byte feature reports with ID 3.
//!
//! ```text
//! write: SET_FEATURE  03 bb <cmd> <len> <data…>             (no reply)
//! read:  SET_FEATURE  03 bb <cmd|0x80> [<len> <args>]
//!        GET_FEATURE  03 bb <cmd|0x80> <len> <data…>         (~100 ms later)
//! ```
//!
//! Lighting is command `0x14`, 10 bytes: mode, wired brightness, wireless brightness, 00,
//! speed, 08, has-colour, r, g, b. The mouse has no per-frame direct mode: every lighting
//! write goes to its onboard memory, so writes are deduplicated and rate-limited.
//!
//! Mouse firmware 1.0.1 ignores every lighting mode except Off; 1.3.3 accepts them all.

use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use hidapi::HidApi;
use rustedcolor_core::{
    ControllerFlags, ControllerState, DeviceType, HidDeviceInfo, HidTransport, Led, Mode,
    ModeColorMode, ModeFlags, RgbColor, RgbController, Zone, ZoneType,
};
use tracing::{info, warn};

use super::common::{HidMatchSpec, detect_matching_hid};

pub const GLORIOUS_VID: u16 = 0x3794;
pub const GLORIOUS_V3_RECEIVER_PID: u16 = 0xA300;
pub const GLORIOUS_O3_WIRED_PID: u16 = 0xA312;
const VENDOR_USAGE_PAGE: u16 = 0xFF00;

pub const GLORIOUS_O3_SPECS: &[HidMatchSpec] = &[
    HidMatchSpec::iface_usage_page(
        "Glorious Model O 3 Wireless",
        GLORIOUS_VID,
        GLORIOUS_V3_RECEIVER_PID,
        0,
        VENDOR_USAGE_PAGE,
    ),
    HidMatchSpec::iface_usage_page(
        "Glorious Model O 3 Wireless (Wired)",
        GLORIOUS_VID,
        GLORIOUS_O3_WIRED_PID,
        0,
        VENDOR_USAGE_PAGE,
    ),
];

const REPORT_ID: u8 = 0x03;
const REPORT_LEN: usize = 64;
const TARGET_MOUSE: u8 = 0xBB;
const CMD_FIRMWARE: u8 = 0x00;
const CMD_LIGHTING: u8 = 0x14;
const CMD_MODEL: u8 = 0x19;
const READ_FLAG: u8 = 0x80;
const LIGHTING_LEN: usize = 10;

const SPEED_MIN: u32 = 10;
const SPEED_MAX: u32 = 100;
const BRIGHTNESS_MAX: u32 = 100;
/// What the mouse reports out of the box: Glorious Mode, wired 100, wireless 50, speed 35.
const DEFAULT_LIGHTING: [u8; LIGHTING_LEN] = [0x01, 100, 50, 0, 35, 0x08, 0, 0, 0, 0];
/// Shortest time between two colour writes, so an effect engine can't wear the onboard memory.
const MIN_COLOUR_WRITE_GAP: Duration = Duration::from_millis(250);

/// (name, mode byte, takes a colour)
const MODES: &[(&str, u8, bool)] = &[
    ("Off", 0x00, false),
    ("Glorious Mode", 0x01, false),
    ("Static", 0x05, true),
    ("Breathing", 0x03, false),
    ("Breathing (Single Color)", 0x02, true),
    ("Seamless Breathing", 0x04, false),
    ("Fairies", 0x06, false),
    ("Ghost", 0x07, true),
    ("Cascade", 0x08, true),
    ("Prismatic", 0x09, true),
    ("Wave", 0x0A, false),
    ("Ripple", 0x0B, false),
];

pub struct GloriousO3Controller {
    dev: Box<dyn HidTransport>,
    state: ControllerState,
    /// True on the USB cable: the wired brightness byte is the one in effect.
    wired: bool,
    /// Lighting bytes last read from or written to the mouse.
    lighting: [u8; LIGHTING_LEN],
    last_colour_write: Option<Instant>,
    /// How long the mouse takes to answer a read, and to settle after a write.
    reply_delay: Duration,
}

impl GloriousO3Controller {
    pub fn open(
        dev: Box<dyn HidTransport>,
        name: &str,
        location: String,
        serial: String,
        wired: bool,
    ) -> Result<Self> {
        Self::open_with_delay(
            dev,
            name,
            location,
            serial,
            wired,
            Duration::from_millis(110),
        )
    }

    pub fn open_with_delay(
        dev: Box<dyn HidTransport>,
        name: &str,
        location: String,
        serial: String,
        wired: bool,
        reply_delay: Duration,
    ) -> Result<Self> {
        let mut ctrl = Self {
            dev,
            state: ControllerState::default(),
            wired,
            lighting: DEFAULT_LIGHTING,
            last_colour_write: None,
            reply_delay,
        };

        // The V3 receiver also pairs with other Glorious mice (Model D 3), whose lighting
        // this controller doesn't know. A sleeping mouse doesn't answer; assume an O 3 then.
        if let Some(model) = ctrl.query(CMD_MODEL, &[0x01, 0x01]) {
            let model = String::from_utf8_lossy(&model)
                .trim_end_matches('\0')
                .to_string();
            if !model.contains("O3") {
                bail!("unsupported Glorious mouse '{model}'");
            }
        }

        let version = ctrl
            .query(CMD_FIRMWARE, &[])
            .map(|v| v.iter().map(u8::to_string).collect::<Vec<_>>().join("."))
            .unwrap_or_default();
        match ctrl.query(CMD_LIGHTING, &[]) {
            Some(d) if d.len() >= LIGHTING_LEN => ctrl.lighting.copy_from_slice(&d[..LIGHTING_LEN]),
            _ => warn!("{name}: no reply to the lighting query (mouse asleep?), using defaults"),
        }

        let brightness = ctrl.lighting[ctrl.brightness_idx()] as u32;
        let speed = (ctrl.lighting[4] as u32).clamp(SPEED_MIN, SPEED_MAX);
        let colour = if ctrl.lighting[6] != 0 {
            RgbColor::from_rgb(ctrl.lighting[7], ctrl.lighting[8], ctrl.lighting[9])
        } else {
            RgbColor::WHITE
        };
        let modes: Vec<Mode> = MODES
            .iter()
            .map(|&(mode_name, value, has_colour)| {
                let mut flags = ModeFlags::AUTOMATIC_SAVE;
                if value != 0x00 {
                    flags |= ModeFlags::HAS_BRIGHTNESS | ModeFlags::HAS_SPEED;
                }
                if has_colour {
                    flags |= ModeFlags::HAS_PER_LED_COLOR;
                }
                Mode {
                    name: mode_name.to_string(),
                    value: value as i32,
                    flags,
                    speed_min: SPEED_MIN,
                    speed_max: SPEED_MAX,
                    brightness_min: 0,
                    brightness_max: BRIGHTNESS_MAX,
                    speed,
                    brightness,
                    color_mode: if has_colour {
                        ModeColorMode::PerLed
                    } else {
                        ModeColorMode::None
                    },
                    ..Default::default()
                }
            })
            .collect();
        let active_mode = MODES
            .iter()
            .position(|m| m.1 == ctrl.lighting[0])
            .unwrap_or(1);

        ctrl.state = ControllerState {
            name: name.to_string(),
            vendor: "Glorious".to_string(),
            description: "Glorious Model O 3 Wireless Gaming Mouse".to_string(),
            version,
            serial,
            location,
            device_type: DeviceType::Mouse,
            flags: ControllerFlags::LOCAL,
            modes,
            active_mode,
            zones: vec![Zone {
                name: "Mouse".to_string(),
                zone_type: ZoneType::Single,
                leds_min: 1,
                leds_max: 1,
                leds_count: 1,
                ..Default::default()
            }],
            leds: vec![Led {
                name: "Mouse".to_string(),
                value: 0,
            }],
            colors: vec![colour],
        };
        info!(
            "Initialized {} (firmware {})",
            ctrl.state.name,
            if ctrl.state.version.is_empty() {
                "unknown"
            } else {
                &ctrl.state.version
            }
        );
        Ok(ctrl)
    }

    fn brightness_idx(&self) -> usize {
        if self.wired { 1 } else { 2 }
    }

    fn send(&self, payload: &[u8]) -> Result<()> {
        let mut report = [0u8; REPORT_LEN];
        report[0] = REPORT_ID;
        report[1..1 + payload.len()].copy_from_slice(payload);
        self.dev.send_feature_report(&report)
    }

    /// Ask the mouse for `cmd` and wait for the answer. It ignores a request now and then,
    /// so the request is sent up to three times.
    fn query(&self, cmd: u8, args: &[u8]) -> Option<Vec<u8>> {
        let cmd = cmd | READ_FLAG;
        let mut payload = vec![TARGET_MOUSE, cmd];
        payload.extend_from_slice(args);
        for _ in 0..3 {
            if self.send(&payload).is_err() {
                return None;
            }
            for _ in 0..4 {
                std::thread::sleep(self.reply_delay);
                let mut buf = [0u8; REPORT_LEN];
                buf[0] = REPORT_ID;
                if self.dev.get_feature_report(&mut buf).is_err() {
                    continue;
                }
                if buf[1] == TARGET_MOUSE && buf[2] == cmd {
                    let len = (buf[3] as usize).min(REPORT_LEN - 4);
                    return Some(buf[4..4 + len].to_vec());
                }
            }
        }
        None
    }

    /// Lighting bytes for the active mode, its speed and brightness, and the LED colour.
    fn wanted_lighting(&self) -> [u8; LIGHTING_LEN] {
        let mut out = self.lighting;
        let Some(mode) = self.state.modes.get(self.state.active_mode) else {
            return out;
        };
        out[0] = mode.value as u8;
        if mode.flags.contains(ModeFlags::HAS_BRIGHTNESS) {
            out[self.brightness_idx()] = mode.brightness.min(BRIGHTNESS_MAX) as u8;
            out[4] = mode.speed.clamp(SPEED_MIN, SPEED_MAX) as u8;
        }
        if mode.color_mode == ModeColorMode::PerLed {
            let c = self
                .state
                .colors
                .first()
                .copied()
                .unwrap_or(RgbColor::WHITE);
            out[6..10].copy_from_slice(&[1, c.r(), c.g(), c.b()]);
        } else {
            out[6..10].fill(0);
        }
        out
    }

    fn write_lighting(&mut self, wanted: [u8; LIGHTING_LEN]) -> Result<()> {
        let mut payload = vec![TARGET_MOUSE, CMD_LIGHTING, LIGHTING_LEN as u8];
        payload.extend_from_slice(&wanted);
        self.send(&payload)?;
        self.lighting = wanted;
        std::thread::sleep(self.reply_delay);
        Ok(())
    }
}

impl RgbController for GloriousO3Controller {
    fn state(&self) -> &ControllerState {
        &self.state
    }
    fn state_mut(&mut self) -> &mut ControllerState {
        &mut self.state
    }

    fn device_update_leds(&mut self) -> Result<()> {
        let wanted = self.wanted_lighting();
        if wanted == self.lighting {
            return Ok(());
        }
        // Colour-only changes can arrive every frame from an effect; drop the ones that come
        // too fast rather than write the mouse's memory 60 times a second.
        if let Some(last) = self.last_colour_write
            && last.elapsed() < MIN_COLOUR_WRITE_GAP
        {
            return Ok(());
        }
        self.write_lighting(wanted)?;
        self.last_colour_write = Some(Instant::now());
        Ok(())
    }

    fn device_update_mode(&mut self) -> Result<()> {
        let wanted = self.wanted_lighting();
        if wanted == self.lighting {
            return Ok(());
        }
        self.write_lighting(wanted)
    }
}

pub fn detect_glorious_o3(api: &HidApi, devices: &[HidDeviceInfo]) -> Vec<Box<dyn RgbController>> {
    detect_matching_hid(api, devices, GLORIOUS_O3_SPECS, |dev, info, spec| {
        match GloriousO3Controller::open(
            dev,
            spec.name,
            format!("HID: {}", info.path_str),
            info.serial_number.clone(),
            spec.pid == GLORIOUS_O3_WIRED_PID,
        ) {
            Ok(c) => vec![Box::new(c)],
            Err(e) => {
                warn!("{}: {e}", spec.name);
                Vec::new()
            }
        }
    })
}
