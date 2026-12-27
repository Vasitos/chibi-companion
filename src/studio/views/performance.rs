//! Language, theme, resource limits, behaviour, alarm sound and update settings.

use std::path::Path;

use chibi_companion::calendar::{validate_safe_https_url, CustomImportantDate};
use chibi_companion::character::LoadedCharacter;
use chibi_companion::config::{ActionPace, PerformanceConfig, PerformancePreset, Settings};
use chibi_companion::i18n::{self, tr, trf, Lang, Language};
use chibi_companion::llm::{self, LlmConfig, UserMemory, LLM_PRESETS};
use chibi_companion::process::usage::{Monitor, Usage};
use chibi_companion::sound::{play_event_sound, AlarmSoundPreset, SoundEvent};
use chibi_companion::theme::ThemeId;
use chibi_companion::updater::{UpdateStatus, CURRENT_VERSION};
use eframe::egui::{self, RichText, Slider, Ui};

use crate::studio::theme_bridge::{color, success, warning};
use crate::studio::widgets::{badge, card, chip, muted, primary, section, text_field, title};
use crate::studio::{Cx, Event, Purpose};

const PRESETS: &[(PerformancePreset, &str, &str)] = &[
    (
        PerformancePreset::UltraEco,
        "Ultra Eco",
        "Máximo ahorro de RAM con sprites de 192 px y 3 poses extra. Usa los mismos efectos que Eco.",
    ),
    (
        PerformancePreset::Eco,
        "Eco",
        "Reduce el consumo a 30 FPS y 256 px. Desactiva partículas y animaciones de varios cuadros.",
    ),
    (
        PerformancePreset::Optimized,
        "Optimizado",
        "Ahorra RAM con sprites de hasta 224 px. Mantiene 60 FPS, animaciones y partículas.",
    ),
    (
        PerformancePreset::Balanced,
        "Balanceado",
        "Para el uso diario. Hasta 512 px, 60 FPS en movimiento y 20 en reposo.",
    ),
    (
        PerformancePreset::Smooth,
        "Fluido",
        "Sube a 30 FPS en reposo y guarda 12 poses extra. Puede usar más CPU y RAM.",
    ),
    (
        PerformancePreset::Custom,
        "Personalizado",
        "Parte del modo elegido. Ajusta abajo los FPS, la resolución, la caché y los efectos por separado.",
    ),
];

pub struct Performance {
    draft: PerformanceConfig,
    /// Alarm volume while its slider moves; saved once it is released.
    volume: Option<u8>,
    monitor: Monitor,
    paused: bool,
    /// Inline calendar form drafts (moved cleanly from right-click menu into Studio).
    cal_url_input: String,
    cal_date_name: String,
    cal_date_day: String,
    /// Optional LLM configuration draft.
    llm_draft: LlmConfig,
    llm_show_key: bool,
    llm_status: Option<(bool, String)>,
    llm_models: Vec<String>,
    llm_model_filter: String,
}

impl Performance {
    pub fn new(settings: &Settings) -> Self {
        Self {
            draft: settings.performance.clone(),
            volume: None,
            monitor: Monitor::default(),
            paused: false,
            cal_url_input: String::new(),
            cal_date_name: String::new(),
            cal_date_day: String::new(),
            llm_draft: settings.llm.clone(),
            llm_show_key: false,
            llm_status: None,
            llm_models: Vec::new(),
            llm_model_filter: String::new(),
        }
    }

    pub fn apply_llm_probe(&mut self, res: llm::LlmProbeResult, cx: &mut Cx) {
        if !res.models.is_empty() {
            if (self.llm_draft.model.trim().is_empty()
                || self.llm_draft.model.trim() == "local-model")
                && !res.models.is_empty()
            {
                self.llm_draft.model = res.models[0].clone();
            }
            self.llm_models = res.models;
        }
        self.llm_status = Some((res.connected, res.status_text.clone()));
        if res.connected {
            cx.toast(res.status_text);
        } else {
            cx.error(res.status_text);
        }
    }

    /// Follows changes made elsewhere (tray menu) unless there are unsaved edits.
    pub fn sync(&mut self, before: &PerformanceConfig, after: &PerformanceConfig) {
        if self.draft == *before {
            self.draft = after.clone();
        }
    }

    pub fn has_unsaved_changes(&self, saved: &PerformanceConfig) -> bool {
        self.draft != *saved || self.volume.is_some()
    }

    pub fn save(&mut self, cx: &mut Cx) -> bool {
        let saved = cx.update_settings(|s| {
            s.performance = self.draft.clone();
            if let Some(volume) = self.volume {
                s.alarm_volume = volume;
            }
        });
        if saved {
            self.volume = None;
            cx.toast(tr("Configuración guardada"));
        }
        saved
    }

    pub fn discard(&mut self, settings: &Settings) {
        self.draft = settings.performance.clone();
        self.volume = None;
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let p = cx.palette();
        ui.horizontal(|ui| {
            title(
                ui,
                &p,
                tr("Rendimiento"),
                &trf(
                    "Modo guardado: {0}",
                    &[&preset_name(cx.settings.performance.preset)],
                ),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let dirty = self.draft != cx.settings.performance;
                ui.add_enabled_ui(dirty, |ui| {
                    if primary(ui, &p, tr("Guardar configuración")).clicked() {
                        self.save(cx);
                    }
                });
                if dirty && ui.button(tr("Descartar")).clicked() {
                    self.discard(&cx.settings);
                }
            });
        });
        ui.add_space(10.0);

        if ui.input(|i| i.viewport().minimized == Some(true)) {
            self.stop_monitoring();
            return;
        }
        if !self.paused {
            ui.ctx().request_repaint_after(self.monitor.refresh());
        }
        egui::ScrollArea::vertical()
            .id_salt("performance_scroll")
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(940.0) - 8.0);
                card(&p).show(ui, |ui| self.resources(ui, cx));
                ui.add_space(8.0);
                card(&p).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let mut enabled = cx.settings.release_studio_on_minimize;
                    if ui.checkbox(&mut enabled, tr("Liberar memoria al minimizar")).changed() {
                        cx.update_settings(|s| s.release_studio_on_minimize = enabled);
                    }
                    muted(ui, &p, tr("Al minimizar, Studio se cierra y libera su RAM. Tu chibi sigue activo. Puedes volver a la misma sección desde la bandeja o el menú del chibi. Si hay cambios pendientes, Studio te preguntará si quieres guardarlos."));
                    ui.label(tr("Con esta opción activa, volver a abrir Studio puede tardar un poco más de lo normal."));
                    muted(ui, &p, tr("Si tu escritorio no detecta la minimización, usa «Minimizar Studio» en el menú lateral."));
                });
                ui.add_space(8.0);
                card(&p).show(ui, |ui| self.modes(ui, cx));
                ui.add_space(8.0);
                card(&p).show(ui, |ui| self.limits(ui, cx));
            });
    }

    pub fn stop_monitoring(&mut self) {
        self.monitor = Monitor::default();
        self.paused = false;
    }

    fn resources(&mut self, ui: &mut Ui, cx: &Cx) {
        let p = cx.palette();
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            section(ui, tr("Consumo de recursos"));
            muted(
                ui,
                &p,
                if self.paused {
                    tr("En pausa")
                } else {
                    tr("Cada 2 segundos")
                },
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button(if self.paused {
                        tr("Reanudar")
                    } else {
                        tr("Pausar")
                    })
                    .clicked()
                {
                    self.paused = !self.paused;
                    if !self.paused {
                        self.monitor = Monitor::default();
                        ui.ctx().request_repaint();
                    }
                }
            });
        });
        ui.add_space(6.0);
        let studio = self.monitor.studio;
        let pets = self.monitor.companions;
        let total = pets.map_or(studio, |pet| studio.total(pet));
        let width = ui.available_width();
        egui::Grid::new("resource_usage")
            .min_col_width((width - 32.0) / 3.0)
            .min_row_height(21.0)
            .spacing([12.0, 5.0])
            .show(ui, |ui| {
                ui.label("");
                muted(ui, &p, tr("RAM residente"));
                muted(ui, &p, tr("CPU"));
                ui.end_row();
                for (name, usage, highlight) in [
                    (tr("Mascota"), pets, false),
                    ("Chibi Studio", Some(studio), false),
                    (tr("Total de la app"), Some(total), true),
                ] {
                    let (ram, cpu) = display_usage(usage);
                    for text in [name.to_owned(), ram, cpu] {
                        let label = RichText::new(text);
                        ui.label(if highlight {
                            label.strong().color(color(p.accent))
                        } else {
                            label
                        });
                    }
                    ui.end_row();
                }
            });
        ui.add_space(5.0);
        muted(ui, &p, tr("CPU sobre la capacidad disponible. La suma de RAM residente puede contar memoria compartida dos veces."));
    }

    fn modes(&mut self, ui: &mut Ui, cx: &Cx) {
        let p = cx.palette();
        ui.set_width(ui.available_width());
        section(ui, tr("Modos de rendimiento"));
        ui.add_space(5.0);
        for &(preset, name, hint) in PRESETS {
            let selected = self.draft.preset == preset;
            ui.horizontal(|ui| {
                let button = ui
                    .allocate_ui(egui::vec2(126.0, 26.0), |ui| {
                        ui.set_min_width(126.0);
                        chip(ui, &p, tr(name), selected, false)
                    })
                    .inner;
                let explanation = ui.add(
                    egui::Label::new(RichText::new(tr(hint)).color(color(if selected {
                        p.text
                    } else {
                        p.text_muted
                    })))
                    .wrap()
                    .sense(egui::Sense::click()),
                );
                if button.clicked() || explanation.clicked() {
                    self.draft = self.draft.with_preset(preset);
                }
            });
            ui.add_space(4.0);
        }
        muted(ui, &p, tr("Guarda para aplicar el modo a tu chibi."));
    }

    pub fn settings_ui(&mut self, ui: &mut Ui, cx: &mut Cx) -> bool {
        let p = cx.palette();
        title(
            ui,
            &p,
            tr("Ajustes"),
            tr("Los cambios se aplican también al chibi en ejecución"),
        );
        let open = ui.link(tr("Ver consumo y modos de rendimiento")).clicked();
        ui.add_space(10.0);
        egui::ScrollArea::vertical()
            .id_salt("settings_scroll")
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(940.0) - 8.0);
                card(&p).show(ui, |ui| language(ui, cx));
                card(&p).show(ui, |ui| autostart_card(ui, cx));
                card(&p).show(ui, |ui| behavior_and_window_card(ui, cx));
                card(&p).show(ui, |ui| theme_picker(ui, cx));
                card(&p).show(ui, |ui| action_pace(ui, cx));
                card(&p).show(ui, |ui| self.llm_card(ui, cx));
                card(&p).show(ui, |ui| self.calendar_card(ui, cx));
                card(&p).show(ui, |ui| shortcuts_card(ui, cx));
                card(&p).show(ui, |ui| self.alarm(ui, cx));
                card(&p).show(ui, |ui| updates(ui, cx));
            });
        open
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
        let mut voice = cx.settings.character_voice;
        if ui
            .checkbox(&mut voice, tr("Voz del personaje"))
            .on_hover_text(tr("Algunos personajes hacen sus propios sonidos al hablar. Usa el volumen de las alarmas."))
            .changed()
        {
            cx.update_settings(|s| s.character_voice = voice);
        }
        if pick_file {
            let dialog = rfd::AsyncFileDialog::new()
                .set_title(tr("Elegir sonido de alarma"))
                .add_filter("Audio", &["wav", "mp3"]);
            cx.pick(Purpose::AlarmSound, dialog.pick_file());
        }
    }

    fn llm_card(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let p = cx.palette();
        ui.set_width(ui.available_width());
        section(ui, tr("IA y diálogos dinámicos (LLM opcional)"));
        muted(
            ui,
            &p,
            tr("Conecta un modelo local (Ollama, LM Studio) o una API externa para diálogos naturales y personalizados. Si está apagado, usa solo las frases clásicas sin tráfico de red."),
        );
        ui.add_space(4.0);

        let mut enabled = cx.settings.llm.enabled;
        if ui
            .checkbox(&mut enabled, tr("Activar modelo IA (LLM)"))
            .changed()
        {
            self.llm_draft.enabled = enabled;
            cx.update_settings(|s| s.llm.enabled = enabled);
        }

        ui.add_enabled_ui(enabled, |ui| {
            ui.add_space(4.0);
            muted(ui, &p, tr("Plantillas rápidas:"));
            let mut trigger_probe = false;
            ui.horizontal_wrapped(|ui| {
                for preset in LLM_PRESETS {
                    let selected = self.llm_draft.endpoint_url.trim() == preset.endpoint_url;
                    if chip(ui, &p, preset.label, selected, false).clicked() {
                        self.llm_draft.endpoint_url = preset.endpoint_url.to_string();
                        self.llm_draft.model = preset.default_model.to_string();
                        self.llm_models.clear();
                        self.llm_model_filter.clear();
                        self.llm_status = None;
                        trigger_probe = true;
                    }
                }
            });

            if let Some((ok, msg)) = &self.llm_status {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if *ok {
                        badge(ui, tr("Conectado"), success(&p));
                    } else {
                        badge(ui, tr("Error de conexión"), warning(&p));
                    }
                    ui.add(
                        egui::Label::new(
                            RichText::new(msg)
                                .small()
                                .color(if *ok { success(&p) } else { warning(&p) }),
                        )
                        .wrap(),
                    );
                });
            }

            ui.add_space(4.0);
            text_field(
                ui,
                &p,
                tr("URL de API (OpenAI-compatible, local o HTTPS)"),
                &mut self.llm_draft.endpoint_url,
            );
            text_field(
                ui,
                &p,
                tr("Modelo (puedes escribir uno o elegir de la lista)"),
                &mut self.llm_draft.model,
            );

            ui.horizontal_wrapped(|ui| {
                if !self.llm_models.is_empty() {
                    let combo_label = trf("Modelos disponibles ({0})", &[&self.llm_models.len()]);
                    egui::ComboBox::from_id_salt("llm_model_picker")
                        .selected_text(&combo_label)
                        .width(260.0)
                        .show_ui(ui, |ui| {
                            if self.llm_models.len() > 12 {
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.llm_model_filter)
                                        .hint_text(tr("Filtrar modelo…")),
                                );
                            }
                            let needle = self.llm_model_filter.trim().to_lowercase();
                            for m in &self.llm_models {
                                if !needle.is_empty() && !m.to_lowercase().contains(&needle) {
                                    continue;
                                }
                                let is_sel = self.llm_draft.model.trim() == m;
                                if ui.selectable_label(is_sel, m).clicked() {
                                    self.llm_draft.model = m.clone();
                                }
                            }
                        });
                }
                if ui
                    .add_enabled(!cx.is_busy(), egui::Button::new(tr("Cargar modelos")))
                    .clicked()
                {
                    trigger_probe = true;
                }
            });

            ui.label(tr("API Key (opcional — déjala vacía en modelos locales)"));
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.llm_draft.api_key)
                        .password(!self.llm_show_key)
                        .desired_width((ui.available_width() - 96.0).max(160.0)),
                );
                if ui
                    .button(if self.llm_show_key {
                        tr("Ocultar")
                    } else {
                        tr("Mostrar")
                    })
                    .clicked()
                {
                    self.llm_show_key = !self.llm_show_key;
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.hyperlink_to(tr("API Key gratis (OpenRouter)"), "https://openrouter.ai/keys");
                ui.hyperlink_to(tr("API Key (Gemini AI Studio)"), "https://aistudio.google.com/apikey");
            });
            ui.add_space(4.0);
            text_field(
                ui,
                &p,
                tr("Personalidad extra (opcional)"),
                &mut self.llm_draft.custom_persona,
            );
            ui.checkbox(
                &mut self.llm_draft.dynamic_bubbles,
                tr("Usar IA para los globos de diálogo al interactuar"),
            );
            ui.checkbox(
                &mut self.llm_draft.learn_from_user,
                tr("Aprender gustos y recuerdos localmente (solo en este PC)"),
            );
            ui.add_space(6.0);

            let dirty = self.llm_draft != cx.settings.llm;
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled_ui(dirty, |ui| primary(ui, &p, tr("Guardar IA")))
                    .inner
                    .clicked()
                {
                    match llm::validate_llm_endpoint(&self.llm_draft.endpoint_url) {
                        Ok(norm) => {
                            self.llm_draft.endpoint_url = norm;
                            let saved_cfg = self.llm_draft.clone();
                            if cx.update_settings(|s| s.llm = saved_cfg) {
                                cx.toast(tr("Configuración de IA guardada"));
                                trigger_probe = true;
                            }
                        }
                        Err(e) => {
                            self.llm_status = Some((false, e.to_string()));
                            cx.error(e);
                        }
                    }
                }
                if ui
                    .add_enabled(!cx.is_busy(), egui::Button::new(tr("Probar conexión")))
                    .clicked()
                {
                    trigger_probe = true;
                }
                if ui.button(tr("Borrar memoria local")).clicked() {
                    UserMemory::clear_file();
                    cx.toast(tr("Memoria local de IA borrada"));
                }
            });
            if trigger_probe && !cx.is_busy() {
                let cfg = self.llm_draft.clone();
                cx.background(tr("Comprobando conexión y modelos IA…"), move || {
                    Event::LlmProbed(llm::probe_provider(&cfg))
                });
            }
        });
    }

    fn calendar_card(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let p = cx.palette();
        ui.set_width(ui.available_width());
        section(ui, tr("Calendario y fechas importantes"));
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

        // Existing .ics URLs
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
    }

    fn limits(&mut self, ui: &mut Ui, cx: &Cx) {
        let p = cx.palette();
        ui.set_width(ui.available_width());
        section(ui, tr("Opciones avanzadas"));
        ui.add_space(5.0);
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
                        .step_by(32.0)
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
        section(ui, tr("Estimación del modo seleccionado"));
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

fn preset_name(mode: PerformancePreset) -> &'static str {
    let (_, name, _) = PRESETS
        .iter()
        .find(|p| p.0 == mode)
        .expect("all modes listed");
    tr(name)
}

fn display_usage(usage: Option<Usage>) -> (String, String) {
    let Some(usage) = usage else {
        return (tr("Sin iniciar").into(), "—".into());
    };
    let Some(bytes) = usage.resident_bytes else {
        return (tr("No disponible").into(), "—".into());
    };
    let cpu = match usage.cpu_percent {
        Some(value) if value > 0.0 && value < 0.01 => "< 0.01 %".into(),
        Some(value) => format!("{value:.2} %"),
        None => tr("Midiendo…").into(),
    };
    (format!("{:.1} MiB", bytes as f64 / 1048576.0), cpu)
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

fn behavior_and_window_card(ui: &mut Ui, cx: &mut Cx) {
    let p = cx.palette();
    ui.set_width(ui.available_width());
    section(ui, tr("Comportamiento y tamaño"));
    muted(
        ui,
        &p,
        tr("Controles de escritorio y detecciones automáticas del chibi."),
    );
    ui.add_space(4.0);

    ui.horizontal_wrapped(|ui| {
        ui.label(tr("Tamaño"));
        for (label, px) in [
            (tr("Pequeña (145 px)"), 145),
            (tr("Mediana (190 px)"), 190),
            (tr("Grande (235 px)"), 235),
            (tr("Extra grande (285 px)"), 285),
        ] {
            let selected = (cx.settings.size - px).abs() <= 10;
            if chip(ui, &p, label, selected, false).clicked() && !selected {
                cx.update_settings(|s| s.size = px);
            }
        }
    });
    ui.add_space(6.0);

    let mut auto_music = cx.settings.auto_music;
    let mut auto_activity = cx.settings.auto_activity;
    let mut auto_move = cx.settings.auto_move;
    let mut always_on_top = cx.settings.always_on_top;
    let mut gravity = cx.settings.gravity;
    let mut show_bubbles = cx.settings.show_bubbles;
    let mut changed = false;

    changed |= ui
        .checkbox(&mut auto_music, tr("Detectar música"))
        .changed();
    changed |= ui
        .checkbox(&mut auto_activity, tr("Detectar juegos, series y estudio"))
        .changed();
    changed |= ui
        .checkbox(&mut auto_move, tr("Movimiento automático"))
        .changed();
    changed |= ui
        .checkbox(&mut always_on_top, tr("Siempre encima"))
        .changed();
    changed |= ui
        .checkbox(&mut gravity, tr("Gravedad al borde"))
        .changed();
    changed |= ui
        .checkbox(&mut show_bubbles, tr("Mensajitos bonitos"))
        .changed();

    if changed {
        cx.update_settings(|s| {
            s.auto_music = auto_music;
            s.auto_activity = auto_activity;
            s.auto_move = auto_move;
            s.always_on_top = always_on_top;
            s.gravity = gravity;
            s.show_bubbles = show_bubbles;
        });
    }
}

fn autostart_card(ui: &mut Ui, cx: &mut Cx) {
    let p = cx.palette();
    ui.set_width(ui.available_width());
    section(ui, tr("Inicio del sistema"));
    let mut enabled = crate::startup::is_autostart_enabled("ChibiCompanion");
    if ui
        .checkbox(&mut enabled, tr("Iniciar al encender el PC"))
        .changed()
    {
        if crate::startup::set_autostart_enabled("ChibiCompanion", enabled) {
            cx.update_settings(|s| {
                s.start_with_os = enabled;
                s.autostart_initialized = true;
            });
            cx.toast(if enabled {
                tr("Chibi Companion se iniciará automáticamente al encender el PC")
            } else {
                tr("Inicio automático desactivado")
            });
        } else {
            cx.error(tr("No se pudo actualizar el inicio automático del sistema"));
        }
    }
    muted(
        ui,
        &p,
        tr("Arranca solo la mascota ultraligera en segundo plano (--companion), sin abrir la ventana de Studio."),
    );
}

fn shortcuts_card(ui: &mut Ui, cx: &mut Cx) {
    let p = cx.palette();
    ui.set_width(ui.available_width());
    ui.horizontal_wrapped(|ui| {
        section(ui, tr("Atajos de teclado"));
        if ui.button(tr("Restablecer")).clicked() {
            cx.update_settings(|s| s.shortcuts = chibi_companion::config::ShortcutConfig::default());
            cx.toast(tr("Atajos restablecidos"));
        }
    });
    muted(
        ui,
        &p,
        tr("Usa una tecla (A–Z o 0–9) cuando la chibi tiene el foco para lanzar juguetes o acciones sin abrir el menú. Déjalo vacío para desactivar un atajo."),
    );
    ui.add_space(6.0);

    let mut sc = cx.settings.shortcuts.clone();
    let mut changed = ui
        .checkbox(&mut sc.enabled, tr("Activar atajos de teclado"))
        .changed();
    if sc.enabled {
        ui.add_space(4.0);
        egui::Grid::new("shortcuts_grid")
            .num_columns(2)
            .spacing([18.0, 8.0])
            .show(ui, |ui| {
                let mut key_row = |label: &str, value: &mut String| {
                    ui.label(label);
                    let resp = ui.add(
                        egui::TextEdit::singleline(value)
                            .desired_width(44.0)
                            .char_limit(1),
                    );
                    if resp.changed() {
                        *value = chibi_companion::config::ShortcutConfig::normalize_key(value);
                        changed = true;
                    }
                    ui.end_row();
                };
                key_row(tr("Lanzar pelotita"), &mut sc.toss_ball);
                key_row(tr("Lanzar galleta"), &mut sc.toss_cookie);
                key_row(tr("Siguiente personaje"), &mut sc.next_character);
                key_row(tr("Bailar"), &mut sc.dance);
                key_row(tr("Pomodoro (iniciar / pausar)"), &mut sc.toggle_pomodoro);
                key_row(tr("Abrir Chibi Studio"), &mut sc.open_studio);
            });
    }
    if changed {
        cx.update_settings(|s| s.shortcuts = sc.clone());
    }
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
    let mut use_char_theme = cx.settings.use_character_theme;
    ui.set_width(ui.available_width());
    section(ui, tr("Apariencia"));
    ui.horizontal_wrapped(|ui| {
        for (dark, name, target) in [
            (true, tr("Modo oscuro"), ThemeId::Dark),
            (false, tr("Modo claro"), ThemeId::Light),
        ] {
            let selected = !use_char_theme && p.is_dark == dark;
            if chip(ui, &p, name, selected, false).clicked() && !selected {
                theme = target;
                use_char_theme = false;
            }
        }
        if let Some(custom) = &cx.active_character_theme {
            let label = if custom.name.trim().is_empty() {
                tr("Tema del personaje").to_string()
            } else {
                trf("Tema del personaje: {0}", &[&custom.name])
            };
            if chip(ui, &p, &label, use_char_theme, true).clicked() {
                use_char_theme = !use_char_theme;
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        if let Some(custom) = &cx.active_character_theme {
            let q = custom.to_palette();
            let title = if custom.name.trim().is_empty() {
                tr("Del personaje")
            } else {
                custom.name.as_str()
            };
            if custom_swatch(ui, title, tr("Tema del personaje"), q, use_char_theme).clicked() {
                use_char_theme = true;
            }
        }
        for &id in ThemeId::ALL {
            let selected = (!use_char_theme || cx.active_character_theme.is_none())
                && id == cx.settings.theme;
            if swatch(ui, id, selected).clicked() {
                theme = id;
                use_char_theme = false;
            }
        }
    });
    if theme != cx.settings.theme || use_char_theme != cx.settings.use_character_theme {
        cx.update_settings(|s| {
            s.theme = theme;
            s.use_character_theme = use_char_theme;
        });
    }
}

fn custom_swatch(
    ui: &mut Ui,
    name: &str,
    detail: &str,
    q: chibi_companion::theme::ThemePalette,
    selected: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(148.0, 84.0), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, selected, name)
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
    for (text, y, size, c) in [
        (name, 50.0, 13.0, q.text),
        (detail, 67.0, 11.0, q.text_muted),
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
    let mut install = cx.settings.auto_install_updates;
    let mut characters = cx.settings.auto_update_characters;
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
        changed |= ui
            .checkbox(&mut install, tr("Instalar actualizaciones automáticamente"))
            .changed();
    });
    let p = cx.palette();
    muted(ui, &p, tr("Se descargan y verifican en segundo plano. La nueva versión se usa la próxima vez que abras la app."));
    ui.add_enabled_ui(enabled, |ui| {
        changed |= ui
            .checkbox(&mut characters, tr("Actualizar personajes automáticamente"))
            .changed();
    });
    muted(ui, &p, tr("Se revisan junto con la app. No se tocan los personajes que editaste ni los que regresaste a una versión anterior."));
    if changed {
        cx.update_settings(|s| {
            s.auto_check_updates = enabled;
            s.auto_install_updates = install;
            s.auto_update_characters = characters;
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
    fn protect_performance_draft_on_minimize() {
        let settings = Settings::default();
        let mut view = Performance::new(&settings);
        assert!(!view.has_unsaved_changes(&settings.performance));
        view.draft.preset = PerformancePreset::Custom;
        assert!(view.has_unsaved_changes(&settings.performance));
        view.discard(&settings);
        assert!(!view.has_unsaved_changes(&settings.performance));
        assert_eq!(view.draft, settings.performance);
    }

    #[test]
    fn usage_distinguishes_missing_samples_from_zero_cpu() {
        let mut v = Usage {
            resident_bytes: Some(3 * 1024 * 1024),
            cpu_percent: None,
        };
        assert_eq!(display_usage(None).0, "Sin iniciar");
        assert_eq!(display_usage(Some(Usage::default())).0, "No disponible");
        assert_eq!(display_usage(Some(v)).1, "Midiendo…");
        v.cpu_percent = Some(0.0);
        assert_eq!(display_usage(Some(v)), ("3.0 MiB".into(), "0.00 %".into()));
    }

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
            monitor: Monitor::default(),
            paused: false,
            cal_url_input: String::new(),
            cal_date_name: String::new(),
            cal_date_day: String::new(),
            llm_draft: LlmConfig::default(),
            llm_show_key: false,
            llm_status: None,
            llm_models: Vec::new(),
            llm_model_filter: String::new(),
        };
        view.sync(&base, &eco);
        assert_eq!(view.draft, eco);
        view.draft.idle_fps = 7;
        view.sync(&eco, &base);
        assert_eq!(view.draft.idle_fps, 7);
    }
}
