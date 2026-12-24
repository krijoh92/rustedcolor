# RustedColor

[![Build & Release Linux AppImage](https://github.com/sigxcpu76/rustedcolor/actions/workflows/release.yml/badge.svg)](https://github.com/sigxcpu76/rustedcolor/actions/workflows/release.yml)
[![GitHub Release](https://img.shields.io/github/v/release/sigxcpu76/rustedcolor)](https://github.com/sigxcpu76/rustedcolor/releases)
[![License: GPL-2.0](https://img.shields.io/badge/License-GPL--2.0-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-2024%20Edition-orange.svg)](https://www.rust-lang.org/)

**RustedColor** is a memory-safe, single-binary Rust rewrite of [OpenRGB](https://gitlab.com/CalcProgrammer1/OpenRGB) with both the **Effects** and **Hardware Sync** plugins embedded directly into the core application—no external Qt plugin `.so` loading required.

---

## Why RustedColor?

Huge thanks to **Adam Honse (CalcProgrammer1)** and the entire **OpenRGB** community for reverse-engineering hundreds of proprietary RGB hardware protocols and building the OpenRGB SDK and plugin ecosystem. RustedColor would not exist without their work.

This port was started out of frustration with random crashes in the C++/Qt OpenRGB application and its dynamically loaded Qt plugins. Rewriting the core, controllers, SDK server, UI, and both plugins in Rust eliminates memory-safety crashes, ABI mismatches between Qt5/Qt6 plugin `.so` files, and plugin version drift—delivering a fast, cohesive desktop app and CLI.

---

## Features

- **Modern Native GUI (`egui`/`eframe`)**
  - Material Design Icons (MDI) for every device type (motherboard, mouse, keyboard, DRAM, GPU, LED strip, etc.) and action
  - **GitHub Dark** and **Clean Light** themes (persisted in `OpenRGB.json`)
  - Live segmented LED strip preview, quick color swatches, resizable zone sliders (persisted across restarts with automatic import from legacy `Configuration.json`)
  - XDG desktop autostart (`--autostart-enable`, `--autostart-disable`, `--startminimized`)
- **Embedded Effects Engine (54 Built-in Effects)**
  - Rainbow, Simple, Beams, Random, Advanced, and Special (`Layers`, `Ambient` screen mirroring, `Mask`) categories
  - **8 Audio-Reactive Effects** powered by a pure-Rust 256-point Radix-2 FFT over PipeWire/PulseAudio loopback (`parec`)
  - Per-zone assignment, reverse direction, FPS/speed/brightness/temperature controls, and custom color palettes
- **Embedded Hardware Sync Engine**
  - Pure-Rust Linux telemetry: `/sys/class/hwmon` (temperatures, fans, power, voltages), `/proc/stat` (CPU), `/proc/meminfo` (RAM), `/proc/loadavg`, and NVIDIA GPUs (`nvidia-smi`)
  - Multi-stop linear color gradients with solid and `% Fill` modes
  - Directly reads and writes `~/.config/OpenRGB/plugins/settings/MeasureSettings.json`
- **OpenRGB Network SDK Server**
  - Drop-in TCP server (`127.0.0.1:6742`, `"ORGB"` framing, protocol v0–v5) compatible with existing OpenRGB SDK clients
- **Full CLI Support**
  - Scriptable device/zone/color/mode/profile control and headless `--server` daemon mode

---

## Supported Hardware (Current Batches)

- **Motherboards**: Gigabyte RGB Fusion 2 USB (`IT5711` / `IT8297` / `IT5702` with hardware RGB calibration), ASUS Aura USB, MSI Mystic Light USB
- **Mice & Peripherals**: Razer Extended Matrix (Cobra, Cobra Pro, DeathAdder V2, Viper series, Basilisk V3, Naga X, Firefly V2, Goliathus Extended), Logitech Lightsync (HID++ 2.0), SteelSeries Rival/Aerox/QcK, HyperX Pulsefire/Alloy, Glorious Model O 3 Wireless (V3 receiver or cable, firmware 1.3.3+), Wooting HE keyboards
- **LED Controllers**: Corsair Lighting Node PRO/CORE, Corsair Commander PRO, NZXT Hue 2 / Smart Device V2 / RGB & Fan Controller
- **DRAM (Linux I2C/SMBus)**: ENE SMBus DRAM (G.Skill Trident Z, etc.), Corsair Vengeance RGB Pro / Dominator Platinum
- **Virtual**: Built-in virtual strip controller (`--virtual-device`) for headless testing

---

## Building from Source (Linux)

### Dependencies (Ubuntu / Debian)
```bash
sudo apt-get install pkg-config libudev-dev libhidapi-dev libusb-1.0-0-dev \
  libxkbcommon-dev libwayland-dev libgl1-mesa-dev libegl1-mesa-dev
```

### Dependencies (Arch / CachyOS)
```bash
sudo pacman -S pkgconf hidapi libusb libxkbcommon wayland mesa
```

### Build & Run
```bash
cargo build --release --bin rustedcolor
./target/release/rustedcolor
```

### CLI Examples
```bash
# List detected hardware with full zone & mode details
rustedcolor --list-detailed

# Set device 0 to Direct mode and apply magenta
rustedcolor -d 0 -m Direct -c magenta

# Resize zone 0 on device 1 to 100 LEDs (saved automatically)
rustedcolor -d 1 -z 0 --size 100

# Run headless OpenRGB SDK server on port 6742
rustedcolor --server
```

---

## Workspace Architecture

```text
crates/
├── rustedcolor-core/           # Core types, RgbController trait, HID & Linux I2C/SMBus, profiles, settings
├── rustedcolor-sdk/            # OpenRGB Network SDK TCP server (protocol v0–v5)
├── rustedcolor-controllers/    # Hardware device controllers & detectors
├── rustedcolor-effects/        # Embedded 54-effect engine + PipeWire/PulseAudio FFT audio capture
├── rustedcolor-hardware-sync/  # Embedded Linux telemetry & color-gradient sync engine
└── rustedcolor-app/            # CLI + egui/eframe GUI with MDI icons & GitHub Dark/Light themes
```

---

## License

Licensed under the **GNU General Public License v2.0** ([LICENSE](LICENSE)), matching upstream OpenRGB.
