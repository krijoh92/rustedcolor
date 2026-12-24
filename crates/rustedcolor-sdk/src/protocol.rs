use anyhow::{Result, bail};
use byteorder::{LittleEndian, ReadBytesExt, WriteBytesExt};
use rustedcolor_core::{ControllerState, Mode, ModeColorMode, ModeDirection, ModeFlags, RgbColor};
use std::io::{Cursor, Read, Write};

pub const OPENRGB_SDK_PORT: u16 = 6742;
pub const OPENRGB_SDK_PROTOCOL_VERSION: u32 = 5;
pub const OPENRGB_MAGIC: [u8; 4] = *b"ORGB";
pub const MAX_PACKET_SIZE: usize = 8 * 1024 * 1024;

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum PacketId {
    RequestControllerCount = 0,
    RequestControllerData = 1,
    RequestProtocolVersion = 40,
    SetClientName = 50,
    DeviceListUpdated = 100,
    ProfileList = 150,
    SaveProfile = 151,
    LoadProfile = 152,
    DeleteProfile = 153,
    ResizeZone = 1000,
    ClearSegments = 1001,
    AddSegment = 1002,
    UpdateLeds = 1050,
    UpdateZoneLeds = 1051,
    UpdateSingleLed = 1052,
    SetCustomMode = 1100,
    UpdateMode = 1101,
    SaveMode = 1102,
}

impl PacketId {
    pub fn from_u32(v: u32) -> Option<Self> {
        Some(match v {
            0 => Self::RequestControllerCount,
            1 => Self::RequestControllerData,
            40 => Self::RequestProtocolVersion,
            50 => Self::SetClientName,
            100 => Self::DeviceListUpdated,
            150 => Self::ProfileList,
            151 => Self::SaveProfile,
            152 => Self::LoadProfile,
            153 => Self::DeleteProfile,
            1000 => Self::ResizeZone,
            1001 => Self::ClearSegments,
            1002 => Self::AddSegment,
            1050 => Self::UpdateLeds,
            1051 => Self::UpdateZoneLeds,
            1052 => Self::UpdateSingleLed,
            1100 => Self::SetCustomMode,
            1101 => Self::UpdateMode,
            1102 => Self::SaveMode,
            _ => return None,
        })
    }
}

#[derive(Copy, Clone, Debug)]
pub struct PacketHeader {
    pub dev_id: u32,
    pub pkt_id: u32,
    pub pkt_size: u32,
}

impl PacketHeader {
    pub fn read_from<R: Read>(r: &mut R) -> Result<Self> {
        let mut magic = [0u8; 4];
        r.read_exact(&mut magic)?;
        if magic != OPENRGB_MAGIC {
            bail!("invalid OpenRGB packet magic: {:?}", magic);
        }
        let dev_id = r.read_u32::<LittleEndian>()?;
        let pkt_id = r.read_u32::<LittleEndian>()?;
        let pkt_size = r.read_u32::<LittleEndian>()?;
        if pkt_size as usize > MAX_PACKET_SIZE {
            bail!("packet size {} exceeds limit", pkt_size);
        }
        Ok(Self {
            dev_id,
            pkt_id,
            pkt_size,
        })
    }

    pub fn write_to<W: Write>(&self, w: &mut W) -> Result<()> {
        w.write_all(&OPENRGB_MAGIC)?;
        w.write_u32::<LittleEndian>(self.dev_id)?;
        w.write_u32::<LittleEndian>(self.pkt_id)?;
        w.write_u32::<LittleEndian>(self.pkt_size)?;
        Ok(())
    }
}

fn write_orgb_string(buf: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    let len = (bytes.len() + 1) as u16;
    buf.write_u16::<LittleEndian>(len).unwrap();
    buf.extend_from_slice(bytes);
    buf.push(0);
}

fn write_color(buf: &mut Vec<u8>, c: RgbColor) {
    buf.push(c.r());
    buf.push(c.g());
    buf.push(c.b());
    buf.push(0);
}

pub fn read_color(cur: &mut Cursor<&[u8]>) -> Result<RgbColor> {
    let r = cur.read_u8()?;
    let g = cur.read_u8()?;
    let b = cur.read_u8()?;
    let _pad = cur.read_u8()?;
    Ok(RgbColor::from_rgb(r, g, b))
}

fn write_mode(buf: &mut Vec<u8>, mode: &Mode, protocol_version: u32) {
    write_orgb_string(buf, &mode.name);
    buf.write_i32::<LittleEndian>(mode.value).unwrap();
    buf.write_u32::<LittleEndian>(mode.flags.bits()).unwrap();
    buf.write_u32::<LittleEndian>(mode.speed_min).unwrap();
    buf.write_u32::<LittleEndian>(mode.speed_max).unwrap();
    if protocol_version >= 3 {
        buf.write_u32::<LittleEndian>(mode.brightness_min).unwrap();
        buf.write_u32::<LittleEndian>(mode.brightness_max).unwrap();
    }
    buf.write_u32::<LittleEndian>(mode.colors_min).unwrap();
    buf.write_u32::<LittleEndian>(mode.colors_max).unwrap();
    buf.write_u32::<LittleEndian>(mode.speed).unwrap();
    if protocol_version >= 3 {
        buf.write_u32::<LittleEndian>(mode.brightness).unwrap();
    }
    buf.write_u32::<LittleEndian>(mode.direction as u32).unwrap();
    buf.write_u32::<LittleEndian>(mode.color_mode as u32).unwrap();
    buf.write_u16::<LittleEndian>(mode.colors.len() as u16).unwrap();
    for &c in &mode.colors {
        write_color(buf, c);
    }
}

pub fn read_mode(cur: &mut Cursor<&[u8]>, protocol_version: u32) -> Result<Mode> {
    let name_len = cur.read_u16::<LittleEndian>()? as usize;
    let mut name_bytes = vec![0u8; name_len];
    cur.read_exact(&mut name_bytes)?;
    if name_bytes.last() == Some(&0) {
        name_bytes.pop();
    }
    let name = String::from_utf8_lossy(&name_bytes).into_owned();
    let value = cur.read_i32::<LittleEndian>()?;
    let flags = ModeFlags::from_bits_truncate(cur.read_u32::<LittleEndian>()?);
    let speed_min = cur.read_u32::<LittleEndian>()?;
    let speed_max = cur.read_u32::<LittleEndian>()?;
    let (brightness_min, brightness_max) = if protocol_version >= 3 {
        (
            cur.read_u32::<LittleEndian>()?,
            cur.read_u32::<LittleEndian>()?,
        )
    } else {
        (0, 0)
    };
    let colors_min = cur.read_u32::<LittleEndian>()?;
    let colors_max = cur.read_u32::<LittleEndian>()?;
    let speed = cur.read_u32::<LittleEndian>()?;
    let brightness = if protocol_version >= 3 {
        cur.read_u32::<LittleEndian>()?
    } else {
        0
    };
    let direction = ModeDirection::from_u32(cur.read_u32::<LittleEndian>()?);
    let color_mode = ModeColorMode::from_u32(cur.read_u32::<LittleEndian>()?);
    let color_count = cur.read_u16::<LittleEndian>()? as usize;
    let mut colors = Vec::with_capacity(color_count);
    for _ in 0..color_count {
        colors.push(read_color(cur)?);
    }
    Ok(Mode {
        name,
        value,
        flags,
        speed_min,
        speed_max,
        brightness_min,
        brightness_max,
        colors_min,
        colors_max,
        speed,
        brightness,
        direction,
        color_mode,
        colors,
    })
}

/// Serialize `ControllerState` in exact OpenRGB SDK binary format for `protocol_version`.
pub fn serialize_controller_data(state: &ControllerState, protocol_version: u32) -> Vec<u8> {
    let mut body = Vec::with_capacity(512);
    body.write_i32::<LittleEndian>(state.device_type as i32)
        .unwrap();
    write_orgb_string(&mut body, &state.name);
    if protocol_version >= 1 {
        write_orgb_string(&mut body, &state.vendor);
    }
    write_orgb_string(&mut body, &state.description);
    write_orgb_string(&mut body, &state.version);
    write_orgb_string(&mut body, &state.serial);
    write_orgb_string(&mut body, &state.location);

    body.write_u16::<LittleEndian>(state.modes.len() as u16)
        .unwrap();
    body.write_i32::<LittleEndian>(state.active_mode as i32)
        .unwrap();
    for mode in &state.modes {
        write_mode(&mut body, mode, protocol_version);
    }

    body.write_u16::<LittleEndian>(state.zones.len() as u16)
        .unwrap();
    for zone in &state.zones {
        write_orgb_string(&mut body, &zone.name);
        body.write_i32::<LittleEndian>(zone.zone_type as i32)
            .unwrap();
        body.write_u32::<LittleEndian>(zone.leds_min).unwrap();
        body.write_u32::<LittleEndian>(zone.leds_max).unwrap();
        body.write_u32::<LittleEndian>(zone.leds_count).unwrap();
        if let Some(ref mm) = zone.matrix_map {
            let map_size = 8 + mm.map.len() * 4;
            body.write_u16::<LittleEndian>(map_size as u16).unwrap();
            body.write_u32::<LittleEndian>(mm.height).unwrap();
            body.write_u32::<LittleEndian>(mm.width).unwrap();
            for &cell in &mm.map {
                body.write_u32::<LittleEndian>(cell).unwrap();
            }
        } else {
            body.write_u16::<LittleEndian>(0).unwrap();
        }
        if protocol_version >= 4 {
            body.write_u16::<LittleEndian>(zone.segments.len() as u16)
                .unwrap();
            for seg in &zone.segments {
                write_orgb_string(&mut body, &seg.name);
                body.write_i32::<LittleEndian>(seg.zone_type as i32)
                    .unwrap();
                body.write_u32::<LittleEndian>(seg.start_idx).unwrap();
                body.write_u32::<LittleEndian>(seg.leds_count).unwrap();
            }
        }
        if protocol_version >= 5 {
            body.write_u32::<LittleEndian>(zone.flags).unwrap();
        }
    }

    body.write_u16::<LittleEndian>(state.leds.len() as u16)
        .unwrap();
    for led in &state.leds {
        write_orgb_string(&mut body, &led.name);
        body.write_u32::<LittleEndian>(led.value).unwrap();
    }

    body.write_u16::<LittleEndian>(state.colors.len() as u16)
        .unwrap();
    for &c in &state.colors {
        write_color(&mut body, c);
    }

    if protocol_version >= 5 {
        // LED display (alternate) names come before the flags. There are none to offer, but
        // the count is not optional: without it a client reads the flags as the count.
        body.write_u16::<LittleEndian>(0).unwrap();
        body.write_u32::<LittleEndian>(state.flags.bits()).unwrap();
    }

    let total_size = (body.len() + 4) as u32;
    let mut out = Vec::with_capacity(total_size as usize);
    out.write_u32::<LittleEndian>(total_size).unwrap();
    out.extend_from_slice(&body);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustedcolor_core::{ControllerFlags, Led, Zone};

    fn two_led_controller() -> ControllerState {
        let mut state = ControllerState {
            name: "Test".into(),
            flags: ControllerFlags::LOCAL,
            zones: vec![Zone { name: "Z".into(), leds_min: 2, leds_max: 2, leds_count: 2, ..Default::default() }],
            leds: vec![Led { name: "A".into(), value: 0 }, Led { name: "B".into(), value: 1 }],
            ..Default::default()
        };
        state.setup_colors();
        state.colors[1] = RgbColor::from_rgb(1, 2, 3);
        state
    }

    /// What follows the last colour: nothing up to protocol 4; from 5 on, the number of LED
    /// display names (u16), then the controller flags (u32), as in OpenRGBSDK.md.
    #[test]
    fn controller_data_ends_with_led_display_names_then_flags_from_protocol_5() {
        let state = two_led_controller();
        let colours: &[u8] = &[2, 0, 0, 0, 0, 0, 1, 2, 3, 0];

        let v4 = serialize_controller_data(&state, 4);
        assert!(v4.ends_with(colours));

        let v5 = serialize_controller_data(&state, 5);
        let tail = [colours, &[0, 0], &ControllerFlags::LOCAL.bits().to_le_bytes()].concat();
        assert!(v5.ends_with(&tail), "tail is {:02x?}", &v5[v5.len() - tail.len()..]);
        // Zone flags are the only other protocol 5 addition: one u32 per zone.
        assert_eq!(v5.len(), v4.len() + 4 + 2 + 4);

        for data in [&v4, &v5] {
            assert_eq!(u32::from_le_bytes(data[..4].try_into().unwrap()) as usize, data.len());
        }
    }
}
