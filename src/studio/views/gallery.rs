//! Character cards: activate, edit, share and import.

use std::path::Path;

use chibi_companion::character::{
    discover_characters, idle_thumbnail, load_manifest, CharacterEntry, CharacterManifest,
    HighDropReaction,
};
use chibi_companion::chibipack;
use chibi_companion::i18n::{tr, trf};
use eframe::egui::{self, ColorImage, RichText, TextureHandle, TextureOptions, Ui};

use crate::studio::theme_bridge::{color, success, warning};
use crate::studio::widgets::{badge, card, muted, primary, title};
use crate::studio::{Cx, Purpose, Request};

const CARD_WIDTH: f32 = 260.0;
const THUMB: f32 = 148.0;
/// Largest side of a thumbnail texture; the decoded sprites are up to 512.
const THUMB_PX: u32 = 160;

struct Card {
    entry: CharacterEntry,
    manifest: CharacterManifest,
    sprites: usize,
    thumb: Option<TextureHandle>,
}

#[derive(Default)]
pub struct Gallery {
    cards: Vec<Card>,
    details_id: Option<String>,
}

impl Gallery {
    pub fn refresh(&mut self, characters_dir: &Path) {
        self.cards = discover_characters(characters_dir)
            .into_iter()
            .map(|entry| Card {
                manifest: load_manifest(&entry.dir, &entry.id),
                sprites: count_sprites(&entry.dir),
                thumb: None,
                entry,
            })
            .collect();
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let p = cx.palette();
        ui.horizontal_wrapped(|ui| {
            title(
                ui,
                &p,
                tr("Galería"),
                tr("Elige quién te acompaña y comparte tus personajes"),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if primary(ui, &p, tr("Lanzar chibi")).clicked() {
                    cx.launch_companion();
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

        let extras = cx.settings.effective_extra_characters();
        if !extras.is_empty() {
            card(&p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    badge(ui, tr("Multi-Chibi"), color(p.accent));
                    let primary_name = self
                        .cards
                        .iter()
                        .find(|c| c.entry.id == cx.settings.active_character)
                        .map(|c| c.manifest.name.as_str())
                        .unwrap_or(&cx.settings.active_character);
                    ui.label(
                        RichText::new(trf(
                            "Principal (Chibi Link): ★ {0} · +{1} extra en pantalla",
                            &[&primary_name, &extras.len()],
                        ))
                        .small()
                        .color(color(p.text)),
                    );
                    if ui.small_button(tr("Quitar extras")).clicked() {
                        if cx.update_settings(|s| s.extra_characters.clear()) {
                            cx.toast(tr("Solo queda el Chibi Principal en pantalla"));
                        }
                    }
                });
            });
            ui.add_space(8.0);
        }

        if self.cards.is_empty() {
            card(&p).show(ui, |ui| {
                ui.label(tr("Todavía no hay personajes."));
                muted(
                    ui,
                    &p,
                    tr("Importa un .chibipack o crea uno desde tus dibujos."),
                );
                if primary(ui, &p, tr("Crear personaje")).clicked() {
                    cx.request = Some(Request::Create);
                }
            });
            return;
        }

        let mut open_details: Option<String> = None;
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                let gap = 14.0;
                ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
                let available = (ui.available_width() - 8.0).max(CARD_WIDTH);
                let columns = (((available + gap) / (CARD_WIDTH + gap)) as usize).max(1);
                let card_w = ((available - gap * (columns - 1) as f32) / columns as f32)
                    .floor()
                    .clamp(220.0, CARD_WIDTH * 1.35);
                let can_uninstall = self.cards.len() > 1;
                for row in self.cards.chunks_mut(columns) {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for c in row {
                            if c.ui(ui, cx, card_w, can_uninstall) {
                                open_details = Some(c.entry.id.clone());
                            }
                        }
                    });
                }
            });
        if let Some(id) = open_details {
            self.details_id = Some(id);
        }
        self.details_modal(ui.ctx(), cx);
    }

    fn details_modal(&mut self, ctx: &egui::Context, cx: &Cx) {
        let Some(id) = self.details_id.clone() else {
            return;
        };
        let Some(c) = self.cards.iter().find(|c| c.entry.id == id) else {
            self.details_id = None;
            return;
        };
        let p = cx.palette();
        let mut close = false;
        let modal = egui::Modal::new("character_details".into())
            .frame(card(&p).inner_margin(egui::Margin::same(22)))
            .show(ctx, |ui| {
                ui.set_width(440.0);
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.horizontal(|ui| {
                    ui.heading(&c.manifest.name);
                    if cx.settings.active_character == c.entry.id {
                        badge(ui, tr("Activo"), success(&p));
                    }
                });
                let meta = format!(
                    "{} · v{} · {} sprites",
                    trf("por {0}", &[&c.manifest.author]),
                    c.manifest.version,
                    c.sprites
                );
                muted(ui, &p, meta);
                if !c.manifest.description.trim().is_empty() {
                    ui.add(
                        egui::Label::new(
                            RichText::new(&c.manifest.description).color(color(p.text)),
                        )
                        .wrap(),
                    );
                }

                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                    if !c.manifest.animations.is_empty() {
                        badge(ui, tr("Animado"), color(p.accent));
                    }
                    if c.manifest.supports_high_drop_reaction() {
                        badge(ui, tr("Caída alta"), warning(&p));
                    }
                    if !c.manifest.skins.is_empty() {
                        badge(
                            ui,
                            &trf("{0} skins", &[&c.manifest.skins.len()]),
                            color(p.accent),
                        );
                    }
                    if let Some(theme) = &c.manifest.theme {
                        let label = if theme.name.trim().is_empty() {
                            tr("Tema propio").to_string()
                        } else {
                            trf("Tema: {0}", &[&theme.name])
                        };
                        badge(ui, &label, color(p.accent_hover));
                    }
                });

                ui.separator();
                ui.label(RichText::new(tr("Licencia y permisos")).strong());
                if let Some(lic) = &c.manifest.license {
                    let lic_title = if lic.holder.trim().is_empty() {
                        lic.name.clone()
                    } else {
                        format!("{} · {}", lic.name, lic.holder)
                    };
                    muted(ui, &p, lic_title);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                        let perm = |ui: &mut Ui, ok: bool, label: &str| {
                            let tint = if ok { success(&p) } else { color(p.text_muted) };
                            let mark = if ok { "✓" } else { "✕" };
                            badge(ui, &format!("{mark} {label}"), tint);
                        };
                        perm(ui, lic.allow_in_app, tr("Uso en app"));
                        perm(ui, lic.allow_other_apps, tr("Otras apps"));
                        perm(ui, lic.allow_derivatives, tr("Derivados"));
                        perm(ui, lic.allow_redistribution, tr("Redistribución"));
                        perm(ui, lic.allow_commercial, tr("Comercial"));
                    });
                    if !lic.summary.trim().is_empty() {
                        ui.add(
                            egui::Label::new(
                                RichText::new(&lic.summary)
                                    .small()
                                    .color(color(p.text_muted)),
                            )
                            .wrap(),
                        );
                    }
                } else {
                    muted(ui, &p, tr("Sin licencia especificada"));
                }

                ui.add_space(6.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary(ui, &p, tr("Cerrar")).clicked() {
                        close = true;
                    }
                });
            });
        if close || modal.should_close() {
            self.details_id = None;
        }
    }
}

impl Card {
    fn ui(&mut self, ui: &mut Ui, cx: &mut Cx, width: f32, can_uninstall: bool) -> bool {
        let p = cx.palette();
        let active = cx.settings.active_character == self.entry.id;
        let mut frame = card(&p);
        if active {
            frame = frame.stroke(egui::Stroke::new(1.5_f32, color(p.accent)));
        }
        let inner_w = (width - 38.0).max(160.0);
        let mut clicked_card = false;
        let mut open_details = false;
        ui.allocate_ui_with_layout(
            egui::vec2(width, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_min_width(width);
                ui.set_max_width(width);
                let prepared = frame.show(ui, |ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                    ui.set_min_width(inner_w);
                    ui.set_max_width(inner_w);
                    ui.vertical(|ui| {
                        ui.set_max_width(inner_w);
                        self.contents(
                            ui,
                            cx,
                            active,
                            can_uninstall,
                            inner_w,
                            &mut open_details,
                        )
                    })
                    .inner
                });
                let child_hovered = prepared.inner;
                if !active && !cx.is_busy() && !child_hovered {
                    let rect = prepared.response.rect;
                    if ui.rect_contains_pointer(rect) {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        ui.painter().rect_stroke(
                            rect,
                            egui::CornerRadius::same(14),
                            egui::Stroke::new(1.5_f32, color(p.accent).gamma_multiply(0.65)),
                            egui::StrokeKind::Inside,
                        );
                        if ui.input(|i| i.pointer.primary_clicked()) {
                            clicked_card = true;
                        }
                    }
                }
            },
        );
        if clicked_card {
            cx.activate(&self.entry.id, &self.manifest.name);
        }
        open_details
    }

    fn contents(
        &mut self,
        ui: &mut Ui,
        cx: &mut Cx,
        active: bool,
        can_uninstall: bool,
        inner_w: f32,
        open_details: &mut bool,
    ) -> bool {
        let p = cx.palette();
        let mut chosen = false;
        let mut child_hovered = false;
        ui.vertical_centered(|ui| {
            let (rect, thumb) =
                ui.allocate_exact_size(egui::Vec2::splat(THUMB), egui::Sense::click());
            if !active && !cx.is_busy() {
                chosen = thumb
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked();
            }
            if self.thumb.is_none() && ui.is_rect_visible(rect) {
                self.thumb = load_thumb(ui.ctx(), &self.entry, &self.manifest);
            } else if !ui.is_rect_visible(rect.expand(THUMB)) {
                self.thumb = None;
            }
            if let Some(t) = &self.thumb {
                egui::Image::new((t.id(), t.size_vec2()))
                    .max_size(rect.size())
                    .paint_at(ui, rect);
            }
        });
        let is_extra = !active
            && cx
                .settings
                .effective_extra_characters()
                .iter()
                .any(|id| id.eq_ignore_ascii_case(&self.entry.id));
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::Label::new(RichText::new(&self.manifest.name).size(16.5).strong()).truncate());
            if active {
                badge(ui, tr("★ Principal"), success(&p))
                    .on_hover_text(tr("Chibi principal: representa tu personaje en Chibi Link online"));
            } else if is_extra {
                badge(ui, tr("En pantalla"), color(p.accent));
            }
        });
        let author = trf(
            "por {0} · {1} sprites",
            &[&self.manifest.author, &self.sprites],
        );
        ui.add(
            egui::Label::new(RichText::new(author).small().color(color(p.text_muted))).truncate(),
        );
        if !self.manifest.skins.is_empty() {
            let current_skin = cx
                .settings
                .active_skins
                .get(&self.entry.id)
                .cloned()
                .unwrap_or_default();
            let current_label = self
                .manifest
                .skins
                .iter()
                .find(|s| s.id == current_skin)
                .map(|s| s.name.as_str())
                .unwrap_or_else(|| tr("Original"));
            let combo = egui::ComboBox::from_id_salt(format!("skin_{}", self.entry.id))
                .width(inner_w.min(220.0))
                .selected_text(format!("{}: {}", tr("Skin"), current_label))
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(current_skin.is_empty(), tr("Original"))
                        .clicked()
                    {
                        let id = self.entry.id.clone();
                        cx.update_settings(|s| {
                            s.active_skins.remove(&id);
                        });
                    }
                    for skin in &self.manifest.skins {
                        if ui
                            .selectable_label(current_skin == skin.id, &skin.name)
                            .clicked()
                        {
                            let id = self.entry.id.clone();
                            let sid = skin.id.clone();
                            cx.update_settings(|s| {
                                s.active_skins.insert(id, sid);
                            });
                        }
                    }
                });
            child_hovered |= combo.response.hovered() || combo.inner.is_some();
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().button_padding.x = 10.0;
            if active {
                let btn = ui.button(tr("Mostrar"));
                child_hovered |= btn.hovered();
                if btn.clicked() {
                    cx.launch_companion();
                }
            } else {
                let button =
                    ui.add_enabled_ui(!cx.is_busy(), |ui| primary(ui, &p, tr("Principal")));
                child_hovered |= button.inner.hovered();
                chosen |= button.inner.clicked();

                let extra_lbl = if is_extra {
                    tr("✓ En pantalla")
                } else {
                    tr("+ En pantalla")
                };
                let extra_btn = ui
                    .add_enabled(!cx.is_busy(), egui::Button::new(extra_lbl))
                    .on_hover_text(tr("Mostrar u ocultar este personaje junto a tu Chibi Principal"));
                child_hovered |= extra_btn.hovered();
                if extra_btn.clicked() {
                    let id = self.entry.id.clone();
                    let name = self.manifest.name.clone();
                    let mut outcome: Result<bool, &'static str> = Ok(false);
                    cx.update_settings(|s| {
                        outcome = s.toggle_extra_character(&id);
                    });
                    match outcome {
                        Ok(true) => cx.toast(trf("«{0}» añadido a la pantalla", &[&name])),
                        Ok(false) => cx.toast(trf("«{0}» quitado de la pantalla", &[&name])),
                        Err(e) => cx.error(e),
                    }
                }
            }
            if chosen {
                cx.activate(&self.entry.id, &self.manifest.name);
            }
            let details_btn = ui.button(tr("Detalles"));
            child_hovered |= details_btn.hovered();
            if details_btn.clicked() {
                *open_details = true;
            }
            let edit_btn = ui.button(tr("Editar"));
            child_hovered |= edit_btn.hovered();
            if edit_btn.clicked() {
                cx.request = Some(Request::Edit(self.entry.clone()));
            }
            let export = ui
                .add_enabled(!cx.is_busy(), egui::Button::new(tr("Exportar")))
                .on_hover_text(tr("Guardar como .chibipack para compartir"));
            child_hovered |= export.hovered();
            if export.clicked() {
                cx.export_dialog(&self.entry);
            }
            let remove_btn = ui
                .add_enabled(
                    can_uninstall && !cx.is_busy(),
                    egui::Button::new(tr("Quitar")),
                )
                .on_hover_text(tr("Desinstalar este personaje"));
            child_hovered |= remove_btn.hovered();
            if remove_btn.clicked() {
                match chibipack::uninstall_character(&self.entry.id, &cx.characters_dir) {
                    Ok(()) => {
                        let removed_id = self.entry.id.clone();
                        let remaining = discover_characters(&cx.characters_dir);
                        if cx.settings.active_character == removed_id {
                            if let Some(first) = remaining.first() {
                                let next_id = first.id.clone();
                                cx.update_settings(|s| {
                                    s.active_character = next_id;
                                    s.active_skins.remove(&removed_id);
                                });
                            }
                        } else {
                            cx.update_settings(|s| {
                                s.active_skins.remove(&removed_id);
                            });
                        }
                        cx.gallery_dirty = true;
                        cx.toast(trf("«{0}» eliminado", &[&self.manifest.name]));
                    }
                    Err(e) => cx.error(e),
                }
            }
        });
        child_hovered
    }
}

fn load_thumb(
    ctx: &egui::Context,
    entry: &CharacterEntry,
    manifest: &CharacterManifest,
) -> Option<TextureHandle> {
    let pm = idle_thumbnail(entry, manifest, THUMB_PX)?;
    let image =
        ColorImage::from_rgba_premultiplied([pm.width() as usize, pm.height() as usize], pm.data());
    Some(ctx.load_texture(&entry.id, image, TextureOptions::LINEAR))
}

fn count_sprites(dir: &Path) -> usize {
    let images = std::fs::read_dir(dir.join("sprites")).into_iter().flatten();
    images
        .flatten()
        .filter(|f| {
            let path = f.path();
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            ext.eq_ignore_ascii_case("png") || ext.eq_ignore_ascii_case("webp")
        })
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumbnails_are_small_and_keep_their_proportions() {
        let dir = tempfile::tempdir().unwrap();
        let entry = CharacterEntry {
            id: "demo".into(),
            name: "Demo".into(),
            dir: dir.path().to_owned(),
        };
        let manifest = CharacterManifest::default();
        std::fs::create_dir(dir.path().join("sprites")).unwrap();
        let of = |w, h| {
            image::RgbaImage::new(w, h)
                .save(dir.path().join("sprites/idle.png"))
                .unwrap();
            let pm = idle_thumbnail(&entry, &manifest, THUMB_PX).unwrap();
            [pm.width(), pm.height()]
        };
        assert_eq!(of(512, 512), [160, 160]);
        assert_eq!(of(256, 512), [80, 160]);
        assert_eq!(of(100, 90), [100, 90]);
    }
}
