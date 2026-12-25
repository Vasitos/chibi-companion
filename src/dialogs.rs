//! Clean native Win32 modal input dialogs for customizing Pomodoro & Countdown Timer durations.

use std::cell::RefCell;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateFontW, DeleteObject, GetSysColorBrush, COLOR_BTNFACE, DEFAULT_CHARSET, DEFAULT_PITCH,
    DEFAULT_QUALITY, FF_DONTCARE, FW_NORMAL, FW_SEMIBOLD, HFONT, OUT_DEFAULT_PRECIS,
    CLIP_DEFAULT_PRECIS,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetSystemMetrics, GetWindowTextW, LoadCursorW, MessageBoxW, RegisterClassW, SendMessageW,
    ShowWindow, TranslateMessage, BS_DEFPUSHBUTTON, BS_PUSHBUTTON, ES_AUTOHSCROLL, HMENU,
    IDC_ARROW, MB_ICONINFORMATION, MB_OK, SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, WM_CLOSE, WM_COMMAND,
    WM_SETFONT, WNDCLASSW, WS_BORDER, WS_CAPTION, WS_CHILD, WS_EX_DLGMODALFRAME, WS_EX_TOPMOST,
    WS_POPUP, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
};

const ID_OK: usize = 1;
const ID_CANCEL: usize = 2;
const ID_EDIT1: usize = 101;
const ID_EDIT2: usize = 102;

struct DialogResultState {
    done: bool,
    accepted: bool,
    edit1: HWND,
    edit2: Option<HWND>,
    val1: String,
    val2: String,
}

thread_local! {
    static DLG_STATE: RefCell<Option<DialogResultState>> = const { RefCell::new(None) };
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

pub fn prompt_pomodoro_times(
    owner: HWND,
    current_focus_min: u32,
    current_break_min: u32,
) -> Option<(u32, u32)> {
    let (s1, s2) = run_two_field_dialog(
        owner,
        "Personalizar Pomodoro",
        "Enfoque (minutos):",
        &current_focus_min.to_string(),
        Some(("Descanso (minutos):", &current_break_min.to_string())),
    )?;
    let focus = s1.trim().parse::<u32>().ok()?.clamp(1, 180);
    let brk = s2.trim().parse::<u32>().ok()?.clamp(1, 60);
    Some((focus, brk))
}

pub fn prompt_countdown_seconds(owner: HWND, current_mins: u32) -> Option<f32> {
    let (s1, _) = run_two_field_dialog(
        owner,
        "Temporizador personalizado",
        "Duración (minutos o MM:SS, ej. 10 o 02:30):",
        &current_mins.to_string(),
        None,
    )?;
    parse_duration_seconds(&s1)
}

pub fn prompt_calendar_url(owner: HWND, current: &str) -> Option<String> {
    let (s1, _) = run_two_field_dialog(
        owner,
        "Agregar calendario (.ics)",
        "URL HTTPS .ics (Google, Outlook, iCloud, Nextcloud):",
        current,
        None,
    )?;
    let trimmed = s1.trim().to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

pub fn prompt_important_date(owner: HWND) -> Option<(String, String)> {
    let (date, title) = run_two_field_dialog(
        owner,
        "Agregar fecha importante",
        "Fecha (AAAA-MM-DD o MM-DD para anual):",
        "12-25",
        Some(("Título del recordatorio:", "")),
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
    current_nick: &str,
    default_code: &str,
) -> Option<(String, String)> {
    let (nick, code) = run_two_field_dialog(
        owner,
        "Chibi Link (Conexión E2EE segura)",
        "Tu apodo visible para tu amigo:",
        current_nick,
        Some(("Código secreto compartido (copia con Ctrl+C):", default_code)),
    )?;
    let n = nick.trim().to_string();
    let c = code.trim().to_string();
    if c.is_empty() {
        None
    } else {
        Some((if n.is_empty() { "Mi Chibi".to_string() } else { n }, c))
    }
}

pub fn prompt_chibi_message(owner: HWND, peer_label: &str) -> Option<String> {
    let prompt = format!("Mensaje cifrado para {peer_label} (máx. 160 caracteres):");
    let (msg, _) = run_two_field_dialog(owner, "Enviar mensaje por Chibi", &prompt, "", None)?;
    let clean = msg.trim().to_string();
    if clean.is_empty() {
        None
    } else {
        Some(clean)
    }
}

pub fn show_info_dialog(owner: HWND, title: &str, body: &str) {
    unsafe {
        let title_w = to_wide(title);
        let body_w = to_wide(body);
        let _ = MessageBoxW(
            owner,
            PCWSTR(body_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            MB_OK | MB_ICONINFORMATION,
        );
    }
}

fn run_two_field_dialog(
    owner: HWND,
    title: &str,
    label1: &str,
    default1: &str,
    field2: Option<(&str, &str)>,
) -> Option<(String, String)> {
    unsafe {
        let hinstance = GetModuleHandleW(None).ok()?;
        let class_name = w!("ChibiCustomInputDlg");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(dlg_proc),
            hInstance: hinstance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: GetSysColorBrush(COLOR_BTNFACE),
            lpszClassName: class_name,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let width = 420;
        let height = if field2.is_some() { 216 } else { 158 };
        let sx = GetSystemMetrics(SM_CXSCREEN);
        let sy = GetSystemMetrics(SM_CYSCREEN);
        let x = (sx - width) / 2;
        let y = (sy - height) / 2;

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

        let font = create_ui_font(17, false);
        let font_bold = create_ui_font(17, true);

        let l1_w = to_wide(label1);
        let lbl1 = CreateWindowExW(
            Default::default(),
            w!("STATIC"),
            PCWSTR(l1_w.as_ptr()),
            WS_CHILD | WS_VISIBLE,
            18,
            16,
            376,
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
            WS_CHILD | WS_VISIBLE | WS_BORDER | WS_TABSTOP | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            18,
            40,
            372,
            26,
            hwnd,
            HMENU(ID_EDIT1 as *mut _),
            hinstance,
            None,
        )
        .ok()?;
        apply_font(edit1, font);

        let mut edit2_opt = None;
        let btn_y;
        if let Some((label2, default2)) = field2 {
            let l2_w = to_wide(label2);
            let lbl2 = CreateWindowExW(
                Default::default(),
                w!("STATIC"),
                PCWSTR(l2_w.as_ptr()),
                WS_CHILD | WS_VISIBLE,
                18,
                76,
                376,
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
                WS_CHILD | WS_VISIBLE | WS_BORDER | WS_TABSTOP | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(ES_AUTOHSCROLL as u32),
                18,
                100,
                372,
                26,
                hwnd,
                HMENU(ID_EDIT2 as *mut _),
                hinstance,
                None,
            )
            .ok()?;
            apply_font(e2, font);
            edit2_opt = Some(e2);
            btn_y = 140;
        } else {
            btn_y = 82;
        }

        let btn_ok = CreateWindowExW(
            Default::default(),
            w!("BUTTON"),
            w!("Aceptar"),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(BS_DEFPUSHBUTTON as u32),
            202,
            btn_y,
            90,
            28,
            hwnd,
            HMENU(ID_OK as *mut _),
            hinstance,
            None,
        )
        .ok()?;
        apply_font(btn_ok, font_bold);

        let btn_cancel = CreateWindowExW(
            Default::default(),
            w!("BUTTON"),
            w!("Cancelar"),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(BS_PUSHBUTTON as u32),
            300,
            btn_y,
            90,
            28,
            hwnd,
            HMENU(ID_CANCEL as *mut _),
            hinstance,
            None,
        )
        .ok()?;
        apply_font(btn_cancel, font);

        DLG_STATE.with(|c| {
            *c.borrow_mut() = Some(DialogResultState {
                done: false,
                accepted: false,
                edit1,
                edit2: edit2_opt,
                val1: String::new(),
                val2: String::new(),
            });
        });

        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetFocus(edit1);

        let mut msg = windows::Win32::UI::WindowsAndMessaging::MSG::default();
        while DLG_STATE.with(|c| c.borrow().as_ref().map(|s| !s.done).unwrap_or(false)) {
            if !GetMessageW(&mut msg, None, 0, 0).as_bool() {
                break;
            }
            // Support Enter to submit & Esc to cancel cleanly
            if msg.message == windows::Win32::UI::WindowsAndMessaging::WM_KEYDOWN {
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

        let _ = DestroyWindow(hwnd);
        if !font.0.is_null() {
            let _ = DeleteObject(font);
        }
        if !font_bold.0.is_null() {
            let _ = DeleteObject(font_bold);
        }
        let _ = RECT::default();

        DLG_STATE.with(|c| {
            c.borrow_mut()
                .take()
                .filter(|s| s.accepted)
                .map(|s| (s.val1, s.val2))
        })
    }
}

unsafe extern "system" fn dlg_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as usize;
            if id == ID_OK {
                DLG_STATE.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        st.val1 = read_edit_text(st.edit1);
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
        if bold { FW_SEMIBOLD.0 as i32 } else { FW_NORMAL.0 as i32 },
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
