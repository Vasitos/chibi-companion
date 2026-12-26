//! Maps the app's `ThemePalette` to egui styles.

use chibi_companion::renderer::cjk_font;
use chibi_companion::theme::ThemePalette;
use eframe::egui::{
    self, style::WidgetVisuals, Color32, CornerRadius, FontData, FontDefinitions, FontFamily,
    FontId, Margin, Shadow, Stroke, Style, TextStyle, Theme, Visuals,
};

pub fn color(rgb: [u8; 3]) -> Color32 {
    Color32::from_rgb(rgb[0], rgb[1], rgb[2])
}

pub fn apply_palette(ctx: &egui::Context, palette: ThemePalette) {
    ctx.set_theme(if palette.is_dark {
        Theme::Dark
    } else {
        Theme::Light
    });
    let style = style(&palette);
    ctx.all_styles_mut(|s| *s = style.clone());
}

/// Detect actual text, including pack names and user input in non-Japanese sessions.
pub fn needs_japanese_font(ctx: &egui::Context) -> bool {
    fn contains_cjk(shape: &egui::Shape) -> bool {
        match shape {
            egui::Shape::Text(t) => t
                .galley
                .text()
                .chars()
                .any(chibi_companion::renderer::is_cjk),
            egui::Shape::Vec(shapes) => shapes.iter().any(contains_cjk),
            _ => false,
        }
    }
    let layers = ctx.memory(|m| m.layer_ids().collect::<Vec<_>>());
    ctx.graphics(|graphics| {
        layers.into_iter().any(|id| {
            graphics
                .get(id)
                .is_some_and(|list| list.all_entries().any(|entry| contains_cjk(&entry.shape)))
        })
    })
}

/// Lets every text show Japanese, such as a character's name, whatever the language is.
pub fn add_japanese_font(ctx: &egui::Context) {
    let Some(font) = cjk_font() else { return };
    let mut fonts = FontDefinitions::default();
    let data = FontData::from_static(font).into();
    fonts.font_data.insert("japanese".into(), data);
    for names in fonts.families.values_mut() {
        // Before the emoji fonts, which draw the Japanese "！" and "（" as symbols.
        names.insert(1, "japanese".into());
    }
    ctx.set_fonts(fonts);
}

fn style(p: &ThemePalette) -> Style {
    let font = |size| FontId::new(size, FontFamily::Proportional);
    let mut style = Style {
        visuals: visuals(p),
        text_styles: [
            (TextStyle::Heading, font(24.0)),
            (TextStyle::Body, font(14.5)),
            (TextStyle::Button, font(14.5)),
            (TextStyle::Small, font(12.5)),
            (
                TextStyle::Monospace,
                FontId::new(13.5, FontFamily::Monospace),
            ),
        ]
        .into(),
        ..Style::default()
    };
    let spacing = &mut style.spacing;
    spacing.item_spacing = egui::vec2(10.0, 10.0);
    spacing.button_padding = egui::vec2(14.0, 7.0);
    spacing.interact_size.y = 32.0;
    spacing.menu_margin = Margin::same(8);
    spacing.slider_width = 200.0;
    spacing.combo_width = 180.0;
    spacing.icon_width = 19.0;
    spacing.icon_width_inner = 11.0;
    spacing.icon_spacing = 8.0;
    style.interaction.selectable_labels = false;
    style
}

fn visuals(p: &ThemePalette) -> Visuals {
    let base = if p.is_dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    let radius = CornerRadius::same(9);
    let widget = |fill: [u8; 3], border: [u8; 3], text: [u8; 3]| WidgetVisuals {
        bg_fill: color(fill),
        weak_bg_fill: color(fill),
        bg_stroke: Stroke::new(1.0_f32, color(border)),
        fg_stroke: Stroke::new(1.0_f32, color(text)),
        corner_radius: radius,
        expansion: 0.0,
    };
    let mut v = Visuals {
        dark_mode: p.is_dark,
        window_fill: color(p.surface),
        window_stroke: Stroke::new(1.0_f32, color(p.border)),
        window_corner_radius: CornerRadius::same(14),
        menu_corner_radius: CornerRadius::same(10),
        panel_fill: color(p.bg),
        extreme_bg_color: color(p.bg),
        faint_bg_color: color(p.hover),
        code_bg_color: color(p.bg),
        hyperlink_color: color(p.accent),
        warn_fg_color: warning(p),
        error_fg_color: danger(p),
        popup_shadow: Shadow {
            offset: [0, 4],
            blur: 14,
            spread: 0,
            color: Color32::from_black_alpha(70),
        },
        slider_trailing_fill: true,
        ..base
    };
    v.selection.bg_fill = color(p.accent);
    v.selection.stroke = Stroke::new(1.0_f32, color(p.accent_text));
    v.widgets.noninteractive = widget(p.surface, p.border, p.text);
    v.widgets.inactive = widget(p.hover, p.border, p.text);
    v.widgets.hovered = widget(p.hover, p.accent, p.text);
    v.widgets.active = widget(p.border, p.accent_hover, p.text);
    v.widgets.open = widget(p.hover, p.accent, p.text);
    v
}

pub fn danger(p: &ThemePalette) -> Color32 {
    if p.is_dark {
        Color32::from_rgb(255, 120, 130)
    } else {
        Color32::from_rgb(186, 32, 52)
    }
}

pub fn warning(p: &ThemePalette) -> Color32 {
    if p.is_dark {
        Color32::from_rgb(250, 200, 110)
    } else {
        Color32::from_rgb(140, 84, 0)
    }
}

pub fn success(p: &ThemePalette) -> Color32 {
    if p.is_dark {
        Color32::from_rgb(110, 220, 160)
    } else {
        Color32::from_rgb(14, 112, 68)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chibi_companion::theme::ThemeId;

    #[test]
    fn japanese_pack_names_trigger_font_loading_in_any_locale() {
        let ctx = egui::Context::default();
        for (label, expected) in [("Mochi", false), ("猫", true)] {
            let _ = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.label(label);
                });
                assert_eq!(needs_japanese_font(ctx), expected);
            });
        }
    }

    #[test]
    fn every_theme_maps_its_palette() {
        for &theme in ThemeId::ALL {
            let p = theme.palette();
            let v = visuals(&p);
            assert_eq!(v.dark_mode, p.is_dark);
            assert_eq!(v.panel_fill, color(p.bg));
            assert_eq!(v.window_fill, color(p.surface));
            assert_eq!(v.selection.bg_fill, color(p.accent));
            assert_eq!(v.selection.stroke.color, color(p.accent_text));
            assert_eq!(v.widgets.inactive.fg_stroke.color, color(p.text));
            assert_eq!(v.widgets.hovered.bg_stroke.color, color(p.accent));
        }
    }

    #[test]
    fn text_and_status_colors_stay_readable() {
        let luminance = |c: Color32| {
            let f = |v: u8| {
                let v = v as f32 / 255.0;
                if v <= 0.03928 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
        };
        let contrast = |a: Color32, b: Color32| {
            let (a, b) = (luminance(a) + 0.05, luminance(b) + 0.05);
            a.max(b) / a.min(b)
        };
        for &theme in ThemeId::ALL {
            let p = theme.palette();
            for c in [color(p.text), danger(&p), warning(&p), success(&p)] {
                assert!(contrast(c, color(p.surface)) >= 4.5, "{theme:?} {c:?}");
            }
        }
    }
}
