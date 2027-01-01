//! Bounded, downscaled, transient in-RAM frame pipeline.
//!
//! Privacy & resource invariants:
//! - Strictly in RAM: never writes frames to disk, temp files, or cache directories.
//! - Zeroizes encoded bytes in `Drop` so frame payloads do not linger in freed heap memory.
//! - Hard-caps source allocation size, output dimensions, and final encoded byte length.
//! - Never captures audio and never dispatches anything over the network.

use std::io::Cursor;
use std::time::SystemTime;

use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine as _};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, ExtendedColorType, ImageFormat, RgbImage, RgbaImage};

use super::ownership::VerifiedGameWindow;
use super::CaptureError;

/// Default longest side after downscaling (512 px is crisp for multimodal LLMs and tiny in RAM).
pub const DEFAULT_MAX_DIMENSION: u32 = 512;
/// Hard ceiling for `max_dimension` even if caller requests larger.
pub const HARD_MAX_DIMENSION: u32 = 1024;
/// Hard floor for `max_dimension`.
pub const HARD_MIN_DIMENSION: u32 = 64;

/// Default ceiling for encoded image bytes in RAM (180 KiB).
pub const DEFAULT_MAX_ENCODED_BYTES: usize = 180 * 1024;
/// Hard ceiling for `max_encoded_bytes` (512 KiB).
pub const HARD_MAX_ENCODED_BYTES: usize = 512 * 1024;
/// Hard floor for `max_encoded_bytes` (16 KiB).
pub const HARD_MIN_ENCODED_BYTES: usize = 16 * 1024;

/// Hard cap on raw RGBA capture buffer before downscaling (64 MiB ~ 4096x4096 RGBA).
pub const MAX_RAW_CAPTURE_BYTES: usize = 64 * 1024 * 1024;

/// Supported in-memory image encodings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FrameEncoding {
    /// Lossy RGB JPEG — smallest payload for LLM vision prompts.
    #[default]
    Jpeg,
    /// Lossless RGB PNG.
    Png,
    /// Lossless WebP (via `image` crate).
    Webp,
}

impl FrameEncoding {
    pub fn mime_type(self) -> &'static str {
        match self {
            FrameEncoding::Jpeg => "image/jpeg",
            FrameEncoding::Png => "image/png",
            FrameEncoding::Webp => "image/webp",
        }
    }
}

/// Bounds applied to every captured frame before it is returned to the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureConstraints {
    /// Maximum width or height after aspect-preserving downscaling (clamped to `[64, 1024]`).
    pub max_dimension: u32,
    /// Maximum encoded byte size (clamped to `[16 KiB, 512 KiB]`).
    pub max_encoded_bytes: usize,
    /// Target in-RAM image encoding.
    pub encoding: FrameEncoding,
    /// Initial JPEG quality (`40..=90`, automatically stepped down if needed to respect
    /// `max_encoded_bytes`).
    pub jpeg_quality: u8,
    /// When `true` (default), rejects completely black / all-zero / single-color blank frames
    /// (common when a DRM or exclusive fullscreen surface refuses window capture).
    pub reject_blank_frames: bool,
}

impl Default for CaptureConstraints {
    fn default() -> Self {
        Self {
            max_dimension: DEFAULT_MAX_DIMENSION,
            max_encoded_bytes: DEFAULT_MAX_ENCODED_BYTES,
            encoding: FrameEncoding::Jpeg,
            jpeg_quality: 80,
            reject_blank_frames: true,
        }
    }
}

impl CaptureConstraints {
    pub fn clamped(self) -> Self {
        Self {
            max_dimension: self
                .max_dimension
                .clamp(HARD_MIN_DIMENSION, HARD_MAX_DIMENSION),
            max_encoded_bytes: self
                .max_encoded_bytes
                .clamp(HARD_MIN_ENCODED_BYTES, HARD_MAX_ENCODED_BYTES),
            encoding: self.encoding,
            jpeg_quality: self.jpeg_quality.clamp(40, 90),
            reject_blank_frames: self.reject_blank_frames,
        }
    }
}

/// Raw RGBA8 pixel buffer produced by a platform single-window backend.
/// Zeroized automatically on drop so raw unscaled pixels never linger in RAM.
pub(crate) struct RawWindowPixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl RawWindowPixels {
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self, CaptureError> {
        let expected = checked_rgba_len(width, height)?;
        if rgba.len() != expected {
            return Err(CaptureError::CaptureFailed(format!(
                "raw pixel buffer length {} did not match {}x{} RGBA ({expected})",
                rgba.len(),
                width,
                height
            )));
        }
        Ok(Self {
            width,
            height,
            rgba,
        })
    }
}

impl Drop for RawWindowPixels {
    fn drop(&mut self) {
        self.rgba.fill(0);
    }
}

/// Validates dimensions against `MAX_RAW_CAPTURE_BYTES` before allocating any pixel buffer.
pub(crate) fn checked_rgba_len(width: u32, height: u32) -> Result<usize, CaptureError> {
    if width == 0 || height == 0 {
        return Err(CaptureError::WindowNotCapturable(
            "zero-sized capture surface".into(),
        ));
    }
    let pixels = (width as usize)
        .checked_mul(height as usize)
        .ok_or_else(|| CaptureError::FrameBudgetExceeded("pixel count overflow".into()))?;
    let bytes = pixels
        .checked_mul(4)
        .ok_or_else(|| CaptureError::FrameBudgetExceeded("RGBA byte count overflow".into()))?;
    if bytes > MAX_RAW_CAPTURE_BYTES {
        return Err(CaptureError::FrameBudgetExceeded(format!(
            "raw window surface {width}x{height} ({bytes} bytes) exceeds {} byte cap",
            MAX_RAW_CAPTURE_BYTES
        )));
    }
    Ok(bytes)
}

/// Transient in-RAM captured game frame, downscaled and byte-bounded.
///
/// Dropping this value wipes its encoded bytes from RAM (`fill(0)`).
#[derive(Debug, Clone)]
pub struct CapturedGameFrame {
    pub window: VerifiedGameWindow,
    pub source_width: u32,
    pub source_height: u32,
    pub width: u32,
    pub height: u32,
    pub encoding: FrameEncoding,
    pub captured_at: SystemTime,
    encoded_bytes: Vec<u8>,
}

impl CapturedGameFrame {
    pub fn mime_type(&self) -> &'static str {
        self.encoding.mime_type()
    }

    pub fn encoded_bytes(&self) -> &[u8] {
        &self.encoded_bytes
    }

    pub fn byte_len(&self) -> usize {
        self.encoded_bytes.len()
    }

    /// Encodes the transient frame bytes as standard Base64 in RAM (no network or disk I/O).
    pub fn encode_base64(&self) -> String {
        BASE64_STANDARD.encode(&self.encoded_bytes)
    }

    /// Builds an inline `data:<mime>;base64,...` URI in RAM for multimodal AI prompts.
    pub fn to_data_url(&self) -> String {
        format!(
            "data:{};base64,{}",
            self.mime_type(),
            self.encode_base64()
        )
    }
}

impl Drop for CapturedGameFrame {
    fn drop(&mut self) {
        self.encoded_bytes.fill(0);
    }
}

/// Computes aspect-preserving target dimensions bounded by `max_dim`.
pub fn scaled_dimensions(src_w: u32, src_h: u32, max_dim: u32) -> (u32, u32) {
    if src_w == 0 || src_h == 0 {
        return (1, 1);
    }
    let longest = src_w.max(src_h);
    if longest <= max_dim {
        return (src_w, src_h);
    }
    let scale = max_dim as f64 / longest as f64;
    let dst_w = ((src_w as f64 * scale).round() as u32).clamp(1, max_dim);
    let dst_h = ((src_h as f64 * scale).round() as u32).clamp(1, max_dim);
    (dst_w, dst_h)
}

/// Checks if a sampled grid across the RGB image is completely blank/uniform
/// (all zeros or identical RGB across every sampled pixel).
fn is_blank_or_uniform_rgb(img: &RgbImage) -> bool {
    let w = img.width();
    let h = img.height();
    if w == 0 || h == 0 {
        return true;
    }
    let first = *img.get_pixel(0, 0);
    let step_x = (w / 24).max(1);
    let step_y = (h / 24).max(1);
    let mut y = 0;
    while y < h {
        let mut x = 0;
        while x < w {
            if *img.get_pixel(x, y) != first {
                return false;
            }
            x = x.saturating_add(step_x);
        }
        y = y.saturating_add(step_y);
    }
    true
}

fn encode_rgb(
    img: &RgbImage,
    encoding: FrameEncoding,
    jpeg_quality: u8,
) -> Result<Vec<u8>, CaptureError> {
    let mut out = Vec::new();
    match encoding {
        FrameEncoding::Jpeg => {
            let mut enc = JpegEncoder::new_with_quality(&mut out, jpeg_quality);
            enc.encode(
                img.as_raw(),
                img.width(),
                img.height(),
                ExtendedColorType::Rgb8,
            )
            .map_err(|e| CaptureError::EncodeFailed(e.to_string()))?;
        }
        FrameEncoding::Png => {
            DynamicImage::ImageRgb8(img.clone())
                .write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
                .map_err(|e| CaptureError::EncodeFailed(e.to_string()))?;
        }
        FrameEncoding::Webp => {
            DynamicImage::ImageRgb8(img.clone())
                .write_to(&mut Cursor::new(&mut out), ImageFormat::WebP)
                .map_err(|e| CaptureError::EncodeFailed(e.to_string()))?;
        }
    }
    Ok(out)
}

/// Downscales, validates, and encodes raw RGBA pixels strictly in RAM within `constraints`.
pub(crate) fn process_raw_frame(
    window: VerifiedGameWindow,
    mut raw: RawWindowPixels,
    constraints: CaptureConstraints,
) -> Result<CapturedGameFrame, CaptureError> {
    let cfg = constraints.clamped();
    let src_w = raw.width;
    let src_h = raw.height;

    // Move RGBA buffer into an `RgbaImage` (then drop/zeroize immediately after converting).
    let rgba_vec = std::mem::take(&mut raw.rgba);
    let mut rgba_img = RgbaImage::from_raw(src_w, src_h, rgba_vec)
        .ok_or_else(|| CaptureError::CaptureFailed("invalid RGBA image dimensions".into()))?;

    let (dst_w, dst_h) = scaled_dimensions(src_w, src_h, cfg.max_dimension);
    let mut rgb_img: RgbImage = if dst_w != src_w || dst_h != src_h {
        let resized = image::imageops::resize(&rgba_img, dst_w, dst_h, FilterType::Triangle);
        DynamicImage::ImageRgba8(resized).to_rgb8()
    } else {
        DynamicImage::ImageRgba8(rgba_img.clone()).to_rgb8()
    };
    // Wipe unscaled RGBA buffer immediately.
    rgba_img.as_mut().fill(0);
    drop(rgba_img);

    if cfg.reject_blank_frames && is_blank_or_uniform_rgb(&rgb_img) {
        rgb_img.as_mut().fill(0);
        return Err(CaptureError::BlankOrProtectedFrame);
    }

    // Attempt encoding within `max_encoded_bytes`, stepping JPEG quality or dimensions down if needed.
    let mut current_img = rgb_img;
    let mut best_bytes: Option<(Vec<u8>, u32, u32)> = None;

    for pass in 0..4u32 {
        if cfg.encoding == FrameEncoding::Jpeg {
            for &q in &[
                cfg.jpeg_quality,
                cfg.jpeg_quality.min(68),
                54,
                40,
            ] {
                let encoded = encode_rgb(&current_img, FrameEncoding::Jpeg, q)?;
                if encoded.len() <= cfg.max_encoded_bytes {
                    best_bytes = Some((encoded, current_img.width(), current_img.height()));
                    break;
                }
            }
        } else {
            let encoded = encode_rgb(&current_img, cfg.encoding, cfg.jpeg_quality)?;
            if encoded.len() <= cfg.max_encoded_bytes {
                best_bytes = Some((encoded, current_img.width(), current_img.height()));
            }
        }

        if best_bytes.is_some() {
            break;
        }
        // Shrink by 75% for next pass while keeping >= 64px longest edge.
        let next_max = ((current_img.width().max(current_img.height()) as f64) * 0.75)
            .round() as u32;
        if next_max < HARD_MIN_DIMENSION || pass == 3 {
            break;
        }
        let (nw, nh) = scaled_dimensions(current_img.width(), current_img.height(), next_max);
        let next_img = image::imageops::resize(&current_img, nw, nh, FilterType::Triangle);
        current_img.as_mut().fill(0);
        current_img = next_img;
    }

    current_img.as_mut().fill(0);
    drop(current_img);

    let (encoded_bytes, width, height) = best_bytes.ok_or_else(|| {
        CaptureError::FrameBudgetExceeded(format!(
            "unable to fit encoded frame within {} bytes",
            cfg.max_encoded_bytes
        ))
    })?;

    Ok(CapturedGameFrame {
        window,
        source_width: src_w,
        source_height: src_h,
        width,
        height,
        encoding: cfg.encoding,
        captured_at: SystemTime::now(),
        encoded_bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::game_capture::ownership::{GameMatchReason, WindowBounds};

    fn dummy_verified() -> VerifiedGameWindow {
        VerifiedGameWindow {
            window_id: 1,
            pid: 100,
            process_name: "celeste.exe".into(),
            executable_path: "/games/celeste.exe".into(),
            window_class: "Celeste".into(),
            window_title: "Celeste".into(),
            game_name: "Celeste".into(),
            bounds: WindowBounds {
                x: 0,
                y: 0,
                width: 1280,
                height: 720,
            },
            match_reason: GameMatchReason::KnownGameExecutable,
        }
    }

    fn gradient_rgba(w: u32, h: u32) -> Vec<u8> {
        let mut buf = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let idx = ((y * w + x) * 4) as usize;
                buf[idx] = ((x * 255) / w.max(1)) as u8;
                buf[idx + 1] = ((y * 255) / h.max(1)) as u8;
                buf[idx + 2] = (((x ^ y) * 7) & 0xff) as u8;
                buf[idx + 3] = 255;
            }
        }
        buf
    }

    #[test]
    fn downscales_and_bounds_encoded_bytes_in_ram() {
        let raw = RawWindowPixels::new(1280, 720, gradient_rgba(1280, 720)).unwrap();
        let cfg = CaptureConstraints {
            max_dimension: 320,
            max_encoded_bytes: 32 * 1024,
            encoding: FrameEncoding::Jpeg,
            jpeg_quality: 80,
            reject_blank_frames: true,
        };
        let frame = process_raw_frame(dummy_verified(), raw, cfg).unwrap();
        assert_eq!(frame.source_width, 1280);
        assert_eq!(frame.source_height, 720);
        assert_eq!(frame.width, 320);
        assert_eq!(frame.height, 180);
        assert!(frame.byte_len() > 0 && frame.byte_len() <= 32 * 1024);
        assert_eq!(frame.mime_type(), "image/jpeg");
        assert!(frame.to_data_url().starts_with("data:image/jpeg;base64,"));
    }

    #[test]
    fn rejects_all_black_or_uniform_blank_frames() {
        let black = RawWindowPixels::new(128, 128, vec![0u8; 128 * 128 * 4]).unwrap();
        let err = process_raw_frame(dummy_verified(), black, CaptureConstraints::default()).unwrap_err();
        assert_eq!(err, CaptureError::BlankOrProtectedFrame);
    }

    #[test]
    fn rejects_absurd_raw_dimensions_before_allocating() {
        assert!(matches!(
            checked_rgba_len(10_000, 10_000),
            Err(CaptureError::FrameBudgetExceeded(_))
        ));
    }

    #[test]
    fn supports_png_and_webp_and_enforces_strict_byte_cap_on_noisy_frames() {
        // Deterministic high-entropy pseudo-random RGBA noise to stress byte bounding.
        let (w, h) = (512u32, 512u32);
        let mut state: u32 = 0x1234_5678;
        let mut noisy = vec![0u8; (w * h * 4) as usize];
        for px in noisy.chunks_exact_mut(4) {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            px[0] = (state >> 24) as u8;
            px[1] = (state >> 16) as u8;
            px[2] = (state >> 8) as u8;
            px[3] = 255;
        }
        let tight = CaptureConstraints {
            max_dimension: 512,
            max_encoded_bytes: 20 * 1024,
            encoding: FrameEncoding::Jpeg,
            jpeg_quality: 85,
            reject_blank_frames: true,
        };
        let jpeg = process_raw_frame(
            dummy_verified(),
            RawWindowPixels::new(w, h, noisy).unwrap(),
            tight,
        )
        .unwrap();
        assert!(jpeg.byte_len() <= 20 * 1024);

        for (enc, mime) in [
            (FrameEncoding::Png, "image/png"),
            (FrameEncoding::Webp, "image/webp"),
        ] {
            let cfg = CaptureConstraints {
                max_dimension: 128,
                max_encoded_bytes: 64 * 1024,
                encoding: enc,
                jpeg_quality: 80,
                reject_blank_frames: true,
            };
            let frame = process_raw_frame(
                dummy_verified(),
                RawWindowPixels::new(256, 256, gradient_rgba(256, 256)).unwrap(),
                cfg,
            )
            .unwrap();
            assert_eq!(frame.mime_type(), mime);
            assert!(frame.byte_len() > 0 && frame.byte_len() <= 64 * 1024);
        }
    }
}
