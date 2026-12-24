use std::ffi::CString;

use rustedcolor_core::mock_transport::MockHidTransport;
use rustedcolor_core::{
    DeviceType, HidDeviceInfo, ModeColorMode, ModeDirection, ResourceManager, RgbColor,
    RgbController, ZoneType,
};

use super::*;

fn dummy_info(vid: u16, pid: u16, iface: i32, usage_page: u16, usage: u16) -> HidDeviceInfo {
    HidDeviceInfo {
        path: CString::new("/dev/hidraw0").unwrap(),
        path_str: "/dev/hidraw0".into(),
        vendor_id: vid,
        product_id: pid,
        serial_number: "TESTSER".into(),
        manufacturer: "TestMfg".into(),
        product_string: "TestProd".into(),
        interface_number: iface,
        usage_page,
        usage,
    }
}

#[test]
fn register_detectors_registers_all_udev_vid_pids_and_match_specs() {
    let rm = ResourceManager::new(None);
    register_detectors(&rm);
    let udev = rm.generate_udev_rules();

    let expected_pairs: &[(&str, &str)] = &[
        // 1. A4Tech (6)
        ("09da", "fa10"),
        ("09da", "37ea"),
        ("09da", "79ef"),
        ("09da", "3666"),
        ("09da", "39b6"),
        ("09da", "fa60"),
        // 2. Acer Nitro
        ("0cf2", "5130"),
        // 3, 4, 5. AOC Keyboard (2), Mouse, Mousemat
        ("3938", "1178"),
        ("3938", "1229"),
        ("3938", "1179"),
        ("3938", "1162"),
        // 6. Areson (8)
        ("25a7", "fa3f"),
        ("25a7", "fa40"),
        ("25a7", "fa48"),
        ("25a7", "fa49"),
        ("25a7", "fa7b"),
        ("25a7", "fa7c"),
        ("25a7", "fa07"),
        ("25a7", "fa08"),
        // 7. Cougar (2)
        ("060b", "7010"),
        ("12cf", "0412"),
        // 8. Creative XG6
        ("041e", "3256"),
        // 9. Dream Cheeky
        ("1d34", "0004"),
        // 10. Edifier Halo
        ("2d99", "a106"),
        // 11. EVGA USB (7)
        ("3842", "260e"),
        ("3842", "2608"),
        ("3842", "260a"),
        ("3842", "2610"),
        ("3842", "2420"),
        ("3842", "2402"),
        ("3842", "2422"),
        // 12. GameSir (2)
        ("3537", "100f"),
        ("3537", "1098"),
        // 13. Holtek (2 HID + interface variant)
        ("04d9", "a070"),
        ("04d9", "a1fa"),
        // 14. Instant Mouse (4)
        ("30fa", "1030"),
        ("30fa", "1440"),
        ("30fa", "1540"),
        ("30fa", "1040"),
        // 15. Klipsch Lumina
        ("18b5", "0070"),
        // 16. Laview Glorious Model I
        ("22d4", "1503"),
        // 17. Lego Toypad
        ("0e6f", "0241"),
        // 18. Lexip
        ("04d8", "fd0a"),
        // 19. LightSalt
        ("0483", "5750"),
        // 20. Luxafor
        ("04d8", "f372"),
        // 21. MadCatz Cyborg
        ("06a3", "0dc5"),
        // 22. N5312A
        ("4e53", "5406"),
        // 23. OKS
        ("1c4f", "ee88"),
        // 24. Patriot Viper
        ("0c45", "7e18"),
        // 25. Redragon (12)
        ("04d9", "fc30"),
        ("04d9", "fc39"),
        ("04d9", "fc3a"),
        ("04d9", "fc4d"),
        ("04d9", "fc38"),
        ("04d9", "fc5f"),
        ("04d9", "fc58"),
        ("04d9", "fa7e"),
        ("04d9", "fc69"),
        ("04d9", "fc40"),
        ("04d9", "fc62"),
        ("04d9", "fc5e"),
        // 26. SayoDevice
        ("8089", "0007"),
        // 27. Skydimo
        ("1a86", "e316"),
        // 28. Sony Gamepads (5)
        ("054c", "05c4"),
        ("054c", "09cc"),
        ("054c", "0ba0"),
        ("054c", "0ce6"),
        ("054c", "0df2"),
        // 29. Stream Deck MK.2
        ("0fd9", "0080"),
        // 30. Tecknet
        ("04d9", "fc05"),
        // 31. ThingM
        ("27b8", "01ed"),
        // 32. Trust (2)
        ("145f", "026d"),
        ("145f", "0248"),
        // 33. Turtle Beach KP7
        ("10f5", "503a"),
        // 34. Wushi
        ("306f", "1234"),
    ];

    let lower = udev.to_lowercase();
    for &(vid, pid) in expected_pairs {
        let vid_needle = format!("idvendor}}==\"{vid}\"");
        let pid_needle = format!("idproduct}}==\"{pid}\"");
        assert!(
            lower.contains(&vid_needle) && lower.contains(&pid_needle),
            "Missing udev rule for {vid}:{pid} in:\n{lower}"
        );
    }

    assert!(a4tech::BLOODY_B820R_SPECS[0].matches(&dummy_info(0x09DA, 0xFA10, 2, 0xFF52, 0x0210)));
    assert!(!a4tech::BLOODY_B820R_SPECS[0].matches(&dummy_info(0x09DA, 0xFA10, 1, 0xFF52, 0x0210)));
    assert!(klipsch_lumina::KLIPSCH_LUMINA_SPECS[0].matches(&dummy_info(0x18B5, 0x0070, 4, 0xFF00, 1)));
    assert!(stream_deck::STREAM_DECK_SPECS[0].matches(&dummy_info(0x0FD9, 0x0080, 0, 0x000C, 1)));
    assert!(!stream_deck::STREAM_DECK_SPECS[0].matches(&dummy_info(0x0FD9, 0x0080, 1, 0x000C, 1)));
}

#[test]
fn test_01_a4tech_b820r_and_mouse() {
    let mock_kb = MockHidTransport::new();
    let mut kb = a4tech::BloodyB820RController::open(
        Box::new(mock_kb.clone()),
        "Bloody B820R",
        "HID: /dev/hidraw0".into(),
        "SER".into(),
    )
    .unwrap();
    assert_eq!(kb.state().leds.len(), 104);
    assert_eq!(kb.state().zones[0].zone_type, ZoneType::Matrix);
    kb.state_mut().colors[0] = RgbColor::from_rgb(0x11, 0x22, 0x33);
    kb.device_update_leds().unwrap();
    let reports = mock_kb.feature_reports_sent();
    assert_eq!(reports.len(), 8); // 2 init + 6 channel packets (R1/R2/G1/G2/B1/B2)
    assert_eq!(&reports[2][0..4], &[0x07, 0x03, 0x06, 0x07]);
    assert_eq!(reports[2].len(), 64);

    let mock_mouse = MockHidTransport::new();
    let mut mouse = a4tech::BloodyMouseController::open(
        Box::new(mock_mouse.clone()),
        a4tech::BLOODY_MP_50RS_PID,
        "Bloody MP 50RS",
        "HID: /dev/hidraw1".into(),
        "".into(),
    )
    .unwrap();
    assert_eq!(mouse.state().device_type, DeviceType::Mousemat);
    assert_eq!(mouse.state().leds.len(), 10);
    mouse.state_mut().colors[0] = RgbColor::from_rgb(0xAA, 0xBB, 0xCC);
    mouse.device_update_leds().unwrap();
    let mr = mock_mouse.feature_reports_sent();
    assert_eq!(mr.len(), 3); // 2 init + 1 update
    assert_eq!(&mr[2][0..4], &[0x07, 0x03, 0x06, 0x02]);
    let slot0 = mouse.state().leds[0].value as usize;
    assert_eq!(&mr[2][8 + 3 * slot0..11 + 3 * slot0], &[0xAA, 0xBB, 0xCC]);
}

#[test]
fn test_02_acer_nitro_shared_hid() {
    let mock = MockHidTransport::new();
    let shared = acer_nitro::AcerNitroSharedDevice::new(Box::new(mock.clone()), "HID: test".into());
    let mut kb = acer_nitro::AcerNitroHidController::open_keyboard(shared.clone());
    let mut strip = acer_nitro::AcerNitroHidController::open_led(shared);

    assert_eq!(kb.state().leds.len(), 4);
    assert_eq!(strip.state().leds.len(), 1);

    kb.state_mut().colors[0] = RgbColor::from_rgb(0x10, 0x20, 0x30);
    kb.device_update_leds().unwrap();
    strip.state_mut().colors[0] = RgbColor::from_rgb(0x40, 0x50, 0x60);
    strip.device_update_leds().unwrap();

    let feats = mock.feature_reports_sent();
    assert_eq!(feats.len(), 5);
    assert_eq!(feats[0][0], 0xA4);
    assert_eq!(feats[0][1], 0x21); // keyboard device_id
    assert_eq!(&feats[0][6..9], &[0x10, 0x20, 0x30]);
    assert_eq!(feats[4][1], 0x65); // led strip device_id
    assert_eq!(&feats[4][6..9], &[0x40, 0x50, 0x60]);
}

#[test]
fn test_03_04_05_aoc_keyboard_mouse_mousemat() {
    let mock_kb = MockHidTransport::new();
    let mut kb = aoc::AOCKeyboardController::open(
        Box::new(mock_kb.clone()),
        "AOC GK500",
        "HID: kb".into(),
        "123".into(),
    )
    .unwrap();
    assert_eq!(kb.state().device_type, DeviceType::Keyboard);
    assert!(!kb.state().leds.is_empty());
    kb.state_mut().modes[0].colors = vec![RgbColor::from_rgb(0xFE, 0x01, 0x02)];
    kb.device_update_mode().unwrap();
    assert!(!mock_kb.writes().is_empty());

    let mock_m = MockHidTransport::new();
    let mut mouse = aoc::AOCMouseController::open(
        Box::new(mock_m.clone()),
        "AOC GM500",
        "HID: m".into(),
        "".into(),
    )
    .unwrap();
    assert_eq!(mouse.state().device_type, DeviceType::Mouse);
    mouse.state_mut().colors[0] = RgbColor::from_rgb(0x12, 0x34, 0x56);
    mouse.device_update_leds().unwrap();
    let mr = mock_m.feature_reports_sent();
    assert_eq!(mr.len(), 1);
    assert_eq!(&mr[0][0..4], &[0x20, 0x03, 0x01, 0x00]);
    assert_eq!(&mr[0][0x33..0x36], &[0x12, 0x34, 0x56]);

    let mock_mm = MockHidTransport::new();
    let mut mm = aoc::AOCMousematController::open(
        Box::new(mock_mm.clone()),
        "AOC AMM700",
        "HID: mm".into(),
        "".into(),
    )
    .unwrap();
    assert_eq!(mm.state().device_type, DeviceType::Mousemat);
    mm.state_mut().colors[0] = RgbColor::from_rgb(0x99, 0x88, 0x77);
    mm.device_update_leds().unwrap();
    let mmr = mock_mm.feature_reports_sent();
    assert_eq!(mmr.len(), 1);
    assert_eq!(&mmr[0][0x06..0x09], &[0x99, 0x88, 0x77]);
}

#[test]
fn test_06_areson() {
    assert_eq!(areson::ARESON_SPECS.len(), 8);
    let mock = MockHidTransport::new();
    let mut ctrl = areson::AresonController::open(
        Box::new(mock.clone()),
        "Areson Mouse",
        "HID: areson".into(),
        "".into(),
    )
    .unwrap();
    assert_eq!(ctrl.state().device_type, DeviceType::Mouse);
    ctrl.state_mut().colors[0] = RgbColor::from_rgb(0xAA, 0x11, 0x22);
    ctrl.device_update_leds().unwrap();
    ctrl.device_update_mode().unwrap();
    assert!(!mock.writes().is_empty() || !mock.feature_reports_sent().is_empty());
}

#[test]
fn test_07_cougar_keyboard_and_mouse() {
    let mock_kb = MockHidTransport::new();
    let mut kb = cougar::CougarKeyboardController::open(
        Box::new(mock_kb.clone()),
        "Cougar Keyboard",
        "HID: ckb".into(),
        "".into(),
    )
    .unwrap();
    assert_eq!(kb.state().device_type, DeviceType::Keyboard);
    kb.state_mut().colors[0] = RgbColor::from_rgb(0x10, 0x20, 0x30);
    kb.device_update_leds().unwrap();
    assert!(!mock_kb.writes().is_empty() || !mock_kb.feature_reports_sent().is_empty());

    let mock_m = MockHidTransport::new();
    let mut mouse = cougar::CougarRevengerSTController::open(
        Box::new(mock_m.clone()),
        "Cougar Revenger ST",
        "HID: cm".into(),
        "".into(),
    )
    .unwrap();
    assert_eq!(mouse.state().device_type, DeviceType::Mouse);
    mouse.state_mut().colors[0] = RgbColor::from_rgb(0x50, 0x60, 0x70);
    mouse.device_update_leds().unwrap();
    assert!(!mock_m.writes().is_empty() || !mock_m.feature_reports_sent().is_empty());
}

#[test]
fn test_08_creative_xg6() {
    let mock = MockHidTransport::new();
    let mut ctrl = creative::CreativeSoundBlasterXG6Controller::open(
        Box::new(mock.clone()),
        "Creative SoundBlasterX G6",
        "HID: xg6".into(),
    )
    .unwrap();
    assert_eq!(ctrl.state().device_type, DeviceType::Headset);
    ctrl.state_mut().colors[0] = RgbColor::from_rgb(0x11, 0x22, 0x33);
    ctrl.device_update_leds().unwrap();
    let writes = mock.writes();
    assert_eq!(writes.len(), 3);
    assert_eq!(&writes[0][1..6], &[0x5A, 0x3A, 0x02, 0x06, 0x01]);
    assert_eq!(&writes[2][9..13], &[255, 0x33, 0x22, 0x11]); // BGR order
}

#[test]
fn test_09_dream_cheeky() {
    let mock = MockHidTransport::new();
    let mut ctrl = dream_cheeky::DreamCheekyController::open(
        Box::new(mock.clone()),
        "Dream Cheeky WebMail Notifier",
        "HID: dc".into(),
        "".into(),
    )
    .unwrap();
    assert_eq!(mock.writes().len(), 4);
    ctrl.state_mut().colors[0] = RgbColor::from_rgb(0xFF, 0x80, 0x00);
    ctrl.device_update_leds().unwrap();
    let writes = mock.writes();
    assert_eq!(writes.len(), 5);
    assert_eq!(writes[4][0], 0x00);
}

#[test]
fn test_10_edifier_halo() {
    let mock = MockHidTransport::new();
    let shared = edifier_halo::EdifierHaloSharedDevice::new(
        Box::new(mock.clone()),
        "HID: ed".into(),
        "SER".into(),
    );
    let mut ambient = edifier_halo::EdifierHaloAmbientController::open(shared.clone());
    let mut screen = edifier_halo::EdifierHaloScreenController::open(shared);

    ambient.state_mut().colors[0] = RgbColor::from_rgb(0x12, 0x34, 0x56);
    ambient.device_update_leds().unwrap();
    screen.state_mut().colors[0] = RgbColor::from_rgb(0x65, 0x43, 0x21);
    screen.device_update_leds().unwrap();

    let writes = mock.writes();
    assert_eq!(writes.len(), 3); // ambient power + ambient effect + screen
    assert_eq!(&writes[0][0..4], &[0x2E, 0xAA, 0xEC, 0x6B]);
    assert_eq!(&writes[1][0..4], &[0x2E, 0xAA, 0xEC, 0x6B]);
    assert_eq!(&writes[2][0..4], &[0x2E, 0xAA, 0xEC, 0xEF]);
}

#[test]
fn test_11_evga_usb_z15_z20_x20_x12() {
    let mock_z15 = MockHidTransport::new();
    let mut z15 = evga_usb::EVGAKeyboardController::open(
        Box::new(mock_z15.clone()),
        evga_usb::EVGA_Z15_ANSI_PID,
        "EVGA Z15",
        "HID: z15".into(),
        "".into(),
    )
    .unwrap();
    assert_eq!(z15.state().zones.len(), 1);
    assert_eq!(z15.state().leds.len(), 108);
    z15.state_mut().colors[0] = RgbColor::from_rgb(0xAA, 0xBB, 0xCC);
    z15.device_update_leds().unwrap();
    assert!(!mock_z15.writes().is_empty() || !mock_z15.feature_reports_sent().is_empty());

    let mock_z20 = MockHidTransport::new();
    let z20 = evga_usb::EVGAKeyboardController::open(
        Box::new(mock_z20),
        evga_usb::EVGA_Z20_ANSI_PID,
        "EVGA Z20",
        "HID: z20".into(),
        "".into(),
    )
    .unwrap();
    assert_eq!(z20.state().zones.len(), 4);
    assert_eq!(z20.state().leds.len(), 132);

    let mock_x20 = MockHidTransport::new();
    let mut x20_resp = vec![0u8; 64];
    x20_resp[2] = 0x20;
    mock_x20.push_feature_response(x20_resp.clone());
    mock_x20.push_feature_response(x20_resp);
    let mut x20 = evga_usb::EVGAMouseController::open(
        Box::new(mock_x20.clone()),
        0x00,
        "EVGA X20",
        "HID: x20".into(),
        "".into(),
    )
    .unwrap();
    x20.state_mut().colors[0] = RgbColor::from_rgb(0xFF, 0x00, 0x00);
    x20.device_update_leds().unwrap();
    assert!(!mock_x20.writes().is_empty() || !mock_x20.feature_reports_sent().is_empty());

    let mock_x12 = MockHidTransport::new();
    let mut x12 = evga_usb::EVGAX12Controller::open(
        Box::new(mock_x12.clone()),
        "EVGA X12",
        "HID: x12".into(),
        "".into(),
    )
    .unwrap();
    assert_eq!(x12.state().zones.len(), 3);
    x12.state_mut().colors[0] = RgbColor::from_rgb(0x00, 0xFF, 0x00);
    x12.device_update_leds().unwrap();
    assert!(!mock_x12.writes().is_empty() || !mock_x12.feature_reports_sent().is_empty());
}

#[test]
fn test_12_gamesir() {
    let mock = MockHidTransport::new();
    let mut ctrl =
        gamesir::GameSirController::open(Box::new(mock.clone()), "HID: gs".into(), "".into())
            .unwrap();
    assert_eq!(ctrl.state().device_type, DeviceType::Gamepad);
    ctrl.state_mut().colors[0] = RgbColor::from_rgb(0x11, 0x22, 0x33);
    ctrl.device_update_leds().unwrap();
    let writes = mock.writes();
    assert_eq!(writes.len(), 1);
    assert_eq!(&writes[0][0..9], &[0x00, 0x05, 0x08, 0x0A, 0x01, 0x03, 0x11, 0x22, 0x33]);
}

#[test]
fn test_13_holtek() {
    let mock_a070 = MockHidTransport::new();
    let mut a070 = holtek::HoltekA070Controller::open(
        Box::new(mock_a070.clone()),
        "Holtek Mouse",
        "HID: a070".into(),
        "".into(),
    )
    .unwrap();
    a070.state_mut().colors[0] = RgbColor::from_rgb(0xAA, 0xBB, 0xCC);
    a070.device_update_leds().unwrap();
    assert!(!mock_a070.feature_reports_sent().is_empty() || !mock_a070.writes().is_empty());

    let mock_a1fa = MockHidTransport::new();
    let mut a1fa = holtek::HoltekA1FAController::open(
        Box::new(mock_a1fa.clone()),
        "Holtek Mousemat",
        "HID: a1fa".into(),
        "".into(),
    )
    .unwrap();
    assert_eq!(a1fa.state().device_type, DeviceType::Mousemat);
    a1fa.state_mut().colors[0] = RgbColor::from_rgb(0x11, 0x22, 0x33);
    a1fa.device_update_leds().unwrap();
    assert!(!mock_a1fa.feature_reports_sent().is_empty() || !mock_a1fa.writes().is_empty());
}

#[test]
fn test_14_instant_mouse() {
    assert_eq!(instant_mouse::INSTANT_MOUSE_SPECS.len(), 4);
    let mock = MockHidTransport::new();
    let mut ctrl = instant_mouse::InstantMouseController::open(
        Box::new(mock.clone()),
        instant_mouse::ADVANCED_GTA_250_PID,
        "Instant Mouse",
        "HID: im".into(),
        "".into(),
    )
    .unwrap();
    ctrl.state_mut().colors[0] = RgbColor::from_rgb(0xDE, 0xAD, 0xBE);
    ctrl.device_update_leds().unwrap();
    assert!(!mock.feature_reports_sent().is_empty() || !mock.writes().is_empty());
}

#[test]
fn test_15_klipsch_lumina() {
    let mock = MockHidTransport::new();
    let mock_la = MockHidTransport::new();
    let mut state_pkt = vec![0u8; 257];
    state_pkt[1] = 0xA5;
    state_pkt[2] = 0x5A;
    state_pkt[3] = 0x70;
    state_pkt[13] = 0x07; // Direct
    state_pkt[14..21].copy_from_slice(b"KL12345");
    state_pkt[35..40].copy_from_slice(b"1.0.2");
    state_pkt[50] = 80;
    mock.push_read_response(state_pkt);

    let mut ctrl = klipsch_lumina::KlipschLuminaController::open(
        Box::new(mock.clone()),
        Some(Box::new(mock_la.clone())),
        "HID: klipsch".into(),
    )
    .unwrap();
    assert_eq!(ctrl.state().device_type, DeviceType::Speaker);
    assert_eq!(ctrl.state().zones.len(), 2);
    assert_eq!(ctrl.state().leds.len(), 12);
    assert_eq!(ctrl.state().serial, "KL12345");
    assert_eq!(ctrl.state().version, "1.0.2");
    assert_eq!(ctrl.state().modes[0].brightness, 80);

    ctrl.state_mut().colors[0] = RgbColor::from_rgb(0xFF, 0x10, 0x20);
    ctrl.device_update_leds().unwrap();
    assert_eq!(mock_la.feature_reports_sent(), vec![vec![0x06, 0x01]]);

    let writes = mock.writes();
    assert_eq!(writes.len(), 2); // 1 state query + 1 direct frame
    let frame = &writes[1];
    assert_eq!(&frame[1..7], &[0xA5, 0x5A, 0x70, 0x11, 36 + 7, 0x00]);
    assert_eq!(&frame[7..10], &[0xFF, 0x10, 0x20]);
    let frame_sum: u8 = frame[1..43].iter().fold(0u8, |a, &b| a.wrapping_add(b));
    assert_eq!(frame[43], 0u8.wrapping_sub(frame_sum));

    // Mode preset Aurora Cool
    ctrl.state_mut().active_mode = 4;
    ctrl.device_update_mode().unwrap();
    assert_eq!(mock.writes().len(), 5);
}

#[test]
fn test_16_laview_glorious_model_i() {
    let mock = MockHidTransport::new();
    let mut ctrl = laview_tech::LaviewController::open(
        Box::new(mock.clone()),
        "Glorious Model I",
        "HID: laview".into(),
        "".into(),
    )
    .unwrap();
    assert_eq!(ctrl.state().device_type, DeviceType::Mouse);
    ctrl.state_mut().colors[0] = RgbColor::from_rgb(0x11, 0x22, 0x33);
    ctrl.device_update_leds().unwrap();

    let feats = mock.feature_reports_sent();
    assert_eq!(feats.len(), 1);
    assert_eq!(feats[0].len(), 64);
    assert_eq!(feats[0][0], 0xA1);
    assert_eq!(feats[0][1], 0x0C);
    assert_eq!(feats[0][16], 0x01);
    assert_eq!(&feats[0][17..20], &[0x11, 0x22, 0x33]);

    ctrl.state_mut().active_mode = 7; // Rainbow Wave uses palette
    ctrl.device_update_mode().unwrap();
    let feats = mock.feature_reports_sent();
    assert_eq!(feats[1][16], 0x10);
    assert_eq!(&feats[1][17..20], &[0xFF, 0x00, 0x00]);
}

#[test]
fn test_17_lego_toypad() {
    let mock = MockHidTransport::new();
    let mut ctrl = lego_toypad::LegoToypadController::open(
        Box::new(mock.clone()),
        "Lego Dimensions Toypad Base",
        "HID: lego".into(),
        "".into(),
    )
    .unwrap();
    assert_eq!(ctrl.state().zones.len(), 3);
    assert_eq!(ctrl.state().zones[1].start_idx, 1);
    assert_eq!(mock.writes().len(), 1);
    assert_eq!(&mock.writes()[0][1..5], &[0x55, 0x0F, 0xB0, 0x01]);

    ctrl.state_mut().colors[1] = RgbColor::from_rgb(0xAA, 0x55, 0x00);
    ctrl.device_update_zone_leds(1).unwrap();
    let writes = mock.writes();
    assert_eq!(writes.len(), 2);
    assert_eq!(&writes[1][1..9], &[0x55, 0x06, 0xC0, 0x02, 2, 0xAA, 0x55, 0x00]);
    let expected_sum = writes[1][1..9].iter().fold(0u8, |a, &b| a.wrapping_add(b));
    assert_eq!(writes[1][9], expected_sum);
}

#[test]
fn test_18_lexip_mouse() {
    let mock = MockHidTransport::new();
    let mut ctrl = lexip_mouse::LexipMouseController::open(
        Box::new(mock.clone()),
        "Np93 ALPHA - Gaming Mouse",
        "HID: lexip".into(),
        "".into(),
    )
    .unwrap();
    ctrl.state_mut().colors[0] = RgbColor::from_rgb(0xFE, 0xDC, 0xBA);
    ctrl.device_update_leds().unwrap();
    let writes = mock.writes();
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].len(), 64);
    assert_eq!(&writes[0][1..9], &[0x24, 0x01, 0xFE, 0xDC, 0xBA, 0x00, 0x64, 0x80]);
}

#[test]
fn test_19_light_salt_keyboard_and_keypad() {
    // Open via manufacturer/product + HID queries -> Keyboard
    let mock_kb = MockHidTransport::new();
    let mut model_resp = vec![0u8; 32];
    model_resp[3..9].copy_from_slice(b"LS-K1\0");
    let mut cls_resp = vec![0u8; 32];
    let payload = b"Light&Salt_keyboard1\0v1.2\0";
    cls_resp[..payload.len()].copy_from_slice(payload);
    mock_kb.push_read_response(model_resp);
    mock_kb.push_read_response(cls_resp);

    let mut kb = light_salt::LightSaltController::open(
        Box::new(mock_kb.clone()),
        "Light&Salt Tech",
        "Light&Salt Keyboard",
        "HID: ls".into(),
        "S1".into(),
    )
    .unwrap();
    assert_eq!(kb.state().device_type, DeviceType::Keyboard);
    assert_eq!(kb.state().leds.len(), 84); // 83 keys + Color Filter
    assert_eq!(kb.state().colors[83], RgbColor::from_rgb(0xFF, 0xFF, 0xFF));
    mock_kb.clear();

    kb.state_mut().colors[0] = RgbColor::from_rgb(0x40, 0x80, 0xC0);
    kb.device_update_leds().unwrap();
    let writes = mock_kb.writes();
    // 1 filter + 4*9=36 rows + 1 apply = 38 writes
    assert_eq!(writes.len(), 38);
    assert_eq!(&writes[0][1..6], &[0xFE, 0x04, 0xFF, 0xFF, 0xFF]);
    assert_eq!(&writes[1][1..6], &[0x03, 0x01, 0x40, 0x80, 0xC0]);
    assert_eq!(&writes[37][1..7], &[0xFE, 0x01, 0x03, 0x04, 0x05, 0x06]);

    // Keypad variant
    let mock_kp = MockHidTransport::new();
    let mut kp = light_salt::LightSaltController::from_kind(
        Box::new(mock_kp.clone()),
        light_salt::LightSaltKind::Keypad,
        "LS-P1".into(),
        "v1.0".into(),
        "HID: lskp".into(),
        "".into(),
    );
    assert_eq!(kp.state().device_type, DeviceType::Keypad);
    assert_eq!(kp.state().leds.len(), 19); // 18 keys + Color Filter
    kp.device_save_mode().unwrap();
    // 1 filter + 5 rows + 1 apply + 1 save = 8
    assert_eq!(mock_kp.writes().len(), 8);
    assert_eq!(&mock_kp.writes()[7][1..4], &[0xFE, 0xF0, 0x03]);
}

#[test]
fn test_20_luxafor() {
    let mock = MockHidTransport::new();
    let mut ctrl = luxafor::LuxaforController::open(
        Box::new(mock.clone()),
        "Luxafor Flag",
        "HID: lux".into(),
        "".into(),
    )
    .unwrap();
    assert_eq!(ctrl.state().zones.len(), 2);
    assert_eq!(ctrl.state().leds.len(), 6);
    ctrl.state_mut().colors[2] = RgbColor::from_rgb(0x10, 0x20, 0x30);
    ctrl.device_update_single_led(2).unwrap();
    assert_eq!(
        mock.writes()[0],
        vec![0x00, 0x01, 3, 0x10, 0x20, 0x30, 100, 0x00, 0x00]
    );
    ctrl.state_mut().active_mode = 5; // Police (0x0506)
    ctrl.device_update_mode().unwrap();
    assert_eq!(mock.writes()[1], vec![0x00, 0x06, 0x05, 255, 0, 0, 0, 0, 0]);
}

#[test]
fn test_21_mad_catz_cyborg() {
    let mock = MockHidTransport::new();
    let mut ctrl = mad_catz_cyborg::MadCatzCyborgController::open(
        Box::new(mock.clone()),
        "MadCatz Cyborg Gaming Light",
        "HID: mc".into(),
        "".into(),
    )
    .unwrap();
    ctrl.state_mut().colors[0] = RgbColor::from_rgb(0xFF, 0x22, 0x44);
    ctrl.state_mut().modes[0].brightness = 75;
    ctrl.device_update_leds().unwrap();
    let feats = mock.feature_reports_sent();
    assert_eq!(feats.len(), 3);
    assert_eq!(feats[0], vec![0xA1, 0x00]);
    assert_eq!(feats[1], vec![0xA2, 0x00, 0xFF, 0x22, 0x44, 0, 0, 0, 0]);
    assert_eq!(feats[2], vec![0xA6, 0x00, 75]);
}

#[test]
fn test_22_n5312a() {
    let mock = MockHidTransport::new();
    let mut ctrl = n5312a::N5312AController::open(
        Box::new(mock.clone()),
        "N5312A USB Optical Mouse",
        "HID: n5312a".into(),
        "".into(),
    )
    .unwrap();
    ctrl.state_mut().colors[0] = RgbColor::from_rgb(0x11, 0x22, 0x33);
    ctrl.state_mut().active_mode = 1; // Breathing
    ctrl.device_update_mode().unwrap();
    let feats = mock.feature_reports_sent();
    assert_eq!(feats.len(), 3);
    assert_eq!(feats[0], vec![0x07, 0xA0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(feats[1], vec![0x07, 0x0B, 0x01, 0xFF, 0x00, 0x00, 0, 0]);
    assert_eq!(feats[2], vec![0x07, 0x0A, 0x00, 0x01, 0x01, 0x01, 5, 0x64]);
}

#[test]
fn test_23_oks_optical_and_kb87() {
    let mock = MockHidTransport::new();
    let mut opt = oks::OksKeyboardController::open(
        Box::new(mock.clone()),
        "OKS Optical Axis RGB",
        "HID: oks".into(),
        "A123".into(),
    )
    .unwrap();
    assert_eq!(opt.state().leds.len(), 126);
    assert_eq!(mock.writes().len(), 1); // init
    opt.state_mut().colors[0] = RgbColor::from_rgb(0x12, 0x34, 0x56);
    opt.device_update_leds().unwrap();
    let writes = mock.writes();
    assert_eq!(writes.len(), 10); // 1 init + 9 * 14 LED chunks
    assert_eq!(writes[1].len(), 65);
    assert_eq!(writes[1][0], 0x04);
    assert_eq!(writes[1][1], 0x5C);
    assert_eq!(writes[1][3], 0x17);
    assert_eq!(&writes[1][5..9], &[0x00, 0x12, 0x34, 0x56]);

    let mock_87 = MockHidTransport::new();
    let kb87 = oks::OksKeyboardController::open(
        Box::new(mock_87),
        "OKS KB87",
        "HID: oks87".into(),
        "B999".into(),
    )
    .unwrap();
    assert_eq!(kb87.state().leds.len(), 102);
    assert_eq!(kb87.state().zones[0].matrix_map.as_ref().unwrap().width, 17);
}

#[test]
fn test_24_patriot_viper_v550() {
    let mock = MockHidTransport::new();
    let mut ctrl = patriot_viper::PatriotViperMouseController::open(
        Box::new(mock.clone()),
        "Patriot Viper V550",
        "HID: pv".into(),
        "".into(),
    )
    .unwrap();
    assert_eq!(ctrl.state().zones.len(), 3);
    assert_eq!(ctrl.state().leds.len(), 7);
    ctrl.state_mut().colors[3] = RgbColor::from_rgb(0xAA, 0xBB, 0xCC);
    ctrl.device_update_leds().unwrap();
    let feats = mock.feature_reports_sent();
    assert_eq!(feats.len(), 8); // 1 init + 7 LED reports
    assert_eq!(&feats[4][0..7], &[0x01, 0x13, 3, 0xFF, 0xAA, 0xBB, 0xCC]);
    let xor_val = feats[4][..63].iter().fold(0u8, |a, &b| a ^ b);
    let expected_csum = if xor_val % 2 == 0 {
        xor_val.wrapping_add(1)
    } else {
        xor_val.wrapping_sub(1)
    };
    assert_eq!(feats[4][63], expected_csum);
}

#[test]
fn test_25_redragon_mice() {
    assert_eq!(redragon::REDRAGON_SPECS.len(), 12);
    let mock = MockHidTransport::new();
    let mut ctrl = redragon::RedragonMouseController::open(
        Box::new(mock.clone()),
        "Redragon M711",
        "HID: rd".into(),
        "".into(),
    )
    .unwrap();
    assert_eq!(mock.feature_reports_sent().len(), 2);
    ctrl.state_mut().colors[0] = RgbColor::from_rgb(0x10, 0x20, 0x30);
    ctrl.state_mut().active_mode = 2;
    ctrl.state_mut().modes[2].color_mode = ModeColorMode::Random;
    ctrl.device_update_mode().unwrap();
    let feats = mock.feature_reports_sent();
    assert_eq!(feats.len(), 4);
    assert_eq!(&feats[2][0..5], &[0x02, 0xF3, 0x49, 0x04, 6]);
    assert_eq!(&feats[2][8..14], &[0x10, 0x20, 0x30, 0x01, 0x00, 0x01]);
    assert_eq!(&feats[3][0..4], &[0x02, 0xF1, 0x02, 0x04]);
}

#[test]
fn test_26_sayo_device() {
    let mock = MockHidTransport::new();
    let mut ctrl = sayo_device::SayoDeviceController::open(
        Box::new(mock.clone()),
        "SayoDevice E1",
        "HID: sayo".into(),
        "".into(),
    )
    .unwrap();
    ctrl.state_mut().colors[0] = RgbColor::from_rgb(0xFE, 0x7F, 0x01);
    ctrl.device_save_mode().unwrap();
    let writes = mock.writes();
    assert_eq!(writes.len(), 2);
    assert_eq!(&writes[0][0..2], &[0x21, 0x12]);
    assert_eq!(&writes[0][28..31], &[0xFE, 0x7F, 0x01]);
    assert_eq!(&writes[1][4..10], &[0x06, 0x00, 0x0D, 0x00, 0x96, 0x72]);
}

#[test]
fn test_27_skydimo_hid() {
    let mock = MockHidTransport::new();
    let mut ctrl = skydimo_hid::SkydimoHidController::open(
        Box::new(mock.clone()),
        "Skydimo SK0902",
        "HID: sk".into(),
        "".into(),
    )
    .unwrap();
    assert_eq!(ctrl.state().device_type, DeviceType::HeadsetStand);
    assert_eq!(ctrl.state().leds.len(), 49);
    ctrl.state_mut().colors[0] = RgbColor::from_rgb(0x11, 0x22, 0x33);
    ctrl.device_update_leds().unwrap();
    let writes = mock.writes();
    assert_eq!(writes.len(), 4); // 3 data chunks (0, 20, 40) + 1 end packet
    assert_eq!(&writes[0][0..6], &[0x01, 0, 0x00, 0x22, 0x11, 0x33]); // GRB
    assert_eq!(writes[0][63], skydimo_hid::calculate_crc8(&writes[0][..63]));
    assert_eq!(writes[1][1], 20);
    assert_eq!(writes[2][1], 40);
    assert_eq!(&writes[3][0..4], &[0x01, 0xFF, 0xFF, 49]);
    assert_eq!(writes[3][60], 0x1E);
}

#[test]
fn test_28_sony_gamepads_usb_and_bt() {
    // DS4 USB
    let mock_ds4 = MockHidTransport::new();
    let mut ds4 = sony_gamepad::SonyDS4Controller::open(
        Box::new(mock_ds4.clone()),
        "Sony DualShock 4",
        "HID: ds4".into(),
        "".into(),
    )
    .unwrap();
    assert!(!ds4.is_bluetooth());
    ds4.state_mut().colors[0] = RgbColor::from_rgb(0x01, 0x02, 0x03);
    ds4.device_update_leds().unwrap();
    assert_eq!(
        mock_ds4.writes()[0],
        vec![0x05, 0x07, 0, 0, 0, 0, 0x01, 0x02, 0x03, 0, 0]
    );

    // DS4 BT
    let mock_ds4_bt = MockHidTransport::new();
    mock_ds4_bt.push_read_response(vec![17u8; 64]);
    let mut ds4_bt = sony_gamepad::SonyDS4Controller::open(
        Box::new(mock_ds4_bt.clone()),
        "Sony DualShock 4",
        "HID: ds4bt".into(),
        "".into(),
    )
    .unwrap();
    assert!(ds4_bt.is_bluetooth());
    ds4_bt.state_mut().colors[0] = RgbColor::from_rgb(0xAA, 0xBB, 0xCC);
    ds4_bt.device_update_leds().unwrap();
    let w = &mock_ds4_bt.writes()[0];
    assert_eq!(w.len(), 78);
    assert_eq!(&w[0..8], &[0x11, 0xC0, 0x00, 0x07, 0x00, 0x00, 0x00, 0x00]);
    assert_eq!(&w[8..11], &[0xAA, 0xBB, 0xCC]);

    // DualSense USB
    let mock_ds = MockHidTransport::new();
    let mut ds = sony_gamepad::SonyDualSenseController::open(
        Box::new(mock_ds.clone()),
        "Sony DualSense",
        "HID: ds".into(),
        "".into(),
        false,
    )
    .unwrap();
    assert_eq!(ds.state().zones.len(), 2);
    assert_eq!(ds.state().leds.len(), 6);
    ds.state_mut().colors[0] = RgbColor::from_rgb(0x10, 0x20, 0x30);
    ds.state_mut().colors[1] = RgbColor::from_rgb(0xFF, 0xFF, 0xFF);
    ds.state_mut().colors[3] = RgbColor::from_rgb(0xFF, 0xFF, 0xFF);
    ds.device_update_leds().unwrap();
    let w = &mock_ds.writes()[0];
    assert_eq!(w.len(), 48);
    assert_eq!(w[44], 0x20 | 0b00101);
    assert_eq!(&w[45..48], &[0x10, 0x20, 0x30]);

    // DualSense BT
    let mock_ds_bt = MockHidTransport::new();
    let mut ds_bt = sony_gamepad::SonyDualSenseController::open(
        Box::new(mock_ds_bt.clone()),
        "Sony DualSense Edge",
        "HID: dsbt".into(),
        "".into(),
        true,
    )
    .unwrap();
    ds_bt.state_mut().colors[0] = RgbColor::from_rgb(0x40, 0x50, 0x60);
    ds_bt.device_update_leds().unwrap();
    let w = &mock_ds_bt.writes()[0];
    assert_eq!(w.len(), 78);
    assert_eq!(w[0], 0x31);
    assert_eq!(&w[46..49], &[0x40, 0x50, 0x60]);
}

#[test]
fn test_29_stream_deck_mk2() {
    let mock = MockHidTransport::new();
    let mut ctrl = stream_deck::ElgatoStreamDeckController::open(
        Box::new(mock.clone()),
        "Elgato Stream Deck MK.2",
        "HID: sd".into(),
        "".into(),
    )
    .unwrap();
    assert_eq!(ctrl.state().leds.len(), 15);
    ctrl.state_mut().colors[4] = RgbColor::from_rgb(0xFF, 0x00, 0x80);
    ctrl.device_update_single_led(4).unwrap();
    let writes = mock.writes();
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].len(), 1024);
    assert_eq!(&writes[0][0..4], &[0x02, 0x07, 4, 0x01]);
    let jpeg_len = u16::from_le_bytes([writes[0][4], writes[0][5]]) as usize;
    assert!(jpeg_len > 100);
    assert_eq!(&writes[0][8..10], &[0xFF, 0xD8]); // JPEG SOI
    assert_eq!(&writes[0][8 + jpeg_len - 2..8 + jpeg_len], &[0xFF, 0xD9]); // JPEG EOI
}

#[test]
fn test_30_tecknet() {
    let mock = MockHidTransport::new();
    let mut ctrl = tecknet::TecknetController::open(
        Box::new(mock.clone()),
        "Tecknet M008",
        "HID: tn".into(),
        "".into(),
    )
    .unwrap();
    ctrl.state_mut().colors[0] = RgbColor::from_rgb(0x10, 0x20, 0x30);
    ctrl.device_update_leds().unwrap();
    let feats = mock.feature_reports_sent();
    assert_eq!(&feats[0][0..7], &[0x02, 0x04, 239, 223, 207, 255, 0]);
    ctrl.state_mut().active_mode = 1; // Off
    ctrl.device_update_mode().unwrap();
    assert_eq!(mock.feature_reports_sent()[1][5], 0);
}

#[test]
fn test_31_thingm_blink1() {
    let mock = MockHidTransport::new();
    let mut ctrl =
        thingm::BlinkController::open(Box::new(mock.clone()), "HID: tm".into(), "".into()).unwrap();
    assert_eq!(ctrl.state().active_mode, 1); // Direct
    ctrl.state_mut().colors[0] = RgbColor::from_rgb(0xAA, 0xBB, 0xCC);
    ctrl.state_mut().colors[1] = RgbColor::from_rgb(0x11, 0x22, 0x33);
    ctrl.device_update_leds().unwrap();
    let feats = mock.feature_reports_sent();
    assert_eq!(feats[0], vec![0x01, 0x63, 0xAA, 0xBB, 0xCC, 0, 0, 1, 0]);
    assert_eq!(feats[1], vec![0x01, 0x63, 0x11, 0x22, 0x33, 0, 0, 2, 0]);
}

#[test]
fn test_32_trust_gxt_114_and_180() {
    let mock_114 = MockHidTransport::new();
    mock_114.push_feature_response(vec![0x04; 154]);
    let mut g114 = trust::TrustGXT114Controller::open(
        Box::new(mock_114.clone()),
        "Trust GXT 114",
        "HID: t114".into(),
        "".into(),
    )
    .unwrap();
    g114.state_mut().colors[0] = RgbColor::from_rgb(0x12, 0x34, 0x56);
    g114.device_update_leds().unwrap();
    let feats = mock_114.feature_reports_sent();
    assert_eq!(feats[0].len(), 154);
    assert_eq!(feats[0][93], 0x28);
    assert_eq!(&feats[0][103..106], &[0x12, 0x34, 0x56]);
    assert_eq!(&feats[0][148..154], b"X01010");

    let mock_180 = MockHidTransport::new();
    let mut g180 = trust::TrustGXT180Controller::open(
        Box::new(mock_180.clone()),
        "Trust GXT 180",
        "HID: t180".into(),
        "".into(),
    )
    .unwrap();
    g180.state_mut().colors[0] = RgbColor::from_rgb(0x99, 0x88, 0x77);
    g180.device_update_leds().unwrap();
    let feats180 = mock_180.feature_reports_sent();
    assert_eq!(feats180[0].len(), 64);
    assert_eq!(&feats180[0][0..5], &[0x03, 0x06, 0xBB, 0xAA, 0x2A]);
    assert_eq!(&feats180[0][8..12], &[0x99, 0x88, 0x77, 1]);
}

#[test]
fn test_33_turtle_beach_kp7() {
    let mock = MockHidTransport::new();
    let mut ctrl = turtle_beach_kp7::TurtleBeachKP7Controller::open_with_keepalive(
        Box::new(mock.clone()),
        "HID: kp7".into(),
        "".into(),
        false,
    )
    .unwrap();
    assert_eq!(ctrl.state().device_type, DeviceType::Keypad);
    assert_eq!(ctrl.state().zones.len(), 3);
    assert_eq!(ctrl.state().leds.len(), 33);
    assert_eq!(mock.feature_reports_sent(), vec![vec![14, 0, 1, 0, 0]]);

    // Logical LED 28 maps to hardware slot 0 in KP7_LED_ORDER
    ctrl.state_mut().colors[28] = RgbColor::from_rgb(0xAB, 0xCD, 0xEF);
    ctrl.device_update_leds().unwrap();
    let writes = mock.writes();
    assert_eq!(writes.len(), 2);
    assert_eq!(&writes[0][0..5], &[0xEF, 0x00, 0xAB, 0xCD, 0xEF]);
    assert_eq!(&writes[1][0..2], &[0xEF, 0x01]);

    // Also test keepalive start + clean Drop join
    let mock_ka = MockHidTransport::new();
    let kp7_ka =
        turtle_beach_kp7::TurtleBeachKP7Controller::open(Box::new(mock_ka), "HID: ka".into(), "".into())
            .unwrap();
    drop(kp7_ka);
}

#[test]
fn test_34_wushi_l50_jsaux_dock() {
    let mock = MockHidTransport::new();
    let mut ctrl = wushi::WushiL50UsbController::open(
        Box::new(mock.clone()),
        "JSAUX RGB Docking Station",
        "HID: wushi".into(),
        "".into(),
    )
    .unwrap();
    assert_eq!(ctrl.state().leds.len(), 4);
    ctrl.state_mut().colors[0] = RgbColor::from_rgb(0x11, 0x22, 0x33);
    ctrl.device_update_leds().unwrap();
    ctrl.state_mut().active_mode = 2; // Rainbow Wave
    ctrl.state_mut().modes[2].direction = ModeDirection::Right;
    ctrl.device_update_mode().unwrap();

    let feats = mock.feature_reports_sent();
    assert_eq!(feats.len(), 2);
    assert_eq!(feats[0].len(), 65);
    #[cfg(not(target_os = "windows"))]
    {
        assert_eq!(&feats[0][0..7], &[0x16, 1, 0, 2, 0x11, 0x22, 0x33]);
        assert_eq!(&feats[1][17..19], &[0, 1]);
    }
}

#[test]
fn regression_ds4_bluetooth_color_offsets_8_to_10() {
    let mock = MockHidTransport::new();
    mock.push_read_response(vec![17u8; 64]);
    let mut ds4 = sony_gamepad::SonyDS4Controller::open(
        Box::new(mock.clone()),
        "Sony DualShock 4",
        "HID: ds4bt".into(),
        "".into(),
    )
    .unwrap();
    ds4.state_mut().colors[0] = RgbColor::from_rgb(0xAA, 0xBB, 0xCC);
    ds4.device_update_leds().unwrap();
    let w = &mock.writes()[0];
    assert_eq!(&w[0..8], &[0x11, 0xC0, 0x00, 0x07, 0x00, 0x00, 0x00, 0x00]);
    assert_eq!(&w[8..11], &[0xAA, 0xBB, 0xCC]);
    let mut crc_in = [0u8; 75];
    crc_in[0] = 0xA2;
    crc_in[1..75].copy_from_slice(&w[..74]);
    assert_eq!(&w[74..78], &common::crc32_ieee(&crc_in).to_le_bytes());
}

#[test]
fn regression_lego_toypad_fade_and_flash_include_zone_id() {
    let mock = MockHidTransport::new();
    let mut ctrl = lego_toypad::LegoToypadController::open(
        Box::new(mock.clone()),
        "Lego Dimensions Toypad Base",
        "HID: lego".into(),
        "".into(),
    )
    .unwrap();
    ctrl.state_mut().colors[1] = RgbColor::from_rgb(0x11, 0x22, 0x33);
    ctrl.state_mut().colors[2] = RgbColor::from_rgb(0x44, 0x55, 0x66);

    // Mode 1 = Flash (0xC3)
    ctrl.state_mut().active_mode = 1;
    ctrl.state_mut().modes[1].speed = 42;
    ctrl.device_update_zone_leds(1).unwrap();

    // Mode 2 = Fade (0xC2)
    ctrl.state_mut().active_mode = 2;
    ctrl.state_mut().modes[2].speed = 77;
    ctrl.device_update_zone_leds(2).unwrap();

    let writes = mock.writes();
    assert_eq!(writes.len(), 3); // 1 activation + Flash + Fade

    let flash = &writes[1];
    assert_eq!(
        &flash[1..12],
        &[0x55, 0x09, 0xC3, 0x1F, 2, 42, 42, 10, 0x11, 0x22, 0x33]
    );
    assert_eq!(
        flash[12],
        flash[1..12].iter().fold(0u8, |a, &b| a.wrapping_add(b))
    );

    let fade = &writes[2];
    assert_eq!(
        &fade[1..11],
        &[0x55, 0x08, 0xC2, 0x0F, 3, 77, 10, 0x44, 0x55, 0x66]
    );
    assert_eq!(
        fade[11],
        fade[1..11].iter().fold(0u8, |a, &b| a.wrapping_add(b))
    );
}

#[test]
fn regression_klipsch_lumina_skips_when_no_state_report() {
    let mock = MockHidTransport::new();
    let res = klipsch_lumina::KlipschLuminaController::open(
        Box::new(mock.clone()),
        None,
        "HID: klipsch_missing".into(),
    );
    assert!(res.is_err());
    // State query was sent before returning Err
    assert_eq!(mock.writes().len(), 1);
}

fn glorious_o3_reply(cmd: u8, data: &[u8]) -> Vec<u8> {
    let mut r = vec![0u8; 64];
    r[0] = 0x03;
    r[1] = 0xBB;
    r[2] = cmd;
    r[3] = data.len() as u8;
    r[4..4 + data.len()].copy_from_slice(data);
    r
}

fn glorious_o3_open(mock: &MockHidTransport, wired: bool) -> glorious_o3::GloriousO3Controller {
    mock.push_feature_response(glorious_o3_reply(0x99, b"MOUSE_O3_WIRELESS"));
    mock.push_feature_response(glorious_o3_reply(0x80, &[1, 3, 3]));
    mock.push_feature_response(glorious_o3_reply(0x94, &[0x01, 100, 50, 0, 35, 0x08, 0, 0, 0, 0]));
    glorious_o3::GloriousO3Controller::open_with_delay(
        Box::new(mock.clone()),
        "Glorious Model O 3 Wireless",
        "HID: o3".into(),
        "".into(),
        wired,
        std::time::Duration::ZERO,
    )
    .unwrap()
}

#[test]
fn test_35_glorious_o3_reads_state_and_writes_lighting() {
    let mock = MockHidTransport::new();
    let mut ctrl = glorious_o3_open(&mock, false);
    assert_eq!(ctrl.state().device_type, DeviceType::Mouse);
    assert_eq!(ctrl.state().version, "1.3.3");
    assert_eq!(ctrl.state().modes[ctrl.state().active_mode].name, "Glorious Mode");
    assert_eq!(ctrl.state().modes[ctrl.state().active_mode].brightness, 50);
    assert_eq!(ctrl.state().modes[ctrl.state().active_mode].speed, 35);
    let queries = mock.feature_reports_sent();
    assert_eq!(&queries[0][..5], &[0x03, 0xBB, 0x99, 0x01, 0x01]);
    assert_eq!(&queries[2][..3], &[0x03, 0xBB, 0x94]);
    mock.clear();

    // Nothing changed: no write.
    ctrl.device_update_mode().unwrap();
    assert!(mock.feature_reports_sent().is_empty());

    // Static red at wireless brightness 80; the wired brightness byte is left alone.
    let idx = ctrl.state().find_mode_index("Static").unwrap();
    ctrl.state_mut().active_mode = idx;
    ctrl.state_mut().modes[idx].brightness = 80;
    ctrl.state_mut().colors[0] = RgbColor::from_rgb(0xFF, 0x00, 0x00);
    ctrl.device_update_mode().unwrap();
    let sent = mock.feature_reports_sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].len(), 64);
    assert_eq!(
        &sent[0][..14],
        &[0x03, 0xBB, 0x14, 0x0A, 0x05, 100, 80, 0, 35, 0x08, 0x01, 0xFF, 0x00, 0x00]
    );
    mock.clear();

    // A colour change writes once; the same colour again, and one that follows too fast, don't.
    ctrl.state_mut().colors[0] = RgbColor::from_rgb(0x00, 0xFF, 0x00);
    ctrl.device_update_leds().unwrap();
    ctrl.device_update_leds().unwrap();
    ctrl.state_mut().colors[0] = RgbColor::from_rgb(0x00, 0x00, 0xFF);
    ctrl.device_update_leds().unwrap();
    let sent = mock.feature_reports_sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(&sent[0][10..14], &[0x01, 0x00, 0xFF, 0x00]);
    mock.clear();

    // A mode without a colour clears the colour bytes.
    let idx = ctrl.state().find_mode_index("Wave").unwrap();
    ctrl.state_mut().active_mode = idx;
    ctrl.device_update_mode().unwrap();
    let sent = mock.feature_reports_sent();
    assert_eq!(&sent[0][4..14], &[0x0A, 100, 50, 0, 35, 0x08, 0, 0, 0, 0]);
}

#[test]
fn test_35_glorious_o3_wired_brightness_and_other_models() {
    let mock = MockHidTransport::new();
    let mut ctrl = glorious_o3_open(&mock, true);
    assert_eq!(ctrl.state().modes[ctrl.state().active_mode].brightness, 100);
    mock.clear();
    let idx = ctrl.state().active_mode;
    ctrl.state_mut().modes[idx].brightness = 30;
    ctrl.device_update_mode().unwrap();
    assert_eq!(&mock.feature_reports_sent()[0][4..7], &[0x01, 30, 50]);

    // Another mouse on the same receiver is refused.
    let mock = MockHidTransport::new();
    mock.push_feature_response(glorious_o3_reply(0x99, b"MOUSE_D3_WIRELESS"));
    assert!(
        glorious_o3::GloriousO3Controller::open_with_delay(
            Box::new(mock.clone()),
            "Glorious Model O 3 Wireless",
            "HID: o3".into(),
            "".into(),
            false,
            std::time::Duration::ZERO,
        )
        .is_err()
    );

    // A sleeping mouse (no replies) still opens, with the factory defaults.
    let mock = MockHidTransport::new();
    let ctrl = glorious_o3::GloriousO3Controller::open_with_delay(
        Box::new(mock.clone()),
        "Glorious Model O 3 Wireless",
        "HID: o3".into(),
        "".into(),
        false,
        std::time::Duration::ZERO,
    )
    .unwrap();
    assert_eq!(ctrl.state().modes[ctrl.state().active_mode].name, "Glorious Mode");
}
