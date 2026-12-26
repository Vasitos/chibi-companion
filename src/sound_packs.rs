//! Independent sound packs (`.chibisound`) for Pomodoro, calendar, Chibi Link,
//! wellness reminders, and mini-interactions.
//! Zero idle RAM: chimes are synthesized on-demand or streamed only when triggered.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use zip::ZipArchive;

use crate::i18n::{tr, trf};

pub const EXTENSION: &str = "chibisound";
const MAX_SOUND_ZIP_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SynthWave {
    #[default]
    Bell,
    Crystal,
    Zen,
    SoftSquare,
    WarmPad,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SynthNote {
    pub start_s: f32,
    pub dur_s: f32,
    pub freq_hz: f32,
    /// Pitch the note slides to by its end; omitted = steady note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub freq_end_hz: Option<f32>,
    pub gain: f32,
    #[serde(default)]
    pub wave: SynthWave,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct SoundPackManifest {
    pub id: String,
    pub name: String,
    pub author: String,
    pub version: String,
    pub description: String,
    /// Optional WAV file relative to pack dir for timer/calendar alarms.
    pub timer_wav: Option<String>,
    /// Optional WAV file relative to pack dir for chat / wellness / toy pings.
    pub ping_wav: Option<String>,
    /// Synthesized chime notes for alarms (used when `timer_wav` is omitted).
    pub timer_notes: Vec<SynthNote>,
    /// Synthesized short ping for chat, wellness, and toys.
    pub ping_notes: Vec<SynthNote>,
}

#[derive(Debug, Clone)]
pub struct InstalledSoundPack {
    pub manifest: SoundPackManifest,
    pub dir: PathBuf,
}

impl InstalledSoundPack {
    pub fn timer_wav_path(&self) -> Option<PathBuf> {
        let rel = self.manifest.timer_wav.as_deref()?.trim();
        if rel.is_empty() || rel.contains("..") {
            return None;
        }
        let p = self.dir.join(rel);
        p.is_file().then_some(p)
    }

    pub fn ping_wav_path(&self) -> Option<PathBuf> {
        let rel = self.manifest.ping_wav.as_deref()?.trim();
        if rel.is_empty() || rel.contains("..") {
            return None;
        }
        let p = self.dir.join(rel);
        p.is_file().then_some(p)
    }
}

fn note(start_s: f32, dur_s: f32, freq_hz: f32, gain: f32, wave: SynthWave) -> SynthNote {
    SynthNote {
        start_s,
        dur_s,
        freq_hz,
        freq_end_hz: None,
        gain,
        wave,
    }
}

/// Curated lightweight sound packs (0 bytes idle RAM, synthesized on-demand).
pub fn builtin_catalog() -> Vec<SoundPackManifest> {
    vec![
        SoundPackManifest {
            id: "lofi-cozy".into(),
            name: "Lo-Fi Cozy".into(),
            author: "Chibi Companion".into(),
            version: "1.0.0".into(),
            description: tr("Acordes suaves de piano eléctrico estilo lo-fi para estudiar sin sobresaltos.").into(),
            timer_wav: None,
            ping_wav: None,
            timer_notes: vec![
                note(0.00, 0.90, 261.63, 0.35, SynthWave::WarmPad), // C4
                note(0.10, 0.90, 329.63, 0.32, SynthWave::WarmPad), // E4
                note(0.20, 0.95, 392.00, 0.32, SynthWave::WarmPad), // G4
                note(0.30, 1.05, 493.88, 0.34, SynthWave::WarmPad), // B4
                note(0.45, 1.10, 587.33, 0.30, SynthWave::Bell),    // D5
            ],
            ping_notes: vec![
                note(0.00, 0.32, 392.00, 0.38, SynthWave::WarmPad),
                note(0.10, 0.42, 493.88, 0.36, SynthWave::WarmPad),
            ],
        },
        SoundPackManifest {
            id: "retro-arcade".into(),
            name: "Retro Arcade 8-bit".into(),
            author: "Chibi Companion".into(),
            version: "1.0.0".into(),
            description: tr("Fanfarria estilo consola clásica de 8 bits para victorias y pomodoros.").into(),
            timer_wav: None,
            ping_wav: None,
            timer_notes: vec![
                note(0.00, 0.10, 523.25, 0.34, SynthWave::SoftSquare),
                note(0.10, 0.10, 659.25, 0.34, SynthWave::SoftSquare),
                note(0.20, 0.10, 783.99, 0.34, SynthWave::SoftSquare),
                note(0.30, 0.12, 1046.50, 0.36, SynthWave::SoftSquare),
                note(0.44, 0.10, 783.99, 0.32, SynthWave::SoftSquare),
                note(0.55, 0.38, 1046.50, 0.40, SynthWave::SoftSquare),
            ],
            ping_notes: vec![
                note(0.00, 0.08, 987.77, 0.34, SynthWave::SoftSquare),
                note(0.08, 0.22, 1318.51, 0.36, SynthWave::SoftSquare),
            ],
        },
        SoundPackManifest {
            id: "anime-sparkle".into(),
            name: "Anime Sparkle".into(),
            author: "Chibi Companion".into(),
            version: "1.0.0".into(),
            description: tr("Arpegio cristalino y alegre inspirado en notificaciones de anime.").into(),
            timer_wav: None,
            ping_wav: None,
            timer_notes: vec![
                note(0.00, 0.42, 659.25, 0.42, SynthWave::Crystal),
                note(0.08, 0.45, 880.00, 0.44, SynthWave::Crystal),
                note(0.16, 0.50, 1108.73, 0.46, SynthWave::Crystal),
                note(0.24, 0.60, 1318.51, 0.48, SynthWave::Crystal),
                note(0.34, 0.80, 1760.00, 0.40, SynthWave::Crystal),
            ],
            ping_notes: vec![
                note(0.00, 0.24, 880.00, 0.42, SynthWave::Crystal),
                note(0.08, 0.36, 1318.51, 0.44, SynthWave::Crystal),
            ],
        },
        SoundPackManifest {
            id: "sci-fi-hud".into(),
            name: "Sci-Fi HUD".into(),
            author: "Chibi Companion".into(),
            version: "1.0.0".into(),
            description: tr("Pings limpios de interfaz futurista para sesiones gaming o de código.").into(),
            timer_wav: None,
            ping_wav: None,
            timer_notes: vec![
                note(0.00, 0.16, 440.00, 0.42, SynthWave::Crystal),
                note(0.14, 0.18, 660.00, 0.44, SynthWave::Crystal),
                note(0.28, 0.48, 880.00, 0.46, SynthWave::Bell),
            ],
            ping_notes: vec![
                note(0.00, 0.14, 740.00, 0.40, SynthWave::Crystal),
                note(0.09, 0.22, 1110.00, 0.38, SynthWave::Crystal),
            ],
        },
        SoundPackManifest {
            id: "nature-zen".into(),
            name: "Naturaleza Zen".into(),
            author: "Chibi Companion".into(),
            version: "1.0.0".into(),
            description: tr("Cuencos armónicos profundos y relajantes para pausas conscientes.").into(),
            timer_wav: None,
            ping_wav: None,
            timer_notes: vec![
                note(0.00, 1.40, 349.23, 0.55, SynthWave::Zen),
                note(0.05, 1.35, 523.25, 0.35, SynthWave::Zen),
                note(0.45, 1.25, 698.46, 0.32, SynthWave::Zen),
            ],
            ping_notes: vec![
                note(0.00, 0.70, 523.25, 0.45, SynthWave::Zen),
            ],
        },
    ]
}

pub fn sound_packs_dir() -> PathBuf {
    crate::config::data_dir().join("sound_packs")
}

pub fn discover_sound_packs(root: &Path) -> Vec<InstalledSoundPack> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        if let Ok(raw) = fs::read_to_string(dir.join("soundpack.toml")) {
            if let Ok(mut manifest) = toml::from_str::<SoundPackManifest>(&raw) {
                if manifest.id.trim().is_empty() {
                    manifest.id = entry.file_name().to_string_lossy().to_string();
                }
                if manifest.name.trim().is_empty() {
                    manifest.name = manifest.id.clone();
                }
                out.push(InstalledSoundPack { manifest, dir });
            }
        }
    }
    out.sort_by(|a, b| a.manifest.name.to_lowercase().cmp(&b.manifest.name.to_lowercase()));
    out
}

pub fn load_sound_pack(root: &Path, id: &str) -> Option<InstalledSoundPack> {
    let clean = sanitize_id(id)?;
    let dir = root.join(&clean);
    let raw = fs::read_to_string(dir.join("soundpack.toml")).ok()?;
    let mut manifest: SoundPackManifest = toml::from_str(&raw).ok()?;
    if manifest.id.trim().is_empty() {
        manifest.id = clean;
    }
    Some(InstalledSoundPack { manifest, dir })
}

pub fn install_builtin_sound_pack(
    manifest: &SoundPackManifest,
    root: &Path,
) -> Result<PathBuf, String> {
    let clean = sanitize_id(&manifest.id)
        .ok_or_else(|| tr("ID de pack de sonidos no válido").to_string())?;
    let dir = root.join(&clean);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let toml_text = toml::to_string_pretty(manifest).map_err(|e| e.to_string())?;
    fs::write(dir.join("soundpack.toml"), toml_text).map_err(|e| e.to_string())?;
    Ok(dir)
}

pub fn remove_sound_pack(root: &Path, id: &str) -> Result<(), String> {
    let clean =
        sanitize_id(id).ok_or_else(|| tr("ID de pack de sonidos no válido").to_string())?;
    let dir = root.join(clean);
    if dir.exists() {
        fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Imports a `.chibisound` ZIP archive (`soundpack.toml` + optional `.wav` files) into `root`.
pub fn import_sound_pack(src: &Path, root: &Path) -> Result<SoundPackManifest, String> {
    let file = fs::File::open(src).map_err(|e| e.to_string())?;
    let mut zip =
        ZipArchive::new(file).map_err(|e| trf("Archivo .chibisound no válido: {0}", &[&e]))?;
    let mut manifest_bytes: Option<Vec<u8>> = None;
    let mut wav_files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut total = 0u64;

    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().replace('\\', "/");
        if name.contains("..") || name.starts_with('/') {
            return Err(tr("Ruta no permitida dentro del .chibisound").to_string());
        }
        let mut buf = Vec::new();
        entry
            .by_ref()
            .take(MAX_SOUND_ZIP_BYTES)
            .read_to_end(&mut buf)
            .map_err(|e| e.to_string())?;
        total += buf.len() as u64;
        if total > MAX_SOUND_ZIP_BYTES {
            return Err(tr("El pack de sonidos supera el tamaño máximo (16 MiB)").to_string());
        }
        if name == "soundpack.toml" {
            manifest_bytes = Some(buf);
        } else if name.to_ascii_lowercase().ends_with(".wav") && buf.len() >= 12 && &buf[..4] == b"RIFF" {
            let fname = Path::new(&name)
                .file_name()
                .and_then(|f| f.to_str())
                .unwrap_or("sound.wav")
                .to_string();
            wav_files.push((fname, buf));
        }
    }

    let raw = manifest_bytes.ok_or_else(|| tr("Falta soundpack.toml en el archivo").to_string())?;
    let raw_str = std::str::from_utf8(&raw).map_err(|e| e.to_string())?;
    let mut manifest: SoundPackManifest =
        toml::from_str(raw_str).map_err(|e| trf("soundpack.toml no válido: {0}", &[&e]))?;
    if manifest.id.trim().is_empty() {
        manifest.id = src
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("custom-sound")
            .to_ascii_lowercase();
    }
    let clean = sanitize_id(&manifest.id)
        .ok_or_else(|| tr("ID de pack de sonidos no válido").to_string())?;
    manifest.id = clean.clone();
    let dir = root.join(&clean);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    for (fname, bytes) in wav_files {
        fs::write(dir.join(fname), bytes).map_err(|e| e.to_string())?;
    }
    let toml_text = toml::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
    fs::write(dir.join("soundpack.toml"), toml_text).map_err(|e| e.to_string())?;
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
    fn install_discover_and_remove_builtin_sound_pack() {
        let root = std::env::temp_dir().join(format!("chibi_sounds_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let first = builtin_catalog().into_iter().next().unwrap();
        install_builtin_sound_pack(&first, &root).unwrap();

        let list = discover_sound_packs(&root);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].manifest.id, first.id);
        assert!(load_sound_pack(&root, &first.id).is_some());

        remove_sound_pack(&root, &first.id).unwrap();
        assert!(discover_sound_packs(&root).is_empty());
        let _ = fs::remove_dir_all(&root);
    }
}
