use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

use crate::calendar::CustomImportantDate;
use crate::chibi_link::LinkConfig;
use crate::sound::AlarmSoundPreset;
use crate::theme::ThemeId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ActionPace {
    VeryFast,
    Fast,
    #[default]
    Normal,
    #[serde(alias = "VerySlow")]
    Slow,
    Every1Min,
    Every2Min,
    Every3Min,
    Every5Min,
}

impl ActionPace {
    pub const ALL: [ActionPace; 8] = [
        ActionPace::VeryFast,
        ActionPace::Fast,
        ActionPace::Normal,
        ActionPace::Slow,
        ActionPace::Every1Min,
        ActionPace::Every2Min,
        ActionPace::Every3Min,
        ActionPace::Every5Min,
    ];

    pub fn display_name(self) -> &'static str {
        match self {
            ActionPace::VeryFast => "Muy rápido (~3 seg)",
            ActionPace::Fast => "Rápido (~6 seg)",
            ActionPace::Normal => "Normal (~10 seg)",
            ActionPace::Slow => "Tranquilo (~30 seg)",
            ActionPace::Every1Min => "Cada 1 minuto",
            ActionPace::Every2Min => "Cada 2 minutos",
            ActionPace::Every3Min => "Cada 3 minutos",
            ActionPace::Every5Min => "Cada 5 minutos",
        }
    }

    /// Explicit `(min_secs, max_secs)` wait interval between autonomous actions.
    pub fn idle_range_secs(self) -> (f32, f32) {
        match self {
            ActionPace::VeryFast => (2.0, 4.0),
            ActionPace::Fast => (4.5, 7.5),
            ActionPace::Normal => (8.0, 13.0),
            ActionPace::Slow => (24.0, 36.0),
            ActionPace::Every1Min => (55.0, 66.0),
            ActionPace::Every2Min => (112.0, 128.0),
            ActionPace::Every3Min => (170.0, 190.0),
            ActionPace::Every5Min => (288.0, 315.0),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub active_character: String,
    pub theme: ThemeId,
    pub size: i32,
    pub auto_move: bool,
    pub action_pace: ActionPace,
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
            action_pace: ActionPace::Normal,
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
