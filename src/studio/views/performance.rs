//! Language, theme, resource limits, behaviour, alarm sound and update settings.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use chibi_companion::character::{discover_characters, LoadedCharacter, PersonalityTraits};
use chibi_companion::config::{
    enumerate_desktop_monitors, pick_screen_zone_interactive, ActionPace, MovementMode,
    MovementZone, PerformanceConfig, PerformancePreset, Settings,
};
use chibi_companion::i18n::{self, tr, trf, Lang, Language};
use chibi_companion::llm::{
    self, AiProviderKind, LlmConfig, ProviderProbeState, UserMemory, AI_WEB_GUIDE_URL,
};
use chibi_companion::process::usage::{Monitor, Usage};
use chibi_companion::sound::{play_event_sound, AlarmSoundPreset, SoundEvent};
use chibi_companion::theme::ThemeId;
use chibi_companion::updater::{UpdateStatus, CURRENT_VERSION};
use eframe::egui::{self, RichText, Slider, Ui};

use crate::studio::theme_bridge::{color, success, warning};
use crate::studio::widgets::{badge, card, chip, muted, primary, section, text_field, title};
use crate::studio::{Cx, Event, Purpose};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum SettingsSection {
    #[default]
    General,
    Appearance,
    Ai,
    Sound,
}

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
    settings_section: SettingsSection,
    /// Optional multi-provider LLM configuration draft.
    llm_draft: LlmConfig,
    llm_show_keys: HashSet<String>,
    llm_expanded: HashSet<String>,
    llm_statuses: HashMap<String, (String, ProviderProbeState, String)>,
    llm_pending: std::collections::VecDeque<String>,
    llm_checking: Option<String>,
    llm_models: HashMap<String, (String, Result<Vec<String>, String>)>,
    llm_list_pending: Option<String>,
    ai_character: bool,
    ai_games: Vec<String>,
    /// Modal privacy disclaimer shown when enabling AI or screen-context awareness.
    ai_disclaimer_open: bool,
    ai_disclaimer_enables_screen: bool,
    /// Cached active character metadata for the personality slider card (0 disk I/O per frame).
    cached_char_meta: Option<(String, String, PersonalityTraits)>,
}

impl Performance {
    pub fn new(settings: &Settings) -> Self {
        let llm_draft = settings.llm.normalized();
        let mut llm_expanded = HashSet::new();
        if let Some(first) = llm_draft.providers.first() {
            llm_expanded.insert(first.id.clone());
        }
        Self {
            draft: settings.performance.clone(),
            volume: None,
            monitor: Monitor::default(),
            paused: false,
            settings_section: SettingsSection::General,
            llm_draft,
            llm_show_keys: HashSet::new(),
            llm_expanded,
            llm_statuses: HashMap::new(),
            llm_pending: Default::default(),
            llm_checking: None,
            llm_models: HashMap::new(),
            llm_list_pending: None,
            ai_character: true,
            ai_games: llm::GameHistory::load().names,
            ai_disclaimer_open: false,
            ai_disclaimer_enables_screen: false,
            cached_char_meta: None,
        }
    }

    pub fn apply_llm_probe(&mut self, res: llm::LlmProbeResult, cx: &mut Cx) {
        self.llm_checking = None;
        let Some(provider) = self.llm_draft.providers.iter_mut().find(|p| p.id == res.provider_id) else {
            return;
        };
        if provider.target_id() != res.target_id {
            return;
        }
        if !res.models.is_empty() {
            self.llm_models.insert(res.provider_id.clone(), (provider.catalog_id(), Ok(res.models)));
        }
        provider.set_vision(res.vision_verified);
        if cx.settings.llm.providers.iter().any(|p| {
            p.id == res.provider_id && p.target_id() == res.target_id
                && p.allows_images() != res.vision_verified
        }) {
            cx.update_settings(|s| {
                if let Some(p) = s.llm.providers.iter_mut().find(|p| {
                    p.id == res.provider_id && p.target_id() == res.target_id
                }) {
                    p.set_vision(res.vision_verified);
                }
            });
        }
        self.llm_statuses.insert(res.provider_id, (res.target_id, res.state, res.status_text));
    }

    pub fn apply_llm_models(&mut self, id: String, catalog: String, result: Result<Vec<String>, String>) {
        self.llm_models.insert(id, (catalog, result));
    }

    fn llm_status(&self, provider: &llm::AiProviderConfig) -> Option<(ProviderProbeState, String)> {
        self.llm_statuses.get(&provider.id)
            .filter(|(target, _, _)| *target == provider.target_id())
            .map(|(_, state, message)| (*state, message.clone()))
    }

    fn queue_llm_probe(&mut self, id: String) {
        if !self.llm_pending.contains(&id) {
            self.llm_pending.push_back(id);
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
        ui.horizontal_wrapped(|ui| {
            title(
                ui,
                &p,
                tr("Ajustes"),
                tr("Organizado por secciones; los cambios se aplican al chibi en ejecución"),
            );
        });
        let open = ui.link(tr("Ver consumo y modos de rendimiento")).clicked();
        ui.add_space(8.0);

        ui.horizontal_wrapped(|ui| {
            let sections = [
                (SettingsSection::General, tr("General"), false),
                (SettingsSection::Appearance, tr("Apariencia"), false),
                (SettingsSection::Ai, tr("IA del chibi"), cx.settings.llm.enabled),
                (SettingsSection::Sound, tr("Sonido y alarmas"), false),
            ];
            for (sec, label, marked) in sections {
                if chip(ui, &p, label, self.settings_section == sec, marked).clicked() {
                    self.settings_section = sec;
                }
            }
        });
        ui.add_space(10.0);

        egui::ScrollArea::vertical()
            .id_salt("settings_scroll")
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(940.0) - 8.0);
                match self.settings_section {
                    SettingsSection::General => {
                        card(&p).show(ui, |ui| language(ui, cx));
                        ui.add_space(8.0);
                        card(&p).show(ui, |ui| bubble_duration_card(ui, cx));
                        ui.add_space(8.0);
                        card(&p).show(ui, |ui| autostart_card(ui, cx));
                        ui.add_space(8.0);
                        card(&p).show(ui, |ui| shortcuts_card(ui, cx));
                        ui.add_space(8.0);
                        card(&p).show(ui, |ui| updates(ui, cx));
                    }
                    SettingsSection::Appearance => {
                        card(&p).show(ui, |ui| behavior_and_window_card(ui, cx));
                        ui.add_space(8.0);
                        card(&p).show(ui, |ui| self.personality_traits_card(ui, cx));
                        ui.add_space(8.0);
                        card(&p).show(ui, |ui| theme_picker(ui, cx));
                        ui.add_space(8.0);
                        card(&p).show(ui, |ui| action_pace(ui, cx));
                    }
                    SettingsSection::Ai => {
                        card(&p).show(ui, |ui| self.llm_card(ui, cx));
                    }
                    SettingsSection::Sound => {
                        card(&p).show(ui, |ui| self.alarm(ui, cx));
                    }
                }
            });

        if self.ai_disclaimer_open {
            self.ai_disclaimer_modal(ui, cx);
        }
        open
    }

    fn ai_disclaimer_modal(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let p = cx.palette();
        let mut keep_open = self.ai_disclaimer_open;
        let mut accept_with_screen = false;
        let mut accept_ai_only = false;
        let mut cancel = false;

        egui::Window::new(tr("Aviso de privacidad de la IA y contexto de pantalla"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .max_width(480.0)
            .open(&mut keep_open)
            .show(ui.ctx(), |ui| {
                ui.label(
                    RichText::new(tr(
                        "Antes de activar las funciones de IA, ten en cuenta cómo funciona tu privacidad:",
                    ))
                    .strong(),
                );
                ui.add_space(6.0);
                muted(
                    ui,
                    &p,
                    tr("• Los mensajes y el contexto se envían únicamente al proveedor que tú elijas (o 100% local si usas Ollama)."),
                );
                muted(
                    ui,
                    &p,
                    tr("• El contexto de texto comparte el nombre de la app y el título de la ventana. Las imágenes de juegos requieren permisos aparte y pueden incluir chats o datos personales."),
                );
                muted(
                    ui,
                    &p,
                    tr("• Protección automática: se bloquean bancos, gestores de contraseñas, pestañas incógnito y archivos .env, y se ocultan correos o números de 6+ dígitos."),
                );
                muted(
                    ui,
                    &p,
                    tr("• Puedes desactivar el contexto de pantalla o la IA completa en cualquier momento desde esta pestaña."),
                );
                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    if primary(
                        ui,
                        &p,
                        if self.ai_disclaimer_enables_screen {
                            tr("Aceptar y activar con contexto")
                        } else {
                            tr("Aceptar y activar IA")
                        },
                    )
                    .clicked()
                    {
                        if self.ai_disclaimer_enables_screen {
                            accept_with_screen = true;
                        } else {
                            accept_ai_only = true;
                        }
                    }
                    if ui.button(tr("Cancelar")).clicked() {
                        cancel = true;
                    }
                });
            });

        if accept_with_screen || accept_ai_only {
            if accept_ai_only {
                self.llm_draft.enabled = true;
            }
            self.llm_draft.screen_disclaimer_accepted = true;
            if accept_with_screen {
                self.llm_draft.screen_awareness = true;
            }
            let to_save = self.llm_draft.normalized();
            cx.update_settings(|s| s.llm = to_save);
            self.ai_disclaimer_open = false;
            cx.toast(tr("IA activada con preferencias de privacidad guardadas"));
        } else if cancel || !keep_open {
            self.ai_disclaimer_open = false;
        }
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
        if self.llm_draft.providers.is_empty() {
            self.llm_draft = self.llm_draft.normalized();
        }

        ui.horizontal_wrapped(|ui| {
            section(ui, tr("IA del chibi"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.hyperlink_to(tr("Guía interactiva de API keys →"), AI_WEB_GUIDE_URL);
            });
        });

        use chibi_companion::platform::game_capture::DisplayServer;
        let capability = llm::game_capture_capability();
        let supported = capability.is_supported();
        // Clear live status banner so users instantly know if AI is active, ready, or off
        let mut enabled = cx.settings.llm.enabled;
        let active_chain = self.llm_draft.active_chain();
        let primary_prov = active_chain.first().cloned();
        let primary_probe = primary_prov
            .as_ref()
            .and_then(|prov| self.llm_status(prov));
        let mut quick_probe: Option<llm::AiProviderConfig> = None;

        if ui
            .checkbox(&mut enabled, tr("Activar IA del chibi"))
            .changed()
        {
            if enabled && !self.llm_draft.screen_disclaimer_accepted {
                self.ai_disclaimer_open = true;
                self.ai_disclaimer_enables_screen = false;
            } else if cx.update_settings(|s| s.llm.enabled = enabled) {
                self.llm_draft.enabled = enabled;
            }
        }

        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if ui.selectable_value(&mut self.ai_character, true, tr("Personaje")).clicked() {
                self.ai_games = llm::GameHistory::load().names;
            }
            ui.selectable_value(&mut self.ai_character, false, tr("Proveedores"));
        });
        ui.separator();
        if !enabled {
            muted(ui, &p, tr("Puedes configurar las funciones ahora. Se usarán cuando actives la IA."));
        }
        if !self.ai_character {
            egui::Frame::new()
                .fill(color(p.bg))
                .stroke(egui::Stroke::new(
                    1.0_f32,
                    if enabled {
                        success(&p).gamma_multiply(0.6)
                    } else {
                        color(p.border)
                    },
                ))
                .corner_radius(egui::CornerRadius::same(10))
                .inner_margin(egui::Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        if !enabled {
                            badge(ui, tr("IA desactivada"), color(p.text_muted));
                            muted(ui, &p, tr("Frases integradas del chibi · 0 tráfico de red."));
                        } else if let Some((ProviderProbeState::Connected, _)) = &primary_probe {
                            badge(ui, tr("IA funcionando"), success(&p));
                            if let Some(prov) = &primary_prov {
                                muted(ui, &p, format!("· {} ({})", prov.name, prov.effective_model()));
                            }
                        } else if let Some((ProviderProbeState::Error, _)) = &primary_probe {
                            badge(ui, tr("Error de conexión"), warning(&p));
                            if let Some(prov) = &primary_prov {
                                muted(ui, &p, format!("· {}", prov.name));
                            }
                        } else if let Some(prov) = &primary_prov {
                            badge(ui, tr("IA activa y lista"), success(&p));
                            muted(ui, &p, format!("· {} ({})", prov.name, prov.effective_model()));
                        } else {
                            badge(ui, tr("Sin proveedor listo"), warning(&p));
                        }

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if !enabled {
                                if primary(ui, &p, tr("Modo rápido (Gratis, sin API key)")).clicked() {
                                    // Ensure Pollinations fast keyless slot is enabled & first
                                    if let Some(pos) = self
                                        .llm_draft
                                        .providers
                                        .iter()
                                        .position(|prov| prov.id == "pollinations")
                                    {
                                        self.llm_draft.providers[pos].enabled = true;
                                        let pol = self.llm_draft.providers.remove(pos);
                                        self.llm_draft.providers.insert(0, pol);
                                    }
                                    if !self.llm_draft.screen_disclaimer_accepted {
                                        self.ai_disclaimer_open = true;
                                        self.ai_disclaimer_enables_screen = false;
                                    } else {
                                        self.llm_draft.enabled = true;
                                        let to_save = self.llm_draft.normalized();
                                        if cx.update_settings(|s| s.llm = to_save.clone()) {
                                            self.llm_draft = to_save;
                                            enabled = true;
                                            quick_probe = self.llm_draft.providers.first().cloned();
                                            cx.toast(tr("Modo rápido de IA activado (Pollinations gratis)"));
                                        }
                                    }
                                }
                            } else if let Some(prov) = &primary_prov {
                                if ui
                                    .add_enabled(
                                        !cx.is_busy(),
                                        egui::Button::new(tr("Probar si funciona")),
                                    )
                                    .clicked()
                                {
                                    quick_probe = Some(prov.clone());
                                }
                            }
                        });
                    });
                    if let Some((st, msg)) = &primary_probe {
                        ui.add_space(4.0);
                        let tint = match st {
                            ProviderProbeState::Connected => success(&p),
                            ProviderProbeState::Unconfigured => color(p.text_muted),
                            ProviderProbeState::Error => warning(&p),
                        };
                        ui.add(egui::Label::new(RichText::new(msg).small().color(tint)).wrap());
                    }
                });
            ui.add_space(6.0);

        }
        if let Some(prov) = quick_probe {
            if !cx.is_busy() {
                self.llm_checking = Some(prov.id.clone());
                cx.background(tr("Comprobando conexión y modelos IA…"), move || {
                    Event::LlmProbed(llm::probe_provider_entry(&prov))
                });
            }
        }

        ui.scope(|ui| {
            let mut probe_provider: Option<llm::AiProviderConfig> = None;
            if !self.ai_character {
                let mut move_up: Option<usize> = None;
                let mut move_down: Option<usize> = None;
                let mut remove_idx: Option<usize> = None;

                ui.collapsing(
                    trf(
                        "Proveedores avanzados, modelos y API keys ({0} listos)",
                        &[&self.llm_draft.active_chain().len()],
                    ),
                    |ui| {
                        muted(
                            ui,
                            &p,
                            tr("Pollinations viene listo por defecto gratis y sin API key. Si un proveedor no está configurado se omite sin fallar, y si uno se agota pasa automáticamente al siguiente en orden de prioridad."),
                        );
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            let active_count = self.llm_draft.active_chain().len();
                            badge(
                                ui,
                                &trf("{0} proveedores listos", &[&active_count]),
                                if active_count > 0 {
                                    success(&p)
                                } else {
                                    color(p.text_muted)
                                },
                            );
                            if ui
                                .button(tr("+ Agregar proveedor compatible con OpenAI"))
                                .clicked()
                            {
                                let new_id = self.llm_draft.add_custom_openai_provider();
                                self.llm_expanded.insert(new_id);
                            }
                        });
                        ui.add_space(8.0);

                        let total = self.llm_draft.providers.len();

                        for idx in 0..total {
                    let pid = self.llm_draft.providers[idx].id.clone();
                    let is_expanded = self.llm_expanded.contains(&pid);
                    let is_configured = self.llm_draft.providers[idx].is_configured();
                    let is_builtin = self.llm_draft.providers[idx].builtin;
                    let kind = self.llm_draft.providers[idx].kind;
                    let probe_info = self.llm_status(&self.llm_draft.providers[idx]);
                    let models_for_p = self.llm_models.get(&pid)
                        .filter(|(catalog, _)| *catalog == self.llm_draft.providers[idx].catalog_id())
                        .map(|(_, models)| models);

                    egui::Frame::new()
                        .fill(color(p.bg))
                        .stroke(egui::Stroke::new(1.0_f32, color(p.border)))
                        .corner_radius(egui::CornerRadius::same(10))
                        .inner_margin(egui::Margin::same(12))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal_wrapped(|ui| {
                                ui.checkbox(&mut self.llm_draft.providers[idx].enabled, "");
                                muted(ui, &p, format!("#{}", idx + 1));
                                let header_btn = ui.button(if is_expanded { "▾" } else { "▸" });
                                if header_btn.clicked() {
                                    if is_expanded {
                                        self.llm_expanded.remove(&pid);
                                    } else {
                                        self.llm_expanded.insert(pid.clone());
                                    }
                                }
                                ui.label(
                                    RichText::new(&self.llm_draft.providers[idx].name)
                                        .strong()
                                        .color(color(p.text)),
                                );
                                muted(ui, &p, format!("· {}", kind.label()));

                                if self.llm_checking.as_ref() == Some(&pid) || self.llm_pending.contains(&pid) {
                                    badge(ui, tr("Comprobando modelo…"), color(p.text_muted));
                                } else if let Some((st, _)) = &probe_info {
                                    match st {
                                        ProviderProbeState::Connected => {
                                            badge(ui, tr("Conectado"), success(&p));
                                        }
                                        ProviderProbeState::Unconfigured => {
                                            badge(ui, tr("Sin configurar"), color(p.text_muted));
                                        }
                                        ProviderProbeState::Error => {
                                            badge(ui, tr("Error de conexión"), warning(&p));
                                        }
                                    }
                                } else if !is_configured {
                                    badge(ui, tr("Sin configurar"), color(p.text_muted));
                                } else if self.llm_draft.providers[idx].enabled {
                                    badge(ui, tr("Listo"), color(p.accent));
                                }

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if !is_builtin && ui.small_button(tr("Quitar")).clicked() {
                                            remove_idx = Some(idx);
                                        }
                                        if ui
                                            .add_enabled(
                                                idx + 1 < total,
                                                egui::Button::new("↓").small(),
                                            )
                                            .on_hover_text(tr("Bajar prioridad de respaldo"))
                                            .clicked()
                                        {
                                            move_down = Some(idx);
                                        }
                                        if ui
                                            .add_enabled(idx > 0, egui::Button::new("↑").small())
                                            .on_hover_text(tr("Subir prioridad"))
                                            .clicked()
                                        {
                                            move_up = Some(idx);
                                        }
                                        if ui
                                            .add_enabled(
                                                !cx.is_busy(),
                                                egui::Button::new(tr("Verificar modelo")).small(),
                                            )
                                            .clicked()
                                        {
                                            self.llm_expanded.insert(pid.clone());
                                            probe_provider =
                                                Some(self.llm_draft.providers[idx].clone());
                                        }
                                    },
                                );
                            });

                            if is_expanded {
                                ui.add_space(6.0);
                                if !is_builtin {
                                    text_field(
                                        ui,
                                        &p,
                                        tr("Nombre del proveedor"),
                                        &mut self.llm_draft.providers[idx].name,
                                    );
                                }
                                if matches!(
                                    kind,
                                    AiProviderKind::OpenAiCompatible | AiProviderKind::Ollama
                                ) {
                                    text_field(
                                        ui,
                                        &p,
                                        tr("URL de API (OpenAI-compatible, local o HTTPS)"),
                                        &mut self.llm_draft.providers[idx].endpoint_url,
                                    );
                                }

                                let model_label = tr("Modelo (puedes escribir uno o elegir de la lista)");
                                let label = ui.label(model_label);
                                let popup_id = ui.make_persistent_id(("models", &pid));
                                let (model_entry, arrow) = ui.horizontal(|ui| {
                                    let model_entry = ui.add(
                                        egui::TextEdit::singleline(&mut self.llm_draft.providers[idx].model)
                                            .hint_text(tr("Filtrar modelo…"))
                                            .desired_width((ui.available_width() - 42.0).max(60.0)),
                                    ).labelled_by(label.id);
                                    let arrow = ui.button("▾").on_hover_text(tr("Buscar modelos"));
                                    arrow.widget_info(|| egui::WidgetInfo::labeled(
                                        egui::WidgetType::Button, true, tr("Buscar modelos"),
                                    ));
                                    (model_entry, arrow)
                                }).inner;
                                let filter_id = popup_id.with("filter");
                                let open_from_keyboard = model_entry.has_focus()
                                    && ui.input(|i| i.key_pressed(egui::Key::ArrowDown));
                                let filter_list = if model_entry.changed() || arrow.clicked() || open_from_keyboard {
                                    let filter = model_entry.changed();
                                    ui.data_mut(|data| data.insert_temp(filter_id, filter));
                                    ui.memory_mut(|memory| {
                                        if filter || open_from_keyboard {
                                            memory.open_popup(popup_id);
                                        } else {
                                            memory.toggle_popup(popup_id);
                                        }
                                    });
                                    if models_for_p.is_none() && self.llm_draft.providers[idx].is_configured()
                                        && !cx.is_busy()
                                    {
                                        self.llm_list_pending = Some(pid.clone());
                                    }
                                    filter
                                } else {
                                    ui.data(|data| data.get_temp::<bool>(filter_id)).unwrap_or(false)
                                };
                                let model = self.llm_draft.providers[idx].model.trim();
                                let needle = if filter_list { model.to_lowercase() } else { String::new() };
                                let anchor = model_entry.clone().union(arrow);
                                let mut picked_model = None;
                                egui::popup_below_widget(ui, popup_id, &anchor, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
                                    match models_for_p {
                                        Some(Ok(models)) => {
                                            let matches: Vec<_> = models.iter()
                                                .filter(|name| name.to_lowercase().contains(&needle))
                                                .collect();
                                            if matches.is_empty() {
                                                muted(ui, &p, tr("No hay modelos que coincidan"));
                                            } else {
                                                muted(ui, &p, trf("Modelos disponibles ({0})", &[&matches.len()]));
                                                egui::ScrollArea::vertical().max_height(210.0).show(ui, |ui| {
                                                    for name in matches {
                                                        if ui.selectable_label(model == name, name).clicked() {
                                                            picked_model = Some(name.clone());
                                                        }
                                                    }
                                                });
                                            }
                                        }
                                        Some(Err(error)) => muted(ui, &p, error),
                                        None if cx.is_busy() => muted(ui, &p, tr("Comprobando conexión y modelos IA…")),
                                        None => {}
                                    };
                                    if ui.add_enabled(!cx.is_busy(), egui::Button::new(tr("Cargar modelos"))).clicked() {
                                        self.llm_list_pending = Some(pid.clone());
                                    }
                                });
                                let enter = model_entry.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                let picked = picked_model.is_some();
                                if let Some(model) = picked_model {
                                    self.llm_draft.providers[idx].model = model;
                                }
                                if enter || picked {
                                    ui.memory_mut(|memory| memory.close_popup());
                                }
                                let provider = &self.llm_draft.providers[idx];
                                let target = provider.target_id();
                                if (picked || enter)
                                    && !provider.model.trim().is_empty()
                                    && !self.llm_statuses.get(&pid).is_some_and(|(checked, _, _)| *checked == target)
                                {
                                    let model = provider.model.clone();
                                    let mut save_model = false;
                                    if let Some(saved) = cx.settings.llm.providers.iter().find(|p| p.id == pid) {
                                        let mut candidate = saved.clone();
                                        candidate.model = model.clone();
                                        save_model = saved.model != model && candidate.target_id() == target;
                                    }
                                    if save_model {
                                        cx.update_settings(|s| {
                                            if let Some(p) = s.llm.providers.iter_mut().find(|p| p.id == pid) {
                                                p.model = model;
                                                p.set_vision(false);
                                            }
                                        });
                                    }
                                    probe_provider = Some(provider.clone());
                                }

                                let (host, local) = provider.image_destination();
                                let destination = if local {
                                    tr("Destino local (puede reenviar datos)")
                                } else {
                                    tr("Destino potencialmente remoto")
                                };
                                muted(ui, &p, format!("{destination} · {host} · {}", provider.effective_model()));
                                ui.horizontal_wrapped(|ui| {
                                    let (text_icon, text_status) = match self.llm_statuses.get(&pid)
                                        .filter(|(checked, _, _)| *checked == target)
                                        .map(|(_, state, _)| *state)
                                    {
                                        Some(ProviderProbeState::Connected) => ("✓", tr("Texto verificado")),
                                        Some(ProviderProbeState::Error) => ("×", tr("Falló la prueba de texto")),
                                        _ if provider.allows_images() => ("✓", tr("Texto verificado")),
                                        _ => ("○", tr("Texto sin verificar")),
                                    };
                                    muted(ui, &p, format!("{text_icon} {text_status}"));
                                    let (image_icon, image_status) = if provider.allows_images() {
                                        ("✓", tr("Visión verificada"))
                                    } else if self.llm_statuses.get(&pid).is_some_and(|(checked, state, _)| {
                                        *checked == target && *state == ProviderProbeState::Connected
                                    }) {
                                        ("×", tr("No pasó la prueba de imágenes"))
                                    } else {
                                        ("○", tr("Visión sin verificar"))
                                    };
                                    muted(ui, &p, format!("{image_icon} {image_status}"));
                                });

                                if kind != AiProviderKind::Ollama {
                                    let key_label = if self.llm_draft.providers[idx].requires_api_key()
                                    {
                                        tr("API Key (si queda vacía este proveedor se omite sin fallar)")
                                    } else {
                                        tr("API Key (opcional — déjala vacía para Pollinations o modelos locales)")
                                    };
                                    ui.label(key_label);
                                    let show_k = self.llm_show_keys.contains(&pid);
                                    ui.horizontal(|ui| {
                                        ui.add(
                                            egui::TextEdit::singleline(
                                                &mut self.llm_draft.providers[idx].api_key,
                                            )
                                            .password(!show_k)
                                            .desired_width((ui.available_width() - 96.0).max(160.0)),
                                        );
                                        if ui
                                            .button(if show_k {
                                                tr("Ocultar")
                                            } else {
                                                tr("Mostrar")
                                            })
                                            .clicked()
                                        {
                                            if show_k {
                                                self.llm_show_keys.remove(&pid);
                                            } else {
                                                self.llm_show_keys.insert(pid.clone());
                                            }
                                        }
                                    });
                                }

                                if let Some((st, msg)) = &probe_info {
                                    ui.add_space(4.0);
                                    let tint = match st {
                                        ProviderProbeState::Connected => success(&p),
                                        ProviderProbeState::Unconfigured => color(p.text_muted),
                                        ProviderProbeState::Error => warning(&p),
                                    };
                                    ui.add(
                                        egui::Label::new(RichText::new(msg).small().color(tint))
                                            .wrap(),
                                    );
                                }
                            }
                        });
                        ui.add_space(6.0);
                    }
                });

                if let Some(i) = move_up {
                    if i > 0 {
                        self.llm_draft.providers.swap(i, i - 1);
                    }
                }
                if let Some(i) = move_down {
                    if i + 1 < self.llm_draft.providers.len() {
                        self.llm_draft.providers.swap(i, i + 1);
                    }
                }
                if let Some(i) = remove_idx {
                    if i < self.llm_draft.providers.len() && !self.llm_draft.providers[i].builtin {
                        let removed = self.llm_draft.providers.remove(i);
                        self.llm_expanded.remove(&removed.id);
                        self.llm_statuses.remove(&removed.id);
                        self.llm_models.remove(&removed.id);
                    }
                }
            } else {
                ui.separator();
                ui.add_space(4.0);
                section(ui, tr("Funciones de IA"));
                let mut music = cx.settings.llm.music_comments;
                let mut games = cx.settings.llm.game_comments;
                let mut vision = cx.settings.llm.visual_games;
                let music_changed = ui.checkbox(&mut music, tr("Comentar la música")).changed();
                muted(ui, &p, tr("Usa el título y el artista de la canción."));
                let games_changed = ui.checkbox(&mut games, tr("Comentar el juego detectado")).changed();
                muted(ui, &p, tr("Usa el nombre del juego."));
                let vision_changed = ui.checkbox(&mut vision, tr("Comentar capturas de juegos")).changed();
                muted(ui, &p, tr("Comparte imágenes de la ventana del juego con los modelos activos que pasen la prueba de visión. Los servicios remotos reciben las imágenes."));
                if !supported {
                    let message = match capability.display_server {
                        DisplayServer::Wayland => tr("Wayland no permite capturar juegos aquí. Puedes seguir usando la IA de texto."),
                        DisplayServer::Quartz => tr("La captura de juegos aún no está disponible en macOS. Puedes seguir usando la IA de texto."),
                        _ => tr("La captura de juegos no está disponible en esta sesión. Puedes seguir usando la IA de texto."),
                    };
                    muted(ui, &p, message);
                }
                let active = cx.settings.llm.active_chain();
                let visual: Vec<_> = active.iter().filter(|p| p.allows_images()).collect();
                if visual.is_empty() {
                    muted(ui, &p, tr("Ningún modelo activo tiene visión verificada. La captura se mantiene en pausa."));
                    if !active.is_empty() && ui.add_enabled(
                        self.llm_pending.is_empty() && self.llm_checking.is_none(),
                        egui::Button::new(tr("Comprobar visión con una imagen de prueba")),
                    ).clicked() {
                        for provider in active {
                            self.queue_llm_probe(provider.id.clone());
                        }
                    }
                } else {
                    for provider in visual {
                        let (host, _) = provider.image_destination();
                        muted(ui, &p, format!("{} · {} · {host}", tr("Visión verificada"), provider.effective_model()));
                    }
                }
                if (music_changed || games_changed || vision_changed) && cx.update_settings(|s| {
                    if music_changed { s.llm.music_comments = music; }
                    if games_changed { s.llm.game_comments = games; }
                    if vision_changed { s.llm.visual_games = vision; }
                }) {
                    self.llm_draft.music_comments = cx.settings.llm.music_comments;
                    self.llm_draft.game_comments = cx.settings.llm.game_comments;
                    self.llm_draft.visual_games = cx.settings.llm.visual_games;
                }
                muted(ui, &p, tr("Haz clic derecho en tu chibi y elige «¿Qué opinas?» para pedirle una reacción."));
                ui.add_space(8.0);
                if self.llm_draft.visual_games || !self.ai_games.is_empty() {
                    section(ui, tr("Historial de juegos"));
                    if ui.button(tr("Actualizar")).clicked() {
                        self.ai_games = llm::GameHistory::load().names;
                    }
                    if self.ai_games.is_empty() {
                        muted(ui, &p, tr("Aún no se han detectado juegos."));
                    }
                    muted(ui, &p, tr("Elige qué juegos pueden compartir capturas."));
                    let excluded = &cx.settings.llm.excluded_games;
                    for name in excluded {
                        if !self.ai_games.iter().any(|n| n.eq_ignore_ascii_case(name)) {
                            self.ai_games.push(name.clone());
                        }
                    }
                    let mut edit = None;
                    for name in &self.ai_games {
                        let mut allowed = !excluded.iter().any(|n| n.eq_ignore_ascii_case(name));
                        if ui.checkbox(&mut allowed, name.as_str()).changed() {
                            edit = Some((name.clone(), allowed));
                        }
                    }
                    if let Some((name, allowed)) = edit {
                        if cx.update_settings(|s| {
                            if allowed {
                                s.llm.excluded_games.retain(|n| !n.eq_ignore_ascii_case(&name));
                            } else {
                                s.llm.excluded_games.push(name);
                            }
                        }) {
                            self.llm_draft.excluded_games = cx.settings.llm.excluded_games.clone();
                        }
                    }
                }
                ui.separator();
                ui.label(
                    RichText::new(tr("Personalidad detallada para la IA (opcional)"))
                        .strong(),
                );
                muted(
                    ui,
                    &p,
                    tr("Describe cómo habla, sus gustos, humor o relación contigo. La IA usará esto junto a sus rasgos de personalidad y podrá expresar poses reales."),
                );
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    for (label, snippet) in [
                        (
                            tr("Tsundere"),
                            "Tsundere cariñosa: finge que no le importa pero siempre te anima y se preocupa por ti.",
                        ),
                        (
                            tr("Gamer sarcástica"),
                            "Sarcástica, divertida y muy gamer; bromea sobre tus partidas y celebra tus logros.",
                        ),
                        (
                            tr("Tierna y tranquila"),
                            "Dulce, serena y acogedora; te recuerda respirar, hidratarte y disfrutar el momento.",
                        ),
                        (
                            tr("Entusiasta"),
                            "Súper enérgica, curiosa y optimista; siempre busca celebrar cada avance pequeño.",
                        ),
                    ] {
                        if ui.small_button(label).clicked() {
                            self.llm_draft.custom_persona = snippet.to_string();
                        }
                    }
                });
                ui.add_space(4.0);
                ui.add(
                    egui::TextEdit::multiline(&mut self.llm_draft.custom_persona)
                        .desired_rows(3)
                        .desired_width(ui.available_width())
                        .hint_text(tr(
                            "Ej: Habla con humor irónico, le encanta el café y los juegos indie, y siempre me recuerda descansar…",
                        )),
                );
                ui.add_space(6.0);
                ui.add(egui::Slider::new(&mut self.llm_draft.comment_interval_secs, 30..=600)
                    .text(tr("Intervalo de comentarios de actividad (s)")));
                ui.checkbox(
                    &mut self.llm_draft.dynamic_bubbles,
                    tr("Usar IA al interactuar y permitir comentarios de actividad"),
                );
                ui.add_enabled_ui(self.llm_draft.dynamic_bubbles, |ui| {
                    ui.checkbox(
                        &mut self.llm_draft.proactive_comments,
                        tr("Comentarios espontáneos cuando cambies de actividad"),
                    );
                });
                ui.checkbox(
                    &mut self.llm_draft.learn_from_user,
                    tr("Aprender gustos y recuerdos localmente (solo en este PC)"),
                );
                ui.add_space(8.0);
                section(ui, tr("Memoria del usuario"));
                muted(ui, &p, tr("Los recuerdos se guardan en este PC. El modelo activo recibe un resumen para personalizar las respuestas."));
                ui.checkbox(
                    &mut self.llm_draft.learn_from_activity,
                    tr("Aprender de los juegos, artistas y sesiones nocturnas"),
                );
                let label = ui.label(tr("Lo que quieres que el chibi recuerde de ti"));
                ui.add(egui::TextEdit::multiline(&mut self.llm_draft.user_profile)
                    .hint_text(tr("Ej.: Me gustan los roguelikes, suelo jugar Hades y escucho jazz."))
                    .char_limit(600)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY))
                    .labelled_by(label.id);
                ui.horizontal_wrapped(|ui| {
                    let mut screen_on = self.llm_draft.screen_awareness;
                    if ui
                        .checkbox(
                            &mut screen_on,
                            tr("Compartir texto de la ventana activa"),
                        )
                        .changed()
                    {
                        if screen_on && !self.llm_draft.screen_disclaimer_accepted {
                            self.ai_disclaimer_open = true;
                            self.ai_disclaimer_enables_screen = true;
                        } else {
                            self.llm_draft.screen_awareness = screen_on;
                        }
                    }
                    if ui.small_button(tr("Aviso de privacidad")).clicked() {
                        self.ai_disclaimer_open = true;
                        self.ai_disclaimer_enables_screen = self.llm_draft.screen_awareness;
                    }
                });
                muted(
                    ui,
                    &p,
                    tr("Filtro automático: bloquea bancos, gestores de contraseñas, pestañas privadas y archivos .env, y oculta correos o números largos."),
                );
                ui.add_space(6.0);


            }

            let normalized_saved = cx.settings.llm.normalized();
            let dirty = self.llm_draft.clone().normalized() != normalized_saved;
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled_ui(dirty, |ui| primary(ui, &p, tr("Guardar IA")))
                    .inner
                    .clicked()
                {
                    let mut invalid: Option<&'static str> = None;
                    for prov in &self.llm_draft.providers {
                        if prov.enabled
                            && prov.is_configured()
                            && prov.kind == AiProviderKind::OpenAiCompatible
                        {
                            if let Err(e) = llm::validate_llm_endpoint(&prov.endpoint_url) {
                                invalid = Some(e);
                                break;
                            }
                        }
                    }
                    if let Some(err) = invalid {
                        cx.error(err);
                    } else {
                        let saved_cfg = self.llm_draft.normalized();
                        if cx.update_settings(|s| s.llm = saved_cfg.clone()) {
                            self.llm_draft = saved_cfg;
                            cx.toast(tr("Configuración de IA guardada"));
                        }
                    }
                }
                if self.ai_character && ui.button(tr("Borrar memoria local")).clicked() {
                    UserMemory::clear_file();
                    if cx.update_settings(|s| s.llm.user_profile.clear()) {
                        self.llm_draft.user_profile.clear();
                    }
                    cx.toast(tr("Memoria local de IA borrada"));
                }
            });

            if let Some(prov) = probe_provider {
                self.queue_llm_probe(prov.id);
            }
            if !cx.is_busy() {
                if let Some(id) = self.llm_list_pending.take() {
                    if let Some(prov) = self.llm_draft.providers.iter().find(|p| p.id == id).cloned() {
                        cx.background(tr("Comprobando conexión y modelos IA…"), move || {
                            Event::LlmModelsLoaded(id, prov.catalog_id(), llm::fetch_provider_models(&prov))
                        });
                    }
                }
                while !cx.is_busy() {
                    let Some(id) = self.llm_pending.pop_front() else { break };
                    if let Some(prov) = self.llm_draft.providers.iter().find(|p| p.id == id).cloned() {
                        self.llm_checking = Some(prov.id.clone());
                        cx.background(tr("Comprobando conexión y modelos IA…"), move || {
                            Event::LlmProbed(llm::probe_provider_entry(&prov))
                        });
                        break;
                    }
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
    let mut auto_move = cx.settings.effective_auto_move();
    let mut movement_mode = cx.settings.movement_mode;
    let mut monitor_idx = cx.settings.movement_monitor_index;
    let mut zone = cx.settings.movement_zone;
    let mut always_on_top = cx.settings.always_on_top;
    let mut gravity = cx.settings.gravity;
    let mut show_bubbles = cx.settings.show_bubbles;
    let mut changed = false;

    ui.label(RichText::new(tr("Modo de movimiento y pantallas")).strong());
    ui.horizontal_wrapped(|ui| {
        for (mode, label) in [
            (MovementMode::MultiMonitor, tr("Saltar entre pantallas")),
            (MovementMode::SingleMonitor, tr("Pantalla específica")),
            (MovementMode::CustomZone, tr("Zona invisible")),
            (MovementMode::Stationary, tr("Quieto (sin moverse)")),
        ] {
            let selected = movement_mode == mode;
            if chip(ui, &p, label, selected, false).clicked() && !selected {
                movement_mode = mode;
                auto_move = mode != MovementMode::Stationary;
                changed = true;
            }
        }
    });
    if movement_mode == MovementMode::MultiMonitor {
        muted(
            ui,
            &p,
            tr("Tu chibi y los chibis de tus amigos en Chibi Link pueden caminar y saltar entre todos tus monitores conectados."),
        );
    } else if movement_mode == MovementMode::SingleMonitor {
        let monitors = enumerate_desktop_monitors();
        if monitors.is_empty() {
            muted(
                ui,
                &p,
                tr("Todos los chibis se mantendrán únicamente en tu pantalla principal."),
            );
        } else {
            muted(
                ui,
                &p,
                tr("Elige en qué pantalla específica se quedarán tu chibi y los de Chibi Link:"),
            );
            ui.horizontal_wrapped(|ui| {
                for mon in &monitors {
                    let label = if mon.is_primary {
                        trf(
                            "Pantalla {0} ({1}×{2} · Principal)",
                            &[&(mon.index + 1), &mon.width(), &mon.height()],
                        )
                    } else {
                        trf(
                            "Pantalla {0} ({1}×{2})",
                            &[&(mon.index + 1), &mon.width(), &mon.height()],
                        )
                    };
                    let selected = monitor_idx == mon.index
                        || (monitor_idx >= monitors.len() && mon.index == 0);
                    if chip(ui, &p, &label, selected, false).clicked() {
                        monitor_idx = mon.index;
                        changed = true;
                    }
                }
            });
        }
    } else if movement_mode == MovementMode::CustomZone {
        muted(
            ui,
            &p,
            tr("Limita el movimiento de todos los chibis a un rectángulo invisible: puedes dibujarlo con el mouse directamente en pantalla o en el mapa de abajo."),
        );
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if cfg!(target_os = "windows")
                && ui
                    .add_enabled_ui(!cx.is_busy(), |ui| {
                        primary(ui, &p, tr("Seleccionar zona con el mouse"))
                    })
                    .inner
                    .clicked()
            {
                cx.background(tr("Selecciona la zona en tu pantalla…"), move || {
                    Event::ZonePicked(pick_screen_zone_interactive())
                });
            }
            if ui.small_button(tr("Esquina derecha")).clicked() {
                zone = MovementZone {
                    left: 1200,
                    top: 400,
                    right: 1920,
                    bottom: 1080,
                };
                changed = true;
            }
            if ui.small_button(tr("Borde inferior")).clicked() {
                zone = MovementZone {
                    left: 0,
                    top: 680,
                    right: 1920,
                    bottom: 1080,
                };
                changed = true;
            }
            if ui.small_button(tr("Centro")).clicked() {
                zone = MovementZone {
                    left: 480,
                    top: 240,
                    right: 1440,
                    bottom: 840,
                };
                changed = true;
            }
        });
        ui.add_space(6.0);

        // Cross-platform interactive desktop mini-map: drag directly with the mouse to draw the zone!
        let monitors = enumerate_desktop_monitors();
        let (desk_l, desk_t, desk_r, desk_b) = if monitors.is_empty() {
            (0, 0, 1920, 1080)
        } else {
            (
                monitors.iter().map(|m| m.left).min().unwrap_or(0),
                monitors.iter().map(|m| m.top).min().unwrap_or(0),
                monitors.iter().map(|m| m.right).max().unwrap_or(1920),
                monitors.iter().map(|m| m.bottom).max().unwrap_or(1080),
            )
        };
        let desk_w = (desk_r - desk_l).max(640) as f32;
        let desk_h = (desk_b - desk_t).max(360) as f32;
        let map_w = ui.available_width().min(440.0);
        let map_h = (map_w * (desk_h / desk_w)).clamp(95.0, 175.0);
        let (map_rect, map_resp) =
            ui.allocate_exact_size(egui::vec2(map_w, map_h), egui::Sense::click_and_drag());
        let painter = ui.painter_at(map_rect);
        painter.rect_filled(map_rect, egui::CornerRadius::same(10), color(p.bg));
        painter.rect_stroke(
            map_rect,
            egui::CornerRadius::same(10),
            egui::Stroke::new(1.0_f32, color(p.border)),
            egui::StrokeKind::Inside,
        );

        let to_map = |dx: i32, dy: i32| -> egui::Pos2 {
            let nx = ((dx - desk_l) as f32 / desk_w).clamp(0.0, 1.0);
            let ny = ((dy - desk_t) as f32 / desk_h).clamp(0.0, 1.0);
            egui::Pos2::new(
                map_rect.left() + 6.0 + nx * (map_w - 12.0),
                map_rect.top() + 6.0 + ny * (map_h - 12.0),
            )
        };
        let to_desk = |pt: egui::Pos2| -> (i32, i32) {
            let nx = ((pt.x - (map_rect.left() + 6.0)) / (map_w - 12.0).max(1.0)).clamp(0.0, 1.0);
            let ny = ((pt.y - (map_rect.top() + 6.0)) / (map_h - 12.0).max(1.0)).clamp(0.0, 1.0);
            (
                desk_l + (nx * desk_w).round() as i32,
                desk_t + (ny * desk_h).round() as i32,
            )
        };

        // Draw each monitor silhouette
        if monitors.is_empty() {
            let mr = egui::Rect::from_two_pos(to_map(desk_l, desk_t), to_map(desk_r, desk_b));
            painter.rect_filled(mr, egui::CornerRadius::same(4), color(p.surface));
            painter.rect_stroke(
                mr,
                egui::CornerRadius::same(4),
                egui::Stroke::new(1.0_f32, color(p.border)),
                egui::StrokeKind::Inside,
            );
        } else {
            for mon in &monitors {
                let mr =
                    egui::Rect::from_two_pos(to_map(mon.left, mon.top), to_map(mon.right, mon.bottom));
                painter.rect_filled(mr, egui::CornerRadius::same(4), color(p.surface));
                painter.rect_stroke(
                    mr,
                    egui::CornerRadius::same(4),
                    egui::Stroke::new(1.0_f32, color(p.border)),
                    egui::StrokeKind::Inside,
                );
                painter.text(
                    egui::Pos2::new(mr.left() + 6.0, mr.top() + 4.0),
                    egui::Align2::LEFT_TOP,
                    format!("{}", mon.index + 1),
                    egui::FontId::proportional(11.0),
                    color(p.text_muted),
                );
            }
        }

        // Interactive click-and-drag directly on the mini-map!
        let drag_id = ui.id().with("zone_map_drag_origin");
        if map_resp.drag_started() {
            if let Some(pos) = map_resp.interact_pointer_pos() {
                ui.ctx().data_mut(|d| d.insert_temp(drag_id, pos));
            }
        }
        if map_resp.dragged() {
            if let (Some(origin), Some(cur)) = (
                ui.ctx().data(|d| d.get_temp::<egui::Pos2>(drag_id)),
                map_resp.interact_pointer_pos(),
            ) {
                let (x0, y0) = to_desk(origin);
                let (x1, y1) = to_desk(cur);
                let l = x0.min(x1);
                let r = x0.max(x1);
                let t = y0.min(y1);
                let b = y0.max(y1);
                if r - l >= 40 && b - t >= 40 {
                    zone = MovementZone {
                        left: l,
                        top: t,
                        right: r,
                        bottom: b,
                    };
                    changed = true;
                }
            }
        }

        // Draw active invisible zone highlight
        let zr = egui::Rect::from_two_pos(
            to_map(zone.left.min(zone.right), zone.top.min(zone.bottom)),
            to_map(zone.left.max(zone.right), zone.top.max(zone.bottom)),
        );
        painter.rect_filled(
            zr,
            egui::CornerRadius::same(4),
            color(p.accent).gamma_multiply(0.28),
        );
        painter.rect_stroke(
            zr,
            egui::CornerRadius::same(4),
            egui::Stroke::new(2.0_f32, color(p.accent)),
            egui::StrokeKind::Inside,
        );
        painter.text(
            zr.center(),
            egui::Align2::CENTER_CENTER,
            format!("{}×{}", (zone.right - zone.left).abs(), (zone.bottom - zone.top).abs()),
            egui::FontId::proportional(11.0),
            color(p.text),
        );

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(tr("Izquierda"));
            changed |= ui
                .add(egui::DragValue::new(&mut zone.left).speed(8).suffix(" px"))
                .changed();
            ui.label(tr("Derecha"));
            changed |= ui
                .add(egui::DragValue::new(&mut zone.right).speed(8).suffix(" px"))
                .changed();
            ui.label(tr("Arriba"));
            changed |= ui
                .add(egui::DragValue::new(&mut zone.top).speed(8).suffix(" px"))
                .changed();
            ui.label(tr("Abajo"));
            changed |= ui
                .add(egui::DragValue::new(&mut zone.bottom).speed(8).suffix(" px"))
                .changed();
        });
    }
    ui.add_space(6.0);

    changed |= ui
        .checkbox(&mut auto_music, tr("Detectar música"))
        .changed();
    changed |= ui
        .checkbox(&mut auto_activity, tr("Detectar juegos, series y estudio"))
        .changed();
    if ui
        .checkbox(&mut auto_move, tr("Movimiento automático"))
        .changed()
    {
        if !auto_move {
            movement_mode = MovementMode::Stationary;
        } else if movement_mode == MovementMode::Stationary {
            movement_mode = MovementMode::MultiMonitor;
        }
        changed = true;
    }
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
            s.movement_mode = movement_mode;
            s.movement_monitor_index = monitor_idx;
            s.movement_zone = zone;
            s.always_on_top = always_on_top;
            s.gravity = gravity;
            s.show_bubbles = show_bubbles;
        });
    }
}

impl Performance {
    fn personality_traits_card(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let p = cx.palette();
        ui.set_width(ui.available_width());
        let char_id = cx.settings.active_character.clone();
        if self
            .cached_char_meta
            .as_ref()
            .is_none_or(|(id, _, _)| id != &char_id)
        {
            let found = discover_characters(&cx.characters_dir)
                .into_iter()
                .find(|c| c.id == char_id);
            let meta = match found {
                Some(entry) => {
                    let traits = std::fs::read_to_string(entry.dir.join("character.toml"))
                        .ok()
                        .and_then(|raw| {
                            toml::from_str::<chibi_companion::character::CharacterManifest>(&raw)
                                .ok()
                        })
                        .map(|m| m.personality)
                        .unwrap_or_default();
                    (char_id.clone(), entry.name, traits)
                }
                None => (char_id.clone(), char_id.clone(), PersonalityTraits::default()),
            };
            self.cached_char_meta = Some(meta);
        }
        let (_, char_name, default_traits) = self
            .cached_char_meta
            .as_ref()
            .cloned()
            .unwrap_or_else(|| (char_id.clone(), char_id.clone(), PersonalityTraits::default()));
        let mut traits = cx
            .settings
            .personality_overrides
            .get(&char_id)
            .copied()
            .unwrap_or(default_traits)
            .clamped();

        ui.horizontal_wrapped(|ui| {
            section(ui, tr("Personalidad y dinamismo del chibi"));
            muted(ui, &p, format!("· {char_name}"));
        });
        muted(
            ui,
            &p,
            tr("Define qué acciones hace con más frecuencia este chibi (correr, descansar, bailar, curiosear o hablar) y también guía el tono de la IA."),
        );
        ui.add_space(6.0);

        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            for (label, preset) in [
                (tr("Equilibrado"), PersonalityTraits::balanced()),
                (tr("Energético"), PersonalityTraits::energetic()),
                (tr("Tranquilo / Dormilón"), PersonalityTraits::cozy()),
                (tr("Curioso"), PersonalityTraits::curious()),
                (tr("Tsundere"), PersonalityTraits::tsundere()),
            ] {
                let selected = traits == preset;
                if chip(ui, &p, label, selected, false).clicked() {
                    traits = preset;
                    changed = true;
                }
            }
            if cx.settings.personality_overrides.contains_key(&char_id)
                && ui.small_button(tr("Restablecer")).clicked()
            {
                cx.update_settings(|s| {
                    s.personality_overrides.remove(&char_id);
                });
                return;
            }
        });
        ui.add_space(6.0);

        egui::Grid::new("personality_traits_grid")
            .num_columns(2)
            .spacing([20.0, 6.0])
            .show(ui, |ui| {
                ui.label(tr("Energía (moverse, correr, saltar)"));
                changed |= ui
                    .add(Slider::new(&mut traits.energy, 0..=100).suffix("%"))
                    .changed();
                ui.end_row();

                ui.label(tr("Juguetón (guiños, bailes, travesuras)"));
                changed |= ui
                    .add(Slider::new(&mut traits.playfulness, 0..=100).suffix("%"))
                    .changed();
                ui.end_row();

                ui.label(tr("Cariño (saludos, sonrojos, mimos)"));
                changed |= ui
                    .add(Slider::new(&mut traits.affection, 0..=100).suffix("%"))
                    .changed();
                ui.end_row();

                ui.label(tr("Curiosidad (espiar, observar actividad)"));
                changed |= ui
                    .add(Slider::new(&mut traits.curiosity, 0..=100).suffix("%"))
                    .changed();
                ui.end_row();

                ui.label(tr("Conversador (frecuencia de frases e IA)"));
                changed |= ui
                    .add(Slider::new(&mut traits.chattiness, 0..=100).suffix("%"))
                    .changed();
                ui.end_row();
            });

        if changed {
            let clamped = traits.clamped();
            cx.update_settings(|s| {
                s.personality_overrides.insert(char_id.clone(), clamped);
            });
        }
    }
}

fn bubble_duration_card(ui: &mut Ui, cx: &mut Cx) {
    let p = cx.palette();
    ui.set_width(ui.available_width());
    section(ui, tr("Duración de mensajes y notificaciones"));
    muted(
        ui,
        &p,
        tr("Ajusta cuánto tiempo permanecen en pantalla los globos del chibi y los avisos (los mensajes largos se extienden automáticamente para facilitar la lectura)."),
    );
    ui.add_space(6.0);
    let mut scale = cx.settings.effective_bubble_duration_scale();
    ui.horizontal_wrapped(|ui| {
        for (val, label) in [
            (0.7f32, tr("Rápido (0.7x)")),
            (1.0, tr("Normal (1.0x)")),
            (1.5, tr("Cómodo (1.5x)")),
            (2.0, tr("Lento (2.0x)")),
            (2.5, tr("Muy lento (2.5x)")),
        ] {
            let selected = (scale - val).abs() < 0.06;
            if chip(ui, &p, label, selected, false).clicked() {
                cx.update_settings(|s| s.bubble_duration_scale = val);
                scale = val;
            }
        }
    });
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(tr("Velocidad de lectura"));
        if ui
            .add(
                egui::Slider::new(&mut scale, 0.5..=3.0)
                    .step_by(0.1)
                    .suffix("x"),
            )
            .changed()
        {
            cx.update_settings(|s| s.bubble_duration_scale = scale);
        }
    });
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
            settings_section: SettingsSection::General,
            llm_draft: LlmConfig::default(),
            llm_show_keys: HashSet::new(),
            llm_expanded: HashSet::new(),
            llm_statuses: HashMap::new(),
            llm_pending: Default::default(),
            llm_checking: None,
            llm_models: HashMap::new(),
            llm_list_pending: None,
            ai_character: true,
            ai_games: llm::GameHistory::load().names,
            ai_disclaimer_open: false,
            ai_disclaimer_enables_screen: false,
            cached_char_meta: None,
        };
        view.sync(&base, &eco);
        assert_eq!(view.draft, eco);
        view.draft.idle_fps = 7;
        view.sync(&eco, &base);
        assert_eq!(view.draft.idle_fps, 7);
    }
}
