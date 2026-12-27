//! Engine-rendered demo GIF generator & reproducible `--release` performance benchmark.
//!
//! Run with:
//! ```bash
//! cargo run --release --example render_demos
//! ```
//!
//! Produces:
//! - `assets/demos/drx-akali-showcase.gif`
//! - `assets/demos/interactions-physics.gif`
//! - `assets/demos/study-and-themes.gif`
//! - Reproducible RAM, render latency, and adaptive FPS benchmark report on stdout.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::Instant;

use chibi_companion::character::{
    discover_characters, load_character, CharacterEntry, LoadedCharacter, SpriteKey,
};
use chibi_companion::config::Settings;
use chibi_companion::music::ActivityStatus;
use chibi_companion::renderer::Renderer;
use chibi_companion::state::{
    CompanionModel, CompanionState, ParticleKind, StudyTimerMode, WorkArea,
};
use chibi_companion::theme::{ThemeId, ThemePalette};

const EAGER_BASELINE_SPRITES: usize = 54;
const EAGER_BASELINE_DIM: usize = 512;
const EAGER_BASELINE_BYTES: usize =
    EAGER_BASELINE_SPRITES * EAGER_BASELINE_DIM * EAGER_BASELINE_DIM * 4;

fn main() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let chars_dir = repo_root.join("characters");
    let out_dir = repo_root.join("assets").join("demos");
    fs::create_dir_all(&out_dir).expect("create assets/demos directory");

    let entries = discover_characters(&chars_dir);
    let akali_entry = find_entry(&entries, "drx-akali-elite")
        .expect("install drx-akali-elite from Extensions (or copy it from chibi-extensions/characters)");
    let rias_entry = find_entry(&entries, "rias").expect("characters/rias pack must exist");

    println!("=== Chibi Companion — Engine Demo GIF Generator ===");
    let akali = load_character(akali_entry).expect("load drx-akali-elite");
    let rias = load_character(rias_entry).expect("load rias");

    let showcase_path = out_dir.join("drx-akali-showcase.gif");
    let physics_path = out_dir.join("interactions-physics.gif");
    let themes_path = out_dir.join("study-and-themes.gif");

    render_drx_akali_showcase(&akali, &showcase_path);
    render_interactions_physics(&akali, &physics_path);
    render_study_and_themes(&akali, &rias, &themes_path);

    for p in [&showcase_path, &physics_path, &themes_path] {
        let bytes = fs::metadata(p).map(|m| m.len()).unwrap_or(0);
        println!(
            "  Generated {:<42} {:>7.1} KiB ({} bytes)",
            p.strip_prefix(&repo_root).unwrap_or(p).display(),
            bytes as f64 / 1024.0,
            bytes
        );
    }

    println!();
    run_performance_benchmark(akali_entry, rias_entry);
}

fn find_entry<'a>(entries: &'a [CharacterEntry], id: &str) -> Option<&'a CharacterEntry> {
    entries.iter().find(|e| e.id == id)
}

fn demo_work_area(width: i32, height: i32) -> WorkArea {
    WorkArea {
        left: 0,
        top: 0,
        right: width,
        bottom: height,
    }
}

fn make_demo_model(
    character: &LoadedCharacter,
    theme: ThemeId,
    size: i32,
    area: WorkArea,
) -> CompanionModel {
    let settings = Settings {
        active_character: character.id.clone(),
        theme,
        size,
        auto_move: false,
        always_on_top: true,
        gravity: true,
        show_bubbles: true,
        auto_music: false,
        auto_activity: false,
        pomodoro_focus_mins: 25,
        pomodoro_break_mins: 5,
        timer_mins: 10,
        pomodoro_dnd: true,
        ..Settings::default()
    };
    let mut model = CompanionModel::new(settings, area, &character.manifest);
    model.visual_opacity = 1.0;
    model.slide_offset_y = 0.0;
    model.particles.clear();
    model.bubble_text.clear();
    model.bubble_timer = 0.0;
    model.enter_state(CompanionState::Idle, 999.0, area);
    model.pos_x = ((area.right - model.window_width()) as f32) * 0.5;
    model.pos_y = model.floor_y(area);
    model
}

/// Generates a sleek desktop-card RGBA background matching `palette` with subtle
/// radial accent glow, window header dots, and a bottom taskbar strip.
fn build_desktop_backdrop(width: u32, height: u32, palette: ThemePalette, drx_aura: bool) -> Vec<u8> {
    let mut buf = vec![0u8; (width * height * 4) as usize];
    let w_f = width as f32;
    let h_f = height as f32;
    let taskbar_y = height.saturating_sub(28);

    let bg_top = if drx_aura {
        [13.0f32, 20.0, 38.0]
    } else {
        [
            palette.bg[0] as f32,
            palette.bg[1] as f32,
            palette.bg[2] as f32,
        ]
    };
    let bg_bot = if drx_aura {
        [22.0f32, 34.0, 62.0]
    } else {
        [
            palette.surface[0] as f32,
            palette.surface[1] as f32,
            palette.surface[2] as f32,
        ]
    };
    let glow_rgb = if drx_aura {
        [68.0f32, 168.0, 255.0]
    } else {
        [
            palette.accent[0] as f32,
            palette.accent[1] as f32,
            palette.accent[2] as f32,
        ]
    };
    let gold_rgb = [245.0f32, 198.0, 92.0];

    let cx = w_f * 0.5;
    let cy = h_f * 0.62;

    for y in 0..height {
        let ty = y as f32 / h_f.max(1.0);
        for x in 0..width {
            let idx = ((y * width + x) * 4) as usize;
            let mut r = bg_top[0] + (bg_bot[0] - bg_top[0]) * ty;
            let mut g = bg_top[1] + (bg_bot[1] - bg_top[1]) * ty;
            let mut b = bg_top[2] + (bg_bot[2] - bg_top[2]) * ty;

            // Subtle radial aura behind the companion
            let dx = (x as f32 - cx) / (w_f * 0.42);
            let dy = (y as f32 - cy) / (h_f * 0.44);
            let dist2 = dx * dx + dy * dy;
            let glow = (-dist2 * 2.2).exp() * if palette.is_dark { 0.24 } else { 0.14 };
            r += (glow_rgb[0] - r) * glow;
            g += (glow_rgb[1] - g) * glow;
            b += (glow_rgb[2] - b) * glow;

            if drx_aura {
                let gx = (x as f32 - w_f * 0.72) / (w_f * 0.35);
                let gy = (y as f32 - h_f * 0.24) / (h_f * 0.32);
                let gold = (-(gx * gx + gy * gy) * 2.6).exp() * 0.10;
                r += (gold_rgb[0] - r) * gold;
                g += (gold_rgb[1] - g) * gold;
                b += (gold_rgb[2] - b) * gold;
            }

            // Subtle dot grid on desktop surface
            if y > 24 && y < taskbar_y && (x % 24 == 12) && (y % 24 == 12) {
                let mix = if palette.is_dark { 0.08 } else { 0.06 };
                let target = if palette.is_dark { 255.0 } else { 40.0 };
                r += (target - r) * mix;
                g += (target - g) * mix;
                b += (target - b) * mix;
            }

            // Sleek bottom taskbar strip
            if y >= taskbar_y {
                let tb_mix = if palette.is_dark { 0.45 } else { 0.30 };
                let tb_target = if palette.is_dark { 8.0 } else { 225.0 };
                r = r * (1.0 - tb_mix) + tb_target * tb_mix;
                g = g * (1.0 - tb_mix) + tb_target * tb_mix;
                b = b * (1.0 - tb_mix) + tb_target * tb_mix;
                if y == taskbar_y {
                    r = r * 0.5 + palette.border[0] as f32 * 0.5;
                    g = g * 0.5 + palette.border[1] as f32 * 0.5;
                    b = b * 0.5 + palette.border[2] as f32 * 0.5;
                }
            }

            // 1px outer border
            if x == 0 || y == 0 || x + 1 == width || y + 1 == height {
                r = palette.border[0] as f32;
                g = palette.border[1] as f32;
                b = palette.border[2] as f32;
            }

            buf[idx] = r.clamp(0.0, 255.0) as u8;
            buf[idx + 1] = g.clamp(0.0, 255.0) as u8;
            buf[idx + 2] = b.clamp(0.0, 255.0) as u8;
            buf[idx + 3] = 255;
        }
    }

    // Top-left subtle window control dots
    let dots = [
        (14.0f32, 13.0f32, [248u8, 113, 113]),
        (26.0f32, 13.0f32, [251u8, 191, 36]),
        (38.0f32, 13.0f32, [74u8, 222, 128]),
    ];
    for (dx, dy, rgb) in dots {
        draw_filled_circle(&mut buf, (width, height), (dx, dy), 3.6, rgb, 210);
    }

    // Taskbar centered dock pill
    let pill_w = 88u32;
    let pill_x0 = (width - pill_w) / 2;
    let pill_y0 = taskbar_y + 9;
    for y in pill_y0..(pill_y0 + 10).min(height) {
        for x in pill_x0..(pill_x0 + pill_w).min(width) {
            let idx = ((y * width + x) * 4) as usize;
            let mix = 0.24f32;
            buf[idx] = ((buf[idx] as f32) * (1.0 - mix) + (palette.accent[0] as f32) * mix) as u8;
            buf[idx + 1] =
                ((buf[idx + 1] as f32) * (1.0 - mix) + (palette.accent[1] as f32) * mix) as u8;
            buf[idx + 2] =
                ((buf[idx + 2] as f32) * (1.0 - mix) + (palette.accent[2] as f32) * mix) as u8;
        }
    }

    buf
}

fn draw_filled_circle(
    buf: &mut [u8],
    size: (u32, u32),
    center: (f32, f32),
    radius: f32,
    rgb: [u8; 3],
    alpha: u8,
) {
    let (w, h) = size;
    let (cx, cy) = center;
    let x0 = ((cx - radius - 1.0).floor() as i32).max(0) as u32;
    let x1 = ((cx + radius + 1.0).ceil() as i32).min(w as i32 - 1) as u32;
    let y0 = ((cy - radius - 1.0).floor() as i32).max(0) as u32;
    let y1 = ((cy + radius + 1.0).ceil() as i32).min(h as i32 - 1) as u32;
    for y in y0..=y1 {
        for x in x0..=x1 {
            let dist = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt();
            if dist <= radius + 0.5 {
                let cov = (radius + 0.5 - dist).clamp(0.0, 1.0);
                let a = (alpha as f32 / 255.0) * cov;
                let idx = ((y * w + x) * 4) as usize;
                buf[idx] = ((buf[idx] as f32) * (1.0 - a) + (rgb[0] as f32) * a) as u8;
                buf[idx + 1] = ((buf[idx + 1] as f32) * (1.0 - a) + (rgb[1] as f32) * a) as u8;
                buf[idx + 2] = ((buf[idx + 2] as f32) * (1.0 - a) + (rgb[2] as f32) * a) as u8;
            }
        }
    }
}

/// Alpha-composites a premultiplied RGBA sprite frame onto an opaque RGBA canvas at `dst`.
fn composite_premul_over_opaque(
    canvas: &mut [u8],
    canvas_size: (u32, u32),
    src: &[u8],
    src_size: (u32, u32),
    dst: (i32, i32),
) {
    let (canvas_w, canvas_h) = canvas_size;
    let (src_w, src_h) = src_size;
    let (dst_x, dst_y) = dst;
    for sy in 0..src_h {
        let dy = dst_y + sy as i32;
        if dy < 0 || dy >= canvas_h as i32 {
            continue;
        }
        for sx in 0..src_w {
            let dx = dst_x + sx as i32;
            if dx < 0 || dx >= canvas_w as i32 {
                continue;
            }
            let si = ((sy * src_w + sx) * 4) as usize;
            let sa = src[si + 3];
            if sa == 0 {
                continue;
            }
            let di = ((dy as u32 * canvas_w + dx as u32) * 4) as usize;
            if sa == 255 {
                canvas[di] = src[si];
                canvas[di + 1] = src[si + 1];
                canvas[di + 2] = src[si + 2];
                canvas[di + 3] = 255;
            } else {
                let inv_a = 255 - sa as u32;
                canvas[di] =
                    (src[si] as u32 + (canvas[di] as u32 * inv_a + 127) / 255).min(255) as u8;
                canvas[di + 1] =
                    (src[si + 1] as u32 + (canvas[di + 1] as u32 * inv_a + 127) / 255).min(255)
                        as u8;
                canvas[di + 2] =
                    (src[si + 2] as u32 + (canvas[di + 2] as u32 * inv_a + 127) / 255).min(255)
                        as u8;
                canvas[di + 3] = 255;
            }
        }
    }
}

/// Delta-compressing GIF writer: crops each frame to the dirty bounding box and marks
/// unchanged pixels transparent (`DisposalMethod::Keep`), keeping GIFs crisp and < 1.5 MB.
struct DeltaGifWriter {
    encoder: gif::Encoder<File>,
    width: u32,
    height: u32,
    prev: Option<Vec<u8>>,
}

impl DeltaGifWriter {
    fn new(path: &Path, width: u32, height: u32) -> Self {
        let file = File::create(path).expect("create gif file");
        let mut encoder =
            gif::Encoder::new(file, width as u16, height as u16, &[]).expect("gif encoder");
        encoder.set_repeat(gif::Repeat::Infinite).expect("repeat");
        Self {
            encoder,
            width,
            height,
            prev: None,
        }
    }

    fn push_frame(&mut self, curr: &[u8], delay_cs: u16) {
        let Some(prev) = &self.prev else {
            let mut full = curr.to_vec();
            let mut frame =
                gif::Frame::from_rgba_speed(self.width as u16, self.height as u16, &mut full, 10);
            frame.delay = delay_cs;
            frame.dispose = gif::DisposalMethod::Keep;
            self.encoder.write_frame(&frame).expect("write first frame");
            self.prev = Some(curr.to_vec());
            return;
        };

        let w = self.width;
        let h = self.height;
        let mut min_x = w;
        let mut min_y = h;
        let mut max_x = 0u32;
        let mut max_y = 0u32;

        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                let dr = (curr[i] as i16 - prev[i] as i16).abs();
                let dg = (curr[i + 1] as i16 - prev[i + 1] as i16).abs();
                let db = (curr[i + 2] as i16 - prev[i + 2] as i16).abs();
                if dr > 2 || dg > 2 || db > 2 {
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                }
            }
        }

        if min_x > max_x || min_y > max_y {
            // Identical frame: emit a 1x1 transparent delta frame with the delay
            let mut px = [0u8, 0, 0, 0];
            let mut frame = gif::Frame::from_rgba_speed(1, 1, &mut px, 10);
            frame.delay = delay_cs;
            frame.dispose = gif::DisposalMethod::Keep;
            self.encoder.write_frame(&frame).expect("write noop frame");
            return;
        }

        let bw = max_x - min_x + 1;
        let bh = max_y - min_y + 1;
        let mut sub = vec![0u8; (bw * bh * 4) as usize];
        for sy in 0..bh {
            let y = min_y + sy;
            for sx in 0..bw {
                let x = min_x + sx;
                let ci = ((y * w + x) * 4) as usize;
                let si = ((sy * bw + sx) * 4) as usize;
                let dr = (curr[ci] as i16 - prev[ci] as i16).abs();
                let dg = (curr[ci + 1] as i16 - prev[ci + 1] as i16).abs();
                let db = (curr[ci + 2] as i16 - prev[ci + 2] as i16).abs();
                if dr > 2 || dg > 2 || db > 2 {
                    sub[si] = curr[ci];
                    sub[si + 1] = curr[ci + 1];
                    sub[si + 2] = curr[ci + 2];
                    sub[si + 3] = 255;
                } else {
                    sub[si + 3] = 0; // unchanged -> transparent
                }
            }
        }

        let mut frame = gif::Frame::from_rgba_speed(bw as u16, bh as u16, &mut sub, 10);
        frame.left = min_x as u16;
        frame.top = min_y as u16;
        frame.delay = delay_cs;
        frame.dispose = gif::DisposalMethod::Keep;
        self.encoder.write_frame(&frame).expect("write delta frame");
        self.prev = Some(curr.to_vec());
    }
}

fn step_model(
    model: &mut CompanionModel,
    steps: usize,
    dt: f32,
    area: WorkArea,
    character: &LoadedCharacter,
) {
    let idle_activity = ActivityStatus::default();
    for _ in 0..steps {
        model.tick(dt, area, &idle_activity, &character.manifest);
    }
}

// 1. `drx-akali-showcase.gif`
// DRX Akali (Elite) cycling through her signature poses:
// idle + blink -> wave + greeting bubble -> happy + hearts -> wink + sparkles ->
// run ninja dash -> drinking tea -> sleep + Zzz.
fn render_drx_akali_showcase(akali: &LoadedCharacter, out_path: &Path) {
    let cw: u32 = 360;
    let ch: u32 = 304;
    let delay_cs: u16 = 9; // 90ms -> ~11.1 FPS
    let substeps = 5;
    let sub_dt = 0.018f32;
    let area = demo_work_area(cw as i32, (ch - 28) as i32);

    let mut model = make_demo_model(akali, ThemeId::Ocean, 162, area);
    let rw = model.window_width() as u32;
    let rh = model.window_height() as u32;
    let mut renderer = Renderer::new(rw, rh);
    let backdrop = build_desktop_backdrop(cw, ch, ThemeId::Ocean.palette(), true);
    let mut writer = DeltaGifWriter::new(out_path, cw, ch);

    let mut emit = |model: &mut CompanionModel, renderer: &mut Renderer, frames: usize| {
        for _ in 0..frames {
            step_model(model, substeps, sub_dt, area, akali);
            let mut canvas = backdrop.clone();
            if let Some(rgba) = renderer.render_rgba_frame(model, akali) {
                let dst_x = model.pos_x.round() as i32;
                let dst_y = model.pos_y.round() as i32;
                composite_premul_over_opaque(&mut canvas, (cw, ch), rgba, (rw, rh), (dst_x, dst_y));
            }
            writer.push_frame(&canvas, delay_cs);
        }
    };

    // Scene 1: Idle + breathing + natural blink
    model.enter_state(CompanionState::Idle, 99.0, area);
    model.pos_x = ((cw as i32 - rw as i32) as f32) * 0.5;
    model.pos_y = model.floor_y(area);
    emit(&mut model, &mut renderer, 5);
    model.is_blinking = true;
    model.blink_timer = 0.16;
    emit(&mut model, &mut renderer, 2);
    model.is_blinking = false;
    emit(&mut model, &mut renderer, 3);

    // Scene 2: Wave + greeting bubble + sparkles
    model.enter_state(CompanionState::Wave, 99.0, area);
    model.trigger_squash(0.90, 1.12);
    model.show_important_bubble("Sin maestro. A trabajar.", 1.8, ParticleKind::Sparkle);
    emit(&mut model, &mut renderer, 14);

    // Scene 3: Happy + hearts
    model.enter_state(CompanionState::Happy, 99.0, area);
    model.trigger_squash(0.88, 1.14);
    model.show_important_bubble("Hmph... nada mal.", 1.6, ParticleKind::Heart);
    emit(&mut model, &mut renderer, 12);

    // Scene 4: Wink + sparkles
    model.enter_state(CompanionState::Wink, 99.0, area);
    model.trigger_squash(1.06, 0.94);
    model.show_important_bubble("Muy lento. Estilo DRX.", 1.5, ParticleKind::Sparkle);
    emit(&mut model, &mut renderer, 12);

    // Scene 5: Ninja Run dash across taskbar
    model.bubble_timer = 0.0;
    model.enter_state(CompanionState::Run, 99.0, area);
    model.walk_speed = 190.0;
    model.walk_target_x = (cw as i32 - rw as i32 + 24) as f32;
    model.facing_right = true;
    emit(&mut model, &mut renderer, 7);
    model.walk_target_x = ((cw as i32 - rw as i32) as f32) * 0.5;
    model.facing_right = false;
    emit(&mut model, &mut renderer, 8);

    // Scene 6: Drinking tea break
    model.pos_x = ((cw as i32 - rw as i32) as f32) * 0.5;
    model.enter_state(CompanionState::Drinking, 99.0, area);
    model.show_important_bubble("Tsk... solo un sorbo.", 1.6, ParticleKind::Sparkle);
    emit(&mut model, &mut renderer, 11);

    // Scene 7: Sleep + Zzz particles
    model.bubble_timer = 0.0;
    model.enter_state(CompanionState::Sleep, 99.0, area);
    model.spawn_burst(ParticleKind::Zzz, 2);
    emit(&mut model, &mut renderer, 12);
}

// 2. `interactions-physics.gif`
// DRX Akali (Elite) walking -> drag pendulum tilt -> gravity drop bounce with squash/stretch -> headpat hearts.
fn render_interactions_physics(akali: &LoadedCharacter, out_path: &Path) {
    let cw: u32 = 400;
    let ch: u32 = 304;
    let delay_cs: u16 = 8; // 80ms -> 12.5 FPS
    let substeps = 5;
    let sub_dt = 0.016f32;
    let area = demo_work_area(cw as i32, (ch - 28) as i32);

    let mut model = make_demo_model(akali, ThemeId::Dark, 158, area);
    let rw = model.window_width() as u32;
    let rh = model.window_height() as u32;
    let mut renderer = Renderer::new(rw, rh);
    let backdrop = build_desktop_backdrop(cw, ch, ThemeId::Dark.palette(), false);
    let mut writer = DeltaGifWriter::new(out_path, cw, ch);

    let center_x = ((cw as i32 - rw as i32) as f32) * 0.5;
    let floor_y = model.floor_y(area);

    let mut render_frame = |model: &CompanionModel, renderer: &mut Renderer| {
        let mut canvas = backdrop.clone();
        if let Some(rgba) = renderer.render_rgba_frame(model, akali) {
            let dst_x = model.pos_x.round() as i32;
            let dst_y = model.pos_y.round() as i32;
            composite_premul_over_opaque(&mut canvas, (cw, ch), rgba, (rw, rh), (dst_x, dst_y));
        }
        writer.push_frame(&canvas, delay_cs);
    };

    // Phase 1: Walk smoothly from left to center
    model.pos_x = center_x - 78.0;
    model.pos_y = floor_y;
    model.enter_state(CompanionState::Walk, 99.0, area);
    model.walk_speed = 98.0;
    model.walk_target_x = center_x;
    model.facing_right = true;
    for _ in 0..14 {
        step_model(&mut model, substeps, sub_dt, area, akali);
        render_frame(&model, &mut renderer);
    }

    // Phase 2: Drag lift + horizontal sway driving real pendulum tilt physics
    model.on_drag_start(area, &akali.manifest);
    model.bubble_text = "¡Oye! ¡Cuidado con la kama!".to_string();
    model.bubble_timer = 2.0;
    let drag_frames = 22usize;
    for i in 0..drag_frames {
        let t = i as f32 / (drag_frames - 1) as f32;
        let prev_x = model.pos_x;
        let lift = (t * std::f32::consts::PI * 0.65).sin().clamp(0.0, 1.0);
        let sway = (t * std::f32::consts::TAU * 1.15).sin() * 58.0;
        model.pos_x = center_x + sway;
        model.pos_y = floor_y - 68.0 * lift;
        model.drag_vel_x = (model.pos_x - prev_x) / (substeps as f32 * sub_dt);
        step_model(&mut model, substeps, sub_dt, area, akali);
        render_frame(&model, &mut renderer);
    }

    // Phase 3: Drop release -> real gravity fall + elastic landing squash/stretch
    model.pos_x = center_x;
    model.bubble_timer = 0.0;
    model.on_drag_release(area);
    for _ in 0..18 {
        step_model(&mut model, substeps, sub_dt, area, akali);
        render_frame(&model, &mut renderer);
    }

    // Phase 4: Headpat interaction -> Shy pose + hearts burst
    model.enter_state(CompanionState::Shy, 99.0, area);
    model.trigger_squash(1.10, 0.90);
    model.show_important_bubble("¡Tsk! Quita esa mano...", 2.0, ParticleKind::Heart);
    for i in 0..22 {
        if i == 8 {
            model.spawn_burst(ParticleKind::Heart, 4);
        }
        step_model(&mut model, substeps, sub_dt, area, akali);
        render_frame(&model, &mut renderer);
    }
}

// 3. `study-and-themes.gif`
// Study Mode Pomodoro HUD + speech bubbles across Midnight (`Dark`), `Sakura`, and `Ocean`
// palettes with DRX Akali (Elite) & Rias.
fn render_study_and_themes(
    akali: &LoadedCharacter,
    rias: &LoadedCharacter,
    out_path: &Path,
) {
    let cw: u32 = 360;
    let ch: u32 = 316;
    let delay_cs: u16 = 10; // 100ms -> 10 FPS
    let substeps = 6;
    let sub_dt = 0.0166f32;
    let area = demo_work_area(cw as i32, (ch - 28) as i32);

    let mut writer = DeltaGifWriter::new(out_path, cw, ch);

    let mut render_segment = |character: &LoadedCharacter,
                              theme: ThemeId,
                              drx_aura: bool,
                              setup: &dyn Fn(&mut CompanionModel),
                              frames: usize| {
        let mut model = make_demo_model(character, theme, 158, area);
        let rw = model.window_width() as u32;
        let rh = model.window_height() as u32;
        let mut renderer = Renderer::new(rw, rh);
        let backdrop = build_desktop_backdrop(cw, ch, theme.palette(), drx_aura);
        setup(&mut model);
        for _ in 0..frames {
            step_model(&mut model, substeps, sub_dt, area, character);
            let mut canvas = backdrop.clone();
            if let Some(rgba) = renderer.render_rgba_frame(&model, character) {
                let dst_x = model.pos_x.round() as i32;
                let dst_y = model.pos_y.round() as i32;
                composite_premul_over_opaque(&mut canvas, (cw, ch), rgba, (rw, rh), (dst_x, dst_y));
            }
            writer.push_frame(&canvas, delay_cs);
        }
    };

    // Segment 1: Midnight (Dark) + DRX Akali (Elite) — Pomodoro Focus
    render_segment(
        akali,
        ThemeId::Dark,
        false,
        &|m| {
            m.start_pomodoro(area);
            m.study_secs = 24.0 * 60.0 + 58.0;
            m.show_important_bubble("Midnight · Pomodoro Focus", 3.0, ParticleKind::Sparkle);
        },
        24,
    );

    // Segment 2: Sakura + Rias — Study Mode Pomodoro Break
    render_segment(
        rias,
        ThemeId::Sakura,
        false,
        &|m| {
            m.study_mode = StudyTimerMode::PomodoroBreak;
            m.study_secs = 4.0 * 60.0 + 59.0;
            m.study_running = true;
            m.enter_state(CompanionState::Studying, 99.0, area);
            m.show_important_bubble("Sakura · Rias Study Break", 3.0, ParticleKind::Heart);
        },
        24,
    );

    // Segment 3: Ocean + DRX Akali (Elite) — Stopwatch Focus
    render_segment(
        akali,
        ThemeId::Ocean,
        true,
        &|m| {
            m.start_stopwatch(area);
            m.study_secs = 12.0 * 60.0 + 34.0;
            m.show_important_bubble("Ocean · Cronómetro activo", 3.0, ParticleKind::Sparkle);
        },
        24,
    );
}

fn run_performance_benchmark(akali_entry: &CharacterEntry, rias_entry: &CharacterEntry) {
    println!("=== Chibi Companion — Reproducible --release Performance Benchmark ===");
    println!();

    // 1. Sprite RAM: Eager 54 x 512x512 baseline vs Lazy LRU cache
    let akali = load_character(akali_entry).expect("fresh load drx-akali-elite");
    let rias = load_character(rias_entry).expect("fresh load rias");

    let akali_startup_bytes = akali.approx_sprite_ram_bytes();
    let akali_startup_count = akali.cached_sprite_count();
    let rias_startup_bytes = rias.approx_sprite_ram_bytes();
    let rias_startup_count = rias.cached_sprite_count();

    let twelve_poses = [
        SpriteKey::Idle,
        SpriteKey::Blink,
        SpriteKey::Wave,
        SpriteKey::Walk,
        SpriteKey::Run,
        SpriteKey::Happy,
        SpriteKey::Jump,
        SpriteKey::Wink,
        SpriteKey::Shy,
        SpriteKey::Surprised,
        SpriteKey::Drinking,
        SpriteKey::Drag,
    ];
    for &pose in &twelve_poses {
        akali.with_sprite(pose, akali.manifest.default_size, |_| {});
        rias.with_sprite(pose, rias.manifest.default_size, |_| {});
    }

    let akali_12_bytes = akali.approx_sprite_ram_bytes();
    let akali_12_count = akali.cached_sprite_count();
    let rias_12_bytes = rias.approx_sprite_ram_bytes();
    let rias_12_count = rias.cached_sprite_count();

    let pct_saved = |bytes: usize| -> f64 {
        (1.0 - (bytes as f64 / EAGER_BASELINE_BYTES as f64)) * 100.0
    };

    println!("[1] Sprite RAM (Lazy LRU Cache vs Eager 54 x 512x512 RGBA Baseline)");
    println!(
        "  Eager baseline (54 x 512x512 RGBA) : {:>12} B ({:>5.2} MiB)",
        EAGER_BASELINE_BYTES,
        EAGER_BASELINE_BYTES as f64 / (1024.0 * 1024.0)
    );
    println!(
        "  DRX Akali startup ({} sprite)       : {:>12} B ({:>5.2} MiB)  [-{:.1}%]",
        akali_startup_count,
        akali_startup_bytes,
        akali_startup_bytes as f64 / (1024.0 * 1024.0),
        pct_saved(akali_startup_bytes)
    );
    println!(
        "  DRX Akali after 12 poses ({} LRU)  : {:>12} B ({:>5.2} MiB)  [-{:.1}%]",
        akali_12_count,
        akali_12_bytes,
        akali_12_bytes as f64 / (1024.0 * 1024.0),
        pct_saved(akali_12_bytes)
    );
    println!(
        "  Rias startup ({} sprite)            : {:>12} B ({:>5.2} MiB)  [-{:.1}%]",
        rias_startup_count,
        rias_startup_bytes,
        rias_startup_bytes as f64 / (1024.0 * 1024.0),
        pct_saved(rias_startup_bytes)
    );
    println!(
        "  Rias after 12 poses ({} LRU)       : {:>12} B ({:>5.2} MiB)  [-{:.1}%]",
        rias_12_count,
        rias_12_bytes,
        rias_12_bytes as f64 / (1024.0 * 1024.0),
        pct_saved(rias_12_bytes)
    );
    println!();

    // 2. Render latency (us/frame) with speech bubble + Pomodoro HUD: cold vs cached glyphs
    let area = demo_work_area(1920, 1040);
    let mut model = make_demo_model(&akali, ThemeId::Ocean, akali.manifest.default_size, area);
    model.start_pomodoro(area);
    model.study_secs = 24.0 * 60.0 + 42.0;
    model.show_important_bubble(
        "¡DRX Akali en modo enfoque!",
        10.0,
        ParticleKind::Sparkle,
    );
    let (sprite_key, _) = model.current_sprite();
    akali.with_sprite(sprite_key, model.settings.size, |_| {});

    let rw = model.window_width() as u32;
    let rh = model.window_height() as u32;

    // Cold glyph pass (fresh Renderer)
    let mut cold_samples_us = Vec::with_capacity(20);
    let mut cold_glyphs = 0usize;
    for _ in 0..20 {
        let mut r = Renderer::new(rw, rh);
        let t0 = Instant::now();
        let frame = r.render_rgba_frame(&model, &akali);
        let dt_us = t0.elapsed().as_secs_f64() * 1_000_000.0;
        assert!(frame.is_some());
        cold_glyphs = r.glyph_cache_len();
        cold_samples_us.push(dt_us);
    }
    cold_samples_us.sort_by(|a, b| a.total_cmp(b));
    let cold_median_us = cold_samples_us[cold_samples_us.len() / 2];

    // Warm/cached glyph pass
    let mut warm_renderer = Renderer::new(rw, rh);
    let _ = warm_renderer.render_rgba_frame(&model, &akali);
    let warm_glyphs = warm_renderer.glyph_cache_len();
    let warm_iters = 400usize;
    let t_warm = Instant::now();
    for _ in 0..warm_iters {
        let frame = warm_renderer.render_rgba_frame(&model, &akali);
        std::hint::black_box(frame);
    }
    let warm_avg_us = (t_warm.elapsed().as_secs_f64() * 1_000_000.0) / warm_iters as f64;
    let speedup = cold_median_us / warm_avg_us.max(0.001);

    println!(
        "[2] Render Latency (Speech Bubble + Pomodoro HUD, {}x{} RGBA)",
        rw, rh
    );
    println!(
        "  Cold glyph pass (median of 20)     : {:>8.1} us/frame  (glyph_cache_len = {})",
        cold_median_us, cold_glyphs
    );
    println!(
        "  Cached glyph pass (avg of 400)     : {:>8.1} us/frame  (glyph_cache_len = {}, {:.2}x faster)",
        warm_avg_us, warm_glyphs, speedup
    );
    println!();

    // 3. Adaptive frame pacing intervals (measured after real model.tick() calls)
    let idle_act = ActivityStatus::default();
    model.study_mode = StudyTimerMode::Off;
    model.study_running = false;
    model.particles.clear();
    model.bubble_timer = 0.0;
    model.visual_opacity = 1.0;

    model.enter_state(CompanionState::Walk, 99.0, area);
    model.tick(0.016, area, &idle_act, &akali.manifest);
    let active_ms = model.recommended_frame_interval_ms();

    model.enter_state(CompanionState::Idle, 999.0, area);
    model.particles.clear();
    model.bubble_timer = 0.0;
    for _ in 0..40 {
        model.tick(0.05, area, &idle_act, &akali.manifest);
    }
    let calm_idle_ms = model.recommended_frame_interval_ms();

    model.enter_state(CompanionState::Studying, 999.0, area);
    model.manual_study_pose = true;
    model.particles.clear();
    model.bubble_timer = 0.0;
    for _ in 0..40 {
        model.tick(0.05, area, &idle_act, &akali.manifest);
    }
    let calm_study_ms = model.recommended_frame_interval_ms();

    model.manual_study_pose = false;
    model.enter_state(CompanionState::Sleep, 999.0, area);
    model.particles.clear();
    model.bubble_timer = 0.0;
    for _ in 0..30 {
        model.tick(0.066, area, &idle_act, &akali.manifest);
    }
    let sleep_ms = model.recommended_frame_interval_ms();

    model.enter_state(CompanionState::OutroWave, 2.0, area);
    model.visual_opacity = 0.0;
    let hidden_ms = model.recommended_frame_interval_ms();
    let hidden_rendered = warm_renderer.render_rgba_frame(&model, &akali).is_some();

    assert_eq!(active_ms, 16);
    assert_eq!(calm_idle_ms, 50);
    assert_eq!(calm_study_ms, 50);
    assert_eq!(sleep_ms, 66);
    assert_eq!(hidden_ms, 250);
    assert!(!hidden_rendered);

    println!("[3] Adaptive Frame Pacing (real ticked CompanionModel::recommended_frame_interval_ms)");
    println!(
        "  Active / Music / Gaming / VFX      : {:>3} ms (~60 FPS, baseline)",
        active_ms
    );
    println!(
        "  Calm Idle / Studying (ticked)      : {:>3} ms / {:>2} ms (~20 FPS, -66.7% redraws vs 60 FPS)",
        calm_idle_ms, calm_study_ms
    );
    println!(
        "  Calm Sleep (ticked + Zzz)          : {:>3} ms (~15 FPS, -75.0% redraws vs 60 FPS)",
        sleep_ms
    );
    println!(
        "  Visually hidden (opacity <= 0.002) : {:>3} ms (poll 4 Hz, rendered={} -> 0 FPS / -100% redraws)",
        hidden_ms, hidden_rendered
    );
}
