//! Animated character preview used by the editor and the creator.

use chibi_companion::character::{
    load_character_with, CharacterEntry, CharacterManifest, LoadedCharacter, SpriteKey,
};
use chibi_companion::i18n::tr;
use chibi_companion::theme::ThemePalette;
use eframe::egui::{self, TextureHandle, TextureOptions, Ui};
use tiny_skia::Pixmap;

use super::pose_label;
use super::theme_bridge::color;

const SIDE: f32 = 280.0;

pub struct Preview {
    character: Option<LoadedCharacter>,
    pub pose: SpriteKey,
    pub playing: bool,
    time: f32,
    texture: Option<TextureHandle>,
    /// Pose and frame currently uploaded, to skip redundant texture uploads.
    shown: Option<(SpriteKey, usize)>,
}

impl Default for Preview {
    fn default() -> Self {
        Self {
            character: None,
            pose: SpriteKey::Idle,
            playing: false,
            time: 0.0,
            texture: None,
            shown: None,
        }
    }
}

impl Preview {
    pub fn load(&mut self, entry: &CharacterEntry, manifest: CharacterManifest) {
        self.character = load_character_with(entry, manifest);
        self.shown = None;
    }

    pub fn release(&mut self) {
        self.texture = None;
        self.shown = None;
        if let Some(character) = &self.character {
            character.clear_cached_poses();
        }
    }

    pub fn has_own_sprite(&self, key: SpriteKey) -> bool {
        self.character.as_ref().is_some_and(|c| c.has_sprite(key))
    }

    /// Draws the character, pose selector and play button. Only asks for more frames
    /// while playing.
    pub fn ui(&mut self, ui: &mut Ui, p: &ThemePalette, fps: u32) {
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), SIDE + 24.0),
            egui::Sense::hover(),
        );
        ui.painter().rect_filled(rect, 12, color(p.bg));
        self.upload(ui.ctx());
        if let Some(texture) = &self.texture {
            // Same gentle breathing the companion uses, anchored at the feet.
            let breath = (self.time * 2.5).sin() * 0.018;
            let size = texture.size_vec2() / texture.size_vec2().max_elem() * SIDE;
            let size = egui::vec2(size.x * (1.0 - breath * 0.65), size.y * (1.0 + breath));
            let feet = rect.center_bottom() - egui::vec2(0.0, 12.0);
            let image = egui::Rect::from_min_size(feet - egui::vec2(size.x * 0.5, size.y), size);
            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            ui.painter()
                .image(texture.id(), image, uv, egui::Color32::WHITE);
        } else {
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                tr("Falta el sprite «idle»"),
                egui::FontId::proportional(14.0),
                color(p.text_muted),
            );
        }

        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("preview_pose")
                .selected_text(pose_label(self.pose))
                .show_ui(ui, |ui| {
                    for &(key, _) in SpriteKey::ALL {
                        ui.selectable_value(&mut self.pose, key, pose_label(key));
                    }
                });
            let text = if self.playing {
                tr("Pausar")
            } else {
                tr("Reproducir")
            };
            if ui.button(text).clicked() {
                self.playing = !self.playing;
            }
        });

        if self.playing {
            self.time += ui.input(|i| i.stable_dt).min(0.1);
            let frame = std::time::Duration::from_secs_f32(1.0 / fps.clamp(1, 240) as f32);
            ui.ctx().request_repaint_after(frame);
        }
    }

    fn upload(&mut self, ctx: &egui::Context) {
        let Some(character) = &self.character else {
            self.texture = None;
            return;
        };
        let now = (self.pose, character.frame_index(self.pose, self.time));
        if self.shown != Some(now) {
            let size = (SIDE * ctx.pixels_per_point()) as i32;
            self.texture = character.with_sprite_frame(self.pose, self.time, size, |pm| {
                Some(pixmap_texture(ctx, "preview", pm))
            });
            self.shown = Some(now);
        }
    }
}

pub fn pixmap_texture(ctx: &egui::Context, name: &str, pm: &Pixmap) -> TextureHandle {
    let size = [pm.width() as usize, pm.height() as usize];
    let image = egui::ColorImage::from_rgba_premultiplied(size, pm.data());
    ctx.load_texture(name, image, TextureOptions::LINEAR)
}
