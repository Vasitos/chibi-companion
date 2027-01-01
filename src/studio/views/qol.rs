//! Dedicated Quality of Life view (outside Extensions):
//! Wellness & active breaks (water, 20-20-20 eye rest, stretches), Desktop Weather & AQI,
//! Calendar / important dates / birthday reminders, and Desktop Toys.

use std::sync::mpsc::{self, Receiver};

use chibi_companion::calendar::{days_in_month, validate_safe_https_url, CustomImportantDate};
use chibi_companion::i18n::tr;
use chibi_companion::weather::{self, WeatherSnapshot};
use eframe::egui::{self, RichText, Ui};

use crate::studio::theme_bridge::{success, warning};
use crate::studio::widgets::{badge, card, muted, section, text_field, title};
use crate::studio::Cx;

pub struct QualityOfLife {
    weather_checking: bool,
    weather_preview: Option<Result<WeatherSnapshot, String>>,
    weather_rx: Option<Receiver<Result<WeatherSnapshot, String>>>,
    weather_city_draft: String,
    weather_city_synced: bool,
    cal_url_input: String,
    cal_date_name: String,
    cal_date_day: String,
}

impl Default for QualityOfLife {
    fn default() -> Self {
        Self {
            weather_checking: false,
            weather_preview: None,
            weather_rx: None,
            weather_city_draft: String::new(),
            weather_city_synced: false,
            cal_url_input: String::new(),
            cal_date_name: String::new(),
            cal_date_day: String::new(),
        }
    }
}

impl QualityOfLife {
    pub fn flush(&mut self, cx: &mut Cx) {
        if self.weather_city_synced && self.weather_city_draft.trim() != cx.settings.weather.city {
            cx.update_settings(|s| s.weather.city = self.weather_city_draft.trim().to_owned());
        }
    }

    pub fn poll_bg(&mut self) {
        if let Some(rx) = &self.weather_rx {
            if let Ok(res) = rx.try_recv() {
                self.weather_checking = false;
                self.weather_preview = Some(res);
                self.weather_rx = None;
            }
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let p = cx.palette();
        if !self.weather_city_synced {
            self.weather_city_draft = cx.settings.weather.city.clone();
            self.weather_city_synced = true;
        }

        title(
            ui,
            &p,
            tr("Calidad de vida"),
            tr("Agua, descansos, estiramientos, clima, calendario y juguetes de escritorio"),
        );
        ui.add_space(10.0);

        egui::ScrollArea::vertical()
            .id_salt("qol_scroll")
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(940.0) - 8.0);
                card(&p).show(ui, |ui| self.wellness_card(ui, cx));
                ui.add_space(10.0);
                card(&p).show(ui, |ui| self.weather_card(ui, cx));
                ui.add_space(10.0);
                card(&p).show(ui, |ui| self.calendar_card(ui, cx));
                ui.add_space(10.0);
                card(&p).show(ui, |ui| self.toys_card(ui, cx));
            });
    }

    fn wellness_card(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let p = cx.palette();
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            section(ui, tr("Bienestar y pausas activas"));
            if cx.settings.wellness.enabled {
                badge(ui, tr("Activo"), success(&p));
            }
        });
        muted(
            ui,
            &p,
            tr("Tu chibi te recuerda tomar agua, descansar la vista (20-20-20) y estirarte sin interrumpir tus bloques de enfoque."),
        );
        ui.add_space(6.0);
        let mut w = cx.settings.wellness.clone();
        let mut changed = ui
            .checkbox(&mut w.enabled, tr("Activar recordatorios de bienestar"))
            .changed();
        if w.enabled {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(tr("Agua (min):"));
                changed |= ui
                    .add(egui::DragValue::new(&mut w.water_mins).range(0..=180))
                    .changed();
                ui.add_space(8.0);
                ui.label(tr("Vista 20-20-20 (min):"));
                changed |= ui
                    .add(egui::DragValue::new(&mut w.eye_rest_mins).range(0..=180))
                    .changed();
                ui.add_space(8.0);
                ui.label(tr("Estiramiento (min):"));
                changed |= ui
                    .add(egui::DragValue::new(&mut w.stretch_mins).range(0..=240))
                    .changed();
            });
            changed |= ui
                .checkbox(&mut w.play_sound, tr("Reproducir aviso suave"))
                .changed();
        }
        if changed {
            cx.update_settings(|s| s.wellness = w.clone());
        }
    }

    fn weather_card(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let p = cx.palette();
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            section(ui, tr("Clima y calidad del aire"));
            if cx.settings.weather.enabled {
                badge(ui, tr("Activo"), success(&p));
            }
        });
        muted(
            ui,
            &p,
            tr("Consulta clima y contaminación cada 30 min (Open-Meteo, gratis y sin API key). Avisa si hay mucho sol, lluvia o mala calidad del aire."),
        );
        ui.add_space(6.0);
        let mut wc = cx.settings.weather.clone();
        let mut changed = ui
            .checkbox(&mut wc.enabled, tr("Activar clima en el escritorio"))
            .changed();
        if wc.enabled {
            ui.add_space(4.0);
            let city = text_field(
                ui,
                &p,
                tr("Ciudad (vacío = ubicación aproximada)"),
                &mut self.weather_city_draft,
            );
            if city.lost_focus() && self.weather_city_draft.trim() != wc.city {
                wc.city = self.weather_city_draft.trim().to_owned();
                changed = true;
            }
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        !self.weather_checking,
                        egui::Button::new(tr("Consultar ahora")),
                    )
                    .clicked()
                {
                    let city = self.weather_city_draft.trim().to_string();
                    let ctx = ui.ctx().clone();
                    let (tx, rx) = mpsc::channel();
                    self.weather_rx = Some(rx);
                    self.weather_checking = true;
                    std::thread::spawn(move || {
                        let res = weather::fetch_weather_snapshot(&city);
                        let _ = tx.send(res);
                        ctx.request_repaint();
                    });
                }
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                changed |= ui.checkbox(&mut wc.alert_sun, tr("Avisar sol / UV alto")).changed();
                changed |= ui.checkbox(&mut wc.alert_rain, tr("Avisar lluvia")).changed();
                changed |= ui
                    .checkbox(&mut wc.alert_pollution, tr("Avisar contaminación (AQI)"))
                    .changed();
                changed |= ui
                    .checkbox(&mut wc.particles_enabled, tr("Partículas de clima"))
                    .changed();
            });

            if let Some(ref preview) = self.weather_preview {
                ui.add_space(6.0);
                match preview {
                    Ok(snap) => {
                        let aqi_text = snap
                            .us_aqi
                            .map(|a| format!("AQI {a}"))
                            .unwrap_or_else(|| "AQI —".to_string());
                        ui.label(
                            RichText::new(format!(
                                "{} · {:.0}°C · {} · UV {:.0} · {}",
                                snap.city_label,
                                snap.temp_c,
                                snap.kind.label(),
                                snap.uv_index,
                                aqi_text
                            ))
                            .strong(),
                        );
                        if let Some((_, msg)) = weather::weather_advisory(snap, &wc) {
                            ui.label(RichText::new(msg).small().color(warning(&p)));
                        }
                    }
                    Err(err) => {
                        muted(ui, &p, err);
                    }
                }
            }
        }
        if changed {
            cx.update_settings(|s| s.weather = wc.clone());
        }
    }

    fn calendar_card(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let p = cx.palette();
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            section(ui, tr("Calendario y fechas importantes"));
            if cx.settings.calendar_enabled {
                badge(ui, tr("Activo"), success(&p));
            }
        });
        let mut enabled = cx.settings.calendar_enabled;
        if ui
            .checkbox(&mut enabled, tr("Recordatorios activos"))
            .changed()
        {
            cx.update_settings(|s| s.calendar_enabled = enabled);
        }
        muted(
            ui,
            &p,
            tr("Vincula enlaces .ics de Google Calendar, Outlook o iCloud, o agrega fechas personales."),
        );
        ui.add_space(4.0);

        let mut remove_url_idx: Option<usize> = None;
        for (i, url) in cx.settings.calendar_ics_urls.iter().enumerate() {
            ui.horizontal(|ui| {
                let short: String = url.chars().take(52).collect();
                muted(ui, &p, format!("• {short}…"));
                if ui.small_button(tr("Quitar")).clicked() {
                    remove_url_idx = Some(i);
                }
            });
        }
        if let Some(i) = remove_url_idx {
            cx.update_settings(|s| {
                if i < s.calendar_ics_urls.len() {
                    s.calendar_ics_urls.remove(i);
                }
            });
        }

        text_field(ui, &p, tr("Enlace .ics (HTTPS)"), &mut self.cal_url_input);
        ui.horizontal_wrapped(|ui| {
            let can_add = !self.cal_url_input.trim().is_empty();
            if ui
                .add_enabled(can_add, egui::Button::new(tr("Agregar calendario")))
                .clicked()
            {
                match validate_safe_https_url(&self.cal_url_input) {
                    Ok(url) => {
                        self.cal_url_input.clear();
                        cx.update_settings(|s| {
                            if !s.calendar_ics_urls.contains(&url) {
                                s.calendar_ics_urls.push(url);
                            }
                            s.calendar_enabled = true;
                        });
                        cx.toast(tr("Calendario vinculado"));
                    }
                    Err(e) => cx.error(e),
                }
            }
            ui.hyperlink_to(
                tr("Abrir Google Calendar"),
                "https://calendar.google.com/calendar/u/0/r/settings",
            );
        });

        ui.add_space(6.0);
        let mut remove_date_idx: Option<usize> = None;
        for (i, d) in cx.settings.calendar_custom_dates.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(format!("{} · {}", d.date, d.title));
                if ui.small_button(tr("Quitar")).clicked() {
                    remove_date_idx = Some(i);
                }
            });
        }
        if let Some(i) = remove_date_idx {
            cx.update_settings(|s| {
                if i < s.calendar_custom_dates.len() {
                    s.calendar_custom_dates.remove(i);
                }
            });
        }

        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.cal_date_name)
                    .hint_text(tr("Evento (ej. Cumpleaños)"))
                    .desired_width(180.0),
            );
            ui.add(
                egui::TextEdit::singleline(&mut self.cal_date_day)
                    .hint_text("DD/MM")
                    .desired_width(72.0),
            );
            if ui.button(tr("Agregar fecha")).clicked() {
                let name = self.cal_date_name.trim().to_string();
                let parts: Vec<u32> = self
                    .cal_date_day
                    .trim()
                    .split(['/', '-'])
                    .filter_map(|s| s.trim().parse::<u32>().ok())
                    .collect();
                if !name.is_empty()
                    && parts.len() == 2
                    && (1..=31).contains(&parts[0])
                    && (1..=12).contains(&parts[1])
                {
                    let (day, month) = (parts[0], parts[1]);
                    self.cal_date_name.clear();
                    self.cal_date_day.clear();
                    cx.update_settings(|s| {
                        s.calendar_custom_dates.push(CustomImportantDate {
                            date: format!("{month:02}-{day:02}"),
                            title: name,
                            yearly: true,
                        });
                        s.calendar_enabled = true;
                    });
                    cx.toast(tr("Fecha importante guardada"));
                } else {
                    cx.error(tr("Usa un nombre y fecha válida en formato DD/MM"));
                }
            }
        });

        ui.add_space(8.0);
        ui.separator();
        let mut birthday = cx.settings.birthday;
        let mut has_birthday = birthday.is_some();
        ui.horizontal_wrapped(|ui| {
            if ui
                .checkbox(&mut has_birthday, tr("Celebrar mi cumpleaños"))
                .changed()
            {
                birthday = has_birthday.then_some((1, 1));
            }
            if let Some((month, day)) = &mut birthday {
                ui.label(tr("Día:"));
                let last_day = days_in_month(2024, *month);
                ui.add(egui::DragValue::new(day).range(1..=last_day));
                ui.label(tr("Mes:"));
                if ui.add(egui::DragValue::new(month).range(1..=12)).changed() {
                    *day = (*day).min(days_in_month(2024, *month));
                }
            }
        });
        muted(
            ui,
            &p,
            tr("La fecha se guarda únicamente en tu PC."),
        );
        if birthday != cx.settings.birthday {
            cx.update_settings(|s| s.birthday = birthday);
        }
    }

    fn toys_card(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let p = cx.palette();
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            section(ui, tr("Mini-interacciones y juguetes"));
            if cx.settings.toys_enabled {
                badge(ui, tr("Activo"), success(&p));
            }
        });
        muted(
            ui,
            &p,
            tr("Lanza una pelotita, una galleta, un ovillo o una regadera desde el menú clic derecho de tu chibi (Juguetes y juegos) para que corra a atraparlos."),
        );
        ui.add_space(6.0);
        let mut toys = cx.settings.toys_enabled;
        if ui
            .checkbox(&mut toys, tr("Permitir juguetes en el escritorio"))
            .changed()
        {
            cx.update_settings(|s| s.toys_enabled = toys);
        }
    }
}
