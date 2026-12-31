//! Cross-platform OS abstractions (SOLID: DIP, SRP, OCP).
//!
//! - `game_capture`: Isolated, fail-closed single-window visual game capture backend
//!   for Windows, Linux, and explicit unsupported-platform reporting.
//! - `FramePresenter` / `OverlayDecorator` / `create_unix_backend` (Unix only):
//!   decouples software rendering and overlay behaviors from Linux Wayland / X11 / macOS.

// `src/main.rs` also compiles `mod platform;` privately on Unix for `window_unix.rs`;
// allow dead_code here so the binary target stays warning-free while `lib.rs` exports
// `chibi_companion::platform::game_capture` publicly for the AI core.
#[allow(dead_code, unused_imports)]
pub mod game_capture;

#[cfg(not(windows))]
use std::rc::Rc;
#[cfg(not(windows))]
use winit::window::Window;

#[cfg(not(windows))]
pub mod softbuffer_backend;
#[cfg(target_os = "linux")]
pub mod wayland;

/// Strategy trait for presenting a rendered premultiplied `0xAARRGGBB` frame.
#[cfg(not(windows))]
pub trait FramePresenter {
    fn present(&mut self, width: u32, height: u32, draw: &mut dyn FnMut(&mut [u32])) -> bool;
}

/// Adapter trait for OS-specific overlay behaviors (always-on-top, skip taskbar, positioning).
#[cfg(not(windows))]
pub trait OverlayDecorator {
    fn configure_overlay(&mut self, always_on_top: bool);
    fn set_position(&mut self, x: i32, y: i32) -> bool;
    /// Returns `true` when the compositor ignores `winit::Window::drag_window()` on
    /// overlay roles (e.g. KDE Plasma Wayland `OnScreenDisplay`) and the app should
    /// instead drive window position directly via `set_position()` during pointer drags.
    fn supports_direct_drag(&self) -> bool {
        false
    }
}

/// Composed runtime backend returned by the platform factory.
#[cfg(not(windows))]
pub struct UnixDisplayBackend {
    pub presenter: Box<dyn FramePresenter>,
    pub overlay: Box<dyn OverlayDecorator>,
}

/// Factory: selects the best available presenter & overlay adapter for the active display server.
#[cfg(not(windows))]
pub fn create_unix_backend(window: Rc<Window>) -> UnixDisplayBackend {
    #[cfg(target_os = "linux")]
    if let Some((presenter, overlay)) = wayland::try_create_wayland_backend(window.clone()) {
        return UnixDisplayBackend {
            presenter: Box::new(presenter),
            overlay: Box::new(overlay),
        };
    }

    let (presenter, overlay) = softbuffer_backend::create_softbuffer_backend(window);
    UnixDisplayBackend {
        presenter: Box::new(presenter),
        overlay: Box::new(overlay),
    }
}
