//! Character cards: activate, edit, share and import.

use std::path::Path;

use chibi_companion::character::{
    discover_characters, load_character, load_manifest, CharacterEntry, CharacterManifest,
    HighDropReaction, SpriteKey,
};
use chibi_companion::chibipack;
use chibi_companion::i18n::{tr, trf};
use eframe::egui::{self, ColorImage, RichText, TextureHandle, TextureOptions, Ui};
use image::{imageops::FilterType, DynamicImage, RgbaImage};
use tiny_skia::Pixmap;

use crate::studio::theme_bridge::{color, success, warning};
use crate::studio::widgets::{badge, card, muted, primary, title};
use crate::studio::{Cx, Purpose, Request};

const CARD_WIDTH: f32 = 250.0;
const THUMB: f32 = 150.0;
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

        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                let gap = 14.0;
                ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
                let available = ui.available_width() - 8.0;
                let columns = (((available + gap) / (CARD_WIDTH + gap)) as usize).max(1);
                let width = (available - gap * (columns - 1) as f32) / columns as f32;
                let can_uninstall = self.cards.len() > 1;
                for row in self.cards.chunks_mut(columns) {
                    ui.horizontal_top(|ui| {
                        for c in row {
                            c.ui(ui, cx, width.min(CARD_WIDTH * 1.5), can_uninstall);
                        }
                    });
                }
            });
    }
}

impl Card {
    fn ui(&mut self, ui: &mut Ui, cx: &mut Cx, width: f32, can_uninstall: bool) {
        let p = cx.palette();
        let active = cx.settings.active_character == self.entry.id;
        let mut frame = card(&p);
        if active {
            frame = frame.stroke(egui::Stroke::new(1.5_f32, color(p.accent)));
        }
        frame.show(ui, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
            ui.set_width(width - 38.0);
            ui.vertical(|ui| self.contents(ui, cx, active, can_uninstall));
        });
    }

    fn contents(&mut self, ui: &mut Ui, cx: &mut Cx, active: bool, can_uninstall: bool) {
        let p = cx.palette();
        let mut chosen = false;
        ui.vertical_centered(|ui| {
            let (rect, thumb) =
                ui.allocate_exact_size(egui::Vec2::splat(THUMB), egui::Sense::click());
            if !active && !cx.is_busy() {
                chosen = thumb
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked();
            }
            if self.thumb.is_none() && ui.is_rect_visible(rect) {
                self.thumb = load_thumb(ui.ctx(), &self.entry);
            }
            if let Some(t) = &self.thumb {
                egui::Image::new((t.id(), t.size_vec2()))
                    .max_size(rect.size())
                    .paint_at(ui, rect);
            }
        });
        ui.add(egui::Label::new(RichText::new(&self.manifest.name).size(16.5)).truncate());
        let author = trf(
            "por {0} · {1} sprites",
            &[&self.manifest.author, &self.sprites],
        );
        ui.add(
            egui::Label::new(RichText::new(author).small().color(color(p.text_muted))).truncate(),
        );
        ui.horizontal(|ui| {
            ui.set_min_height(28.0);
            if active {
                badge(ui, tr("Activo"), success(&p));
            }
            if !self.manifest.animations.is_empty() {
                badge(ui, tr("Animado"), color(p.accent));
            }
            if self.manifest.supports_high_drop_reaction() {
                badge(ui, tr("Caída alta"), warning(&p));
            }
            if !self.manifest.skins.is_empty() {
                badge(
                    ui,
                    &trf("{0} skins", &[&self.manifest.skins.len()]),
                    color(p.accent),
                );
            }
        });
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
            egui::ComboBox::from_id_salt(format!("skin_{}", self.entry.id))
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
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().button_padding.x = 10.0;
            if active {
                if ui.button(tr("Mostrar")).clicked() {
                    cx.launch_companion();
                }
            } else {
                let button = ui.add_enabled_ui(!cx.is_busy(), |ui| primary(ui, &p, tr("Activar")));
                chosen |= button.inner.clicked();
            }
            if chosen {
                cx.activate(&self.entry.id, &self.manifest.name);
            }
            if ui.button(tr("Editar")).clicked() {
                cx.request = Some(Request::Edit(self.entry.clone()));
            }
            let export = ui.add_enabled(!cx.is_busy(), egui::Button::new(tr("Exportar")));
            if export
                .on_hover_text(tr("Guardar como .chibipack para compartir"))
                .clicked()
            {
                cx.export_dialog(&self.entry);
            }
            if ui
                .add_enabled(can_uninstall && !cx.is_busy(), egui::Button::new(tr("Quitar")))
                .on_hover_text(tr("Desinstalar este personaje"))
                .clicked()
            {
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
    }
}

fn load_thumb(ctx: &egui::Context, entry: &CharacterEntry) -> Option<TextureHandle> {
    let image = load_character(entry)?.with_sprite(SpriteKey::Idle, THUMB as i32, thumbnail)?;
    Some(ctx.load_texture(&entry.id, image, TextureOptions::LINEAR))
}

fn thumbnail(pm: &Pixmap) -> Option<ColorImage> {
    let full = RgbaImage::from_raw(pm.width(), pm.height(), pm.data().to_vec())?;
    let mut small = DynamicImage::from(full);
    if pm.width().max(pm.height()) > THUMB_PX {
        small = small.resize(THUMB_PX, THUMB_PX, FilterType::Triangle);
    }
    let size = [small.width() as usize, small.height() as usize];
    Some(ColorImage::from_rgba_premultiplied(size, small.as_bytes()))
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
        let of = |w, h| thumbnail(&Pixmap::new(w, h).unwrap()).unwrap().size;
        assert_eq!(of(512, 512), [160, 160]);
        assert_eq!(of(256, 512), [80, 160]);
        assert_eq!(of(100, 90), [100, 90]);
    }
}
