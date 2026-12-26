//! Language, theme, resource limits, behaviour, alarm sound and update settings.

use std::path::Path;

use chibi_companion::character::LoadedCharacter;
use chibi_companion::config::{ActionPace, PerformanceConfig, PerformancePreset, Settings};
use chibi_companion::i18n::{self, tr, trf, Lang, Language};
use chibi_companion::sound::{play_event_sound, AlarmSoundPreset, SoundEvent};
use chibi_companion::theme::ThemeId;
use chibi_companion::updater::{UpdateStatus, CURRENT_VERSION};
use eframe::egui::{self, RichText, Slider, Ui};

use crate::studio::theme_bridge::color;
use crate::studio::widgets::{card, chip, muted, primary, section, title};
use crate::studio::{Cx, Purpose};

const PRESETS: &[(PerformancePreset, &str, &str)] = &[
    (
        PerformancePreset::UltraEco,
        "Ultra Eco",
        "Menos memoria con sprites de hasta 192 px",
    ),
    (
        PerformancePreset::Eco,
        "Eco",
        "Bajo consumo para equipos modestos",
    ),
    (
        PerformancePreset::Optimized,
        "Optimizado",
        "Ahorra memoria y conserva las animaciones hasta 224 px",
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
    /// Alarm volume while its slider moves; saved once it is released.
    volume: Option<u8>,
}

impl Performance {
    pub fn new(settings: &Settings) -> Self {
        Self {
            draft: settings.performance.clone(),
            volume: None,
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
                tr("Ajustes"),
                tr("Los cambios se aplican también al chibi en ejecución"),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let dirty = self.draft != cx.settings.performance;
                ui.add_enabled_ui(dirty, |ui| {
                    if primary(ui, &p, tr("Guardar configuración")).clicked() {
                        let draft = self.draft.clone();
                        if cx.update_settings(|s| s.performance = draft) {
                            cx.toast(tr("Configuración guardada"));
                        }
                    }
                });
                if dirty && ui.button(tr("Descartar")).clicked() {
                    self.draft = cx.settings.performance.clone();
                }
            });
        });
        ui.add_space(10.0);

        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(940.0) - 8.0);
                card(&p).show(ui, |ui| language(ui, cx));
                card(&p).show(ui, |ui| theme_picker(ui, cx));
                card(&p).show(ui, |ui| action_pace(ui, cx));
                card(&p).show(ui, |ui| self.alarm(ui, cx));
                card(&p).show(ui, |ui| self.limits(ui, cx));
                card(&p).show(ui, |ui| updates(ui, cx));
            });
    }

    fn alarm(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let p = cx.palette();
        ui.set_width(ui.available_width());
        section(ui, tr("Sonido de alarmas"));
        let current = cx.settings.alarm_sound;
        let mut pick_file = false;
        ui.horizontal_wrapped(|ui| {
            for preset in AlarmSoundPreset::ALL {
                let selected = current == preset;
                if !chip(ui, &p, preset.display_name(), selected, false).clicked() || selected {
                    continue;
                }
                if preset == AlarmSoundPreset::Custom && cx.settings.custom_alarm_path.is_empty() {
                    pick_file = true;
                } else if cx.update_settings(|s| s.alarm_sound = preset) {
                    play_alarm(cx);
                }
            }
        });
        if current == AlarmSoundPreset::Custom {
            let path = Path::new(&cx.settings.custom_alarm_path);
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            muted(
                ui,
                &p,
                if path.is_file() {
                    trf("Archivo: {0}", &[&name])
                } else {
                    trf(
                        "No se encuentra «{0}»; mientras tanto sonará Campanita dulce",
                        &[&name],
                    )
                },
            );
        }
        ui.horizontal(|ui| {
            ui.label(tr("Volumen"));
            let mut volume = self.volume.unwrap_or(cx.settings.alarm_volume).min(100);
            let slider = ui.add(Slider::new(&mut volume, 0..=100).suffix(" %"));
            if slider.changed() {
                self.volume = Some(volume);
            }
            if !slider.dragged() {
                if let Some(volume) = self.volume.take() {
                    cx.update_settings(|s| s.alarm_volume = volume);
                }
            }
        });
        ui.horizontal(|ui| {
            let audible = current != AlarmSoundPreset::Silent && cx.settings.alarm_volume > 0;
            if ui
                .add_enabled(audible, egui::Button::new(tr("Probar sonido")))
                .clicked()
            {
                play_alarm(cx);
            }
            pick_file |= ui
                .add_enabled(!cx.is_busy(), egui::Button::new(tr("Elegir archivo…")))
                .clicked();
        });
        muted(
            ui,
            &p,
            tr("Suena al terminar el Pomodoro o el temporizador y con los avisos del calendario."),
        );
        if pick_file {
            let dialog = rfd::AsyncFileDialog::new()
                .set_title(tr("Elegir sonido de alarma"))
                .add_filter("Audio", &["wav", "mp3"]);
            cx.pick(Purpose::AlarmSound, dialog.pick_file());
        }
    }

    fn limits(&mut self, ui: &mut Ui, cx: &Cx) {
        let p = cx.palette();
        ui.set_width(ui.available_width());
        section(ui, tr("Rendimiento"));
        ui.horizontal_wrapped(|ui| {
            for &(preset, name, hint) in PRESETS {
                let selected = self.draft.preset == preset;
                if chip(ui, &p, tr(name), selected, false)
                    .on_hover_text(tr(hint))
                    .clicked()
                {
                    self.draft = self.draft.with_preset(preset);
                }
            }
        });
        let hint = PRESETS.iter().find(|x| x.0 == self.draft.preset);
        muted(ui, &p, tr(hint.map(|x| x.2).unwrap_or_default()));
        ui.add_space(4.0);

        let before = self.draft.clone();
        let d = &mut self.draft;
        egui::Grid::new("limits")
            .num_columns(2)
            .spacing([24.0, 10.0])
            .show(ui, |ui| {
                ui.label(tr("FPS en movimiento"));
                ui.add(Slider::new(&mut d.active_fps, 15..=120));
                ui.end_row();
                ui.label(tr("FPS en reposo"));
                ui.add(Slider::new(&mut d.idle_fps, 5..=60));
                ui.end_row();
                ui.label(tr("FPS durmiendo"));
                ui.add(Slider::new(&mut d.sleep_fps, 2..=30));
                ui.end_row();
                ui.label(tr("Resolución máxima de sprites"));
                ui.add(
                    Slider::new(&mut d.max_sprite_px, 128..=512)
                        .step_by(64.0)
                        .suffix(" px"),
                );
                ui.end_row();
                ui.label(tr("Sprites en memoria"));
                ui.add(Slider::new(&mut d.sprite_cache_slots, 1..=32));
                ui.end_row();
                ui.label(tr("Revisar actividad cada"));
                ui.add(
                    Slider::new(&mut d.activity_poll_ms, 500..=10_000)
                        .step_by(100.0)
                        .suffix(" ms"),
                );
                ui.end_row();
            });
        ui.checkbox(
            &mut d.particles_enabled,
            tr("Partículas (corazones, notas, destellos)"),
        );
        ui.checkbox(
            &mut d.animations_enabled,
            tr("Animaciones de varios cuadros"),
        );
        if *d != before && d.preset == before.preset {
            d.preset = PerformancePreset::Custom;
        }

        ui.separator();
        let now = estimate(d, cx.settings.size);
        let base = estimate(&PerformanceConfig::default(), cx.settings.size);
        ui.horizontal_wrapped(|ui| {
            for (label, value, delta) in [
                (
                    tr("RAM máxima de sprites"),
                    format!("{:.1} MiB", now.ram_mib),
                    percent(now.ram_mib, base.ram_mib),
                ),
                (
                    tr("Redibujos por segundo (media)"),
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
            tr("Estimación: 70 % del tiempo en reposo, 20 % en movimiento y 10 % durmiendo."),
        );
    }
}

pub fn alarm_picked(cx: &mut Cx, path: &Path) {
    let Some(path) = path.to_str().map(str::to_string) else {
        return cx.error(tr("El nombre de ese archivo tiene caracteres no válidos"));
    };
    let saved = cx.update_settings(|s| {
        s.alarm_sound = AlarmSoundPreset::Custom;
        s.custom_alarm_path = path;
    });
    if saved {
        play_alarm(cx);
    }
}

fn play_alarm(cx: &Cx) {
    let s = &cx.settings;
    play_event_sound(
        s.alarm_sound,
        &s.custom_alarm_path,
        s.alarm_volume,
        SoundEvent::TimerDone,
    );
}

fn action_pace(ui: &mut Ui, cx: &mut Cx) {
    let p = cx.palette();
    ui.set_width(ui.available_width());
    section(ui, tr("Ritmo de acciones"));
    ui.horizontal_wrapped(|ui| {
        for pace in ActionPace::ALL {
            let selected = cx.settings.action_pace == pace;
            if chip(ui, &p, pace.display_name(), selected, false).clicked() && !selected {
                cx.update_settings(|s| s.action_pace = pace);
            }
        }
    });
    muted(
        ui,
        &p,
        tr("Cuánto espera tu chibi entre una acción espontánea y la siguiente."),
    );
}

fn language(ui: &mut Ui, cx: &mut Cx) {
    let p = cx.palette();
    ui.set_width(ui.available_width());
    section(ui, tr("Idioma"));
    let current = cx.settings.language;
    ui.horizontal_wrapped(|ui| {
        for language in Language::ALL {
            let selected = current == language;
            if chip(ui, &p, language.display_name(), selected, false).clicked() && !selected {
                cx.update_settings(|s| s.language = language);
            }
        }
    });
    let no_font = current.resolve() == Lang::Ja && i18n::current() != Lang::Ja;
    muted(
        ui,
        &p,
        if no_font {
            tr("Falta una fuente japonesa: instala Noto Sans CJK y reinicia la app. Mientras tanto se usa inglés.")
        } else {
            tr("Se aplica al instante en Chibi Studio y en los menús del chibi.")
        },
    );
}

fn theme_picker(ui: &mut Ui, cx: &mut Cx) {
    let p = cx.palette();
    let mut theme = cx.settings.theme;
    ui.set_width(ui.available_width());
    section(ui, tr("Apariencia"));
    ui.horizontal(|ui| {
        for (dark, name, target) in [
            (true, tr("Modo oscuro"), ThemeId::Dark),
            (false, tr("Modo claro"), ThemeId::Light),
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
    section(ui, tr("Actualizaciones"));
    let mut enabled = cx.settings.auto_check_updates;
    let mut hours = cx.settings.update_check_hours.clamp(1, 168);
    let mut changed = ui
        .checkbox(&mut enabled, tr("Buscar actualizaciones automáticamente"))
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
            .add_enabled(idle, egui::Button::new(tr("Buscar actualizaciones ahora")))
            .clicked()
        {
            cx.updates.check_now();
        }
        if ui.button(tr("Ver novedades")).clicked() {
            cx.whats_new = true;
        }
        ui.label(match status {
            UpdateStatus::Unknown => trf("Versión instalada v{0}", &[&CURRENT_VERSION]),
            UpdateStatus::Checking => tr("Buscando…").to_string(),
            UpdateStatus::UpToDate => trf("Al día v{0}", &[&CURRENT_VERSION]),
            UpdateStatus::Available(info) => trf("Disponible {0}", &[&info.tag]),
            UpdateStatus::Failed => tr("No se pudo comprobar. Inténtalo más tarde.").to_string(),
        });
    });
}

fn every(hours: u32) -> String {
    match hours {
        1 => tr("Cada hora").to_string(),
        24 => tr("Cada día").to_string(),
        168 => tr("Cada semana").to_string(),
        h => trf("Cada {0} horas", &[&h]),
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
        0 => tr("Igual que Balanceado").to_string(),
        d if d < 0 => trf("{0} % menos que Balanceado", &[&-d]),
        d => trf("{0} % más que Balanceado", &[&d]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optimized_keeps_motion_and_bounds_memory() {
        let settings = PerformanceConfig::default();
        let optimized = settings.with_preset(PerformancePreset::Optimized);
        let ultra = settings.with_preset(PerformancePreset::UltraEco);
        assert!(optimized.animations_enabled && optimized.particles_enabled);
        assert_eq!(estimate(&optimized, 190).ram_mib, 0.95703125);
        assert_eq!(estimate(&ultra, 190).ram_mib, 0.5625);
    }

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
            volume: None,
        };
        view.sync(&base, &eco);
        assert_eq!(view.draft, eco);
        view.draft.idle_fps = 7;
        view.sync(&eco, &base);
        assert_eq!(view.draft.idle_fps, 7);
    }
}
