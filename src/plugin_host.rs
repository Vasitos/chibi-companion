//! VS Code-inspired Microkernel Extension Host for Chibi Companion (`.chibiext`).
//!
//! Architecture:
//! - **Contribution Points** (`extension.toml`): commands, event rules, and metadata declared
//!   without executing arbitrary native code.
//! - **Activation Events**: plugins stay dormant (0 CPU) until a matching event fires
//!   (`on_startup`, `on_activity:*`, `on_pomodoro_finish`, `on_interval:<mins>`,
//!   `on_time:<HH:MM-HH:MM>`, `on_date:<MM-DD>`, `on_birthday`, `on_command:<id>`).
//! - **Capability Sandbox**: every emitted `PluginAction` is checked against the plugin's
//!   declared `capabilities` before the companion applies it.
//! - **Zero extra dependencies**: pure Rust, 100% cross-platform (Windows, Linux, macOS).

use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use rand::Rng;
use serde::{Deserialize, Serialize};
use zip::ZipArchive;

use crate::calendar::{local_now_and_offset, SimpleDate};
use crate::i18n::{tr, trf};
use crate::music::ActivityKind;
use crate::state::{CompanionState, ParticleKind, ToyKind};

pub const EXTENSION: &str = "chibiext";
const MAX_PLUGIN_ZIP_BYTES: u64 = 2 * 1024 * 1024;
/// How often `on_time` / `on_date` rules look at the clock.
const CLOCK_CHECK_SECS: f32 = 10.0;
/// Menu entries from all plugins together, so the context menu stays usable.
const MAX_MENU_COMMANDS: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginCapability {
    Bubbles,
    Poses,
    Particles,
    Sounds,
    Toys,
    Menu,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginCommandContribution {
    pub id: String,
    pub label: String,
}

impl Default for PluginCommandContribution {
    fn default() -> Self {
        Self {
            id: String::new(),
            label: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PluginContributions {
    pub commands: Vec<PluginCommandContribution>,
}

/// Declarative rule triggered by an activation event (zero unsafe code, 100% sandboxed).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginRule {
    /// Event trigger: `"on_startup"`, `"on_activity:gaming"`, `"on_activity:studying"`,
    /// `"on_activity:music"`, `"on_activity:watching"`, `"on_activity:chatting"`,
    /// `"on_pomodoro_finish"`, `"on_interval:30"`, `"on_command:my_cmd"`,
    /// `"on_time:06:00-11:59"` (once per window, local time, may cross midnight),
    /// `"on_date:12-25"` (once that day, every year), `"on_birthday"` (the
    /// date set in Chibi Studio). These three ignore `cooldown_secs`.
    pub on: String,
    /// Minimum seconds between two firings of this rule (prevents spam).
    pub cooldown_secs: f32,
    /// Optional pose name (`"wave"`, `"happy"`, `"dance"`, `"drinking"`, `"relax"`, `"jump"`, `"wink"`, `"snack"`, `"surprised"`, `"shy"`, `"pout"`, `"curious"`).
    pub pose: Option<String>,
    /// Optional pose duration in seconds.
    pub pose_secs: f32,
    /// Optional list of phrases (one picked at random).
    pub phrases: Vec<String>,
    /// Bubble display duration in seconds.
    pub bubble_secs: f32,
    /// Optional particle kind (`"heart"`, `"sparkle"`, `"music_note"`).
    pub particles: Option<String>,
    /// Number of particles to spawn (clamped 1..=10).
    pub particle_count: usize,
    /// Play a gentle ping sound when triggered.
    pub play_sound: bool,
    /// Optional toy to toss (`"ball"`, `"cookie"`, `"yarn"` or `"watering_can"`).
    pub spawn_toy: Option<String>,
}

impl Default for PluginRule {
    fn default() -> Self {
        Self {
            on: String::new(),
            cooldown_secs: 60.0,
            pose: None,
            pose_secs: 3.5,
            phrases: Vec::new(),
            bubble_secs: 4.5,
            particles: None,
            particle_count: 4,
            play_sound: false,
            spawn_toy: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub author: String,
    pub version: String,
    pub description: String,
    pub min_app_version: String,
    /// Optional downloadable game tab unlocked by this extension (`"chess"` or `"minesweeper"`).
    #[serde(default)]
    pub game_id: Option<String>,
    pub capabilities: Vec<PluginCapability>,
    pub activation_events: Vec<String>,
    pub contributes: PluginContributions,
    pub rules: Vec<PluginRule>,
}

impl Default for PluginManifest {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            author: "Community".to_string(),
            version: "1.0.0".to_string(),
            description: String::new(),
            min_app_version: "3.15.0".to_string(),
            game_id: None,
            capabilities: vec![PluginCapability::Bubbles],
            activation_events: Vec::new(),
            contributes: PluginContributions::default(),
            rules: Vec::new(),
        }
    }
}

impl PluginManifest {
    pub fn has_capability(&self, cap: PluginCapability) -> bool {
        self.capabilities.contains(&cap)
    }
}

/// Returns `true` iff a downloadable game `.chibiext` extension providing `game_id`
/// (e.g. `"chess"` or `"minesweeper"`) is installed in `dir` AND enabled in settings.
pub fn is_game_extension_enabled(dir: &Path, enabled_plugins: &[String], game_id: &str) -> bool {
    let target = game_id.trim();
    if target.is_empty() {
        return false;
    }
    discover_plugins(dir).into_iter().any(|p| {
        p.manifest
            .game_id
            .as_deref()
            .is_some_and(|g| g.eq_ignore_ascii_case(target))
            && enabled_plugins.iter().any(|id| id == &p.manifest.id)
    })
}

#[derive(Debug, Clone)]
pub struct InstalledPlugin {
    pub manifest: PluginManifest,
    pub dir: PathBuf,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PluginEvent {
    Startup,
    Tick {
        clock_dt: f32,
        suppress: bool,
        /// `(month, day)` from the user's settings.
        birthday: Option<(u32, u32)>,
    },
    ActivityChanged(ActivityKind),
    PomodoroFinished,
    Command(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum PluginAction {
    Say { text: String, secs: f32 },
    SetPose { state: CompanionState, secs: f32 },
    SpawnParticles { kind: ParticleKind, count: usize },
    PlaySound,
    SpawnToy(ToyKind),
}

/// Menu entry contributed by an enabled plugin (`[[contributes.commands]]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginMenuCommand {
    pub plugin_id: String,
    pub command_id: String,
    pub label: String,
}

/// Core Microkernel trait implemented by declarative `.chibiext` plugins (and future native/WASM hosts).
pub trait ChibiPlugin: Send {
    fn id(&self) -> &str;
    fn capabilities(&self) -> &[PluginCapability];
    fn commands(&self) -> &[PluginCommandContribution] {
        &[]
    }
    fn handle_event(&mut self, event: &PluginEvent) -> Vec<PluginAction>;
}

struct DeclarativePlugin {
    manifest: PluginManifest,
    cooldowns: Vec<f32>,
    interval_elapsed: Vec<f32>,
    /// Day (epoch days) of the last `on_time` / `on_date` firing of each rule.
    last_day: Vec<Option<i64>>,
    clock_check: f32,
}

impl DeclarativePlugin {
    fn new(manifest: PluginManifest) -> Self {
        let n = manifest.rules.len();
        Self {
            manifest,
            cooldowns: vec![0.0; n],
            interval_elapsed: vec![0.0; n],
            last_day: vec![None; n],
            clock_check: 0.0,
        }
    }

    /// Fires the `on_time` / `on_date` / `on_birthday` rules that are due and have not fired in this window yet.
    fn fire_scheduled(
        &mut self,
        today: SimpleDate,
        minute: u32,
        birthday: Option<(u32, u32)>,
    ) -> Vec<PluginAction> {
        let mut out = Vec::new();
        for (idx, rule) in self.manifest.rules.iter().enumerate() {
            let due = scheduled_day(&rule.on, today, minute, birthday);
            if due.is_some() && due != self.last_day[idx] {
                self.last_day[idx] = due;
                out.extend(self.emit_rule(rule));
            }
        }
        out
    }

    fn emit_rule(&self, rule: &PluginRule) -> Vec<PluginAction> {
        let mut actions = Vec::new();
        if let Some(ref pose) = rule.pose {
            if let Some(st) = parse_pose_state(pose) {
                actions.push(PluginAction::SetPose {
                    state: st,
                    secs: rule.pose_secs.clamp(1.0, 20.0),
                });
            }
        }
        if !rule.phrases.is_empty() {
            let idx = rand::thread_rng().gen_range(0..rule.phrases.len());
            let text = rule.phrases[idx].trim().to_string();
            if !text.is_empty() {
                actions.push(PluginAction::Say {
                    text,
                    secs: rule.bubble_secs.clamp(1.5, 12.0),
                });
            }
        }
        if let Some(ref pk) = rule.particles {
            if let Some(kind) = parse_particle_kind(pk) {
                actions.push(PluginAction::SpawnParticles {
                    kind,
                    count: rule.particle_count.clamp(1, 10),
                });
            }
        }
        if rule.play_sound {
            actions.push(PluginAction::PlaySound);
        }
        if let Some(ref toy) = rule.spawn_toy {
            let toy = toy.trim();
            if let Some(kind) = ToyKind::ALL
                .into_iter()
                .find(|k| k.id().eq_ignore_ascii_case(toy))
            {
                actions.push(PluginAction::SpawnToy(kind));
            }
        }
        actions
    }
}

impl ChibiPlugin for DeclarativePlugin {
    fn id(&self) -> &str {
        &self.manifest.id
    }

    fn capabilities(&self) -> &[PluginCapability] {
        &self.manifest.capabilities
    }

    fn commands(&self) -> &[PluginCommandContribution] {
        &self.manifest.contributes.commands
    }

    fn handle_event(&mut self, event: &PluginEvent) -> Vec<PluginAction> {
        let mut out = Vec::new();
        match event {
            PluginEvent::Tick {
                clock_dt,
                suppress,
                birthday,
            } => {
                for cd in &mut self.cooldowns {
                    *cd = (*cd - *clock_dt).max(0.0);
                }
                if *suppress || *clock_dt <= 0.0 {
                    return out;
                }
                for (idx, rule) in self.manifest.rules.iter().enumerate() {
                    if let Some(mins_str) = rule.on.strip_prefix("on_interval:") {
                        if let Ok(mins) = mins_str.trim().parse::<u32>() {
                            if mins > 0 {
                                self.interval_elapsed[idx] += *clock_dt;
                                let limit = (mins.clamp(1, 360) as f32) * 60.0;
                                if self.interval_elapsed[idx] >= limit && self.cooldowns[idx] <= 0.0
                                {
                                    self.interval_elapsed[idx] = 0.0;
                                    self.cooldowns[idx] = rule.cooldown_secs.max(5.0);
                                    out.extend(self.emit_rule(rule));
                                }
                            }
                        }
                    }
                }
                self.clock_check -= *clock_dt;
                if self.clock_check <= 0.0 {
                    self.clock_check = CLOCK_CHECK_SECS;
                    let (today, hour, min, _) = local_now_and_offset();
                    out.extend(self.fire_scheduled(today, hour * 60 + min, *birthday));
                }
            }
            _ => {
                let trigger_key = match event {
                    PluginEvent::Startup => "on_startup".to_string(),
                    PluginEvent::PomodoroFinished => "on_pomodoro_finish".to_string(),
                    PluginEvent::Command(cmd) => format!("on_command:{cmd}"),
                    PluginEvent::ActivityChanged(kind) => {
                        let name = match kind {
                            ActivityKind::Gaming => "gaming",
                            ActivityKind::Music => "music",
                            ActivityKind::Watching => "watching",
                            ActivityKind::Chatting => "chatting",
                            ActivityKind::Studying => "studying",
                            ActivityKind::None => "none",
                        };
                        format!("on_activity:{name}")
                    }
                    PluginEvent::Tick { .. } => unreachable!(),
                };
                for (idx, rule) in self.manifest.rules.iter().enumerate() {
                    let is_cmd = matches!(event, PluginEvent::Command(_));
                    if rule.on.eq_ignore_ascii_case(&trigger_key)
                        && (is_cmd || self.cooldowns[idx] <= 0.0)
                    {
                        self.cooldowns[idx] = rule.cooldown_secs.max(1.0);
                        out.extend(self.emit_rule(rule));
                    }
                }
            }
        }
        out
    }
}

/// Manages active plugins, routes events, and enforces capability permissions.
pub struct PluginHost {
    plugins: Vec<Box<dyn ChibiPlugin>>,
    menu_commands: Vec<PluginMenuCommand>,
    last_activity: ActivityKind,
    startup_pending: bool,
}

impl Default for PluginHost {
    fn default() -> Self {
        Self {
            plugins: Vec::new(),
            menu_commands: Vec::new(),
            last_activity: ActivityKind::None,
            startup_pending: true,
        }
    }
}

impl PluginHost {
    pub fn load_enabled(root: &Path, enabled_ids: &[String]) -> Self {
        let mut host = Self::default();
        host.reload(root, enabled_ids);
        host
    }

    pub fn reload(&mut self, root: &Path, enabled_ids: &[String]) {
        self.plugins.clear();
        self.menu_commands.clear();
        if enabled_ids.is_empty() {
            return;
        }
        let allowed: HashSet<&str> = enabled_ids.iter().map(String::as_str).collect();
        for inst in discover_plugins(root) {
            if allowed.contains(inst.manifest.id.as_str()) {
                self.plugins
                    .push(Box::new(DeclarativePlugin::new(inst.manifest)));
            }
        }
        self.menu_commands = self.collect_menu_commands();
    }

    fn collect_menu_commands(&self) -> Vec<PluginMenuCommand> {
        self.plugins
            .iter()
            .filter(|p| p.capabilities().contains(&PluginCapability::Menu))
            .flat_map(|p| p.commands().iter().map(move |c| (p.id(), c)))
            .filter(|(_, c)| !c.id.trim().is_empty() && !c.label.trim().is_empty())
            .take(MAX_MENU_COMMANDS)
            .map(|(plugin_id, c)| PluginMenuCommand {
                plugin_id: plugin_id.to_string(),
                command_id: c.id.trim().to_string(),
                label: c.label.trim().to_string(),
            })
            .collect()
    }

    pub fn menu_commands(&self) -> &[PluginMenuCommand] {
        &self.menu_commands
    }

    /// Runs a menu command in the plugin that contributed it, and only there.
    pub fn run_command(&mut self, command: &PluginMenuCommand) -> Vec<PluginAction> {
        let event = PluginEvent::Command(command.command_id.clone());
        self.dispatch_where(&event, |p| p.id() == command.plugin_id)
    }

    /// `on_startup` rules, once per app launch.
    pub fn startup(&mut self) -> Vec<PluginAction> {
        if !std::mem::take(&mut self.startup_pending) {
            return Vec::new();
        }
        self.dispatch(&PluginEvent::Startup)
    }

    pub fn active_count(&self) -> usize {
        self.plugins.len()
    }

    pub fn dispatch(&mut self, event: &PluginEvent) -> Vec<PluginAction> {
        self.dispatch_where(event, |_| true)
    }

    fn dispatch_where(
        &mut self,
        event: &PluginEvent,
        target: impl Fn(&dyn ChibiPlugin) -> bool,
    ) -> Vec<PluginAction> {
        let mut approved = Vec::new();
        for plugin in self.plugins.iter_mut().filter(|p| target(p.as_ref())) {
            let caps = plugin.capabilities().to_vec();
            for action in plugin.handle_event(event) {
                if action_allowed(&action, &caps) {
                    approved.push(action);
                }
            }
        }
        approved
    }

    pub fn observe_activity(&mut self, kind: ActivityKind) -> Vec<PluginAction> {
        if kind != self.last_activity {
            self.last_activity = kind;
            if kind != ActivityKind::None {
                return self.dispatch(&PluginEvent::ActivityChanged(kind));
            }
        }
        Vec::new()
    }
}

/// Day on which the current `on_time:HH:MM-HH:MM` window started, or today for a matching
/// `on_date:MM-DD` / `on_birthday`; `None` when the rule is not due now (or is not a scheduled rule).
fn scheduled_day(
    on: &str,
    today: SimpleDate,
    minute: u32,
    birthday: Option<(u32, u32)>,
) -> Option<i64> {
    let day = today.to_epoch_days();
    if on.trim() == "on_birthday" {
        let (m, d) = birthday?;
        // Feb 29 is celebrated on Feb 28 in common years
        let date = SimpleDate::from_ymd(today.year, m, d)
            .or_else(|| SimpleDate::from_ymd(today.year, 2, 28))?;
        return (date == today).then_some(day);
    }
    if let Some(date) = on.strip_prefix("on_date:") {
        let (m, d) = date.trim().split_once('-')?;
        return (m.parse() == Ok(today.month) && d.parse() == Ok(today.day)).then_some(day);
    }
    let (from, to) = on.strip_prefix("on_time:")?.split_once('-')?;
    let (from, to) = (parse_minute(from)?, parse_minute(to)?);
    if from <= to {
        (from..=to).contains(&minute).then_some(day)
    } else if minute >= from {
        Some(day)
    } else {
        // Past midnight: the window belongs to yesterday
        (minute <= to).then_some(day - 1)
    }
}

fn parse_minute(hhmm: &str) -> Option<u32> {
    let (h, m) = hhmm.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

fn action_allowed(action: &PluginAction, caps: &[PluginCapability]) -> bool {
    let required = match action {
        PluginAction::Say { .. } => PluginCapability::Bubbles,
        PluginAction::SetPose { .. } => PluginCapability::Poses,
        PluginAction::SpawnParticles { .. } => PluginCapability::Particles,
        PluginAction::PlaySound => PluginCapability::Sounds,
        PluginAction::SpawnToy(_) => PluginCapability::Toys,
    };
    caps.contains(&required)
}

fn parse_pose_state(pose: &str) -> Option<CompanionState> {
    match pose.trim().to_ascii_lowercase().as_str() {
        "wave" => Some(CompanionState::Wave),
        "happy" => Some(CompanionState::Happy),
        "jump" => Some(CompanionState::Jump),
        "wink" => Some(CompanionState::Wink),
        "dance" => Some(CompanionState::Dance),
        "drinking" => Some(CompanionState::Drinking),
        "snack" => Some(CompanionState::Snack),
        "relax" => Some(CompanionState::Relax),
        "surprised" => Some(CompanionState::Surprised),
        "shy" => Some(CompanionState::Shy),
        "pout" => Some(CompanionState::Pout),
        "curious" => Some(CompanionState::Curious),
        _ => None,
    }
}

fn parse_particle_kind(name: &str) -> Option<ParticleKind> {
    match name.trim().to_ascii_lowercase().as_str() {
        "heart" => Some(ParticleKind::Heart),
        "sparkle" => Some(ParticleKind::Sparkle),
        "music_note" => Some(ParticleKind::MusicNote),
        _ => None,
    }
}

pub fn plugins_dir() -> PathBuf {
    crate::config::data_dir().join("plugins")
}

pub fn discover_plugins(root: &Path) -> Vec<InstalledPlugin> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        if let Ok(raw) = fs::read_to_string(dir.join("extension.toml")) {
            if let Ok(mut manifest) = toml::from_str::<PluginManifest>(&raw) {
                if manifest.id.trim().is_empty() {
                    manifest.id = entry.file_name().to_string_lossy().to_string();
                }
                if manifest.name.trim().is_empty() {
                    manifest.name = manifest.id.clone();
                }
                out.push(InstalledPlugin { manifest, dir });
            }
        }
    }
    out.sort_by(|a, b| a.manifest.name.to_lowercase().cmp(&b.manifest.name.to_lowercase()));
    out
}

pub fn remove_plugin(root: &Path, id: &str) -> Result<(), String> {
    let clean = sanitize_id(id).ok_or_else(|| tr("ID de plugin no válido").to_string())?;
    let dir = root.join(clean);
    if dir.exists() {
        fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Imports a `.chibiext` ZIP archive (containing `extension.toml`) or plain `.toml` manifest.
pub fn import_plugin(src: &Path, root: &Path) -> Result<PluginManifest, String> {
    let ext = src
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let raw_str = if ext == "toml" {
        fs::read_to_string(src).map_err(|e| e.to_string())?
    } else {
        let file = fs::File::open(src).map_err(|e| e.to_string())?;
        let mut zip =
            ZipArchive::new(file).map_err(|e| trf("Archivo .chibiext no válido: {0}", &[&e]))?;
        let mut manifest_bytes = None;
        let mut total = 0u64;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
            if entry.is_dir() {
                continue;
            }
            let name = entry.name().replace('\\', "/");
            if name.contains("..") || name.starts_with('/') {
                return Err(tr("Ruta no permitida dentro del .chibiext").to_string());
            }
            let mut buf = Vec::new();
            entry
                .by_ref()
                .take(MAX_PLUGIN_ZIP_BYTES)
                .read_to_end(&mut buf)
                .map_err(|e| e.to_string())?;
            total += buf.len() as u64;
            if total > MAX_PLUGIN_ZIP_BYTES {
                return Err(tr("El plugin supera el tamaño máximo (2 MiB)").to_string());
            }
            if name == "extension.toml" {
                manifest_bytes = Some(buf);
            }
        }
        let bytes =
            manifest_bytes.ok_or_else(|| tr("Falta extension.toml en el archivo").to_string())?;
        String::from_utf8(bytes).map_err(|e| e.to_string())?
    };

    let mut manifest: PluginManifest =
        toml::from_str(&raw_str).map_err(|e| trf("extension.toml no válido: {0}", &[&e]))?;
    if manifest.id.trim().is_empty() {
        manifest.id = src
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("custom-plugin")
            .to_ascii_lowercase();
    }
    let clean = sanitize_id(&manifest.id).ok_or_else(|| tr("ID de plugin no válido").to_string())?;
    manifest.id = clean.clone();
    let dir = root.join(&clean);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let toml_text = toml::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
    fs::write(dir.join("extension.toml"), toml_text).map_err(|e| e.to_string())?;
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
    fn capability_sandbox_blocks_undeclared_actions() {
        let manifest = PluginManifest {
            id: "dev-cheer".into(),
            name: "Dev Cheer".into(),
            capabilities: vec![PluginCapability::Bubbles],
            rules: vec![PluginRule {
                on: "on_activity:studying".into(),
                cooldown_secs: 10.0,
                pose: Some("happy".into()),
                phrases: vec!["¡A compilar!".into()],
                play_sound: true,
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut host = PluginHost::default();
        host.plugins.push(Box::new(DeclarativePlugin::new(manifest)));

        let actions = host.observe_activity(ActivityKind::Studying);
        // Only Say is allowed because Poses and Sounds were NOT declared in capabilities
        assert_eq!(actions.len(), 1);
        assert!(matches!(actions[0], PluginAction::Say { .. }));
    }

    #[test]
    fn interval_rule_fires_and_respects_suppress() {
        let manifest = PluginManifest {
            id: "stretch-ext".into(),
            name: "Stretch".into(),
            capabilities: vec![PluginCapability::Bubbles, PluginCapability::Poses],
            rules: vec![PluginRule {
                on: "on_interval:1".into(),
                cooldown_secs: 30.0,
                pose: Some("jump".into()),
                phrases: vec!["¡Estira!".into()],
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut host = PluginHost::default();
        host.plugins.push(Box::new(DeclarativePlugin::new(manifest)));

        assert!(host
            .dispatch(&PluginEvent::Tick {
                clock_dt: 65.0,
                suppress: true,
                birthday: None,
            })
            .is_empty());
        let actions = host.dispatch(&PluginEvent::Tick {
            clock_dt: 65.0,
            suppress: false,
            birthday: None,
        });
        assert_eq!(actions.len(), 2);
    }

    #[test]
    fn scheduled_rules_fire_once_per_window_and_day() {
        let rule = |on: &str| PluginRule {
            on: on.into(),
            phrases: vec!["x".into()],
            ..Default::default()
        };
        let mut p = DeclarativePlugin::new(PluginManifest {
            rules: vec![
                rule("on_time:06:00-11:59"),
                rule("on_time:23:30-04:00"),
                rule("on_date:12-25"),
                rule("on_time:99:00-xx"),
                rule("on_birthday"),
            ],
            ..Default::default()
        });
        let day = |d| SimpleDate::from_ymd(2026, 12, d).unwrap();
        let mut fired = |d, h: u32, m: u32| p.fire_scheduled(day(d), h * 60 + m, Some((12, 27))).len();
        assert_eq!(fired(23, 5, 59), 0);
        assert_eq!(fired(23, 6, 0), 1);
        assert_eq!(fired(23, 11, 59), 0);
        assert_eq!(fired(23, 23, 40), 1);
        assert_eq!(fired(24, 1, 0), 0); // same night, after midnight
        assert_eq!(fired(24, 9, 0), 1);
        assert_eq!(fired(25, 1, 0), 2); // a new night + Christmas
        assert_eq!(fired(25, 15, 0), 0);
        assert_eq!(fired(27, 15, 0), 1);
        assert_eq!(fired(27, 16, 0), 0);

        let leap = Some((2, 29));
        let feb28 = |y| SimpleDate::from_ymd(y, 2, 28).unwrap();
        assert!(scheduled_day("on_birthday", feb28(2027), 0, leap).is_some());
        assert!(scheduled_day("on_birthday", feb28(2028), 0, leap).is_none());
        assert!(scheduled_day("on_birthday", feb28(2027), 0, None).is_none());
    }

    #[test]
    fn every_toy_can_be_tossed_by_a_plugin() {
        for (name, kind) in [
            ("ball", ToyKind::Ball),
            ("cookie", ToyKind::Cookie),
            ("yarn", ToyKind::Yarn),
            ("watering_can", ToyKind::WateringCan),
        ] {
            let rule = PluginRule {
                spawn_toy: Some(name.into()),
                ..Default::default()
            };
            let p = DeclarativePlugin::new(PluginManifest::default());
            assert_eq!(p.emit_rule(&rule), vec![PluginAction::SpawnToy(kind)]);
            assert_eq!(ToyKind::from_reaction(kind.reaction()), Some(kind));
        }
    }

    #[test]
    fn startup_fires_once_and_menu_commands_reach_only_their_plugin() {
        let plugin = |id: &str, caps: Vec<PluginCapability>| {
            Box::new(DeclarativePlugin::new(PluginManifest {
                id: id.into(),
                capabilities: caps,
                contributes: PluginContributions {
                    commands: vec![PluginCommandContribution {
                        id: "hi".into(),
                        label: format!("Hi {id}"),
                    }],
                },
                rules: ["on_startup", "on_command:hi"]
                    .map(|on| PluginRule {
                        on: on.into(),
                        phrases: vec![format!("{id} {on}")],
                        ..Default::default()
                    })
                    .into(),
                ..Default::default()
            })) as Box<dyn ChibiPlugin>
        };
        let mut host = PluginHost::default();
        host.plugins = vec![
            plugin("a", vec![PluginCapability::Bubbles, PluginCapability::Menu]),
            plugin("b", vec![PluginCapability::Bubbles, PluginCapability::Menu]),
            plugin("no-menu", vec![PluginCapability::Bubbles]),
        ];
        host.menu_commands = host.collect_menu_commands();

        assert_eq!(host.startup().len(), 3);
        assert!(host.startup().is_empty());

        let labels: Vec<_> = host.menu_commands().iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels, ["Hi a", "Hi b"]);
        let b = host.menu_commands()[1].clone();
        assert!(matches!(
            host.run_command(&b).as_slice(),
            [PluginAction::Say { text, .. }] if text == "b on_command:hi"
        ));
    }
}
