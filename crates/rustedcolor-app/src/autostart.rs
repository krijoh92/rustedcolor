use anyhow::Result;
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct AutostartConfig {
    pub enabled: bool,
    pub start_minimized: bool,
    pub start_server: bool,
    pub server_port: u16,
    pub profile: String,
    pub extra_args: String,
    pub current_exec: Option<String>,
}

impl Default for AutostartConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            start_minimized: true,
            start_server: false,
            server_port: 6742,
            profile: String::new(),
            extra_args: String::new(),
            current_exec: None,
        }
    }
}

impl AutostartConfig {
    pub fn build_args(&self) -> String {
        let mut parts = Vec::new();
        if self.start_minimized {
            parts.push("--startminimized".to_string());
        }
        if self.start_server {
            parts.push("--server".to_string());
            if self.server_port != 6742 {
                parts.push(format!("--server-port {}", self.server_port));
            }
        }
        if !self.profile.trim().is_empty() {
            parts.push(format!("--profile \"{}\"", self.profile.trim()));
        }
        if !self.extra_args.trim().is_empty() {
            parts.push(self.extra_args.trim().to_string());
        }
        parts.join(" ")
    }

    pub fn preview_exec(&self) -> String {
        let exe = resolve_autostart_exe()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|_| "rustedcolor".to_string());
        let args = self.build_args();
        if args.is_empty() {
            exe
        } else {
            format!("{} {}", exe, args)
        }
    }
}

pub fn autostart_desktop_path() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        PathBuf::from(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run\RustedColor")
    }
    #[cfg(not(target_os = "windows"))]
    {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("autostart")
            .join("rustedcolor.desktop")
    }
}

#[cfg(target_os = "windows")]
fn win_read_run_value() -> Option<String> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};

    let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Run\0"
        .encode_utf16()
        .collect();
    let val: Vec<u16> = "RustedColor\0".encode_utf16().collect();
    let mut buf = [0u16; 512];
    let mut byte_len = (buf.len() * 2) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            val.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr() as *mut _,
            &mut byte_len,
        )
    };
    if status != 0 || byte_len < 2 {
        return None;
    }
    let u16_len = (byte_len as usize / 2).min(buf.len());
    let end = buf[..u16_len].iter().position(|&c| c == 0).unwrap_or(u16_len);
    Some(String::from_utf16_lossy(&buf[..end]))
}

pub fn is_autostart_enabled() -> bool {
    #[cfg(target_os = "windows")]
    {
        win_read_run_value().is_some()
    }
    #[cfg(not(target_os = "windows"))]
    {
        autostart_desktop_path().exists()
    }
}

pub fn read_autostart_config() -> AutostartConfig {
    let mut cfg = AutostartConfig::default();
    #[cfg(target_os = "windows")]
    let exec_opt = win_read_run_value();
    #[cfg(not(target_os = "windows"))]
    let exec_opt = std::fs::read_to_string(autostart_desktop_path())
        .ok()
        .and_then(|raw| raw.lines().find_map(|l| l.strip_prefix("Exec=").map(|s| s.to_string())));

    let Some(exec_line) = exec_opt else {
        return cfg;
    };
    cfg.enabled = true;
    cfg.current_exec = Some(exec_line.clone());
    cfg.start_minimized = exec_line.contains("--startminimized");
    cfg.start_server = exec_line.contains("--server");
    if let Some(after) = exec_line.split("--profile ").nth(1) {
        let token = if let Some(rest) = after.strip_prefix('"') {
            rest.split('"').next().unwrap_or("")
        } else {
            after.split_whitespace().next().unwrap_or("")
        };
        cfg.profile = token.to_string();
    }
    cfg
}

pub fn apply_autostart_config(cfg: &AutostartConfig) -> Result<Option<PathBuf>> {
    if !cfg.enabled {
        disable_autostart()?;
        return Ok(None);
    }
    let args = cfg.build_args();
    let path = enable_autostart(&args)?;
    Ok(Some(path))
}

fn resolve_autostart_exe_from(appimage: Option<std::ffi::OsString>) -> Result<PathBuf> {
    if let Some(path) = appimage.filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(path));
    }
    Ok(std::env::current_exe()?)
}

/// Returns the AppImage path when running from an AppImage (`APPIMAGE` env var),
/// falling back to the current executable path otherwise.
fn resolve_autostart_exe() -> Result<PathBuf> {
    resolve_autostart_exe_from(std::env::var_os("APPIMAGE"))
}

pub fn enable_autostart(extra_args: &str) -> Result<PathBuf> {
    let exe = resolve_autostart_exe()?;
    let exec_line = if extra_args.trim().is_empty() {
        format!("\"{}\"", exe.display())
    } else {
        format!("\"{}\" {}", exe.display(), extra_args.trim())
    };

    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::System::Registry::{
            HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegOpenKeyExW, RegSetValueExW,
        };
        let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Run\0"
            .encode_utf16()
            .collect();
        let val_name: Vec<u16> = "RustedColor\0".encode_utf16().collect();
        let val_data: Vec<u16> = exec_line.encode_utf16().chain(std::iter::once(0)).collect();
        let mut hkey = std::ptr::null_mut();
        let rc = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_SET_VALUE, &mut hkey) };
        if rc != 0 {
            anyhow::bail!("RegOpenKeyExW failed with code {}", rc);
        }
        let rc2 = unsafe {
            RegSetValueExW(
                hkey,
                val_name.as_ptr(),
                0,
                REG_SZ,
                val_data.as_ptr() as *const u8,
                (val_data.len() * 2) as u32,
            )
        };
        unsafe { RegCloseKey(hkey) };
        if rc2 != 0 {
            anyhow::bail!("RegSetValueExW failed with code {}", rc2);
        }
        Ok(autostart_desktop_path())
    }

    #[cfg(not(target_os = "windows"))]
    {
        let path = autostart_desktop_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let content = format!(
            "[Desktop Entry]\n\
             Type=Application\n\
             Name=RustedColor\n\
             Comment=OpenRGB RGB lighting control in Rust\n\
             Exec={}\n\
             Terminal=false\n\
             Categories=Utility;\n\
             X-GNOME-Autostart-enabled=true\n",
            exec_line
        );
        std::fs::write(&path, content)?;
        Ok(path)
    }
}

pub fn disable_autostart() -> Result<()> {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::System::Registry::{
            HKEY_CURRENT_USER, KEY_SET_VALUE, RegCloseKey, RegDeleteValueW, RegOpenKeyExW,
        };
        let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Run\0"
            .encode_utf16()
            .collect();
        let val_name: Vec<u16> = "RustedColor\0".encode_utf16().collect();
        let mut hkey = std::ptr::null_mut();
        if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_SET_VALUE, &mut hkey) } == 0 {
            let _ = unsafe { RegDeleteValueW(hkey, val_name.as_ptr()) };
            unsafe { RegCloseKey(hkey) };
        }
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let path = autostart_desktop_path();
        if path.exists() {
            std::fs::remove_file(&path)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    #[test]
    fn prefers_appimage_path_when_set() {
        let resolved = resolve_autostart_exe_from(Some(OsString::from(
            "/home/user/Applications/RustedColor.AppImage",
        )))
        .unwrap();
        assert_eq!(
            resolved,
            PathBuf::from("/home/user/Applications/RustedColor.AppImage")
        );
    }

    #[test]
    fn falls_back_to_current_exe_when_appimage_unset_or_empty() {
        let current = std::env::current_exe().unwrap();
        assert_eq!(resolve_autostart_exe_from(None).unwrap(), current);
        assert_eq!(
            resolve_autostart_exe_from(Some(OsString::from(""))).unwrap(),
            current
        );
    }
}
