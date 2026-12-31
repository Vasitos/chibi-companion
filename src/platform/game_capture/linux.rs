//! Linux platform game window capture backend.
//!
//! Session & privacy policy (strictly fail-closed):
//! - **Wayland (`WAYLAND_DISPLAY` set or `XDG_SESSION_TYPE=wayland`)**:
//!   Standard Wayland compositors isolate global foreground window PID/executable ownership
//!   from unprivileged clients, and `org.freedesktop.portal.ScreenCast` requires PipeWire
//!   without exposing live pre/post foreground PID/focus identity. We explicitly report
//!   `DisplayServer::Wayland` + `CaptureSupport::Unsupported` and fail closed with
//!   `CaptureError::UnsupportedDesktopOrCompositor`. We NEVER fall back to XWayland
//!   `_NET_ACTIVE_WINDOW`, `grim`, or desktop/monitor screenshots.
//! - **Native X11 (`DISPLAY` set, not Wayland)**:
//!   Connects via pure-Rust `x11rb::rust_connection::RustConnection` (zero external C libs).
//!   Verifies `_NET_ACTIVE_WINDOW` (rejecting root/0), `_NET_WM_PID`, `/proc/<pid>/exe`,
//!   `WM_CLASS`, `_NET_WM_NAME`, `MapState::VIEWABLE`, and not `_NET_WM_STATE_HIDDEN`.
//!   Captures ONLY that single window:
//!   1. Preferred: X11 `COMPOSITE` `name_window_pixmap` (when an active compositor owns
//!      `_NET_WM_CM_S<screen>`) — reads strictly that window's isolated offscreen backing
//!      pixmap with zero overlapping-window or desktop bleed-through.
//!   2. Uncomposited X11 fallback: verifies via `query_tree` stacking order that NO viewable
//!      sibling window stacked above the target overlaps its rectangle and that the window
//!      lies strictly inside the root bounds (otherwise fails closed with
//!      `CaptureError::WindowOccludedOrUncomposited`), then calls `GetImage` on the target
//!      window drawable ONLY (never the root window).

use std::env;
use std::fs;
use std::path::PathBuf;

use x11rb::connection::Connection;
use x11rb::protocol::composite;
use x11rb::protocol::xproto::{
    self, Atom, AtomEnum, ConnectionExt as _, ImageFormat, ImageOrder, MapState, Visualid,
    Visualtype, Window,
};
use x11rb::rust_connection::RustConnection;

use crate::music::{clean_game_display_name, parse_acf_name, parse_library_folders_vdf};

use super::frame::{checked_rgba_len, RawWindowPixels};
use super::ownership::{parse_steam_window_appid, ForegroundWindowInfo, WindowBounds};
use super::{
    CaptureCapability, CaptureError, CaptureSupport, DisplayServer, GameWindowCaptureBackend,
    PermissionFlowKind, PlatformKind, SystemPermissionStatus,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LinuxSessionEnv {
    pub xdg_session_type: String,
    pub wayland_display: String,
    pub display: String,
    pub desktop: String,
}

impl LinuxSessionEnv {
    pub fn from_process_env() -> Self {
        Self {
            xdg_session_type: env::var("XDG_SESSION_TYPE").unwrap_or_default(),
            wayland_display: env::var("WAYLAND_DISPLAY").unwrap_or_default(),
            display: env::var("DISPLAY").unwrap_or_default(),
            desktop: env::var("XDG_CURRENT_DESKTOP")
                .or_else(|_| env::var("DESKTOP_SESSION"))
                .unwrap_or_default(),
        }
    }

    pub fn is_wayland(&self) -> bool {
        self.xdg_session_type.trim().eq_ignore_ascii_case("wayland")
            || !self.wayland_display.trim().is_empty()
    }

    pub fn is_native_x11(&self) -> bool {
        !self.is_wayland() && !self.display.trim().is_empty()
    }
}

pub(crate) fn capability_for_env(env_info: &LinuxSessionEnv) -> CaptureCapability {
    let desktop = if env_info.desktop.trim().is_empty() {
        None
    } else {
        Some(env_info.desktop.trim().to_string())
    };

    if env_info.is_wayland() {
        let reason = format!(
            "{} runs on Wayland: global foreground window PID/executable verification \
             is isolated by the compositor, and XDG ScreenCast Portal requires PipeWire \
             without exposing pre/post foreground focus identity (failing closed).",
            desktop.as_deref().unwrap_or("Wayland compositor")
        );
        return CaptureCapability {
            platform: PlatformKind::Linux,
            display_server: DisplayServer::Wayland,
            desktop_environment: desktop,
            support: CaptureSupport::Unsupported,
            permission_flow: PermissionFlowKind::XdgScreenCastPortalRequired,
            supports_window_isolation: false,
            supports_pre_post_foreground_verification: false,
            reason,
        };
    }

    if !env_info.is_native_x11() {
        return CaptureCapability {
            platform: PlatformKind::Linux,
            display_server: DisplayServer::HeadlessOrUnknown,
            desktop_environment: desktop,
            support: CaptureSupport::Unsupported,
            permission_flow: PermissionFlowKind::None,
            supports_window_isolation: false,
            supports_pre_post_foreground_verification: false,
            reason: "No supported Linux display session detected (DISPLAY unset)".to_string(),
        };
    }

    // Verify we can actually connect to the X11 server and check COMPOSITE availability.
    match RustConnection::connect(None) {
        Ok((conn, screen_num)) => {
            let composited = has_active_compositor(&conn, screen_num);
            let reason = if composited {
                "Native Linux X11 with active compositor: single-window offscreen backing pixmap \
                 via XComposite + EWMH/_NET_WM_PID pre/post foreground verification."
                    .to_string()
            } else {
                "Native Linux X11 (uncomposited): single-window GetImage with strict \
                 non-occlusion stacking verification + EWMH/_NET_WM_PID pre/post checks."
                    .to_string()
            };
            CaptureCapability {
                platform: PlatformKind::Linux,
                display_server: DisplayServer::X11,
                desktop_environment: desktop,
                support: CaptureSupport::Supported,
                permission_flow: PermissionFlowKind::ExplicitAppConsent,
                supports_window_isolation: true,
                supports_pre_post_foreground_verification: true,
                reason,
            }
        }
        Err(e) => CaptureCapability {
            platform: PlatformKind::Linux,
            display_server: DisplayServer::X11,
            desktop_environment: desktop,
            support: CaptureSupport::Unsupported,
            permission_flow: PermissionFlowKind::None,
            supports_window_isolation: false,
            supports_pre_post_foreground_verification: false,
            reason: format!("Unable to connect to X11 display: {e}"),
        },
    }
}

pub(crate) struct LinuxGameCaptureBackend {
    display_override: Option<String>,
}

impl LinuxGameCaptureBackend {
    pub fn new() -> Self {
        Self {
            display_override: None,
        }
    }

    /// Creates an X11 backend bound to an explicit X11 display string (used by tests with `Xvfb`).
    #[cfg(test)]
    pub(crate) fn for_x11_display(display: impl Into<String>) -> Self {
        Self {
            display_override: Some(display.into()),
        }
    }

    fn connect_verified_x11(&self) -> Result<(RustConnection, usize), CaptureError> {
        if let Some(dpy) = self.display_override.as_deref() {
            return RustConnection::connect(Some(dpy)).map_err(|e| {
                CaptureError::UnsupportedDesktopOrCompositor(format!(
                    "failed to connect to X11 display '{dpy}': {e}"
                ))
            });
        }

        let env_info = LinuxSessionEnv::from_process_env();
        if env_info.is_wayland() {
            let desktop = if env_info.desktop.trim().is_empty() {
                "Wayland"
            } else {
                env_info.desktop.trim()
            };
            return Err(CaptureError::UnsupportedDesktopOrCompositor(format!(
                "Wayland session ({desktop}) is not supported for verified foreground game capture; failing closed"
            )));
        }
        if !env_info.is_native_x11() {
            return Err(CaptureError::UnsupportedDesktopOrCompositor(
                "no native X11 DISPLAY available".into(),
            ));
        }
        RustConnection::connect(None).map_err(|e| {
            CaptureError::UnsupportedDesktopOrCompositor(format!(
                "failed to connect to X11 display: {e}"
            ))
        })
    }
}

impl GameWindowCaptureBackend for LinuxGameCaptureBackend {
    fn capability(&self) -> CaptureCapability {
        if let Some(dpy) = self.display_override.as_deref() {
            let env_info = LinuxSessionEnv {
                xdg_session_type: "x11".into(),
                wayland_display: String::new(),
                display: dpy.to_string(),
                desktop: "X11-Test".into(),
            };
            return match RustConnection::connect(Some(dpy)) {
                Ok(_) => CaptureCapability {
                    platform: PlatformKind::Linux,
                    display_server: DisplayServer::X11,
                    desktop_environment: Some(env_info.desktop),
                    support: CaptureSupport::Supported,
                    permission_flow: PermissionFlowKind::ExplicitAppConsent,
                    supports_window_isolation: true,
                    supports_pre_post_foreground_verification: true,
                    reason: format!("Direct X11 display '{dpy}'"),
                },
                Err(e) => CaptureCapability {
                    platform: PlatformKind::Linux,
                    display_server: DisplayServer::X11,
                    desktop_environment: Some(env_info.desktop),
                    support: CaptureSupport::Unsupported,
                    permission_flow: PermissionFlowKind::None,
                    supports_window_isolation: false,
                    supports_pre_post_foreground_verification: false,
                    reason: format!("Unable to connect to X11 display '{dpy}': {e}"),
                },
            };
        }
        capability_for_env(&LinuxSessionEnv::from_process_env())
    }

    fn check_system_permission(&self) -> SystemPermissionStatus {
        match self.connect_verified_x11() {
            Ok(_) => SystemPermissionStatus::Granted,
            Err(_) => SystemPermissionStatus::Unsupported,
        }
    }

    fn request_system_permission(&self) -> Result<SystemPermissionStatus, CaptureError> {
        let _ = self.connect_verified_x11()?;
        Ok(SystemPermissionStatus::Granted)
    }

    fn probe_foreground_window(&self) -> Result<ForegroundWindowInfo, CaptureError> {
        let (conn, screen_num) = self.connect_verified_x11()?;
        probe_active_x11_window(&conn, screen_num)
    }

    fn capture_window_rgba(&self, window_id: u64) -> Result<RawWindowPixels, CaptureError> {
        let target: Window = u32::try_from(window_id)
            .ok()
            .filter(|&w| w != 0)
            .ok_or(CaptureError::DesktopCaptureForbidden)?;
        let (conn, screen_num) = self.connect_verified_x11()?;
        let root = conn.setup().roots[screen_num].root;
        if target == root {
            return Err(CaptureError::DesktopCaptureForbidden);
        }
        capture_single_x11_window(&conn, screen_num, target)
    }
}

struct X11Atoms {
    net_active_window: Atom,
    net_wm_pid: Atom,
    net_wm_name: Atom,
    net_wm_state: Atom,
    net_wm_state_hidden: Atom,
    utf8_string: Atom,
}

impl X11Atoms {
    fn intern(conn: &RustConnection) -> Result<Self, CaptureError> {
        let c1 = conn
            .intern_atom(false, b"_NET_ACTIVE_WINDOW")
            .map_err(x11_err)?;
        let c2 = conn.intern_atom(false, b"_NET_WM_PID").map_err(x11_err)?;
        let c3 = conn.intern_atom(false, b"_NET_WM_NAME").map_err(x11_err)?;
        let c4 = conn.intern_atom(false, b"_NET_WM_STATE").map_err(x11_err)?;
        let c5 = conn
            .intern_atom(false, b"_NET_WM_STATE_HIDDEN")
            .map_err(x11_err)?;
        let c6 = conn.intern_atom(false, b"UTF8_STRING").map_err(x11_err)?;
        Ok(Self {
            net_active_window: c1.reply().map_err(x11_reply_err)?.atom,
            net_wm_pid: c2.reply().map_err(x11_reply_err)?.atom,
            net_wm_name: c3.reply().map_err(x11_reply_err)?.atom,
            net_wm_state: c4.reply().map_err(x11_reply_err)?.atom,
            net_wm_state_hidden: c5.reply().map_err(x11_reply_err)?.atom,
            utf8_string: c6.reply().map_err(x11_reply_err)?.atom,
        })
    }
}

fn x11_err<E: std::fmt::Display>(err: E) -> CaptureError {
    CaptureError::CaptureFailed(format!("X11 request error: {err}"))
}

fn x11_reply_err<E: std::fmt::Display>(err: E) -> CaptureError {
    CaptureError::CaptureFailed(format!("X11 reply error: {err}"))
}

fn has_active_compositor(conn: &RustConnection, screen_num: usize) -> bool {
    let Ok(ver_cookie) = composite::query_version(conn, 0, 4) else {
        return false;
    };
    let Ok(ver) = ver_cookie.reply() else {
        return false;
    };
    if (ver.major_version, ver.minor_version) < (0, 2) {
        return false;
    }
    let cm_name = format!("_NET_WM_CM_S{screen_num}");
    let Ok(atom_cookie) = conn.intern_atom(false, cm_name.as_bytes()) else {
        return false;
    };
    let Ok(atom_reply) = atom_cookie.reply() else {
        return false;
    };
    if atom_reply.atom == 0 {
        return false;
    }
    conn.get_selection_owner(atom_reply.atom)
        .ok()
        .and_then(|c| c.reply().ok())
        .is_some_and(|r| r.owner != 0)
}

fn get_u32_property(conn: &RustConnection, win: Window, prop: Atom, ty: Atom) -> Option<u32> {
    let reply = conn
        .get_property(false, win, prop, ty, 0, 1)
        .ok()?
        .reply()
        .ok()?;
    let val = reply.value32()?.next();
    val
}

fn get_string_property(conn: &RustConnection, win: Window, prop: Atom, ty: Atom) -> Option<String> {
    let reply = conn
        .get_property(false, win, prop, ty, 0, 1024)
        .ok()?
        .reply()
        .ok()?;
    if reply.value.is_empty() {
        return None;
    }
    Some(String::from_utf8_lossy(&reply.value).into_owned())
}

fn probe_active_x11_window(
    conn: &RustConnection,
    screen_num: usize,
) -> Result<ForegroundWindowInfo, CaptureError> {
    let root = conn.setup().roots[screen_num].root;
    let atoms = X11Atoms::intern(conn)?;

    let active_win = get_u32_property(
        conn,
        root,
        atoms.net_active_window,
        AtomEnum::WINDOW.into(),
    )
    .unwrap_or(0);

    if active_win == 0 || active_win == root {
        return Err(CaptureError::DesktopCaptureForbidden);
    }

    let attrs = conn
        .get_window_attributes(active_win)
        .map_err(x11_err)?
        .reply()
        .map_err(x11_reply_err)?;
    let geom = conn
        .get_geometry(active_win)
        .map_err(x11_err)?
        .reply()
        .map_err(x11_reply_err)?;
    let translated = conn
        .translate_coordinates(active_win, root, 0, 0)
        .map_err(x11_err)?
        .reply()
        .map_err(x11_reply_err)?;

    let is_hidden = conn
        .get_property(
            false,
            active_win,
            atoms.net_wm_state,
            AtomEnum::ATOM,
            0,
            64,
        )
        .ok()
        .and_then(|c| c.reply().ok())
        .and_then(|r| {
            r.value32()
                .map(|mut iter| iter.any(|a| a == atoms.net_wm_state_hidden))
        })
        .unwrap_or(false);

    let pid = get_u32_property(conn, active_win, atoms.net_wm_pid, AtomEnum::CARDINAL.into())
        .unwrap_or(0);

    let (process_name, executable_path, command_line) = if pid > 0 {
        read_linux_proc_identity(pid)
    } else {
        (String::new(), String::new(), None)
    };

    let wm_class_raw = get_string_property(
        conn,
        active_win,
        AtomEnum::WM_CLASS.into(),
        AtomEnum::STRING.into(),
    )
    .unwrap_or_default();
    let window_class = wm_class_raw
        .split('\0')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(":");

    let window_title = get_string_property(
        conn,
        active_win,
        atoms.net_wm_name,
        atoms.utf8_string,
    )
    .or_else(|| {
        get_string_property(
            conn,
            active_win,
            AtomEnum::WM_NAME.into(),
            AtomEnum::STRING.into(),
        )
    })
    .unwrap_or_default();

    let window_steam_appid = parse_steam_window_appid(&window_class);
    let window_steam_game_name = window_steam_appid.and_then(resolve_linux_steam_appid_name);

    Ok(ForegroundWindowInfo {
        window_id: active_win as u64,
        pid,
        process_name,
        executable_path,
        command_line,
        window_class,
        window_title: window_title.trim_matches('\0').trim().to_string(),
        bounds: WindowBounds {
            x: translated.dst_x as i32,
            y: translated.dst_y as i32,
            width: geom.width as u32,
            height: geom.height as u32,
        },
        is_minimized: is_hidden,
        is_visible: attrs.map_state == MapState::VIEWABLE,
        is_cloaked: false,
        is_desktop_or_shell: active_win == root,
        is_protected_from_capture: false,
        is_d3d_fullscreen: false,
        window_steam_appid,
        window_steam_game_name,
    })
}

fn read_linux_proc_identity(pid: u32) -> (String, String, Option<String>) {
    let exe = fs::read_link(format!("/proc/{pid}/exe"))
        .ok()
        .map(|p| {
            let s = p.to_string_lossy().into_owned();
            s.strip_suffix(" (deleted)").unwrap_or(&s).to_string()
        })
        .unwrap_or_default();
    let comm = fs::read_to_string(format!("/proc/{pid}/comm"))
        .ok()
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let proc_name = exe
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or(comm);
    let cmdline = fs::read(format!("/proc/{pid}/cmdline"))
        .ok()
        .filter(|bytes| !bytes.is_empty())
        .map(|bytes| {
            bytes
                .split(|&b| b == 0)
                .filter(|part| !part.is_empty())
                .map(|part| String::from_utf8_lossy(part).into_owned())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .filter(|s| !s.is_empty());
    (proc_name, exe, cmdline)
}

fn resolve_linux_steam_appid_name(app_id: u32) -> Option<String> {
    let home = env::var("HOME").ok()?;
    let h = PathBuf::from(home);
    let mut roots = Vec::new();
    for rel in [
        ".local/share/Steam",
        ".steam/steam",
        ".var/app/com.valvesoftware.Steam/.local/share/Steam",
    ] {
        let p = h.join(rel);
        if p.is_dir() && !roots.contains(&p) {
            roots.push(p);
        }
    }
    let initial = roots.clone();
    for root in initial {
        let vdf = root.join("steamapps").join("libraryfolders.vdf");
        if let Ok(raw) = fs::read_to_string(&vdf) {
            for lib in parse_library_folders_vdf(&raw) {
                if !roots.contains(&lib) {
                    roots.push(lib);
                }
            }
        }
    }
    let manifest = format!("appmanifest_{app_id}.acf");
    for lib in roots {
        let path = lib.join("steamapps").join(&manifest);
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Some(name) = parse_acf_name(&raw) {
                let clean = clean_game_display_name(&name);
                if !clean.is_empty() {
                    return Some(clean);
                }
            }
        }
    }
    None
}

struct PixmapGuard<'a> {
    conn: &'a RustConnection,
    pixmap: xproto::Pixmap,
}

impl Drop for PixmapGuard<'_> {
    fn drop(&mut self) {
        let _ = self.conn.free_pixmap(self.pixmap);
        let _ = self.conn.flush();
    }
}

fn capture_single_x11_window(
    conn: &RustConnection,
    screen_num: usize,
    target: Window,
) -> Result<RawWindowPixels, CaptureError> {
    let screen = &conn.setup().roots[screen_num];
    let root = screen.root;
    if target == root {
        return Err(CaptureError::DesktopCaptureForbidden);
    }

    let attrs = conn
        .get_window_attributes(target)
        .map_err(x11_err)?
        .reply()
        .map_err(x11_reply_err)?;
    if attrs.map_state != MapState::VIEWABLE {
        return Err(CaptureError::WindowNotCapturable(
            "target X11 window is not viewable".into(),
        ));
    }

    let visual = find_visual_type(screen, attrs.visual).ok_or_else(|| {
        CaptureError::CaptureFailed("unsupported X11 visual type for target window".into())
    })?;

    // Path 1 (preferred): isolated per-window offscreen pixmap via XComposite.
    if has_active_compositor(conn, screen_num) {
        if let Ok(pixmap) = conn.generate_id() {
            if composite::name_window_pixmap(conn, target, pixmap)
                .and_then(|c| c.check().map_err(|_| x11rb::errors::ConnectionError::UnknownError))
                .is_ok()
            {
                let _guard = PixmapGuard { conn, pixmap };
                let pgeom = conn
                    .get_geometry(pixmap)
                    .map_err(x11_err)?
                    .reply()
                    .map_err(x11_reply_err)?;
                let w = pgeom.width as u32;
                let h = pgeom.height as u32;
                let _ = checked_rgba_len(w, h)?;
                let reply = conn
                    .get_image(
                        ImageFormat::Z_PIXMAP,
                        pixmap,
                        0,
                        0,
                        pgeom.width,
                        pgeom.height,
                        !0,
                    )
                    .map_err(x11_err)?
                    .reply()
                    .map_err(x11_reply_err)?;
                return decode_x11_zpixmap(conn, visual, reply.depth, w, h, &reply.data);
            }
        }
    }

    // Path 2 (uncomposited X11): strictly verify the target window is completely inside
    // root bounds AND has zero viewable sibling windows overlapping it in stacking order,
    // so `GetImage(target)` can NEVER bleed overlapping windows or desktop pixels!
    let geom = conn
        .get_geometry(target)
        .map_err(x11_err)?
        .reply()
        .map_err(x11_reply_err)?;
    let w = geom.width as u32;
    let h = geom.height as u32;
    let _ = checked_rgba_len(w, h)?;

    verify_unoccluded_in_root(conn, root, target, geom.width, geom.height)?;

    let reply = conn
        .get_image(
            ImageFormat::Z_PIXMAP,
            target,
            0,
            0,
            geom.width,
            geom.height,
            !0,
        )
        .map_err(x11_err)?
        .reply()
        .map_err(x11_reply_err)?;
    decode_x11_zpixmap(conn, visual, reply.depth, w, h, &reply.data)
}

fn verify_unoccluded_in_root(
    conn: &RustConnection,
    root: Window,
    target: Window,
    width: u16,
    height: u16,
) -> Result<(), CaptureError> {
    let root_geom = conn
        .get_geometry(root)
        .map_err(x11_err)?
        .reply()
        .map_err(x11_reply_err)?;
    let pos = conn
        .translate_coordinates(target, root, 0, 0)
        .map_err(x11_err)?
        .reply()
        .map_err(x11_reply_err)?;

    let tx0 = pos.dst_x as i32;
    let ty0 = pos.dst_y as i32;
    let tx1 = tx0 + width as i32;
    let ty1 = ty0 + height as i32;

    if tx0 < 0
        || ty0 < 0
        || tx1 > root_geom.width as i32
        || ty1 > root_geom.height as i32
    {
        return Err(CaptureError::WindowOccludedOrUncomposited(
            "uncomposited X11 window extends outside root bounds".into(),
        ));
    }

    // Find the direct child of `root` that contains `target` (handles reparenting WMs).
    let mut top_ancestor = target;
    for _ in 0..32 {
        let tree = conn
            .query_tree(top_ancestor)
            .map_err(x11_err)?
            .reply()
            .map_err(x11_reply_err)?;
        if tree.parent == root || tree.parent == 0 {
            break;
        }
        top_ancestor = tree.parent;
    }

    let root_tree = conn
        .query_tree(root)
        .map_err(x11_err)?
        .reply()
        .map_err(x11_reply_err)?;
    let Some(idx) = root_tree.children.iter().position(|&c| c == top_ancestor) else {
        return Err(CaptureError::WindowOccludedOrUncomposited(
            "unable to locate target window in X11 stacking tree".into(),
        ));
    };

    // Every child after `idx` is stacked ABOVE `top_ancestor`.
    for &above in &root_tree.children[idx + 1..] {
        let Ok(a_attrs) = conn
            .get_window_attributes(above)
            .and_then(|c| c.reply().map_err(|_| x11rb::errors::ConnectionError::UnknownError))
        else {
            continue;
        };
        if a_attrs.map_state != MapState::VIEWABLE {
            continue;
        }
        let Ok(a_geom) = conn
            .get_geometry(above)
            .and_then(|c| c.reply().map_err(|_| x11rb::errors::ConnectionError::UnknownError))
        else {
            continue;
        };
        let ax0 = a_geom.x as i32;
        let ay0 = a_geom.y as i32;
        let ax1 = ax0 + a_geom.width as i32;
        let ay1 = ay0 + a_geom.height as i32;

        if rects_intersect((tx0, ty0, tx1, ty1), (ax0, ay0, ax1, ay1)) {
            return Err(CaptureError::WindowOccludedOrUncomposited(
                "uncomposited X11 game window is overlapped by another window".into(),
            ));
        }
    }

    Ok(())
}

fn rects_intersect(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)) -> bool {
    a.0 < b.2 && a.2 > b.0 && a.1 < b.3 && a.3 > b.1
}

fn find_visual_type(
    screen: &xproto::Screen,
    visual_id: Visualid,
) -> Option<Visualtype> {
    for depth in &screen.allowed_depths {
        for vt in &depth.visuals {
            if vt.visual_id == visual_id {
                return Some(*vt);
            }
        }
    }
    None
}

fn extract_channel_u8(pixel: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let max_val = mask >> shift;
    if max_val == 0 {
        return 0;
    }
    let raw = (pixel & mask) >> shift;
    if max_val == 255 {
        raw as u8
    } else {
        ((raw * 255 + max_val / 2) / max_val) as u8
    }
}

pub(crate) fn decode_x11_zpixmap(
    conn: &RustConnection,
    visual: Visualtype,
    depth: u8,
    width: u32,
    height: u32,
    data: &[u8],
) -> Result<RawWindowPixels, CaptureError> {
    let format = conn
        .setup()
        .pixmap_formats
        .iter()
        .find(|f| f.depth == depth)
        .ok_or_else(|| {
            CaptureError::CaptureFailed(format!("no X11 pixmap format for depth {depth}"))
        })?;
    let bpp = format.bits_per_pixel as usize;
    if !matches!(bpp, 24 | 32) {
        return Err(CaptureError::CaptureFailed(format!(
            "unsupported X11 bits_per_pixel {bpp}"
        )));
    }
    let bytes_per_pixel = bpp / 8;
    let pad_bits = (format.scanline_pad as usize).max(8);
    let row_bits = (width as usize)
        .checked_mul(bpp)
        .ok_or_else(|| CaptureError::FrameBudgetExceeded("X11 row width overflow".into()))?;
    let stride = row_bits.div_ceil(pad_bits) * (pad_bits / 8);
    let required = stride
        .checked_mul(height as usize)
        .ok_or_else(|| CaptureError::FrameBudgetExceeded("X11 image size overflow".into()))?;
    if data.len() < required {
        return Err(CaptureError::CaptureFailed(format!(
            "truncated X11 image buffer: got {} bytes, need {required}",
            data.len()
        )));
    }

    let rgba_len = checked_rgba_len(width, height)?;
    let mut rgba = vec![0u8; rgba_len];
    let lsb = conn.setup().image_byte_order == ImageOrder::LSB_FIRST;

    for y in 0..height as usize {
        let row = &data[y * stride..y * stride + width as usize * bytes_per_pixel];
        let out_row = &mut rgba[y * width as usize * 4..(y + 1) * width as usize * 4];
        for x in 0..width as usize {
            let p = &row[x * bytes_per_pixel..(x + 1) * bytes_per_pixel];
            let pixel = match (bytes_per_pixel, lsb) {
                (4, true) => u32::from_le_bytes([p[0], p[1], p[2], p[3]]),
                (4, false) => u32::from_be_bytes([p[0], p[1], p[2], p[3]]),
                (3, true) => u32::from_le_bytes([p[0], p[1], p[2], 0]),
                (3, false) => u32::from_be_bytes([0, p[0], p[1], p[2]]),
                _ => unreachable!(),
            };
            let o = x * 4;
            out_row[o] = extract_channel_u8(pixel, visual.red_mask);
            out_row[o + 1] = extract_channel_u8(pixel, visual.green_mask);
            out_row[o + 2] = extract_channel_u8(pixel, visual.blue_mask);
            out_row[o + 3] = 255;
        }
    }

    RawWindowPixels::new(width, height, rgba)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wayland_session_reports_explicit_unsupported_and_fails_closed() {
        let env_info = LinuxSessionEnv {
            xdg_session_type: "wayland".into(),
            wayland_display: "wayland-1".into(),
            display: ":0".into(), // XWayland present, MUST still be treated as Wayland!
            desktop: "KDE".into(),
        };
        assert!(env_info.is_wayland());
        assert!(!env_info.is_native_x11());
        let cap = capability_for_env(&env_info);
        assert_eq!(cap.platform, PlatformKind::Linux);
        assert_eq!(cap.display_server, DisplayServer::Wayland);
        assert_eq!(cap.support, CaptureSupport::Unsupported);
        assert_eq!(cap.permission_flow, PermissionFlowKind::XdgScreenCastPortalRequired);
        assert!(!cap.supports_pre_post_foreground_verification);
    }

    #[test]
    fn headless_session_without_display_reports_unsupported() {
        let env_info = LinuxSessionEnv {
            xdg_session_type: String::new(),
            wayland_display: String::new(),
            display: String::new(),
            desktop: String::new(),
        };
        let cap = capability_for_env(&env_info);
        assert_eq!(cap.display_server, DisplayServer::HeadlessOrUnknown);
        assert_eq!(cap.support, CaptureSupport::Unsupported);
    }

    #[test]
    fn rect_intersection_checks_overlap_correctly() {
        assert!(rects_intersect((0, 0, 100, 100), (50, 50, 150, 150)));
        assert!(!rects_intersect((0, 0, 100, 100), (100, 0, 200, 100)));
        assert!(!rects_intersect((0, 0, 100, 100), (0, 100, 100, 200)));
    }
}
