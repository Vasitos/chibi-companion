//! Small themed building blocks shared by the views.

use chibi_companion::theme::ThemePalette;
use eframe::egui::{
    self, Button, Color32, CornerRadius, Frame, Margin, Response, RichText, Sense, Stroke,
    StrokeKind, Ui, Vec2,
};

use super::theme_bridge::color;

pub fn card(p: &ThemePalette) -> Frame {
    Frame::new()
        .fill(color(p.surface))
        .stroke(Stroke::new(1.0_f32, color(p.border)))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::same(18))
}

pub fn title(ui: &mut Ui, p: &ThemePalette, title: &str, subtitle: &str) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.heading(title);
        ui.label(RichText::new(subtitle).color(color(p.text_muted)));
    });
}

pub fn section(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(17.0));
}

pub fn muted(ui: &mut Ui, p: &ThemePalette, text: impl Into<String>) {
    ui.label(RichText::new(text).small().color(color(p.text_muted)));
}

pub fn primary(ui: &mut Ui, p: &ThemePalette, text: &str) -> Response {
    ui.scope(|ui| {
        let w = &mut ui.visuals_mut().widgets;
        for (state, fill) in [
            (&mut w.inactive, p.accent),
            (&mut w.hovered, p.accent_hover),
            (&mut w.active, p.accent_hover),
        ] {
            state.weak_bg_fill = color(fill);
            state.bg_stroke = Stroke::NONE;
            state.fg_stroke.color = color(p.accent_text);
        }
        ui.button(text)
    })
    .inner
}

pub fn badge(ui: &mut Ui, text: &str, tint: Color32) -> Response {
    Frame::new()
        .fill(tint.gamma_multiply(0.14))
        .stroke(Stroke::new(1.0_f32, tint.gamma_multiply(0.65)))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(9, 3))
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(RichText::new(text).size(11.5).strong().color(tint))
                    .selectable(false)
                    .extend(),
            );
        })
        .response
}

/// Paints lightweight, zero-allocation vector motif accents (notched sakura petals,
/// flowers, leaves, stars, hearts) across the Studio canvas inspired by Vasitos-Kiku-Ui.
/// Uses zero cached textures/images; when `animate` is true and the window is focused,
/// petals drift gently across the panel.
pub fn paint_theme_motif(
    ctx: &egui::Context,
    painter: &egui::Painter,
    rect: egui::Rect,
    motif: chibi_companion::theme::ThemeMotif,
    palette: &ThemePalette,
    particle_colors: &[String],
    animate: bool,
) {
    use chibi_companion::theme::{parse_hex_rgb, ThemeMotif};
    if motif == ThemeMotif::Default || rect.width() < 120.0 || rect.height() < 120.0 {
        return;
    }

    let t = if animate {
        ctx.input(|i| i.time) as f32
    } else {
        0.0
    };
    if animate {
        ctx.request_repaint_after(std::time::Duration::from_millis(50));
    }

    let mut palette_rgb: Vec<[u8; 3]> = particle_colors
        .iter()
        .filter_map(|hex| parse_hex_rgb(hex))
        .collect();
    if palette_rgb.is_empty() {
        palette_rgb.push(palette.accent);
        palette_rgb.push(palette.accent_hover);
    }

    let w = rect.width();
    let h = rect.height();
    let count = 18usize;
    for idx in 0..count {
        let seed = (idx as f32) * 1.618_034;
        let frac_x = (seed * 0.731).fract();
        let frac_y = ((idx as f32 + 0.37) / count as f32 + (seed * 0.29).fract() * 0.15).fract();
        let speed_y = 14.0 + (idx % 5) as f32 * 5.0;
        let sway_amp = 14.0 + (idx % 4) as f32 * 6.0;
        let sway_freq = 0.45 + (idx % 3) as f32 * 0.2;
        let phase = seed * std::f32::consts::TAU;

        let y = rect.top() + ((frac_y * (h + 40.0) + t * speed_y) % (h + 40.0)) - 20.0;
        let x = rect.left() + frac_x * w + (phase + t * sway_freq).sin() * sway_amp;
        let size = 9.0 + (idx % 5) as f32 * 2.6;
        let rot = phase + t * (0.45 * if idx % 2 == 0 { 1.0 } else { -1.0 });
        let flip = 0.62 + 0.38 * (phase + t * 1.1).sin().abs();

        let base_rgb = palette_rgb[idx % palette_rgb.len()];
        let alpha = 0.34 + (idx % 3) as f32 * 0.08;
        let fill = color(base_rgb).gamma_multiply(alpha);
        let stroke = Stroke::new(
            0.9_f32,
            color(base_rgb).gamma_multiply((alpha * 0.75).min(0.45)),
        );
        let center = egui::pos2(x, y);

        match motif {
            ThemeMotif::Petals | ThemeMotif::Leaves => {
                // Smooth cubic-Bézier tessellated petal/leaf mesh with real concave sakura notch
                // and inner-to-outer soft gradient vertex shading (inspired by Vasitos-Kiku-Ui).
                let (sin, cos) = rot.sin_cos();
                let xf = |px: f32, py: f32| {
                    let sy = py * flip;
                    egui::pos2(center.x + px * cos - sy * sin, center.y + px * sin + sy * cos)
                };
                let cubic = |p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), p3: (f32, f32), t: f32| {
                    let u = 1.0 - t;
                    let x = u * u * u * p0.0
                        + 3.0 * u * u * t * p1.0
                        + 3.0 * u * t * t * p2.0
                        + t * t * t * p3.0;
                    let y = u * u * u * p0.1
                        + 3.0 * u * u * t * p1.1
                        + 3.0 * u * t * t * p2.1
                        + t * t * t * p3.1;
                    (x, y)
                };
                let mut outline = Vec::with_capacity(22);
                let s = size;
                if motif == ThemeMotif::Petals {
                    // Right lobe: bottom tip -> right curve -> upper right tip
                    for i in 0..=7 {
                        let t = i as f32 / 7.0;
                        let (px, py) = cubic(
                            (0.0, s * 0.90),
                            (s * 0.95, s * 0.35),
                            (s * 0.80, -s * 0.55),
                            (s * 0.18, -s * 0.75),
                            t,
                        );
                        outline.push(xf(px, py));
                    }
                    // Concave sakura notch at top center
                    outline.push(xf(0.0, -s * 0.44));
                    // Left lobe: upper left tip -> left curve -> bottom tip
                    for i in 0..=7 {
                        let t = i as f32 / 7.0;
                        let (px, py) = cubic(
                            (-s * 0.18, -s * 0.75),
                            (-s * 0.80, -s * 0.55),
                            (-s * 0.95, s * 0.35),
                            (0.0, s * 0.90),
                            t,
                        );
                        outline.push(xf(px, py));
                    }
                } else {
                    for i in 0..=8 {
                        let t = i as f32 / 8.0;
                        let (px, py) = cubic(
                            (0.0, s * 0.95),
                            (s * 0.85, s * 0.30),
                            (s * 0.75, -s * 0.45),
                            (0.0, -s * 0.95),
                            t,
                        );
                        outline.push(xf(px, py));
                    }
                    for i in 1..=8 {
                        let t = i as f32 / 8.0;
                        let (px, py) = cubic(
                            (0.0, -s * 0.95),
                            (-s * 0.75, -s * 0.45),
                            (-s * 0.85, s * 0.30),
                            (0.0, s * 0.95),
                            t,
                        );
                        outline.push(xf(px, py));
                    }
                }
                // Fan-triangulate from the soft-lit interior center so the concave notch renders crisply
                let inner_rgb = [
                    base_rgb[0].saturating_add(36),
                    base_rgb[1].saturating_add(30),
                    base_rgb[2].saturating_add(34),
                ];
                let inner_col = color(inner_rgb).gamma_multiply((alpha + 0.12).min(0.65));
                let mut mesh = egui::Mesh::default();
                let center_pos = xf(0.0, s * 0.08);
                mesh.colored_vertex(center_pos, inner_col);
                for &pt in &outline {
                    mesh.colored_vertex(pt, fill);
                }
                let n = outline.len() as u32;
                for i in 0..n {
                    let next = (i + 1) % n;
                    mesh.add_triangle(0, 1 + i, 1 + next);
                }
                painter.add(egui::Shape::mesh(mesh));
                painter.add(egui::Shape::closed_line(outline, stroke));
            }
            ThemeMotif::Flowers => {
                for i in 0..5 {
                    let a = rot + (i as f32) * std::f32::consts::TAU / 5.0;
                    let p = egui::pos2(
                        center.x + a.cos() * size * 0.52,
                        center.y + a.sin() * size * 0.52,
                    );
                    painter.circle_filled(p, size * 0.40, fill);
                }
                painter.circle_filled(
                    center,
                    size * 0.24,
                    Color32::from_rgba_unmultiplied(255, 240, 175, 110),
                );
            }
            ThemeMotif::Stars | ThemeMotif::Sparkles => {
                let mut pts = Vec::with_capacity(8);
                for i in 0..8 {
                    let a = rot + (i as f32) * std::f32::consts::FRAC_PI_4;
                    let r = if i % 2 == 0 { size } else { size * 0.34 };
                    pts.push(egui::pos2(center.x + a.cos() * r, center.y + a.sin() * r));
                }
                painter.add(egui::Shape::convex_polygon(pts, fill, Stroke::NONE));
            }
            ThemeMotif::Hearts => {
                painter.circle_filled(
                    egui::pos2(center.x - size * 0.30, center.y - size * 0.14),
                    size * 0.36,
                    fill,
                );
                painter.circle_filled(
                    egui::pos2(center.x + size * 0.30, center.y - size * 0.14),
                    size * 0.36,
                    fill,
                );
                painter.add(egui::Shape::convex_polygon(
                    vec![
                        egui::pos2(center.x - size * 0.64, center.y),
                        egui::pos2(center.x + size * 0.64, center.y),
                        egui::pos2(center.x, center.y + size * 0.74),
                    ],
                    fill,
                    Stroke::NONE,
                ));
            }
            ThemeMotif::Default => {}
        }
    }
}

/// Selectable pill; `marked` shows a dot before the text.
pub fn chip(ui: &mut Ui, p: &ThemePalette, text: &str, selected: bool, marked: bool) -> Response {
    let label = if marked {
        format!("• {text}")
    } else {
        text.to_string()
    };
    let fg = if selected {
        p.accent_text
    } else if marked {
        p.text
    } else {
        p.text_muted
    };
    let button = Button::new(RichText::new(label).size(13.0).color(color(fg)));
    ui.add(if selected {
        button.fill(color(p.accent))
    } else {
        button
    })
}

pub fn labeled<R>(ui: &mut Ui, p: &ThemePalette, label: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        muted(ui, p, label);
        add(ui)
    }).inner
}

pub fn text_field(ui: &mut Ui, p: &ThemePalette, label: &str, value: &mut String) -> egui::Response {
    labeled(ui, p, label, |ui| {
        ui.add(
            egui::TextEdit::singleline(value)
                .margin(Margin::symmetric(10, 7))
                .desired_width(f32::INFINITY),
        )
    })
}

#[derive(Clone, Copy)]
pub enum Icon {
    Gallery,
    Extensions,
    Editor,
    Creator,
    Link,
    Games,
    QualityOfLife,
    Settings,
    Performance,
    Info,
    Minimize,
}

/// Sidebar entry: hand-drawn icon (standard or themed floral) plus label.
pub fn nav_item(
    ui: &mut Ui,
    p: &ThemePalette,
    icon: Icon,
    icon_style: chibi_companion::theme::ThemeIconStyle,
    text: &str,
    selected: bool,
) -> Response {
    let size = Vec2::new(ui.available_width(), 42.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, text)
    });
    let hover = ui.ctx().animate_bool(response.id, response.hovered());
    let painter = ui.painter();
    if selected {
        painter.rect_filled(rect, 10, color(p.accent));
    } else {
        painter.rect_filled(rect, 10, color(p.hover).gamma_multiply(hover));
    }
    if response.has_focus() {
        let ring = Stroke::new(1.5_f32, color(p.accent_hover));
        painter.rect_stroke(rect, 10, ring, StrokeKind::Inside);
    }
    let tint = color(if selected { p.accent_text } else { p.text });
    let center = egui::pos2(rect.left() + 24.0, rect.center().y);
    match icon_style {
        chibi_companion::theme::ThemeIconStyle::Floral => draw_floral_icon(painter, icon, center, tint),
        chibi_companion::theme::ThemeIconStyle::Default => draw_icon(painter, icon, center, tint),
    }
    painter.text(
        egui::pos2(rect.left() + 44.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        text,
        egui::FontId::proportional(14.5),
        tint,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn draw_floral_icon(painter: &egui::Painter, icon: Icon, c: egui::Pos2, tint: Color32) {
    let line = Stroke::new(1.6_f32, tint);
    let at = |x: f32, y: f32| egui::pos2(c.x + x, c.y + y);
    match icon {
        Icon::Gallery => {
            // 4-petal sakura blossom
            for i in 0..4 {
                let a = (i as f32) * std::f32::consts::FRAC_PI_2 + std::f32::consts::FRAC_PI_4;
                painter.circle_stroke(at(a.cos() * 4.5, a.sin() * 4.5), 3.2, line);
            }
            painter.circle_filled(c, 1.8, tint);
        }
        Icon::Extensions => {
            // 5-petal blossom for Extensions
            for i in 0..5 {
                let a = (i as f32) * std::f32::consts::TAU / 5.0 - std::f32::consts::FRAC_PI_2;
                painter.circle_stroke(at(a.cos() * 4.6, a.sin() * 4.6), 2.5, line);
            }
            painter.circle_filled(c, 1.8, tint);
        }
        Icon::Creator => {
            // Sprouting bud / leaf with plus spark
            painter.line_segment([at(0.0, 7.5), at(0.0, -3.5)], line);
            painter.circle_stroke(at(-3.5, -1.5), 3.0, line);
            painter.circle_stroke(at(3.5, -1.5), 3.0, line);
            painter.circle_filled(at(0.0, -6.5), 1.6, tint);
        }
        Icon::Editor => {
            // Clean diagonal pen stem + tiny blossom tip (no acute miter joins)
            painter.line_segment([at(-5.5, 5.5), at(4.5, -4.5)], line);
            painter.line_segment([at(-6.5, 6.5), at(-2.5, 5.5)], line);
            painter.line_segment([at(-6.5, 6.5), at(-5.5, 2.5)], line);
            painter.circle_stroke(at(5.0, -5.0), 2.4, line);
        }
        Icon::Link => {
            // Twin blossoms linked by a vine
            painter.circle_stroke(at(-4.5, 3.2), 3.6, line);
            painter.circle_stroke(at(4.5, -3.2), 3.6, line);
            painter.line_segment([at(-1.8, 1.2), at(1.8, -1.2)], line);
            painter.circle_filled(at(-4.5, 3.2), 1.2, tint);
            painter.circle_filled(at(4.5, -3.2), 1.2, tint);
        }
        Icon::QualityOfLife => {
            // Blooming wellness heart/leaf
            painter.circle_stroke(at(-2.8, -1.8), 3.0, line);
            painter.circle_stroke(at(2.8, -1.8), 3.0, line);
            painter.line_segment([at(-5.2, 0.2), at(0.0, 6.2)], line);
            painter.line_segment([at(5.2, 0.2), at(0.0, 6.2)], line);
        }
        Icon::Games => {
            // Playful gamepad / diamond star
            let r = egui::Rect::from_center_size(c, Vec2::new(14.5, 9.5));
            painter.rect_stroke(r, 4, line, StrokeKind::Middle);
            painter.line_segment([at(-4.5, 0.0), at(-1.5, 0.0)], line);
            painter.line_segment([at(-3.0, -1.5), at(-3.0, 1.5)], line);
            painter.circle_filled(at(3.5, -1.2), 1.3, tint);
            painter.circle_filled(at(5.2, 1.2), 1.3, tint);
        }
        Icon::Performance => {
            // 5-petal star pulse
            let pts = [
                at(-7.5, 0.5),
                at(-3.0, 0.5),
                at(-0.5, -6.5),
                at(2.0, 6.0),
                at(4.5, 0.5),
                at(7.5, 0.5),
            ];
            painter.add(egui::Shape::line(pts.to_vec(), line));
            painter.circle_filled(at(-0.5, -6.5), 1.5, tint);
        }
        Icon::Settings => {
            // Floral sliders with tiny blossom knobs
            for (y, knob) in [(-5.0, 3.2), (0.0, -3.2), (5.0, 1.2)] {
                painter.line_segment([at(-7.5, y), at(7.5, y)], line);
                painter.circle_filled(at(knob, y), 2.8, tint);
            }
        }
        Icon::Info => {
            // 5-petal blossom badge with info dot
            for i in 0..5 {
                let a = (i as f32) * std::f32::consts::TAU / 5.0 - std::f32::consts::FRAC_PI_2;
                painter.circle_stroke(at(a.cos() * 5.2, a.sin() * 5.2), 2.6, line);
            }
            painter.circle_filled(c, 1.8, tint);
        }
        Icon::Minimize => {
            painter.line_segment([at(-6.5, 4.5), at(6.5, 4.5)], line);
            painter.circle_filled(at(0.0, 1.5), 1.5, tint);
        }
    }
}

fn draw_icon(painter: &egui::Painter, icon: Icon, c: egui::Pos2, tint: Color32) {
    let line = Stroke::new(1.7_f32, tint);
    let at = |x: f32, y: f32| egui::pos2(c.x + x, c.y + y);
    match icon {
        Icon::Info => {
            painter.circle_stroke(c, 8.0, line);
            painter.circle_filled(at(0.0, -3.5), 1.2, tint);
            painter.line_segment([at(0.0, -0.5), at(0.0, 4.0)], line);
        }
        Icon::Minimize => {
            painter.line_segment([at(-7.0, 5.0), at(7.0, 5.0)], line);
        }
        Icon::Gallery => {
            for (x, y) in [(-4.5, -4.5), (4.5, -4.5), (-4.5, 4.5), (4.5, 4.5)] {
                let r = egui::Rect::from_center_size(at(x, y), Vec2::splat(6.5));
                painter.rect_stroke(r, 2, line, StrokeKind::Middle);
            }
        }
        Icon::Editor => {
            let outline = [
                (-7.0, 7.0),
                (-6.0, 2.5),
                (3.5, -7.0),
                (7.0, -3.5),
                (-2.5, 6.0),
            ];
            let points = outline.map(|(x, y)| at(x, y)).to_vec();
            painter.add(egui::Shape::closed_line(points, line));
            painter.line_segment([at(0.8, -4.3), at(4.3, -0.8)], line);
        }
        Icon::Extensions => {
            // Download / package box icon
            painter.line_segment([at(0.0, -6.5), at(0.0, 3.0)], line);
            painter.line_segment([at(-3.8, -0.5), at(0.0, 3.5)], line);
            painter.line_segment([at(3.8, -0.5), at(0.0, 3.5)], line);
            painter.line_segment([at(-6.5, 6.5), at(6.5, 6.5)], line);
        }
        Icon::Creator => {
            painter.circle_stroke(c, 8.0, line);
            painter.line_segment([at(-4.0, 0.0), at(4.0, 0.0)], line);
            painter.line_segment([at(0.0, -4.0), at(0.0, 4.0)], line);
        }
        Icon::Link => {
            painter.circle_stroke(at(-4.5, 3.5), 3.6, line);
            painter.circle_stroke(at(4.5, -3.5), 3.6, line);
            painter.line_segment([at(-1.7, 1.3), at(1.7, -1.3)], line);
        }
        Icon::QualityOfLife => {
            // Clean heart / wellness spark icon
            painter.circle_stroke(at(-3.0, -2.0), 3.1, line);
            painter.circle_stroke(at(3.0, -2.0), 3.1, line);
            painter.line_segment([at(-5.4, 0.2), at(0.0, 6.4)], line);
            painter.line_segment([at(5.4, 0.2), at(0.0, 6.4)], line);
        }
        Icon::Games => {
            let r = egui::Rect::from_center_size(c, Vec2::new(15.0, 10.0));
            painter.rect_stroke(r, 4, line, StrokeKind::Middle);
            painter.line_segment([at(-4.5, 0.0), at(-1.5, 0.0)], line);
            painter.line_segment([at(-3.0, -1.5), at(-3.0, 1.5)], line);
            painter.circle_filled(at(3.5, -1.2), 1.3, tint);
            painter.circle_filled(at(5.2, 1.2), 1.3, tint);
        }
        Icon::Performance => {
            let points = [
                (-8., 0.),
                (-4., 0.),
                (-1., -7.),
                (2., 7.),
                (5., 0.),
                (8., 0.),
            ];
            painter.add(egui::Shape::line(
                points.map(|(x, y)| at(x, y)).to_vec(),
                line,
            ));
        }
        Icon::Settings => {
            for (y, knob) in [(-5.5, 3.0), (0.0, -3.0), (5.5, 1.0)] {
                painter.line_segment([at(-8.0, y), at(8.0, y)], line);
                painter.circle_filled(at(knob, y), 2.6, tint);
            }
        }
    }
}
