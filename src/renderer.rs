//! High-speed premultiplied 32-bit RGBA renderer using `tiny-skia` + `fontdue`.
//! Draws ground shadow, character sprite, vector particles, Study Mode Pomodoro/Stopwatch
//! pill HUD, and glyph-safe speech bubbles (zero broken emoji boxes).

use fontdue::{Font, FontSettings};
use std::f32::consts::{FRAC_PI_2, TAU};
use tiny_skia::{
    Color, FillRule, FilterQuality, GradientStop, LineCap, LineJoin, LinearGradient, Paint,
    PathBuilder, Pixmap, PixmapPaint, Point, Rect, SpreadMode, Stroke, Transform,
};

use crate::character::LoadedCharacter;
use crate::peer_chibi::PeerChibiModel;
use crate::state::{CompanionModel, CompanionState, Particle, ParticleKind, StudyHudInfo};
use crate::theme::ThemePalette;

pub struct Renderer {
    pixmap: Pixmap,
    font: Option<Font>,
}

impl Renderer {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            pixmap: Pixmap::new(width.max(1), height.max(1)).expect("valid pixmap"),
            font: load_system_font(),
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        let w = width.max(1);
        let h = height.max(1);
        if self.pixmap.width() != w || self.pixmap.height() != h {
            self.pixmap = Pixmap::new(w, h).expect("valid pixmap");
        }
    }

    fn render_scene(&mut self, model: &CompanionModel, character: &LoadedCharacter) -> bool {
        self.pixmap.fill(Color::TRANSPARENT);
        let opacity = model.visual_opacity.clamp(0.0, 1.0);
        if opacity <= 0.002 {
            return false;
        }

        let w = self.pixmap.width() as f32;
        let sprite_size = model.settings.size as f32;

        // 1. Ground shadow
        if !matches!(model.state, CompanionState::Drag | CompanionState::Fall) {
            let shadow_scale = (1.0 + model.hop_offset_y / 60.0).max(0.55);
            let sw = sprite_size * 0.44 * shadow_scale;
            let sh = (sprite_size * 0.065 * shadow_scale).max(6.0);
            let sx = w * 0.5 - sw * 0.5;
            let sy = model.pad_top as f32 + sprite_size - sh * 0.85 + model.slide_offset_y;
            if let Some(rect) = Rect::from_xywh(sx, sy, sw, sh) {
                if let Some(path) = PathBuilder::from_oval(rect) {
                    let mut paint = Paint::default();
                    paint.anti_alias = true;
                    paint.set_color(Color::from_rgba8(
                        20,
                        12,
                        24,
                        ((52.0 * shadow_scale * opacity) as u8).min(255),
                    ));
                    self.pixmap
                        .fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
                }
            }
        }

        // 2. Character sprite
        let (key, flip) = model.current_sprite();
        let src = character.get_sprite(key, flip);
        let breath_speed = if model.state == CompanionState::Sleep {
            1.6
        } else {
            2.5
        };
        let breath_amp = if model.state == CompanionState::Sleep {
            0.024
        } else {
            0.018
        };
        let breath = (model.anim_time * breath_speed).sin() * breath_amp;
        let sx = model.squash_x * (1.0 - breath * 0.65);
        let sy = model.squash_y * (1.0 + breath);

        let anchor_x = w * 0.5;
        let anchor_y =
            model.pad_top as f32 + sprite_size + model.slide_offset_y + model.hop_offset_y;

        let scale_src_x = sprite_size / src.width() as f32;
        let scale_src_y = sprite_size / src.height() as f32;

        // When lifted/dragged, pivot from the top grab point so the body & legs swing
        // genuinely behind cursor acceleration like a real hanging chibi plushie!
        let ts = if model.state == CompanionState::Drag {
            let pivot_y_frac = 0.14f32;
            let pivot_screen_y = model.pad_top as f32
                + sprite_size * pivot_y_frac
                + model.slide_offset_y
                + model.hop_offset_y;
            Transform::from_translate(
                -(src.width() as f32) * 0.5,
                -(src.height() as f32) * pivot_y_frac,
            )
            .post_scale(scale_src_x * sx, scale_src_y * sy)
            .post_rotate(model.tilt_deg)
            .post_translate(anchor_x, pivot_screen_y)
        } else {
            Transform::from_translate(-(src.width() as f32) * 0.5, -(src.height() as f32))
                .post_scale(scale_src_x * sx, scale_src_y * sy)
                .post_rotate(model.tilt_deg)
                .post_translate(anchor_x, anchor_y)
        };

        let pm_paint = PixmapPaint {
            opacity,
            blend_mode: tiny_skia::BlendMode::SourceOver,
            quality: FilterQuality::Bilinear,
        };
        self.pixmap.draw_pixmap(0, 0, src.as_ref(), &pm_paint, ts, None);

        // 3. Vector particles
        for p in &model.particles {
            draw_particle(&mut self.pixmap, p, opacity);
        }

        // 4. Sleek Glassmorphic Study Mode HUD Card
        let mut hud_top_y = model.pad_top as f32 - 8.0;
        if let Some(hud) = model.study_hud_info() {
            if let Some(top_y) = draw_study_timer_card(
                &mut self.pixmap,
                self.font.as_ref(),
                model,
                &hud,
                opacity,
            ) {
                hud_top_y = top_y - 6.0;
            }
        }

        // 5. Speech bubble (glyph-safe!)
        if model.bubble_timer > 0.0 && !model.bubble_text.is_empty() {
            draw_speech_bubble(&mut self.pixmap, self.font.as_ref(), model, hud_top_y, opacity);
        }

        true
    }

    fn render_peer_scene(
        &mut self,
        peer: &PeerChibiModel,
        character: &LoadedCharacter,
        palette: ThemePalette,
    ) -> bool {
        self.pixmap.fill(Color::TRANSPARENT);
        let opacity = peer.visual_opacity.clamp(0.0, 1.0);
        if !peer.visible || opacity <= 0.002 {
            return false;
        }

        let w = self.pixmap.width() as f32;
        let sprite_size = peer.size as f32;

        // 1. Ground shadow
        if !peer.dragging {
            let shadow_scale = (1.0 + peer.hop_offset_y / 60.0).max(0.55);
            let sw = sprite_size * 0.44 * shadow_scale;
            let sh = (sprite_size * 0.065 * shadow_scale).max(6.0);
            let sx = w * 0.5 - sw * 0.5;
            let sy = peer.pad_top as f32 + sprite_size - sh * 0.85 + peer.slide_offset_y;
            if let Some(rect) = Rect::from_xywh(sx, sy, sw, sh) {
                if let Some(path) = PathBuilder::from_oval(rect) {
                    let mut paint = Paint::default();
                    paint.anti_alias = true;
                    paint.set_color(Color::from_rgba8(
                        20,
                        12,
                        24,
                        ((52.0 * shadow_scale * opacity) as u8).min(255),
                    ));
                    self.pixmap
                        .fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
                }
            }
        }

        // 2. Peer character sprite (uses the exact character & pose configured on their PC!)
        let (key, flip) = peer.current_sprite();
        let src = character.get_sprite(key, flip);
        let breath = (peer.anim_time * 2.4).sin() * 0.018;
        let sx = peer.squash_x * (1.0 - breath * 0.65);
        let sy = peer.squash_y * (1.0 + breath);

        let anchor_x = w * 0.5;
        let anchor_y =
            peer.pad_top as f32 + sprite_size + peer.slide_offset_y + peer.hop_offset_y;

        let scale_src_x = sprite_size / src.width() as f32;
        let scale_src_y = sprite_size / src.height() as f32;

        let ts = if peer.dragging {
            let pivot_y_frac = 0.14f32;
            let pivot_screen_y = peer.pad_top as f32
                + sprite_size * pivot_y_frac
                + peer.slide_offset_y
                + peer.hop_offset_y;
            Transform::from_translate(
                -(src.width() as f32) * 0.5,
                -(src.height() as f32) * pivot_y_frac,
            )
            .post_scale(scale_src_x * sx, scale_src_y * sy)
            .post_rotate(peer.tilt_deg)
            .post_translate(anchor_x, pivot_screen_y)
        } else {
            Transform::from_translate(-(src.width() as f32) * 0.5, -(src.height() as f32))
                .post_scale(scale_src_x * sx, scale_src_y * sy)
                .post_rotate(peer.tilt_deg)
                .post_translate(anchor_x, anchor_y)
        };

        let pm_paint = PixmapPaint {
            opacity,
            blend_mode: tiny_skia::BlendMode::SourceOver,
            quality: FilterQuality::Bilinear,
        };
        self.pixmap.draw_pixmap(0, 0, src.as_ref(), &pm_paint, ts, None);

        // 3. Vector particles
        for p in &peer.particles {
            draw_particle(&mut self.pixmap, p, opacity);
        }

        // 4. Online friend nameplate pill below feet
        if !peer.name.is_empty() {
            let badge_y = (peer.pad_top as f32 + sprite_size + 4.0 + peer.slide_offset_y)
                .min(self.pixmap.height() as f32 - 24.0);
            draw_peer_name_badge(
                &mut self.pixmap,
                self.font.as_ref(),
                &peer.name,
                badge_y,
                palette,
                opacity,
            );
        }

        // 5. Friend's own speech bubble right above their head!
        if peer.bubble_timer > 0.0 && !peer.bubble_text.is_empty() {
            draw_bubble_custom(
                &mut self.pixmap,
                self.font.as_ref(),
                &peer.bubble_text,
                peer.bubble_timer,
                peer.pad_top as f32 - 6.0,
                peer.hop_offset_y,
                peer.slide_offset_y,
                palette,
                opacity,
            );
        }

        true
    }

    #[cfg(target_os = "windows")]
    pub fn render_peer(
        &mut self,
        peer: &PeerChibiModel,
        character: &LoadedCharacter,
        palette: ThemePalette,
        bgra_out: &mut [u8],
    ) {
        if !self.render_peer_scene(peer, character, palette) {
            bgra_out.fill(0);
            return;
        }
        let src_bytes = self.pixmap.data();
        for (sp, dp) in src_bytes
            .chunks_exact(4)
            .zip(bgra_out.chunks_exact_mut(4))
        {
            dp[0] = sp[2];
            dp[1] = sp[1];
            dp[2] = sp[0];
            dp[3] = sp[3];
        }
    }

    #[cfg(not(target_os = "windows"))]
    #[allow(dead_code)]
    pub fn render_peer_to_argb_u32(
        &mut self,
        peer: &PeerChibiModel,
        character: &LoadedCharacter,
        palette: ThemePalette,
        argb_out: &mut [u32],
    ) {
        if !self.render_peer_scene(peer, character, palette) {
            argb_out.fill(0);
            return;
        }
        let src_bytes = self.pixmap.data();
        for (sp, dp) in src_bytes.chunks_exact(4).zip(argb_out.iter_mut()) {
            *dp = ((sp[3] as u32) << 24)
                | ((sp[0] as u32) << 16)
                | ((sp[1] as u32) << 8)
                | (sp[2] as u32);
        }
    }

    #[cfg(target_os = "windows")]
    pub fn render(
        &mut self,
        model: &CompanionModel,
        character: &LoadedCharacter,
        bgra_out: &mut [u8],
    ) {
        if !self.render_scene(model, character) {
            bgra_out.fill(0);
            return;
        }

        // Premultiplied RGBA -> BGRA for Win32 UpdateLayeredWindow
        let src_bytes = self.pixmap.data();
        for (sp, dp) in src_bytes
            .chunks_exact(4)
            .zip(bgra_out.chunks_exact_mut(4))
        {
            dp[0] = sp[2];
            dp[1] = sp[1];
            dp[2] = sp[0];
            dp[3] = sp[3];
        }
    }

    #[cfg(not(target_os = "windows"))]
    pub fn render_to_argb_u32(
        &mut self,
        model: &CompanionModel,
        character: &LoadedCharacter,
        argb_out: &mut [u32],
    ) {
        if !self.render_scene(model, character) {
            argb_out.fill(0);
            return;
        }

        // Premultiplied RGBA -> ARGB u32 (`0xAARRGGBB`) for softbuffer
        let src_bytes = self.pixmap.data();
        for (sp, dp) in src_bytes.chunks_exact(4).zip(argb_out.iter_mut()) {
            *dp = ((sp[3] as u32) << 24)
                | ((sp[0] as u32) << 16)
                | ((sp[1] as u32) << 8)
                | (sp[2] as u32);
        }
    }
}

fn draw_study_timer_card(
    pixmap: &mut Pixmap,
    font: Option<&Font>,
    model: &CompanionModel,
    hud: &StudyHudInfo,
    global_opacity: f32,
) -> Option<f32> {
    let font = font?;
    let alpha_f = global_opacity.clamp(0.0, 1.0);
    let alpha = (244.0 * alpha_f) as u8;
    if alpha < 6 {
        return None;
    }

    let sub_px = 9.0f32;
    let time_px = 18.5f32;
    let (sub_glyphs, sub_w) = layout_tracked_glyphs(font, hud.subtitle, sub_px, 1.45);
    let (time_glyphs, time_w) = layout_supported_glyphs(font, &hud.time_text, time_px);

    let dial_size = 28.0f32;
    let pad_l = 12.0f32;
    let pad_r = 14.0f32;
    let gap = 10.0f32;
    let text_col_w = sub_w.max(time_w);
    let pw = pixmap.width() as f32;

    let bw = (pad_l + dial_size + gap + text_col_w + pad_r).clamp(124.0, pw - 10.0);
    let bh = 46.0f32;
    let bx = (pw - bw) * 0.5;
    let by = (model.pad_top as f32 - bh - 6.0 + model.slide_offset_y * 0.5).max(36.0);

    if let Some(shadow_path) = rounded_rect(bx, by + 3.0, bw, bh, 15.0) {
        let mut sp = Paint::default();
        sp.anti_alias = true;
        sp.set_color(Color::from_rgba8(12, 6, 20, (105.0 * alpha_f) as u8));
        pixmap.fill_path(&shadow_path, &sp, FillRule::Winding, Transform::identity(), None);
    }

    if let Some(card_path) = rounded_rect(bx, by, bw, bh, 15.0) {
        let mut fill = Paint::default();
        fill.anti_alias = true;
        if let Some(grad) = LinearGradient::new(
            Point::from_xy(bx, by),
            Point::from_xy(bx, by + bh),
            vec![
                GradientStop::new(0.0, Color::from_rgba8(32, 24, 44, alpha)),
                GradientStop::new(1.0, Color::from_rgba8(20, 15, 28, alpha)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        ) {
            fill.shader = grad;
        } else {
            fill.set_color(Color::from_rgba8(26, 20, 36, alpha));
        }
        pixmap.fill_path(&card_path, &fill, FillRule::Winding, Transform::identity(), None);

        if let Some(rim_path) = rounded_rect(bx + 2.0, by + 1.2, bw - 4.0, bh * 0.45, 13.0) {
            let mut rp = Paint::default();
            rp.anti_alias = true;
            rp.set_color(Color::from_rgba8(255, 245, 255, (18.0 * alpha_f) as u8));
            pixmap.fill_path(&rim_path, &rp, FillRule::Winding, Transform::identity(), None);
        }

        let mut border = Paint::default();
        border.anti_alias = true;
        border.set_color(Color::from_rgba8(
            hud.accent[0],
            hud.accent[1],
            hud.accent[2],
            (210.0 * alpha_f) as u8,
        ));
        let stroke = Stroke {
            width: 1.6,
            ..Default::default()
        };
        pixmap.stroke_path(&card_path, &border, &stroke, Transform::identity(), None);
    }

    let dial_cx = bx + pad_l + dial_size * 0.5;
    let dial_cy = by + (bh - 3.0) * 0.5;
    let dial_r = 10.5f32;

    if let Some(ring_rect) = Rect::from_xywh(
        dial_cx - dial_r,
        dial_cy - dial_r,
        dial_r * 2.0,
        dial_r * 2.0,
    ) {
        if let Some(circle) = PathBuilder::from_oval(ring_rect) {
            let mut bg = Paint::default();
            bg.anti_alias = true;
            bg.set_color(Color::from_rgba8(255, 255, 255, (32.0 * alpha_f) as u8));
            let st = Stroke {
                width: 2.6,
                ..Default::default()
            };
            pixmap.stroke_path(&circle, &bg, &st, Transform::identity(), None);
        }
    }

    if hud.is_paused {
        let mut pp = Paint::default();
        pp.anti_alias = true;
        pp.set_color(Color::from_rgba8(hud.accent[0], hud.accent[1], hud.accent[2], alpha));
        for ox in [-3.4f32, 1.0f32] {
            if let Some(bar) = rounded_rect(dial_cx + ox, dial_cy - 5.0, 2.5, 10.0, 1.2) {
                pixmap.fill_path(&bar, &pp, FillRule::Winding, Transform::identity(), None);
            }
        }
    } else if hud.is_stopwatch {
        if let Some(crown) = rounded_rect(dial_cx - 2.6, dial_cy - dial_r - 3.6, 5.2, 2.4, 1.1) {
            let mut cp = Paint::default();
            cp.anti_alias = true;
            cp.set_color(Color::from_rgba8(hud.accent[0], hud.accent[1], hud.accent[2], alpha));
            pixmap.fill_path(&crown, &cp, FillRule::Winding, Transform::identity(), None);
        }
        draw_arc_stroke(
            pixmap,
            dial_cx,
            dial_cy,
            dial_r,
            hud.progress.max(0.06),
            hud.accent,
            alpha,
            2.6,
        );
        let ang = -FRAC_PI_2 + hud.progress * TAU;
        let mut pb = PathBuilder::new();
        pb.move_to(dial_cx, dial_cy);
        pb.line_to(dial_cx + ang.cos() * (dial_r - 3.0), dial_cy + ang.sin() * (dial_r - 3.0));
        if let Some(hand) = pb.finish() {
            let mut hp = Paint::default();
            hp.anti_alias = true;
            hp.set_color(Color::from_rgba8(255, 248, 252, alpha));
            let st = Stroke {
                width: 1.9,
                line_cap: LineCap::Round,
                ..Default::default()
            };
            pixmap.stroke_path(&hand, &hp, &st, Transform::identity(), None);
        }
    } else {
        draw_arc_stroke(
            pixmap,
            dial_cx,
            dial_cy,
            dial_r,
            hud.progress.max(0.04),
            hud.accent,
            alpha,
            2.8,
        );
        let pulse = 3.0 + (model.anim_time * 3.0).sin() * 0.7;
        if let Some(dot_r) = Rect::from_xywh(dial_cx - pulse, dial_cy - pulse, pulse * 2.0, pulse * 2.0) {
            if let Some(dot) = PathBuilder::from_oval(dot_r) {
                let mut dp = Paint::default();
                dp.anti_alias = true;
                dp.set_color(Color::from_rgba8(hud.accent[0], hud.accent[1], hud.accent[2], alpha));
                pixmap.fill_path(&dot, &dp, FillRule::Winding, Transform::identity(), None);
            }
        }
    }

    let text_x = bx + pad_l + dial_size + gap;
    blit_glyphs(
        pixmap,
        &sub_glyphs,
        text_x,
        by + 14.5,
        [hud.accent_soft[0], hud.accent_soft[1], hud.accent_soft[2]],
        alpha_f,
    );
    blit_glyphs(
        pixmap,
        &time_glyphs,
        text_x,
        by + 34.5,
        [255, 249, 253],
        alpha_f,
    );

    let track_x = bx + 14.0;
    let track_w = bw - 28.0;
    let track_y = by + bh - 4.2;
    if let Some(track) = rounded_rect(track_x, track_y, track_w, 2.2, 1.1) {
        let mut tp = Paint::default();
        tp.anti_alias = true;
        tp.set_color(Color::from_rgba8(255, 255, 255, (24.0 * alpha_f) as u8));
        pixmap.fill_path(&track, &tp, FillRule::Winding, Transform::identity(), None);
    }
    let fill_frac = hud.progress.clamp(0.03, 1.0);
    if let Some(bar) = rounded_rect(track_x, track_y, track_w * fill_frac, 2.2, 1.1) {
        let mut bp = Paint::default();
        bp.anti_alias = true;
        bp.set_color(Color::from_rgba8(hud.accent[0], hud.accent[1], hud.accent[2], alpha));
        pixmap.fill_path(&bar, &bp, FillRule::Winding, Transform::identity(), None);
    }

    Some(by)
}

fn draw_arc_stroke(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    r: f32,
    fraction: f32,
    rgba: [u8; 4],
    alpha: u8,
    width: f32,
) {
    let steps = ((fraction * 36.0).ceil() as usize).clamp(4, 48);
    let mut pb = PathBuilder::new();
    for i in 0..=steps {
        let t = (i as f32 / steps as f32) * fraction.clamp(0.0, 1.0);
        let ang = -FRAC_PI_2 + t * TAU;
        let x = cx + ang.cos() * r;
        let y = cy + ang.sin() * r;
        if i == 0 {
            pb.move_to(x, y);
        } else {
            pb.line_to(x, y);
        }
    }
    if let Some(path) = pb.finish() {
        let mut paint = Paint::default();
        paint.anti_alias = true;
        paint.set_color(Color::from_rgba8(rgba[0], rgba[1], rgba[2], alpha));
        let stroke = Stroke {
            width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        };
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

fn layout_tracked_glyphs(
    font: &Font,
    text: &str,
    font_px: f32,
    tracking: f32,
) -> (Vec<(f32, fontdue::Metrics, Vec<u8>)>, f32) {
    let mut glyphs = Vec::with_capacity(text.chars().count());
    let mut pen_x = 0.0f32;
    let chars: Vec<char> = text.chars().collect();
    for (idx, ch) in chars.iter().enumerate() {
        if font.lookup_glyph_index(*ch) == 0 && !ch.is_whitespace() {
            continue;
        }
        let (metrics, bitmap) = font.rasterize(*ch, font_px);
        glyphs.push((pen_x, metrics, bitmap));
        pen_x += metrics.advance_width;
        if idx + 1 < chars.len() {
            pen_x += tracking;
        }
    }
    (glyphs, pen_x.max(0.0))
}

fn draw_particle(pixmap: &mut Pixmap, p: &Particle, global_opacity: f32) {
    let ratio = (p.life / p.max_life).clamp(0.0, 1.0);
    let fade = if ratio < 0.75 {
        ratio / 0.75
    } else {
        (1.0 - ratio) / 0.25
    };
    let alpha = (fade * global_opacity * 255.0).clamp(0.0, 255.0) as u8;
    if alpha < 4 {
        return;
    }

    let mut fill_paint = Paint::default();
    fill_paint.anti_alias = true;
    fill_paint.set_color(Color::from_rgba8(p.rgba[0], p.rgba[1], p.rgba[2], alpha));

    let mut outline_paint = Paint::default();
    outline_paint.anti_alias = true;
    outline_paint.set_color(Color::from_rgba8(
        38,
        26,
        36,
        ((alpha as f32) * 0.72) as u8,
    ));

    let s = p.size;
    let ts = Transform::from_translate(p.x, p.y);

    match p.kind {
        ParticleKind::Heart => {
            let mut pb = PathBuilder::new();
            let r = s * 0.5;
            pb.move_to(0.0, r * 0.75);
            pb.cubic_to(-r * 1.15, r * 0.05, -r * 1.05, -r * 0.95, 0.0, -r * 0.25);
            pb.cubic_to(r * 1.05, -r * 0.95, r * 1.15, r * 0.05, 0.0, r * 0.75);
            pb.close();
            if let Some(path) = pb.finish() {
                let stroke = Stroke {
                    width: 2.2,
                    line_join: LineJoin::Round,
                    ..Default::default()
                };
                pixmap.stroke_path(&path, &outline_paint, &stroke, ts, None);
                pixmap.fill_path(&path, &fill_paint, FillRule::Winding, ts, None);
            }
        }
        ParticleKind::Sparkle => {
            let mut pb = PathBuilder::new();
            let r = s * 0.55;
            let k = r * 0.26;
            pb.move_to(0.0, -r);
            pb.quad_to(k, -k, r, 0.0);
            pb.quad_to(k, k, 0.0, r);
            pb.quad_to(-k, k, -r, 0.0);
            pb.quad_to(-k, -k, 0.0, -r);
            pb.close();
            if let Some(path) = pb.finish() {
                let stroke = Stroke {
                    width: 2.0,
                    line_join: LineJoin::Round,
                    ..Default::default()
                };
                pixmap.stroke_path(&path, &outline_paint, &stroke, ts, None);
                pixmap.fill_path(&path, &fill_paint, FillRule::Winding, ts, None);
            }
        }
        ParticleKind::MusicNote => {
            let r = s * 0.26;
            let mut pb = PathBuilder::new();
            pb.move_to(r * 0.7, r * 0.8);
            pb.line_to(r * 0.7, -s * 0.65);
            pb.quad_to(s * 0.52, -s * 0.42, s * 0.34, -s * 0.14);
            if let Some(stem) = pb.finish() {
                let st_out = Stroke {
                    width: 4.4,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Default::default()
                };
                let st_in = Stroke {
                    width: 2.4,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Default::default()
                };
                pixmap.stroke_path(&stem, &outline_paint, &st_out, ts, None);
                pixmap.stroke_path(&stem, &fill_paint, &st_in, ts, None);
            }
            if let Some(rect) = Rect::from_xywh(-r * 1.1, r * 0.3, r * 2.1, r * 1.55) {
                if let Some(head) = PathBuilder::from_oval(rect) {
                    let st = Stroke {
                        width: 2.0,
                        ..Default::default()
                    };
                    pixmap.stroke_path(&head, &outline_paint, &st, ts, None);
                    pixmap.fill_path(&head, &fill_paint, FillRule::Winding, ts, None);
                }
            }
        }
        ParticleKind::MusicBeam => {
            let r = s * 0.22;
            let mut pb = PathBuilder::new();
            pb.move_to(-s * 0.22, r * 0.9);
            pb.line_to(-s * 0.22, -s * 0.48);
            pb.line_to(s * 0.36, -s * 0.62);
            pb.line_to(s * 0.36, r * 0.65);
            if let Some(beam) = pb.finish() {
                let st_out = Stroke {
                    width: 4.4,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Default::default()
                };
                let st_in = Stroke {
                    width: 2.4,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Default::default()
                };
                pixmap.stroke_path(&beam, &outline_paint, &st_out, ts, None);
                pixmap.stroke_path(&beam, &fill_paint, &st_in, ts, None);
            }
            for (ox, oy) in [(-s * 0.36, r * 0.45), (s * 0.22, r * 0.2)] {
                if let Some(rect) = Rect::from_xywh(ox - r * 0.6, oy, r * 1.9, r * 1.4) {
                    if let Some(head) = PathBuilder::from_oval(rect) {
                        let st = Stroke {
                            width: 1.8,
                            ..Default::default()
                        };
                        pixmap.stroke_path(&head, &outline_paint, &st, ts, None);
                        pixmap.fill_path(&head, &fill_paint, FillRule::Winding, ts, None);
                    }
                }
            }
        }
        ParticleKind::Zzz => {
            let r = s * 0.42;
            let mut pb = PathBuilder::new();
            pb.move_to(-r, -r);
            pb.line_to(r, -r);
            pb.line_to(-r, r);
            pb.line_to(r, r);
            if let Some(zpath) = pb.finish() {
                let st_out = Stroke {
                    width: 4.8,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Default::default()
                };
                let st_in = Stroke {
                    width: 2.5,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Default::default()
                };
                pixmap.stroke_path(&zpath, &outline_paint, &st_out, ts, None);
                pixmap.stroke_path(&zpath, &fill_paint, &st_in, ts, None);
            }
        }
    }
}

fn draw_speech_bubble(
    pixmap: &mut Pixmap,
    font: Option<&Font>,
    model: &CompanionModel,
    anchor_bottom_y: f32,
    global_opacity: f32,
) {
    draw_bubble_custom(
        pixmap,
        font,
        &model.bubble_text,
        model.bubble_timer,
        anchor_bottom_y,
        model.hop_offset_y,
        model.slide_offset_y,
        model.settings.theme.palette(),
        global_opacity,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_bubble_custom(
    pixmap: &mut Pixmap,
    font: Option<&Font>,
    text: &str,
    bubble_timer: f32,
    anchor_bottom_y: f32,
    hop_offset_y: f32,
    slide_offset_y: f32,
    pal: ThemePalette,
    global_opacity: f32,
) {
    let font = match font {
        Some(f) => f,
        None => return,
    };

    let fade = (bubble_timer / 0.35).min(1.0) * global_opacity;
    let alpha = (246.0 * fade).clamp(0.0, 255.0) as u8;
    if alpha < 6 {
        return;
    }

    let font_px = 14.0f32;
    let (glyphs, text_w) = layout_supported_glyphs(font, text, font_px);
    if text_w <= 1.0 {
        return;
    }
    let text_h = font_px * 1.15;

    let pad_h = 13.0f32;
    let pad_v = 6.5f32;
    let w = pixmap.width() as f32;
    let bw = (text_w + pad_h * 2.0).min(w - 10.0);
    let bh = text_h + pad_v * 2.0;
    let bx = (w - bw) * 0.5;
    let by = (anchor_bottom_y - bh - 7.0 + hop_offset_y * 0.35 + slide_offset_y * 0.45).max(4.0);

    if let Some(path) = rounded_rect_with_tail(bx, by, bw, bh, 11.0, w * 0.5) {
        let mut fill = Paint::default();
        fill.anti_alias = true;
        fill.set_color(Color::from_rgba8(
            pal.bubble_bg[0],
            pal.bubble_bg[1],
            pal.bubble_bg[2],
            alpha,
        ));
        pixmap.fill_path(&path, &fill, FillRule::Winding, Transform::identity(), None);

        let mut border = Paint::default();
        border.anti_alias = true;
        border.set_color(Color::from_rgba8(
            pal.bubble_border[0],
            pal.bubble_border[1],
            pal.bubble_border[2],
            alpha,
        ));
        let stroke = Stroke {
            width: 1.8,
            line_join: LineJoin::Round,
            ..Default::default()
        };
        pixmap.stroke_path(&path, &border, &stroke, Transform::identity(), None);
    }

    let start_x = bx + (bw - text_w) * 0.5;
    let baseline_y = by + pad_v + font_px * 0.88;
    blit_glyphs(
        pixmap,
        &glyphs,
        start_x,
        baseline_y,
        pal.bubble_text,
        alpha as f32 / 255.0,
    );
}

fn draw_peer_name_badge(
    pixmap: &mut Pixmap,
    font: Option<&Font>,
    name: &str,
    top_y: f32,
    pal: ThemePalette,
    global_opacity: f32,
) {
    let Some(font) = font else {
        return;
    };
    let alpha = (232.0 * global_opacity).clamp(0.0, 255.0) as u8;
    if alpha < 8 {
        return;
    }
    let font_px = 11.5f32;
    let (glyphs, text_w) = layout_supported_glyphs(font, name, font_px);
    if text_w <= 1.0 {
        return;
    }
    let dot_d = 6.5f32;
    let pad_l = 9.0f32;
    let pad_r = 10.0f32;
    let gap = 5.5f32;
    let w = pixmap.width() as f32;
    let bw = (pad_l + dot_d + gap + text_w + pad_r).min(w - 16.0);
    let bh = 20.0f32;
    let bx = (w - bw) * 0.5;

    if let Some(pill) = rounded_rect(bx, top_y, bw, bh, 10.0) {
        let mut fill = Paint::default();
        fill.anti_alias = true;
        fill.set_color(Color::from_rgba8(
            pal.bubble_bg[0],
            pal.bubble_bg[1],
            pal.bubble_bg[2],
            alpha,
        ));
        pixmap.fill_path(&pill, &fill, FillRule::Winding, Transform::identity(), None);

        let mut border = Paint::default();
        border.anti_alias = true;
        border.set_color(Color::from_rgba8(
            pal.accent[0],
            pal.accent[1],
            pal.accent[2],
            (215.0 * global_opacity) as u8,
        ));
        let st = Stroke {
            width: 1.3,
            ..Default::default()
        };
        pixmap.stroke_path(&pill, &border, &st, Transform::identity(), None);
    }

    // Online emerald status dot
    let dot_x = bx + pad_l;
    let dot_y = top_y + (bh - dot_d) * 0.5;
    if let Some(r) = Rect::from_xywh(dot_x, dot_y, dot_d, dot_d) {
        if let Some(dot) = PathBuilder::from_oval(r) {
            let mut dp = Paint::default();
            dp.anti_alias = true;
            dp.set_color(Color::from_rgba8(52, 211, 153, alpha));
            pixmap.fill_path(&dot, &dp, FillRule::Winding, Transform::identity(), None);
        }
    }

    let text_x = dot_x + dot_d + gap;
    let baseline_y = top_y + 13.8;
    blit_glyphs(
        pixmap,
        &glyphs,
        text_x,
        baseline_y,
        pal.bubble_text,
        alpha as f32 / 255.0,
    );
}

fn layout_supported_glyphs(
    font: &Font,
    text: &str,
    font_px: f32,
) -> (Vec<(f32, fontdue::Metrics, Vec<u8>)>, f32) {
    let mut glyphs = Vec::with_capacity(text.chars().count());
    let mut pen_x = 0.0f32;
    let mut last_was_space = true;

    for ch in text.chars() {
        if ch.is_whitespace() {
            if !last_was_space {
                let (metrics, bitmap) = font.rasterize(' ', font_px);
                glyphs.push((pen_x, metrics, bitmap));
                pen_x += metrics.advance_width;
                last_was_space = true;
            }
            continue;
        }
        if font.lookup_glyph_index(ch) == 0 {
            continue;
        }
        let (metrics, bitmap) = font.rasterize(ch, font_px);
        glyphs.push((pen_x, metrics, bitmap));
        pen_x += metrics.advance_width;
        last_was_space = false;
    }

    while let Some((_, m, _)) = glyphs.last() {
        if m.width == 0 && m.height == 0 {
            pen_x -= m.advance_width;
            glyphs.pop();
        } else {
            break;
        }
    }

    (glyphs, pen_x.max(0.0))
}

fn blit_glyphs(
    pixmap: &mut Pixmap,
    glyphs: &[(f32, fontdue::Metrics, Vec<u8>)],
    start_x: f32,
    baseline_y: f32,
    rgb: [u8; 3],
    alpha_scale: f32,
) {
    let pw = pixmap.width() as i32;
    let ph = pixmap.height() as i32;
    let data = pixmap.data_mut();
    let (tr, tg, tb) = (rgb[0] as f32, rgb[1] as f32, rgb[2] as f32);

    for (gx, metrics, bitmap) in glyphs {
        let ox = (start_x + *gx + metrics.xmin as f32).round() as i32;
        let oy = (baseline_y - metrics.height as f32 - metrics.ymin as f32).round() as i32;
        for row in 0..metrics.height as i32 {
            let py = oy + row;
            if py < 0 || py >= ph {
                continue;
            }
            for col in 0..metrics.width as i32 {
                let px = ox + col;
                if px < 0 || px >= pw {
                    continue;
                }
                let cov = bitmap[(row as usize) * metrics.width + (col as usize)];
                if cov == 0 {
                    continue;
                }
                let sa = (cov as f32 / 255.0) * alpha_scale;
                let idx = ((py as usize) * (pw as usize) + (px as usize)) * 4;
                let inv = 1.0 - sa;
                data[idx] = (tr * sa + data[idx] as f32 * inv).clamp(0.0, 255.0) as u8;
                data[idx + 1] = (tg * sa + data[idx + 1] as f32 * inv).clamp(0.0, 255.0) as u8;
                data[idx + 2] = (tb * sa + data[idx + 2] as f32 * inv).clamp(0.0, 255.0) as u8;
                data[idx + 3] =
                    ((sa * 255.0) + data[idx + 3] as f32 * inv).clamp(0.0, 255.0) as u8;
            }
        }
    }
}

fn rounded_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let r = r.min(w * 0.45).min(h * 0.45);
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.quad_to(x + w, y, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.quad_to(x + w, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.quad_to(x, y + h, x, y + h - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();
    pb.finish()
}

fn rounded_rect_with_tail(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    tail_cx: f32,
) -> Option<tiny_skia::Path> {
    let r = r.min(w * 0.45).min(h * 0.45);
    let tx = tail_cx.clamp(x + r + 8.0, x + w - r - 8.0);
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.quad_to(x + w, y, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.quad_to(x + w, y + h, x + w - r, y + h);
    pb.line_to(tx + 6.0, y + h);
    pb.line_to(tx, y + h + 7.0);
    pb.line_to(tx - 6.0, y + h);
    pb.line_to(x + r, y + h);
    pb.quad_to(x, y + h, x, y + h - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();
    pb.finish()
}

fn load_system_font() -> Option<Font> {
    #[cfg(target_os = "windows")]
    let candidates: &[&str] = &[
        r"C:\Windows\Fonts\seguisb.ttf",
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\arialbd.ttf",
        r"C:\Windows\Fonts\arial.ttf",
    ];
    #[cfg(target_os = "macos")]
    let candidates: &[&str] = &[
        "/System/Library/Fonts/SFNS.ttf",
        "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
        "/System/Library/Fonts/Supplemental/Arial.ttf",
        "/Library/Fonts/Arial.ttf",
    ];
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let candidates: &[&str] = &[
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
        "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans-Bold.ttf",
        "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf",
        "/usr/share/fonts/noto/NotoSans-SemiBold.ttf",
        "/usr/share/fonts/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/google-noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        "/usr/share/fonts/liberation-sans/LiberationSans-Regular.ttf",
        "/usr/share/fonts/truetype/ubuntu/Ubuntu-R.ttf",
    ];

    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            if let Ok(font) = Font::from_bytes(bytes, FontSettings::default()) {
                return Some(font);
            }
        }
    }
    None
}
