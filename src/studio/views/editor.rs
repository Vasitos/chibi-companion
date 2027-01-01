//! Edits an installed character: metadata, phrases, poses and animations.

use std::fs;
use std::path::{Path, PathBuf};

use chibi_companion::character::{
    CharacterEntry, CharacterManifest, CharacterPhrases, SpriteAnimationSpec, SpriteKey,
};
use chibi_companion::config::write_atomic;
use chibi_companion::i18n::{tr, trf};
use chibi_companion::sprite_prep;
use chibi_companion::theme::ThemePalette;
use eframe::egui::{self, Slider, Ui};

use crate::studio::preview::Preview;
use crate::studio::theme_bridge::color;
use crate::studio::widgets::{
    badge, card, chip, labeled, muted, primary, section, text_field, title,
};
use crate::studio::{image_dialog, pose_label, pose_stem, Cx, Event, Purpose, Request};

type Lines = fn(&mut CharacterPhrases) -> &mut Vec<String>;

const PHRASES: &[(&str, Lines)] = &[
    ("Presentación", |p| &mut p.intro),
    ("Despedida", |p| &mut p.outro),
    ("Saludo", |p| &mut p.wave),
    ("Feliz", |p| &mut p.happy),
    ("Guiño", |p| &mut p.wink),
    ("Baile", |p| &mut p.dance),
    ("Caricias", |p| &mut p.pet),
    ("Al arrastrar", |p| &mut p.drag),
    ("Al despertar", |p| &mut p.wake),
    ("Pillado espiando", |p| &mut p.peek_caught),
    ("Enfado", |p| &mut p.angry),
    ("Puchero", |p| &mut p.pout),
    ("Merienda", |p| &mut p.snack),
    ("Té", |p| &mut p.tea),
    ("Caída alta", |p| &mut p.hard_land),
    ("Pelota: esperando", |p| &mut p.play.ball_ready),
    ("Pelota: al lanzar", |p| &mut p.play.ball_throw),
    ("Pelota: al atrapar", |p| &mut p.play.ball_catch),
    ("Pelota: al terminar", |p| &mut p.play.ball_win),
    ("Juego: al invitar", |p| &mut p.play.game_invite),
    ("Juego: al aceptar", |p| &mut p.play.game_accept),
    ("Juego: al ganar", |p| &mut p.play.game_win),
    ("Juego: al perder", |p| &mut p.play.game_lose),
    ("Atrapadas: al perseguir", |p| &mut p.play.tag_chase),
    ("Atrapadas: al huir", |p| &mut p.play.tag_run),
    ("Duelo de baile", |p| &mut p.play.dance_off),
    ("Partida juntos", |p| &mut p.play.versus),
    ("Viendo algo juntos", |p| &mut p.play.movie),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Details,
    Phrases,
    Poses,
}

struct Document {
    entry: CharacterEntry,
    manifest: CharacterManifest,
    saved: CharacterManifest,
}

pub struct Editor {
    doc: Option<Document>,
    preview: Preview,
    tab: Tab,
    phrases: usize,
    clean_white: bool,
    autosave_at: Option<std::time::Instant>,
}

impl Default for Editor {
    fn default() -> Self {
        Self {
            doc: None,
            preview: Preview::default(),
            tab: Tab::Details,
            phrases: 0,
            clean_white: true,
            autosave_at: None,
        }
    }
}

/// Unlike the companion's lenient loader this fails on a broken `character.toml`, so
/// saving can never replace it with default values.
fn read_manifest(dir: &Path, id: &str) -> Result<CharacterManifest, String> {
    match fs::read_to_string(dir.join("character.toml")) {
        Ok(text) => {
            toml::from_str(&text).map_err(|e| trf("character.toml tiene un error: {0}", &[&e]))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(CharacterManifest {
            name: id.to_string(),
            ..Default::default()
        }),
        Err(e) => Err(trf("No se pudo leer character.toml: {0}", &[&e])),
    }
}

pub fn write_manifest(dir: &Path, manifest: &CharacterManifest) -> Result<(), String> {
    let text = toml::to_string_pretty(manifest).map_err(|e| e.to_string())?;
    let path = dir.join("character.toml");
    // Saving drops hand-written comments, so the first original is kept.
    let backup = dir.join("character.toml.bak");
    if path.is_file() && !backup.exists() {
        fs::copy(&path, &backup).map_err(|e| trf("No se pudo crear la copia: {0}", &[&e]))?;
    }
    write_atomic(&path, text.as_bytes())
        .map_err(|e| trf("No se pudo guardar character.toml: {0}", &[&e]))
}

impl Editor {
    pub fn release_preview(&mut self) {
        self.preview.release();
    }

    pub fn open(&mut self, entry: CharacterEntry) -> Result<(), String> {
        if let Some(doc) = &self.doc {
            if doc.entry.id == entry.id && doc.manifest != doc.saved {
                return Ok(());
            }
            if doc.manifest != doc.saved {
                return Err(trf(
                    "«{0}» tiene cambios sin guardar. Guárdalos o descártalos primero.",
                    &[&doc.saved.name],
                ));
            }
        }
        let manifest = read_manifest(&entry.dir, &entry.id)?;
        self.preview = Preview::default();
        self.preview.load(&entry, manifest.clone());
        self.autosave_at = None;
        self.doc = Some(Document {
            entry,
            saved: manifest.clone(),
            manifest,
        });
        Ok(())
    }

    /// Shows the new files of a character that was just updated; unsaved changes win.
    pub fn reload_replaced(&mut self, ids: &[String]) {
        let entry = self.doc.as_ref().map(|doc| doc.entry.clone());
        if let Some(entry) = entry.filter(|e| ids.contains(&e.id)) {
            let _ = self.open(entry);
        }
    }

    pub fn character_id(&self) -> Option<&str> {
        self.doc.as_ref().map(|doc| doc.entry.id.as_str())
    }

    pub fn has_unsaved_changes(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| d.manifest != d.saved)
    }

    pub fn save_changes(&mut self, cx: &mut Cx) -> bool {
        self.autosave_at = None;
        if let Some(doc) = &mut self.doc {
            if doc.manifest != doc.saved {
                save(doc, cx);
            }
        }
        !self.has_unsaved_changes()
    }

    pub fn discard_changes(&mut self) {
        self.autosave_at = None;
        if let Some(doc) = &mut self.doc {
            doc.manifest = doc.saved.clone();
            self.reload_preview();
        }
    }

    pub fn autosave(&mut self, ctx: &egui::Context, cx: &mut Cx) {
        let Some(at) = self.autosave_at else { return };
        let remaining = at.saturating_duration_since(std::time::Instant::now());
        if !remaining.is_zero() {
            ctx.request_repaint_after(remaining);
        } else if !ctx.input(|i| i.pointer.any_down()) {
            self.autosave_at = None;
            if self.doc.as_ref().is_some_and(|doc| !doc.manifest.name.trim().is_empty()) {
                self.save_changes(cx);
            }
        }
    }

    fn reload_preview(&mut self) {
        if let Some(doc) = &self.doc {
            self.preview.load(&doc.entry, doc.manifest.clone());
        }
    }

    /// An image finished processing and was written to `rel` inside the pack.
    pub fn sprite_saved(&mut self, id: &str, pose: SpriteKey, rel: String, as_frame: bool) {
        let Some(doc) = self.doc.as_mut().filter(|d| d.entry.id == id) else {
            return;
        };
        if as_frame {
            let animation = animation_entry(&mut doc.manifest, pose);
            animation.frames.push(rel);
        } else {
            *doc.manifest.sprites.path_mut(pose) = rel;
        }
        self.preview.pose = pose;
        self.reload_preview();
    }

    /// Processes a picked image in the background and stores it in the pack.
    pub fn import_image(&self, cx: &mut Cx, pose: SpriteKey, as_frame: bool, source: PathBuf) {
        let Some(doc) = &self.doc else { return };
        let (dir, id) = (doc.entry.dir.clone(), doc.entry.id.clone());
        let clean = self.clean_white;
        cx.background(tr("Procesando imagen…"), move || {
            let result = store_sprite(&dir, pose, as_frame, &source, clean);
            Event::SpriteSaved {
                id,
                pose,
                as_frame,
                result,
            }
        });
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let p = cx.palette();
        let Some(doc) = &mut self.doc else {
            title(
                ui,
                &p,
                tr("Editor"),
                tr("Ajusta textos, poses y animaciones"),
            );
            ui.add_space(10.0);
            card(&p).show(ui, |ui| {
                ui.label(tr("Elige un personaje de la galería para editarlo."));
                if primary(ui, &p, tr("Ir a la galería")).clicked() {
                    cx.request = Some(Request::Gallery);
                }
            });
            return;
        };

        let before = doc.manifest.clone();
        let dirty = doc.manifest != doc.saved;
        ui.horizontal(|ui| {
            let state = if dirty {
                tr("Cambios sin guardar")
            } else {
                tr("Todo guardado")
            };
            title(ui, &p, &doc.saved.name, state);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // Exports what is on disk, so pending edits must be saved first.
                let export = ui.add_enabled(
                    !dirty && !cx.is_busy(),
                    egui::Button::new(tr("Exportar .chibipack")),
                );
                if export
                    .on_disabled_hover_text(tr("Guarda los cambios antes de exportar"))
                    .clicked()
                {
                    cx.export_dialog(&doc.entry);
                }
            });
        });
        ui.add_space(10.0);

        ui.horizontal_top(|ui| {
            card(&p).show(ui, |ui| {
                ui.set_width(300.0);
                ui.vertical(|ui| {
                    let fps = cx.settings.performance.active_fps;
                    self.preview.ui(ui, &p, fps);
                });
            });
            card(&p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.set_height(ui.available_height());
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        for (tab, name) in [
                            (Tab::Details, tr("Datos")),
                            (Tab::Phrases, tr("Frases")),
                            (Tab::Poses, tr("Poses y animación")),
                        ] {
                            if chip(ui, &p, name, self.tab == tab, false).clicked() {
                                self.tab = tab;
                            }
                        }
                    });
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical()
                        .id_salt(self.tab as u8)
                        .auto_shrink(false)
                        .show(ui, |ui| {
                            ui.set_max_width(ui.available_width() - 12.0);
                            match self.tab {
                                Tab::Details => self.details(ui, &p),
                                Tab::Phrases => self.phrases(ui, &p),
                                Tab::Poses => self.poses(ui, cx),
                            }
                        });
                });
            });
        });
        if self.doc.as_ref().is_some_and(|doc| doc.manifest != before) {
            self.autosave_at = Some(std::time::Instant::now() + std::time::Duration::from_millis(450));
        }
    }

    fn details(&mut self, ui: &mut Ui, p: &ThemePalette) {
        let Some(doc) = &mut self.doc else { return };
        let m = &mut doc.manifest;
        text_field(ui, p, tr("Nombre"), &mut m.name);
        text_field(ui, p, tr("Autor"), &mut m.author);
        text_field(ui, p, tr("Versión"), &mut m.version);
        labeled(ui, p, tr("Descripción"), |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut m.description)
                    .margin(egui::Margin::symmetric(10, 7))
                    .desired_rows(3)
                    .desired_width(f32::INFINITY),
            );
        });
        labeled(ui, p, tr("Tamaño inicial"), |ui| {
            let slider = Slider::new(&mut m.default_size, 120..=400);
            ui.add(slider.clamping(egui::SliderClamping::Edits).suffix(" px"));
        });
        labeled(
            ui,
            p,
            tr("Altura mínima para reaccionar a una caída"),
            |ui| {
                let slider = Slider::new(&mut m.high_drop_threshold_px, 60.0..=600.0);
                ui.add(
                    slider
                        .clamping(egui::SliderClamping::Edits)
                        .step_by(10.0)
                        .suffix(" px"),
                );
            },
        );
        muted(
            ui,
            p,
            tr("La reacción se activa al añadir frases de «Caída alta» o una animación para esa pose."),
        );
        if let Some(theme) = &m.theme {
            ui.add_space(8.0);
            ui.separator();
            let label = if theme.name.trim().is_empty() {
                tr("Tema propio").to_string()
            } else {
                trf("Tema del personaje: {0}", &[&theme.name])
            };
            muted(ui, p, label);
        }
        ui.add_space(8.0);
        ui.separator();
        ui.label(egui::RichText::new(tr("Licencia y permisos")).strong());
        if let Some(lic) = &m.license {
            let lic_title = if lic.holder.trim().is_empty() {
                lic.name.clone()
            } else {
                format!("{} · {}", lic.name, lic.holder)
            };
            muted(ui, p, lic_title);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                let perm = |ui: &mut Ui, ok: bool, label: &str| {
                    let tint = if ok {
                        crate::studio::theme_bridge::success(p)
                    } else {
                        color(p.text_muted)
                    };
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
                        egui::RichText::new(&lic.summary)
                            .small()
                            .color(color(p.text_muted)),
                    )
                    .wrap(),
                );
            }
        } else {
            muted(ui, p, tr("Sin licencia especificada"));
        }
    }

    fn phrases(&mut self, ui: &mut Ui, p: &ThemePalette) {
        let Some(doc) = &mut self.doc else { return };
        ui.horizontal_wrapped(|ui| {
            for (i, (name, lines)) in PHRASES.iter().enumerate() {
                let filled = !lines(&mut doc.manifest.phrases).is_empty();
                if chip(ui, p, tr(name), self.phrases == i, filled).clicked() {
                    self.phrases = i;
                }
            }
        });
        ui.separator();
        let (name, lines) = PHRASES[self.phrases];
        let lines = lines(&mut doc.manifest.phrases);
        // Measured once: each row would otherwise widen the next one.
        let width = ui.available_width() - 110.0;
        let mut remove = None;
        for (i, line) in lines.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                let field = egui::TextEdit::singleline(line)
                    .id_salt((name, i))
                    .margin(egui::Margin::symmetric(10, 7))
                    .desired_width(width);
                ui.add(field);
                if ui.button(tr("Quitar")).clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            lines.remove(i);
        }
        if lines.is_empty() {
            muted(
                ui,
                p,
                tr("Sin frases: el chibi no dirá nada en este momento."),
            );
        }
        if ui.button(tr("Añadir frase")).clicked() {
            lines.push(String::new());
        }
    }

    fn poses(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let p = cx.palette();
        let Some(doc) = &mut self.doc else { return };
        ui.horizontal_wrapped(|ui| {
            for &(key, stem) in SpriteKey::ALL {
                let own =
                    self.preview.has_own_sprite(key) || doc.manifest.animations.contains_key(stem);
                if chip(ui, &p, pose_label(key), self.preview.pose == key, own).clicked() {
                    self.preview.pose = key;
                }
            }
        });
        muted(
            ui,
            &p,
            tr("• tiene imagen propia; el resto usa una pose parecida."),
        );
        ui.separator();

        let pose = self.preview.pose;
        let stem = pose_stem(pose);
        section(ui, pose_label(pose));
        ui.checkbox(
            &mut self.clean_white,
            tr("Quitar el fondo blanco de la imagen"),
        );
        let action = if self.preview.has_own_sprite(pose) {
            tr("Reemplazar imagen")
        } else {
            tr("Subir imagen")
        };
        let idle = !cx.is_busy();
        if ui.add_enabled(idle, egui::Button::new(action)).clicked() {
            let purpose = Purpose::EditorSprite { pose, frame: false };
            cx.pick(purpose, image_dialog().pick_file());
        }
        ui.add_space(6.0);

        let before = doc.manifest.animations.clone();
        let mut animated = doc.manifest.animations.contains_key(stem);
        if ui
            .checkbox(&mut animated, tr("Animación de varios cuadros"))
            .changed()
        {
            if animated {
                let own = doc.manifest.sprites.path(pose).to_string();
                let frames = &mut animation_entry(&mut doc.manifest, pose).frames;
                if doc.entry.dir.join(&own).is_file() {
                    frames.push(own);
                }
            } else {
                doc.manifest.animations.remove(stem);
            }
        }
        if let Some(animation) = doc.manifest.animations.get_mut(stem) {
            labeled(ui, &p, tr("Velocidad"), |ui| {
                ui.add(Slider::new(&mut animation.fps, 0.5..=30.0).suffix(" FPS"));
            });
            frame_list(ui, &p, &mut animation.frames);
            if ui
                .add_enabled(idle, egui::Button::new(tr("Añadir cuadro")))
                .clicked()
            {
                let purpose = Purpose::EditorSprite { pose, frame: true };
                cx.pick(purpose, image_dialog().pick_file());
            }
        }
        if doc.manifest.animations != before {
            self.reload_preview();
        }
    }
}

fn frame_list(ui: &mut Ui, p: &ThemePalette, frames: &mut Vec<String>) {
    let mut remove = None;
    let mut swap = None;
    let last = frames.len().saturating_sub(1);
    for (i, frame) in frames.iter().enumerate() {
        ui.horizontal(|ui| {
            muted(ui, p, format!("{}.", i + 1));
            ui.label(frame.strip_prefix("sprites/").unwrap_or(frame));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(tr("Quitar")).clicked() {
                    remove = Some(i);
                }
                if ui
                    .add_enabled(i < last, egui::Button::new(tr("Bajar")))
                    .clicked()
                {
                    swap = Some((i, i + 1));
                }
                if ui
                    .add_enabled(i > 0, egui::Button::new(tr("Subir")))
                    .clicked()
                {
                    swap = Some((i, i - 1));
                }
            });
        });
    }
    if frames.is_empty() {
        muted(ui, p, tr("Añade al menos dos cuadros para que se mueva."));
    }
    if let Some((a, b)) = swap {
        frames.swap(a, b);
    }
    if let Some(i) = remove {
        frames.remove(i);
    }
}

fn animation_entry(manifest: &mut CharacterManifest, pose: SpriteKey) -> &mut SpriteAnimationSpec {
    manifest
        .animations
        .entry(pose_stem(pose).to_string())
        .or_insert_with(|| SpriteAnimationSpec {
            frames: Vec::new(),
            fps: 4.0,
        })
}

fn save(doc: &mut Document, cx: &mut Cx) {
    if doc.manifest.name.trim().is_empty() {
        cx.error(tr("El personaje necesita un nombre"));
        return;
    }
    match write_manifest(&doc.entry.dir, &doc.manifest) {
        Ok(()) => {
            doc.saved = doc.manifest.clone();
            cx.gallery_dirty = true;
        }
        Err(e) => cx.error(e),
    }
}

/// Returns the path relative to the pack. A replaced image is kept as `.bak`.
fn store_sprite(
    dir: &Path,
    pose: SpriteKey,
    as_frame: bool,
    source: &Path,
    clean: bool,
) -> Result<String, String> {
    let stem = pose_stem(pose);
    let image = sprite_prep::prepare_image(source, stem, clean)?;
    let sprites = dir.join("sprites");
    let fail = |e: &dyn std::fmt::Display| trf("No se pudo guardar el sprite: {0}", &[&e]);
    fs::create_dir_all(&sprites).map_err(|e| fail(&e))?;

    let name = if as_frame {
        (1..)
            .map(|n| format!("{stem}_{n}.png"))
            .find(|n| !sprites.join(n).exists())
            .unwrap_or_default()
    } else {
        format!("{stem}.png")
    };
    let mut png = std::io::Cursor::new(Vec::new());
    image
        .write_to(&mut png, image::ImageFormat::Png)
        .map_err(|e| fail(&e))?;
    let target = sprites.join(&name);
    if target.is_file() {
        fs::copy(&target, sprites.join(format!("{name}.bak"))).map_err(|e| fail(&e))?;
    }
    write_atomic(&target, png.get_ref()).map_err(|e| fail(&e))?;
    Ok(format!("sprites/{name}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_pack(name: &str) -> CharacterEntry {
        let dir = std::env::temp_dir().join(format!("studio_ed_{}_{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("sprites")).unwrap();
        image::RgbaImage::from_pixel(16, 16, image::Rgba([9, 9, 9, 255]))
            .save(dir.join("sprites/idle.png"))
            .unwrap();
        CharacterEntry {
            id: name.to_string(),
            name: name.to_string(),
            dir,
        }
    }

    #[test]
    fn saved_manifest_reads_back_identical() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("characters/rias");
        let mut manifest = read_manifest(&root, "x").unwrap();
        manifest.phrases.hard_land.push("¡Ay! \"comillas\"".into());
        let entry = temp_pack("roundtrip");
        fs::write(entry.dir.join("character.toml"), "# nota\nname = \"a\"").unwrap();
        write_manifest(&entry.dir, &manifest).unwrap();
        write_manifest(&entry.dir, &manifest).unwrap();
        assert_eq!(read_manifest(&entry.dir, "x").unwrap(), manifest);
        let backup = fs::read_to_string(entry.dir.join("character.toml.bak")).unwrap();
        assert!(backup.starts_with("# nota"));
        let _ = fs::remove_dir_all(&entry.dir);
    }

    #[test]
    fn broken_manifest_is_not_opened() {
        let entry = temp_pack("broken");
        fs::write(entry.dir.join("character.toml"), "name = ").unwrap();
        assert!(Editor::default().open(entry.clone()).is_err());
        let _ = fs::remove_dir_all(&entry.dir);
    }

    #[test]
    fn unsaved_edits_block_opening_another_character() {
        let (a, b) = (temp_pack("a"), temp_pack("b"));
        let mut editor = Editor::default();
        editor.open(a.clone()).unwrap();
        editor.doc.as_mut().unwrap().manifest.name = "Nuevo".into();
        assert!(editor.open(b.clone()).is_err());
        editor.open(a.clone()).unwrap();
        assert_eq!(editor.doc.as_ref().unwrap().manifest.name, "Nuevo");
        for e in [a, b] {
            let _ = fs::remove_dir_all(&e.dir);
        }
    }

    #[test]
    fn replacing_a_sprite_keeps_a_backup_and_frames_are_numbered() {
        let entry = temp_pack("sprites");
        let source = entry.dir.join("sprites/idle.png");
        let original = fs::read(&source).unwrap();
        let store = |frame| store_sprite(&entry.dir, SpriteKey::Idle, frame, &source, false);
        assert_eq!(store(true).unwrap(), "sprites/idle_1.png");
        assert_eq!(store(true).unwrap(), "sprites/idle_2.png");
        assert_eq!(store(false).unwrap(), "sprites/idle.png");
        let backup = fs::read(entry.dir.join("sprites/idle.png.bak")).unwrap();
        assert_eq!(backup, original);
        let new = image::open(&source).unwrap();
        assert_eq!((new.width(), new.height()), (512, 512));
        let _ = fs::remove_dir_all(&entry.dir);
    }
}
