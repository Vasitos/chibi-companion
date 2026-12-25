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
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::Shell::{
    ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu,
    DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, KillTimer, LoadCursorW,
    PostQuitMessage, RegisterClassW, SetForegroundWindow, SetTimer, SetWindowPos,
    TrackPopupMenuEx, TranslateMessage, UpdateLayeredWindow, CS_DBLCLKS, HICON, HWND_NOTOPMOST,
    HWND_TOPMOST, IDC_ARROW, MB_ICONASTERISK, MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING,
    MF_UNCHECKED, MSG, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_SHOWNORMAL, SW_SHOWNOACTIVATE,
    TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD, ULW_ALPHA, WM_APP, WM_CLOSE, WM_DESTROY,
    WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONUP, WM_TIMER,
    WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::calendar::{
    validate_safe_https_url, CalendarConfig, CalendarMonitor, CustomImportantDate,
};
use crate::character::{
    discover_characters, fallback_builtin_character, load_character, resolve_characters_dir,
    CharacterEntry, LoadedCharacter,
};
use crate::chibi_link::{generate_pairing_code, ChibiLinkClient};
use crate::config::Settings;
use crate::dialogs::{
    prompt_calendar_url, prompt_chibi_link_setup, prompt_chibi_message, prompt_countdown_seconds,
    prompt_important_date, prompt_pomodoro_times, show_info_dialog,
};
use crate::dnd::DndController;
use crate::music::WindowsActivityDetector;
use crate::renderer::Renderer;
use crate::startup::{is_autostart_enabled, set_autostart_enabled};
use crate::state::{CompanionModel, CompanionState, ParticleKind, StudyTimerMode, WorkArea};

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
const CMD_CAL_ADD_ICS: u32 = 182;
const CMD_CAL_ADD_DATE: u32 = 183;
const CMD_CAL_CLEAR_ICS: u32 = 184;
const CMD_CAL_TOGGLE: u32 = 185;

const CMD_LINK_SEND_MSG: u32 = 191;
const CMD_LINK_NEW_CODE: u32 = 192;
const CMD_LINK_CONNECT: u32 = 193;
const CMD_LINK_CHECK_PEER: u32 = 194;
const CMD_LINK_DISCONNECT: u32 = 195;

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

struct AppRuntime {
    hwnd: HWND,
    characters_dir: PathBuf,
    available_characters: Vec<CharacterEntry>,
    character: LoadedCharacter,
    model: CompanionModel,
    renderer: Renderer,
    dib: DibBuffer,
    activity: WindowsActivityDetector,
    dnd: DndController,
    calendar: CalendarMonitor,
    link: ChibiLinkClient,
    tray_icon: Option<HICON>,
    last_tick: Instant,

    dragging: bool,
    drag_moved: bool,
    drag_start_pt: POINT,
    drag_offset_x: i32,
    drag_offset_y: i32,
    last_drag_x: i32,
}

thread_local! {
    static APP: RefCell<Option<AppRuntime>> = const { RefCell::new(None) };
}

pub fn run_app() {
    unsafe {
        let hinstance = GetModuleHandleW(None).expect("GetModuleHandleW");
        let class_name = w!("ChibiCompanionCustomWnd");

        let wc = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&wc);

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
            Duration::from_millis(1000),
            Duration::from_millis(3000),
        );
        let dnd = DndController::new();
        let calendar = CalendarMonitor::start(CalendarConfig {
            ics_sources: model.settings.calendar_ics_urls.clone(),
            custom_dates: model.settings.calendar_custom_dates.clone(),
            enabled: model.settings.calendar_enabled,
        });
        let link = ChibiLinkClient::new(model.settings.chibi_link.clone());

        let runtime = AppRuntime {
            hwnd,
            characters_dir,
            available_characters,
            character,
            model,
            renderer,
            dib,
            activity,
            dnd,
            calendar,
            link,
            tray_icon,
            last_tick: Instant::now(),
            dragging: false,
            drag_moved: false,
            drag_start_pt: POINT::default(),
            drag_offset_x: 0,
            drag_offset_y: 0,
            last_drag_x: 0,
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
        WM_TRAYICON => {
            let ev = (lparam.0 & 0xFFFF) as u32;
            if ev == WM_RBUTTONUP {
                show_context_menu(hwnd);
            } else if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
                APP.with(|cell| {
                    if let Some(rt) = cell.borrow_mut().as_mut() {
                        let area = current_work_area(&rt.model);
                        rt.model.trigger_gesture(
                            CompanionState::Wave,
                            true,
                            area,
                            &rt.character.manifest,
                        );
                    }
                });
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            APP.with(|cell| {
                if let Some(rt) = cell.borrow_mut().as_mut() {
                    rt.model.request_graceful_exit(&rt.character.manifest);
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
                    let _ = MessageBeep(MB_ICONASTERISK);
                }
            }

            // E2EE Chibi Link: publish high-level activity & process incoming peer events
            let act_label = rt.model.current_activity_label();
            rt.link.maybe_publish_presence(act_label);
            if let Some(ev) = rt.link.pop_event() {
                if ev.is_chat_message {
                    let text = format!("{}: {}", ev.from, ev.text);
                    rt.model.show_important_bubble(&text, 7.0, ParticleKind::Heart);
                    if !rt.model.should_dnd() {
                        let _ = MessageBeep(MB_ICONASTERISK);
                    }
                } else if !rt.model.should_dnd() {
                    let text = format!("{} ahora: {}", ev.from, ev.activity_label);
                    rt.model.show_important_bubble(&text, 4.5, ParticleKind::Sparkle);
                }
            }

            if rt.model.timer_just_finished {
                rt.model.timer_just_finished = false;
                let _ = MessageBeep(MB_ICONASTERISK);
            }

            if rt.model.should_exit {
                should_destroy = Some(rt.hwnd);
                return;
            }
            present_frame(rt);
        }
    });
    if let Some(hwnd) = should_destroy {
        let _ = DestroyWindow(hwnd);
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
    let w = rt.model.window_width();
    let h = rt.model.window_height();
    if rt.dib.width != w || rt.dib.height != h {
        rt.dib = DibBuffer::new(w, h);
        rt.renderer.resize(w as u32, h as u32);
    }

    rt.renderer
        .render(&rt.model, &rt.character, rt.dib.slice_mut());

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
                    let dx = (pt.x - rt.last_drag_x) as f32;
                    rt.last_drag_x = pt.x;
                    rt.model.drag_vel_x = rt.model.drag_vel_x * 0.55 + (dx * 60.0) * 0.45;
                    rt.model.pos_x = (pt.x - rt.drag_offset_x) as f32;
                    rt.model.pos_y = (pt.y - rt.drag_offset_y) as f32;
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
            }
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
            )
        })
    });
    let (settings, study_mode, study_running, active_id, chars, link_connected, peer_status) =
        match snap {
            Some(v) => v,
            None => return,
        };

    let menu = match CreatePopupMenu() {
        Ok(m) => m,
        Err(_) => return,
    };
    let chars_menu = CreatePopupMenu().expect("chars submenu");
    let study_menu = CreatePopupMenu().expect("study submenu");
    let pomo_menu = CreatePopupMenu().expect("pomo submenu");
    let timer_menu = CreatePopupMenu().expect("timer submenu");
    let cal_menu = CreatePopupMenu().expect("calendar submenu");
    let link_menu = CreatePopupMenu().expect("link submenu");
    let gestures = CreatePopupMenu().expect("gestures submenu");
    let sizes = CreatePopupMenu().expect("sizes submenu");

    let toggle_flag = |v: bool| {
        if v {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING | MF_UNCHECKED
        }
    };

    // Custom character switcher
    for (idx, entry) in chars.iter().enumerate() {
        let wide = to_wide(&entry.name);
        let _ = AppendMenuW(
            chars_menu,
            toggle_flag(entry.id == active_id),
            (CMD_CHAR_BASE + idx as u32) as usize,
            PCWSTR(wide.as_ptr()),
        );
    }
    if !chars.is_empty() {
        let _ = AppendMenuW(chars_menu, MF_SEPARATOR, 0, PCWSTR::null());
    }
    let _ = AppendMenuW(
        chars_menu,
        MF_STRING,
        CMD_OPEN_CHARS_DIR as usize,
        w!("📂 Abrir carpeta characters/"),
    );
    let _ = AppendMenuW(
        chars_menu,
        MF_STRING,
        CMD_RELOAD_CHARS as usize,
        w!("🔄 Recargar personajes"),
    );

    // Pomodoro submenu
    let pomo_cur_label = to_wide(&format!(
        "▶ Iniciar ({} / {} min)",
        settings.pomodoro_focus_mins, settings.pomodoro_break_mins
    ));
    let _ = AppendMenuW(
        pomo_menu,
        toggle_flag(matches!(
            study_mode,
            StudyTimerMode::PomodoroFocus | StudyTimerMode::PomodoroBreak
        )),
        CMD_STUDY_POMODORO as usize,
        PCWSTR(pomo_cur_label.as_ptr()),
    );
    let _ = AppendMenuW(pomo_menu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(
        pomo_menu,
        MF_STRING,
        CMD_STUDY_POMODORO_15_3 as usize,
        w!("Corto (15 / 3 min)"),
    );
    let _ = AppendMenuW(
        pomo_menu,
        MF_STRING,
        CMD_STUDY_POMODORO_25_5 as usize,
        w!("Clásico (25 / 5 min)"),
    );
    let _ = AppendMenuW(
        pomo_menu,
        MF_STRING,
        CMD_STUDY_POMODORO_50_10 as usize,
        w!("Intenso (50 / 10 min)"),
    );
    let _ = AppendMenuW(pomo_menu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(
        pomo_menu,
        MF_STRING,
        CMD_STUDY_POMODORO_CUSTOM as usize,
        w!("⚙ Personalizar tiempos..."),
    );

    // Countdown Timer submenu
    let _ = AppendMenuW(timer_menu, MF_STRING, CMD_TIMER_5M as usize, w!("5 minutos"));
    let _ = AppendMenuW(timer_menu, MF_STRING, CMD_TIMER_10M as usize, w!("10 minutos"));
    let _ = AppendMenuW(timer_menu, MF_STRING, CMD_TIMER_15M as usize, w!("15 minutos"));
    let _ = AppendMenuW(timer_menu, MF_STRING, CMD_TIMER_30M as usize, w!("30 minutos"));
    let _ = AppendMenuW(timer_menu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(
        timer_menu,
        MF_STRING,
        CMD_TIMER_CUSTOM as usize,
        w!("⚙ Tiempo personalizado..."),
    );

    // Study & Timer Mode main submenu
    let _ = AppendMenuW(study_menu, MF_POPUP, pomo_menu.0 as usize, w!("🍅 Pomodoro"));
    let _ = AppendMenuW(
        study_menu,
        MF_POPUP,
        timer_menu.0 as usize,
        w!("⏳ Temporizador"),
    );
    let _ = AppendMenuW(
        study_menu,
        toggle_flag(study_mode == StudyTimerMode::Stopwatch),
        CMD_STUDY_STOPWATCH as usize,
        w!("⏱ Cronómetro (00:00)"),
    );
    if study_mode != StudyTimerMode::Off {
        let _ = AppendMenuW(study_menu, MF_SEPARATOR, 0, PCWSTR::null());
        let pause_label = if study_running {
            w!("⏸ Pausar (o clic en ella)")
        } else {
            w!("▶ Reanudar (o clic en ella)")
        };
        let _ = AppendMenuW(
            study_menu,
            MF_STRING,
            CMD_STUDY_PAUSE_RESUME as usize,
            pause_label,
        );
        let _ = AppendMenuW(
            study_menu,
            MF_STRING,
            CMD_STUDY_RESET as usize,
            w!("↺ Reiniciar"),
        );
        let _ = AppendMenuW(
            study_menu,
            MF_STRING,
            CMD_STUDY_STOP as usize,
            w!("⏹ Cerrar modo estudio"),
        );
    }
    let _ = AppendMenuW(study_menu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(
        study_menu,
        toggle_flag(settings.pomodoro_dnd),
        CMD_TOGGLE_POMO_DND as usize,
        w!("🔕 Modo No Molestar automático en Pomodoro"),
    );

    // Calendar submenu (universal .ics + custom dates)
    let _ = AppendMenuW(
        cal_menu,
        MF_STRING,
        CMD_CAL_VIEW as usize,
        w!("🗓 Ver próximos eventos"),
    );
    let _ = AppendMenuW(
        cal_menu,
        MF_STRING,
        CMD_CAL_ADD_ICS as usize,
        w!("🔗 Agregar calendario .ics (Google / Outlook / otros)..."),
    );
    let _ = AppendMenuW(
        cal_menu,
        MF_STRING,
        CMD_CAL_ADD_DATE as usize,
        w!("➕ Agregar fecha importante..."),
    );
    let _ = AppendMenuW(cal_menu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(
        cal_menu,
        toggle_flag(settings.calendar_enabled),
        CMD_CAL_TOGGLE as usize,
        w!("🔔 Recordatorios activos"),
    );
    if !settings.calendar_ics_urls.is_empty() {
        let _ = AppendMenuW(
            cal_menu,
            MF_STRING,
            CMD_CAL_CLEAR_ICS as usize,
            w!("🗑 Quitar URLs .ics guardadas"),
        );
    }

    // Chibi Link E2EE submenu
    let status_line = if link_connected {
        if peer_status.is_online() {
            format!("🟢 {}: {}", peer_status.name, peer_status.activity_label)
        } else {
            "🟡 Conectado (esperando al otro chibi...)".to_string()
        }
    } else {
        "⚪ Desconectado (0 tráfico de red)".to_string()
    };
    let status_w = to_wide(&status_line);
    let _ = AppendMenuW(
        link_menu,
        MF_STRING,
        CMD_LINK_CHECK_PEER as usize,
        PCWSTR(status_w.as_ptr()),
    );
    let _ = AppendMenuW(link_menu, MF_SEPARATOR, 0, PCWSTR::null());
    if link_connected {
        let _ = AppendMenuW(
            link_menu,
            MF_STRING,
            CMD_LINK_SEND_MSG as usize,
            w!("💬 Enviar mensaje al otro chibi..."),
        );
    }
    let _ = AppendMenuW(
        link_menu,
        MF_STRING,
        CMD_LINK_NEW_CODE as usize,
        w!("🔑 Generar nuevo código secreto E2EE..."),
    );
    let _ = AppendMenuW(
        link_menu,
        MF_STRING,
        CMD_LINK_CONNECT as usize,
        w!("🤝 Conectar con código / cambiar apodo..."),
    );
    if link_connected {
        let _ = AppendMenuW(link_menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(
            link_menu,
            MF_STRING,
            CMD_LINK_DISCONNECT as usize,
            w!("🔌 Desconectar Chibi Link"),
        );
    }

    // Gestures submenu
    let _ = AppendMenuW(gestures, MF_STRING, CMD_WAVE as usize, w!("👋 Saludar"));
    let _ = AppendMenuW(
        gestures,
        MF_STRING,
        CMD_MUSIC_MANUAL as usize,
        w!("🎧 Ponerse audífonos (música)"),
    );
    let _ = AppendMenuW(
        gestures,
        MF_STRING,
        CMD_POPCORN_MANUAL as usize,
        w!("🍿 Sentarse con palomitas"),
    );
    let _ = AppendMenuW(
        gestures,
        MF_STRING,
        CMD_PEEK_MANUAL as usize,
        w!("👀 Espiar chat (curiosa)"),
    );
    let _ = AppendMenuW(
        gestures,
        MF_STRING,
        CMD_STUDY_POSE_MANUAL as usize,
        w!("📖 Pose de estudio / curiosidad"),
    );
    let _ = AppendMenuW(
        gestures,
        MF_STRING,
        CMD_GAMING_MANUAL as usize,
        w!("🎮 Modo Gamer (jugando)"),
    );
    let _ = AppendMenuW(
        gestures,
        MF_STRING,
        CMD_HAPPY as usize,
        w!("💖 Saltito feliz"),
    );
    let _ = AppendMenuW(gestures, MF_STRING, CMD_WINK as usize, w!("😉 Guiño"));
    let _ = AppendMenuW(gestures, MF_STRING, CMD_DANCE as usize, w!("🎵 Bailar"));
    let _ = AppendMenuW(
        gestures,
        MF_STRING,
        CMD_SLEEP as usize,
        w!("😴 Tomar siestita"),
    );
    let _ = AppendMenuW(
        gestures,
        MF_STRING,
        CMD_WALK as usize,
        w!("🚶 Dar un paseo"),
    );

    let size_items = [
        (CMD_SIZE_SM, 145, w!("Pequeña (145 px)")),
        (CMD_SIZE_MD, 190, w!("Mediana (190 px)")),
        (CMD_SIZE_LG, 235, w!("Grande (235 px)")),
        (CMD_SIZE_XL, 285, w!("Extra grande (285 px)")),
    ];
    for (id, px, label) in size_items {
        let _ = AppendMenuW(sizes, toggle_flag(settings.size == px), id as usize, label);
    }

    let _ = AppendMenuW(
        menu,
        MF_POPUP,
        chars_menu.0 as usize,
        w!("🎭 Cambiar personaje"),
    );
    let _ = AppendMenuW(
        menu,
        MF_POPUP,
        study_menu.0 as usize,
        w!("📚 Estudio y reloj (Pomodoro / Temporizador)"),
    );
    let _ = AppendMenuW(
        menu,
        MF_POPUP,
        cal_menu.0 as usize,
        w!("📅 Calendario y fechas importantes"),
    );
    let _ = AppendMenuW(
        menu,
        MF_POPUP,
        link_menu.0 as usize,
        w!("🌐 Chibi Link (Conectar otro PC — E2EE)"),
    );
    let _ = AppendMenuW(
        menu,
        MF_POPUP,
        gestures.0 as usize,
        w!("✨ Hacer un gesto"),
    );
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());

    let _ = AppendMenuW(
        menu,
        toggle_flag(settings.auto_music),
        CMD_TOGGLE_AUTO_MUSIC as usize,
        w!("🎶 Detectar música automáticamente"),
    );
    let _ = AppendMenuW(
        menu,
        toggle_flag(settings.auto_activity),
        CMD_TOGGLE_AUTO_ACTIVITY as usize,
        w!("🍿 Detectar series, chats y estudio"),
    );
    let _ = AppendMenuW(
        menu,
        toggle_flag(settings.auto_move),
        CMD_TOGGLE_AUTO_MOVE as usize,
        w!("🏃 Movimiento automático"),
    );
    let _ = AppendMenuW(
        menu,
        toggle_flag(settings.always_on_top),
        CMD_TOGGLE_TOP as usize,
        w!("📌 Siempre encima"),
    );
    let _ = AppendMenuW(
        menu,
        toggle_flag(settings.gravity),
        CMD_TOGGLE_GRAVITY as usize,
        w!("🧲 Gravedad (bajar al borde)"),
    );
    let _ = AppendMenuW(
        menu,
        toggle_flag(settings.show_bubbles),
        CMD_TOGGLE_BUBBLES as usize,
        w!("💬 Mensajitos bonitos"),
    );
    let _ = AppendMenuW(
        menu,
        toggle_flag(is_autostart_enabled(AUTOSTART_KEY_NAME)),
        CMD_TOGGLE_AUTOSTART as usize,
        w!("🚀 Iniciar con Windows"),
    );
    let _ = AppendMenuW(menu, MF_POPUP, sizes.0 as usize, w!("📏 Tamaño"));

    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(
        menu,
        MF_STRING,
        CMD_HOME as usize,
        w!("📍 Volver a la esquina"),
    );
    let _ = AppendMenuW(
        menu,
        MF_STRING,
        CMD_QUIT as usize,
        w!("👋 Despedirse y cerrar"),
    );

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

    if cmd.0 != 0 {
        handle_menu_command(cmd.0 as u32);
    }
}

unsafe fn handle_menu_command(cmd: u32) {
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
            if let Some((nf, nb)) = prompt_pomodoro_times(hwnd, fmin, bmin) {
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
            if let Some(secs) = prompt_countdown_seconds(hwnd, tmin) {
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
            show_info_dialog(hwnd, "Calendario y fechas importantes", &summary);
        }
        return;
    }
    if cmd == CMD_CAL_ADD_ICS {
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
            if let Some(url) = prompt_calendar_url(hwnd, &cur) {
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
                                rt.model.say_custom("¡Calendario conectado!", 3.0);
                            }
                        });
                    }
                    Err(msg) => show_info_dialog(hwnd, "URL bloqueada por seguridad", msg),
                }
            }
        }
        return;
    }
    if cmd == CMD_CAL_ADD_DATE {
        let hwnd_opt = APP.with(|cell| cell.borrow().as_ref().map(|rt| rt.hwnd));
        if let Some(hwnd) = hwnd_opt {
            if let Some((date, title)) = prompt_important_date(hwnd) {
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
                            rt.model.say_custom("¡Fecha guardada!", 2.8);
                        }
                    });
                } else {
                    show_info_dialog(
                        hwnd,
                        "Formato de fecha inválido",
                        "Usa AAAA-MM-DD (ej. 2026-08-15) o MM-DD para fechas anuales (ej. 12-25).",
                    );
                }
            }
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
            if let Some((new_nick, new_code)) = prompt_chibi_link_setup(hwnd, &nick, &def_code) {
                match crate::chibi_link::derive_topic_and_key(&new_code) {
                    Ok(_) => {
                        APP.with(|cell| {
                            if let Some(rt) = cell.borrow_mut().as_mut() {
                                rt.model.settings.chibi_link.enabled = true;
                                rt.model.settings.chibi_link.nickname = new_nick;
                                rt.model.settings.chibi_link.pairing_code = new_code;
                                rt.model.settings.save();
                                rt.link.reconfigure(rt.model.settings.chibi_link.clone());
                                let label = rt.model.current_activity_label();
                                rt.link.maybe_publish_presence(label);
                                rt.model.show_important_bubble(
                                    "¡Chibi Link E2EE conectado!",
                                    3.2,
                                    ParticleKind::Heart,
                                );
                            }
                        });
                    }
                    Err(msg) => show_info_dialog(hwnd, "Código inválido", msg),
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
                    "tu amigo".to_string()
                };
                (rt.hwnd, label)
            })
        });
        if let Some((hwnd, label)) = info {
            if let Some(msg) = prompt_chibi_message(hwnd, &label) {
                APP.with(|cell| {
                    if let Some(rt) = cell.borrow_mut().as_mut() {
                        let act = rt.model.current_activity_label();
                        if rt.link.send_chat_message(&msg, act) {
                            rt.model.show_important_bubble(
                                "Mensaje enviado~",
                                2.4,
                                ParticleKind::Heart,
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
                    if let Some(loaded) = load_character(&entry) {
                        rt.character = loaded;
                        rt.model.settings.active_character = rt.character.id.clone();
                        rt.model.settings.save();
                        if let Some(new_icon) = rt.character.create_tray_icon() {
                            if let Some(old) = rt.tray_icon.replace(new_icon) {
                                let _ = DestroyIcon(old);
                            }
                            add_or_update_tray_icon(
                                rt.hwnd,
                                new_icon,
                                &rt.character.manifest.name,
                                true,
                            );
                        }
                        rt.model.trigger_gesture(
                            CompanionState::Wave,
                            true,
                            area,
                            &rt.character.manifest,
                        );
                    }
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
                    rt.model.say_custom("Calendarios .ics limpiados", 2.4);
                }
                CMD_LINK_CHECK_PEER => {
                    if rt.link.is_connected() {
                        let p = rt.link.peer_status();
                        let text = if p.is_online() {
                            format!("{}: {}", p.name, p.activity_label)
                        } else {
                            "Esperando conexión del otro chibi...".to_string()
                        };
                        rt.model.show_important_bubble(&text, 4.5, ParticleKind::Sparkle);
                    }
                }
                CMD_LINK_DISCONNECT => {
                    rt.model.settings.chibi_link.enabled = false;
                    rt.model.settings.save();
                    rt.link.reconfigure(rt.model.settings.chibi_link.clone());
                    rt.model.say_custom("Chibi Link desconectado", 2.5);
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
                        if let Some(loaded) = load_character(&entry) {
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
                CMD_SIZE_SM => rt.model.set_size(145, area),
                CMD_SIZE_MD => rt.model.set_size(190, area),
                CMD_SIZE_LG => rt.model.set_size(235, area),
                CMD_SIZE_XL => rt.model.set_size(285, area),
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
                CMD_QUIT => rt.model.request_graceful_exit(&rt.character.manifest),
                _ => {}
            }
        }
    });
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn current_work_area(model: &CompanionModel) -> WorkArea {
    let pt = POINT {
        x: (model.pos_x + model.window_width() as f32 * 0.5).round() as i32,
        y: (model.pos_y + model.window_height() as f32 * 0.5).round() as i32,
    };
    monitor_work_area(pt)
}

unsafe fn monitor_work_area(pt: POINT) -> WorkArea {
    let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY);
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if GetMonitorInfoW(hmon, &mut mi).as_bool() {
        let r: RECT = mi.rcWork;
        WorkArea {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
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
    let tip_text = format!("Chibi Companion — {char_name} (Clic derecho para menú)");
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
