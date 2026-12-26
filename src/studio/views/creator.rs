//! Builds a new character pack from raw drawings.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use chibi_companion::character::{
    CharacterEntry, CharacterManifest, SpriteAnimationSpec, SpriteKey,
};
use chibi_companion::{chibipack, sprite_prep};
use eframe::egui::{self, Ui};

use super::editor::write_manifest;
use crate::studio::preview::Preview;
use crate::studio::theme_bridge::{color, success};
use crate::studio::widgets::{badge, card, muted, primary, section, text_field, title};
use crate::studio::{image_dialog, pose_label, pose_stem, Cx, Event, Purpose, Request};

/// Hidden from the gallery by its leading dot; renamed to the final id on save.
const DRAFT_DIR: &str = ".studio-draft";

pub struct Creator {
    id: String,
    /// The id follows the name until the user edits it.
    id_edited: bool,
    name: String,
    author: String,
    description: String,
    clean_white: bool,
    pose: SpriteKey,
    /// File stem (`idle`, `dance_1`…) -> source drawing.
    images: BTreeMap<String, PathBuf>,
    prepared: bool,
    preview: Preview,
    saved: Option<CharacterEntry>,
}

impl Default for Creator {
    fn default() -> Self {
        Self {
            id: String::new(),
            id_edited: false,
            name: String::new(),
            author: String::new(),
            description: String::new(),
            clean_white: true,
            pose: SpriteKey::Idle,
            images: BTreeMap::new(),
            prepared: false,
            preview: Preview::default(),
            saved: None,
        }
    }
}

/// `"Mi Chibi Ñandú"` -> `"mi-chibi-nandu"`.
fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.to_lowercase().chars() {
        let c = match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            c => c,
        };
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.truncate(48);
    out.trim_end_matches('-').to_string()
}

/// Splits `dance_2` into its pose and frame number; plain poses have no number.
fn parse_stem(stem: &str) -> Option<(SpriteKey, Option<u32>)> {
    if let Some(key) = SpriteKey::from_name(stem) {
        return Some((key, None));
    }
    let (pose, number) = stem.rsplit_once('_')?;
    Some((SpriteKey::from_name(pose)?, Some(number.parse().ok()?)))
}

/// Recognized drawings in `dir`, plus how many images had an unknown name.
fn scan_folder(dir: &Path) -> Result<(BTreeMap<String, PathBuf>, usize), String> {
    let mut found = BTreeMap::new();
    let mut unknown = 0;
    let entries = fs::read_dir(dir).map_err(|e| format!("No se pudo leer la carpeta: {e}"))?;
    for entry in entries.flatten() {
        let path = entry.path();
        let part =
            |s: Option<&std::ffi::OsStr>| s.and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
        let is_image = matches!(
            part(path.extension()).as_str(),
            "png" | "jpg" | "jpeg" | "webp"
        );
        if !is_image || !path.is_file() {
            continue;
        }
        let stem = part(path.file_stem());
        let stem = stem.strip_prefix("chibi_").unwrap_or(&stem);
        match parse_stem(stem) {
            Some((key, None)) => {
                found.insert(pose_stem(key).to_string(), path);
            }
            Some((key, Some(n))) => {
                found.insert(format!("{}_{n}", pose_stem(key)), path);
            }
            None => unknown += 1,
        }
    }
    Ok((found, unknown))
}

/// Numbered drawings (`dance_1`, `dance_2`…) become an animation of that pose.
fn animations<'a>(
    stems: impl Iterator<Item = &'a String>,
) -> std::collections::HashMap<String, SpriteAnimationSpec> {
    let mut frames: BTreeMap<&str, Vec<u32>> = BTreeMap::new();
    for stem in stems {
        if let Some((key, Some(n))) = parse_stem(stem) {
            frames.entry(pose_stem(key)).or_default().push(n);
        }
    }
    frames
        .into_iter()
        .map(|(pose, mut numbers)| {
            numbers.sort_unstable();
            let frames = numbers
                .iter()
                .map(|n| format!("sprites/{pose}_{n}.png"))
                .collect();
            (pose.to_string(), SpriteAnimationSpec { frames, fps: 4.0 })
        })
        .collect()
}

fn prepare(draft: &Path, images: &BTreeMap<String, PathBuf>, clean: bool) -> Result<(), String> {
    let _ = fs::remove_dir_all(draft);
    let sprites = draft.join("sprites");
    fs::create_dir_all(&sprites)
        .map_err(|e| format!("No se puede escribir en {}: {e}", draft.display()))?;
    for (stem, source) in images {
        sprite_prep::prepare_image(source, stem, clean)?
            .save(sprites.join(format!("{stem}.png")))
            .map_err(|e| format!("No se pudo guardar {stem}.png: {e}"))?;
    }
    Ok(())
}

/// Moves the prepared draft to `characters/<id>/`.
fn install(root: &Path, id: &str, manifest: &CharacterManifest) -> Result<CharacterEntry, String> {
    chibipack::validate_id(id)?;
    let dir = root.join(id);
    if dir.exists() {
        return Err(format!("Ya existe un personaje con el id «{id}»"));
    }
    let draft = root.join(DRAFT_DIR);
    write_manifest(&draft, manifest)?;
    fs::rename(&draft, &dir).map_err(|e| format!("No se pudo crear el personaje: {e}"))?;
    Ok(CharacterEntry {
        id: id.to_string(),
        name: manifest.name.clone(),
        dir,
    })
}

impl Creator {
    fn manifest(&self) -> CharacterManifest {
        let or = |value: &str, default: &str| {
            let value = value.trim();
            if value.is_empty() { default } else { value }.to_string()
        };
        CharacterManifest {
            name: or(&self.name, &self.id),
            author: or(&self.author, "Anónimo"),
            description: self.description.trim().to_string(),
            animations: animations(self.images.keys()),
            ..Default::default()
        }
    }

    pub fn folder_picked(&mut self, cx: &mut Cx, dir: &Path) {
        match scan_folder(dir) {
            Ok((found, _)) if found.is_empty() => {
                cx.error("Ninguna imagen tiene nombre de pose (idle.png, wave.png, dance_1.png…)")
            }
            Ok((found, unknown)) => {
                let mut text = format!("{} imágenes añadidas", found.len());
                if unknown > 0 {
                    text.push_str(&format!(", {unknown} ignoradas por su nombre"));
                }
                cx.toast(text);
                self.images.extend(found);
                self.prepared = false;
            }
            Err(e) => cx.error(e),
        }
    }

    pub fn image_picked(&mut self, pose: SpriteKey, path: PathBuf) {
        self.images.insert(pose_stem(pose).to_string(), path);
        self.prepared = false;
    }

    pub fn draft_ready(&mut self, cx: &mut Cx, result: Result<(), String>) {
        match result {
            Ok(()) => {
                let entry = CharacterEntry {
                    id: DRAFT_DIR.to_string(),
                    name: self.name.clone(),
                    dir: cx.characters_dir.join(DRAFT_DIR),
                };
                self.preview.load(&entry, self.manifest());
                self.preview.playing = true;
                self.prepared = true;
            }
            Err(e) => cx.error(e),
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let p = cx.palette();
        title(
            ui,
            &p,
            "Crear personaje",
            "De tus dibujos a un chibi listo para compartir",
        );
        ui.add_space(10.0);
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(940.0) - 8.0);
                if let Some(entry) = self.saved.clone() {
                    self.finished(ui, cx, &entry);
                    return;
                }
                // Changing drawings while they are being processed would desync the draft.
                ui.add_enabled_ui(!cx.is_busy(), |ui| {
                    card(&p).show(ui, |ui| self.details(ui, cx));
                    card(&p).show(ui, |ui| self.drawings(ui, cx));
                    if self.prepared {
                        card(&p).show(ui, |ui| self.review(ui, cx));
                    }
                });
            });
    }

    fn details(&mut self, ui: &mut Ui, cx: &Cx) {
        let p = cx.palette();
        ui.set_width(ui.available_width());
        section(ui, "1. Datos");
        text_field(ui, &p, "Nombre", &mut self.name);
        if !self.id_edited {
            self.id = slug(&self.name);
        }
        let before = self.id.clone();
        text_field(ui, &p, "Id (nombre de la carpeta)", &mut self.id);
        self.id_edited |= self.id != before;
        text_field(ui, &p, "Autor", &mut self.author);
        text_field(ui, &p, "Descripción", &mut self.description);
    }

    fn drawings(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let p = cx.palette();
        ui.set_width(ui.available_width());
        section(ui, "2. Dibujos");
        muted(
            ui,
            &p,
            "Elige una carpeta con imágenes llamadas como cada pose (idle.png, wave.png…) o \
             añádelas una a una. Solo «idle» es obligatoria; dance_1, dance_2… forman una animación.",
        );
        ui.horizontal_wrapped(|ui| {
            if ui.button("Elegir carpeta").clicked() {
                let dialog = rfd::AsyncFileDialog::new().set_title("Carpeta con dibujos");
                cx.pick(Purpose::CreatorFolder, dialog.pick_folder());
            }
            ui.add_space(12.0);
            egui::ComboBox::from_id_salt("creator_pose")
                .selected_text(pose_label(self.pose))
                .show_ui(ui, |ui| {
                    for &(key, _) in SpriteKey::ALL {
                        ui.selectable_value(&mut self.pose, key, pose_label(key));
                    }
                });
            if ui.button("Añadir imagen para esta pose").clicked() {
                cx.pick(Purpose::CreatorPose(self.pose), image_dialog().pick_file());
            }
        });

        let mut remove = None;
        egui::Grid::new("drawings")
            .num_columns(3)
            .spacing([18.0, 6.0])
            .show(ui, |ui| {
                for (stem, path) in &self.images {
                    ui.label(stem);
                    let file = path.file_name().unwrap_or_default().to_string_lossy();
                    muted(ui, &p, file);
                    if ui.small_button("Quitar").clicked() {
                        remove = Some(stem.clone());
                    }
                    ui.end_row();
                }
            });
        if let Some(stem) = remove {
            self.images.remove(&stem);
            self.prepared = false;
        }

        if ui
            .checkbox(
                &mut self.clean_white,
                "Quitar fondos blancos automáticamente",
            )
            .changed()
        {
            self.prepared = false;
        }
        let has_idle = self.images.contains_key("idle");
        ui.add_enabled_ui(has_idle && !self.prepared, |ui| {
            if primary(ui, &p, "Preparar sprites").clicked() {
                let draft = cx.characters_dir.join(DRAFT_DIR);
                let (images, clean) = (self.images.clone(), self.clean_white);
                cx.background("Preparando sprites…", move || {
                    Event::DraftReady(prepare(&draft, &images, clean))
                });
            }
        });
        if !has_idle {
            muted(ui, &p, "Falta la imagen de la pose «idle».");
        }
    }

    fn review(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let p = cx.palette();
        ui.set_width(ui.available_width());
        section(ui, "3. Vista previa y guardar");
        self.preview.ui(ui, &p, cx.settings.performance.active_fps);
        let problem = if self.name.trim().is_empty() {
            Some("Escribe un nombre para el personaje.".to_string())
        } else {
            chibipack::validate_id(&self.id).err()
        };
        ui.add_enabled_ui(problem.is_none(), |ui| {
            if primary(ui, &p, "Guardar personaje").clicked() {
                match install(&cx.characters_dir, &self.id, &self.manifest()) {
                    Ok(entry) => {
                        cx.gallery_dirty = true;
                        self.saved = Some(entry);
                    }
                    Err(e) => cx.error(e),
                }
            }
        });
        if let Some(problem) = problem {
            muted(ui, &p, problem);
        }
    }

    fn finished(&mut self, ui: &mut Ui, cx: &mut Cx, entry: &CharacterEntry) {
        let p = cx.palette();
        card(&p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            badge(ui, "Guardado", success(&p));
            ui.label(
                egui::RichText::new(format!("{} ya está en tu galería", entry.name))
                    .size(18.0)
                    .color(color(p.text)),
            );
            ui.horizontal_wrapped(|ui| {
                if primary(ui, &p, "Compartir como .chibipack").clicked() && !cx.is_busy() {
                    cx.export_dialog(entry);
                }
                if ui.button("Editar frases y animaciones").clicked() {
                    cx.request = Some(Request::Edit(entry.clone()));
                }
                if ui.button("Crear otro").clicked() {
                    *self = Self::default();
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chibi_companion::character::load_character;

    #[test]
    fn slugs_are_valid_ids() {
        assert_eq!(slug("Mi Chibi Ñandú!"), "mi-chibi-nandu");
        assert_eq!(slug("  --  "), "");
        for name in ["DRX Akali (Elite)", "ñ", &"largo ".repeat(40)] {
            assert!(chibipack::validate_id(&slug(name)).is_ok(), "{name}");
        }
    }

    #[test]
    fn stems_map_to_poses_and_frames() {
        assert_eq!(
            parse_stem("sitting_idle"),
            Some((SpriteKey::SittingIdle, None))
        );
        assert_eq!(parse_stem("dance_12"), Some((SpriteKey::Dance, Some(12))));
        assert_eq!(parse_stem("foto"), None);
        let stems = ["dance_10", "dance_2", "idle"].map(String::from);
        let found = animations(stems.iter());
        assert_eq!(found.len(), 1);
        assert_eq!(
            found["dance"].frames,
            ["sprites/dance_2.png", "sprites/dance_10.png"]
        );
    }

    #[test]
    fn builds_a_shareable_pack_from_raw_drawings() {
        let root = std::env::temp_dir().join(format!("studio_new_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let raw = root.join("raw");
        fs::create_dir_all(&raw).unwrap();
        let mut img = image::RgbImage::from_pixel(120, 120, image::Rgb([255; 3]));
        for (x, y) in (30..90).flat_map(|x| (30..90).map(move |y| (x, y))) {
            img.put_pixel(x, y, image::Rgb([40, 30, 35]));
        }
        for name in ["chibi_idle.jpg", "Dance_1.png", "dance_2.png", "foto.png"] {
            img.save(raw.join(name)).unwrap();
        }

        let (images, unknown) = scan_folder(&raw).unwrap();
        assert_eq!((images.len(), unknown), (3, 1));
        prepare(&root.join(DRAFT_DIR), &images, true).unwrap();
        let creator = Creator {
            id: "nuevo".into(),
            name: "Nuevo".into(),
            images,
            ..Default::default()
        };
        let entry = install(&root, "nuevo", &creator.manifest()).unwrap();
        let sprite = image::open(entry.dir.join("sprites/idle.png"))
            .unwrap()
            .to_rgba8();
        assert_eq!(sprite.dimensions(), (512, 512));
        assert_eq!(sprite.get_pixel(0, 0).0[3], 0);
        assert_eq!(
            load_character(&entry).unwrap().manifest.animations["dance"]
                .frames
                .len(),
            2
        );

        chibipack::export_chibipack(&entry.dir, &root.join("n.chibipack")).unwrap();
        // The id is taken now, so a second character must not replace it.
        prepare(&root.join(DRAFT_DIR), &creator.images, true).unwrap();
        assert!(install(&root, "nuevo", &creator.manifest()).is_err());
        let _ = fs::remove_dir_all(&root);
    }
}
