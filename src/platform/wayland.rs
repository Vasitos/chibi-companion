//! Native Linux Wayland backend:
//! - `WaylandArgbPresenter` (`FramePresenter`): submits premultiplied `0xAARRGGBB`
//!   frames via `wl_shm::Format::Argb8888` for true 32-bit per-pixel transparency.
//! - `WaylandOverlayAdapter` (`OverlayDecorator`): binds `org_kde_plasma_shell` when
//!   running on KDE Plasma Wayland to keep the companion always-on-top (`OnScreenDisplay`),
//!   hidden from taskbar/Alt-Tab, and positionable at exact `(x, y)` desktop coordinates.

use std::cell::RefCell;
use std::fs::OpenOptions;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsFd;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use memmap2::MmapMut;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use wayland_client::backend::{Backend, ObjectId};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_buffer, wl_registry, wl_shm, wl_shm_pool, wl_surface};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle};
use wayland_protocols_plasma::plasma_shell::client::{
    org_kde_plasma_shell, org_kde_plasma_surface,
};
use winit::dpi::PhysicalPosition;
use winit::window::{Window, WindowLevel};

use super::{FramePresenter, OverlayDecorator};

static SHM_COUNTER: AtomicU64 = AtomicU64::new(0);

struct ShmState;

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for ShmState {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_shm::WlShm, ()> for ShmState {
    fn event(
        _: &mut Self,
        _: &wl_shm::WlShm,
        _: wl_shm::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_shm_pool::WlShmPool, ()> for ShmState {
    fn event(
        _: &mut Self,
        _: &wl_shm_pool::WlShmPool,
        _: wl_shm_pool::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_buffer::WlBuffer, Arc<AtomicBool>> for ShmState {
    fn event(
        _: &mut Self,
        _: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        released: &Arc<AtomicBool>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event {
            released.store(true, Ordering::Release);
        }
    }
}

impl Dispatch<org_kde_plasma_shell::OrgKdePlasmaShell, ()> for ShmState {
    fn event(
        _: &mut Self,
        _: &org_kde_plasma_shell::OrgKdePlasmaShell,
        _: org_kde_plasma_shell::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<org_kde_plasma_surface::OrgKdePlasmaSurface, ()> for ShmState {
    fn event(
        _: &mut Self,
        _: &org_kde_plasma_surface::OrgKdePlasmaSurface,
        _: org_kde_plasma_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

struct ShmSlot {
    file: std::fs::File,
    map: MmapMut,
    pool: wl_shm_pool::WlShmPool,
    pool_size: i32,
    buffer: wl_buffer::WlBuffer,
    width: i32,
    height: i32,
    released: Arc<AtomicBool>,
}

impl ShmSlot {
    fn new(
        shm: &wl_shm::WlShm,
        qh: &QueueHandle<ShmState>,
        width: i32,
        height: i32,
    ) -> Option<Self> {
        let pool_size = ((width.max(1) as u32)
            .saturating_mul(height.max(1) as u32)
            .saturating_mul(4))
        .next_power_of_two() as i32;

        let file = create_unlinked_shm_file(pool_size as u64)?;
        let map = unsafe { MmapMut::map_mut(&file).ok()? };
        let pool = shm.create_pool(file.as_fd(), pool_size, qh, ());
        let released = Arc::new(AtomicBool::new(true));
        let buffer = pool.create_buffer(
            0,
            width,
            height,
            width * 4,
            wl_shm::Format::Argb8888,
            qh,
            released.clone(),
        );

        Some(Self {
            file,
            map,
            pool,
            pool_size,
            buffer,
            width,
            height,
            released,
        })
    }

    fn ensure_size(&mut self, qh: &QueueHandle<ShmState>, width: i32, height: i32) -> bool {
        if self.width == width && self.height == height {
            return true;
        }
        self.buffer.destroy();
        let needed = ((width.max(1) as u32)
            .saturating_mul(height.max(1) as u32)
            .saturating_mul(4))
        .next_power_of_two() as i32;
        if needed > self.pool_size {
            if self.file.set_len(needed as u64).is_err() {
                return false;
            }
            self.pool.resize(needed);
            let Ok(new_map) = (unsafe { MmapMut::map_mut(&self.file) }) else {
                return false;
            };
            self.map = new_map;
            self.pool_size = needed;
        }
        self.buffer = self.pool.create_buffer(
            0,
            width,
            height,
            width * 4,
            wl_shm::Format::Argb8888,
            qh,
            self.released.clone(),
        );
        self.width = width;
        self.height = height;
        true
    }

    fn pixels_u32_mut(&mut self) -> &mut [u32] {
        let len = (self.width as usize) * (self.height as usize);
        unsafe { std::slice::from_raw_parts_mut(self.map.as_mut_ptr() as *mut u32, len) }
    }
}

impl Drop for ShmSlot {
    fn drop(&mut self) {
        self.buffer.destroy();
        self.pool.destroy();
    }
}

fn create_unlinked_shm_file(size: u64) -> Option<std::fs::File> {
    let dir = if PathBuf::from("/dev/shm").is_dir() {
        PathBuf::from("/dev/shm")
    } else {
        std::env::temp_dir()
    };
    let pid = std::process::id();
    for _ in 0..8 {
        let seq = SHM_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = dir.join(format!("chibi-companion-wl-{pid}-{seq}.shm"));
        if let Ok(file) = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
        {
            let _ = std::fs::remove_file(&path);
            if file.set_len(size).is_ok() {
                return Some(file);
            }
        }
    }
    None
}

struct SharedWaylandCore {
    _conn: Connection,
    event_queue: EventQueue<ShmState>,
    qh: QueueHandle<ShmState>,
    shm: wl_shm::WlShm,
    surface: wl_surface::WlSurface,
    plasma_surface: Option<org_kde_plasma_surface::OrgKdePlasmaSurface>,
}

pub struct WaylandArgbPresenter {
    core: Rc<RefCell<SharedWaylandCore>>,
    slots: Option<(ShmSlot, ShmSlot)>,
}

impl FramePresenter for WaylandArgbPresenter {
    fn present(&mut self, width: u32, height: u32, draw: &mut dyn FnMut(&mut [u32])) -> bool {
        let Ok(w) = i32::try_from(width.max(1)) else {
            return false;
        };
        let Ok(h) = i32::try_from(height.max(1)) else {
            return false;
        };

        let mut core = self.core.borrow_mut();
        let _ = core.event_queue.dispatch_pending(&mut ShmState);

        if self.slots.is_none() {
            let Some(a) = ShmSlot::new(&core.shm, &core.qh, w, h) else {
                return false;
            };
            let Some(b) = ShmSlot::new(&core.shm, &core.qh, w, h) else {
                return false;
            };
            self.slots = Some((a, b));
        }

        let Some((front, back)) = self.slots.as_mut() else {
            return false;
        };

        if !back.released.load(Ordering::Acquire) && front.released.load(Ordering::Acquire) {
            std::mem::swap(front, back);
        }

        if !back.ensure_size(&core.qh, w, h) {
            return false;
        }

        draw(back.pixels_u32_mut());
        back.released.store(false, Ordering::Release);

        core.surface.attach(Some(&back.buffer), 0, 0);
        if core.surface.version() >= 4 {
            core.surface.damage_buffer(0, 0, w, h);
        } else {
            core.surface.damage(0, 0, i32::MAX, i32::MAX);
        }
        core.surface.commit();
        let _ = core.event_queue.flush();

        std::mem::swap(front, back);
        true
    }
}

pub struct WaylandOverlayAdapter {
    window: Rc<Window>,
    core: Rc<RefCell<SharedWaylandCore>>,
}

impl OverlayDecorator for WaylandOverlayAdapter {
    fn configure_overlay(&mut self, always_on_top: bool) {
        let level = if always_on_top {
            WindowLevel::AlwaysOnTop
        } else {
            WindowLevel::Normal
        };
        self.window.set_window_level(level);

        let core = self.core.borrow();
        if let Some(ps) = &core.plasma_surface {
            let role = if always_on_top {
                org_kde_plasma_surface::Role::Onscreendisplay
            } else {
                org_kde_plasma_surface::Role::Normal
            };
            ps.set_role(role.into());
            if ps.version() >= 2 {
                ps.set_skip_taskbar(1);
            }
            if ps.version() >= 5 {
                ps.set_skip_switcher(1);
            }
            core.surface.commit();
            let _ = core.event_queue.flush();
        }
    }

    fn set_position(&mut self, x: i32, y: i32) -> bool {
        let core = self.core.borrow();
        if let Some(ps) = &core.plasma_surface {
            // Plasma takes logical desktop coordinates. Winit supplies the
            // output origin at the output scale, which may differ from the
            // window's fractional scale.
            let scale = self.window.scale_factor();
            let (origin, output_scale) = self
                .window
                .current_monitor()
                .map(|m| (m.position(), m.scale_factor()))
                .unwrap_or((PhysicalPosition::new(0, 0), scale));
            ps.set_position(
                plasma_coordinate(x, origin.x, output_scale, scale),
                plasma_coordinate(y, origin.y, output_scale, scale),
            );
            core.surface.commit();
            let _ = core.event_queue.flush();
            return true;
        }
        self.window.set_outer_position(PhysicalPosition::new(x, y));
        false
    }

    fn supports_direct_drag(&self) -> bool {
        self.core.borrow().plasma_surface.is_some()
    }
}

pub fn try_create_wayland_backend(
    window: Rc<Window>,
) -> Option<(WaylandArgbPresenter, WaylandOverlayAdapter)> {
    let RawDisplayHandle::Wayland(wd) = window.display_handle().ok()?.as_raw() else {
        return None;
    };
    let RawWindowHandle::Wayland(ww) = window.window_handle().ok()?.as_raw() else {
        return None;
    };

    let backend = unsafe { Backend::from_foreign_display(wd.display.as_ptr().cast()) };
    let conn = Connection::from_backend(backend);
    let (globals, event_queue) = registry_queue_init::<ShmState>(&conn).ok()?;
    let qh = event_queue.handle();
    let shm: wl_shm::WlShm = globals.bind(&qh, 1..=1, ()).ok()?;

    let surf_id = unsafe {
        ObjectId::from_ptr(
            wl_surface::WlSurface::interface(),
            ww.surface.as_ptr().cast(),
        )
        .ok()?
    };
    let surface = wl_surface::WlSurface::from_id(&conn, surf_id).ok()?;

    let plasma_surface = globals
        .bind::<org_kde_plasma_shell::OrgKdePlasmaShell, _, _>(&qh, 1..=8, ())
        .ok()
        .map(|shell| shell.get_surface(&surface, &qh, ()));

    let core = Rc::new(RefCell::new(SharedWaylandCore {
        _conn: conn,
        event_queue,
        qh,
        shm,
        surface,
        plasma_surface,
    }));

    Some((
        WaylandArgbPresenter {
            core: core.clone(),
            slots: None,
        },
        WaylandOverlayAdapter { window, core },
    ))
}

fn plasma_coordinate(value: i32, origin: i32, output_scale: f64, scale: f64) -> i32 {
    (origin as f64 / output_scale + (value - origin) as f64 / scale).round() as i32
}

#[test]
fn plasma_positions_use_logical_pixels_relative_to_output() {
    assert_eq!(plasma_coordinate(600, 0, 2., 1.5), 400);
    assert_eq!(plasma_coordinate(-3540, -3840, 2., 1.5), -1720);
}
