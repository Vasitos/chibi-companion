//! Character cards: activate, edit, share and import.

use std::path::Path;

use chibi_companion::character::{
    discover_characters, load_character, load_manifest, CharacterEntry, CharacterManifest,
    HighDropReaction, SpriteKey,
};
use chibi_companion::chibipack;
use eframe::egui::{self, RichText, TextureHandle, Ui};

use crate::studio::preview::pixmap_texture;
use crate::studio::theme_bridge::{color, success, warning};
use crate::studio::widgets::{badge, card, muted, primary, title};
use crate::studio::{Cx, Purpose, Request};

const CARD_WIDTH: f32 = 250.0;
const THUMB: f32 = 150.0;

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
                "Galería",
                "Elige quién te acompaña y comparte tus personajes",
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if primary(ui, &p, "Lanzar chibi").clicked() {
                    cx.launch_companion();
                }
                if ui
                    .add_enabled(!cx.is_busy(), egui::Button::new("Importar .chibipack"))
                    .clicked()
                {
                    let dialog = rfd::AsyncFileDialog::new()
                        .set_title("Importar personaje")
                        .add_filter("Chibi pack", &[chibipack::EXTENSION]);
                    cx.pick(Purpose::ImportPack, dialog.pick_file());
                }
            });
        });
        ui.add_space(10.0);

        if self.cards.is_empty() {
            card(&p).show(ui, |ui| {
                ui.label("Todavía no hay personajes.");
                muted(
                    ui,
                    &p,
                    "Importa un .chibipack o crea uno desde tus dibujos.",
                );
                if primary(ui, &p, "Crear personaje").clicked() {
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
                for row in self.cards.chunks_mut(columns) {
                    ui.horizontal_top(|ui| {
                        for c in row {
                            c.ui(ui, cx, width.min(CARD_WIDTH * 1.5));
                        }
                    });
                }
            });
    }
}

impl Card {
    fn ui(&mut self, ui: &mut Ui, cx: &mut Cx, width: f32) {
        let p = cx.palette();
        let active = cx.settings.active_character == self.entry.id;
        let mut frame = card(&p);
        if active {
            frame = frame.stroke(egui::Stroke::new(1.5_f32, color(p.accent)));
        }
        frame.show(ui, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
            ui.set_width(width - 38.0);
            ui.vertical(|ui| self.contents(ui, cx, active));
        });
    }

    fn contents(&mut self, ui: &mut Ui, cx: &mut Cx, active: bool) {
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
        let author = format!("por {} · {} sprites", self.manifest.author, self.sprites);
        ui.add(
            egui::Label::new(RichText::new(author).small().color(color(p.text_muted))).truncate(),
        );
        ui.horizontal(|ui| {
            ui.set_min_height(28.0);
            if active {
                badge(ui, "Activo", success(&p));
            }
            if !self.manifest.animations.is_empty() {
                badge(ui, "Animado", color(p.accent));
            }
            if self.manifest.supports_high_drop_reaction() {
                badge(ui, "Caída alta", warning(&p));
            }
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().button_padding.x = 10.0;
            if active {
                if ui.button("Mostrar").clicked() {
                    cx.launch_companion();
                }
            } else {
                let button = ui.add_enabled_ui(!cx.is_busy(), |ui| primary(ui, &p, "Activar"));
                chosen |= button.inner.clicked();
            }
            if chosen {
                cx.activate(&self.entry.id, &self.manifest.name);
            }
            if ui.button("Editar").clicked() {
                cx.request = Some(Request::Edit(self.entry.clone()));
            }
            let export = ui.add_enabled(!cx.is_busy(), egui::Button::new("Exportar"));
            if export
                .on_hover_text("Guardar como .chibipack para compartir")
                .clicked()
            {
                cx.export_dialog(&self.entry);
            }
        });
    }
}

fn load_thumb(ctx: &egui::Context, entry: &CharacterEntry) -> Option<TextureHandle> {
    let size = (THUMB * ctx.pixels_per_point()) as i32;
    load_character(entry)?.with_sprite(SpriteKey::Idle, size, |pm| {
        Some(pixmap_texture(ctx, &entry.id, pm))
    })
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
