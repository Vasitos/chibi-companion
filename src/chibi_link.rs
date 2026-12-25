//! Chibi Link — Free, Zero-Account, True End-to-End Encrypted (E2EE) cross-PC companion bridge.
//!
//! Architecture & Security Model:
//! - Transport: Public HTTPS TLS 1.3 pub/sub relay (`https://ntfy.sh` by default, or user's self-hosted ntfy).
//!   Works behind NAT/firewalls with ZERO port forwarding and ZERO IP exposure between peers.
//! - Confidentiality & Integrity: Every message is encrypted client-side with **ChaCha20-Poly1305 (AEAD)**
//!   using a 256-bit key derived via domain-separated SHA-256 from a 160-bit CSPRNG Pairing Code (`OsRng`).
//! - Topic Unlinkability: The relay topic ID is a one-way SHA-256 hash (`chibi-v1-<32 hex>`) with a
//!   distinct domain separator — knowing the topic cannot recover the encryption key.
//! - Anti-Replay: Random 96-bit nonce per packet + timestamp freshness window (±180s) + bounded seen-nonce cache.
//! - Privacy-by-Design: Never transmits window titles, process names, or file paths — ONLY friendly
//!   high-level activity categories ("Jugando", "Escuchando música", etc.) and user-typed messages (max 160 chars).
//! - Efficiency: Uses a single blocking HTTPS JSON stream (0.00% idle CPU) when enabled, and spawns ZERO
//!   threads / ZERO sockets when disconnected.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use rand::rngs::OsRng;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashSet, VecDeque};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Condvar, Mutex,
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::calendar::validate_safe_https_url;

pub const DEFAULT_RELAY_URL: &str = "https://ntfy.sh";
const AAD_TAG: &[u8] = b"chibi-link-e2ee-v1";
const WIRE_PREFIX: &str = "v1:";
const REPLAY_WINDOW_SECS: i64 = 180;
const PRESENCE_COOLDOWN: Duration = Duration::from_secs(20);
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LinkConfig {
    pub enabled: bool,
    pub nickname: String,
    pub pairing_code: String,
    pub relay_url: String,
}

impl Default for LinkConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            nickname: "Mi Chibi".to_string(),
            pairing_code: String::new(),
            relay_url: DEFAULT_RELAY_URL.to_string(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct PeerStatus {
    pub name: String,
    pub activity_label: String,
    pub last_seen: Option<Instant>,
}

impl PeerStatus {
    #[allow(dead_code)]
    pub fn is_online(&self) -> bool {
        self.last_seen
            .map(|t| t.elapsed() < Duration::from_secs(15 * 60))
            .unwrap_or(false)
    }
}

#[derive(Debug, Clone)]
pub struct IncomingLinkEvent {
    pub from: String,
    pub is_chat_message: bool,
    pub text: String,
    pub activity_label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct WirePayload {
    v: u8,
    sid: String,
    name: String,
    kind: String, // "presence" | "msg"
    act: String,
    text: String,
    ts: i64,
}

#[derive(Debug, Deserialize)]
struct NtfyEnvelope {
    event: String,
    #[serde(default)]
    message: String,
}

/// Generates a 160-bit CSPRNG Pairing Code (`CHIBI-XXXX-...`, 32 Crockford-like Base32 chars).
#[allow(dead_code)]
pub fn generate_pairing_code() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ234567892"; // 32 chars (no I, L, O, 0, 1 confusion)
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
        return Err("El código de emparejamiento es muy corto (mínimo 16 caracteres).");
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
    now_unix: i64,
    seen_nonces: &mut HashSet<[u8; 12]>,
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
    if (now_unix - payload.ts).abs() > REPLAY_WINDOW_SECS {
        return None;
    }

    if seen_nonces.len() >= 512 {
        seen_nonces.clear();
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

pub struct ChibiLinkClient {
    cfg: LinkConfig,
    session_id: String,
    topic: Option<String>,
    key: Option<[u8; 32]>,
    relay_base: String,
    peer: Arc<Mutex<PeerStatus>>,
    inbox: Arc<Mutex<VecDeque<IncomingLinkEvent>>>,
    stop_flag: Arc<AtomicBool>,
    wake: Arc<(Mutex<bool>, Condvar)>,
    rx_handle: Option<JoinHandle<()>>,
    last_sent_activity: String,
    last_presence_sent: Option<Instant>,
    last_chat_sent: Option<Instant>,
}

impl ChibiLinkClient {
    pub fn new(cfg: LinkConfig) -> Self {
        let mut client = Self {
            cfg: cfg.clone(),
            session_id: random_session_id(),
            topic: None,
            key: None,
            relay_base: DEFAULT_RELAY_URL.to_string(),
            peer: Arc::new(Mutex::new(PeerStatus::default())),
            inbox: Arc::new(Mutex::new(VecDeque::new())),
            stop_flag: Arc::new(AtomicBool::new(false)),
            wake: Arc::new((Mutex::new(false), Condvar::new())),
            rx_handle: None,
            last_sent_activity: String::new(),
            last_presence_sent: None,
            last_chat_sent: None,
        };
        client.reconfigure(cfg);
        client
    }

    pub fn is_connected(&self) -> bool {
        self.cfg.enabled && self.topic.is_some() && self.key.is_some()
    }

    #[allow(dead_code)]
    pub fn peer_status(&self) -> PeerStatus {
        self.peer.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn pop_event(&self) -> Option<IncomingLinkEvent> {
        self.inbox.lock().ok()?.pop_front()
    }

    pub fn reconfigure(&mut self, cfg: LinkConfig) {
        self.stop_worker();
        self.cfg = cfg;
        self.topic = None;
        self.key = None;
        self.last_sent_activity.clear();
        self.last_presence_sent = None;
        if let Ok(mut p) = self.peer.lock() {
            *p = PeerStatus::default();
        }

        if !self.cfg.enabled {
            return;
        }
        let relay = if self.cfg.relay_url.trim().is_empty() {
            DEFAULT_RELAY_URL.to_string()
        } else {
            self.cfg.relay_url.trim().trim_end_matches('/').to_string()
        };
        let Ok(safe_relay) = validate_safe_https_url(&relay) else {
            return;
        };
        let Ok((topic, key)) = derive_topic_and_key(&self.cfg.pairing_code) else {
            return;
        };

        self.relay_base = safe_relay.trim_end_matches('/').to_string();
        self.topic = Some(topic.clone());
        self.key = Some(key);
        self.stop_flag = Arc::new(AtomicBool::new(false));
        self.wake = Arc::new((Mutex::new(false), Condvar::new()));

        let stop_bg = Arc::clone(&self.stop_flag);
        let wake_bg = Arc::clone(&self.wake);
        let peer_bg = Arc::clone(&self.peer);
        let inbox_bg = Arc::clone(&self.inbox);
        let my_sid = self.session_id.clone();
        let stream_url = format!("{}/{}/json?since=latest", self.relay_base, topic);

        self.rx_handle = thread::Builder::new()
            .name("chibi-link-rx".to_string())
            .spawn(move || {
                let mut seen_nonces: HashSet<[u8; 12]> = HashSet::new();
                let mut backoff_secs = 3u64;

                while !stop_bg.load(Ordering::Relaxed) {
                    let ok = crate::http_client::stream_lines(
                        &stream_url,
                        "ChibiCompanion/3.5 (E2EE-Link)",
                        90_000,
                        &stop_bg,
                        |line_str| {
                            let Ok(env) = serde_json::from_str::<NtfyEnvelope>(line_str) else {
                                return;
                            };
                            if env.event != "message" || env.message.is_empty() {
                                return;
                            }
                            let Some(payload) =
                                decrypt_payload(&key, &env.message, unix_now(), &mut seen_nonces)
                            else {
                                return;
                            };
                            if payload.sid == my_sid {
                                return;
                            }

                            let sender_name = sanitize_short(&payload.name, 24);
                            let display_name = if sender_name.is_empty() {
                                "Amigo".to_string()
                            } else {
                                sender_name
                            };
                            let act = sanitize_short(&payload.act, 36);
                            let text = sanitize_short(&payload.text, 160);

                            let prev_act = if let Ok(mut p) = peer_bg.lock() {
                                let old = p.activity_label.clone();
                                p.name = display_name.clone();
                                if !act.is_empty() {
                                    p.activity_label = act.clone();
                                }
                                p.last_seen = Some(Instant::now());
                                old
                            } else {
                                String::new()
                            };

                            if payload.kind == "msg" && !text.is_empty() {
                                if let Ok(mut q) = inbox_bg.lock() {
                                    if q.len() < 12 {
                                        q.push_back(IncomingLinkEvent {
                                            from: display_name,
                                            is_chat_message: true,
                                            text,
                                            activity_label: act,
                                        });
                                    }
                                }
                            } else if payload.kind == "presence"
                                && !act.is_empty()
                                && act != prev_act
                            {
                                if let Ok(mut q) = inbox_bg.lock() {
                                    if q.len() < 12 {
                                        q.push_back(IncomingLinkEvent {
                                            from: display_name,
                                            is_chat_message: false,
                                            text: String::new(),
                                            activity_label: act,
                                        });
                                    }
                                }
                            }
                        },
                    );
                    if ok {
                        backoff_secs = 3;
                    } else {
                        if wait_backoff(&wake_bg, Duration::from_secs(backoff_secs)) {
                            break;
                        }
                        backoff_secs = (backoff_secs * 2).min(30);
                    }
                }
            })
            .ok();
    }

    /// Non-blocking publish of current high-level activity when it changes (debounced) or heartbeat.
    pub fn maybe_publish_presence(&mut self, activity_label: &str) {
        if !self.is_connected() {
            return;
        }
        let changed = activity_label != self.last_sent_activity;
        let due_change = changed
            && self
                .last_presence_sent
                .map(|t| t.elapsed() >= PRESENCE_COOLDOWN)
                .unwrap_or(true);
        let due_heartbeat = self
            .last_presence_sent
            .map(|t| t.elapsed() >= HEARTBEAT_INTERVAL)
            .unwrap_or(true);

        if !due_change && !due_heartbeat {
            return;
        }

        self.last_sent_activity = activity_label.to_string();
        self.last_presence_sent = Some(Instant::now());
        self.spawn_publish("presence", activity_label, "");
    }

    /// Sends an E2EE text message to connected peer(s) without blocking the UI thread.
    #[allow(dead_code)]
    pub fn send_chat_message(&mut self, raw_text: &str, current_activity: &str) -> bool {
        if !self.is_connected() {
            return false;
        }
        if let Some(last) = self.last_chat_sent {
            if last.elapsed() < Duration::from_secs(2) {
                return false;
            }
        }
        let clean = sanitize_short(raw_text, 160);
        if clean.is_empty() {
            return false;
        }
        self.last_chat_sent = Some(Instant::now());
        self.spawn_publish("msg", current_activity, &clean);
        true
    }

    fn spawn_publish(&self, kind: &str, activity_label: &str, text: &str) {
        let (Some(topic), Some(key)) = (self.topic.clone(), self.key) else {
            return;
        };
        let payload = WirePayload {
            v: 1,
            sid: self.session_id.clone(),
            name: sanitize_short(&self.cfg.nickname, 24),
            kind: kind.to_string(),
            act: sanitize_short(activity_label, 36),
            text: sanitize_short(text, 160),
            ts: unix_now(),
        };
        let Some(wire) = encrypt_payload(&key, &payload) else {
            return;
        };
        let url = format!("{}/{}", self.relay_base, topic);
        let _ = thread::Builder::new()
            .name("chibi-link-tx".to_string())
            .spawn(move || {
                let _ = crate::http_client::post_text(
                    &url,
                    "ChibiCompanion/3.5 (E2EE-Link)",
                    &wire,
                    6_000,
                );
            });
    }

    fn stop_worker(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        let (lock, cvar) = &*self.wake;
        if let Ok(mut stopped) = lock.lock() {
            *stopped = true;
        }
        cvar.notify_all();
        // Detach blocking stream thread cleanly so UI never stalls waiting for read timeout
        let _ = self.rx_handle.take();
    }
}

/// Sleeps on `Condvar` for up to `duration`, returning `true` immediately if stopped.
fn wait_backoff(wake: &(Mutex<bool>, Condvar), duration: Duration) -> bool {
    let (lock, cvar) = wake;
    let Ok(guard) = lock.lock() else {
        return true;
    };
    let Ok((stopped_guard, _)) = cvar.wait_timeout_while(guard, duration, |stopped| !*stopped)
    else {
        return true;
    };
    *stopped_guard
}

impl Drop for ChibiLinkClient {
    fn drop(&mut self) {
        self.stop_worker();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        };
        let wire = encrypt_payload(&key, &msg).expect("encrypts");
        assert!(!wire.contains("Juan"));
        assert!(!wire.contains("Hola"));

        let mut seen = HashSet::new();
        let dec = decrypt_payload(&key, &wire, now, &mut seen).expect("decrypts");
        assert_eq!(dec.text, "¡Hola desde otro PC!");
        assert_eq!(dec.act, "Jugando");

        // Replay must be rejected
        assert!(decrypt_payload(&key, &wire, now, &mut seen).is_none());

        // Wrong key must be rejected
        let (_, wrong_key) = derive_topic_and_key(&generate_pairing_code()).expect("other key");
        let mut seen2 = HashSet::new();
        assert!(decrypt_payload(&wrong_key, &wire, now, &mut seen2).is_none());
    }

    #[test]
    fn rejects_weak_pairing_codes() {
        assert!(derive_topic_and_key("12345").is_err());
    }

    #[test]
    fn backoff_wait_wakes_immediately_on_stop() {
        let wake = Arc::new((Mutex::new(false), Condvar::new()));
        let wake_bg = Arc::clone(&wake);
        let handle = thread::spawn(move || wait_backoff(&wake_bg, Duration::from_secs(30)));

        thread::sleep(Duration::from_millis(30));
        let start = Instant::now();
        {
            let (lock, cvar) = &*wake;
            if let Ok(mut stopped) = lock.lock() {
                *stopped = true;
            }
            cvar.notify_all();
        }
        let stopped = handle.join().expect("backoff thread joined");
        let elapsed = start.elapsed();

        assert!(stopped, "wait_backoff should return true when stopped");
        assert!(
            elapsed < Duration::from_millis(200),
            "wait_backoff wake took {:?}, expected < 200ms",
            elapsed
        );
    }
}
