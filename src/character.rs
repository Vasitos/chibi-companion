//! Dynamic character pack loader for `characters/<id>/`.
//! Each character pack can define a `character.toml` manifest + `sprites/*.png`
//! (or simply drop an `idle.png` inside `characters/<id>/` or `characters/<id>/sprites/`).
//! Missing gesture sprites automatically fall back cleanly to `idle.png`.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use tiny_skia::Pixmap;
#[cfg(target_os = "windows")]
use windows::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HBITMAP,
};
#[cfg(target_os = "windows")]
use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, HICON, ICONINFO};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[allow(dead_code)]
pub enum SpriteKey {
    Idle,
    Blink,
    SittingIdle,
    Wave,
    Walk,
    Run,
    Happy,
    Jump,
    Wink,
    Shy,
    Pout,
    Angry,
    Surprised,
    Cry,
    Sleep,
    Relax,
    Drinking,
    Snack,
    Drag,
    Fall,
    Climb,
    Music,
    MusicHype,
    Popcorn,
    Study,
    Curious,
    Peek,
    Gaming,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CharacterSpritesConfig {
    pub idle: String,
    pub blink: String,
    pub sitting_idle: String,
    pub wave: String,
    pub walk: String,
    pub run: String,
    pub happy: String,
    pub jump: String,
    pub wink: String,
    pub shy: String,
    pub pout: String,
    pub angry: String,
    pub surprised: String,
    pub cry: String,
    pub sleep: String,
    pub relax: String,
    pub drinking: String,
    pub snack: String,
    pub drag: String,
    pub fall: String,
    pub climb: String,
    pub music: String,
    pub music_hype: String,
    pub popcorn: String,
    pub study: String,
    pub curious: String,
    pub peek: String,
    pub gaming: String,
}

impl Default for CharacterSpritesConfig {
    fn default() -> Self {
        Self {
            idle: "sprites/idle.png".to_string(),
            blink: "sprites/blink.png".to_string(),
            sitting_idle: "sprites/sitting_idle.png".to_string(),
            wave: "sprites/wave.png".to_string(),
            walk: "sprites/walk.png".to_string(),
            run: "sprites/run.png".to_string(),
            happy: "sprites/happy.png".to_string(),
            jump: "sprites/jump.png".to_string(),
            wink: "sprites/wink.png".to_string(),
            shy: "sprites/shy.png".to_string(),
            pout: "sprites/pout.png".to_string(),
            angry: "sprites/angry.png".to_string(),
            surprised: "sprites/surprised.png".to_string(),
            cry: "sprites/cry.png".to_string(),
            sleep: "sprites/sleep.png".to_string(),
            relax: "sprites/relax.png".to_string(),
            drinking: "sprites/drinking.png".to_string(),
            snack: "sprites/snack.png".to_string(),
            drag: "sprites/drag.png".to_string(),
            fall: "sprites/fall.png".to_string(),
            climb: "sprites/climb.png".to_string(),
            music: "sprites/music.png".to_string(),
            music_hype: "sprites/music_hype.png".to_string(),
            popcorn: "sprites/popcorn.png".to_string(),
            study: "sprites/study.png".to_string(),
            curious: "sprites/curious.png".to_string(),
            peek: "sprites/peek.png".to_string(),
            gaming: "sprites/gaming.png".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CharacterPhrases {
    pub intro: Vec<String>,
    pub outro: Vec<String>,
    pub wave: Vec<String>,
    pub happy: Vec<String>,
    pub wink: Vec<String>,
    pub dance: Vec<String>,
    pub pet: Vec<String>,
    pub drag: Vec<String>,
    pub wake: Vec<String>,
    pub peek_caught: Vec<String>,
    pub angry: Vec<String>,
    pub pout: Vec<String>,
    pub snack: Vec<String>,
    pub tea: Vec<String>,
}

impl Default for CharacterPhrases {
    fn default() -> Self {
        Self {
            intro: vec![
                "¡Holaa! ¡Ya llegué!".to_string(),
                "¡Holi~! Lista para acompañarte".to_string(),
                "¡Hola! Qué gusto verte~".to_string(),
            ],
            outro: vec![
                "¡Adiós~! ¡Nos vemos pronto!".to_string(),
                "¡Hasta luego~! ¡Cuídate!".to_string(),
                "¡Bye bye~!".to_string(),
            ],
            wave: vec![
                "¡Holaa~!".to_string(),
                "¡Aquí estoy!".to_string(),
                "¡Ánimo hoy!".to_string(),
            ],
            happy: vec![
                "¡Jeje~!".to_string(),
                "¡Yaaay!".to_string(),
                "¡Tú puedes!".to_string(),
            ],
            wink: vec![
                "¡Con estilo!".to_string(),
                "Todo bajo control~".to_string(),
                "Obvio~ :3".to_string(),
            ],
            dance: vec![
                "¡A bailar!".to_string(),
                "¡Vibing~!".to_string(),
                "¡Ritmito!".to_string(),
            ],
            pet: vec![
                "¡Jeje, cosquillas!".to_string(),
                "¡Aww, gracias!".to_string(),
                "¡Más mimos~!".to_string(),
            ],
            drag: vec![
                "¡Ey, cuidado!".to_string(),
                "¡Estoy volando!".to_string(),
                "¡Wiii~!".to_string(),
            ],
            wake: vec![
                "Mmm... ¡ya desperté!".to_string(),
                "¡Ups, me dormí!".to_string(),
            ],
            peek_caught: vec![
                "¡Ups, me atrapaste!".to_string(),
                "¡Yo no vi nada~!".to_string(),
                "¡Solo miraba un poquito!".to_string(),
            ],
            angry: vec![
                "¡Oye, deja de picarme tanto!".to_string(),
                "¡Ya basta, qué travieso!".to_string(),
                "¡Hmph! ¡Me vas a marear!".to_string(),
            ],
            pout: vec![
                "Hmph... no me hagas eso~".to_string(),
                "Mmmph... ¡qué malo!".to_string(),
                "¡Hazme caso bien~!".to_string(),
            ],
            snack: vec![
                "¡Mmm, qué rica galleta!".to_string(),
                "¡Hora de la merienda~!".to_string(),
            ],
            tea: vec![
                "Un tecito caliente~".to_string(),
                "¡Qué paz y calma~!".to_string(),
            ],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CharacterManifest {
    pub name: String,
    pub author: String,
    pub version: String,
    pub description: String,
    pub default_size: i32,
    pub music_silent: bool,
    pub sprites: CharacterSpritesConfig,
    pub phrases: CharacterPhrases,
}

impl Default for CharacterManifest {
    fn default() -> Self {
        Self {
            name: "Custom Chibi".to_string(),
            author: "Community".to_string(),
            version: "1.0.0".to_string(),
            description: String::new(),
            default_size: 190,
            music_silent: true,
            sprites: CharacterSpritesConfig::default(),
            phrases: CharacterPhrases::default(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct CharacterEntry {
    pub id: String,
    pub name: String,
    pub dir: PathBuf,
}

pub struct LoadedCharacter {
    pub id: String,
    pub manifest: CharacterManifest,
    #[allow(dead_code)]
    pub dir: PathBuf,
    normal: HashMap<SpriteKey, Pixmap>,
    flipped: HashMap<SpriteKey, Pixmap>,
    #[allow(dead_code)]
    idle_rgba_cache: Option<image::RgbaImage>,
}

impl LoadedCharacter {
    pub fn get_sprite(&self, key: SpriteKey, flip: bool) -> &Pixmap {
        let map = if flip { &self.flipped } else { &self.normal };
        if let Some(pm) = map.get(&key) {
            return pm;
        }
        // Smart semantic fallback chain so partial packs never break
        let fallback = match key {
            SpriteKey::Run | SpriteKey::Climb => Some(SpriteKey::Walk),
            SpriteKey::Jump | SpriteKey::Shy | SpriteKey::Snack | SpriteKey::Wink => {
                Some(SpriteKey::Happy)
            }
            SpriteKey::Angry | SpriteKey::Cry => Some(SpriteKey::Pout),
            SpriteKey::Surprised | SpriteKey::Fall => Some(SpriteKey::Drag),
            SpriteKey::Relax | SpriteKey::Drinking => Some(SpriteKey::SittingIdle),
            SpriteKey::MusicHype => Some(SpriteKey::Music),
            SpriteKey::Popcorn => Some(SpriteKey::Snack),
            SpriteKey::Curious => Some(SpriteKey::Study),
            SpriteKey::Peek => Some(SpriteKey::Curious),
            SpriteKey::Gaming => Some(SpriteKey::Music),
            _ => None,
        };
        if let Some(fb) = fallback {
            if let Some(pm) = map.get(&fb) {
                return pm;
            }
        }
        map.get(&SpriteKey::Idle)
            .expect("Character must have an idle sprite")
    }

    #[cfg(target_os = "windows")]
    pub fn create_tray_icon(&self) -> Option<HICON> {
        let img = self.idle_rgba_cache.as_ref()?;
        let (w, h) = img.dimensions();
        let crop_x = (w as f32 * 0.13) as u32;
        let crop_y = (h as f32 * 0.05) as u32;
        let crop_s = (w as f32 * 0.76).min(h as f32 * 0.76) as u32;
        let cropped = image::imageops::crop_imm(img, crop_x, crop_y, crop_s, crop_s).to_image();
        let resized =
            image::imageops::resize(&cropped, 64, 64, image::imageops::FilterType::Lanczos3);
        unsafe { rgba_to_hicon(&resized, 64, 64) }
    }
}

/// Locate the `characters/` directory next to the executable, inside a macOS `.app` bundle,
/// in Linux system package paths (`/usr/share/chibi-companion/characters`), or in CWD.
pub fn resolve_characters_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let candidate = dir.join("characters");
            if candidate.is_dir() {
                return candidate;
            }
            // macOS .app bundle: Contents/MacOS/ChibiCompanion -> Contents/Resources/characters
            if let Some(parent1) = dir.parent() {
                let mac_cand = parent1.join("Resources").join("characters");
                if mac_cand.is_dir() {
                    return mac_cand;
                }
                // Linux prefix install: /usr/bin/ChibiCompanion -> /usr/share/chibi-companion/characters
                let unix_share = parent1
                    .join("share")
                    .join("chibi-companion")
                    .join("characters");
                if unix_share.is_dir() {
                    return unix_share;
                }
            }
            // Handle running from target/release or target/debug during development
            if let Some(parent2) = dir.parent().and_then(|p| p.parent()) {
                let dev_cand = parent2.join("characters");
                if dev_cand.is_dir() {
                    return dev_cand;
                }
            }
        }
    }
    #[cfg(target_os = "linux")]
    {
        let sys_share = PathBuf::from("/usr/share/chibi-companion/characters");
        if sys_share.is_dir() {
            return sys_share;
        }
    }
    let cwd_cand = PathBuf::from("characters");
    if !cwd_cand.exists() {
        let _ = fs::create_dir_all(&cwd_cand);
    }
    cwd_cand
}

/// Discover all valid character pack directories in `characters_dir`.
/// Skips folders starting with `_` or `.` (like `_template`).
pub fn discover_characters(characters_dir: &Path) -> Vec<CharacterEntry> {
    let mut entries = Vec::new();
    let rd = match fs::read_dir(characters_dir) {
        Ok(r) => r,
        Err(_) => return entries,
    };

    for item in rd.flatten() {
        let path = item.path();
        if !path.is_dir() {
            continue;
        }
        let id = match path.file_name().and_then(|n| n.to_str()) {
            Some(s) if !s.starts_with('_') && !s.starts_with('.') => s.to_string(),
            _ => continue,
        };
        let manifest = load_manifest(&path, &id);
        // Must have at least an idle sprite (either configured path, sprites/idle.png, or idle.png)
        if find_sprite_file(&path, &manifest.sprites.idle, "idle").is_some() {
            entries.push(CharacterEntry {
                id,
                name: manifest.name,
                dir: path,
            });
        }
    }

    entries.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    entries
}

pub fn load_manifest(char_dir: &Path, fallback_id: &str) -> CharacterManifest {
    let toml_path = char_dir.join("character.toml");
    if let Ok(text) = fs::read_to_string(&toml_path) {
        if let Ok(mut parsed) = toml::from_str::<CharacterManifest>(&text) {
            if parsed.name.trim().is_empty() {
                parsed.name = fallback_id.to_string();
            }
            return parsed;
        }
    }
    let mut def = CharacterManifest::default();
    def.name = fallback_id.to_string();
    def
}

pub fn load_character(entry: &CharacterEntry) -> Option<LoadedCharacter> {
    let manifest = load_manifest(&entry.dir, &entry.id);
    let specs: &[(SpriteKey, &str, &str)] = &[
        (SpriteKey::Idle, &manifest.sprites.idle, "idle"),
        (SpriteKey::Blink, &manifest.sprites.blink, "blink"),
        (SpriteKey::SittingIdle, &manifest.sprites.sitting_idle, "sitting_idle"),
        (SpriteKey::Wave, &manifest.sprites.wave, "wave"),
        (SpriteKey::Walk, &manifest.sprites.walk, "walk"),
        (SpriteKey::Run, &manifest.sprites.run, "run"),
        (SpriteKey::Happy, &manifest.sprites.happy, "happy"),
        (SpriteKey::Jump, &manifest.sprites.jump, "jump"),
        (SpriteKey::Wink, &manifest.sprites.wink, "wink"),
        (SpriteKey::Shy, &manifest.sprites.shy, "shy"),
        (SpriteKey::Pout, &manifest.sprites.pout, "pout"),
        (SpriteKey::Angry, &manifest.sprites.angry, "angry"),
        (SpriteKey::Surprised, &manifest.sprites.surprised, "surprised"),
        (SpriteKey::Cry, &manifest.sprites.cry, "cry"),
        (SpriteKey::Sleep, &manifest.sprites.sleep, "sleep"),
        (SpriteKey::Relax, &manifest.sprites.relax, "relax"),
        (SpriteKey::Drinking, &manifest.sprites.drinking, "drinking"),
        (SpriteKey::Snack, &manifest.sprites.snack, "snack"),
        (SpriteKey::Drag, &manifest.sprites.drag, "drag"),
        (SpriteKey::Fall, &manifest.sprites.fall, "fall"),
        (SpriteKey::Climb, &manifest.sprites.climb, "climb"),
        (SpriteKey::Music, &manifest.sprites.music, "music"),
        (SpriteKey::MusicHype, &manifest.sprites.music_hype, "music_hype"),
        (SpriteKey::Popcorn, &manifest.sprites.popcorn, "popcorn"),
        (SpriteKey::Study, &manifest.sprites.study, "study"),
        (SpriteKey::Curious, &manifest.sprites.curious, "curious"),
        (SpriteKey::Peek, &manifest.sprites.peek, "peek"),
        (SpriteKey::Gaming, &manifest.sprites.gaming, "gaming"),
    ];

    let mut normal = HashMap::new();
    let mut flipped = HashMap::new();
    let mut idle_rgba_cache = None;

    for (key, rel_path, stem) in specs {
        if let Some(full) = find_sprite_file(&entry.dir, rel_path, stem) {
            if let Ok(bytes) = fs::read(&full) {
                if let Ok(dyn_img) = image::load_from_memory(&bytes) {
                    let rgba = dyn_img.to_rgba8();
                    if *key == SpriteKey::Idle {
                        idle_rgba_cache = Some(rgba.clone());
                    }
                    if let Some(pm) = rgba_to_pixmap(&rgba) {
                        let fl = flip_horizontal(&pm);
                        normal.insert(*key, pm);
                        flipped.insert(*key, fl);
                    }
                }
            }
        }
    }

    if !normal.contains_key(&SpriteKey::Idle) {
        return None;
    }

    Some(LoadedCharacter {
        id: entry.id.clone(),
        manifest,
        dir: entry.dir.clone(),
        normal,
        flipped,
        idle_rgba_cache,
    })
}

/// Built-in lightweight fallback character (tiny embedded Mochi Cat sprite, ~34 KB)
/// so the app stays adorable even if `characters/` is missing or empty.
pub fn fallback_builtin_character() -> LoadedCharacter {
    const FALLBACK_IDLE_PNG: &[u8] = include_bytes!("../characters/mochi-cat/sprites/idle.png");

    let (pm, idle_rgba_cache) = image::load_from_memory(FALLBACK_IDLE_PNG)
        .ok()
        .map(|d| d.to_rgba8())
        .and_then(|rgba| rgba_to_pixmap(&rgba).map(|p| (p, Some(rgba))))
        .unwrap_or_else(|| {
            let mut p = Pixmap::new(256, 256).expect("valid pixmap");
            let mut paint = tiny_skia::Paint::default();
            paint.anti_alias = true;
            paint.set_color(tiny_skia::Color::from_rgba8(255, 224, 232, 255));
            if let Some(rect) = tiny_skia::Rect::from_xywh(32.0, 32.0, 192.0, 192.0) {
                if let Some(path) = tiny_skia::PathBuilder::from_oval(rect) {
                    p.fill_path(
                        &path,
                        &paint,
                        tiny_skia::FillRule::Winding,
                        tiny_skia::Transform::identity(),
                        None,
                    );
                }
            }
            (p, None)
        });

    let fl = flip_horizontal(&pm);
    let mut normal = HashMap::new();
    let mut flipped = HashMap::new();
    normal.insert(SpriteKey::Idle, pm);
    flipped.insert(SpriteKey::Idle, fl);

    let mut manifest = CharacterManifest::default();
    manifest.name = "Mochi Cat (base)".to_string();
    manifest.phrases.intro = vec![
        "¡Hola! Agrega personajes en characters/".to_string(),
        "Clic derecho → Abrir carpeta characters/".to_string(),
    ];

    LoadedCharacter {
        id: "mochi-cat".to_string(),
        manifest,
        dir: PathBuf::new(),
        normal,
        flipped,
        idle_rgba_cache,
    }
}

fn find_sprite_file(char_dir: &Path, configured_rel: &str, stem: &str) -> Option<PathBuf> {
    let direct = char_dir.join(configured_rel);
    if direct.is_file() {
        return Some(direct);
    }
    for sub in ["sprites", ""] {
        for name in [
            format!("{stem}.png"),
            format!("chibi_{stem}.png"),
            format!("{stem}.webp"),
        ] {
            let p = if sub.is_empty() {
                char_dir.join(&name)
            } else {
                char_dir.join(sub).join(&name)
            };
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

fn rgba_to_pixmap(img: &image::RgbaImage) -> Option<Pixmap> {
    let (w, h) = img.dimensions();
    let mut pixmap = Pixmap::new(w, h)?;
    let dst = pixmap.data_mut();
    for (src_px, dst_px) in img.pixels().zip(dst.chunks_exact_mut(4)) {
        let [r, g, b, a] = src_px.0;
        let af = a as u16;
        dst_px[0] = ((r as u16 * af + 127) / 255) as u8;
        dst_px[1] = ((g as u16 * af + 127) / 255) as u8;
        dst_px[2] = ((b as u16 * af + 127) / 255) as u8;
        dst_px[3] = a;
    }
    Some(pixmap)
}

fn flip_horizontal(src: &Pixmap) -> Pixmap {
    let w = src.width() as usize;
    let h = src.height() as usize;
    let mut dst = Pixmap::new(src.width(), src.height()).expect("valid pixmap size");
    let s = src.data();
    let d = dst.data_mut();
    for y in 0..h {
        let row = y * w * 4;
        for x in 0..w {
            let si = row + x * 4;
            let di = row + (w - 1 - x) * 4;
            d[di..di + 4].copy_from_slice(&s[si..si + 4]);
        }
    }
    dst
}

#[cfg(target_os = "windows")]
unsafe fn rgba_to_hicon(img: &image::RgbaImage, w: i32, h: i32) -> Option<HICON> {
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };

    let mut bits_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
    let hbm_color: HBITMAP =
        CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0).ok()?;
    if bits_ptr.is_null() {
        let _ = DeleteObject(hbm_color);
        return None;
    }

    let out = std::slice::from_raw_parts_mut(bits_ptr as *mut u8, (w * h * 4) as usize);
    for (px, dst) in img.pixels().zip(out.chunks_exact_mut(4)) {
        let [r, g, b, a] = px.0;
        dst[0] = b;
        dst[1] = g;
        dst[2] = r;
        dst[3] = a;
    }

    let mask_bytes = vec![0u8; ((w * h) / 8) as usize];
    let hbm_mask = CreateBitmap(w, h, 1, 1, Some(mask_bytes.as_ptr() as *const _));

    let icon_info = ICONINFO {
        fIcon: true.into(),
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: hbm_mask,
        hbmColor: hbm_color,
    };

    let icon = CreateIconIndirect(&icon_info).ok();
    let _ = DeleteObject(hbm_color);
    let _ = DeleteObject(hbm_mask);
    icon
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_character_toml_with_defaults() {
        let sample = r#"
name = "Test Chibi"
author = "Tester"
music_silent = true

[phrases]
intro = ["Hello!"]
"#;
        let parsed: CharacterManifest = toml::from_str(sample).expect("valid toml");
        assert_eq!(parsed.name, "Test Chibi");
        assert!(parsed.music_silent);
        assert_eq!(parsed.phrases.intro, vec!["Hello!".to_string()]);
        assert_eq!(parsed.sprites.idle, "sprites/idle.png");
    }
}
