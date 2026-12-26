//! Mihon-style character extension catalogs: official GitHub Releases catalog +
//! external HTTPS catalog URLs or local `.json` manifests, with SHA-256 verification
//! and 1-click installation via `chibipack::import_chibipack`.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};

use crate::calendar::validate_safe_https_url;
use crate::chibipack::{import_chibipack, import_chibipack_replacing, PackMeta};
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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ExtensionEntry {
    pub id: String,
    /// Extension kind: `"character"` (default), `"theme"`, `"sound"`, or `"plugin"`.
    pub kind: String,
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
}

impl Default for ExtensionEntry {
    fn default() -> Self {
        Self {
            id: String::new(),
            kind: "character".to_string(),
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
            for entry in &mut catalog.extensions {
                let u = entry.download_url.trim();
                if !u.starts_with("https://")
                    && !u.starts_with("HTTPS://")
                    && !Path::new(u).is_absolute()
                {
                    entry.download_url = base_dir.join(u).to_string_lossy().to_string();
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

        let _ = fs::remove_dir_all(&root);
    }
}
