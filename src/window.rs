//! Native Win32 layered window with live custom character switching,
//! Study Mode (Pomodoro + Cronómetro), smart activity detection, and System Tray menu.

use std::cell::RefCell;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetMonitorInfoW,
    MonitorFromPoint, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ, MONITORINFO,
    MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::Shell::{
    ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW,
    GetCursorPos, GetMessageW, KillTimer, LoadCursorW, PostQuitMessage, RegisterClassW,
    SetForegroundWindow, SetTimer, SetWindowPos, TrackPopupMenuEx, TranslateMessage,
    UpdateLayeredWindow, CS_DBLCLKS, HICON, HWND_NOTOPMOST, HWND_TOPMOST, IDC_ARROW, MSG,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_SHOWNORMAL, SW_SHOWNOACTIVATE,
    TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD, ULW_ALPHA, WM_APP, WM_CLOSE, WM_DESTROY,
    WM_DRAWITEM, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MEASUREITEM,
    WM_MOUSEMOVE, WM_RBUTTONUP, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::calendar::{
    validate_safe_https_url, CalendarConfig, CalendarMonitor, CustomImportantDate,
};
use crate::character::{
    discover_characters, fallback_builtin_character, load_for_settings, resolve_characters_dir,
    CharacterEntry, LoadedCharacter, SpriteKey,
};
use crate::chibi_link::{
    generate_pairing_code, save_group_snapshot, ChibiLinkClient, GroupMessageEntry,
    GroupPeerSummary, GroupSnapshot, TxFeedback,
};
use crate::config::{
    enumerate_desktop_monitors, is_taskbar_autohide, resolve_movement_bounds, ActionPace,
    MovementMode, Settings, SettingsWatcher,
};
use crate::dialogs::{
    pick_custom_sound_file, pick_local_ics_file, prompt_chibi_link_setup, prompt_chibi_message,
    prompt_countdown_seconds, prompt_google_calendar_wizard, prompt_important_date,
    prompt_llm_chat, prompt_other_calendar_wizard, prompt_pomodoro_times, show_themed_info_dialog,
};
use crate::dnd::DndController;
use crate::i18n::{tr, trf};
use crate::llm::LlmCompanionClient;
use crate::music::WindowsActivityDetector;
use crate::peer_chibi::{PeerChibiModel, PeerGroup, PeerSlot};
use crate::process::{spawn_self, STUDIO_FLAG};
use crate::renderer::Renderer;
use crate::sound::{play_event_sound, play_character_voice, play_event_sound_with_pack, AlarmSoundPreset, SoundEvent};
use chibi_companion::games::chess::ChessTurnMonitor;
use crate::weather::WeatherMonitor;
use crate::startup::{is_autostart_enabled, set_autostart_enabled};
use crate::state::{CompanionModel, CompanionState, ParticleKind, StudyTimerMode, WorkArea};
use crate::theme::ThemeId;
use crate::updater::{monitor_for_companion, UpdateMonitor};
use crate::themed_menu::{handle_draw_item, handle_measure_item, ThemedMenuBuilder};

const AUTOSTART_KEY_NAME: &str = "ChibiCompanion";

const TIMER_ID: usize = 1;
const WM_TRAYICON: u32 = WM_APP + 1;
const TRAY_UID: u32 = 1002;

const CMD_WAVE: u32 = 101;
const CMD_MUSIC_MANUAL: u32 = 102;
const CMD_POPCORN_MANUAL: u32 = 103;
const CMD_PEEK_MANUAL: u32 = 104;
const CMD_STUDY_POSE_MANUAL: u32 = 105;
const CMD_GAMING_MANUAL: u32 = 111;
const CMD_HAPPY: u32 = 106;
const CMD_WINK: u32 = 107;
const CMD_DANCE: u32 = 108;
const CMD_SLEEP: u32 = 109;
const CMD_WALK: u32 = 110;
const CMD_RUN: u32 = 112;
const CMD_JUMP: u32 = 113;
const CMD_SHY: u32 = 114;
const CMD_POUT: u32 = 115;
const CMD_ANGRY: u32 = 116;
const CMD_CRY: u32 = 117;
const CMD_DRINKING: u32 = 118;
const CMD_SNACK: u32 = 119;
const CMD_RELAX: u32 = 120;

const CMD_STUDY_POMODORO: u32 = 151;
const CMD_STUDY_POMODORO_15_3: u32 = 152;
const CMD_STUDY_POMODORO_25_5: u32 = 153;
const CMD_STUDY_POMODORO_50_10: u32 = 154;
const CMD_STUDY_POMODORO_CUSTOM: u32 = 155;
const CMD_TIMER_5M: u32 = 161;
const CMD_TIMER_10M: u32 = 162;
const CMD_TIMER_15M: u32 = 163;
const CMD_TIMER_30M: u32 = 164;
const CMD_TIMER_CUSTOM: u32 = 165;
const CMD_STUDY_STOPWATCH: u32 = 171;
const CMD_STUDY_PAUSE_RESUME: u32 = 172;
const CMD_STUDY_RESET: u32 = 173;
const CMD_STUDY_STOP: u32 = 174;
const CMD_TOGGLE_POMO_DND: u32 = 175;

const CMD_CAL_VIEW: u32 = 181;
const CMD_CAL_GOOGLE: u32 = 182;
const CMD_CAL_OTHER_ICS: u32 = 186;
const CMD_CAL_LOCAL_ICS: u32 = 187;
const CMD_CAL_ADD_DATE: u32 = 183;
const CMD_CAL_CLEAR_ICS: u32 = 184;
const CMD_CAL_TOGGLE: u32 = 185;

const CMD_LINK_SEND_MSG: u32 = 191;
const CMD_LINK_NEW_CODE: u32 = 192;
const CMD_LINK_CONNECT: u32 = 193;
const CMD_LINK_CHECK_PEER: u32 = 194;
const CMD_LINK_DISCONNECT: u32 = 195;
const CMD_LINK_SECURITY_INFO: u32 = 196;
const CMD_LINK_TOGGLE_ONLINE: u32 = 197;
const CMD_LINK_FORGET: u32 = 198;

const CMD_TOY_BALL: u32 = 199;
const CMD_TOY_COOKIE: u32 = 200;
const CMD_TOY_YARN: u32 = 210;
const CMD_TOY_WATERING_CAN: u32 = 211;
const CMD_GAME_TTT: u32 = 220;
const CMD_GAME_SHELL: u32 = 221;
const CMD_GAME_BALL: u32 = 222;
const CMD_GAME_CHESS: u32 = 223;
const CMD_GAME_MINE: u32 = 224;

const CMD_THEME_BASE: u32 = 500;
const CMD_SOUND_PRESET_BASE: u32 = 600;
const CMD_SOUND_PICK_CUSTOM: u32 = 610;
const CMD_SOUND_TEST: u32 = 611;
const CMD_SOUND_VOL_40: u32 = 612;
const CMD_SOUND_VOL_75: u32 = 613;
const CMD_SOUND_VOL_100: u32 = 614;
const CMD_PEER_COME_HERE: u32 = 620;
const CMD_LOCAL_MAKE_PRIMARY: u32 = 621;
const CMD_LOCAL_REMOVE_EXTRA: u32 = 622;
const CMD_PACE_BASE: u32 = 650;
const CMD_PLUGIN_BASE: u32 = 700;

const CMD_TOGGLE_AUTO_MUSIC: u32 = 201;
const CMD_TOGGLE_AUTO_ACTIVITY: u32 = 202;
const CMD_TOGGLE_AUTO_MOVE: u32 = 203;
const CMD_TOGGLE_TOP: u32 = 204;
const CMD_TOGGLE_GRAVITY: u32 = 205;
const CMD_TOGGLE_BUBBLES: u32 = 206;
const CMD_TOGGLE_AUTOSTART: u32 = 207;

const CMD_SIZE_SM: u32 = 301;
const CMD_SIZE_MD: u32 = 302;
const CMD_SIZE_LG: u32 = 303;
const CMD_SIZE_XL: u32 = 304;

const CMD_OPEN_CHARS_DIR: u32 = 400;
const CMD_RELOAD_CHARS: u32 = 401;
const CMD_HOME: u32 = 402;
const CMD_QUIT: u32 = 403;
const CMD_OPEN_STUDIO: u32 = 404;
const CMD_QUIT_ALL: u32 = 405;
const CMD_LLM_CHAT: u32 = 406;

const CMD_CHAR_BASE: u32 = 1000;

struct DibBuffer {
    hdc: HDC,
    hbm: HBITMAP,
    old_obj: HGDIOBJ,
    bits: *mut u8,
    width: i32,
    height: i32,
}

impl DibBuffer {
    unsafe fn new(width: i32, height: i32) -> Self {
        let hdc = CreateCompatibleDC(None);
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut ptr: *mut std::ffi::c_void = std::ptr::null_mut();
        let hbm = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut ptr, None, 0)
            .expect("CreateDIBSection failed");
        let old_obj = SelectObject(hdc, hbm);
        Self {
            hdc,
            hbm,
            old_obj,
            bits: ptr as *mut u8,
            width,
            height,
        }
    }

    unsafe fn slice_mut(&mut self) -> &mut [u8] {
        std::slice::from_raw_parts_mut(self.bits, (self.width * self.height * 4) as usize)
    }
}

impl Drop for DibBuffer {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.hdc, self.old_obj);
            let _ = DeleteObject(self.hbm);
            let _ = DeleteDC(self.hdc);
        }
    }
}

/// Window and drag state of one friend's chibi.
#[derive(Default)]
struct PeerView {
    hwnd: Option<HWND>,
    frame: Option<(Renderer, DibBuffer)>,
    dragging: bool,
    drag_moved: bool,
    drag_start_pt: POINT,
    drag_offset_x: i32,
    drag_offset_y: i32,
}

impl Drop for PeerView {
    fn drop(&mut self) {
        if let Some(hwnd) = self.hwnd.take() {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
    }
}

struct AppRuntime {
    hwnd: HWND,
    characters_dir: PathBuf,
    available_characters: Vec<CharacterEntry>,
    character: LoadedCharacter,
    model: CompanionModel,
    peers: PeerGroup<PeerView>,
    /// Whose right-click menu was opened last.
    peer_menu_sid: String,
    renderer: Renderer,
    dib: DibBuffer,
    activity: WindowsActivityDetector,
    settings_watcher: SettingsWatcher,
    updates: UpdateMonitor,
    dnd: DndController,
    calendar: CalendarMonitor,
    weather: WeatherMonitor,
    chess_turns: ChessTurnMonitor,
    game_reactions: chibi_companion::games::GameReactionWatcher,
    link: ChibiLinkClient,
    llm: LlmCompanionClient,
    shared_preview_char: Option<String>,
    shared_preview_poses: std::collections::HashSet<SpriteKey>,
    tray_icon: Option<HICON>,
    last_tick: Instant,
    last_topmost_reassert: Instant,
    current_timer_ms: u32,
    last_frame_blank: bool,

    dragging: bool,
    drag_moved: bool,
    drag_start_pt: POINT,
    drag_offset_x: i32,
    drag_offset_y: i32,
    last_drag_x: i32,

    group_messages: Vec<GroupMessageEntry>,
    last_group_sig: String,
}

thread_local! {
    static APP: RefCell<Option<AppRuntime>> = const { RefCell::new(None) };
}

pub fn run_app() {
    unsafe {
        let hinstance = GetModuleHandleW(None).expect("GetModuleHandleW");
        let class_name = w!("ChibiCompanionCustomWnd");
        let peer_class_name = w!("ChibiCompanionPeerWnd");

        let wc = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&wc);

        let peer_wc = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(peer_wnd_proc),
            hInstance: hinstance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: peer_class_name,
            ..Default::default()
        };
        RegisterClassW(&peer_wc);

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

        let primary_area = monitor_work_area(POINT { x: 0, y: 0 });
        let model = CompanionModel::new(settings, primary_area, &character.manifest);

        let w = model.window_width();
        let h = model.window_height();
        let mut ex_style = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        if model.settings.always_on_top {
            ex_style |= WS_EX_TOPMOST;
        }

        let hwnd = CreateWindowExW(
            ex_style,
            class_name,
            w!("Chibi Companion"),
            WS_POPUP,
            model.pos_x.round() as i32,
            model.pos_y.round() as i32,
            w,
            h,
            None,
            None,
            hinstance,
            None,
        )
        .expect("CreateWindowExW failed");

        let tray_icon = character.create_tray_icon();
        if let Some(hicon) = tray_icon {
            add_or_update_tray_icon(hwnd, hicon, &character.manifest.name, false);
        }

        let dib = DibBuffer::new(w, h);
        let renderer = Renderer::new(w as u32, h as u32);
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

        let runtime = AppRuntime {
            hwnd,
            characters_dir,
            available_characters,
            character,
            model,
            peers: PeerGroup::new(),
            peer_menu_sid: String::new(),
            renderer,
            dib,
            activity,
            settings_watcher: SettingsWatcher::default(),
            updates,
            dnd,
            calendar,
            weather,
            chess_turns,
            game_reactions: chibi_companion::games::GameReactionWatcher::new(),
            link,
            llm: LlmCompanionClient::new(),
            shared_preview_char: None,
            shared_preview_poses: std::collections::HashSet::new(),
            tray_icon,
            last_tick: Instant::now(),
            last_topmost_reassert: Instant::now(),
            current_timer_ms: 16,
            last_frame_blank: false,
            dragging: false,
            drag_moved: false,
            drag_start_pt: POINT::default(),
            drag_offset_x: 0,
            drag_offset_y: 0,
            last_drag_x: 0,
            group_messages: Vec::new(),
            last_group_sig: String::new(),
        };

        APP.with(|cell| {
            *cell.borrow_mut() = Some(runtime);
        });

        let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        render_current_frame();
        SetTimer(hwnd, TIMER_ID, 16, None);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        APP.with(|cell| {
            if let Some(mut rt) = cell.borrow_mut().take() {
                rt.dnd.disable();
                rt.calendar.stop();
                rt.activity.stop();
                remove_tray_icon(rt.hwnd);
                if let Some(ic) = rt.tray_icon.take() {
                    let _ = DestroyIcon(ic);
                }
            }
        });
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_TIMER => {
            if wparam.0 == TIMER_ID {
                on_tick();
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            on_lbutton_down(hwnd);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            on_mouse_move(lparam);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            on_lbutton_up();
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            on_lbutton_dblclk();
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            show_context_menu(hwnd);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u32;
            if matches!(vk, 0x30..=0x39 | 0x41..=0x5A) {
                let ch = (vk as u8) as char;
                let cmd = APP.with(|cell| {
                    let b = cell.borrow();
                    let rt = b.as_ref()?;
                    let sc = &rt.model.settings.shortcuts;
                    if !sc.enabled {
                        return None;
                    }
                    if crate::config::ShortcutConfig::matches(&sc.toss_ball, ch) {
                        Some(CMD_TOY_BALL)
                    } else if crate::config::ShortcutConfig::matches(&sc.toss_cookie, ch) {
                        Some(CMD_TOY_COOKIE)
                    } else if crate::config::ShortcutConfig::matches(&sc.dance, ch) {
                        Some(CMD_DANCE)
                    } else if crate::config::ShortcutConfig::matches(&sc.toggle_pomodoro, ch) {
                        Some(CMD_STUDY_POMODORO)
                    } else if crate::config::ShortcutConfig::matches(&sc.open_studio, ch) {
                        Some(CMD_OPEN_STUDIO)
                    } else if crate::config::ShortcutConfig::matches(&sc.next_character, ch) {
                        let next_idx = rt
                            .available_characters
                            .iter()
                            .position(|c| c.id == rt.character.id)
                            .map(|i| (i + 1) % rt.available_characters.len().max(1))
                            .unwrap_or(0);
                        Some(CMD_CHAR_BASE + next_idx as u32)
                    } else {
                        None
                    }
                });
                if let Some(id) = cmd {
                    handle_menu_command(id);
                    return LRESULT(0);
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_MEASUREITEM => {
            let mis = &mut *(lparam.0 as *mut MEASUREITEMSTRUCT);
            if handle_measure_item(mis) {
                LRESULT(1)
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_DRAWITEM => {
            let dis = &*(lparam.0 as *const DRAWITEMSTRUCT);
            if handle_draw_item(dis) {
                LRESULT(1)
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_TRAYICON => {
            let ev = (lparam.0 & 0xFFFF) as u32;
            if ev == WM_RBUTTONUP {
                show_context_menu(hwnd);
            } else if ev == WM_LBUTTONUP {
                handle_menu_command(CMD_OPEN_STUDIO);
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            APP.with(|cell| {
                if let Some(rt) = cell.borrow_mut().as_mut() {
                    rt.model.request_graceful_exit(&rt.character.manifest);
                    sync_timer(rt);
                }
            });
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = KillTimer(hwnd, TIMER_ID);
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn on_tick() {
    let mut should_destroy: Option<HWND> = None;
    APP.with(|cell| {
        if let Some(rt) = cell.borrow_mut().as_mut() {
            let now = Instant::now();
            let dt = (now - rt.last_tick).as_secs_f32();
            rt.last_tick = now;

            if let Some(fresh) = rt.settings_watcher.poll() {
                apply_studio_changes(rt, fresh);
            }

            // Gently reassert HWND_TOPMOST every 1.5s when always-on-top is enabled so
            // Windows auto-hide taskbars or Explorer z-order resets never bury the chibis.
            if rt.model.settings.always_on_top
                && !rt.dragging
                && rt.last_topmost_reassert.elapsed() >= Duration::from_millis(1500)
            {
                rt.last_topmost_reassert = Instant::now();
                let _ = SetWindowPos(
                    rt.hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
                for slot in &rt.peers.slots {
                    if let Some(peer_hwnd) = slot.view.hwnd {
                        let _ = SetWindowPos(
                            peer_hwnd,
                            HWND_TOPMOST,
                            0,
                            0,
                            0,
                            0,
                            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                        );
                    }
                }
            }

            let area = current_work_area(&rt.model);
            let act = rt.activity.get_status();
            rt.model.tick(dt, area, &act, &rt.character.manifest);

            // Sync Pomodoro automatic Do Not Disturb (No Molestar)
            if rt.model.should_dnd() {
                rt.dnd.enable();
            } else {
                rt.dnd.disable();
            }

            // Deliver due Calendar reminders (unless DND is active during Focus)
            if !rt.model.should_dnd() {
                if let Some(rem) = rt.calendar.pop_reminder() {
                    rt.model.show_important_bubble(&rem, 6.0, ParticleKind::Sparkle);
                    play_event_sound(
                        rt.model.settings.alarm_sound,
                        &rt.model.settings.custom_alarm_path,
                        rt.model.settings.alarm_volume,
                        SoundEvent::CalendarReminder,
                    );
                } else if let Some(update) = rt.updates.take_announcement() {
                    rt.model.announce_update(&update.tag);
                }
            }

            // Optional LLM replies + proactive context remarks (zero overhead when disabled)
            if let Some(reply) = rt.llm.pop_reply() {
                if !rt.model.should_dnd() {
                    if let Some(pose) = reply.pose_hint.as_deref() {
                        rt.model
                            .apply_llm_pose_hint(pose, area, &rt.character.manifest);
                    }
                    let dur = if reply.from_user_chat { 7.5 } else { 5.5 };
                    let kind = if reply.from_user_chat {
                        ParticleKind::Heart
                    } else {
                        ParticleKind::Sparkle
                    };
                    rt.model.show_important_bubble(&reply.text, dur, kind);
                }
            } else if !rt.model.should_dnd() && rt.model.settings.llm.enabled {
                let llm_cfg = &rt.model.settings.llm;
                let screen_ctx = if llm_cfg.screen_awareness && llm_cfg.screen_disclaimer_accepted {
                    crate::llm::sanitize_screen_context(&act.foreground_app, &act.foreground_title)
                } else {
                    None
                };
                let traits = rt
                    .model
                    .settings
                    .effective_personality(&rt.character.id, &rt.character.manifest);
                let mut eff_manifest = rt.character.manifest.clone();
                eff_manifest.personality = traits;
                let ctx_label = rt.model.current_link_activity_label();
                rt.llm.maybe_comment_on_context(
                    llm_cfg,
                    &eff_manifest,
                    &ctx_label,
                    screen_ctx,
                    traits.chattiness,
                );
            }

            // E2EE Chibi Link: publish our character + live pose, and route ALL peer messages
            // to that friend's own chibi in `peers`!
            let act_label = rt.model.current_link_activity_label();
            let state_key = rt.model.link_state_key();
            rt.link
                .maybe_publish_presence(&act_label, &rt.character.id, state_key);

            // Private chibi view-only RAM preview: crisp 256px HD on Cloudflare duplex WS,
            // compact 160px on custom legacy HTTP relays.
            let preview_px: u32 = if rt.link.is_duplex_relay() { 256 } else { 160 };
            let max_proactive_poses: usize = if rt.link.is_duplex_relay() { 16 } else { 6 };
            if rt.link.is_connected()
                && rt.model.settings.chibi_link.share_private_preview
                && !rt.link.is_rate_limited()
            {
                rt.link.set_share_private_preview(true);
                if rt.shared_preview_char.as_deref() != Some(rt.character.id.as_str()) {
                    rt.shared_preview_char = None;
                    rt.shared_preview_poses.clear();
                }
                if rt.link.take_peer_just_joined() {
                    rt.shared_preview_poses.clear();
                }
                while let Some(req) = rt.link.pop_preview_request() {
                    if req.char_id.eq_ignore_ascii_case(&rt.character.id) {
                        rt.shared_preview_char = Some(rt.character.id.clone());
                        if let Some(key) = crate::peer_chibi::state_key_to_sprite_key(&req.pose_key) {
                            let canon = crate::peer_chibi::canonical_pose_name(key);
                            if let Some(png) = rt.character.encode_pose_preview_png(key, preview_px) {
                                rt.link.send_private_pose_preview(
                                    &rt.character.id,
                                    canon,
                                    &png,
                                );
                                rt.shared_preview_poses.insert(key);
                            }
                        }
                    }
                }
                if rt.shared_preview_char.as_deref() == Some(rt.character.id.as_str())
                    && rt.shared_preview_poses.len() < max_proactive_poses
                {
                    if let Some(cur_key) = crate::peer_chibi::state_key_to_sprite_key(state_key) {
                        if rt.shared_preview_poses.insert(cur_key) {
                            let canon = crate::peer_chibi::canonical_pose_name(cur_key);
                            if let Some(png) = rt.character.encode_pose_preview_png(cur_key, preview_px) {
                                rt.link.send_private_pose_preview(
                                    &rt.character.id,
                                    canon,
                                    &png,
                                );
                            }
                        }
                    }
                }
            } else {
                rt.link
                    .set_share_private_preview(rt.model.settings.chibi_link.share_private_preview);
                while rt.link.pop_preview_request().is_some() {}
            }
            if let Some(fb) = rt.link.pop_tx_feedback() {
                match fb {
                    TxFeedback::ChatDelivered => {
                        rt.model.show_important_bubble(
                            tr("Mensaje enviado~"),
                            2.2,
                            ParticleKind::Heart,
                        );
                    }
                    TxFeedback::ChatFailed => {
                        rt.model.show_important_bubble(
                            tr("No se pudo enviar (sin red)"),
                            3.2,
                            ParticleKind::Sparkle,
                        );
                    }
                    TxFeedback::RateLimited(secs) => {
                        let mins = secs.div_ceil(60).max(1);
                        let msg = trf(
                            "Límite temporal del servidor (429). Espera ~{0} min.",
                            &[&mins],
                        );
                        rt.model
                            .show_important_bubble(&msg, 5.0, ParticleKind::Sparkle);
                    }
                }
            }

            // Read before the friend list: a sender is always in it by the time their event is.
            let events: Vec<_> = std::iter::from_fn(|| rt.link.pop_event()).collect();
            let active_peers = rt.link.active_peers();
            let peer_st = active_peers.first().cloned().unwrap_or_default();
            if peer_st.is_online()
                && (!peer_st.name.is_empty() || !peer_st.char_id.is_empty())
                && (rt.model.settings.chibi_link.last_peer_name != peer_st.name
                    || rt.model.settings.chibi_link.last_peer_char_id != peer_st.char_id)
            {
                if !peer_st.name.is_empty() {
                    rt.model.settings.chibi_link.last_peer_name = peer_st.name.clone();
                }
                if !peer_st.char_id.is_empty() {
                    rt.model.settings.chibi_link.last_peer_char_id = peer_st.char_id.clone();
                }
                rt.model.settings.save();
            }
            let merged_peers = crate::peer_chibi::merge_local_and_online_peers(
                &rt.model.settings,
                &rt.available_characters,
                &active_peers,
            );
            rt.peers.sync(
                rt.link.is_connected(),
                &merged_peers,
                rt.model.settings.size,
                rt.model.pos_x,
                rt.model.window_width(),
                area,
            );

            let mut snapshot_dirty = false;
            let announce_enabled =
                !rt.model.should_dnd() && rt.model.settings.chibi_link.announce_peer_activity;
            for ev in events {
                if ev.is_chat_message {
                    rt.group_messages.push(GroupMessageEntry {
                        from: ev.from.clone(),
                        text: ev.text.clone(),
                        outgoing: ev.outgoing,
                    });
                    if rt.group_messages.len() > 30 {
                        rt.group_messages.remove(0);
                    }
                    snapshot_dirty = true;
                }
                if ev.outgoing {
                    rt.model.say_custom(&ev.text, 6.0);
                    continue;
                }
                if let Some(slot) = rt.peers.get_mut(&ev.sender_sid) {
                    slot.model.on_incoming_event(&ev, announce_enabled);
                }
                if let Some(kind) = crate::state::ToyKind::from_reaction(&ev.reaction) {
                    rt.peers
                        .toss(kind, Some(&ev.sender_sid), &mut rt.model, area);
                }
                if ev.is_chat_message && !rt.model.should_dnd() {
                    play_event_sound(
                        rt.model.settings.alarm_sound,
                        &rt.model.settings.custom_alarm_path,
                        rt.model.settings.alarm_volume,
                        SoundEvent::LinkMessage,
                    );
                }
            }
            let sig: String = active_peers
                .iter()
                .map(|p| format!("{}:{}:{}", p.sid, p.name, p.activity_label))
                .collect::<Vec<_>>()
                .join("|");
            if snapshot_dirty || sig != rt.last_group_sig {
                rt.last_group_sig = sig;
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
                    messages: rt.group_messages.clone(),
                };
                save_group_snapshot(&snap);
            }

            rt.peers
                .load_characters(&mut rt.available_characters, &rt.model.settings);
            while let Some(preview) = rt.link.pop_preview_image() {
                rt.peers.apply_ephemeral_preview(
                    &preview.sender_sid,
                    &preview.char_id,
                    &preview.pose_key,
                    &preview.png_bytes,
                    &rt.model.settings,
                );
            }
            if rt.link.is_connected() && !rt.link.is_rate_limited() {
                for (cid, pose) in rt.peers.collect_preview_requests(&rt.available_characters) {
                    rt.link.send_preview_request(&cid, &pose);
                }
            }
            rt.peers
                .tick_games(dt, &mut rt.model, &rt.character.manifest.phrases.play, rt.link.my_sid(), area);
            for slot in &mut rt.peers.slots {
                if slot.view.hwnd.is_none() {
                    slot.view.hwnd =
                        create_peer_window(&slot.model, rt.model.settings.always_on_top);
                }
                let peer_area = peer_work_area(&slot.model, &rt.model.settings);
                slot.model
                    .tick(dt, peer_area, rt.model.settings.gravity);
                present_peer_frame(slot, &rt.model.settings, &rt.character);
            }

            if let Some(ev) = rt.game_reactions.poll() {
                if !rt.model.should_dnd() {
                    if !ev.pose.is_empty() {
                        rt.model
                            .apply_llm_pose_hint(&ev.pose, area, &rt.character.manifest);
                    }
                    let pk = match ev.particles.as_str() {
                        "heart" => ParticleKind::Heart,
                        _ => ParticleKind::Sparkle,
                    };
                    rt.model
                        .show_important_bubble(&ev.message, ev.duration_secs, pk);
                }
            }
            if let Some(turn_game) = rt.chess_turns.pop_alert() {
                if !rt.model.should_dnd() {
                    let msg = trf(
                        "♟️ ¡Es tu turno en Chess.com contra {0}!",
                        &[&turn_game.opponent],
                    );
                    rt.model.show_important_bubble(&msg, 8.5, ParticleKind::Sparkle);
                    rt.model.trigger_squash(0.90, 1.14);
                    play_event_sound_with_pack(
                        rt.model.settings.active_sound_pack.as_deref(),
                        rt.model.settings.alarm_sound,
                        &rt.model.settings.custom_alarm_path,
                        rt.model.settings.alarm_volume,
                        SoundEvent::CalendarReminder,
                    );
                }
            }
            if rt.model.settings.weather.enabled {
                if let Some(snap) = rt.weather.latest() {
                    rt.model.weather_kind = Some(snap.kind);
                    rt.model.weather_polluted = snap.us_aqi.is_some_and(|a| a >= 101)
                        || snap.pm2_5.is_some_and(|p| p >= 35.5);
                }
                if let Some((kind, msg)) = rt.weather.take_pending_alert() {
                    let area = current_work_area(&rt.model);
                    rt.model.apply_weather_alert(kind, &msg, area);
                }
            } else {
                rt.model.weather_kind = None;
                rt.model.weather_polluted = false;
            }

            if rt.model.timer_just_finished {
                rt.model.timer_just_finished = false;
                play_event_sound_with_pack(
                    rt.model.settings.active_sound_pack.as_deref(),
                    rt.model.settings.alarm_sound,
                    &rt.model.settings.custom_alarm_path,
                    rt.model.settings.alarm_volume,
                    SoundEvent::TimerDone,
                );
            }
            if rt.model.wellness_sound_pending {
                rt.model.wellness_sound_pending = false;
                play_event_sound_with_pack(
                    rt.model.settings.active_sound_pack.as_deref(),
                    rt.model.settings.alarm_sound,
                    &rt.model.settings.custom_alarm_path,
                    rt.model.settings.alarm_volume,
                    SoundEvent::Wellness,
                );
            }
            if rt.model.take_voice() {
                if let Some(voice) = &rt.character.manifest.voice {
                    play_character_voice(
                        voice,
                        rt.model.settings.alarm_sound,
                        rt.model.settings.alarm_volume,
                    );
                }
            }
            if rt.model.toy_catch_sound_pending {
                rt.model.toy_catch_sound_pending = false;
                play_event_sound_with_pack(
                    rt.model.settings.active_sound_pack.as_deref(),
                    rt.model.settings.alarm_sound,
                    &rt.model.settings.custom_alarm_path,
                    rt.model.settings.alarm_volume,
                    SoundEvent::ToyCatch,
                );
            }

            if rt.model.should_exit {
                should_destroy = Some(rt.hwnd);
                return;
            }
            sync_timer(rt);
            present_frame(rt);
        }
    });
    if let Some(hwnd) = should_destroy {
        let _ = DestroyWindow(hwnd);
    }
}

unsafe fn switch_character(rt: &mut AppRuntime, entry: &CharacterEntry, area: WorkArea) {
    let Some(mut loaded) = load_for_settings(entry, &rt.model.settings) else {
        return;
    };
    if let Some(skin) = rt.model.settings.active_skins.get(&loaded.id) {
        loaded.set_skin(Some(skin));
    }
    rt.character = loaded;
    rt.model.settings.active_character = rt.character.id.clone();
    rt.model.settings.save();
    if let Some(new_icon) = rt.character.create_tray_icon() {
        if let Some(old) = rt.tray_icon.replace(new_icon) {
            let _ = DestroyIcon(old);
        }
        add_or_update_tray_icon(rt.hwnd, new_icon, &rt.character.manifest.name, true);
    }
    rt.model
        .trigger_gesture(CompanionState::Wave, true, area, &rt.character.manifest);
}

unsafe fn apply_studio_changes(rt: &mut AppRuntime, fresh: Settings) {
    let poll = fresh.performance.activity_poll();
    if poll != rt.model.settings.performance.activity_poll() {
        rt.activity.stop();
        rt.activity = WindowsActivityDetector::start(poll, Duration::from_millis(3000));
    }
    let new_language = rt.model.settings.language != fresh.language;
    let prev_size = rt.model.settings.size;
    let prev_top = rt.model.settings.always_on_top;
    let prev_cal = (
        rt.model.settings.calendar_enabled,
        rt.model.settings.calendar_ics_urls.clone(),
        rt.model.settings.calendar_custom_dates.clone(),
    );
    if rt.model.adopt_studio_settings(&fresh) {
        rt.link.reconfigure(rt.model.settings.chibi_link.clone());
    } else {
        let share_priv = rt.model.settings.chibi_link.share_private_preview;
        if share_priv != rt.link.share_private_preview_enabled() {
            rt.link.set_share_private_preview(share_priv);
            rt.shared_preview_poses.clear();
        }
    }
    if rt.model.settings.size != prev_size {
        let area = current_work_area(&rt.model);
        rt.model.set_size(rt.model.settings.size, area);
        for slot in &mut rt.peers.slots {
            let p_area = peer_work_area(&slot.model, &rt.model.settings);
            slot.model.set_size(rt.model.settings.size, p_area);
        }
    }
    if rt.model.settings.always_on_top != prev_top {
        let insert_after = if rt.model.settings.always_on_top {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        };
        let _ = SetWindowPos(
            rt.hwnd,
            insert_after,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
        for slot in &rt.peers.slots {
            if let Some(phwnd) = slot.view.hwnd {
                let _ = SetWindowPos(
                    phwnd,
                    insert_after,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    }
    let next_cal = (
        rt.model.settings.calendar_enabled,
        rt.model.settings.calendar_ics_urls.clone(),
        rt.model.settings.calendar_custom_dates.clone(),
    );
    if next_cal != prev_cal {
        rt.calendar.update_config(CalendarConfig {
            ics_sources: rt.model.settings.calendar_ics_urls.clone(),
            custom_dates: rt.model.settings.calendar_custom_dates.clone(),
            enabled: rt.model.settings.calendar_enabled,
        });
    }
    if let (true, Some(icon)) = (new_language, rt.tray_icon) {
        add_or_update_tray_icon(rt.hwnd, icon, &rt.character.manifest.name, true);
    }
    rt.updates.set_config((&fresh).into());
    rt.weather.update_config(fresh.weather.clone());
    let chess_on = fresh.chess_turn_alerts
        && chibi_companion::plugin_host::is_game_extension_enabled(
            &chibi_companion::plugin_host::plugins_dir(),
            &fresh.enabled_plugins,
            "chess",
        );
    rt.chess_turns.reconfigure(chess_on, &fresh.chess_com_username);
    if fresh.active_character != rt.character.id || rt.character.changed_on_disk() {
        rt.available_characters = discover_characters(&rt.characters_dir);
        let entry = rt
            .available_characters
            .iter()
            .find(|c| c.id == fresh.active_character)
            .cloned();
        if let Some(entry) = entry {
            let area = current_work_area(&rt.model);
            switch_character(rt, &entry, area);
        }
    } else {
        let desired_skin = fresh.active_skins.get(&rt.character.id).map(String::as_str);
        rt.character.set_skin(desired_skin);
    }
}

unsafe fn sync_timer(rt: &mut AppRuntime) {
    let next_ms = rt.peers.frame_interval_ms(&rt.model);
    if next_ms != rt.current_timer_ms {
        SetTimer(rt.hwnd, TIMER_ID, next_ms, None);
        rt.current_timer_ms = next_ms;
    }
}

unsafe fn render_current_frame() {
    APP.with(|cell| {
        if let Some(rt) = cell.borrow_mut().as_mut() {
            present_frame(rt);
        }
    });
}

unsafe fn present_frame(rt: &mut AppRuntime) {
    let hidden = rt.model.is_visually_hidden();
    if hidden && rt.last_frame_blank {
        return;
    }

    let w = rt.model.window_width();
    let h = rt.model.window_height();
    if rt.dib.width != w || rt.dib.height != h {
        rt.dib = DibBuffer::new(w, h);
        rt.renderer.resize(w as u32, h as u32);
    }

    rt.renderer
        .render(&rt.model, &rt.character, rt.dib.slice_mut());
    rt.last_frame_blank = hidden;

    let dst_pt = POINT {
        x: rt.model.pos_x.round() as i32,
        y: rt.model.pos_y.round() as i32,
    };
    let size = SIZE { cx: w, cy: h };
    let src_pt = POINT { x: 0, y: 0 };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };

    let _ = UpdateLayeredWindow(
        rt.hwnd,
        None,
        Some(&dst_pt),
        Some(&size),
        rt.dib.hdc,
        Some(&src_pt),
        windows::Win32::Foundation::COLORREF(0),
        Some(&blend),
        ULW_ALPHA,
    );
}

unsafe fn on_lbutton_down(hwnd: HWND) {
    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    SetCapture(hwnd);

    APP.with(|cell| {
        if let Some(rt) = cell.borrow_mut().as_mut() {
            if rt.model.closing {
                return;
            }
            rt.dragging = true;
            rt.drag_moved = false;
            rt.drag_start_pt = pt;
            rt.drag_offset_x = pt.x - rt.model.pos_x.round() as i32;
            rt.drag_offset_y = pt.y - rt.model.pos_y.round() as i32;
            rt.last_drag_x = pt.x;
            rt.model.drag_vel_x = 0.0;
            if rt.current_timer_ms != 16 {
                SetTimer(rt.hwnd, TIMER_ID, 16, None);
                rt.current_timer_ms = 16;
            }
        }
    });
}

unsafe fn on_mouse_move(lparam: LPARAM) {
    let local_x = (lparam.0 & 0xFFFF) as i16 as f32;
    let local_y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;

    APP.with(|cell| {
        if let Some(rt) = cell.borrow_mut().as_mut() {
            if rt.model.closing {
                return;
            }
            if rt.dragging {
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                let manhattan =
                    (pt.x - rt.drag_start_pt.x).abs() + (pt.y - rt.drag_start_pt.y).abs();
                if !rt.drag_moved && manhattan > 7 {
                    rt.drag_moved = true;
                    let area = current_work_area(&rt.model);
                    rt.model.on_drag_start(area, &rt.character.manifest);
                }
                if rt.drag_moved {
                    rt.last_drag_x = pt.x;
                    let area = current_work_area(&rt.model);
                    rt.model.set_drag_position(
                        (pt.x - rt.drag_offset_x) as f32,
                        (pt.y - rt.drag_offset_y) as f32,
                        area,
                    );
                    present_frame(rt);
                }
            } else {
                let area = current_work_area(&rt.model);
                rt.model
                    .on_hover(local_x, local_y, area, &rt.character.manifest);
            }
        }
    });
}

unsafe fn on_lbutton_up() {
    let _ = ReleaseCapture();
    APP.with(|cell| {
        if let Some(rt) = cell.borrow_mut().as_mut() {
            if !rt.dragging {
                return;
            }
            rt.dragging = false;
            let area = current_work_area(&rt.model);
            if rt.drag_moved {
                rt.model.on_drag_release(area);
            } else {
                rt.model.on_single_click(area, &rt.character.manifest);
                if rt.model.settings.llm.enabled && rt.model.settings.llm.dynamic_bubbles {
                    let llm_cfg = &rt.model.settings.llm;
                    let act_snap = rt.activity.get_status();
                    let screen_ctx =
                        if llm_cfg.screen_awareness && llm_cfg.screen_disclaimer_accepted {
                            crate::llm::sanitize_screen_context(
                                &act_snap.foreground_app,
                                &act_snap.foreground_title,
                            )
                        } else {
                            None
                        };
                    let mut eff_manifest = rt.character.manifest.clone();
                    eff_manifest.personality = rt
                        .model
                        .settings
                        .effective_personality(&rt.character.id, &rt.character.manifest);
                    let act = rt.model.current_link_activity_label();
                    rt.llm.request_reactive_bubble_with_context(
                        llm_cfg,
                        &eff_manifest,
                        &act,
                        screen_ctx,
                        "the user clicked or petted you affectionately",
                    );
                }
            }
            sync_timer(rt);
        }
    });
}

unsafe fn on_lbutton_dblclk() {
    let _ = ReleaseCapture();
    APP.with(|cell| {
        if let Some(rt) = cell.borrow_mut().as_mut() {
            rt.dragging = false;
            let area = current_work_area(&rt.model);
            rt.model.on_double_click(area, &rt.character.manifest);
            sync_timer(rt);
        }
    });
}

unsafe fn show_context_menu(hwnd: HWND) {
    let snap = APP.with(|cell| {
        cell.borrow().as_ref().map(|rt| {
            (
                rt.model.settings.clone(),
                rt.model.study_mode,
                rt.model.study_running,
                rt.character.id.clone(),
                rt.available_characters.clone(),
                rt.link.is_connected(),
                rt.link.peer_status(),
                rt.model.plugins.menu_commands().to_vec(),
            )
        })
    });
    let (
        settings,
        study_mode,
        study_running,
        active_id,
        chars,
        link_connected,
        peer_status,
        plugin_commands,
    ) = match snap {
        Some(v) => v,
        None => return,
    };

    let palette = settings.theme.palette();
    let mb = ThemedMenuBuilder::begin(palette);

    let menu = mb.create_submenu();
    let chars_menu = mb.create_submenu();
    let study_menu = mb.create_submenu();
    let pomo_menu = mb.create_submenu();
    let timer_menu = mb.create_submenu();
    let link_menu = mb.create_submenu();
    let gestures = mb.create_submenu();
    let toys_menu = mb.create_submenu();

    // Custom character switcher
    for (idx, entry) in chars.iter().enumerate() {
        mb.add_item(
            chars_menu,
            CMD_CHAR_BASE + idx as u32,
            &entry.name,
            entry.id == active_id,
        );
    }
    if !chars.is_empty() {
        mb.add_separator(chars_menu);
    }
    mb.add_item(chars_menu, CMD_RELOAD_CHARS, tr("Recargar personajes"), false);
    mb.add_item(chars_menu, CMD_OPEN_STUDIO, tr("Gestionar en Chibi Studio…"), false);

    // Pomodoro submenu
    let pomo_cur_label = trf("Iniciar ({0} / {1} min)", &[&settings.pomodoro_focus_mins, &settings.pomodoro_break_mins]);
    mb.add_item(
        pomo_menu,
        CMD_STUDY_POMODORO,
        &pomo_cur_label,
        matches!(
            study_mode,
            StudyTimerMode::PomodoroFocus | StudyTimerMode::PomodoroBreak
        ),
    );
    mb.add_separator(pomo_menu);
    mb.add_item(pomo_menu, CMD_STUDY_POMODORO_15_3, tr("Corto (15 / 3 min)"), false);
    mb.add_item(pomo_menu, CMD_STUDY_POMODORO_25_5, tr("Clásico (25 / 5 min)"), false);
    mb.add_item(pomo_menu, CMD_STUDY_POMODORO_50_10, tr("Intenso (50 / 10 min)"), false);
    mb.add_separator(pomo_menu);
    mb.add_item(pomo_menu, CMD_STUDY_POMODORO_CUSTOM, tr("Personalizar tiempos..."), false);

    // Countdown Timer submenu
    mb.add_item(timer_menu, CMD_TIMER_5M, tr("5 minutos"), false);
    mb.add_item(timer_menu, CMD_TIMER_10M, tr("10 minutos"), false);
    mb.add_item(timer_menu, CMD_TIMER_15M, tr("15 minutos"), false);
    mb.add_item(timer_menu, CMD_TIMER_30M, tr("30 minutos"), false);
    mb.add_separator(timer_menu);
    mb.add_item(timer_menu, CMD_TIMER_CUSTOM, tr("Tiempo personalizado..."), false);

    // Study & Timer Mode main submenu
    mb.add_submenu(study_menu, pomo_menu, "Pomodoro");
    mb.add_submenu(study_menu, timer_menu, tr("Temporizador"));
    mb.add_item(
        study_menu,
        CMD_STUDY_STOPWATCH,
        tr("Cronómetro (00:00)"),
        study_mode == StudyTimerMode::Stopwatch,
    );
    if study_mode != StudyTimerMode::Off {
        mb.add_separator(study_menu);
        mb.add_item(
            study_menu,
            CMD_STUDY_PAUSE_RESUME,
            if study_running {
                tr("Pausar (o clic en el chibi)")
            } else {
                tr("Reanudar (o clic en el chibi)")
            },
            false,
        );
        mb.add_item(study_menu, CMD_STUDY_RESET, tr("Reiniciar reloj"), false);
        mb.add_item(study_menu, CMD_STUDY_STOP, tr("Cerrar modo estudio"), false);
    }
    mb.add_separator(study_menu);
    mb.add_item(
        study_menu,
        CMD_TOGGLE_POMO_DND,
        tr("Modo No Molestar en Pomodoro"),
        settings.pomodoro_dnd,
    );
    mb.add_item(study_menu, CMD_CAL_VIEW, tr("Ver próximos eventos"), false);

    // Compact Chibi Link submenu (advanced setup lives cleanly in Chibi Studio -> Chibi Link)
    let saved_link = settings.chibi_link.has_saved_connection();
    let last_peer = settings.chibi_link.last_peer_name.trim();
    let (status_line, status_dot) = if link_connected {
        if peer_status.is_online() {
            (
                format!("{}: {}", peer_status.name, tr(&peer_status.activity_label)),
                [52, 211, 153],
            )
        } else if !last_peer.is_empty() {
            (trf("Buscando a {0}...", &[&last_peer]), [251, 191, 36])
        } else {
            (tr("Conectado (esperando amigo...)").to_string(), [251, 191, 36])
        }
    } else if saved_link && !last_peer.is_empty() {
        (trf("Apagado (último: {0})", &[&last_peer]), [130, 125, 148])
    } else {
        (tr("Desconectado (sin tráfico)").to_string(), [130, 125, 148])
    };
    mb.add_header(link_menu, CMD_LINK_CHECK_PEER, &status_line, Some(status_dot));
    mb.add_separator(link_menu);
    if saved_link {
        let toggle_label = if link_connected {
            tr("Apagar modo online").to_string()
        } else if !last_peer.is_empty() {
            trf("Reconectar con {0}", &[&last_peer])
        } else {
            tr("Encender online (última conexión)").to_string()
        };
        mb.add_item(link_menu, CMD_LINK_TOGGLE_ONLINE, &toggle_label, link_connected);
    }
    if link_connected {
        mb.add_item(link_menu, CMD_LINK_SEND_MSG, tr("Enviar mensaje al otro chibi..."), false);
    }
    mb.add_separator(link_menu);
    mb.add_item(link_menu, CMD_OPEN_STUDIO, tr("Configurar Chibi Link en Studio…"), false);

    // Toys & Mini-interactions submenu + Direct Mini-Games with your chibi!
    mb.add_item(toys_menu, CMD_TOY_BALL, tr("Lanzar pelotita"), false);
    mb.add_item(toys_menu, CMD_TOY_COOKIE, tr("Lanzar galleta"), false);
    mb.add_item(toys_menu, CMD_TOY_YARN, tr("Lanzar ovillo"), false);
    mb.add_item(toys_menu, CMD_TOY_WATERING_CAN, tr("Lanzar regadera"), false);
    mb.add_separator(toys_menu);
    mb.add_item(toys_menu, CMD_GAME_TTT, tr("Jugar 3 en raya"), false);
    mb.add_item(toys_menu, CMD_GAME_SHELL, tr("Jugar ¿Dónde está la bolita?"), false);
    mb.add_item(toys_menu, CMD_GAME_BALL, tr("Jugar Pelota interactiva"), false);
    let plugins_root = chibi_companion::plugin_host::plugins_dir();
    if chibi_companion::plugin_host::is_game_extension_enabled(
        &plugins_root,
        &settings.enabled_plugins,
        "chess",
    ) {
        mb.add_item(toys_menu, CMD_GAME_CHESS, tr("Jugar Ajedrez"), false);
    }
    if chibi_companion::plugin_host::is_game_extension_enabled(
        &plugins_root,
        &settings.enabled_plugins,
        "minesweeper",
    ) {
        mb.add_item(toys_menu, CMD_GAME_MINE, tr("Jugar Buscaminas"), false);
    }

    // Streamlined Quick Gestures submenu (top 10 fun daily poses)
    mb.add_item(gestures, CMD_WAVE, tr("Saludar"), false);
    mb.add_item(gestures, CMD_DANCE, tr("Bailar"), false);
    mb.add_item(gestures, CMD_HAPPY, tr("Muy feliz"), false);
    mb.add_item(gestures, CMD_WINK, tr("Guiño / pose coqueta"), false);
    mb.add_item(gestures, CMD_SHY, tr("Sonrojarse (tímida)"), false);
    mb.add_item(gestures, CMD_POUT, tr("Hacer puchero"), false);
    mb.add_separator(gestures);
    mb.add_item(gestures, CMD_DRINKING, tr("Tomar té"), false);
    mb.add_item(gestures, CMD_SNACK, tr("Comer galleta"), false);
    mb.add_item(gestures, CMD_GAMING_MANUAL, tr("Modo gamer"), false);
    mb.add_item(gestures, CMD_SLEEP, tr("Tomar siestita"), false);

    // Streamlined Root menu (only daily high-frequency actions; all configuration lives in Chibi Studio!)
    mb.add_submenu(menu, chars_menu, tr("Cambiar personaje"));
    if settings.llm.enabled {
        mb.add_item(menu, CMD_LLM_CHAT, tr("Hablar con el chibi (IA)..."), false);
    }
    mb.add_submenu(menu, study_menu, tr("Estudio y reloj"));
    mb.add_submenu(menu, link_menu, "Chibi Link");
    mb.add_submenu(menu, gestures, tr("Gestos rápidos"));
    mb.add_submenu(menu, toys_menu, tr("Juguetes y juegos"));
    if !plugin_commands.is_empty() {
        let plugins_menu = mb.create_submenu();
        for (idx, plugin_cmd) in plugin_commands.iter().enumerate() {
            mb.add_item(plugins_menu, CMD_PLUGIN_BASE + idx as u32, &plugin_cmd.label, false);
        }
        mb.add_submenu(menu, plugins_menu, tr("Plugins"));
    }

    mb.add_separator(menu);
    mb.add_item(menu, CMD_OPEN_STUDIO, tr("Abrir Chibi Studio (Ajustes)"), false);
    mb.add_item(menu, CMD_HOME, tr("Volver a la esquina"), false);
    mb.add_separator(menu);
    mb.add_item(menu, CMD_QUIT, tr("Despedirse y cerrar"), false);
    mb.add_item(menu, CMD_QUIT_ALL, tr("Salir completamente"), false);

    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = SetForegroundWindow(hwnd);
    let cmd = TrackPopupMenuEx(
        menu,
        (TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD).0,
        pt.x,
        pt.y,
        hwnd,
        None,
    );
    let _ = DestroyMenu(menu);
    drop(mb);

    if cmd.0 != 0 {
        handle_menu_command(cmd.0 as u32);
    }
}

unsafe fn handle_menu_command(cmd: u32) {
    let cur_pal = APP.with(|cell| {
        cell.borrow()
            .as_ref()
            .map(|rt| {
                crate::theme::resolve_palette(
                    rt.model.settings.theme,
                    rt.model.settings.use_character_theme,
                    rt.character.manifest.theme.as_ref(),
                )
            })
            .unwrap_or_else(|| ThemeId::Dark.palette())
    });

    if cmd == CMD_LLM_CHAT {
        let info = APP.with(|cell| {
            cell.borrow()
                .as_ref()
                .map(|rt| (rt.hwnd, rt.character.manifest.name.clone()))
        });
        if let Some((hwnd, name)) = info {
            if let Some(msg) = prompt_llm_chat(hwnd, cur_pal, &name) {
                APP.with(|cell| {
                    if let Some(rt) = cell.borrow_mut().as_mut() {
                        let act = rt.model.current_link_activity_label();
                        let mut eff_manifest = rt.character.manifest.clone();
                        eff_manifest.personality = rt
                            .model
                            .settings
                            .effective_personality(&rt.character.id, &rt.character.manifest);
                        if rt.llm.send_user_chat(
                            &rt.model.settings.llm,
                            &eff_manifest,
                            &act,
                            &msg,
                        ) {
                            rt.model.show_important_bubble(
                                tr("Pensando…"),
                                2.5,
                                ParticleKind::Sparkle,
                            );
                        }
                    }
                });
            }
        }
        return;
    }

    if cmd == CMD_STUDY_POMODORO_CUSTOM {
        let info = APP.with(|cell| {
            cell.borrow().as_ref().map(|rt| {
                (
                    rt.hwnd,
                    rt.model.settings.pomodoro_focus_mins,
                    rt.model.settings.pomodoro_break_mins,
                )
            })
        });
        if let Some((hwnd, fmin, bmin)) = info {
            if let Some((nf, nb)) = prompt_pomodoro_times(hwnd, cur_pal, fmin, bmin) {
                APP.with(|cell| {
                    if let Some(rt) = cell.borrow_mut().as_mut() {
                        let area = current_work_area(&rt.model);
                        rt.model.start_pomodoro_custom(nf, nb, area);
                    }
                });
            }
        }
        return;
    }
    if cmd == CMD_TIMER_CUSTOM {
        let info = APP.with(|cell| {
            cell.borrow()
                .as_ref()
                .map(|rt| (rt.hwnd, rt.model.settings.timer_mins))
        });
        if let Some((hwnd, tmin)) = info {
            if let Some(secs) = prompt_countdown_seconds(hwnd, cur_pal, tmin) {
                APP.with(|cell| {
                    if let Some(rt) = cell.borrow_mut().as_mut() {
                        let area = current_work_area(&rt.model);
                        rt.model.start_countdown(secs, area);
                    }
                });
            }
        }
        return;
    }
    if cmd == CMD_CAL_VIEW {
        let info = APP.with(|cell| {
            cell.borrow()
                .as_ref()
                .map(|rt| (rt.hwnd, rt.calendar.upcoming_summary(10)))
        });
        if let Some((hwnd, summary)) = info {
            show_themed_info_dialog(hwnd, cur_pal, tr("Calendario y fechas importantes"), &summary);
        }
        return;
    }
    if cmd == CMD_CAL_GOOGLE || cmd == CMD_CAL_OTHER_ICS {
        let info = APP.with(|cell| {
            cell.borrow().as_ref().map(|rt| {
                (
                    rt.hwnd,
                    rt.model
                        .settings
                        .calendar_ics_urls
                        .first()
                        .cloned()
                        .unwrap_or_default(),
                )
            })
        });
        if let Some((hwnd, cur)) = info {
            let picked = if cmd == CMD_CAL_GOOGLE {
                prompt_google_calendar_wizard(hwnd, cur_pal, &cur)
            } else {
                prompt_other_calendar_wizard(hwnd, cur_pal, &cur)
            };
            if let Some(url) = picked {
                match validate_safe_https_url(&url) {
                    Ok(safe) => {
                        APP.with(|cell| {
                            if let Some(rt) = cell.borrow_mut().as_mut() {
                                if !rt.model.settings.calendar_ics_urls.contains(&safe) {
                                    rt.model.settings.calendar_ics_urls.push(safe);
                                }
                                rt.model.settings.calendar_enabled = true;
                                rt.model.settings.save();
                                rt.calendar.update_config(CalendarConfig {
                                    ics_sources: rt.model.settings.calendar_ics_urls.clone(),
                                    custom_dates: rt.model.settings.calendar_custom_dates.clone(),
                                    enabled: rt.model.settings.calendar_enabled,
                                });
                                rt.model.show_important_bubble(
                                    tr("¡Calendario vinculado!"),
                                    3.0,
                                    ParticleKind::Sparkle,
                                );
                            }
                        });
                    }
                    Err(msg) => show_themed_info_dialog(hwnd, cur_pal, tr("Enlace no válido"), msg),
                }
            }
        }
        return;
    }
    if cmd == CMD_CAL_LOCAL_ICS {
        let hwnd_opt = APP.with(|cell| cell.borrow().as_ref().map(|rt| rt.hwnd));
        if let Some(hwnd) = hwnd_opt {
            if let Some(path) = pick_local_ics_file(hwnd) {
                APP.with(|cell| {
                    if let Some(rt) = cell.borrow_mut().as_mut() {
                        if !rt.model.settings.calendar_ics_urls.contains(&path) {
                            rt.model.settings.calendar_ics_urls.push(path);
                        }
                        rt.model.settings.calendar_enabled = true;
                        rt.model.settings.save();
                        rt.calendar.update_config(CalendarConfig {
                            ics_sources: rt.model.settings.calendar_ics_urls.clone(),
                            custom_dates: rt.model.settings.calendar_custom_dates.clone(),
                            enabled: rt.model.settings.calendar_enabled,
                        });
                        rt.model.show_important_bubble(
                            tr("¡Archivo .ics importado!"),
                            3.0,
                            ParticleKind::Sparkle,
                        );
                    }
                });
            }
        }
        return;
    }
    if cmd == CMD_CAL_ADD_DATE {
        let hwnd_opt = APP.with(|cell| cell.borrow().as_ref().map(|rt| rt.hwnd));
        if let Some(hwnd) = hwnd_opt {
            if let Some((date, title)) = prompt_important_date(hwnd, cur_pal) {
                let item = CustomImportantDate {
                    date,
                    title,
                    yearly: true,
                };
                if crate::calendar::parse_custom_date(&item).is_some() {
                    APP.with(|cell| {
                        if let Some(rt) = cell.borrow_mut().as_mut() {
                            rt.model.settings.calendar_custom_dates.push(item);
                            rt.model.settings.calendar_enabled = true;
                            rt.model.settings.save();
                            rt.calendar.update_config(CalendarConfig {
                                ics_sources: rt.model.settings.calendar_ics_urls.clone(),
                                custom_dates: rt.model.settings.calendar_custom_dates.clone(),
                                enabled: rt.model.settings.calendar_enabled,
                            });
                            rt.model.say_custom(tr("¡Fecha guardada!"), 2.8);
                        }
                    });
                } else {
                    show_themed_info_dialog(
                        hwnd,
                        cur_pal,
                        tr("Formato de fecha inválido"),
                        tr("Usa AAAA-MM-DD (ej. 2026-08-15) o MM-DD para fechas anuales (ej. 12-25)."),
                    );
                }
            }
        }
        return;
    }
    if cmd == CMD_LINK_SECURITY_INFO {
        let hwnd_opt = APP.with(|cell| cell.borrow().as_ref().map(|rt| rt.hwnd));
        if let Some(hwnd) = hwnd_opt {
            let info_text = tr("Cómo funciona Chibi Link (100% gratis, rápido y seguro):\n\n\
                • Tiempo real vía WebSocket TLS 1.3 (wss://ntfy.sh): entrega mensajes en ~100–250 ms sin abrir puertos ni exponer jamás tu IP.\n\
                • Cifrado real de extremo a extremo (ChaCha20-Poly1305): cada mensaje y estado se cifra en tu PC antes de salir usando tu código secreto aleatorio de 160 bits.\n\
                • Protección anti-replay + cero mensajes perdidos: nonce único por paquete, cursor automático de reconexión y confirmación real de entrega.\n\
                • Privacidad por diseño: solo comparte estados generales (ej. «Jugando», «En Pomodoro»), nunca títulos de ventanas ni archivos privados.\n\
                • Eficiencia total: 0.00% CPU en reposo; desconectado consume 0 hilos y 0 tráfico de red.");
            show_themed_info_dialog(
                hwnd,
                cur_pal,
                tr("Seguridad y privacidad de Chibi Link"),
                info_text,
            );
        }
        return;
    }
    if cmd == CMD_LINK_NEW_CODE || cmd == CMD_LINK_CONNECT {
        let info = APP.with(|cell| {
            cell.borrow().as_ref().map(|rt| {
                let def_code = if cmd == CMD_LINK_NEW_CODE
                    || rt.model.settings.chibi_link.pairing_code.is_empty()
                {
                    generate_pairing_code()
                } else {
                    rt.model.settings.chibi_link.pairing_code.clone()
                };
                (
                    rt.hwnd,
                    rt.model.settings.chibi_link.nickname.clone(),
                    def_code,
                )
            })
        });
        if let Some((hwnd, nick, def_code)) = info {
            if let Some((new_nick, new_code)) =
                prompt_chibi_link_setup(hwnd, cur_pal, &nick, &def_code)
            {
                match crate::chibi_link::derive_topic_and_key(&new_code) {
                    Ok(_) => {
                        APP.with(|cell| {
                            if let Some(rt) = cell.borrow_mut().as_mut() {
                                let code_changed =
                                    rt.model.settings.chibi_link.pairing_code != new_code;
                                rt.model.settings.chibi_link.enabled = true;
                                rt.model.settings.chibi_link.nickname = new_nick;
                                rt.model.settings.chibi_link.pairing_code = new_code;
                                if code_changed {
                                    rt.model.settings.chibi_link.forget_peer();
                                }
                                rt.model.settings.save();
                                rt.link.reconfigure(rt.model.settings.chibi_link.clone());
                                let label = rt.model.current_link_activity_label();
                                let skey = rt.model.link_state_key();
                                rt.link
                                    .maybe_publish_presence(&label, &rt.character.id, skey);
                                rt.model.show_important_bubble(
                                    tr("¡Chibi Link conectado!"),
                                    3.2,
                                    ParticleKind::Heart,
                                );
                            }
                        });
                    }
                    Err(msg) => show_themed_info_dialog(hwnd, cur_pal, tr("Código inválido"), msg),
                }
            }
        }
        return;
    }
    if cmd == CMD_LINK_SEND_MSG {
        let info = APP.with(|cell| {
            cell.borrow().as_ref().map(|rt| {
                let p = rt.link.peer_status();
                let label = if p.is_online() {
                    p.name
                } else {
                    tr("tu amigo").to_string()
                };
                (rt.hwnd, label)
            })
        });
        if let Some((hwnd, label)) = info {
            if let Some(msg) = prompt_chibi_message(hwnd, cur_pal, &label) {
                APP.with(|cell| {
                    if let Some(rt) = cell.borrow_mut().as_mut() {
                        let act = rt.model.current_activity_label();
                        let skey = rt.model.link_state_key();
                        if !rt
                            .link
                            .send_chat_message(&msg, act, &rt.character.id, skey)
                        {
                            rt.model.show_important_bubble(
                                tr("Espera un momento..."),
                                1.8,
                                ParticleKind::Sparkle,
                            );
                        }
                    }
                });
            }
        }
        return;
    }

    APP.with(|cell| {
        if let Some(rt) = cell.borrow_mut().as_mut() {
            let area = current_work_area(&rt.model);

            if cmd >= CMD_CHAR_BASE {
                let idx = (cmd - CMD_CHAR_BASE) as usize;
                if let Some(entry) = rt.available_characters.get(idx).cloned() {
                    switch_character(rt, &entry, area);
                }
                return;
            }

            if (CMD_SOUND_PRESET_BASE..CMD_SOUND_PRESET_BASE + AlarmSoundPreset::ALL.len() as u32)
                .contains(&cmd)
            {
                let idx = (cmd - CMD_SOUND_PRESET_BASE) as usize;
                if let Some(&picked) = AlarmSoundPreset::ALL.get(idx) {
                    if picked == AlarmSoundPreset::Custom
                        && rt.model.settings.custom_alarm_path.trim().is_empty()
                    {
                        if let Some(path) = pick_custom_sound_file(rt.hwnd) {
                            rt.model.settings.custom_alarm_path = path;
                            rt.model.settings.alarm_sound = AlarmSoundPreset::Custom;
                            rt.model.settings.save();
                        }
                    } else {
                        rt.model.settings.alarm_sound = picked;
                        rt.model.settings.save();
                    }
                    play_event_sound(
                        rt.model.settings.alarm_sound,
                        &rt.model.settings.custom_alarm_path,
                        rt.model.settings.alarm_volume,
                        SoundEvent::TimerDone,
                    );
                }
                return;
            }
            if cmd == CMD_SOUND_PICK_CUSTOM {
                if let Some(path) = pick_custom_sound_file(rt.hwnd) {
                    rt.model.settings.custom_alarm_path = path;
                    rt.model.settings.alarm_sound = AlarmSoundPreset::Custom;
                    rt.model.settings.save();
                    play_event_sound(
                        rt.model.settings.alarm_sound,
                        &rt.model.settings.custom_alarm_path,
                        rt.model.settings.alarm_volume,
                        SoundEvent::TimerDone,
                    );
                    rt.model.show_important_bubble(
                        tr("¡Sonido personalizado guardado!"),
                        2.6,
                        ParticleKind::Sparkle,
                    );
                }
                return;
            }
            if cmd == CMD_SOUND_TEST {
                play_event_sound(
                    rt.model.settings.alarm_sound,
                    &rt.model.settings.custom_alarm_path,
                    rt.model.settings.alarm_volume,
                    SoundEvent::TimerDone,
                );
                return;
            }
            if matches!(cmd, CMD_SOUND_VOL_40 | CMD_SOUND_VOL_75 | CMD_SOUND_VOL_100) {
                rt.model.settings.alarm_volume = match cmd {
                    CMD_SOUND_VOL_40 => 40,
                    CMD_SOUND_VOL_100 => 100,
                    _ => 75,
                };
                rt.model.settings.save();
                play_event_sound(
                    rt.model.settings.alarm_sound,
                    &rt.model.settings.custom_alarm_path,
                    rt.model.settings.alarm_volume,
                    SoundEvent::TimerDone,
                );
                return;
            }
            if cmd == CMD_PEER_COME_HERE {
                let (my_x, my_win_w) = (rt.model.pos_x, rt.model.window_width());
                if let Some(slot) = rt.peers.get_mut(&rt.peer_menu_sid) {
                    slot.model.place_beside(my_x, my_win_w, area);
                    slot.model.on_click();
                }
                return;
            }
            if cmd == CMD_LOCAL_MAKE_PRIMARY {
                if let Some(cid) = crate::peer_chibi::local_companion_char_id(&rt.peer_menu_sid) {
                    let cid = cid.to_string();
                    rt.model.settings.set_primary_character(&cid);
                    rt.model.settings.save();
                    if let Some(entry) = rt
                        .available_characters
                        .iter()
                        .find(|c| c.id.eq_ignore_ascii_case(&cid))
                        .cloned()
                    {
                        if let Some(loaded) = load_for_settings(&entry, &rt.model.settings) {
                            rt.character = loaded;
                            rt.shared_preview_char = None;
                            rt.shared_preview_poses.clear();
                            rt.model.show_important_bubble(
                                &trf("{0} ahora es tu Chibi Principal ★", &[&rt.character.manifest.name]),
                                3.5,
                                ParticleKind::Heart,
                            );
                        }
                    }
                }
                return;
            }
            if cmd == CMD_LOCAL_REMOVE_EXTRA {
                if let Some(cid) = crate::peer_chibi::local_companion_char_id(&rt.peer_menu_sid) {
                    let cid = cid.to_string();
                    let _ = rt.model.settings.toggle_extra_character(&cid);
                    rt.model.settings.save();
                }
                return;
            }

            let plugin_idx = cmd.wrapping_sub(CMD_PLUGIN_BASE) as usize;
            if let Some(plugin_cmd) = rt.model.plugins.menu_commands().get(plugin_idx).cloned() {
                rt.model.run_plugin_command(&plugin_cmd, area);
                return;
            }
            if (CMD_PACE_BASE..CMD_PACE_BASE + ActionPace::ALL.len() as u32).contains(&cmd) {
                let idx = (cmd - CMD_PACE_BASE) as usize;
                if let Some(&pace) = ActionPace::ALL.get(idx) {
                    rt.model.set_action_pace(pace);
                }
                return;
            }
            if (CMD_THEME_BASE..CMD_THEME_BASE + ThemeId::ALL.len() as u32).contains(&cmd) {
                let idx = (cmd - CMD_THEME_BASE) as usize;
                if let Some(&picked) = ThemeId::ALL.get(idx) {
                    rt.model.settings.theme = picked;
                    rt.model.settings.save();
                    rt.model.show_important_bubble(
                        &trf("Tema: {0}", &[&picked.display_name()]),
                        2.6,
                        ParticleKind::Sparkle,
                    );
                }
                return;
            }

            match cmd {
                CMD_STUDY_POMODORO => rt.model.start_pomodoro(area),
                CMD_STUDY_POMODORO_15_3 => rt.model.start_pomodoro_custom(15, 3, area),
                CMD_STUDY_POMODORO_25_5 => rt.model.start_pomodoro_custom(25, 5, area),
                CMD_STUDY_POMODORO_50_10 => rt.model.start_pomodoro_custom(50, 10, area),
                CMD_TIMER_5M => rt.model.start_countdown(5.0 * 60.0, area),
                CMD_TIMER_10M => rt.model.start_countdown(10.0 * 60.0, area),
                CMD_TIMER_15M => rt.model.start_countdown(15.0 * 60.0, area),
                CMD_TIMER_30M => rt.model.start_countdown(30.0 * 60.0, area),
                CMD_STUDY_STOPWATCH => rt.model.start_stopwatch(area),
                CMD_STUDY_PAUSE_RESUME => rt.model.toggle_study_pause(),
                CMD_STUDY_RESET => rt.model.reset_study_timer(),
                CMD_STUDY_STOP => rt.model.stop_study_mode(area),
                CMD_TOGGLE_POMO_DND => {
                    rt.model.settings.pomodoro_dnd = !rt.model.settings.pomodoro_dnd;
                    rt.model.settings.save();
                    if !rt.model.settings.pomodoro_dnd {
                        rt.dnd.disable();
                    }
                }
                CMD_CAL_TOGGLE => {
                    rt.model.settings.calendar_enabled = !rt.model.settings.calendar_enabled;
                    rt.model.settings.save();
                    rt.calendar.update_config(CalendarConfig {
                        ics_sources: rt.model.settings.calendar_ics_urls.clone(),
                        custom_dates: rt.model.settings.calendar_custom_dates.clone(),
                        enabled: rt.model.settings.calendar_enabled,
                    });
                }
                CMD_CAL_CLEAR_ICS => {
                    rt.model.settings.calendar_ics_urls.clear();
                    rt.model.settings.save();
                    rt.calendar.update_config(CalendarConfig {
                        ics_sources: Vec::new(),
                        custom_dates: rt.model.settings.calendar_custom_dates.clone(),
                        enabled: rt.model.settings.calendar_enabled,
                    });
                    rt.model.say_custom(tr("Calendarios .ics limpiados"), 2.4);
                }
                CMD_LINK_CHECK_PEER => {
                    if rt.link.is_connected() {
                        let p = rt.link.peer_status();
                        let text = if p.is_online() {
                            format!("{}: {}", p.name, tr(&p.activity_label))
                        } else {
                            tr("Esperando conexión del otro chibi...").to_string()
                        };
                        rt.model.show_important_bubble(&text, 4.5, ParticleKind::Sparkle);
                    }
                }
                CMD_LINK_TOGGLE_ONLINE => {
                    if rt.model.settings.chibi_link.has_saved_connection() {
                        let next_on = !rt.link.is_connected();
                        rt.model.settings.chibi_link.enabled = next_on;
                        rt.model.settings.save();
                        rt.link.reconfigure(rt.model.settings.chibi_link.clone());
                        if next_on {
                            let label = rt.model.current_activity_label();
                            let skey = rt.model.link_state_key();
                            rt.link
                                .maybe_publish_presence(label, &rt.character.id, skey);
                            let target = rt.model.settings.chibi_link.last_peer_name.trim();
                            let msg = if !target.is_empty() {
                                trf("Buscando a {0}...", &[&target])
                            } else {
                                tr("¡Chibi Link reconectando!").to_string()
                            };
                            rt.model
                                .show_important_bubble(&msg, 3.0, ParticleKind::Heart);
                        } else {
                            rt.model.say_custom(tr("Online pausado (conexión guardada)"), 2.6);
                        }
                    }
                }
                CMD_LINK_DISCONNECT => {
                    rt.model.settings.chibi_link.enabled = false;
                    rt.model.settings.save();
                    rt.link.reconfigure(rt.model.settings.chibi_link.clone());
                    rt.model.say_custom(tr("Online pausado (conexión guardada)"), 2.6);
                }
                CMD_LINK_FORGET => {
                    rt.model.settings.chibi_link.forget();
                    rt.model.settings.save();
                    rt.link.reconfigure(rt.model.settings.chibi_link.clone());
                    rt.model.say_custom(tr("Conexión anterior olvidada"), 2.6);
                }

                CMD_GAME_TTT | CMD_GAME_SHELL | CMD_GAME_BALL | CMD_GAME_CHESS | CMD_GAME_MINE => {
                    let (key, msg) = match cmd {
                        CMD_GAME_TTT => ("ttt", tr("¡Juguemos 3 en raya! No me ganarás tan fácil~")),
                        CMD_GAME_SHELL => ("shell", tr("¡Ojo atento! Voy a mezclar los vasos~")),
                        CMD_GAME_BALL => ("ball", tr("¡A mantener la pelota en el aire juntos!")),
                        CMD_GAME_CHESS => ("chess", tr("¡Hora de ajedrez! Piensa bien tu jugada~")),
                        _ => ("minesweeper", tr("¡Cuidado con las minas! Yo te animo desde aquí~")),
                    };
                    chibi_companion::games::request_open_game(key);
                    rt.model.trigger_gesture(
                        CompanionState::Jump,
                        false,
                        area,
                        &rt.character.manifest,
                    );
                    rt.model
                        .show_important_bubble(msg, 4.0, ParticleKind::Sparkle);
                    if let Err(err) = spawn_self(&[STUDIO_FLAG]) {
                        rt.model.say_custom(&err, 4.0);
                    }
                }
                CMD_TOY_BALL | CMD_TOY_COOKIE | CMD_TOY_YARN | CMD_TOY_WATERING_CAN => {
                    let kind = match cmd {
                        CMD_TOY_BALL => crate::state::ToyKind::Ball,
                        CMD_TOY_COOKIE => crate::state::ToyKind::Cookie,
                        CMD_TOY_YARN => crate::state::ToyKind::Yarn,
                        _ => crate::state::ToyKind::WateringCan,
                    };
                    rt.peers.toss(kind, None, &mut rt.model, area);
                    if rt.link.is_connected() {
                        let act = rt.model.current_activity_label().to_string();
                        let st = rt.model.link_state_key().to_string();
                        rt.link
                            .send_reaction(kind.reaction(), &act, &rt.character.id, &st);
                    }
                }

                CMD_WAVE => {
                    rt.model
                        .trigger_gesture(CompanionState::Wave, true, area, &rt.character.manifest)
                }
                CMD_MUSIC_MANUAL => rt.model.trigger_gesture(
                    CompanionState::Music,
                    false,
                    area,
                    &rt.character.manifest,
                ),
                CMD_POPCORN_MANUAL => rt.model.trigger_gesture(
                    CompanionState::Watching,
                    false,
                    area,
                    &rt.character.manifest,
                ),
                CMD_PEEK_MANUAL => rt.model.trigger_gesture(
                    CompanionState::Peeking,
                    false,
                    area,
                    &rt.character.manifest,
                ),
                CMD_STUDY_POSE_MANUAL => rt.model.trigger_gesture(
                    CompanionState::Studying,
                    false,
                    area,
                    &rt.character.manifest,
                ),
                CMD_GAMING_MANUAL => rt.model.trigger_gesture(
                    CompanionState::Gaming,
                    false,
                    area,
                    &rt.character.manifest,
                ),
                CMD_HAPPY => rt.model.trigger_gesture(
                    CompanionState::Happy,
                    true,
                    area,
                    &rt.character.manifest,
                ),
                CMD_WINK => {
                    rt.model
                        .trigger_gesture(CompanionState::Wink, true, area, &rt.character.manifest)
                }
                CMD_DANCE => rt.model.trigger_gesture(
                    CompanionState::Dance,
                    true,
                    area,
                    &rt.character.manifest,
                ),
                CMD_SLEEP => rt.model.trigger_gesture(
                    CompanionState::Sleep,
                    true,
                    area,
                    &rt.character.manifest,
                ),
                CMD_WALK => {
                    rt.model
                        .trigger_gesture(CompanionState::Walk, true, area, &rt.character.manifest)
                }
                CMD_RUN => {
                    rt.model
                        .trigger_gesture(CompanionState::Run, true, area, &rt.character.manifest)
                }
                CMD_JUMP => {
                    rt.model
                        .trigger_gesture(CompanionState::Jump, true, area, &rt.character.manifest)
                }
                CMD_SHY => {
                    rt.model
                        .trigger_gesture(CompanionState::Shy, true, area, &rt.character.manifest)
                }
                CMD_POUT => {
                    rt.model
                        .trigger_gesture(CompanionState::Pout, true, area, &rt.character.manifest)
                }
                CMD_ANGRY => {
                    rt.model
                        .trigger_gesture(CompanionState::Angry, true, area, &rt.character.manifest)
                }
                CMD_CRY => {
                    rt.model
                        .trigger_gesture(CompanionState::Cry, true, area, &rt.character.manifest)
                }
                CMD_DRINKING => rt.model.trigger_gesture(
                    CompanionState::Drinking,
                    true,
                    area,
                    &rt.character.manifest,
                ),
                CMD_SNACK => {
                    rt.model
                        .trigger_gesture(CompanionState::Snack, true, area, &rt.character.manifest)
                }
                CMD_RELAX => {
                    rt.model
                        .trigger_gesture(CompanionState::Relax, true, area, &rt.character.manifest)
                }
                CMD_OPEN_CHARS_DIR => {
                    let _ = std::fs::create_dir_all(&rt.characters_dir);
                    let path_w = to_wide(&rt.characters_dir.to_string_lossy());
                    ShellExecuteW(
                        rt.hwnd,
                        w!("open"),
                        PCWSTR(path_w.as_ptr()),
                        PCWSTR::null(),
                        PCWSTR::null(),
                        SW_SHOWNORMAL,
                    );
                }
                CMD_RELOAD_CHARS => {
                    rt.available_characters = discover_characters(&rt.characters_dir);
                    if let Some(entry) = rt
                        .available_characters
                        .iter()
                        .find(|c| c.id == rt.character.id)
                        .or_else(|| rt.available_characters.first())
                        .cloned()
                    {
                        if let Some(loaded) = load_for_settings(&entry, &rt.model.settings) {
                            rt.character = loaded;
                            rt.model.settings.active_character = rt.character.id.clone();
                            rt.model.settings.save();
                            rt.model.trigger_squash(1.14, 0.88);
                        }
                    }
                }
                CMD_TOGGLE_AUTO_MUSIC => {
                    rt.model.settings.auto_music = !rt.model.settings.auto_music;
                    rt.model.settings.save();
                    if !rt.model.settings.auto_music
                        && rt.model.state == CompanionState::Music
                        && !rt.model.manual_music_mode
                    {
                        rt.model.enter_state(CompanionState::Idle, 3.5, area);
                    }
                }
                CMD_TOGGLE_AUTO_ACTIVITY => {
                    rt.model.settings.auto_activity = !rt.model.settings.auto_activity;
                    rt.model.settings.save();
                    if !rt.model.settings.auto_activity
                        && matches!(
                            rt.model.state,
                            CompanionState::Watching
                                | CompanionState::Peeking
                                | CompanionState::Studying
                        )
                        && !rt.model.manual_watching_mode
                        && !rt.model.manual_peeking_mode
                        && !rt.model.manual_study_pose
                        && rt.model.study_mode == StudyTimerMode::Off
                    {
                        rt.model.enter_state(CompanionState::Idle, 3.5, area);
                    }
                }
                CMD_TOGGLE_AUTO_MOVE => {
                    rt.model.settings.auto_move = !rt.model.settings.auto_move;
                    rt.model.settings.save();
                    if !rt.model.settings.auto_move && rt.model.state == CompanionState::Walk {
                        rt.model.enter_state(CompanionState::Idle, 4.0, area);
                    }
                }
                CMD_TOGGLE_TOP => {
                    rt.model.settings.always_on_top = !rt.model.settings.always_on_top;
                    rt.model.settings.save();
                    let z = if rt.model.settings.always_on_top {
                        HWND_TOPMOST
                    } else {
                        HWND_NOTOPMOST
                    };
                    let _ = SetWindowPos(
                        rt.hwnd,
                        z,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                    for hwnd in rt.peers.slots.iter().filter_map(|s| s.view.hwnd) {
                        let _ = SetWindowPos(
                            hwnd, z, 0, 0, 0, 0,
                            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                        );
                    }
                }
                CMD_TOGGLE_GRAVITY => {
                    rt.model.settings.gravity = !rt.model.settings.gravity;
                    rt.model.settings.save();
                    if rt.model.settings.gravity && rt.model.pos_y < rt.model.floor_y(area) - 4.0 {
                        rt.model.enter_state(CompanionState::Fall, 5.0, area);
                    }
                }
                CMD_TOGGLE_BUBBLES => {
                    rt.model.settings.show_bubbles = !rt.model.settings.show_bubbles;
                    if !rt.model.settings.show_bubbles {
                        rt.model.bubble_timer = 0.0;
                    }
                    rt.model.settings.save();
                }
                CMD_TOGGLE_AUTOSTART => {
                    let currently = is_autostart_enabled(AUTOSTART_KEY_NAME);
                    let _ = set_autostart_enabled(AUTOSTART_KEY_NAME, !currently);
                }
                CMD_SIZE_SM => {
                    set_all_sizes(rt, 145, area);
                }
                CMD_SIZE_MD => {
                    set_all_sizes(rt, 190, area);
                }
                CMD_SIZE_LG => {
                    set_all_sizes(rt, 235, area);
                }
                CMD_SIZE_XL => {
                    set_all_sizes(rt, 285, area);
                }
                CMD_HOME => {
                    let primary = monitor_work_area(POINT { x: 0, y: 0 });
                    rt.model.place_in_home_corner(primary);
                    rt.model.trigger_gesture(
                        CompanionState::Wave,
                        true,
                        primary,
                        &rt.character.manifest,
                    );
                }
                CMD_OPEN_STUDIO => {
                    if let Err(msg) = spawn_self(&[STUDIO_FLAG]) {
                        rt.model.say_custom(&msg, 4.0);
                    }
                }
                CMD_QUIT => rt.model.request_graceful_exit(&rt.character.manifest),
                CMD_QUIT_ALL => {
                    let hwnd = rt.hwnd.0 as isize;
                    crate::studio::quit_running_instance(move || {
                        use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
                        let _ = PostMessageW(HWND(hwnd as *mut _), WM_CLOSE, WPARAM(0), LPARAM(0));
                    });
                }
                _ => {}
            }
            sync_timer(rt);
        }
    });
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn resolve_work_area_for_point(cx: i32, cy: i32, settings: &Settings) -> WorkArea {
    let cur = monitor_work_area(POINT { x: cx, y: cy });
    if settings.movement_mode == MovementMode::Stationary {
        return cur;
    }
    let all: Vec<(i32, i32, i32, i32)> = enumerate_desktop_monitors()
        .into_iter()
        .map(|m| m.tuple())
        .collect();
    let (left, top, right, bottom) = resolve_movement_bounds(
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

unsafe fn current_work_area(model: &CompanionModel) -> WorkArea {
    let cx = (model.pos_x + model.window_width() as f32 * 0.5).round() as i32;
    let cy = (model.pos_y + model.window_height() as f32 * 0.5).round() as i32;
    resolve_work_area_for_point(cx, cy, &model.settings)
}

fn set_all_sizes(rt: &mut AppRuntime, px: i32, area: WorkArea) {
    rt.model.set_size(px, area);
    for slot in &mut rt.peers.slots {
        slot.model.set_size(px, area);
    }
}

/// Applies the user's local monitor/multi-monitor/custom-zone rules to friend chibis too!
unsafe fn peer_work_area(peer: &PeerChibiModel, settings: &Settings) -> WorkArea {
    let cx = (peer.pos_x + peer.window_width() as f32 * 0.5).round() as i32;
    let cy = (peer.pos_y + peer.window_height() as f32 * 0.5).round() as i32;
    resolve_work_area_for_point(cx, cy, settings)
}

unsafe fn monitor_work_area(pt: POINT) -> WorkArea {
    let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY);
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if GetMonitorInfoW(hmon, &mut mi).as_bool() {
        let r: RECT = mi.rcWork;
        let lift = if is_taskbar_autohide() && r.bottom == mi.rcMonitor.bottom {
            6
        } else {
            0
        };
        WorkArea {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom - lift,
        }
    } else {
        WorkArea {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        }
    }
}

unsafe fn add_or_update_tray_icon(hwnd: HWND, hicon: HICON, char_name: &str, modify: bool) {
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_UID,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_TRAYICON,
        hIcon: hicon,
        ..Default::default()
    };
    let tip_text = trf("Chibi Companion — {0} (Clic derecho para menú)", &[&char_name]);
    let tip: Vec<u16> = tip_text.encode_utf16().collect();
    for (i, ch) in tip.iter().take(nid.szTip.len() - 1).enumerate() {
        nid.szTip[i] = *ch;
    }
    let _ = Shell_NotifyIconW(if modify { NIM_MODIFY } else { NIM_ADD }, &nid);
}

unsafe fn remove_tray_icon(hwnd: HWND) {
    let nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_UID,
        ..Default::default()
    };
    let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
}

unsafe fn create_peer_window(model: &PeerChibiModel, always_on_top: bool) -> Option<HWND> {
    let mut style = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
    if always_on_top {
        style |= WS_EX_TOPMOST;
    }
    let hwnd = CreateWindowExW(
        style,
        w!("ChibiCompanionPeerWnd"),
        w!("Chibi Link Friend"),
        WS_POPUP,
        model.pos_x.round() as i32,
        model.pos_y.round() as i32,
        model.window_width(),
        model.window_height(),
        None,
        None,
        GetModuleHandleW(None).ok()?,
        None,
    ).ok()?;
    let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    Some(hwnd)
}

unsafe fn present_peer_frame(
    slot: &mut PeerSlot<PeerView>,
    settings: &Settings,
    mine: &LoadedCharacter,
) {
    let PeerSlot {
        model,
        character: Some(character),
        view,
        ..
    } = slot
    else {
        return;
    };
    let Some(hwnd) = view.hwnd else { return };
    let w = model.window_width();
    let h = model.window_height();
    let (renderer, dib) = view.frame.get_or_insert_with(|| {
        (Renderer::new(w as u32, h as u32), DibBuffer::new(w, h))
    });
    if dib.width != w || dib.height != h {
        *dib = DibBuffer::new(w, h);
        renderer.resize(w as u32, h as u32);
    }

    let pal = crate::theme::resolve_palette(
        settings.theme,
        settings.use_character_theme,
        mine.manifest.theme.as_ref(),
    );
    renderer.render_peer(model, settings, character, pal, dib.slice_mut());

    let dst_pt = POINT {
        x: model.pos_x.round() as i32,
        y: model.pos_y.round() as i32,
    };
    let size = SIZE { cx: w, cy: h };
    let src_pt = POINT { x: 0, y: 0 };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };

    let _ = UpdateLayeredWindow(
        hwnd,
        None,
        Some(&dst_pt),
        Some(&size),
        dib.hdc,
        Some(&src_pt),
        windows::Win32::Foundation::COLORREF(0),
        Some(&blend),
        ULW_ALPHA,
    );
}

/// Runs `f` on the friend whose window is `hwnd`.
unsafe fn with_peer(hwnd: HWND, f: impl FnOnce(&mut AppRuntime, usize)) {
    APP.with(|cell| {
        // Destroying a friend's window sends it messages while the app is already borrowed.
        let Ok(mut app) = cell.try_borrow_mut() else {
            return;
        };
        if let Some(rt) = app.as_mut() {
            let found = rt.peers.slots.iter().position(|s| s.view.hwnd == Some(hwnd));
            if let Some(index) = found {
                f(rt, index);
            }
        }
    });
}

unsafe extern "system" fn peer_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_LBUTTONDOWN => {
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            SetCapture(hwnd);
            with_peer(hwnd, |rt, i| {
                let PeerSlot { model, view, .. } = &mut rt.peers.slots[i];
                view.dragging = true;
                view.drag_moved = false;
                view.drag_start_pt = pt;
                view.drag_offset_x = pt.x - model.pos_x.round() as i32;
                view.drag_offset_y = pt.y - model.pos_y.round() as i32;
            });
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            with_peer(hwnd, |rt, i| {
                let slot = &mut rt.peers.slots[i];
                if !slot.view.dragging {
                    return;
                }
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                let start = slot.view.drag_start_pt;
                let dist = (pt.x - start.x).abs() + (pt.y - start.y).abs();
                let starts = !slot.view.drag_moved && dist > 6;
                if starts {
                    slot.view.drag_moved = true;
                    slot.model.on_drag_start();
                }
                if slot.view.drag_moved {
                    let area = peer_work_area(&slot.model, &rt.model.settings);
                    slot.model.set_drag_position(
                        (pt.x - slot.view.drag_offset_x) as f32,
                        (pt.y - slot.view.drag_offset_y) as f32,
                        area,
                    );
                    present_peer_frame(slot, &rt.model.settings, &rt.character);
                }
                if starts {
                    sync_timer(rt);
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let _ = ReleaseCapture();
            with_peer(hwnd, |rt, i| {
                let slot = &mut rt.peers.slots[i];
                if !std::mem::take(&mut slot.view.dragging) {
                    return;
                }
                if slot.view.drag_moved {
                    let area = peer_work_area(&slot.model, &rt.model.settings);
                    slot.model
                        .on_drag_release(area, rt.model.settings.gravity);
                } else {
                    slot.model.on_click();
                }
                sync_timer(rt);
            });
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            let _ = ReleaseCapture();
            let mut is_local = false;
            with_peer(hwnd, |rt, i| {
                rt.peers.slots[i].view.dragging = false;
                if crate::peer_chibi::is_local_companion_sid(&rt.peers.slots[i].model.sid) {
                    is_local = true;
                    rt.peers.slots[i].model.on_click();
                }
            });
            if !is_local {
                handle_menu_command(CMD_LINK_SEND_MSG);
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let mut snap = None;
            with_peer(hwnd, |rt, i| {
                let friend = &rt.peers.slots[i].model;
                rt.peer_menu_sid = friend.sid.clone();
                snap = Some((
                    crate::theme::resolve_palette(
                        rt.model.settings.theme,
                        rt.model.settings.use_character_theme,
                        rt.character.manifest.theme.as_ref(),
                    ),
                    friend.name.clone(),
                    friend.activity_label.clone(),
                    crate::peer_chibi::is_local_companion_sid(&friend.sid),
                ));
            });
            if let Some((pal, name, act, is_local)) = snap {
                let mb = ThemedMenuBuilder::begin(pal);
                let menu = mb.create_submenu();
                if is_local {
                    let header = trf("{0} (Multi-Chibi)", &[&name]);
                    mb.add_header(menu, CMD_LINK_CHECK_PEER, &header, Some(pal.accent));
                    mb.add_separator(menu);
                    mb.add_item(
                        menu,
                        CMD_LOCAL_MAKE_PRIMARY,
                        tr("Hacer Chibi Principal ★"),
                        false,
                    );
                    mb.add_item(menu, CMD_PEER_COME_HERE, tr("Traer junto a mi chibi"), false);
                    mb.add_separator(menu);
                    mb.add_item(menu, CMD_LOCAL_REMOVE_EXTRA, tr("Quitar de pantalla"), false);
                } else {
                    let header = format!("{name}: {}", tr(&act));
                    mb.add_header(menu, CMD_LINK_CHECK_PEER, &header, Some([52, 211, 153]));
                    mb.add_separator(menu);
                    mb.add_item(
                        menu,
                        CMD_LINK_SEND_MSG,
                        &trf("Responder a {0}...", &[&name]),
                        false,
                    );
                    mb.add_item(menu, CMD_PEER_COME_HERE, tr("Traer junto a mi chibi"), false);
                    mb.add_separator(menu);
                    mb.add_item(menu, CMD_LINK_DISCONNECT, tr("Desconectar Chibi Link"), false);
                }

                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                let _ = SetForegroundWindow(hwnd);
                let cmd = TrackPopupMenuEx(
                    menu,
                    (TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD).0,
                    pt.x,
                    pt.y,
                    hwnd,
                    None,
                );
                let _ = DestroyMenu(menu);
                drop(mb);
                if cmd.0 != 0 {
                    handle_menu_command(cmd.0 as u32);
                }
            }
            LRESULT(0)
        }
        WM_MEASUREITEM => {
            let mis = &mut *(lparam.0 as *mut MEASUREITEMSTRUCT);
            if handle_measure_item(mis) {
                LRESULT(1)
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_DRAWITEM => {
            let dis = &*(lparam.0 as *const DRAWITEMSTRUCT);
            if handle_draw_item(dis) {
                LRESULT(1)
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
