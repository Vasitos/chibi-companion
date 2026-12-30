//! Dynamic character pack loader for `characters/<id>/`.
//! Each character pack can define a `character.toml` manifest + `sprites/*.png`
//! (or simply drop an `idle.png` inside `characters/<id>/` or `characters/<id>/sprites/`).
//! Missing gesture sprites automatically fall back cleanly to `idle.png`.

use image::imageops::FilterType;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use tiny_skia::Pixmap;

use crate::config::PerformanceConfig;
use crate::i18n::tr;
use crate::sound_packs::SynthNote;
use crate::theme::CharacterThemeManifest;

include!(concat!(env!("OUT_DIR"), "/embedded_defaults.rs"));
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
    Dance,
    HardLand,
}

impl SpriteKey {
    /// Every pose with its file stem / `character.toml` key.
    pub const ALL: &'static [(SpriteKey, &'static str)] = &[
        (Self::Idle, "idle"),
        (Self::Blink, "blink"),
        (Self::SittingIdle, "sitting_idle"),
        (Self::Wave, "wave"),
        (Self::Walk, "walk"),
        (Self::Run, "run"),
        (Self::Happy, "happy"),
        (Self::Jump, "jump"),
        (Self::Wink, "wink"),
        (Self::Shy, "shy"),
        (Self::Pout, "pout"),
        (Self::Angry, "angry"),
        (Self::Surprised, "surprised"),
        (Self::Cry, "cry"),
        (Self::Sleep, "sleep"),
        (Self::Relax, "relax"),
        (Self::Drinking, "drinking"),
        (Self::Snack, "snack"),
        (Self::Drag, "drag"),
        (Self::Fall, "fall"),
        (Self::Climb, "climb"),
        (Self::Music, "music"),
        (Self::MusicHype, "music_hype"),
        (Self::Popcorn, "popcorn"),
        (Self::Study, "study"),
        (Self::Curious, "curious"),
        (Self::Peek, "peek"),
        (Self::Gaming, "gaming"),
        (Self::Dance, "dance"),
        (Self::HardLand, "hard_land"),
    ];

    pub fn from_name(name: &str) -> Option<Self> {
        let name = name.trim();
        Self::ALL
            .iter()
            .find(|(_, stem)| stem.eq_ignore_ascii_case(name))
            .map(|(key, _)| *key)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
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
    pub dance: String,
    pub hard_land: String,
}

impl CharacterSpritesConfig {
    /// Configured relative path for `key`.
    pub fn path(&self, key: SpriteKey) -> &str {
        match key {
            SpriteKey::Idle => &self.idle,
            SpriteKey::Blink => &self.blink,
            SpriteKey::SittingIdle => &self.sitting_idle,
            SpriteKey::Wave => &self.wave,
            SpriteKey::Walk => &self.walk,
            SpriteKey::Run => &self.run,
            SpriteKey::Happy => &self.happy,
            SpriteKey::Jump => &self.jump,
            SpriteKey::Wink => &self.wink,
            SpriteKey::Shy => &self.shy,
            SpriteKey::Pout => &self.pout,
            SpriteKey::Angry => &self.angry,
            SpriteKey::Surprised => &self.surprised,
            SpriteKey::Cry => &self.cry,
            SpriteKey::Sleep => &self.sleep,
            SpriteKey::Relax => &self.relax,
            SpriteKey::Drinking => &self.drinking,
            SpriteKey::Snack => &self.snack,
            SpriteKey::Drag => &self.drag,
            SpriteKey::Fall => &self.fall,
            SpriteKey::Climb => &self.climb,
            SpriteKey::Music => &self.music,
            SpriteKey::MusicHype => &self.music_hype,
            SpriteKey::Popcorn => &self.popcorn,
            SpriteKey::Study => &self.study,
            SpriteKey::Curious => &self.curious,
            SpriteKey::Peek => &self.peek,
            SpriteKey::Gaming => &self.gaming,
            SpriteKey::Dance => &self.dance,
            SpriteKey::HardLand => &self.hard_land,
        }
    }

    pub fn path_mut(&mut self, key: SpriteKey) -> &mut String {
        match key {
            SpriteKey::Idle => &mut self.idle,
            SpriteKey::Blink => &mut self.blink,
            SpriteKey::SittingIdle => &mut self.sitting_idle,
            SpriteKey::Wave => &mut self.wave,
            SpriteKey::Walk => &mut self.walk,
            SpriteKey::Run => &mut self.run,
            SpriteKey::Happy => &mut self.happy,
            SpriteKey::Jump => &mut self.jump,
            SpriteKey::Wink => &mut self.wink,
            SpriteKey::Shy => &mut self.shy,
            SpriteKey::Pout => &mut self.pout,
            SpriteKey::Angry => &mut self.angry,
            SpriteKey::Surprised => &mut self.surprised,
            SpriteKey::Cry => &mut self.cry,
            SpriteKey::Sleep => &mut self.sleep,
            SpriteKey::Relax => &mut self.relax,
            SpriteKey::Drinking => &mut self.drinking,
            SpriteKey::Snack => &mut self.snack,
            SpriteKey::Drag => &mut self.drag,
            SpriteKey::Fall => &mut self.fall,
            SpriteKey::Climb => &mut self.climb,
            SpriteKey::Music => &mut self.music,
            SpriteKey::MusicHype => &mut self.music_hype,
            SpriteKey::Popcorn => &mut self.popcorn,
            SpriteKey::Study => &mut self.study,
            SpriteKey::Curious => &mut self.curious,
            SpriteKey::Peek => &mut self.peek,
            SpriteKey::Gaming => &mut self.gaming,
            SpriteKey::Dance => &mut self.dance,
            SpriteKey::HardLand => &mut self.hard_land,
        }
    }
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
            dance: "sprites/dance.png".to_string(),
            hard_land: "sprites/hard_land.png".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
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
    pub hard_land: Vec<String>,
    #[serde(flatten)]
    pub play: PlayPhrases,
}

impl Default for CharacterPhrases {
    fn default() -> Self {
        Self {
            intro: vec![
                tr("¡Holaa! ¡Ya llegué!").to_string(),
                tr("¡Holi~! Lista para acompañarte").to_string(),
                tr("¡Hola! Qué gusto verte~").to_string(),
            ],
            outro: vec![
                tr("¡Adiós~! ¡Nos vemos pronto!").to_string(),
                tr("¡Hasta luego~! ¡Cuídate!").to_string(),
                tr("¡Bye bye~!").to_string(),
            ],
            wave: vec![
                tr("¡Holaa~!").to_string(),
                tr("¡Aquí estoy!").to_string(),
                tr("¡Ánimo hoy!").to_string(),
            ],
            happy: vec![
                tr("¡Jeje~!").to_string(),
                tr("¡Yaaay!").to_string(),
                tr("¡Tú puedes!").to_string(),
            ],
            wink: vec![
                tr("¡Con estilo!").to_string(),
                tr("Todo bajo control~").to_string(),
                tr("Obvio~ :3").to_string(),
            ],
            dance: vec![
                tr("¡A bailar!").to_string(),
                tr("¡Vibing~!").to_string(),
                tr("¡Ritmito!").to_string(),
            ],
            pet: vec![
                tr("¡Jeje, cosquillas!").to_string(),
                tr("¡Aww, gracias!").to_string(),
                tr("¡Más mimos~!").to_string(),
            ],
            drag: vec![
                tr("¡Ey, cuidado!").to_string(),
                tr("¡Estoy volando!").to_string(),
                tr("¡Wiii~!").to_string(),
            ],
            wake: vec![
                tr("Mmm... ¡ya desperté!").to_string(),
                tr("¡Ups, me dormí!").to_string(),
            ],
            peek_caught: vec![
                tr("¡Ups, me atrapaste!").to_string(),
                tr("¡Yo no vi nada~!").to_string(),
                tr("¡Solo miraba un poquito!").to_string(),
            ],
            angry: vec![
                tr("¡Oye, deja de picarme tanto!").to_string(),
                tr("¡Ya basta, qué travieso!").to_string(),
                tr("¡Hmph! ¡Me vas a marear!").to_string(),
            ],
            pout: vec![
                tr("Hmph... no me hagas eso~").to_string(),
                tr("Mmmph... ¡qué malo!").to_string(),
                tr("¡Hazme caso bien~!").to_string(),
            ],
            snack: vec![
                tr("¡Mmm, qué rica galleta!").to_string(),
                tr("¡Hora de la merienda~!").to_string(),
            ],
            tea: vec![
                tr("Un tecito caliente~").to_string(),
                tr("¡Qué paz y calma~!").to_string(),
            ],
            hard_land: Vec::new(),
            play: PlayPhrases::default(),
        }
    }
}

/// Lines for the games linked chibis play together. A pack without them uses these generic
/// ones, and an empty list keeps the character quiet.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PlayPhrases {
    pub ball_ready: Vec<String>,
    pub ball_throw: Vec<String>,
    pub ball_catch: Vec<String>,
    pub ball_win: Vec<String>,
    pub game_invite: Vec<String>,
    pub game_accept: Vec<String>,
    pub game_win: Vec<String>,
    pub game_lose: Vec<String>,
    pub tag_chase: Vec<String>,
    pub tag_run: Vec<String>,
    pub dance_off: Vec<String>,
    pub versus: Vec<String>,
    pub movie: Vec<String>,
}

impl Default for PlayPhrases {
    fn default() -> Self {
        Self {
            ball_ready: vec![
                tr("¡Pásala para acá!").to_string(),
                tr("¡Aquí, aquí!").to_string(),
                tr("¡Lánzala, no la dejo caer!").to_string(),
            ],
            ball_throw: vec![
                tr("¡Ahí va!").to_string(),
                tr("¡Atrápala!").to_string(),
                tr("¡Esta va con efecto!").to_string(),
            ],
            ball_catch: vec![
                tr("¡La tengo!").to_string(),
                tr("¡Buen pase!").to_string(),
                tr("¡Uy, casi se me va!").to_string(),
            ],
            ball_win: vec![
                tr("¡La atrapé! ¿Otra vez?").to_string(),
                tr("¡Qué buen equipo hacemos!").to_string(),
                tr("¡Otra ronda, porfa!").to_string(),
            ],
            game_invite: vec![
                tr("¿Piedra, papel o tijera?").to_string(),
                tr("¡Te reto a un juego!").to_string(),
            ],
            game_accept: vec![
                tr("¡Va, te voy a ganar!").to_string(),
                tr("¡Acepto el reto!").to_string(),
            ],
            game_win: vec![
                tr("¡Gané! ¡Yupi!").to_string(),
                tr("¡Qué buena partida!").to_string(),
            ],
            game_lose: vec![
                tr("Jo… ¡la revancha!").to_string(),
                tr("¡Me dejé ganar!").to_string(),
            ],
            tag_chase: vec![
                tr("¡Te voy a atrapar!").to_string(),
                tr("¡Tú corres, yo te sigo!").to_string(),
            ],
            tag_run: vec![
                tr("¡A que no me alcanzas!").to_string(),
                tr("¡Más rápido, tortuga!").to_string(),
            ],
            dance_off: vec![
                tr("¡Mira este paso!").to_string(),
                tr("¡Supera esto!").to_string(),
            ],
            versus: vec![
                tr("¡Esta ronda es mía!").to_string(),
                tr("¡Cúbreme, cúbreme!").to_string(),
            ],
            movie: vec![
                tr("¿Me das palomitas?").to_string(),
                tr("¡Shhh, viene lo bueno!").to_string(),
            ],
        }
    }
}

fn default_anim_fps() -> f32 {
    4.0
}

fn default_high_drop_threshold_px() -> f32 {
    120.0
}

/// Optional multi-frame animation sequence declared in `character.toml` under `[animations]`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SpriteAnimationSpec {
    pub frames: Vec<String>,
    #[serde(default = "default_anim_fps")]
    pub fps: f32,
}

/// Optional character capability (ISP): characters that implement this interface
/// react specially when dropped from a high elevation. Legacy packs that omit it
/// automatically fall back to normal landing with zero breakage.
pub trait HighDropReaction {
    fn supports_high_drop_reaction(&self) -> bool;
    fn high_drop_threshold_px(&self) -> f32;
    fn high_drop_phrases(&self) -> &[String];
}

/// Optional alternate visual skin declared in `character.toml` under `[[skins]]`.
/// Any pose image inside `<dir>` overrides the base sprite; omitted poses fall back cleanly.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SkinManifest {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub dir: String,
}

impl SkinManifest {
    pub fn resolved_dir(&self) -> String {
        let trimmed = self.dir.trim();
        if trimmed.is_empty() {
            format!("skins/{}", self.id.trim())
        } else {
            trimmed.to_string()
        }
    }
}

/// Optional license and usage permissions declared under `[license]` in `character.toml`.
/// Legacy packs that omit `[license]` deserialize cleanly to `None` with full backward compatibility.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct CharacterLicense {
    pub id: String,
    pub name: String,
    pub holder: String,
    pub allow_in_app: bool,
    pub allow_other_apps: bool,
    pub allow_derivatives: bool,
    pub allow_redistribution: bool,
    pub allow_commercial: bool,
    pub summary: String,
}

impl Default for CharacterLicense {
    fn default() -> Self {
        Self {
            id: "all-rights-reserved".to_string(),
            name: "Solo uso en la app".to_string(),
            holder: String::new(),
            allow_in_app: true,
            allow_other_apps: false,
            allow_derivatives: false,
            allow_redistribution: false,
            allow_commercial: false,
            summary: String::new(),
        }
    }
}

/// Built-in license presets selectable when creating a character pack in Chibi Studio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LicensePreset {
    #[default]
    CcByNc4,
    CcBy4,
    Mit,
    InAppOnly,
    VasitosExclusive,
}

impl LicensePreset {
    pub const ALL: [Self; 5] = [
        Self::CcByNc4,
        Self::CcBy4,
        Self::Mit,
        Self::InAppOnly,
        Self::VasitosExclusive,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::CcByNc4 => tr("CC BY-NC 4.0 (Atribución, no comercial)"),
            Self::CcBy4 => tr("CC BY 4.0 (Uso libre con atribución)"),
            Self::Mit => tr("MIT (Libre y modificable)"),
            Self::InAppOnly => tr("Solo uso en la app (Todos los derechos reservados)"),
            Self::VasitosExclusive => tr("Exclusiva de Vasitos (Solo apps de Vasitos)"),
        }
    }

    pub fn build(self, holder: &str) -> CharacterLicense {
        let holder = holder.trim().to_string();
        match self {
            Self::CcByNc4 => CharacterLicense {
                id: "cc-by-nc-4.0".into(),
                name: "CC BY-NC 4.0".into(),
                holder,
                allow_in_app: true,
                allow_other_apps: true,
                allow_derivatives: true,
                allow_redistribution: true,
                allow_commercial: false,
                summary: tr("Permitido usar, compartir y adaptar dando crédito al autor, sin fines comerciales.").into(),
            },
            Self::CcBy4 => CharacterLicense {
                id: "cc-by-4.0".into(),
                name: "CC BY 4.0".into(),
                holder,
                allow_in_app: true,
                allow_other_apps: true,
                allow_derivatives: true,
                allow_redistribution: true,
                allow_commercial: true,
                summary: tr("Permitido usar, compartir y adaptar libremente dando crédito al autor.").into(),
            },
            Self::Mit => CharacterLicense {
                id: "mit".into(),
                name: "MIT".into(),
                holder,
                allow_in_app: true,
                allow_other_apps: true,
                allow_derivatives: true,
                allow_redistribution: true,
                allow_commercial: true,
                summary: tr("Licencia MIT: uso, copia, modificación y distribución libres manteniendo el aviso de autoría.").into(),
            },
            Self::InAppOnly => CharacterLicense {
                id: "all-rights-reserved".into(),
                name: "All Rights Reserved".into(),
                holder,
                allow_in_app: true,
                allow_other_apps: false,
                allow_derivatives: false,
                allow_redistribution: false,
                allow_commercial: false,
                summary: tr("Permitido usar únicamente dentro de Chibi Companion. Prohibido usar en otras apps, redistribuir o replicar el personaje.").into(),
            },
            Self::VasitosExclusive => CharacterLicense {
                id: "vasitos-exclusive".into(),
                name: "Vasitos Exclusive".into(),
                holder: if holder.is_empty() { "Vasitos".into() } else { holder },
                allow_in_app: true,
                allow_other_apps: false,
                allow_derivatives: false,
                allow_redistribution: false,
                allow_commercial: false,
                summary: tr("Permitido usar únicamente dentro de aplicaciones oficiales de Vasitos. Prohibido usar en otras apps, redistribuir o replicar el personaje.").into(),
            },
        }
    }
}

/// Sounds a character makes when it speaks one of its own phrases. Each call is a
/// group of synthesized notes; one is picked at random.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CharacterVoice {
    pub calls: Vec<Vec<SynthNote>>,
}

/// Behavioral & conversational personality traits (0..=100) that drive BOTH autonomous
/// action frequencies (energy, playfulness, curiosity, affection, chattiness) AND AI tone.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct PersonalityTraits {
    /// 0 = sleepy/calm/sitting, 100 = active walking, running, jumping & dancing.
    pub energy: u8,
    /// 0 = composed/serious, 100 = frequent winks, dances, jumps & playful antics.
    pub playfulness: u8,
    /// 0 = reserved/tsundere, 100 = warm waves, hearts, shy blushes & cheerfulness.
    pub affection: u8,
    /// 0 = aloof, 100 = curious inspecting, peeking & commenting on your activity.
    pub curiosity: u8,
    /// 0 = quiet/minimal bubbles, 100 = expressive, frequent phrases & AI remarks.
    pub chattiness: u8,
}

impl Default for PersonalityTraits {
    fn default() -> Self {
        Self::balanced()
    }
}

impl PersonalityTraits {
    pub fn balanced() -> Self {
        Self {
            energy: 50,
            playfulness: 50,
            affection: 55,
            curiosity: 50,
            chattiness: 50,
        }
    }

    pub fn energetic() -> Self {
        Self {
            energy: 90,
            playfulness: 85,
            affection: 70,
            curiosity: 75,
            chattiness: 75,
        }
    }

    pub fn cozy() -> Self {
        Self {
            energy: 18,
            playfulness: 30,
            affection: 70,
            curiosity: 35,
            chattiness: 35,
        }
    }

    pub fn curious() -> Self {
        Self {
            energy: 55,
            playfulness: 55,
            affection: 55,
            curiosity: 95,
            chattiness: 70,
        }
    }

    pub fn tsundere() -> Self {
        Self {
            energy: 65,
            playfulness: 70,
            affection: 25,
            curiosity: 70,
            chattiness: 65,
        }
    }

    pub fn clamped(self) -> Self {
        Self {
            energy: self.energy.min(100),
            playfulness: self.playfulness.min(100),
            affection: self.affection.min(100),
            curiosity: self.curiosity.min(100),
            chattiness: self.chattiness.min(100),
        }
    }

    /// Compact English trait summary for the LLM system prompt so dialogue matches actions.
    pub fn prompt_summary(self) -> String {
        let t = self.clamped();
        format!(
            "energy={}/100, playfulness={}/100, affection={}/100, curiosity={}/100, chattiness={}/100",
            t.energy, t.playfulness, t.affection, t.curiosity, t.chattiness
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CharacterManifest {
    pub name: String,
    pub author: String,
    pub version: String,
    pub description: String,
    pub default_size: i32,
    pub music_silent: bool,
    #[serde(default = "default_high_drop_threshold_px")]
    pub high_drop_threshold_px: f32,
    #[serde(default)]
    pub personality: PersonalityTraits,
    pub sprites: CharacterSpritesConfig,
    pub animations: HashMap<String, SpriteAnimationSpec>,
    pub phrases: CharacterPhrases,
    #[serde(default)]
    pub skins: Vec<SkinManifest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<CharacterThemeManifest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<CharacterLicense>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<CharacterVoice>,
}

impl HighDropReaction for CharacterManifest {
    fn supports_high_drop_reaction(&self) -> bool {
        !self.phrases.hard_land.is_empty() || self.animations.contains_key("hard_land")
    }

    fn high_drop_threshold_px(&self) -> f32 {
        self.high_drop_threshold_px.max(60.0)
    }

    fn high_drop_phrases(&self) -> &[String] {
        &self.phrases.hard_land
    }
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
            high_drop_threshold_px: default_high_drop_threshold_px(),
            personality: PersonalityTraits::default(),
            sprites: CharacterSpritesConfig::default(),
            animations: HashMap::new(),
            phrases: CharacterPhrases::default(),
            skins: Vec::new(),
            theme: None,
            license: None,
            voice: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct CharacterEntry {
    pub id: String,
    pub name: String,
    pub dir: PathBuf,
}

struct LoadedAnimation {
    frames: Vec<PathBuf>,
    fps: f32,
}

struct SpriteCache {
    target_px: u32,
    tick: u64,
    idle_since: Option<std::time::Instant>,
    idle: Pixmap,
    entries: HashMap<(SpriteKey, usize), (Pixmap, u64)>,
}

impl SpriteCache {
    /// Evicts least-recently-used sprites until at most `max` remain.
    fn shrink_to(&mut self, max: usize) {
        while self.entries.len() > max {
            let victim = self
                .entries
                .iter()
                .min_by_key(|(_, (_, last_used))| *last_used)
                .map(|(k, _)| *k);
            if let Some(k) = victim {
                self.entries.remove(&k);
            }
        }
    }
}

pub struct LoadedCharacter {
    pub id: String,
    pub manifest: CharacterManifest,
    #[allow(dead_code)]
    pub dir: PathBuf,
    pub active_skin: Option<String>,
    /// True for view-only peer previews received over Chibi Link: sprites live strictly in RAM,
    /// are never written to disk, and are dropped when the peer disconnects.
    pub ephemeral_only: bool,
    sprite_paths: HashMap<SpriteKey, PathBuf>,
    animations: HashMap<SpriteKey, LoadedAnimation>,
    cache: RefCell<SpriteCache>,
    /// Time of `character.toml` when it was loaded.
    modified: Option<std::time::SystemTime>,
}

fn manifest_time(dir: &Path) -> Option<std::time::SystemTime> {
    fs::metadata(dir.join("character.toml")).and_then(|m| m.modified()).ok()
}

impl LoadedCharacter {
    /// Creates a strictly in-RAM view-only character from a peer's E2EE preview sprite bytes.
    /// Zero files are ever written to disk, and dropping this struct erases all image data from RAM.
    pub fn from_ephemeral_ram(
        id: String,
        name: String,
        idle_bytes: &[u8],
        max_px: u32,
    ) -> Option<Self> {
        let idle_pm = decode_pixmap_from_bytes(idle_bytes, max_px.clamp(64, 256))?;
        let mut manifest = CharacterManifest::default();
        manifest.name = if name.trim().is_empty() {
            id.clone()
        } else {
            name
        };
        Some(Self {
            id,
            manifest,
            dir: PathBuf::new(),
            active_skin: None,
            ephemeral_only: true,
            sprite_paths: HashMap::new(),
            animations: HashMap::new(),
            cache: RefCell::new(SpriteCache {
                target_px: max_px.clamp(64, 256),
                tick: 0,
                idle_since: None,
                idle: idle_pm,
                entries: HashMap::new(),
            }),
            modified: None,
        })
    }

    /// Inserts or updates a view-only pose pixmap strictly in RAM (max 12 cached poses).
    pub fn upsert_ephemeral_pose_bytes(
        &self,
        key: SpriteKey,
        image_bytes: &[u8],
        max_px: u32,
    ) -> bool {
        if !self.ephemeral_only {
            return false;
        }
        let Some(pm) = decode_pixmap_from_bytes(image_bytes, max_px.clamp(64, 256)) else {
            return false;
        };
        let mut cache = self.cache.borrow_mut();
        if key == SpriteKey::Idle {
            cache.idle = pm;
            return true;
        }
        cache.tick = cache.tick.wrapping_add(1);
        let now = cache.tick;
        cache.shrink_to(11);
        cache.entries.insert((key, 0), (pm, now));
        true
    }

    /// Returns true if an ephemeral view-only pose sprite is already decoded in RAM.
    pub fn has_ephemeral_pose(&self, key: SpriteKey) -> bool {
        if !self.ephemeral_only {
            return false;
        }
        if key == SpriteKey::Idle {
            return true;
        }
        self.cache.borrow().entries.contains_key(&(key, 0))
    }

    /// Encodes a crisp, view-only PNG (up to `max_px`, clamped 80..=288 px) of `key`
    /// in memory for E2EE Chibi Link private preview streaming.
    /// Uses `Lanczos3` high-quality downscaling and full 8-bit RGBA color first, only
    /// applying gentle adaptive size fitting if a very complex sprite exceeds the wire cap.
    pub fn encode_pose_preview_png(&self, key: SpriteKey, max_px: u32) -> Option<Vec<u8>> {
        let effective = self.resolve_key(key);
        let path = self
            .sprite_paths
            .get(&effective)
            .or_else(|| self.sprite_paths.get(&SpriteKey::Idle))?;
        let mut reader = image::ImageReader::open(path)
            .ok()?
            .with_guessed_format()
            .ok()?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(4096);
        limits.max_image_height = Some(4096);
        limits.max_alloc = Some(128 * 1024 * 1024);
        reader.limits(limits);
        let dyn_img = reader.decode().ok()?;
        let cap = max_px.clamp(80, 288);

        let encode_at = |target: u32, mask: u8| -> Option<Vec<u8>> {
            let resized = if dyn_img.width() > target || dyn_img.height() > target {
                dyn_img.resize(target, target, FilterType::Lanczos3)
            } else {
                dyn_img.clone()
            };
            let mut rgba = resized.into_rgba8();
            for p in rgba.pixels_mut() {
                if p[3] < 6 {
                    p.0 = [0, 0, 0, 0];
                } else if mask != 0xFF {
                    p[0] &= mask;
                    p[1] &= mask;
                    p[2] &= mask;
                }
            }
            let mut out = std::io::Cursor::new(Vec::new());
            image::DynamicImage::ImageRgba8(rgba)
                .write_to(&mut out, image::ImageFormat::Png)
                .ok()?;
            Some(out.into_inner())
        };

        // 1. Try full 8-bit color at full requested resolution (crisp & lossless!).
        const WIRE_CAP: usize = 92 * 1024;
        if let Some(png) = encode_at(cap, 0xFF) {
            if png.len() <= WIRE_CAP {
                return Some(png);
            }
        }
        // 2. Imperceptible 6-bit RGB rounding (keeps full 8-bit smooth alpha edges!).
        if let Some(png) = encode_at(cap, 0xFC) {
            if png.len() <= WIRE_CAP {
                return Some(png);
            }
        }
        // 3. Gentle step-down if sprite has photographic noise.
        let fallback_px = (cap * 3 / 4).max(128);
        encode_at(fallback_px, 0xF8)
    }

    /// True once the pack was updated, taken back to another version or edited.
    pub fn changed_on_disk(&self) -> bool {
        if self.ephemeral_only {
            return false;
        }
        let now = manifest_time(&self.dir);
        now.is_some() && now != self.modified
    }

    pub fn clear_cached_poses(&self) {
        self.cache.borrow_mut().entries.clear();
    }

    pub fn available_skins(&self) -> &[SkinManifest] {
        &self.manifest.skins
    }

    /// Switches the active visual skin (`None` or empty restores the base sprites).
    /// Any pose missing from the skin directory automatically falls back to base `sprites/`.
    pub fn set_skin(&mut self, skin_id: Option<&str>) -> bool {
        let normalized = skin_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .and_then(|id| {
                self.manifest
                    .skins
                    .iter()
                    .find(|s| s.id.eq_ignore_ascii_case(id))
                    .map(|s| s.id.clone())
            });
        if self.active_skin == normalized {
            return false;
        }
        let skin_dir = normalized.as_deref().and_then(|id| {
            self.manifest
                .skins
                .iter()
                .find(|s| s.id == id)
                .map(|s| self.dir.join(s.resolved_dir()))
        });
        let mut new_paths = HashMap::new();
        let mut skin_overridden = std::collections::HashSet::new();
        for &(key, stem) in SpriteKey::ALL {
            let from_skin = skin_dir
                .as_deref()
                .and_then(|sd| find_skin_sprite_file(sd, stem));
            if from_skin.is_some() {
                skin_overridden.insert(key);
            }
            if let Some(full) =
                from_skin.or_else(|| find_sprite_file(&self.dir, self.manifest.sprites.path(key), stem))
            {
                new_paths.insert(key, full);
            }
        }
        let new_animations = resolve_animations(
            &self.dir,
            &self.manifest,
            skin_dir.as_deref(),
            &skin_overridden,
        );
        if let Some(idle_path) = new_paths.get(&SpriteKey::Idle) {
            let target_px = self.cache.borrow().target_px;
            if let Some(idle_pm) = decode_sprite_pixmap(idle_path, target_px) {
                let mut cache = self.cache.borrow_mut();
                cache.idle = idle_pm;
                cache.entries.clear();
            }
        }
        self.sprite_paths = new_paths;
        self.animations = new_animations;
        self.active_skin = normalized;
        true
    }

    pub fn target_decode_px(display_size: i32) -> u32 {
        ((display_size.max(64) as u32) * 3 / 2).clamp(256, 512)
    }

    fn resolve_key(&self, key: SpriteKey) -> SpriteKey {
        if self.sprite_paths.contains_key(&key) {
            return key;
        }
        // Smart semantic fallback chain so partial packs never break
        let fallback = match key {
            SpriteKey::Run | SpriteKey::Climb => Some(SpriteKey::Walk),
            SpriteKey::Dance => Some(SpriteKey::Jump),
            SpriteKey::Jump | SpriteKey::Shy | SpriteKey::Snack | SpriteKey::Wink => {
                Some(SpriteKey::Happy)
            }
            SpriteKey::HardLand => Some(SpriteKey::Surprised),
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
            if self.sprite_paths.contains_key(&fb) {
                return fb;
            }
        }
        SpriteKey::Idle
    }

    /// True when the pack ships its own image for `key` instead of a fallback.
    pub fn has_sprite(&self, key: SpriteKey) -> bool {
        self.sprite_paths.contains_key(&key)
    }

    /// Frame of `key`'s animation shown at `anim_time` (always 0 for single images).
    pub fn frame_index(&self, key: SpriteKey, anim_time: f32) -> usize {
        self.animations
            .get(&key)
            .filter(|a| !a.frames.is_empty())
            .map(|a| (anim_time.max(0.0) * a.fps) as usize % a.frames.len())
            .unwrap_or(0)
    }

    pub fn with_sprite<R>(
        &self,
        key: SpriteKey,
        display_size: i32,
        f: impl FnOnce(&Pixmap) -> R,
    ) -> R {
        self.with_sprite_frame(key, 0.0, display_size, f)
    }

    /// Resolves either a multi-frame animation frame (when declared under `[animations]`
    /// in `character.toml`) or a single-frame sprite with semantic fallback, using the
    /// same bounded lazy LRU cache.
    pub fn with_sprite_frame<R>(
        &self,
        key: SpriteKey,
        anim_time: f32,
        display_size: i32,
        f: impl FnOnce(&Pixmap) -> R,
    ) -> R {
        self.with_sprite_frame_configured(
            key,
            anim_time,
            display_size,
            &PerformanceConfig::default(),
            f,
        )
    }

    /// Same as [`Self::with_sprite_frame`], honouring the user's sprite resolution cap,
    /// cache size and animation toggle (disabled animations stay on their first frame).
    pub fn with_sprite_frame_configured<R>(
        &self,
        key: SpriteKey,
        anim_time: f32,
        display_size: i32,
        perf: &PerformanceConfig,
        f: impl FnOnce(&Pixmap) -> R,
    ) -> R {
        if self.ephemeral_only {
            let cache = self.cache.borrow();
            if let Some((pm, _)) = cache.entries.get(&(key, 0)) {
                return f(pm);
            }
            let fallback = match key {
                SpriteKey::Run | SpriteKey::Climb => Some(SpriteKey::Walk),
                SpriteKey::Dance | SpriteKey::Jump | SpriteKey::Shy | SpriteKey::Snack | SpriteKey::Wink => {
                    Some(SpriteKey::Happy)
                }
                SpriteKey::MusicHype => Some(SpriteKey::Music),
                SpriteKey::Peek | SpriteKey::Curious => Some(SpriteKey::Study),
                _ => None,
            };
            if let Some(fb) = fallback {
                if let Some((pm, _)) = cache.entries.get(&(fb, 0)) {
                    return f(pm);
                }
            }
            return f(&cache.idle);
        }

        let desired = Self::target_decode_px(display_size).min(perf.sprite_px_cap());
        let slots = perf.cache_slots();
        let anim_time = if perf.animations_enabled { anim_time } else { 0.0 };
        let mut cache = self.cache.borrow_mut();
        cache.shrink_to(slots);

        if cache.target_px != desired {
            cache.entries.clear();
            cache.target_px = desired;
            if let Some(idle_path) = self.sprite_paths.get(&SpriteKey::Idle) {
                if let Some(pm) = decode_sprite_pixmap(idle_path, desired) {
                    cache.idle = pm;
                }
            }
        }

        let (cache_key, path_opt) = if let Some(anim) = self.animations.get(&key) {
            if !anim.frames.is_empty() {
                let idx = self.frame_index(key, anim_time);
                ((key, idx), Some(&anim.frames[idx]))
            } else {
                let effective = self.resolve_key(key);
                ((effective, 0), self.sprite_paths.get(&effective))
            }
        } else {
            let effective = self.resolve_key(key);
            if effective == SpriteKey::Idle {
                if !cache.entries.is_empty() {
                    let since = cache.idle_since.get_or_insert_with(std::time::Instant::now);
                    if since.elapsed().as_secs() >= 30 {
                        cache.entries.clear();
                    }
                }
                return f(&cache.idle);
            }
            ((effective, 0), self.sprite_paths.get(&effective))
        };

        cache.idle_since = None;
        cache.tick = cache.tick.wrapping_add(1);
        let now = cache.tick;

        if let Some(entry) = cache.entries.get_mut(&cache_key) {
            entry.1 = now;
            return f(&entry.0);
        }

        if let Some(path) = path_opt {
            if let Some(pm) = decode_sprite_pixmap(path, desired) {
                cache.shrink_to(slots - 1);
                cache.entries.insert(cache_key, (pm, now));
                if let Some((pm_ref, _)) = cache.entries.get(&cache_key) {
                    return f(pm_ref);
                }
            }
        }

        f(&cache.idle)
    }

    #[allow(dead_code)]
    pub fn approx_sprite_ram_bytes(&self) -> usize {
        let cache = self.cache.borrow();
        cache.idle.data().len()
            + cache
                .entries
                .values()
                .map(|(pm, _)| pm.data().len())
                .sum::<usize>()
    }

    #[allow(dead_code)]
    pub fn cached_sprite_count(&self) -> usize {
        1 + self.cache.borrow().entries.len()
    }

    #[cfg(target_os = "windows")]
    pub fn create_tray_icon(&self) -> Option<HICON> {
        static ICON: std::sync::OnceLock<image::RgbaImage> = std::sync::OnceLock::new();
        let resized = ICON.get_or_init(|| image::load_from_memory(crate::APP_ICON_PNG)
            .expect("valid app icon").resize_exact(64, 64, FilterType::Lanczos3).into_rgba8());
        unsafe { rgba_to_hicon(resized, 64, 64) }
    }
}

/// Unpacks the embedded default characters (`mochi-cat` and `sunny-star`) into `characters_dir`
/// when no valid characters exist yet (e.g. first launch of a single-file Portable `.exe`).
/// Never overwrites or re-creates characters the user intentionally edited or uninstalled.
pub fn ensure_default_characters(characters_dir: &Path) {
    if !discover_characters(characters_dir).is_empty() {
        return;
    }
    if fs::create_dir_all(characters_dir).is_err() {
        return;
    }
    for (rel, bytes) in EMBEDDED_DEFAULT_FILES {
        let dest = characters_dir.join(rel);
        if dest.exists() {
            continue;
        }
        if let Some(parent) = dest.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(&dest, bytes);
    }
}

/// Locate the `characters/` directory next to the executable, inside a macOS `.app` bundle,
/// in Linux system package paths (`/usr/share/chibi-companion/characters`), or in CWD.
/// Writes the bundled character `id` into `dir`. `false` when the app does not ship it.
pub fn extract_bundled_character(id: &str, dir: &Path) -> bool {
    let mut found = false;
    for (rel, bytes) in EMBEDDED_DEFAULT_FILES {
        let Some(file) = rel.strip_prefix(id).and_then(|r| r.strip_prefix('/')) else {
            continue;
        };
        let dest = dir.join(id).join(file);
        let parent_ok = dest.parent().is_some_and(|p| fs::create_dir_all(p).is_ok());
        if !parent_ok || fs::write(&dest, bytes).is_err() {
            return false;
        }
        found = true;
    }
    found
}

/// Adds the included characters that are missing. Portable versions before 3.13 only came
/// with two, and app updates never touch that folder. Runs once per install, so a character
/// removed later stays removed.
pub fn restore_included_characters(characters_dir: &Path) {
    let ids: std::collections::BTreeSet<&str> = EMBEDDED_DEFAULT_FILES
        .iter()
        .filter_map(|(rel, _)| rel.split('/').next())
        .collect();
    for id in ids {
        let dir = characters_dir.join(id);
        if !dir.exists() && !extract_bundled_character(id, characters_dir) {
            let _ = fs::remove_dir_all(dir);
        }
    }
}

pub fn resolve_characters_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if crate::config::is_portable_exe(&exe) {
                let portable_chars = dir.join("characters");
                let _ = fs::create_dir_all(&portable_chars);
                ensure_default_characters(&portable_chars);
                return portable_chars;
            }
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

/// App updates never touch installed packs, so a bundled character installed before these
/// lines existed takes them from the copy inside the app.
fn adopt_bundled_play_lines(id: &str, phrases: &mut CharacterPhrases) {
    let bundled = EMBEDDED_DEFAULT_FILES
        .iter()
        .find(|(rel, _)| rel.strip_suffix("/character.toml") == Some(id))
        .and_then(|(_, bytes)| std::str::from_utf8(bytes).ok())
        .and_then(|text| toml::from_str::<CharacterManifest>(text).ok());
    if let Some(bundled) = bundled {
        phrases.play = bundled.phrases.play;
    }
}

pub fn load_manifest(char_dir: &Path, fallback_id: &str) -> CharacterManifest {
    let toml_path = char_dir.join("character.toml");
    if let Ok(text) = fs::read_to_string(&toml_path) {
        if let Ok(mut parsed) = toml::from_str::<CharacterManifest>(&text) {
            if parsed.name.trim().is_empty() {
                parsed.name = fallback_id.to_string();
            }
            if !text.contains("ball_") {
                adopt_bundled_play_lines(fallback_id, &mut parsed.phrases);
            }
            return parsed;
        }
    }
    let mut def = CharacterManifest::default();
    def.name = fallback_id.to_string();
    def
}

pub fn load_character(entry: &CharacterEntry) -> Option<LoadedCharacter> {
    load_character_with(entry, load_manifest(&entry.dir, &entry.id))
}

/// Loads a pack using `manifest` instead of the one on disk (live editor previews).
pub fn load_character_with(
    entry: &CharacterEntry,
    manifest: CharacterManifest,
) -> Option<LoadedCharacter> {
    let target = LoadedCharacter::target_decode_px(manifest.default_size);
    load_at_size(entry, manifest, target)
}

pub fn load_for_settings(entry: &CharacterEntry, settings: &crate::config::Settings) -> Option<LoadedCharacter> {
    let target = LoadedCharacter::target_decode_px(settings.size).min(settings.performance.sprite_px_cap());
    load_at_size(entry, load_manifest(&entry.dir, &entry.id), target)
}

pub fn idle_thumbnail(entry: &CharacterEntry, manifest: &CharacterManifest, px: u32) -> Option<Pixmap> {
    let path = find_sprite_file(&entry.dir, manifest.sprites.path(SpriteKey::Idle), "idle")?;
    decode_sprite_pixmap(&path, px)
}

fn resolve_animations(
    char_dir: &Path,
    manifest: &CharacterManifest,
    skin_dir: Option<&Path>,
    skin_overridden: &std::collections::HashSet<SpriteKey>,
) -> HashMap<SpriteKey, LoadedAnimation> {
    let mut animations = HashMap::new();
    for (name, spec) in &manifest.animations {
        let Some(key) = SpriteKey::from_name(name) else {
            continue;
        };
        if let Some(sd) = skin_dir {
            let skin_frames: Vec<PathBuf> = spec
                .frames
                .iter()
                .filter_map(|rel| {
                    let fname = Path::new(rel).file_name()?;
                    let candidate = sd.join(fname);
                    candidate.is_file().then_some(candidate)
                })
                .collect();
            if skin_frames.len() == spec.frames.len() && !skin_frames.is_empty() {
                animations.insert(
                    key,
                    LoadedAnimation {
                        frames: skin_frames,
                        fps: spec.fps.clamp(0.5, 30.0),
                    },
                );
                continue;
            }
            // If the active skin overrides this pose with a static sprite (without
            // providing full skin animation frames), keep the skin's outfit rather than
            // flashing back to base `sprites/` animation frames.
            if skin_overridden.contains(&key) {
                continue;
            }
        }
        let frames: Vec<PathBuf> = spec
            .frames
            .iter()
            .filter_map(|rel| {
                let direct = char_dir.join(rel);
                direct.is_file().then_some(direct)
            })
            .collect();
        if !frames.is_empty() {
            animations.insert(
                key,
                LoadedAnimation {
                    frames,
                    fps: spec.fps.clamp(0.5, 30.0),
                },
            );
        }
    }
    animations
}

fn load_at_size(entry: &CharacterEntry, manifest: CharacterManifest, initial_target_px: u32) -> Option<LoadedCharacter> {
    let mut sprite_paths = HashMap::new();
    for &(key, stem) in SpriteKey::ALL {
        if let Some(full) = find_sprite_file(&entry.dir, manifest.sprites.path(key), stem) {
            sprite_paths.insert(key, full);
        }
    }

    let animations = resolve_animations(
        &entry.dir,
        &manifest,
        None,
        &std::collections::HashSet::new(),
    );

    let idle_path = sprite_paths.get(&SpriteKey::Idle)?;
    let idle_pm = decode_sprite_pixmap(idle_path, initial_target_px)?;

    Some(LoadedCharacter {
        id: entry.id.clone(),
        manifest,
        dir: entry.dir.clone(),
        active_skin: None,
        ephemeral_only: false,
        sprite_paths,
        animations,
        cache: RefCell::new(SpriteCache {
            target_px: initial_target_px,
            tick: 0,
            idle_since: None,
            idle: idle_pm,
            entries: HashMap::new(),
        }),
        modified: manifest_time(&entry.dir),
    })
}

/// Built-in lightweight fallback character (tiny embedded Mochi Cat sprite, ~34 KB)
/// so the app stays adorable even if `characters/` is missing or empty.
pub fn fallback_builtin_character() -> LoadedCharacter {
    const FALLBACK_IDLE_PNG: &[u8] = include_bytes!("../characters/mochi-cat/sprites/idle.png");

    let pm = image::load_from_memory(FALLBACK_IDLE_PNG)
        .ok()
        .and_then(|d| dyn_image_to_pixmap(d, 256))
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
            p
        });

    let mut manifest = CharacterManifest::default();
    manifest.name = "Mochi Cat (base)".to_string();
    manifest.phrases.intro = vec![
        tr("¡Hola! Agrega personajes en characters/").to_string(),
        tr("Clic derecho → Abrir carpeta characters/").to_string(),
    ];

    LoadedCharacter {
        id: "mochi-cat".to_string(),
        manifest,
        dir: PathBuf::new(),
        active_skin: None,
        ephemeral_only: false,
        sprite_paths: HashMap::new(),
        animations: HashMap::new(),
        cache: RefCell::new(SpriteCache {
            target_px: 256,
            tick: 0,
            idle_since: None,
            idle: pm,
            entries: HashMap::new(),
        }),
        modified: None,
    }
}

/// Resolves a pose override inside a skin directory (`skins/<id>/`).
fn find_skin_sprite_file(skin_dir: &Path, stem: &str) -> Option<PathBuf> {
    if !skin_dir.is_dir() {
        return None;
    }
    for name in [
        format!("{stem}.png"),
        format!("chibi_{stem}.png"),
        format!("{stem}.webp"),
    ] {
        let p = skin_dir.join(&name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

/// Resolves the image for a pose: configured path first, then the standard names.
pub fn find_sprite_file(char_dir: &Path, configured_rel: &str, stem: &str) -> Option<PathBuf> {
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

fn decode_pixmap_from_bytes(bytes: &[u8], target_px: u32) -> Option<Pixmap> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(512);
    limits.max_image_height = Some(512);
    limits.max_alloc = Some(16 * 1024 * 1024);
    reader.limits(limits);
    let dyn_img = reader.decode().ok()?;
    dyn_image_to_pixmap(dyn_img, target_px)
}

fn decode_sprite_pixmap(path: &Path, target_px: u32) -> Option<Pixmap> {
    let mut reader = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let dyn_img = reader.decode().ok()?;
    dyn_image_to_pixmap(dyn_img, target_px)
}

fn dyn_image_to_pixmap(dyn_img: image::DynamicImage, target_px: u32) -> Option<Pixmap> {
    let resized = if dyn_img.width() > target_px || dyn_img.height() > target_px {
        dyn_img.resize(target_px, target_px, FilterType::Triangle)
    } else {
        dyn_img
    };
    let rgba = resized.into_rgba8();
    let (w, h) = rgba.dimensions();
    let mut pixels = rgba.into_raw();
    for pixel in pixels.chunks_exact_mut(4) {
        let alpha = pixel[3] as u16;
        for channel in &mut pixel[..3] {
            *channel = ((*channel as u16 * alpha + 127) / 255) as u8;
        }
    }
    Pixmap::from_vec(pixels, tiny_skia::IntSize::from_wh(w, h)?)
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

    #[test]
    fn ultra_eco_caps_first_decode_and_releases_stale_poses() {
        let entry = CharacterEntry {
            id: "rias".into(),
            name: "Rias".into(),
            dir: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("characters/rias"),
        };
        let mut settings = crate::config::Settings::default();
        settings.performance = settings.performance.with_preset(crate::config::PerformancePreset::UltraEco);
        let ch = load_for_settings(&entry, &settings).unwrap();
        assert_eq!(ch.cache.borrow().target_px, 192);
        assert!(ch.approx_sprite_ram_bytes() <= 192 * 192 * 4);
        let draw = |key| ch.with_sprite_frame_configured(key, 0.0, settings.size, &settings.performance, |_| ());
        draw(SpriteKey::Wave);
        draw(SpriteKey::Idle);
        assert!(ch.cached_sprite_count() > 1);
        ch.cache.borrow_mut().idle_since = Some(std::time::Instant::now() - std::time::Duration::from_secs(31));
        draw(SpriteKey::Idle);
        assert_eq!(ch.cached_sprite_count(), 1);
    }

    #[test]
    fn lazy_cache_loads_only_idle_initially_and_evicts_lru() {
        let entry = CharacterEntry {
            id: "rias".to_string(),
            name: "Rias".to_string(),
            dir: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("characters/rias"),
        };
        let ch = load_character(&entry).expect("rias character pack should load");

        assert_eq!(ch.cached_sprite_count(), 1, "only Idle should be decoded initially");
        assert!(
            ch.approx_sprite_ram_bytes() < 2 * 1024 * 1024,
            "initial sprite RAM should be < 2 MiB, got {}",
            ch.approx_sprite_ram_bytes()
        );

        let keys = [
            SpriteKey::Blink,
            SpriteKey::SittingIdle,
            SpriteKey::Wave,
            SpriteKey::Walk,
            SpriteKey::Run,
            SpriteKey::Happy,
            SpriteKey::Jump,
            SpriteKey::Wink,
            SpriteKey::Shy,
            SpriteKey::Pout,
            SpriteKey::Angry,
            SpriteKey::Surprised,
        ];
        for key in keys {
            ch.with_sprite(key, 195, |pm| {
                assert!(pm.width() > 0 && pm.height() > 0);
            });
        }

        assert!(
            ch.cached_sprite_count() <= 9,
            "cache should hold at most 1 pinned Idle + 8 LRU entries, got {}",
            ch.cached_sprite_count()
        );
        assert!(
            ch.approx_sprite_ram_bytes() < 5 * 1024 * 1024,
            "sprite RAM after 12 accesses should be < 5 MiB, got {}",
            ch.approx_sprite_ram_bytes()
        );
    }

    #[test]
    fn resize_updates_target_decode_px_and_redecodes() {
        let entry = CharacterEntry {
            id: "rias".to_string(),
            name: "Rias".to_string(),
            dir: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("characters/rias"),
        };
        let ch = load_character(&entry).expect("rias character pack should load");

        let small_w = ch.with_sprite(SpriteKey::Idle, 160, |pm| pm.width());
        assert!(small_w <= 256, "expected width <= 256 at display_size=160, got {small_w}");

        let med_w = ch.with_sprite(SpriteKey::Idle, 340, |pm| pm.width());
        assert_eq!(
            med_w,
            LoadedCharacter::target_decode_px(340),
            "expected re-decode to target_decode_px(340) at display_size=340"
        );

        let large_w = ch.with_sprite(SpriteKey::Idle, 360, |pm| pm.width());
        assert_eq!(large_w, 512, "expected width == 512 at display_size=360");
    }

    #[test]
    fn missing_optional_sprites_follow_fallback_chain() {
        let unique = format!(
            "chibi_fallback_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let dir = std::env::temp_dir().join(unique);
        let sprites_dir = dir.join("sprites");
        fs::create_dir_all(&sprites_dir).expect("create temp sprites dir");

        let idle_img = image::RgbaImage::from_pixel(16, 16, image::Rgba([255, 0, 0, 255]));
        idle_img
            .save(sprites_dir.join("idle.png"))
            .expect("save idle.png");

        let walk_img = image::RgbaImage::from_pixel(16, 16, image::Rgba([0, 255, 0, 255]));
        walk_img
            .save(sprites_dir.join("walk.png"))
            .expect("save walk.png");

        let entry = CharacterEntry {
            id: "partial_test".to_string(),
            name: "Partial Test".to_string(),
            dir: dir.clone(),
        };
        let ch = load_character(&entry).expect("partial pack should load");

        let run_px = ch.with_sprite(SpriteKey::Run, 195, |pm| pm.data()[0..4].to_vec());
        assert_eq!(run_px, vec![0, 255, 0, 255], "Run should fall back to Walk");

        let gaming_px = ch.with_sprite(SpriteKey::Gaming, 195, |pm| pm.data()[0..4].to_vec());
        assert_eq!(
            gaming_px,
            vec![255, 0, 0, 255],
            "Gaming should fall back to Idle when Music is missing"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn eco_preset_clamps_decode_size_cache_and_animation() {
        use crate::config::PerformancePreset;
        let eco = PerformanceConfig::default().with_preset(PerformancePreset::Eco);
        let entry = CharacterEntry {
            id: "reizon".to_string(),
            name: "Reizon".to_string(),
            dir: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("characters/reizon"),
        };
        let ch = load_character(&entry).expect("pack should load");
        let poses = &SpriteKey::ALL[1..12];

        for &(key, _) in poses {
            ch.with_sprite(key, 360, |pm| assert_eq!(pm.width(), 512));
        }
        assert_eq!(ch.cached_sprite_count(), 9);

        for &(key, _) in poses {
            ch.with_sprite_frame_configured(key, 0.0, 360, &eco, |pm| {
                assert!(pm.width() <= 256 && pm.height() <= 256);
            });
            assert!(ch.cached_sprite_count() <= 1 + 4);
        }

        let frame = |t: f32, perf: &PerformanceConfig| {
            ch.with_sprite_frame_configured(SpriteKey::Dance, t, 195, perf, |pm| pm.data().to_vec())
        };
        let step = 1.01 / ch.manifest.animations["dance"].fps;
        assert_eq!(frame(0.0, &eco), frame(step, &eco));
        let full = PerformanceConfig::default();
        assert_ne!(frame(0.0, &full), frame(step, &full));
    }

    #[test]
    fn every_pose_name_round_trips() {
        for &(key, stem) in SpriteKey::ALL {
            assert_eq!(SpriteKey::from_name(stem), Some(key));
            assert_eq!(
                CharacterSpritesConfig::default().path(key),
                format!("sprites/{stem}.png")
            );
        }
    }

    #[test]
    fn high_drop_capability_is_opt_in_without_breaking_legacy_packs() {
        let legacy = CharacterManifest::default();
        assert!(!legacy.supports_high_drop_reaction());
        assert!(legacy.high_drop_phrases().is_empty());
    }

    #[test]
    fn every_character_has_something_to_say_while_playing() {
        let lines = |p: &CharacterPhrases| -> Vec<Vec<String>> {
            let fields = serde_json::to_value(&p.play).unwrap();
            let fields = fields.as_object().unwrap().values().cloned();
            fields.map(|l| serde_json::from_value(l).unwrap()).collect()
        };
        let generic = lines(&CharacterPhrases::default());
        assert!(generic.iter().all(|l| !l.is_empty()));

        let root = tempfile::tempdir().unwrap();
        let old_pack = |id: &str| {
            let dir = root.path().join(id);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("character.toml"), "[phrases]\nintro = [\"Hola\"]\n").unwrap();
            lines(&load_manifest(&dir, id).phrases)
        };
        for id in ["mochi-cat", "reizon", "rias", "sunny-star"] {
            for (own, generic) in old_pack(id).iter().zip(&generic) {
                assert!(!own.is_empty() && own != generic, "{id}");
            }
        }
        assert_eq!(old_pack("someone-else"), generic);
    }

    #[test]
    fn included_characters_come_with_the_app_and_missing_ones_are_added() {
        let included = ["mochi-cat", "reizon", "rias", "sunny-star"];
        let root = tempfile::tempdir().unwrap();
        let ids = || {
            let found = discover_characters(root.path());
            let mut ids: Vec<_> = found.into_iter().map(|c| c.id).collect();
            ids.sort();
            ids
        };
        ensure_default_characters(root.path());
        assert_eq!(ids(), included, "only DRX Akali moved to the extensions");

        fs::remove_dir_all(root.path().join("rias")).unwrap();
        fs::remove_dir_all(root.path().join("reizon")).unwrap();
        let mine = root.path().join("mochi-cat/character.toml");
        fs::write(&mine, "name = \"Mi Mochi\"\n").unwrap();
        restore_included_characters(root.path());
        assert_eq!(ids(), included);
        assert_eq!(fs::read_to_string(mine).unwrap(), "name = \"Mi Mochi\"\n");
    }

    #[test]
    fn store_characters_are_not_bundled() {
        assert!(
            !EMBEDDED_DEFAULT_FILES.iter().any(|(rel, _)| {
                ["kiku/", "endercito/", "drx-akali-elite/"]
                    .iter()
                    .any(|id| rel.starts_with(id))
            }),
            "store characters must not be embedded in default bundled characters"
        );
        // Kiku lives only in the chibi-extensions repo.
        assert!(!PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("extensions/kiku").exists());
    }

    #[test]
    fn full_pack_supports_theme_license_animations_skins_and_round_trip() {
        // A full-featured pack made from the art of an included character.
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("full-pack");
        let art = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("characters/reizon/sprites");
        fs::create_dir_all(dir.join("sprites")).unwrap();
        fs::create_dir_all(dir.join("skins/casual")).unwrap();
        for e in fs::read_dir(&art).unwrap().flatten() {
            fs::copy(e.path(), dir.join("sprites").join(e.file_name())).unwrap();
        }
        for (from, to) in [("happy", "dance"), ("fall", "hard_land")] {
            fs::copy(art.join(format!("{from}.png")), dir.join(format!("sprites/{to}.png"))).unwrap();
        }
        fs::copy(art.join("wave.png"), dir.join("skins/casual/idle.png")).unwrap();
        let animated = ["idle", "wave", "walk", "run", "dance", "music_hype", "sleep"];
        let animations: String = animated
            .iter()
            .map(|n| format!("{n} = {{ frames = [\"sprites/{n}.png\", \"sprites/wink.png\"], fps = 4.0 }}\n"))
            .collect();
        fs::write(
            dir.join("character.toml"),
            format!(
                r##"name = "Full Pack"
author = "Test"
high_drop_threshold_px = 120.0
[animations]
{animations}
[[skins]]
id = "casual"
name = "Casual"
dir = "skins/casual"
[theme]
name = "Test Theme"
bg = "#123456"
[license]
id = "exclusive"
holder = "Holder"
allow_in_app = true
allow_other_apps = false
allow_derivatives = false
allow_redistribution = false
allow_commercial = false
[phrases]
hard_land = ["Ouch."]
"##
            ),
        )
        .unwrap();

        let entry = CharacterEntry {
            id: "full-pack".to_string(),
            name: "Full Pack".to_string(),
            dir: dir.clone(),
        };
        let mut ch = load_character(&entry).expect("full pack should load");
        assert_eq!(ch.manifest.name, "Full Pack");
        assert!(ch.manifest.supports_high_drop_reaction());
        assert!(!ch.manifest.high_drop_phrases().is_empty());

        let theme = ch.manifest.theme.as_ref().expect("[theme] should load");
        assert_eq!(theme.name, "Test Theme");
        let dark = crate::theme::ThemeId::Dark;
        assert_ne!(crate::theme::resolve_palette(dark, true, Some(theme)), dark.palette());
        assert_eq!(crate::theme::resolve_palette(dark, false, Some(theme)), dark.palette());

        let lic = ch.manifest.license.as_ref().expect("[license] should load");
        assert_eq!((lic.id.as_str(), lic.holder.as_str()), ("exclusive", "Holder"));
        assert!(lic.allow_in_app);
        assert!(!lic.allow_other_apps);
        assert!(!lic.allow_derivatives);
        assert!(!lic.allow_redistribution);
        assert!(!lic.allow_commercial);

        // Legacy manifests omitting [theme] and [license] must deserialize cleanly.
        let legacy: CharacterManifest =
            toml::from_str("name = \"Legacy\"\nauthor = \"Old\"\n").unwrap();
        assert!(legacy.theme.is_none());
        assert!(legacy.license.is_none());

        for &(key, stem) in SpriteKey::ALL {
            assert!(ch.has_sprite(key), "missing pose {stem}");
        }
        for name in animated {
            let key = SpriteKey::from_name(name).unwrap();
            assert_ne!(
                ch.frame_index(key, 0.0),
                ch.frame_index(key, 0.26),
                "animation {name} should advance frames"
            );
        }

        // A skin must override idle without flashing the base outfit's animation.
        assert_eq!(ch.available_skins().len(), 1);
        assert_eq!(ch.available_skins()[0].id, "casual");
        let idle = |ch: &LoadedCharacter, t: f32| {
            ch.with_sprite_frame(SpriteKey::Idle, t, 195, |pm| pm.data().to_vec())
        };
        let base_idle = idle(&ch, 0.0);
        assert!(ch.set_skin(Some("casual")));
        assert_ne!(base_idle, idle(&ch, 0.0), "the skin should change idle");
        assert_eq!(idle(&ch, 0.0), idle(&ch, 0.26), "the skin's static idle must not animate");
        assert!(ch.set_skin(None));
        assert_ne!(
            ch.frame_index(SpriteKey::Idle, 0.0),
            ch.frame_index(SpriteKey::Idle, 0.26),
            "restoring the base outfit should restore the idle animation"
        );

        // Exporting and importing as a .chibipack must keep everything.
        let pack_path = tmp.path().join("full-pack.chibipack");
        let exported = crate::chibipack::export_chibipack(&dir, &pack_path).expect("should export");
        assert_eq!(exported.id, "full-pack");
        let sprites = fs::read_dir(dir.join("sprites")).unwrap().count();
        assert_eq!(exported.sprite_count, sprites + 1);
        let installed = tmp.path().join("installed");
        fs::create_dir_all(&installed).unwrap();
        let imported =
            crate::chibipack::import_chibipack(&pack_path, &installed).expect("should import");
        assert_eq!(imported.id, "full-pack");
        assert!(installed.join("full-pack/skins/casual/idle.png").is_file());
    }
}
