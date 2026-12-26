//! Mihon-style Extensions Explorer: browse the official GitHub Releases catalog
//! and user-added external catalogs (HTTPS URLs or local `.json` manifests),
//! and install `.chibipack` characters with 1-click SHA-256 verification.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};

use chibi_companion::character::discover_characters;
use chibi_companion::chibipack::{self, PackMeta};
use chibi_companion::extensions::{
    install_extension, load_catalog, ExtensionCatalog, ExtensionEntry, OFFICIAL_CATALOG_URL,
};
use chibi_companion::i18n::{tr, trf};
use eframe::egui::{self, RichText, Ui};

use crate::studio::theme_bridge::{color, success};
use crate::studio::widgets::{badge, card, muted, primary, section, text_field, title};
use crate::studio::{Cx, Purpose};

enum BgMsg {
    CatalogsLoaded(Vec<(String, Result<ExtensionCatalog, String>)>),
    Installed(Result<PackMeta, String>),
}

pub struct Extensions {
    catalogs: Vec<(String, Result<ExtensionCatalog, String>)>,
    loading: bool,
    installing_id: Option<String>,
    new_repo_input: String,
    rx: Option<Receiver<BgMsg>>,
    initialized: bool,
}

impl Default for Extensions {
    fn default() -> Self {
        Self {
            catalogs: Vec::new(),
            loading: false,
            installing_id: None,
            new_repo_input: String::new(),
            rx: None,
            initialized: false,
        }
    }
}

impl Extensions {
    pub fn has_pending_work(&self) -> bool {
        self.loading || self.installing_id.is_some() || !self.new_repo_input.is_empty()
    }

    pub fn poll_bg(&mut self, cx: &mut Cx) {
        let mut finished = false;
        if let Some(rx) = &self.rx {
            while let Ok(msg) = rx.try_recv() {
                match msg {
                    BgMsg::CatalogsLoaded(list) => {
                        self.catalogs = list;
                        self.loading = false;
                        finished = true;
                    }
                    BgMsg::Installed(result) => {
                        self.installing_id = None;
                        finished = true;
                        match result {
                            Ok(meta) => {
                                cx.gallery_dirty = true;
                                cx.toast(trf("«{0}» instalado desde extensiones", &[&meta.name]));
                            }
                            Err(e) => cx.error(e),
                        }
                    }
                }
            }
        }
        if finished && !self.loading && self.installing_id.is_none() {
            self.rx = None;
        }
    }

    fn refresh_catalogs(&mut self, cx: &Cx, ctx: egui::Context) {
        if self.loading || self.installing_id.is_some() {
            return;
        }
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
            let _ = tx.send(BgMsg::CatalogsLoaded(results));
            ctx.request_repaint();
        });
    }

    fn start_install(&mut self, entry: ExtensionEntry, characters_dir: PathBuf, ctx: egui::Context) {
        if self.installing_id.is_some() {
            return;
        }
        let id = entry.id.clone();
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.installing_id = Some(id.clone());
        std::thread::spawn(move || {
            let result = install_extension(&entry, &characters_dir);
            let _ = tx.send(BgMsg::Installed(result));
            ctx.request_repaint();
        });
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        if !self.initialized {
            self.initialized = true;
            self.refresh_catalogs(cx, ui.ctx().clone());
        }

        let p = cx.palette();
        ui.horizontal_wrapped(|ui| {
            title(
                ui,
                &p,
                tr("Extensiones"),
                tr("Descarga personajes oficiales o agrega repositorios externos"),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let busy = self.loading || self.installing_id.is_some();
                if ui
                    .add_enabled(!busy, egui::Button::new(tr("Actualizar catálogo")))
                    .clicked()
                {
                    self.refresh_catalogs(cx, ui.ctx().clone());
                }
                if ui
                    .add_enabled(!cx.is_busy(), egui::Button::new(tr("Importar .chibipack")))
                    .clicked()
                {
                    let dialog = rfd::AsyncFileDialog::new()
                        .set_title(tr("Importar personaje"))
                        .add_filter("Chibi pack", &[chibipack::EXTENSION]);
                    cx.pick(Purpose::ImportPack, dialog.pick_file());
                }
            });
        });
        ui.add_space(10.0);

        let installed_ids: HashSet<String> = discover_characters(&cx.characters_dir)
            .into_iter()
            .map(|c| c.id)
            .collect();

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
                                self.refresh_catalogs(cx, ui.ctx().clone());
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
                                self.refresh_catalogs(cx, ui.ctx().clone());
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

                let mut to_install: Option<ExtensionEntry> = None;
                for (source, result) in &self.catalogs {
                    card(&p).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        match result {
                            Ok(cat) => {
                                ui.horizontal(|ui| {
                                    section(ui, &cat.repo_name);
                                    if !cat.release_tag.is_empty() {
                                        badge(ui, &cat.release_tag, color(p.accent));
                                    }
                                });
                                if cat.extensions.is_empty() {
                                    muted(ui, &p, tr("Este catálogo no tiene personajes todavía."));
                                }
                                for ext in &cat.extensions {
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
                                                        if !ext.license_summary.trim().is_empty() {
                                                            resp.on_hover_text(&ext.license_summary);
                                                        }
                                                    }
                                                });
                                                let mb =
                                                    (ext.size_bytes as f64) / (1024.0 * 1024.0);
                                                let by_author = trf("por {0}", &[&ext.author]);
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
                                                if installed_ids.contains(&ext.id) {
                                                    badge(ui, tr("Instalado"), success(&p));
                                                } else if self.installing_id.as_deref()
                                                    == Some(ext.id.as_str())
                                                {
                                                    muted(ui, &p, tr("Instalando…"));
                                                } else {
                                                    let enabled = self.installing_id.is_none();
                                                    if ui
                                                        .add_enabled_ui(enabled, |ui| {
                                                            primary(ui, &p, tr("Descargar"))
                                                        })
                                                        .inner
                                                        .clicked()
                                                    {
                                                        to_install = Some(ext.clone());
                                                    }
                                                }
                                            },
                                        );
                                    });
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

                if let Some(ext) = to_install {
                    self.start_install(ext, cx.characters_dir.clone(), ui.ctx().clone());
                }
            });
    }
}
