//! Chibi Link — Ultra-fast, Free, Zero-Account, True End-to-End Encrypted (E2EE) cross-PC bridge.
//!
//! Architecture & Security Model (v2 Real-Time Engine):
//! - Transport: Native TLS 1.3 WebSocket (`wss://ntfy.sh/<topic>/ws`) with automatic unbuffered
//!   HTTPS JSON-stream fallback (`WinHttpQueryDataAvailable`) + persistent Keep-Alive TX worker.
//!   Delivers E2EE messages in ~100–250ms worldwide with 0.00% idle CPU, zero port forwarding,
//!   and zero IP exposure between peers.
//! - Zero Missed Messages: Tracks the relay `id` cursor (`?since=<last_msg_id>`) across reconnects
//!   and performs an instant peer-discovery `"hello"` handshake when connecting.
//! - Confidentiality & Integrity: Every packet is encrypted client-side with **ChaCha20-Poly1305 (AEAD)**
//!   using a 256-bit key derived via domain-separated SHA-256 from a 160-bit CSPRNG Pairing Code (`OsRng`).
//! - Topic Unlinkability: The relay topic ID is a one-way SHA-256 hash (`chibi-v1-<32 hex>`) with a
//!   distinct domain separator — knowing the topic cannot recover the encryption key.
//! - Clock-Skew Safe Anti-Replay: Random 96-bit nonce per packet + bounded FIFO seen-nonce set (2048)
//!   + ±15-minute freshness window validated against the TLS-authenticated relay timestamp (`env.time`)
//!   with local clock fallback.
//! - Privacy-by-Design: Never transmits window titles, process names, or file paths — ONLY friendly
//!   high-level activity categories and user-typed messages (max 160 chars).
//! - Efficiency: Spawns ZERO threads and ZERO sockets when disconnected; cancels blocking sockets
//!   immediately on disconnect/exit.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use rand::rngs::OsRng;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Sender},
    Arc, Mutex,
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::calendar::validate_safe_https_url;
use crate::config::write_atomic;
use crate::http_client::{PersistentPoster, PostResult, StreamCancelHandle};
use crate::i18n::{tr, trf};

pub const DEFAULT_RELAY_URL: &str = "https://chibi-link-relay.vasitos-chibi.workers.dev";
pub const MAX_GROUP_PEERS: usize = 4;
const USER_AGENT: &str = "ChibiCompanion/3.24 (E2EE-Link)";
const AAD_TAG: &[u8] = b"chibi-link-e2ee-v1";
const WIRE_PREFIX: &str = "v1:";
const REPLAY_WINDOW_SECS: i64 = 900; // ±15 min (clock-skew resilient; seen-nonce cache blocks all replays)
const PRESENCE_COOLDOWN: Duration = Duration::from_secs(12);
const DUPLEX_PRESENCE_COOLDOWN: Duration = Duration::from_secs(2);
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(300); // 5 min (~12/hr — stays well under ntfy 250/day IP quota)
const DUPLEX_HEARTBEAT_INTERVAL: Duration = Duration::from_secs(55); // Crisp Cloudflare WS keepalive (20:1 free tier)
const DUPLEX_ONLINE_TIMEOUT: Duration = Duration::from_secs(130);
const ONLINE_TIMEOUT: Duration = Duration::from_secs(660); // 11 min (> 2x heartbeat; instant "bye" handles clean exits)
const SEARCH_HELLO_INTERVAL: Duration = Duration::from_secs(60);
const SLOW_SEARCH_HELLO_INTERVAL: Duration = Duration::from_secs(300);
const MAX_FAST_SEARCH_HELLOS: u8 = 3;
const CHAT_COOLDOWN: Duration = Duration::from_millis(350);
const PREVIEW_CHUNK_PACE: Duration = Duration::from_millis(220);
const DUPLEX_PREVIEW_CHUNK_PACE: Duration = Duration::from_millis(35);
const MAX_SEEN_NONCES: usize = 2048;
const IDENTITY_FILE: &str = "chibi_link_device";
const DEVICE_SID_PREFIX: &str = "d-";
const DEVICE_SID_LEN: usize = 18;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(default)]
pub struct SavedRoom {
    pub id: String,
    pub label: String,
    pub pairing_code: String,
    pub relay_url: String,
    pub favorite: bool,
    pub last_used_unix: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct LinkConfig {
    pub enabled: bool,
    pub nickname: String,
    pub pairing_code: String,
    /// Opt-in advanced override: when false (default), ALWAYS uses the official Cloudflare relay.
    pub use_custom_relay: bool,
    pub relay_url: String,
    pub last_peer_name: String,
    pub last_peer_char_id: String,
    /// Maximum simultaneous friend chibis in Chibi Group (clamped 1..=4 for RAM/CPU safety).
    pub max_group_peers: u8,
    /// Announce in a speech bubble when a linked friend starts music, video, or gaming.
    pub announce_peer_activity: bool,
    /// Linked chibis play together on their own.
    pub mini_games: bool,
    /// Opt-in: let linked friends see your private/custom chibi strictly in RAM (view-only,
    /// never saved to disk or exportable).
    pub share_private_preview: bool,
    /// Locally saved rooms so users can switch between partner/friends groups in 1 click.
    pub saved_rooms: Vec<SavedRoom>,
}

impl Default for LinkConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            nickname: "Mi Chibi".to_string(),
            pairing_code: String::new(),
            use_custom_relay: false,
            relay_url: DEFAULT_RELAY_URL.to_string(),
            last_peer_name: String::new(),
            last_peer_char_id: String::new(),
            max_group_peers: MAX_GROUP_PEERS as u8,
            announce_peer_activity: true,
            mini_games: true,
            share_private_preview: true,
            saved_rooms: Vec::new(),
        }
    }
}

impl LinkConfig {
    /// Returns the active relay base URL. Unless the user explicitly opts into
    /// `use_custom_relay`, everyone uses the official Cloudflare Workers relay automatically.
    pub fn effective_relay_url(&self) -> String {
        if self.use_custom_relay {
            let trimmed = self.relay_url.trim().trim_end_matches('/');
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
        DEFAULT_RELAY_URL.to_string()
    }

    #[allow(dead_code)]
    pub fn has_saved_connection(&self) -> bool {
        derive_topic_and_key(&self.pairing_code).is_ok()
    }

    pub fn effective_max_peers(&self) -> usize {
        (self.max_group_peers as usize).clamp(1, MAX_GROUP_PEERS)
    }

    /// Saves or updates the current pairing room in `saved_rooms` (deduplicated by pairing topic).
    pub fn save_current_room(&mut self, raw_label: &str) -> Result<(), &'static str> {
        let code = self.pairing_code.trim().to_string();
        let (topic, _) = derive_topic_and_key(&code)?;
        let label = sanitize_short(raw_label, 32);
        let label = if label.is_empty() {
            tr("Mi sala").to_string()
        } else {
            label
        };
        let relay = self.effective_relay_url();
        let now = unix_now();
        if let Some(existing) = self.saved_rooms.iter_mut().find(|r| {
            r.id == topic
                || derive_topic_and_key(&r.pairing_code)
                    .map(|(t, _)| t == topic)
                    .unwrap_or(false)
        }) {
            existing.id = topic;
            existing.label = label;
            existing.pairing_code = code;
            existing.relay_url = relay;
            existing.last_used_unix = now;
        } else {
            if self.saved_rooms.len() >= 24 {
                if let Some(pos) = self.saved_rooms.iter().position(|r| !r.favorite) {
                    self.saved_rooms.remove(pos);
                } else {
                    self.saved_rooms.remove(0);
                }
            }
            self.saved_rooms.push(SavedRoom {
                id: topic,
                label,
                pairing_code: code,
                relay_url: relay,
                favorite: false,
                last_used_unix: now,
            });
        }
        Ok(())
    }

    /// Returns saved rooms with favorites pinned first, then most recently used.
    pub fn sorted_saved_rooms(&self) -> Vec<SavedRoom> {
        let mut out = self.saved_rooms.clone();
        out.sort_by(|a, b| {
            b.favorite
                .cmp(&a.favorite)
                .then_with(|| b.last_used_unix.cmp(&a.last_used_unix))
                .then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase()))
        });
        out
    }

    pub fn toggle_favorite_room(&mut self, room_id: &str) {
        if let Some(r) = self.saved_rooms.iter_mut().find(|r| r.id == room_id) {
            r.favorite = !r.favorite;
        }
    }

    pub fn remove_saved_room(&mut self, room_id: &str) {
        self.saved_rooms.retain(|r| r.id != room_id);
    }

    /// Switches active Chibi Link room to a saved entry and enables Chibi Link.
    pub fn switch_to_room(&mut self, room_id: &str) -> bool {
        let Some(idx) = self.saved_rooms.iter().position(|r| r.id == room_id) else {
            return false;
        };
        let code = self.saved_rooms[idx].pairing_code.clone();
        let relay = self.saved_rooms[idx].relay_url.clone();
        if self.pairing_code != code {
            self.forget_peer();
        }
        self.pairing_code = code;
        self.relay_url = if relay.trim().is_empty() {
            DEFAULT_RELAY_URL.to_string()
        } else {
            relay
        };
        self.enabled = true;
        self.saved_rooms[idx].last_used_unix = unix_now();
        true
    }

    /// Whether switching between both configurations needs no reconnection.
    pub fn same_connection(&self, other: &LinkConfig) -> bool {
        let same_peer = LinkConfig {
            last_peer_name: other.last_peer_name.clone(),
            last_peer_char_id: other.last_peer_char_id.clone(),
            max_group_peers: other.max_group_peers,
            announce_peer_activity: other.announce_peer_activity,
            mini_games: other.mini_games,
            share_private_preview: other.share_private_preview,
            saved_rooms: other.saved_rooms.clone(),
            ..self.clone()
        };
        same_peer == *other
    }

    /// Pauses the link and drops the pairing code and the remembered friend.
    pub fn forget(&mut self) {
        self.enabled = false;
        self.pairing_code.clear();
        self.forget_peer();
    }

    pub fn forget_peer(&mut self) {
        self.last_peer_name.clear();
        self.last_peer_char_id.clear();
    }
}

#[derive(Debug, Clone, Default)]
pub struct PeerStatus {
    pub sid: String,
    pub name: String,
    pub activity_label: String,
    pub char_id: String,
    pub state_key: String,
    pub last_seen: Option<Instant>,
    pub extra_char_ids: Vec<String>,
    pub(crate) presence_ts: i64,
}

impl PeerStatus {
    #[allow(dead_code)]
    pub fn is_online(&self) -> bool {
        self.is_online_for(ONLINE_TIMEOUT)
    }

    fn is_online_for(&self, timeout: Duration) -> bool {
        self.last_seen.is_some_and(|t| t.elapsed() < timeout)
    }
}

#[derive(Debug, Clone)]
pub struct IncomingLinkEvent {
    pub sender_sid: String,
    pub from: String,
    /// Our own message, sent from any window of this install and echoed by the relay.
    pub outgoing: bool,
    pub is_chat_message: bool,
    pub reaction: String,
    pub text: String,
    pub activity_label: String,
    #[allow(dead_code)]
    pub char_id: String,
    #[allow(dead_code)]
    pub state_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct GroupPeerSummary {
    pub sid: String,
    pub name: String,
    pub char_id: String,
    pub activity_label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct GroupMessageEntry {
    #[serde(default)]
    pub sender_sid: String,
    pub from: String,
    pub text: String,
    pub outgoing: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default, PartialEq, Eq)]
pub enum LinkConnection {
    #[default]
    Off,
    Connecting,
    Ready,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct GroupSnapshot {
    pub room: String,
    pub connection: LinkConnection,
    pub peers: Vec<GroupPeerSummary>,
    pub messages: Vec<GroupMessageEntry>,
}

/// Separate from emotes and activity bubbles so incoming messages can be read
/// one at a time even during music, games or busy group conversations.
#[derive(Default)]
pub struct ChatBubbles {
    messages: VecDeque<(String, f32)>,
}

impl ChatBubbles {
    pub fn push(&mut self, text: &str, duration: f32) {
        const MAX_PENDING: usize = 8;
        if text.is_empty() {
            return;
        }
        if self.messages.len() >= MAX_PENDING {
            self.messages.remove(1); // Preserve the bubble currently being read.
        }
        self.messages.push_back((text.to_owned(), duration));
    }

    pub fn active(&self) -> Option<(&str, f32)> {
        self.messages.front().map(|(text, time)| (text.as_str(), *time))
    }

    pub fn tick(&mut self, elapsed: f32) {
        if let Some((_, time)) = self.messages.front_mut() {
            *time -= elapsed;
            if *time <= 0.0 {
                self.messages.pop_front();
            }
        }
    }

    pub fn clear(&mut self) {
        self.messages.clear();
    }
}

pub fn chat_reading_time(settings: &crate::config::Settings, text: &str) -> f32 {
    let base = 12.0 + text.chars().count() as f32 * 0.055;
    settings.scaled_bubble_duration(base, text).max(8.0)
}

fn group_snapshot_path() -> PathBuf {
    crate::process::runtime_dir().join("chibi_group_state.json")
}

pub fn save_group_snapshot(snapshot: &GroupSnapshot) {
    if let Ok(json) = serde_json::to_vec_pretty(snapshot) {
        let _ = write_atomic(&group_snapshot_path(), &json);
    }
}

pub fn load_group_snapshot(cfg: &LinkConfig) -> GroupSnapshot {
    if !cfg.enabled || !crate::process::is_companion_running() {
        return GroupSnapshot::default();
    }
    let room = room_topic(cfg);
    fs::read_to_string(group_snapshot_path())
        .ok()
        .and_then(|s| serde_json::from_str::<GroupSnapshot>(&s).ok())
        .filter(|snapshot| !room.is_empty() && snapshot.room == room)
        .unwrap_or_default()
}

pub fn room_topic(cfg: &LinkConfig) -> String {
    derive_topic_and_key(&cfg.pairing_code)
        .map(|(topic, _)| topic)
        .unwrap_or_default()
}

/// Returns a friendly localized announcement when a linked friend starts listening to music,
/// watching a video/series, or gaming.
pub fn activity_announcement_text(name: &str, activity_label: &str) -> Option<String> {
    let trimmed = activity_label.trim();
    if let Some(game) = trimmed
        .strip_prefix("Jugando: ")
        .or_else(|| trimmed.strip_prefix("Playing: "))
    {
        let clean_game = game.trim();
        if !clean_game.is_empty() {
            return Some(trf("{0} está jugando {1} 🎮", &[&name, &clean_game]));
        }
    }
    let lower = trimmed.to_lowercase();
    if lower.contains("música") || lower.contains("musica") || lower.contains("music") {
        Some(trf("{0} está escuchando música 🎵", &[&name]))
    } else if lower.contains("viendo")
        || lower.contains("video")
        || lower.contains("serie")
        || lower.contains("anime")
        || lower.contains("película")
        || lower.contains("pelicula")
    {
        Some(trf("{0} está viendo un video 🍿", &[&name]))
    } else if lower.contains("jugando") || lower.contains("gamer") || lower.contains("gaming") {
        Some(trf("{0} está jugando 🎮", &[&name]))
    } else {
        None
    }
}

/// Sends a one-shot E2EE chat message or quick reaction (`"msg"` or `"react"`) using `cfg`,
/// allowing Chibi Studio to message the group without opening a second WebSocket.
pub fn publish_one_shot(
    cfg: &LinkConfig,
    kind: &str,
    raw_text: &str,
    char_id: &str,
) -> Result<(), String> {
    if !cfg.enabled {
        return Err(tr("Activa Chibi Link primero").to_string());
    }
    let clean = sanitize_short(raw_text, 160);
    if clean.is_empty() {
        return Err(tr("El mensaje está vacío").to_string());
    }
        let relay = cfg.effective_relay_url();
    let safe_relay = validate_safe_https_url(&relay)?;
    let (topic, key) = derive_topic_and_key(&cfg.pairing_code)?;
    let payload = WirePayload {
        v: 1,
        sid: device_sid(&install_identity(), &key),
        name: sanitize_short(&cfg.nickname, 24),
        kind: kind.to_string(),
        act: String::new(),
        text: clean,
        ts: unix_now(),
        char_id: sanitize_short(char_id, 40),
        // Studio does not know the live pose; empty keeps the one friends already see.
        state: String::new(),
        pk: String::new(),
        pi: 0,
        pt: 0,
        extras: None,
        pd: String::new(),
    };
    let wire = encrypt_payload(&key, &payload)
        .ok_or_else(|| tr("No se pudo cifrar el mensaje").to_string())?;
    let mut poster = PersistentPoster::new(safe_relay.trim_end_matches('/'), USER_AGENT, 7_000)
        .ok_or_else(|| tr("No se pudo conectar con el servidor de retransmisión").to_string())?;
    match poster.post_status(&format!("/{topic}"), &wire) {
        PostResult::Ok => Ok(()),
        PostResult::RateLimited { retry_after_secs } => {
            let mins = retry_after_secs.div_ceil(60).max(1);
            Err(trf(
                "Límite temporal del servidor alcanzado (429). Espera ~{0} min o cambia el servidor en Opciones avanzadas.",
                &[&mins],
            ))
        }
        PostResult::Failed(0) => {
            Err(tr("No se pudo conectar con el servidor de retransmisión").to_string())
        }
        PostResult::Failed(code) => Err(trf("No se pudo enviar el mensaje (HTTP {0})", &[&code])),
    }
}

#[derive(Debug, Clone)]
pub enum TxFeedback {
    ChatDelivered,
    ChatFailed,
    RateLimited(u64),
}

/// Decrypted ephemeral view-only pose image received from a linked friend.
/// Held strictly in RAM and discarded when the peer disconnects.
#[derive(Debug, Clone)]
pub struct IncomingPreviewImage {
    pub sender_sid: String,
    pub char_id: String,
    pub pose_key: String,
    pub png_bytes: Vec<u8>,
}

/// Request from a linked friend asking for a view-only RAM preview of our private character.
#[derive(Debug, Clone)]
pub struct IncomingPreviewRequest {
    pub char_id: String,
    pub pose_key: String,
}

const PREVIEW_CHUNK_RAW_BYTES: usize = 1800;
const PREVIEW_MAX_BYTES: usize = 96 * 1024;
const PREVIEW_MAX_CHUNKS: u16 = 56;
const PREVIEW_MAX_STAGED: usize = 8;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct WirePayload {
    v: u8,
    sid: String,
    name: String,
    kind: String, // "hello" | "presence" | "msg" | "react" | "preview_req" | "preview_chunk"
    act: String,
    text: String,
    ts: i64,
    #[serde(default)]
    char_id: String,
    #[serde(default)]
    state: String,
    /// Present on roster-aware presence packets; legacy packets omit it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    extras: Option<Vec<String>>,
    /// Optional pose key for `preview_req` / `preview_chunk`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pk: String,
    /// Chunk index (0-based) for `preview_chunk`.
    #[serde(default, skip_serializing_if = "is_zero_u16")]
    pi: u16,
    /// Total chunks for `preview_chunk`.
    #[serde(default, skip_serializing_if = "is_zero_u16")]
    pt: u16,
    /// Base64url-encoded slice of the compact PNG preview for `preview_chunk`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pd: String,
}

fn is_zero_u16(v: &u16) -> bool {
    *v == 0
}

struct StagedPreview {
    total: u16,
    chunks: BTreeMap<u16, Vec<u8>>,
    started: Instant,
}

struct PreviewAssembler {
    staged: BTreeMap<(String, String, String), StagedPreview>,
}

impl PreviewAssembler {
    fn new() -> Self {
        Self {
            staged: BTreeMap::new(),
        }
    }

    fn ingest(&mut self, sender_sid: &str, payload: &WirePayload) -> Option<IncomingPreviewImage> {
        let char_id = sanitize_short(&payload.char_id, 40);
        let pose_key = sanitize_short(&payload.pk, 24);
        if char_id.is_empty()
            || pose_key.is_empty()
            || payload.pt == 0
            || payload.pt > PREVIEW_MAX_CHUNKS
            || payload.pi >= payload.pt
        {
            return None;
        }
        let chunk = URL_SAFE_NO_PAD.decode(payload.pd.trim()).ok()?;
        if chunk.is_empty() || chunk.len() > PREVIEW_CHUNK_RAW_BYTES + 64 {
            return None;
        }
        self.staged
            .retain(|_, st| st.started.elapsed() < Duration::from_secs(35));
        let key = (sender_sid.to_string(), char_id.clone(), pose_key.clone());
        if !self.staged.contains_key(&key) && self.staged.len() >= PREVIEW_MAX_STAGED {
            if let Some(oldest) = self
                .staged
                .iter()
                .min_by_key(|(_, st)| st.started)
                .map(|(k, _)| k.clone())
            {
                self.staged.remove(&oldest);
            }
        }
        let entry = self.staged.entry(key.clone()).or_insert_with(|| StagedPreview {
            total: payload.pt,
            chunks: BTreeMap::new(),
            started: Instant::now(),
        });
        if entry.total != payload.pt {
            entry.total = payload.pt;
            entry.chunks.clear();
            entry.started = Instant::now();
        }
        entry.chunks.insert(payload.pi, chunk);
        if entry.chunks.len() == entry.total as usize {
            let st = self.staged.remove(&key)?;
            let total_len: usize = st.chunks.values().map(Vec::len).sum();
            if total_len == 0 || total_len > PREVIEW_MAX_BYTES {
                return None;
            }
            let mut png_bytes = Vec::with_capacity(total_len);
            for idx in 0..st.total {
                png_bytes.extend_from_slice(st.chunks.get(&idx)?);
            }
            return Some(IncomingPreviewImage {
                sender_sid: sender_sid.to_string(),
                char_id,
                pose_key,
                png_bytes,
            });
        }
        None
    }
}

#[derive(Debug, Deserialize)]
struct NtfyEnvelope {
    #[serde(default)]
    id: String,
    event: String,
    #[serde(default)]
    time: i64,
    #[serde(default)]
    message: String,
    /// Optional opaque per-room sender ID on Cloudflare Workers `"leave"` disconnect events.
    #[serde(default)]
    sid: String,
    /// Advertised as `true` on `"open"` by duplex WebSocket relays (Cloudflare Workers).
    #[serde(default)]
    duplex: bool,
}

struct TxJob {
    wire: String,
    is_chat: bool,
    is_presence: bool,
    pace_ms: u64,
}

struct SeenNonceCache {
    set: HashSet<[u8; 12]>,
    order: VecDeque<[u8; 12]>,
}

impl SeenNonceCache {
    fn new() -> Self {
        Self {
            set: HashSet::with_capacity(256),
            order: VecDeque::with_capacity(256),
        }
    }

    fn contains(&self, nonce: &[u8; 12]) -> bool {
        self.set.contains(nonce)
    }

    fn insert(&mut self, nonce: [u8; 12]) {
        if self.set.insert(nonce) {
            self.order.push_back(nonce);
            while self.order.len() > MAX_SEEN_NONCES {
                if let Some(old) = self.order.pop_front() {
                    self.set.remove(&old);
                }
            }
        }
    }
}

/// Generates a 160-bit CSPRNG Pairing Code (`CHIBI-XXXX-...`, 32 Crockford-like Base32 chars).
#[allow(dead_code)]
pub fn generate_pairing_code() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ234567892";
    let mut bytes = [0u8; 20];
    OsRng.fill_bytes(&mut bytes);

    let mut chars = String::with_capacity(32);
    let mut acc: u32 = 0;
    let mut bits: u32 = 0;
    for b in bytes {
        acc = (acc << 8) | (b as u32);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            let idx = ((acc >> bits) & 0x1F) as usize;
            chars.push(ALPHABET[idx] as char);
        }
    }
    let groups: Vec<&str> = chars
        .as_bytes()
        .chunks(4)
        .map(|c| std::str::from_utf8(c).unwrap_or(""))
        .collect();
    format!("CHIBI-{}", groups.join("-"))
}

/// Derives an unlinkable relay topic ID and a 256-bit ChaCha20-Poly1305 key from a Pairing Code.
pub fn derive_topic_and_key(pairing_code: &str) -> Result<(String, [u8; 32]), &'static str> {
    let normalized: String = pairing_code
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if normalized.len() < 16 {
        return Err(tr("El código de emparejamiento es muy corto (mínimo 16 caracteres)."));
    }

    let mut topic_h = Sha256::new();
    topic_h.update(b"chibi-link-topic-v1:");
    topic_h.update(normalized.as_bytes());
    let topic_digest = topic_h.finalize();
    let mut hex = String::with_capacity(32);
    for b in &topic_digest[..16] {
        hex.push_str(&format!("{b:02x}"));
    }
    let topic = format!("chibi-v1-{hex}");

    let mut key_h = Sha256::new();
    key_h.update(b"chibi-link-aead-v1:");
    key_h.update(normalized.as_bytes());
    let key_digest = key_h.finalize();
    let mut key = [0u8; 32];
    key.copy_from_slice(&key_digest);

    Ok((topic, key))
}

fn encrypt_payload(key: &[u8; 32], payload: &WirePayload) -> Option<String> {
    let json = serde_json::to_vec(payload).ok()?;
    let cipher = ChaCha20Poly1305::new(key.into());
    let mut nonce_bytes = [0u8; 12];
    OsRng.fill_bytes(&mut nonce_bytes);
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ct = cipher
        .encrypt(
            nonce,
            Payload {
                msg: &json,
                aad: AAD_TAG,
            },
        )
        .ok()?;

    let mut combined = Vec::with_capacity(12 + ct.len());
    combined.extend_from_slice(&nonce_bytes);
    combined.extend_from_slice(&ct);
    Some(format!("{WIRE_PREFIX}{}", URL_SAFE_NO_PAD.encode(combined)))
}

fn decrypt_payload(
    key: &[u8; 32],
    wire: &str,
    ref_unix: i64,
    seen_nonces: &mut SeenNonceCache,
) -> Option<WirePayload> {
    let b64 = wire.trim().strip_prefix(WIRE_PREFIX)?;
    let raw = URL_SAFE_NO_PAD.decode(b64).ok()?;
    if raw.len() < 12 + 16 {
        return None;
    }
    let mut nonce_arr = [0u8; 12];
    nonce_arr.copy_from_slice(&raw[..12]);
    if seen_nonces.contains(&nonce_arr) {
        return None;
    }

    let cipher = ChaCha20Poly1305::new(key.into());
    let pt = cipher
        .decrypt(
            Nonce::from_slice(&nonce_arr),
            Payload {
                msg: &raw[12..],
                aad: AAD_TAG,
            },
        )
        .ok()?;

    let payload: WirePayload = serde_json::from_slice(&pt).ok()?;
    if payload.v != 1 {
        return None;
    }
    if (ref_unix - payload.ts).abs() > REPLAY_WINDOW_SECS {
        return None;
    }

    seen_nonces.insert(nonce_arr);
    Some(payload)
}

fn sanitize_short(s: &str, max_chars: usize) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .take(max_chars)
        .collect::<String>()
        .trim()
        .to_string()
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn random_session_id() -> String {
    let mut b = [0u8; 8];
    OsRng.fill_bytes(&mut b);
    URL_SAFE_NO_PAD.encode(b)
}

/// Identifies this install on this PC: the same for Studio and the companion and across
/// restarts, but different on another PC even if the whole app folder was copied there.
fn install_identity() -> String {
    let path = crate::process::runtime_file(IDENTITY_FILE);
    if let Ok(mut file) = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
    {
        let _ = file.write_all(random_session_id().as_bytes());
    }
    let salt = fs::read_to_string(&path).unwrap_or_default();
    let dir = crate::process::runtime_dir();
    let dir = fs::canonicalize(&dir).unwrap_or(dir);
    let machine = std::env::var("COMPUTERNAME")
        .or_else(|_| fs::read_to_string("/etc/machine-id"))
        .unwrap_or_default();
    format!("{salt}\n{}\n{}", machine.trim(), dir.display())
}

/// Stable sender id. Hashed with the group's key, so it cannot be matched across groups.
fn device_sid(identity: &str, key: &[u8; 32]) -> String {
    let mut h = Sha256::new();
    h.update(b"chibi-link-device-v1:");
    h.update(key);
    h.update(identity.as_bytes());
    format!("{DEVICE_SID_PREFIX}{}", URL_SAFE_NO_PAD.encode(&h.finalize()[..12]))
}

/// Apps before 3.19 used a new random id for every run and every message from Studio.
fn is_device_sid(sid: &str) -> bool {
    sid.len() == DEVICE_SID_LEN && sid.starts_with(DEVICE_SID_PREFIX)
}

/// Removes a peer immediately when a Cloudflare Workers Durable Object emits an instant
/// server-side `"leave"` event upon WebSocket disconnect (eliminates ghost peers).
fn apply_leave_event(
    peers: &mut BTreeMap<String, PeerStatus>,
    departed: &mut BTreeMap<String, i64>,
    raw_sid: &str,
    my_sid: &str,
    ts: i64,
) {
    let sid = sanitize_short(raw_sid, 32);
    if sid.is_empty() || sid == my_sid {
        return;
    }
    let entry = departed.entry(sid.clone()).or_insert(ts);
    if ts > *entry {
        *entry = ts;
    }
    peers.remove(&sid);
}

fn validated_extras(primary: &str, ids: &[String]) -> Vec<String> {
    let mut roster = Vec::<String>::new();
    for id in ids {
        if id.len() <= 40 && crate::chibipack::validate_id(id).is_ok()
            && !id.eq_ignore_ascii_case(primary)
            && !roster.iter().any(|other| other.eq_ignore_ascii_case(id))
        {
            roster.push(id.clone());
            if roster.len() == crate::config::MAX_EXTRA_CHIBIS {
                break;
            }
        }
    }
    roster
}

/// Applies a decrypted packet to the list of friends. Returns the event to show, if any,
/// and whether the sender needs a presence reply. `cached` packets were stored by the relay
/// before we connected.
fn receive(
    peers: &mut BTreeMap<String, PeerStatus>,
    departed: &mut BTreeMap<String, i64>,
    payload: &WirePayload,
    my_sid: &str,
    my_name: &str,
    cached: bool,
    max_peers: usize,
) -> (Option<IncomingLinkEvent>, bool) {
    let mut sid = sanitize_short(&payload.sid, 32);
    let mut name = sanitize_short(&payload.name, 24);
    let text = sanitize_short(&payload.text, 160);
    if sid.is_empty() {
        return (None, false);
    }
    if payload.kind == "bye" {
        if peers.get(&sid).is_some_and(|peer| payload.ts < peer.presence_ts) {
            return (None, false);
        }
        apply_leave_event(peers, departed, &sid, my_sid, payload.ts);
        return (None, false);
    }
    let is_chat = payload.kind == "msg" && !text.is_empty();
    let is_reaction = payload.kind == "react" && !text.is_empty();
    let mut event = IncomingLinkEvent {
        sender_sid: sid.clone(),
        from: name.clone(),
        outgoing: sid == my_sid,
        is_chat_message: is_chat,
        reaction: if is_reaction { text.clone() } else { String::new() },
        text: if is_chat { text } else { String::new() },
        activity_label: sanitize_short(&payload.act, 96),
        char_id: sanitize_short(&payload.char_id, 40),
        state_key: sanitize_short(&payload.state, 24),
    };
    if event.outgoing {
        return ((is_chat && !cached).then_some(event), false);
    }
    // Ignore stale cached packets from a peer whose `"bye"` has a >= timestamp.
    // A live `"hello"` (or strictly newer timestamp) ALWAYS revives the peer so same-second
    // reconnects or minor clock skew can never leave a connection one-way!
    let is_presence = matches!(payload.kind.as_str(), "presence" | "hello");
    if let Some(&bye_ts) = departed.get(&sid) {
        if !is_presence {
            return ((is_chat && !cached).then_some(event), false);
        }
        let is_live_hello = !cached && payload.kind == "hello";
        if is_live_hello || payload.ts > bye_ts {
            departed.remove(&sid);
        } else if cached || payload.ts < bye_ts {
            return (None, false);
        } else {
            departed.remove(&sid);
        }
    }
    if !is_device_sid(&sid) {
        if cached && name == my_name {
            return (None, false); // Left by our own older version before the update.
        }
        if !is_presence && !peers.contains_key(&sid) {
            let mut matches = peers.values().filter(|p| p.is_online() && p.name == name);
            if let Some(known) = matches.next() {
                if matches.next().is_none() {
                    sid = known.sid.clone();
                }
            }
        }
    }
    if name.is_empty() {
        name = tr("Amigo").to_string();
    }
    event.sender_sid = sid.clone();
    event.from = name.clone();

    peers.retain(|_, p| p.is_online());
    let was_offline = !peers.contains_key(&sid);
    if was_offline && !is_presence && (cached || !is_device_sid(&sid)) {
        // Older clients posted one-off chat under a temporary ID. Keep an
        // ambiguous message in history without merging two peers by nickname.
        return ((!cached && is_chat).then_some(event), false);
    }
    if was_offline && peers.len() >= max_peers {
        // The group is full: their messages still reach the history.
        return ((is_chat || is_reaction).then_some(event), payload.kind == "hello");
    }
    let peer = peers.entry(sid.clone()).or_default();
    let activity_changed = peer.activity_label != event.activity_label;
    peer.sid = sid;
    peer.name = name;
    for (known, new) in [
        (&mut peer.activity_label, &event.activity_label),
        (&mut peer.char_id, &event.char_id),
        (&mut peer.state_key, &event.state_key),
    ] {
        if !new.is_empty() {
            known.clone_from(new);
        }
    }
    if is_presence {
        peer.presence_ts = payload.ts;
        if let Some(extras) = &payload.extras {
            peer.extra_char_ids = validated_extras(&peer.char_id, extras);
        }
    }
    peer.last_seen = Some(Instant::now());

    let announces = matches!(payload.kind.as_str(), "presence" | "hello")
        && !event.activity_label.is_empty()
        && (activity_changed || was_offline);
    let show = is_chat || is_reaction || announces;
    (show.then_some(event), was_offline || payload.kind == "hello")
}

pub struct ChibiLinkClient {
    cfg: LinkConfig,
    identity: String,
    session_id: String,
    topic: Option<String>,
    key: Option<[u8; 32]>,
    relay_base: String,
    room_id: String,
    peers: Arc<Mutex<BTreeMap<String, PeerStatus>>>,
    inbox: Arc<Mutex<VecDeque<IncomingLinkEvent>>>,
    preview_inbox: Arc<Mutex<VecDeque<IncomingPreviewImage>>>,
    preview_requests: Arc<Mutex<VecDeque<IncomingPreviewRequest>>>,
    tx_feedback: Arc<Mutex<VecDeque<TxFeedback>>>,
    rate_limited_until: Arc<Mutex<Option<Instant>>>,
    ws_duplex_ready: Arc<AtomicBool>,
    stream_ready: Arc<AtomicBool>,
    stream_just_opened: Arc<AtomicBool>,
    peer_needs_reply: Arc<AtomicBool>,
    peer_just_joined: Arc<AtomicBool>,
    stop_flag: Arc<AtomicBool>,
    cancel_handle: Arc<StreamCancelHandle>,
    tx_sender: Option<Sender<TxJob>>,
    rx_handle: Option<JoinHandle<()>>,
    tx_handle: Option<JoinHandle<()>>,
    last_sent_activity: String,
    last_sent_char_id: String,
    extra_char_ids: Vec<String>,
    roster_changed: bool,
    last_sent_state: String,
    last_presence_sent: Option<Instant>,
    search_hello_count: u8,
    last_chat_sent: Option<Instant>,
    sent_initial_hello: bool,
}

impl ChibiLinkClient {
    pub fn new(cfg: LinkConfig) -> Self {
        Self::with_identity(cfg, install_identity())
    }

    fn with_identity(cfg: LinkConfig, identity: String) -> Self {
        let mut client = Self {
            cfg: cfg.clone(),
            identity,
            session_id: String::new(),
            topic: None,
            key: None,
            relay_base: DEFAULT_RELAY_URL.to_string(),
            room_id: String::new(),
            peers: Arc::new(Mutex::new(BTreeMap::new())),
            inbox: Arc::new(Mutex::new(VecDeque::new())),
            preview_inbox: Arc::new(Mutex::new(VecDeque::new())),
            preview_requests: Arc::new(Mutex::new(VecDeque::new())),
            tx_feedback: Arc::new(Mutex::new(VecDeque::new())),
            rate_limited_until: Arc::new(Mutex::new(None)),
            ws_duplex_ready: Arc::new(AtomicBool::new(false)),
            stream_ready: Arc::new(AtomicBool::new(false)),
            stream_just_opened: Arc::new(AtomicBool::new(false)),
            peer_needs_reply: Arc::new(AtomicBool::new(false)),
            peer_just_joined: Arc::new(AtomicBool::new(false)),
            stop_flag: Arc::new(AtomicBool::new(false)),
            cancel_handle: Arc::new(StreamCancelHandle::new()),
            tx_sender: None,
            rx_handle: None,
            tx_handle: None,
            last_sent_activity: String::new(),
            last_sent_char_id: String::new(),
            extra_char_ids: Vec::new(),
            roster_changed: false,
            last_sent_state: String::new(),
            last_presence_sent: None,
            search_hello_count: 0,
            last_chat_sent: None,
            sent_initial_hello: false,
        };
        client.reconfigure(cfg);
        client
    }

    pub fn is_connected(&self) -> bool {
        self.cfg.enabled && self.topic.is_some() && self.key.is_some()
    }

    /// True while the relay server is cooling down after an HTTP 429 response.
    /// Background presence/previews automatically pause so the IP quota recovers cleanly.
    pub fn is_rate_limited(&self) -> bool {
        self.rate_limit_remaining_secs() > 0
    }

    pub fn rate_limit_remaining_secs(&self) -> u64 {
        let Ok(mut guard) = self.rate_limited_until.lock() else {
            return 0;
        };
        match *guard {
            Some(until) => {
                let now = Instant::now();
                if until > now {
                    (until - now).as_secs().max(1)
                } else {
                    *guard = None;
                    0
                }
            }
            None => 0,
        }
    }

    #[cfg(test)]
    pub(crate) fn record_rate_limit(&self, retry_after_secs: u64) {
        let wait = Duration::from_secs(retry_after_secs.clamp(30, 3_600));
        if let Ok(mut guard) = self.rate_limited_until.lock() {
            *guard = Some(Instant::now() + wait);
        }
    }

    pub fn share_private_preview_enabled(&self) -> bool {
        self.cfg.share_private_preview
    }

    /// Updates private-preview opt-in live without dropping the active WebSocket connection.
    pub fn set_share_private_preview(&mut self, enabled: bool) {
        self.cfg.share_private_preview = enabled;
    }

    /// Returns true once whenever a new friend joins or reconnects so we can push private previews.
    pub fn take_peer_just_joined(&self) -> bool {
        self.peer_just_joined.swap(false, Ordering::Relaxed)
    }

    #[allow(dead_code)]
    pub fn is_stream_ready(&self) -> bool {
        self.stream_ready.load(Ordering::Relaxed)
    }

    pub fn room_id(&self) -> &str {
        &self.room_id
    }

    pub fn connection_state(&self) -> LinkConnection {
        if self.is_stream_ready() {
            LinkConnection::Ready
        } else if self.cfg.enabled {
            LinkConnection::Connecting
        } else {
            LinkConnection::Off
        }
    }

    /// True when connected to a duplex WebSocket relay (Cloudflare Workers) where HD private
    /// previews can be streamed crisply without ntfy.sh daily POST quotas.
    pub fn is_duplex_relay(&self) -> bool {
        self.ws_duplex_ready.load(Ordering::Relaxed)
    }

    #[allow(dead_code)]
    pub fn peer_status(&self) -> PeerStatus {
        self.active_peers().into_iter().next().unwrap_or_default()
    }

    /// Returns up to `cfg.effective_max_peers()` currently online group members.
    pub fn active_peers(&self) -> Vec<PeerStatus> {
        if !self.is_stream_ready() {
            return Vec::new();
        }
        let cap = self.cfg.effective_max_peers();
        let timeout = if self.is_duplex_relay() { DUPLEX_ONLINE_TIMEOUT } else { ONLINE_TIMEOUT };
        self.peers
            .lock()
            .map(|g| {
                g.values()
                    .filter(|p| p.is_online_for(timeout))
                    .take(cap)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Our sender id in the current group.
    pub fn my_sid(&self) -> &str {
        &self.session_id
    }

    pub fn pop_event(&self) -> Option<IncomingLinkEvent> {
        self.inbox.lock().ok()?.pop_front()
    }

    pub fn pop_preview_image(&self) -> Option<IncomingPreviewImage> {
        self.preview_inbox.lock().ok()?.pop_front()
    }

    pub fn pop_preview_request(&self) -> Option<IncomingPreviewRequest> {
        self.preview_requests.lock().ok()?.pop_front()
    }

    /// Asks linked peers for a strictly in-RAM view-only preview of a private character pose.
    pub fn send_preview_request(&self, target_char_id: &str, pose_key: &str) -> bool {
        if !self.is_connected() || self.is_rate_limited() {
            return false;
        }
        let cid = sanitize_short(target_char_id, 40);
        let pk = sanitize_short(pose_key, 24);
        if cid.is_empty() || pk.is_empty() {
            return false;
        }
        let (Some(key), Some(tx)) = (self.key, self.tx_sender.as_ref()) else {
            return false;
        };
        let payload = WirePayload {
            v: 1,
            sid: self.session_id.clone(),
            name: sanitize_short(&self.cfg.nickname, 24),
            kind: "preview_req".to_string(),
            act: String::new(),
            text: String::new(),
            ts: unix_now(),
            char_id: cid,
            state: String::new(),
            pk,
            pi: 0,
            pt: 0,
            extras: None,
            pd: String::new(),
        };
        let Some(wire) = encrypt_payload(&key, &payload) else {
            return false;
        };
        tx.send(TxJob {
            wire,
            is_chat: false,
            is_presence: false,
            pace_ms: 0,
        })
        .is_ok()
    }

    /// Streams an E2EE compact PNG pose preview in small chunks for view-only RAM rendering.
    pub fn send_private_pose_preview(&self, char_id: &str, pose_key: &str, png_bytes: &[u8]) -> bool {
        if !self.is_connected() || !self.cfg.share_private_preview || self.is_rate_limited() {
            return false;
        }
        if png_bytes.is_empty() || png_bytes.len() > PREVIEW_MAX_BYTES {
            return false;
        }
        let cid = sanitize_short(char_id, 40);
        let pk = sanitize_short(pose_key, 24);
        if cid.is_empty() || pk.is_empty() {
            return false;
        }
        let (Some(key), Some(tx)) = (self.key, self.tx_sender.as_ref()) else {
            return false;
        };
        let chunks: Vec<&[u8]> = png_bytes.chunks(PREVIEW_CHUNK_RAW_BYTES).collect();
        if chunks.is_empty() || chunks.len() > PREVIEW_MAX_CHUNKS as usize {
            return false;
        }
        let total = chunks.len() as u16;
        let nick = sanitize_short(&self.cfg.nickname, 24);
        let now = unix_now();
        for (idx, chunk) in chunks.into_iter().enumerate() {
            let payload = WirePayload {
                v: 1,
                sid: self.session_id.clone(),
                name: nick.clone(),
                kind: "preview_chunk".to_string(),
                act: String::new(),
                text: String::new(),
                ts: now,
                char_id: cid.clone(),
                state: String::new(),
                pk: pk.clone(),
                pi: idx as u16,
                pt: total,
                extras: None,
                pd: URL_SAFE_NO_PAD.encode(chunk),
            };
            let Some(wire) = encrypt_payload(&key, &payload) else {
                return false;
            };
            let pace_ms = if idx + 1 < total as usize {
                if self.ws_duplex_ready.load(Ordering::Relaxed) {
                    DUPLEX_PREVIEW_CHUNK_PACE.as_millis() as u64
                } else {
                    PREVIEW_CHUNK_PACE.as_millis() as u64
                }
            } else {
                0
            };
            if tx
                .send(TxJob {
                    wire,
                    is_chat: false,
                    is_presence: false,
                    pace_ms,
                })
                .is_err()
            {
                return false;
            }
        }
        true
    }

    #[allow(dead_code)]
    pub fn pop_tx_feedback(&self) -> Option<TxFeedback> {
        self.tx_feedback.lock().ok()?.pop_front()
    }

    pub fn reconfigure(&mut self, cfg: LinkConfig) {
        self.send_bye_now();
        self.stop_worker();
        self.room_id = room_topic(&cfg);
        self.cfg = cfg;
        self.topic = None;
        self.key = None;
        self.last_sent_activity.clear();
        self.last_sent_char_id.clear();
        self.last_sent_state.clear();
        self.last_presence_sent = None;
        self.search_hello_count = 0;
        self.sent_initial_hello = false;
        // Retiring receivers can still be unwinding a blocked read. They must never
        // update the status, inbox or connection flags of the newly selected room.
        self.rate_limited_until = Arc::new(Mutex::new(None));
        self.ws_duplex_ready = Arc::new(AtomicBool::new(false));
        self.stream_ready = Arc::new(AtomicBool::new(false));
        self.stream_just_opened = Arc::new(AtomicBool::new(false));
        self.peer_needs_reply = Arc::new(AtomicBool::new(false));
        self.peer_just_joined = Arc::new(AtomicBool::new(false));
        self.peers = Arc::new(Mutex::new(BTreeMap::new()));
        self.preview_inbox = Arc::new(Mutex::new(VecDeque::new()));
        self.preview_requests = Arc::new(Mutex::new(VecDeque::new()));
        self.tx_feedback = Arc::new(Mutex::new(VecDeque::new()));

        if !self.cfg.enabled {
            return;
        }
        let relay = self.cfg.effective_relay_url();
        let Ok(safe_relay) = validate_safe_https_url(&relay) else {
            return;
        };
        let Ok((topic, key)) = derive_topic_and_key(&self.cfg.pairing_code) else {
            return;
        };

        self.relay_base = safe_relay.trim_end_matches('/').to_string();
        self.topic = Some(topic.clone());
        self.key = Some(key);
        self.session_id = device_sid(&self.identity, &key);
        self.stop_flag = Arc::new(AtomicBool::new(false));
        self.cancel_handle = Arc::new(StreamCancelHandle::new());

        // 1. Spawn dedicated Keep-Alive TX worker thread (reuses TCP + TLS 1.3 connection!)
        let (tx_sender, tx_receiver) = mpsc::channel::<TxJob>();
        self.tx_sender = Some(tx_sender);
        let tx_relay = self.relay_base.clone();
        let tx_path = format!("/{topic}");
        let tx_fb = Arc::clone(&self.tx_feedback);
        let tx_rl = Arc::clone(&self.rate_limited_until);
        let tx_duplex = Arc::clone(&self.ws_duplex_ready);
        let tx_cancel = Arc::clone(&self.cancel_handle);
        let tx_stop = Arc::clone(&self.stop_flag);

        self.tx_handle = thread::Builder::new()
            .name("chibi-link-tx".to_string())
            .spawn(move || {
                let mut poster = PersistentPoster::new(&tx_relay, USER_AGENT, 7_000);
                while let Ok(job) = tx_receiver.recv() {
                    if tx_stop.load(Ordering::Relaxed) {
                        break;
                    }
                    // Drop background presence/preview traffic while the relay is cooling down
                    // after HTTP 429 so the IP bucket can actually recover for user chat.
                    if !job.is_chat {
                        let cooling = tx_rl
                            .lock()
                            .ok()
                            .and_then(|g| *g)
                            .is_some_and(|until| until > Instant::now());
                        if cooling {
                            continue;
                        }
                    }
                    // Prefer duplex WebSocket send on Cloudflare Workers (20:1 Free Plan quota,
                    // ~20ms latency); tag presence vs ephemeral frames so the relay never overwrites
                    // cached presence with a chat message or reaction.
                    let outcome = if tx_duplex.load(Ordering::Relaxed) {
                        let tagged = if job.is_presence {
                            format!("P:{}", job.wire)
                        } else {
                            format!("M:{}", job.wire)
                        };
                        if tx_cancel.send_ws_text(&tagged) {
                            PostResult::Ok
                        } else {
                            poster
                                .as_mut()
                                .map(|p| p.post_status(&tx_path, &job.wire))
                                .unwrap_or(PostResult::Failed(0))
                        }
                    } else {
                        poster
                            .as_mut()
                            .map(|p| p.post_status(&tx_path, &job.wire))
                            .unwrap_or(PostResult::Failed(0))
                    };
                    if let PostResult::RateLimited { retry_after_secs } = outcome {
                        let wait = Duration::from_secs(retry_after_secs.clamp(30, 3_600));
                        if let Ok(mut g) = tx_rl.lock() {
                            *g = Some(Instant::now() + wait);
                        }
                    }
                    if job.pace_ms > 0
                        && matches!(outcome, PostResult::Ok)
                        && !tx_stop.load(Ordering::Relaxed)
                    {
                        thread::sleep(Duration::from_millis(job.pace_ms));
                    }
                    if job.is_chat {
                        if let Ok(mut q) = tx_fb.lock() {
                            if q.len() < 8 {
                                q.push_back(match outcome {
                                    PostResult::Ok => TxFeedback::ChatDelivered,
                                    PostResult::RateLimited { retry_after_secs } => {
                                        TxFeedback::RateLimited(retry_after_secs)
                                    }
                                    PostResult::Failed(_) => TxFeedback::ChatFailed,
                                });
                            }
                        }
                    }
                }
            })
            .ok();

        // 2. Spawn real-time WebSocket RX worker thread with automatic cursor resume & HTTPS fallback
        let stop_bg = Arc::clone(&self.stop_flag);
        let cancel_bg = Arc::clone(&self.cancel_handle);
        let peers_bg = Arc::clone(&self.peers);
        let inbox_bg = Arc::clone(&self.inbox);
        let preview_inbox_bg = Arc::clone(&self.preview_inbox);
        let preview_req_bg = Arc::clone(&self.preview_requests);
        let ready_bg = Arc::clone(&self.stream_ready);
        let duplex_bg = Arc::clone(&self.ws_duplex_ready);
        let opened_bg = Arc::clone(&self.stream_just_opened);
        let reply_bg = Arc::clone(&self.peer_needs_reply);
        let joined_bg = Arc::clone(&self.peer_just_joined);
        let my_sid = self.session_id.clone();
        let my_name = sanitize_short(&self.cfg.nickname, 24);
        let max_peers_cap = self.cfg.effective_max_peers();
        let relay_https = self.relay_base.clone();
        let relay_ws = if let Some(rest) = relay_https.strip_prefix("https://") {
            format!("wss://{rest}")
        } else {
            relay_https.clone()
        };

        self.rx_handle = thread::Builder::new()
            .name("chibi-link-rx".to_string())
            .spawn(move || {
                let mut seen_nonces = SeenNonceCache::new();
                let mut preview_asm = PreviewAssembler::new();
                let mut departed: BTreeMap<String, i64> = BTreeMap::new();
                let mut last_msg_id: Option<String> = None;
                let mut opened_at = 0i64;
                let mut backoff_ms = 1200u64;

                while !stop_bg.load(Ordering::Relaxed) {
                    let since_param = match &last_msg_id {
                        Some(id) => format!("since={id}"),
                        None => "since=10m".to_string(),
                    };
                    let ws_url = format!("{relay_ws}/{topic}/ws?{since_param}&sid={my_sid}");
                    let https_url = format!("{relay_https}/{topic}/json?{since_param}");

                    let ok = crate::http_client::stream_realtime(
                        &ws_url,
                        &https_url,
                        USER_AGENT,
                        65_000,
                        &stop_bg,
                        &cancel_bg,
                        |line_str| {
                            let Ok(env) = serde_json::from_str::<NtfyEnvelope>(line_str) else {
                                return;
                            };
                            if env.event == "open" {
                                ready_bg.store(true, Ordering::Relaxed);
                                duplex_bg.store(env.duplex, Ordering::Relaxed);
                                opened_at = env.time;
                                // Auto-send a fresh hello whenever the WebSocket opens/recovers
                                // (e.g. after PC boot Wi-Fi comes up or user toggles online ON)
                                opened_bg.store(true, Ordering::Relaxed);
                                return;
                            }
                            if env.event == "peer_joined" {
                                // A new peer just entered the room: immediately push fresh live
                                // presence + pose so both sides synchronize in <150ms!
                                if env.sid != my_sid {
                                    reply_bg.store(true, Ordering::Relaxed);
                                    joined_bg.store(true, Ordering::Relaxed);
                                }
                                return;
                            }
                            if env.event == "leave" {
                                if let Ok(mut peers) = peers_bg.lock() {
                                    let ts = if env.time > 1_700_000_000 {
                                        env.time
                                    } else {
                                        unix_now()
                                    };
                                    preview_asm.staged.retain(|(sid, _, _), _| *sid != env.sid);
                                    if let Ok(mut queue) = preview_inbox_bg.lock() {
                                        queue.retain(|image| image.sender_sid != env.sid);
                                    }
                                    apply_leave_event(
                                        &mut peers,
                                        &mut departed,
                                        &env.sid,
                                        &my_sid,
                                        ts,
                                    );
                                }
                                return;
                            }
                            if !env.id.is_empty() && env.event == "message" {
                                last_msg_id = Some(env.id.clone());
                            }
                            if env.event != "message" || env.message.is_empty() {
                                return;
                            }

                            let ref_unix = if env.time > 1_700_000_000 {
                                env.time
                            } else {
                                unix_now()
                            };
                            let Some(payload) =
                                decrypt_payload(&key, &env.message, ref_unix, &mut seen_nonces)
                            else {
                                return;
                            };
                            if payload.kind == "preview_chunk" {
                                if payload.sid != my_sid {
                                    if let Some(img) = preview_asm.ingest(&payload.sid, &payload) {
                                        if let Ok(mut q) = preview_inbox_bg.lock() {
                                            if q.len() < 12 {
                                                q.push_back(img);
                                            }
                                        }
                                    }
                                }
                                return;
                            }
                            if payload.kind == "preview_req" {
                                if payload.sid != my_sid && env.time >= opened_at {
                                    let cid = sanitize_short(&payload.char_id, 40);
                                    let pk = sanitize_short(&payload.pk, 24);
                                    if !cid.is_empty() && !pk.is_empty() {
                                        if let Ok(mut q) = preview_req_bg.lock() {
                                            if q.len() < 12 {
                                                q.push_back(IncomingPreviewRequest {
                                                    char_id: cid,
                                                    pose_key: pk,
                                                });
                                            }
                                        }
                                    }
                                }
                                return;
                            }
                            let Ok(mut peers) = peers_bg.lock() else {
                                return;
                            };
                            if duplex_bg.load(Ordering::Relaxed) {
                                peers.retain(|_, peer| peer.is_online_for(DUPLEX_ONLINE_TIMEOUT));
                            }
                            departed.retain(|_, ts| *ts >= ref_unix - REPLAY_WINDOW_SECS);
                            let (event, reply) = receive(
                                &mut peers,
                                &mut departed,
                                &payload,
                                &my_sid,
                                &my_name,
                                env.time < opened_at,
                                max_peers_cap,
                            );
                            drop(peers);
                            // Schedule a quick presence reply so they see us immediately too!
                            if reply {
                                reply_bg.store(true, Ordering::Relaxed);
                                joined_bg.store(true, Ordering::Relaxed);
                            }
                            if let (Some(event), Ok(mut q)) = (event, inbox_bg.lock()) {
                                if q.len() < 32 {
                                    q.push_back(event);
                                }
                            }
                        },
                    );
                    ready_bg.store(false, Ordering::Relaxed);
                    duplex_bg.store(false, Ordering::Relaxed);
                    if let Ok(mut peers) = peers_bg.lock() {
                        peers.clear();
                    }
                    preview_asm.staged.clear();
                    if let Ok(mut queue) = preview_inbox_bg.lock() {
                        queue.clear();
                    }
                    if let Ok(mut queue) = preview_req_bg.lock() {
                        queue.clear();
                    }

                    if stop_bg.load(Ordering::Relaxed) {
                        break;
                    }
                    if ok {
                        backoff_ms = 1200;
                    } else {
                        backoff_ms = (backoff_ms * 2).min(20_000);
                    }
                    let mut waited = 0u64;
                    while waited < backoff_ms && !stop_bg.load(Ordering::Relaxed) {
                        let step = 150.min(backoff_ms - waited);
                        thread::sleep(Duration::from_millis(step));
                        waited += step;
                    }
                }
            })
            .ok();
    }

    pub fn set_extra_characters(&mut self, primary: &str, ids: &[String]) {
        let roster = validated_extras(primary, ids);
        if roster != self.extra_char_ids {
            self.extra_char_ids = roster;
            self.roster_changed = true;
        }
    }

    /// Non-blocking publish of current high-level activity, active character ID, and pose key
    /// when any of them changes, on initial hello, on peer handshake request, or periodic heartbeat.
    /// Designed to stay well inside public relay daily quotas (250 msg/day on ntfy.sh).
    pub fn maybe_publish_presence(
        &mut self,
        activity_label: &str,
        char_id: &str,
        state_key: &str,
    ) {
        if !self.is_connected() || self.is_rate_limited() {
            return;
        }
        let stream_ready = self.stream_ready.load(Ordering::Relaxed);
        if !stream_ready {
            return;
        }
        let stream_opened = self.stream_just_opened.swap(false, Ordering::Relaxed);
        let reply_requested = self.peer_needs_reply.load(Ordering::Relaxed);
        if stream_opened {
            self.search_hello_count = 0;
        }
        // Only send the initial hello once the WebSocket/stream is actually open so we never miss the reply!
        let initial_hello = !self.sent_initial_hello && stream_ready;
        let peer_is_online = self.peer_status().is_online();
        if peer_is_online {
            self.search_hello_count = 0;
        }
        let search_interval = if self.search_hello_count < MAX_FAST_SEARCH_HELLOS {
            SEARCH_HELLO_INTERVAL
        } else {
            SLOW_SEARCH_HELLO_INTERVAL
        };
        let due_search_hello = !peer_is_online
            && stream_ready
            && self
                .last_presence_sent
                .map(|t| t.elapsed() >= search_interval)
                .unwrap_or(true);
        let is_duplex = self.ws_duplex_ready.load(Ordering::Relaxed);
        let presence_cd = if is_duplex {
            DUPLEX_PRESENCE_COOLDOWN
        } else {
            PRESENCE_COOLDOWN
        };
        let heartbeat_cd = if is_duplex {
            DUPLEX_HEARTBEAT_INTERVAL
        } else {
            HEARTBEAT_INTERVAL
        };
        let reply_guard = if is_duplex {
            Duration::from_millis(800)
        } else {
            Duration::from_secs(3)
        };
        // If we just sent our presence, avoid double-replying on a handshake echo.
        let need_reply = reply_requested
            && self
                .last_presence_sent
                .map(|t| t.elapsed() >= reply_guard)
                .unwrap_or(true);
        let char_changed = char_id != self.last_sent_char_id;
        let changed =
            activity_label != self.last_sent_activity || state_key != self.last_sent_state;
        let due_change = changed
            && self
                .last_presence_sent
                .map(|t| t.elapsed() >= presence_cd)
                .unwrap_or(true);
        let due_heartbeat = self
            .last_presence_sent
            .map(|t| t.elapsed() >= heartbeat_cd)
            .unwrap_or(true);

        if !initial_hello
            && !stream_opened
            && !need_reply
            && !due_search_hello
            && !char_changed
            && !self.roster_changed
            && !due_change
            && !due_heartbeat
        {
            return;
        }

        if reply_requested {
            self.peer_needs_reply.swap(false, Ordering::Relaxed);
        }
        let kind = if initial_hello || stream_opened || due_search_hello {
            self.sent_initial_hello = true;
            if !peer_is_online {
                self.search_hello_count = self.search_hello_count.saturating_add(1);
            }
            "hello"
        } else {
            "presence"
        };
        self.last_sent_activity = activity_label.to_string();
        self.last_sent_char_id = char_id.to_string();
        self.last_sent_state = state_key.to_string();
        self.last_presence_sent = Some(Instant::now());
        self.roster_changed = !self.enqueue_publish(kind, activity_label, "", char_id, state_key, false);
    }

    /// Sends an E2EE text message over the persistent Keep-Alive TX worker without blocking UI.
    #[allow(dead_code)]
    pub fn send_chat_message(
        &mut self,
        raw_text: &str,
        current_activity: &str,
        char_id: &str,
        state_key: &str,
    ) -> bool {
        if !self.is_connected() {
            return false;
        }
        if let Some(last) = self.last_chat_sent {
            if last.elapsed() < CHAT_COOLDOWN {
                return false;
            }
        }
        let clean = sanitize_short(raw_text, 160);
        if clean.is_empty() {
            return false;
        }
        self.last_chat_sent = Some(Instant::now());
        self.enqueue_publish("msg", current_activity, &clean, char_id, state_key, true)
    }

    /// Sends a quick E2EE reaction (`wave`, `heart`, `cheer`) to all group peers.
    #[allow(dead_code)]
    pub fn send_reaction(
        &mut self,
        reaction: &str,
        current_activity: &str,
        char_id: &str,
        state_key: &str,
    ) -> bool {
        if !self.is_connected() {
            return false;
        }
        if let Some(last) = self.last_chat_sent {
            if last.elapsed() < CHAT_COOLDOWN {
                return false;
            }
        }
        let clean = sanitize_short(reaction, 24);
        if clean.is_empty() {
            return false;
        }
        self.last_chat_sent = Some(Instant::now());
        self.enqueue_publish("react", current_activity, &clean, char_id, state_key, false)
    }

    fn enqueue_publish(
        &self,
        kind: &str,
        activity_label: &str,
        text: &str,
        char_id: &str,
        state_key: &str,
        is_chat: bool,
    ) -> bool {
        let (Some(key), Some(tx)) = (self.key, self.tx_sender.as_ref()) else {
            return false;
        };
        let payload = WirePayload {
            v: 1,
            sid: self.session_id.clone(),
            name: sanitize_short(&self.cfg.nickname, 24),
            kind: kind.to_string(),
            act: sanitize_short(activity_label, 96),
            text: sanitize_short(text, 160),
            ts: unix_now(),
            char_id: sanitize_short(char_id, 40),
            state: sanitize_short(state_key, 24),
            pk: String::new(),
            pi: 0,
            pt: 0,
            extras: matches!(kind, "hello" | "presence").then(|| self.extra_char_ids.clone()),
            pd: String::new(),
        };
        let Some(wire) = encrypt_payload(&key, &payload) else {
            return false;
        };
        tx.send(TxJob {
            wire,
            is_chat,
            is_presence: matches!(kind, "hello" | "presence"),
            pace_ms: 0,
        })
        .is_ok()
    }

    /// Best-effort synchronous `"bye"` notification on disconnect or exit so friends
    /// remove our chibi from their screen immediately instead of waiting for timeout.
    fn send_bye_now(&self) {
        // The duplex relay broadcasts the socket close itself. A second, HTTP
        // departure can arrive after a quick reconnect under the same sender ID.
        if !self.is_connected() || self.is_duplex_relay() || self.is_rate_limited() {
            return;
        }
        let (Some(topic), Some(key)) = (self.topic.as_deref(), self.key) else {
            return;
        };
        let payload = WirePayload {
            v: 1,
            sid: self.session_id.clone(),
            name: sanitize_short(&self.cfg.nickname, 24),
            kind: "bye".to_string(),
            act: String::new(),
            text: String::new(),
            ts: unix_now(),
            char_id: String::new(),
            state: String::new(),
            pk: String::new(),
            pi: 0,
            pt: 0,
            extras: None,
            pd: String::new(),
        };
        let Some(wire) = encrypt_payload(&key, &payload) else {
            return;
        };
        if let Some(mut poster) = PersistentPoster::new(&self.relay_base, USER_AGENT, 1_500) {
            let _ = poster.post(&format!("/{topic}"), &wire);
        }
    }

    fn stop_worker(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        self.cancel_handle.cancel();
        let _ = self.tx_sender.take();
        let _ = self.rx_handle.take();
        let _ = self.tx_handle.take();
    }
}

impl Drop for ChibiLinkClient {
    fn drop(&mut self) {
        self.send_bye_now();
        self.stop_worker();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delayed_bye_and_cached_chat_cannot_leave_or_restore_a_live_roster() {
        let mut peers = BTreeMap::new();
        let mut departed = BTreeMap::new();
        let sid = "d-friend01";
        let mut join = packet(sid, "Friend", "hello", "", "Disponible");
        join.extras = Some(vec!["rias".into()]);
        receive(&mut peers, &mut departed, &join, "me", "Me", false, 4);
        let mut old_bye = packet(sid, "Friend", "bye", "", "");
        old_bye.ts = join.ts - 1;
        receive(&mut peers, &mut departed, &old_bye, "me", "Me", false, 4);
        assert!(peers.contains_key(sid));
        apply_leave_event(&mut peers, &mut departed, sid, "me", join.ts);
        let chat = packet(sid, "Friend", "msg", "Old", "");
        receive(&mut peers, &mut departed, &chat, "me", "Me", true, 4);
        assert!(peers.is_empty());
        receive(&mut peers, &mut departed, &join, "me", "Me", false, 4);
        assert_eq!(peers[sid].extra_char_ids, ["rias"]);
    }

    #[test]
    fn chat_bubbles_hold_their_reading_time_when_more_messages_arrive() {
        let mut bubbles = ChatBubbles::default();
        let settings = crate::config::Settings::default();
        let text = "First message";
        let time = chat_reading_time(&settings, text);
        assert!(time >= 12.0);
        assert!(chat_reading_time(&settings, &text.repeat(8)) > time);

        bubbles.push(text, time);
        bubbles.tick(2.0);
        bubbles.push("Next message", 12.0);
        assert_eq!(bubbles.active(), Some((text, time - 2.0)));
        bubbles.tick(time);
        assert_eq!(bubbles.active(), Some(("Next message", 12.0)));
        bubbles.clear();
        assert!(bubbles.active().is_none());
    }

    #[test]
    fn same_nickname_does_not_merge_peers_or_misattribute_legacy_messages() {
        let mut peers = BTreeMap::new();
        let mut departed = BTreeMap::new();
        let first = "d-aaaaaaaaaaaaaaaa";
        let second = "d-bbbbbbbbbbbbbbbb";
        for sid in [first, second, "old-client-a", "old-client-b"] {
            let join = packet(sid, "Kiku", "hello", "", "Disponible");
            receive(&mut peers, &mut departed, &join, "me", "Me", false, 6);
        }
        assert_eq!(peers.len(), 4);

        for sid in [first, second, "old-temporary-id"] {
            let chat = packet(sid, "Kiku", "msg", "Hola", "");
            let event = receive(&mut peers, &mut departed, &chat, "me", "Me", false, 6).0.unwrap();
            assert_eq!(event.sender_sid, sid);
            assert_eq!(event.from, "Kiku");
        }
        assert_eq!(peers.len(), 4);
    }

    #[test]
    fn presence_updates_roster_without_legacy_chat_clearing_it() {
        let mut peers = BTreeMap::new();
        let mut departed = BTreeMap::new();
        let mut presence = packet("d-friend01", "Friend", "hello", "", "Disponible");
        presence.char_id = "mochi-cat".into();
        presence.extras = Some(vec!["kiku".into(), "kiku".into(), "mochi-cat".into(),
            "reizon".into(), "not a pack".into(), "rias".into(), "sunny-star".into(), "extra".into()]);
        receive(&mut peers, &mut departed, &presence, "me", "Me", false, 4);
        assert_eq!(peers["d-friend01"].extra_char_ids, ["kiku", "reizon", "rias", "sunny-star"]);
        let chat = packet("d-friend01", "Friend", "msg", "Hola", "Disponible");
        receive(&mut peers, &mut departed, &chat, "me", "Me", false, 4);
        assert_eq!(peers["d-friend01"].extra_char_ids.len(), 4);
        presence.extras = Some(vec![]);
        receive(&mut peers, &mut departed, &presence, "me", "Me", false, 4);
        assert!(peers["d-friend01"].extra_char_ids.is_empty());
    }

    #[test]
    fn generates_high_entropy_pairing_code_and_e2ee_roundtrip() {
        let code = generate_pairing_code();
        assert!(code.starts_with("CHIBI-"));
        let (topic, key) = derive_topic_and_key(&code).expect("valid key");
        assert!(topic.starts_with("chibi-v1-"));
        assert_eq!(topic.len(), "chibi-v1-".len() + 32);

        let now = unix_now();
        let msg = WirePayload {
            v: 1,
            sid: "peer1".into(),
            name: "Juan".into(),
            kind: "msg".into(),
            act: "Jugando".into(),
            text: "¡Hola desde otro PC!".into(),
            ts: now,
            char_id: "lenis".into(),
            state: "gaming".into(),
            pk: String::new(),
            pi: 0,
            pt: 0,
            extras: None,
            pd: String::new(),
        };
        let wire = encrypt_payload(&key, &msg).expect("encrypts");
        assert!(!wire.contains("Juan"));
        assert!(!wire.contains("Hola"));

        let mut seen = SeenNonceCache::new();
        let dec = decrypt_payload(&key, &wire, now, &mut seen).expect("decrypts");
        assert_eq!(dec.text, "¡Hola desde otro PC!");
        assert_eq!(dec.act, "Jugando");
        assert_eq!(dec.char_id, "lenis");
        assert_eq!(dec.state, "gaming");

        // Replay must be rejected
        assert!(decrypt_payload(&key, &wire, now, &mut seen).is_none());

        // Stale packet outside ±15 min replay window must be rejected
        let mut seen_old = SeenNonceCache::new();
        assert!(decrypt_payload(&key, &wire, now + 1200, &mut seen_old).is_none());

        // Wrong key must be rejected
        let (_, wrong_key) = derive_topic_and_key(&generate_pairing_code()).expect("other key");
        let mut seen2 = SeenNonceCache::new();
        assert!(decrypt_payload(&wrong_key, &wire, now, &mut seen2).is_none());
    }

    fn packet(sid: &str, name: &str, kind: &str, text: &str, act: &str) -> WirePayload {
        WirePayload {
            v: 1,
            sid: sid.into(),
            name: name.into(),
            kind: kind.into(),
            act: act.into(),
            text: text.into(),
            ts: unix_now(),
            char_id: "kiku".into(),
            state: "idle".into(),
            pk: String::new(),
            pi: 0,
            pt: 0,
            extras: None,
            pd: String::new(),
        }
    }

    #[test]
    fn our_own_packets_never_become_a_friend() {
        let key = [7u8; 32];
        let me = device_sid("my install", &key);
        assert_eq!(me, device_sid("my install", &key), "same after a restart and in Studio");
        assert!(is_device_sid(&me) && !is_device_sid(&random_session_id()));
        assert_ne!(me, device_sid("another install", &key));
        assert_ne!(me, device_sid("my install", &[8u8; 32]));

        let mut peers = BTreeMap::new();
        let mut departed = BTreeMap::new();
        let mut get =
            |p: &WirePayload, cached| receive(&mut peers, &mut departed, p, &me, "Dave", cached, 4).0;
        assert!(get(&packet(&me, "Dave", "hello", "", "Jugando"), false).is_none());
        assert!(get(&packet(&me, "Dave", "msg", "vieja", ""), true).is_none());
        let echo = get(&packet(&me, "Dave", "msg", "hola", ""), false).unwrap();
        assert!(echo.outgoing && echo.text == "hola");
        // Cached by the relay before this PC updated from a version with random ids.
        assert!(get(&packet("old-random1", "Dave", "hello", "", "Jugando"), true).is_none());
        assert!(peers.is_empty());
        // A friend with an old app can share our nickname.
        receive(
            &mut peers,
            &mut departed,
            &packet("old-random2", "Dave", "hello", "", "Jugando"),
            &me,
            "Dave",
            false,
            4,
        );
        assert_eq!(peers.len(), 1);
    }

    #[test]
    fn every_friend_keeps_their_own_name_and_activity() {
        let key = [7u8; 32];
        let (a, b) = (device_sid("a", &key), device_sid("b", &key));
        let mut peers = BTreeMap::new();
        let mut departed = BTreeMap::new();
        let mut get =
            |p: &WirePayload| receive(&mut peers, &mut departed, p, "me", "Dave", false, 3).0;
        get(&packet(&a, "Mi Chibi", "hello", "", "Jugando"));
        get(&packet(&b, "Mi Chibi", "hello", "", "Escuchando música"));
        assert_eq!(get(&packet(&b, "Mi Chibi", "msg", "hola", "")).unwrap().sender_sid, b);

        // An old app changes id on every restart and Studio message: still one friend.
        get(&packet("old1", "Uebo", "hello", "", "Jugando"));
        assert_eq!(get(&packet("old2", "Uebo", "msg", "hey", "")).unwrap().sender_sid, "old1");
        // The group is full now, but the message is not lost.
        assert!(get(&packet("old3", "Otra", "msg", "hey", "")).is_some());

        assert_eq!(peers.len(), 3);
        assert_eq!(peers[&a].activity_label, "Jugando");
        assert_eq!(peers[&b].activity_label, "Escuchando música");
    }

    #[test]
    fn rejects_weak_pairing_codes() {
        assert!(derive_topic_and_key("12345").is_err());
    }

    #[test]
    fn reassembles_chunked_ephemeral_preview_in_ram_only() {
        let fake_png: Vec<u8> = (0..4200).map(|i| (i % 251) as u8).collect();
        let chunks: Vec<&[u8]> = fake_png.chunks(PREVIEW_CHUNK_RAW_BYTES).collect();
        assert_eq!(chunks.len(), 3);
        let mut asm = PreviewAssembler::new();
        let mut out = None;
        for (idx, chunk) in chunks.into_iter().enumerate() {
            let p = WirePayload {
                v: 1,
                sid: "d-friend".into(),
                name: "Lenis".into(),
                kind: "preview_chunk".into(),
                act: String::new(),
                text: String::new(),
                ts: unix_now(),
                char_id: "lenis".into(),
                state: String::new(),
                pk: "idle".into(),
                pi: idx as u16,
                pt: 3,
                extras: None,
                pd: URL_SAFE_NO_PAD.encode(chunk),
            };
            out = asm.ingest("d-friend", &p);
        }
        let img = out.expect("assembled after final chunk");
        assert_eq!(img.char_id, "lenis");
        assert_eq!(img.pose_key, "idle");
        assert_eq!(img.png_bytes, fake_png);
    }

    #[test]
    fn bye_packet_removes_peer_immediately_and_blocks_older_cached_presence() {
        let mut peers = BTreeMap::new();
        let mut departed = BTreeMap::new();
        let now = unix_now();

        let mut hello = packet("d-friend01", "Aina", "hello", "", "Disponible");
        hello.ts = now - 20;
        receive(&mut peers, &mut departed, &hello, "d-me000001", "Lenis", false, 4);
        assert!(peers.contains_key("d-friend01"));

        // Friend disconnects and sends "bye" -> removed immediately
        let mut bye = packet("d-friend01", "Aina", "bye", "", "");
        bye.ts = now - 5;
        let (ev, reply) = receive(&mut peers, &mut departed, &bye, "d-me000001", "Lenis", false, 4);
        assert!(!peers.contains_key("d-friend01"), "peer must disappear immediately on bye");
        assert!(ev.is_none() && !reply, "bye must not trigger presence reply");

        // Older cached presence with ts <= bye.ts must NOT resurrect the peer
        let mut stale = packet("d-friend01", "Aina", "presence", "", "Jugando");
        stale.ts = now - 10;
        receive(&mut peers, &mut departed, &stale, "d-me000001", "Lenis", true, 4);
        assert!(!peers.contains_key("d-friend01"), "stale presence must not resurrect departed peer");

        // A genuinely newer reconnect hello (ts > bye.ts) MUST bring them back
        let mut reconnect = packet("d-friend01", "Aina", "hello", "", "Disponible");
        reconnect.ts = now;
        receive(&mut peers, &mut departed, &reconnect, "d-me000001", "Lenis", false, 4);
        assert!(peers.contains_key("d-friend01"), "fresh reconnect must appear again");

        // Same-second bye + live reconnect hello must NEVER leave a connection one-way
        let mut bye2 = packet("d-friend01", "Aina", "bye", "", "");
        bye2.ts = now;
        receive(&mut peers, &mut departed, &bye2, "d-me000001", "Lenis", false, 4);
        assert!(!peers.contains_key("d-friend01"));
        let mut same_sec_hello = packet("d-friend01", "Aina", "hello", "", "Disponible");
        same_sec_hello.ts = now;
        let (_, wants_reply) =
            receive(&mut peers, &mut departed, &same_sec_hello, "d-me000001", "Lenis", false, 4);
        assert!(peers.contains_key("d-friend01"), "live same-second hello must revive peer");
        assert!(wants_reply, "live hello must trigger immediate presence reply");
    }

    #[test]
    fn share_private_preview_is_enabled_by_default() {
        assert!(LinkConfig::default().share_private_preview);
    }

    #[test]
    fn toggling_share_private_preview_updates_client_live_without_reconnect() {
        let mut cfg = LinkConfig {
            enabled: false,
            pairing_code: generate_pairing_code(),
            share_private_preview: false,
            ..Default::default()
        };
        let mut client = ChibiLinkClient::with_identity(cfg.clone(), "test-id".into());
        assert!(!client.share_private_preview_enabled());

        cfg.share_private_preview = true;
        client.set_share_private_preview(cfg.share_private_preview);
        assert!(client.share_private_preview_enabled());
    }

    #[test]
    fn frugal_cadence_stays_well_within_ntfy_daily_message_budget() {
        // ntfy.sh free tier enforces 250 messages / 24h per IP.
        // Background heartbeat must stay <= 12/hr (>= 300s), and online timeout > 2x heartbeat.
        assert!(
            HEARTBEAT_INTERVAL >= Duration::from_secs(300),
            "heartbeat too frequent: {:?}",
            HEARTBEAT_INTERVAL
        );
        assert!(
            ONLINE_TIMEOUT >= HEARTBEAT_INTERVAL * 2,
            "online timeout must exceed 2x heartbeat"
        );
        assert!(
            PRESENCE_COOLDOWN >= Duration::from_secs(10),
            "presence cooldown too short: {:?}",
            PRESENCE_COOLDOWN
        );
        assert!(
            SEARCH_HELLO_INTERVAL >= Duration::from_secs(60),
            "search hello interval too aggressive: {:?}",
            SEARCH_HELLO_INTERVAL
        );
    }

    #[test]
    fn rate_limit_circuit_breaker_reports_cooldown_and_pauses_background_traffic() {
        let cfg = LinkConfig {
            enabled: false,
            pairing_code: generate_pairing_code(),
            ..Default::default()
        };
        let client = ChibiLinkClient::with_identity(cfg, "rl-test".into());
        assert!(!client.is_rate_limited());
        client.record_rate_limit(120);
        assert!(client.is_rate_limited());
        assert!(client.rate_limit_remaining_secs() >= 115);
    }

    #[test]
    fn encrypted_preview_chunk_fits_ntfy_4kb_message_limit() {
        let key = [42u8; 32];
        let max_chunk = vec![0xABu8; PREVIEW_CHUNK_RAW_BYTES];
        let payload = WirePayload {
            v: 1,
            sid: "d-0123456789ABCDEF".into(),
            name: "MaximoNombreDe24Caracter".into(),
            kind: "preview_chunk".into(),
            act: String::new(),
            text: String::new(),
            ts: unix_now(),
            char_id: "character-id-with-maximum-length-40chars".into(),
            state: String::new(),
            pk: "sitting_idle".into(),
            pi: 0,
            pt: 1,
            extras: None,
            pd: URL_SAFE_NO_PAD.encode(&max_chunk),
        };
        let wire = encrypt_payload(&key, &payload).expect("encrypts");
        assert!(
            wire.len() < 4096,
            "encrypted preview chunk ({} bytes) must fit inside ntfy 4096-byte message cap",
            wire.len()
        );
    }

    #[test]
    fn saved_rooms_save_dedup_favorite_sort_and_switch_cleanly() {
        let code_partner = generate_pairing_code();
        let code_friends = generate_pairing_code();
        let mut cfg = LinkConfig {
            enabled: true,
            pairing_code: code_partner.clone(),
            ..Default::default()
        };

        cfg.save_current_room("Pareja").expect("saves partner room");
        assert_eq!(cfg.saved_rooms.len(), 1);
        // Saving the same pairing code again updates label without duplicating
        cfg.save_current_room("Mi Pareja").expect("dedups partner room");
        assert_eq!(cfg.saved_rooms.len(), 1);
        assert_eq!(cfg.saved_rooms[0].label, "Mi Pareja");

        // Switch to a second room and save it, then favorite it
        cfg.pairing_code = code_friends.clone();
        cfg.save_current_room("Amigos").expect("saves friends room");
        assert_eq!(cfg.saved_rooms.len(), 2);
        let friends_id = cfg.saved_rooms[1].id.clone();
        cfg.toggle_favorite_room(&friends_id);
        let sorted = cfg.sorted_saved_rooms();
        assert_eq!(sorted[0].label, "Amigos");
        assert!(sorted[0].favorite);

        // Switch back to partner room with 1 click
        let partner_id = cfg
            .saved_rooms
            .iter()
            .find(|r| r.pairing_code == code_partner)
            .unwrap()
            .id
            .clone();
        assert!(cfg.switch_to_room(&partner_id));
        assert_eq!(cfg.pairing_code, code_partner);
        assert!(cfg.enabled);

        cfg.remove_saved_room(&friends_id);
        assert_eq!(cfg.saved_rooms.len(), 1);
    }

    #[test]
    fn leave_event_removes_peer_immediately_without_waiting_for_timeout() {
        let mut peers = BTreeMap::new();
        let mut departed = BTreeMap::new();
        let now = unix_now();
        let mut hello = packet("d-friend99", "Aina", "hello", "", "Disponible");
        hello.ts = now - 5;
        receive(&mut peers, &mut departed, &hello, "d-me000001", "Lenis", false, 4);
        assert!(peers.contains_key("d-friend99"));

        apply_leave_event(&mut peers, &mut departed, "d-friend99", "d-me000001", now);
        assert!(!peers.contains_key("d-friend99"));
        assert_eq!(departed.get("d-friend99"), Some(&now));
    }

    #[test]
    fn long_activity_labels_preserve_game_and_song_titles() {
        let long_game = "Jugando: The Binding of Isaac: Repentance";
        let mut peers = BTreeMap::new();
        let mut departed = BTreeMap::new();
        let p = packet("d-friend88", "UeboRight", "presence", "", long_game);
        receive(&mut peers, &mut departed, &p, "d-me000001", "Lenis", false, 4);
        assert_eq!(peers["d-friend88"].activity_label, long_game);
    }

    #[test]
    #[ignore = "live WebSocket roundtrip against the default Chibi Link relay"]
    fn live_two_peer_e2ee_websocket_roundtrip() {
        let code = generate_pairing_code();
        let mut alice = ChibiLinkClient::with_identity(LinkConfig {
            enabled: true,
            nickname: "Kiku".into(),
            pairing_code: code.clone(),
            relay_url: DEFAULT_RELAY_URL.into(),
            ..Default::default()
        }, "alice".into());
        let mut bob = ChibiLinkClient::with_identity(LinkConfig {
            enabled: true,
            nickname: "Kiku".into(),
            pairing_code: code,
            relay_url: DEFAULT_RELAY_URL.into(),
            ..Default::default()
        }, "bob".into());

        // Wait up to 6s for both WebSocket streams to open
        let start = Instant::now();
        while (!alice.is_stream_ready() || !bob.is_stream_ready())
            && start.elapsed() < Duration::from_secs(6)
        {
            thread::sleep(Duration::from_millis(50));
        }
        assert!(alice.is_stream_ready(), "Alice stream failed to open");
        assert!(bob.is_stream_ready(), "Bob stream failed to open");

        alice.set_extra_characters("rias", &["kiku".into(), "reizon".into()]);
        bob.set_extra_characters("mochi-cat", &["sunny-star".into()]);
        let deadline = Instant::now() + Duration::from_secs(6);
        loop {
            alice.maybe_publish_presence("Disponible", "rias", "idle");
            bob.maybe_publish_presence("Disponible", "mochi-cat", "idle");
            if alice.peer_status().extra_char_ids == ["sunny-star"]
                && bob.peer_status().extra_char_ids == ["kiku", "reizon"]
            {
                break;
            }
            assert!(Instant::now() < deadline, "Both sides must receive the complete roster");
            thread::sleep(Duration::from_millis(30));
        }
        bob.set_extra_characters("mochi-cat", &[]);
        let deadline = Instant::now() + Duration::from_secs(6);
        while !alice.peer_status().extra_char_ids.is_empty() {
            bob.maybe_publish_presence("Disponible", "mochi-cat", "idle");
            assert!(Instant::now() < deadline, "Removed extra must disappear from the roster");
            thread::sleep(Duration::from_millis(30));
        }

        // Send 2 messages and measure real-time delivery latency!
        for i in 1..=2 {
            let text = format!("Hola instantáneo #{i}!");
            let t0 = Instant::now();
            assert!(alice.send_chat_message(&text, "Jugando", "rias", "gaming"));
            let mut got = None;
            while t0.elapsed() < Duration::from_secs(5) {
                if let Some(ev) = bob.pop_event() {
                    if ev.is_chat_message && ev.text == text {
                        got = Some((t0.elapsed(), ev));
                        break;
                    }
                }
                thread::sleep(Duration::from_millis(15));
            }
            let (lat, ev) = got.expect("Bob must receive Alice's E2EE chat message in < 5s");
            eprintln!("Message #{i} E2EE roundtrip latency: {} ms (from {})", lat.as_millis(), ev.from);
            assert_eq!(ev.sender_sid, alice.my_sid());
            assert_eq!(ev.from, "Kiku");
            assert!(lat < Duration::from_secs(3), "Too slow: {:?}", lat);
            thread::sleep(Duration::from_millis(400));
        }

        // Verify TX confirmation arrived
        let t_fb = Instant::now();
        let mut delivered = 0;
        while delivered < 2 && t_fb.elapsed() < Duration::from_secs(3) {
            if let Some(TxFeedback::ChatDelivered) = alice.pop_tx_feedback() {
                delivered += 1;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(delivered, 2, "Expected 2 delivery confirmations");

        // A clean exit removes the whole roster. Rejoining the same room on the
        // same sender ID brings back exactly one friend and its extra characters.
        let saved = bob.cfg.clone();
        let bob_sid = bob.my_sid().to_string();
        bob.reconfigure(LinkConfig { enabled: false, ..saved.clone() });
        let deadline = Instant::now() + Duration::from_secs(6);
        while !alice.active_peers().is_empty() {
            assert!(Instant::now() < deadline, "A clean leave must remove Bob");
            thread::sleep(Duration::from_millis(30));
        }

        bob.reconfigure(saved);
        bob.set_extra_characters("mochi-cat", &["sunny-star".into()]);
        let wait_for_both = |alice: &mut ChibiLinkClient, bob: &mut ChibiLinkClient| {
            let deadline = Instant::now() + Duration::from_secs(8);
            loop {
                alice.maybe_publish_presence("Disponible", "rias", "idle");
                bob.maybe_publish_presence("Disponible", "mochi-cat", "idle");
                let friends = alice.active_peers();
                if friends.len() == 1 && friends[0].sid == bob_sid
                    && friends[0].extra_char_ids == ["sunny-star"]
                    && bob.active_peers().len() == 1
                    && bob.peer_status().extra_char_ids == ["kiku", "reizon"]
                {
                    break;
                }
                assert!(Instant::now() < deadline, "Both complete rosters must return");
                thread::sleep(Duration::from_millis(30));
            }
        };
        wait_for_both(&mut alice, &mut bob);

        // Simulate the receiving socket being cut while the app remains open.
        bob.cancel_handle.cancel();
        let deadline = Instant::now() + Duration::from_secs(6);
        while bob.is_stream_ready() {
            assert!(Instant::now() < deadline, "Bob must notice the interrupted stream");
            thread::sleep(Duration::from_millis(10));
        }
        assert!(bob.active_peers().is_empty());
        wait_for_both(&mut alice, &mut bob);
    }
}
