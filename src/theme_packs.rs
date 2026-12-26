//! Independent theme packs (`.chibitheme`) decoupled from individual characters.
//! Stored under `<data_dir>/themes/<id>/theme.toml` (+ optional `font.ttf`/`.otf`).
//! Zero retained RAM when inactive: only the active theme pack's manifest & font are read.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use zip::ZipArchive;

use crate::i18n::{tr, trf};
use crate::theme::{CharacterThemeManifest, ThemeIconStyle, ThemeMotif};

pub const EXTENSION: &str = "chibitheme";
const MAX_THEME_ZIP_BYTES: u64 = 4 * 1024 * 1024;
const MAX_FONT_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ThemePackManifest {
    pub id: String,
    pub name: String,
    pub author: String,
    pub version: String,
    pub description: String,
    pub theme: CharacterThemeManifest,
}

impl Default for ThemePackManifest {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            author: "Chibi Companion".to_string(),
            version: "1.0.0".to_string(),
            description: String::new(),
            theme: CharacterThemeManifest::default(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct InstalledThemePack {
    pub manifest: ThemePackManifest,
    pub dir: PathBuf,
}

impl InstalledThemePack {
    pub fn font_path(&self) -> Option<PathBuf> {
        let rel = self.manifest.theme.font.as_deref()?.trim();
        if rel.is_empty() || rel.contains("..") {
            return None;
        }
        let candidate = self.dir.join(rel);
        candidate.is_file().then_some(candidate)
    }
}

/// Curated standalone theme packs users can install in 1 click without touching any character.
pub fn builtin_catalog() -> Vec<ThemePackManifest> {
    vec![
        ThemePackManifest {
            id: "cyberpunk-neon".into(),
            name: "Cyberpunk Neon".into(),
            author: "Chibi Companion".into(),
            version: "1.0.0".into(),
            description: tr("Estética synthwave oscura con acentos cian/magenta y chispas neón.")
                .into(),
            theme: CharacterThemeManifest {
                name: "Cyberpunk Neon".into(),
                is_dark: true,
                motif: ThemeMotif::Sparkles,
                animated_background: true,
                icon_style: ThemeIconStyle::Default,
                corner_radius: Some(8),
                font: None,
                particle_colors: vec![
                    "#00F5D4".into(),
                    "#FF2E97".into(),
                    "#9B5DE5".into(),
                    "#FEE440".into(),
                ],
                bg: Some("#0D0B1A".into()),
                surface: Some("#16122B".into()),
                hover: Some("#231D42".into()),
                border: Some("#3B2E66".into()),
                text: Some("#F2F5FF".into()),
                text_muted: Some("#A4A9D6".into()),
                accent: Some("#00E5C8".into()),
                accent_hover: Some("#FF3B9A".into()),
                accent_text: Some("#0B0A14".into()),
                bubble_bg: Some("#15112A".into()),
                bubble_border: Some("#00E5C8".into()),
                bubble_text: Some("#F2F5FF".into()),
            },
        },
        ThemePackManifest {
            id: "cozy-cafe".into(),
            name: "Cozy Café".into(),
            author: "Chibi Companion".into(),
            version: "1.0.0".into(),
            description: tr("Paleta cálida de cafetería con crema latte, caramelo y hojas suaves.")
                .into(),
            theme: CharacterThemeManifest {
                name: "Cozy Café".into(),
                is_dark: false,
                motif: ThemeMotif::Leaves,
                animated_background: true,
                icon_style: ThemeIconStyle::Default,
                corner_radius: Some(14),
                font: None,
                particle_colors: vec![
                    "#D99B66".into(),
                    "#C67B5C".into(),
                    "#E8C39E".into(),
                    "#A8B88A".into(),
                ],
                bg: Some("#FAF3EB".into()),
                surface: Some("#F2E5D5".into()),
                hover: Some("#E8D5BF".into()),
                border: Some("#D4BC9F".into()),
                text: Some("#3D291D".into()),
                text_muted: Some("#7E6250".into()),
                accent: Some("#B86B43".into()),
                accent_hover: Some("#CC7C52".into()),
                accent_text: Some("#FFFDF9".into()),
                bubble_bg: Some("#FFF9F2".into()),
                bubble_border: Some("#B86B43".into()),
                bubble_text: Some("#3D291D".into()),
            },
        },
        ThemePackManifest {
            id: "midnight-starlight".into(),
            name: "Midnight Starlight".into(),
            author: "Chibi Companion".into(),
            version: "1.0.0".into(),
            description: tr("Noche estrellada en índigo profundo con destellos dorados.").into(),
            theme: CharacterThemeManifest {
                name: "Midnight Starlight".into(),
                is_dark: true,
                motif: ThemeMotif::Stars,
                animated_background: true,
                icon_style: ThemeIconStyle::Default,
                corner_radius: Some(12),
                font: None,
                particle_colors: vec![
                    "#FDE68A".into(),
                    "#93C5FD".into(),
                    "#C4B5FD".into(),
                    "#F9A8D4".into(),
                ],
                bg: Some("#0F1326".into()),
                surface: Some("#181F3D".into()),
                hover: Some("#242E57".into()),
                border: Some("#3A487A".into()),
                text: Some("#F1F5FF".into()),
                text_muted: Some("#A6B4DB".into()),
                accent: Some("#F5C451".into()),
                accent_hover: Some("#FCD77A".into()),
                accent_text: Some("#101428".into()),
                bubble_bg: Some("#161D38".into()),
                bubble_border: Some("#F5C451".into()),
                bubble_text: Some("#F1F5FF".into()),
            },
        },
        ThemePackManifest {
            id: "winter-frost".into(),
            name: "Winter Frost".into(),
            author: "Chibi Companion".into(),
            version: "1.0.0".into(),
            description: tr("Hielo nórdico con azules cristalinos y destellos invernales.").into(),
            theme: CharacterThemeManifest {
                name: "Winter Frost".into(),
                is_dark: true,
                motif: ThemeMotif::Sparkles,
                animated_background: true,
                icon_style: ThemeIconStyle::Default,
                corner_radius: Some(14),
                font: None,
                particle_colors: vec![
                    "#E0F2FE".into(),
                    "#7DD3FC".into(),
                    "#BAE6FD".into(),
                    "#C7D2FE".into(),
                ],
                bg: Some("#0E1A26".into()),
                surface: Some("#152638".into()),
                hover: Some("#1F3750".into()),
                border: Some("#335575".into()),
                text: Some("#F0F8FF".into()),
                text_muted: Some("#9EC2DE".into()),
                accent: Some("#60C8F5".into()),
                accent_hover: Some("#8CD9FA".into()),
                accent_text: Some("#0B1622".into()),
                bubble_bg: Some("#142436".into()),
                bubble_border: Some("#60C8F5".into()),
                bubble_text: Some("#F0F8FF".into()),
            },
        },
    ]
}

pub fn themes_dir() -> PathBuf {
    crate::config::data_dir().join("themes")
}

pub fn discover_theme_packs(root: &Path) -> Vec<InstalledThemePack> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let manifest_path = dir.join("theme.toml");
        if let Ok(raw) = fs::read_to_string(&manifest_path) {
            if let Ok(mut manifest) = toml::from_str::<ThemePackManifest>(&raw) {
                if manifest.id.trim().is_empty() {
                    manifest.id = entry.file_name().to_string_lossy().to_string();
                }
                if manifest.name.trim().is_empty() {
                    manifest.name = manifest.id.clone();
                }
                if manifest.theme.name.trim().is_empty() {
                    manifest.theme.name = manifest.name.clone();
                }
                out.push(InstalledThemePack { manifest, dir });
            }
        }
    }
    out.sort_by(|a, b| a.manifest.name.to_lowercase().cmp(&b.manifest.name.to_lowercase()));
    out
}

pub fn load_theme_pack(root: &Path, id: &str) -> Option<InstalledThemePack> {
    let clean = sanitize_id(id)?;
    let dir = root.join(&clean);
    let raw = fs::read_to_string(dir.join("theme.toml")).ok()?;
    let mut manifest: ThemePackManifest = toml::from_str(&raw).ok()?;
    if manifest.id.trim().is_empty() {
        manifest.id = clean;
    }
    Some(InstalledThemePack { manifest, dir })
}

pub fn install_builtin_theme(manifest: &ThemePackManifest, root: &Path) -> Result<PathBuf, String> {
    let clean = sanitize_id(&manifest.id)
        .ok_or_else(|| tr("ID de tema no válido").to_string())?;
    let dir = root.join(&clean);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let toml_text = toml::to_string_pretty(manifest).map_err(|e| e.to_string())?;
    fs::write(dir.join("theme.toml"), toml_text).map_err(|e| e.to_string())?;
    Ok(dir)
}

pub fn remove_theme_pack(root: &Path, id: &str) -> Result<(), String> {
    let clean = sanitize_id(id).ok_or_else(|| tr("ID de tema no válido").to_string())?;
    let dir = root.join(clean);
    if dir.exists() {
        fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Imports a standalone `.chibitheme` ZIP archive (containing `theme.toml` and optional `font.ttf`/`.otf`)
/// or a plain `.toml` theme manifest into `root`.
pub fn import_theme_pack(src: &Path, root: &Path) -> Result<ThemePackManifest, String> {
    let ext = src
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext == "toml" {
        let raw = fs::read_to_string(src).map_err(|e| e.to_string())?;
        let mut manifest: ThemePackManifest =
            toml::from_str(&raw).map_err(|e| trf("theme.toml no válido: {0}", &[&e]))?;
        if manifest.id.trim().is_empty() {
            manifest.id = src
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("custom-theme")
                .to_ascii_lowercase();
        }
        install_builtin_theme(&manifest, root)?;
        return Ok(manifest);
    }

    let file = fs::File::open(src).map_err(|e| e.to_string())?;
    let mut zip = ZipArchive::new(file).map_err(|e| trf("Archivo .chibitheme no válido: {0}", &[&e]))?;
    let mut manifest_bytes: Option<Vec<u8>> = None;
    let mut font_entry: Option<(String, Vec<u8>)> = None;
    let mut total = 0u64;

    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().replace('\\', "/");
        if name.contains("..") || name.starts_with('/') {
            return Err(tr("Ruta no permitida dentro del .chibitheme").to_string());
        }
        let mut buf = Vec::new();
        entry
            .by_ref()
            .take(MAX_THEME_ZIP_BYTES)
            .read_to_end(&mut buf)
            .map_err(|e| e.to_string())?;
        total += buf.len() as u64;
        if total > MAX_THEME_ZIP_BYTES {
            return Err(tr("El tema supera el tamaño máximo permitido (4 MiB)").to_string());
        }
        if name == "theme.toml" {
            manifest_bytes = Some(buf);
        } else if name.ends_with(".ttf") || name.ends_with(".otf") {
            if buf.len() > MAX_FONT_BYTES || buf.len() < 4 {
                return Err(tr("Fuente del tema no válida").to_string());
            }
            let valid_magic = matches!(&buf[..4], [0x00, 0x01, 0x00, 0x00] | b"OTTO" | b"true" | b"ttcf");
            if !valid_magic {
                return Err(tr("Fuente del tema no válida").to_string());
            }
            let fname = Path::new(&name)
                .file_name()
                .and_then(|f| f.to_str())
                .unwrap_or("font.ttf")
                .to_string();
            font_entry = Some((fname, buf));
        }
    }

    let raw = manifest_bytes.ok_or_else(|| tr("Falta theme.toml en el archivo").to_string())?;
    let raw_str = std::str::from_utf8(&raw).map_err(|e| e.to_string())?;
    let mut manifest: ThemePackManifest =
        toml::from_str(raw_str).map_err(|e| trf("theme.toml no válido: {0}", &[&e]))?;
    if manifest.id.trim().is_empty() {
        manifest.id = src
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("custom-theme")
            .to_ascii_lowercase();
    }
    let clean = sanitize_id(&manifest.id).ok_or_else(|| tr("ID de tema no válido").to_string())?;
    manifest.id = clean.clone();
    let dir = root.join(&clean);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    if let Some((fname, bytes)) = font_entry {
        fs::write(dir.join(&fname), bytes).map_err(|e| e.to_string())?;
        manifest.theme.font = Some(fname);
    }
    let toml_text = toml::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
    fs::write(dir.join("theme.toml"), toml_text).map_err(|e| e.to_string())?;
    Ok(manifest)
}

fn sanitize_id(id: &str) -> Option<String> {
    let clean: String = id
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .collect();
    if clean.is_empty() || clean.len() > 64 {
        None
    } else {
        Some(clean)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_discover_and_remove_builtin_theme() {
        let root = std::env::temp_dir().join(format!("chibi_themes_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let first = builtin_catalog().into_iter().next().unwrap();
        install_builtin_theme(&first, &root).unwrap();

        let list = discover_theme_packs(&root);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].manifest.id, first.id);
        assert!(load_theme_pack(&root, &first.id).is_some());

        remove_theme_pack(&root, &first.id).unwrap();
        assert!(discover_theme_packs(&root).is_empty());
        let _ = fs::remove_dir_all(&root);
    }
}
