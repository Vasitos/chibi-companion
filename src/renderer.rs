//! High-speed premultiplied 32-bit RGBA renderer using `tiny-skia` + `ab_glyph`.
//! Draws ground shadow, character sprite, vector particles, Study Mode Pomodoro/Stopwatch
//! pill HUD, and glyph-safe speech bubbles (zero broken emoji boxes).

use ab_glyph::{Font, FontArc, ScaleFont};
use std::collections::HashMap;
use std::f32::consts::{FRAC_PI_2, TAU};
use std::sync::OnceLock;
use tiny_skia::{
    Color, FillRule, FilterQuality, GradientStop, LineCap, LineJoin, LinearGradient, Paint,
    PathBuilder, Pixmap, PixmapPaint, Point, Rect, SpreadMode, Stroke, Transform,
};

use crate::character::LoadedCharacter;
use crate::peer_chibi::PeerChibiModel;
use crate::state::{CompanionModel, CompanionState, Particle, ParticleKind, StudyHudInfo};
use crate::theme::ThemePalette;

const MAX_GLYPH_CACHE: usize = 256;
type GlyphCache = HashMap<(char, u32), (GlyphMetrics, Vec<u8>)>;

pub struct Renderer {
    pixmap: Pixmap,
    glyph_cache: GlyphCache,
}

impl Renderer {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            pixmap: Pixmap::new(width.max(1), height.max(1)).expect("valid pixmap"),
            glyph_cache: HashMap::new(),
        }
    }

    #[allow(dead_code)]
    pub fn glyph_cache_len(&self) -> usize {
        self.glyph_cache.len()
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

        let flip_sign = if flip { -1.0 } else { 1.0 };
        let pm_paint = PixmapPaint {
            opacity,
            blend_mode: tiny_skia::BlendMode::SourceOver,
            quality: FilterQuality::Bilinear,
        };
        let perf = &model.settings.performance;
        character.with_sprite_frame_configured(key, model.anim_time, model.settings.size, perf, |src| {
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
                .post_scale(scale_src_x * sx * flip_sign, scale_src_y * sy)
                .post_rotate(model.tilt_deg)
                .post_translate(anchor_x, pivot_screen_y)
            } else {
                Transform::from_translate(-(src.width() as f32) * 0.5, -(src.height() as f32))
                    .post_scale(scale_src_x * sx * flip_sign, scale_src_y * sy)
                    .post_rotate(model.tilt_deg)
                    .post_translate(anchor_x, anchor_y)
            };

            self.pixmap
                .draw_pixmap(0, 0, src.as_ref(), &pm_paint, ts, None);
        });

        // 3. Vector particles
        let active_theme = if model.settings.use_character_theme {
            character.manifest.theme.as_ref()
        } else {
            None
        };
        for (idx, p) in model.particles.iter().enumerate() {
            draw_particle(&mut self.pixmap, p, opacity, active_theme, idx);
        }

        // 3b. Interactive desktop toy (ball / cookie)
        for toy in model.active_toy.iter().chain(&model.passing_ball) {
            draw_desktop_toy(&mut self.pixmap, toy, opacity);
        }

        // 4. Sleek Glassmorphic Study Mode HUD Card
        let mut hud_top_y = model.pad_top as f32 - 8.0;
        if let Some(hud) = model.study_hud_info() {
            if let Some(top_y) = draw_study_timer_card(
                &mut self.pixmap,
                system_font(),
                &mut self.glyph_cache,
                model,
                &hud,
                opacity,
            ) {
                hud_top_y = top_y - 6.0;
            }
        }

        // 5. Speech bubble (glyph-safe!)
        let (text, duration) = model.link_chat.active()
            .unwrap_or((&model.bubble_text, model.bubble_timer));
        if duration > 0.0 && !text.is_empty() {
            draw_speech_bubble(
                &mut self.pixmap,
                system_font(),
                &mut self.glyph_cache,
                model,
                character,
                hud_top_y,
                opacity,
                text,
                duration,
            );
        }

        true
    }

    pub fn render_rgba_frame(
        &mut self,
        model: &CompanionModel,
        character: &LoadedCharacter,
    ) -> Option<&[u8]> {
        if !self.render_scene(model, character) {
            return None;
        }
        Some(self.pixmap.data())
    }

    fn render_peer_scene(
        &mut self,
        peer: &PeerChibiModel,
        settings: &crate::config::Settings,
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
        if !peer.dragging && !peer.falling {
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
        let breath = (peer.anim_time * 2.4).sin() * 0.018;
        let sx = peer.squash_x * (1.0 - breath * 0.65);
        let sy = peer.squash_y * (1.0 + breath);
        let flip_sign = if flip { -1.0 } else { 1.0 };

        let anchor_x = w * 0.5;
        let anchor_y =
            peer.pad_top as f32 + sprite_size + peer.slide_offset_y + peer.hop_offset_y;

        let pm_paint = PixmapPaint {
            opacity,
            blend_mode: tiny_skia::BlendMode::SourceOver,
            quality: FilterQuality::Bilinear,
        };
        character.with_sprite_frame_configured(key, peer.anim_time, settings.size, &settings.performance, |src| {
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
                .post_scale(scale_src_x * sx * flip_sign, scale_src_y * sy)
                .post_rotate(peer.tilt_deg)
                .post_translate(anchor_x, pivot_screen_y)
            } else {
                Transform::from_translate(-(src.width() as f32) * 0.5, -(src.height() as f32))
                    .post_scale(scale_src_x * sx * flip_sign, scale_src_y * sy)
                    .post_rotate(peer.tilt_deg)
                    .post_translate(anchor_x, anchor_y)
            };

            self.pixmap
                .draw_pixmap(0, 0, src.as_ref(), &pm_paint, ts, None);
        });

        // 3. Vector particles
        let peer_theme = if settings.use_character_theme {
            character.manifest.theme.as_ref()
        } else {
            None
        };
        for (idx, p) in peer.particles.iter().enumerate() {
            draw_particle(&mut self.pixmap, p, opacity, peer_theme, idx);
        }
        if let Some(ball) = &peer.ball {
            draw_desktop_toy(&mut self.pixmap, ball, opacity);
        }

        // 4. Online friend nameplate pill ABOVE head (1 or 2 compact lines) so EVERY chibi's feet stand flush on the floor!
        let has_nameplate = !peer.name.is_empty();
        let (line1, line2) = if has_nameplate {
            peer.nameplate_lines()
        } else {
            (String::new(), None)
        };
        let is_two_line = line2.is_some();
        if has_nameplate {
            let badge_h = if is_two_line { 34.0 } else { 20.0 };
            let badge_y = (peer.pad_top as f32 - badge_h - 4.0 + peer.slide_offset_y + peer.hop_offset_y * 0.25)
                .clamp(4.0, (peer.pad_top as f32 - badge_h).max(4.0));
            draw_peer_name_badge(
                &mut self.pixmap,
                system_font(),
                &mut self.glyph_cache,
                &line1,
                line2.as_deref(),
                badge_y,
                palette,
                opacity,
            );
        }

        // 5. Friend's own speech bubble cleanly above their nameplate!
        let (text, duration) = peer.link_chat.active()
            .unwrap_or((&peer.bubble_text, peer.bubble_timer));
        if duration > 0.0 && !text.is_empty() {
            let bubble_anchor = if has_nameplate {
                peer.pad_top as f32 - if is_two_line { 44.0 } else { 30.0 }
            } else {
                peer.pad_top as f32 - 6.0
            };
            draw_bubble_custom(
                &mut self.pixmap,
                system_font(),
                &mut self.glyph_cache,
                text,
                duration,
                bubble_anchor,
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
        settings: &crate::config::Settings,
        character: &LoadedCharacter,
        palette: ThemePalette,
        bgra_out: &mut [u8],
    ) {
        if !self.render_peer_scene(peer, settings, character, palette) {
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
        settings: &crate::config::Settings,
        character: &LoadedCharacter,
        palette: ThemePalette,
        argb_out: &mut [u32],
    ) {
        if !self.render_peer_scene(peer, settings, character, palette) {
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
        let Some(src_bytes) = self.render_rgba_frame(model, character) else {
            bgra_out.fill(0);
            return;
        };

        // Premultiplied RGBA -> BGRA for Win32 UpdateLayeredWindow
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
        self.render_argb(model, character, argb_out, |_| {});
    }

    #[cfg(not(target_os = "windows"))]
    pub fn render_to_argb_u32_with_overlay<F>(
        &mut self,
        model: &CompanionModel,
        character: &LoadedCharacter,
        argb_out: &mut [u32],
        overlay: F,
    ) where
        F: FnOnce(&mut Pixmap, Option<&TextFont>),
    {
        self.render_argb(model, character, argb_out, |pm| overlay(pm, system_font()));
    }

    #[cfg(not(target_os = "windows"))]
    fn render_argb(
        &mut self,
        model: &CompanionModel,
        character: &LoadedCharacter,
        argb_out: &mut [u32],
        overlay: impl FnOnce(&mut Pixmap),
    ) {
        let visible = self.render_scene(model, character);
        overlay(&mut self.pixmap);
        if !visible && self.pixmap.data().iter().all(|&b| b == 0) {
            argb_out.fill(0);
            return;
        }

        // Premultiplied RGBA -> ARGB u32 (`0xAARRGGBB`) for Wayland/softbuffer
        for (sp, dp) in self.pixmap.data().chunks_exact(4).zip(argb_out.iter_mut()) {
            *dp = ((sp[3] as u32) << 24)
                | ((sp[0] as u32) << 16)
                | ((sp[1] as u32) << 8)
                | (sp[2] as u32);
        }
    }
}

fn draw_study_timer_card(
    pixmap: &mut Pixmap,
    font: Option<&TextFont>,
    glyph_cache: &mut GlyphCache,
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
    let (sub_glyphs, sub_w) = layout_tracked_glyphs(font, glyph_cache, hud.subtitle, sub_px, 1.45);
    let (time_glyphs, time_w) = layout_supported_glyphs(font, glyph_cache, &hud.time_text, time_px);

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
        glyph_cache,
        &sub_glyphs,
        text_x,
        by + 14.5,
        [hud.accent_soft[0], hud.accent_soft[1], hud.accent_soft[2]],
        alpha_f,
    );
    blit_glyphs(
        pixmap,
        glyph_cache,
        &time_glyphs,
        text_x,
        by + 34.5,
        [255, 249, 253],
        alpha_f,
    );
    trim_glyph_cache(glyph_cache);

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

fn cache_glyph(
    font: &TextFont,
    cache: &mut GlyphCache,
    ch: char,
    font_px: f32,
) -> ((char, u32), GlyphMetrics) {
    let key = (ch, font_px.to_bits());
    if let Some((metrics, _)) = cache.get(&key) {
        return (key, *metrics);
    }
    let (metrics, bitmap) = font.rasterize(ch, font_px);
    cache.insert(key, (metrics, bitmap));
    (key, metrics)
}

fn trim_glyph_cache(cache: &mut GlyphCache) {
    if cache.len() <= MAX_GLYPH_CACHE {
        return;
    }
    let excess = cache.len() - MAX_GLYPH_CACHE;
    let keys_to_remove: Vec<(char, u32)> = cache.keys().take(excess).copied().collect();
    for key in keys_to_remove {
        cache.remove(&key);
    }
}

fn layout_tracked_glyphs(
    font: &TextFont,
    cache: &mut GlyphCache,
    text: &str,
    font_px: f32,
    tracking: f32,
) -> (Vec<(f32, (char, u32))>, f32) {
    let mut glyphs = Vec::with_capacity(text.chars().count());
    let mut pen_x = 0.0f32;
    let chars: Vec<char> = text.chars().collect();
    for (idx, ch) in chars.iter().enumerate() {
        if !font.has_glyph(*ch) && !ch.is_whitespace() {
            continue;
        }
        let (key, metrics) = cache_glyph(font, cache, *ch, font_px);
        glyphs.push((pen_x, key));
        pen_x += metrics.advance_width;
        if idx + 1 < chars.len() {
            pen_x += tracking;
        }
    }
    (glyphs, pen_x.max(0.0))
}

fn draw_particle(
    pixmap: &mut Pixmap,
    p: &Particle,
    global_opacity: f32,
    theme: Option<&crate::theme::CharacterThemeManifest>,
    seed: usize,
) {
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

    let custom_motif = theme
        .map(|t| t.motif)
        .unwrap_or(crate::theme::ThemeMotif::Default);
    let rgb = if matches!(p.kind, ParticleKind::Sparkle | ParticleKind::Heart)
        && custom_motif != crate::theme::ThemeMotif::Default
    {
        theme
            .and_then(|t| t.resolved_particle_color(seed))
            .unwrap_or([p.rgba[0], p.rgba[1], p.rgba[2]])
    } else {
        [p.rgba[0], p.rgba[1], p.rgba[2]]
    };

    let mut fill_paint = Paint::default();
    fill_paint.anti_alias = true;
    fill_paint.set_color(Color::from_rgba8(rgb[0], rgb[1], rgb[2], alpha));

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

    // Character theme custom particle motif (petals, flowers, leaves, stars) for Sparkle bursts
    if matches!(p.kind, ParticleKind::Sparkle)
        && !matches!(
            custom_motif,
            crate::theme::ThemeMotif::Default
                | crate::theme::ThemeMotif::Sparkles
                | crate::theme::ThemeMotif::Hearts
        )
    {
        let angle_deg = ((seed as f32) * 47.0 + (1.0 - ratio) * 140.0) % 360.0;
        let rot_ts = Transform::from_rotate(angle_deg).post_translate(p.x, p.y);
        match custom_motif {
            crate::theme::ThemeMotif::Petals => {
                // Exact notched sakura petal curve inspired by Vasitos-Kiku-Ui
                let r = s * 0.56;
                let mut pb = PathBuilder::new();
                pb.move_to(0.0, r * 0.9);
                pb.cubic_to(r * 0.95, r * 0.35, r * 0.8, -r * 0.55, r * 0.18, -r * 0.75);
                pb.quad_to(0.0, -r * 0.5, -r * 0.18, -r * 0.75);
                pb.cubic_to(-r * 0.8, -r * 0.55, -r * 0.95, r * 0.35, 0.0, r * 0.9);
                pb.close();
                if let Some(path) = pb.finish() {
                    let stroke = Stroke {
                        width: 1.6,
                        line_join: LineJoin::Round,
                        ..Default::default()
                    };
                    pixmap.stroke_path(&path, &outline_paint, &stroke, rot_ts, None);
                    pixmap.fill_path(&path, &fill_paint, FillRule::Winding, rot_ts, None);
                }
                return;
            }
            crate::theme::ThemeMotif::Flowers => {
                let r = s * 0.24;
                let dist = s * 0.30;
                for i in 0..5 {
                    let a = (i as f32) * std::f32::consts::TAU / 5.0;
                    let cx = a.cos() * dist;
                    let cy = a.sin() * dist;
                    if let Some(rect) = Rect::from_xywh(cx - r, cy - r, r * 2.0, r * 2.0) {
                        if let Some(petal) = PathBuilder::from_oval(rect) {
                            pixmap.fill_path(&petal, &fill_paint, FillRule::Winding, rot_ts, None);
                        }
                    }
                }
                if let Some(rect) = Rect::from_xywh(-r * 0.65, -r * 0.65, r * 1.3, r * 1.3) {
                    if let Some(core) = PathBuilder::from_oval(rect) {
                        let mut center_paint = Paint::default();
                        center_paint.anti_alias = true;
                        center_paint.set_color(Color::from_rgba8(255, 240, 170, alpha));
                        pixmap.fill_path(&core, &center_paint, FillRule::Winding, rot_ts, None);
                    }
                }
                return;
            }
            crate::theme::ThemeMotif::Leaves => {
                let r = s * 0.58;
                let mut pb = PathBuilder::new();
                pb.move_to(0.0, -r);
                pb.cubic_to(r * 0.85, -r * 0.3, r * 0.75, r * 0.5, 0.0, r);
                pb.cubic_to(-r * 0.75, r * 0.5, -r * 0.85, -r * 0.3, 0.0, -r);
                pb.close();
                if let Some(path) = pb.finish() {
                    let stroke = Stroke {
                        width: 1.6,
                        line_join: LineJoin::Round,
                        ..Default::default()
                    };
                    pixmap.stroke_path(&path, &outline_paint, &stroke, rot_ts, None);
                    pixmap.fill_path(&path, &fill_paint, FillRule::Winding, rot_ts, None);
                }
                return;
            }
            crate::theme::ThemeMotif::Stars => {
                let mut pb = PathBuilder::new();
                let outer = s * 0.58;
                let inner = s * 0.24;
                for i in 0..10 {
                    let a = -std::f32::consts::FRAC_PI_2 + (i as f32) * std::f32::consts::PI / 5.0;
                    let r = if i % 2 == 0 { outer } else { inner };
                    let (x, y) = (a.cos() * r, a.sin() * r);
                    if i == 0 {
                        pb.move_to(x, y);
                    } else {
                        pb.line_to(x, y);
                    }
                }
                pb.close();
                if let Some(path) = pb.finish() {
                    let stroke = Stroke {
                        width: 1.8,
                        line_join: LineJoin::Round,
                        ..Default::default()
                    };
                    pixmap.stroke_path(&path, &outline_paint, &stroke, rot_ts, None);
                    pixmap.fill_path(&path, &fill_paint, FillRule::Winding, rot_ts, None);
                }
                return;
            }
            _ => {}
        }
    }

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
        ParticleKind::RainDrop => {
            let mut pb = PathBuilder::new();
            pb.move_to(1.8, -s * 0.55);
            pb.line_to(-1.8, s * 0.55);
            if let Some(drop_path) = pb.finish() {
                let st = Stroke {
                    width: 2.0,
                    line_cap: LineCap::Round,
                    ..Default::default()
                };
                pixmap.stroke_path(&drop_path, &fill_paint, &st, ts, None);
            }
        }
        ParticleKind::SnowFlake => {
            let r = s * 0.48;
            if let Some(rect) = Rect::from_xywh(-r, -r, r * 2.0, r * 2.0) {
                if let Some(dot) = PathBuilder::from_oval(rect) {
                    pixmap.fill_path(&dot, &fill_paint, FillRule::Winding, ts, None);
                }
            }
        }
        ParticleKind::SunRay => {
            let r = s * 0.52;
            let mut pb = PathBuilder::new();
            pb.move_to(0.0, -r);
            pb.line_to(r * 0.25, -r * 0.25);
            pb.line_to(r, 0.0);
            pb.line_to(r * 0.25, r * 0.25);
            pb.line_to(0.0, r);
            pb.line_to(-r * 0.25, r * 0.25);
            pb.line_to(-r, 0.0);
            pb.line_to(-r * 0.25, -r * 0.25);
            pb.close();
            if let Some(ray) = pb.finish() {
                pixmap.fill_path(&ray, &fill_paint, FillRule::Winding, ts, None);
            }
        }
        ParticleKind::SmogHaze => {
            let r = s * 0.65;
            if let Some(rect) = Rect::from_xywh(-r, -r * 0.72, r * 2.0, r * 1.44) {
                if let Some(puff) = PathBuilder::from_oval(rect) {
                    let mut soft = Paint::default();
                    soft.anti_alias = true;
                    soft.set_color(Color::from_rgba8(rgb[0], rgb[1], rgb[2], alpha / 2));
                    pixmap.fill_path(&puff, &soft, FillRule::Winding, ts, None);
                }
            }
        }
    }
}

fn draw_desktop_toy(
    pixmap: &mut Pixmap,
    toy: &crate::state::DesktopToy,
    global_opacity: f32,
) {
    let a = (global_opacity * 255.0).clamp(0.0, 255.0) as u8;
    if a < 8 {
        return;
    }
    let r = toy.radius;
    let Some(rect) = Rect::from_xywh(toy.x - r, toy.y - r, r * 2.0, r * 2.0) else {
        return;
    };
    let Some(circle) = PathBuilder::from_oval(rect) else {
        return;
    };
    let mut outline = Paint::default();
    outline.anti_alias = true;
    outline.set_color(Color::from_rgba8(42, 28, 34, a));

    let mut fill = Paint::default();
    fill.anti_alias = true;

    match toy.kind {
        crate::state::ToyKind::Ball => {
            fill.set_color(Color::from_rgba8(255, 102, 148, a));
            pixmap.fill_path(&circle, &fill, FillRule::Winding, Transform::identity(), None);
            let mut stripe = Paint::default();
            stripe.anti_alias = true;
            stripe.set_color(Color::from_rgba8(255, 232, 120, a));
            if let Some(hl) = Rect::from_xywh(toy.x - r * 0.45, toy.y - r * 0.55, r * 0.55, r * 0.55)
            {
                if let Some(dot) = PathBuilder::from_oval(hl) {
                    pixmap.fill_path(&dot, &stripe, FillRule::Winding, Transform::identity(), None);
                }
            }
        }
        crate::state::ToyKind::Cookie => {
            fill.set_color(Color::from_rgba8(216, 158, 96, a));
            pixmap.fill_path(&circle, &fill, FillRule::Winding, Transform::identity(), None);
            let mut chip = Paint::default();
            chip.anti_alias = true;
            chip.set_color(Color::from_rgba8(78, 46, 30, a));
            for (ox, oy) in [(-0.35, -0.25), (0.30, -0.18), (-0.12, 0.30), (0.32, 0.28)] {
                if let Some(cr) = Rect::from_xywh(toy.x + r * ox - 1.8, toy.y + r * oy - 1.8, 3.6, 3.6)
                {
                    if let Some(dot) = PathBuilder::from_oval(cr) {
                        pixmap.fill_path(&dot, &chip, FillRule::Winding, Transform::identity(), None);
                    }
                }
            }
        }
        crate::state::ToyKind::Yarn => {
            fill.set_color(Color::from_rgba8(176, 140, 232, a));
            pixmap.fill_path(&circle, &fill, FillRule::Winding, Transform::identity(), None);
            // Rolls with the ball, so the strands turn as it moves.
            let roll = Transform::from_rotate_at((toy.x / r).to_degrees(), toy.x, toy.y);
            let mut strand = Paint::default();
            strand.anti_alias = true;
            strand.set_color(Color::from_rgba8(118, 82, 178, a));
            let mut pb = PathBuilder::new();
            for k in [-0.45, 0.0, 0.45] {
                pb.move_to(toy.x - r * 0.80, toy.y + r * k);
                pb.quad_to(toy.x, toy.y + r * (k - 0.42), toy.x + r * 0.80, toy.y + r * k);
            }
            if let Some(strands) = pb.finish() {
                let st = Stroke {
                    width: 1.4,
                    ..Default::default()
                };
                pixmap.stroke_path(&strands, &strand, &st, roll, None);
            }
        }
        crate::state::ToyKind::WateringCan => {
            fill.set_color(Color::from_rgba8(110, 196, 158, a));
            let (x, y) = (toy.x, toy.y);
            let mut pb = PathBuilder::new();
            // Spout, then body
            pb.move_to(x + r * 0.40, y + r * 0.45);
            pb.line_to(x + r * 1.05, y - r * 0.55);
            pb.line_to(x + r * 1.30, y - r * 0.35);
            pb.line_to(x + r * 0.50, y + r * 0.85);
            pb.close();
            pb.move_to(x - r * 0.55, y - r * 0.35);
            pb.line_to(x + r * 0.50, y - r * 0.35);
            pb.line_to(x + r * 0.62, y + r * 0.95);
            pb.line_to(x - r * 0.67, y + r * 0.95);
            pb.close();
            let mut handle = PathBuilder::new();
            handle.move_to(x + r * 0.35, y - r * 0.35);
            handle.cubic_to(
                x + r * 0.10,
                y - r * 1.30,
                x - r * 1.60,
                y - r * 0.70,
                x - r * 0.62,
                y + r * 0.50,
            );
            let st = Stroke {
                width: 1.8,
                ..Default::default()
            };
            if let Some(handle) = handle.finish() {
                pixmap.stroke_path(&handle, &outline, &st, Transform::identity(), None);
            }
            if let Some(can) = pb.finish() {
                pixmap.stroke_path(&can, &outline, &st, Transform::identity(), None);
                pixmap.fill_path(&can, &fill, FillRule::Winding, Transform::identity(), None);
            }
            return;
        }
    }
    let st = Stroke {
        width: 1.8,
        ..Default::default()
    };
    pixmap.stroke_path(&circle, &outline, &st, Transform::identity(), None);
}

fn draw_speech_bubble(
    pixmap: &mut Pixmap,
    font: Option<&TextFont>,
    glyph_cache: &mut GlyphCache,
    model: &CompanionModel,
    character: &LoadedCharacter,
    anchor_bottom_y: f32,
    global_opacity: f32,
    text: &str,
    duration: f32,
) {
    draw_bubble_custom(
        pixmap,
        font,
        glyph_cache,
        text,
        duration,
        anchor_bottom_y,
        model.hop_offset_y,
        model.slide_offset_y,
        crate::theme::resolve_palette(
            model.settings.theme,
            model.settings.use_character_theme,
            character.manifest.theme.as_ref(),
        ),
        global_opacity,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_bubble_custom(
    pixmap: &mut Pixmap,
    font: Option<&TextFont>,
    glyph_cache: &mut GlyphCache,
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

    let font_px = 13.5f32;
    let pad_h = 13.0f32;
    let pad_v = 6.5f32;
    let w = pixmap.width() as f32;
    let max_bw = (w - 10.0).max(60.0);
    let max_text_w = (max_bw - pad_h * 2.0).max(40.0);

    let lines = wrap_bubble_lines(font, glyph_cache, text, font_px, max_text_w, 3);
    if lines.is_empty() {
        return;
    }

    let max_line_w = lines
        .iter()
        .map(|(_, lw)| *lw)
        .fold(0.0f32, f32::max);
    if max_line_w <= 1.0 {
        return;
    }

    let line_h = font_px * 1.24;
    let bw = (max_line_w + pad_h * 2.0).clamp(76.0_f32.min(max_bw), max_bw);
    let bh = (lines.len() as f32 * line_h) + pad_v * 2.0;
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

    let alpha_scale = alpha as f32 / 255.0;
    for (idx, (glyphs, line_w)) in lines.iter().enumerate() {
        let start_x = bx + (bw - *line_w) * 0.5;
        let baseline_y = by + pad_v + (idx as f32 * line_h) + font_px * 0.88;
        blit_glyphs(
            pixmap,
            glyph_cache,
            glyphs,
            start_x,
            baseline_y,
            pal.bubble_text,
            alpha_scale,
        );
    }
    trim_glyph_cache(glyph_cache);
}

type LaidOutLine = (Vec<(f32, (char, u32))>, f32);

/// Word-wraps speech bubble text into up to `max_lines` lines, each strictly
/// `<= max_text_w` wide so text never overflows the rounded bubble border.
fn wrap_bubble_lines(
    font: &TextFont,
    glyph_cache: &mut GlyphCache,
    text: &str,
    font_px: f32,
    max_text_w: f32,
    max_lines: usize,
) -> Vec<LaidOutLine> {
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.is_empty() || max_lines == 0 {
        return Vec::new();
    }

    let mut raw_lines: Vec<String> = Vec::new();
    let mut current = String::new();

    for word in words {
        let candidate = if current.is_empty() {
            word.to_string()
        } else {
            format!("{current} {word}")
        };
        let (_, cand_w) = layout_supported_glyphs(font, glyph_cache, &candidate, font_px);
        if cand_w <= max_text_w {
            current = candidate;
            continue;
        }
        if !current.is_empty() {
            raw_lines.push(std::mem::take(&mut current));
        }
        // Japanese has no spaces, so a whole sentence is one word: break it anywhere.
        let mut rest = word;
        while raw_lines.len() < max_lines {
            current = truncate_to_width(font, glyph_cache, rest, font_px, max_text_w);
            rest = &rest[current.len()..];
            if rest.is_empty() {
                break;
            }
            raw_lines.push(std::mem::take(&mut current));
        }
        if raw_lines.len() >= max_lines {
            break;
        }
    }

    if !current.is_empty() && raw_lines.len() < max_lines {
        raw_lines.push(current);
    }

    raw_lines
        .into_iter()
        .filter_map(|line| {
            let (glyphs, lw) = layout_supported_glyphs(font, glyph_cache, &line, font_px);
            if lw > 0.5 {
                Some((glyphs, lw))
            } else {
                None
            }
        })
        .collect()
}

fn truncate_to_width(
    font: &TextFont,
    glyph_cache: &mut GlyphCache,
    word: &str,
    font_px: f32,
    max_w: f32,
) -> String {
    let mut out = String::new();
    for ch in word.chars() {
        let mut next = out.clone();
        next.push(ch);
        let (_, w) = layout_supported_glyphs(font, glyph_cache, &next, font_px);
        if w > max_w && !out.is_empty() {
            break;
        }
        out = next;
    }
    out
}

fn truncate_badge_line(
    font: &TextFont,
    glyph_cache: &mut GlyphCache,
    text: &str,
    font_px: f32,
    max_w: f32,
) -> (Vec<(f32, (char, u32))>, f32) {
    let (mut glyphs, mut text_w) = layout_supported_glyphs(font, glyph_cache, text, font_px);
    let mut kept = text.to_string();
    while text_w > max_w && kept.pop().is_some() {
        let shorter = format!("{}…", kept.trim_end());
        (glyphs, text_w) = layout_supported_glyphs(font, glyph_cache, &shorter, font_px);
    }
    (glyphs, text_w)
}

fn draw_peer_name_badge(
    pixmap: &mut Pixmap,
    font: Option<&TextFont>,
    glyph_cache: &mut GlyphCache,
    line1: &str,
    line2: Option<&str>,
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
    let font_px1 = if line2.is_some() { 11.0f32 } else { 11.5f32 };
    let font_px2 = 10.2f32;
    let dot_d = 6.5f32;
    let pad_l = 9.0f32;
    let pad_r = 10.0f32;
    let gap = 5.5f32;
    let w = pixmap.width() as f32;
    let max_line1_w = (w - 16.0 - (pad_l + dot_d + gap + pad_r)).max(24.0);
    let (glyphs1, text_w1) = truncate_badge_line(font, glyph_cache, line1, font_px1, max_line1_w);
    if text_w1 <= 1.0 {
        return;
    }

    let line2_layout = line2
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|detail| {
            let max_line2_w = (w - 16.0 - (pad_l + pad_r)).max(24.0);
            truncate_badge_line(font, glyph_cache, detail, font_px2, max_line2_w)
        });

    let line1_total = dot_d + gap + text_w1;
    let content_w = match &line2_layout {
        Some((_, w2)) => line1_total.max(*w2),
        None => line1_total,
    };
    let bw = (pad_l + content_w + pad_r).min((w - 8.0).max(40.0));
    let bh = if line2_layout.is_some() { 34.0f32 } else { 20.0f32 };
    let bx = (w - bw) * 0.5;

    if let Some(pill) = rounded_rect(bx, top_y, bw, bh, 10.5) {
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

    // Online emerald status dot aligned with line 1
    let dot_x = bx + pad_l;
    let dot_y = if line2_layout.is_some() {
        top_y + 6.5
    } else {
        top_y + (bh - dot_d) * 0.5
    };
    if let Some(r) = Rect::from_xywh(dot_x, dot_y, dot_d, dot_d) {
        if let Some(dot) = PathBuilder::from_oval(r) {
            let mut dp = Paint::default();
            dp.anti_alias = true;
            dp.set_color(Color::from_rgba8(52, 211, 153, alpha));
            pixmap.fill_path(&dot, &dp, FillRule::Winding, Transform::identity(), None);
        }
    }

    let text_x1 = dot_x + dot_d + gap;
    let baseline_y1 = if line2_layout.is_some() {
        top_y + 13.0
    } else {
        top_y + 13.8
    };
    blit_glyphs(
        pixmap,
        glyph_cache,
        &glyphs1,
        text_x1,
        baseline_y1,
        pal.bubble_text,
        alpha as f32 / 255.0,
    );
    if let Some((glyphs2, _)) = line2_layout {
        blit_glyphs(
            pixmap,
            glyph_cache,
            &glyphs2,
            bx + pad_l,
            top_y + 27.2,
            pal.accent,
            (alpha as f32 / 255.0) * 0.95,
        );
    }
    trim_glyph_cache(glyph_cache);
}

fn layout_supported_glyphs(
    font: &TextFont,
    cache: &mut GlyphCache,
    text: &str,
    font_px: f32,
) -> (Vec<(f32, (char, u32))>, f32) {
    let mut glyphs = Vec::with_capacity(text.chars().count());
    let mut pen_x = 0.0f32;
    let mut last_was_space = true;

    for ch in text.chars() {
        if ch.is_whitespace() {
            if !last_was_space {
                let (key, metrics) = cache_glyph(font, cache, ' ', font_px);
                glyphs.push((pen_x, key));
                pen_x += metrics.advance_width;
                last_was_space = true;
            }
            continue;
        }
        if !font.has_glyph(ch) {
            continue;
        }
        let (key, metrics) = cache_glyph(font, cache, ch, font_px);
        glyphs.push((pen_x, key));
        pen_x += metrics.advance_width;
        last_was_space = false;
    }

    while let Some((_, key)) = glyphs.last() {
        if let Some((m, _)) = cache.get(key) {
            if m.width == 0 && m.height == 0 {
                pen_x -= m.advance_width;
                glyphs.pop();
                continue;
            }
        }
        break;
    }

    (glyphs, pen_x.max(0.0))
}

fn blit_glyphs(
    pixmap: &mut Pixmap,
    cache: &GlyphCache,
    glyphs: &[(f32, (char, u32))],
    start_x: f32,
    baseline_y: f32,
    rgb: [u8; 3],
    alpha_scale: f32,
) {
    let pw = pixmap.width() as i32;
    let ph = pixmap.height() as i32;
    let data = pixmap.data_mut();
    let (tr, tg, tb) = (rgb[0] as f32, rgb[1] as f32, rgb[2] as f32);

    for (gx, key) in glyphs {
        let Some((metrics, bitmap)) = cache.get(key) else {
            continue;
        };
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

/// The companion's font. Japanese characters it lacks come from [`cjk_font`].
pub struct TextFont(FontArc);

#[derive(Default, Clone, Copy)]
pub struct GlyphMetrics {
    pub width: usize,
    pub height: usize,
    pub xmin: i32,
    pub ymin: i32,
    pub advance_width: f32,
}

impl TextFont {
    fn face(&self, ch: char) -> &FontArc {
        static JAPANESE: OnceLock<Option<FontArc>> = OnceLock::new();
        if is_cjk(ch) && self.0.glyph_id(ch).0 == 0 {
            if let Some(font) = JAPANESE.get_or_init(|| FontArc::try_from_slice(cjk_font()?).ok()) {
                return font;
            }
        }
        &self.0
    }

    pub fn has_glyph(&self, ch: char) -> bool {
        self.face(ch).glyph_id(ch).0 != 0
    }

    pub fn rasterize(&self, ch: char, px: f32) -> (GlyphMetrics, Vec<u8>) {
        let face = self.face(ch);
        // ab_glyph scales by ascender-to-descender height. Our sizes are pixels per em.
        let scale = px * face.height_unscaled() / face.units_per_em().unwrap_or(face.height_unscaled());
        let scaled = face.as_scaled(scale);
        let glyph = scaled.scaled_glyph(ch);
        let mut metrics = GlyphMetrics {
            advance_width: scaled.h_advance(glyph.id),
            ..Default::default()
        };
        let Some(outline) = face.outline_glyph(glyph) else {
            return (metrics, Vec::new());
        };
        let bounds = outline.px_bounds();
        metrics.xmin = bounds.min.x as i32;
        metrics.ymin = -bounds.max.y as i32;
        metrics.width = bounds.width() as usize;
        metrics.height = bounds.height() as usize;
        let mut coverage = vec![0; metrics.width * metrics.height];
        outline.draw(|x, y, alpha| {
            coverage[y as usize * metrics.width + x as usize] = (255.0 * alpha).round() as u8;
        });
        (metrics, coverage)
    }
}

/// Kana, kanji, and Japanese punctuation and full-width forms.
pub fn is_cjk(ch: char) -> bool {
    matches!(ch, '\u{2e80}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ffef}')
}

/// A Japanese font of this system, read once, when Japanese first has to be shown.
/// shortcut: stays in memory (10-20 MB); map the file instead if that ever matters.
pub fn cjk_font() -> Option<&'static [u8]> {
    static FONT: OnceLock<Option<Vec<u8>>> = OnceLock::new();
    FONT.get_or_init(|| {
        #[cfg(target_os = "windows")]
        let candidates: &[&str] = &[
            r"C:\Windows\Fonts\meiryo.ttc",
            r"C:\Windows\Fonts\YuGothM.ttc",
            r"C:\Windows\Fonts\YuGothR.ttc",
            r"C:\Windows\Fonts\msgothic.ttc",
        ];
        #[cfg(target_os = "macos")]
        let candidates: &[&str] = &[
            "/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc",
            "/System/Library/Fonts/Hiragino Sans GB.ttc",
            "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
            "/Library/Fonts/Arial Unicode.ttf",
        ];
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        let candidates: &[&str] = &[
            "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/google-noto-sans-cjk-fonts/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/truetype/fonts-japanese-gothic.ttf",
            "/usr/share/fonts/opentype/ipafont-gothic/ipag.ttf",
            "/usr/share/fonts/OTF/ipag.ttf",
            "/usr/share/fonts/ipa-gothic-fonts/ipag.ttf",
            "/usr/share/fonts/truetype/vlgothic/VL-Gothic-Regular.ttf",
            "/usr/share/fonts/vl-gothic-fonts/VL-Gothic-Regular.ttf",
            "/usr/share/fonts/google-noto-sans-cjk-vf-fonts/NotoSansCJK-VF.ttc",
        ];
        let found = candidates.iter().find_map(|path| read_font(path));
        // Other distributions keep them elsewhere, but fontconfig knows.
        #[cfg(target_os = "linux")]
        let found = found.or_else(|| {
            let out = std::process::Command::new("fc-list")
                .args([":lang=ja", "--format=%{file}\n"])
                .output()
                .ok()?;
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .find_map(read_font)
        });
        found
    })
    .as_deref()
}

/// egui panics on a file that is not a font, so its signature is checked first.
fn read_font(path: &str) -> Option<Vec<u8>> {
    let bytes = std::fs::read(path).ok()?;
    let signature = bytes.get(..4)?;
    let known: [&[u8]; 4] = [b"ttcf", b"OTTO", b"true", &[0, 1, 0, 0]];
    known.contains(&signature).then_some(bytes)
}

fn system_font() -> Option<&'static TextFont> {
    static FONT: OnceLock<Option<TextFont>> = OnceLock::new();
    FONT.get_or_init(load_system_font).as_ref()
}

fn load_system_font() -> Option<TextFont> {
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
            if let Ok(font) = FontArc::try_from_vec(bytes) {
                return Some(TextFont(font));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::character::{load_character, CharacterEntry};
    use crate::config::Settings;
    use crate::state::{StudyTimerMode, WorkArea};
    use std::fs;
    use std::path::PathBuf;

    fn make_temp_asymmetric_character(tag: &str) -> (LoadedCharacter, PathBuf) {
        let unique = format!(
            "chibi_renderer_test_{}_{}_{}",
            tag,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let dir = std::env::temp_dir().join(unique);
        let sprites_dir = dir.join("sprites");
        fs::create_dir_all(&sprites_dir).expect("create temp sprites dir");

        let mut img = image::RgbaImage::new(32, 32);
        for y in 0..32 {
            for x in 0..32 {
                let px = if x < 16 {
                    image::Rgba([255, 0, 0, 255])
                } else {
                    image::Rgba([0, 0, 255, 255])
                };
                img.put_pixel(x, y, px);
            }
        }
        img.save(sprites_dir.join("idle.png"))
            .expect("save idle.png");
        img.save(sprites_dir.join("walk.png"))
            .expect("save walk.png");

        let entry = CharacterEntry {
            id: format!("test_{tag}"),
            name: "Test Asymmetric".to_string(),
            dir: dir.clone(),
        };
        let ch = load_character(&entry).expect("temp character pack should load");
        (ch, dir)
    }

    fn make_test_model(ch: &LoadedCharacter) -> CompanionModel {
        let mut settings = Settings::default();
        settings.size = 128;
        let area = WorkArea {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let mut model = CompanionModel::new(settings, area, &ch.manifest);
        model.state = CompanionState::Walk;
        model.visual_opacity = 1.0;
        model.slide_offset_y = 0.0;
        model.hop_offset_y = 0.0;
        model.tilt_deg = 0.0;
        model.squash_x = 1.0;
        model.squash_y = 1.0;
        model.anim_time = 0.0;
        model.study_mode = StudyTimerMode::Off;
        model.particles.clear();
        model.bubble_text.clear();
        model.bubble_timer = 0.0;
        model
    }

    #[test]
    fn long_peer_nameplates_stay_inside_the_window() {
        let mut pixmap = Pixmap::new(200, 24).unwrap();
        let mut renderer = Renderer::new(1, 1);
        draw_peer_name_badge(
            &mut pixmap,
            system_font(),
            &mut renderer.glyph_cache,
            &format!("{} · Jugando", "W".repeat(24)),
            None,
            2.0,
            Settings::default().theme.palette(),
            1.0,
        );
        for row in pixmap.pixels().chunks(200) {
            assert!(row[..6].iter().chain(&row[194..]).all(|p| p.alpha() == 0));
        }
        // Locate the pill's actual right edge (font-width independent) and confirm the
        // inner right padding strip clear of its border holds no glyph ink.
        let mid_row = &pixmap.pixels()[12 * 200..13 * 200];
        let right_edge = mid_row
            .iter()
            .rposition(|p| p.alpha() > 0)
            .expect("pill should be drawn");
        assert!(right_edge < 194, "pill must stay inside the 6px margin");
        let pad_start = right_edge.saturating_sub(6);
        let pad_end = right_edge.saturating_sub(2);
        let padding = |y: usize| &pixmap.pixels()[y * 200 + pad_start..y * 200 + pad_end];
        assert!((9..15).all(|y| padding(y).iter().all(|p| *p == padding(12)[0])));
    }

    #[test]
    fn glyph_cache_reuses_and_caps_entries() {
        let (ch, dir) = make_temp_asymmetric_character("glyph_cache");
        let mut renderer = Renderer::new(320, 320);
        if system_font().is_none() {
            // Minimal CI containers may have no system TTF fonts installed.
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }

        let mut model = make_test_model(&ch);
        model.bubble_text = "Hello Chibi Companion!".to_string();
        model.bubble_timer = 2.0;

        assert!(renderer.render_rgba_frame(&model, &ch).is_some());
        let after_first = renderer.glyph_cache_len();
        assert!(
            after_first > 0,
            "glyph cache should be populated after first speech bubble render"
        );

        assert!(renderer.render_rgba_frame(&model, &ch).is_some());
        let after_second = renderer.glyph_cache_len();
        assert_eq!(
            after_first, after_second,
            "glyph cache size should remain identical on repeated render"
        );

        // Render many distinct strings totaling >300 unique supported glyphs
        let mut unique_chars: Vec<char> = Vec::new();
        for range in [
            0x0021u32..=0x007E, // ASCII printable
            0x00A1u32..=0x00FF, // Latin-1 Supplement
            0x0100u32..=0x017F, // Latin Extended-A
            0x0391u32..=0x03C9, // Greek
            0x0410u32..=0x044F, // Cyrillic
        ] {
            for cp in range {
                if let Some(c) = char::from_u32(cp) {
                    if !c.is_whitespace() {
                        unique_chars.push(c);
                    }
                }
            }
        }
        assert!(unique_chars.len() > 350);

        for chunk in unique_chars.chunks(24) {
            model.bubble_text = chunk.iter().collect();
            model.bubble_timer = 2.0;
            assert!(renderer.render_rgba_frame(&model, &ch).is_some());
            assert!(
                renderer.glyph_cache_len() <= MAX_GLYPH_CACHE,
                "glyph cache exceeded cap: {}",
                renderer.glyph_cache_len()
            );
        }

        assert!(renderer.glyph_cache_len() > 0);
        assert!(renderer.glyph_cache_len() <= MAX_GLYPH_CACHE);

        // Verify a single long bubble with >256 unique supported glyphs preserves ALL laid-out
        // glyphs without mid-layout eviction, and caps the cache right after blitting.
        let long_bubble: String = unique_chars.iter().collect();
        let font = system_font().expect("font loaded");
        let mut scratch_cache = GlyphCache::new();
        let (laid_out, _) = layout_supported_glyphs(font, &mut scratch_cache, &long_bubble, 14.0);
        assert!(
            laid_out.len() > MAX_GLYPH_CACHE,
            "expected >{MAX_GLYPH_CACHE} supported glyphs in long bubble, got {}",
            laid_out.len()
        );
        for (_, key) in &laid_out {
            assert!(
                scratch_cache.contains_key(key),
                "glyph key {key:?} was evicted mid-layout"
            );
        }

        model.bubble_text = long_bubble;
        model.bubble_timer = 2.0;
        assert!(renderer.render_rgba_frame(&model, &ch).is_some());
        assert!(
            renderer.glyph_cache_len() <= MAX_GLYPH_CACHE,
            "glyph cache must be capped to <={MAX_GLYPH_CACHE} after render, got {}",
            renderer.glyph_cache_len()
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn horizontal_flip_mirrors_sprite_pixels() {
        let (ch, dir) = make_temp_asymmetric_character("flip");
        let mut renderer = Renderer::new(320, 320);
        let mut model = make_test_model(&ch);

        model.facing_right = true;
        let frame_right = renderer
            .render_rgba_frame(&model, &ch)
            .expect("visible frame when facing_right=true")
            .to_vec();

        model.facing_right = false;
        let frame_left = renderer
            .render_rgba_frame(&model, &ch)
            .expect("visible frame when facing_right=false")
            .to_vec();

        let non_empty_right = frame_right.chunks_exact(4).filter(|p| p[3] > 0).count();
        let non_empty_left = frame_left.chunks_exact(4).filter(|p| p[3] > 0).count();
        assert!(non_empty_right > 1000, "right-facing frame should be non-empty");
        assert!(non_empty_left > 1000, "left-facing frame should be non-empty");

        let w = 320usize;
        let sample_y = (model.pad_top + 64) as usize;
        let px_at = |buf: &[u8], x: usize, y: usize| -> [u8; 4] {
            let i = (y * w + x) * 4;
            [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
        };

        // Unflipped: left of center (x=128) is red, right of center (x=192) is blue
        let r_left = px_at(&frame_right, 128, sample_y);
        let r_right = px_at(&frame_right, 192, sample_y);
        assert!(r_left[0] > 200 && r_left[2] < 50 && r_left[3] > 200, "unflipped left should be red, got {r_left:?}");
        assert!(r_right[2] > 200 && r_right[0] < 50 && r_right[3] > 200, "unflipped right should be blue, got {r_right:?}");

        // Flipped: left of center (x=128) is blue, right of center (x=192) is red
        let l_left = px_at(&frame_left, 128, sample_y);
        let l_right = px_at(&frame_left, 192, sample_y);
        assert!(l_left[2] > 200 && l_left[0] < 50 && l_left[3] > 200, "flipped left should be blue, got {l_left:?}");
        assert!(l_right[0] > 200 && l_right[2] < 50 && l_right[3] > 200, "flipped right should be red, got {l_right:?}");

        // Verify horizontal mirroring across the sprite band relative to sprite center (x=160)
        for y in (model.pad_top as usize + 16)..(model.pad_top as usize + 100) {
            for k in 4..56usize {
                let p_right = px_at(&frame_right, 159 - k, y);
                let p_left = px_at(&frame_left, 160 + k, y);
                assert_eq!(
                    p_right, p_left,
                    "pixel at ({}, {}) in right-facing frame should mirror ({}, {}) in left-facing frame",
                    159 - k,
                    y,
                    160 + k,
                    y
                );
            }
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn japanese_wraps_without_spaces_and_draws_real_glyphs() {
        let (Some(font), Some(_)) = (load_system_font(), cjk_font()) else {
            return;
        };
        let text = "新しいバージョンが出たよ！今日も一緒にがんばろうね。";
        assert!(text.chars().all(|c| font.has_glyph(c)));
        let mut cache = GlyphCache::new();
        let lines = wrap_bubble_lines(&font, &mut cache, text, 13.5, 200.0, 3);
        assert!(lines.len() >= 2);
        assert!(lines.iter().all(|(_, w)| *w <= 200.5));
        let drawn: usize = lines.iter().map(|(glyphs, _)| glyphs.len()).sum();
        assert_eq!(drawn, text.chars().count());
        let (metrics, coverage) = font.rasterize('新', 20.0);
        assert_eq!(coverage.len(), metrics.width * metrics.height);
        assert!((14..=22).contains(&metrics.height) && coverage.iter().any(|&c| c > 200));
        assert!((-4..=2).contains(&metrics.ymin), "sits on the baseline");
    }

    #[test]
    fn speech_bubble_wraps_long_text_without_horizontal_overflow() {
        let Some(font) = load_system_font() else {
            return;
        };
        let mut cache = GlyphCache::new();
        let max_text_w = 240.0f32;
        let lines = wrap_bubble_lines(
            &font,
            &mut cache,
            "¡Suéltame! No se levanta así a una asesina.",
            13.5,
            max_text_w,
            3,
        );
        assert!(
            lines.len() >= 2,
            "long Spanish line should wrap into >= 2 lines, got {}",
            lines.len()
        );
        for (i, (_, line_w)) in lines.iter().enumerate() {
            assert!(
                *line_w <= max_text_w + 0.5,
                "wrapped line {i} width {line_w} exceeded max_text_w {max_text_w}"
            );
        }
    }
}
