//! Gives `.chibipack` files the app icon in the file manager. Per user, without admin
//! rights, and optional: any failure only means a generic icon.

pub fn register() {
    if let Err(e) = imp::register() {
        eprintln!("No se pudo registrar el icono de .chibipack: {e}");
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    use chibi_companion::APP_ICON_PNG;

    const MIME_XML: &str = include_str!("../../packaging/linux/chibipack.xml");

    pub fn register() -> std::io::Result<()> {
        let absolute = |var: &str| {
            let path = std::env::var_os(var).map(PathBuf::from);
            path.filter(|p| p.is_absolute())
        };
        let data = absolute("XDG_DATA_HOME")
            .or_else(|| Some(absolute("HOME")?.join(".local/share")))
            .ok_or(std::io::ErrorKind::NotFound)?;
        if install(&data)? {
            // Missing on minimal desktops; they simply keep the generic icon.
            let _ = Command::new("update-mime-database")
                .arg(data.join("mime"))
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        Ok(())
    }

    /// Returns whether anything had to be written.
    pub(super) fn install(data: &Path) -> std::io::Result<bool> {
        let icons = "icons/hicolor/256x256";
        let files = [
            (format!("{icons}/apps/chibi-companion.png"), APP_ICON_PNG),
            (
                format!("{icons}/mimetypes/application-x-chibipack.png"),
                APP_ICON_PNG,
            ),
            ("mime/packages/chibipack.xml".into(), MIME_XML.as_bytes()),
        ];
        let mut changed = false;
        for (name, bytes) in files {
            let path = data.join(name);
            if std::fs::read(&path).is_ok_and(|old| old == bytes) {
                continue;
            }
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::write(path, bytes)?;
            changed = true;
        }
        Ok(changed)
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use windows::core::{Result, HSTRING, PCWSTR};
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyW, RegGetValueW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, REG_SZ,
        RRF_RT_REG_SZ,
    };
    use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};

    pub fn register() -> Result<()> {
        let exe = std::env::current_exe()?;
        let exe = exe.display();
        let keys = [
            (".chibipack", "ChibiCompanion.Pack".to_string()),
            ("ChibiCompanion.Pack", "Personaje de Chibi Companion".into()),
            ("ChibiCompanion.Pack\\DefaultIcon", format!("\"{exe}\",0")),
            (
                "ChibiCompanion.Pack\\shell\\open\\command",
                format!("\"{exe}\" \"%1\""),
            ),
        ];
        let mut changed = false;
        for (key, value) in keys {
            changed |= set_default(&HSTRING::from(format!("Software\\Classes\\{key}")), &value)?;
        }
        if changed {
            // Explorer keeps showing the old icons otherwise.
            unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
        }
        Ok(())
    }

    /// Sets the default value of an HKCU key; returns whether it was different.
    fn set_default(key: &HSTRING, value: &str) -> Result<bool> {
        let data: Vec<u8> = value
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();
        let mut old = vec![0u8; data.len()];
        let mut len = old.len() as u32;
        unsafe {
            let read = RegGetValueW(
                HKEY_CURRENT_USER,
                key,
                PCWSTR::null(),
                RRF_RT_REG_SZ,
                None,
                Some(old.as_mut_ptr().cast()),
                Some(&mut len),
            );
            if read == ERROR_SUCCESS && old == data {
                return Ok(false);
            }
            let mut handle = HKEY::default();
            RegCreateKeyW(HKEY_CURRENT_USER, key, &mut handle).ok()?;
            let written = RegSetValueExW(handle, PCWSTR::null(), 0, REG_SZ, Some(&data));
            let _ = RegCloseKey(handle);
            written.ok()?;
        }
        Ok(true)
    }
}

#[cfg(target_os = "macos")]
mod imp {
    pub fn register() -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    #[test]
    fn installs_once_and_repairs_changes() {
        let dir = std::env::temp_dir().join(format!("chibi_mime_{}", std::process::id()));
        assert!(super::imp::install(&dir).unwrap());
        assert!(!super::imp::install(&dir).unwrap());
        let icon = dir.join("icons/hicolor/256x256/mimetypes/application-x-chibipack.png");
        std::fs::write(&icon, "old").unwrap();
        assert!(super::imp::install(&dir).unwrap());
        assert_eq!(std::fs::read(icon).unwrap(), chibi_companion::APP_ICON_PNG);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
