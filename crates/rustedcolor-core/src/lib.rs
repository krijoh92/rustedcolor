pub mod color;
pub mod controller;
pub mod flusher;
pub mod gpu_i2c_windows;
pub mod i2c_linux;
pub mod mock_transport;
pub mod network;
pub mod pawnio_windows;
pub mod platform;
pub mod profile;
pub mod resource_manager;
pub mod serial_linux;
pub mod settings;
pub mod transport;
pub mod types;
pub mod udev;
pub mod usb_linux;

#[cfg(test)]
mod tests;

pub use color::RgbColor;
pub use controller::{ControllerState, RgbController};
pub use flusher::DeviceFlusher;
pub use gpu_i2c_windows::enumerate_windows_gpu_i2c_buses;
#[cfg(target_os = "windows")]
pub use gpu_i2c_windows::{WindowsNvapiI2cBus, open_nvapi_i2c_bus};
pub use pawnio_windows::is_pawnio_available;
#[cfg(target_os = "windows")]
pub use pawnio_windows::PawnIoDevice;
pub use i2c_linux::{
    I2C_SMBUS_BLOCK_DATA, I2C_SMBUS_BYTE, I2C_SMBUS_BYTE_DATA, I2C_SMBUS_I2C_BLOCK_DATA,
    I2C_SMBUS_QUICK, I2C_SMBUS_READ, I2C_SMBUS_WORD_DATA, I2C_SMBUS_WRITE, I2cBusInfo,
    LinuxI2cBus, enumerate_i2c_buses,
};
pub use network::{
    HttpResponse, HttpTransport, NativeHttpClient, NativeTcpTransport, NativeUdpTransport,
    TcpTransport, UdpTransport,
};
pub use platform::{
    NativeSysfsTransport, ScsiTransport, SuperIoTransport, SysfsTransport,
    enumerate_scsi_sg_devices,
};
#[cfg(target_os = "linux")]
pub use platform::{LinuxDevPortSuperIo, LinuxScsiSg};
#[cfg(target_os = "windows")]
pub use platform::{WindowsPawnIoSuperIo, WindowsSptiScsi};
pub use profile::ProfileManager;
pub use resource_manager::{
    HidDetectorFn, HidSettingsDetectorFn, I2cDetectorFn, I2cSettingsDetectorFn,
    PlatformDetectorFn, ResourceManager, SerialDetectorFn, SettingsDetectorFn, UsbDetectorFn,
};
pub use serial_linux::{
    NativeSerialPort, SerialConfig, SerialParity, SerialPortInfo, SerialStopBits,
    SerialTransport, enumerate_usb_serial_ports,
};
pub use settings::SettingsManager;
pub use transport::{
    HidDeviceInfo, HidTransport, I2cTransport, NativeHidDevice, enumerate_hid_devices,
    read_dmi_board_name, read_dmi_board_vendor,
};
pub use types::{
    ControllerFlags, DeviceType, Led, MatrixMap, Mode, ModeColorMode, ModeDirection, ModeFlags,
    Segment, Zone, ZoneType,
};
pub use udev::{
    UdevRuleEntry, UdevRuleKind, apply_device_name_tag_to_rule, generate_udev_rules,
    udev_device_name_to_tag,
};
pub use usb_linux::{NativeUsbDevice, UsbDeviceInfo, UsbTransport, enumerate_usb_devices};
