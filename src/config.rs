use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// Presence of this file next to the executable activates self-contained Portable mode:
/// settings, runtime locks, and characters live in `<exe_dir>/data/` and `<exe_dir>/characters/`.
pub const PORTABLE_MARKER: &str = "portable.marker";

pub fn is_portable_dir(dir: &Path) -> bool {
    dir.join(PORTABLE_MARKER).is_file()
}

/// True when the executable sits next to `portable.marker` OR its filename contains `"portable"`
/// (e.g. `ChibiCompanion-Portable-v3.13.0-windows-x86_64.exe`), so single-file portable `.exe`
/// builds work out-of-the-box without needing a ZIP or marker file.
pub fn is_portable_exe(exe: &Path) -> bool {
    let by_name = exe
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.to_ascii_lowercase().contains("portable"))
        .unwrap_or(false);
    by_name || exe.parent().map(is_portable_dir).unwrap_or(false)
}

pub fn is_portable_mode() -> bool {
    std::env::current_exe()
        .ok()
        .map(|exe| is_portable_exe(&exe))
        .unwrap_or(false)
}

use crate::calendar::CustomImportantDate;
use crate::character::{CharacterManifest, PersonalityTraits};
use crate::chibi_link::LinkConfig;
use crate::i18n::{tr, trf, Language};
use crate::llm::LlmConfig;
use crate::sound::AlarmSoundPreset;
use crate::theme::ThemeId;
use crate::weather::WeatherConfig;
use crate::wellness::WellnessConfig;

/// Directory where user data (`settings.json`, `themes/`, `sound_packs/`) lives.
pub fn data_dir() -> PathBuf {
    Settings::settings_path()
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PerformancePreset {
    UltraEco,
    Optimized,
    Eco,
    #[default]
    Balanced,
    Smooth,
    Custom,
}

/// User-tunable resource limits. Out-of-range values from a hand-edited
/// `settings.json` are clamped by the accessors below.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PerformanceConfig {
    pub preset: PerformancePreset,
    pub active_fps: u32,
    pub idle_fps: u32,
    pub sleep_fps: u32,
    pub max_sprite_px: u32,
    pub sprite_cache_slots: usize,
    pub particles_enabled: bool,
    pub animations_enabled: bool,
    pub activity_poll_ms: u64,
}

impl Default for PerformanceConfig {
    fn default() -> Self {
        Self {
            preset: PerformancePreset::Balanced,
            active_fps: 60,
            idle_fps: 20,
            sleep_fps: 15,
            max_sprite_px: 512,
            sprite_cache_slots: 8,
            particles_enabled: true,
            animations_enabled: true,
            activity_poll_ms: 1200,
        }
    }
}

impl PerformanceConfig {
    /// Applies `preset`; `Custom` keeps the current values as its starting point.
    pub fn with_preset(&self, preset: PerformancePreset) -> Self {
        match preset {
            PerformancePreset::Optimized => Self {
                preset,
                max_sprite_px: 224,
                sprite_cache_slots: 4,
                ..Self::default()
            },
            PerformancePreset::UltraEco => Self {
                preset,
                max_sprite_px: 192,
                sprite_cache_slots: 3,
                ..self.with_preset(PerformancePreset::Eco)
            },
            PerformancePreset::Balanced => Self::default(),
            PerformancePreset::Eco => Self {
                preset,
                active_fps: 30,
                idle_fps: 12,
                sleep_fps: 8,
                max_sprite_px: 256,
                sprite_cache_slots: 4,
                particles_enabled: false,
                animations_enabled: false,
                activity_poll_ms: 3000,
            },
            PerformancePreset::Smooth => Self {
                preset,
                active_fps: 60,
                idle_fps: 30,
                sleep_fps: 15,
                max_sprite_px: 512,
                sprite_cache_slots: 12,
                particles_enabled: true,
                animations_enabled: true,
                activity_poll_ms: 800,
            },
            PerformancePreset::Custom => Self {
                preset,
                ..self.clone()
            },
        }
    }

    pub fn frame_ms(fps: u32) -> u32 {
        1000 / fps.clamp(1, 240)
    }

    pub fn cache_slots(&self) -> usize {
        self.sprite_cache_slots.clamp(1, 32)
    }

    pub fn sprite_px_cap(&self) -> u32 {
        self.max_sprite_px.clamp(128, 512)
    }

    pub fn activity_poll(&self) -> Duration {
        Duration::from_millis(self.activity_poll_ms.clamp(250, 60_000))
    }
}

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
            ActionPace::VeryFast => tr("Muy rápido (~3 seg)"),
            ActionPace::Fast => tr("Rápido (~6 seg)"),
            ActionPace::Normal => tr("Normal (~10 seg)"),
            ActionPace::Slow => tr("Tranquilo (~30 seg)"),
            ActionPace::Every1Min => tr("Cada 1 minuto"),
            ActionPace::Every2Min => tr("Cada 2 minutos"),
            ActionPace::Every3Min => tr("Cada 3 minutos"),
            ActionPace::Every5Min => tr("Cada 5 minutos"),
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShortcutConfig {
    pub enabled: bool,
    pub toss_ball: String,
    pub toss_cookie: String,
    pub next_character: String,
    pub dance: String,
    pub toggle_pomodoro: String,
    pub open_studio: String,
}

impl Default for ShortcutConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            toss_ball: "B".to_string(),
            toss_cookie: "G".to_string(),
            next_character: "N".to_string(),
            dance: "D".to_string(),
            toggle_pomodoro: "P".to_string(),
            open_studio: "O".to_string(),
        }
    }
}

impl ShortcutConfig {
    pub fn normalize_key(raw: &str) -> String {
        raw.trim()
            .chars()
            .find(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_uppercase().to_string())
            .unwrap_or_default()
    }

    pub fn matches(binding: &str, pressed: char) -> bool {
        let norm = Self::normalize_key(binding);
        !norm.is_empty() && norm.eq_ignore_ascii_case(&pressed.to_string())
    }
}

/// Controls where the chibi (and local/linked peer chibis) are allowed to walk, run, and hop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MovementMode {
    /// Walks and hops freely across all connected monitors (default).
    #[default]
    MultiMonitor,
    /// Stays on one specific monitor selected by `movement_monitor_index`.
    SingleMonitor,
    /// Confined to an invisible user-defined screen rectangle (`movement_zone`).
    CustomZone,
    /// Stays in place without autonomous walking or running.
    Stationary,
}

/// Snapshot of a connected desktop display's usable work area.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DesktopMonitor {
    pub index: usize,
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub is_primary: bool,
}

impl DesktopMonitor {
    pub fn width(self) -> i32 {
        (self.right - self.left).max(0)
    }

    pub fn height(self) -> i32 {
        (self.bottom - self.top).max(0)
    }

    pub fn tuple(self) -> (i32, i32, i32, i32) {
        (self.left, self.top, self.right, self.bottom)
    }
}

/// Returns true on Windows when the taskbar is set to Auto-Hide (`ABS_AUTOHIDE`).
#[cfg(target_os = "windows")]
pub fn is_taskbar_autohide() -> bool {
    use windows::Win32::UI::Shell::{SHAppBarMessage, ABM_GETSTATE, ABS_AUTOHIDE, APPBARDATA};
    let mut abd = APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        ..Default::default()
    };
    let state = unsafe { SHAppBarMessage(ABM_GETSTATE, &mut abd) };
    (state & (ABS_AUTOHIDE as usize)) != 0
}

#[cfg(not(target_os = "windows"))]
pub fn is_taskbar_autohide() -> bool {
    false
}

/// Enumerates connected desktop monitors (Primary first, then left-to-right).
/// Automatically reserves a subtle 6px lift when Windows auto-hide taskbar is enabled so
/// hovering the screen bottom still summons the taskbar cleanly without hiding the chibi.
#[cfg(target_os = "windows")]
pub fn enumerate_desktop_monitors() -> Vec<DesktopMonitor> {
    use windows::Win32::Foundation::{BOOL, LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
    };
    const MONITORINFOF_PRIMARY_FLAG: u32 = 1;

    struct RawMon {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
        is_primary: bool,
        auto_hide_lift: bool,
    }

    unsafe extern "system" fn cb(
        hmon: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        let out = &mut *(lparam.0 as *mut Vec<RawMon>);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            let r = mi.rcWork;
            let full = mi.rcMonitor;
            let is_primary = (mi.dwFlags & MONITORINFOF_PRIMARY_FLAG) != 0;
            out.push(RawMon {
                left: r.left,
                top: r.top,
                right: r.right,
                bottom: r.bottom,
                is_primary,
                auto_hide_lift: r.bottom == full.bottom,
            });
        }
        BOOL(1)
    }

    let autohide = is_taskbar_autohide();
    let mut raw: Vec<RawMon> = Vec::with_capacity(4);
    unsafe {
        let _ = EnumDisplayMonitors(
            HDC(std::ptr::null_mut()),
            None,
            Some(cb),
            LPARAM(&mut raw as *mut Vec<RawMon> as isize),
        );
    }
    raw.sort_by_key(|m| (!m.is_primary, m.left, m.top));
    raw.into_iter()
        .enumerate()
        .map(|(index, m)| DesktopMonitor {
            index,
            left: m.left,
            top: m.top,
            right: m.right,
            bottom: if autohide && m.auto_hide_lift {
                m.bottom - 6
            } else {
                m.bottom
            },
            is_primary: m.is_primary,
        })
        .collect()
}

#[cfg(not(target_os = "windows"))]
pub fn enumerate_desktop_monitors() -> Vec<DesktopMonitor> {
    Vec::new()
}

/// Opens a lightweight translucent full-desktop overlay across all monitors on Windows so
/// the user can click and drag with the mouse to pick their chibi's invisible movement zone.
/// Press `Esc` or right-click to cancel.
#[cfg(target_os = "windows")]
pub fn pick_screen_zone_interactive() -> Option<MovementZone> {
    use std::cell::RefCell;
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        BeginPaint, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint, FillRect,
        InvalidateRect, SelectObject, SetBkMode, SetTextColor, DT_CENTER, DT_SINGLELINE,
        DT_VCENTER, HBRUSH, PAINTSTRUCT, PS_SOLID, TRANSPARENT,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, VK_ESCAPE};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos,
        GetMessageW, GetSystemMetrics, LoadCursorW, PostQuitMessage, RegisterClassW,
        SetForegroundWindow, SetLayeredWindowAttributes, ShowWindow, TranslateMessage, IDC_CROSS,
        LWA_ALPHA, MSG, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
        SM_YVIRTUALSCREEN, SW_SHOW, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
        WM_PAINT, WM_RBUTTONUP, WNDCLASSW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
        WS_POPUP,
    };

    #[derive(Default)]
    struct OverlayState {
        vx: i32,
        vy: i32,
        dragging: bool,
        start: POINT,
        current: POINT,
        result: Option<MovementZone>,
    }

    thread_local! {
        static OVERLAY: RefCell<OverlayState> = RefCell::new(OverlayState::default());
    }

    unsafe extern "system" fn overlay_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_LBUTTONDOWN => {
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                OVERLAY.with(|s| {
                    let mut st = s.borrow_mut();
                    st.dragging = true;
                    st.start = pt;
                    st.current = pt;
                });
                let _ = SetCapture(hwnd);
                let _ = InvalidateRect(hwnd, None, false);
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let active = OVERLAY.with(|s| s.borrow().dragging);
                if active {
                    let mut pt = POINT::default();
                    let _ = GetCursorPos(&mut pt);
                    OVERLAY.with(|s| {
                        s.borrow_mut().current = pt;
                    });
                    let _ = InvalidateRect(hwnd, None, false);
                }
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let _ = ReleaseCapture();
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                let done = OVERLAY.with(|s| {
                    let mut st = s.borrow_mut();
                    if !st.dragging {
                        return false;
                    }
                    st.dragging = false;
                    st.current = pt;
                    let left = st.start.x.min(st.current.x);
                    let right = st.start.x.max(st.current.x);
                    let top = st.start.y.min(st.current.y);
                    let bottom = st.start.y.max(st.current.y);
                    if right - left >= 24 && bottom - top >= 24 {
                        st.result = Some(MovementZone {
                            left,
                            top,
                            right,
                            bottom,
                        });
                    }
                    true
                });
                if done {
                    let _ = DestroyWindow(hwnd);
                    PostQuitMessage(0);
                }
                LRESULT(0)
            }
            WM_RBUTTONUP => {
                let _ = ReleaseCapture();
                let _ = DestroyWindow(hwnd);
                PostQuitMessage(0);
                LRESULT(0)
            }
            WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 => {
                let _ = ReleaseCapture();
                let _ = DestroyWindow(hwnd);
                PostQuitMessage(0);
                LRESULT(0)
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                let bg_brush = CreateSolidBrush(COLORREF(0x001E1612));
                FillRect(hdc, &ps.rcPaint, bg_brush);
                let _ = DeleteObject(bg_brush);

                let (vx, vy, dragging, start, cur) = OVERLAY.with(|s| {
                    let st = s.borrow();
                    (st.vx, st.vy, st.dragging, st.start, st.current)
                });

                let _ = SetBkMode(hdc, TRANSPARENT);
                let _ = SetTextColor(hdc, COLORREF(0x00F5F0FF));
                let mut hint_rc = RECT {
                    left: 0,
                    top: 32,
                    right: ps.rcPaint.right,
                    bottom: 84,
                };
                let hint: Vec<u16> = tr("Arrastra con el mouse para elegir la zona invisible del chibi · Esc o clic derecho para cancelar")
                    .encode_utf16()
                    .collect();
                let mut hint_buf = hint;
                let _ = DrawTextW(
                    hdc,
                    &mut hint_buf,
                    &mut hint_rc,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );

                if dragging {
                    let l = start.x.min(cur.x) - vx;
                    let r = start.x.max(cur.x) - vx;
                    let t = start.y.min(cur.y) - vy;
                    let b = start.y.max(cur.y) - vy;
                    let sel_rc = RECT {
                        left: l,
                        top: t,
                        right: r,
                        bottom: b,
                    };
                    let fill_brush = CreateSolidBrush(COLORREF(0x00669CE6));
                    FillRect(hdc, &sel_rc, fill_brush);
                    let _ = DeleteObject(fill_brush);

                    let border_pen = CreatePen(PS_SOLID, 3, COLORREF(0x006EE6FF));
                    let old_pen = SelectObject(hdc, border_pen);
                    let hollow: HBRUSH = HBRUSH(std::ptr::null_mut());
                    let old_brush = SelectObject(hdc, hollow);
                    let _ = windows::Win32::Graphics::Gdi::Rectangle(hdc, l, t, r, b);
                    SelectObject(hdc, old_brush);
                    SelectObject(hdc, old_pen);
                    let _ = DeleteObject(border_pen);

                    let mut dim_rc = sel_rc;
                    let mut dim_text: Vec<u16> = format!("{} × {} px", (r - l).max(0), (b - t).max(0))
                        .encode_utf16()
                        .collect();
                    let _ = SetTextColor(hdc, COLORREF(0x00FFFFFF));
                    let _ = DrawTextW(
                        hdc,
                        &mut dim_text,
                        &mut dim_rc,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                    );
                }

                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    unsafe {
        let hinst = GetModuleHandleW(None).ok()?;
        let class_name: PCWSTR = w!("ChibiZonePickerOverlay");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(overlay_proc),
            hInstance: hinst.into(),
            hCursor: LoadCursorW(None, IDC_CROSS).unwrap_or_default(),
            lpszClassName: class_name,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(640);
        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(480);

        OVERLAY.with(|s| {
            *s.borrow_mut() = OverlayState {
                vx,
                vy,
                dragging: false,
                start: POINT::default(),
                current: POINT::default(),
                result: None,
            };
        });

        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
            class_name,
            w!("Chibi Zone Selector"),
            WS_POPUP,
            vx,
            vy,
            vw,
            vh,
            None,
            None,
            hinst,
            None,
        )
        .ok()?;
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 125, LWA_ALPHA);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        OVERLAY.with(|s| s.borrow().result)
    }
}

#[cfg(not(target_os = "windows"))]
pub fn pick_screen_zone_interactive() -> Option<MovementZone> {
    None
}

/// Invisible user-defined screen rectangle (in desktop pixels) for `MovementMode::CustomZone`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MovementZone {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Default for MovementZone {
    fn default() -> Self {
        Self {
            left: 960,
            top: 360,
            right: 1900,
            bottom: 1040,
        }
    }
}

/// Resolves the effective desktop movement bounds `(left, top, right, bottom)` for the active
/// `MovementMode`. Guarantees a minimum 320x240 box and clamps custom zones inside available
/// monitors so neither your chibi nor linked friend chibis can ever be trapped off-screen.
pub fn resolve_movement_bounds(
    mode: MovementMode,
    monitor_index: usize,
    zone: MovementZone,
    current: (i32, i32, i32, i32),
    all_monitors: &[(i32, i32, i32, i32)],
    center_x: i32,
) -> (i32, i32, i32, i32) {
    match mode {
        MovementMode::Stationary => current,
        MovementMode::SingleMonitor => {
            if let Some(&picked) = all_monitors.get(monitor_index) {
                picked
            } else if let Some(&first) = all_monitors.first() {
                first
            } else {
                current
            }
        }
        MovementMode::MultiMonitor => {
            if all_monitors.len() <= 1 {
                return current;
            }
            let min_l = all_monitors.iter().map(|m| m.0).min().unwrap_or(current.0);
            let max_r = all_monitors.iter().map(|m| m.2).max().unwrap_or(current.2);
            let active_mon = all_monitors
                .iter()
                .copied()
                .find(|m| center_x >= m.0 && center_x <= m.2)
                .unwrap_or(current);
            (min_l, active_mon.1, max_r, active_mon.3)
        }
        MovementMode::CustomZone => {
            let (bound_l, bound_t, bound_r, bound_b) = if all_monitors.is_empty() {
                current
            } else {
                (
                    all_monitors.iter().map(|m| m.0).min().unwrap_or(current.0),
                    all_monitors.iter().map(|m| m.1).min().unwrap_or(current.1),
                    all_monitors.iter().map(|m| m.2).max().unwrap_or(current.2),
                    all_monitors.iter().map(|m| m.3).max().unwrap_or(current.3),
                )
            };
            let mut l = zone.left.min(zone.right).clamp(bound_l, bound_r);
            let mut r = zone.left.max(zone.right).clamp(bound_l, bound_r);
            let mut t = zone.top.min(zone.bottom).clamp(bound_t, bound_b);
            let mut b = zone.top.max(zone.bottom).clamp(bound_t, bound_b);
            const MIN_W: i32 = 320;
            const MIN_H: i32 = 240;
            if r - l < MIN_W {
                r = (l + MIN_W).min(bound_r);
                l = (r - MIN_W).max(bound_l);
            }
            if b - t < MIN_H {
                b = (t + MIN_H).min(bound_b);
                t = (b - MIN_H).max(bound_t);
            }
            (l, t, r, b)
        }
    }
}

/// Maximum simultaneous extra local chibis on screen alongside the Primary Chibi.
pub const MAX_EXTRA_CHIBIS: usize = 4;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub active_character: String,
    /// Additional local characters shown on screen simultaneously (Multi-Chibi).
    /// `active_character` always remains the Primary Chibi (used for Chibi Link online).
    pub extra_characters: Vec<String>,
    pub theme: ThemeId,
    /// When enabled, uses the active character's specialized `[theme]` palette if declared.
    pub use_character_theme: bool,
    pub size: i32,
    pub auto_move: bool,
    pub movement_mode: MovementMode,
    /// Selected monitor index (0 = Primary) when `movement_mode == MovementMode::SingleMonitor`.
    pub movement_monitor_index: usize,
    pub movement_zone: MovementZone,
    pub action_pace: ActionPace,
    pub always_on_top: bool,
    pub gravity: bool,
    pub show_bubbles: bool,
    /// User-configurable reading-duration multiplier for speech bubbles & notifications (0.5..=3.0).
    pub bubble_duration_scale: f32,
    pub auto_music: bool,
    pub auto_activity: bool,
    pub pomodoro_focus_mins: u32,
    pub pomodoro_break_mins: u32,
    pub timer_mins: u32,
    pub pomodoro_dnd: bool,
    pub alarm_sound: AlarmSoundPreset,
    pub custom_alarm_path: String,
    pub alarm_volume: u8,
    /// Lets characters with a `[voice]` make their own sounds when they speak.
    pub character_voice: bool,
    pub calendar_enabled: bool,
    pub calendar_ics_urls: Vec<String>,
    pub calendar_custom_dates: Vec<CustomImportantDate>,
    pub chibi_link: LinkConfig,
    /// Optional local or commercial OpenAI-compatible LLM integration (off by default).
    pub llm: LlmConfig,
    pub performance: PerformanceConfig,
    /// Saved under a new name: it used to be off by default, and that old value is not a
    /// choice the user made.
    #[serde(rename = "free_memory_on_minimize")]
    pub release_studio_on_minimize: bool,
    pub auto_check_updates: bool,
    /// Applied the next time the app starts. Needs `auto_check_updates`.
    pub auto_install_updates: bool,
    /// Checked together with the app. Needs `auto_check_updates`.
    pub auto_update_characters: bool,
    /// Characters the user took back to an older version: they stay there until updated by hand.
    pub held_characters: Vec<String>,
    pub update_check_hours: u32,
    pub dismissed_update_version: String,
    pub language: Language,
    /// Version whose What's New the user has already seen.
    pub last_seen_version: String,
    /// Selected visual skin per character (`char_id -> skin_id`). Missing/empty = default skin.
    pub active_skins: HashMap<String, String>,
    /// User-added Mihon-style extension catalog URLs or local `.json` manifest paths.
    pub extension_repos: Vec<String>,
    /// Optional active standalone theme pack ID (`.chibitheme`). Overrides character theme when set.
    pub active_theme_pack: Option<String>,
    /// Optional active standalone sound pack ID (`.chibisound`).
    pub active_sound_pack: Option<String>,
    /// Optional wellness & active break reminders extension.
    pub wellness: WellnessConfig,
    /// Optional desktop weather & air-quality alerts extension.
    pub weather: WeatherConfig,
    /// Enable desktop mini-interactions / tossable toys (ball, cookie).
    pub toys_enabled: bool,
    /// Active `.chibiext` plugin IDs (Microkernel Extension Host).
    pub enabled_plugins: Vec<String>,
    /// Public Chess.com username for read-only Daily Game turn alerts & puzzle/stats (Chess extension).
    pub chess_com_username: String,
    /// Alert via chibi bubble when it becomes your turn in a Chess.com Daily game.
    pub chess_turn_alerts: bool,
    /// Personal best clear times (seconds) per Minesweeper difficulty (`beginner`, `intermediate`, `expert`).
    pub minesweeper_best_secs: HashMap<String, u32>,
    /// Optional per-character personality trait overrides (`char_id -> PersonalityTraits`).
    pub personality_overrides: HashMap<String, PersonalityTraits>,
    /// User's birthday as `(month, day)` for `on_birthday` plugin rules. Never leaves this PC.
    pub birthday: Option<(u32, u32)>,
    /// User-configurable single-key shortcuts when the companion window has focus.
    pub shortcuts: ShortcutConfig,
    /// Whether the user has completed or dismissed the welcome nickname prompt for Chibi Peer.
    pub onboarding_done: bool,
    /// Whether the user has completed or skipped the interactive Studio tour.
    pub tour_done: bool,
    /// Launch the lightweight companion automatically when the OS starts (enabled by default).
    pub start_with_os: bool,
    /// Tracks whether the default autostart setting has been applied once to the OS.
    pub autostart_initialized: bool,
    /// The included characters this copy never got were added (`restore_included_characters`).
    pub included_characters_restored: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            active_character: "mochi-cat".to_string(),
            extra_characters: Vec::new(),
            theme: ThemeId::Dark,
            use_character_theme: true,
            size: 190,
            auto_move: true,
            movement_mode: MovementMode::MultiMonitor,
            movement_monitor_index: 0,
            movement_zone: MovementZone::default(),
            action_pace: ActionPace::Normal,
            always_on_top: true,
            gravity: true,
            show_bubbles: true,
            bubble_duration_scale: 1.0,
            auto_music: true,
            auto_activity: true,
            pomodoro_focus_mins: 25,
            pomodoro_break_mins: 5,
            timer_mins: 10,
            pomodoro_dnd: true,
            alarm_sound: AlarmSoundPreset::Chime,
            custom_alarm_path: String::new(),
            alarm_volume: 75,
            character_voice: true,
            calendar_enabled: true,
            calendar_ics_urls: Vec::new(),
            calendar_custom_dates: Vec::new(),
            chibi_link: LinkConfig::default(),
            llm: LlmConfig::default(),
            performance: PerformanceConfig::default(),
            release_studio_on_minimize: true,
            auto_check_updates: true,
            auto_install_updates: true,
            auto_update_characters: true,
            held_characters: Vec::new(),
            update_check_hours: 6,
            dismissed_update_version: String::new(),
            language: Language::Auto,
            last_seen_version: String::new(),
            active_skins: HashMap::new(),
            extension_repos: Vec::new(),
            active_theme_pack: None,
            active_sound_pack: None,
            wellness: WellnessConfig::default(),
            weather: WeatherConfig::default(),
            toys_enabled: true,
            enabled_plugins: Vec::new(),
            chess_com_username: String::new(),
            chess_turn_alerts: true,
            minesweeper_best_secs: HashMap::new(),
            personality_overrides: HashMap::new(),
            birthday: None,
            shortcuts: ShortcutConfig::default(),
            onboarding_done: false,
            tour_done: false,
            start_with_os: true,
            autostart_initialized: false,
            included_characters_restored: false,
        }
    }
}

impl Settings {
    pub(crate) fn settings_path_for_exe(exe: &Path) -> Option<PathBuf> {
        let dir = exe.parent()?;
        if is_portable_exe(exe) {
            let data_dir = dir.join("data");
            if fs::create_dir_all(&data_dir).is_ok() {
                return Some(data_dir.join("settings.json"));
            }
        }
        Self::settings_path_for_exe_dir(dir)
    }

    pub(crate) fn settings_path_for_exe_dir(dir: &Path) -> Option<PathBuf> {
        if is_portable_dir(dir) {
            let data_dir = dir.join("data");
            if fs::create_dir_all(&data_dir).is_ok() {
                return Some(data_dir.join("settings.json"));
            }
        }
        let candidate = dir.join("settings.json");
        let probe = dir.join(".chibi_write_probe");
        if fs::write(&probe, b"ok").is_ok() {
            let _ = fs::remove_file(&probe);
            return Some(candidate);
        }
        None
    }

    /// Returns up to `MAX_EXTRA_CHIBIS` deduplicated extra character IDs excluding `active_character`.
    pub fn effective_extra_characters(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for id in &self.extra_characters {
            let trimmed = id.trim();
            if trimmed.is_empty() || trimmed.eq_ignore_ascii_case(&self.active_character) {
                continue;
            }
            if out.iter().any(|x| x.eq_ignore_ascii_case(trimmed)) {
                continue;
            }
            out.push(trimmed.to_string());
            if out.len() >= MAX_EXTRA_CHIBIS {
                break;
            }
        }
        out
    }

    /// Effective reading-duration scale for speech bubbles & notifications (clamped 0.5..=3.0).
    pub fn effective_bubble_duration_scale(&self) -> f32 {
        if self.bubble_duration_scale.is_finite() {
            self.bubble_duration_scale.clamp(0.5, 3.0)
        } else {
            1.0
        }
    }

    /// Computes a comfortable on-screen duration for `text`, scaling by the user's preferred
    /// reading speed and giving longer messages extra reading time automatically.
    pub fn scaled_bubble_duration(&self, base_secs: f32, text: &str) -> f32 {
        let words = text.split_whitespace().count() as f32;
        let reading_floor = if words > 4.0 {
            2.4 + words * 0.38
        } else {
            0.0
        };
        (base_secs.max(reading_floor) * self.effective_bubble_duration_scale()).clamp(1.2, 24.0)
    }

    /// Effective personality traits for `char_id`, favoring user overrides over manifest defaults.
    pub fn effective_personality(
        &self,
        char_id: &str,
        manifest: &CharacterManifest,
    ) -> PersonalityTraits {
        self.personality_overrides
            .get(char_id)
            .copied()
            .unwrap_or(manifest.personality)
            .clamped()
    }

    /// Sets `id` as the Primary Chibi (synced to Chibi Link online) and removes it from extras.
    pub fn set_primary_character(&mut self, id: &str) {
        let trimmed = id.trim();
        if trimmed.is_empty() {
            return;
        }
        self.active_character = trimmed.to_string();
        self.extra_characters
            .retain(|x| !x.eq_ignore_ascii_case(trimmed));
    }

    /// Toggles `id` as an extra on-screen chibi. Returns `Ok(true)` if added, `Ok(false)` if removed.
    pub fn toggle_extra_character(&mut self, id: &str) -> Result<bool, &'static str> {
        let trimmed = id.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case(&self.active_character) {
            return Ok(false);
        }
        if let Some(pos) = self
            .extra_characters
            .iter()
            .position(|x| x.eq_ignore_ascii_case(trimmed))
        {
            self.extra_characters.remove(pos);
            return Ok(false);
        }
        if self.effective_extra_characters().len() >= MAX_EXTRA_CHIBIS {
            return Err(tr("Puedes tener hasta 4 chibis extra a la vez además del principal"));
        }
        self.extra_characters.push(trimmed.to_string());
        Ok(true)
    }

    pub fn settings_path() -> PathBuf {
        if let Ok(exe) = std::env::current_exe() {
            if let Some(path) = Self::settings_path_for_exe(&exe) {
                return path;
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
        Self::load_from(&Self::settings_path()).unwrap_or_default()
    }

    /// Copies every field Chibi Studio owns, except the active character, which the
    /// companion has to load first.
    pub fn adopt_studio_fields(&mut self, fresh: &Settings) {
        self.extra_characters = fresh.extra_characters.clone();
        self.performance = fresh.performance.clone();
        self.release_studio_on_minimize = fresh.release_studio_on_minimize;
        self.theme = fresh.theme;
        self.use_character_theme = fresh.use_character_theme;
        self.size = fresh.size;
        self.auto_move = fresh.auto_move;
        self.movement_mode = fresh.movement_mode;
        self.movement_monitor_index = fresh.movement_monitor_index;
        self.movement_zone = fresh.movement_zone;
        self.always_on_top = fresh.always_on_top;
        self.gravity = fresh.gravity;
        self.show_bubbles = fresh.show_bubbles;
        self.bubble_duration_scale = fresh.bubble_duration_scale;
        self.auto_music = fresh.auto_music;
        self.auto_activity = fresh.auto_activity;
        self.calendar_enabled = fresh.calendar_enabled;
        self.calendar_ics_urls = fresh.calendar_ics_urls.clone();
        self.calendar_custom_dates = fresh.calendar_custom_dates.clone();
        self.llm = fresh.llm.clone();
        self.active_theme_pack = fresh.active_theme_pack.clone();
        self.active_sound_pack = fresh.active_sound_pack.clone();
        self.wellness = fresh.wellness.clone();
        self.weather = fresh.weather.clone();
        self.toys_enabled = fresh.toys_enabled;
        self.enabled_plugins = fresh.enabled_plugins.clone();
        self.chess_com_username = fresh.chess_com_username.clone();
        self.chess_turn_alerts = fresh.chess_turn_alerts;
        self.minesweeper_best_secs = fresh.minesweeper_best_secs.clone();
        self.personality_overrides = fresh.personality_overrides.clone();
        self.birthday = fresh.birthday;
        self.shortcuts = fresh.shortcuts.clone();
        self.action_pace = fresh.action_pace;
        self.alarm_sound = fresh.alarm_sound;
        self.custom_alarm_path = fresh.custom_alarm_path.clone();
        self.alarm_volume = fresh.alarm_volume;
        self.character_voice = fresh.character_voice;
        self.chibi_link = fresh.chibi_link.clone();
        self.auto_check_updates = fresh.auto_check_updates;
        self.auto_install_updates = fresh.auto_install_updates;
        self.auto_update_characters = fresh.auto_update_characters;
        self.held_characters = fresh.held_characters.clone();
        self.update_check_hours = fresh.update_check_hours;
        self.dismissed_update_version = fresh.dismissed_update_version.clone();
        self.language = fresh.language;
        self.last_seen_version = fresh.last_seen_version.clone();
        self.active_skins = fresh.active_skins.clone();
        self.extension_repos = fresh.extension_repos.clone();
        self.onboarding_done = fresh.onboarding_done;
        self.tour_done = fresh.tour_done;
        self.start_with_os = fresh.start_with_os;
        self.autostart_initialized = fresh.autostart_initialized;
        self.included_characters_restored = fresh.included_characters_restored;
    }

    /// True when the chibi is allowed to walk/run autonomously (respects both `auto_move`
    /// and `MovementMode::Stationary`).
    pub fn effective_auto_move(&self) -> bool {
        self.auto_move && self.movement_mode != MovementMode::Stationary
    }

    /// True for new installs or users who just updated and still have the default nickname.
    pub fn needs_nickname_welcome(&self) -> bool {
        if self.onboarding_done {
            return false;
        }
        let nick = self.chibi_link.nickname.trim();
        nick.is_empty() || nick.eq_ignore_ascii_case("Mi Chibi")
    }

    /// `Err` when the file exists but cannot be read, so callers never replace
    /// a user's settings with defaults by accident.
    fn load_from(path: &Path) -> Result<Self, String> {
        match fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn save(&self) {
        let _ = self.save_to(&Self::settings_path());
    }

    fn save_to(&self, path: &Path) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        write_atomic(path, text.as_bytes())
    }

    /// Re-reads `settings.json`, applies `edit` and saves it, so the Studio and the
    /// companion can both change settings without undoing each other's fields.
    pub fn update(edit: impl FnOnce(&mut Settings)) -> Result<Settings, String> {
        Self::update_at(&Self::settings_path(), edit)
    }

    fn update_at(path: &Path, edit: impl FnOnce(&mut Settings)) -> Result<Settings, String> {
        let mut settings =
            Self::load_from(path).map_err(|e| trf("No se pudo leer settings.json: {0}", &[&e]))?;
        edit(&mut settings);
        settings
            .save_to(path)
            .map_err(|e| trf("No se pudo guardar settings.json: {0}", &[&e]))?;
        Ok(settings)
    }
}

/// Writes through a temporary file so readers never see a half-written document.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    // Resolve symlinks first: renaming would otherwise replace the link itself.
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut tmp = target.clone().into_os_string();
    tmp.push(format!(".{}.tmp", std::process::id()));
    fs::write(&tmp, bytes)
        .and_then(|_| fs::rename(&tmp, &target))
        .map_err(|e| {
            let _ = fs::remove_file(&tmp);
            e.to_string()
        })
}

/// Lets a running companion notice changes made by Chibi Studio.
/// shortcut: polls the file time every 2 s, so a companion menu change made within
/// that window can overwrite a Studio change; use IPC if that ever matters.
pub struct SettingsWatcher {
    path: PathBuf,
    modified: Option<SystemTime>,
    next_check: Instant,
}

impl Default for SettingsWatcher {
    fn default() -> Self {
        Self::new(Settings::settings_path())
    }
}

impl SettingsWatcher {
    const INTERVAL: Duration = Duration::from_secs(2);

    fn new(path: PathBuf) -> Self {
        Self {
            modified: file_time(&path),
            path,
            next_check: Instant::now() + Self::INTERVAL,
        }
    }

    /// Returns the new settings when the file changed since the last call.
    pub fn poll(&mut self) -> Option<Settings> {
        let now = Instant::now();
        if now < self.next_check {
            return None;
        }
        self.next_check = now + Self::INTERVAL;
        self.check()
    }

    fn check(&mut self) -> Option<Settings> {
        let modified = file_time(&self.path);
        if modified.is_none() || modified == self.modified {
            return None;
        }
        self.modified = modified;
        Settings::load_from(&self.path).ok()
    }
}

fn file_time(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|m| m.modified()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::ThemeId;

    fn temp_file(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("chibi_cfg_{}_{name}.json", std::process::id()))
    }

    #[test]
    fn old_settings_without_performance_still_load() {
        let cfg: Settings =
            serde_json::from_str(r#"{"active_character":"rias","size":240}"#).unwrap();
        assert_eq!(cfg.active_character, "rias");
        assert_eq!(cfg.performance, PerformanceConfig::default());
        assert!(cfg.release_studio_on_minimize);
        let old: Settings =
            serde_json::from_str(r#"{"release_studio_on_minimize":false}"#).unwrap();
        assert!(old.release_studio_on_minimize);
        assert!(cfg.auto_check_updates && cfg.update_check_hours == 6);
        assert!(cfg.auto_install_updates && cfg.auto_update_characters);
        assert!(cfg.held_characters.is_empty());
        assert_eq!(cfg.language, Language::Auto);
        assert!(cfg.last_seen_version.is_empty());
        let saved = serde_json::to_string(&Settings {
            language: Language::Ja,
            ..cfg
        });
        assert!(saved.unwrap().contains(r#""language":"ja""#));
    }

    #[test]
    fn extra_characters_excludes_primary_dedups_and_caps_at_four() {
        let mut s = Settings {
            active_character: "rias".to_string(),
            extra_characters: vec![
                "rias".to_string(),
                "reizon".to_string(),
                "REIZON".to_string(),
                "amon".to_string(),
                "klein-moretti".to_string(),
                "raiden-mei".to_string(),
                "aina".to_string(),
            ],
            ..Settings::default()
        };
        assert_eq!(
            s.effective_extra_characters(),
            vec!["reizon", "amon", "klein-moretti", "raiden-mei"]
        );
        // Switching primary removes the new primary from extras cleanly
        s.set_primary_character("amon");
        assert_eq!(s.active_character, "amon");
        assert!(!s.extra_characters.iter().any(|id| id.eq_ignore_ascii_case("amon")));
    }

    #[test]
    fn presets_match_the_spec_and_custom_keeps_values() {
        let eco = PerformanceConfig::default().with_preset(PerformancePreset::Eco);
        assert_eq!((eco.active_fps, eco.idle_fps, eco.sleep_fps), (30, 12, 8));
        assert!(!eco.particles_enabled && !eco.animations_enabled);
        let custom = eco.with_preset(PerformancePreset::Custom);
        assert_eq!(custom.preset, PerformancePreset::Custom);
        assert_eq!(custom.active_fps, 30);
        assert_eq!(
            custom.with_preset(PerformancePreset::Balanced),
            PerformanceConfig::default()
        );
    }

    #[test]
    fn out_of_range_values_are_clamped() {
        let cfg = PerformanceConfig {
            max_sprite_px: 0,
            sprite_cache_slots: 0,
            activity_poll_ms: 0,
            ..Default::default()
        };
        assert_eq!(PerformanceConfig::frame_ms(0), 1000);
        assert_eq!(cfg.cache_slots(), 1);
        assert_eq!(cfg.sprite_px_cap(), 128);
        assert_eq!(cfg.activity_poll(), Duration::from_millis(250));
    }

    #[test]
    fn update_keeps_other_fields_and_refuses_broken_files() {
        let path = temp_file("update");
        fs::write(&path, r#"{"size":240}"#).unwrap();
        let s = Settings::update_at(&path, |s| s.theme = ThemeId::Ocean).unwrap();
        assert_eq!((s.size, s.theme), (240, ThemeId::Ocean));

        fs::write(&path, "{broken").unwrap();
        assert!(Settings::update_at(&path, |s| s.size = 1).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "{broken");
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn watcher_reports_a_change_once() {
        let path = temp_file("watch");
        fs::write(&path, "{}").unwrap();
        let mut w = SettingsWatcher::new(path.clone());
        assert!(w.check().is_none());
        fs::write(&path, r#"{"size":240}"#).unwrap();
        let later = SystemTime::now() + Duration::from_secs(5);
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(later)
            .unwrap();
        assert_eq!(w.check().map(|s| s.size), Some(240));
        assert!(w.check().is_none());
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn portable_marker_routes_settings_into_data_dir() {
        let dir = std::env::temp_dir().join(format!("chibi_portable_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        assert!(!is_portable_dir(&dir));
        assert_eq!(
            Settings::settings_path_for_exe_dir(&dir),
            Some(dir.join("settings.json"))
        );

        fs::write(dir.join(PORTABLE_MARKER), b"portable").unwrap();
        assert!(is_portable_dir(&dir));
        assert_eq!(
            Settings::settings_path_for_exe_dir(&dir),
            Some(dir.join("data").join("settings.json"))
        );
        assert!(dir.join("data").is_dir());

        // Single-file portable .exe works even without portable.marker
        let _ = fs::remove_file(dir.join(PORTABLE_MARKER));
        let portable_exe = dir.join("ChibiCompanion-Portable-v3.13.0-windows-x86_64.exe");
        assert!(is_portable_exe(&portable_exe));
        assert_eq!(
            Settings::settings_path_for_exe(&portable_exe),
            Some(dir.join("data").join("settings.json"))
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn nickname_welcome_shows_only_until_completed_or_customized() {
        let mut s = Settings::default();
        assert!(s.needs_nickname_welcome());

        s.chibi_link.nickname = "Vasitos".into();
        assert!(!s.needs_nickname_welcome());

        s.chibi_link.nickname = "Mi Chibi".into();
        s.onboarding_done = true;
        assert!(!s.needs_nickname_welcome());
    }

    #[test]
    fn scaled_bubble_duration_respects_user_scale_and_reading_length() {
        let mut s = Settings::default();
        assert!((s.bubble_duration_scale - 1.0).abs() < 0.01);

        let short_default = s.scaled_bubble_duration(3.0, "Hola");
        let long_default = s.scaled_bubble_duration(
            3.0,
            "¡Es tu turno en Chess.com contra GrandmasterBot en tu partida diaria!",
        );
        assert!(
            long_default > short_default + 2.0,
            "longer messages ({long_default}) must stay visible longer than short ones ({short_default})"
        );

        s.bubble_duration_scale = 2.0;
        let long_slow = s.scaled_bubble_duration(3.0, "Hola amigo");
        assert!(long_slow >= short_default * 1.8);

        // Out-of-range values clamp cleanly
        s.bubble_duration_scale = 99.0;
        assert!(s.effective_bubble_duration_scale() <= 3.0);
        s.bubble_duration_scale = 0.01;
        assert!(s.effective_bubble_duration_scale() >= 0.5);
    }

    #[test]
    fn movement_mode_constrains_single_multi_custom_zone_and_stationary() {
        assert_eq!(MovementMode::default(), MovementMode::MultiMonitor);
        let mon1 = (0, 0, 1920, 1040);
        let mon2 = (1920, 40, 3840, 1080);
        let all = [mon1, mon2];

        // SingleMonitor selects the specifically chosen monitor index
        assert_eq!(
            resolve_movement_bounds(MovementMode::SingleMonitor, 0, MovementZone::default(), mon1, &all, 500),
            mon1
        );
        assert_eq!(
            resolve_movement_bounds(MovementMode::SingleMonitor, 1, MovementZone::default(), mon1, &all, 500),
            mon2
        );

        // MultiMonitor spans horizontally across all screens while tracking vertical floor per monitor
        assert_eq!(
            resolve_movement_bounds(MovementMode::MultiMonitor, 0, MovementZone::default(), mon1, &all, 500),
            (0, 0, 3840, 1040)
        );
        assert_eq!(
            resolve_movement_bounds(MovementMode::MultiMonitor, 0, MovementZone::default(), mon1, &all, 2400),
            (0, 40, 3840, 1080)
        );

        // CustomZone clamps within desktop bounds and enforces a safe minimum 320x240 box
        let tiny_zone = MovementZone { left: 100, top: 200, right: 120, bottom: 210 };
        let resolved_tiny = resolve_movement_bounds(MovementMode::CustomZone, 0, tiny_zone, mon1, &all, 110);
        assert!(resolved_tiny.2 - resolved_tiny.0 >= 320);
        assert!(resolved_tiny.3 - resolved_tiny.1 >= 240);

        let valid_zone = MovementZone { left: 1200, top: 400, right: 1850, bottom: 1020 };
        assert_eq!(
            resolve_movement_bounds(MovementMode::CustomZone, 0, valid_zone, mon1, &all, 1500),
            (1200, 400, 1850, 1020)
        );

        // Stationary disables effective_auto_move even if auto_move flag is true
        let mut s = Settings::default();
        assert!(s.effective_auto_move());
        s.movement_mode = MovementMode::Stationary;
        assert!(!s.effective_auto_move());
    }
}
