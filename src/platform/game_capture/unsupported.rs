//! Explicit unsupported-platform fallback backend (macOS and other OSes).
//!
//! Always reports explicit capability metadata and fails closed without ever taking
//! desktop/monitor screenshots.

use super::frame::RawWindowPixels;
use super::ownership::ForegroundWindowInfo;
use super::{
    CaptureCapability, CaptureError, CaptureSupport, DisplayServer, GameWindowCaptureBackend,
    PermissionFlowKind, PlatformKind, SystemPermissionStatus,
};

pub(crate) struct UnsupportedGameCaptureBackend;

impl UnsupportedGameCaptureBackend {
    pub fn new() -> Self {
        Self
    }
}

impl GameWindowCaptureBackend for UnsupportedGameCaptureBackend {
    fn capability(&self) -> CaptureCapability {
        #[cfg(target_os = "macos")]
        {
            CaptureCapability {
                platform: PlatformKind::MacOs,
                display_server: DisplayServer::Quartz,
                desktop_environment: Some("macOS WindowServer".to_string()),
                support: CaptureSupport::Unsupported,
                permission_flow: PermissionFlowKind::MacOsScreenRecording,
                supports_window_isolation: false,
                supports_pre_post_foreground_verification: false,
                reason: "macOS game window capture is not yet implemented; requires \
                         CGRequestScreenCaptureAccess() and ScreenCaptureKit single-window \
                         SCContentFilter(desktopIndependentWindow:) (failing closed)."
                    .to_string(),
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            CaptureCapability {
                platform: PlatformKind::Other,
                display_server: DisplayServer::HeadlessOrUnknown,
                desktop_environment: None,
                support: CaptureSupport::Unsupported,
                permission_flow: PermissionFlowKind::None,
                supports_window_isolation: false,
                supports_pre_post_foreground_verification: false,
                reason: "Verified single-window game capture is not supported on this OS \
                         (failing closed)."
                    .to_string(),
            }
        }
    }

    fn check_system_permission(&self) -> SystemPermissionStatus {
        SystemPermissionStatus::Unsupported
    }

    fn request_system_permission(&self) -> Result<SystemPermissionStatus, CaptureError> {
        Err(CaptureError::UnsupportedPlatform(self.capability().reason))
    }

    fn probe_foreground_window(&self) -> Result<ForegroundWindowInfo, CaptureError> {
        Err(CaptureError::UnsupportedPlatform(self.capability().reason))
    }

    fn capture_window_rgba(&self, _window_id: u64) -> Result<RawWindowPixels, CaptureError> {
        Err(CaptureError::UnsupportedPlatform(self.capability().reason))
    }
}
