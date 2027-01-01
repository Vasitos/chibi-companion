//! macOS & Linux X11 backend using `softbuffer` + `winit` native window APIs.

use std::num::NonZeroU32;
use std::rc::Rc;

use softbuffer::{Context, Surface};
use winit::dpi::PhysicalPosition;
use winit::window::{Window, WindowLevel};

use super::{FramePresenter, OverlayDecorator};

pub struct SoftbufferPresenter {
    _context: Option<Context<Rc<Window>>>,
    surface: Option<Surface<Rc<Window>, Rc<Window>>>,
}

impl FramePresenter for SoftbufferPresenter {
    fn present(&mut self, width: u32, height: u32, draw: &mut dyn FnMut(&mut [u32])) -> bool {
        let Some(surface) = self.surface.as_mut() else {
            return false;
        };
        let (Some(nw), Some(nh)) = (
            NonZeroU32::new(width.max(1)),
            NonZeroU32::new(height.max(1)),
        ) else {
            return false;
        };
        let _ = surface.resize(nw, nh);
        if let Ok(mut buffer) = surface.buffer_mut() {
            draw(&mut buffer);
            let _ = buffer.present();
            return true;
        }
        false
    }
}

pub struct WinitOverlayAdapter {
    #[cfg(target_os = "linux")]
    x11: Option<(x11rb::rust_connection::RustConnection, usize)>,
    window: Rc<Window>,
}

impl OverlayDecorator for WinitOverlayAdapter {
    // Keep X11's implicit button grab. WM moveresize ungrabs the pointer and
    // the manager can consume ButtonRelease, leaving the model stuck in Drag.
    #[cfg(target_os = "linux")]
    fn supports_direct_drag(&self) -> bool {
        self.x11.is_some()
    }

    #[cfg(target_os = "linux")]
    fn desktop_pointer(&self) -> Option<(f32, f32)> {
        use x11rb::{connection::Connection, protocol::xproto::ConnectionExt};
        let (conn, screen) = self.x11.as_ref()?;
        let root = conn.setup().roots.get(*screen)?.root;
        let p = conn.query_pointer(root).ok()?.reply().ok()?;
        p.same_screen.then_some((p.root_x as f32, p.root_y as f32))
    }

    fn configure_overlay(&mut self, always_on_top: bool) {
        let level = if always_on_top {
            WindowLevel::AlwaysOnTop
        } else {
            WindowLevel::Normal
        };
        self.window.set_window_level(level);
    }

    fn set_position(&mut self, x: i32, y: i32) -> bool {
        self.window.set_outer_position(PhysicalPosition::new(x, y));
        true
    }
}

pub fn create_softbuffer_backend(window: Rc<Window>) -> (SoftbufferPresenter, WinitOverlayAdapter) {
    let context = Context::new(window.clone()).ok();
    let surface = context
        .as_ref()
        .and_then(|ctx| Surface::new(ctx, window.clone()).ok());
    (
        SoftbufferPresenter {
            _context: context,
            surface,
        },
        WinitOverlayAdapter {
            #[cfg(target_os = "linux")]
            x11: {
                use raw_window_handle::{HasWindowHandle, RawWindowHandle};
                match window.window_handle().map(|h| h.as_raw()) {
                    Ok(RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_)) => {
                        x11rb::connect(None).ok()
                    }
                    _ => None,
                }
            },
            window,
        },
    )
}
