//! Optional OpenAI-compatible LLM integration (local Ollama / LM Studio / llama.cpp or
//! commercial HTTPS APIs like OpenAI, Gemini, OpenRouter, Groq, DeepSeek).
//!
//! Design & Safety invariants:
//! - 100% opt-in (`enabled: false` by default): spawns ZERO threads and makes ZERO network
//!   requests when disabled, falling back seamlessly to built-in character phrases.
//! - Endpoint security: permits plaintext `http://` ONLY for explicit loopback hosts
//!   (`localhost`, `127.0.0.1`, `[::1]`) so local LLMs work out-of-the-box; requires strict
//!   `https://` for any remote API host (anti-SSRF).
//! - Lightweight local user memory (`llm_memory.json` inside `data_dir()`): optional rolling
//!   list of short facts learned from direct user chats, stored strictly on this PC and
//!   clearable with one click.

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::calendar::validate_safe_https_url;
use crate::character::CharacterManifest;
use crate::config::{data_dir, write_atomic};
use crate::http_client::post_json;
use crate::i18n::{current as current_lang, tr, Lang};

const USER_AGENT: &str = "ChibiCompanion/3.22 (Optional-LLM)";
const MAX_RESPONSE_BYTES: usize = 128 * 1024;
const TIMEOUT_MS: i32 = 12_000;
const AUTO_COOLDOWN: Duration = Duration::from_secs(28);
const MAX_MEMORY_FACTS: usize = 12;
const MAX_HISTORY_TURNS: usize = 6;
const MEMORY_FILE: &str = "llm_memory.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LlmConfig {
    /// Master switch. When false, the companion uses only its built-in phrases.
    pub enabled: bool,
    /// OpenAI-compatible chat completions URL (or base URL ending in `/v1`).
    pub endpoint_url: String,
    /// Model identifier (e.g. `llama3.2`, `gpt-4o-mini`, `gemini-2.5-flash`).
    pub model: String,
    /// Optional Bearer API key (empty for local Ollama / LM Studio). Never logged or shared.
    pub api_key: String,
    /// Optional extra personality instructions appended to the character's own profile.
    pub custom_persona: String,
    /// Allow spontaneous/reactive bubbles to be written dynamically by the LLM.
    pub dynamic_bubbles: bool,
    /// Remember short preferences/facts the user shares in chat locally on this PC.
    pub learn_from_user: bool,
}

impl Default for LlmConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            endpoint_url: "http://localhost:11434/v1/chat/completions".to_string(),
            model: "llama3.2".to_string(),
            api_key: String::new(),
            custom_persona: String::new(),
            dynamic_bubbles: true,
            learn_from_user: true,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct LlmPreset {
    pub label: &'static str,
    pub endpoint_url: &'static str,
    pub default_model: &'static str,
}

pub const LLM_PRESETS: &[LlmPreset] = &[
    LlmPreset {
        label: "OpenRouter (Gratis)",
        endpoint_url: "https://openrouter.ai/api/v1/chat/completions",
        default_model: "openrouter/free",
    },
    LlmPreset {
        label: "Gemini AI Studio",
        endpoint_url: "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions",
        default_model: "gemini-2.5-flash",
    },
    LlmPreset {
        label: "Ollama (local)",
        endpoint_url: "http://localhost:11434/v1/chat/completions",
        default_model: "llama3.2",
    },
    LlmPreset {
        label: "LM Studio (local)",
        endpoint_url: "http://localhost:1234/v1/chat/completions",
        default_model: "local-model",
    },
    LlmPreset {
        label: "OpenAI",
        endpoint_url: "https://api.openai.com/v1/chat/completions",
        default_model: "gpt-4o-mini",
    },
];

/// Validates and normalizes an OpenAI-compatible chat completions URL.
/// Permits `http://` ONLY for loopback (`localhost`, `127.0.0.1`, `[::1]`) and requires
/// safe `https://` for all remote hosts. Automatically appends `/chat/completions` if the
/// user pasted a `/v1` or `/openai` base URL.
pub fn validate_llm_endpoint(raw: &str) -> Result<String, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(tr("Ingresa la URL del modelo IA"));
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(tr("URL de API no válida"));
    }

    let normalized = if let Some(rest) = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("HTTP://"))
    {
        let authority = rest.split('/').next().unwrap_or("");
        let host = if authority.starts_with('[') {
            authority
                .find(']')
                .map(|end| &authority[1..end])
                .unwrap_or("")
        } else {
            authority.split(':').next().unwrap_or("")
        };
        let is_loopback =
            host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1";
        if !is_loopback {
            return Err(tr(
                "Por seguridad, solo se permite http:// en localhost/127.0.0.1; usa https:// para APIs externas",
            ));
        }
        format!("http://{rest}")
    } else {
        validate_safe_https_url(trimmed)?
    };

    let no_trail = normalized.trim_end_matches('/');
    if no_trail.ends_with("/v1") || no_trail.ends_with("/openai") {
        Ok(format!("{no_trail}/chat/completions"))
    } else if !no_trail
        .strip_prefix("http://")
        .or_else(|| no_trail.strip_prefix("https://"))
        .unwrap_or("")
        .contains('/')
    {
        Ok(format!("{no_trail}/v1/chat/completions"))
    } else {
        Ok(no_trail.to_string())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UserMemory {
    pub facts: Vec<String>,
    pub recent: Vec<MemoryTurn>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryTurn {
    pub user: String,
    pub chibi: String,
}

impl UserMemory {
    pub fn path() -> PathBuf {
        data_dir().join(MEMORY_FILE)
    }

    pub fn load() -> Self {
        Self::load_from(&Self::path())
    }

    fn load_from(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        if let Ok(bytes) = serde_json::to_vec_pretty(self) {
            let _ = write_atomic(&Self::path(), &bytes);
        }
    }

    pub fn clear_file() {
        let _ = fs::remove_file(Self::path());
    }

    pub fn record_turn(&mut self, user_msg: &str, chibi_reply: &str) {
        let u = clean_line(user_msg, 120);
        let c = clean_line(chibi_reply, 140);
        if u.is_empty() || c.is_empty() {
            return;
        }
        self.recent.push(MemoryTurn { user: u, chibi: c });
        while self.recent.len() > MAX_HISTORY_TURNS {
            self.recent.remove(0);
        }
    }

    pub fn add_fact(&mut self, raw: &str) {
        let fact = clean_line(raw, 90);
        if fact.len() < 4 {
            return;
        }
        if self
            .facts
            .iter()
            .any(|f| f.eq_ignore_ascii_case(&fact))
        {
            return;
        }
        self.facts.push(fact);
        while self.facts.len() > MAX_MEMORY_FACTS {
            self.facts.remove(0);
        }
    }
}

#[derive(Debug, Clone)]
pub struct LlmReply {
    pub text: String,
    pub from_user_chat: bool,
}

#[derive(Serialize)]
struct ChatRequest<'a> {
    model: &'a str,
    messages: Vec<ChatMessage>,
    max_tokens: u32,
    temperature: f32,
}

#[derive(Serialize)]
struct ChatMessage {
    role: &'static str,
    content: String,
}

#[derive(Deserialize)]
struct ChatResponse {
    #[serde(default)]
    choices: Vec<ChatChoice>,
}

#[derive(Deserialize)]
struct ChatChoice {
    message: Option<ChatChoiceMessage>,
}

#[derive(Deserialize)]
struct ChatChoiceMessage {
    #[serde(default)]
    content: Option<String>,
}

fn clean_line(s: &str, max_chars: usize) -> String {
    s.replace(['\r', '\n'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max_chars)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Parses optional `[MEM: <fact>]` tag appended by the model so the chibi learns short
/// user preferences without a second API call.
fn split_reply_and_memory(raw: &str) -> (String, Option<String>) {
    let cleaned = raw.trim().trim_matches('"');
    if let Some(idx) = cleaned.find("[MEM:") {
        let reply = clean_line(&cleaned[..idx], 150);
        let tail = &cleaned[idx + 5..];
        let fact = tail
            .split(']')
            .next()
            .map(|f| clean_line(f, 90))
            .filter(|f| f.len() >= 4);
        (reply, fact)
    } else {
        (clean_line(cleaned, 150), None)
    }
}

fn build_system_prompt(
    cfg: &LlmConfig,
    manifest: &CharacterManifest,
    activity_label: &str,
    memory: &UserMemory,
    allow_memory_tag: bool,
) -> String {
    let lang_hint = match current_lang() {
        Lang::Es => "Respond naturally in Spanish.",
        Lang::En => "Respond naturally in English.",
        Lang::Ja => "Respond naturally in Japanese.",
    };
    let mut samples = Vec::new();
    for list in [
        &manifest.phrases.intro,
        &manifest.phrases.happy,
        &manifest.phrases.pet,
    ] {
        if let Some(first) = list.first() {
            samples.push(first.as_str());
        }
    }
    let mut prompt = format!(
        "You are {}, a cute desktop companion chibi. {} Keep every reply VERY short (1 sentence, under 115 characters) so it fits in a tiny speech bubble. Never use markdown, bullet points, or stage directions.\n",
        manifest.name, lang_hint
    );
    if !manifest.description.trim().is_empty() {
        prompt.push_str(&format!("Character profile: {}\n", manifest.description.trim()));
    }
    if !samples.is_empty() {
        prompt.push_str(&format!("Voice tone examples: {}\n", samples.join(" | ")));
    }
    if !cfg.custom_persona.trim().is_empty() {
        prompt.push_str(&format!(
            "User persona preference: {}\n",
            cfg.custom_persona.trim()
        ));
    }
    if !activity_label.trim().is_empty() {
        prompt.push_str(&format!("User's current activity: {}.\n", activity_label));
    }
    if cfg.learn_from_user && !memory.facts.is_empty() {
        prompt.push_str(&format!(
            "Things you remember about the user: {}.\n",
            memory.facts.join("; ")
        ));
    }
    if allow_memory_tag && cfg.learn_from_user {
        prompt.push_str(
            "If the user reveals a stable personal fact (name, favorite game, hobby, goal), you may append [MEM: short fact] at the very end.\n",
        );
    }
    prompt
}

fn call_chat_api(
    cfg: &LlmConfig,
    system_prompt: String,
    history: &[MemoryTurn],
    user_prompt: String,
) -> Result<String, String> {
    let endpoint = validate_llm_endpoint(&cfg.endpoint_url)?;
    let model = cfg.model.trim();
    if model.is_empty() {
        return Err(tr("Indica el nombre del modelo IA").to_string());
    }
    let mut messages = Vec::with_capacity(2 + history.len() * 2);
    messages.push(ChatMessage {
        role: "system",
        content: system_prompt,
    });
    for turn in history {
        messages.push(ChatMessage {
            role: "user",
            content: turn.user.clone(),
        });
        messages.push(ChatMessage {
            role: "assistant",
            content: turn.chibi.clone(),
        });
    }
    messages.push(ChatMessage {
        role: "user",
        content: user_prompt,
    });

    let req = ChatRequest {
        model,
        messages,
        max_tokens: 90,
        temperature: 0.85,
    };
    let body = serde_json::to_string(&req).map_err(|e| e.to_string())?;
    let raw = post_json(
        &endpoint,
        (!cfg.api_key.trim().is_empty()).then_some(cfg.api_key.as_str()),
        USER_AGENT,
        &body,
        MAX_RESPONSE_BYTES,
        TIMEOUT_MS,
    )?;
    let parsed: ChatResponse =
        serde_json::from_str(&raw).map_err(|_| tr("Respuesta JSON no reconocida del modelo IA").to_string())?;
    let content = parsed
        .choices
        .into_iter()
        .find_map(|c| c.message.and_then(|m| m.content))
        .unwrap_or_default();
    if content.trim().is_empty() {
        return Err(tr("El modelo IA devolvió una respuesta vacía").to_string());
    }
    Ok(content)
}

/// Synchronous connection check used by the "Probar conexión" button in Chibi Studio.
pub fn test_connection(cfg: &LlmConfig) -> Result<String, String> {
    let dummy = CharacterManifest {
        name: "Chibi".to_string(),
        ..Default::default()
    };
    let sys = build_system_prompt(cfg, &dummy, "Disponible", &UserMemory::default(), false);
    let raw = call_chat_api(
        cfg,
        sys,
        &[],
        "Say a tiny cheerful 5-word hello confirming the connection works.".to_string(),
    )?;
    let (reply, _) = split_reply_and_memory(&raw);
    Ok(reply)
}

/// Non-blocking companion-side LLM bridge. Spawns a short-lived worker only when requested
/// (never allocates background threads when `enabled == false`).
pub struct LlmCompanionClient {
    inbox: Arc<Mutex<VecDeque<LlmReply>>>,
    in_flight: Arc<Mutex<bool>>,
    last_auto_request: Option<Instant>,
}

impl Default for LlmCompanionClient {
    fn default() -> Self {
        Self::new()
    }
}

impl LlmCompanionClient {
    pub fn new() -> Self {
        Self {
            inbox: Arc::new(Mutex::new(VecDeque::new())),
            in_flight: Arc::new(Mutex::new(false)),
            last_auto_request: None,
        }
    }

    pub fn pop_reply(&self) -> Option<LlmReply> {
        self.inbox.lock().ok()?.pop_front()
    }

    /// Requests a short dynamic bubble for an interaction (`event_hint` like "user petted you",
    /// "user clicked you", "starting a work/study break"). Silently no-ops if disabled, busy,
    /// or inside the cooldown window.
    pub fn request_reactive_bubble(
        &mut self,
        cfg: &LlmConfig,
        manifest: &CharacterManifest,
        activity_label: &str,
        event_hint: &str,
    ) {
        if !cfg.enabled || !cfg.dynamic_bubbles {
            return;
        }
        if let Some(last) = self.last_auto_request {
            if last.elapsed() < AUTO_COOLDOWN {
                return;
            }
        }
        if !self.try_begin_flight() {
            return;
        }
        self.last_auto_request = Some(Instant::now());
        self.spawn_request(
            cfg.clone(),
            manifest.clone(),
            activity_label.to_string(),
            format!("React naturally in character to this moment: {event_hint}."),
            false,
        );
    }

    /// Sends a direct message typed by the user to the chibi, using & updating local memory.
    pub fn send_user_chat(
        &mut self,
        cfg: &LlmConfig,
        manifest: &CharacterManifest,
        activity_label: &str,
        user_message: &str,
    ) -> bool {
        if !cfg.enabled {
            return false;
        }
        let clean = clean_line(user_message, 240);
        if clean.is_empty() || !self.try_begin_flight() {
            return false;
        }
        self.spawn_request(
            cfg.clone(),
            manifest.clone(),
            activity_label.to_string(),
            clean,
            true,
        );
        true
    }

    fn try_begin_flight(&self) -> bool {
        let Ok(mut busy) = self.in_flight.lock() else {
            return false;
        };
        if *busy {
            return false;
        }
        *busy = true;
        true
    }

    fn spawn_request(
        &self,
        cfg: LlmConfig,
        manifest: CharacterManifest,
        activity_label: String,
        user_prompt: String,
        is_user_chat: bool,
    ) {
        let inbox = Arc::clone(&self.inbox);
        let in_flight = Arc::clone(&self.in_flight);
        let _ = std::thread::Builder::new()
            .name("chibi-llm".to_string())
            .spawn(move || {
                let mut memory = if cfg.learn_from_user {
                    UserMemory::load()
                } else {
                    UserMemory::default()
                };
                let history = if is_user_chat && cfg.learn_from_user {
                    memory.recent.clone()
                } else {
                    Vec::new()
                };
                let sys = build_system_prompt(
                    &cfg,
                    &manifest,
                    &activity_label,
                    &memory,
                    is_user_chat,
                );
                if let Ok(raw) = call_chat_api(&cfg, sys, &history, user_prompt.clone()) {
                    let (reply, maybe_fact) = split_reply_and_memory(&raw);
                    if !reply.is_empty() {
                        if is_user_chat && cfg.learn_from_user {
                            memory.record_turn(&user_prompt, &reply);
                            if let Some(fact) = maybe_fact {
                                memory.add_fact(&fact);
                            }
                            memory.save();
                        }
                        if let Ok(mut q) = inbox.lock() {
                            if q.len() < 4 {
                                q.push_back(LlmReply {
                                    text: reply,
                                    from_user_chat: is_user_chat,
                                });
                            }
                        }
                    }
                }
                if let Ok(mut busy) = in_flight.lock() {
                    *busy = false;
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_local_and_https_endpoints_and_blocks_plain_remote_http() {
        assert_eq!(
            validate_llm_endpoint("http://localhost:11434").unwrap(),
            "http://localhost:11434/v1/chat/completions"
        );
        assert_eq!(
            validate_llm_endpoint("http://localhost:11434/v1").unwrap(),
            "http://localhost:11434/v1/chat/completions"
        );
        assert_eq!(
            validate_llm_endpoint("http://127.0.0.1:1234/v1/chat/completions").unwrap(),
            "http://127.0.0.1:1234/v1/chat/completions"
        );
        assert_eq!(
            validate_llm_endpoint("https://openrouter.ai/api/v1").unwrap(),
            "https://openrouter.ai/api/v1/chat/completions"
        );
        assert_eq!(
            validate_llm_endpoint("https://generativelanguage.googleapis.com/v1beta/openai").unwrap(),
            "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions"
        );
        assert_eq!(
            validate_llm_endpoint("https://api.openai.com/v1").unwrap(),
            "https://api.openai.com/v1/chat/completions"
        );
        assert!(validate_llm_endpoint("http://example.com/v1/chat/completions").is_err());
        assert!(validate_llm_endpoint("http://169.254.169.254/latest/meta-data").is_err());
        assert!(validate_llm_endpoint("ftp://localhost/v1").is_err());
    }

    #[test]
    fn extracts_optional_memory_tag_cleanly() {
        let (reply, mem) =
            split_reply_and_memory("¡Genial, Juan! Me encanta Warhammer también~ [MEM: Se llama Juan y le gusta Warhammer]");
        assert_eq!(reply, "¡Genial, Juan! Me encanta Warhammer también~");
        assert_eq!(mem.as_deref(), Some("Se llama Juan y le gusta Warhammer"));

        let (plain, none) = split_reply_and_memory("\"¡Ánimo con el estudio!\"");
        assert_eq!(plain, "¡Ánimo con el estudio!");
        assert!(none.is_none());
    }

    #[test]
    fn user_memory_caps_facts_and_turns() {
        let mut mem = UserMemory::default();
        for i in 0..20 {
            mem.add_fact(&format!("Hecho importante #{i}"));
            mem.record_turn(&format!("Hola {i}"), &format!("Respuesta {i}"));
        }
        assert_eq!(mem.facts.len(), MAX_MEMORY_FACTS);
        assert_eq!(mem.recent.len(), MAX_HISTORY_TURNS);
        // Duplicate fact ignored
        let before = mem.facts.clone();
        mem.add_fact("hecho importante #19");
        assert_eq!(mem.facts, before);
    }
}
