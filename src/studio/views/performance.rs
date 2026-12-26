//! Theme, resource limits and update settings.

use chibi_companion::character::LoadedCharacter;
use chibi_companion::config::{PerformanceConfig, PerformancePreset, Settings};
use chibi_companion::theme::ThemeId;
use chibi_companion::updater::{UpdateStatus, CURRENT_VERSION};
use eframe::egui::{self, RichText, Slider, Ui};

use crate::studio::theme_bridge::color;
use crate::studio::widgets::{card, chip, muted, primary, section, title};
use crate::studio::Cx;

const PRESETS: &[(PerformancePreset, &str, &str)] = &[
    (
        PerformancePreset::Eco,
        "Eco",
        "Mínimo consumo para equipos modestos",
    ),
    (
        PerformancePreset::Balanced,
        "Balanceado",
        "Recomendado para la mayoría",
    ),
    (
        PerformancePreset::Smooth,
        "Fluido",
        "Más cuadros y más caché",
    ),
    (
        PerformancePreset::Custom,
        "Personalizado",
        "Ajusta cada valor a tu gusto",
    ),
];

pub struct Performance {
    draft: PerformanceConfig,
}

impl Performance {
    pub fn new(settings: &Settings) -> Self {
        Self {
            draft: settings.performance.clone(),
        }
    }

    /// Follows changes made elsewhere (tray menu) unless there are unsaved edits.
    pub fn sync(&mut self, before: &PerformanceConfig, after: &PerformanceConfig) {
        if self.draft == *before {
            self.draft = after.clone();
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let p = cx.palette();
        ui.horizontal(|ui| {
            title(
                ui,
                &p,
                "Rendimiento y apariencia",
                "Los cambios se aplican también al chibi en ejecución",
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let dirty = self.draft != cx.settings.performance;
                ui.add_enabled_ui(dirty, |ui| {
                    if primary(ui, &p, "Guardar configuración").clicked() {
                        let draft = self.draft.clone();
                        if cx.update_settings(|s| s.performance = draft) {
                            cx.toast("Configuración guardada");
                        }
                    }
                });
                if dirty && ui.button("Descartar").clicked() {
                    self.draft = cx.settings.performance.clone();
                }
            });
        });
        ui.add_space(10.0);

        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(940.0) - 8.0);
                card(&p).show(ui, |ui| theme_picker(ui, cx));
                card(&p).show(ui, |ui| self.limits(ui, cx));
                card(&p).show(ui, |ui| updates(ui, cx));
            });
    }

    fn limits(&mut self, ui: &mut Ui, cx: &Cx) {
        let p = cx.palette();
        ui.set_width(ui.available_width());
        section(ui, "Rendimiento");
        ui.horizontal_wrapped(|ui| {
            for &(preset, name, hint) in PRESETS {
                let selected = self.draft.preset == preset;
                if chip(ui, &p, name, selected, false)
                    .on_hover_text(hint)
                    .clicked()
                {
                    self.draft = self.draft.with_preset(preset);
                }
            }
        });
        let hint = PRESETS.iter().find(|x| x.0 == self.draft.preset);
        muted(ui, &p, hint.map(|x| x.2).unwrap_or_default());
        ui.add_space(4.0);

        let before = self.draft.clone();
        let d = &mut self.draft;
        egui::Grid::new("limits")
            .num_columns(2)
            .spacing([24.0, 10.0])
            .show(ui, |ui| {
                ui.label("FPS en movimiento");
                ui.add(Slider::new(&mut d.active_fps, 15..=120));
                ui.end_row();
                ui.label("FPS en reposo");
                ui.add(Slider::new(&mut d.idle_fps, 5..=60));
                ui.end_row();
                ui.label("FPS durmiendo");
                ui.add(Slider::new(&mut d.sleep_fps, 2..=30));
                ui.end_row();
                ui.label("Resolución máxima de sprites");
                ui.add(
                    Slider::new(&mut d.max_sprite_px, 128..=512)
                        .step_by(64.0)
                        .suffix(" px"),
                );
                ui.end_row();
                ui.label("Sprites en memoria");
                ui.add(Slider::new(&mut d.sprite_cache_slots, 1..=32));
                ui.end_row();
                ui.label("Revisar actividad cada");
                ui.add(
                    Slider::new(&mut d.activity_poll_ms, 500..=10_000)
                        .step_by(100.0)
                        .suffix(" ms"),
                );
                ui.end_row();
            });
        ui.checkbox(
            &mut d.particles_enabled,
            "Partículas (corazones, notas, destellos)",
        );
        ui.checkbox(&mut d.animations_enabled, "Animaciones de varios cuadros");
        if *d != before && d.preset == before.preset {
            d.preset = PerformancePreset::Custom;
        }

        ui.separator();
        let now = estimate(d, cx.settings.size);
        let base = estimate(&PerformanceConfig::default(), cx.settings.size);
        ui.horizontal_wrapped(|ui| {
            for (label, value, delta) in [
                (
                    "RAM máxima de sprites",
                    format!("{:.1} MiB", now.ram_mib),
                    percent(now.ram_mib, base.ram_mib),
                ),
                (
                    "Redibujos por segundo (media)",
                    format!("{:.0}", now.average_fps),
                    percent(now.average_fps, base.average_fps),
                ),
            ] {
                ui.vertical(|ui| {
                    ui.set_width(270.0);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    muted(ui, &p, label);
                    ui.label(RichText::new(value).size(20.0).color(color(p.accent)));
                    muted(ui, &p, delta);
                });
            }
        });
        muted(
            ui,
            &p,
            "Estimación: 70 % del tiempo en reposo, 20 % en movimiento y 10 % durmiendo.",
        );
    }
}

fn theme_picker(ui: &mut Ui, cx: &mut Cx) {
    let p = cx.palette();
    let mut theme = cx.settings.theme;
    ui.set_width(ui.available_width());
    section(ui, "Apariencia");
    ui.horizontal(|ui| {
        for (dark, name, target) in [
            (true, "Modo oscuro", ThemeId::Dark),
            (false, "Modo claro", ThemeId::Light),
        ] {
            let selected = p.is_dark == dark;
            if chip(ui, &p, name, selected, false).clicked() && !selected {
                theme = target;
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        for &id in ThemeId::ALL {
            if swatch(ui, id, id == cx.settings.theme).clicked() {
                theme = id;
            }
        }
    });
    if theme != cx.settings.theme {
        cx.update_settings(|s| s.theme = theme);
    }
}

fn swatch(ui: &mut Ui, id: ThemeId, selected: bool) -> egui::Response {
    let q = id.palette();
    let (rect, response) = ui.allocate_exact_size(egui::vec2(134.0, 84.0), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::RadioButton,
            true,
            selected,
            id.display_name(),
        )
    });
    let highlight = selected || response.hovered() || response.has_focus();
    let stroke = egui::Stroke::new(
        if selected { 2.5_f32 } else { 1.0 },
        color(if highlight { q.accent } else { q.border }),
    );
    let painter = ui.painter();
    painter.rect(rect, 12, color(q.bg), stroke, egui::StrokeKind::Inside);
    for (i, c) in [q.surface, q.hover, q.accent].into_iter().enumerate() {
        let center = rect.left_top() + egui::vec2(24.0 + 26.0 * i as f32, 26.0);
        painter.circle(
            center,
            10.0,
            color(c),
            egui::Stroke::new(1.0_f32, color(q.border)),
        );
    }
    // "Sakura (Rosa pastel)" -> name on top, description below.
    let (name, detail) = id
        .display_name()
        .split_once(" (")
        .unwrap_or((id.display_name(), ""));
    for (text, y, size, c) in [
        (name, 50.0, 13.5, q.text),
        (detail.trim_end_matches(')'), 67.0, 11.0, q.text_muted),
    ] {
        painter.text(
            rect.left_top() + egui::vec2(14.0, y),
            egui::Align2::LEFT_CENTER,
            text,
            egui::FontId::proportional(size),
            color(c),
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn updates(ui: &mut Ui, cx: &mut Cx) {
    ui.set_width(ui.available_width());
    section(ui, "Actualizaciones");
    let mut enabled = cx.settings.auto_check_updates;
    let mut hours = cx.settings.update_check_hours.clamp(1, 168);
    let mut changed = ui
        .checkbox(&mut enabled, "Buscar actualizaciones automáticamente")
        .changed();
    ui.add_enabled_ui(enabled, |ui| {
        egui::ComboBox::from_id_salt("update_hours")
            .selected_text(every(hours))
            .show_ui(ui, |ui| {
                for option in [1, 3, 6, 12, 24, 72, 168] {
                    changed |= ui
                        .selectable_value(&mut hours, option, every(option))
                        .changed();
                }
            });
    });
    if changed {
        cx.update_settings(|s| {
            s.auto_check_updates = enabled;
            s.update_check_hours = hours;
        });
    }
    ui.horizontal_wrapped(|ui| {
        let status = cx.updates.status();
        let idle = status != UpdateStatus::Checking;
        if ui
            .add_enabled(idle, egui::Button::new("Buscar actualizaciones ahora"))
            .clicked()
        {
            cx.updates.check_now();
        }
        ui.label(match status {
            UpdateStatus::Unknown => format!("Versión instalada v{CURRENT_VERSION}"),
            UpdateStatus::Checking => "Buscando…".to_string(),
            UpdateStatus::UpToDate => format!("Al día v{CURRENT_VERSION}"),
            UpdateStatus::Available(info) => format!("Disponible {}", info.tag),
            UpdateStatus::Failed => "No se pudo comprobar. Inténtalo más tarde.".to_string(),
        });
    });
}

fn every(hours: u32) -> String {
    match hours {
        1 => "Cada hora".to_string(),
        24 => "Cada día".to_string(),
        168 => "Cada semana".to_string(),
        h => format!("Cada {h} horas"),
    }
}

struct Estimate {
    ram_mib: f32,
    average_fps: f32,
}

fn estimate(perf: &PerformanceConfig, display_size: i32) -> Estimate {
    let px = LoadedCharacter::target_decode_px(display_size).min(perf.sprite_px_cap()) as f32;
    // The idle sprite always stays loaded on top of the cache slots.
    let sprites = (perf.cache_slots() + 1) as f32;
    Estimate {
        ram_mib: sprites * px * px * 4.0 / (1024.0 * 1024.0),
        average_fps: perf.idle_fps as f32 * 0.7
            + perf.active_fps as f32 * 0.2
            + perf.sleep_fps as f32 * 0.1,
    }
}

fn percent(value: f32, base: f32) -> String {
    let delta = ((value / base - 1.0) * 100.0).round() as i32;
    match delta {
        0 => "Igual que Balanceado".to_string(),
        d if d < 0 => format!("{} % menos que Balanceado", -d),
        d => format!("{d} % más que Balanceado"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eco_is_estimated_cheaper_than_balanced() {
        let base = PerformanceConfig::default();
        let eco = base.with_preset(PerformancePreset::Eco);
        let (a, b) = (estimate(&eco, 360), estimate(&base, 360));
        assert_eq!(b.ram_mib, 9.0);
        assert_eq!(a.ram_mib, 1.25);
        assert!(a.average_fps < b.average_fps);
        assert_eq!(percent(a.ram_mib, b.ram_mib), "86 % menos que Balanceado");
        assert_eq!(percent(1.0, 1.0), "Igual que Balanceado");
    }

    #[test]
    fn tray_changes_do_not_discard_unsaved_edits() {
        let base = PerformanceConfig::default();
        let eco = base.with_preset(PerformancePreset::Eco);
        let mut view = Performance {
            draft: base.clone(),
        };
        view.sync(&base, &eco);
        assert_eq!(view.draft, eco);
        view.draft.idle_fps = 7;
        view.sync(&eco, &base);
        assert_eq!(view.draft.idle_fps, 7);
    }
}
