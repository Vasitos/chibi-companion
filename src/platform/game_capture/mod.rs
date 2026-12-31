//! Isolated, fail-closed platform capture backend for Chibi Companion visual game reactions.
//!
//! # Architecture & Hard Invariants
//! 1. **Single verified game window ONLY**:
//!    Never captures the desktop, root window, or a monitor. Every capture verifies the
//!    foreground window's owning PID, executable path, window class/title, visibility, and
//!    game identity both **before** and **immediately after** reading pixels.
//! 2. **Fail closed everywhere**:
//!    Unsupported OSes (macOS / other), unsupported compositors (Linux Wayland), revoked or
//!    ungranted permissions, ambiguous wrapper/missing-PID ownership, occluded uncomposited
//!    X11 windows, DRM/capture-protected windows, and mid-capture focus changes all fail
//!    closed with explicit [`CaptureError`] variants and wipe any transient pixel buffers.
//! 3. **Transient, bounded, downscaled in RAM**:
//!    Frames are downscaled (default 512 px longest edge) and byte-bounded (default 180 KiB)
//!    strictly in RAM. [`CapturedGameFrame`] zeroizes its payload on `Drop`. Zero disk I/O,
//!    zero audio capture, zero network requests.
//!
//! # Integration Entry Points for the AI Core
//! - [`platform_capture_capability()`] — Inspect explicit OS/display-server capability.
//! - [`create_game_capture_service()`] — Create a thread-safe (`Send + Sync`) [`GameCaptureService`].
//! - [`GameCaptureService::request_permission()`] / [`GameCaptureService::revoke_permission()`] —
//!   Explicit opt-in & instant revocation (with atomic epoch checked before & after capture).
//! - [`GameCaptureService::probe_verified_foreground_game()`] — Pre-flight foreground check without
//!   capturing pixels.
//! - [`GameCaptureService::capture_foreground_game()`] — Full verified capture returning a transient
//!   [`CapturedGameFrame`].

pub mod frame;
pub mod ownership;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
mod unsupported;
#[cfg(target_os = "windows")]
mod windows_backend;

use std::fmt;
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};

pub use frame::{
    CaptureConstraints, CapturedGameFrame, FrameEncoding, DEFAULT_MAX_DIMENSION,
    DEFAULT_MAX_ENCODED_BYTES, HARD_MAX_DIMENSION, HARD_MAX_ENCODED_BYTES,
};
pub use ownership::{
    game_from_install_path, game_names_match, parse_steam_window_appid, verify_game_window,
    verify_post_capture_same_window, ForegroundWindowInfo, GameIdentificationPolicy,
    GameMatchReason, VerifiedGameWindow, WindowBounds, MIN_GAME_WINDOW_DIMENSION,
};

use frame::{process_raw_frame, RawWindowPixels};

/// Operating system category reported in [`CaptureCapability`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlatformKind {
    Windows,
    Linux,
    MacOs,
    Other,
}

/// Active display server / windowing system reported in [`CaptureCapability`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayServer {
    Win32Dwm,
    X11,
    Wayland,
    Quartz,
    HeadlessOrUnknown,
}

/// Whether this runtime environment supports verified single-window game capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureSupport {
    Supported,
    Unsupported,
}

/// System/app permission mechanism applicable on this platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionFlowKind {
    /// Windows CapabilityAccessManager privacy check + explicit app opt-in + OS capture border.
    WindowsPrivacyAndAppConsent,
    /// Explicit revocable app opt-in (X11 has no OS per-window capture prompt).
    ExplicitAppConsent,
    /// Wayland requires XDG Desktop Portal ScreenCast + PipeWire (unsupported for verified PID).
    XdgScreenCastPortalRequired,
    /// macOS requires `CGRequestScreenCaptureAccess` + ScreenCaptureKit (not yet implemented).
    MacOsScreenRecording,
    /// No supported capture mechanism on this environment.
    None,
}

/// Explicit runtime capability descriptor for Studio UI, diagnostics, and AI core gating.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureCapability {
    pub platform: PlatformKind,
    pub display_server: DisplayServer,
    pub desktop_environment: Option<String>,
    pub support: CaptureSupport,
    pub permission_flow: PermissionFlowKind,
    pub supports_window_isolation: bool,
    pub supports_pre_post_foreground_verification: bool,
    pub reason: String,
}

impl CaptureCapability {
    pub fn is_supported(&self) -> bool {
        self.support == CaptureSupport::Supported
    }
}

/// Live permission state for visual game capture. Defaults to [`PermissionState::NotRequested`]
/// (fail-closed until explicitly granted).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionState {
    NotRequested,
    Granted,
    Revoked,
    DeniedBySystem,
    Unsupported,
}

/// Result of querying the OS-level capture permission mechanism.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SystemPermissionStatus {
    Granted,
    #[cfg_attr(not(any(windows, test)), expect(dead_code, reason = "only Windows reports system capture denial"))]
    DeniedBySystem,
    Unsupported,
}

const PERM_NOT_REQUESTED: u8 = 0;
const PERM_GRANTED: u8 = 1;
const PERM_REVOKED: u8 = 2;

/// Structured fail-closed errors returned by [`GameCaptureService`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureError {
    /// Target OS is not supported (e.g. macOS or other OSes).
    UnsupportedPlatform(String),
    /// Active desktop environment or compositor cannot guarantee verified single-window capture
    /// (e.g. Linux Wayland, headless session, unreachable X11 server).
    UnsupportedDesktopOrCompositor(String),
    /// User has not granted app permission yet (`request_permission()` has not been called).
    PermissionNotGranted,
    /// Permission was explicitly revoked by the user or mid-capture.
    PermissionRevoked,
    /// OS privacy settings or system dialog denied capture access.
    PermissionDeniedBySystem(String),
    /// Target handle was root/desktop/shell/null — desktop/monitor capture is strictly forbidden.
    DesktopCaptureForbidden,
    /// Active foreground window is owned by a non-game or denied app (browser, chat, IDE, etc.).
    NotAGameWindow(String),
    /// Owning PID, executable path, or wrapper runtime identity could not be verified.
    AmbiguousOwnership(String),
    /// Active game window did not match caller's `expected_game_name` or `expected_window_id`.
    TargetGameMismatch { expected: String, actual: String },
    /// Window is minimized, hidden, cloaked, or below minimum dimensions.
    WindowNotCapturable(String),
    /// Window is protected from capture (`WDA_EXCLUDEFROMCAPTURE` / DRM).
    WindowProtected,
    /// Uncomposited window is overlapped by another window or extends offscreen.
    WindowOccludedOrUncomposited(String),
    /// Foreground window focus, PID, executable, or state changed between pre- and post-check.
    FocusChangedDuringCapture,
    /// Captured image was completely blank/black/uniform (e.g. exclusive fullscreen or DRM).
    BlankOrProtectedFrame,
    /// Frame dimensions or encoded size exceeded the strict RAM budget.
    FrameBudgetExceeded(String),
    /// Capture backend timed out waiting for a single window frame.
    CaptureTimedOut,
    /// Platform capture API error.
    CaptureFailed(String),
    /// In-memory image encoder error.
    EncodeFailed(String),
}

impl fmt::Display for CaptureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CaptureError::UnsupportedPlatform(m) => write!(f, "unsupported platform: {m}"),
            CaptureError::UnsupportedDesktopOrCompositor(m) => {
                write!(f, "unsupported desktop/compositor: {m}")
            }
            CaptureError::PermissionNotGranted => {
                write!(f, "visual game capture permission has not been granted")
            }
            CaptureError::PermissionRevoked => {
                write!(f, "visual game capture permission was revoked")
            }
            CaptureError::PermissionDeniedBySystem(m) => {
                write!(f, "capture permission denied by OS: {m}")
            }
            CaptureError::DesktopCaptureForbidden => {
                write!(f, "refusing to capture desktop, root, or shell window")
            }
            CaptureError::NotAGameWindow(m) => write!(f, "foreground window is not a game: {m}"),
            CaptureError::AmbiguousOwnership(m) => {
                write!(f, "ambiguous foreground window ownership: {m}")
            }
            CaptureError::TargetGameMismatch { expected, actual } => {
                write!(
                    f,
                    "foreground game '{actual}' does not match expected target '{expected}'"
                )
            }
            CaptureError::WindowNotCapturable(m) => write!(f, "window not capturable: {m}"),
            CaptureError::WindowProtected => {
                write!(f, "target game window is protected from capture")
            }
            CaptureError::WindowOccludedOrUncomposited(m) => {
                write!(f, "target window cannot be isolated cleanly: {m}")
            }
            CaptureError::FocusChangedDuringCapture => {
                write!(
                    f,
                    "foreground focus or window identity changed during capture; frame discarded"
                )
            }
            CaptureError::BlankOrProtectedFrame => {
                write!(f, "captured game frame was blank or protected")
            }
            CaptureError::FrameBudgetExceeded(m) => write!(f, "frame budget exceeded: {m}"),
            CaptureError::CaptureTimedOut => write!(f, "timed out waiting for a window frame"),
            CaptureError::CaptureFailed(m) => write!(f, "window capture failed: {m}"),
            CaptureError::EncodeFailed(m) => write!(f, "frame encoding failed: {m}"),
        }
    }
}

impl std::error::Error for CaptureError {}

/// Parameters for a single verified game window capture call.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CaptureRequest {
    pub constraints: CaptureConstraints,
    pub policy: GameIdentificationPolicy,
}

impl CaptureRequest {
    /// Convenience builder pinning capture to a specific expected game name (e.g. from
    /// `ActivityStatus.game_name`).
    pub fn for_game(expected_game_name: impl Into<String>) -> Self {
        let mut req = Self::default();
        req.policy.expected_game_name = Some(expected_game_name.into());
        req
    }
}

/// Internal OS-specific strategy trait (SOLID: DIP) implemented per platform and mockable
/// in deterministic unit tests.
pub(crate) trait GameWindowCaptureBackend: Send + Sync {
    fn capability(&self) -> CaptureCapability;
    fn check_system_permission(&self) -> SystemPermissionStatus;
    fn request_system_permission(&self) -> Result<SystemPermissionStatus, CaptureError>;
    fn probe_foreground_window(&self) -> Result<ForegroundWindowInfo, CaptureError>;
    fn capture_window_rgba(&self, window_id: u64) -> Result<RawWindowPixels, CaptureError>;
}

/// Thread-safe, fail-closed visual game capture facade exposed to the AI core and Studio.
///
/// Holds NO persistent frame buffers, spawns NO background threads, captures NO audio,
/// and performs ZERO network or disk I/O.
pub struct GameCaptureService {
    backend: Box<dyn GameWindowCaptureBackend>,
    app_permission: AtomicU8,
    permission_epoch: AtomicU64,
}

impl GameCaptureService {
    pub(crate) fn with_backend(backend: Box<dyn GameWindowCaptureBackend>) -> Self {
        Self {
            backend,
            app_permission: AtomicU8::new(PERM_NOT_REQUESTED),
            permission_epoch: AtomicU64::new(1),
        }
    }

    /// Returns explicit capability metadata for the active OS and display server/compositor.
    pub fn capability(&self) -> CaptureCapability {
        self.backend.capability()
    }

    /// Returns the live combined app + OS permission state.
    pub fn permission_state(&self) -> PermissionState {
        let cap = self.backend.capability();
        if !cap.is_supported() {
            return PermissionState::Unsupported;
        }
        match self.backend.check_system_permission() {
            SystemPermissionStatus::Unsupported => return PermissionState::Unsupported,
            SystemPermissionStatus::DeniedBySystem => return PermissionState::DeniedBySystem,
            SystemPermissionStatus::Granted => {}
        }
        match self.app_permission.load(Ordering::Acquire) {
            PERM_GRANTED => PermissionState::Granted,
            PERM_REVOKED => PermissionState::Revoked,
            _ => PermissionState::NotRequested,
        }
    }

    /// Explicit opt-in permission flow: validates platform capability, runs the applicable
    /// OS permission check/request, and activates revocable capture permission.
    pub fn request_permission(&self) -> Result<PermissionState, CaptureError> {
        let cap = self.backend.capability();
        if !cap.is_supported() {
            return Err(match cap.platform {
                PlatformKind::Linux => CaptureError::UnsupportedDesktopOrCompositor(cap.reason),
                _ => CaptureError::UnsupportedPlatform(cap.reason),
            });
        }
        match self.backend.request_system_permission()? {
            SystemPermissionStatus::Granted => {
                self.permission_epoch.fetch_add(1, Ordering::AcqRel);
                self.app_permission.store(PERM_GRANTED, Ordering::Release);
                Ok(PermissionState::Granted)
            }
            SystemPermissionStatus::DeniedBySystem => {
                self.revoke_permission();
                Err(CaptureError::PermissionDeniedBySystem(
                    "system privacy settings denied capture access".into(),
                ))
            }
            SystemPermissionStatus::Unsupported => {
                Err(CaptureError::UnsupportedDesktopOrCompositor(cap.reason))
            }
        }
    }

    /// Immediately revokes capture permission and invalidates any in-flight capture epoch.
    pub fn revoke_permission(&self) {
        self.permission_epoch.fetch_add(1, Ordering::AcqRel);
        self.app_permission.store(PERM_REVOKED, Ordering::Release);
    }

    /// Probes and verifies the current foreground window without capturing any pixels.
    /// Useful for the AI core to decide whether visual game context is eligible right now.
    pub fn probe_verified_foreground_game(
        &self,
        policy: &GameIdentificationPolicy,
    ) -> Result<VerifiedGameWindow, CaptureError> {
        self.ensure_platform_supported()?;
        let info = self.backend.probe_foreground_window()?;
        verify_game_window(&info, policy)
    }

    /// Performs a complete, fail-closed single-window game capture:
    /// 1. Verifies platform support + live app & OS permission (records permission epoch).
    /// 2. Pre-capture foreground window probe & strict game ownership verification.
    /// 3. Captures ONLY that single verified window handle (never desktop/monitor).
    /// 4. Post-capture permission epoch + OS permission + foreground window re-verification
    ///    (exact same `window_id`, `pid`, and `executable_path`). On any mismatch, immediately
    ///    wipes & drops the raw pixel buffer in RAM and returns an error.
    /// 5. Downscales, validates (rejects blank/protected frames), and encodes strictly in RAM
    ///    within [`CaptureConstraints`].
    pub fn capture_foreground_game(
        &self,
        request: &CaptureRequest,
    ) -> Result<CapturedGameFrame, CaptureError> {
        self.ensure_platform_supported()?;
        let pre_epoch = self.ensure_permission_granted()?;

        // Step 1: Pre-capture foreground window verification.
        let pre_info = self.backend.probe_foreground_window()?;
        let verified = verify_game_window(&pre_info, &request.policy)?;

        // Step 2: Single-window pixel capture (RAII RawWindowPixels zeroizes on drop).
        let raw_pixels = self.backend.capture_window_rgba(verified.window_id)?;

        // Step 3: Post-capture permission & revocation check (guards mid-capture revoke).
        let post_epoch = match self.ensure_permission_granted() {
            Ok(epoch) => epoch,
            Err(err) => {
                drop(raw_pixels);
                return Err(err);
            }
        };
        if post_epoch != pre_epoch {
            drop(raw_pixels);
            return Err(CaptureError::PermissionRevoked);
        }

        // Step 4: Post-capture TOCTOU foreground identity re-verification.
        let post_info = match self.backend.probe_foreground_window() {
            Ok(info) => info,
            Err(_) => {
                drop(raw_pixels);
                return Err(CaptureError::FocusChangedDuringCapture);
            }
        };
        if let Err(err) = verify_post_capture_same_window(&verified, &post_info, &request.policy) {
            drop(raw_pixels);
            return Err(err);
        }

        // Step 5: Bounded in-RAM downscale & encode (wipes raw buffer immediately).
        process_raw_frame(verified, raw_pixels, request.constraints)
    }

    fn ensure_platform_supported(&self) -> Result<(), CaptureError> {
        let cap = self.backend.capability();
        if !cap.is_supported() {
            return Err(match cap.platform {
                PlatformKind::Linux => CaptureError::UnsupportedDesktopOrCompositor(cap.reason),
                _ => CaptureError::UnsupportedPlatform(cap.reason),
            });
        }
        Ok(())
    }

    fn ensure_permission_granted(&self) -> Result<u64, CaptureError> {
        match self.backend.check_system_permission() {
            SystemPermissionStatus::Granted => {}
            SystemPermissionStatus::DeniedBySystem => {
                return Err(CaptureError::PermissionDeniedBySystem(
                    "OS privacy settings denied capture access".into(),
                ));
            }
            SystemPermissionStatus::Unsupported => {
                let cap = self.backend.capability();
                return Err(match cap.platform {
                    PlatformKind::Linux => CaptureError::UnsupportedDesktopOrCompositor(cap.reason),
                    _ => CaptureError::UnsupportedPlatform(cap.reason),
                });
            }
        }
        let epoch = self.permission_epoch.load(Ordering::Acquire);
        match self.app_permission.load(Ordering::Acquire) {
            PERM_GRANTED => Ok(epoch),
            PERM_REVOKED => Err(CaptureError::PermissionRevoked),
            _ => Err(CaptureError::PermissionNotGranted),
        }
    }
}

fn default_platform_backend() -> Box<dyn GameWindowCaptureBackend> {
    #[cfg(target_os = "windows")]
    {
        Box::new(windows_backend::WindowsGameCaptureBackend::new())
    }
    #[cfg(target_os = "linux")]
    {
        Box::new(linux::LinuxGameCaptureBackend::new())
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        Box::new(unsupported::UnsupportedGameCaptureBackend::new())
    }
}

/// Inspects the active platform's explicit capture capability without requesting permission
/// or capturing any pixels.
pub fn platform_capture_capability() -> CaptureCapability {
    default_platform_backend().capability()
}

/// Constructs the platform-appropriate [`GameCaptureService`] (starts fail-closed until
/// [`GameCaptureService::request_permission`] is explicitly called).
pub fn create_game_capture_service() -> GameCaptureService {
    GameCaptureService::with_backend(default_platform_backend())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    struct MockBackend {
        capability: CaptureCapability,
        sys_perm: Arc<Mutex<SystemPermissionStatus>>,
        probes: Mutex<VecDeque<Result<ForegroundWindowInfo, CaptureError>>>,
        on_capture: Option<Box<dyn Fn(u64) -> Result<RawWindowPixels, CaptureError> + Send + Sync>>,
    }

    impl GameWindowCaptureBackend for MockBackend {
        fn capability(&self) -> CaptureCapability {
            self.capability.clone()
        }

        fn check_system_permission(&self) -> SystemPermissionStatus {
            *self.sys_perm.lock().unwrap()
        }

        fn request_system_permission(&self) -> Result<SystemPermissionStatus, CaptureError> {
            let st = *self.sys_perm.lock().unwrap();
            if st == SystemPermissionStatus::DeniedBySystem {
                return Err(CaptureError::PermissionDeniedBySystem("denied".into()));
            }
            Ok(st)
        }

        fn probe_foreground_window(&self) -> Result<ForegroundWindowInfo, CaptureError> {
            self.probes
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| Err(CaptureError::DesktopCaptureForbidden))
        }

        fn capture_window_rgba(&self, window_id: u64) -> Result<RawWindowPixels, CaptureError> {
            if let Some(cb) = &self.on_capture {
                cb(window_id)
            } else {
                Ok(sample_gradient_pixels(640, 360))
            }
        }
    }

    fn supported_capability() -> CaptureCapability {
        CaptureCapability {
            platform: PlatformKind::Linux,
            display_server: DisplayServer::X11,
            desktop_environment: Some("MockX11".into()),
            support: CaptureSupport::Supported,
            permission_flow: PermissionFlowKind::ExplicitAppConsent,
            supports_window_isolation: true,
            supports_pre_post_foreground_verification: true,
            reason: "mock supported".into(),
        }
    }

    fn sample_game_window(window_id: u64, pid: u32) -> ForegroundWindowInfo {
        ForegroundWindowInfo {
            window_id,
            pid,
            process_name: "hollow_knight.x86_64".into(),
            executable_path: "/home/u/.local/share/Steam/steamapps/common/Hollow Knight/hollow_knight.x86_64".into(),
            command_line: None,
            window_class: "Hollow Knight".into(),
            window_title: "Hollow Knight".into(),
            bounds: WindowBounds {
                x: 0,
                y: 0,
                width: 1280,
                height: 720,
            },
            is_minimized: false,
            is_visible: true,
            is_cloaked: false,
            is_desktop_or_shell: false,
            is_protected_from_capture: false,
            is_d3d_fullscreen: false,
            window_steam_appid: None,
            window_steam_game_name: None,
        }
    }

    fn sample_gradient_pixels(w: u32, h: u32) -> RawWindowPixels {
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                rgba[i] = ((x * 255) / w.max(1)) as u8;
                rgba[i + 1] = ((y * 255) / h.max(1)) as u8;
                rgba[i + 2] = ((x + y) & 0xff) as u8;
                rgba[i + 3] = 255;
            }
        }
        RawWindowPixels::new(w, h, rgba).unwrap()
    }

    /// A successful capture followed by the supplied foreground identities.
    pub(crate) fn service_for_dispatch(pids: &[u32]) -> GameCaptureService {
        let probes = [5555, 5555].into_iter().chain(pids.iter().copied())
            .map(|pid| Ok(sample_game_window(0x2001, pid))).collect();
        GameCaptureService::with_backend(Box::new(MockBackend {
            capability: supported_capability(),
            sys_perm: Arc::new(Mutex::new(SystemPermissionStatus::Granted)),
            probes: Mutex::new(probes),
            on_capture: None,
        }))
    }

    #[test]
    fn fails_closed_until_permission_granted_and_immediately_after_revocation() {
        let win = sample_game_window(0x2001, 5555);
        let backend = MockBackend {
            capability: supported_capability(),
            sys_perm: Arc::new(Mutex::new(SystemPermissionStatus::Granted)),
            probes: Mutex::new(VecDeque::from([Ok(win.clone()), Ok(win.clone()), Ok(win.clone())])),
            on_capture: None,
        };
        let svc = GameCaptureService::with_backend(Box::new(backend));

        // 1. Default state is NotRequested -> fail closed!
        assert_eq!(svc.permission_state(), PermissionState::NotRequested);
        assert_eq!(
            svc.capture_foreground_game(&CaptureRequest::default()).unwrap_err(),
            CaptureError::PermissionNotGranted
        );

        // 2. Grant permission -> verified capture succeeds!
        assert_eq!(svc.request_permission(), Ok(PermissionState::Granted));
        let frame = svc
            .capture_foreground_game(&CaptureRequest::for_game("Hollow Knight"))
            .unwrap();
        assert_eq!(frame.window.game_name, "Hollow Knight");
        assert!(frame.width <= DEFAULT_MAX_DIMENSION);
        assert!(frame.byte_len() <= DEFAULT_MAX_ENCODED_BYTES);

        // 3. Revoke permission -> immediate fail closed!
        svc.revoke_permission();
        assert_eq!(svc.permission_state(), PermissionState::Revoked);
        assert_eq!(
            svc.capture_foreground_game(&CaptureRequest::default()).unwrap_err(),
            CaptureError::PermissionRevoked
        );
    }

    #[test]
    fn mid_capture_focus_switch_discards_frame_and_fails_closed() {
        let game = sample_game_window(0x2001, 5555);
        let mut browser = sample_game_window(0x9999, 8888);
        browser.process_name = "firefox".into();
        browser.executable_path = "/usr/lib/firefox/firefox".into();
        browser.window_title = "Online Banking - Mozilla Firefox".into();

        let backend = MockBackend {
            capability: supported_capability(),
            sys_perm: Arc::new(Mutex::new(SystemPermissionStatus::Granted)),
            probes: Mutex::new(VecDeque::from([Ok(game), Ok(browser)])),
            on_capture: None,
        };
        let svc = GameCaptureService::with_backend(Box::new(backend));
        svc.request_permission().unwrap();

        let err = svc
            .capture_foreground_game(&CaptureRequest::default())
            .unwrap_err();
        assert_eq!(err, CaptureError::FocusChangedDuringCapture);
    }

    #[test]
    fn mid_capture_system_permission_revocation_fails_closed() {
        let game = sample_game_window(0x2001, 5555);
        let sys_perm = Arc::new(Mutex::new(SystemPermissionStatus::Granted));
        let sys_perm_cb = Arc::clone(&sys_perm);

        let backend = MockBackend {
            capability: supported_capability(),
            sys_perm,
            probes: Mutex::new(VecDeque::from([Ok(game.clone()), Ok(game)])),
            on_capture: Some(Box::new(move |_| {
                // Simulate OS privacy toggle turned off while frame is being read!
                *sys_perm_cb.lock().unwrap() = SystemPermissionStatus::DeniedBySystem;
                Ok(sample_gradient_pixels(320, 180))
            })),
        };
        let svc = GameCaptureService::with_backend(Box::new(backend));
        svc.request_permission().unwrap();

        let err = svc
            .capture_foreground_game(&CaptureRequest::default())
            .unwrap_err();
        assert!(matches!(err, CaptureError::PermissionDeniedBySystem(_)));
    }

    #[test]
    fn mid_capture_app_revocation_epoch_mismatch_fails_closed() {
        let game = sample_game_window(0x2001, 5555);
        let svc_slot: Arc<Mutex<Option<Arc<GameCaptureService>>>> = Arc::new(Mutex::new(None));
        let svc_slot_cb = Arc::clone(&svc_slot);

        let backend = MockBackend {
            capability: supported_capability(),
            sys_perm: Arc::new(Mutex::new(SystemPermissionStatus::Granted)),
            probes: Mutex::new(VecDeque::from([Ok(game.clone()), Ok(game)])),
            on_capture: Some(Box::new(move |_| {
                // Simulate user clicking "Disable Game Vision" mid-capture and re-enabling
                // before post-check: the permission epoch still changed!
                if let Some(svc) = svc_slot_cb.lock().unwrap().as_ref() {
                    svc.revoke_permission();
                }
                Ok(sample_gradient_pixels(320, 180))
            })),
        };
        let svc = Arc::new(GameCaptureService::with_backend(Box::new(backend)));
        *svc_slot.lock().unwrap() = Some(Arc::clone(&svc));
        svc.request_permission().unwrap();

        let err = svc
            .capture_foreground_game(&CaptureRequest::default())
            .unwrap_err();
        assert_eq!(err, CaptureError::PermissionRevoked);
        *svc_slot.lock().unwrap() = None;
    }

    #[test]
    fn live_platform_capability_is_self_consistent() {
        let cap = platform_capture_capability();
        assert!(!cap.reason.trim().is_empty());
        let svc = create_game_capture_service();
        assert_eq!(svc.capability(), cap);
        if cap.is_supported() {
            assert_eq!(svc.permission_state(), PermissionState::NotRequested);
            assert_eq!(
                svc.capture_foreground_game(&CaptureRequest::default()).unwrap_err(),
                CaptureError::PermissionNotGranted
            );
        } else {
            assert_eq!(svc.permission_state(), PermissionState::Unsupported);
            assert!(svc.request_permission().is_err());
            assert!(svc.capture_foreground_game(&CaptureRequest::default()).is_err());
        }
    }

    #[test]
    fn unsupported_compositor_fails_closed_on_permission_and_capture() {
        let backend = MockBackend {
            capability: CaptureCapability {
                platform: PlatformKind::Linux,
                display_server: DisplayServer::Wayland,
                desktop_environment: Some("KDE".into()),
                support: CaptureSupport::Unsupported,
                permission_flow: PermissionFlowKind::XdgScreenCastPortalRequired,
                supports_window_isolation: false,
                supports_pre_post_foreground_verification: false,
                reason: "Wayland compositor isolates foreground window ownership".into(),
            },
            sys_perm: Arc::new(Mutex::new(SystemPermissionStatus::Unsupported)),
            probes: Mutex::new(VecDeque::new()),
            on_capture: None,
        };
        let svc = GameCaptureService::with_backend(Box::new(backend));
        assert_eq!(svc.permission_state(), PermissionState::Unsupported);
        assert!(matches!(
            svc.request_permission(),
            Err(CaptureError::UnsupportedDesktopOrCompositor(_))
        ));
        assert!(matches!(
            svc.capture_foreground_game(&CaptureRequest::default()),
            Err(CaptureError::UnsupportedDesktopOrCompositor(_))
        ));
    }

    /// Live end-to-end X11 test using headless `Xvfb` (when `Xvfb` is installed on Linux):
    /// creates a real X11 window with `_NET_ACTIVE_WINDOW`, `_NET_WM_PID`, `WM_CLASS=steam_app_413150`,
    /// paints real colored rectangles into it, and exercises the actual `LinuxGameCaptureBackend`
    /// end-to-end (including verifying that an overlapping sibling window fails closed!).
    #[cfg(target_os = "linux")]
    #[test]
    fn live_x11_xvfb_single_window_capture_and_fail_closed_checks() {
        use std::process::{Command, Stdio};
        use std::time::Duration;
        use x11rb::connection::Connection;
        use x11rb::protocol::xproto::{
            self, AtomEnum, ConnectionExt as _, CreateGCAux, CreateWindowAux, PropMode, Rectangle,
            WindowClass,
        };
        use x11rb::rust_connection::RustConnection;
        use x11rb::wrapper::ConnectionExt as _;

        // Skip gracefully on minimal CI containers without Xvfb.
        if Command::new("Xvfb").arg("-help").output().is_err() {
            return;
        }

        // Pick a unique display number derived from PID to avoid collisions.
        let display_num = 100 + (std::process::id() % 800);
        let display_str = format!(":{display_num}");
        let xvfb = Command::new("Xvfb")
            .args([&display_str, "-screen", "0", "800x600x24", "-nolisten", "tcp"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn Xvfb");

        struct KillChild(std::process::Child);
        impl Drop for KillChild {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let _xvfb_guard = KillChild(xvfb);

        // Wait up to 3s for Xvfb socket to accept connections.
        let mut conn_opt = None;
        for _ in 0..60 {
            if let Ok(c) = RustConnection::connect(Some(&display_str)) {
                conn_opt = Some(c);
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let (conn, screen_num) = conn_opt.expect("connect to Xvfb");
        let screen = &conn.setup().roots[screen_num];
        let root = screen.root;

        // Spawn a harmless dummy child process (`sleep 30`) so the window has a real, non-self
        // `/proc/<pid>/exe` (and never triggers self-PID rejection!).
        let dummy_proc = Command::new("sleep")
            .arg("30")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn dummy process");
        let dummy_pid = dummy_proc.id();
        let _dummy_guard = KillChild(dummy_proc);

        let atom_active = conn
            .intern_atom(false, b"_NET_ACTIVE_WINDOW")
            .unwrap()
            .reply()
            .unwrap()
            .atom;
        let atom_pid = conn
            .intern_atom(false, b"_NET_WM_PID")
            .unwrap()
            .reply()
            .unwrap()
            .atom;
        let atom_name = conn
            .intern_atom(false, b"_NET_WM_NAME")
            .unwrap()
            .reply()
            .unwrap()
            .atom;
        let atom_utf8 = conn
            .intern_atom(false, b"UTF8_STRING")
            .unwrap()
            .reply()
            .unwrap()
            .atom;

        // Create and map a 320x200 game window at (40, 40).
        let win = conn.generate_id().unwrap();
        conn.create_window(
            screen.root_depth,
            win,
            root,
            40,
            40,
            320,
            200,
            0,
            WindowClass::INPUT_OUTPUT,
            screen.root_visual,
            &CreateWindowAux::new().background_pixel(0x00112233),
        )
        .unwrap();
        conn.change_property32(PropMode::REPLACE, win, atom_pid, AtomEnum::CARDINAL, &[dummy_pid])
            .unwrap();
        conn.change_property8(
            PropMode::REPLACE,
            win,
            AtomEnum::WM_CLASS,
            AtomEnum::STRING,
            b"steam_app_413150\0steam_app_413150\0",
        )
        .unwrap();
        conn.change_property8(
            PropMode::REPLACE,
            win,
            atom_name,
            atom_utf8,
            b"Stardew Valley",
        )
        .unwrap();
        conn.change_property32(PropMode::REPLACE, root, atom_active, AtomEnum::WINDOW, &[win])
            .unwrap();
        conn.map_window(win).unwrap();

        // Paint distinct colored bars into the window so it is non-blank.
        let gc = conn.generate_id().unwrap();
        conn.create_gc(gc, win, &CreateGCAux::new().foreground(0x00ff4488))
            .unwrap();
        conn.poly_fill_rectangle(
            win,
            gc,
            &[Rectangle {
                x: 0,
                y: 0,
                width: 160,
                height: 200,
            }],
        )
        .unwrap();
        conn.change_gc(gc, &xproto::ChangeGCAux::new().foreground(0x0022ccaa))
            .unwrap();
        conn.poly_fill_rectangle(
            win,
            gc,
            &[Rectangle {
                x: 160,
                y: 0,
                width: 160,
                height: 200,
            }],
        )
        .unwrap();
        conn.flush().unwrap();

        // Exercise the REAL LinuxGameCaptureBackend against Xvfb!
        let svc = GameCaptureService::with_backend(Box::new(
            linux::LinuxGameCaptureBackend::for_x11_display(display_str.clone()),
        ));
        assert!(svc.capability().is_supported());
        assert_eq!(svc.request_permission(), Ok(PermissionState::Granted));

        let mut req = CaptureRequest::for_game("Stardew Valley");
        req.constraints.max_dimension = 160;
        req.constraints.max_encoded_bytes = 64 * 1024;
        let frame = svc.capture_foreground_game(&req).expect("capture Xvfb game window");
        assert_eq!(frame.window.window_id, win as u64);
        assert_eq!(frame.window.pid, dummy_pid);
        assert_eq!(frame.window.match_reason, GameMatchReason::SteamWindowAppId(413150));
        assert_eq!(frame.source_width, 320);
        assert_eq!(frame.source_height, 200);
        assert_eq!(frame.width, 160);
        assert_eq!(frame.height, 100);
        assert!(frame.byte_len() > 100 && frame.byte_len() <= 64 * 1024);

        // Decode the in-RAM JPEG to verify accurate RGB channel-mask extraction
        // (left half painted 0x00ff4488, right half painted 0x0022ccaa).
        let decoded = image::load_from_memory(frame.encoded_bytes())
            .expect("valid JPEG")
            .to_rgb8();
        let left = decoded.get_pixel(30, 50).0;
        let right = decoded.get_pixel(130, 50).0;
        assert!(left[0] > 200 && left[1] < 110 && left[2] > 90, "left pixel={left:?}");
        assert!(right[0] < 80 && right[1] > 170 && right[2] > 130, "right pixel={right:?}");

        // Now map an overlapping sibling window above the game window -> MUST fail closed
        // with WindowOccludedOrUncomposited rather than leaking the overlapping window!
        let overlay = conn.generate_id().unwrap();
        conn.create_window(
            screen.root_depth,
            overlay,
            root,
            100,
            80,
            120,
            90,
            0,
            WindowClass::INPUT_OUTPUT,
            screen.root_visual,
            &CreateWindowAux::new().background_pixel(0x00ffffff),
        )
        .unwrap();
        conn.map_window(overlay).unwrap();
        conn.flush().unwrap();

        let err = svc.capture_foreground_game(&req).unwrap_err();
        assert!(
            matches!(err, CaptureError::WindowOccludedOrUncomposited(_)),
            "expected occlusion rejection, got {err:?}"
        );
        conn.unmap_window(overlay).unwrap();

        // Change active window class to non-game browser -> MUST fail closed with NotAGameWindow!
        conn.change_property8(
            PropMode::REPLACE,
            win,
            AtomEnum::WM_CLASS,
            AtomEnum::STRING,
            b"firefox\0firefox\0",
        )
        .unwrap();
        conn.change_property8(
            PropMode::REPLACE,
            win,
            atom_name,
            atom_utf8,
            b"Stardew Valley Wiki - Mozilla Firefox",
        )
        .unwrap();
        conn.flush().unwrap();
        assert!(matches!(
            svc.capture_foreground_game(&CaptureRequest::default()),
            Err(CaptureError::NotAGameWindow(_))
        ));

        // Remove _NET_WM_PID -> MUST fail closed with AmbiguousOwnership!
        conn.delete_property(win, atom_pid).unwrap();
        conn.flush().unwrap();
        assert!(matches!(
            svc.capture_foreground_game(&CaptureRequest::default()),
            Err(CaptureError::AmbiguousOwnership(_))
        ));

        // Point _NET_ACTIVE_WINDOW to root -> MUST fail closed with DesktopCaptureForbidden!
        conn.change_property32(PropMode::REPLACE, root, atom_active, AtomEnum::WINDOW, &[root])
            .unwrap();
        conn.flush().unwrap();
        assert_eq!(
            svc.capture_foreground_game(&req).unwrap_err(),
            CaptureError::DesktopCaptureForbidden
        );
    }
}
