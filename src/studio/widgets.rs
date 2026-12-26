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
            ui.add(egui::Label::new(RichText::new(text).size(11.5).strong().color(tint)).selectable(false));
        })
        .response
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

pub fn labeled(ui: &mut Ui, p: &ThemePalette, label: &str, add: impl FnOnce(&mut Ui)) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        muted(ui, p, label);
        add(ui);
    });
}

pub fn text_field(ui: &mut Ui, p: &ThemePalette, label: &str, value: &mut String) {
    labeled(ui, p, label, |ui| {
        ui.add(
            egui::TextEdit::singleline(value)
                .margin(Margin::symmetric(10, 7))
                .desired_width(f32::INFINITY),
        );
    });
}

#[derive(Clone, Copy)]
pub enum Icon {
    Gallery,
    Editor,
    Creator,
    Link,
    Settings,
    Performance,
    Info,
    Minimize,
}

/// Sidebar entry: hand-drawn icon plus label.
pub fn nav_item(ui: &mut Ui, p: &ThemePalette, icon: Icon, text: &str, selected: bool) -> Response {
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
    draw_icon(painter, icon, center, tint);
    painter.text(
        egui::pos2(rect.left() + 44.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        text,
        egui::FontId::proportional(14.5),
        tint,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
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
