//! Safe, zero-admin, reversible OS Do Not Disturb (Modo No Molestar) controller.
//! Activated automatically during Pomodoro Focus and guaranteed to restore the
//! user's exact previous notification setting on Break, Stop, or Drop/Exit.

#[derive(Default)]
pub struct DndController {
    active: bool,
    #[cfg(target_os = "windows")]
    prev_toasts_enabled: Option<u32>,
    #[cfg(target_os = "linux")]
    prev_gnome_banners: Option<String>,
    #[cfg(target_os = "linux")]
    used_dunst: bool,
}

impl DndController {
    pub fn new() -> Self {
        Self::default()
    }

    #[allow(dead_code)]
    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn enable(&mut self) {
        if self.active {
            return;
        }
        self.active = true;

        #[cfg(target_os = "windows")]
        {
            self.prev_toasts_enabled = win_impl::read_toasts_enabled();
            win_impl::write_toasts_enabled(0);
        }

        #[cfg(target_os = "linux")]
        {
            if let Some(prev) = linux_impl::gnome_get_banners() {
                self.prev_gnome_banners = Some(prev);
                linux_impl::gnome_set_banners("false");
            } else if linux_impl::dunst_set_paused(true) {
                self.used_dunst = true;
            }
        }
    }

    pub fn disable(&mut self) {
        if !self.active {
            return;
        }
        self.active = false;

        #[cfg(target_os = "windows")]
        {
            let restore = self.prev_toasts_enabled.take().unwrap_or(1);
            win_impl::write_toasts_enabled(restore);
        }

        #[cfg(target_os = "linux")]
        {
            if let Some(prev) = self.prev_gnome_banners.take() {
                linux_impl::gnome_set_banners(&prev);
            }
            if self.used_dunst {
                self.used_dunst = false;
                let _ = linux_impl::dunst_set_paused(false);
            }
        }
    }
}

impl Drop for DndController {
    fn drop(&mut self) {
        self.disable();
    }
}

#[cfg(target_os = "windows")]
mod win_impl {
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
        HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_DWORD, REG_OPTION_NON_VOLATILE,
        REG_VALUE_TYPE,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        SendNotifyMessageW, HWND_BROADCAST, WM_SETTINGCHANGE,
    };

    const NOTIF_SETTINGS_KEY: PCWSTR =
        w!("Software\\Microsoft\\Windows\\CurrentVersion\\Notifications\\Settings");
    const TOASTS_VAL: PCWSTR = w!("NOC_GLOBAL_SETTING_TOASTS_ENABLED");

    pub fn read_toasts_enabled() -> Option<u32> {
        unsafe {
            let mut hkey = HKEY::default();
            if RegOpenKeyExW(
                HKEY_CURRENT_USER,
                NOTIF_SETTINGS_KEY,
                0,
                KEY_QUERY_VALUE,
                &mut hkey,
            )
            .is_err()
            {
                return None;
            }
            let mut val: u32 = 1;
            let mut size = std::mem::size_of::<u32>() as u32;
            let mut ty = REG_VALUE_TYPE::default();
            let ok = RegQueryValueExW(
                hkey,
                TOASTS_VAL,
                None,
                Some(&mut ty),
                Some(&mut val as *mut u32 as *mut u8),
                Some(&mut size),
            )
            .is_ok();
            let _ = RegCloseKey(hkey);
            if ok {
                Some(val)
            } else {
                None
            }
        }
    }

    pub fn write_toasts_enabled(val: u32) {
        unsafe {
            let mut hkey = HKEY::default();
            if RegCreateKeyExW(
                HKEY_CURRENT_USER,
                NOTIF_SETTINGS_KEY,
                0,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                None,
                &mut hkey,
                None,
            )
            .is_ok()
            {
                let bytes = val.to_le_bytes();
                let _ = RegSetValueExW(hkey, TOASTS_VAL, 0, REG_DWORD, Some(&bytes));
                let _ = RegCloseKey(hkey);
                let _ = SendNotifyMessageW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod linux_impl {
    use std::process::Command;

    pub fn gnome_get_banners() -> Option<String> {
        let out = Command::new("gsettings")
            .args(["get", "org.gnome.desktop.notifications", "show-banners"])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if s == "true" || s == "false" {
            Some(s)
        } else {
            None
        }
    }

    pub fn gnome_set_banners(val: &str) {
        let _ = Command::new("gsettings")
            .args(["set", "org.gnome.desktop.notifications", "show-banners", val])
            .output();
    }

    pub fn dunst_set_paused(paused: bool) -> bool {
        Command::new("dunstctl")
            .args(["set-paused", if paused { "true" } else { "false" }])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }
}
