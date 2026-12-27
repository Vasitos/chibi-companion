//! Modern, cohesive, palette-themed Win32 modal dialogs with DWM rounded corners,
//! dark/light title bars, custom flat rounded buttons (`BS_OWNERDRAW`), multi-line
//! non-clipping descriptions, Google/Outlook Calendar wizards, and native `.ics` file picker.

use std::cell::RefCell;

use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{
    CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW, FillRect, RoundRect,
    SelectObject, SetBkColor, SetBkMode, SetTextColor, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
    DEFAULT_PITCH, DEFAULT_QUALITY, DT_CENTER, DT_SINGLELINE, DT_VCENTER, FF_DONTCARE, FW_NORMAL,
    FW_SEMIBOLD, HBRUSH, HFONT, OUT_DEFAULT_PRECIS, PS_SOLID, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, ODS_SELECTED};
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetSystemMetrics, GetWindowTextW, LoadCursorW, RegisterClassW, SendMessageW, ShowWindow,
    TranslateMessage, BS_OWNERDRAW, ES_AUTOHSCROLL, HMENU, IDC_ARROW, SM_CXSCREEN, SM_CYSCREEN,
    SW_SHOW, SW_SHOWNORMAL, WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_CTLCOLOREDIT,
    WM_CTLCOLORSTATIC, WM_DRAWITEM, WM_ERASEBKGND, WM_KEYDOWN, WM_SETFONT, WNDCLASSW, WS_BORDER,
    WS_CAPTION, WS_CHILD, WS_EX_DLGMODALFRAME, WS_EX_TOPMOST, WS_POPUP, WS_SYSMENU, WS_TABSTOP,
    WS_VISIBLE,
};

use crate::i18n::{tr, trf};
use crate::theme::ThemePalette;

const ID_OK: usize = 1;
const ID_CANCEL: usize = 2;
const ID_EXTRA_LINK: usize = 3;
const ID_EDIT1: usize = 101;
const ID_EDIT2: usize = 102;

struct DialogRuntime {
    done: bool,
    accepted: bool,
    palette: ThemePalette,
    bg_brush: HBRUSH,
    surface_brush: HBRUSH,
    edit1: Option<HWND>,
    edit2: Option<HWND>,
    val1: String,
    val2: String,
    extra_url: Option<String>,
}

thread_local! {
    static DLG_STATE: RefCell<Option<DialogRuntime>> = const { RefCell::new(None) };
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Parse user duration text like "15", "1.5", or "05:30" into seconds (clamped 5s..=180m).
pub fn parse_duration_seconds(input: &str) -> Option<f32> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some((m_str, s_str)) = trimmed.split_once(':') {
        let mins: f32 = m_str.trim().parse().ok()?;
        let secs: f32 = s_str.trim().parse().ok()?;
        if mins < 0.0 || secs < 0.0 {
            return None;
        }
        let total = mins * 60.0 + secs;
        return Some(total.clamp(5.0, 180.0 * 60.0));
    }
    let normalized = trimmed.replace(',', ".");
    let mins: f32 = normalized.parse().ok()?;
    if mins <= 0.0 {
        return None;
    }
    Some((mins * 60.0).clamp(5.0, 180.0 * 60.0))
}

pub fn prompt_llm_chat(owner: HWND, palette: ThemePalette, char_name: &str) -> Option<String> {
    let title = trf("Hablar con {0} (IA)", &[&char_name]);
    let (msg, _) = run_themed_form_dialog(
        owner,
        palette,
        &title,
        Some(tr("Escribe lo que quieras decirle a tu chibi. Responderá usando tu modelo IA configurado.")),
        tr("Tu mensaje:"),
        "",
        None,
        tr("Enviar"),
        None,
    )?;
    let trimmed = msg.trim().to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

pub fn prompt_pomodoro_times(
    owner: HWND,
    palette: ThemePalette,
    current_focus_min: u32,
    current_break_min: u32,
) -> Option<(u32, u32)> {
    let (s1, s2) = run_themed_form_dialog(
        owner,
        palette,
        tr("Personalizar Pomodoro"),
        Some(tr("Define tus minutos de enfoque y descanso. Se guardan automáticamente.")),
        tr("Minutos de enfoque (1–180):"),
        &current_focus_min.to_string(),
        Some((tr("Minutos de descanso (1–60):"), &current_break_min.to_string())),
        tr("Iniciar Pomodoro"),
        None,
    )?;
    let focus = s1.trim().parse::<u32>().ok()?.clamp(1, 180);
    let brk = s2.trim().parse::<u32>().ok()?.clamp(1, 60);
    Some((focus, brk))
}

pub fn prompt_countdown_seconds(
    owner: HWND,
    palette: ThemePalette,
    current_mins: u32,
) -> Option<f32> {
    let (s1, _) = run_themed_form_dialog(
        owner,
        palette,
        tr("Temporizador personalizado"),
        Some(tr("Escribe los minutos (ej. 15) o el formato MM:SS (ej. 02:30).")),
        tr("Duración del temporizador:"),
        &current_mins.to_string(),
        None,
        tr("Iniciar"),
        None,
    )?;
    parse_duration_seconds(&s1)
}

pub fn prompt_google_calendar_wizard(
    owner: HWND,
    palette: ThemePalette,
    current: &str,
) -> Option<String> {
    let guide = tr("1. Pulsa «Abrir Google Calendar» para ir directo a tus ajustes.\n\
                 2. En el panel izquierdo elige tu calendario y baja a «Integrar el calendario».\n\
                 3. Copia «Dirección secreta en formato iCal» y pégala abajo (solo lectura):");
    let (s1, _) = run_themed_form_dialog(
        owner,
        palette,
        tr("Vincular Google Calendar"),
        Some(guide),
        tr("Enlace iCal de Google Calendar (https://...basic.ics):"),
        current,
        None,
        tr("Vincular"),
        Some((
            tr("Abrir Google Calendar"),
            "https://calendar.google.com/calendar/u/0/r/settings",
        )),
    )?;
    let trimmed = s1.trim().to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

pub fn prompt_other_calendar_wizard(
    owner: HWND,
    palette: ThemePalette,
    current: &str,
) -> Option<String> {
    let guide = tr("Compatible con Outlook, Apple iCloud, Nextcloud, Proton, Canvas o Moodle.\n\
                 En Outlook: Configuración → Calendario → Calendarios compartidos → Publicar un calendario (ICS).\n\
                 Acepta enlaces https:// y webcal:// (solo lectura, sin contraseñas):");
    let (s1, _) = run_themed_form_dialog(
        owner,
        palette,
        tr("Vincular Outlook / iCloud / otro (.ics)"),
        Some(guide),
        tr("Enlace del calendario (https:// o webcal://):"),
        current,
        None,
        tr("Vincular"),
        Some((
            tr("Abrir Outlook"),
            "https://outlook.live.com/calendar/0/options/calendar/SharedCalendars",
        )),
    )?;
    let trimmed = s1.trim().to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

/// Null-separated pairs of name and pattern, ending in an empty one.
fn file_filter(name: &str, pattern: &str) -> Vec<u16> {
    format!("{name}\0{pattern}\0{}\0*.*\0\0", tr("Todos los archivos (*.*)"))
        .encode_utf16()
        .collect()
}

pub fn pick_local_ics_file(owner: HWND) -> Option<String> {
    unsafe {
        let mut file_buf = [0u16; 512];
        let filter = file_filter(tr("Archivos de calendario (*.ics)"), "*.ics");
        let title = to_wide(tr("Seleccionar archivo de calendario (.ics)"));
        let mut ofn = OPENFILENAMEW {
            lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
            hwndOwner: owner,
            lpstrFilter: PCWSTR(filter.as_ptr()),
            lpstrFile: PWSTR(file_buf.as_mut_ptr()),
            nMaxFile: file_buf.len() as u32,
            lpstrTitle: PCWSTR(title.as_ptr()),
            Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST,
            ..Default::default()
        };
        if GetOpenFileNameW(&mut ofn).as_bool() {
            let end = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
            let path = String::from_utf16_lossy(&file_buf[..end]);
            if !path.is_empty() {
                return Some(path);
            }
        }
        None
    }
}

pub fn pick_custom_sound_file(owner: HWND) -> Option<String> {
    unsafe {
        let mut file_buf = [0u16; 512];
        let filter = file_filter(tr("Archivos de audio (*.wav;*.mp3;*.wma)"), "*.wav;*.mp3;*.wma");
        let title = to_wide(tr("Seleccionar sonido personalizado para alarmas"));
        let mut ofn = OPENFILENAMEW {
            lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
            hwndOwner: owner,
            lpstrFilter: PCWSTR(filter.as_ptr()),
            lpstrFile: PWSTR(file_buf.as_mut_ptr()),
            nMaxFile: file_buf.len() as u32,
            lpstrTitle: PCWSTR(title.as_ptr()),
            Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST,
            ..Default::default()
        };
        if GetOpenFileNameW(&mut ofn).as_bool() {
            let end = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
            let path = String::from_utf16_lossy(&file_buf[..end]);
            if !path.is_empty() {
                return Some(path);
            }
        }
        None
    }
}

pub fn prompt_important_date(owner: HWND, palette: ThemePalette) -> Option<(String, String)> {
    let (date, title) = run_themed_form_dialog(
        owner,
        palette,
        tr("Agregar fecha importante"),
        Some(tr("Usa AAAA-MM-DD para una fecha específica o MM-DD para recordatorios anuales (cumpleaños/aniversarios).")),
        tr("Fecha (AAAA-MM-DD o MM-DD):"),
        "12-25",
        Some((tr("Título del recordatorio:"), "")),
        tr("Guardar fecha"),
        None,
    )?;
    let d = date.trim().to_string();
    let t = title.trim().to_string();
    if d.is_empty() || t.is_empty() {
        None
    } else {
        Some((d, t))
    }
}

pub fn prompt_chibi_link_setup(
    owner: HWND,
    palette: ThemePalette,
    current_nick: &str,
    default_code: &str,
) -> Option<(String, String)> {
    let guide = tr("Comparte este código secreto con tu amigo (Ctrl+C en el campo de abajo) para ver qué está haciendo su chibi y enviarse mensajes privados.");
    let (nick, code) = run_themed_form_dialog(
        owner,
        palette,
        tr("Conectar con otro PC — Chibi Link"),
        Some(guide),
        tr("Tu apodo visible:"),
        current_nick,
        Some((tr("Código secreto compartido:"), default_code)),
        tr("Conectar"),
        None,
    )?;
    let n = nick.trim().to_string();
    let c = code.trim().to_string();
    if c.is_empty() {
        None
    } else {
        Some((
            if n.is_empty() {
                "Mi Chibi".to_string()
            } else {
                n
            },
            c,
        ))
    }
}

pub fn prompt_chibi_message(
    owner: HWND,
    palette: ThemePalette,
    peer_label: &str,
) -> Option<String> {
    let guide = trf("El mensaje aparecerá en la burbuja del chibi de {0} (máximo 160 caracteres).", &[&peer_label]);
    let (msg, _) = run_themed_form_dialog(
        owner,
        palette,
        tr("Enviar mensaje al otro chibi"),
        Some(&guide),
        tr("Tu mensaje:"),
        "",
        None,
        tr("Enviar"),
        None,
    )?;
    let clean = msg.trim().to_string();
    if clean.is_empty() {
        None
    } else {
        Some(clean)
    }
}

pub fn show_themed_info_dialog(owner: HWND, palette: ThemePalette, title: &str, body: &str) {
    unsafe {
        let Some(hinstance) = GetModuleHandleW(None).ok() else {
            return;
        };
        let class_name = w!("ChibiThemedDialogWnd");
        register_dialog_class(hinstance, class_name);

        let lines = body.lines().count().max(3) as i32;
        let width = 490;
        let body_h = (lines * 21 + 36).clamp(110, 340);
        let height = body_h + 108;
        let (x, y) = center_pos(width, height);

        let title_w = to_wide(title);
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_DLGMODALFRAME,
            class_name,
            PCWSTR(title_w.as_ptr()),
            WS_POPUP | WS_CAPTION | WS_SYSMENU,
            x,
            y,
            width,
            height,
            owner,
            None,
            hinstance,
            None,
        ) else {
            return;
        };

        apply_dwm_theme(hwnd, palette);
        let font = create_ui_font(16, false);
        let font_bold = create_ui_font(16, true);
        let bg_brush = CreateSolidBrush(COLORREF(ThemePalette::colorref(palette.bg)));
        let surface_brush = CreateSolidBrush(COLORREF(ThemePalette::colorref(palette.surface)));

        let body_w = to_wide(body);
        if let Ok(lbl) = CreateWindowExW(
            Default::default(),
            w!("STATIC"),
            PCWSTR(body_w.as_ptr()),
            WS_CHILD | WS_VISIBLE,
            24,
            22,
            width - 58,
            body_h,
            hwnd,
            None,
            hinstance,
            None,
        ) {
            apply_font(lbl, font);
        }

        let btn_y = body_h + 28;
        let ok_w = to_wide(tr("Entendido"));
        if let Ok(btn_ok) = CreateWindowExW(
            Default::default(),
            w!("BUTTON"),
            PCWSTR(ok_w.as_ptr()),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
            width - 144,
            btn_y,
            110,
            34,
            hwnd,
            HMENU(ID_OK as *mut _),
            hinstance,
            None,
        ) {
            apply_font(btn_ok, font_bold);
        }

        DLG_STATE.with(|c| {
            *c.borrow_mut() = Some(DialogRuntime {
                done: false,
                accepted: false,
                palette,
                bg_brush,
                surface_brush,
                edit1: None,
                edit2: None,
                val1: String::new(),
                val2: String::new(),
                extra_url: None,
            });
        });

        let _ = ShowWindow(hwnd, SW_SHOW);
        run_modal_loop(hwnd);

        let _ = DestroyWindow(hwnd);
        cleanup_gdi(font, font_bold, bg_brush, surface_brush);
        DLG_STATE.with(|c| {
            let _ = c.borrow_mut().take();
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn run_themed_form_dialog(
    owner: HWND,
    palette: ThemePalette,
    title: &str,
    description: Option<&str>,
    label1: &str,
    default1: &str,
    field2: Option<(&str, &str)>,
    ok_label: &str,
    extra_link: Option<(&str, &str)>,
) -> Option<(String, String)> {
    unsafe {
        let hinstance = GetModuleHandleW(None).ok()?;
        let class_name = w!("ChibiThemedDialogWnd");
        register_dialog_class(hinstance, class_name);

        let width = 490;
        let desc_lines = description.map(|d| d.lines().count() as i32 + 1).unwrap_or(0);
        let desc_h = if desc_lines > 0 {
            (desc_lines * 19 + 8).clamp(40, 108)
        } else {
            0
        };
        let mut cur_y = 20;
        let desc_y = cur_y;
        if desc_h > 0 {
            cur_y += desc_h + 10;
        }
        let l1_y = cur_y;
        let e1_y = l1_y + 22;
        cur_y = e1_y + 40;
        let l2_y = cur_y;
        let e2_y = l2_y + 22;
        if field2.is_some() {
            cur_y = e2_y + 42;
        } else {
            cur_y += 6;
        }
        let btn_y = cur_y;
        let height = btn_y + 82;
        let (x, y) = center_pos(width, height);

        let title_w = to_wide(title);
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_DLGMODALFRAME,
            class_name,
            PCWSTR(title_w.as_ptr()),
            WS_POPUP | WS_CAPTION | WS_SYSMENU,
            x,
            y,
            width,
            height,
            owner,
            None,
            hinstance,
            None,
        )
        .ok()?;

        apply_dwm_theme(hwnd, palette);
        let font = create_ui_font(16, false);
        let font_bold = create_ui_font(16, true);
        let bg_brush = CreateSolidBrush(COLORREF(ThemePalette::colorref(palette.bg)));
        let surface_brush = CreateSolidBrush(COLORREF(ThemePalette::colorref(palette.surface)));

        if let Some(desc) = description {
            let desc_w = to_wide(desc);
            if let Ok(lbl_d) = CreateWindowExW(
                Default::default(),
                w!("STATIC"),
                PCWSTR(desc_w.as_ptr()),
                WS_CHILD | WS_VISIBLE,
                24,
                desc_y,
                width - 58,
                desc_h,
                hwnd,
                None,
                hinstance,
                None,
            ) {
                apply_font(lbl_d, font);
            }
        }

        let l1_w = to_wide(label1);
        let lbl1 = CreateWindowExW(
            Default::default(),
            w!("STATIC"),
            PCWSTR(l1_w.as_ptr()),
            WS_CHILD | WS_VISIBLE,
            24,
            l1_y,
            width - 58,
            20,
            hwnd,
            None,
            hinstance,
            None,
        )
        .ok()?;
        apply_font(lbl1, font_bold);

        let d1_w = to_wide(default1);
        let edit1 = CreateWindowExW(
            Default::default(),
            w!("EDIT"),
            PCWSTR(d1_w.as_ptr()),
            WS_CHILD
                | WS_VISIBLE
                | WS_BORDER
                | WS_TABSTOP
                | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            24,
            e1_y,
            width - 58,
            28,
            hwnd,
            HMENU(ID_EDIT1 as *mut _),
            hinstance,
            None,
        )
        .ok()?;
        apply_font(edit1, font);

        let mut edit2_opt = None;
        if let Some((label2, default2)) = field2 {
            let l2_w = to_wide(label2);
            let lbl2 = CreateWindowExW(
                Default::default(),
                w!("STATIC"),
                PCWSTR(l2_w.as_ptr()),
                WS_CHILD | WS_VISIBLE,
                24,
                l2_y,
                width - 58,
                20,
                hwnd,
                None,
                hinstance,
                None,
            )
            .ok()?;
            apply_font(lbl2, font_bold);

            let d2_w = to_wide(default2);
            let e2 = CreateWindowExW(
                Default::default(),
                w!("EDIT"),
                PCWSTR(d2_w.as_ptr()),
                WS_CHILD
                    | WS_VISIBLE
                    | WS_BORDER
                    | WS_TABSTOP
                    | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
                24,
                e2_y,
                width - 58,
                28,
                hwnd,
                HMENU(ID_EDIT2 as *mut _),
                hinstance,
                None,
            )
            .ok()?;
            apply_font(e2, font);
            edit2_opt = Some(e2);
        }

        if let Some((extra_btn_label, _)) = extra_link {
            let ex_w = to_wide(extra_btn_label);
            if let Ok(btn_ex) = CreateWindowExW(
                Default::default(),
                w!("BUTTON"),
                PCWSTR(ex_w.as_ptr()),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
                24,
                btn_y,
                168,
                34,
                hwnd,
                HMENU(ID_EXTRA_LINK as *mut _),
                hinstance,
                None,
            ) {
                apply_font(btn_ex, font_bold);
            }
        }

        let ok_w = to_wide(ok_label);
        let btn_ok = CreateWindowExW(
            Default::default(),
            w!("BUTTON"),
            PCWSTR(ok_w.as_ptr()),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
            width - 252,
            btn_y,
            122,
            34,
            hwnd,
            HMENU(ID_OK as *mut _),
            hinstance,
            None,
        )
        .ok()?;
        apply_font(btn_ok, font_bold);

        let cancel_w = to_wide(tr("Cancelar"));
        let btn_cancel = CreateWindowExW(
            Default::default(),
            w!("BUTTON"),
            PCWSTR(cancel_w.as_ptr()),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
            width - 122,
            btn_y,
            88,
            34,
            hwnd,
            HMENU(ID_CANCEL as *mut _),
            hinstance,
            None,
        )
        .ok()?;
        apply_font(btn_cancel, font);

        DLG_STATE.with(|c| {
            *c.borrow_mut() = Some(DialogRuntime {
                done: false,
                accepted: false,
                palette,
                bg_brush,
                surface_brush,
                edit1: Some(edit1),
                edit2: edit2_opt,
                val1: String::new(),
                val2: String::new(),
                extra_url: extra_link.map(|(_, u)| u.to_string()),
            });
        });

        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetFocus(edit1);
        run_modal_loop(hwnd);

        let _ = DestroyWindow(hwnd);
        cleanup_gdi(font, font_bold, bg_brush, surface_brush);

        DLG_STATE.with(|c| {
            c.borrow_mut()
                .take()
                .filter(|s| s.accepted)
                .map(|s| (s.val1, s.val2))
        })
    }
}

unsafe fn register_dialog_class(
    hinstance: windows::Win32::Foundation::HMODULE,
    class_name: PCWSTR,
) {
    let wc = WNDCLASSW {
        lpfnWndProc: Some(dlg_proc),
        hInstance: hinstance.into(),
        hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
        lpszClassName: class_name,
        ..Default::default()
    };
    let _ = RegisterClassW(&wc);
}

unsafe fn apply_dwm_theme(hwnd: HWND, palette: ThemePalette) {
    let dark: i32 = if palette.is_dark { 1 } else { 0 };
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_USE_IMMERSIVE_DARK_MODE,
        &dark as *const i32 as *const _,
        std::mem::size_of::<i32>() as u32,
    );
    let corner = DWMWCP_ROUND;
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_WINDOW_CORNER_PREFERENCE,
        &corner as *const _ as *const _,
        std::mem::size_of_val(&corner) as u32,
    );
}

unsafe fn center_pos(width: i32, height: i32) -> (i32, i32) {
    let sx = GetSystemMetrics(SM_CXSCREEN);
    let sy = GetSystemMetrics(SM_CYSCREEN);
    ((sx - width) / 2, (sy - height) / 2)
}

unsafe fn run_modal_loop(hwnd: HWND) {
    let mut msg = windows::Win32::UI::WindowsAndMessaging::MSG::default();
    while DLG_STATE.with(|c| c.borrow().as_ref().map(|s| !s.done).unwrap_or(false)) {
        if !GetMessageW(&mut msg, None, 0, 0).as_bool() {
            break;
        }
        if msg.message == WM_KEYDOWN {
            let vk = msg.wParam.0 as u32;
            if vk == 0x0D {
                let _ = SendMessageW(hwnd, WM_COMMAND, WPARAM(ID_OK), LPARAM(0));
                continue;
            } else if vk == 0x1B {
                let _ = SendMessageW(hwnd, WM_COMMAND, WPARAM(ID_CANCEL), LPARAM(0));
                continue;
            }
        }
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
}

unsafe fn cleanup_gdi(font: HFONT, font_bold: HFONT, bg_brush: HBRUSH, surface_brush: HBRUSH) {
    if !font.0.is_null() {
        let _ = DeleteObject(font);
    }
    if !font_bold.0.is_null() {
        let _ = DeleteObject(font_bold);
    }
    if !bg_brush.0.is_null() {
        let _ = DeleteObject(bg_brush);
    }
    if !surface_brush.0.is_null() {
        let _ = DeleteObject(surface_brush);
    }
}

unsafe extern "system" fn dlg_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => {
            let hdc = windows::Win32::Graphics::Gdi::HDC(wparam.0 as *mut _);
            let mut rc = RECT::default();
            let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut rc);
            DLG_STATE.with(|c| {
                if let Some(st) = c.borrow().as_ref() {
                    let _ = FillRect(hdc, &rc, st.bg_brush);
                    let accent_rc = RECT {
                        left: 0,
                        top: 0,
                        right: rc.right,
                        bottom: 4,
                    };
                    let ab = CreateSolidBrush(COLORREF(ThemePalette::colorref(st.palette.accent)));
                    let _ = FillRect(hdc, &accent_rc, ab);
                    let _ = DeleteObject(ab);
                }
            });
            LRESULT(1)
        }
        WM_CTLCOLORSTATIC => {
            let hdc = windows::Win32::Graphics::Gdi::HDC(wparam.0 as *mut _);
            let mut out = LRESULT(0);
            DLG_STATE.with(|c| {
                if let Some(st) = c.borrow().as_ref() {
                    SetTextColor(hdc, COLORREF(ThemePalette::colorref(st.palette.text)));
                    SetBkColor(hdc, COLORREF(ThemePalette::colorref(st.palette.bg)));
                    out = LRESULT(st.bg_brush.0 as isize);
                }
            });
            out
        }
        WM_CTLCOLOREDIT => {
            let hdc = windows::Win32::Graphics::Gdi::HDC(wparam.0 as *mut _);
            let mut out = LRESULT(0);
            DLG_STATE.with(|c| {
                if let Some(st) = c.borrow().as_ref() {
                    SetTextColor(hdc, COLORREF(ThemePalette::colorref(st.palette.text)));
                    SetBkColor(hdc, COLORREF(ThemePalette::colorref(st.palette.surface)));
                    out = LRESULT(st.surface_brush.0 as isize);
                }
            });
            out
        }
        WM_DRAWITEM => {
            let dis = &*(lparam.0 as *const DRAWITEMSTRUCT);
            let id = dis.CtlID as usize;
            DLG_STATE.with(|c| {
                if let Some(st) = c.borrow().as_ref() {
                    let pal = st.palette;
                    let pressed = (dis.itemState.0 & ODS_SELECTED.0) != 0;
                    let is_primary = id == ID_OK;
                    let fill_rgb = if is_primary {
                        if pressed {
                            pal.accent_hover
                        } else {
                            pal.accent
                        }
                    } else if pressed {
                        pal.hover
                    } else {
                        pal.surface
                    };
                    let border_rgb = if is_primary { pal.accent } else { pal.border };
                    let text_rgb = if is_primary {
                        pal.accent_text
                    } else {
                        pal.text
                    };

                    let _ = FillRect(dis.hDC, &dis.rcItem, st.bg_brush);
                    let brush = CreateSolidBrush(COLORREF(ThemePalette::colorref(fill_rgb)));
                    let pen = CreatePen(PS_SOLID, 1, COLORREF(ThemePalette::colorref(border_rgb)));
                    let old_b = SelectObject(dis.hDC, brush);
                    let old_p = SelectObject(dis.hDC, pen);
                    let _ = RoundRect(
                        dis.hDC,
                        dis.rcItem.left,
                        dis.rcItem.top,
                        dis.rcItem.right,
                        dis.rcItem.bottom,
                        10,
                        10,
                    );
                    SelectObject(dis.hDC, old_b);
                    SelectObject(dis.hDC, old_p);
                    let _ = DeleteObject(brush);
                    let _ = DeleteObject(pen);

                    let mut text_buf = [0u16; 128];
                    let len = GetWindowTextW(dis.hwndItem, &mut text_buf);
                    SetBkMode(dis.hDC, TRANSPARENT);
                    SetTextColor(dis.hDC, COLORREF(ThemePalette::colorref(text_rgb)));
                    let mut trc = dis.rcItem;
                    let _ = DrawTextW(
                        dis.hDC,
                        &mut text_buf[..len as usize],
                        &mut trc,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                    );
                }
            });
            LRESULT(1)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as usize;
            if id == ID_OK {
                DLG_STATE.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        if let Some(e1) = st.edit1 {
                            st.val1 = read_edit_text(e1);
                        }
                        if let Some(e2) = st.edit2 {
                            st.val2 = read_edit_text(e2);
                        }
                        st.accepted = true;
                        st.done = true;
                    }
                });
                return LRESULT(0);
            } else if id == ID_CANCEL {
                DLG_STATE.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        st.accepted = false;
                        st.done = true;
                    }
                });
                return LRESULT(0);
            } else if id == ID_EXTRA_LINK {
                let url_opt = DLG_STATE.with(|c| c.borrow().as_ref().and_then(|s| s.extra_url.clone()));
                if let Some(url) = url_opt {
                    let url_w = to_wide(&url);
                    ShellExecuteW(
                        hwnd,
                        w!("open"),
                        PCWSTR(url_w.as_ptr()),
                        PCWSTR::null(),
                        PCWSTR::null(),
                        SW_SHOWNORMAL,
                    );
                }
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CLOSE => {
            DLG_STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.accepted = false;
                    st.done = true;
                }
            });
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn read_edit_text(hwnd: HWND) -> String {
    let mut buf = [0u16; 1024];
    let len = GetWindowTextW(hwnd, &mut buf);
    if len > 0 {
        String::from_utf16_lossy(&buf[..len as usize])
    } else {
        String::new()
    }
}

unsafe fn create_ui_font(height: i32, bold: bool) -> HFONT {
    CreateFontW(
        -height,
        0,
        0,
        0,
        if bold {
            FW_SEMIBOLD.0 as i32
        } else {
            FW_NORMAL.0 as i32
        },
        0,
        0,
        0,
        DEFAULT_CHARSET.0 as u32,
        OUT_DEFAULT_PRECIS.0 as u32,
        CLIP_DEFAULT_PRECIS.0 as u32,
        DEFAULT_QUALITY.0 as u32,
        (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
        w!("Segoe UI"),
    )
}

unsafe fn apply_font(hwnd: HWND, font: HFONT) {
    if !font.0.is_null() {
        let _ = SendMessageW(hwnd, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_minutes_and_mmss_durations() {
        assert_eq!(parse_duration_seconds("10"), Some(600.0));
        assert_eq!(parse_duration_seconds("1.5"), Some(90.0));
        assert_eq!(parse_duration_seconds("02:30"), Some(150.0));
        assert_eq!(parse_duration_seconds(""), None);
        assert_eq!(parse_duration_seconds("-5"), None);
    }
}
