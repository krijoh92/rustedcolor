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

#[cfg(not(target_os = "windows"))]
fn appimage_launcher_path() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("rustedcolor")
        .join("launch-appimage.sh")
}

#[cfg(not(target_os = "windows"))]
fn sh_single_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

#[cfg(not(target_os = "windows"))]
fn write_appimage_launcher(script_path: &std::path::Path, appimage: &std::path::Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let dir = appimage
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    let content = format!(
        "#!/usr/bin/env bash\n\
         set -euo pipefail\n\
         SEARCH_DIR={}\n\
         FALLBACK={}\n\
         BEST=\"\"\n\
         for f in \"$SEARCH_DIR\"/RustedColor*.AppImage; do\n\
           [ -f \"$f\" ] && [ -x \"$f\" ] || continue\n\
           if [ -z \"$BEST\" ] || [ \"$f\" -nt \"$BEST\" ]; then\n\
             BEST=\"$f\"\n\
           fi\n\
         done\n\
         if [ -z \"$BEST\" ] && [ -f \"$FALLBACK\" ] && [ -x \"$FALLBACK\" ]; then\n\
           BEST=\"$FALLBACK\"\n\
         fi\n\
         if [ -z \"$BEST\" ]; then\n\
           echo \"RustedColor AppImage not found in $SEARCH_DIR\" >&2\n\
           exit 1\n\
         fi\n\
         exec \"$BEST\" \"$@\"\n",
        sh_single_quote(&dir.display().to_string()),
        sh_single_quote(&appimage.display().to_string()),
    );
    if let Some(parent) = script_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let needs_write = std::fs::read_to_string(script_path).ok().as_deref() != Some(content.as_str());
    if needs_write {
        std::fs::write(script_path, content)?;
    }
    let mode = std::fs::metadata(script_path)?.permissions().mode();
    if mode & 0o111 == 0 {
        std::fs::set_permissions(script_path, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

fn resolve_autostart_exe_from(appimage: Option<std::ffi::OsString>) -> Result<PathBuf> {
    if let Some(path) = appimage.filter(|v| !v.is_empty()) {
        #[cfg(not(target_os = "windows"))]
        {
            let _ = path;
            return Ok(appimage_launcher_path());
        }
        #[cfg(target_os = "windows")]
        return Ok(PathBuf::from(path));
    }
    Ok(std::env::current_exe()?)
}

/// Returns the stable launcher script path when running from an AppImage
/// (`APPIMAGE` env var), falling back to the current executable path otherwise.
fn resolve_autostart_exe() -> Result<PathBuf> {
    resolve_autostart_exe_from(std::env::var_os("APPIMAGE"))
}

pub fn enable_autostart(extra_args: &str) -> Result<PathBuf> {
    #[cfg(not(target_os = "windows"))]
    let exe = if let Some(appimage) = std::env::var_os("APPIMAGE").filter(|v| !v.is_empty()) {
        let launcher = appimage_launcher_path();
        write_appimage_launcher(&launcher, &PathBuf::from(appimage))?;
        launcher
    } else {
        std::env::current_exe()?
    };
    #[cfg(target_os = "windows")]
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

/// Updates the existing autostart `.desktop` entry when running from an AppImage
/// so it points at the stable launcher script instead of a versioned/hashed
/// AppImage filename or `/tmp/.mount_*`. Preserves all existing CLI arguments.
pub fn refresh_autostart_if_appimage() -> Result<()> {
    #[cfg(target_os = "windows")]
    {
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let Some(appimage) = std::env::var_os("APPIMAGE").filter(|v| !v.is_empty()) else {
            return Ok(());
        };
        let path = autostart_desktop_path();
        if !path.exists() {
            return Ok(());
        }
        let launcher = appimage_launcher_path();
        write_appimage_launcher(&launcher, &PathBuf::from(appimage))?;
        refresh_desktop_entry(&path, &launcher)
    }
}

#[cfg(not(target_os = "windows"))]
fn replace_exec_executable(exec_value: &str, new_exe: &std::path::Path) -> String {
    let trimmed = exec_value.trim_start();
    let rest = if let Some(after_open) = trimmed.strip_prefix('"') {
        let mut end = None;
        let mut escaped = false;
        for (i, ch) in after_open.char_indices() {
            if escaped {
                escaped = false;
                continue;
            }
            if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                end = Some(i);
                break;
            }
        }
        match end {
            Some(i) => &after_open[i + 1..],
            None => "",
        }
    } else {
        match trimmed.find(char::is_whitespace) {
            Some(i) => &trimmed[i..],
            None => "",
        }
    };
    let escaped_exe = new_exe
        .display()
        .to_string()
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    if rest.is_empty() {
        format!("\"{}\"", escaped_exe)
    } else {
        format!("\"{}\"{}", escaped_exe, rest)
    }
}

#[cfg(not(target_os = "windows"))]
fn refresh_desktop_entry(path: &std::path::Path, new_exe: &std::path::Path) -> Result<()> {
    let content = match std::fs::read_to_string(path) {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    let mut changed = false;
    let mut updated = String::with_capacity(content.len());
    for chunk in content.split_inclusive('\n') {
        let (line, ending) = match chunk.strip_suffix('\n') {
            Some(l) => (l, "\n"),
            None => (chunk, ""),
        };
        if let Some(exec_val) = line.strip_prefix("Exec=") {
            let new_exec = replace_exec_executable(exec_val, new_exe);
            if new_exec != exec_val {
                changed = true;
            }
            updated.push_str("Exec=");
            updated.push_str(&new_exec);
        } else {
            updated.push_str(line);
        }
        updated.push_str(ending);
    }
    if changed {
        std::fs::write(path, updated)?;
    }
    Ok(())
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
        let launcher = appimage_launcher_path();
        if launcher.exists() {
            let _ = std::fs::remove_file(&launcher);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    #[test]
    fn prefers_stable_launcher_when_appimage_set() {
        let resolved = resolve_autostart_exe_from(Some(OsString::from(
            "/home/user/Applications/RustedColor-v1.1.4-x86_64_deadbeef.AppImage",
        )))
        .unwrap();
        #[cfg(not(target_os = "windows"))]
        assert_eq!(resolved, appimage_launcher_path());
        #[cfg(target_os = "windows")]
        assert_eq!(
            resolved,
            PathBuf::from("/home/user/Applications/RustedColor-v1.1.4-x86_64_deadbeef.AppImage")
        );
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn appimage_launcher_picks_newest_and_forwards_args() {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!(
            "rustedcolor-launcher-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let old_app = dir.join("RustedColor-v1.1.4-x86_64_oldhash.AppImage");
        let new_app = dir.join("RustedColor-v1.1.5-x86_64_newhash.AppImage");
        let script = dir.join("launch-appimage.sh");

        std::fs::write(&old_app, "#!/usr/bin/env bash\necho \"old:$*\"\n").unwrap();
        std::fs::set_permissions(&old_app, std::fs::Permissions::from_mode(0o755)).unwrap();

        write_appimage_launcher(&script, &old_app).unwrap();

        // Simulate upgrade: old AppImage removed, new hashed AppImage added.
        std::fs::remove_file(&old_app).unwrap();
        std::fs::write(&new_app, "#!/usr/bin/env bash\necho \"new:$*\"\n").unwrap();
        std::fs::set_permissions(&new_app, std::fs::Permissions::from_mode(0o755)).unwrap();

        let out = std::process::Command::new(&script)
            .args(["--startminimized", "--server"])
            .output()
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "new:--startminimized --server");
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

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn refresh_desktop_entry_updates_stale_path_and_preserves_args() {
        let dir = std::env::temp_dir().join(format!(
            "rustedcolor-autostart-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let desktop = dir.join("rustedcolor.desktop");
        std::fs::write(
            &desktop,
            "[Desktop Entry]\n\
             Type=Application\n\
             Name=RustedColor\n\
             Exec=\"/tmp/.mount_RusteddBMJMo/usr/bin/rustedcolor\" --startminimized --server\n\
             X-GNOME-Autostart-enabled=true\n",
        )
        .unwrap();

        refresh_desktop_entry(
            &desktop,
            std::path::Path::new("/home/user/Applications/RustedColor-v1.1.3.AppImage"),
        )
        .unwrap();

        let got = std::fs::read_to_string(&desktop).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(got.contains(
            "Exec=\"/home/user/Applications/RustedColor-v1.1.3.AppImage\" --startminimized --server\n"
        ));
        assert!(got.contains("X-GNOME-Autostart-enabled=true\n"));
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn refresh_desktop_entry_noop_when_missing() {
        let desktop = std::env::temp_dir().join(format!(
            "rustedcolor-autostart-missing-{}.desktop",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&desktop);
        refresh_desktop_entry(&desktop, std::path::Path::new("/new.AppImage")).unwrap();
        assert!(!desktop.exists());
    }
}
