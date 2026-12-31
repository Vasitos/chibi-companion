//! Windows platform game window capture backend.
//!
//! Privacy & architecture invariants:
//! - Strictly captures ONE verified foreground game `HWND` — NEVER calls
//!   `CreateForMonitor`, `GetDesktopWindow` capture, `GetDC(NULL)`, or monitor `BitBlt`.
//! - Primary capture engine: **Windows.Graphics.Capture** (`IGraphicsCaptureItemInterop::CreateForWindow`)
//!   on Windows 10 1903+ (`GraphicsCaptureSession::IsSupported()`), keeping Windows' native
//!   capture border indicator enabled and disabling cursor capture. Each call creates an
//!   ephemeral 1-buffer free-threaded frame pool, reads one frame within a bounded timeout,
//!   and immediately closes the session & pool.
//! - Legacy fallback (only when WGC is unavailable on older Windows): `PrintWindow(hwnd, mem_dc,
//!   PW_RENDERFULLCONTENT)` into a top-down 32-bit DIB section — still strictly single-window,
//!   never desktop/screen DC.
//! - Respects Windows Privacy settings (`CapabilityAccessManager\ConsentStore\graphicsCaptureProgrammatic`
//!   in HKCU and HKLM): if set to `"Deny"`, reports `SystemPermissionStatus::DeniedBySystem` and
//!   fails closed before and after capture.
//! - Rejects cloaked windows (`DWMWA_CLOAKED`), minimized/invisible windows, shell/desktop
//!   handles (`GetDesktopWindow`, `GetShellWindow`), and capture-protected windows
//!   (`GetWindowDisplayAffinity` != `WDA_NONE`).

use std::ffi::c_void;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use windows::core::{factory, Interface, PCWSTR, PWSTR};
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem,
    GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HMODULE, HWND, RECT, RPC_E_CHANGED_MODE};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Resource, ID3D11Texture2D,
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAPPED_SUBRESOURCE,
    D3D11_MAP_READ, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
};
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::System::Registry::{
    RegGetValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};
use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetDesktopWindow, GetForegroundWindow, GetShellWindow,
    GetWindowDisplayAffinity, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
    IsWindow, IsWindowVisible, PW_RENDERFULLCONTENT, WDA_NONE,
};

use super::frame::{checked_rgba_len, RawWindowPixels};
use super::ownership::{ForegroundWindowInfo, WindowBounds};
use super::{
    CaptureCapability, CaptureError, CaptureSupport, DisplayServer, GameWindowCaptureBackend,
    PermissionFlowKind, PlatformKind, SystemPermissionStatus,
};

const WGC_FRAME_TIMEOUT: Duration = Duration::from_millis(1500);

pub(crate) struct WindowsGameCaptureBackend;

impl WindowsGameCaptureBackend {
    pub fn new() -> Self {
        Self
    }
}

/// RAII guard for WinRT initialization on the calling thread.
struct RoInitGuard {
    should_uninit: bool,
}

impl RoInitGuard {
    fn init_mta() -> Self {
        let should_uninit = unsafe {
            match RoInitialize(RO_INIT_MULTITHREADED) {
                Ok(()) => true,
                Err(e) if e.code() == RPC_E_CHANGED_MODE => false,
                Err(_) => false,
            }
        };
        Self { should_uninit }
    }
}

impl Drop for RoInitGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe {
                RoUninitialize();
            }
        }
    }
}

fn read_registry_sz(root: HKEY, subkey: &str, value: &str) -> Option<String> {
    let subkey_w: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
    let value_w: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
    let mut buf = [0u16; 128];
    let mut size = (buf.len() * 2) as u32;
    let status = unsafe {
        RegGetValueW(
            root,
            PCWSTR(subkey_w.as_ptr()),
            PCWSTR(value_w.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut c_void),
            Some(&mut size),
        )
    };
    if status.is_ok() && size >= 2 {
        let units = (size as usize / 2).min(buf.len());
        let s = String::from_utf16_lossy(&buf[..units])
            .trim_end_matches('\0')
            .trim()
            .to_string();
        if !s.is_empty() {
            return Some(s);
        }
    }
    None
}

/// Checks Windows Privacy Settings for programmatic graphics capture consent.
/// If either machine policy (HKLM) or user privacy toggle (HKCU) explicitly sets `"Deny"`,
/// capture fails closed.
fn check_windows_privacy_consent() -> SystemPermissionStatus {
    const CONSENT_KEY: &str =
        r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\graphicsCaptureProgrammatic";
    for root in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
        if let Some(val) = read_registry_sz(root, CONSENT_KEY, "Value") {
            if val.eq_ignore_ascii_case("Deny") {
                return SystemPermissionStatus::DeniedBySystem;
            }
        }
    }
    SystemPermissionStatus::Granted
}

fn is_wgc_supported() -> bool {
    let _ro = RoInitGuard::init_mta();
    GraphicsCaptureSession::IsSupported().unwrap_or(false)
}

impl GameWindowCaptureBackend for WindowsGameCaptureBackend {
    fn capability(&self) -> CaptureCapability {
        let wgc = is_wgc_supported();
        let reason = if wgc {
            "Windows Graphics Capture (CreateForWindow) with single-HWND isolation, \
             OS capture border indicator, privacy consent checks, and pre/post foreground verification."
                .to_string()
        } else {
            "Windows legacy single-HWND PrintWindow(PW_RENDERFULLCONTENT) mode (WGC unavailable \
             on this Windows build); exclusive fullscreen DirectX games may return blank frames."
                .to_string()
        };
        CaptureCapability {
            platform: PlatformKind::Windows,
            display_server: DisplayServer::Win32Dwm,
            desktop_environment: Some("Windows DWM".to_string()),
            support: CaptureSupport::Supported,
            permission_flow: PermissionFlowKind::WindowsPrivacyAndAppConsent,
            supports_window_isolation: true,
            supports_pre_post_foreground_verification: true,
            reason,
        }
    }

    fn check_system_permission(&self) -> SystemPermissionStatus {
        check_windows_privacy_consent()
    }

    fn request_system_permission(&self) -> Result<SystemPermissionStatus, CaptureError> {
        let status = check_windows_privacy_consent();
        if status == SystemPermissionStatus::DeniedBySystem {
            return Err(CaptureError::PermissionDeniedBySystem(
                "Windows Privacy settings deny programmatic graphics capture".into(),
            ));
        }
        Ok(status)
    }

    fn probe_foreground_window(&self) -> Result<ForegroundWindowInfo, CaptureError> {
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.0.is_null() {
                return Err(CaptureError::DesktopCaptureForbidden);
            }
            let desktop = GetDesktopWindow();
            let shell = GetShellWindow();
            let is_desktop_or_shell = hwnd == desktop || hwnd == shell || !IsWindow(hwnd).as_bool();

            let is_visible = IsWindowVisible(hwnd).as_bool();
            let is_minimized = IsIconic(hwnd).as_bool();

            let mut cloaked: u32 = 0;
            let is_cloaked = DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED,
                &mut cloaked as *mut u32 as *mut c_void,
                std::mem::size_of::<u32>() as u32,
            )
            .is_ok()
                && cloaked != 0;

            let mut affinity: u32 = 0;
            let is_protected_from_capture = GetWindowDisplayAffinity(hwnd, &mut affinity).is_ok()
                && affinity != WDA_NONE.0;

            let mut title_buf = [0u16; 512];
            let tlen = GetWindowTextW(hwnd, &mut title_buf);
            let window_title = if tlen > 0 {
                String::from_utf16_lossy(&title_buf[..tlen as usize])
            } else {
                String::new()
            };

            let mut class_buf = [0u16; 256];
            let clen = GetClassNameW(hwnd, &mut class_buf);
            let window_class = if clen > 0 {
                String::from_utf16_lossy(&class_buf[..clen as usize])
            } else {
                String::new()
            };

            let mut rect = RECT::default();
            let bounds = if GetWindowRect(hwnd, &mut rect).is_ok() {
                WindowBounds {
                    x: rect.left,
                    y: rect.top,
                    width: (rect.right - rect.left).max(0) as u32,
                    height: (rect.bottom - rect.top).max(0) as u32,
                }
            } else {
                WindowBounds::default()
            };

            let mut pid: u32 = 0;
            let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let mut executable_path = String::new();
            let mut process_name = String::new();
            if pid != 0 {
                if let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                    let mut path_buf = [0u16; 1024];
                    let mut size = path_buf.len() as u32;
                    if QueryFullProcessImageNameW(
                        handle,
                        PROCESS_NAME_WIN32,
                        PWSTR(path_buf.as_mut_ptr()),
                        &mut size,
                    )
                    .is_ok()
                    {
                        executable_path = String::from_utf16_lossy(&path_buf[..size as usize]);
                        if let Some(fname) = Path::new(&executable_path).file_name() {
                            process_name = fname.to_string_lossy().to_string();
                        }
                    }
                    let _ = CloseHandle(handle);
                }
            }

            let is_d3d_fullscreen = SHQueryUserNotificationState()
                .map(|st| st == QUNS_RUNNING_D3D_FULL_SCREEN)
                .unwrap_or(false);

            Ok(ForegroundWindowInfo {
                window_id: hwnd.0 as usize as u64,
                pid,
                process_name,
                executable_path,
                command_line: None,
                window_class,
                window_title,
                bounds,
                is_minimized,
                is_visible,
                is_cloaked,
                is_desktop_or_shell,
                is_protected_from_capture,
                is_d3d_fullscreen,
                window_steam_appid: None,
                window_steam_game_name: None,
            })
        }
    }

    fn capture_window_rgba(&self, window_id: u64) -> Result<RawWindowPixels, CaptureError> {
        if window_id == 0 {
            return Err(CaptureError::DesktopCaptureForbidden);
        }
        let hwnd = HWND(window_id as usize as *mut c_void);
        unsafe {
            if hwnd == GetDesktopWindow() || hwnd == GetShellWindow() || !IsWindow(hwnd).as_bool() {
                return Err(CaptureError::DesktopCaptureForbidden);
            }
        }

        if is_wgc_supported() {
            capture_hwnd_via_wgc(hwnd)
        } else {
            capture_hwnd_via_print_window(hwnd)
        }
    }
}

fn create_d3d11_device() -> Result<(ID3D11Device, ID3D11DeviceContext), CaptureError> {
    for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;
        let res = unsafe {
            D3D11CreateDevice(
                None::<&windows::Win32::Graphics::Dxgi::IDXGIAdapter>,
                driver,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
        };
        if res.is_ok() {
            if let (Some(d), Some(c)) = (device, context) {
                return Ok((d, c));
            }
        }
    }
    Err(CaptureError::CaptureFailed(
        "D3D11CreateDevice failed for both hardware and WARP adapters".into(),
    ))
}

fn capture_hwnd_via_wgc(hwnd: HWND) -> Result<RawWindowPixels, CaptureError> {
    let _ro = RoInitGuard::init_mta();

    let (d3d_device, d3d_context) = create_d3d11_device()?;
    let dxgi_device: IDXGIDevice = d3d_device
        .cast()
        .map_err(|e| CaptureError::CaptureFailed(format!("cast IDXGIDevice failed: {e}")))?;
    let inspectable = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi_device) }
        .map_err(|e| CaptureError::CaptureFailed(format!("CreateDirect3D11Device failed: {e}")))?;
    let winrt_device: IDirect3DDevice = inspectable
        .cast()
        .map_err(|e| CaptureError::CaptureFailed(format!("cast IDirect3DDevice failed: {e}")))?;

    // Strictly target ONE HWND via CreateForWindow — NEVER CreateForMonitor!
    let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().map_err(|e| {
        CaptureError::CaptureFailed(format!("GraphicsCaptureItem interop unavailable: {e}"))
    })?;
    let item: GraphicsCaptureItem = unsafe { interop.CreateForWindow(hwnd) }.map_err(|e| {
        CaptureError::WindowNotCapturable(format!("CreateForWindow rejected target HWND: {e}"))
    })?;

    let size = item
        .Size()
        .map_err(|e| CaptureError::CaptureFailed(format!("GraphicsCaptureItem::Size failed: {e}")))?;
    if size.Width <= 0 || size.Height <= 0 {
        return Err(CaptureError::WindowNotCapturable(
            "target window has zero capture item dimensions".into(),
        ));
    }
    let _ = checked_rgba_len(size.Width as u32, size.Height as u32)?;

    let frame_pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
        &winrt_device,
        DirectXPixelFormat::B8G8R8A8UIntNormalized,
        1,
        size,
    )
    .map_err(|e| CaptureError::CaptureFailed(format!("CreateFreeThreaded failed: {e}")))?;

    let session = frame_pool
        .CreateCaptureSession(&item)
        .map_err(|e| CaptureError::CaptureFailed(format!("CreateCaptureSession failed: {e}")))?;

    // Privacy hygiene: do not capture cursor, exclude secondary windows if supported,
    // and intentionally keep Windows' native capture border indicator enabled.
    let _ = session.SetIsCursorCaptureEnabled(false);
    let _ = session.SetIncludeSecondaryWindows(false);

    let signal: Arc<(Mutex<Option<Direct3D11CaptureFrame>>, Condvar)> =
        Arc::new((Mutex::new(None), Condvar::new()));
    let signal_cb = Arc::clone(&signal);

    let token = frame_pool
        .FrameArrived(&TypedEventHandler::<
            Direct3D11CaptureFramePool,
            windows::core::IInspectable,
        >::new(move |pool, _| {
            if let Some(pool) = pool {
                if let Ok(frame) = pool.TryGetNextFrame() {
                    let (lock, cvar) = &*signal_cb;
                    if let Ok(mut slot) = lock.lock() {
                        if slot.is_none() {
                            *slot = Some(frame);
                            cvar.notify_all();
                        }
                    }
                }
            }
            Ok(())
        }))
        .map_err(|e| CaptureError::CaptureFailed(format!("FrameArrived registration failed: {e}")))?;

    let capture_res = (|| -> Result<RawWindowPixels, CaptureError> {
        session
            .StartCapture()
            .map_err(|e| CaptureError::CaptureFailed(format!("StartCapture failed: {e}")))?;

        let frame = {
            let (lock, cvar) = &*signal;
            let mut guard = lock
                .lock()
                .map_err(|_| CaptureError::CaptureFailed("frame wait mutex poisoned".into()))?;
            let deadline = Instant::now() + WGC_FRAME_TIMEOUT;
            while guard.is_none() {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(CaptureError::CaptureTimedOut);
                }
                let (next_guard, wait_res) = cvar
                    .wait_timeout(guard, remaining)
                    .map_err(|_| CaptureError::CaptureFailed("frame condvar wait failed".into()))?;
                guard = next_guard;
                if wait_res.timed_out() && guard.is_none() {
                    return Err(CaptureError::CaptureTimedOut);
                }
            }
            guard.take().ok_or(CaptureError::CaptureTimedOut)?
        };

        let read_res = copy_wgc_frame_to_rgba(&d3d_device, &d3d_context, &frame);
        let _ = frame.Close();
        read_res
    })();

    let _ = frame_pool.RemoveFrameArrived(token);
    let _ = session.Close();
    let _ = frame_pool.Close();

    capture_res
}

fn copy_wgc_frame_to_rgba(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    frame: &Direct3D11CaptureFrame,
) -> Result<RawWindowPixels, CaptureError> {
    let surface = frame
        .Surface()
        .map_err(|e| CaptureError::CaptureFailed(format!("frame.Surface() failed: {e}")))?;
    let access: IDirect3DDxgiInterfaceAccess = surface
        .cast()
        .map_err(|e| CaptureError::CaptureFailed(format!("DXGI surface access cast failed: {e}")))?;
    let src_tex: ID3D11Texture2D = unsafe { access.GetInterface() }
        .map_err(|e| CaptureError::CaptureFailed(format!("GetInterface<ID3D11Texture2D> failed: {e}")))?;

    let mut desc = D3D11_TEXTURE2D_DESC::default();
    unsafe { src_tex.GetDesc(&mut desc) };

    let content_size = frame.ContentSize().ok();
    let width = content_size
        .map(|s| (s.Width.max(0) as u32).min(desc.Width))
        .unwrap_or(desc.Width);
    let height = content_size
        .map(|s| (s.Height.max(0) as u32).min(desc.Height))
        .unwrap_or(desc.Height);
    let rgba_len = checked_rgba_len(width, height)?;

    let mut staging_desc = desc;
    staging_desc.Usage = D3D11_USAGE_STAGING;
    staging_desc.BindFlags = 0;
    staging_desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
    staging_desc.MiscFlags = 0;

    let mut staging_opt: Option<ID3D11Texture2D> = None;
    unsafe { device.CreateTexture2D(&staging_desc, None, Some(&mut staging_opt)) }
        .map_err(|e| CaptureError::CaptureFailed(format!("CreateTexture2D(staging) failed: {e}")))?;
    let staging = staging_opt
        .ok_or_else(|| CaptureError::CaptureFailed("staging texture was null".into()))?;

    let src_res: ID3D11Resource = src_tex
        .cast()
        .map_err(|e| CaptureError::CaptureFailed(format!("cast src ID3D11Resource failed: {e}")))?;
    let dst_res: ID3D11Resource = staging
        .cast()
        .map_err(|e| CaptureError::CaptureFailed(format!("cast dst ID3D11Resource failed: {e}")))?;

    unsafe {
        context.CopyResource(&dst_res, &src_res);
    }

    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    unsafe { context.Map(&dst_res, 0, D3D11_MAP_READ, 0, Some(&mut mapped)) }
        .map_err(|e| CaptureError::CaptureFailed(format!("Map staging texture failed: {e}")))?;

    let mut rgba = vec![0u8; rgba_len];
    let row_bytes = (width as usize) * 4;
    let row_pitch = mapped.RowPitch as usize;
    let copy_ok = if !mapped.pData.is_null() && row_pitch >= row_bytes {
        unsafe {
            let base = mapped.pData as *const u8;
            for y in 0..height as usize {
                let src_row = std::slice::from_raw_parts(base.add(y * row_pitch), row_bytes);
                let dst_row = &mut rgba[y * row_bytes..(y + 1) * row_bytes];
                for x in 0..width as usize {
                    let i = x * 4;
                    // BGRA -> RGBA
                    dst_row[i] = src_row[i + 2];
                    dst_row[i + 1] = src_row[i + 1];
                    dst_row[i + 2] = src_row[i];
                    dst_row[i + 3] = 255;
                }
            }
        }
        true
    } else {
        false
    };

    unsafe {
        context.Unmap(&dst_res, 0);
    }

    if !copy_ok {
        rgba.fill(0);
        return Err(CaptureError::CaptureFailed(
            "mapped D3D11 staging buffer had invalid pointer or pitch".into(),
        ));
    }

    RawWindowPixels::new(width, height, rgba)
}

/// Strictly single-HWND fallback for Windows builds without WGC (`< 1903`).
/// Never touches the desktop DC or screen BitBlt.
fn capture_hwnd_via_print_window(hwnd: HWND) -> Result<RawWindowPixels, CaptureError> {
    unsafe {
        let mut rect = RECT::default();
        GetWindowRect(hwnd, &mut rect)
            .map_err(|e| CaptureError::WindowNotCapturable(format!("GetWindowRect failed: {e}")))?;
        let width = (rect.right - rect.left).max(0) as u32;
        let height = (rect.bottom - rect.top).max(0) as u32;
        let rgba_len = checked_rgba_len(width, height)?;

        let mem_dc: HDC = CreateCompatibleDC(HDC::default());
        if mem_dc.0.is_null() {
            return Err(CaptureError::CaptureFailed(
                "CreateCompatibleDC returned null".into(),
            ));
        }

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32), // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bits: *mut c_void = std::ptr::null_mut();
        let hbm: HBITMAP = match CreateDIBSection(
            mem_dc,
            &bmi,
            DIB_RGB_COLORS,
            &mut bits,
            HANDLE::default(),
            0,
        ) {
            Ok(b) if !b.0.is_null() && !bits.is_null() => b,
            _ => {
                let _ = DeleteDC(mem_dc);
                return Err(CaptureError::CaptureFailed(
                    "CreateDIBSection failed".into(),
                ));
            }
        };

        let old: HGDIOBJ = SelectObject(mem_dc, HGDIOBJ(hbm.0));
        let ok = PrintWindow(hwnd, mem_dc, PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT)).as_bool();

        let result = if ok {
            let src = std::slice::from_raw_parts(bits as *const u8, rgba_len);
            let mut rgba = vec![0u8; rgba_len];
            for (dst_px, src_px) in rgba.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
                dst_px[0] = src_px[2];
                dst_px[1] = src_px[1];
                dst_px[2] = src_px[0];
                dst_px[3] = 255;
            }
            // Wipe DIB memory before freeing.
            std::ptr::write_bytes(bits as *mut u8, 0, rgba_len);
            RawWindowPixels::new(width, height, rgba)
        } else {
            Err(CaptureError::CaptureFailed(
                "PrintWindow(PW_RENDERFULLCONTENT) returned false".into(),
            ))
        };

        let _ = SelectObject(mem_dc, old);
        let _ = DeleteObject(HGDIOBJ(hbm.0));
        let _ = DeleteDC(mem_dc);
        result
    }
}
