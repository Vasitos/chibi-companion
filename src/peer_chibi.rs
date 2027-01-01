//! Linked friend chibi companion model (`PeerChibiModel`) for Chibi Link.
//! Spawns a second live chibi on screen representing the connected peer using
//! the EXACT character and pose configured on their PC, with its own speech
//! bubbles, particles, name badge, top-pivot pendulum drag physics, and the same
//! gravity as our own chibi.

use rand::Rng;
use std::f32::consts::TAU;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::ball_game::{BallGame, Line};
use crate::character::{
    discover_characters, PlayPhrases, fallback_builtin_character, load_for_settings, resolve_characters_dir,
    CharacterEntry, LoadedCharacter, SpriteKey,
};
use crate::chibi_link::{activity_announcement_text, IncomingLinkEvent, PeerStatus};
use crate::config::{PerformanceConfig, Settings};
use crate::guest_characters::GuestCharacters;
use crate::i18n::{tr, trf};
use crate::mini_games::{Duel, GameKind, Schedule};
use crate::state::{CompanionModel, DesktopToy, Particle, ParticleKind, ToyKind, WorkArea};

/// Same pull as the companion's own `Fall` state.
const GRAVITY_PX_S2: f32 = 1650.0;
/// Shorter than a round between two players, so everyone gets to answer.
const GAME_LINE_SECS: f32 = 2.8;
/// Prefix used to distinguish local Multi-Chibi slots from online Chibi Link friends.
pub const LOCAL_COMPANION_PREFIX: &str = "local:";
const REMOTE_EXTRA_PREFIX: &str = "extra:";

fn is_network_player(sid: &str) -> bool {
    !is_local_companion_sid(sid) && !sid.starts_with(REMOTE_EXTRA_PREFIX)
}

fn remote_extra_sid(sid: &str, char_id: &str) -> String {
    format!("{REMOTE_EXTRA_PREFIX}{sid}:{char_id}")
}

pub fn is_local_companion_sid(sid: &str) -> bool {
    sid.starts_with(LOCAL_COMPANION_PREFIX)
}

pub fn local_companion_char_id(sid: &str) -> Option<&str> {
    sid.strip_prefix(LOCAL_COMPANION_PREFIX)
}

/// Canonical mapping from any Chibi Link `state_key` (including activity aliases like
/// `"watching"`, `"studying"`, `"peeking"`) to the corresponding [`SpriteKey`].
/// Shared by peer sprite rendering, preview requests, and sender-side preview streaming so
/// both PCs ALWAYS agree on action poses!
pub fn state_key_to_sprite_key(state_key: &str) -> Option<SpriteKey> {
    let clean = state_key.trim().to_ascii_lowercase();
    match clean.as_str() {
        "watching" | "popcorn" => Some(SpriteKey::Popcorn),
        "studying" | "study" => Some(SpriteKey::Study),
        "peeking" | "peek" => Some(SpriteKey::Peek),
        "music_hype" => Some(SpriteKey::MusicHype),
        "dance" => Some(SpriteKey::Dance),
        "climb" => Some(SpriteKey::Climb),
        "hard_land" => Some(SpriteKey::HardLand),
        "drag" => Some(SpriteKey::Drag),
        other => SpriteKey::from_name(other),
    }
}

/// Canonical wire stem for a [`SpriteKey`] (e.g. `SpriteKey::Popcorn` -> `"popcorn"`).
pub fn canonical_pose_name(key: SpriteKey) -> &'static str {
    SpriteKey::ALL
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, stem)| *stem)
        .unwrap_or("idle")
}

/// Merges online Chibi Link friends with local Multi-Chibi extra characters into one unified
/// lightweight slot list. Online friends keep real `PeerStatus`; local extras get synthetic
/// `"local:<char_id>"` slots so they work identically offline or online.
pub fn merge_local_and_online_peers(
    settings: &Settings,
    available: &[CharacterEntry],
    online: &[PeerStatus],
) -> Vec<PeerStatus> {
    let mut merged: Vec<PeerStatus> = online.to_vec();
    for peer in online {
        for char_id in &peer.extra_char_ids {
            merged.push(PeerStatus {
                sid: remote_extra_sid(&peer.sid, char_id),
                name: peer.name.clone(),
                activity_label: String::new(),
                char_id: char_id.clone(),
                state_key: "idle".to_string(),
                last_seen: peer.last_seen,
                extra_char_ids: Vec::new(),
                presence_ts: 0,
            });
        }
    }
    for extra_id in settings.effective_extra_characters() {
        let Some(entry) = available
            .iter()
            .find(|c| c.id.eq_ignore_ascii_case(&extra_id))
        else {
            continue;
        };
        merged.push(PeerStatus {
            sid: format!("{LOCAL_COMPANION_PREFIX}{}", entry.id),
            name: entry.name.clone(),
            activity_label: String::new(),
            char_id: entry.id.clone(),
            state_key: "idle".to_string(),
            last_seen: Some(Instant::now()),
            extra_char_ids: Vec::new(),
            presence_ts: 0,
        });
    }
    merged
}

/// Pill-sized version of the labels from `CompanionModel::current_link_activity_label`.
fn short_activity(label: &str) -> Option<String> {
    if let Some(game) = label.trim().strip_prefix("Jugando: ") {
        let g = game.trim();
        if !g.is_empty() {
            return Some(trf("Jugando: {0}", &[&g]));
        }
    }
    match label {
        "" | "Disponible" => None,
        "Escuchando música" => Some(tr("Música").to_string()),
        "Estudiando / Trabajando" | "Estudiando con cronómetro" => {
            Some(tr("Estudiando").to_string())
        }
        "En Pomodoro (No molestar)" => Some("Pomodoro".to_string()),
        "En descanso de Pomodoro" => Some(tr("Descanso").to_string()),
        "Con temporizador activo" => Some(tr("Temporizador").to_string()),
        "Tomando una siestita" => Some(tr("Siesta").to_string()),
        other => Some(tr(other).to_string()),
    }
}

/// One linked friend on screen. `V` is what the platform needs to show and drag them.
pub struct PeerSlot<V> {
    pub model: PeerChibiModel,
    /// Always the friend's own character, or the neutral built-in one while theirs is
    /// missing; never ours, which would make them look like us.
    pub character: Option<LoadedCharacter>,
    loaded_from: Option<PathBuf>,
    /// Character ID currently held strictly in RAM as a view-only private preview.
    ephemeral_char_id: Option<String>,
    pub view: V,
}

enum Game {
    Ball(BallGame),
    Duel(Duel),
}

/// Every linked friend on screen, each with their own chibi, name and messages.
pub struct PeerGroup<V> {
    pub slots: Vec<PeerSlot<V>>,
    game: Option<Game>,
    schedule: Schedule,
    /// Lines said in the current game.
    spoken: Vec<String>,
    guests: GuestCharacters,
    /// Tracks `(sid, char_id, pose_key)` last requested + attempt count so private previews
    /// retry gently without ever spamming relay quotas.
    requested_previews: std::collections::HashMap<(String, String, String), (Instant, u8)>,
    last_scan: Instant,
}

impl<V: Default> PeerGroup<V> {
    pub fn new() -> Self {
        Self {
            slots: Vec::new(),
            game: None,
            schedule: Schedule::default(),
            spoken: Vec::new(),
            guests: GuestCharacters::new(crate::process::runtime_dir().join(".link-guests")),
            requested_previews: std::collections::HashMap::new(),
            last_scan: Instant::now(),
        }
    }

    /// Adds, updates and removes chibis so that there is exactly one per online friend
    /// plus any local Multi-Chibi extra companions configured in Chibi Studio.
    pub fn sync(
        &mut self,
        connected: bool,
        peers: &[PeerStatus],
        size: i32,
        my_x: f32,
        my_win_w: i32,
        area: WorkArea,
    ) {
        let keep = |sid: &str| {
            if is_local_companion_sid(sid) {
                peers.iter().any(|p| p.sid == sid)
            } else {
                connected && peers.iter().any(|p| p.sid == sid && p.is_online())
            }
        };
        self.slots.retain(|s| keep(&s.model.sid));
        for peer in peers.iter().filter(|p| {
            is_local_companion_sid(&p.sid) || (connected && p.is_online())
        }) {
            let index = self.slots.iter().position(|s| s.model.sid == peer.sid);
            let index = index.unwrap_or_else(|| {
                let mut model = PeerChibiModel::new(size);
                model.place = (0..)
                    .find(|n| self.slots.iter().all(|s| s.model.place != *n))
                    .unwrap_or(0);
                self.slots.push(PeerSlot {
                    model,
                    character: None,
                    loaded_from: None,
                    ephemeral_char_id: None,
                    view: V::default(),
                });
                self.slots.len() - 1
            });
            let active = is_local_companion_sid(&peer.sid) || connected;
            self.slots[index]
                .model
                .sync_peer_status(active, peer, my_x, my_win_w, area);
        }
    }

    fn has_online_friends(&self) -> bool {
        self.slots.iter().any(|slot| is_network_player(&slot.model.sid))
    }

    pub fn get_mut(&mut self, sid: &str) -> Option<&mut PeerSlot<V>> {
        self.slots.iter_mut().find(|s| s.model.sid == sid)
    }

    /// A toy tossed by us (`thrower` is `None`) or by a friend. With friends around, a ball
    /// starts a game of catch.
    pub fn toss(
        &mut self,
        kind: ToyKind,
        thrower: Option<&str>,
        me: &mut CompanionModel,
        area: WorkArea,
    ) {
        let online = self.has_online_friends();
        let known = thrower.is_none_or(|sid| self.slots.iter().any(|s| {
            s.model.sid == sid && (!online || is_network_player(sid))
        }));
        let catch = kind == ToyKind::Ball
            && known
            && !self.slots.is_empty()
            && !me.closing
            && me.settings.toys_enabled;
        if thrower.is_none() && !catch {
            for slot in &mut self.slots {
                slot.model.react_to_toy(kind);
            }
        }
        if !catch {
            me.spawn_toy(kind, area);
        } else if let Some(Game::Ball(game)) = &mut self.game {
            game.extend();
        } else {
            let mut friends: Vec<_> = self.slots.iter_mut()
                .filter(|s| !online || is_network_player(&s.model.sid))
                .map(|s| &mut s.model).collect();
            me.play_pose = None;
            self.game = Some(Game::Ball(BallGame::start(thrower, me, &mut friends, area)));
        }
    }

    /// Starts, plays and ends the games between chibis. `my_sid` is our id in the group.
    pub fn tick_games(
        &mut self,
        dt: f32,
        me: &mut CompanionModel,
        phrases: &PlayPhrases,
        my_sid: &str,
        area: WorkArea,
    ) {
        if self.game.is_none() && !self.slots.is_empty() {
            self.plan_game(me, my_sid, area);
        }
        let online = self.has_online_friends();
        let mut friends: Vec<_> = self.slots.iter_mut()
            .filter(|s| !online || is_network_player(&s.model.sid))
            .map(|s| &mut s.model).collect();
        let (running, lines) = match &mut self.game {
            None => return,
            Some(Game::Ball(g)) => (g.tick(dt, me, &mut friends, area), std::mem::take(&mut g.lines)),
            Some(Game::Duel(g)) => (g.tick(dt, me, &mut friends, area), std::mem::take(&mut g.lines)),
        };
        if !running {
            self.game = None;
        }
        for (player, line) in lines {
            self.speak(player, line, me, phrases);
        }
        if !running {
            self.spoken.clear();
        }
    }

    fn plan_game(&mut self, me: &mut CompanionModel, my_sid: &str, area: WorkArea) {
        if !me.settings.chibi_link.mini_games
            || me.closing
            || me.should_dnd()
            || me.is_visually_hidden()
        {
            return;
        }
        let my_label = me.current_activity_label();
        let online = self.has_online_friends();
        let friends = self.slots.iter()
            .filter(|s| !online || is_network_player(&s.model.sid))
            .map(|s| &s.model);
        let group: Vec<_> = std::iter::once((my_sid, my_label))
            .chain(friends.map(|f| (f.sid.as_str(), f.activity_label.as_str())))
            .collect();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        let Some(mut plan) = self.schedule.next(now, &group) else {
            return;
        };
        // A chibi told to stay in place does not run around.
        if plan.kind == GameKind::Tag && !me.settings.effective_auto_move() {
            plan.kind = GameKind::RockPaperScissors;
        }
        if plan.kind == GameKind::Ball {
            let thrower = (plan.players[0] != my_sid).then_some(plan.players[0].as_str());
            self.toss(ToyKind::Ball, thrower, me, area);
        } else {
            self.game = Some(Game::Duel(Duel::new(&plan, my_sid)));
        }
    }

    /// Small talk never covers a chat message or a reminder, only what was said in this game.
    fn speak(
        &mut self,
        player: Option<String>,
        line: Line,
        me: &mut CompanionModel,
        phrases: &PlayPhrases,
    ) {
        if !me.settings.show_bubbles {
            return;
        }
        let spoken = &self.spoken;
        let free = |text: &String, timer: f32| timer <= 0.0 || spoken.contains(text);
        let text = match player {
            None if free(&me.bubble_text, me.bubble_timer) => {
                let Some(text) = line.text(phrases) else {
                    return;
                };
                me.say(std::slice::from_ref(&text), GAME_LINE_SECS);
                text
            }
            None => return,
            Some(sid) => {
                let Some(slot) = self.slots.iter_mut().find(|s| s.model.sid == sid) else {
                    return;
                };
                let own = slot.character.as_ref().map(|c| &c.manifest.phrases.play);
                let Some(text) = own.and_then(|p| line.text(p)) else {
                    return;
                };
                if !free(&slot.model.bubble_text, slot.model.bubble_timer) {
                    return;
                }
                slot.model.bubble_text.clone_from(&text);
                slot.model.bubble_timer = GAME_LINE_SECS;
                text
            }
        };
        self.spoken.push(text);
    }

    /// Loads each friend's character: the installed one, or a copy borrowed from the
    /// extension store that is deleted when they leave or once the user installs it.
    pub fn load_characters(
        &mut self,
        available: &mut Vec<CharacterEntry>,
        settings: &Settings,
    ) {
        // Disk is only read while something is borrowed.
        if self.guests.ids().next().is_some() && self.last_scan.elapsed() >= Duration::from_secs(3)
        {
            self.last_scan = Instant::now();
            let dir = resolve_characters_dir();
            if self.guests.ids().any(|id| dir.join(id).is_dir()) {
                *available = discover_characters(&dir);
            }
        }
        let mut borrowed = Vec::new();
        for slot in &mut self.slots {
            let id = &slot.model.char_id;
            let target = id.to_lowercase();
            let installed = available
                .iter()
                .find(|c| c.id.to_lowercase() == target || c.name.to_lowercase() == target);
            let entry = if installed.is_some() || id.is_empty() {
                installed
            } else {
                borrowed.push(id.clone());
                self.guests.get(id, &settings.extension_repos)
            };
            let dir = entry.map(|e| e.dir.as_path());
            // Keep an already-received in-RAM private preview intact as long as the friend
            // is still using that same private character and it hasn't been installed locally.
            if dir.is_none()
                && slot
                    .ephemeral_char_id
                    .as_deref()
                    .is_some_and(|eid| !id.is_empty() && eid.eq_ignore_ascii_case(id))
            {
                continue;
            }
            if slot.character.is_none() || slot.loaded_from.as_deref() != dir {
                slot.loaded_from = dir.map(Path::to_path_buf);
                slot.ephemeral_char_id = None;
                slot.character = Some(
                    entry
                        .and_then(|e| load_for_settings(e, settings))
                        .unwrap_or_else(fallback_builtin_character),
                );
            }
        }
        self.guests.keep_only(&borrowed);
        self.requested_previews
            .retain(|(sid, _, _), _| self.slots.iter().any(|s| s.model.sid == *sid));
    }

    /// Returns at most ONE `(char_id, pose_key)` preview request per call for online friends
    /// using a private character that is neither installed locally nor present in the extension
    /// store. Retries gently (every 90s, max 2 attempts per pose) to avoid burning relay quotas.
    pub fn collect_preview_requests(
        &mut self,
        available: &[CharacterEntry],
    ) -> Vec<(String, String)> {
        const RETRY_INTERVAL: Duration = Duration::from_secs(90);
        const MAX_PREVIEW_ATTEMPTS: u8 = 2;
        let mut reqs = Vec::new();
        for slot in &self.slots {
            if is_local_companion_sid(&slot.model.sid) {
                continue;
            }
            let cid = slot.model.char_id.trim();
            if cid.is_empty() {
                continue;
            }
            let lower = cid.to_lowercase();
            let installed = available
                .iter()
                .any(|c| c.id.to_lowercase() == lower || c.name.to_lowercase() == lower);
            if installed || !self.guests.is_unavailable(cid) {
                continue;
            }
            let has_pose = |k: SpriteKey| {
                slot.ephemeral_char_id
                    .as_deref()
                    .is_some_and(|eid| eid.eq_ignore_ascii_case(cid))
                    && slot
                        .character
                        .as_ref()
                        .is_some_and(|ch| ch.has_ephemeral_pose(k))
            };
            // Always request `idle` first so the friend's private chibi appears immediately.
            if !has_pose(SpriteKey::Idle) {
                let idle_k = (slot.model.sid.clone(), lower.clone(), "idle".to_string());
                let (due, next_count) = match self.requested_previews.get(&idle_k) {
                    Some((t, count)) => {
                        (*count < MAX_PREVIEW_ATTEMPTS && t.elapsed() >= RETRY_INTERVAL, count + 1)
                    }
                    None => (true, 1),
                };
                if due {
                    self.requested_previews
                        .insert(idle_k, (Instant::now(), next_count));
                    reqs.push((cid.to_string(), "idle".to_string()));
                    return reqs;
                }
            }
            let pose = slot.model.state_key.trim().to_lowercase();
            if !pose.is_empty() && pose != "idle" {
                if let Some(key) = state_key_to_sprite_key(&pose) {
                    if !has_pose(key) {
                        let canon = canonical_pose_name(key).to_string();
                        let pose_k = (slot.model.sid.clone(), lower, canon.clone());
                        let (due, next_count) = match self.requested_previews.get(&pose_k) {
                            Some((t, count)) => (
                                *count < MAX_PREVIEW_ATTEMPTS && t.elapsed() >= RETRY_INTERVAL,
                                count + 1,
                            ),
                            None => (true, 1),
                        };
                        if due {
                            self.requested_previews
                                .insert(pose_k, (Instant::now(), next_count));
                            reqs.push((cid.to_string(), canon));
                            return reqs;
                        }
                    }
                }
            }
        }
        reqs
    }

    /// Applies a decrypted E2EE private sprite strictly in RAM for view-only display.
    /// Never writes anything to disk or registers the character in `available`.
    pub fn apply_ephemeral_preview(
        &mut self,
        sender_sid: &str,
        char_id: &str,
        pose_key: &str,
        png_bytes: &[u8],
        settings: &Settings,
    ) {
        let Some(key) = state_key_to_sprite_key(pose_key) else {
            return;
        };
        let extra_sid = remote_extra_sid(sender_sid, char_id);
        let Some(slot) = self.slots.iter_mut().find(|s| {
            s.model.char_id.eq_ignore_ascii_case(char_id)
                && (s.model.sid == sender_sid || s.model.sid == extra_sid)
        }) else {
            return;
        };
        if !slot.model.char_id.eq_ignore_ascii_case(char_id) {
            return;
        }
        let max_px = settings.performance.sprite_px_cap().min(288);
        let matches_ephemeral = slot
            .ephemeral_char_id
            .as_deref()
            .is_some_and(|eid| eid.eq_ignore_ascii_case(char_id));
        if matches_ephemeral {
            if let Some(ch) = &slot.character {
                ch.upsert_ephemeral_pose_bytes(key, png_bytes, max_px);
                return;
            }
        }
        if let Some(ch) = LoadedCharacter::from_ephemeral_ram(
            char_id.to_string(),
            slot.model.name.clone(),
            png_bytes,
            max_px,
        ) {
            if key != SpriteKey::Idle {
                ch.upsert_ephemeral_pose_bytes(key, png_bytes, max_px);
            }
            slot.loaded_from = None;
            slot.ephemeral_char_id = Some(char_id.to_string());
            slot.character = Some(ch);
        }
    }

    /// Frame interval for all chibis: ours, or faster while any friend is moving.
    pub fn frame_interval_ms(&self, companion: &CompanionModel) -> u32 {
        self.slots
            .iter()
            .map(|s| s.model.frame_interval_ms(companion))
            .min()
            .unwrap_or_else(|| companion.recommended_frame_interval_ms())
    }
}

pub struct PeerChibiModel {
    /// Position beside our chibi: 0 is the nearest left, 1 the nearest right, and so on.
    pub place: usize,
    pub visible: bool,
    pub initialized_pos: bool,
    pub size: i32,
    pub pad_x: i32,
    pub pad_top: i32,
    pub pad_bottom: i32,

    pub sid: String,
    pub name: String,
    pub char_id: String,
    pub state_key: String,
    pub activity_label: String,

    pub pos_x: f32,
    pub pos_y: f32,
    pub visual_opacity: f32,
    pub slide_offset_y: f32,

    pub anim_time: f32,
    pub is_blinking: bool,
    pub blink_timer: f32,
    pub next_blink_in: f32,
    pub wave_boost_timer: f32,

    pub hop_offset_y: f32,
    pub tilt_deg: f32,
    pub squash_x: f32,
    pub squash_y: f32,
    pub target_squash_x: f32,
    pub target_squash_y: f32,

    pub falling: bool,
    pub vel_x: f32,
    pub vel_y: f32,

    pub dragging: bool,
    pub prev_drag_pos_x: f32,
    pub drag_vel_x: f32,
    pub pendulum_angle: f32,
    pub pendulum_vel: f32,

    pub bubble_text: String,
    pub bubble_timer: f32,
    pub link_chat: crate::chibi_link::ChatBubbles,
    pub particles: Vec<Particle>,
    pub particle_spawn_timer: f32,

    /// Set by the games linked chibis play.
    pub ball: Option<DesktopToy>,
    pub play_pose: Option<(SpriteKey, bool)>,
    /// Autonomous pose timer used only by local Multi-Chibi extra companions.
    local_pose_timer: f32,
}

impl PeerChibiModel {
    pub fn new(size: i32) -> Self {
        Self {
            place: 0,
            visible: false,
            initialized_pos: false,
            size,
            pad_x: 76,
            pad_top: 112,    // Matches CompanionModel so nameplate + bubbles sit above head cleanly
            pad_bottom: 16,  // Matches CompanionModel so EVERY chibi stands flush on the same floor line!
            sid: String::new(),
            name: String::new(),
            char_id: String::new(),
            state_key: "idle".to_string(),
            activity_label: "Disponible".to_string(),
            pos_x: 0.0,
            pos_y: 0.0,
            visual_opacity: 0.0,
            slide_offset_y: 36.0,
            anim_time: 0.0,
            is_blinking: false,
            blink_timer: 0.0,
            next_blink_in: 3.4,
            wave_boost_timer: 0.0,
            hop_offset_y: 0.0,
            tilt_deg: 0.0,
            squash_x: 1.0,
            squash_y: 1.0,
            target_squash_x: 1.0,
            target_squash_y: 1.0,
            falling: false,
            vel_x: 0.0,
            vel_y: 0.0,
            dragging: false,
            prev_drag_pos_x: 0.0,
            drag_vel_x: 0.0,
            pendulum_angle: 0.0,
            pendulum_vel: 0.0,
            bubble_text: String::new(),
            bubble_timer: 0.0,
            link_chat: Default::default(),
            particles: Vec::new(),
            particle_spawn_timer: 0.0,
            ball: None,
            play_pose: None,
            local_pose_timer: 8.0,
        }
    }

    pub fn window_width(&self) -> i32 {
        self.size + self.pad_x * 2
    }

    pub fn window_height(&self) -> i32 {
        self.size + self.pad_top + self.pad_bottom
    }

    pub fn floor_y(&self, area: WorkArea) -> f32 {
        (area.bottom - self.window_height() + self.pad_bottom + 6) as f32
    }

    /// Max depth (1/3 of chibi height) a peer/extra chibi can be dragged below the floor.
    pub fn hide_depth_px(&self) -> f32 {
        (self.size as f32 / 3.0).round().max(32.0)
    }

    /// Updates dragged coordinates while preventing the peer chibi from getting buried off-screen.
    pub fn set_drag_position(&mut self, x: f32, y: f32, area: WorkArea) {
        let (min_x, max_x) = self.x_bounds(area);
        let min_y = (area.top - self.pad_top) as f32;
        let max_y = self.floor_y(area) + self.hide_depth_px() + 14.0;
        self.pos_x = x.clamp(min_x, max_x);
        self.pos_y = y.clamp(min_y, max_y.max(min_y));
    }

    pub fn set_size(&mut self, new_size: i32, area: WorkArea) {
        if self.size == new_size {
            return;
        }
        let old_cx = self.pos_x + self.window_width() as f32 * 0.5;
        let old_bottom = self.pos_y + self.window_height() as f32;
        self.size = new_size;
        self.pos_x = old_cx - self.window_width() as f32 * 0.5;
        self.pos_y = old_bottom - self.window_height() as f32;
        self.clamp_to_area(area);
    }

    pub fn place_beside(&mut self, my_x: f32, my_win_w: i32, area: WorkArea) {
        self.place_beside_slot(self.place, my_x, my_win_w, area);
    }

    /// Places a group member in slot `0..4`, alternating left and right of the main chibi.
    pub fn place_beside_slot(&mut self, slot: usize, my_x: f32, my_win_w: i32, area: WorkArea) {
        let gap = (self.size as f32 * 0.92).max(140.0);
        self.pos_x = self.x_beside(slot, gap, my_x, my_win_w, area);
        self.pos_y = self.floor_y(area);
        self.stop_falling();
        self.clamp_to_area(area);
        self.initialized_pos = true;
    }

    /// Runs to a place next to `me` with room to throw a ball. `true` once there.
    pub fn run_to_play_spot(&mut self, dt: f32, me: &CompanionModel, area: WorkArea) -> bool {
        if self.dragging || self.falling {
            return false;
        }
        let gap = self.size as f32 * 1.4;
        let (min_x, max_x) = self.x_bounds(area);
        let target = self
            .x_beside(self.place, gap, me.pos_x, me.window_width(), area)
            .clamp(min_x, max_x);
        let step = self.size as f32 * 2.4 * dt;
        let dx = target - self.pos_x;
        self.pos_x += dx.clamp(-step, step);
        if !me.settings.gravity {
            let dy = me.pos_y + me.pad_top as f32 - self.pad_top as f32 - self.pos_y;
            self.pos_y += dy.clamp(-step, step);
        }
        self.play_pose = Some(if dx.abs() > step {
            (SpriteKey::Run, dx < 0.0)
        } else if self.is_blinking {
            (SpriteKey::Blink, false)
        } else {
            (SpriteKey::Idle, false)
        });
        dx.abs() <= step
    }

    fn x_beside(&self, slot: usize, gap: f32, my_x: f32, my_win_w: i32, area: WorkArea) -> f32 {
        let my_cx = my_x + my_win_w as f32 * 0.5;
        let half_w = self.window_width() as f32 * 0.5;
        let min_cx = (area.left - self.pad_x + 8) as f32 + half_w;
        let max_cx = (area.right + self.pad_x - 8) as f32 - half_w;
        // Near a screen edge only one side has room, so count just the spots that fit.
        let offsets = (1..=8).map(|i| gap * i as f32)
            .chain([2, 4, 8].into_iter().flat_map(|divisor| {
                (1..8 * divisor).step_by(2).map(move |i| gap * i as f32 / divisor as f32)
            }));
        let target_cx = offsets.flat_map(|offset| [my_cx - offset, my_cx + offset])
            .filter(|cx| (min_cx..=max_cx).contains(cx))
            .nth(slot)
            .unwrap_or(my_cx - gap);
        target_cx - half_w
    }

    fn x_bounds(&self, area: WorkArea) -> (f32, f32) {
        let min_x = (area.left - self.pad_x + 8) as f32;
        let max_x = (area.right - self.window_width() + self.pad_x - 8) as f32;
        (min_x, max_x.max(min_x))
    }

    pub fn clamp_to_area(&mut self, area: WorkArea) {
        let (min_x, max_x) = self.x_bounds(area);
        self.pos_x = self.pos_x.clamp(min_x, max_x);
        if !self.dragging {
            let max_y = self.floor_y(area) + self.hide_depth_px();
            if self.pos_y > max_y {
                self.pos_y = max_y;
            }
        }
    }

    fn stop_falling(&mut self) {
        self.falling = false;
        self.vel_x = 0.0;
        self.vel_y = 0.0;
    }

    /// Text of the pill above the head: `Lenis · Jugando: Mewgenics`, or just `Lenis` when idle.
    pub fn nameplate(&self) -> String {
        match short_activity(&self.activity_label) {
            Some(activity) => format!("{} · {activity}", self.name),
            None => self.name.clone(),
        }
    }

    /// Structured 1-line or 2-line nameplate so long game names or song+artist titles never
    /// stretch into one giant truncated pill:
    /// - `("UeboRight · Jugando:", Some("The Binding of Isaac: Repentance"))`
    /// - `("UeboRight · Escuchando:", Some("Blinding Lights de The Weeknd"))`
    pub fn nameplate_lines(&self) -> (String, Option<String>) {
        let trimmed = self.activity_label.trim();
        if let Some(game) = trimmed
            .strip_prefix("Jugando: ")
            .or_else(|| trimmed.strip_prefix("Playing: "))
        {
            let detail = game.trim();
            if !detail.is_empty() {
                return (
                    format!("{} · {}:", self.name, tr("Jugando")),
                    Some(detail.to_string()),
                );
            }
        }
        if let Some(song) = trimmed
            .strip_prefix("Escuchando: ")
            .or_else(|| trimmed.strip_prefix("Listening: "))
        {
            let detail = song.trim();
            if !detail.is_empty() {
                return (
                    format!("{} · {}:", self.name, tr("Escuchando")),
                    Some(detail.to_string()),
                );
            }
        }
        (self.nameplate(), None)
    }

    /// Frame interval for both chibis: the companion's own adaptive one, raised to the
    /// active rate while this one is being dragged, falling or bouncing.
    pub fn frame_interval_ms(&self, companion: &CompanionModel) -> u32 {
        let base = companion.recommended_frame_interval_ms();
        let moving = self.visible
            && (self.dragging
                || self.play_pose.is_some()
                || self.falling
                || self.slide_offset_y.abs() > 0.2
                || (self.squash_x - self.target_squash_x).abs() > 0.005
                || (self.squash_y - self.target_squash_y).abs() > 0.005);
        if moving {
            base.min(PerformanceConfig::frame_ms(
                companion.settings.performance.active_fps,
            ))
        } else {
            base
        }
    }

    pub fn hide(&mut self) {
        self.visible = false;
        self.initialized_pos = false;
        self.visual_opacity = 0.0;
        self.bubble_timer = 0.0;
        self.particles.clear();
        self.dragging = false;
        self.stop_falling();
    }

    pub fn sync_peer_status(
        &mut self,
        link_connected: bool,
        peer: &PeerStatus,
        my_x: f32,
        my_win_w: i32,
        area: WorkArea,
    ) {
        if !link_connected || !peer.is_online() {
            if self.visible {
                self.hide();
            }
            return;
        }

        let is_local = is_local_companion_sid(&peer.sid);
        let just_appeared = !self.visible;
        self.visible = true;
        if !peer.sid.is_empty() {
            self.sid = peer.sid.clone();
        }
        if !peer.name.is_empty() {
            self.name = peer.name.clone();
        }
        if !peer.char_id.is_empty() {
            self.char_id = peer.char_id.clone();
        }
        if is_local {
            self.activity_label.clear();
            if just_appeared {
                self.state_key = "idle".to_string();
                self.local_pose_timer = rand::thread_rng().gen_range(9.0..18.0);
            }
        } else {
            if !peer.state_key.is_empty() {
                self.state_key = peer.state_key.clone();
            }
            if !peer.activity_label.is_empty() {
                self.activity_label = peer.activity_label.clone();
            }
        }

        if just_appeared {
            self.place_beside(my_x, my_win_w, area);
            self.visual_opacity = 0.0;
            self.slide_offset_y = 38.0;
            self.wave_boost_timer = 2.6;
            self.squash_x = 0.90;
            self.squash_y = 1.12;
            self.spawn_burst(ParticleKind::Sparkle, 5);
        }
    }

    pub fn on_incoming_event(
        &mut self,
        ev: &IncomingLinkEvent,
        show_presence_bubble: bool,
        chat_time: f32,
    ) {
        if !ev.from.is_empty() {
            self.name = ev.from.clone();
        }
        if !ev.char_id.is_empty() {
            self.char_id = ev.char_id.clone();
        }
        if !ev.state_key.is_empty() {
            self.state_key = ev.state_key.clone();
        }
        if !ev.activity_label.is_empty() {
            self.activity_label = ev.activity_label.clone();
        }

        if ev.is_chat_message {
            self.link_chat.push(&ev.text, chat_time);
            self.wave_boost_timer = 2.8;
            self.squash_x = 0.88;
            self.squash_y = 1.15;
            self.spawn_burst(ParticleKind::Heart, 6);
        } else if !ev.reaction.is_empty() {
            let (msg, kind) = match ev.reaction.as_str() {
                "heart" => (trf("{0} envió un corazón ❤️", &[&self.name]), ParticleKind::Heart),
                "cheer" => (trf("{0} te manda ánimos ✨", &[&self.name]), ParticleKind::Sparkle),
                "toy_ball" => (
                    trf("¡{0} lanzó la pelotita!", &[&self.name]),
                    ParticleKind::Sparkle,
                ),
                "toy_cookie" => (
                    trf("¡{0} compartió galletas!", &[&self.name]),
                    ParticleKind::Heart,
                ),
                "toy_yarn" => (
                    trf("¡{0} lanzó un ovillo!", &[&self.name]),
                    ParticleKind::Heart,
                ),
                "toy_watering_can" => (
                    trf("¡{0} trajo la regadera!", &[&self.name]),
                    ParticleKind::Sparkle,
                ),
                _ => (trf("{0} te saluda 👋", &[&self.name]), ParticleKind::Sparkle),
            };
            self.bubble_text = msg;
            self.bubble_timer = 5.5;
            self.wave_boost_timer = 3.0;
            self.squash_x = 0.88;
            self.squash_y = 1.15;
            self.spawn_burst(kind, 7);
        } else if show_presence_bubble && !ev.activity_label.is_empty() {
            self.bubble_text = activity_announcement_text(&self.name, &ev.activity_label)
                .unwrap_or_else(|| tr(&ev.activity_label).to_string());
            self.bubble_timer = 5.0;
            self.squash_x = 0.92;
            self.squash_y = 1.10;
            self.spawn_burst(ParticleKind::Sparkle, 4);
        }
    }

    pub fn on_click(&mut self) {
        self.wave_boost_timer = 2.4;
        self.squash_x = 0.90;
        self.squash_y = 1.12;
        if is_local_companion_sid(&self.sid) {
            self.bubble_text = format!("{} ✨", self.name);
        } else {
            self.bubble_text = format!("{} • {}", self.name, tr(&self.activity_label));
        }
        self.bubble_timer = 4.5;
        self.spawn_burst(ParticleKind::Heart, 4);
    }

    pub fn on_drag_start(&mut self) {
        self.dragging = true;
        self.stop_falling();
        self.prev_drag_pos_x = self.pos_x;
        self.drag_vel_x = 0.0;
        self.pendulum_angle = 0.0;
        self.pendulum_vel = 0.0;
    }

    pub fn on_drag_release(&mut self, area: WorkArea, gravity: bool) {
        let carry_vx = (self.drag_vel_x * 0.42).clamp(-860.0, 860.0);
        self.dragging = false;
        self.drag_vel_x = 0.0;
        self.pendulum_angle = 0.0;
        self.pendulum_vel = 0.0;
        self.clamp_to_area(area);

        let floor = self.floor_y(area);
        let max_hide_y = floor + self.hide_depth_px();
        let above_floor = self.pos_y < floor - 4.0;
        if gravity && (above_floor || carry_vx.abs() > 320.0) {
            self.falling = true;
            self.vel_x = carry_vx;
            // Small toss arc if flung sideways along the floor
            self.vel_y = if above_floor { 0.0 } else { -220.0 };
        } else {
            if gravity {
                self.pos_y = floor;
            } else {
                self.pos_y = self.pos_y.min(max_hide_y);
            }
            self.tilt_deg = 0.0;
            self.squash_x = 1.14;
            self.squash_y = 0.86;
        }
    }

    /// Falls to the floor whenever something left the chibi above it: a drag, a new
    /// size, a changed work area, or gravity being switched on.
    fn tick_gravity(&mut self, dt: f32, area: WorkArea, gravity: bool) {
        if self.dragging {
            return;
        }
        if !gravity {
            self.stop_falling();
            return;
        }
        let floor = self.floor_y(area);
        if !self.falling {
            if self.pos_y >= floor {
                self.pos_y = floor;
                return;
            }
            self.falling = true;
        }

        self.vel_y += GRAVITY_PX_S2 * dt;
        self.pos_y += self.vel_y * dt;
        self.pos_x += self.vel_x * dt;
        self.vel_x *= (-1.8 * dt).exp();

        let (min_x, max_x) = self.x_bounds(area);
        if self.pos_x < min_x || self.pos_x > max_x {
            // Soft elastic bounce off the screen edges
            self.vel_x *= -0.55;
            self.pos_x = self.pos_x.clamp(min_x, max_x);
            self.squash_x = 0.86;
            self.squash_y = 1.14;
        }

        if self.pos_y >= floor {
            self.pos_y = floor;
            self.stop_falling();
            self.squash_x = 1.22;
            self.squash_y = 0.78;
            self.spawn_burst(ParticleKind::Sparkle, 3);
        }
    }

    pub fn tick(&mut self, dt: f32, area: WorkArea, gravity: bool) {
        if !self.visible {
            return;
        }
        let clock_dt = dt.clamp(0.0, 1.0);
        let dt = dt.clamp(0.0, 0.05);
        self.anim_time += dt;
        self.bubble_timer = (self.bubble_timer - clock_dt).max(0.0);
        self.link_chat.tick(clock_dt);
        self.wave_boost_timer = (self.wave_boost_timer - clock_dt).max(0.0);

        // Smooth fade-in and rise
        let fade_k = 1.0 - (-7.5 * dt).exp();
        self.visual_opacity += (1.0 - self.visual_opacity) * fade_k;
        self.slide_offset_y += (0.0 - self.slide_offset_y) * fade_k;

        let k_sq = 1.0 - (-12.0 * dt).exp();
        self.squash_x += (self.target_squash_x - self.squash_x) * k_sq;
        self.squash_y += (self.target_squash_y - self.squash_y) * k_sq;

        self.tick_gravity(dt, area, gravity);
        if !self.dragging {
            let (min_x, max_x) = self.x_bounds(area);
            self.pos_x = self.pos_x.clamp(min_x, max_x);
        }

        // Natural blink when idle
        if self.state_key == "idle" && !self.dragging && self.wave_boost_timer <= 0.0 {
            self.blink_timer += dt;
            if !self.is_blinking && self.blink_timer >= self.next_blink_in {
                self.is_blinking = true;
                self.blink_timer = 0.0;
            } else if self.is_blinking && self.blink_timer >= 0.14 {
                self.is_blinking = false;
                self.blink_timer = 0.0;
                self.next_blink_in = rand::thread_rng().gen_range(2.8..5.6);
            }
        } else {
            self.is_blinking = false;
        }

        // Autonomous gentle pose variety for local Multi-Chibi extra companions.
        if is_local_companion_sid(&self.sid)
            && !self.dragging
            && !self.falling
            && self.play_pose.is_none()
        {
            self.local_pose_timer -= dt;
            if self.local_pose_timer <= 0.0 {
                const LOCAL_POSES: &[&str] = &[
                    "idle",
                    "sitting_idle",
                    "happy",
                    "wave",
                    "wink",
                    "relax",
                    "drinking",
                    "snack",
                    "curious",
                    "sleep",
                ];
                let mut rng = rand::thread_rng();
                let next = LOCAL_POSES[rng.gen_range(0..LOCAL_POSES.len())];
                self.state_key = next.to_string();
                self.local_pose_timer = rng.gen_range(14.0..32.0);
                self.squash_x = 0.94;
                self.squash_y = 1.06;
            }
        }

        if self.dragging {
            let safe_dt = dt.max(0.001);
            let inst_vx = ((self.pos_x - self.prev_drag_pos_x) / safe_dt).clamp(-3200.0, 3200.0);
            self.prev_drag_pos_x = self.pos_x;
            let prev_vx = self.drag_vel_x;
            let smooth_k = 1.0 - (-24.0 * dt).exp();
            self.drag_vel_x += (inst_vx - self.drag_vel_x) * smooth_k;
            let accel_x = ((self.drag_vel_x - prev_vx) / safe_dt).clamp(-26000.0, 26000.0);

            let ang_rad = self.pendulum_angle.to_radians();
            let restoring = -78.0 * ang_rad.sin().to_degrees();
            let damping = -4.0 * self.pendulum_vel;
            let torque = (accel_x * 0.022 + self.drag_vel_x * 0.145).clamp(-1900.0, 1900.0);
            self.pendulum_vel = (self.pendulum_vel + (restoring + damping + torque) * dt).clamp(-560.0, 560.0);
            self.pendulum_angle = (self.pendulum_angle + self.pendulum_vel * dt).clamp(-44.0, 44.0);
            self.tilt_deg = self.pendulum_angle;
            self.hop_offset_y = 0.0;
            self.target_squash_x = 1.0;
            self.target_squash_y = 1.0;
        } else if self.falling {
            let target_tilt = (self.vel_x * 0.028).clamp(-22.0, 22.0);
            self.tilt_deg += (target_tilt - self.tilt_deg) * (1.0 - (-7.0 * dt).exp());
            self.hop_offset_y = 0.0;
            self.target_squash_x = 1.0;
            self.target_squash_y = 1.0;
        } else if self.wave_boost_timer > 0.0 {
            self.tilt_deg = (self.anim_time * 9.0).sin() * 8.0;
            self.hop_offset_y = -(self.anim_time * 5.2).sin().abs() * 11.0;
            self.target_squash_x = 1.0;
            self.target_squash_y = 1.0;
        } else {
            match self.state_key.as_str() {
                "music" => {
                    let beat = (self.anim_time * 6.8).sin().abs();
                    self.tilt_deg = (self.anim_time * 3.4).sin() * 7.0;
                    self.hop_offset_y = -beat * 8.0;
                    self.target_squash_x = 1.0 + (1.0 - beat) * 0.04;
                    self.target_squash_y = 1.0 - (1.0 - beat) * 0.04;
                    self.particle_spawn_timer += dt;
                    if self.particle_spawn_timer >= 1.25 {
                        self.particle_spawn_timer = 0.0;
                        self.spawn_burst(ParticleKind::MusicNote, 1);
                    }
                }
                "gaming" => {
                    let mash = (self.anim_time * 8.5).sin().abs();
                    self.hop_offset_y = -mash * 3.5;
                    self.tilt_deg = (self.anim_time * 3.6).sin() * 4.0;
                    self.target_squash_x = 1.0;
                    self.target_squash_y = 1.0;
                }
                "sleep" => {
                    self.hop_offset_y = 0.0;
                    self.tilt_deg = (self.anim_time * 1.1).sin() * 1.5;
                    self.target_squash_x = 1.0;
                    self.target_squash_y = 1.0;
                    self.particle_spawn_timer += dt;
                    if self.particle_spawn_timer >= 1.8 {
                        self.particle_spawn_timer = 0.0;
                        self.spawn_burst(ParticleKind::Zzz, 1);
                    }
                }
                _ => {
                    self.hop_offset_y = 0.0;
                    self.tilt_deg = (self.anim_time * 1.5).sin() * 1.6;
                    self.target_squash_x = 1.0;
                    self.target_squash_y = 1.0;
                }
            }
        }

        let anim_t = self.anim_time;
        self.particles.retain_mut(|p| {
            p.life -= dt;
            if p.life > 0.0 {
                p.x += (p.vx + (anim_t * 4.5 + p.wobble_phase).sin() * p.wobble_amp) * dt;
                p.y += p.vy * dt;
                true
            } else {
                false
            }
        });
    }

    pub fn current_sprite(&self) -> (SpriteKey, bool) {
        if self.dragging {
            return (SpriteKey::Drag, false);
        }
        if self.falling {
            return (SpriteKey::Fall, false);
        }
        if let Some(pose) = self.play_pose {
            return pose;
        }
        if self.wave_boost_timer > 0.0 {
            return (SpriteKey::Wave, false);
        }
        let key = match state_key_to_sprite_key(&self.state_key) {
            Some(SpriteKey::Idle) | None => {
                if self.is_blinking {
                    SpriteKey::Blink
                } else {
                    SpriteKey::Idle
                }
            }
            Some(k) => k,
        };
        (key, false)
    }

    /// Makes the linked peer chibi playfully react whenever a toy is tossed on screen.
    pub fn react_to_toy(&mut self, kind: crate::state::ToyKind) {
        if !self.visible {
            return;
        }
        let (msg, pkind) = match kind {
            crate::state::ToyKind::Ball => (tr("¡Pásala para acá!"), ParticleKind::Sparkle),
            crate::state::ToyKind::Cookie => (tr("¡Yo también quiero galleta!"), ParticleKind::Heart),
            crate::state::ToyKind::Yarn => (tr("¡Desenrédalo conmigo!"), ParticleKind::Heart),
            crate::state::ToyKind::WateringCan => (tr("¡Las flores te lo agradecen!"), ParticleKind::Sparkle),
        };
        self.bubble_text = msg.to_string();
        self.bubble_timer = 4.2;
        self.wave_boost_timer = 2.8;
        self.squash_x = 0.86;
        self.squash_y = 1.16;
        self.spawn_burst(pkind, 5);
    }

    pub fn spawn_burst(&mut self, kind: ParticleKind, count: usize) {
        let mut rng = rand::thread_rng();
        let cx = self.window_width() as f32 * 0.5;
        let top_y = self.pad_top as f32 + self.size as f32 * 0.22;

        for _ in 0..count {
            let (rgba, life, size, vy) = match kind {
                ParticleKind::Heart => (
                    [255, 115, 155, 255],
                    rng.gen_range(1.1..1.7),
                    rng.gen_range(12.0..16.0),
                    rng.gen_range(-68.0..-40.0),
                ),
                ParticleKind::Sparkle => (
                    [255, 220, 105, 255],
                    rng.gen_range(0.9..1.4),
                    rng.gen_range(11.0..15.0),
                    rng.gen_range(-58.0..-28.0),
                ),
                ParticleKind::MusicNote | ParticleKind::MusicBeam => (
                    [165, 195, 255, 255],
                    rng.gen_range(1.2..1.9),
                    rng.gen_range(12.0..16.0),
                    rng.gen_range(-54.0..-32.0),
                ),
                ParticleKind::Zzz => (
                    [195, 215, 255, 255],
                    rng.gen_range(1.6..2.2),
                    rng.gen_range(12.0..16.0),
                    rng.gen_range(-34.0..-22.0),
                ),
                ParticleKind::RainDrop
                | ParticleKind::SnowFlake
                | ParticleKind::SunRay
                | ParticleKind::SmogHaze => (
                    [200, 220, 255, 200],
                    1.2,
                    10.0,
                    -20.0,
                ),
            };
            self.particles.push(Particle {
                kind,
                x: cx + rng.gen_range(-self.size as f32 * 0.26..self.size as f32 * 0.26),
                y: top_y + rng.gen_range(-10.0..16.0),
                vx: rng.gen_range(-28.0..28.0),
                vy,
                life,
                max_life: life,
                size,
                rgba,
                wobble_phase: rng.gen_range(0.0..TAU),
                wobble_amp: rng.gen_range(6.0..13.0),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: WorkArea = WorkArea {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1040,
    };
    const DT: f32 = 1.0 / 60.0;

    fn status(activity: &str, state: &str) -> PeerStatus {
        PeerStatus {
            sid: "peer1".into(),
            name: "Lenis".into(),
            activity_label: activity.into(),
            char_id: "rias".into(),
            state_key: state.into(),
            last_seen: Some(Instant::now()),
            extra_char_ids: Vec::new(),
            presence_ts: 0,
        }
    }

    fn peer() -> PeerChibiModel {
        let mut m = PeerChibiModel::new(190);
        m.sync_peer_status(true, &status("Disponible", "idle"), 1500.0, 342, AREA);
        m
    }

    fn settle(m: &mut PeerChibiModel, gravity: bool) {
        for _ in 0..240 {
            m.tick(DT, AREA, gravity);
        }
    }

    #[test]
    fn friends_can_show_the_same_extra_and_depart_independently() {
        let mut first = status("Disponible", "idle");
        first.char_id = "rias".into();
        first.extra_char_ids = vec!["kiku".into(), "reizon".into()];
        let mut second = first.clone();
        second.sid = "peer2".into();
        second.extra_char_ids = vec!["kiku".into()];
        let settings = Settings::default();
        let peers = merge_local_and_online_peers(&settings, &[], &[first, second.clone()]);
        let mut group = PeerGroup::<()>::new();
        group.sync(true, &peers, 190, 1580.0, 342, AREA);
        assert_eq!(group.slots.len(), 5);
        assert_eq!(group.slots.iter().filter(|slot| slot.model.char_id == "kiku").count(), 2);
        let mut image = tiny_skia::Pixmap::new(16, 16).unwrap();
        image.fill(tiny_skia::Color::from_rgba8(120, 200, 255, 255));
        group.apply_ephemeral_preview("peer1", "kiku", "idle", &image.encode_png().unwrap(), &settings);
        let preview = group.get_mut(&remote_extra_sid("peer1", "kiku")).unwrap();
        assert_eq!(preview.character.as_ref().unwrap().id, "kiku");
        assert!(group.get_mut(&remote_extra_sid("peer2", "kiku")).unwrap().character.is_none());
        let slots = merge_local_and_online_peers(&settings, &[], &[second]);
        group.sync(true, &slots, 190, 1580.0, 342, AREA);
        assert_eq!(group.slots.len(), 2);
        assert!(group.get_mut(&remote_extra_sid("peer2", "kiku")).is_some());
    }

    #[test]
    fn each_friend_gets_a_separate_chibi_and_only_their_messages() {
        let friend = |sid: &str, name: &str, char_id: &str| PeerStatus {
            sid: sid.into(),
            name: name.into(),
            char_id: char_id.into(),
            ..status("Jugando", "gaming")
        };
        let mut group = PeerGroup::<()>::new();
        let mut both = vec![friend("a", "Uebo", ""), friend("b", "Lenis", "")];
        group.sync(true, &both, 190, 900.0, 342, AREA);
        assert_eq!(group.slots.len(), 2);
        assert!((group.slots[0].model.pos_x - group.slots[1].model.pos_x).abs() > 100.0);

        let hello = IncomingLinkEvent {
            sender_sid: "b".into(),
            from: "Lenis".into(),
            outgoing: false,
            is_chat_message: true,
            reaction: String::new(),
            text: "¡Hola!".into(),
            activity_label: String::new(),
            char_id: String::new(),
            state_key: String::new(),
        };
        let slot = group.get_mut(&hello.sender_sid).unwrap();
        slot.model.on_incoming_event(&hello, true, 12.0);
        assert!(group.slots[0].model.bubble_text.is_empty());
        assert_eq!(group.slots[1].model.link_chat.active(), Some(("¡Hola!", 12.0)));
        assert_eq!(group.slots[0].model.nameplate(), "Uebo · Jugando");

        // Our chibi lives in a corner by default: there both have to fit on the same side.
        let mut corner = PeerGroup::<()>::new();
        corner.sync(true, &both, 190, 1580.0, 342, AREA);
        let gap = corner.slots[0].model.pos_x - corner.slots[1].model.pos_x;
        assert!(gap.abs() > 100.0, "friends overlap: {gap}");

        // Without their character, a friend is the neutral chibi, not ours.
        group.load_characters(&mut Vec::new(), &Settings::default());
        assert!(group.slots.iter().all(|s| s.character.as_ref().unwrap().id == "mochi-cat"));

        // The one who stays keeps their place, and a newcomer takes the free one.
        both.remove(0);
        group.sync(true, &both, 190, 900.0, 342, AREA);
        both.push(friend("c", "Otra", ""));
        group.sync(true, &both, 190, 900.0, 342, AREA);
        let places: Vec<_> = group.slots.iter().map(|s| (s.model.name.as_str(), s.model.place)).collect();
        assert_eq!(places, [("Lenis", 1), ("Otra", 0)]);
        group.sync(false, &both, 190, 900.0, 342, AREA);
        assert!(group.slots.is_empty());
    }

    #[test]
    fn friends_talk_while_playing_without_covering_a_chat_message() {
        let mut me = CompanionModel::new(Settings::default(), AREA, &Default::default());
        (me.visual_opacity, me.pos_x, me.bubble_timer) = (1.0, 900.0, 0.0);
        let phrases = PlayPhrases::default();
        let mut group = PeerGroup::<()>::new();
        let peers = [status("Disponible", "idle")];
        group.sync(true, &peers, me.settings.size, me.pos_x, me.window_width(), AREA);
        group.load_characters(&mut Vec::new(), &Settings::default());
        group.slots[0].model.bubble_text = "chat".into();
        group.slots[0].model.bubble_timer = 1.0;
        group.toss(ToyKind::Ball, None, &mut me, AREA);
        group.tick_games(DT, &mut me, &phrases, "me", AREA);
        assert!(phrases.ball_throw.contains(&me.bubble_text));
        assert_eq!(group.slots[0].model.bubble_text, "chat");
        while group.game.is_some() {
            group.tick_games(DT, &mut me, &phrases, "me", AREA);
            group.slots[0].model.tick(DT, AREA, true);
            me.bubble_timer = (me.bubble_timer - DT).max(0.0);
        }
        assert!(phrases.ball_win.contains(&me.bubble_text));
        assert!(phrases.ball_win.contains(&group.slots[0].model.bubble_text));
    }

    #[test]
    fn dropped_peer_falls_to_the_floor_and_lands_with_squash() {
        let mut m = peer();
        let floor = m.floor_y(AREA);
        settle(&mut m, true);
        assert_eq!((m.pos_y, m.falling), (floor, false));

        m.on_drag_start();
        m.pos_y = 100.0;
        settle(&mut m, true);
        assert_eq!(m.pos_y, 100.0, "must not fall out of the user's hand");

        m.on_drag_release(AREA, true);
        let mut last_y = m.pos_y;
        let mut ticks = 0;
        while m.falling {
            assert_eq!(m.current_sprite().0, SpriteKey::Fall);
            m.tick(DT, AREA, true);
            assert!(m.pos_y > last_y && m.pos_y <= floor);
            last_y = m.pos_y;
            ticks += 1;
            assert!(ticks < 240, "never landed");
        }
        assert_eq!(m.pos_y, floor);
        assert!(m.squash_x > 1.1 && m.squash_y < 0.9);
        settle(&mut m, true);
        assert!((m.squash_x - 1.0).abs() < 0.01 && m.pos_y == floor);
    }

    #[test]
    fn without_gravity_the_peer_stays_until_it_is_switched_on() {
        let mut m = peer();
        m.on_drag_start();
        (m.pos_x, m.pos_y) = (700.0, 100.0);
        m.on_drag_release(AREA, false);
        settle(&mut m, false);
        assert_eq!((m.pos_x, m.pos_y, m.falling), (700.0, 100.0, false));

        settle(&mut m, true);
        assert_eq!(m.pos_y, m.floor_y(AREA));
    }

    #[test]
    fn a_thrown_peer_bounces_and_stays_inside_the_work_area() {
        for direction in [-1.0, 1.0] {
            let mut m = peer();
            m.on_drag_start();
            m.pos_x = if direction < 0.0 { 0.0 } else { 1600.0 };
            m.pos_y = 100.0;
            m.drag_vel_x = 3000.0 * direction;
            m.on_drag_release(AREA, true);
            let (min_x, max_x) = m.x_bounds(AREA);
            let mut bounced = false;
            while m.falling {
                m.tick(DT, AREA, true);
                assert!((min_x..=max_x).contains(&m.pos_x));
                bounced |= m.vel_x * direction < 0.0;
            }
            assert!(bounced);
        }
    }

    #[test]
    fn falling_raises_the_frame_rate_only_until_it_settles() {
        let mut companion = CompanionModel::new(Default::default(), AREA, &Default::default());
        companion.visual_opacity = 0.0;
        companion.state = crate::state::CompanionState::Idle;
        let base = companion.recommended_frame_interval_ms();
        let mut m = peer();
        settle(&mut m, true);
        assert_eq!(m.frame_interval_ms(&companion), base);
        m.pos_y = 100.0;
        m.tick(DT, AREA, true);
        assert!(m.frame_interval_ms(&companion) <= 16 && base > 16);
    }

    #[test]
    fn peer_name_activity_and_pose_follow_the_link() {
        let mut m = peer();
        settle(&mut m, true);
        assert_eq!(m.nameplate(), "Lenis");
        assert_eq!((m.char_id.as_str(), m.visible), ("rias", true));

        for (activity, state, plate, pose) in [
            ("Jugando", "gaming", "Lenis · Jugando", SpriteKey::Gaming),
            ("Escuchando música", "music", "Lenis · Música", SpriteKey::Music),
            (
                "Estudiando / Trabajando",
                "studying",
                "Lenis · Estudiando",
                SpriteKey::Study,
            ),
        ] {
            m.sync_peer_status(true, &status(activity, state), 1500.0, 342, AREA);
            assert_eq!(m.nameplate(), plate);
            assert_eq!(m.current_sprite().0, pose);
        }

        let message = IncomingLinkEvent {
            sender_sid: "peer1".into(),
            from: "Lenis".into(),
            outgoing: false,
            is_chat_message: true,
            reaction: String::new(),
            text: "¡Hola!".into(),
            activity_label: "Disponible".into(),
            char_id: "rias".into(),
            state_key: "idle".into(),
        };
        m.on_incoming_event(&message, true, 12.0);
        assert_eq!(m.link_chat.active(), Some(("¡Hola!", 12.0)));
        assert_eq!(m.nameplate(), "Lenis");
        assert_eq!(m.current_sprite().0, SpriteKey::Wave);

        // Quick reaction triggers celebratory bubble
        let react = IncomingLinkEvent {
            sender_sid: "peer1".into(),
            from: "Lenis".into(),
            outgoing: false,
            is_chat_message: false,
            reaction: "heart".into(),
            text: String::new(),
            activity_label: "Disponible".into(),
            char_id: "rias".into(),
            state_key: "happy".into(),
        };
        m.on_incoming_event(&react, true, 12.0);
        assert!(m.bubble_text.contains("Lenis"));

        // Activity announcement when friend starts music/gaming/video
        let music = IncomingLinkEvent {
            sender_sid: "peer1".into(),
            from: "Lenis".into(),
            outgoing: false,
            is_chat_message: false,
            reaction: String::new(),
            text: String::new(),
            activity_label: "Escuchando música".into(),
            char_id: "rias".into(),
            state_key: "music".into(),
        };
        m.on_incoming_event(&music, true, 12.0);
        assert_eq!(m.link_chat.active(), Some(("¡Hola!", 12.0)));

        m.sync_peer_status(false, &status("Jugando", "gaming"), 1500.0, 342, AREA);
        assert!(!m.visible);
    }

    #[test]
    fn action_state_keys_map_canonically_and_feet_align_with_main_companion() {
        // Activity aliases MUST map to their canonical SpriteKey so private previews & peers match
        assert_eq!(state_key_to_sprite_key("watching"), Some(SpriteKey::Popcorn));
        assert_eq!(state_key_to_sprite_key("studying"), Some(SpriteKey::Study));
        assert_eq!(state_key_to_sprite_key("peeking"), Some(SpriteKey::Peek));
        assert_eq!(state_key_to_sprite_key("dance"), Some(SpriteKey::Dance));
        assert_eq!(canonical_pose_name(SpriteKey::Popcorn), "popcorn");
        assert_eq!(canonical_pose_name(SpriteKey::Study), "study");
        assert_eq!(canonical_pose_name(SpriteKey::Peek), "peek");

        // Feet baseline of PeerChibiModel MUST match CompanionModel pixel-for-pixel!
        let me = CompanionModel::new(Settings::default(), AREA, &Default::default());
        let p = PeerChibiModel::new(me.settings.size);
        let my_feet_y = me.floor_y(AREA) + me.pad_top as f32 + me.settings.size as f32;
        let peer_feet_y = p.floor_y(AREA) + p.pad_top as f32 + p.size as f32;
        assert!(
            (my_feet_y - peer_feet_y).abs() < 0.01,
            "peer feet ({peer_feet_y}) must align with main companion feet ({my_feet_y})"
        );
    }

    #[test]
    fn peer_chibi_never_gets_buried_below_one_third_edge() {
        let mut p = PeerChibiModel::new(190);
        p.visible = true;
        p.pos_x = 400.0;
        let floor = p.floor_y(AREA);
        let max_hide_y = floor + p.hide_depth_px();

        p.on_drag_start();
        p.set_drag_position(400.0, floor + 500.0, AREA);
        assert!(p.pos_y <= max_hide_y + 20.0);

        p.on_drag_release(AREA, false);
        assert!(
            p.pos_y <= max_hide_y + 0.5,
            "peer must never remain buried below 1/3 edge (got {}, max {})",
            p.pos_y,
            max_hide_y
        );
    }

    #[test]
    fn nameplate_lines_splits_long_game_and_music_into_two_clean_lines() {
        let mut p = PeerChibiModel::new(190);
        p.name = "UeboRight".into();

        p.activity_label = "Jugando: The Binding of Isaac: Repentance".into();
        let (l1, l2) = p.nameplate_lines();
        assert_eq!(l1, "UeboRight · Jugando:");
        assert_eq!(l2.as_deref(), Some("The Binding of Isaac: Repentance"));

        p.activity_label = "Escuchando: Blinding Lights de The Weeknd".into();
        let (m1, m2) = p.nameplate_lines();
        assert_eq!(m1, "UeboRight · Escuchando:");
        assert_eq!(m2.as_deref(), Some("Blinding Lights de The Weeknd"));

        p.activity_label = "Disponible".into();
        let (i1, i2) = p.nameplate_lines();
        assert_eq!(i1, "UeboRight");
        assert!(i2.is_none());
    }
}
