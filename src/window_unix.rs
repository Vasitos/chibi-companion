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

use std::rc::Rc;
use std::time::{Duration, Instant};

use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::monitor::MonitorHandle;
use winit::window::{Window, WindowAttributes, WindowId, WindowLevel};

use crate::i18n::{tr, trf};
use crate::platform::{create_unix_backend, UnixDisplayBackend};

use crate::calendar::{CalendarConfig, CalendarMonitor};
use crate::character::{
    discover_characters, fallback_builtin_character, load_for_settings, resolve_characters_dir,
    CharacterEntry, LoadedCharacter, SpriteKey,
};
use crate::chibi_link::{
    save_group_snapshot, ChibiLinkClient, GroupMessageEntry, GroupPeerSummary, GroupSnapshot,
};
use crate::config::{ActionPace, Settings, SettingsWatcher};
use crate::dnd::DndController;
use crate::llm::LlmCompanionClient;
use crate::music::WindowsActivityDetector;
use crate::peer_chibi::{PeerGroup, PeerSlot};
use crate::process::{spawn_self, termination_requested, STUDIO_FLAG};
use crate::renderer::Renderer;
use crate::sound::{play_event_sound, play_character_voice, play_event_sound_with_pack, AlarmSoundPreset, SoundEvent};
use chibi_companion::games::chess::ChessTurnMonitor;
use crate::weather::WeatherMonitor;
use crate::startup::{is_autostart_enabled, set_autostart_enabled};
use crate::state::{CompanionModel, CompanionState, ParticleKind, WorkArea};
use crate::theme::ThemeId;
use crate::studio::tray::{self, TrayCommand, TrayHandle};
use crate::updater::{monitor_for_companion, UpdateMonitor};
use crate::unix_menu::{MenuAction, MenuSnapshot, UnixContextMenu};

const AUTOSTART_KEY_NAME: &str = "ChibiCompanion";

fn copy_to_clipboard(text: &str) {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let candidates: &[(&str, &[&str])] = if cfg!(target_os = "macos") {
        &[("pbcopy", &[])]
    } else {
        &[
            ("wl-copy", &[]),
            ("xclip", &["-selection", "clipboard"]),
            ("xsel", &["--clipboard", "--input"]),
        ]
    };
    for &(bin, args) in candidates {
        if let Ok(mut child) = Command::new(bin)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
            }
            let _ = child.wait();
            return;
        }
    }
}

fn build_menu_snapshot<'a>(
    characters: &'a [CharacterEntry],
    character: &'a LoadedCharacter,
    model: &'a CompanionModel,
    link: &ChibiLinkClient,
    peer_name: &'a str,
) -> MenuSnapshot<'a> {
    MenuSnapshot {
        characters,
        active_character_id: &character.id,
        active_character_name: &character.manifest.name,
        active_theme: model.settings.theme,
        active_sound: model.settings.alarm_sound,
        active_pace: model.settings.action_pace,
        study_mode: model.study_mode,
        study_running: model.study_running,
        pomodoro_dnd: model.settings.pomodoro_dnd,
        auto_music: model.settings.auto_music,
        auto_activity: model.settings.auto_activity,
        auto_move: model.settings.auto_move,
        show_bubbles: model.settings.show_bubbles,
        size_px: model.settings.size,
        gravity: model.settings.gravity,
        autostart: is_autostart_enabled(AUTOSTART_KEY_NAME),
        link_connected: link.is_connected(),
        link_has_saved: model.settings.chibi_link.has_saved_connection(),
        link_peer_name: peer_name,
        plugin_commands: model.plugins.menu_commands(),
    }
}

fn monitor_work_area(mon: &MonitorHandle) -> WorkArea {
    let pos = mon.position();
    let size = mon.size();
    // Reserve a small bottom inset for dock / taskbar
    let bottom_inset = 44i32;
    WorkArea {
        left: pos.x,
        top: pos.y,
        right: pos.x + size.width as i32,
        bottom: (pos.y + size.height as i32 - bottom_inset).max(pos.y + 200),
    }
}

/// Window and pointer state of one friend's chibi.
#[derive(Default)]
struct PeerView {
    // Declared before `window`: the surface has to go away first.
    backend: Option<UnixDisplayBackend>,
    window: Option<Rc<Window>>,
    renderer: Option<Renderer>,
    last_outer_pos: (i32, i32),
    cursor_local: (f32, f32),
    /// Where inside the window the left button went down; `None` while it is up.
    press_local: Option<(f32, f32)>,
    /// When the window manager took over the drag; `None` if we move the window.
    wm_drag_since: Option<Instant>,
}

struct UnixApp {
    tray: Option<TrayHandle>,
    proxy: winit::event_loop::EventLoopProxy<TrayCommand>,
    window: Option<Rc<Window>>,
    backend: Option<UnixDisplayBackend>,

    peers: PeerGroup<PeerView>,
    group_messages: Vec<GroupMessageEntry>,
    last_group_sig: String,

    available_characters: Vec<CharacterEntry>,
    character: LoadedCharacter,
    model: CompanionModel,
    renderer: Renderer,
    activity: WindowsActivityDetector,
    dnd: DndController,
    calendar: CalendarMonitor,
    weather: WeatherMonitor,
    chess_turns: ChessTurnMonitor,
    game_reactions: chibi_companion::games::GameReactionWatcher,
    link: ChibiLinkClient,
    llm: LlmCompanionClient,
    shared_preview_char: Option<String>,
    shared_preview_poses: std::collections::HashSet<SpriteKey>,
    settings_watcher: SettingsWatcher,
    updates: UpdateMonitor,

    last_tick: Instant,
    last_frame_blank: bool,
    menu: UnixContextMenu,
    menu_left_at: Option<Instant>,
    last_click_time: Option<Instant>,
    cursor_local: (f32, f32),
    left_down: bool,
    drag_active: bool,
    drag_start_local: (f32, f32),
    last_outer_pos: (i32, i32),
}

impl UnixApp {
    fn new(proxy: winit::event_loop::EventLoopProxy<TrayCommand>) -> Self {
        let mut settings = Settings::load();
        let characters_dir = resolve_characters_dir();
        let available_characters = discover_characters(&characters_dir);

        let mut character = available_characters
            .iter()
            .find(|c| c.id == settings.active_character)
            .or_else(|| available_characters.first())
            .and_then(|entry| load_for_settings(entry, &settings))
            .unwrap_or_else(fallback_builtin_character);

        if let Some(skin) = settings.active_skins.get(&character.id) {
            character.set_skin(Some(skin));
        }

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
        let activity = WindowsActivityDetector::start(
            model.settings.performance.activity_poll(),
            Duration::from_millis(3000),
        );
        let dnd = DndController::new();
        let calendar = CalendarMonitor::start(CalendarConfig {
            ics_sources: model.settings.calendar_ics_urls.clone(),
            custom_dates: model.settings.calendar_custom_dates.clone(),
            enabled: model.settings.calendar_enabled,
        });
        let weather = WeatherMonitor::start(model.settings.weather.clone());
        let mut chess_turns = ChessTurnMonitor::new();
        let chess_on = model.settings.chess_turn_alerts
            && chibi_companion::plugin_host::is_game_extension_enabled(
                &chibi_companion::plugin_host::plugins_dir(),
                &model.settings.enabled_plugins,
                "chess",
            );
        chess_turns.reconfigure(chess_on, &model.settings.chess_com_username);
        let link = ChibiLinkClient::new(model.settings.chibi_link.clone());
        let updates = monitor_for_companion(&model.settings);

        eprintln!(
            "Chibi Companion iniciado: {} ({} personajes disponibles). Controles: clic derecho = menu completo | clic central o N = siguiente personaje | Q/Esc = salir",
            character.manifest.name,
            available_characters.len()
        );

        Self {
            tray: None,
            proxy,
            window: None,
            backend: None,
            peers: PeerGroup::new(),
            group_messages: Vec::new(),
            last_group_sig: String::new(),
            available_characters,
            character,
            model,
            renderer,
            activity,
            dnd,
            calendar,
            weather,
            chess_turns,
            game_reactions: chibi_companion::games::GameReactionWatcher::new(),
            link,
            llm: LlmCompanionClient::new(),
            shared_preview_char: None,
            shared_preview_poses: std::collections::HashSet::new(),
            settings_watcher: SettingsWatcher::default(),
            updates,
            last_tick: Instant::now(),
            last_frame_blank: false,
            menu: UnixContextMenu::new(),
            menu_left_at: None,
            last_click_time: None,
            cursor_local: (0.0, 0.0),
            left_down: false,
            drag_active: false,
            drag_start_local: (0.0, 0.0),
            last_outer_pos: (0, 0),
        }
    }

    fn current_work_area(&self) -> WorkArea {
        let cur = self
            .window
            .as_ref()
            .and_then(|win| win.current_monitor().or_else(|| win.primary_monitor()))
            .map(|mon| monitor_work_area(&mon))
            .unwrap_or(WorkArea {
                left: 0,
                top: 0,
                right: 1280,
                bottom: 720,
            });
        if self.model.settings.movement_mode == crate::config::MovementMode::Stationary {
            return cur;
        }
        let all: Vec<(i32, i32, i32, i32)> = self
            .window
            .as_ref()
            .map(|win| {
                win.available_monitors()
                    .map(|m| {
                        let a = monitor_work_area(&m);
                        (a.left, a.top, a.right, a.bottom)
                    })
                    .collect()
            })
            .unwrap_or_default();
        let cx = (self.model.pos_x + self.model.window_width() as f32 * 0.5).round() as i32;
        let (left, top, right, bottom) = crate::config::resolve_movement_bounds(
            self.model.settings.movement_mode,
            self.model.settings.movement_monitor_index,
            self.model.settings.movement_zone,
            (cur.left, cur.top, cur.right, cur.bottom),
            &all,
            cx,
        );
        WorkArea {
            left,
            top,
            right,
            bottom,
        }
    }

    fn on_peer_window_event(&mut self, index: usize, event: WindowEvent) {
        // Window managers swallow the button release that ends a drag of theirs, so the
        // next pointer event ends it. The delay skips events queued before they took over.
        const WM_TAKEOVER: Duration = Duration::from_millis(150);
        let fallback_area = self.current_work_area();
        let settings_snap = self.model.settings.clone();
        let slot = &mut self.peers.slots[index];
        let wm_drag_over = slot
            .view
            .wm_drag_since
            .is_some_and(|since| since.elapsed() > WM_TAKEOVER);
        match event {
            WindowEvent::RedrawRequested => self.present_peer_frame(index),
            WindowEvent::Moved(pos) => {
                slot.view.last_outer_pos = (pos.x, pos.y);
                // While falling these are late echoes of our own moves.
                if slot.model.dragging {
                    slot.model.pos_x = pos.x as f32;
                    slot.model.pos_y = pos.y as f32;
                }
            }
            WindowEvent::CursorEntered { .. } if wm_drag_over => {
                end_peer_drag(slot, fallback_area, &settings_snap)
            }
            WindowEvent::CursorMoved { position, .. } => {
                slot.view.cursor_local = (position.x as f32, position.y as f32);
                if wm_drag_over {
                    end_peer_drag(slot, fallback_area, &settings_snap);
                } else {
                    drag_peer(slot);
                }
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => match state {
                ElementState::Pressed => slot.view.press_local = Some(slot.view.cursor_local),
                ElementState::Released if slot.model.dragging => {
                    end_peer_drag(slot, fallback_area, &settings_snap)
                }
                ElementState::Released => {
                    if slot.view.press_local.take().is_some() {
                        slot.model.on_click();
                    }
                }
            },
            _ => {}
        }
    }

    fn frame_interval(&self) -> Duration {
        Duration::from_millis(self.peers.frame_interval_ms(&self.model) as u64)
    }

    fn execute_menu_action(&mut self, action: MenuAction) {
        let area = self.current_work_area();
        match action {
            MenuAction::SelectCharacter(id) => {
                if let Some(entry) = self.available_characters.iter().find(|c| c.id == id) {
                    if let Some(mut loaded) = load_for_settings(entry, &self.model.settings) {
                        if let Some(skin) = self.model.settings.active_skins.get(&loaded.id) {
                            loaded.set_skin(Some(skin));
                        }
                        self.character = loaded;
                        self.model.settings.active_character = self.character.id.clone();
                        self.model.settings.save();
                        self.model.trigger_gesture(
                            CompanionState::Wave,
                            true,
                            area,
                            &self.character.manifest,
                        );
                    }
                }
            }
            MenuAction::ReloadCharacters => {
                let dir = resolve_characters_dir();
                self.available_characters = discover_characters(&dir);
                self.model.show_important_bubble(
                    &trf("{0} personajes cargados", &[&self.available_characters.len()]),
                    2.4,
                    ParticleKind::Sparkle,
                );
            }
            MenuAction::StartPomodoro => self.model.start_pomodoro(area),
            MenuAction::StartCountdown => {
                let secs = (self.model.settings.timer_mins.clamp(1, 180) as f32) * 60.0;
                self.model.start_countdown(secs, area);
            }
            MenuAction::StartStopwatch => self.model.start_stopwatch(area),
            MenuAction::ToggleStudyPause => self.model.toggle_study_pause(),
            MenuAction::ResetStudy => self.model.reset_study_timer(),
            MenuAction::StopStudy => self.model.stop_study_mode(area),
            MenuAction::TogglePomodoroDnd => {
                self.model.settings.pomodoro_dnd = !self.model.settings.pomodoro_dnd;
                self.model.settings.save();
            }
            MenuAction::SelectTheme(theme) => {
                self.model.settings.theme = theme;
                self.model.settings.save();
                self.model.show_important_bubble(
                    &trf("Tema: {0}", &[&theme.display_name()]),
                    2.4,
                    ParticleKind::Sparkle,
                );
            }
            MenuAction::SelectSound(preset) => {
                self.model.settings.alarm_sound = preset;
                self.model.settings.save();
                play_event_sound(
                    preset,
                    &self.model.settings.custom_alarm_path,
                    self.model.settings.alarm_volume,
                    SoundEvent::TimerDone,
                );
                self.model.show_important_bubble(
                    &trf("Alarma: {0}", &[&preset.display_name()]),
                    2.4,
                    ParticleKind::Sparkle,
                );
            }
            MenuAction::SetActionPace(pace) => {
                self.model.set_action_pace(pace);
            }
            MenuAction::ToggleAutoMusic => {
                self.model.settings.auto_music = !self.model.settings.auto_music;
                self.model.settings.save();
            }
            MenuAction::ToggleAutoActivity => {
                self.model.settings.auto_activity = !self.model.settings.auto_activity;
                self.model.settings.save();
            }
            MenuAction::ToggleAutoMove => {
                self.model.settings.auto_move = !self.model.settings.auto_move;
                self.model.settings.save();
            }
            MenuAction::ToggleBubbles => {
                self.model.settings.show_bubbles = !self.model.settings.show_bubbles;
                self.model.settings.save();
            }
            MenuAction::RunPluginCommand(cmd) => self.model.run_plugin_command(&cmd, area),
            MenuAction::SpawnToy(kind) => {
                self.peers.toss(kind, None, &mut self.model, area);
                if self.link.is_connected() {
                    let act = self.model.current_activity_label().to_string();
                    let st = self.model.link_state_key().to_string();
                    self.link
                        .send_reaction(kind.reaction(), &act, &self.character.id, &st);
                }
            }
            MenuAction::TriggerGesture(st, say) => {
                self.model
                    .trigger_gesture(st, say, area, &self.character.manifest);
            }
            MenuAction::SetSize(px) => {
                self.model.set_size(px, area);
                self.model.settings.save();
                let nw = self.model.window_width().max(1) as u32;
                let nh = self.model.window_height().max(1) as u32;
                if let Some(win) = &self.window {
                    let _ = win.request_inner_size(PhysicalSize::new(nw, nh));
                }
                self.menu.update_canvas(nw as f32, nh as f32);
            }
            MenuAction::ToggleChibiLink => {
                if self.model.settings.chibi_link.has_saved_connection() {
                    let next_on = !self.link.is_connected();
                    self.model.settings.chibi_link.enabled = next_on;
                    self.model.settings.save();
                    self.link.reconfigure(self.model.settings.chibi_link.clone());
                    if next_on {
                        let act_label = self.model.current_link_activity_label();
                        let skey = self.model.link_state_key();
                        self.link
                            .maybe_publish_presence(&act_label, &self.character.id, skey);
                        let last = self.model.settings.chibi_link.last_peer_name.trim();
                        let msg = if !last.is_empty() {
                            trf("Buscando a {0}...", &[&last])
                        } else {
                            tr("¡Chibi Link reconectando!").to_string()
                        };
                        self.model
                            .show_important_bubble(&msg, 3.0, ParticleKind::Heart);
                    } else {
                        self.model.show_important_bubble(
                            tr("Chibi Link en pausa; el código sigue guardado"),
                            2.8,
                            ParticleKind::Sparkle,
                        );
                    }
                } else if let Err(msg) = spawn_self(&[STUDIO_FLAG]) {
                    self.model.say_custom(&msg, 4.0);
                }
            }
            MenuAction::CheckChibiLinkPeer => {
                let st = self.link.peer_status();
                let msg = if st.is_online() {
                    let act = tr(&st.activity_label);
                    if !st.name.is_empty() {
                        format!("{} · {}", st.name, act)
                    } else {
                        act.to_string()
                    }
                } else if self.link.is_connected() {
                    tr("Conectado (esperando amigo...)").to_string()
                } else {
                    tr("Desconectado (sin tráfico)").to_string()
                };
                self.model
                    .show_important_bubble(&msg, 3.2, ParticleKind::Sparkle);
            }
            MenuAction::NewChibiLinkCode => {
                let code = crate::chibi_link::generate_pairing_code();
                self.model.settings.chibi_link.pairing_code = code.clone();
                self.model.settings.chibi_link.enabled = true;
                self.model.settings.chibi_link.last_peer_name.clear();
                self.model.settings.chibi_link.last_peer_char_id.clear();
                self.model.settings.save();
                self.link.reconfigure(self.model.settings.chibi_link.clone());
                copy_to_clipboard(&code);
                self.model.show_important_bubble(
                    tr("Código copiado"),
                    3.0,
                    ParticleKind::Heart,
                );
            }
            MenuAction::ForgetChibiLink => {
                self.model.settings.chibi_link.enabled = false;
                self.model.settings.chibi_link.pairing_code.clear();
                self.model.settings.chibi_link.last_peer_name.clear();
                self.model.settings.chibi_link.last_peer_char_id.clear();
                self.model.settings.save();
                self.link.reconfigure(self.model.settings.chibi_link.clone());
                self.model.show_important_bubble(
                    tr("Desconectado (sin tráfico)"),
                    2.6,
                    ParticleKind::Sparkle,
                );
            }
            MenuAction::ToggleGravity => {
                self.model.settings.gravity = !self.model.settings.gravity;
                self.model.settings.save();
                let msg = if self.model.settings.gravity {
                    tr("Gravedad activada")
                } else {
                    tr("Gravedad desactivada")
                };
                self.model.say_custom(msg, 2.0);
            }
            MenuAction::ToggleAutostart => {
                let next = !is_autostart_enabled(AUTOSTART_KEY_NAME);
                if set_autostart_enabled(AUTOSTART_KEY_NAME, next) {
                    let msg = if next {
                        tr("¡Inicio automático activado!")
                    } else {
                        tr("Inicio automático desactivado")
                    };
                    self.model.say_custom(msg, 2.5);
                }
            }
            MenuAction::OpenStudio => {
                if let Err(msg) = spawn_self(&[STUDIO_FLAG]) {
                    self.model.say_custom(&msg, 4.0);
                }
            }
            MenuAction::GoHome => self.model.place_in_home_corner(area),
            MenuAction::Quit => self.model.request_graceful_exit(&self.character.manifest),
        }
    }

    fn apply_studio_changes(&mut self, fresh: Settings) {
        let poll = fresh.performance.activity_poll();
        if poll != self.model.settings.performance.activity_poll() {
            self.activity.stop();
            self.activity = WindowsActivityDetector::start(poll, Duration::from_millis(3000));
        }
        let translate = self.model.settings.language != fresh.language;
        let prev_size = self.model.settings.size;
        let prev_cal = (
            self.model.settings.calendar_enabled,
            self.model.settings.calendar_ics_urls.clone(),
            self.model.settings.calendar_custom_dates.clone(),
        );
        if self.model.adopt_studio_settings(&fresh) {
            self.link.reconfigure(self.model.settings.chibi_link.clone());
        } else {
            let share_priv = self.model.settings.chibi_link.share_private_preview;
            if share_priv != self.link.share_private_preview_enabled() {
                self.link.set_share_private_preview(share_priv);
                self.shared_preview_poses.clear();
            }
        }
        if self.model.settings.size != prev_size {
            let area = self.current_work_area();
            self.model.set_size(self.model.settings.size, area);
            let nw = self.model.window_width().max(1) as u32;
            let nh = self.model.window_height().max(1) as u32;
            if let Some(win) = &self.window {
                let _ = win.request_inner_size(PhysicalSize::new(nw, nh));
            }
            self.menu.update_canvas(nw as f32, nh as f32);
        }
        let next_cal = (
            self.model.settings.calendar_enabled,
            self.model.settings.calendar_ics_urls.clone(),
            self.model.settings.calendar_custom_dates.clone(),
        );
        if next_cal != prev_cal {
            self.calendar.update_config(CalendarConfig {
                ics_sources: self.model.settings.calendar_ics_urls.clone(),
                custom_dates: self.model.settings.calendar_custom_dates.clone(),
                enabled: self.model.settings.calendar_enabled,
            });
        }
        if translate {
            if let Some(tray) = &self.tray {
                tray::refresh_menu(tray);
            }
        }
        self.updates.set_config((&fresh).into());
        self.weather.update_config(fresh.weather.clone());
        let chess_on = fresh.chess_turn_alerts
            && chibi_companion::plugin_host::is_game_extension_enabled(
                &chibi_companion::plugin_host::plugins_dir(),
                &fresh.enabled_plugins,
                "chess",
            );
        self.chess_turns
            .reconfigure(chess_on, &fresh.chess_com_username);
        if fresh.active_character != self.character.id || self.character.changed_on_disk() {
            self.available_characters = discover_characters(&resolve_characters_dir());
            self.execute_menu_action(MenuAction::SelectCharacter(fresh.active_character));
        } else {
            let desired_skin = fresh.active_skins.get(&self.character.id).map(String::as_str);
            self.character.set_skin(desired_skin);
        }
    }

    fn present_frame(&mut self) {
        let hidden = self.model.is_visually_hidden() && !self.menu.is_open();
        if hidden && self.last_frame_blank {
            return;
        }

        let w = self.model.window_width().max(1) as u32;
        let h = self.model.window_height().max(1) as u32;
        self.renderer.resize(w, h);
        self.menu.update_canvas(w as f32, h as f32);

        let target_pos = (
            self.model.pos_x.round() as i32,
            self.model.pos_y.round() as i32,
        );
        let snap = self.menu.is_open().then(|| build_menu_snapshot(
            &self.available_characters,
            &self.character,
            &self.model,
            &self.link,
            &self.model.settings.chibi_link.last_peer_name,
        ));
        let palette = crate::theme::resolve_palette(
            self.model.settings.theme,
            self.model.settings.use_character_theme,
            self.character.manifest.theme.as_ref(),
        );

        if let Some(backend) = self.backend.as_mut() {
            if !self.drag_active && target_pos != self.last_outer_pos {
                backend.overlay.set_position(target_pos.0, target_pos.1);
                self.last_outer_pos = target_pos;
            }

            let model = &self.model;
            let character = &self.character;
            let renderer = &mut self.renderer;
            let menu = &self.menu;
            if backend.presenter.present(w, h, &mut |buf| {
                if let Some(snap) = &snap {
                    renderer.render_to_argb_u32_with_overlay(model, character, buf, |pm, font| {
                        menu.draw(pm, font, snap, &palette);
                    });
                } else {
                    renderer.render_to_argb_u32(model, character, buf);
                }
            }) {
                self.last_frame_blank = hidden;
            }
        }
    }

    fn present_peer_frame(&mut self, index: usize) {
        let pal = crate::theme::resolve_palette(
            self.model.settings.theme,
            self.model.settings.use_character_theme,
            self.character.manifest.theme.as_ref(),
        );
        let PeerSlot {
            model,
            character: Some(character),
            view,
            ..
        } = &mut self.peers.slots[index]
        else {
            return;
        };
        let w = model.window_width().max(1) as u32;
        let h = model.window_height().max(1) as u32;
        let renderer = view.renderer.get_or_insert_with(|| Renderer::new(w, h));
        renderer.resize(w, h);

        let Some(backend) = view.backend.as_mut() else {
            return;
        };
        let target_pos = (model.pos_x.round() as i32, model.pos_y.round() as i32);
        if !model.dragging && target_pos != view.last_outer_pos {
            backend.overlay.set_position(target_pos.0, target_pos.1);
            view.last_outer_pos = target_pos;
        }
        backend.presenter.present(w, h, &mut |buf| {
            renderer.render_peer_to_argb_u32(model, &self.model.settings, character, pal, buf)
        });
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
        if let Some(loaded) = load_for_settings(&self.available_characters[next_idx], &self.model.settings) {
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
}

/// Applies the user's local monitor/multi-monitor/custom-zone rules to friend chibis too!
fn peer_work_area(
    view: &PeerView,
    peer: &crate::peer_chibi::PeerChibiModel,
    settings: &Settings,
    fallback: WorkArea,
) -> WorkArea {
    let cur = view
        .window
        .as_ref()
        .and_then(|win| win.current_monitor())
        .map(|mon| monitor_work_area(&mon))
        .unwrap_or(fallback);
    if settings.movement_mode == crate::config::MovementMode::Stationary {
        return cur;
    }
    let all: Vec<(i32, i32, i32, i32)> = view
        .window
        .as_ref()
        .map(|win| {
            win.available_monitors()
                .map(|m| {
                    let a = monitor_work_area(&m);
                    (a.left, a.top, a.right, a.bottom)
                })
                .collect()
        })
        .unwrap_or_default();
    let cx = (peer.pos_x + peer.window_width() as f32 * 0.5).round() as i32;
    let (left, top, right, bottom) = crate::config::resolve_movement_bounds(
        settings.movement_mode,
        settings.movement_monitor_index,
        settings.movement_zone,
        (cur.left, cur.top, cur.right, cur.bottom),
        &all,
        cx,
    );
    WorkArea {
        left,
        top,
        right,
        bottom,
    }
}

fn drag_peer(slot: &mut PeerSlot<PeerView>) {
    let PeerSlot { model, view, .. } = slot;
    let Some(press) = view.press_local else {
        return;
    };
    let dx = view.cursor_local.0 - press.0;
    let dy = view.cursor_local.1 - press.1;
    let (Some(win), Some(backend)) = (&view.window, view.backend.as_mut()) else {
        return;
    };
    let direct_drag = backend.overlay.supports_direct_drag();
    if !model.dragging {
        if dx.abs() + dy.abs() <= 4.0 {
            return;
        }
        model.on_drag_start();
        if !direct_drag {
            view.wm_drag_since = Some(Instant::now());
            let _ = win.drag_window();
        }
    }
    if direct_drag {
        model.pos_x += dx;
        model.pos_y += dy;
        let target = (model.pos_x.round() as i32, model.pos_y.round() as i32);
        if target != view.last_outer_pos {
            backend.overlay.set_position(target.0, target.1);
            view.last_outer_pos = target;
        }
    }
}

fn end_peer_drag(slot: &mut PeerSlot<PeerView>, fallback_area: WorkArea, settings: &Settings) {
    let PeerSlot { model, view, .. } = slot;
    view.press_local = None;
    if view.wm_drag_since.take().is_some() {
        // The `Moved` events of the drag can still be waiting in the queue.
        if let Some(Ok(pos)) = view.window.as_ref().map(|w| w.outer_position()) {
            view.last_outer_pos = (pos.x, pos.y);
            model.pos_x = pos.x as f32;
            model.pos_y = pos.y as f32;
        }
    }
    let area = peer_work_area(view, model, settings, fallback_area);
    model.on_drag_release(area, settings.gravity);
}

fn ensure_peer_window(
    slot: &mut PeerSlot<PeerView>,
    event_loop: &ActiveEventLoop,
    always_on_top: bool,
) {
    let PeerSlot { model, view, .. } = slot;
    if view.window.is_some() {
        return;
    }
    let pw = model.window_width().max(1) as u32;
    let ph = model.window_height().max(1) as u32;
    let mut attrs = WindowAttributes::default()
        .with_title("Chibi Link Friend")
        .with_inner_size(PhysicalSize::new(pw, ph))
        .with_decorations(false)
        .with_transparent(true)
        .with_resizable(false);
    if always_on_top {
        attrs = attrs.with_window_level(WindowLevel::AlwaysOnTop);
    }
    if let Ok(win) = event_loop.create_window(attrs) {
        let rc = Rc::new(win);
        let mut backend = create_unix_backend(rc.clone());
        backend.overlay.configure_overlay(always_on_top);
        let init_pos = (model.pos_x.round() as i32, model.pos_y.round() as i32);
        backend.overlay.set_position(init_pos.0, init_pos.1);
        view.last_outer_pos = init_pos;
        view.window = Some(rc);
        view.backend = Some(backend);
    }
}

impl ApplicationHandler<TrayCommand> for UnixApp {
    /// The event loop closes the display when it ends; whatever still uses it by then crashes.
    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.peers.slots.clear();
        self.backend = None;
        self.window = None;
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, command: TrayCommand) {
        match command {
            TrayCommand::OpenStudio => self.execute_menu_action(MenuAction::OpenStudio),
            TrayCommand::LaunchChibi => self.execute_menu_action(MenuAction::GoHome),
            TrayCommand::SetPreset(preset) => {
                match Settings::update(|s| s.performance = s.performance.with_preset(preset)) {
                    Ok(settings) => self.apply_studio_changes(settings),
                    Err(e) => self.model.say_custom(&e, 4.0),
                }
            }
            TrayCommand::Quit => {
                let proxy = self.proxy.clone();
                crate::studio::quit_running_instance(move || {
                    let _ = proxy.send_event(TrayCommand::QuitConfirmed);
                });
            }
            TrayCommand::QuitConfirmed => {
                self.execute_menu_action(MenuAction::Quit);
            }
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }

        let proxy = self.proxy.clone();
        self.tray = TrayHandle::spawn(&crate::studio::app_icon(64), Box::new(move |cmd| {
            let _ = proxy.send_event(cmd);
        }));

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

        let mut backend = create_unix_backend(win.clone());
        backend.overlay.configure_overlay(self.model.settings.always_on_top);

        self.window = Some(win);
        self.backend = Some(backend);

        let area = self.current_work_area();
        self.model.place_in_home_corner(area);
        let init_pos = (
            self.model.pos_x.round() as i32,
            self.model.pos_y.round() as i32,
        );
        if let Some(backend) = self.backend.as_mut() {
            backend.overlay.set_position(init_pos.0, init_pos.1);
        }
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
        let peer = self
            .peers
            .slots
            .iter()
            .position(|s| s.view.window.as_ref().is_some_and(|w| w.id() == window_id));
        if let Some(index) = peer {
            self.on_peer_window_event(index, event);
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
            WindowEvent::Focused(false) => {
                if self.menu.is_open() {
                    self.menu.close();
                    self.menu_left_at = None;
                    if let Some(win) = &self.window {
                        win.request_redraw();
                    }
                }
            }
            WindowEvent::CursorLeft { .. } => {
                if self.menu.is_open() {
                    self.menu_left_at = Some(Instant::now());
                }
            }
            WindowEvent::CursorEntered { .. } => {
                self.menu_left_at = None;
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor_local = (position.x as f32, position.y as f32);
                self.menu_left_at = None;
                if self.model.closing {
                    return;
                }
                if self.menu.is_open() {
                    let snap = build_menu_snapshot(
                        &self.available_characters,
                        &self.character,
                        &self.model,
                        &self.link,
                        &self.model.settings.chibi_link.last_peer_name,
                    );
                    let changed =
                        self.menu
                            .on_cursor_moved(self.cursor_local.0, self.cursor_local.1, &snap);
                    if changed {
                        if let Some(win) = &self.window {
                            win.request_redraw();
                        }
                    }
                    return;
                }
                if self.left_down && !self.drag_active {
                    let dist = (self.cursor_local.0 - self.drag_start_local.0).abs()
                        + (self.cursor_local.1 - self.drag_start_local.1).abs();
                    if dist > 4.0 {
                        self.drag_active = true;
                        self.last_click_time = None;
                        let area = self.current_work_area();
                        self.model.on_drag_start(area, &self.character.manifest);
                        let direct_drag = self
                            .backend
                            .as_ref()
                            .map(|b| b.overlay.supports_direct_drag())
                            .unwrap_or(false);
                        if direct_drag {
                            if let Some(backend) = self.backend.as_mut() {
                                let dx = self.cursor_local.0 - self.drag_start_local.0;
                                let dy = self.cursor_local.1 - self.drag_start_local.1;
                                self.model.pos_x += dx;
                                self.model.pos_y += dy;
                                let nx = self.model.pos_x.round() as i32;
                                let ny = self.model.pos_y.round() as i32;
                                if (nx, ny) != self.last_outer_pos {
                                    backend.overlay.set_position(nx, ny);
                                    self.last_outer_pos = (nx, ny);
                                }
                            }
                        } else if let Some(win) = &self.window {
                            let _ = win.drag_window();
                        }
                        if let Some(win) = &self.window {
                            win.request_redraw();
                        }
                    }
                } else if self.left_down && self.drag_active {
                    if let Some(backend) = self.backend.as_mut() {
                        if backend.overlay.supports_direct_drag() {
                            let dx = self.cursor_local.0 - self.drag_start_local.0;
                            let dy = self.cursor_local.1 - self.drag_start_local.1;
                            if dx.abs() > 0.25 || dy.abs() > 0.25 {
                                self.model.pos_x += dx;
                                self.model.pos_y += dy;
                                self.model.drag_vel_x =
                                    self.model.drag_vel_x * 0.55 + (dx * 60.0) * 0.45;
                                let nx = self.model.pos_x.round() as i32;
                                let ny = self.model.pos_y.round() as i32;
                                if (nx, ny) != self.last_outer_pos {
                                    backend.overlay.set_position(nx, ny);
                                    self.last_outer_pos = (nx, ny);
                                }
                            }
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
                        if self.menu.is_open() {
                            return;
                        }
                        self.left_down = true;
                        self.drag_active = false;
                        self.drag_start_local = self.cursor_local;
                    }
                }
                (MouseButton::Left, ElementState::Released) => {
                    if self.menu.is_open() {
                        let snap = build_menu_snapshot(
                            &self.available_characters,
                            &self.character,
                            &self.model,
                            &self.link,
                            &self.model.settings.chibi_link.last_peer_name,
                        );
                        let action = self.menu.on_left_click(
                            self.cursor_local.0,
                            self.cursor_local.1,
                            &snap,
                        );
                        if let Some(act) = action {
                            self.execute_menu_action(act);
                        }
                        if let Some(win) = &self.window {
                            win.request_redraw();
                        }
                        return;
                    }
                    if !self.left_down {
                        return;
                    }
                    self.left_down = false;
                    let area = self.current_work_area();
                    if self.drag_active {
                        self.drag_active = false;
                        let direct_drag = self
                            .backend
                            .as_ref()
                            .map(|b| b.overlay.supports_direct_drag())
                            .unwrap_or(false);
                        if !direct_drag {
                            if let Some(win) = &self.window {
                                if let Ok(pos) = win.outer_position() {
                                    self.model.pos_x = pos.x as f32;
                                    self.model.pos_y = pos.y as f32;
                                    self.last_outer_pos = (pos.x, pos.y);
                                }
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
                            if self.model.settings.llm.enabled
                                && self.model.settings.llm.dynamic_bubbles
                            {
                                let llm_cfg = &self.model.settings.llm;
                                let act_snap = self.activity.get_status();
                                let screen_ctx = if llm_cfg.screen_awareness
                                    && llm_cfg.screen_disclaimer_accepted
                                {
                                    crate::llm::sanitize_screen_context(
                                        &act_snap.foreground_app,
                                        &act_snap.foreground_title,
                                    )
                                } else {
                                    None
                                };
                                let mut eff_manifest = self.character.manifest.clone();
                                eff_manifest.personality = self
                                    .model
                                    .settings
                                    .effective_personality(
                                        &self.character.id,
                                        &self.character.manifest,
                                    );
                                let act = self.model.current_link_activity_label();
                                self.llm.request_reactive_bubble_with_context(
                                    llm_cfg,
                                    &eff_manifest,
                                    &act,
                                    screen_ctx,
                                    "the user clicked or petted you affectionately",
                                );
                            }
                        }
                    }
                }
                (MouseButton::Right, ElementState::Released) if !self.model.closing => {
                    let w = self.model.window_width().max(1) as f32;
                    let h = self.model.window_height().max(1) as f32;
                    self.menu.toggle(w, h);
                    self.menu_left_at = None;
                    if let Some(win) = &self.window {
                        win.request_redraw();
                    }
                }
                (MouseButton::Middle, ElementState::Released) if !self.model.closing => {
                    self.cycle_character();
                }
                _ => {}
            },
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state != ElementState::Pressed || self.model.closing {
                    return;
                }
                let area = self.current_work_area();
                if let Key::Character(ref s) = event.logical_key {
                    if let Some(ch) = s.chars().next() {
                        let sc = self.model.settings.shortcuts.clone();
                        if sc.enabled {
                            if crate::config::ShortcutConfig::matches(&sc.toss_ball, ch) {
                                self.execute_menu_action(MenuAction::SpawnToy(
                                    crate::state::ToyKind::Ball,
                                ));
                                return;
                            }
                            if crate::config::ShortcutConfig::matches(&sc.toss_cookie, ch) {
                                self.execute_menu_action(MenuAction::SpawnToy(
                                    crate::state::ToyKind::Cookie,
                                ));
                                return;
                            }
                            if crate::config::ShortcutConfig::matches(&sc.next_character, ch) {
                                self.cycle_character();
                                return;
                            }
                            if crate::config::ShortcutConfig::matches(&sc.dance, ch) {
                                self.execute_menu_action(MenuAction::TriggerGesture(
                                    CompanionState::Dance,
                                    true,
                                ));
                                return;
                            }
                            if crate::config::ShortcutConfig::matches(&sc.toggle_pomodoro, ch) {
                                if self.model.study_mode == crate::state::StudyTimerMode::Off {
                                    self.model.start_pomodoro(area);
                                } else {
                                    self.model.toggle_study_pause();
                                }
                                return;
                            }
                            if crate::config::ShortcutConfig::matches(&sc.open_studio, ch) {
                                self.execute_menu_action(MenuAction::OpenStudio);
                                return;
                            }
                        }
                    }
                }
                match &event.logical_key {
                    Key::Named(NamedKey::Escape) => {
                        if self.menu.is_open() {
                            self.menu.close();
                            if let Some(win) = &self.window {
                                win.request_redraw();
                            }
                        } else {
                            self.model.request_graceful_exit(&self.character.manifest);
                        }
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
                                &trf("Tema: {0}", &[&next.display_name()]),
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
                                &trf("Alarma: {0}", &[&next.display_name()]),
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
                                    let act_label = self.model.current_link_activity_label();
                                    let skey = self.model.link_state_key();
                                    self.link.maybe_publish_presence(
                                        &act_label,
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
                                        trf("Buscando a {0}...", &[&self.model.settings.chibi_link.last_peer_name.trim()])
                                    } else {
                                        tr("¡Chibi Link reconectando!").to_string()
                                    };
                                    self.model
                                        .show_important_bubble(&msg, 3.0, ParticleKind::Heart);
                                } else {
                                    self.model
                                        .say_custom(tr("Online pausado (conexión guardada)"), 2.5);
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
                                    tr("¡Inicio automático activado!")
                                } else {
                                    tr("Inicio automático desactivado")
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
        let frame_interval = self.frame_interval();
        let elapsed = now.saturating_duration_since(self.last_tick);
        if self.menu.is_open()
            && self
                .menu_left_at
                .is_some_and(|t| t.elapsed() >= Duration::from_millis(650))
        {
            self.menu.close();
            self.menu_left_at = None;
            if let Some(win) = &self.window {
                win.request_redraw();
            }
        }

        if elapsed >= frame_interval {
            let dt = elapsed.as_secs_f32();
            self.last_tick = now;

            if let Some(fresh) = self.settings_watcher.poll() {
                self.apply_studio_changes(fresh);
            }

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
                } else if let Some(update) = self.updates.take_announcement() {
                    self.model.announce_update(&update.tag);
                }
            }

            if let Some(reply) = self.llm.pop_reply() {
                if !self.model.should_dnd() {
                    if let Some(pose) = reply.pose_hint.as_deref() {
                        self.model
                            .apply_llm_pose_hint(pose, area, &self.character.manifest);
                    }
                    let dur = if reply.from_user_chat { 7.5 } else { 5.5 };
                    let kind = if reply.from_user_chat {
                        ParticleKind::Heart
                    } else {
                        ParticleKind::Sparkle
                    };
                    self.model.show_important_bubble(&reply.text, dur, kind);
                }
            } else if !self.model.should_dnd() && self.model.settings.llm.enabled {
                let llm_cfg = &self.model.settings.llm;
                let screen_ctx = if llm_cfg.screen_awareness && llm_cfg.screen_disclaimer_accepted {
                    crate::llm::sanitize_screen_context(&act.foreground_app, &act.foreground_title)
                } else {
                    None
                };
                let traits = self
                    .model
                    .settings
                    .effective_personality(&self.character.id, &self.character.manifest);
                let mut eff_manifest = self.character.manifest.clone();
                eff_manifest.personality = traits;
                let ctx_label = self.model.current_link_activity_label();
                self.llm.maybe_comment_on_context(
                    llm_cfg,
                    &eff_manifest,
                    &ctx_label,
                    screen_ctx,
                    traits.chattiness,
                );
            }

            let act_label = self.model.current_link_activity_label();
            let state_key = self.model.link_state_key();
            self.link
                .maybe_publish_presence(&act_label, &self.character.id, state_key);

            let preview_px: u32 = if self.link.is_duplex_relay() { 256 } else { 160 };
            let max_proactive_poses: usize = if self.link.is_duplex_relay() { 16 } else { 6 };
            if self.link.is_connected()
                && self.model.settings.chibi_link.share_private_preview
                && !self.link.is_rate_limited()
            {
                self.link.set_share_private_preview(true);
                if self.shared_preview_char.as_deref() != Some(self.character.id.as_str()) {
                    self.shared_preview_char = None;
                    self.shared_preview_poses.clear();
                }
                if self.link.take_peer_just_joined() {
                    self.shared_preview_poses.clear();
                }
                while let Some(req) = self.link.pop_preview_request() {
                    if req.char_id.eq_ignore_ascii_case(&self.character.id) {
                        self.shared_preview_char = Some(self.character.id.clone());
                        if let Some(key) = crate::peer_chibi::state_key_to_sprite_key(&req.pose_key) {
                            let canon = crate::peer_chibi::canonical_pose_name(key);
                            if let Some(png) = self.character.encode_pose_preview_png(key, preview_px) {
                                self.link.send_private_pose_preview(
                                    &self.character.id,
                                    canon,
                                    &png,
                                );
                                self.shared_preview_poses.insert(key);
                            }
                        }
                    }
                }
                if self.shared_preview_char.as_deref() == Some(self.character.id.as_str())
                    && self.shared_preview_poses.len() < max_proactive_poses
                {
                    if let Some(cur_key) = crate::peer_chibi::state_key_to_sprite_key(state_key) {
                        if self.shared_preview_poses.insert(cur_key) {
                            let canon = crate::peer_chibi::canonical_pose_name(cur_key);
                            if let Some(png) = self.character.encode_pose_preview_png(cur_key, preview_px) {
                                self.link.send_private_pose_preview(
                                    &self.character.id,
                                    canon,
                                    &png,
                                );
                            }
                        }
                    }
                }
            } else {
                self.link
                    .set_share_private_preview(self.model.settings.chibi_link.share_private_preview);
                while self.link.pop_preview_request().is_some() {}
            }

            // Read before the friend list: a sender is always in it by the time their event is.
            let events: Vec<_> = std::iter::from_fn(|| self.link.pop_event()).collect();
            let active_peers = self.link.active_peers();
            let peer_st = active_peers.first().cloned().unwrap_or_default();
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
            let merged_peers = crate::peer_chibi::merge_local_and_online_peers(
                &self.model.settings,
                &self.available_characters,
                &active_peers,
            );
            self.peers.sync(
                self.link.is_connected(),
                &merged_peers,
                self.model.settings.size,
                self.model.pos_x,
                self.model.window_width(),
                area,
            );
            let mut snapshot_dirty = false;
            let announce_enabled =
                !self.model.should_dnd() && self.model.settings.chibi_link.announce_peer_activity;
            for ev in events {
                if ev.is_chat_message {
                    self.group_messages.push(GroupMessageEntry {
                        from: ev.from.clone(),
                        text: ev.text.clone(),
                        outgoing: ev.outgoing,
                    });
                    if self.group_messages.len() > 30 {
                        self.group_messages.remove(0);
                    }
                    snapshot_dirty = true;
                }
                if ev.outgoing {
                    self.model.say_custom(&ev.text, 6.0);
                    continue;
                }
                if let Some(slot) = self.peers.get_mut(&ev.sender_sid) {
                    slot.model.on_incoming_event(&ev, announce_enabled);
                }
                if let Some(kind) = crate::state::ToyKind::from_reaction(&ev.reaction) {
                    self.peers
                        .toss(kind, Some(&ev.sender_sid), &mut self.model, area);
                }
                if ev.is_chat_message && !self.model.should_dnd() {
                    play_event_sound(
                        self.model.settings.alarm_sound,
                        &self.model.settings.custom_alarm_path,
                        self.model.settings.alarm_volume,
                        SoundEvent::LinkMessage,
                    );
                }
            }
            let sig: String = active_peers
                .iter()
                .map(|p| format!("{}:{}:{}", p.sid, p.name, p.activity_label))
                .collect::<Vec<_>>()
                .join("|");
            if snapshot_dirty || sig != self.last_group_sig {
                self.last_group_sig = sig;
                let snap = GroupSnapshot {
                    peers: active_peers
                        .iter()
                        .map(|p| GroupPeerSummary {
                            sid: p.sid.clone(),
                            name: p.name.clone(),
                            char_id: p.char_id.clone(),
                            activity_label: p.activity_label.clone(),
                        })
                        .collect(),
                    messages: self.group_messages.clone(),
                };
                save_group_snapshot(&snap);
            }

            self.peers.load_characters(
                &mut self.available_characters,
                &self.model.settings,
            );
            while let Some(preview) = self.link.pop_preview_image() {
                self.peers.apply_ephemeral_preview(
                    &preview.sender_sid,
                    &preview.char_id,
                    &preview.pose_key,
                    &preview.png_bytes,
                    &self.model.settings,
                );
            }
            if self.link.is_connected() && !self.link.is_rate_limited() {
                for (cid, pose) in self.peers.collect_preview_requests(&self.available_characters) {
                    self.link.send_preview_request(&cid, &pose);
                }
            }
            self.peers.tick_games(
                dt,
                &mut self.model,
                &self.character.manifest.phrases.play,
                self.link.my_sid(),
                area,
            );
            for slot in &mut self.peers.slots {
                ensure_peer_window(slot, event_loop, self.model.settings.always_on_top);
                let peer_area =
                    peer_work_area(&slot.view, &slot.model, &self.model.settings, area);
                slot.model.tick(dt, peer_area, self.model.settings.gravity);
                if let Some(win) = &slot.view.window {
                    win.request_redraw();
                }
            }

            if let Some(ev) = self.game_reactions.poll() {
                if !self.model.should_dnd() {
                    if !ev.pose.is_empty() {
                        self.model
                            .apply_llm_pose_hint(&ev.pose, area, &self.character.manifest);
                    }
                    let pk = match ev.particles.as_str() {
                        "heart" => ParticleKind::Heart,
                        _ => ParticleKind::Sparkle,
                    };
                    self.model
                        .show_important_bubble(&ev.message, ev.duration_secs, pk);
                }
            }
            if let Some(turn_game) = self.chess_turns.pop_alert() {
                if !self.model.should_dnd() {
                    let msg = trf(
                        "♟️ ¡Es tu turno en Chess.com contra {0}!",
                        &[&turn_game.opponent],
                    );
                    self.model
                        .show_important_bubble(&msg, 8.5, ParticleKind::Sparkle);
                    self.model.trigger_squash(0.90, 1.14);
                    play_event_sound_with_pack(
                        self.model.settings.active_sound_pack.as_deref(),
                        self.model.settings.alarm_sound,
                        &self.model.settings.custom_alarm_path,
                        self.model.settings.alarm_volume,
                        SoundEvent::CalendarReminder,
                    );
                }
            }
            if self.model.settings.weather.enabled {
                if let Some(snap) = self.weather.latest() {
                    self.model.weather_kind = Some(snap.kind);
                    self.model.weather_polluted = snap.us_aqi.is_some_and(|a| a >= 101)
                        || snap.pm2_5.is_some_and(|p| p >= 35.5);
                }
                if let Some((kind, msg)) = self.weather.take_pending_alert() {
                    let area = self.current_work_area();
                    self.model.apply_weather_alert(kind, &msg, area);
                }
            } else {
                self.model.weather_kind = None;
                self.model.weather_polluted = false;
            }

            if self.model.timer_just_finished {
                self.model.timer_just_finished = false;
                play_event_sound_with_pack(
                    self.model.settings.active_sound_pack.as_deref(),
                    self.model.settings.alarm_sound,
                    &self.model.settings.custom_alarm_path,
                    self.model.settings.alarm_volume,
                    SoundEvent::TimerDone,
                );
            }
            if self.model.wellness_sound_pending {
                self.model.wellness_sound_pending = false;
                play_event_sound_with_pack(
                    self.model.settings.active_sound_pack.as_deref(),
                    self.model.settings.alarm_sound,
                    &self.model.settings.custom_alarm_path,
                    self.model.settings.alarm_volume,
                    SoundEvent::Wellness,
                );
            }
            if self.model.take_voice() {
                if let Some(voice) = &self.character.manifest.voice {
                    play_character_voice(
                        voice,
                        self.model.settings.alarm_sound,
                        self.model.settings.alarm_volume,
                    );
                }
            }
            if self.model.toy_catch_sound_pending {
                self.model.toy_catch_sound_pending = false;
                play_event_sound_with_pack(
                    self.model.settings.active_sound_pack.as_deref(),
                    self.model.settings.alarm_sound,
                    &self.model.settings.custom_alarm_path,
                    self.model.settings.alarm_volume,
                    SoundEvent::ToyCatch,
                );
            }

            if self.model.should_exit || termination_requested() {
                self.dnd.disable();
                self.calendar.stop();
                self.activity.stop();
                event_loop.exit();
                return;
            }

            if !(self.model.is_visually_hidden() && self.last_frame_blank) {
                if let Some(win) = &self.window {
                    win.request_redraw();
                }
            }
            let next_interval = self.frame_interval();
            event_loop.set_control_flow(ControlFlow::WaitUntil(now + next_interval));
        } else {
            event_loop.set_control_flow(ControlFlow::WaitUntil(self.last_tick + frame_interval));
        }
    }
}

pub fn run_app() {
    let event_loop = EventLoop::<TrayCommand>::with_user_event().build().expect("failed to create event loop");
    let mut app = UnixApp::new(event_loop.create_proxy());
    let _ = event_loop.run_app(&mut app);
}
