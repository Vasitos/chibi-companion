//! Wellness & active break reminders driven strictly by wall-clock `clock_dt`
//! (zero background threads, zero CPU when disabled).

use serde::{Deserialize, Serialize};

use crate::i18n::tr;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WellnessConfig {
    pub enabled: bool,
    /// Water hydration reminder interval in minutes (0 = disabled).
    pub water_mins: u32,
    /// 20-20-20 eye rest reminder interval in minutes (0 = disabled).
    pub eye_rest_mins: u32,
    /// Stretch / posture break interval in minutes (0 = disabled).
    pub stretch_mins: u32,
    /// Play a gentle ping when a wellness reminder fires.
    pub play_sound: bool,
}

impl Default for WellnessConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            water_mins: 45,
            eye_rest_mins: 20,
            stretch_mins: 60,
            play_sound: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WellnessKind {
    Water,
    EyeRest,
    Stretch,
}

impl WellnessKind {
    pub fn message(self) -> &'static str {
        match self {
            WellnessKind::Water => tr("¡Hora de tomar agua! Hidrátate un poquito."),
            WellnessKind::EyeRest => {
                tr("Regla 20-20-20: descansa la vista mirando lejos 20 segundos.")
            }
            WellnessKind::Stretch => {
                tr("¡Pausa activa! Estira la espalda, el cuello y los hombros.")
            }
        }
    }
}

#[derive(Debug, Default)]
pub struct WellnessTracker {
    water_elapsed_s: f32,
    eye_elapsed_s: f32,
    stretch_elapsed_s: f32,
}

impl WellnessTracker {
    pub fn reset(&mut self) {
        self.water_elapsed_s = 0.0;
        self.eye_elapsed_s = 0.0;
        self.stretch_elapsed_s = 0.0;
    }

    /// Advances timers using real wall-clock `clock_dt`.
    /// When `suppress` is true (e.g. during Pomodoro focus or user drag), timers pause politely.
    pub fn tick(
        &mut self,
        clock_dt: f32,
        cfg: &WellnessConfig,
        suppress: bool,
    ) -> Option<WellnessKind> {
        if !cfg.enabled {
            self.reset();
            return None;
        }
        if suppress || clock_dt <= 0.0 {
            return None;
        }

        if cfg.water_mins > 0 {
            self.water_elapsed_s += clock_dt;
            let limit = (cfg.water_mins.clamp(5, 240) as f32) * 60.0;
            if self.water_elapsed_s >= limit {
                self.water_elapsed_s = 0.0;
                return Some(WellnessKind::Water);
            }
        } else {
            self.water_elapsed_s = 0.0;
        }

        if cfg.eye_rest_mins > 0 {
            self.eye_elapsed_s += clock_dt;
            let limit = (cfg.eye_rest_mins.clamp(5, 240) as f32) * 60.0;
            if self.eye_elapsed_s >= limit {
                self.eye_elapsed_s = 0.0;
                return Some(WellnessKind::EyeRest);
            }
        } else {
            self.eye_elapsed_s = 0.0;
        }

        if cfg.stretch_mins > 0 {
            self.stretch_elapsed_s += clock_dt;
            let limit = (cfg.stretch_mins.clamp(5, 240) as f32) * 60.0;
            if self.stretch_elapsed_s >= limit {
                self.stretch_elapsed_s = 0.0;
                return Some(WellnessKind::Stretch);
            }
        } else {
            self.stretch_elapsed_s = 0.0;
        }

        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fires_eye_rest_and_water_on_clock_dt() {
        let cfg = WellnessConfig {
            enabled: true,
            water_mins: 10,
            eye_rest_mins: 5,
            stretch_mins: 0,
            play_sound: false,
        };
        let mut tracker = WellnessTracker::default();
        assert_eq!(tracker.tick(299.0, &cfg, false), None);
        assert_eq!(tracker.tick(2.0, &cfg, false), Some(WellnessKind::EyeRest));
        // Water timer continues advancing
        assert_eq!(tracker.tick(305.0, &cfg, false), Some(WellnessKind::Water));
    }

    #[test]
    fn suppresses_during_focus() {
        let cfg = WellnessConfig {
            enabled: true,
            water_mins: 5,
            eye_rest_mins: 0,
            stretch_mins: 0,
            play_sound: false,
        };
        let mut tracker = WellnessTracker::default();
        assert_eq!(tracker.tick(400.0, &cfg, true), None);
    }
}
