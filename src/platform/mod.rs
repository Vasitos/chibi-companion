//! Cross-platform window presentation & overlay abstractions (SOLID: DIP, SRP, OCP).
//!
//! - `FramePresenter` (Strategy pattern): decouples software rendering from how
//!   each OS/display-server presents 32-bit premultiplied `0xAARRGGBB` frames.
//! - `OverlayDecorator` (Adapter pattern): decouples the window event loop from
//!   OS-specific always-on-top, skip-taskbar, and absolute screen positioning APIs.
//! - `create_unix_backend` (Factory pattern): selects the optimal backend at runtime
//!   (Linux Wayland ARGB8888 + KDE Plasma Shell overlay, or macOS/X11 softbuffer)
//!   without ever touching the Windows Win32 implementation in `src/window.rs`.

use std::rc::Rc;
use winit::window::Window;

pub mod softbuffer_backend;
#[cfg(target_os = "linux")]
pub mod wayland;

/// Strategy trait for presenting a rendered premultiplied `0xAARRGGBB` frame.
pub trait FramePresenter {
    fn present(&mut self, width: u32, height: u32, draw: &mut dyn FnMut(&mut [u32])) -> bool;
}

/// Adapter trait for OS-specific overlay behaviors (always-on-top, skip taskbar, positioning).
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
pub struct UnixDisplayBackend {
    pub presenter: Box<dyn FramePresenter>,
    pub overlay: Box<dyn OverlayDecorator>,
}

/// Factory: selects the best available presenter & overlay adapter for the active display server.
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
