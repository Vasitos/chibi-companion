use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

use crate::calendar::CustomImportantDate;
use crate::chibi_link::LinkConfig;
use crate::sound::AlarmSoundPreset;
use crate::theme::ThemeId;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub active_character: String,
    pub theme: ThemeId,
    pub size: i32,
    pub auto_move: bool,
    pub always_on_top: bool,
    pub gravity: bool,
    pub show_bubbles: bool,
    pub auto_music: bool,
    pub auto_activity: bool,
    pub pomodoro_focus_mins: u32,
    pub pomodoro_break_mins: u32,
    pub timer_mins: u32,
    pub pomodoro_dnd: bool,
    pub alarm_sound: AlarmSoundPreset,
    pub custom_alarm_path: String,
    pub alarm_volume: u8,
    pub calendar_enabled: bool,
    pub calendar_ics_urls: Vec<String>,
    pub calendar_custom_dates: Vec<CustomImportantDate>,
    pub chibi_link: LinkConfig,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            active_character: "mochi-cat".to_string(),
            theme: ThemeId::Dark,
            size: 190,
            auto_move: true,
            always_on_top: true,
            gravity: true,
            show_bubbles: true,
            auto_music: true,
            auto_activity: true,
            pomodoro_focus_mins: 25,
            pomodoro_break_mins: 5,
            timer_mins: 10,
            pomodoro_dnd: true,
            alarm_sound: AlarmSoundPreset::Chime,
            custom_alarm_path: String::new(),
            alarm_volume: 75,
            calendar_enabled: true,
            calendar_ics_urls: Vec::new(),
            calendar_custom_dates: Vec::new(),
            chibi_link: LinkConfig::default(),
        }
    }
}

impl Settings {
    pub fn settings_path() -> PathBuf {
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                let candidate = dir.join("settings.json");
                let probe = dir.join(".chibi_write_probe");
                if fs::write(&probe, b"ok").is_ok() {
                    let _ = fs::remove_file(&probe);
                    return candidate;
                }
            }
        }
        #[cfg(target_os = "windows")]
        {
            let appdata = std::env::var("APPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(|_| PathBuf::from("."));
            let dir = appdata.join("ChibiCompanion");
            let _ = fs::create_dir_all(&dir);
            return dir.join("settings.json");
        }
        #[cfg(target_os = "macos")]
        {
            let home = std::env::var("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|_| PathBuf::from("."));
            let dir = home
                .join("Library")
                .join("Application Support")
                .join("ChibiCompanion");
            let _ = fs::create_dir_all(&dir);
            return dir.join("settings.json");
        }
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            let base = std::env::var("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|_| {
                    std::env::var("HOME")
                        .map(|h| PathBuf::from(h).join(".config"))
                        .unwrap_or_else(|_| PathBuf::from("."))
                });
            let dir = base.join("chibi-companion");
            let _ = fs::create_dir_all(&dir);
            dir.join("settings.json")
        }
    }

    pub fn load() -> Self {
        let path = Self::settings_path();
        if let Ok(text) = fs::read_to_string(&path) {
            if let Ok(cfg) = serde_json::from_str::<Settings>(&text) {
                return cfg;
            }
        }
        Self::default()
    }

    pub fn save(&self) {
        let path = Self::settings_path();
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = fs::write(path, text);
        }
    }
}
