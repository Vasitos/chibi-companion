//! Native Linux Wayland 32-bit ARGB8888 transparent surface presenter.
//!
//! `softbuffer 0.4` hardcodes `wl_shm::Format::Xrgb8888` on Wayland, which forces
//! an opaque black background even when `winit` creates a transparent window.
//! This module binds `wl_shm` on the foreign Wayland display and submits
//! premultiplied `0xAARRGGBB` buffers using `wl_shm::Format::Argb8888` so the
//! chibi floats over the desktop with true per-pixel transparency.

use std::fs::OpenOptions;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsFd;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use memmap2::MmapMut;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use wayland_client::backend::{Backend, ObjectId};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_buffer, wl_registry, wl_shm, wl_shm_pool, wl_surface};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle};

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
    fn new(shm: &wl_shm::WlShm, qh: &QueueHandle<ShmState>, width: i32, height: i32) -> Option<Self> {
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

pub struct WaylandArgbSurface {
    _conn: Connection,
    event_queue: EventQueue<ShmState>,
    qh: QueueHandle<ShmState>,
    shm: wl_shm::WlShm,
    surface: wl_surface::WlSurface,
    slots: Option<(ShmSlot, ShmSlot)>,
}

impl WaylandArgbSurface {
    pub fn try_new<W: HasDisplayHandle + HasWindowHandle>(window: &W) -> Option<Self> {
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
            ObjectId::from_ptr(wl_surface::WlSurface::interface(), ww.surface.as_ptr().cast())
                .ok()?
        };
        let surface = wl_surface::WlSurface::from_id(&conn, surf_id).ok()?;

        Some(Self {
            _conn: conn,
            event_queue,
            qh,
            shm,
            surface,
            slots: None,
        })
    }

    pub fn present_with<F>(&mut self, width: u32, height: u32, draw: F) -> bool
    where
        F: FnOnce(&mut [u32]),
    {
        let Ok(w) = i32::try_from(width.max(1)) else {
            return false;
        };
        let Ok(h) = i32::try_from(height.max(1)) else {
            return false;
        };

        let _ = self.event_queue.dispatch_pending(&mut ShmState);

        if self.slots.is_none() {
            let Some(a) = ShmSlot::new(&self.shm, &self.qh, w, h) else {
                return false;
            };
            let Some(b) = ShmSlot::new(&self.shm, &self.qh, w, h) else {
                return false;
            };
            self.slots = Some((a, b));
        }

        let Some((front, back)) = self.slots.as_mut() else {
            return false;
        };

        // Pick a released slot (prefer back for double buffering)
        if !back.released.load(Ordering::Acquire) && front.released.load(Ordering::Acquire) {
            std::mem::swap(front, back);
        }

        if !back.ensure_size(&self.qh, w, h) {
            return false;
        }

        draw(back.pixels_u32_mut());
        back.released.store(false, Ordering::Release);

        self.surface.attach(Some(&back.buffer), 0, 0);
        if self.surface.version() >= 4 {
            self.surface.damage_buffer(0, 0, w, h);
        } else {
            self.surface.damage(0, 0, i32::MAX, i32::MAX);
        }
        self.surface.commit();
        let _ = self.event_queue.flush();

        std::mem::swap(front, back);
        true
    }
}
