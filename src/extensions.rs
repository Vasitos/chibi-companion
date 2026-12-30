//! Mihon-style character extension catalogs: official GitHub Releases catalog +
//! external HTTPS catalog URLs or local `.json` manifests, with SHA-256 verification
//! and 1-click installation via `chibipack::import_chibipack`.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};

use crate::calendar::validate_safe_https_url;
use crate::character::{discover_characters, load_manifest};
use crate::chibipack::{content_hash, import_chibipack, import_chibipack_replacing, PackMeta};
use crate::config::Settings;
use crate::http_client;
use crate::i18n::{tr, trf};

pub const OFFICIAL_CATALOG_URL: &str =
    "https://github.com/Vasitos/chibi-extensions/releases/download/catalog/extensions.json";
const FALLBACK_CATALOG_URLS: &[&str] = &[
    "https://github.com/Vasitos/chibi-companion/releases/download/extensions-catalog/extensions.json",
    "https://github.com/Vasitos/chibi-companion/releases/latest/download/extensions.json",
];

const USER_AGENT: &str = "ChibiCompanion-Extensions/1.0";
const MAX_CATALOG_BYTES: usize = 2 * 1024 * 1024;
const MAX_PACK_DOWNLOAD_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtensionGroup {
    DefaultCompanions,
    Official,
    Unofficial,
}

impl ExtensionGroup {
    pub const ALL: [ExtensionGroup; 3] = [
        ExtensionGroup::DefaultCompanions,
        ExtensionGroup::Official,
        ExtensionGroup::Unofficial,
    ];

    pub fn display_name(self) -> &'static str {
        match self {
            ExtensionGroup::DefaultCompanions => "Default Companions",
            ExtensionGroup::Official => tr("Oficiales"),
            ExtensionGroup::Unofficial => tr("No oficiales"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ExtensionEntry {
    pub id: String,
    /// Extension kind: `"character"` (default), `"theme"`, `"sound"`, `"plugin"`, or `"game"`.
    pub kind: String,
    /// Catalog section group: `"default"`, `"official"`, or `"unofficial"`.
    pub group: String,
    /// Optional catalog tags (e.g. `["games"]`).
    pub tags: Vec<String>,
    /// Optional built-in game module ID unlocked by `"game"` extensions (`"chess"`, `"minesweeper"`).
    pub game_id: String,
    pub name: String,
    pub author: String,
    pub version: String,
    pub description: String,
    pub sprite_count: usize,
    pub skins: Vec<String>,
    pub theme_name: String,
    pub license_name: String,
    pub license_summary: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub download_url: String,
    /// Older versions that can still be installed, newest first.
    pub versions: Vec<ExtensionVersion>,
    /// `content_hash` of every version ever published.
    pub known_hashes: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ExtensionVersion {
    pub version: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub download_url: String,
}

impl ExtensionEntry {
    /// Resolves the display group for this character extension, falling back cleanly for
    /// older `extensions.json` manifests that did not carry an explicit `group` field.
    pub fn effective_group(&self) -> ExtensionGroup {
        match self.group.trim().to_ascii_lowercase().as_str() {
            "default" | "default_companions" | "default companions" => {
                ExtensionGroup::DefaultCompanions
            }
            "official" => ExtensionGroup::Official,
            "unofficial" | "community" => ExtensionGroup::Unofficial,
            _ => match self.id.trim().to_ascii_lowercase().as_str() {
                "mochi-cat" | "sunny-star" => ExtensionGroup::DefaultCompanions,
                "kiku" => ExtensionGroup::Official,
                _ => ExtensionGroup::Unofficial,
            },
        }
    }

    /// The same extension as it was in an older version.
    pub fn at_version(&self, old: &ExtensionVersion) -> Self {
        Self {
            version: old.version.clone(),
            size_bytes: old.size_bytes,
            sha256: old.sha256.clone(),
            download_url: old.download_url.clone(),
            ..self.clone()
        }
    }
}

impl Default for ExtensionEntry {
    fn default() -> Self {
        Self {
            id: String::new(),
            kind: "character".to_string(),
            group: String::new(),
            tags: Vec::new(),
            game_id: String::new(),
            name: String::new(),
            author: String::new(),
            version: "1.0".to_string(),
            description: String::new(),
            sprite_count: 0,
            skins: Vec::new(),
            theme_name: String::new(),
            license_name: String::new(),
            license_summary: String::new(),
            size_bytes: 0,
            sha256: String::new(),
            download_url: String::new(),
            versions: Vec::new(),
            known_hashes: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ExtensionCatalog {
    pub format_version: u32,
    pub repo_name: String,
    pub release_tag: String,
    pub extensions: Vec<ExtensionEntry>,
}

impl Default for ExtensionCatalog {
    fn default() -> Self {
        Self {
            format_version: 1,
            repo_name: "Custom Catalog".to_string(),
            release_tag: String::new(),
            extensions: Vec::new(),
        }
    }
}

/// Loads an extension catalog from an HTTPS URL (e.g. GitHub Releases `extensions.json`)
/// or from a local `.json` file path.
pub fn load_catalog(source: &str) -> Result<ExtensionCatalog, String> {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return Err(tr("La fuente de extensiones está vacía").to_string());
    }
    let json_text = if trimmed.starts_with("https://") || trimmed.starts_with("HTTPS://") {
        validate_safe_https_url(trimmed)?;
        let mut fetched = http_client::get_text(trimmed, USER_AGENT, MAX_CATALOG_BYTES, 15_000);
        if fetched.is_none() && trimmed == OFFICIAL_CATALOG_URL {
            for fallback in FALLBACK_CATALOG_URLS {
                if let Some(txt) =
                    http_client::get_text(fallback, USER_AGENT, MAX_CATALOG_BYTES, 15_000)
                {
                    fetched = Some(txt);
                    break;
                }
            }
        }
        fetched.ok_or_else(|| tr("No se pudo descargar el catálogo de extensiones").to_string())?
    } else if trimmed.starts_with("http://") || trimmed.starts_with("HTTP://") {
        return Err(tr("Solo se permiten catálogos por HTTPS o archivos locales").to_string());
    } else {
        let path = Path::new(trimmed);
        fs::read_to_string(path)
            .map_err(|e| trf("No se pudo leer el catálogo local: {0}", &[&e]))?
    };

    let mut catalog: ExtensionCatalog = serde_json::from_str(&json_text)
        .map_err(|e| trf("Catálogo JSON no válido: {0}", &[&e]))?;
    if catalog.repo_name.trim().is_empty() {
        catalog.repo_name = trimmed.to_string();
    }
    // Resolve relative local download paths against the local catalog's parent directory.
    if !trimmed.starts_with("https://") && !trimmed.starts_with("HTTPS://") {
        if let Some(base_dir) = Path::new(trimmed).parent() {
            for url in catalog.extensions.iter_mut().flat_map(|entry| {
                std::iter::once(&mut entry.download_url)
                    .chain(entry.versions.iter_mut().map(|v| &mut v.download_url))
            }) {
                let u = url.trim();
                if !u.starts_with("https://")
                    && !u.starts_with("HTTPS://")
                    && !Path::new(u).is_absolute()
                {
                    *url = base_dir.join(u).to_string_lossy().to_string();
                }
            }
        }
    }
    Ok(catalog)
}

/// Parses a pack version string like `"1.0"`, `"1.2.3"`, or `"v2.1.0"` into `(major, minor, patch)`.
pub fn parse_pack_version(v: &str) -> (u32, u32, u32) {
    let clean = v.trim().trim_start_matches(['v', 'V']);
    let core = clean.split('-').next().unwrap_or(clean);
    let mut parts = core.split('.').map(|s| s.parse::<u32>().unwrap_or(0));
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

/// Returns `true` when `available` is strictly newer than `installed`.
pub fn is_newer_version(installed: &str, available: &str) -> bool {
    parse_pack_version(available) > parse_pack_version(installed)
}

/// Downloads (or reads locally), verifies SHA-256 (when provided), and installs a `.chibiext`
/// game/plugin extension into `plugins_dir`.
pub fn install_plugin_extension(
    entry: &ExtensionEntry,
    plugins_dir: &Path,
) -> Result<crate::plugin_host::PluginManifest, String> {
    let url = entry.download_url.trim();
    if url.is_empty() {
        return Err(tr("Esta extensión no tiene enlace de descarga").to_string());
    }
    let tmp = tempfile::NamedTempFile::new()
        .map_err(|e| trf("No se pudo preparar la descarga temporal: {0}", &[&e]))?;
    let expected_sha = entry.sha256.trim().to_ascii_lowercase();
    let bytes = if url.starts_with("https://") || url.starts_with("HTTPS://") {
        validate_safe_https_url(url)?;
        let mut out = Vec::new();
        http_client::download(
            url,
            USER_AGENT,
            |u| validate_safe_https_url(u).is_ok(),
            &mut |chunk| {
                if out.len() + chunk.len() > 4 * 1024 * 1024 {
                    return Err(tr("El archivo descargado supera el tamaño máximo").to_string());
                }
                out.extend_from_slice(chunk);
                Ok(())
            },
        )?;
        out
    } else if url.starts_with("http://") || url.starts_with("HTTP://") {
        return Err(tr("Solo se permiten descargas seguras por HTTPS").to_string());
    } else {
        fs::read(url).map_err(|e| trf("No se pudo leer la extensión: {0}", &[&e]))?
    };
    if !expected_sha.is_empty() {
        let mut h = Sha256::new();
        h.update(&bytes);
        let got = format!("{:x}", h.finalize());
        if got != expected_sha {
            return Err(tr("La firma SHA-256 de la extensión no coincide").to_string());
        }
    }
    fs::write(tmp.path(), &bytes)
        .map_err(|e| trf("No se pudo preparar la descarga temporal: {0}", &[&e]))?;
    crate::plugin_host::import_plugin(tmp.path(), plugins_dir)
}

/// Downloads (or reads locally), verifies SHA-256 (when provided), and installs a `.chibipack`
/// extension into `characters_dir`.
pub fn install_extension(entry: &ExtensionEntry, characters_dir: &Path) -> Result<PackMeta, String> {
    install_or_replace(entry, characters_dir, false)
}

/// Downloads (or reads locally), verifies SHA-256 (when provided), and atomically updates an
/// already-installed `.chibipack` extension in `characters_dir`.
pub fn update_extension(entry: &ExtensionEntry, characters_dir: &Path) -> Result<PackMeta, String> {
    install_or_replace(entry, characters_dir, true)
}

/// Like the app, characters only update themselves in published builds.
pub fn may_auto_update(settings: &Settings) -> bool {
    crate::updater::PUBLISHED_BUILD
        && settings.auto_check_updates
        && settings.auto_update_characters
}

/// Updates the installed characters that have a newer version in the (official) `catalog`,
/// and returns them. Leaves alone those in `held` and those that are not exactly as they
/// were published, so nobody loses their own edits. What fails is tried in the next check.
pub fn auto_update(
    catalog: &ExtensionCatalog,
    characters_dir: &Path,
    held: &[String],
) -> Vec<PackMeta> {
    // Linux packages install into a folder only the package manager can change.
    if tempfile::tempdir_in(characters_dir).is_err() {
        return Vec::new();
    }
    discover_characters(characters_dir)
        .iter()
        .filter(|c| !held.contains(&c.id))
        .filter_map(|c| {
            let entry = catalog.extensions.iter().find(|e| e.id == c.id && e.kind == "character")?;
            let newer = is_newer_version(&load_manifest(&c.dir, &c.id).version, &entry.version);
            let untouched = || content_hash(&c.dir).is_ok_and(|h| entry.known_hashes.contains(&h));
            (newer && untouched()).then(|| update_extension(entry, characters_dir).ok())?
        })
        .collect()
}

fn install_or_replace(
    entry: &ExtensionEntry,
    characters_dir: &Path,
    replace: bool,
) -> Result<PackMeta, String> {
    let url = entry.download_url.trim();
    if url.is_empty() {
        return Err(tr("Esta extensión no tiene enlace de descarga").to_string());
    }

    let bytes = if url.starts_with("https://") || url.starts_with("HTTPS://") {
        validate_safe_https_url(url)?;
        let mut buf = Vec::new();
        http_client::download(
            url,
            USER_AGENT,
            |u| validate_safe_https_url(u).is_ok(),
            &mut |chunk| {
                if buf.len().saturating_add(chunk.len()) > MAX_PACK_DOWNLOAD_BYTES {
                    return Err(tr("El archivo descargado supera el tamaño máximo").to_string());
                }
                buf.extend_from_slice(chunk);
                Ok(())
            },
        )?;
        buf
    } else if url.starts_with("http://") || url.starts_with("HTTP://") {
        return Err(tr("Solo se permiten descargas seguras por HTTPS").to_string());
    } else {
        fs::read(url).map_err(|e| trf("No se pudo leer el archivo .chibipack: {0}", &[&e]))?
    };

    if !entry.sha256.trim().is_empty() {
        let actual = sha256_hex(&bytes);
        if !actual.eq_ignore_ascii_case(entry.sha256.trim()) {
            return Err(tr("La firma SHA-256 de la extensión no coincide").to_string());
        }
    }

    let tmp_path: PathBuf = std::env::temp_dir().join(format!(
        "chibi_ext_{}_{}.chibipack",
        std::process::id(),
        entry.id
    ));
    fs::write(&tmp_path, &bytes)
        .map_err(|e| trf("No se pudo preparar la descarga temporal: {0}", &[&e]))?;
    let res = if replace {
        import_chibipack_replacing(&tmp_path, characters_dir)
    } else {
        import_chibipack(&tmp_path, characters_dir)
    };
    let _ = fs::remove_file(&tmp_path);
    res
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    format!("{:x}", h.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chibipack::export_chibipack;

    fn tiny_png() -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(8, 8, image::Rgba([255, 120, 180, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn rejects_insecure_http_catalog() {
        assert!(load_catalog("http://example.com/extensions.json").is_err());
    }

    #[test]
    fn loads_local_catalog_and_installs_verified_extension() {
        let root = std::env::temp_dir().join(format!("chibi_ext_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let src = root.join("src/test-chibi");
        let dest = root.join("installed");
        fs::create_dir_all(src.join("sprites")).unwrap();
        fs::create_dir_all(&dest).unwrap();
        fs::write(src.join("character.toml"), "name = \"Test Chibi\"\nauthor = \"Tester\"\n")
            .unwrap();
        fs::write(src.join("sprites/idle.png"), tiny_png()).unwrap();

        let pack_path = root.join("test-chibi.chibipack");
        export_chibipack(&src, &pack_path).unwrap();
        let pack_bytes = fs::read(&pack_path).unwrap();
        let expected_sha = sha256_hex(&pack_bytes);

        let catalog_path = root.join("extensions.json");
        let catalog = ExtensionCatalog {
            format_version: 1,
            repo_name: "Local Test Repo".into(),
            release_tag: "v1.0.0".into(),
            extensions: vec![ExtensionEntry {
                id: "test-chibi".into(),
                kind: "character".into(),
                name: "Test Chibi".into(),
                author: "Tester".into(),
                version: "1.0".into(),
                description: "Demo".into(),
                sprite_count: 1,
                skins: vec![],
                theme_name: String::new(),
                license_name: String::new(),
                license_summary: String::new(),
                size_bytes: pack_bytes.len() as u64,
                sha256: expected_sha,
                download_url: "test-chibi.chibipack".into(),
                ..Default::default()
            }],
        };
        fs::write(&catalog_path, serde_json::to_string_pretty(&catalog).unwrap()).unwrap();

        let loaded = load_catalog(catalog_path.to_str().unwrap()).unwrap();
        assert_eq!(loaded.extensions.len(), 1);

        let meta = install_extension(&loaded.extensions[0], &dest).unwrap();
        assert_eq!(meta.id, "test-chibi");
        assert!(dest.join("test-chibi/sprites/idle.png").is_file());

        // Bad SHA-256 must be rejected
        let mut tampered = loaded.extensions[0].clone();
        tampered.sha256 = "0000000000000000".into();
        assert!(install_extension(&tampered, &dest).is_err());

        // Version comparison & in-place upgrade to v1.1.0
        assert!(is_newer_version("1.0", "1.1.0"));
        assert!(is_newer_version("1.0.0", "v1.0.1"));
        assert!(!is_newer_version("1.1.0", "1.1.0"));
        assert!(!is_newer_version("2.0.0", "1.9.9"));

        fs::write(
            src.join("character.toml"),
            "name = \"Test Chibi\"\nauthor = \"Tester\"\nversion = \"1.1.0\"\n",
        )
        .unwrap();
        let pack_v2 = root.join("test-chibi-v2.chibipack");
        export_chibipack(&src, &pack_v2).unwrap();
        let v2_bytes = fs::read(&pack_v2).unwrap();
        let mut up_entry = loaded.extensions[0].clone();
        up_entry.version = "1.1.0".into();
        up_entry.sha256 = sha256_hex(&v2_bytes);
        up_entry.download_url = pack_v2.to_string_lossy().to_string();
        let updated = update_extension(&up_entry, &dest).unwrap();
        assert_eq!(updated.id, "test-chibi");
        assert_eq!(updated.version, "1.1.0");
        assert_eq!(
            crate::character::load_manifest(&dest.join("test-chibi"), "test-chibi").version,
            "1.1.0"
        );

        // Back to the first version, and up again on its own only when nothing holds it.
        up_entry.versions = vec![ExtensionVersion {
            version: "1.0".into(),
            sha256: loaded.extensions[0].sha256.clone(),
            download_url: pack_path.to_string_lossy().to_string(),
            ..Default::default()
        }];
        let installed = dest.join("test-chibi");
        let version = || load_manifest(&installed, "test-chibi").version;
        update_extension(&up_entry.at_version(&up_entry.versions[0]), &dest).unwrap();
        assert_ne!(version(), "1.1.0");
        let mut catalog = loaded.clone();
        catalog.extensions = vec![up_entry];
        assert!(auto_update(&catalog, &dest, &[]).is_empty(), "unknown content");
        catalog.extensions[0].known_hashes = vec![content_hash(&installed).unwrap()];
        assert!(auto_update(&catalog, &dest, &["test-chibi".into()]).is_empty(), "held");

        let manifest = installed.join("character.toml");
        let original = fs::read_to_string(&manifest).unwrap();
        fs::write(&manifest, format!("{original}description = \"mine\"\n")).unwrap();
        assert!(auto_update(&catalog, &dest, &[]).is_empty(), "edited by the user");
        fs::write(&manifest, original.replace('\n', "\r\n")).unwrap();
        let before = crate::character::load_character(&discover_characters(&dest)[0]).unwrap();
        assert!(!before.changed_on_disk());
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert_eq!(auto_update(&catalog, &dest, &[]).len(), 1);
        assert_eq!(version(), "1.1.0");
        assert!(before.changed_on_disk());
        assert!(auto_update(&catalog, &dest, &[]).is_empty(), "already up to date");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn resolves_extension_groups_for_default_official_and_unofficial() {
        let mk = |id: &str, group: &str| ExtensionEntry {
            id: id.into(),
            group: group.into(),
            ..Default::default()
        };
        assert_eq!(mk("mochi-cat", "default").effective_group(), ExtensionGroup::DefaultCompanions);
        assert_eq!(mk("sunny-star", "").effective_group(), ExtensionGroup::DefaultCompanions);
        assert_eq!(mk("kiku", "official").effective_group(), ExtensionGroup::Official);
        assert_eq!(mk("kiku", "").effective_group(), ExtensionGroup::Official);
        for id in ["reizon", "aina", "rias", "klein-moretti", "amon", "raiden-mei"] {
            assert_eq!(mk(id, "unofficial").effective_group(), ExtensionGroup::Unofficial);
            assert_eq!(mk(id, "").effective_group(), ExtensionGroup::Unofficial);
        }
    }
}
