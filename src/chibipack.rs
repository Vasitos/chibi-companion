//! `.chibipack`: a single-file ZIP holding `pack_meta.json`, `character.toml` and
//! `sprites/*.png|webp`. Packs come from strangers, so every import is validated
//! completely in memory before anything touches the disk.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::character::CharacterManifest;
use crate::i18n::{tr, trf};

pub const EXTENSION: &str = "chibipack";
const FORMAT_VERSION: u32 = 1;
const MAX_ENTRIES: usize = 192;
const MAX_TOTAL_BYTES: u64 = 64 * 1024 * 1024;
const MAX_IMAGE_PX: u32 = 4096;
const META: &str = "pack_meta.json";
const MANIFEST: &str = "character.toml";
const IDLE: &str = "sprites/idle.png";
/// Official app icon. Optional: packs made before it existed do not have one.
const ICON: &str = "icon.png";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackMeta {
    pub format_version: u32,
    pub id: String,
    pub name: String,
    pub author: String,
    pub version: String,
    pub sprite_count: usize,
    pub sha256: String,
}

/// Archive path -> contents, sorted so the digest does not depend on ZIP order.
type PackFiles = BTreeMap<String, Vec<u8>>;

/// Every file of the pack in `char_dir` by its name inside the archive.
fn pack_paths(char_dir: &Path) -> Result<BTreeMap<String, std::path::PathBuf>, String> {
    let mut paths = BTreeMap::new();
    paths.insert(MANIFEST.to_owned(), char_dir.join(MANIFEST));
    let mut add_path = |name, path| -> Result<(), String> {
        if paths.len() + 3 > MAX_ENTRIES {
            return Err(trf("Demasiados archivos (máximo {0})", &[&MAX_ENTRIES]));
        }
        paths.insert(name, path);
        Ok(())
    };

    let dir = fs::read_dir(char_dir.join("sprites"))
        .map_err(|e| trf("No se pudo leer la carpeta sprites/: {0}", &[&e]))?;
    for entry in dir {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = format!("sprites/{}", entry.file_name().to_string_lossy());
        let is_file = entry.file_type().map(|t| t.is_file()).unwrap_or(false);
        if is_file && is_image_name(&name) {
            add_path(name, entry.path())?;
        }
    }

    // Optional alternate visual skins under `skins/<skin_id>/*.png|webp`.
    if let Ok(skins_root) = fs::read_dir(char_dir.join("skins")) {
        for skin_entry in skins_root.flatten() {
            if !skin_entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                continue;
            }
            let skin_id = skin_entry.file_name().to_string_lossy().to_string();
            if validate_id(&skin_id).is_err() {
                continue;
            }
            if let Ok(skin_files) = fs::read_dir(skin_entry.path()) {
                for f in skin_files.flatten() {
                    if !f.file_type().map(|t| t.is_file()).unwrap_or(false) {
                        continue;
                    }
                    let name = format!("skins/{skin_id}/{}", f.file_name().to_string_lossy());
                    if is_image_name(&name) {
                        add_path(name, f.path())?;
                    }
                }
            }
        }
    }

    // Optional theme font asset under `theme/*.ttf|otf`.
    if let Ok(theme_dir) = fs::read_dir(char_dir.join("theme")) {
        for f in theme_dir.flatten() {
            if !f.file_type().map(|t| t.is_file()).unwrap_or(false) {
                continue;
            }
            let name = format!("theme/{}", f.file_name().to_string_lossy());
            if is_theme_font_name(&name) {
                add_path(name, f.path())?;
            }
        }
    }
    Ok(paths)
}

/// Digest of an installed character. The catalog publishes the ones of every version, which
/// tells an untouched character from one the user edited. Same as `content_hash` in
/// `build_catalog.py` of chibi-extensions.
pub fn content_hash(char_dir: &Path) -> Result<String, String> {
    let mut hash = Sha256::new();
    for (name, path) in pack_paths(char_dir)? {
        let mut bytes = fs::read(path).map_err(|e| format!("{name}: {e}"))?;
        if name == MANIFEST {
            // Windows builds may have unpacked it with other line endings.
            bytes.retain(|b| *b != b'\r');
        }
        hash_entry(&mut hash, &name, &bytes);
    }
    Ok(format!("{:x}", hash.finalize()))
}

/// Writes the pack in `char_dir` to `out_path`. Images outside `sprites/` and other
/// file types are left out.
pub fn export_chibipack(char_dir: &Path, out_path: &Path) -> Result<PackMeta, String> {
    let id = char_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    validate_id(id)?;
    let mut paths: BTreeMap<_, _> =
        pack_paths(char_dir)?.into_iter().map(|(name, path)| (name, Some(path))).collect();
    paths.insert(ICON.to_owned(), None);

    if !paths.contains_key(IDLE) {
        return Err(tr("Falta el sprite obligatorio sprites/idle.png").to_string());
    }
    // Keep the ZIP on the destination filesystem. Only the current input is resident.
    let target = fs::canonicalize(out_path).unwrap_or_else(|_| out_path.to_owned());
    let dir = target.parent().unwrap_or(Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(dir)
        .map_err(|e| trf("No se pudo guardar el .chibipack: {0}", &[&e]))?;
    let mut zip = ZipWriter::new(temp.as_file_mut());
    let mut hash = Sha256::new();
    let mut budget = MAX_TOTAL_BYTES - 64 * 1024;
    let mut seen = std::collections::HashSet::new();
    let mut manifest = None;
    let mut sprite_count = 0;
    for (name, path) in paths {
        let bytes = if let Some(path) = path {
            let mut data = Vec::new();
            fs::File::open(path)
                .and_then(|file| file.take(budget + 1).read_to_end(&mut data))
                .map_err(|e| format!("{name}: {e}"))?;
            data
        } else {
            crate::APP_ICON_PNG.to_vec()
        };
        budget = budget
            .checked_sub(bytes.len() as u64)
            .ok_or(tr("El pack supera 64 MiB descomprimido"))?;
        if name == MANIFEST {
            manifest = Some(validate_manifest(&bytes)?);
        } else if is_theme_font_name(&name) {
            validate_theme_font(&name, &bytes)?;
        } else {
            validate_image(&name, &bytes, &mut seen)?;
            sprite_count += usize::from(is_image_name(&name));
        }
        hash_entry(&mut hash, &name, &bytes);
        add_to_zip(&mut zip, &name, &bytes)?;
    }
    let manifest = manifest.ok_or(tr("Falta character.toml"))?;
    let meta = PackMeta {
        format_version: FORMAT_VERSION,
        id: id.to_string(),
        name: manifest.name,
        author: manifest.author,
        version: manifest.version,
        sprite_count,
        sha256: format!("{:x}", hash.finalize()),
    };
    add_to_zip(
        &mut zip,
        META,
        &serde_json::to_vec_pretty(&meta).map_err(|e| e.to_string())?,
    )?;
    zip.finish().map_err(|e| e.to_string())?;
    temp.persist(target)
        .map_err(|e| trf("No se pudo guardar el .chibipack: {0}", &[&e]))?;
    Ok(meta)
}

/// Installs a pack under `characters_dir`. An existing character is never replaced:
/// the new one gets a numbered id, returned in [`PackMeta::id`].
pub fn import_chibipack(pack_path: &Path, characters_dir: &Path) -> Result<PackMeta, String> {
    let (mut meta, mut files) = read_pack(pack_path)?;
    // Only decorates the archive; the character does not use it.
    files.remove(ICON);

    let staging = characters_dir.join(format!(".import-{}", std::process::id()));
    let _ = fs::remove_dir_all(&staging);
    let installed = write_files(&staging, &files).and_then(|_| {
        let base = meta.id.clone();
        let mut n = 2;
        while characters_dir.join(&meta.id).exists() {
            meta.id = format!("{base}-{n}");
            n += 1;
        }
        fs::rename(&staging, characters_dir.join(&meta.id))
    });
    if let Err(e) = installed {
        let _ = fs::remove_dir_all(&staging);
        return Err(trf(
            "No se pudo instalar en {0}: {1}",
            &[&characters_dir.display(), &e],
        ));
    }
    Ok(meta)
}

/// Installs a pack under `characters_dir`, atomically replacing an existing character with
/// the same id (used when upgrading an installed `.chibipack` to a newer version).
pub fn import_chibipack_replacing(
    pack_path: &Path,
    characters_dir: &Path,
) -> Result<PackMeta, String> {
    let (meta, mut files) = read_pack(pack_path)?;
    files.remove(ICON);

    let target = characters_dir.join(&meta.id);
    let staging = characters_dir.join(format!(".update-{}", std::process::id()));
    let backup = characters_dir.join(format!(".backup-{}", std::process::id()));
    let _ = fs::remove_dir_all(&staging);
    let _ = fs::remove_dir_all(&backup);

    if let Err(e) = write_files(&staging, &files) {
        let _ = fs::remove_dir_all(&staging);
        return Err(trf(
            "No se pudo instalar en {0}: {1}",
            &[&characters_dir.display(), &e],
        ));
    }

    let had_existing = target.exists();
    if had_existing {
        if let Err(e) = fs::rename(&target, &backup) {
            let _ = fs::remove_dir_all(&staging);
            return Err(trf(
                "No se pudo instalar en {0}: {1}",
                &[&characters_dir.display(), &e],
            ));
        }
    }

    if let Err(e) = fs::rename(&staging, &target) {
        let _ = fs::remove_dir_all(&staging);
        if had_existing {
            let _ = fs::rename(&backup, &target);
        }
        return Err(trf(
            "No se pudo instalar en {0}: {1}",
            &[&characters_dir.display(), &e],
        ));
    }
    if had_existing {
        let _ = fs::remove_dir_all(&backup);
    }
    Ok(meta)
}

/// Removes an installed character folder while always protecting the last remaining character.
pub fn uninstall_character(char_id: &str, characters_dir: &Path) -> Result<(), String> {
    validate_id(char_id)?;
    let installed = crate::character::discover_characters(characters_dir);
    if installed.len() <= 1 {
        return Err(tr("No puedes quitar el último personaje instalado").to_string());
    }
    let target = characters_dir.join(char_id);
    if !target.is_dir() {
        return Err(trf("No se encontró el personaje «{0}»", &[&char_id]));
    }
    fs::remove_dir_all(&target).map_err(|e| trf("No se pudo eliminar «{0}»: {1}", &[&char_id, &e]))
}

/// Ids become folder names, so only portable characters are allowed.
pub fn validate_id(id: &str) -> Result<(), String> {
    let ok = id.len() <= 64
        && id.starts_with(|c: char| c.is_ascii_alphanumeric())
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if ok {
        Ok(())
    } else {
        Err(trf(
            "ID no válido «{0}»: usa letras, números, guiones (máx. 64)",
            &[&id],
        ))
    }
}

fn write_files(root: &Path, files: &PackFiles) -> std::io::Result<()> {
    fs::create_dir_all(root.join("sprites"))?;
    for (name, bytes) in files {
        let dest = root.join(name);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(dest, bytes)?;
    }
    Ok(())
}

fn add_to_zip<W: Write + std::io::Seek>(
    zip: &mut ZipWriter<W>,
    name: &str,
    bytes: &[u8],
) -> Result<(), String> {
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .unix_permissions(0o644);
    zip.start_file(name, options).map_err(|e| e.to_string())?;
    zip.write_all(bytes).map_err(|e| e.to_string())
}

#[cfg(test)]
fn build_zip(meta: &PackMeta, files: &PackFiles) -> Result<Vec<u8>, String> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    add_to_zip(
        &mut zip,
        META,
        &serde_json::to_vec_pretty(meta).map_err(|e| e.to_string())?,
    )?;
    for (name, bytes) in files {
        add_to_zip(&mut zip, name, bytes)?;
    }
    zip.finish()
        .map(Cursor::into_inner)
        .map_err(|e| e.to_string())
}

fn read_pack(pack_path: &Path) -> Result<(PackMeta, PackFiles), String> {
    let file = fs::File::open(pack_path).map_err(|e| trf("No se pudo abrir: {0}", &[&e]))?;
    let mut zip =
        ZipArchive::new(file).map_err(|e| trf("No es un .chibipack válido: {0}", &[&e]))?;
    if zip.len() > MAX_ENTRIES {
        return Err(trf("Demasiados archivos (máximo {0})", &[&MAX_ENTRIES]));
    }

    let mut meta: Option<PackMeta> = None;
    let mut files = PackFiles::new();
    let mut budget = MAX_TOTAL_BYTES;
    for i in 0..zip.len() {
        let entry = zip.by_index(i).map_err(|e| e.to_string())?;
        let name = entry.name().to_string();
        if entry.is_symlink() {
            return Err(trf("Enlace simbólico no permitido: {0}", &[&name]));
        }
        if entry.is_dir() && is_allowed_dir_entry(&name) {
            continue;
        }
        if name != META
            && name != MANIFEST
            && name != ICON
            && !is_image_name(&name)
            && !is_theme_font_name(&name)
        {
            return Err(trf("Archivo no permitido en el pack: {0}", &[&name]));
        }
        // Count real bytes: the size declared in the ZIP header cannot be trusted.
        let mut bytes = Vec::new();
        entry
            .take(budget + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("{name}: {e}"))?;
        budget = budget
            .checked_sub(bytes.len() as u64)
            .ok_or(tr("El pack supera 64 MiB descomprimido"))?;
        if name == META {
            let parsed =
                serde_json::from_slice(&bytes).map_err(|e| format!("pack_meta.json: {e}"))?;
            meta = Some(parsed);
        } else {
            files.insert(name, bytes);
        }
    }

    let meta = meta.ok_or(tr("Falta pack_meta.json"))?;
    if meta.format_version != FORMAT_VERSION {
        return Err(trf(
            "Versión de formato {0} no compatible",
            &[&meta.format_version],
        ));
    }
    validate_id(&meta.id)?;
    if !meta.sha256.eq_ignore_ascii_case(&digest(&files)) {
        return Err(tr("El pack está dañado: la firma SHA-256 no coincide").to_string());
    }
    validate_files(&files)?;
    if meta.sprite_count != count_sprites(&files) {
        return Err(tr("El número de sprites no coincide con pack_meta.json").to_string());
    }
    Ok((meta, files))
}

/// Rules shared by export and import, so every exported pack can be imported back.
fn validate_files(files: &PackFiles) -> Result<CharacterManifest, String> {
    // +1 accounts for pack_meta.json.
    if files.len() + 1 > MAX_ENTRIES {
        return Err(trf("Demasiados archivos (máximo {0})", &[&MAX_ENTRIES]));
    }
    // Leaves room for pack_meta.json inside the total limit.
    let total: u64 = files.values().map(|b| b.len() as u64).sum();
    if total + 64 * 1024 > MAX_TOTAL_BYTES {
        return Err(tr("El pack supera 64 MiB descomprimido").to_string());
    }
    if !files.contains_key(IDLE) {
        return Err(tr("Falta el sprite obligatorio sprites/idle.png").to_string());
    }
    let mut seen = std::collections::HashSet::new();
    for (name, bytes) in files.iter().filter(|(n, _)| n.as_str() != MANIFEST) {
        if is_theme_font_name(name) {
            validate_theme_font(name, bytes)?;
        } else {
            validate_image(name, bytes, &mut seen)?;
        }
    }
    validate_manifest(files.get(MANIFEST).ok_or(tr("Falta character.toml"))?)
}

fn validate_image(
    name: &str,
    bytes: &[u8],
    seen: &mut std::collections::HashSet<String>,
) -> Result<(), String> {
    // Windows and macOS would silently merge names that differ only in case.
    if !seen.insert(name.to_lowercase()) {
        return Err(trf("Nombre de sprite repetido: {0}", &[&name]));
    }
    let (w, h) = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?
        .into_dimensions()
        .map_err(|e| trf("Imagen no válida {0}: {1}", &[&name, &e]))?;
    if w > MAX_IMAGE_PX || h > MAX_IMAGE_PX {
        return Err(trf(
            "Imagen demasiado grande: {0} ({1}×{2})",
            &[&name, &w, &h],
        ));
    }
    Ok(())
}

fn validate_manifest(toml: &[u8]) -> Result<CharacterManifest, String> {
    let toml = std::str::from_utf8(toml).map_err(|e| format!("character.toml: {e}"))?;
    let manifest: CharacterManifest =
        toml::from_str(toml).map_err(|e| trf("character.toml no válido: {0}", &[&e]))?;
    let sprites = crate::character::SpriteKey::ALL
        .iter()
        .map(|(key, _)| manifest.sprites.path(*key));
    let frames = manifest
        .animations
        .values()
        .flat_map(|a| a.frames.iter().map(String::as_str));
    let skin_dirs: Vec<String> = manifest.skins.iter().map(|s| s.resolved_dir()).collect();
    if let Some(bad) = sprites
        .chain(frames)
        .chain(skin_dirs.iter().map(String::as_str))
        .find(|p| !is_inside_pack(p))
    {
        return Err(trf("Ruta no permitida en character.toml: {0}", &[&bad]));
    }
    Ok(manifest)
}

/// Rejects paths that would make the loader read outside the character folder,
/// including Windows drive and network (`\\server`) forms on every OS.
fn is_inside_pack(path: &str) -> bool {
    !path.starts_with('/')
        && !path.contains(['\\', ':', '\0'])
        && !path.split('/').any(|part| part == "..")
}

fn is_allowed_dir_entry(name: &str) -> bool {
    if name == "sprites/" || name == "skins/" || name == "theme/" {
        return true;
    }
    if let Some(rest) = name
        .strip_prefix("skins/")
        .and_then(|s| s.strip_suffix('/'))
    {
        return !rest.contains('/') && validate_id(rest).is_ok();
    }
    false
}

/// Optional lightweight custom font under `theme/<name>.ttf|otf`.
fn is_theme_font_name(name: &str) -> bool {
    let Some(file) = name.strip_prefix("theme/") else {
        return false;
    };
    let lower = file.to_ascii_lowercase();
    !file.starts_with('.')
        && !file.contains('/')
        && (lower.ends_with(".ttf") || lower.ends_with(".otf"))
        && file
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn validate_theme_font(name: &str, bytes: &[u8]) -> Result<(), String> {
    const MAX_FONT_BYTES: usize = 2 * 1024 * 1024;
    if bytes.len() < 12 || bytes.len() > MAX_FONT_BYTES {
        return Err(trf("Archivo no permitido en el pack: {0}", &[&name]));
    }
    let valid_magic = matches!(
        &bytes[..4],
        [0x00, 0x01, 0x00, 0x00] | b"OTTO" | b"true" | b"ttcf"
    );
    if !valid_magic {
        return Err(trf("Archivo no permitido en el pack: {0}", &[&name]));
    }
    Ok(())
}

/// `sprites/<name>.png|webp` or `skins/<skin_id>/<name>.png|webp`, with only portable characters.
fn is_image_name(name: &str) -> bool {
    let file = if let Some(f) = name.strip_prefix("sprites/") {
        f
    } else if let Some(rest) = name.strip_prefix("skins/") {
        let Some((skin_id, f)) = rest.split_once('/') else {
            return false;
        };
        if validate_id(skin_id).is_err() || f.contains('/') {
            return false;
        }
        f
    } else {
        return false;
    };
    let lower = file.to_ascii_lowercase();
    !file.starts_with('.')
        && !file.contains('/')
        && (lower.ends_with(".png") || lower.ends_with(".webp"))
        && file
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | ' ' | '(' | ')'))
}

fn count_sprites(files: &PackFiles) -> usize {
    files.keys().filter(|n| is_image_name(n)).count()
}

fn digest(files: &PackFiles) -> String {
    let mut hash = Sha256::new();
    for (name, bytes) in files {
        hash_entry(&mut hash, name, bytes);
    }
    format!("{:x}", hash.finalize())
}

fn hash_entry(hash: &mut Sha256, name: &str, bytes: &[u8]) {
    // Lengths keep "ab"+"c" and "a"+"bc" from hashing the same.
    hash.update((name.len() as u64).to_le_bytes());
    hash.update(name);
    hash.update((bytes.len() as u64).to_le_bytes());
    hash.update(bytes);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("chibipack_{}_{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(dir.join("characters")).unwrap();
            Self(dir)
        }
        fn characters(&self) -> PathBuf {
            self.0.join("characters")
        }
        fn pack(&self) -> PathBuf {
            self.0.join("test.chibipack")
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(w, h, image::Rgba([9, 9, 9, 255]))
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    fn valid_files() -> PackFiles {
        PackFiles::from([
            (MANIFEST.to_string(), b"name = \"Demo\"".to_vec()),
            (IDLE.to_string(), png(8, 8)),
        ])
    }

    /// Signs `files` correctly, so only the rule under test can reject the pack.
    fn write_pack(dir: &TempDir, files: &PackFiles) {
        let meta = PackMeta {
            format_version: 1,
            id: "demo".into(),
            name: "Demo".into(),
            author: String::new(),
            version: "1".into(),
            sprite_count: count_sprites(files),
            sha256: digest(files),
        };
        fs::write(dir.pack(), build_zip(&meta, files).unwrap()).unwrap();
    }

    fn import_error(dir: &TempDir) -> String {
        let err = import_chibipack(&dir.pack(), &dir.characters()).unwrap_err();
        let leftovers = fs::read_dir(dir.characters()).unwrap().count();
        assert_eq!(leftovers, 0, "a rejected pack must not leave files behind");
        err
    }

    #[test]
    fn failed_export_preserves_the_previous_archive() {
        let dir = TempDir::new("atomic_export");
        let src = dir.0.join("demo");
        write_files(&src, &valid_files()).unwrap();
        export_chibipack(&src, &dir.pack()).unwrap();
        let original = fs::read(dir.pack()).unwrap();
        fs::write(src.join("sprites/z.png"), b"invalid").unwrap();
        assert!(export_chibipack(&src, &dir.pack()).is_err());
        assert_eq!(fs::read(dir.pack()).unwrap(), original);
    }

    #[test]
    fn a_full_pack_round_trips() {
        let dir = TempDir::new("full");
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("characters/rias");
        let exported = export_chibipack(&src, &dir.pack()).unwrap();
        assert_eq!(exported.id, "rias");
        assert_eq!(exported.sprite_count, 27);

        let imported = import_chibipack(&dir.pack(), &dir.characters()).unwrap();
        assert_eq!(imported, exported);
        let out = dir.characters().join("rias");
        for file in [MANIFEST, IDLE, "sprites/cry.png"] {
            assert_eq!(
                fs::read(src.join(file)).unwrap(),
                fs::read(out.join(file)).unwrap()
            );
        }
    }

    #[test]
    fn packs_work_with_and_without_the_app_icon() {
        let dir = TempDir::new("icon");
        write_pack(&dir, &valid_files());
        import_chibipack(&dir.pack(), &dir.characters()).unwrap();

        let demo = dir.characters().join("demo");
        let exported = export_chibipack(&demo, &dir.pack()).unwrap();
        assert_eq!(exported.sprite_count, 1);
        let (_, files) = read_pack(&dir.pack()).unwrap();
        assert_eq!(files[ICON], crate::APP_ICON_PNG);
        let imported = import_chibipack(&dir.pack(), &dir.characters()).unwrap();
        assert_eq!(imported.id, "demo-2");
        assert!(!dir.characters().join("demo-2").join(ICON).exists());

        // The signature covers the icon too.
        let mut tampered = files;
        tampered.insert(ICON.to_string(), png(8, 8));
        fs::write(dir.pack(), build_zip(&exported, &tampered).unwrap()).unwrap();
        let err = import_chibipack(&dir.pack(), &dir.characters()).unwrap_err();
        assert!(err.contains("SHA-256"));
    }

    #[test]
    fn every_bundled_character_can_be_shared() {
        let dir = TempDir::new("bundled");
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("characters");
        for entry in crate::character::discover_characters(&root) {
            export_chibipack(&entry.dir, &dir.pack())
                .unwrap_or_else(|e| panic!("{}: {e}", entry.id));
        }
    }

    #[test]
    fn importing_twice_keeps_the_existing_character() {
        let dir = TempDir::new("twice");
        write_pack(&dir, &valid_files());
        let first = import_chibipack(&dir.pack(), &dir.characters()).unwrap();
        fs::write(dir.characters().join("demo/character.toml"), "name='mine'").unwrap();
        let second = import_chibipack(&dir.pack(), &dir.characters()).unwrap();
        assert_eq!((first.id.as_str(), second.id.as_str()), ("demo", "demo-2"));
        assert_eq!(
            fs::read_to_string(dir.characters().join("demo/character.toml")).unwrap(),
            "name='mine'"
        );
    }

    #[test]
    fn rejects_zip_slip_and_unexpected_paths() {
        for (i, bad) in [
            "../evil.png",
            "sprites/../../evil.png",
            "/etc/evil.png",
            "C:\\evil.png",
            "sprites\\..\\evil.png",
            "sprites/sub/evil.png",
            "sprites/run.sh",
            "evil.exe",
        ]
        .iter()
        .enumerate()
        {
            let dir = TempDir::new(&format!("slip{i}"));
            let mut files = valid_files();
            files.insert(bad.to_string(), png(8, 8));
            write_pack(&dir, &files);
            assert!(import_error(&dir).contains("no permitido"), "{bad}");
            assert!(!dir.0.join("evil.png").exists());
        }
    }

    #[test]
    fn rejects_symlinks() {
        let dir = TempDir::new("symlink");
        let mut zip = ZipWriter::new(fs::File::create(dir.pack()).unwrap());
        zip.add_symlink(
            "sprites/idle.png",
            "/etc/passwd",
            SimpleFileOptions::default(),
        )
        .unwrap();
        zip.finish().unwrap();
        assert!(import_error(&dir).contains("simbólico"));
    }

    #[test]
    fn rejects_corrupted_contents() {
        let dir = TempDir::new("sha");
        let files = valid_files();
        let mut meta = PackMeta {
            format_version: 1,
            id: "demo".into(),
            name: "Demo".into(),
            author: String::new(),
            version: "1".into(),
            sprite_count: 1,
            sha256: digest(&files),
        };
        let mut tampered = files.clone();
        tampered.insert(IDLE.to_string(), png(9, 9));
        fs::write(dir.pack(), build_zip(&meta, &tampered).unwrap()).unwrap();
        assert!(import_error(&dir).contains("SHA-256"));

        meta.sha256 = String::new();
        fs::write(dir.pack(), build_zip(&meta, &files).unwrap()).unwrap();
        assert!(import_error(&dir).contains("SHA-256"));
    }

    #[test]
    fn rejects_missing_idle_bad_toml_and_escaping_manifest_paths() {
        let dir = TempDir::new("content");
        let mut files = valid_files();
        files.remove(IDLE);
        write_pack(&dir, &files);
        assert!(import_error(&dir).contains("idle.png"));

        for toml in [
            "name = ",
            "[sprites]\nwave = \"../../secret.png\"",
            "[sprites]\nwave = \"\\\\\\\\server\\\\share.png\"",
            "[animations.dance]\nframes = [\"/etc/x.png\"]",
        ] {
            let mut files = valid_files();
            files.insert(MANIFEST.to_string(), toml.as_bytes().to_vec());
            write_pack(&dir, &files);
            assert!(import_error(&dir).contains("character.toml"), "{toml}");
        }
    }

    #[test]
    fn rejects_too_many_entries_and_zip_bombs() {
        let dir = TempDir::new("limits");
        let mut files = valid_files();
        for i in 0..MAX_ENTRIES {
            files.insert(format!("sprites/p{i}.png"), png(8, 8));
        }
        write_pack(&dir, &files);
        assert!(import_error(&dir).contains("Demasiados"));

        let mut files = valid_files();
        files.insert("sprites/bomb.png".into(), vec![0; 65 * 1024 * 1024]);
        write_pack(&dir, &files);
        assert!(fs::metadata(dir.pack()).unwrap().len() < 1024 * 1024);
        assert!(import_error(&dir).contains("64 MiB"));
    }

    #[test]
    fn multi_skin_export_import_and_uninstall_protection() {
        let dir = TempDir::new("skins");
        let src = dir.0.join("src/demo");
        fs::create_dir_all(src.join("sprites")).unwrap();
        fs::create_dir_all(src.join("skins/gold")).unwrap();
        fs::write(
            src.join("character.toml"),
            "name = \"Demo\"\n[[skins]]\nid = \"gold\"\nname = \"Gold\"\n",
        )
        .unwrap();
        fs::write(src.join("sprites/idle.png"), png(8, 8)).unwrap();
        fs::write(src.join("skins/gold/idle.png"), png(10, 10)).unwrap();

        let meta = export_chibipack(&src, &dir.pack()).unwrap();
        assert_eq!(meta.sprite_count, 2);

        let first = import_chibipack(&dir.pack(), &dir.characters()).unwrap();
        assert!(dir
            .characters()
            .join(&first.id)
            .join("skins/gold/idle.png")
            .is_file());

        // Cannot uninstall the last remaining character
        assert!(uninstall_character(&first.id, &dir.characters()).is_err());

        // With 2 installed characters, removing one succeeds
        let second = import_chibipack(&dir.pack(), &dir.characters()).unwrap();
        uninstall_character(&second.id, &dir.characters()).unwrap();
        assert!(!dir.characters().join(&second.id).exists());
    }

    #[test]
    fn rejects_unsafe_ids() {
        for id in ["", "..", "_template", "a/b", "a b", ".hidden", "ñ"] {
            assert!(validate_id(id).is_err(), "{id:?}");
        }
        assert!(validate_id("drx-akali_2").is_ok());
    }
}
