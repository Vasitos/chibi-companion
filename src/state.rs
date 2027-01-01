//! 60 FPS companion state machine, elastic physics, gesture selection,
//! startup/shutdown waves, silent music & popcorn modes, study/curiosity states,
//! interactive Pomodoro + Stopwatch Study Mode, and character-driven phrases.

use rand::Rng;
use std::f32::consts::{PI, TAU};

use crate::character::{CharacterManifest, HighDropReaction, SpriteKey};
use crate::config::{ActionPace, PerformanceConfig, Settings};
use crate::i18n::{self, tr, trf};
use crate::updater::{choose_announcer, Announcer};
use crate::music::{ActivityKind, ActivityStatus};
use crate::plugin_host::{PluginAction, PluginEvent, PluginHost, PluginMenuCommand};
use crate::weather::{WeatherAlertKind, WeatherKind};
use crate::wellness::{WellnessKind, WellnessTracker};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompanionState {
    IntroWave,
    OutroWave,
    Idle,
    SittingIdle,
    Walk,
    Run,
    Wave,
    Happy,
    Jump,
    Wink,
    Shy,
    Pout,
    Angry,
    Surprised,
    Cry,
    Dance,
    Sleep,
    Relax,
    Curious,
    Drinking,
    Snack,
    Music,
    Watching,
    Peeking,
    Studying,
    Gaming,
    Hiding,
    Drag,
    Fall,
    HardLand,
}

#[derive(Debug, Clone)]
pub struct StudyHudInfo {
    pub subtitle: &'static str,
    pub time_text: String,
    pub accent: [u8; 4],
    pub accent_soft: [u8; 4],
    pub is_stopwatch: bool,
    pub is_paused: bool,
    pub progress: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StudyTimerMode {
    Off,
    PomodoroFocus,
    PomodoroBreak,
    Countdown,
    Stopwatch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParticleKind {
    Heart,
    Sparkle,
    MusicNote,
    MusicBeam,
    Zzz,
    RainDrop,
    SnowFlake,
    SunRay,
    SmogHaze,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToyKind {
    Ball,
    Cookie,
    Yarn,
    WateringCan,
}

impl ToyKind {
    pub const ALL: [Self; 4] = [Self::Ball, Self::Cookie, Self::Yarn, Self::WateringCan];

    /// Stable name used by plugins (`spawn_toy`).
    pub fn id(self) -> &'static str {
        &self.reaction()["toy_".len()..]
    }

    /// Name sent over Chibi Link.
    pub fn reaction(self) -> &'static str {
        match self {
            Self::Ball => "toy_ball",
            Self::Cookie => "toy_cookie",
            Self::Yarn => "toy_yarn",
            Self::WateringCan => "toy_watering_can",
        }
    }

    pub fn from_reaction(reaction: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.reaction() == reaction)
    }

    pub fn menu_label(self) -> &'static str {
        match self {
            Self::Ball => tr("Lanzar pelotita"),
            Self::Cookie => tr("Lanzar galleta"),
            Self::Yarn => tr("Lanzar ovillo"),
            Self::WateringCan => tr("Lanzar regadera"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct DesktopToy {
    pub kind: ToyKind,
    /// Local X/Y inside the companion window pixmap.
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub radius: f32,
    pub bounces: u8,
    pub life: f32,
}

#[derive(Debug, Clone)]
pub struct Particle {
    pub kind: ParticleKind,
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub life: f32,
    pub max_life: f32,
    pub size: f32,
    pub rgba: [u8; 4],
    pub wobble_phase: f32,
    pub wobble_amp: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct WorkArea {
    pub left: i32,
    #[allow(dead_code)]
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

pub struct CompanionModel {
    pub settings: Settings,
    pub pad_x: i32,
    pub pad_top: i32,
    pub pad_bottom: i32,

    pub state: CompanionState,
    pub state_timer: f32,
    pub state_duration: f32,
    pub facing_right: bool,
    pub closing: bool,
    pub should_exit: bool,

    pub visual_opacity: f32,
    pub slide_offset_y: f32,

    pub is_blinking: bool,
    pub blink_timer: f32,
    pub next_blink_in: f32,
    pub double_blink_pending: bool,

    pub pos_x: f32,
    pub pos_y: f32,
    pub vel_x: f32,
    pub vel_y: f32,
    pub walk_target_x: f32,
    pub walk_speed: f32,

    pub anim_time: f32,
    pub walk_phase: f32,
    pub dance_phase: f32,
    pub music_phase: f32,
    pub music_hype_timer: f32,
    pub study_pose_timer: f32,

    pub manual_music_mode: bool,
    pub manual_watching_mode: bool,
    pub manual_peeking_mode: bool,
    pub manual_study_pose: bool,
    pub manual_gaming_mode: bool,
    /// Specific game name currently detected (e.g. Steam `RunningAppID` / `steamapps/common`),
    /// empty when not gaming or when generic.
    pub active_game_name: String,
    /// Currently playing song title & artist when in Music mode.
    pub active_track_title: String,
    pub active_track_artist: String,

    pub study_mode: StudyTimerMode,
    pub study_running: bool,
    pub study_secs: f32,
    pub countdown_total_secs: f32,
    pub pomodoro_completed: u32,
    pub timer_just_finished: bool,

    pub hop_offset_y: f32,
    pub tilt_deg: f32,
    pub squash_x: f32,
    pub squash_y: f32,
    pub target_squash_x: f32,
    pub target_squash_y: f32,

    pub drag_vel_x: f32,
    pub prev_drag_pos_x: f32,
    pub pendulum_angle: f32,
    pub pendulum_vel: f32,
    pub fall_start_y: f32,
    pub dizzy_after_land: bool,

    pub last_hover_x: Option<f32>,
    pub pet_accumulator: f32,
    pub pet_cooldown: f32,
    pub click_spam_count: u32,
    pub click_spam_timer: f32,
    pub drag_shake_energy: f32,

    pub particles: Vec<Particle>,
    pub particle_spawn_timer: f32,
    pub bubble_text: String,
    pub bubble_timer: f32,
    pub link_chat: crate::chibi_link::ChatBubbles,
    important_bubble: bool,
    llm_gesture_active: bool,

    pub active_toy: Option<DesktopToy>,
    /// Ball being passed around with linked friends (`BallGame`).
    pub passing_ball: Option<DesktopToy>,
    /// Pose of a game with a linked friend, over whatever we were doing.
    pub play_pose: Option<(SpriteKey, bool)>,
    pub toy_catch_sound_pending: bool,
    pub wellness: WellnessTracker,
    pub wellness_sound_pending: bool,
    voice_pending: bool,
    last_voice: Option<std::time::Instant>,
    pub weather_kind: Option<WeatherKind>,
    pub weather_polluted: bool,
    pub weather_particle_timer: f32,
    pub plugins: PluginHost,
}

impl CompanionModel {
    pub fn new(settings: Settings, primary_area: WorkArea, manifest: &CharacterManifest) -> Self {
        let mut rng = rand::thread_rng();
        let plugins = PluginHost::load_enabled(
            &crate::plugin_host::plugins_dir(),
            &settings.enabled_plugins,
        );
        let mut m = Self {
            settings,
            pad_x: 76,
            pad_top: 112,
            pad_bottom: 16,
            state: CompanionState::IntroWave,
            state_timer: 0.0,
            state_duration: 2.8,
            facing_right: true,
            closing: false,
            should_exit: false,
            visual_opacity: 0.0,
            slide_offset_y: 44.0,
            is_blinking: false,
            blink_timer: 0.0,
            next_blink_in: rng.gen_range(2.5..5.0),
            double_blink_pending: false,
            pos_x: 0.0,
            pos_y: 0.0,
            vel_x: 0.0,
            vel_y: 0.0,
            walk_target_x: 0.0,
            walk_speed: 88.0,
            anim_time: 0.0,
            walk_phase: 0.0,
            dance_phase: 0.0,
            music_phase: 0.0,
            music_hype_timer: 0.0,
            study_pose_timer: 0.0,
            manual_music_mode: false,
            manual_watching_mode: false,
            manual_peeking_mode: false,
            manual_study_pose: false,
            manual_gaming_mode: false,
            active_game_name: String::new(),
            active_track_title: String::new(),
            active_track_artist: String::new(),
            study_mode: StudyTimerMode::Off,
            study_running: false,
            study_secs: 0.0,
            countdown_total_secs: 600.0,
            pomodoro_completed: 0,
            timer_just_finished: false,
            hop_offset_y: 0.0,
            tilt_deg: 0.0,
            squash_x: 1.0,
            squash_y: 1.0,
            target_squash_x: 1.0,
            target_squash_y: 1.0,
            drag_vel_x: 0.0,
            prev_drag_pos_x: 0.0,
            pendulum_angle: 0.0,
            pendulum_vel: 0.0,
            fall_start_y: 0.0,
            dizzy_after_land: false,
            last_hover_x: None,
            pet_accumulator: 0.0,
            pet_cooldown: 0.0,
            click_spam_count: 0,
            click_spam_timer: 0.0,
            drag_shake_energy: 0.0,
            particles: Vec::new(),
            particle_spawn_timer: 0.0,
            bubble_text: String::new(),
            bubble_timer: 0.0,
            link_chat: Default::default(),
            important_bubble: false,
            llm_gesture_active: false,
            active_toy: None,
            passing_ball: None,
            play_pose: None,
            toy_catch_sound_pending: false,
            wellness: WellnessTracker::default(),
            wellness_sound_pending: false,
            voice_pending: false,
            last_voice: None,
            weather_kind: None,
            weather_polluted: false,
            weather_particle_timer: 0.0,
            plugins,
        };
        m.place_in_home_corner(primary_area);
        m.start_intro_wave(manifest);
        m
    }

    pub fn window_width(&self) -> i32 {
        self.settings.size + self.pad_x * 2
    }

    pub fn window_height(&self) -> i32 {
        self.settings.size + self.pad_top + self.pad_bottom
    }

    pub fn floor_y(&self, area: WorkArea) -> f32 {
        (area.bottom - self.window_height() + self.pad_bottom + 6) as f32
    }

    /// How far (1/3 of chibi height) the chibi can playfully tuck behind the bottom edge.
    pub fn hide_depth_px(&self) -> f32 {
        (self.settings.size as f32 / 3.0).round().max(32.0)
    }

    /// Updates dragged coordinates while preventing the chibi from getting buried off-screen.
    pub fn set_drag_position(&mut self, x: f32, y: f32, area: WorkArea) {
        let min_x = (area.left - self.pad_x + 8) as f32;
        let max_x = (area.right - self.window_width() + self.pad_x - 8) as f32;
        let min_y = (area.top - self.pad_top) as f32;
        let max_y = self.floor_y(area) + self.hide_depth_px() + 14.0;
        self.pos_x = x.clamp(min_x, max_x.max(min_x));
        self.pos_y = y.clamp(min_y, max_y.max(min_y));
    }

    pub fn place_in_home_corner(&mut self, area: WorkArea) {
        self.pos_x = (area.right - self.window_width() - 24) as f32;
        self.pos_y = self.floor_y(area);
    }

    pub fn start_intro_wave(&mut self, manifest: &CharacterManifest) {
        self.state = CompanionState::IntroWave;
        self.state_timer = 0.0;
        self.state_duration = 2.8;
        self.visual_opacity = 0.0;
        self.slide_offset_y = 44.0;
        self.trigger_squash(0.90, 1.12);
        self.spawn_burst(ParticleKind::Sparkle, 5);
        self.say(&manifest.phrases.intro, 2.7);
    }

    pub fn request_graceful_exit(&mut self, manifest: &CharacterManifest) {
        if self.closing {
            self.should_exit = true;
            return;
        }
        self.closing = true;
        self.clear_manual_modes();
        self.study_mode = StudyTimerMode::Off;
        self.study_running = false;
        self.state = CompanionState::OutroWave;
        self.state_timer = 0.0;
        self.state_duration = 2.35;
        self.hop_offset_y = 0.0;
        self.tilt_deg = 0.0;
        self.trigger_squash(0.92, 1.10);
        self.spawn_burst(ParticleKind::Heart, 5);
        self.spawn_burst(ParticleKind::Sparkle, 3);
        self.say(&manifest.phrases.outro, 2.2);
    }

    fn clear_manual_modes(&mut self) {
        self.manual_music_mode = false;
        self.manual_watching_mode = false;
        self.manual_peeking_mode = false;
        self.manual_study_pose = false;
        self.manual_gaming_mode = false;
    }

    /// True while Pomodoro Focus is actively running and Do Not Disturb is enabled.
    pub fn should_dnd(&self) -> bool {
        self.settings.pomodoro_dnd
            && self.study_mode == StudyTimerMode::PomodoroFocus
            && self.study_running
            && !self.closing
    }

    /// True when the companion is completely transparent and not mid-intro fade-in.
    /// True once per spoken phrase, unless voices are off, the chibi is hidden or
    /// the user is in a do-not-disturb focus session.
    pub fn take_voice(&mut self) -> bool {
        std::mem::take(&mut self.voice_pending)
            && self.settings.character_voice
            && !self.is_visually_hidden()
            && !self.should_dnd()
    }

    pub fn is_visually_hidden(&self) -> bool {
        self.visual_opacity <= 0.002 && self.state != CompanionState::IntroWave
    }

    /// Adaptive frame interval in milliseconds, taken from `settings.performance`
    /// (values below are the `Balanced` preset):
    /// - `250` ms (4 Hz) when visually hidden
    /// - `66` ms (~15 FPS) during calm `Sleep` (ignoring gentle ambient tilt and `Zzz` particles)
    /// - `50` ms (~20 FPS) during calm resting/activity states (`Idle`, `SittingIdle`, `Relax`,
    ///   `Drinking`, `Snack`, `Watching`, `Studying`, `Peeking`) when settled
    /// - `16` ms (~60 FPS) during active motion/expressive states (`Music`, `Gaming`, `Walk`,
    ///   `Run`, `Jump`, `Dance`, `Drag`, `Fall`, gestures), unsettled squash/slide physics,
    ///   active particles, fading bubbles, or running Stopwatch
    pub fn recommended_frame_interval_ms(&self) -> u32 {
        if self.is_visually_hidden() {
            return 250;
        }

        let perf = &self.settings.performance;
        let active = PerformanceConfig::frame_ms(perf.active_fps);

        let stopwatch_running =
            self.study_mode == StudyTimerMode::Stopwatch && self.study_running;
        let bubble_fading = self.bubble_timer > 0.0 && self.bubble_timer < 0.5;
        let has_transient_motion = (self.squash_x - 1.0).abs() > 0.005
            || (self.squash_y - 1.0).abs() > 0.005
            || self.slide_offset_y.abs() > 0.2
            || self.active_toy.is_some()
            || self.passing_ball.is_some()
            || self.play_pose.is_some();

        if has_transient_motion || stopwatch_running || bubble_fading {
            return active;
        }

        match self.state {
            CompanionState::Sleep => {
                let has_non_zzz_particles =
                    self.particles.iter().any(|p| p.kind != ParticleKind::Zzz);
                if has_non_zzz_particles {
                    active
                } else {
                    PerformanceConfig::frame_ms(perf.sleep_fps)
                }
            }
            CompanionState::Idle
            | CompanionState::SittingIdle
            | CompanionState::Relax
            | CompanionState::Curious
            | CompanionState::Drinking
            | CompanionState::Snack
            | CompanionState::Watching
            | CompanionState::Peeking
            | CompanionState::Studying => {
                if !self.particles.is_empty() {
                    active
                } else {
                    PerformanceConfig::frame_ms(perf.idle_fps)
                }
            }
            CompanionState::Hiding => PerformanceConfig::frame_ms(perf.idle_fps),
            CompanionState::Music
            | CompanionState::Gaming
            | CompanionState::IntroWave
            | CompanionState::OutroWave
            | CompanionState::Walk
            | CompanionState::Run
            | CompanionState::Wave
            | CompanionState::Happy
            | CompanionState::Jump
            | CompanionState::Wink
            | CompanionState::Shy
            | CompanionState::Pout
            | CompanionState::Angry
            | CompanionState::Surprised
            | CompanionState::Cry
            | CompanionState::Dance
            | CompanionState::Drag
            | CompanionState::Fall
            | CompanionState::HardLand => active,
        }
    }

    /// High-level privacy-safe activity label shared over E2EE Chibi Link, always in
    /// Spanish: each side translates it when showing it
    /// (never leaks window titles, file names, or URLs).
    pub fn current_activity_label(&self) -> &'static str {
        match self.study_mode {
            StudyTimerMode::PomodoroFocus => return "En Pomodoro (No molestar)",
            StudyTimerMode::PomodoroBreak => return "En descanso de Pomodoro",
            StudyTimerMode::Countdown => return "Con temporizador activo",
            StudyTimerMode::Stopwatch => return "Estudiando con cronómetro",
            StudyTimerMode::Off => {}
        }
        match self.state {
            CompanionState::Gaming => "Jugando",
            CompanionState::Music => "Escuchando música",
            CompanionState::Watching => "Viendo algo",
            CompanionState::Peeking => "Chateando",
            CompanionState::Studying => "Estudiando / Trabajando",
            CompanionState::Sleep => "Tomando una siestita",
            CompanionState::Dance => "Bailando",
            _ => "Disponible",
        }
    }

    /// Activity label shared over Chibi Link and LLM context: includes the specific detected
    /// game name (e.g. `"Jugando: Mewgenics"`) or currently playing track & artist
    /// (e.g. `"Escuchando: Blinding Lights de The Weeknd"`).
    pub fn current_link_activity_label(&self) -> String {
        if self.state == CompanionState::Gaming && !self.active_game_name.trim().is_empty() {
            return format!("Jugando: {}", self.active_game_name.trim());
        }
        if self.state == CompanionState::Music && !self.active_track_title.trim().is_empty() {
            let song = self.active_track_title.trim();
            let artist = self.active_track_artist.trim();
            if !artist.is_empty() && !song.to_lowercase().contains(&artist.to_lowercase()) {
                return format!("Escuchando: {song} de {artist}");
            }
            return format!("Escuchando: {song}");
        }
        self.current_activity_label().to_string()
    }

    /// Compact state pose key shared over Chibi Link so the friend's peer chibi mirrors
    /// meaningful activities without broadcasting noisy local idle animations.
    pub fn link_state_key(&self) -> &'static str {
        match self.state {
            CompanionState::Drag => "drag",
            CompanionState::Gaming => "gaming",
            CompanionState::Music => "music",
            CompanionState::Watching => "watching",
            CompanionState::Peeking => "peeking",
            CompanionState::Studying => "studying",
            CompanionState::Sleep => "sleep",
            _ => match self.study_mode {
                StudyTimerMode::PomodoroFocus | StudyTimerMode::Stopwatch => "studying",
                _ => "idle",
            },
        }
    }

    /// Displays an important notification bubble (Calendar reminder or Chibi Link message)
    /// even if random chatter bubbles are muted.
    pub fn show_important_bubble(&mut self, text: &str, duration: f32, burst: ParticleKind) {
        if self.closing {
            return;
        }
        self.important_bubble = true;
        self.bubble_text = text.to_string();
        self.bubble_timer = self.settings.scaled_bubble_duration(duration, text);
        self.trigger_squash(0.90, 1.12);
        self.spawn_burst(burst, 5);
    }

    fn has_important_bubble(&self) -> bool {
        self.important_bubble && self.bubble_timer > 0.0
    }

    fn clear_chatter(&mut self) {
        if !self.has_important_bubble() {
            self.bubble_timer = 0.0;
        }
    }

    /// The character announces a new release, unless the user chose to ignore it.
    pub fn announce_update(&mut self, tag: &str) {
        if choose_announcer(tag, &self.settings.dismissed_update_version, true) == Announcer::Chibi {
            let text = trf("¡Nueva versión {0} disponible!", &[&tag]);
            self.show_important_bubble(&text, 8.0, ParticleKind::Sparkle);
        }
    }

    // ------------------------------------------------------------------
    // Study & Timer Mode (Pomodoro, Temporizador & Cronómetro)
    // ------------------------------------------------------------------
    pub fn pomodoro_focus_secs(&self) -> f32 {
        (self.settings.pomodoro_focus_mins.clamp(1, 180) as f32) * 60.0
    }

    pub fn pomodoro_break_secs(&self) -> f32 {
        (self.settings.pomodoro_break_mins.clamp(1, 60) as f32) * 60.0
    }

    pub fn start_pomodoro(&mut self, area: WorkArea) {
        if self.closing {
            return;
        }
        self.clear_manual_modes();
        self.study_mode = StudyTimerMode::PomodoroFocus;
        self.study_secs = self.pomodoro_focus_secs();
        self.study_running = true;
        self.enter_state(CompanionState::Studying, 9999.0, area);
        self.trigger_squash(0.92, 1.10);
        self.spawn_burst(ParticleKind::Sparkle, 4);
        self.say_custom(tr("¡A enfocarnos!"), 2.4);
    }

    #[allow(dead_code)]
    pub fn start_pomodoro_custom(&mut self, focus_mins: u32, break_mins: u32, area: WorkArea) {
        self.settings.pomodoro_focus_mins = focus_mins.clamp(1, 180);
        self.settings.pomodoro_break_mins = break_mins.clamp(1, 60);
        self.settings.save();
        self.start_pomodoro(area);
    }

    pub fn start_countdown(&mut self, total_secs: f32, area: WorkArea) {
        if self.closing {
            return;
        }
        let clamped = total_secs.clamp(5.0, 180.0 * 60.0);
        self.clear_manual_modes();
        self.study_mode = StudyTimerMode::Countdown;
        self.countdown_total_secs = clamped;
        self.study_secs = clamped;
        self.study_running = true;
        self.settings.timer_mins = ((clamped / 60.0).round() as u32).clamp(1, 180);
        self.settings.save();
        self.enter_state(CompanionState::Studying, 9999.0, area);
        self.trigger_squash(0.92, 1.10);
        self.spawn_burst(ParticleKind::Sparkle, 4);
        self.say_custom(tr("¡Temporizador listo!"), 2.4);
    }

    pub fn start_stopwatch(&mut self, area: WorkArea) {
        if self.closing {
            return;
        }
        self.clear_manual_modes();
        self.study_mode = StudyTimerMode::Stopwatch;
        self.study_secs = 0.0;
        self.study_running = true;
        self.enter_state(CompanionState::Studying, 9999.0, area);
        self.trigger_squash(0.92, 1.10);
        self.spawn_burst(ParticleKind::Sparkle, 4);
        self.say_custom(tr("¡Tiempo en marcha!"), 2.4);
    }

    pub fn toggle_study_pause(&mut self) {
        if self.study_mode == StudyTimerMode::Off {
            return;
        }
        if self.study_mode == StudyTimerMode::Countdown && self.study_secs <= 0.0 {
            self.study_secs = self.countdown_total_secs.max(5.0);
            self.study_running = true;
            self.trigger_squash(0.92, 1.10);
            self.spawn_burst(ParticleKind::Sparkle, 3);
            return;
        }
        self.study_running = !self.study_running;
        self.trigger_squash(1.08, 0.92);
        if self.study_running {
            self.spawn_burst(ParticleKind::Sparkle, 3);
        }
    }

    pub fn reset_study_timer(&mut self) {
        match self.study_mode {
            StudyTimerMode::PomodoroFocus => self.study_secs = self.pomodoro_focus_secs(),
            StudyTimerMode::PomodoroBreak => self.study_secs = self.pomodoro_break_secs(),
            StudyTimerMode::Countdown => self.study_secs = self.countdown_total_secs.max(5.0),
            StudyTimerMode::Stopwatch => self.study_secs = 0.0,
            StudyTimerMode::Off => {}
        }
        self.trigger_squash(1.10, 0.90);
    }

    pub fn stop_study_mode(&mut self, area: WorkArea) {
        self.study_mode = StudyTimerMode::Off;
        self.study_running = false;
        self.study_secs = 0.0;
        self.manual_study_pose = false;
        if self.state == CompanionState::Studying {
            self.enter_state(CompanionState::Idle, 3.5, area);
        }
        self.say_custom(tr("¡Buen trabajo~!"), 2.2);
    }

    pub fn study_hud_info(&self) -> Option<StudyHudInfo> {
        if self.study_mode == StudyTimerMode::Off {
            return None;
        }
        let total = self.study_secs.max(0.0).ceil() as u32;
        let mins = total / 60;
        let secs = total % 60;
        let time_text = format!("{mins:02}:{secs:02}");
        let is_paused = !self.study_running;

        match self.study_mode {
            StudyTimerMode::PomodoroFocus => {
                let p = 1.0 - (self.study_secs / self.pomodoro_focus_secs()).clamp(0.0, 1.0);
                let (accent, accent_soft, subtitle) = if is_paused {
                    ([247, 197, 102, 255], [255, 224, 158, 255], tr("PAUSADO"))
                } else {
                    ([255, 107, 139, 255], [255, 176, 194, 255], tr("ENFOQUE"))
                };
                Some(StudyHudInfo {
                    subtitle,
                    time_text,
                    accent,
                    accent_soft,
                    is_stopwatch: false,
                    is_paused,
                    progress: p,
                })
            }
            StudyTimerMode::PomodoroBreak => {
                let p = 1.0 - (self.study_secs / self.pomodoro_break_secs()).clamp(0.0, 1.0);
                let (accent, accent_soft, subtitle) = if is_paused {
                    ([247, 197, 102, 255], [255, 224, 158, 255], tr("PAUSADO"))
                } else {
                    ([76, 224, 168, 255], [160, 245, 214, 255], tr("DESCANSO"))
                };
                Some(StudyHudInfo {
                    subtitle,
                    time_text,
                    accent,
                    accent_soft,
                    is_stopwatch: false,
                    is_paused,
                    progress: p,
                })
            }
            StudyTimerMode::Countdown => {
                let denom = self.countdown_total_secs.max(1.0);
                let p = 1.0 - (self.study_secs / denom).clamp(0.0, 1.0);
                let (accent, accent_soft, subtitle) = if self.study_secs <= 0.0 {
                    ([82, 224, 170, 255], [176, 248, 220, 255], tr("LISTO"))
                } else if is_paused {
                    ([247, 197, 102, 255], [255, 224, 158, 255], tr("PAUSADO"))
                } else {
                    ([192, 132, 252, 255], [228, 196, 255, 255], tr("TEMPORIZADOR"))
                };
                Some(StudyHudInfo {
                    subtitle,
                    time_text,
                    accent,
                    accent_soft,
                    is_stopwatch: false,
                    is_paused,
                    progress: p,
                })
            }
            StudyTimerMode::Stopwatch => {
                let sweep = (self.study_secs % 60.0) / 60.0;
                let (accent, accent_soft, subtitle) = if is_paused {
                    ([247, 197, 102, 255], [255, 224, 158, 255], tr("PAUSADO"))
                } else {
                    ([124, 168, 255, 255], [190, 212, 255, 255], tr("TIEMPO"))
                };
                Some(StudyHudInfo {
                    subtitle,
                    time_text,
                    accent,
                    accent_soft,
                    is_stopwatch: true,
                    is_paused,
                    progress: sweep,
                })
            }
            StudyTimerMode::Off => None,
        }
    }

    pub fn next_idle_duration(&self) -> f32 {
        let (min_s, max_s) = self.settings.action_pace.idle_range_secs();
        rand::thread_rng().gen_range(min_s..max_s)
    }

    fn restart_idle_wait(&mut self) {
        if self.state == CompanionState::Idle {
            self.state_timer = 0.0;
            self.state_duration = self.next_idle_duration();
        }
    }

    /// Applies what Chibi Studio changed; returns whether Chibi Link must reconnect.
    pub fn adopt_studio_settings(&mut self, fresh: &Settings) -> bool {
        let new_pace = self.settings.action_pace != fresh.action_pace;
        let relink = !self
            .settings
            .chibi_link
            .same_connection(&fresh.chibi_link);
        if self.settings.language != fresh.language {
            i18n::set_language(fresh.language);
        }
        let plugins_changed = self.settings.enabled_plugins != fresh.enabled_plugins;
        self.settings.adopt_studio_fields(fresh);
        if plugins_changed {
            self.plugins.reload(
                &crate::plugin_host::plugins_dir(),
                &self.settings.enabled_plugins,
            );
        }
        if new_pace {
            self.restart_idle_wait();
        }
        relink
    }

    pub fn set_action_pace(&mut self, pace: ActionPace) {
        self.settings.action_pace = pace;
        self.settings.save();
        self.restart_idle_wait();
        self.show_important_bubble(
            &trf("Ritmo: {0}", &[&pace.display_name()]),
            2.6,
            ParticleKind::Sparkle,
        );
    }

    pub fn enter_state(&mut self, next: CompanionState, duration: f32, area: WorkArea) {
        self.state = next;
        self.llm_gesture_active = false;
        self.state_timer = 0.0;
        self.state_duration = duration;
        self.hop_offset_y = 0.0;
        self.tilt_deg = 0.0;
        if next != CompanionState::Music {
            self.manual_music_mode = false;
        }
        if next != CompanionState::Watching {
            self.manual_watching_mode = false;
        }
        if next != CompanionState::Peeking {
            self.manual_peeking_mode = false;
        }
        if next != CompanionState::Studying {
            self.manual_study_pose = false;
        }
        if next != CompanionState::Gaming {
            self.manual_gaming_mode = false;
        }
        match next {
            CompanionState::Walk | CompanionState::Run => {
                let mut rng = rand::thread_rng();
                self.walk_phase = 0.0;
                let margin = 16;
                let min_x = (area.left + margin) as f32;
                let max_x = (area.right - self.window_width() - margin) as f32;
                if max_x <= min_x {
                    self.walk_target_x = min_x;
                } else {
                    let min_dist = 220.0f32.min((max_x - min_x) * 0.4);
                    let mut chosen = rng.gen_range(min_x..=max_x);
                    for _ in 0..8 {
                        let cand = rng.gen_range(min_x..=max_x);
                        if (cand - self.pos_x).abs() >= min_dist {
                            chosen = cand;
                            break;
                        }
                    }
                    self.walk_target_x = chosen;
                }
                self.facing_right = self.walk_target_x >= self.pos_x;
                let travel = (self.walk_target_x - self.pos_x).abs();
                if next == CompanionState::Run || (travel > 430.0 && rng.gen::<f32>() < 0.45) {
                    self.state = CompanionState::Run;
                    self.walk_speed = rng.gen_range(165.0..205.0);
                } else {
                    self.walk_speed = rng.gen_range(76.0..108.0);
                }
            }
            CompanionState::Dance => {
                self.dance_phase = 0.0;
                self.particle_spawn_timer = 0.0;
            }
            CompanionState::Music => {
                self.music_phase = 0.0;
                self.music_hype_timer = 0.0;
                self.particle_spawn_timer = 0.0;
            }
            CompanionState::Studying => {
                self.study_pose_timer = 0.0;
            }
            CompanionState::Fall => {
                self.vel_y = 0.0;
            }
            _ => {}
        }
    }

    pub fn trigger_gesture(
        &mut self,
        gesture: CompanionState,
        show_phrase: bool,
        area: WorkArea,
        manifest: &CharacterManifest,
    ) {
        if self.closing {
            return;
        }
        let mut rng = rand::thread_rng();
        match gesture {
            CompanionState::Music => {
                if self.state == CompanionState::Music && self.manual_music_mode {
                    self.manual_music_mode = false;
                    self.enter_state(CompanionState::Idle, rng.gen_range(3.0..5.5), area);
                    return;
                }
                self.enter_state(CompanionState::Music, 9999.0, area);
                self.manual_music_mode = true;
                if manifest.music_silent {
                    self.clear_chatter();
                }
                self.trigger_squash(0.92, 1.10);
                self.spawn_burst(ParticleKind::MusicNote, 3);
            }
            CompanionState::Watching => {
                if self.state == CompanionState::Watching && self.manual_watching_mode {
                    self.manual_watching_mode = false;
                    self.enter_state(CompanionState::Idle, rng.gen_range(3.0..5.5), area);
                    return;
                }
                self.enter_state(CompanionState::Watching, 9999.0, area);
                self.manual_watching_mode = true;
                self.clear_chatter();
                self.trigger_squash(1.08, 0.92);
            }
            CompanionState::Peeking => {
                if self.state == CompanionState::Peeking && self.manual_peeking_mode {
                    self.manual_peeking_mode = false;
                    self.enter_state(CompanionState::Idle, rng.gen_range(3.0..5.5), area);
                    return;
                }
                self.enter_state(CompanionState::Peeking, 9999.0, area);
                self.manual_peeking_mode = true;
                self.trigger_squash(0.94, 1.08);
            }
            CompanionState::Studying => {
                if self.state == CompanionState::Studying
                    && self.manual_study_pose
                    && self.study_mode == StudyTimerMode::Off
                {
                    self.manual_study_pose = false;
                    self.enter_state(CompanionState::Idle, rng.gen_range(3.0..5.5), area);
                    return;
                }
                self.enter_state(CompanionState::Studying, 9999.0, area);
                self.manual_study_pose = true;
                self.trigger_squash(1.06, 0.94);
            }
            CompanionState::Gaming => {
                if self.state == CompanionState::Gaming && self.manual_gaming_mode {
                    self.manual_gaming_mode = false;
                    self.enter_state(CompanionState::Idle, rng.gen_range(3.0..5.5), area);
                    return;
                }
                self.enter_state(CompanionState::Gaming, 9999.0, area);
                self.manual_gaming_mode = true;
                self.clear_chatter();
                self.trigger_squash(0.92, 1.10);
                self.spawn_burst(ParticleKind::Sparkle, 4);
            }
            CompanionState::Walk => {
                self.enter_state(CompanionState::Walk, 12.0, area);
            }
            CompanionState::Run => {
                self.enter_state(CompanionState::Run, 8.0, area);
            }
            CompanionState::Wave => {
                self.enter_state(CompanionState::Wave, 2.8, area);
                self.trigger_squash(0.92, 1.10);
                self.spawn_burst(ParticleKind::Sparkle, 4);
                if show_phrase {
                    self.say(&manifest.phrases.wave, 2.6);
                }
            }
            CompanionState::Happy => {
                self.enter_state(CompanionState::Happy, 2.4, area);
                self.trigger_squash(0.88, 1.16);
                self.spawn_burst(ParticleKind::Heart, 6);
                if show_phrase {
                    self.say(&manifest.phrases.happy, 2.6);
                }
            }
            CompanionState::Jump => {
                self.enter_state(CompanionState::Jump, 2.5, area);
                self.trigger_squash(0.85, 1.20);
                self.spawn_burst(ParticleKind::Sparkle, 6);
                self.spawn_burst(ParticleKind::Heart, 4);
                if show_phrase {
                    self.say(&manifest.phrases.happy, 2.6);
                }
            }
            CompanionState::Wink => {
                self.enter_state(CompanionState::Wink, 2.8, area);
                self.trigger_squash(1.06, 0.94);
                self.spawn_burst(ParticleKind::Sparkle, 5);
                if show_phrase {
                    self.say(&manifest.phrases.wink, 2.6);
                }
            }
            CompanionState::Shy => {
                self.enter_state(CompanionState::Shy, 3.0, area);
                self.trigger_squash(1.06, 0.94);
                self.spawn_burst(ParticleKind::Heart, 5);
                if show_phrase {
                    self.say(&manifest.phrases.pet, 2.8);
                }
            }
            CompanionState::Pout => {
                self.enter_state(CompanionState::Pout, 3.4, area);
                self.trigger_squash(1.10, 0.90);
                if show_phrase {
                    self.say(&manifest.phrases.pout, 2.8);
                }
            }
            CompanionState::Angry => {
                self.enter_state(CompanionState::Angry, 2.8, area);
                self.trigger_squash(1.14, 0.88);
                if show_phrase {
                    self.say(&manifest.phrases.angry, 2.8);
                }
            }
            CompanionState::Surprised => {
                self.enter_state(CompanionState::Surprised, 2.2, area);
                self.trigger_squash(0.86, 1.18);
                self.spawn_burst(ParticleKind::Sparkle, 4);
            }
            CompanionState::Cry => {
                self.enter_state(CompanionState::Cry, 3.6, area);
                self.trigger_squash(1.06, 0.94);
                if show_phrase {
                    self.say_custom(tr("Sniff... ¿por qué eres así?"), 3.0);
                }
            }
            CompanionState::Dance => {
                self.enter_state(CompanionState::Dance, 4.6, area);
                self.spawn_burst(ParticleKind::MusicNote, 3);
                if show_phrase {
                    self.say(&manifest.phrases.dance, 2.6);
                }
            }
            CompanionState::Sleep => {
                self.enter_state(CompanionState::Sleep, rng.gen_range(10.0..18.0), area);
                self.trigger_squash(1.08, 0.92);
            }
            CompanionState::Relax => {
                self.enter_state(CompanionState::Relax, rng.gen_range(9.0..15.0), area);
                self.trigger_squash(1.10, 0.90);
            }
            CompanionState::SittingIdle => {
                self.enter_state(CompanionState::SittingIdle, rng.gen_range(6.0..11.0), area);
                self.trigger_squash(1.05, 0.95);
            }
            CompanionState::Drinking => {
                self.enter_state(CompanionState::Drinking, rng.gen_range(8.0..13.0), area);
                self.trigger_squash(1.05, 0.95);
                if show_phrase {
                    self.say(&manifest.phrases.tea, 2.6);
                }
            }
            CompanionState::Snack => {
                self.enter_state(CompanionState::Snack, rng.gen_range(7.0..11.0), area);
                self.trigger_squash(1.06, 0.94);
                self.spawn_burst(ParticleKind::Heart, 3);
                if show_phrase {
                    self.say(&manifest.phrases.snack, 2.6);
                }
            }
            _ => {
                let dur = self.next_idle_duration();
                self.enter_state(CompanionState::Idle, dur, area);
            }
        }
    }

    pub fn on_single_click(&mut self, area: WorkArea, manifest: &CharacterManifest) {
        if self.closing {
            return;
        }
        if self.study_mode != StudyTimerMode::Off {
            self.toggle_study_pause();
            return;
        }
        if self.state == CompanionState::Hiding {
            self.pos_y = self.floor_y(area);
            self.enter_state(CompanionState::Surprised, 2.0, area);
            self.trigger_squash(0.86, 1.18);
            self.spawn_burst(ParticleKind::Sparkle, 5);
            self.say_custom(tr("¡Me encontraste!"), 2.4);
            return;
        }
        if self.state == CompanionState::Music {
            self.music_hype_timer = 8.8;
            self.trigger_squash(0.88, 1.15);
            self.spawn_burst(ParticleKind::MusicNote, 3);
            self.spawn_burst(ParticleKind::Heart, 3);
        } else if self.state == CompanionState::Watching {
            self.trigger_squash(1.08, 0.92);
            self.spawn_burst(ParticleKind::Sparkle, 3);
        } else if self.state == CompanionState::Peeking {
            self.enter_state(CompanionState::Surprised, 2.2, area);
            self.trigger_squash(0.86, 1.18);
            self.spawn_burst(ParticleKind::Sparkle, 4);
            self.say(&manifest.phrases.peek_caught, 2.5);
        } else if self.state == CompanionState::Sleep {
            self.trigger_gesture(CompanionState::Wave, false, area, manifest);
            self.say(&manifest.phrases.wake, 2.6);
        } else {
            self.click_spam_count += 1;
            self.click_spam_timer = 3.2;
            if self.click_spam_count >= 5 {
                self.click_spam_count = 0;
                self.trigger_gesture(CompanionState::Angry, true, area, manifest);
            } else if self.click_spam_count == 3 {
                self.trigger_gesture(CompanionState::Pout, true, area, manifest);
            } else {
                let choices = [
                    CompanionState::Happy,
                    CompanionState::Jump,
                    CompanionState::Wink,
                    CompanionState::Wave,
                ];
                let pick = choices[rand::thread_rng().gen_range(0..choices.len())];
                self.trigger_gesture(pick, true, area, manifest);
            }
        }
    }

    pub fn on_double_click(&mut self, area: WorkArea, manifest: &CharacterManifest) {
        if self.closing {
            return;
        }
        if self.study_mode != StudyTimerMode::Off {
            match self.study_mode {
                StudyTimerMode::PomodoroFocus | StudyTimerMode::PomodoroBreak => {
                    let secs = (self.settings.timer_mins.max(1) as f32) * 60.0;
                    self.start_countdown(secs, area);
                }
                StudyTimerMode::Countdown => self.start_stopwatch(area),
                StudyTimerMode::Stopwatch => self.start_pomodoro(area),
                StudyTimerMode::Off => {}
            }
            return;
        }
        self.trigger_gesture(CompanionState::Dance, true, area, manifest);
    }

    pub fn on_drag_start(&mut self, area: WorkArea, manifest: &CharacterManifest) {
        if self.closing {
            return;
        }
        // Drag always takes absolute priority over Dance and any other active gesture/activity.
        self.drag_shake_energy = 0.0;
        self.dance_phase = 0.0;
        self.hop_offset_y = 0.0;
        self.vel_y = 0.0;
        self.target_squash_x = 1.0;
        self.target_squash_y = 1.0;
        self.drag_vel_x = 0.0;
        self.prev_drag_pos_x = self.pos_x;
        self.pendulum_angle = 0.0;
        self.pendulum_vel = 0.0;
        self.vel_x = 0.0;
        self.dizzy_after_land = false;
        self.enter_state(CompanionState::Drag, 999.0, area);
        if rand::thread_rng().gen::<f32>() < 0.6 {
            self.say(&manifest.phrases.drag, 2.0);
        }
    }

    pub fn on_drag_release(&mut self, area: WorkArea) {
        if self.closing {
            return;
        }
        let carry_vx = (self.drag_vel_x * 0.42).clamp(-860.0, 860.0);
        let carry_tilt = self.pendulum_angle;
        let was_shaken = self.drag_shake_energy > 780.0;
        self.drag_shake_energy = 0.0;
        self.pendulum_angle = 0.0;
        self.pendulum_vel = 0.0;
        let floor = self.floor_y(area);
        let max_hide_y = floor + self.hide_depth_px();
        // If pushed below the bottom edge, never stay buried: tuck playfully 1/3 down!
        if self.pos_y > floor + 12.0 {
            self.pos_y = max_hide_y;
            self.vel_x = 0.0;
            self.vel_y = 0.0;
            self.tilt_deg = 0.0;
            self.trigger_squash(1.10, 0.90);
            self.enter_state(CompanionState::Hiding, 9999.0, area);
            self.spawn_burst(ParticleKind::Sparkle, 4);
            self.say_custom(tr("Shhh… me escondí~"), 2.5);
            return;
        }
        if self.settings.gravity
            && (self.pos_y < floor - 4.0 || carry_vx.abs() > 320.0)
        {
            self.fall_start_y = self.pos_y;
            self.dizzy_after_land = was_shaken;
            self.enter_state(CompanionState::Fall, 5.0, area);
            self.vel_x = carry_vx;
            self.tilt_deg = carry_tilt * 0.65;
            if self.pos_y >= floor - 4.0 {
                // Small toss arc if flung sideways along the floor
                self.vel_y = -220.0;
            }
        } else if was_shaken {
            self.enter_state(CompanionState::Angry, 2.6, area);
            self.say_custom(tr("¡Ey, me mareaste!"), 2.6);
        } else {
            if self.settings.gravity {
                self.pos_y = floor;
            } else {
                self.pos_y = self.pos_y.min(max_hide_y);
            }
            self.trigger_squash(1.14, 0.86);
            if self.study_mode != StudyTimerMode::Off {
                self.enter_state(CompanionState::Studying, 9999.0, area);
            } else {
                let dur = self.next_idle_duration();
                self.enter_state(CompanionState::Idle, dur, area);
            }
        }
    }

    pub fn on_hover(&mut self, hx: f32, hy: f32, area: WorkArea, manifest: &CharacterManifest) {
        if self.closing {
            return;
        }
        let head_top = self.pad_top as f32;
        let head_bottom = head_top + self.settings.size as f32 * 0.58;
        if hy >= head_top && hy <= head_bottom && self.pet_cooldown <= 0.0 {
            if let Some(prev) = self.last_hover_x {
                let delta = (hx - prev).abs();
                if delta > 2.0 && delta < 60.0 {
                    self.pet_accumulator += delta;
                    if self.pet_accumulator >= 150.0 {
                        self.pet_accumulator = 0.0;
                        self.pet_cooldown = 2.4;
                        if self.state == CompanionState::Sleep {
                            self.trigger_gesture(CompanionState::Happy, false, area, manifest);
                            self.say(&manifest.phrases.wake, 2.6);
                        } else if (self.state == CompanionState::Music && manifest.music_silent)
                            || self.state == CompanionState::Watching
                        {
                            self.trigger_squash(1.12, 0.90);
                            self.spawn_burst(ParticleKind::Heart, 5);
                        } else {
                            self.trigger_gesture(CompanionState::Shy, true, area, manifest);
                        }
                    }
                }
            }
            self.last_hover_x = Some(hx);
        } else {
            self.last_hover_x = None;
        }
    }

    pub fn set_size(&mut self, new_size: i32, area: WorkArea) {
        let old_bottom = self.pos_y + self.window_height() as f32;
        let old_cx = self.pos_x + self.window_width() as f32 * 0.5;
        self.settings.size = new_size;
        self.settings.save();
        self.pos_x = old_cx - self.window_width() as f32 * 0.5;
        self.pos_y = old_bottom - self.window_height() as f32;
        self.clamp_to_area(area);
        self.trigger_squash(1.12, 0.88);
    }

    pub fn clamp_to_area(&mut self, area: WorkArea) {
        let min_x = (area.left - self.pad_x + 8) as f32;
        let max_x = (area.right - self.window_width() + self.pad_x - 8) as f32;
        self.pos_x = self.pos_x.clamp(min_x, max_x.max(min_x));
        let floor = self.floor_y(area);
        let max_hide_y = floor + self.hide_depth_px();
        if self.state == CompanionState::Hiding {
            self.pos_y = max_hide_y;
        } else if self.settings.gravity
            && !matches!(self.state, CompanionState::Drag | CompanionState::Fall)
        {
            self.pos_y = floor;
        } else if self.state != CompanionState::Drag {
            self.pos_y = self.pos_y.min(max_hide_y);
        }
    }

    pub fn tick(
        &mut self,
        dt: f32,
        area: WorkArea,
        activity: &ActivityStatus,
        manifest: &CharacterManifest,
    ) -> bool {
        let clock_dt = dt.clamp(0.0, 1.0);
        let phys_dt = dt.clamp(0.0, 0.05);
        let mut moved = false;

        self.anim_time += clock_dt;
        self.state_timer += clock_dt;
        self.pet_cooldown = (self.pet_cooldown - clock_dt).max(0.0);
        self.pet_accumulator = (self.pet_accumulator - clock_dt * 110.0).max(0.0);
        self.bubble_timer = (self.bubble_timer - clock_dt).max(0.0);
        self.link_chat.tick(clock_dt);
        if self.bubble_timer == 0.0 {
            self.important_bubble = false;
        }
        if self.click_spam_timer > 0.0 {
            self.click_spam_timer = (self.click_spam_timer - clock_dt).max(0.0);
            if self.click_spam_timer == 0.0 {
                self.click_spam_count = 0;
            }
        }

        let k_sq = 1.0 - (-12.0 * phys_dt).exp();
        self.squash_x += (self.target_squash_x - self.squash_x) * k_sq;
        self.squash_y += (self.target_squash_y - self.squash_y) * k_sq;

        // Study Mode timer tick (uses wall-clock dt so timers stay accurate at 66 ms / 250 ms)
        if self.study_running && !self.closing {
            match self.study_mode {
                StudyTimerMode::Stopwatch => {
                    self.study_secs += clock_dt;
                }
                StudyTimerMode::Countdown => {
                    self.study_secs -= clock_dt;
                    if self.study_secs <= 0.0 {
                        self.study_secs = 0.0;
                        self.study_running = false;
                        self.timer_just_finished = true;
                        self.enter_state(CompanionState::Jump, 3.2, area);
                        self.spawn_burst(ParticleKind::Heart, 7);
                        self.spawn_burst(ParticleKind::Sparkle, 6);
                        self.say_custom(tr("¡Tiempo terminado!"), 4.0);
                    }
                }
                StudyTimerMode::PomodoroFocus => {
                    self.study_secs -= clock_dt;
                    if self.study_secs <= 0.0 {
                        self.pomodoro_completed += 1;
                        self.study_mode = StudyTimerMode::PomodoroBreak;
                        self.study_secs = self.pomodoro_break_secs();
                        self.timer_just_finished = true;
                        self.enter_state(CompanionState::Jump, 3.0, area);
                        self.spawn_burst(ParticleKind::Heart, 7);
                        self.spawn_burst(ParticleKind::Sparkle, 5);
                        let bmin = self.settings.pomodoro_break_mins;
                        self.say_custom(&trf("¡Descanso de {0} min!", &[&bmin]), 4.0);
                    }
                }
                StudyTimerMode::PomodoroBreak => {
                    self.study_secs -= clock_dt;
                    if self.study_secs <= 0.0 {
                        self.study_mode = StudyTimerMode::PomodoroFocus;
                        self.study_secs = self.pomodoro_focus_secs();
                        self.timer_just_finished = true;
                        self.enter_state(CompanionState::Studying, 9999.0, area);
                        self.spawn_burst(ParticleKind::Sparkle, 5);
                        let fmin = self.settings.pomodoro_focus_mins;
                        self.say_custom(&trf("¡A enfocarnos {0} min!", &[&fmin]), 3.5);
                    }
                }
                StudyTimerMode::Off => {}
            }
        }

        // Smart Activity Auto-Detection
        let manual_locked = self.manual_music_mode
            || self.manual_watching_mode
            || self.manual_peeking_mode
            || self.manual_study_pose
            || self.manual_gaming_mode;

        if activity.kind == ActivityKind::Gaming && !activity.game_name.trim().is_empty() {
            self.active_game_name = activity.game_name.trim().to_string();
        } else if self.state != CompanionState::Gaming && !self.manual_gaming_mode {
            self.active_game_name.clear();
        }
        if activity.kind == ActivityKind::Music && !activity.title.trim().is_empty() {
            self.active_track_title = activity.title.trim().to_string();
            self.active_track_artist = activity.artist.trim().to_string();
        } else if self.state != CompanionState::Music && !self.manual_music_mode {
            self.active_track_title.clear();
            self.active_track_artist.clear();
        }

        let keep_llm_gesture = self.llm_gesture_active
            && self.state_timer < self.state_duration
            && !self.should_dnd();
        if !manual_locked
            && !keep_llm_gesture
            && !matches!(
                self.state,
                CompanionState::IntroWave
                    | CompanionState::OutroWave
                    | CompanionState::Drag
                    | CompanionState::Fall
                    | CompanionState::HardLand
            )
        {
            let target_auto = if self.should_dnd() {
                // During Pomodoro Focus + DND, stay calmly in Study mode without distractions
                Some(CompanionState::Studying)
            } else {
                match activity.kind {
                    ActivityKind::Gaming if self.settings.auto_activity => {
                        Some(CompanionState::Gaming)
                    }
                    ActivityKind::Watching if self.settings.auto_activity => {
                        Some(CompanionState::Watching)
                    }
                    ActivityKind::Music if self.settings.auto_music => Some(CompanionState::Music),
                    ActivityKind::Chatting if self.settings.auto_activity => {
                        Some(CompanionState::Peeking)
                    }
                    ActivityKind::Studying if self.settings.auto_activity => {
                        Some(CompanionState::Studying)
                    }
                    _ => {
                        if self.study_mode == StudyTimerMode::PomodoroBreak
                            && !matches!(self.state, CompanionState::Happy | CompanionState::Jump)
                        {
                            Some(CompanionState::Drinking)
                        } else if self.study_mode != StudyTimerMode::Off
                            && !matches!(self.state, CompanionState::Happy | CompanionState::Jump)
                        {
                            Some(CompanionState::Studying)
                        } else {
                            None
                        }
                    }
                }
            };

            if let Some(desired) = target_auto {
                let protect_happy =
                    self.study_mode != StudyTimerMode::Off && self.state == CompanionState::Happy;
                if self.state != desired && !protect_happy {
                    if self.state == CompanionState::Hiding {
                        self.pos_y = self.floor_y(area);
                    }
                    self.enter_state(desired, 9999.0, area);
                    match desired {
                        CompanionState::Gaming => {
                            if self.settings.show_bubbles
                                && !self.active_game_name.is_empty()
                                && !self.should_dnd()
                                && !self.has_important_bubble()
                            {
                                let msg = trf("¡A jugar {0}! 🎮", &[&self.active_game_name]);
                                self.bubble_text = msg;
                                self.bubble_timer = 4.2;
                            } else {
                                self.clear_chatter();
                            }
                            self.trigger_squash(0.92, 1.10);
                            self.spawn_burst(ParticleKind::Sparkle, 4);
                        }
                        CompanionState::Music => {
                            if manifest.music_silent {
                                self.clear_chatter();
                            }
                            self.trigger_squash(0.92, 1.10);
                            self.spawn_burst(ParticleKind::MusicNote, 4);
                        }
                        CompanionState::Watching => {
                            self.clear_chatter();
                            self.trigger_squash(1.08, 0.92);
                        }
                        CompanionState::Peeking => {
                            self.clear_chatter();
                            self.trigger_squash(0.94, 1.08);
                        }
                        CompanionState::Studying => {
                            self.trigger_squash(1.05, 0.95);
                        }
                        _ => {}
                    }
                }
            } else if matches!(
                self.state,
                CompanionState::Gaming
                    | CompanionState::Music
                    | CompanionState::Watching
                    | CompanionState::Peeking
                    | CompanionState::Studying
            ) {
                self.trigger_squash(1.06, 0.94);
                let dur = self.next_idle_duration();
                self.enter_state(CompanionState::Idle, dur, area);
            }
        }

        if self.state == CompanionState::Idle {
            self.blink_timer += clock_dt;
            if !self.is_blinking && self.blink_timer >= self.next_blink_in {
                self.is_blinking = true;
                self.blink_timer = 0.0;
                self.double_blink_pending = rand::thread_rng().gen::<f32>() < 0.22;
            } else if self.is_blinking && self.blink_timer >= 0.14 {
                self.is_blinking = false;
                self.blink_timer = 0.0;
                if self.double_blink_pending {
                    self.double_blink_pending = false;
                    self.next_blink_in = 0.14;
                } else {
                    self.next_blink_in = rand::thread_rng().gen_range(2.8..5.8);
                }
            }
        } else {
            self.is_blinking = false;
        }

        match self.state {
            CompanionState::IntroWave => {
                let fade_t = (self.state_timer / 0.45).min(1.0);
                let ease = 1.0 - (1.0 - fade_t).powi(3);
                self.visual_opacity = ease;
                self.slide_offset_y = (1.0 - ease) * 44.0;
                self.tilt_deg = (self.state_timer * 9.5).sin() * 9.5;
                self.hop_offset_y = -(self.state_timer * 4.75).sin().abs() * 10.0;
                self.target_squash_x = 1.0 + (self.state_timer * 9.5).sin() * 0.03;
                self.target_squash_y = 1.0 - (self.state_timer * 9.5).sin() * 0.03;
                if self.state_timer >= self.state_duration {
                    self.visual_opacity = 1.0;
                    self.slide_offset_y = 0.0;
                    self.target_squash_x = 1.0;
                    self.target_squash_y = 1.0;
                    let dur = self.next_idle_duration();
                    self.enter_state(CompanionState::Idle, dur, area);
                }
            }
            CompanionState::OutroWave => {
                self.tilt_deg = (self.state_timer * 9.2).sin() * 10.5;
                self.hop_offset_y = -(self.state_timer * 4.6).sin().abs() * 8.0;
                self.target_squash_x = 1.0 + (self.state_timer * 9.2).sin() * 0.03;
                self.target_squash_y = 1.0 - (self.state_timer * 9.2).sin() * 0.03;
                let fade_start = self.state_duration - 0.55;
                if self.state_timer >= fade_start {
                    let p = ((self.state_timer - fade_start) / 0.55).min(1.0);
                    self.visual_opacity = (1.0 - p).max(0.0);
                    self.slide_offset_y = p * p * 42.0;
                } else {
                    self.visual_opacity = 1.0;
                    self.slide_offset_y = 0.0;
                }
                if self.state_timer >= self.state_duration {
                    self.should_exit = true;
                }
            }
            CompanionState::Music => {
                self.visual_opacity = 1.0;
                self.slide_offset_y = 0.0;
                if manifest.music_silent {
                    self.clear_chatter();
                }
                let energy = if activity.is_playing {
                    (activity.peak * 2.2).clamp(0.25, 1.0)
                } else {
                    0.55
                };
                let tempo = 6.2 + energy * 2.4;
                self.music_phase += phys_dt * tempo;
                let beat = self.music_phase.sin().abs();
                self.tilt_deg = (self.music_phase * 0.5).sin() * (6.5 + energy * 3.5);
                self.hop_offset_y = -beat * (7.0 + energy * 8.0);
                self.target_squash_x = 1.0 + (1.0 - beat) * (0.045 + energy * 0.03);
                self.target_squash_y = 1.0 - (1.0 - beat) * (0.045 + energy * 0.03);

                self.music_hype_timer += clock_dt;
                if self.music_hype_timer >= 11.5 {
                    self.music_hype_timer = 0.0;
                }
                self.particle_spawn_timer += clock_dt;
                if self.particle_spawn_timer >= 0.78 {
                    self.particle_spawn_timer = 0.0;
                    self.spawn_burst(ParticleKind::MusicNote, 1);
                }
            }
            CompanionState::Watching => {
                self.visual_opacity = 1.0;
                self.slide_offset_y = 0.0;
                self.clear_chatter();
                self.hop_offset_y = 0.0;
                self.tilt_deg = (self.anim_time * 1.5).sin() * 2.2;
                let munch = ((self.anim_time * 3.2).sin().max(0.0)).powi(3);
                self.target_squash_x = 1.0 + munch * 0.028;
                self.target_squash_y = 1.0 - munch * 0.025;
            }
            CompanionState::Peeking => {
                self.visual_opacity = 1.0;
                self.slide_offset_y = 0.0;
                let sway = (self.anim_time * 2.2).sin();
                self.tilt_deg = -4.5 + sway * 4.2;
                let tiptoe = ((self.anim_time * 1.6).sin().max(0.0)).powi(2);
                self.hop_offset_y = -tiptoe * 5.0;
                self.target_squash_x = 1.0 - tiptoe * 0.02;
                self.target_squash_y = 1.0 + tiptoe * 0.03;
            }
            CompanionState::Studying => {
                self.visual_opacity = 1.0;
                self.slide_offset_y = 0.0;
                self.study_pose_timer += clock_dt;
                if self.study_pose_timer >= 14.0 {
                    self.study_pose_timer = 0.0;
                }
                let is_curious = self.study_pose_timer >= 10.0;
                self.hop_offset_y = 0.0;
                self.tilt_deg = if is_curious {
                    (self.anim_time * 2.1).sin() * 3.2
                } else {
                    (self.anim_time * 1.2).sin() * 1.5
                };
                self.target_squash_x = 1.0;
                self.target_squash_y = 1.0;
            }
            CompanionState::Gaming => {
                self.visual_opacity = 1.0;
                self.slide_offset_y = 0.0;
                // Focused, lively controller-mashing micro-bob
                let mash = (self.anim_time * 8.5).sin().abs();
                self.hop_offset_y = -mash * 3.8;
                self.tilt_deg = (self.anim_time * 3.6).sin() * 4.5;
                self.target_squash_x = 1.0 + mash * 0.025;
                self.target_squash_y = 1.0 - mash * 0.022;
                self.particle_spawn_timer += clock_dt;
                if self.particle_spawn_timer >= 2.2 {
                    self.particle_spawn_timer = 0.0;
                    self.spawn_burst(ParticleKind::Sparkle, 1);
                }
            }
            CompanionState::Drag => {
                self.visual_opacity = 1.0;
                self.slide_offset_y = 0.0;
                // Polling-rate-independent cursor velocity & inertial acceleration
                let safe_dt = phys_dt.max(0.001);
                let inst_vx =
                    ((self.pos_x - self.prev_drag_pos_x) / safe_dt).clamp(-3200.0, 3200.0);
                self.prev_drag_pos_x = self.pos_x;
                let prev_vx = self.drag_vel_x;
                let smooth_k = 1.0 - (-24.0 * phys_dt).exp();
                self.drag_vel_x += (inst_vx - self.drag_vel_x) * smooth_k;
                let accel_x = ((self.drag_vel_x - prev_vx) / safe_dt).clamp(-26000.0, 26000.0);

                // Real top-pivot damped harmonic pendulum driven by horizontal inertia!
                // Moving/accelerating right (+X) lags the hanging body left (+clockwise deg).
                let ang_rad = self.pendulum_angle.to_radians();
                let restoring = -78.0 * ang_rad.sin().to_degrees();
                let damping = -4.0 * self.pendulum_vel;
                let inertia_torque =
                    (accel_x * 0.022 + self.drag_vel_x * 0.145).clamp(-1900.0, 1900.0);
                self.pendulum_vel += (restoring + damping + inertia_torque) * phys_dt;
                self.pendulum_vel = self.pendulum_vel.clamp(-560.0, 560.0);
                self.pendulum_angle += self.pendulum_vel * phys_dt;
                if self.pendulum_angle > 44.0 {
                    self.pendulum_angle = 44.0;
                    if self.pendulum_vel > 0.0 {
                        self.pendulum_vel *= -0.35;
                    }
                } else if self.pendulum_angle < -44.0 {
                    self.pendulum_angle = -44.0;
                    if self.pendulum_vel < 0.0 {
                        self.pendulum_vel *= -0.35;
                    }
                }
                self.tilt_deg = self.pendulum_angle;

                // Subtle inertial stretch when swinging fast
                let swing_g = ((self.pendulum_vel.abs() / 420.0)
                    + (self.drag_vel_x.abs() / 2200.0))
                    .min(1.0);
                self.target_squash_x = 1.0 - swing_g * 0.055;
                self.target_squash_y = 1.0 + swing_g * 0.075;

                // Accumulate shake energy for dizzy/angry reaction
                self.drag_shake_energy = (self.drag_shake_energy * (-1.6 * phys_dt).exp())
                    + (self.pendulum_vel.abs() * 0.85 + self.drag_vel_x.abs() * 0.45) * phys_dt;
            }
            CompanionState::Fall => {
                let floor = self.floor_y(area);
                let min_x = (area.left - self.pad_x + 8) as f32;
                let max_x = (area.right - self.window_width() + self.pad_x - 8) as f32;

                self.vel_y += 1650.0 * phys_dt;
                self.pos_y += self.vel_y * phys_dt;
                self.pos_x += self.vel_x * phys_dt;
                self.vel_x *= (-1.8 * phys_dt).exp();

                // Soft elastic bounce off left/right screen edges if flung
                if self.pos_x < min_x {
                    self.pos_x = min_x;
                    self.vel_x = self.vel_x.abs() * 0.55;
                    self.trigger_squash(0.86, 1.14);
                } else if self.pos_x > max_x.max(min_x) {
                    self.pos_x = max_x.max(min_x);
                    self.vel_x = -self.vel_x.abs() * 0.55;
                    self.trigger_squash(0.86, 1.14);
                }

                let target_fall_tilt = (self.vel_x * 0.028).clamp(-22.0, 22.0);
                let kt = 1.0 - (-7.0 * phys_dt).exp();
                self.tilt_deg += (target_fall_tilt - self.tilt_deg) * kt;
                moved = true;

                if self.pos_y >= floor {
                    self.pos_y = floor;
                    self.vel_y = 0.0;
                    self.vel_x = 0.0;
                    let drop_height = (floor - self.fall_start_y).max(0.0);
                    if drop_height >= manifest.high_drop_threshold_px()
                        && manifest.supports_high_drop_reaction()
                    {
                        self.dizzy_after_land = false;
                        self.trigger_squash(1.34, 0.68);
                        self.spawn_burst(ParticleKind::Sparkle, 7);
                        self.enter_state(CompanionState::HardLand, 2.4, area);
                        self.say(manifest.high_drop_phrases(), 2.8);
                    } else if self.dizzy_after_land {
                        self.dizzy_after_land = false;
                        self.trigger_squash(1.22, 0.78);
                        self.spawn_burst(ParticleKind::Sparkle, 3);
                        self.enter_state(CompanionState::Angry, 2.6, area);
                        self.say_custom(tr("¡Ey, me mareaste!"), 2.6);
                    } else {
                        self.trigger_squash(1.22, 0.78);
                        self.spawn_burst(ParticleKind::Sparkle, 3);
                        if self.study_mode != StudyTimerMode::Off {
                            self.enter_state(CompanionState::Studying, 9999.0, area);
                        } else {
                            let dur = self.next_idle_duration();
                            self.enter_state(CompanionState::Idle, dur, area);
                        }
                    }
                }
            }
            CompanionState::HardLand => {
                self.visual_opacity = 1.0;
                self.slide_offset_y = 0.0;
                self.target_squash_x = 1.0;
                self.target_squash_y = 1.0;
                let decay = (-self.state_timer * 2.2).exp();
                self.tilt_deg = (self.state_timer * 26.0).sin() * 6.5 * decay;
                self.hop_offset_y = 0.0;
                if self.state_timer >= self.state_duration {
                    self.tilt_deg = 0.0;
                    if self.study_mode != StudyTimerMode::Off {
                        self.enter_state(CompanionState::Studying, 9999.0, area);
                    } else {
                        let dur = self.next_idle_duration();
                        self.enter_state(CompanionState::Idle, dur, area);
                    }
                }
            }
            CompanionState::Walk | CompanionState::Run => {
                let is_run = self.state == CompanionState::Run;
                let dx = self.walk_target_x - self.pos_x;
                let dist = dx.abs();
                if dist <= 4.0 || self.state_timer >= self.state_duration {
                    if dist <= 4.0 {
                        self.pos_x = self.walk_target_x;
                        moved = true;
                    }
                    self.hop_offset_y = 0.0;
                    self.tilt_deg = 0.0;
                    self.trigger_squash(1.08, 0.92);
                    let dur = self.next_idle_duration();
                    self.enter_state(CompanionState::Idle, dur, area);
                } else {
                    let dir = if dx > 0.0 { 1.0 } else { -1.0 };
                    self.facing_right = dir > 0.0;
                    let step = dist.min(self.walk_speed * phys_dt);
                    self.pos_x += dir * step;
                    self.walk_phase += phys_dt * if is_run { 11.5 } else { 7.8 };
                    let bounce = self.walk_phase.sin().abs();
                    self.hop_offset_y = -bounce * if is_run { 15.0 } else { 11.0 };
                    self.tilt_deg = self.walk_phase.sin() * if is_run { 7.2 } else { 5.2 };
                    self.target_squash_x = 1.0 + (1.0 - bounce) * 0.045;
                    self.target_squash_y = 1.0 - (1.0 - bounce) * 0.045;
                    if self.settings.gravity {
                        let floor = self.floor_y(area);
                        let dy = floor - self.pos_y;
                        if dy.abs() > 1.0 {
                            self.pos_y += dy * (phys_dt * 10.0).min(1.0);
                        }
                    }
                    self.clamp_to_area(area);
                    moved = true;
                }
            }
            CompanionState::Wave => {
                self.target_squash_x = 1.0;
                self.target_squash_y = 1.0;
                self.tilt_deg = (self.state_timer * 8.5).sin() * 7.5;
                self.hop_offset_y = -(self.state_timer * 4.5).sin().abs() * 7.0;
                if self.state_timer >= self.state_duration {
                    let dur = self.next_idle_duration();
                    self.enter_state(CompanionState::Idle, dur, area);
                }
            }
            CompanionState::Happy | CompanionState::Jump => {
                self.target_squash_x = 1.0;
                self.target_squash_y = 1.0;
                let amp = if self.state == CompanionState::Jump {
                    30.0
                } else {
                    24.0
                };
                let j = (self.state_timer * 6.2).sin().abs();
                self.hop_offset_y = -j * amp;
                self.tilt_deg = (self.state_timer * 6.2).sin() * 5.0;
                if self.state_timer >= self.state_duration {
                    self.hop_offset_y = 0.0;
                    self.trigger_squash(1.14, 0.86);
                    if self.study_mode == StudyTimerMode::PomodoroBreak {
                        self.enter_state(CompanionState::Drinking, 9999.0, area);
                    } else if self.study_mode != StudyTimerMode::Off {
                        self.enter_state(CompanionState::Studying, 9999.0, area);
                    } else {
                        let dur = self.next_idle_duration();
                        self.enter_state(CompanionState::Idle, dur, area);
                    }
                }
            }
            CompanionState::Shy => {
                self.target_squash_x = 1.0;
                self.target_squash_y = 1.0;
                self.tilt_deg = (self.state_timer * 3.8).sin() * 4.5;
                self.hop_offset_y = 0.0;
                if self.state_timer >= self.state_duration {
                    let dur = self.next_idle_duration();
                    self.enter_state(CompanionState::Idle, dur, area);
                }
            }
            CompanionState::Pout => {
                self.target_squash_x = 1.02;
                self.target_squash_y = 0.98;
                self.tilt_deg = -4.0 + (self.state_timer * 2.5).sin() * 1.8;
                self.hop_offset_y = 0.0;
                if self.state_timer >= self.state_duration {
                    let dur = self.next_idle_duration();
                    self.enter_state(CompanionState::Idle, dur, area);
                }
            }
            CompanionState::Angry => {
                self.target_squash_x = 1.0;
                self.target_squash_y = 1.0;
                // Cute angry little tremble + stomp!
                self.tilt_deg = (self.state_timer * 26.0).sin() * 4.8;
                self.hop_offset_y = -(self.state_timer * 13.0).sin().abs() * 8.0;
                if self.state_timer >= self.state_duration {
                    let dur = rand::thread_rng().gen_range(3.0..6.0);
                    self.enter_state(CompanionState::Pout, 2.5_f32.min(dur), area);
                }
            }
            CompanionState::Surprised => {
                self.target_squash_x = 1.0;
                self.target_squash_y = 1.0;
                let decay = (1.0 - self.state_timer / self.state_duration).max(0.0);
                self.hop_offset_y = -(self.state_timer * 10.0).sin().abs() * 14.0 * decay;
                self.tilt_deg = (self.state_timer * 14.0).sin() * 5.0 * decay;
                if self.state_timer >= self.state_duration {
                    let dur = self.next_idle_duration();
                    self.enter_state(CompanionState::Idle, dur, area);
                }
            }
            CompanionState::Cry => {
                self.target_squash_x = 1.0;
                self.target_squash_y = 1.0;
                self.tilt_deg = (self.state_timer * 7.5).sin() * 3.0;
                self.hop_offset_y = 0.0;
                if self.state_timer >= self.state_duration {
                    let dur = self.next_idle_duration();
                    self.enter_state(CompanionState::Idle, dur, area);
                }
            }
            CompanionState::SittingIdle | CompanionState::Relax | CompanionState::Curious => {
                self.visual_opacity = 1.0;
                self.slide_offset_y = 0.0;
                self.target_squash_x = 1.0;
                self.target_squash_y = 1.0;
                self.tilt_deg = (self.anim_time * 1.1).sin() * 1.5;
                self.hop_offset_y = 0.0;
                if self.state_timer >= self.state_duration {
                    let dur = self.next_idle_duration();
                    self.enter_state(CompanionState::Idle, dur, area);
                }
            }
            CompanionState::Drinking | CompanionState::Snack => {
                self.visual_opacity = 1.0;
                self.slide_offset_y = 0.0;
                let chew = ((self.anim_time * 3.0).sin().max(0.0)).powi(3);
                self.target_squash_x = 1.0 + chew * 0.025;
                self.target_squash_y = 1.0 - chew * 0.022;
                self.tilt_deg = (self.anim_time * 1.4).sin() * 2.0;
                self.hop_offset_y = 0.0;
                if self.study_mode != StudyTimerMode::PomodoroBreak
                    && self.state_timer >= self.state_duration
                {
                    let dur = self.next_idle_duration();
                    self.enter_state(CompanionState::Idle, dur, area);
                }
            }
            CompanionState::Wink => {
                self.target_squash_x = 1.0;
                self.target_squash_y = 1.0;
                self.tilt_deg = (self.state_timer * 3.0).sin() * 3.8;
                self.hop_offset_y = 0.0;
                if self.state_timer >= self.state_duration {
                    let dur = self.next_idle_duration();
                    self.enter_state(CompanionState::Idle, dur, area);
                }
            }
            CompanionState::Dance => {
                self.dance_phase += phys_dt * 7.2;
                let beat = self.dance_phase.sin().abs();
                self.hop_offset_y = -beat * 14.0;
                self.tilt_deg = self.dance_phase.sin() * 9.0;
                self.target_squash_x = 1.0 + (1.0 - beat) * 0.07;
                self.target_squash_y = 1.0 - (1.0 - beat) * 0.07;
                self.particle_spawn_timer += clock_dt;
                if self.particle_spawn_timer >= 0.72 {
                    self.particle_spawn_timer = 0.0;
                    self.spawn_burst(ParticleKind::MusicNote, 1);
                }
                if self.state_timer >= self.state_duration {
                    self.target_squash_x = 1.0;
                    self.target_squash_y = 1.0;
                    let dur = self.next_idle_duration();
                    self.enter_state(CompanionState::Idle, dur, area);
                }
            }
            CompanionState::Sleep => {
                self.target_squash_x = 1.0;
                self.target_squash_y = 1.0;
                self.tilt_deg = (self.anim_time * 1.1).sin() * 1.5;
                self.hop_offset_y = 0.0;
                self.particle_spawn_timer += clock_dt;
                if self.particle_spawn_timer >= 1.35 {
                    self.particle_spawn_timer = 0.0;
                    self.spawn_burst(ParticleKind::Zzz, 1);
                }
                if self.state_timer >= self.state_duration {
                    let dur = self.next_idle_duration();
                    self.enter_state(CompanionState::Idle, dur, area);
                }
            }
            CompanionState::Hiding => {
                self.visual_opacity = 1.0;
                self.slide_offset_y = 0.0;
                self.target_squash_x = 1.02;
                self.target_squash_y = 0.98;
                self.tilt_deg = (self.anim_time * 1.6).sin() * 2.4;
                self.hop_offset_y = (self.anim_time * 2.1).sin() * 2.2;
                self.pos_y = self.floor_y(area) + self.hide_depth_px();
            }
            CompanionState::Idle => {
                self.visual_opacity = 1.0;
                self.slide_offset_y = 0.0;
                self.target_squash_x = 1.0;
                self.target_squash_y = 1.0;
                self.tilt_deg = (self.anim_time * 1.4).sin() * 1.2;
                self.hop_offset_y = 0.0;
                if self.state_timer >= self.state_duration {
                    self.choose_next_autonomous_behavior(area, manifest);
                }
            }
        }

        // Microkernel .chibiext plugin host dispatch (0 CPU when no plugins are enabled)
        if !self.closing && self.plugins.active_count() > 0 {
            let suppress = self.should_dnd()
                || matches!(
                    self.state,
                    CompanionState::IntroWave
                        | CompanionState::OutroWave
                        | CompanionState::Drag
                        | CompanionState::Fall
                        | CompanionState::HardLand
                );
            let mut actions = self.plugins.dispatch(&PluginEvent::Tick {
                clock_dt,
                suppress,
                birthday: self.settings.birthday,
            });
            if !suppress {
                actions.extend(self.plugins.startup());
                actions.extend(self.plugins.observe_activity(activity.kind));
            }
            if self.timer_just_finished {
                actions.extend(self.plugins.dispatch(&PluginEvent::PomodoroFinished));
            }
            self.apply_plugin_actions(actions, area);
        }

        // Wellness & active break reminders (wall-clock dt, zero overhead when disabled)
        if !self.closing {
            let suppress_wellness = self.should_dnd()
                || matches!(
                    self.state,
                    CompanionState::IntroWave
                        | CompanionState::OutroWave
                        | CompanionState::Drag
                        | CompanionState::Fall
                        | CompanionState::HardLand
                );
            if let Some(kind) =
                self.wellness
                    .tick(clock_dt, &self.settings.wellness, suppress_wellness)
            {
                self.trigger_wellness(kind, area);
            }
        }

        // Desktop weather ambient particles (rain, snow, sun rays, smog)
        if !self.closing
            && self.settings.weather.enabled
            && self.settings.weather.particles_enabled
            && self.settings.performance.particles_enabled
        {
            self.weather_particle_timer += clock_dt;
            let interval = match self.weather_kind {
                Some(WeatherKind::Rain | WeatherKind::Storm) => 0.14,
                Some(WeatherKind::Snow) => 0.30,
                Some(WeatherKind::Clear) => 0.55,
                _ if self.weather_polluted => 0.55,
                _ => 999.0,
            };
            if self.weather_particle_timer >= interval {
                self.weather_particle_timer = 0.0;
                self.spawn_weather_particle();
            }
        }

        // Mini-interactions / Desktop toy physics & chase-catch
        if !self.closing && self.active_toy.is_some() {
            if self.tick_active_toy(phys_dt, area, manifest) {
                moved = true;
            }
        }

        let anim_t = self.anim_time;
        self.particles.retain_mut(|p| {
            p.life -= clock_dt;
            if p.life > 0.0 {
                p.x += (p.vx + (anim_t * 4.5 + p.wobble_phase).sin() * p.wobble_amp) * phys_dt;
                p.y += p.vy * phys_dt;
                true
            } else {
                false
            }
        });

        moved
    }

    pub fn run_plugin_command(&mut self, command: &PluginMenuCommand, area: WorkArea) {
        let actions = self.plugins.run_command(command);
        self.apply_plugin_actions(actions, area);
    }

    pub fn apply_plugin_actions(&mut self, actions: Vec<PluginAction>, area: WorkArea) {
        for action in actions {
            match action {
                PluginAction::Say { text, secs } => self.say_custom(&text, secs),
                PluginAction::SetPose { state, secs } => self.enter_state(state, secs, area),
                PluginAction::SpawnParticles { kind, count } => self.spawn_burst(kind, count),
                PluginAction::PlaySound => self.wellness_sound_pending = true,
                PluginAction::SpawnToy(kind) => self.spawn_toy(kind, area),
            }
        }
    }

    pub fn spawn_toy(&mut self, kind: ToyKind, area: WorkArea) {
        if self.closing || !self.settings.toys_enabled {
            return;
        }
        let mut rng = rand::thread_rng();
        let w = self.window_width() as f32;
        let from_left = rng.gen_bool(0.5);
        let start_x = if from_left { 26.0 } else { w - 26.0 };
        let start_y = (self.pad_top as f32 - 22.0).max(18.0);
        let vx = if from_left {
            rng.gen_range(95.0..155.0)
        } else {
            -rng.gen_range(95.0..155.0)
        };
        self.facing_right = !from_left;
        self.active_toy = Some(DesktopToy {
            kind,
            x: start_x,
            y: start_y,
            vx,
            vy: -130.0,
            radius: match kind {
                ToyKind::Ball => 12.0,
                ToyKind::Cookie => 11.0,
                ToyKind::Yarn | ToyKind::WateringCan => 13.0,
            },
            bounces: 0,
            life: 6.5,
        });
        self.clear_manual_modes();
        self.enter_state(CompanionState::Run, 4.0, area);
        self.trigger_squash(0.90, 1.12);
    }

    fn tick_active_toy(
        &mut self,
        phys_dt: f32,
        area: WorkArea,
        manifest: &CharacterManifest,
    ) -> bool {
        let Some(mut toy) = self.active_toy.take() else {
            return false;
        };
        let w = self.window_width() as f32;
        let floor_local_y = self.pad_top as f32 + self.settings.size as f32 - toy.radius - 4.0;
        let center_x = w * 0.5;
        let mut moved = false;

        toy.life -= phys_dt;
        toy.vy += 980.0 * phys_dt;
        toy.x += toy.vx * phys_dt;
        toy.y += toy.vy * phys_dt;

        if toy.x < toy.radius + 8.0 {
            toy.x = toy.radius + 8.0;
            toy.vx = toy.vx.abs() * 0.78;
        } else if toy.x > w - toy.radius - 8.0 {
            toy.x = w - toy.radius - 8.0;
            toy.vx = -toy.vx.abs() * 0.78;
        }

        if toy.y >= floor_local_y {
            toy.y = floor_local_y;
            if toy.vy.abs() > 70.0 {
                toy.vy = -toy.vy.abs() * 0.62;
                toy.vx *= 0.84;
                toy.bounces = toy.bounces.saturating_add(1);
            } else {
                toy.vy = 0.0;
                toy.vx *= 0.85;
            }
        }

        // Move companion slightly across the taskbar toward the toy
        let dx = toy.x - center_x;
        self.facing_right = dx >= 0.0;
        let step = dx.signum() * (145.0 * phys_dt).min(dx.abs());
        if step.abs() > 0.1 {
            let min_x = area.left as f32 - self.pad_x as f32 + 6.0;
            let max_x = (area.right - self.window_width()) as f32 + self.pad_x as f32 - 6.0;
            self.pos_x = (self.pos_x + step).clamp(min_x, max_x.max(min_x));
            toy.x -= step * 0.55;
            moved = true;
        }

        let caught = toy.bounces >= 1 && (toy.x - center_x).abs() < 34.0 && (floor_local_y - toy.y).abs() < 42.0;
        if caught {
            self.toy_catch_sound_pending = true;
            match toy.kind {
                ToyKind::Ball => {
                    self.enter_state(CompanionState::Happy, 3.0, area);
                    self.trigger_squash(0.86, 1.18);
                    self.spawn_burst(ParticleKind::Sparkle, 6);
                    self.say_custom(tr("¡La atrapé! ¿Otra vez?"), 2.8);
                }
                ToyKind::Cookie => {
                    self.enter_state(CompanionState::Snack, 5.5, area);
                    self.trigger_squash(1.08, 0.92);
                    self.spawn_burst(ParticleKind::Heart, 5);
                    self.say(&manifest.phrases.snack, 3.0);
                }
                ToyKind::Yarn => {
                    self.enter_state(CompanionState::Wink, 3.0, area);
                    self.trigger_squash(0.88, 1.15);
                    self.spawn_burst(ParticleKind::Heart, 5);
                    self.say_custom(tr("¡Ups! Me enredé con el ovillo"), 2.8);
                }
                ToyKind::WateringCan => {
                    self.enter_state(CompanionState::Curious, 5.0, area);
                    self.trigger_squash(1.06, 0.94);
                    self.spawn_burst(ParticleKind::Sparkle, 6);
                    self.say_custom(tr("¡A regar las plantitas!"), 3.0);
                }
            }
            return moved;
        }

        if toy.life > 0.0 {
            self.active_toy = Some(toy);
        }
        moved
    }

    pub fn trigger_wellness(&mut self, kind: WellnessKind, area: WorkArea) {
        if self.closing {
            return;
        }
        self.wellness_sound_pending = self.settings.wellness.play_sound;
        match kind {
            WellnessKind::Water => {
                self.enter_state(CompanionState::Drinking, 8.0, area);
                self.spawn_burst(ParticleKind::Sparkle, 4);
            }
            WellnessKind::EyeRest => {
                self.enter_state(CompanionState::Relax, 8.0, area);
                self.spawn_burst(ParticleKind::Heart, 3);
            }
            WellnessKind::Stretch => {
                self.enter_state(CompanionState::Jump, 3.5, area);
                self.trigger_squash(0.88, 1.15);
                self.spawn_burst(ParticleKind::Sparkle, 5);
            }
        }
        self.say_custom(kind.message(), 6.5);
    }

    pub fn apply_weather_alert(&mut self, kind: WeatherAlertKind, msg: &str, area: WorkArea) {
        if self.closing {
            return;
        }
        match kind {
            WeatherAlertKind::Pollution | WeatherAlertKind::Rain => {
                self.enter_state(CompanionState::Surprised, 3.2, area);
            }
            WeatherAlertKind::Sun | WeatherAlertKind::Cold => {
                self.enter_state(CompanionState::Wave, 3.6, area);
            }
        }
        self.spawn_burst(ParticleKind::Sparkle, 4);
        self.say_custom(msg, 7.5);
    }

    fn spawn_weather_particle(&mut self) {
        if self.particles.len() >= 32 {
            return;
        }
        let mut rng = rand::thread_rng();
        let w = self.window_width() as f32;
        let x = rng.gen_range(18.0..(w - 18.0).max(20.0));
        let y = rng.gen_range(14.0..(self.pad_top as f32 + 24.0));
        let (kind, vx, vy, life, size, rgba, wobble_amp) = if self.weather_polluted {
            (
                ParticleKind::SmogHaze,
                rng.gen_range(8.0..18.0),
                rng.gen_range(6.0..16.0),
                rng.gen_range(2.2..3.6),
                rng.gen_range(6.0..11.0),
                [195, 175, 130, 145],
                8.0,
            )
        } else {
            match self.weather_kind {
                Some(WeatherKind::Rain | WeatherKind::Storm) => (
                    ParticleKind::RainDrop,
                    -28.0,
                    rng.gen_range(210.0..280.0),
                    rng.gen_range(0.65..1.05),
                    rng.gen_range(9.0..14.0),
                    [125, 195, 255, 200],
                    0.0,
                ),
                Some(WeatherKind::Snow) => (
                    ParticleKind::SnowFlake,
                    rng.gen_range(-10.0..10.0),
                    rng.gen_range(32.0..58.0),
                    rng.gen_range(2.2..3.8),
                    rng.gen_range(4.0..7.5),
                    [235, 245, 255, 220],
                    16.0,
                ),
                Some(WeatherKind::Clear) => (
                    ParticleKind::SunRay,
                    rng.gen_range(-8.0..8.0),
                    rng.gen_range(-14.0..14.0),
                    rng.gen_range(1.4..2.4),
                    rng.gen_range(6.0..10.0),
                    [255, 222, 110, 210],
                    6.0,
                ),
                _ => return,
            }
        };
        self.particles.push(Particle {
            kind,
            x,
            y,
            vx,
            vy,
            life,
            max_life: life,
            size,
            rgba,
            wobble_phase: rng.gen_range(0.0..TAU),
            wobble_amp,
        });
    }

    pub fn current_sprite(&self) -> (SpriteKey, bool) {
        let held = matches!(
            self.state,
            CompanionState::Drag | CompanionState::Fall | CompanionState::HardLand
        );
        if let Some(pose) = self.play_pose.filter(|_| !held) {
            return pose;
        }
        match self.state {
            CompanionState::Drag => (SpriteKey::Drag, false),
            CompanionState::Fall => (SpriteKey::Fall, false),
            CompanionState::HardLand => (SpriteKey::HardLand, false),
            CompanionState::IntroWave | CompanionState::OutroWave | CompanionState::Wave => {
                (SpriteKey::Wave, false)
            }
            CompanionState::Music => {
                let k = if self.music_hype_timer >= 8.8 {
                    SpriteKey::MusicHype
                } else {
                    SpriteKey::Music
                };
                (k, false)
            }
            CompanionState::Watching => (SpriteKey::Popcorn, false),
            CompanionState::Peeking => (SpriteKey::Peek, false),
            CompanionState::Studying => {
                let k = if self.study_pose_timer >= 10.0 {
                    SpriteKey::Curious
                } else {
                    SpriteKey::Study
                };
                (k, false)
            }
            CompanionState::Gaming => (SpriteKey::Gaming, false),
            CompanionState::Hiding => (SpriteKey::Peek, false),
            CompanionState::Walk => (SpriteKey::Walk, !self.facing_right),
            CompanionState::Run => (SpriteKey::Run, !self.facing_right),
            CompanionState::Happy => (SpriteKey::Happy, false),
            CompanionState::Jump => (SpriteKey::Jump, false),
            CompanionState::Wink => (SpriteKey::Wink, false),
            CompanionState::Shy => (SpriteKey::Shy, false),
            CompanionState::Pout => (SpriteKey::Pout, false),
            CompanionState::Angry => (SpriteKey::Angry, false),
            CompanionState::Surprised => (SpriteKey::Surprised, false),
            CompanionState::Cry => (SpriteKey::Cry, false),
            CompanionState::Sleep => (SpriteKey::Sleep, false),
            CompanionState::SittingIdle => (SpriteKey::SittingIdle, false),
            CompanionState::Relax => (SpriteKey::Relax, false),
            CompanionState::Curious => (SpriteKey::Curious, false),
            CompanionState::Drinking => (SpriteKey::Drinking, false),
            CompanionState::Snack => (SpriteKey::Snack, false),
            CompanionState::Dance => {
                let step = ((self.dance_phase / PI) as i32).rem_euclid(4);
                (SpriteKey::Dance, step == 2 || step == 3)
            }
            CompanionState::Idle => (
                if self.is_blinking {
                    SpriteKey::Blink
                } else {
                    SpriteKey::Idle
                },
                false,
            ),
        }
    }

    /// Applies an optional AI-selected pose hint (`[POSE:...]`) safely without interrupting
    /// dragging, falling, Pomodoro focus, or hiding.
    pub fn apply_llm_pose_hint(
        &mut self,
        pose_hint: &str,
        area: WorkArea,
        manifest: &CharacterManifest,
    ) {
        if self.closing
            || self.should_dnd()
            || matches!(
                self.state,
                CompanionState::Drag
                    | CompanionState::Dance
                    | CompanionState::Fall
                    | CompanionState::HardLand
                    | CompanionState::Hiding
                    | CompanionState::IntroWave
                    | CompanionState::OutroWave
            )
        {
            return;
        }
        let target = match pose_hint.trim().to_ascii_lowercase().as_str() {
            "happy" => CompanionState::Happy,
            "shy" => CompanionState::Shy,
            "curious" => CompanionState::Curious,
            "surprised" => CompanionState::Surprised,
            "pout" => CompanionState::Pout,
            "wink" => CompanionState::Wink,
            "dance" => CompanionState::Dance,
            "jump" => CompanionState::Jump,
            _ => return,
        };
        self.trigger_gesture(target, false, area, manifest);
        self.llm_gesture_active = true;
    }

    /// Computes personality-weighted autonomous behavior probabilities so energetic chibis
    /// walk/run/dance more often, cozy chibis nap/relax/sip tea, and curious chibis peek/explore.
    pub fn behavior_weights(
        traits: crate::character::PersonalityTraits,
        allow_move: bool,
    ) -> Vec<(CompanionState, u32)> {
        let t = traits.clamped();
        let e = t.energy as u32;
        let p = t.playfulness as u32;
        let a = t.affection as u32;
        let c = t.curiosity as u32;
        let calm = 100 - e;

        let mut weights = vec![
            (CompanionState::Idle, 10 + calm / 6),
            (CompanionState::SittingIdle, 4 + calm / 5),
            (CompanionState::Drinking, 4 + calm / 6),
            (CompanionState::Snack, 4 + (p + calm) / 14),
            (CompanionState::Relax, 3 + calm / 4),
            (CompanionState::Sleep, 2 + calm / 4),
            (CompanionState::Wave, 3 + a / 7),
            (CompanionState::Happy, 3 + (a + p) / 12),
            (CompanionState::Shy, 2 + a / 10),
            (CompanionState::Wink, 3 + p / 7),
            (CompanionState::Curious, 3 + c / 5),
            (CompanionState::Dance, 2 + (e + p) / 10),
            (CompanionState::Jump, 2 + (e + p) / 12),
        ];
        if allow_move {
            weights.push((CompanionState::Walk, 8 + e / 3));
            weights.push((CompanionState::Run, 2 + e / 5));
        }
        weights
    }

    fn choose_next_autonomous_behavior(&mut self, area: WorkArea, manifest: &CharacterManifest) {
        let mut rng = rand::thread_rng();
        let traits = self
            .settings
            .effective_personality(&self.settings.active_character, manifest);
        let weights = Self::behavior_weights(traits, self.settings.effective_auto_move());
        let total: u32 = weights.iter().map(|(_, w)| *w).sum::<u32>().max(1);
        let mut pick = rng.gen_range(0..total);
        let mut choice = CompanionState::Idle;
        for (st, w) in weights {
            if pick < w {
                choice = st;
                break;
            }
            pick -= w;
        }

        if choice == CompanionState::Idle {
            let dur = self.next_idle_duration();
            self.enter_state(CompanionState::Idle, dur, area);
        } else {
            let chat_prob = 0.08 + (traits.chattiness as f32 / 100.0) * 0.62;
            let show_bubble = rng.gen::<f32>() < chat_prob;
            self.trigger_gesture(choice, show_bubble, area, manifest);
        }
    }

    pub(crate) fn say(&mut self, pool: &[String], duration: f32) {
        if !self.settings.show_bubbles || pool.is_empty() || self.has_important_bubble() {
            return;
        }
        let idx = rand::thread_rng().gen_range(0..pool.len());
        let text = pool[idx].clone();
        self.bubble_timer = self.settings.scaled_bubble_duration(duration, &text);
        self.bubble_text = text;
        // Repeated pets and clicks change the bubble faster than a call lasts.
        if self.last_voice.map_or(true, |t| t.elapsed().as_secs() >= 2) {
            self.last_voice = Some(std::time::Instant::now());
            self.voice_pending = true;
        }
    }

    pub fn say_custom(&mut self, text: &str, duration: f32) {
        if !self.settings.show_bubbles || self.has_important_bubble() {
            return;
        }
        self.bubble_text = text.to_string();
        self.bubble_timer = self.settings.scaled_bubble_duration(duration, text);
    }

    pub fn trigger_squash(&mut self, sx: f32, sy: f32) {
        self.squash_x = sx;
        self.squash_y = sy;
    }

    pub fn spawn_burst(&mut self, kind: ParticleKind, count: usize) {
        if !self.settings.performance.particles_enabled {
            return;
        }
        let mut rng = rand::thread_rng();
        let cx = self.window_width() as f32 * 0.5;
        let top_y = self.pad_top as f32 + self.settings.size as f32 * 0.22;

        for _ in 0..count {
            match kind {
                ParticleKind::Heart => {
                    let colors = [
                        [255, 105, 145, 255],
                        [255, 140, 175, 255],
                        [235, 75, 110, 255],
                    ];
                    let life = rng.gen_range(1.1..1.7);
                    self.particles.push(Particle {
                        kind: ParticleKind::Heart,
                        x: cx
                            + rng.gen_range(
                                -self.settings.size as f32 * 0.28
                                    ..self.settings.size as f32 * 0.28,
                            ),
                        y: top_y + rng.gen_range(-10.0..18.0),
                        vx: rng.gen_range(-34.0..34.0),
                        vy: rng.gen_range(-72.0..-42.0),
                        life,
                        max_life: life,
                        size: rng.gen_range(12.0..17.0),
                        rgba: colors[rng.gen_range(0..colors.len())],
                        wobble_phase: rng.gen_range(0.0..TAU),
                        wobble_amp: rng.gen_range(6.0..14.0),
                    });
                }
                ParticleKind::Sparkle => {
                    let colors = [
                        [255, 215, 95, 255],
                        [255, 238, 150, 255],
                        [255, 180, 120, 255],
                    ];
                    let life = rng.gen_range(0.9..1.4);
                    self.particles.push(Particle {
                        kind: ParticleKind::Sparkle,
                        x: cx
                            + rng.gen_range(
                                -self.settings.size as f32 * 0.30
                                    ..self.settings.size as f32 * 0.30,
                            ),
                        y: top_y + rng.gen_range(-12.0..18.0),
                        vx: rng.gen_range(-40.0..40.0),
                        vy: rng.gen_range(-62.0..-28.0),
                        life,
                        max_life: life,
                        size: rng.gen_range(11.0..16.0),
                        rgba: colors[rng.gen_range(0..colors.len())],
                        wobble_phase: rng.gen_range(0.0..TAU),
                        wobble_amp: rng.gen_range(6.0..12.0),
                    });
                }
                ParticleKind::MusicNote | ParticleKind::MusicBeam => {
                    let colors = [
                        [255, 145, 185, 255],
                        [245, 200, 105, 255],
                        [185, 145, 255, 255],
                    ];
                    let side = if rng.gen::<bool>() { 1.0 } else { -1.0 };
                    let life = rng.gen_range(1.3..2.0);
                    let pk = if rng.gen::<bool>() {
                        ParticleKind::MusicNote
                    } else {
                        ParticleKind::MusicBeam
                    };
                    self.particles.push(Particle {
                        kind: pk,
                        x: cx + side * self.settings.size as f32 * 0.34,
                        y: top_y + rng.gen_range(6.0..26.0),
                        vx: side * rng.gen_range(14.0..32.0),
                        vy: rng.gen_range(-58.0..-36.0),
                        life,
                        max_life: life,
                        size: rng.gen_range(13.0..18.0),
                        rgba: colors[rng.gen_range(0..colors.len())],
                        wobble_phase: rng.gen_range(0.0..TAU),
                        wobble_amp: rng.gen_range(10.0..18.0),
                    });
                }
                ParticleKind::Zzz => {
                    let life = rng.gen_range(1.8..2.4);
                    self.particles.push(Particle {
                        kind: ParticleKind::Zzz,
                        x: cx + rng.gen_range(8.0..self.settings.size as f32 * 0.25),
                        y: top_y + rng.gen_range(-8.0..12.0),
                        vx: rng.gen_range(8.0..20.0),
                        vy: rng.gen_range(-36.0..-24.0),
                        life,
                        max_life: life,
                        size: rng.gen_range(12.0..17.0),
                        rgba: [195, 215, 255, 255],
                        wobble_phase: rng.gen_range(0.0..TAU),
                        wobble_amp: rng.gen_range(6.0..12.0),
                    });
                }
                ParticleKind::RainDrop
                | ParticleKind::SnowFlake
                | ParticleKind::SunRay
                | ParticleKind::SmogHaze => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studio_changes_apply_at_once_and_reconnect_the_link_only_when_needed() {
        let area = WorkArea {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        let mut model = CompanionModel::new(Settings::default(), area, &Default::default());
        model.state = CompanionState::Idle;
        model.state_duration = 300.0;

        let mut fresh = Settings::default();
        fresh.action_pace = ActionPace::VeryFast;
        fresh.alarm_volume = 20;
        fresh.chibi_link.last_peer_name = "Lenis".into();
        assert!(!model.adopt_studio_settings(&fresh));
        assert!(model.state_duration <= 4.0);
        assert_eq!(model.settings.alarm_volume, 20);
        assert_eq!(model.settings.chibi_link, fresh.chibi_link);

        fresh.chibi_link.nickname = "Ana".into();
        assert!(model.adopt_studio_settings(&fresh));
        assert!(!model.adopt_studio_settings(&fresh));
    }

    #[test]
    fn enters_silent_music_mode_and_popcorn_mode() {
        let manifest = CharacterManifest::default();
        let area = WorkArea {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        let mut model = CompanionModel::new(Settings::default(), area, &manifest);
        model.enter_state(CompanionState::Idle, 5.0, area);

        let playing_music = ActivityStatus {
            kind: ActivityKind::Music,
            is_playing: true,
            peak: 0.5,
            source: "ytm-rs.exe".to_string(),
            ..Default::default()
        };
        model.tick(0.016, area, &playing_music, &manifest);
        assert_eq!(model.state, CompanionState::Music);
        assert_eq!(model.bubble_timer, 0.0);

        let watching_series = ActivityStatus {
            kind: ActivityKind::Watching,
            is_playing: false,
            peak: 0.3,
            source: "Chrome".to_string(),
            ..Default::default()
        };
        model.tick(0.016, area, &watching_series, &manifest);
        assert_eq!(model.state, CompanionState::Watching);
        assert_eq!(model.current_sprite().0, SpriteKey::Popcorn);
    }

    #[test]
    fn ai_dance_and_comment_survive_music_ticks_and_media_transitions() {
        let manifest = CharacterManifest::default();
        let area = WorkArea { left: 0, top: 0, right: 1280, bottom: 720 };
        let mut model = CompanionModel::new(Settings::default(), area, &manifest);
        model.enter_state(CompanionState::Idle, 5.0, area);
        let mut activity = ActivityStatus {
            kind: ActivityKind::Music,
            is_playing: true,
            ..Default::default()
        };
        model.tick(0.016, area, &activity, &manifest);
        assert_eq!(model.state, CompanionState::Music);
        model.apply_llm_pose_hint("dance", area, &manifest);
        model.show_important_bubble("I love this song!", 5.5, ParticleKind::MusicNote);
        model.tick(0.016, area, &activity, &manifest);
        assert_eq!(model.state, CompanionState::Dance);
        assert!(!model.is_visually_hidden());
        assert!(model.bubble_timer > 0.0);

        model.state_timer = model.state_duration;
        model.tick(0.016, area, &activity, &manifest);
        assert_eq!(model.state, CompanionState::Music);
        assert!(!model.is_visually_hidden());
        assert_eq!(model.bubble_text, "I love this song!");
        assert!(model.bubble_timer > 0.0);
        activity.kind = ActivityKind::Watching;
        model.tick(0.016, area, &activity, &manifest);
        assert_eq!(model.state, CompanionState::Watching);
        assert!(!model.is_visually_hidden());
        assert!(model.bubble_timer > 0.0);
    }

    #[test]
    fn study_mode_click_pauses_and_double_click_switches_mode() {
        let manifest = CharacterManifest::default();
        let area = WorkArea {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        let mut model = CompanionModel::new(Settings::default(), area, &manifest);
        model.start_pomodoro(area);
        assert_eq!(model.study_mode, StudyTimerMode::PomodoroFocus);
        assert!(model.study_running);

        model.on_single_click(area, &manifest);
        assert!(!model.study_running);

        model.on_double_click(area, &manifest);
        assert_eq!(model.study_mode, StudyTimerMode::Countdown);
        assert!(model.study_running);

        model.on_double_click(area, &manifest);
        assert_eq!(model.study_mode, StudyTimerMode::Stopwatch);
        assert!(model.study_running);
    }

    #[test]
    fn pomodoro_focus_activates_dnd_and_gaming_activates_gaming_sprite() {
        let manifest = CharacterManifest::default();
        let area = WorkArea {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        let mut model = CompanionModel::new(Settings::default(), area, &manifest);
        assert!(!model.should_dnd());

        model.visual_opacity = 1.0;
        model.voice_pending = true;
        assert!(model.take_voice());
        assert!(!model.take_voice(), "one sound per phrase");

        model.start_pomodoro(area);
        assert!(model.should_dnd());
        model.voice_pending = true;
        assert!(!model.take_voice(), "voices stay quiet during focus");

        model.toggle_study_pause();
        assert!(!model.should_dnd());

        model.stop_study_mode(area);
        assert!(!model.should_dnd());

        let gaming = ActivityStatus {
            kind: ActivityKind::Gaming,
            source: "VALORANT.exe".into(),
            ..Default::default()
        };
        model.tick(0.016, area, &gaming, &manifest);
        assert_eq!(model.state, CompanionState::Gaming);
        assert_eq!(model.current_sprite().0, SpriteKey::Gaming);
    }

    #[test]
    fn adaptive_frame_interval_matches_activity_tiers() {
        let manifest = CharacterManifest::default();
        let area = WorkArea {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        let idle_act = ActivityStatus::default();
        let mut model = CompanionModel::new(Settings::default(), area, &manifest);

        // IntroWave starts at visual_opacity = 0.0, must NOT be treated as visually hidden.
        assert_eq!(model.state, CompanionState::IntroWave);
        assert_eq!(model.visual_opacity, 0.0);
        assert!(!model.is_visually_hidden());
        assert_eq!(model.recommended_frame_interval_ms(), 16);

        // Real ticked Idle (with ambient tilt_deg active) -> 50 ms (~20 FPS)
        model.enter_state(CompanionState::Idle, 999.0, area);
        model.particles.clear();
        model.bubble_timer = 0.0;
        for _ in 0..40 {
            model.tick(0.05, area, &idle_act, &manifest);
        }
        assert!(
            model.tilt_deg.abs() > 0.05,
            "Idle should have real ambient tilt after ticking"
        );
        assert_eq!(model.recommended_frame_interval_ms(), 50);

        // Real ticked Studying (with ambient tilt_deg active) -> 50 ms (~20 FPS)
        model.manual_study_pose = true;
        model.enter_state(CompanionState::Studying, 999.0, area);
        model.manual_study_pose = true;
        model.particles.clear();
        model.bubble_timer = 0.0;
        for _ in 0..40 {
            model.tick(0.05, area, &idle_act, &manifest);
        }
        assert_eq!(model.state, CompanionState::Studying);
        assert_eq!(model.recommended_frame_interval_ms(), 50);

        // Real ticked Sleep (with ambient tilt_deg AND Zzz particles active) -> 66 ms (~15 FPS)
        model.manual_study_pose = false;
        model.enter_state(CompanionState::Sleep, 999.0, area);
        model.particles.clear();
        model.bubble_timer = 0.0;
        for _ in 0..30 {
            model.tick(0.066, area, &idle_act, &manifest);
        }
        assert_eq!(model.state, CompanionState::Sleep);
        assert!(
            model.particles.iter().any(|p| p.kind == ParticleKind::Zzz),
            "Sleep should have active Zzz particles after ticking"
        );
        assert_eq!(model.recommended_frame_interval_ms(), 66);

        // Hidden (visual_opacity <= 0.002, non-IntroWave) -> 250 ms (4 Hz / 0 FPS render)
        model.enter_state(CompanionState::OutroWave, 2.0, area);
        model.visual_opacity = 0.0;
        assert!(model.is_visually_hidden());
        assert_eq!(model.recommended_frame_interval_ms(), 250);

        // Active / expressive states (Walk, Music, Gaming) after real ticks -> 16 ms (~60 FPS)
        model.visual_opacity = 1.0;
        model.enter_state(CompanionState::Walk, 99.0, area);
        model.tick(0.016, area, &idle_act, &manifest);
        assert_eq!(model.recommended_frame_interval_ms(), 16);

        model.enter_state(CompanionState::Music, 99.0, area);
        model.manual_music_mode = true;
        model.tick(0.016, area, &idle_act, &manifest);
        assert_eq!(model.recommended_frame_interval_ms(), 16);

        model.enter_state(CompanionState::Gaming, 99.0, area);
        model.manual_gaming_mode = true;
        model.tick(0.016, area, &idle_act, &manifest);
        assert_eq!(model.recommended_frame_interval_ms(), 16);

        // Calm Idle with active particle -> 16 ms
        model.enter_state(CompanionState::Idle, 999.0, area);
        model.particles.clear();
        model.bubble_timer = 0.0;
        for _ in 0..40 {
            model.tick(0.05, area, &idle_act, &manifest);
        }
        assert_eq!(model.recommended_frame_interval_ms(), 50);
        model.spawn_burst(ParticleKind::Heart, 1);
        assert_eq!(model.recommended_frame_interval_ms(), 16);

        // Calm Studying with Stopwatch running -> 16 ms
        model.start_stopwatch(area);
        model.particles.clear();
        model.bubble_timer = 0.0;
        for _ in 0..40 {
            model.tick(0.016, area, &idle_act, &manifest);
        }
        assert_eq!(model.recommended_frame_interval_ms(), 16);
    }

    #[test]
    fn chibi_announces_updates_unless_dismissed() {
        let area = WorkArea {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        let settings = Settings {
            dismissed_update_version: "v4.0.0".to_string(),
            ..Settings::default()
        };
        let mut model = CompanionModel::new(settings, area, &CharacterManifest::default());
        model.bubble_text.clear();
        model.announce_update("v4.0.0");
        assert!(model.bubble_text.is_empty());
        model.announce_update("v4.1.0");
        assert_eq!(model.bubble_text, "¡Nueva versión v4.1.0 disponible!");
    }

    #[test]
    fn eco_preset_disables_particles_and_caps_frame_rate() {
        use crate::config::PerformancePreset;
        let manifest = CharacterManifest::default();
        let area = WorkArea {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        let mut settings = Settings::default();
        settings.performance = settings.performance.with_preset(PerformancePreset::Eco);
        let mut model = CompanionModel::new(settings, area, &manifest);
        assert_eq!(model.recommended_frame_interval_ms(), 1000 / 30);
        model.spawn_burst(ParticleKind::Heart, 8);
        assert!(model.particles.is_empty());

        for (state, fps) in [(CompanionState::Idle, 12), (CompanionState::Sleep, 8)] {
            model.enter_state(state, 999.0, area);
            for _ in 0..40 {
                model.tick(0.05, area, &ActivityStatus::default(), &manifest);
            }
            assert_eq!(model.state, state);
            assert_eq!(model.recommended_frame_interval_ms(), 1000 / fps);
        }

        model.settings.performance.particles_enabled = true;
        model.spawn_burst(ParticleKind::Heart, 8);
        assert_eq!(model.particles.len(), 8);
    }

    #[test]
    fn timers_stay_accurate_under_sleep_and_hidden_intervals() {
        let manifest = CharacterManifest::default();
        let area = WorkArea {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        let idle_act = ActivityStatus::default();
        let mut model = CompanionModel::new(Settings::default(), area, &manifest);

        // Running Pomodoro while hidden (dt = 0.25s) must advance study_secs by ~0.25s, not 0.05s.
        model.start_pomodoro(area);
        model.visual_opacity = 0.0;
        let before_secs = model.study_secs;
        model.tick(0.25, area, &idle_act, &manifest);
        let elapsed_pomo = before_secs - model.study_secs;
        assert!(
            (elapsed_pomo - 0.25).abs() < 1e-4,
            "expected Pomodoro study_secs to advance by ~0.25s, got {elapsed_pomo}"
        );

        // Ticking Sleep at 66 ms (dt = 0.066s) must advance state_timer & anim_time by ~0.066s.
        model.stop_study_mode(area);
        model.visual_opacity = 1.0;
        model.enter_state(CompanionState::Sleep, 99.0, area);
        let before_anim = model.anim_time;
        let before_state = model.state_timer;
        model.tick(0.066, area, &idle_act, &manifest);
        let elapsed_anim = model.anim_time - before_anim;
        let elapsed_state = model.state_timer - before_state;
        assert!(
            (elapsed_anim - 0.066).abs() < 1e-4,
            "expected anim_time to advance by ~0.066s, got {elapsed_anim}"
        );
        assert!(
            (elapsed_state - 0.066).abs() < 1e-4,
            "expected state_timer to advance by ~0.066s, got {elapsed_state}"
        );
    }

    #[test]
    fn high_drop_triggers_hard_land_only_for_capable_characters() {
        let area = WorkArea {
            left: 0,
            top: 0,
            right: 1280,
            bottom: 800,
        };
        let idle_act = ActivityStatus::default();

        // 1. Legacy character without HighDropReaction -> normal landing to Idle
        let legacy_manifest = CharacterManifest::default();
        let mut legacy = CompanionModel::new(Settings::default(), area, &legacy_manifest);
        legacy.pos_y = legacy.floor_y(area) - 260.0;
        legacy.on_drag_release(area);
        assert_eq!(legacy.state, CompanionState::Fall);
        for _ in 0..80 {
            legacy.tick(0.016, area, &idle_act, &legacy_manifest);
            if legacy.state != CompanionState::Fall {
                break;
            }
        }
        assert_eq!(legacy.state, CompanionState::Idle);

        // 2. Character implementing HighDropReaction -> triggers HardLand + phrase
        let mut akali_manifest = CharacterManifest::default();
        akali_manifest.phrases.hard_land = vec!["Aterrizaje limpio.".to_string()];
        let mut akali = CompanionModel::new(Settings::default(), area, &akali_manifest);
        akali.pos_y = akali.floor_y(area) - 260.0;
        akali.on_drag_release(area);
        assert_eq!(akali.state, CompanionState::Fall);
        for _ in 0..80 {
            akali.tick(0.016, area, &idle_act, &akali_manifest);
            if akali.state != CompanionState::Fall {
                break;
            }
        }
        assert_eq!(akali.state, CompanionState::HardLand);
        assert_eq!(akali.bubble_text, "Aterrizaje limpio.");
    }

    #[test]
    fn drag_interrupts_dance_and_preserves_hard_land_against_auto_activity() {
        let area = WorkArea {
            left: 0,
            top: 0,
            right: 1280,
            bottom: 800,
        };
        let study_act = ActivityStatus {
            kind: ActivityKind::Studying,
            ..ActivityStatus::default()
        };
        let mut akali_manifest = CharacterManifest::default();
        akali_manifest.phrases.hard_land = vec!["Aterrizaje limpio.".to_string()];

        let mut model = CompanionModel::new(Settings::default(), area, &akali_manifest);
        model.trigger_gesture(CompanionState::Dance, true, area, &akali_manifest);
        assert_eq!(model.state, CompanionState::Dance);

        // Grab mid-dance -> Drag must immediately take priority
        model.on_drag_start(area, &akali_manifest);
        assert_eq!(model.state, CompanionState::Drag);

        // Lift 160px above floor (>= 120px threshold) and release
        model.pos_y = model.floor_y(area) - 160.0;
        model.on_drag_release(area);
        assert_eq!(model.state, CompanionState::Fall);

        // Tick until landing with active Studying auto-detection
        for _ in 0..80 {
            model.tick(0.016, area, &study_act, &akali_manifest);
            if model.state != CompanionState::Fall {
                break;
            }
        }
        assert_eq!(model.state, CompanionState::HardLand);

        // Subsequent ticks must NOT let auto-activity overwrite HardLand early
        for _ in 0..10 {
            model.tick(0.016, area, &study_act, &akali_manifest);
        }
        assert_eq!(model.state, CompanionState::HardLand);
    }

    #[test]
    fn link_state_key_only_emits_meaningful_remote_states() {
        let area = WorkArea {
            left: 0,
            top: 0,
            right: 1280,
            bottom: 800,
        };
        let manifest = CharacterManifest::default();
        let mut model = CompanionModel::new(Settings::default(), area, &manifest);

        // Meaningful activity states MUST stay distinct on the wire
        for (st, expected) in [
            (CompanionState::Gaming, "gaming"),
            (CompanionState::Music, "music"),
            (CompanionState::Watching, "watching"),
            (CompanionState::Peeking, "peeking"),
            (CompanionState::Studying, "studying"),
            (CompanionState::Sleep, "sleep"),
            (CompanionState::Drag, "drag"),
        ] {
            model.state = st;
            assert_eq!(model.link_state_key(), expected, "state {st:?}");
        }

        // Local ambient flavor animations MUST collapse to "idle" to avoid burning relay quota
        for local_only in [
            CompanionState::Walk,
            CompanionState::Run,
            CompanionState::Relax,
            CompanionState::Happy,
            CompanionState::Wink,
            CompanionState::Snack,
            CompanionState::Drinking,
            CompanionState::SittingIdle,
            CompanionState::Jump,
        ] {
            model.state = local_only;
            assert_eq!(
                model.link_state_key(),
                "idle",
                "local idle animation {local_only:?} should not spam relay presence"
            );
        }
    }

    #[test]
    fn dragging_below_floor_clamps_and_enters_one_third_hiding_then_pops_up_on_click() {
        let area = WorkArea {
            left: 0,
            top: 0,
            right: 1280,
            bottom: 800,
        };
        let manifest = CharacterManifest::default();
        let mut model = CompanionModel::new(Settings::default(), area, &manifest);
        let floor = model.floor_y(area);
        let max_hide_y = floor + model.hide_depth_px();

        // Start drag and push way below the monitor bottom
        model.on_drag_start(area, &manifest);
        model.set_drag_position(model.pos_x, floor + 450.0, area);
        assert!(
            model.pos_y <= max_hide_y + 20.0,
            "drag Y ({}) must be clamped near 1/3 hide depth ({})",
            model.pos_y,
            max_hide_y
        );

        // Releasing below the floor smoothly tucks into Hiding at exact 1/3 depth
        model.on_drag_release(area);
        assert_eq!(model.state, CompanionState::Hiding);
        assert!((model.pos_y - max_hide_y).abs() < 1.5);

        // Clicking pops the chibi back up onto the floor!
        model.on_single_click(area, &manifest);
        assert_ne!(model.state, CompanionState::Hiding);
        assert!((model.pos_y - floor).abs() < 1.5);
    }

    #[test]
    fn music_activity_formats_song_and_artist_for_chibi_link() {
        let area = WorkArea {
            left: 0,
            top: 0,
            right: 1280,
            bottom: 800,
        };
        let manifest = CharacterManifest::default();
        let mut model = CompanionModel::new(Settings::default(), area, &manifest);
        model.state = CompanionState::Idle;
        let act = ActivityStatus {
            kind: ActivityKind::Music,
            is_playing: true,
            title: "Blinding Lights".into(),
            artist: "The Weeknd".into(),
            ..ActivityStatus::default()
        };
        model.tick(0.05, area, &act, &manifest);
        assert_eq!(
            model.current_link_activity_label(),
            "Escuchando: Blinding Lights de The Weeknd"
        );
    }

    #[test]
    fn personality_traits_shape_autonomous_behavior_weights() {
        use crate::character::PersonalityTraits;

        let energetic = CompanionModel::behavior_weights(PersonalityTraits::energetic(), true);
        let cozy = CompanionModel::behavior_weights(PersonalityTraits::cozy(), true);

        let weight = |list: &[(CompanionState, u32)], st: CompanionState| -> u32 {
            list.iter().find(|(s, _)| *s == st).map(|(_, w)| *w).unwrap_or(0)
        };
        let active_sum = |list: &[(CompanionState, u32)]| {
            weight(list, CompanionState::Walk)
                + weight(list, CompanionState::Run)
                + weight(list, CompanionState::Dance)
                + weight(list, CompanionState::Jump)
        };
        let chill_sum = |list: &[(CompanionState, u32)]| {
            weight(list, CompanionState::Sleep)
                + weight(list, CompanionState::Relax)
                + weight(list, CompanionState::SittingIdle)
                + weight(list, CompanionState::Drinking)
        };

        assert!(
            active_sum(&energetic) > active_sum(&cozy) * 2,
            "energetic chibi must favor movement/dance strongly over cozy chibi"
        );
        assert!(
            chill_sum(&cozy) > chill_sum(&energetic) * 2,
            "cozy chibi must favor sleep/relax strongly over energetic chibi"
        );
    }
}
