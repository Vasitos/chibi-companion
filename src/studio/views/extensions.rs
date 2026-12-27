//! Mihon-style Extensions Explorer: browse the official GitHub Releases catalog
//! and user-added external catalogs (HTTPS URLs or local `.json` manifests),
//! and install `.chibipack` characters with 1-click SHA-256 verification.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};

use chibi_companion::calendar::days_in_month;
use chibi_companion::character::{discover_characters, load_manifest};
use chibi_companion::chibipack::{self, PackMeta};
use chibi_companion::extensions::{
    auto_update, install_extension, is_newer_version, load_catalog, update_extension,
    ExtensionCatalog, ExtensionEntry, ExtensionGroup, OFFICIAL_CATALOG_URL,
};
use chibi_companion::i18n::{tr, trf};
use chibi_companion::plugin_host;
use chibi_companion::sound::{play_installed_sound_pack, play_sound_pack_manifest, SoundEvent};
use chibi_companion::sound_packs;
use chibi_companion::theme::parse_hex_rgb;
use chibi_companion::theme_packs;
use chibi_companion::weather::{self, WeatherSnapshot};
use eframe::egui::{self, RichText, Ui};

use crate::studio::theme_bridge::{color, success, warning};
use crate::studio::widgets::{badge, card, chip, muted, primary, section, text_field, title};
use crate::studio::{Cx, Purpose};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ExtTab {
    #[default]
    Characters,
    Themes,
    Sounds,
    Modules,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InstallKind {
    New,
    Update,
    /// Back to an older version.
    Restore,
}

enum BgMsg {
    CatalogsLoaded {
        catalogs: Vec<(String, Result<ExtensionCatalog, String>)>,
        /// Characters that were updated without asking.
        updated: Vec<PackMeta>,
    },
    Installed {
        kind: InstallKind,
        result: Result<PackMeta, String>,
    },
    WeatherChecked(Result<WeatherSnapshot, String>),
}

pub struct Extensions {
    tab: ExtTab,
    catalogs: Vec<(String, Result<ExtensionCatalog, String>)>,
    loading: bool,
    installing_id: Option<String>,
    new_repo_input: String,
    rx: Option<Receiver<BgMsg>>,
    initialized: bool,
    pending_updates: Vec<(String, String, String)>,
    /// Installed characters that are not as they were published.
    edited: HashSet<String>,
    banner_dismissed: bool,
    weather_checking: bool,
    weather_preview: Option<Result<WeatherSnapshot, String>>,
    weather_city_draft: String,
    weather_city_synced: bool,
}

impl Default for Extensions {
    fn default() -> Self {
        Self {
            tab: ExtTab::Characters,
            catalogs: Vec::new(),
            loading: false,
            installing_id: None,
            new_repo_input: String::new(),
            rx: None,
            initialized: false,
            pending_updates: Vec::new(),
            edited: HashSet::new(),
            banner_dismissed: false,
            weather_checking: false,
            weather_preview: None,
            weather_city_draft: String::new(),
            weather_city_synced: false,
        }
    }
}

impl Extensions {
    pub fn pending_updates(&self) -> &[(String, String, String)] {
        &self.pending_updates
    }

    pub fn banner_visible(&self) -> bool {
        !self.banner_dismissed && !self.pending_updates.is_empty()
    }

    pub fn dismiss_banner(&mut self) {
        self.banner_dismissed = true;
    }

    pub fn refresh_pending_updates(&mut self, characters_dir: &std::path::Path, held: &[String]) {
        let mut installed = installed_versions(characters_dir);
        self.edited = self
            .catalogs
            .iter()
            .filter_map(|(_, res)| res.as_ref().ok())
            .flat_map(|cat| &cat.extensions)
            .filter(|e| !e.known_hashes.is_empty() && installed.contains_key(&e.id))
            .filter(|e| {
                chibipack::content_hash(&characters_dir.join(&e.id))
                    .is_ok_and(|hash| !e.known_hashes.contains(&hash))
            })
            .map(|e| e.id.clone())
            .collect();
        installed.retain(|id, _| !held.contains(id));
        let mut updates = Vec::new();
        for (_, res) in &self.catalogs {
            if let Ok(cat) = res {
                for ext in &cat.extensions {
                    if let Some(cur) = installed.get(&ext.id) {
                        if is_newer_version(cur, &ext.version) {
                            updates.push((ext.name.clone(), cur.clone(), ext.version.clone()));
                        }
                    }
                }
            }
        }
        self.pending_updates = updates;
    }

    pub fn has_pending_work(&self) -> bool {
        self.loading || self.installing_id.is_some() || !self.new_repo_input.is_empty()
    }

    /// Returns the characters whose files were replaced.
    pub fn poll_bg(&mut self, cx: &mut Cx) -> Vec<String> {
        let mut replaced = Vec::new();
        let mut finished = false;
        let msgs: Vec<BgMsg> = self
            .rx
            .as_ref()
            .map(|rx| std::iter::from_fn(|| rx.try_recv().ok()).collect())
            .unwrap_or_default();
        for msg in msgs {
            match msg {
                BgMsg::CatalogsLoaded { catalogs, updated } => {
                    self.catalogs = catalogs;
                    if !updated.is_empty() {
                        cx.gallery_dirty = true;
                        // Saving makes the pet look at its files again.
                        cx.update_settings(|_| {});
                        cx.toast(match &updated[..] {
                            [one] => trf("«{0}» actualizado a v{1}", &[&one.name, &one.version]),
                            many => trf("{0} personajes actualizados", &[&many.len()]),
                        });
                        replaced.extend(updated.into_iter().map(|meta| meta.id));
                    }
                    self.refresh_pending_updates(&cx.characters_dir, &cx.settings.held_characters);
                    if self.pending_updates.len() == 1 {
                        let (name, cur, next) = &self.pending_updates[0];
                        cx.toast(trf(
                            "Actualización disponible para «{0}» (v{1} → v{2})",
                            &[name, cur, next],
                        ));
                    } else if self.pending_updates.len() > 1 {
                        cx.toast(trf(
                            "Hay {0} actualizaciones de personajes disponibles",
                            &[&self.pending_updates.len()],
                        ));
                    }
                    self.loading = false;
                    finished = true;
                }
                BgMsg::Installed { kind, result } => {
                    self.installing_id = None;
                    finished = true;
                    match result {
                        Ok(meta) => {
                            cx.gallery_dirty = true;
                            cx.update_settings(|s| {
                                s.held_characters.retain(|id| *id != meta.id);
                                if kind == InstallKind::Restore {
                                    s.held_characters.push(meta.id.clone());
                                }
                            });
                            self.refresh_pending_updates(
                                &cx.characters_dir,
                                &cx.settings.held_characters,
                            );
                            let text = match kind {
                                InstallKind::New => "«{0}» instalado desde extensiones",
                                InstallKind::Update => "«{0}» actualizado a v{1}",
                                InstallKind::Restore => {
                                    "«{0}» volvió a la v{1} y se quedará ahí hasta que pulses Actualizar"
                                }
                            };
                            cx.toast(trf(text, &[&meta.name, &meta.version]));
                            replaced.push(meta.id);
                        }
                        Err(e) => cx.error(e),
                    }
                }
                BgMsg::WeatherChecked(res) => {
                    self.weather_checking = false;
                    self.weather_preview = Some(res);
                    finished = true;
                }
            }
        }
        if finished && !self.loading && self.installing_id.is_none() && !self.weather_checking {
            self.rx = None;
        }
        replaced
    }

    /// With `auto`, characters with a newer official version are updated too, except the
    /// ones it lists.
    pub fn refresh_catalogs(&mut self, cx: &Cx, auto: Option<Vec<String>>, ctx: egui::Context) {
        if self.loading || self.installing_id.is_some() {
            return;
        }
        self.initialized = true;
        let characters_dir = cx.characters_dir.clone();
        let mut sources = vec![OFFICIAL_CATALOG_URL.to_string()];
        for repo in &cx.settings.extension_repos {
            let trimmed = repo.trim();
            if !trimmed.is_empty() && !sources.iter().any(|s| s == trimmed) {
                sources.push(trimmed.to_string());
            }
        }
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.loading = true;
        std::thread::spawn(move || {
            let mut results = Vec::with_capacity(sources.len());
            for src in sources {
                let res = load_catalog(&src);
                results.push((src, res));
            }
            // The official catalog always goes first.
            let updated = match (&auto, results.first()) {
                (Some(held), Some((_, Ok(official)))) => auto_update(official, &characters_dir, held),
                _ => Vec::new(),
            };
            let _ = tx.send(BgMsg::CatalogsLoaded {
                catalogs: results,
                updated,
            });
            ctx.request_repaint();
        });
    }

    fn start_install(
        &mut self,
        entry: ExtensionEntry,
        characters_dir: PathBuf,
        kind: InstallKind,
        ctx: egui::Context,
    ) {
        if self.installing_id.is_some() {
            return;
        }
        let id = entry.id.clone();
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.installing_id = Some(id.clone());
        std::thread::spawn(move || {
            let result = match kind {
                InstallKind::New => install_extension(&entry, &characters_dir),
                _ => update_extension(&entry, &characters_dir),
            };
            let _ = tx.send(BgMsg::Installed { kind, result });
            ctx.request_repaint();
        });
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        if !self.initialized {
            self.refresh_catalogs(cx, None, ui.ctx().clone());
        }

        let p = cx.palette();
        if !self.weather_city_synced {
            self.weather_city_draft = cx.settings.weather.city.clone();
            self.weather_city_synced = true;
        }

        ui.horizontal_wrapped(|ui| {
            title(
                ui,
                &p,
                tr("Extensiones"),
                tr("Personajes, temas independientes, packs de sonidos y módulos opcionales"),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                match self.tab {
                    ExtTab::Characters => {
                        let busy = self.loading || self.installing_id.is_some();
                        if ui
                            .add_enabled(!busy, egui::Button::new(tr("Actualizar catálogo")))
                            .clicked()
                        {
                            self.refresh_catalogs(cx, None, ui.ctx().clone());
                        }
                        if ui
                            .add_enabled(
                                !cx.is_busy(),
                                egui::Button::new(tr("Importar .chibipack")),
                            )
                            .clicked()
                        {
                            let dialog = rfd::AsyncFileDialog::new()
                                .set_title(tr("Importar personaje"))
                                .add_filter("Chibi pack", &[chibipack::EXTENSION]);
                            cx.pick(Purpose::ImportPack, dialog.pick_file());
                        }
                    }
                    ExtTab::Themes => {
                        if ui
                            .add_enabled(
                                !cx.is_busy(),
                                egui::Button::new(tr("Importar .chibitheme")),
                            )
                            .clicked()
                        {
                            let dialog = rfd::AsyncFileDialog::new()
                                .set_title(tr("Importar tema independiente"))
                                .add_filter("Chibi theme", &[theme_packs::EXTENSION, "toml"]);
                            cx.pick(Purpose::ImportThemePack, dialog.pick_file());
                        }
                    }
                    ExtTab::Sounds => {
                        if ui
                            .add_enabled(
                                !cx.is_busy(),
                                egui::Button::new(tr("Importar .chibisound")),
                            )
                            .clicked()
                        {
                            let dialog = rfd::AsyncFileDialog::new()
                                .set_title(tr("Importar pack de sonidos"))
                                .add_filter("Chibi sound", &[sound_packs::EXTENSION]);
                            cx.pick(Purpose::ImportSoundPack, dialog.pick_file());
                        }
                    }
                    ExtTab::Modules => {
                        if ui
                            .add_enabled(
                                !cx.is_busy(),
                                egui::Button::new(tr("Importar .chibiext")),
                            )
                            .clicked()
                        {
                            let dialog = rfd::AsyncFileDialog::new()
                                .set_title(tr("Importar plugin"))
                                .add_filter("Chibi extension", &[plugin_host::EXTENSION, "toml"]);
                            cx.pick(Purpose::ImportPlugin, dialog.pick_file());
                        }
                    }
                }
            });
        });
        ui.add_space(8.0);

        ui.horizontal_wrapped(|ui| {
            let tabs = [
                (ExtTab::Characters, tr("Personajes"), !self.pending_updates.is_empty()),
                (ExtTab::Themes, tr("Temas"), cx.settings.active_theme_pack.is_some()),
                (ExtTab::Sounds, tr("Sonidos"), cx.settings.active_sound_pack.is_some()),
                (
                    ExtTab::Modules,
                    tr("Módulos"),
                    cx.settings.wellness.enabled || cx.settings.weather.enabled,
                ),
            ];
            for (t, label, marked) in tabs {
                if chip(ui, &p, label, self.tab == t, marked).clicked() {
                    self.tab = t;
                }
            }
        });
        ui.add_space(10.0);

        if self.tab != ExtTab::Characters {
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .show(ui, |ui| {
                    ui.set_max_width(ui.available_width().min(940.0) - 8.0);
                    match self.tab {
                        ExtTab::Themes => self.ui_themes(ui, cx),
                        ExtTab::Sounds => self.ui_sounds(ui, cx),
                        ExtTab::Modules => self.ui_modules(ui, cx),
                        ExtTab::Characters => {}
                    }
                });
            return;
        }

        let installed = installed_versions(&cx.characters_dir);

        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(940.0) - 8.0);

                // External sources card (Mihon-style repo URLs or local JSON files)
                card(&p).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    section(ui, tr("Fuentes de extensiones"));
                    muted(
                        ui,
                        &p,
                        tr("El catálogo oficial de GitHub Releases siempre está incluido. Puedes añadir más fuentes por URL HTTPS o ruta a un archivo .json."),
                    );
                    ui.add_space(4.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(tr("Aviso: Vasitos no se hace responsable del contenido, seguridad o uso de extensiones o enlaces de terceros."))
                                .small()
                                .color(warning(&p)),
                        )
                        .wrap(),
                    );
                    ui.add_space(6.0);
                    text_field(
                        ui,
                        &p,
                        tr("URL HTTPS o archivo local .json"),
                        &mut self.new_repo_input,
                    );
                    ui.horizontal(|ui| {
                        let can_add = !self.new_repo_input.trim().is_empty();
                        if ui
                            .add_enabled(can_add, egui::Button::new(tr("Agregar fuente")))
                            .clicked()
                        {
                            let src = self.new_repo_input.trim().to_string();
                            if cx.update_settings(|s| {
                                if !s.extension_repos.iter().any(|r| r == &src) {
                                    s.extension_repos.push(src);
                                }
                            }) {
                                self.new_repo_input.clear();
                                cx.toast(tr("Fuente agregada"));
                                self.refresh_catalogs(cx, None, ui.ctx().clone());
                            }
                        }
                    });
                    if !cx.settings.extension_repos.is_empty() {
                        ui.add_space(6.0);
                        let mut remove_idx = None;
                        for (idx, repo) in cx.settings.extension_repos.iter().enumerate() {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(repo).small().color(color(p.text_muted)));
                                if ui.small_button(tr("Quitar")).clicked() {
                                    remove_idx = Some(idx);
                                }
                            });
                        }
                        if let Some(idx) = remove_idx {
                            if cx.update_settings(|s| {
                                if idx < s.extension_repos.len() {
                                    s.extension_repos.remove(idx);
                                }
                            }) {
                                self.refresh_catalogs(cx, None, ui.ctx().clone());
                            }
                        }
                    }
                });

                ui.add_space(10.0);

                if self.loading {
                    card(&p).show(ui, |ui| {
                        ui.label(tr("Cargando catálogo de extensiones…"));
                    });
                    return;
                }

                let mut to_install: Option<(ExtensionEntry, InstallKind)> = None;
                for (source, result) in &self.catalogs {
                    card(&p).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        match result {
                            Ok(cat) => {
                                let is_official = source == OFFICIAL_CATALOG_URL;
                                ui.horizontal_wrapped(|ui| {
                                    section(ui, &cat.repo_name);
                                    if !cat.release_tag.is_empty() {
                                        badge(ui, &cat.release_tag, color(p.accent));
                                    }
                                    if !is_official {
                                        badge(ui, tr("Terceros"), warning(&p));
                                    }
                                });
                                if !is_official {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(tr("Fuente externa: Vasitos no se hace responsable de las extensiones instaladas desde este enlace."))
                                                .small()
                                                .color(warning(&p)),
                                        )
                                        .wrap(),
                                    );
                                }
                                if cat.extensions.is_empty() {
                                    muted(ui, &p, tr("Este catálogo no tiene personajes todavía."));
                                }
                                let char_exts: Vec<&ExtensionEntry> = cat
                                    .extensions
                                    .iter()
                                    .filter(|e| e.kind.is_empty() || e.kind == "character")
                                    .collect();
                                for group in ExtensionGroup::ALL {
                                    let members: Vec<&ExtensionEntry> = char_exts
                                        .iter()
                                        .copied()
                                        .filter(|e| e.effective_group() == group)
                                        .collect();
                                    if members.is_empty() {
                                        continue;
                                    }
                                    ui.add_space(10.0);
                                    ui.horizontal_wrapped(|ui| {
                                        let g_color = match group {
                                            ExtensionGroup::DefaultCompanions => color(p.accent),
                                            ExtensionGroup::Official => success(&p),
                                            ExtensionGroup::Unofficial => warning(&p),
                                        };
                                        badge(ui, group.display_name(), g_color);
                                        muted(ui, &p, format!("({})", members.len()));
                                    });
                                    for ext in members {
                                        ui.add_space(6.0);
                                        ui.separator();
                                        ui.add_space(6.0);
                                        let row_w = ui.available_width();
                                        let action_w = 128.0_f32.min((row_w * 0.34).max(96.0));
                                        let info_w = (row_w - action_w - 18.0).max(160.0);
                                        ui.horizontal(|ui| {
                                            ui.allocate_ui_with_layout(
                                                egui::vec2(info_w, 0.0),
                                                egui::Layout::top_down(egui::Align::Min),
                                                |ui| {
                                                    ui.set_max_width(info_w);
                                                    ui.spacing_mut().item_spacing.y = 5.0;
                                                    ui.horizontal_wrapped(|ui| {
                                                        ui.spacing_mut().item_spacing =
                                                            egui::vec2(6.0, 4.0);
                                                        ui.label(
                                                            RichText::new(&ext.name)
                                                                .size(16.0)
                                                                .strong()
                                                                .color(color(p.text)),
                                                        );
                                                        if !ext.skins.is_empty() {
                                                            badge(
                                                                ui,
                                                                &trf(
                                                                    "{0} skins",
                                                                    &[&ext.skins.len()],
                                                                ),
                                                                color(p.accent),
                                                            );
                                                        }
                                                        if !ext.theme_name.trim().is_empty() {
                                                            badge(
                                                                ui,
                                                                &trf(
                                                                    "Tema: {0}",
                                                                    &[&ext.theme_name],
                                                                ),
                                                                color(p.accent_hover),
                                                            );
                                                        }
                                                        if !ext.license_name.trim().is_empty() {
                                                            let resp = badge(
                                                                ui,
                                                                &ext.license_name,
                                                                color(p.text_muted),
                                                            );
                                                            if !ext.license_summary.trim().is_empty()
                                                            {
                                                                resp.on_hover_text(
                                                                    &ext.license_summary,
                                                                );
                                                            }
                                                        }
                                                    });
                                                    let mb = (ext.size_bytes as f64)
                                                        / (1024.0 * 1024.0);
                                                    let by_author =
                                                        trf("por {0}", &[&ext.author]);
                                                    let meta_line = format!(
                                                        "{by_author} · v{} · {} sprites · {:.1} MB",
                                                        ext.version, ext.sprite_count, mb
                                                    );
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(meta_line)
                                                                .small()
                                                                .color(color(p.text_muted)),
                                                        )
                                                        .wrap(),
                                                    );
                                                    if !ext.description.is_empty() {
                                                        ui.add(
                                                            egui::Label::new(
                                                                RichText::new(&ext.description)
                                                                    .small()
                                                                    .color(color(p.text_muted)),
                                                            )
                                                            .wrap(),
                                                        );
                                                    }
                                                },
                                            );
                                            ui.add_space(10.0);
                                            ui.allocate_ui_with_layout(
                                                egui::vec2(action_w, 0.0),
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    let cur_ver = installed.get(&ext.id);
                                                    let has_update = cur_ver.is_some_and(|v| {
                                                        is_newer_version(v, &ext.version)
                                                    });
                                                    if self.installing_id.as_deref()
                                                        == Some(ext.id.as_str())
                                                    {
                                                        muted(
                                                            ui,
                                                            &p,
                                                            if has_update {
                                                                tr("Actualizando…")
                                                            } else {
                                                                tr("Instalando…")
                                                            },
                                                        );
                                                    } else if has_update {
                                                        let enabled = self.installing_id.is_none();
                                                        ui.vertical(|ui| {
                                                            ui.spacing_mut().item_spacing.y = 4.0;
                                                            if let Some(v) = cur_ver {
                                                                badge(
                                                                    ui,
                                                                    &format!(
                                                                        "v{v} → v{}",
                                                                        ext.version
                                                                    ),
                                                                    warning(&p),
                                                                );
                                                            }
                                                            if ui
                                                                .add_enabled_ui(enabled, |ui| {
                                                                    primary(
                                                                        ui,
                                                                        &p,
                                                                        tr("Actualizar"),
                                                                    )
                                                                })
                                                                .inner
                                                                .clicked()
                                                            {
                                                                to_install = Some((
                                                                    ext.clone(),
                                                                    InstallKind::Update,
                                                                ));
                                                            }
                                                            other_versions(
                                                                ui,
                                                                ext,
                                                                cur_ver,
                                                                enabled,
                                                                &mut to_install,
                                                            );
                                                            if self.edited.contains(&ext.id) {
                                                                ui.label(
                                                                    RichText::new(tr(
                                                                        "Perderás tus cambios",
                                                                    ))
                                                                    .small()
                                                                    .color(warning(&p)),
                                                                );
                                                            }
                                                        });
                                                    } else if let Some(v) = cur_ver {
                                                        let enabled = self.installing_id.is_none();
                                                        ui.vertical(|ui| {
                                                            ui.spacing_mut().item_spacing.y = 4.0;
                                                            badge(
                                                                ui,
                                                                &trf("Instalado · v{0}", &[v]),
                                                                success(&p),
                                                            );
                                                            other_versions(
                                                                ui,
                                                                ext,
                                                                cur_ver,
                                                                enabled,
                                                                &mut to_install,
                                                            );
                                                            if self.edited.contains(&ext.id)
                                                                && !ext.versions.is_empty()
                                                            {
                                                                muted(
                                                                    ui,
                                                                    &p,
                                                                    tr("Tiene cambios tuyos"),
                                                                );
                                                            }
                                                        });
                                                    } else {
                                                        let enabled = self.installing_id.is_none();
                                                        if ui
                                                            .add_enabled_ui(enabled, |ui| {
                                                                primary(ui, &p, tr("Descargar"))
                                                            })
                                                            .inner
                                                            .clicked()
                                                        {
                                                            to_install = Some((
                                                                ext.clone(),
                                                                InstallKind::New,
                                                            ));
                                                        }
                                                    }
                                                },
                                            );
                                        });
                                    }
                                }
                            }
                            Err(err) => {
                                section(ui, source);
                                muted(ui, &p, err);
                            }
                        }
                    });
                    ui.add_space(8.0);
                }

                if let Some((ext, kind)) = to_install {
                    self.start_install(ext, cx.characters_dir.clone(), kind, ui.ctx().clone());
                }
            });
    }

    fn ui_themes(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let p = cx.palette();
        let themes_root = theme_packs::themes_dir();
        let installed = theme_packs::discover_theme_packs(&themes_root);
        let active_id = cx.settings.active_theme_pack.clone();

        card(&p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                section(ui, tr("Packs de temas independientes"));
                if active_id.is_some()
                    && ui.button(tr("Volver al tema del personaje")).clicked()
                {
                    cx.update_settings(|s| s.active_theme_pack = None);
                    cx.toast(tr("Usando el tema del personaje o la paleta base"));
                }
            });
            muted(
                ui,
                &p,
                tr("Aplica paletas, motivos animados y tipografías a cualquier chibi. Al cambiar de tema, el anterior se libera de memoria."),
            );
        });
        ui.add_space(10.0);

        // Merge curated catalog + any user-imported theme packs
        let mut catalog = theme_packs::builtin_catalog();
        for inst in &installed {
            if !catalog.iter().any(|c| c.id == inst.manifest.id) {
                catalog.push(inst.manifest.clone());
            }
        }

        for item in catalog {
            let is_installed = installed.iter().any(|i| i.manifest.id == item.id);
            let is_active = active_id.as_deref() == Some(item.id.as_str());
            card(&p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(&item.name).size(15.5).strong());
                            if is_active {
                                badge(ui, tr("Activo"), success(&p));
                            } else if is_installed {
                                badge(ui, tr("Instalado"), color(p.accent));
                            }
                            for hex in [
                                item.theme.bg.as_deref(),
                                item.theme.surface.as_deref(),
                                item.theme.accent.as_deref(),
                                item.theme.accent_hover.as_deref(),
                            ]
                            .into_iter()
                            .flatten()
                            {
                                if let Some(rgb) = parse_hex_rgb(hex) {
                                    let (r, _) = ui.allocate_exact_size(
                                        egui::vec2(14.0, 14.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().circle_filled(r.center(), 6.0, color(rgb));
                                }
                            }
                        });
                        muted(
                            ui,
                            &p,
                            format!("{} · v{}", item.author, item.version),
                        );
                        if !item.description.is_empty() {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&item.description)
                                        .small()
                                        .color(color(p.text_muted)),
                                )
                                .wrap(),
                            );
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if is_active {
                            if ui.button(tr("Desactivar")).clicked() {
                                cx.update_settings(|s| s.active_theme_pack = None);
                            }
                        } else if primary(ui, &p, tr("Usar tema")).clicked() {
                            if !is_installed {
                                let _ = theme_packs::install_builtin_theme(&item, &themes_root);
                            }
                            let id = item.id.clone();
                            let name = item.name.clone();
                            cx.update_settings(|s| s.active_theme_pack = Some(id.clone()));
                            cx.toast(trf("Tema «{0}» activado", &[&name]));
                        }
                        if is_installed && !is_active && ui.button(tr("Quitar")).clicked() {
                            if let Err(e) = theme_packs::remove_theme_pack(&themes_root, &item.id) {
                                cx.error(e);
                            } else {
                                cx.toast(trf("Tema «{0}» eliminado", &[&item.name]));
                            }
                        }
                    });
                });
            });
            ui.add_space(8.0);
        }
    }

    fn ui_sounds(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let p = cx.palette();
        let sounds_root = sound_packs::sound_packs_dir();
        let installed = sound_packs::discover_sound_packs(&sounds_root);
        let active_id = cx.settings.active_sound_pack.clone();

        card(&p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                section(ui, tr("Packs de sonidos"));
                if active_id.is_some()
                    && ui.button(tr("Usar sonido clásico")).clicked()
                {
                    cx.update_settings(|s| s.active_sound_pack = None);
                    cx.toast(tr("Usando el sonido clásico de Ajustes"));
                }
            });
            muted(
                ui,
                &p,
                tr("Colecciones de alarmas y pings para Pomodoro, calendario, pausas activas y juguetes. 0 RAM en reposo."),
            );
        });
        ui.add_space(10.0);

        let mut catalog = sound_packs::builtin_catalog();
        for inst in &installed {
            if !catalog.iter().any(|c| c.id == inst.manifest.id) {
                catalog.push(inst.manifest.clone());
            }
        }

        for item in catalog {
            let inst_match = installed.iter().find(|i| i.manifest.id == item.id);
            let is_installed = inst_match.is_some();
            let is_active = active_id.as_deref() == Some(item.id.as_str());
            card(&p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(&item.name).size(15.5).strong());
                            if is_active {
                                badge(ui, tr("Activo"), success(&p));
                            } else if is_installed {
                                badge(ui, tr("Instalado"), color(p.accent));
                            }
                        });
                        muted(ui, &p, format!("{} · v{}", item.author, item.version));
                        if !item.description.is_empty() {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&item.description)
                                        .small()
                                        .color(color(p.text_muted)),
                                )
                                .wrap(),
                            );
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if is_active {
                            if ui.button(tr("Desactivar")).clicked() {
                                cx.update_settings(|s| s.active_sound_pack = None);
                            }
                        } else if primary(ui, &p, tr("Usar sonidos")).clicked() {
                            if !is_installed {
                                let _ =
                                    sound_packs::install_builtin_sound_pack(&item, &sounds_root);
                            }
                            let id = item.id.clone();
                            let name = item.name.clone();
                            cx.update_settings(|s| s.active_sound_pack = Some(id.clone()));
                            cx.toast(trf("Pack de sonidos «{0}» activado", &[&name]));
                        }
                        if ui.button(tr("Probar")).clicked() {
                            let vol = cx.settings.alarm_volume.max(30);
                            if let Some(inst) = inst_match {
                                play_installed_sound_pack(inst, vol, SoundEvent::TimerDone);
                            } else {
                                play_sound_pack_manifest(&item, vol, SoundEvent::TimerDone);
                            }
                        }
                        if is_installed && !is_active && ui.button(tr("Quitar")).clicked() {
                            if let Err(e) = sound_packs::remove_sound_pack(&sounds_root, &item.id)
                            {
                                cx.error(e);
                            } else {
                                cx.toast(trf("Pack de sonidos «{0}» eliminado", &[&item.name]));
                            }
                        }
                    });
                });
            });
            ui.add_space(8.0);
        }
    }

    fn ui_modules(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let p = cx.palette();

        // 1. Wellness & Active Breaks
        card(&p).show(ui, |ui| {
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
        });
        ui.add_space(10.0);

        // 2. Desktop Weather & Air Quality
        card(&p).show(ui, |ui| {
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
                text_field(
                    ui,
                    &p,
                    tr("Ciudad (vacío = ubicación aproximada)"),
                    &mut self.weather_city_draft,
                );
                ui.horizontal_wrapped(|ui| {
                    if ui.button(tr("Guardar ciudad")).clicked() {
                        wc.city = self.weather_city_draft.trim().to_string();
                        changed = true;
                        cx.toast(tr("Ciudad del clima actualizada"));
                    }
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
                        self.rx = Some(rx);
                        self.weather_checking = true;
                        std::thread::spawn(move || {
                            let res = weather::fetch_weather_snapshot(&city);
                            let _ = tx.send(BgMsg::WeatherChecked(res));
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
        });
        ui.add_space(10.0);

        // 3. Mini-interactions / Toys
        card(&p).show(ui, |ui| {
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
        });
        ui.add_space(10.0);

        // 4. Installed .chibiext Plugins (VS Code-style Microkernel Extension Host)
        let plugins_root = plugin_host::plugins_dir();
        let installed_plugins = plugin_host::discover_plugins(&plugins_root);
        card(&p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            section(ui, tr("Plugins instalados (.chibiext)"));
            muted(
                ui,
                &p,
                tr("Extensiones externas con permisos explícitos (burbujas, poses, partículas, sonidos o juguetes). Importa un .chibiext arriba."),
            );
            ui.add_space(6.0);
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
                    // 2024: leap year, so Feb 29 can be chosen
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
                tr("Lo usan plugins como Saludos por Hora. La fecha se queda en tu PC."),
            );
            if birthday != cx.settings.birthday {
                cx.update_settings(|s| s.birthday = birthday);
            }
            ui.add_space(6.0);
            if installed_plugins.is_empty() {
                muted(ui, &p, tr("Aún no hay plugins .chibiext instalados."));
            } else {
                for inst in installed_plugins {
                    let id = inst.manifest.id.clone();
                    let enabled = cx.settings.enabled_plugins.iter().any(|p| p == &id);
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(&inst.manifest.name).strong());
                                if enabled {
                                    badge(ui, tr("Activo"), success(&p));
                                }
                            });
                            muted(
                                ui,
                                &p,
                                format!("{} · v{}", inst.manifest.author, inst.manifest.version),
                            );
                            if !inst.manifest.description.is_empty() {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&inst.manifest.description)
                                            .small()
                                            .color(color(p.text_muted)),
                                    )
                                    .wrap(),
                                );
                            }
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button(tr("Quitar")).clicked() {
                                cx.update_settings(|s| s.enabled_plugins.retain(|p| p != &id));
                                let _ = plugin_host::remove_plugin(&plugins_root, &id);
                                cx.toast(trf("Plugin «{0}» eliminado", &[&inst.manifest.name]));
                            }
                            let toggle_label = if enabled { tr("Desactivar") } else { tr("Activar") };
                            if ui.button(toggle_label).clicked() {
                                cx.update_settings(|s| {
                                    if enabled {
                                        s.enabled_plugins.retain(|p| p != &id);
                                    } else if !s.enabled_plugins.iter().any(|p| p == &id) {
                                        s.enabled_plugins.push(id.clone());
                                    }
                                });
                            }
                        });
                    });
                }
            }
        });
    }
}

/// Menu to take an installed character back to another version.
fn other_versions(
    ui: &mut Ui,
    ext: &ExtensionEntry,
    current: Option<&String>,
    enabled: bool,
    to_install: &mut Option<(ExtensionEntry, InstallKind)>,
) {
    let others: Vec<_> = ext
        .versions
        .iter()
        .filter(|v| current.is_some_and(|cur| v.version != *cur))
        .collect();
    if others.is_empty() {
        return;
    }
    ui.add_enabled_ui(enabled, |ui| {
        ui.menu_button(tr("Otra versión"), |ui| {
            for old in others {
                if ui.button(format!("v{}", old.version)).clicked() {
                    *to_install = Some((ext.at_version(old), InstallKind::Restore));
                    ui.close_menu();
                }
            }
        });
    });
}

fn installed_versions(characters_dir: &std::path::Path) -> HashMap<String, String> {
    discover_characters(characters_dir)
        .into_iter()
        .map(|c| {
            let ver = load_manifest(&c.dir, &c.id).version;
            (c.id, ver)
        })
        .collect()
}
