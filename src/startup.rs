//! Cross-platform per-user OS autostart:
//! - Windows: HKCU\Software\Microsoft\Windows\CurrentVersion\Run
//! - Linux (Ubuntu/Fedora/Arch): ~/.config/autostart/chibi-companion.desktop
//! - macOS: ~/Library/LaunchAgents/io.vasitos.chibi-companion.plist

#[cfg(target_os = "windows")]
mod imp {
    use windows::core::{w, PCWSTR};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegGetValueW, RegOpenKeyExW, RegQueryValueExW,
        RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE,
        REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ,
    };

    const RUN_KEY_PATH: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn is_autostart_enabled(value_name: &str) -> bool {
        unsafe {
            let mut hkey = HKEY::default();
            if RegOpenKeyExW(
                HKEY_CURRENT_USER,
                RUN_KEY_PATH,
                0,
                KEY_QUERY_VALUE,
                &mut hkey,
            )
            .is_err()
            {
                return false;
            }
            let name_w = to_wide(value_name);
            let exists =
                RegQueryValueExW(hkey, PCWSTR(name_w.as_ptr()), None, None, None, None).is_ok();
            let _ = RegCloseKey(hkey);
            exists
        }
    }

    pub fn current_entry(value_name: &str) -> Option<String> {
        let mut buf = [0u16; 1024];
        let mut len = std::mem::size_of_val(&buf) as u32;
        unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                RUN_KEY_PATH,
                PCWSTR(to_wide(value_name).as_ptr()),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut len),
            )
            .ok()
            .ok()?;
        }
        Some(String::from_utf16_lossy(&buf[..len as usize / 2]))
    }

    pub fn set_autostart_enabled(value_name: &str, enabled: bool) -> bool {
        unsafe {
            let mut hkey = HKEY::default();
            if RegCreateKeyExW(
                HKEY_CURRENT_USER,
                RUN_KEY_PATH,
                0,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                None,
                &mut hkey,
                None,
            )
            .is_err()
            {
                return false;
            }

            let name_w = to_wide(value_name);
            let ok = if enabled {
                if let Ok(exe) = std::env::current_exe() {
                    let cmd = format!("\"{}\" --companion", exe.to_string_lossy());
                    let data_w = to_wide(&cmd);
                    let byte_slice = std::slice::from_raw_parts(
                        data_w.as_ptr() as *const u8,
                        data_w.len() * std::mem::size_of::<u16>(),
                    );
                    RegSetValueExW(
                        hkey,
                        PCWSTR(name_w.as_ptr()),
                        0,
                        REG_SZ,
                        Some(byte_slice),
                    )
                    .is_ok()
                } else {
                    false
                }
            } else {
                RegDeleteValueW(hkey, PCWSTR(name_w.as_ptr())).is_ok()
            };

            let _ = RegCloseKey(hkey);
            ok
        }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::fs;
    use std::path::PathBuf;

    fn desktop_path() -> PathBuf {
        let base = std::env::var("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| {
                std::env::var("HOME")
                    .map(|h| PathBuf::from(h).join(".config"))
                    .unwrap_or_else(|_| PathBuf::from("."))
            });
        base.join("autostart").join("chibi-companion.desktop")
    }

    pub fn is_autostart_enabled(_value_name: &str) -> bool {
        desktop_path().is_file()
    }

    pub fn current_entry(_value_name: &str) -> Option<String> {
        fs::read_to_string(desktop_path()).ok()
    }

    pub fn set_autostart_enabled(_value_name: &str, enabled: bool) -> bool {
        let path = desktop_path();
        if !enabled {
            return fs::remove_file(path).is_ok();
        }
        let Ok(exe) = crate::process::self_exe() else {
            return false;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let content = format!(
            "[Desktop Entry]\nType=Application\nName=Chibi Companion\nExec=\"{}\" --companion\nX-GNOME-Autostart-enabled=true\n",
            exe.display()
        );
        fs::write(path, content).is_ok()
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use std::fs;
    use std::path::PathBuf;

    fn plist_path() -> PathBuf {
        let home = std::env::var("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("."));
        home.join("Library")
            .join("LaunchAgents")
            .join("io.vasitos.chibi-companion.plist")
    }

    pub fn is_autostart_enabled(_value_name: &str) -> bool {
        plist_path().is_file()
    }

    pub fn current_entry(_value_name: &str) -> Option<String> {
        fs::read_to_string(plist_path()).ok()
    }

    pub fn set_autostart_enabled(_value_name: &str, enabled: bool) -> bool {
        let path = plist_path();
        if !enabled {
            return fs::remove_file(path).is_ok();
        }
        let Ok(exe) = crate::process::self_exe() else {
            return false;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let content = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>io.vasitos.chibi-companion</string>
  <key>ProgramArguments</key><array><string>{}</string><string>--companion</string></array>
  <key>RunAtLoad</key><true/>
</dict>
</plist>
"#,
            exe.display()
        );
        fs::write(path, content).is_ok()
    }
}

pub use imp::{is_autostart_enabled, set_autostart_enabled};

/// Entries made before Chibi Studio was part of the program lack `--companion`, so they
/// would open the Studio at every login. Entries of another copy are left alone.
pub fn upgrade_autostart(value_name: &str) {
    let exe = std::env::current_exe().unwrap_or_default();
    if imp::current_entry(value_name).is_some_and(|e| is_outdated(&e, &exe.to_string_lossy())) {
        set_autostart_enabled(value_name, true);
    }
}

fn is_outdated(entry: &str, exe: &str) -> bool {
    let is_ours = entry.contains(&format!("\"{exe}\"")) || entry.contains(&format!(">{exe}<"));
    is_ours && !entry.contains("--companion")
}

#[cfg(test)]
mod tests {
    use super::is_outdated;

    #[test]
    fn only_old_entries_of_this_copy_are_outdated() {
        assert!(is_outdated("Exec=\"/a/Chibi\"\n", "/a/Chibi"));
        assert!(is_outdated("<string>/a/Chibi</string>", "/a/Chibi"));
        assert!(!is_outdated("Exec=\"/a/Chibi\" --companion\n", "/a/Chibi"));
        assert!(!is_outdated("Exec=\"/b/Chibi\"\n", "/a/Chibi"));
    }
}
