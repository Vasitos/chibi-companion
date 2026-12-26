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
        let (Some(nw), Some(nh)) = (NonZeroU32::new(width.max(1)), NonZeroU32::new(height.max(1)))
        else {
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
    window: Rc<Window>,
}

impl OverlayDecorator for WinitOverlayAdapter {
    fn configure_overlay(&mut self, always_on_top: bool) {
        let level = if always_on_top {
            WindowLevel::AlwaysOnTop
        } else {
            WindowLevel::Normal
        };
        self.window.set_window_level(level);
    }

    fn set_position(&mut self, x: i32, y: i32) -> bool {
        self.window
            .set_outer_position(PhysicalPosition::new(x, y));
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
        WinitOverlayAdapter { window },
    )
}
