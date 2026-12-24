pub mod a4tech;
pub mod acer_nitro;
pub mod aoc;
pub mod areson;
pub mod common;
pub mod cougar;
pub mod creative;
pub mod dream_cheeky;
pub mod edifier_halo;
pub mod evga_usb;
pub mod gamesir;
pub mod glorious_o3;
pub mod holtek;
pub mod instant_mouse;
pub mod key_names;
pub mod klipsch_lumina;
pub mod laview_tech;
pub mod lego_toypad;
pub mod lexip_mouse;
pub mod light_salt;
pub mod luxafor;
pub mod mad_catz_cyborg;
pub mod n5312a;
pub mod oks;
pub mod patriot_viper;
pub mod redragon;
pub mod sayo_device;
pub mod skydimo_hid;
pub mod sony_gamepad;
pub mod stream_deck;
pub mod tecknet;
pub mod thingm;
pub mod trust;
pub mod turtle_beach_kp7;
pub mod wushi;

#[cfg(test)]
mod tests;

use rustedcolor_core::ResourceManager;

use common::register_specs_udev;

pub fn register_detectors(rm: &ResourceManager) {
    // 1. A4Tech (Bloody B820R + Bloody Mice / MP 50RS)
    rm.register_hid_detector("Bloody B820R", Box::new(a4tech::detect_bloody_b820r));
    register_specs_udev(rm, "Bloody B820R", a4tech::BLOODY_B820R_SPECS);
    rm.register_hid_detector("Bloody Mouse", Box::new(a4tech::detect_bloody_mouse));
    register_specs_udev(rm, "Bloody Mouse", a4tech::BLOODY_MOUSE_SPECS);

    // 2. Acer Nitro HID Keyboard
    rm.register_hid_detector("Acer Nitro", Box::new(acer_nitro::detect_acer_nitro));
    register_specs_udev(rm, "Acer Nitro", acer_nitro::ACER_NITRO_SPECS);

    // 3, 4, 5. AOC Keyboard, Mouse, Mousemat
    rm.register_hid_detector("AOC Keyboard", Box::new(aoc::detect_aoc_keyboard));
    register_specs_udev(rm, "AOC Keyboard", aoc::AOC_KEYBOARD_SPECS);
    rm.register_hid_detector("AOC Mouse", Box::new(aoc::detect_aoc_mouse));
    register_specs_udev(rm, "AOC Mouse", aoc::AOC_MOUSE_SPECS);
    rm.register_hid_detector("AOC Mousemat", Box::new(aoc::detect_aoc_mousemat));
    register_specs_udev(rm, "AOC Mousemat", aoc::AOC_MOUSEMAT_SPECS);

    // 6. Areson
    rm.register_hid_detector("Areson", Box::new(areson::detect_areson));
    register_specs_udev(rm, "Areson", areson::ARESON_SPECS);

    // 7. Cougar (Keyboard + Revenger ST)
    rm.register_hid_detector("Cougar Keyboard", Box::new(cougar::detect_cougar_keyboard));
    register_specs_udev(rm, "Cougar Keyboard", cougar::COUGAR_KB_SPECS);
    rm.register_hid_detector("Cougar Revenger ST", Box::new(cougar::detect_cougar_mouse));
    register_specs_udev(rm, "Cougar Revenger ST", cougar::COUGAR_MOUSE_SPECS);

    // 8. Creative SoundBlasterX G6
    rm.register_hid_detector(
        "Creative SoundBlasterX G6",
        Box::new(creative::detect_creative_xg6),
    );
    register_specs_udev(rm, "Creative SoundBlasterX G6", creative::CREATIVE_XG6_SPECS);

    // 9. Dream Cheeky
    rm.register_hid_detector("Dream Cheeky", Box::new(dream_cheeky::detect_dream_cheeky));
    register_specs_udev(rm, "Dream Cheeky", dream_cheeky::DREAM_CHEEKY_SPECS);

    // 10. Edifier Halo
    rm.register_hid_detector("Edifier Halo", Box::new(edifier_halo::detect_edifier_halo));
    register_specs_udev(rm, "Edifier Halo", edifier_halo::EDIFIER_SPECS);

    // 11. EVGA USB (Z15, Z20, X20, X12)
    rm.register_hid_detector("EVGA USB Keyboard", Box::new(evga_usb::detect_evga_keyboard));
    register_specs_udev(rm, "EVGA USB Keyboard", evga_usb::EVGA_KB_SPECS);
    rm.register_hid_detector("EVGA X20", Box::new(evga_usb::detect_evga_x20));
    register_specs_udev(rm, "EVGA X20", evga_usb::EVGA_X20_SPECS);
    rm.register_hid_detector("EVGA X12", Box::new(evga_usb::detect_evga_x12));
    register_specs_udev(rm, "EVGA X12", evga_usb::EVGA_X12_SPECS);

    // 12. GameSir
    rm.register_hid_detector("GameSir", Box::new(gamesir::detect_gamesir));
    register_specs_udev(rm, "GameSir", gamesir::GAMESIR_SPECS);

    // 13. Holtek
    rm.register_hid_detector("Holtek A070", Box::new(holtek::detect_holtek_a070));
    register_specs_udev(rm, "Holtek A070", holtek::HOLTEK_A070_SPECS);
    rm.register_hid_detector("Holtek A1FA", Box::new(holtek::detect_holtek_a1fa));
    register_specs_udev(rm, "Holtek A1FA", holtek::HOLTEK_A1FA_SPECS);

    // 14. Instant Mouse
    rm.register_hid_detector("Instant Mouse", Box::new(instant_mouse::detect_instant_mouse));
    register_specs_udev(rm, "Instant Mouse", instant_mouse::INSTANT_MOUSE_SPECS);

    // 15. Klipsch Lumina
    rm.register_hid_detector(
        "Klipsch ProMedia Lumina",
        Box::new(klipsch_lumina::detect_klipsch_lumina),
    );
    register_specs_udev(
        rm,
        "Klipsch ProMedia Lumina",
        klipsch_lumina::KLIPSCH_LUMINA_SPECS,
    );

    // 16. Laview Technology (Glorious Model I)
    rm.register_hid_detector("Glorious Model I", Box::new(laview_tech::detect_laview));
    register_specs_udev(rm, "Glorious Model I", laview_tech::LAVIEW_SPECS);

    // 17. Lego Dimensions Toypad Base
    rm.register_hid_detector(
        "Lego Dimensions Toypad Base",
        Box::new(lego_toypad::detect_lego_toypad),
    );
    register_specs_udev(
        rm,
        "Lego Dimensions Toypad Base",
        lego_toypad::LEGO_TOYPAD_SPECS,
    );

    // 18. Lexip Mouse
    rm.register_hid_detector("Lexip Mouse", Box::new(lexip_mouse::detect_lexip_mouse));
    register_specs_udev(rm, "Lexip Mouse", lexip_mouse::LEXIP_SPECS);

    // 19. LightSalt
    rm.register_hid_detector("LightSalt", Box::new(light_salt::detect_light_salt));
    register_specs_udev(rm, "LightSalt", light_salt::LIGHTSALT_SPECS);

    // 20. Luxafor
    rm.register_hid_detector("Luxafor Flag", Box::new(luxafor::detect_luxafor));
    register_specs_udev(rm, "Luxafor Flag", luxafor::LUXAFOR_SPECS);

    // 21. MadCatz Cyborg
    rm.register_hid_detector(
        "MadCatz Cyborg Gaming Light",
        Box::new(mad_catz_cyborg::detect_mad_catz_cyborg),
    );
    register_specs_udev(
        rm,
        "MadCatz Cyborg Gaming Light",
        mad_catz_cyborg::MAD_CATZ_CYBORG_SPECS,
    );

    // 22. N5312A
    rm.register_hid_detector("N5312A Mouse", Box::new(n5312a::detect_n5312a));
    register_specs_udev(rm, "N5312A Mouse", n5312a::N5312A_SPECS);

    // 23. OKS Optical Axis RGB
    rm.register_hid_detector("OKS Keyboard", Box::new(oks::detect_oks_keyboard));
    register_specs_udev(rm, "OKS Keyboard", oks::OKS_SPECS);

    // 24. Patriot Viper V550
    rm.register_hid_detector(
        "Patriot Viper Mouse",
        Box::new(patriot_viper::detect_patriot_viper_mouse),
    );
    register_specs_udev(rm, "Patriot Viper Mouse", patriot_viper::PATRIOT_VIPER_SPECS);

    // 25. Redragon Mice
    rm.register_hid_detector("Redragon Mice", Box::new(redragon::detect_redragon_mice));
    register_specs_udev(rm, "Redragon Mice", redragon::REDRAGON_SPECS);

    // 26. SayoDevice
    rm.register_hid_detector("SayoDevice E1", Box::new(sayo_device::detect_sayo_device));
    register_specs_udev(rm, "SayoDevice E1", sayo_device::SAYO_SPECS);

    // 27. Skydimo HID
    rm.register_hid_detector("Skydimo HID", Box::new(skydimo_hid::detect_skydimo_hid));
    register_specs_udev(rm, "Skydimo HID", skydimo_hid::SKYDIMO_SPECS);

    // 28. Sony Gamepads (DualShock 4 + DualSense + DualSense Edge)
    rm.register_hid_detector("Sony DualShock 4", Box::new(sony_gamepad::detect_sony_ds4));
    register_specs_udev(rm, "Sony DualShock 4", sony_gamepad::SONY_DS4_SPECS);
    rm.register_hid_detector(
        "Sony DualSense",
        Box::new(sony_gamepad::detect_sony_dualsense),
    );
    register_specs_udev(rm, "Sony DualSense", sony_gamepad::SONY_DUALSENSE_SPECS);

    // 29. Elgato Stream Deck MK.2
    rm.register_hid_detector(
        "Elgato Stream Deck MK.2",
        Box::new(stream_deck::detect_stream_deck),
    );
    register_specs_udev(rm, "Elgato Stream Deck MK.2", stream_deck::STREAM_DECK_SPECS);

    // 30. Tecknet
    rm.register_hid_detector("Tecknet M008", Box::new(tecknet::detect_tecknet));
    register_specs_udev(rm, "Tecknet M008", tecknet::TECKNET_SPECS);

    // 31. ThingM blink(1) mk2
    rm.register_hid_detector("ThingM blink(1)", Box::new(thingm::detect_thingm));
    register_specs_udev(rm, "ThingM blink(1)", thingm::THINGM_SPECS);

    // 32. Trust (GXT 114 + GXT 180)
    rm.register_hid_detector("Trust GXT 114", Box::new(trust::detect_trust_gxt_114));
    register_specs_udev(rm, "Trust GXT 114", trust::TRUST_GXT_114_SPECS);
    rm.register_hid_detector("Trust GXT 180", Box::new(trust::detect_trust_gxt_180));
    register_specs_udev(rm, "Trust GXT 180", trust::TRUST_GXT_180_SPECS);

    // 33. Turtle Beach KP7
    rm.register_hid_detector(
        "Turtle Beach KP7",
        Box::new(turtle_beach_kp7::detect_turtle_beach_kp7),
    );
    register_specs_udev(
        rm,
        "Turtle Beach KP7",
        turtle_beach_kp7::TURTLE_BEACH_KP7_SPECS,
    );

    // 34. Wushi L50 (JSAUX RGB Docking Station)
    rm.register_hid_detector("Wushi L50 USB", Box::new(wushi::detect_wushi_l50));
    register_specs_udev(rm, "Wushi L50 USB", wushi::WUSHI_SPECS);

    // 35. Glorious Model O 3 Wireless (V3 receiver + USB cable)
    rm.register_hid_detector("Glorious Model O 3", Box::new(glorious_o3::detect_glorious_o3));
    register_specs_udev(rm, "Glorious Model O 3", glorious_o3::GLORIOUS_O3_SPECS);
}
