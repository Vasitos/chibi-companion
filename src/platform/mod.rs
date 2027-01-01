//! Cross-platform OS abstractions (SOLID: DIP, SRP, OCP).
//!
//! - `game_capture`: Isolated, fail-closed single-window visual game capture backend
//!   for Windows, Linux, and explicit unsupported-platform reporting.
//! - `FramePresenter` / `OverlayDecorator` / `create_unix_backend` (Unix only):
//!   decouples software rendering and overlay behaviors from Linux Wayland / X11 / macOS.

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
    /// Keep the implicit button grab and position the overlay ourselves on
    /// X11 and KDE Plasma overlays. Other backends delegate to the compositor.
    fn supports_direct_drag(&self) -> bool {
        false
    }
    /// Physical desktop pointer coordinates when the display server exposes them.
    fn desktop_pointer(&self) -> Option<(f32, f32)> {
        None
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
