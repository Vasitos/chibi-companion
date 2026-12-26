//! Step-by-step guided wizard that builds a new character pack from raw drawings.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use chibi_companion::character::{
    CharacterEntry, CharacterManifest, CharacterPhrases, LicensePreset, SpriteAnimationSpec,
    SpriteKey,
};
use chibi_companion::i18n::{tr, trf};
use chibi_companion::theme::{CharacterThemeManifest, ThemeIconStyle, ThemeMotif};
use chibi_companion::{chibipack, sprite_prep};
use eframe::egui::{self, Ui};

use super::editor::write_manifest;
use crate::studio::preview::Preview;
use crate::studio::theme_bridge::{color, success, warning};
use crate::studio::widgets::{badge, card, muted, primary, section, text_field, title};
use crate::studio::{image_dialog, pose_label, pose_stem, Cx, Event, Purpose, Request};

/// Hidden from the gallery by its leading dot; renamed to the final id on save.
const DRAFT_DIR: &str = ".studio-draft";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum WizardStep {
    #[default]
    Identity,
    Drawings,
    Preview,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum PersonalityPreset {
    #[default]
    Cheerful,
    Tsundere,
    Chill,
}

impl PersonalityPreset {
    const ALL: [Self; 3] = [Self::Cheerful, Self::Tsundere, Self::Chill];

    fn label(self) -> &'static str {
        match self {
            Self::Cheerful => tr("Alegre"),
            Self::Tsundere => tr("Tsundere"),
            Self::Chill => tr("Relajada"),
        }
    }

    fn phrases(self) -> CharacterPhrases {
        match self {
            Self::Cheerful => CharacterPhrases::default(),
            Self::Tsundere => CharacterPhrases {
                intro: vec![
                    tr("No te acostumbres, solo pasé a vigilar que trabajes.").into(),
                    tr("Hmph... ya llegué. A lo tuyo.").into(),
                ],
                outro: vec![
                    tr("Me voy. Más te vale descansar.").into(),
                    tr("Hmph... nos vemos luego.").into(),
                ],
                happy: vec![tr("Nada mal... te doy crédito esta vez.").into()],
                pet: vec![tr("¡Tsk! Quita esa mano... bueno, solo un segundo.").into()],
                drag: vec![tr("¡Suéltame! ¡No me levantes así!").into()],
                hard_land: vec![tr(
                    "¡Tsk! Aterrizaje limpio... pero no vuelvas a soltarme tan alto.",
                )
                .into()],
                ..CharacterPhrases::default()
            },
            Self::Chill => CharacterPhrases {
                intro: vec![
                    tr("Hola~ sin prisas, hoy vamos paso a paso.").into(),
                    tr("Lista para acompañarte en calma.").into(),
                ],
                outro: vec![tr("Descansa bien, nos vemos pronto~").into()],
                happy: vec![tr("Qué buen ritmo llevas~").into()],
                pet: vec![tr("Mmm... qué relajante~").into()],
                drag: vec![tr("Oye, despacio que me mareo~").into()],
                ..CharacterPhrases::default()
            },
        }
    }
}

const RECOMMENDED_POSES: [SpriteKey; 6] = [
    SpriteKey::Idle,
    SpriteKey::Wave,
    SpriteKey::Walk,
    SpriteKey::Happy,
    SpriteKey::Sleep,
    SpriteKey::Gaming,
];

pub struct Creator {
    step: WizardStep,
    id: String,
    /// The id follows the name until the user edits it.
    id_edited: bool,
    name: String,
    author: String,
    description: String,
    personality: PersonalityPreset,
    license: Option<LicensePreset>,
    custom_theme_enabled: bool,
    theme_name: String,
    theme_is_dark: bool,
    theme_bg: [u8; 3],
    theme_accent: [u8; 3],
    theme_motif: ThemeMotif,
    theme_animated_bg: bool,
    theme_icon_style: ThemeIconStyle,
    theme_corner_radius: u8,
    theme_font_path: Option<PathBuf>,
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
            step: WizardStep::Identity,
            id: String::new(),
            id_edited: false,
            name: String::new(),
            author: String::new(),
            description: String::new(),
            personality: PersonalityPreset::Cheerful,
            license: None,
            custom_theme_enabled: false,
            theme_name: String::new(),
            theme_is_dark: true,
            theme_bg: [32, 24, 42],
            theme_accent: [232, 121, 184],
            theme_motif: ThemeMotif::Default,
            theme_animated_bg: false,
            theme_icon_style: ThemeIconStyle::Default,
            theme_corner_radius: 12,
            theme_font_path: None,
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
    let id = out.trim_end_matches('-');
    if id.is_empty() && name.chars().any(char::is_alphabetic) {
        // A name in Japanese has no letters an id may use.
        let hash = name
            .trim()
            .chars()
            .fold(0u32, |h, c| h.wrapping_mul(31) ^ c as u32);
        return format!("chibi-{hash:08x}");
    }
    id.to_string()
}

/// Splits `dance_2` into its pose and frame number; plain poses have no number.
fn parse_stem(stem: &str) -> Option<(SpriteKey, Option<u32>)> {
    if let Some(key) = SpriteKey::from_name(stem) {
        return Some((key, None));
    }
    let (pose, number) = stem.rsplit_once('_')?;
    Some((SpriteKey::from_name(pose)?, Some(number.parse().ok()?)))
}

fn is_supported_image(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    path.is_file() && matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp")
}

/// Recognized drawings in `dir`, plus how many images had an unknown name.
fn scan_folder(dir: &Path) -> Result<(BTreeMap<String, PathBuf>, usize), String> {
    let mut found = BTreeMap::new();
    let mut unknown = 0;
    let entries = fs::read_dir(dir).map_err(|e| trf("No se pudo leer la carpeta: {0}", &[&e]))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if !is_supported_image(&path) {
            continue;
        }
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();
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

fn prepare(
    draft: &Path,
    images: &BTreeMap<String, PathBuf>,
    clean: bool,
    theme_font: Option<&Path>,
) -> Result<(), String> {
    let _ = fs::remove_dir_all(draft);
    let sprites = draft.join("sprites");
    fs::create_dir_all(&sprites)
        .map_err(|e| trf("No se puede escribir en {0}: {1}", &[&draft.display(), &e]))?;
    for (stem, source) in images {
        sprite_prep::prepare_image(source, stem, clean)?
            .save(sprites.join(format!("{stem}.png")))
            .map_err(|e| trf("No se pudo guardar {0}.png: {1}", &[&stem, &e]))?;
    }
    if let Some(font_src) = theme_font {
        let ext = font_src
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .filter(|e| e == "ttf" || e == "otf")
            .unwrap_or_else(|| "ttf".to_string());
        let theme_dir = draft.join("theme");
        fs::create_dir_all(&theme_dir)
            .map_err(|e| trf("No se puede escribir en {0}: {1}", &[&theme_dir.display(), &e]))?;
        fs::copy(font_src, theme_dir.join(format!("font.{ext}")))
            .map_err(|e| trf("No se pudo copiar la fuente: {0}", &[&e]))?;
    }
    Ok(())
}

/// Moves the prepared draft to `characters/<id>/`.
fn install(root: &Path, id: &str, manifest: &CharacterManifest) -> Result<CharacterEntry, String> {
    chibipack::validate_id(id)?;
    let dir = root.join(id);
    if dir.exists() {
        return Err(trf("Ya existe un personaje con el id «{0}»", &[&id]));
    }
    let draft = root.join(DRAFT_DIR);
    write_manifest(&draft, manifest)?;
    fs::rename(&draft, &dir).map_err(|e| trf("No se pudo crear el personaje: {0}", &[&e]))?;
    Ok(CharacterEntry {
        id: id.to_string(),
        name: manifest.name.clone(),
        dir,
    })
}

impl Creator {
    pub fn has_unsaved_changes(&self) -> bool {
        self.saved.is_none()
            && (!self.images.is_empty()
                || !self.name.is_empty()
                || !self.author.is_empty()
                || !self.description.is_empty()
                || !self.id.is_empty())
    }

    pub fn release_preview(&mut self) {
        self.preview.release();
    }

    fn manifest(&self) -> CharacterManifest {
        let or = |value: &str, default: &str| {
            let value = value.trim();
            if value.is_empty() { default } else { value }.to_string()
        };
        let author = or(&self.author, tr("Anónimo"));
        let theme = self.custom_theme_enabled.then(|| {
            let hex = |c: [u8; 3]| format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2]);
            let shift = |c: [u8; 3], d: i16| -> [u8; 3] {
                [
                    (c[0] as i16 + d).clamp(0, 255) as u8,
                    (c[1] as i16 + d).clamp(0, 255) as u8,
                    (c[2] as i16 + d).clamp(0, 255) as u8,
                ]
            };
            let step = if self.theme_is_dark { 14 } else { -12 };
            let surface = shift(self.theme_bg, step);
            let hover = shift(self.theme_bg, step * 2);
            let border = shift(self.theme_bg, step * 3);
            let accent_hover = shift(self.theme_accent, 20);
            CharacterThemeManifest {
                name: or(&self.theme_name, &or(&self.name, &self.id)),
                is_dark: self.theme_is_dark,
                motif: self.theme_motif,
                animated_background: self.theme_animated_bg
                    && self.theme_motif != ThemeMotif::Default,
                icon_style: self.theme_icon_style,
                corner_radius: Some(self.theme_corner_radius.clamp(6, 18)),
                font: self.theme_font_path.as_deref().map(|p| {
                    let ext = p
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.to_ascii_lowercase())
                        .filter(|e| e == "ttf" || e == "otf")
                        .unwrap_or_else(|| "ttf".to_string());
                    format!("theme/font.{ext}")
                }),
                particle_colors: if self.theme_motif != ThemeMotif::Default {
                    vec![hex(self.theme_accent), hex(accent_hover)]
                } else {
                    Vec::new()
                },
                bg: Some(hex(self.theme_bg)),
                surface: Some(hex(surface)),
                hover: Some(hex(hover)),
                border: Some(hex(border)),
                accent: Some(hex(self.theme_accent)),
                accent_hover: Some(hex(accent_hover)),
                bubble_bg: Some(hex(surface)),
                bubble_border: Some(hex(self.theme_accent)),
                ..Default::default()
            }
        });
        CharacterManifest {
            name: or(&self.name, &self.id),
            author: author.clone(),
            description: self.description.trim().to_string(),
            animations: animations(self.images.keys()),
            phrases: self.personality.phrases(),
            theme,
            license: self.license.map(|l| l.build(&author)),
            ..Default::default()
        }
    }

    pub fn folder_picked(&mut self, cx: &mut Cx, dir: &Path) {
        match scan_folder(dir) {
            Ok((found, _)) if found.is_empty() => cx.error(tr(
                "Ninguna imagen tiene nombre de pose (idle.png, wave.png, dance_1.png…)",
            )),
            Ok((found, unknown)) => {
                let mut text = trf("{0} imágenes añadidas", &[&found.len()]);
                if unknown > 0 {
                    text.push_str(&trf(", {0} ignoradas por su nombre", &[&unknown]));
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

    pub fn theme_font_picked(&mut self, path: PathBuf) {
        self.theme_font_path = Some(path);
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
                self.step = WizardStep::Preview;
            }
            Err(e) => cx.error(e),
        }
    }

    fn absorb_dropped_files(&mut self, ui: &Ui, cx: &mut Cx) {
        let dropped: Vec<PathBuf> = ui.ctx().input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if dropped.is_empty() {
            return;
        }
        let mut added = 0usize;
        for path in dropped {
            if path.is_dir() {
                self.folder_picked(cx, &path);
                continue;
            }
            if !is_supported_image(&path) {
                continue;
            }
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_lowercase();
            let stem = stem.strip_prefix("chibi_").unwrap_or(&stem);
            if let Some((key, None)) = parse_stem(stem) {
                self.images.insert(pose_stem(key).to_string(), path);
                added += 1;
            } else if let Some((key, Some(n))) = parse_stem(stem) {
                self.images.insert(format!("{}_{n}", pose_stem(key)), path);
                added += 1;
            } else if !self.images.contains_key("idle") {
                self.images.insert("idle".to_string(), path);
                added += 1;
            } else {
                self.images.insert(pose_stem(self.pose).to_string(), path);
                added += 1;
            }
        }
        if added > 0 {
            self.prepared = false;
            cx.toast(trf("{0} dibujo(s) añadidos", &[&added]));
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let p = cx.palette();
        title(
            ui,
            &p,
            tr("Crear personaje"),
            tr("Asistente guiado en 3 pasos — sin código ni terminal"),
        );
        if self.has_unsaved_changes() && !cx.is_busy() {
            if ui.button(tr("Descartar")).clicked() {
                *self = Self::default();
            }
        }
        ui.add_space(8.0);
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(940.0) - 8.0);
                if let Some(entry) = self.saved.clone() {
                    self.finished(ui, cx, &entry);
                    return;
                }
                self.stepper(ui, cx);
                ui.add_space(6.0);
                ui.add_enabled_ui(!cx.is_busy(), |ui| match self.step {
                    WizardStep::Identity => {
                        card(&p).show(ui, |ui| self.step_identity(ui, cx));
                    }
                    WizardStep::Drawings => {
                        self.absorb_dropped_files(ui, cx);
                        card(&p).show(ui, |ui| self.step_drawings(ui, cx));
                    }
                    WizardStep::Preview => {
                        card(&p).show(ui, |ui| self.step_preview(ui, cx));
                    }
                });
            });
    }

    fn stepper(&mut self, ui: &mut Ui, cx: &Cx) {
        let p = cx.palette();
        let identity_ok = !self.name.trim().is_empty() && chibipack::validate_id(&self.id).is_ok();
        let steps = [
            (WizardStep::Identity, tr("1. Identidad"), identity_ok),
            (
                WizardStep::Drawings,
                tr("2. Dibujos y fondo"),
                self.images.contains_key("idle"),
            ),
            (WizardStep::Preview, tr("3. Vista previa"), self.prepared),
        ];
        ui.horizontal_wrapped(|ui| {
            for (step, label, done) in steps {
                let active = self.step == step;
                let tint = if active {
                    color(p.accent)
                } else if done {
                    success(&p)
                } else {
                    color(p.text_muted)
                };
                let can_jump = match step {
                    WizardStep::Identity => true,
                    WizardStep::Drawings => identity_ok,
                    WizardStep::Preview => self.prepared,
                };
                let text = if done && !active {
                    format!("✓ {label}")
                } else {
                    label.to_string()
                };
                ui.add_enabled_ui(can_jump, |ui| {
                    let btn = egui::Button::new(egui::RichText::new(text).color(tint).strong())
                        .fill(if active {
                            color(p.hover)
                        } else {
                            color(p.surface)
                        });
                    if ui.add(btn).clicked() {
                        self.step = step;
                    }
                });
            }
        });
    }

    fn step_identity(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let p = cx.palette();
        ui.set_width(ui.available_width());
        section(ui, tr("Paso 1 · Dale identidad a tu chibi"));
        muted(
            ui,
            &p,
            tr("Ponle un nombre y elige su estilo de frases. Podrás personalizar cada frase luego en el Editor."),
        );
        ui.add_space(6.0);
        text_field(ui, &p, tr("Nombre del personaje"), &mut self.name);
        if !self.id_edited {
            self.id = slug(&self.name);
        }
        text_field(ui, &p, tr("Autor (opcional)"), &mut self.author);
        text_field(
            ui,
            &p,
            tr("Descripción corta (opcional)"),
            &mut self.description,
        );

        ui.add_space(6.0);
        ui.label(tr("Personalidad inicial"));
        ui.horizontal_wrapped(|ui| {
            for preset in PersonalityPreset::ALL {
                ui.selectable_value(&mut self.personality, preset, preset.label());
            }
        });

        ui.add_space(8.0);
        ui.label(tr("Licencia y permisos"));
        let selected_license_text = self
            .license
            .map(LicensePreset::label)
            .unwrap_or_else(|| tr("Selecciona una licencia…"));
        egui::ComboBox::from_id_salt("creator_license")
            .width((ui.available_width() - 12.0).min(420.0))
            .selected_text(selected_license_text)
            .show_ui(ui, |ui| {
                for preset in LicensePreset::ALL {
                    ui.selectable_value(&mut self.license, Some(preset), preset.label());
                }
            });
        if let Some(preset) = self.license {
            let preview = preset.build(if self.author.trim().is_empty() {
                tr("Anónimo")
            } else {
                self.author.trim()
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                let perm = |ui: &mut Ui, ok: bool, label: &str| {
                    let tint = if ok { success(&p) } else { color(p.text_muted) };
                    let mark = if ok { "✓" } else { "✕" };
                    badge(ui, &format!("{mark} {label}"), tint);
                };
                perm(ui, preview.allow_in_app, tr("Uso en app"));
                perm(ui, preview.allow_other_apps, tr("Otras apps"));
                perm(ui, preview.allow_derivatives, tr("Derivados"));
                perm(ui, preview.allow_redistribution, tr("Redistribución"));
                perm(ui, preview.allow_commercial, tr("Comercial"));
            });
            if !preview.summary.is_empty() {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(preview.summary)
                            .small()
                            .color(color(p.text_muted)),
                    )
                    .wrap(),
                );
            }
        }

        ui.add_space(6.0);
        egui::CollapsingHeader::new(tr("Tema personalizado (opcional)"))
            .default_open(self.custom_theme_enabled)
            .show(ui, |ui| {
                ui.checkbox(
                    &mut self.custom_theme_enabled,
                    tr("Incluir tema propio en este .chibipack"),
                );
                if self.custom_theme_enabled {
                    ui.add_space(4.0);
                    text_field(ui, &p, tr("Nombre del tema"), &mut self.theme_name);
                    ui.horizontal_wrapped(|ui| {
                        ui.selectable_value(&mut self.theme_is_dark, true, tr("Modo oscuro"));
                        ui.selectable_value(&mut self.theme_is_dark, false, tr("Modo claro"));
                        ui.add_space(8.0);
                        ui.label(tr("Fondo:"));
                        ui.color_edit_button_srgb(&mut self.theme_bg);
                        ui.label(tr("Acento:"));
                        ui.color_edit_button_srgb(&mut self.theme_accent);
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label(tr("Motivo:"));
                        for (m, label) in [
                            (ThemeMotif::Default, tr("Ninguno")),
                            (ThemeMotif::Petals, tr("Pétalos")),
                            (ThemeMotif::Flowers, tr("Flores")),
                            (ThemeMotif::Leaves, tr("Hojas")),
                            (ThemeMotif::Stars, tr("Estrellas")),
                            (ThemeMotif::Hearts, tr("Corazones")),
                            (ThemeMotif::Sparkles, tr("Destellos")),
                        ] {
                            ui.selectable_value(&mut self.theme_motif, m, label);
                        }
                    });
                    if self.theme_motif != ThemeMotif::Default {
                        ui.checkbox(
                            &mut self.theme_animated_bg,
                            tr("Animar motivo en el fondo"),
                        );
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.label(tr("Iconos:"));
                        ui.selectable_value(
                            &mut self.theme_icon_style,
                            ThemeIconStyle::Default,
                            tr("Estándar"),
                        );
                        ui.selectable_value(
                            &mut self.theme_icon_style,
                            ThemeIconStyle::Floral,
                            tr("Floral"),
                        );
                        ui.add_space(8.0);
                        ui.label(tr("Bordes:"));
                        ui.add(egui::Slider::new(&mut self.theme_corner_radius, 6..=18).suffix(" px"));
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label(tr("Fuente (opcional):"));
                        if ui
                            .add_enabled(!cx.is_busy(), egui::Button::new(tr("Elegir fuente (.ttf/.otf)")))
                            .clicked()
                        {
                            let dialog = rfd::AsyncFileDialog::new()
                                .set_title(tr("Elegir fuente (.ttf/.otf)"))
                                .add_filter("Font", &["ttf", "otf"]);
                            cx.pick(Purpose::CreatorThemeFont, dialog.pick_file());
                        }
                        if let Some(fp) = &self.theme_font_path {
                            let fname = fp
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("font.ttf");
                            muted(ui, &p, fname);
                            if ui.small_button(tr("Quitar")).clicked() {
                                self.theme_font_path = None;
                                self.prepared = false;
                            }
                        }
                    });
                }
            });

        ui.add_space(4.0);
        egui::CollapsingHeader::new(tr("Opciones avanzadas"))
            .default_open(false)
            .show(ui, |ui| {
                let before = self.id.clone();
                text_field(ui, &p, tr("Id de carpeta"), &mut self.id);
                self.id_edited |= self.id != before;
            });

        ui.add_space(10.0);
        let err = if self.name.trim().is_empty() {
            Some(tr("Escribe un nombre para continuar.").to_string())
        } else if self.license.is_none() {
            Some(tr("Selecciona una licencia para continuar.").to_string())
        } else {
            chibipack::validate_id(&self.id).err()
        };
        ui.horizontal(|ui| {
            ui.add_enabled_ui(err.is_none(), |ui| {
                if primary(ui, &p, tr("Siguiente: Añadir dibujos →")).clicked() {
                    self.step = WizardStep::Drawings;
                }
            });
            if let Some(msg) = err {
                muted(ui, &p, msg);
            }
        });
    }

    fn step_drawings(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let p = cx.palette();
        ui.set_width(ui.available_width());
        section(ui, tr("Paso 2 · Añade tus dibujos y limpia el fondo"));
        muted(
            ui,
            &p,
            tr("Arrastra imágenes aquí (PNG, JPG o WebP), elige una carpeta completa o asigna poses una por una. Solo «Reposo (idle)» es obligatoria."),
        );
        ui.add_space(6.0);

        ui.horizontal_wrapped(|ui| {
            if primary(ui, &p, tr("Importar carpeta completa")).clicked() {
                let dialog = rfd::AsyncFileDialog::new().set_title(tr("Carpeta con dibujos"));
                cx.pick(Purpose::CreatorFolder, dialog.pick_folder());
            }
            ui.add_space(8.0);
            egui::ComboBox::from_id_salt("creator_pose")
                .selected_text(pose_label(self.pose))
                .show_ui(ui, |ui| {
                    for &(key, _) in SpriteKey::ALL {
                        ui.selectable_value(&mut self.pose, key, pose_label(key));
                    }
                });
            if ui.button(tr("Elegir imagen")).clicked() {
                cx.pick(Purpose::CreatorPose(self.pose), image_dialog().pick_file());
            }
        });

        ui.add_space(8.0);
        ui.label(tr("Poses recomendadas"));
        egui::Grid::new("recommended_poses")
            .num_columns(3)
            .spacing([14.0, 6.0])
            .show(ui, |ui| {
                for key in RECOMMENDED_POSES {
                    let stem = pose_stem(key);
                    let present = self.images.contains_key(stem);
                    ui.label(pose_label(key));
                    if present {
                        badge(ui, tr("Lista"), success(&p));
                    } else if key == SpriteKey::Idle {
                        badge(ui, tr("Obligatoria"), warning(&p));
                    } else {
                        muted(ui, &p, tr("Opcional"));
                    }
                    let btn_label = if present {
                        tr("Cambiar")
                    } else {
                        tr("Elegir imagen")
                    };
                    if ui.small_button(btn_label).clicked() {
                        cx.pick(Purpose::CreatorPose(key), image_dialog().pick_file());
                    }
                    ui.end_row();
                }
            });

        if !self.images.is_empty() {
            ui.add_space(8.0);
            ui.label(trf("Imágenes cargadas ({0})", &[&self.images.len()]));
            let mut remove = None;
            egui::Grid::new("drawings")
                .num_columns(3)
                .spacing([18.0, 6.0])
                .show(ui, |ui| {
                    for (stem, path) in &self.images {
                        ui.label(stem);
                        let file = path.file_name().unwrap_or_default().to_string_lossy();
                        muted(ui, &p, file);
                        if ui.small_button(tr("Quitar")).clicked() {
                            remove = Some(stem.clone());
                        }
                        ui.end_row();
                    }
                });
            if let Some(stem) = remove {
                self.images.remove(&stem);
                self.prepared = false;
            }
        }

        ui.add_space(8.0);
        if ui
            .checkbox(
                &mut self.clean_white,
                tr("Quitar fondos blancos automáticamente y centrar a 512×512"),
            )
            .changed()
        {
            self.prepared = false;
        }

        ui.add_space(8.0);
        let has_idle = self.images.contains_key("idle");
        ui.horizontal_wrapped(|ui| {
            if ui.button(tr("← Anterior")).clicked() {
                self.step = WizardStep::Identity;
            }
            ui.add_enabled_ui(has_idle, |ui| {
                let label = if self.prepared {
                    tr("Ver vista previa →")
                } else {
                    tr("Limpiar y ver vista previa →")
                };
                if primary(ui, &p, label).clicked() {
                    if self.prepared {
                        self.step = WizardStep::Preview;
                    } else {
                        let draft = cx.characters_dir.join(DRAFT_DIR);
                        let (images, clean) = (self.images.clone(), self.clean_white);
                        let font_path = self
                            .custom_theme_enabled
                            .then(|| self.theme_font_path.clone())
                            .flatten();
                        cx.background(tr("Limpiando fondo y preparando sprites…"), move || {
                            Event::DraftReady(prepare(&draft, &images, clean, font_path.as_deref()))
                        });
                    }
                }
            });
            if !has_idle {
                muted(ui, &p, tr("Añade al menos la pose «Reposo (idle)»."));
            }
        });
    }

    fn step_preview(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let p = cx.palette();
        ui.set_width(ui.available_width());
        section(ui, tr("Paso 3 · Vista previa y activar"));
        muted(
            ui,
            &p,
            tr("Así se verá tu personaje ya recortado y centrado. Si todo se ve bien, créalo y aparecerá en tu escritorio."),
        );
        ui.add_space(6.0);
        self.preview.ui(ui, &p, cx.settings.performance.active_fps);

        ui.add_space(8.0);
        let problem = if self.name.trim().is_empty() {
            Some(tr("Escribe un nombre para el personaje.").to_string())
        } else {
            chibipack::validate_id(&self.id).err()
        };
        ui.horizontal_wrapped(|ui| {
            if ui.button(tr("← Volver a dibujos")).clicked() {
                self.step = WizardStep::Drawings;
            }
            ui.add_enabled_ui(problem.is_none(), |ui| {
                if primary(ui, &p, tr("Crear y activar en mi escritorio")).clicked() {
                    match install(&cx.characters_dir, &self.id, &self.manifest()) {
                        Ok(entry) => {
                            cx.gallery_dirty = true;
                            cx.activate(&entry.id, &entry.name);
                            self.saved = Some(entry);
                        }
                        Err(e) => cx.error(e),
                    }
                }
            });
        });
        if let Some(problem) = problem {
            muted(ui, &p, problem);
        }
    }

    fn finished(&mut self, ui: &mut Ui, cx: &mut Cx, entry: &CharacterEntry) {
        let p = cx.palette();
        card(&p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            badge(ui, tr("¡Creado y activo!"), success(&p));
            ui.label(
                egui::RichText::new(trf(
                    "{0} ya está en tu escritorio y galería",
                    &[&entry.name],
                ))
                .size(18.0)
                .color(color(p.text)),
            );
            ui.horizontal_wrapped(|ui| {
                if primary(ui, &p, tr("Compartir como .chibipack")).clicked() && !cx.is_busy() {
                    cx.export_dialog(entry);
                }
                if ui.button(tr("Editar frases y animaciones")).clicked() {
                    cx.request = Some(Request::Edit(entry.clone()));
                }
                if ui.button(tr("Crear otro")).clicked() {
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
    fn only_unfinished_drafts_block_closing() {
        let mut creator = Creator::default();
        assert!(!creator.has_unsaved_changes());
        creator.name = "Mochi".into();
        assert!(creator.has_unsaved_changes());
        creator.saved = Some(CharacterEntry {
            id: "mochi".into(),
            name: creator.name.clone(),
            dir: PathBuf::new(),
        });
        assert!(!creator.has_unsaved_changes());
    }

    #[test]
    fn slugs_are_valid_ids() {
        assert_eq!(slug("Mi Chibi Ñandú!"), "mi-chibi-nandu");
        assert_eq!(slug("  --  "), "");
        assert_ne!(slug("初音ミク"), slug("さくら"));
        for name in ["DRX Akali (Elite)", "ñ", "さくら", &"largo ".repeat(40)] {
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
        prepare(&root.join(DRAFT_DIR), &images, true, None).unwrap();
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
        prepare(&root.join(DRAFT_DIR), &creator.images, true, None).unwrap();
        assert!(install(&root, "nuevo", &creator.manifest()).is_err());
        let _ = fs::remove_dir_all(&root);
    }
}
