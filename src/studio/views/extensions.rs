//! Mihon-style Extensions Explorer: browse the official GitHub Releases catalog
//! and user-added external catalogs (HTTPS URLs or local `.json` manifests),
//! and install `.chibipack` characters with 1-click SHA-256 verification.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};

use chibi_companion::character::{discover_characters, load_manifest};
use chibi_companion::chibipack::{self, PackMeta};
use chibi_companion::extensions::{
    install_extension, is_newer_version, load_catalog, update_extension, ExtensionCatalog,
    ExtensionEntry, OFFICIAL_CATALOG_URL,
};
use chibi_companion::i18n::{tr, trf};
use eframe::egui::{self, RichText, Ui};

use crate::studio::theme_bridge::{color, success, warning};
use crate::studio::widgets::{badge, card, muted, primary, section, text_field, title};
use crate::studio::{Cx, Purpose};

enum BgMsg {
    CatalogsLoaded(Vec<(String, Result<ExtensionCatalog, String>)>),
    Installed {
        is_update: bool,
        result: Result<PackMeta, String>,
    },
}

pub struct Extensions {
    catalogs: Vec<(String, Result<ExtensionCatalog, String>)>,
    loading: bool,
    installing_id: Option<String>,
    new_repo_input: String,
    rx: Option<Receiver<BgMsg>>,
    initialized: bool,
    pending_updates: Vec<(String, String, String)>,
    banner_dismissed: bool,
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
            pending_updates: Vec::new(),
            banner_dismissed: false,
        }
    }
}

impl Extensions {
    pub fn ensure_checked(&mut self, cx: &Cx, ctx: egui::Context) {
        if !self.initialized {
            self.initialized = true;
            self.refresh_catalogs(cx, ctx);
        }
    }

    pub fn pending_updates(&self) -> &[(String, String, String)] {
        &self.pending_updates
    }

    pub fn banner_visible(&self) -> bool {
        !self.banner_dismissed && !self.pending_updates.is_empty()
    }

    pub fn dismiss_banner(&mut self) {
        self.banner_dismissed = true;
    }

    pub fn refresh_pending_updates(&mut self, characters_dir: &std::path::Path) {
        let installed = installed_versions(characters_dir);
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

    pub fn poll_bg(&mut self, cx: &mut Cx) {
        let mut finished = false;
        let msgs: Vec<BgMsg> = self
            .rx
            .as_ref()
            .map(|rx| std::iter::from_fn(|| rx.try_recv().ok()).collect())
            .unwrap_or_default();
        for msg in msgs {
            match msg {
                BgMsg::CatalogsLoaded(list) => {
                    self.catalogs = list;
                    self.refresh_pending_updates(&cx.characters_dir);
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
                BgMsg::Installed { is_update, result } => {
                    self.installing_id = None;
                    finished = true;
                    match result {
                        Ok(meta) => {
                            cx.gallery_dirty = true;
                            self.refresh_pending_updates(&cx.characters_dir);
                            if is_update {
                                cx.toast(trf(
                                    "«{0}» actualizado a v{1}",
                                    &[&meta.name, &meta.version],
                                ));
                            } else {
                                cx.toast(trf("«{0}» instalado desde extensiones", &[&meta.name]));
                            }
                        }
                        Err(e) => cx.error(e),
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

    fn start_install(
        &mut self,
        entry: ExtensionEntry,
        characters_dir: PathBuf,
        is_update: bool,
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
            let result = if is_update {
                update_extension(&entry, &characters_dir)
            } else {
                install_extension(&entry, &characters_dir)
            };
            let _ = tx.send(BgMsg::Installed { is_update, result });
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

                let mut to_install: Option<(ExtensionEntry, bool)> = None;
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
                                                let cur_ver = installed.get(&ext.id);
                                                let has_update = cur_ver
                                                    .is_some_and(|v| is_newer_version(v, &ext.version));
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
                                                                &format!("v{v} → v{}", ext.version),
                                                                warning(&p),
                                                            );
                                                        }
                                                        if ui
                                                            .add_enabled_ui(enabled, |ui| {
                                                                primary(ui, &p, tr("Actualizar"))
                                                            })
                                                            .inner
                                                            .clicked()
                                                        {
                                                            to_install = Some((ext.clone(), true));
                                                        }
                                                    });
                                                } else if let Some(v) = cur_ver {
                                                    badge(
                                                        ui,
                                                        &trf("Instalado · v{0}", &[v]),
                                                        success(&p),
                                                    );
                                                } else {
                                                    let enabled = self.installing_id.is_none();
                                                    if ui
                                                        .add_enabled_ui(enabled, |ui| {
                                                            primary(ui, &p, tr("Descargar"))
                                                        })
                                                        .inner
                                                        .clicked()
                                                    {
                                                        to_install = Some((ext.clone(), false));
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

                if let Some((ext, is_update)) = to_install {
                    self.start_install(ext, cx.characters_dir.clone(), is_update, ui.ctx().clone());
                }
            });
    }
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
