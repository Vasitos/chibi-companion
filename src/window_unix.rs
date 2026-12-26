//! Native macOS & Linux transparent, frameless, always-on-top desktop companion window
//! powered by `winit` + `softbuffer` + `tiny-skia`.
//!
//! Controls (when the companion window has focus):
//! - Left Click: interact (or pause/resume active Study timer)
//! - Double Click: cheerful jump/dance
//! - Left Drag: move companion anywhere on screen
//! - Right Click: cycle Pomodoro -> Temporizador -> Cronómetro -> Off
//! - Keyboard shortcuts:
//!   - `P`: Start Pomodoro (saved focus/break minutes)
//!   - `T`: Start Countdown Timer (saved timer minutes)
//!   - `C`: Start Stopwatch (Cronómetro)
//!   - `Space`: Pause / Resume Study timer
//!   - `R`: Reset Study timer
//!   - `S`: Stop Study Mode
//!   - `N`: Next custom character pack
//!   - `A`: Toggle start on login (macOS LaunchAgent / Linux XDG autostart)
//!   - `W`: Wave gesture
//!   - `H`: Return to home corner
//!   - `Q` / `Esc`: Graceful exit with goodbye wave

use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::{Duration, Instant};

use softbuffer::{Context, Surface};
use winit::application::ApplicationHandler;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Window, WindowAttributes, WindowId, WindowLevel};

use crate::calendar::{CalendarConfig, CalendarMonitor};
use crate::character::{
    discover_characters, fallback_builtin_character, load_character, resolve_characters_dir,
    CharacterEntry, LoadedCharacter,
};
use crate::chibi_link::ChibiLinkClient;
use crate::config::{ActionPace, Settings};
use crate::dnd::DndController;
use crate::music::WindowsActivityDetector;
use crate::peer_chibi::PeerChibiModel;
use crate::renderer::Renderer;
use crate::sound::{play_event_sound, AlarmSoundPreset, SoundEvent};
use crate::startup::{is_autostart_enabled, set_autostart_enabled};
use crate::state::{CompanionModel, CompanionState, ParticleKind, StudyTimerMode, WorkArea};
use crate::theme::ThemeId;

const AUTOSTART_KEY_NAME: &str = "ChibiCompanion";
const FRAME_INTERVAL: Duration = Duration::from_millis(16);

struct UnixApp {
    window: Option<Rc<Window>>,
    _context: Option<Context<Rc<Window>>>,
    surface: Option<Surface<Rc<Window>, Rc<Window>>>,

    peer_window: Option<Rc<Window>>,
    _peer_context: Option<Context<Rc<Window>>>,
    peer_surface: Option<Surface<Rc<Window>, Rc<Window>>>,
    peer_character: Option<LoadedCharacter>,
    peer_loaded_char_id: String,
    peer_model: PeerChibiModel,
    peer_renderer: Renderer,
    peer_last_outer_pos: (i32, i32),

    available_characters: Vec<CharacterEntry>,
    character: LoadedCharacter,
    model: CompanionModel,
    renderer: Renderer,
    activity: WindowsActivityDetector,
    dnd: DndController,
    calendar: CalendarMonitor,
    link: ChibiLinkClient,

    last_tick: Instant,
    last_click_time: Option<Instant>,
    cursor_local: (f32, f32),
    left_down: bool,
    drag_active: bool,
    drag_start_local: (f32, f32),
    last_outer_pos: (i32, i32),
}

impl UnixApp {
    fn new() -> Self {
        let mut settings = Settings::load();
        let characters_dir = resolve_characters_dir();
        let available_characters = discover_characters(&characters_dir);

        let character = available_characters
            .iter()
            .find(|c| c.id == settings.active_character)
            .or_else(|| available_characters.first())
            .and_then(load_character)
            .unwrap_or_else(fallback_builtin_character);

        settings.active_character = character.id.clone();

        let fallback_area = WorkArea {
            left: 0,
            top: 0,
            right: 1280,
            bottom: 720,
        };
        let model = CompanionModel::new(settings, fallback_area, &character.manifest);
        let w = model.window_width().max(1) as u32;
        let h = model.window_height().max(1) as u32;
        let renderer = Renderer::new(w, h);
        let peer_model = PeerChibiModel::new(model.settings.size);
        let pw = peer_model.window_width().max(1) as u32;
        let ph = peer_model.window_height().max(1) as u32;
        let peer_renderer = Renderer::new(pw, ph);
        let activity = WindowsActivityDetector::start(
            Duration::from_millis(1200),
            Duration::from_millis(3000),
        );
        let dnd = DndController::new();
        let calendar = CalendarMonitor::start(CalendarConfig {
            ics_sources: model.settings.calendar_ics_urls.clone(),
            custom_dates: model.settings.calendar_custom_dates.clone(),
            enabled: model.settings.calendar_enabled,
        });
        let link = ChibiLinkClient::new(model.settings.chibi_link.clone());

        Self {
            window: None,
            _context: None,
            surface: None,
            peer_window: None,
            _peer_context: None,
            peer_surface: None,
            peer_character: None,
            peer_loaded_char_id: String::new(),
            peer_model,
            peer_renderer,
            peer_last_outer_pos: (0, 0),
            available_characters,
            character,
            model,
            renderer,
            activity,
            dnd,
            calendar,
            link,
            last_tick: Instant::now(),
            last_click_time: None,
            cursor_local: (0.0, 0.0),
            left_down: false,
            drag_active: false,
            drag_start_local: (0.0, 0.0),
            last_outer_pos: (0, 0),
        }
    }

    fn current_work_area(&self) -> WorkArea {
        if let Some(win) = &self.window {
            if let Some(mon) = win.current_monitor().or_else(|| win.primary_monitor()) {
                let pos = mon.position();
                let size = mon.size();
                // Reserve a small bottom inset for dock / taskbar
                let bottom_inset = 44i32;
                return WorkArea {
                    left: pos.x,
                    top: pos.y,
                    right: pos.x + size.width as i32,
                    bottom: (pos.y + size.height as i32 - bottom_inset).max(pos.y + 200),
                };
            }
        }
        WorkArea {
            left: 0,
            top: 0,
            right: 1280,
            bottom: 720,
        }
    }

    fn present_frame(&mut self) {
        let w = self.model.window_width().max(1) as u32;
        let h = self.model.window_height().max(1) as u32;
        self.renderer.resize(w, h);

        if let Some(win) = &self.window {
            let target_pos = (
                self.model.pos_x.round() as i32,
                self.model.pos_y.round() as i32,
            );
            if !self.drag_active && target_pos != self.last_outer_pos {
                win.set_outer_position(PhysicalPosition::new(target_pos.0, target_pos.1));
                self.last_outer_pos = target_pos;
            }
        }

        if let Some(surface) = self.surface.as_mut() {
            if let (Some(nw), Some(nh)) = (NonZeroU32::new(w), NonZeroU32::new(h)) {
                let _ = surface.resize(nw, nh);
                if let Ok(mut buffer) = surface.buffer_mut() {
                    self.renderer
                        .render_to_argb_u32(&self.model, &self.character, &mut buffer);
                    let _ = buffer.present();
                }
            }
        }
    }

    fn present_peer_frame(&mut self) {
        if !self.peer_model.visible {
            return;
        }
        let w = self.peer_model.window_width().max(1) as u32;
        let h = self.peer_model.window_height().max(1) as u32;
        self.peer_renderer.resize(w, h);

        if let Some(win) = &self.peer_window {
            let target_pos = (
                self.peer_model.pos_x.round() as i32,
                self.peer_model.pos_y.round() as i32,
            );
            if !self.peer_model.dragging && target_pos != self.peer_last_outer_pos {
                win.set_outer_position(PhysicalPosition::new(target_pos.0, target_pos.1));
                self.peer_last_outer_pos = target_pos;
            }
        }

        if let Some(surface) = self.peer_surface.as_mut() {
            if let (Some(nw), Some(nh)) = (NonZeroU32::new(w), NonZeroU32::new(h)) {
                let _ = surface.resize(nw, nh);
                if let Ok(mut buffer) = surface.buffer_mut() {
                    let char_ref = self.peer_character.as_ref().unwrap_or(&self.character);
                    let pal = self.model.settings.theme.palette();
                    self.peer_renderer.render_peer_to_argb_u32(
                        &self.peer_model,
                        char_ref,
                        pal,
                        &mut buffer,
                    );
                    let _ = buffer.present();
                }
            }
        }
    }

    fn ensure_peer_window(&mut self, event_loop: &ActiveEventLoop) {
        if self.peer_window.is_some() {
            return;
        }
        let pw = self.peer_model.window_width().max(1) as u32;
        let ph = self.peer_model.window_height().max(1) as u32;
        let mut attrs = WindowAttributes::default()
            .with_title("Chibi Link Friend")
            .with_inner_size(PhysicalSize::new(pw, ph))
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false);
        if self.model.settings.always_on_top {
            attrs = attrs.with_window_level(WindowLevel::AlwaysOnTop);
        }
        if let Ok(win) = event_loop.create_window(attrs) {
            let rc = Rc::new(win);
            let ctx = Context::new(rc.clone()).ok();
            let surf = ctx.as_ref().and_then(|c| Surface::new(c, rc.clone()).ok());
            let init_pos = (
                self.peer_model.pos_x.round() as i32,
                self.peer_model.pos_y.round() as i32,
            );
            rc.set_outer_position(PhysicalPosition::new(init_pos.0, init_pos.1));
            self.peer_last_outer_pos = init_pos;
            self.peer_window = Some(rc);
            self._peer_context = ctx;
            self.peer_surface = surf;
        }
    }

    fn cycle_character(&mut self) {
        if self.available_characters.len() <= 1 {
            return;
        }
        let cur_idx = self
            .available_characters
            .iter()
            .position(|c| c.id == self.character.id)
            .unwrap_or(0);
        let next_idx = (cur_idx + 1) % self.available_characters.len();
        if let Some(loaded) = load_character(&self.available_characters[next_idx]) {
            self.character = loaded;
            self.model.settings.active_character = self.character.id.clone();
            self.model.settings.save();
            let area = self.current_work_area();
            self.model.trigger_gesture(
                CompanionState::Wave,
                true,
                area,
                &self.character.manifest,
            );
        }
    }

    fn cycle_study_mode(&mut self) {
        let area = self.current_work_area();
        match self.model.study_mode {
            StudyTimerMode::Off => self.model.start_pomodoro(area),
            StudyTimerMode::PomodoroFocus | StudyTimerMode::PomodoroBreak => {
                let secs = (self.model.settings.timer_mins.clamp(1, 180) as f32) * 60.0;
                self.model.start_countdown(secs, area);
            }
            StudyTimerMode::Countdown => self.model.start_stopwatch(area),
            StudyTimerMode::Stopwatch => self.model.stop_study_mode(area),
        }
    }
}

impl ApplicationHandler for UnixApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }

        let w = self.model.window_width().max(1) as u32;
        let h = self.model.window_height().max(1) as u32;

        let mut attrs = WindowAttributes::default()
            .with_title("Chibi Companion")
            .with_inner_size(PhysicalSize::new(w, h))
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false);

        if self.model.settings.always_on_top {
            attrs = attrs.with_window_level(WindowLevel::AlwaysOnTop);
        }

        let win = match event_loop.create_window(attrs) {
            Ok(w) => Rc::new(w),
            Err(e) => {
                eprintln!("Failed to create companion window: {e}");
                event_loop.exit();
                return;
            }
        };

        let context = Context::new(win.clone()).ok();
        let surface = context
            .as_ref()
            .and_then(|ctx| Surface::new(ctx, win.clone()).ok());

        self.window = Some(win.clone());
        self._context = context;
        self.surface = surface;

        let area = self.current_work_area();
        self.model.place_in_home_corner(area);
        let init_pos = (
            self.model.pos_x.round() as i32,
            self.model.pos_y.round() as i32,
        );
        win.set_outer_position(PhysicalPosition::new(init_pos.0, init_pos.1));
        self.last_outer_pos = init_pos;
        self.last_tick = Instant::now();
        self.present_frame();
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        let is_peer_win = self
            .peer_window
            .as_ref()
            .map(|w| w.id() == window_id)
            .unwrap_or(false);
        if is_peer_win {
            match event {
                WindowEvent::RedrawRequested => self.present_peer_frame(),
                WindowEvent::Moved(pos) => {
                    self.peer_last_outer_pos = (pos.x, pos.y);
                    self.peer_model.pos_x = pos.x as f32;
                    self.peer_model.pos_y = pos.y as f32;
                }
                WindowEvent::MouseInput {
                    state: ElementState::Pressed,
                    button: MouseButton::Left,
                    ..
                } => {
                    self.peer_model.on_click();
                    if let Some(w) = &self.peer_window {
                        let _ = w.drag_window();
                    }
                }
                _ => {}
            }
            return;
        }

        match event {
            WindowEvent::CloseRequested => {
                self.model.request_graceful_exit(&self.character.manifest);
            }
            WindowEvent::Moved(pos) => {
                self.last_outer_pos = (pos.x, pos.y);
                if self.drag_active {
                    self.model.pos_x = pos.x as f32;
                    self.model.pos_y = pos.y as f32;
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor_local = (position.x as f32, position.y as f32);
                if self.model.closing {
                    return;
                }
                if self.left_down && !self.drag_active {
                    let dist = (self.cursor_local.0 - self.drag_start_local.0).abs()
                        + (self.cursor_local.1 - self.drag_start_local.1).abs();
                    if dist > 7.0 {
                        self.drag_active = true;
                        let area = self.current_work_area();
                        self.model.on_drag_start(area, &self.character.manifest);
                        if let Some(win) = &self.window {
                            let _ = win.drag_window();
                        }
                    }
                } else if !self.left_down {
                    let area = self.current_work_area();
                    self.model.on_hover(
                        self.cursor_local.0,
                        self.cursor_local.1,
                        area,
                        &self.character.manifest,
                    );
                }
            }
            WindowEvent::MouseInput { state, button, .. } => match (button, state) {
                (MouseButton::Left, ElementState::Pressed) => {
                    if !self.model.closing {
                        self.left_down = true;
                        self.drag_active = false;
                        self.drag_start_local = self.cursor_local;
                    }
                }
                (MouseButton::Left, ElementState::Released) => {
                    if !self.left_down {
                        return;
                    }
                    self.left_down = false;
                    let area = self.current_work_area();
                    if self.drag_active {
                        self.drag_active = false;
                        if let Some(win) = &self.window {
                            if let Ok(pos) = win.outer_position() {
                                self.model.pos_x = pos.x as f32;
                                self.model.pos_y = pos.y as f32;
                                self.last_outer_pos = (pos.x, pos.y);
                            }
                        }
                        self.model.on_drag_release(area);
                    } else {
                        let now = Instant::now();
                        let is_double = self
                            .last_click_time
                            .map(|prev| now.duration_since(prev) < Duration::from_millis(360))
                            .unwrap_or(false);
                        if is_double {
                            self.last_click_time = None;
                            self.model.on_double_click(area, &self.character.manifest);
                        } else {
                            self.last_click_time = Some(now);
                            self.model.on_single_click(area, &self.character.manifest);
                        }
                    }
                }
                (MouseButton::Right, ElementState::Released) => {
                    if !self.model.closing {
                        self.cycle_study_mode();
                    }
                }
                _ => {}
            },
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state != ElementState::Pressed || self.model.closing {
                    return;
                }
                let area = self.current_work_area();
                match &event.logical_key {
                    Key::Named(NamedKey::Escape) => {
                        self.model.request_graceful_exit(&self.character.manifest);
                    }
                    Key::Named(NamedKey::Space) => {
                        self.model.toggle_study_pause();
                    }
                    Key::Character(s) => match s.as_str().to_ascii_lowercase().as_str() {
                        "q" => self.model.request_graceful_exit(&self.character.manifest),
                        "p" => self.model.start_pomodoro(area),
                        "t" => {
                            let secs = (self.model.settings.timer_mins.clamp(1, 180) as f32) * 60.0;
                            self.model.start_countdown(secs, area);
                        }
                        "c" => self.model.start_stopwatch(area),
                        "r" => self.model.reset_study_timer(),
                        "s" => self.model.stop_study_mode(area),
                        "m" => {
                            let idx = ThemeId::ALL
                                .iter()
                                .position(|t| *t == self.model.settings.theme)
                                .unwrap_or(0);
                            let next = ThemeId::ALL[(idx + 1) % ThemeId::ALL.len()];
                            self.model.settings.theme = next;
                            self.model.settings.save();
                            self.model.show_important_bubble(
                                &format!("Tema: {}", next.display_name()),
                                2.4,
                                ParticleKind::Sparkle,
                            );
                        }
                        "b" => {
                            let presets = [
                                AlarmSoundPreset::Chime,
                                AlarmSoundPreset::Crystal,
                                AlarmSoundPreset::ZenBell,
                                AlarmSoundPreset::Retro,
                                AlarmSoundPreset::Silent,
                            ];
                            let idx = presets
                                .iter()
                                .position(|p| *p == self.model.settings.alarm_sound)
                                .unwrap_or(0);
                            let next = presets[(idx + 1) % presets.len()];
                            self.model.settings.alarm_sound = next;
                            self.model.settings.save();
                            play_event_sound(
                                next,
                                &self.model.settings.custom_alarm_path,
                                self.model.settings.alarm_volume,
                                SoundEvent::TimerDone,
                            );
                            self.model.show_important_bubble(
                                &format!("Alarma: {}", next.display_name()),
                                2.6,
                                ParticleKind::Sparkle,
                            );
                        }
                        "v" => {
                            let idx = ActionPace::ALL
                                .iter()
                                .position(|p| *p == self.model.settings.action_pace)
                                .unwrap_or(2);
                            let next = ActionPace::ALL[(idx + 1) % ActionPace::ALL.len()];
                            self.model.set_action_pace(next);
                        }
                        "l" => {
                            if self.model.settings.chibi_link.has_saved_connection() {
                                let next_on = !self.link.is_connected();
                                self.model.settings.chibi_link.enabled = next_on;
                                self.model.settings.save();
                                self.link.reconfigure(self.model.settings.chibi_link.clone());
                                if next_on {
                                    let act_label = self.model.current_activity_label();
                                    let skey = self.model.link_state_key();
                                    self.link.maybe_publish_presence(
                                        act_label,
                                        &self.character.id,
                                        skey,
                                    );
                                    let msg = if !self
                                        .model
                                        .settings
                                        .chibi_link
                                        .last_peer_name
                                        .trim()
                                        .is_empty()
                                    {
                                        format!(
                                            "Buscando a {}...",
                                            self.model.settings.chibi_link.last_peer_name.trim()
                                        )
                                    } else {
                                        "¡Chibi Link reconectando!".to_string()
                                    };
                                    self.model
                                        .show_important_bubble(&msg, 3.0, ParticleKind::Heart);
                                } else {
                                    self.model
                                        .say_custom("Online pausado (conexión guardada)", 2.5);
                                }
                            }
                        }
                        "n" => self.cycle_character(),
                        "g" => self.model.trigger_gesture(
                            CompanionState::Gaming,
                            false,
                            area,
                            &self.character.manifest,
                        ),
                        "w" => self.model.trigger_gesture(
                            CompanionState::Wave,
                            true,
                            area,
                            &self.character.manifest,
                        ),
                        "h" => self.model.place_in_home_corner(area),
                        "a" => {
                            let next = !is_autostart_enabled(AUTOSTART_KEY_NAME);
                            if set_autostart_enabled(AUTOSTART_KEY_NAME, next) {
                                let msg = if next {
                                    "¡Inicio automático activado!"
                                } else {
                                    "Inicio automático desactivado"
                                };
                                self.model.say_custom(msg, 2.5);
                            }
                        }
                        _ => {}
                    },
                    _ => {}
                }
            }
            WindowEvent::RedrawRequested => {
                self.present_frame();
            }
            _ => {}
        }

        if self.model.should_exit {
            self.dnd.disable();
            self.calendar.stop();
            self.activity.stop();
            event_loop.exit();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let elapsed = now.saturating_duration_since(self.last_tick);
        if elapsed >= FRAME_INTERVAL {
            let dt = elapsed.as_secs_f32();
            self.last_tick = now;

            let area = self.current_work_area();
            let act = self.activity.get_status();
            self.model
                .tick(dt, area, &act, &self.character.manifest);

            if self.model.should_dnd() {
                self.dnd.enable();
            } else {
                self.dnd.disable();
            }

            if !self.model.should_dnd() {
                if let Some(rem) = self.calendar.pop_reminder() {
                    self.model
                        .show_important_bubble(&rem, 6.0, ParticleKind::Sparkle);
                    play_event_sound(
                        self.model.settings.alarm_sound,
                        &self.model.settings.custom_alarm_path,
                        self.model.settings.alarm_volume,
                        SoundEvent::CalendarReminder,
                    );
                }
            }

            let act_label = self.model.current_activity_label();
            let state_key = self.model.link_state_key();
            self.link
                .maybe_publish_presence(act_label, &self.character.id, state_key);

            let peer_st = self.link.peer_status();
            if peer_st.is_online()
                && (!peer_st.name.is_empty() || !peer_st.char_id.is_empty())
                && (self.model.settings.chibi_link.last_peer_name != peer_st.name
                    || self.model.settings.chibi_link.last_peer_char_id != peer_st.char_id)
            {
                if !peer_st.name.is_empty() {
                    self.model.settings.chibi_link.last_peer_name = peer_st.name.clone();
                }
                if !peer_st.char_id.is_empty() {
                    self.model.settings.chibi_link.last_peer_char_id = peer_st.char_id.clone();
                }
                self.model.settings.save();
            }
            self.peer_model.sync_peer_status(
                self.link.is_connected(),
                &peer_st,
                self.model.pos_x,
                self.model.window_width(),
                area,
            );
            while let Some(ev) = self.link.pop_event() {
                let is_chat = ev.is_chat_message;
                self.peer_model.on_incoming_event(
                    &ev,
                    self.model.pos_x,
                    self.model.window_width(),
                    area,
                    !self.model.should_dnd(),
                );
                if is_chat && !self.model.should_dnd() {
                    play_event_sound(
                        self.model.settings.alarm_sound,
                        &self.model.settings.custom_alarm_path,
                        self.model.settings.alarm_volume,
                        SoundEvent::LinkMessage,
                    );
                }
            }

            if self.peer_model.visible {
                self.ensure_peer_window(event_loop);
                if self.peer_model.char_id != self.peer_loaded_char_id {
                    self.peer_loaded_char_id = self.peer_model.char_id.clone();
                    let target = self.peer_loaded_char_id.to_lowercase();
                    self.peer_character = self
                        .available_characters
                        .iter()
                        .find(|c| c.id.to_lowercase() == target || c.name.to_lowercase() == target)
                        .and_then(load_character);
                }
                self.peer_model.tick(dt);
                if let Some(pw) = &self.peer_window {
                    pw.request_redraw();
                }
            } else if self.peer_window.is_some() {
                self.peer_surface = None;
                self._peer_context = None;
                self.peer_window = None;
            }

            if self.model.timer_just_finished {
                self.model.timer_just_finished = false;
                play_event_sound(
                    self.model.settings.alarm_sound,
                    &self.model.settings.custom_alarm_path,
                    self.model.settings.alarm_volume,
                    SoundEvent::TimerDone,
                );
            }

            if self.model.should_exit {
                self.dnd.disable();
                self.calendar.stop();
                self.activity.stop();
                event_loop.exit();
                return;
            }

            if let Some(win) = &self.window {
                win.request_redraw();
            }
            event_loop.set_control_flow(ControlFlow::WaitUntil(now + FRAME_INTERVAL));
        } else {
            event_loop.set_control_flow(ControlFlow::WaitUntil(self.last_tick + FRAME_INTERVAL));
        }
    }
}

pub fn run_app() {
    let event_loop = EventLoop::new().expect("failed to create event loop");
    let mut app = UnixApp::new();
    let _ = event_loop.run_app(&mut app);
}
