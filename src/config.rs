use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub active_character: String,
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
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            active_character: "mochi-cat".to_string(),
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
        let appdata = std::env::var("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("."));
        let dir = appdata.join("ChibiCompanion");
        let _ = fs::create_dir_all(&dir);
        dir.join("settings.json")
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
