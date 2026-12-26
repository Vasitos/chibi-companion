//! Built-in pure-Rust sprite preparation utility (`--prepare-sprites <in> <out>`).
//! Converts raw white-background character drawings (PNG/JPG/WebP) into clean
//! 512x512 bottom-aligned transparent RGBA PNGs with anti-aliased edge decontamination.

use image::{imageops::FilterType, ImageBuffer, Rgba, RgbaImage};
use std::collections::VecDeque;
use std::fs;
use std::path::Path;

use crate::i18n::trf;

pub fn prepare_folder(input_dir: &Path, output_dir: &Path) -> Result<usize, String> {
    fs::create_dir_all(output_dir).map_err(|e| format!("Failed to create output dir: {e}"))?;

    let mut count = 0usize;
    let rd = fs::read_dir(input_dir).map_err(|e| format!("Failed to read input dir: {e}"))?;

    for entry in rd.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_lowercase())
            .unwrap_or_default();
        if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp") {
            continue;
        }
        let stem = match path.file_stem().and_then(|s| s.to_str()) {
            Some(s) => s.to_string(),
            None => continue,
        };
        let norm = prepare_image(&path, &stem, true)?;
        let out_file = output_dir.join(format!("{stem}.png"));
        norm.save(&out_file)
            .map_err(|e| format!("Failed to save {}: {e}", out_file.display()))?;
        count += 1;
    }

    Ok(count)
}

/// Turns one drawing into a 512x512 bottom-aligned sprite. With `clean_white` off,
/// only the framing is normalized, and images already at 512x512 are kept as they are.
pub fn prepare_image(path: &Path, stem: &str, clean_white: bool) -> Result<RgbaImage, String> {
    let mut reader = image::ImageReader::open(path)
        .map_err(|e| trf("No se pudo leer la imagen {0}: {1}", &[&path.display(), &e]))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let img = reader
        .decode()
        .map_err(|e| trf("No se pudo leer la imagen {0}: {1}", &[&path.display(), &e]))?
        .into_rgba8();
    if !clean_white && img.dimensions() == (512, 512) {
        return Ok(img);
    }
    let cut = if clean_white {
        clean_background(img)
    } else {
        img
    };
    let target_h = if stem.contains("sleep") { 408 } else { 448 };
    Ok(normalize_sprite(&cut, 512, target_h, 20))
}

pub fn remove_white_background(img: &RgbaImage) -> RgbaImage {
    clean_background(img.clone())
}

fn clean_background(img: RgbaImage) -> RgbaImage {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return img;
    }
    let (wu, hu) = (w as usize, h as usize);
    // One byte per pixel. A hole candidate is also a border candidate.
    const SOLID: u8 = 0;
    const PALE: u8 = 1;
    const WHITE: u8 = 2;
    const BACKGROUND: u8 = 3;
    let mut mask: Vec<u8> = img
        .pixels()
        .map(|pixel| {
            let [r, g, b, a] = pixel.0;
            let min = r.min(g).min(b);
            let saturation = r.max(g).max(b) - min;
            if a < 16 {
                PALE
            } else if min >= 242 && saturation <= 14 {
                WHITE
            } else if min >= 232 && saturation <= 24 {
                PALE
            } else {
                SOLID
            }
        })
        .collect();

    // 1. Border flood-fill
    let mut q = VecDeque::new();
    for x in 0..wu {
        for y in [0usize, hu.saturating_sub(1)] {
            let idx = y * wu + x;
            if matches!(mask[idx], PALE | WHITE) {
                mask[idx] = BACKGROUND;
                q.push_back(idx);
            }
        }
    }
    for y in 0..hu {
        for x in [0usize, wu.saturating_sub(1)] {
            let idx = y * wu + x;
            if matches!(mask[idx], PALE | WHITE) {
                mask[idx] = BACKGROUND;
                q.push_back(idx);
            }
        }
    }
    while let Some(index) = q.pop_front() {
        let (cx, cy) = (index % wu, index / wu);
        for (nx, ny) in neighbors4(cx, cy, wu, hu) {
            let nidx = ny * wu + nx;
            if matches!(mask[nidx], PALE | WHITE) {
                mask[nidx] = BACKGROUND;
                q.push_back(nidx);
            }
        }
    }

    // 2. Enclosed pockets outside face/eye zone
    let (mut fx0, mut fy0, mut fx1, mut fy1) = (wu, hu, 0usize, 0usize);
    for y in 0..hu {
        for x in 0..wu {
            if mask[y * wu + x] != BACKGROUND {
                fx0 = fx0.min(x);
                fy0 = fy0.min(y);
                fx1 = fx1.max(x);
                fy1 = fy1.max(y);
            }
        }
    }
    let fw = (fx1.saturating_sub(fx0)).max(1) as f32;
    let fh = (fy1.saturating_sub(fy0)).max(1) as f32;

    drop(q);
    let mut comp = Vec::new();
    for sy in 0..hu {
        for sx in 0..wu {
            let sidx = sy * wu + sx;
            if mask[sidx] != WHITE {
                continue;
            }
            // Reuse the component as the flood-fill queue and mark visited in place.
            comp.clear();
            comp.push(sidx);
            mask[sidx] = SOLID;
            let mut cursor = 0;
            while cursor < comp.len() {
                let index = comp[cursor];
                cursor += 1;
                for (nx, ny) in neighbors4(index % wu, index / wu, wu, hu) {
                    let next = ny * wu + nx;
                    if mask[next] == WHITE {
                        mask[next] = SOLID;
                        comp.push(next);
                    }
                }
            }
            if comp.len() >= 80 {
                let mx = comp.iter().map(|p| (p % wu) as f32).sum::<f32>() / comp.len() as f32;
                let my = comp.iter().map(|p| (p / wu) as f32).sum::<f32>() / comp.len() as f32;
                let cx_rel = (mx - fx0 as f32) / fw;
                let cy_rel = (my - fy0 as f32) / fh;
                let in_face_zone =
                    (0.18..=0.60).contains(&cy_rel) && (0.20..=0.80).contains(&cx_rel);
                if !in_face_zone {
                    for &index in &comp {
                        mask[index] = BACKGROUND;
                    }
                }
            }
        }
    }

    // 3. Apply alpha + edge anti-aliasing decontamination
    let mut out = img;
    for y in 0..hu {
        for x in 0..wu {
            let idx = y * wu + x;
            if mask[idx] == BACKGROUND {
                out.put_pixel(x as u32, y as u32, Rgba([0, 0, 0, 0]));
                continue;
            }
            let touches_bg =
                neighbors8(x, y, wu, hu).any(|(nx, ny)| mask[ny * wu + nx] == BACKGROUND);
            if !touches_bg {
                continue;
            }
            let [r, g, b, alpha] = out.get_pixel(x as u32, y as u32).0;
            let lum = (r as u32 * 299 + g as u32 * 587 + b as u32 * 114) / 1000;
            if alpha >= 16 && lum >= 110 && r.max(g).max(b) - r.min(g).min(b) <= 45 {
                let a = ((255.0 - lum as f32) / (255.0 - 45.0)).clamp(0.0, 1.0);
                let px = out.get_pixel(x as u32, y as u32).0;
                let outline = [48.0f32, 42.0, 42.0];
                let mut rgb = [0u8; 3];
                for c in 0..3 {
                    let dec = if a > 0.05 {
                        ((px[c] as f32 - (1.0 - a) * 255.0) / a.max(0.15)).clamp(0.0, 255.0)
                    } else {
                        outline[c]
                    };
                    rgb[c] = (dec * 0.65 + outline[c] * 0.35).clamp(0.0, 255.0) as u8;
                }
                out.put_pixel(
                    x as u32,
                    y as u32,
                    Rgba([rgb[0], rgb[1], rgb[2], (a * 255.0).clamp(0.0, 255.0) as u8]),
                );
            }
        }
    }

    out
}

pub fn normalize_sprite(
    img: &RgbaImage,
    canvas_size: u32,
    target_height: u32,
    bottom_margin: u32,
) -> RgbaImage {
    let (w, h) = img.dimensions();
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0u32, 0u32);
    for y in 0..h {
        for x in 0..w {
            if img.get_pixel(x, y).0[3] > 15 {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
        }
    }
    if x1 <= x0 || y1 <= y0 {
        return ImageBuffer::from_pixel(canvas_size, canvas_size, Rgba([0, 0, 0, 0]));
    }

    let cw = x1 - x0 + 1;
    let ch = y1 - y0 + 1;
    let cropped = image::imageops::crop_imm(img, x0, y0, cw, ch);
    let max_w = canvas_size.saturating_sub(32) as f32;
    let scale = (target_height as f32 / ch as f32).min(max_w / cw as f32);
    let nw = ((cw as f32 * scale).round() as u32).max(1);
    let nh = ((ch as f32 * scale).round() as u32).max(1);
    let resized = image::imageops::resize(&*cropped, nw, nh, FilterType::Lanczos3);

    let mut canvas = ImageBuffer::from_pixel(canvas_size, canvas_size, Rgba([0, 0, 0, 0]));
    let px = (canvas_size.saturating_sub(nw)) / 2;
    let py = canvas_size.saturating_sub(bottom_margin + nh);
    image::imageops::overlay(&mut canvas, &resized, px as i64, py as i64);
    canvas
}

fn neighbors4(x: usize, y: usize, w: usize, h: usize) -> impl Iterator<Item = (usize, usize)> {
    let mut arr = [(0, 0); 4];
    let mut len = 0;
    if x > 0 {
        arr[len] = (x - 1, y);
        len += 1;
    }
    if x + 1 < w {
        arr[len] = (x + 1, y);
        len += 1;
    }
    if y > 0 {
        arr[len] = (x, y - 1);
        len += 1;
    }
    if y + 1 < h {
        arr[len] = (x, y + 1);
        len += 1;
    }
    arr.into_iter().take(len)
}

fn neighbors8(x: usize, y: usize, w: usize, h: usize) -> impl Iterator<Item = (usize, usize)> {
    let x0 = x.saturating_sub(1);
    let y0 = y.saturating_sub(1);
    let x1 = (x + 1).min(w.saturating_sub(1));
    let y1 = (y + 1).min(h.saturating_sub(1));
    (y0..=y1)
        .flat_map(move |ny| (x0..=x1).map(move |nx| (nx, ny)))
        .filter(move |&(nx, ny)| !(nx == x && ny == y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enclosed_white_eyes_survive_but_background_holes_are_removed() {
        let mut img = RgbaImage::from_pixel(100, 100, Rgba([0, 0, 0, 255]));
        for x in 40..50 {
            for y in (30..40).chain(80..90) {
                img.put_pixel(x, y, Rgba([255; 4]));
            }
        }
        let cut = clean_background(img);
        assert_eq!(cut.get_pixel(44, 34).0, [255; 4]);
        assert_eq!(cut.get_pixel(44, 84).0, [0; 4]);
    }

    #[test]
    fn strips_white_border_and_normalizes_canvas() {
        let mut img = ImageBuffer::from_pixel(100, 100, Rgba([255, 255, 255, 255]));
        for y in 25..75 {
            for x in 30..70 {
                img.put_pixel(x, y, Rgba([40, 30, 35, 255]));
            }
        }
        let cut = remove_white_background(&img);
        assert_eq!(cut.get_pixel(0, 0).0[3], 0);
        assert_eq!(cut.get_pixel(50, 50).0[3], 255);

        let norm = normalize_sprite(&cut, 512, 448, 20);
        assert_eq!(norm.dimensions(), (512, 512));
        assert_eq!(norm.get_pixel(0, 0).0[3], 0);
        assert_eq!(norm.get_pixel(256, 300).0[3], 255);
    }
}
