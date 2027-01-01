//! Optional multi-provider LLM integration inspired by Vasitos/AchievementHelper.
//!
//! Architecture & Safety invariants:
//! - Multi-provider priority list: supports Pollinations (default OpenAI-compatible, free &
//!   keyless at `https://text.pollinations.ai/v1`), OpenRouter, Google Gemini (AI Studio),
//!   local Ollama, and unlimited (`N`) custom OpenAI-compatible providers (LM Studio, Groq,
//!   DeepSeek, Mistral, Together, vLLM, etc.).
//! - Graceful unconfigured handling: a provider missing an optional API key is reported calmly
//!   as `Unconfigured` (never an error) and is skipped automatically without blocking other
//!   configured providers.
//! - Automatic failover: if the active provider runs out of credits/rate-limit (HTTP 402/429),
//!   returns 5xx, times out, or produces an empty reply, the client places it on a short
//!   cooldown and automatically falls back to the next enabled & configured provider.
//! - 100% opt-in (`enabled: false` by default): spawns ZERO threads and makes ZERO network
//!   requests when disabled, falling back seamlessly to built-in character phrases.
//! - Endpoint security: permits plaintext `http://` ONLY for explicit loopback hosts
//!   (`localhost`, `127.0.0.1`, `[::1]`) and enforces strict `https://` for remote hosts.
//! - Lightweight local user memory (`llm_memory.json` inside `data_dir()`): stored strictly
//!   on this PC and clearable in one click.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
mod experience;
pub use experience::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::calendar::validate_safe_https_url;
use crate::character::CharacterManifest;
use crate::config::{data_dir, write_atomic};
use crate::http_client::{get_json_with_auth, post_json};
use crate::i18n::{current as current_lang, tr, trf, Lang};

pub const DEFAULT_POLLINATIONS_ENDPOINT: &str = "https://text.pollinations.ai/v1";
pub const DEFAULT_POLLINATIONS_MODEL: &str = "openai-fast";
pub const DEFAULT_OPENROUTER_ENDPOINT: &str = "https://openrouter.ai/api/v1";
pub const DEFAULT_OPENROUTER_MODEL: &str = "openrouter/free";
pub const DEFAULT_GEMINI_ENDPOINT: &str = "https://generativelanguage.googleapis.com/v1beta";
pub const DEFAULT_GEMINI_MODEL: &str = "gemini-3.1-flash-lite";
pub const DEFAULT_OLLAMA_ENDPOINT: &str = "http://localhost:11434";
pub const DEFAULT_OLLAMA_MODEL: &str = "llama3.2";
pub const AI_WEB_GUIDE_URL: &str = "https://vasitos.github.io/chibi-companion/docs.html#ia";

const USER_AGENT: &str = "ChibiCompanion/3.23 (Optional-LLM)";
const MAX_RESPONSE_BYTES: usize = 768 * 1024;
const TIMEOUT_MS: i32 = 14_000;
const GEMINI_TIMEOUT_MS: i32 = 30_000;

const QUOTA_COOLDOWN: Duration = Duration::from_secs(180);
const TRANSIENT_COOLDOWN: Duration = Duration::from_secs(45);
const MAX_MEMORY_FACTS: usize = 12;
const MAX_HISTORY_TURNS: usize = 6;
const MEMORY_FILE: &str = "llm_memory.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AiProviderKind {
    #[default]
    OpenAiCompatible,
    OpenRouter,
    Gemini,
    Ollama,
}

impl AiProviderKind {
    pub fn label(self) -> &'static str {
        match self {
            AiProviderKind::OpenAiCompatible => tr("Compatible con OpenAI"),
            AiProviderKind::OpenRouter => "OpenRouter",
            AiProviderKind::Gemini => "Google Gemini",
            AiProviderKind::Ollama => "Ollama (Local)",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiProviderConfig {
    pub id: String,
    pub name: String,
    pub kind: AiProviderKind,
    pub enabled: bool,
    pub endpoint_url: String,
    pub model: String,
    pub api_key: String,
    /// Built-in default provider slots cannot be deleted (only disabled/reordered).
    pub builtin: bool,
    /// Verified image input support for this exact model and endpoint.
    pub vision: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub vision_target: String,
}

impl Default for AiProviderConfig {
    fn default() -> Self {
        Self {
            id: "custom".to_string(),
            name: "Compatible con OpenAI".to_string(),
            kind: AiProviderKind::OpenAiCompatible,
            enabled: true,
            endpoint_url: DEFAULT_POLLINATIONS_ENDPOINT.to_string(),
            model: DEFAULT_POLLINATIONS_MODEL.to_string(),
            api_key: String::new(),
            builtin: false,
            vision: false,
            vision_target: String::new(),
        }
    }
}

impl AiProviderConfig {
    fn destination(&self) -> &str {
        match (self.kind, self.endpoint_url.trim()) {
            (AiProviderKind::Ollama, "") => DEFAULT_OLLAMA_ENDPOINT,
            (AiProviderKind::OpenRouter, "") => DEFAULT_OPENROUTER_ENDPOINT,
            (AiProviderKind::Gemini, "") => DEFAULT_GEMINI_ENDPOINT,
            (_, url) => url,
        }
    }

    // Show only the authority. Paths and query strings can contain credentials.
    pub fn image_destination(&self) -> (&str, bool) {
        let authority = self.destination().split_once("://")
            .map(|(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or_default())
            .unwrap_or_default();
        let host = authority.rsplit('@').next().unwrap_or_default();
        let local = !authority.contains('@') && ["localhost", "127.0.0.1", "[::1]"].iter().any(|addr| {
            host.eq_ignore_ascii_case(addr) || host.rsplit_once(':').is_some_and(|(h, port)| {
                h.eq_ignore_ascii_case(addr) && port.parse::<u16>().is_ok()
            })
        });
        (host, local)
    }

    pub fn target_id(&self) -> String {
        use sha2::{Digest, Sha256};
        let target = format!("vision-check-v1\0{:?}\0{}\0{}\0{}", self.kind, self.destination(), self.effective_model(), self.api_key.trim());
        format!("{:x}", Sha256::digest(target))
    }

    pub fn catalog_id(&self) -> String {
        let mut provider = self.clone();
        provider.model.clear();
        provider.target_id()
    }

    pub fn set_vision(&mut self, allow: bool) {
        self.vision = allow;
        self.vision_target = if allow { self.target_id() } else { String::new() };
    }

    pub fn allows_images(&self) -> bool {
        self.vision && self.vision_target == self.target_id()
    }

    pub fn requires_api_key(&self) -> bool {
        matches!(self.kind, AiProviderKind::Gemini | AiProviderKind::OpenRouter)
    }

    /// True when this provider has enough configuration to attempt a request.
    /// Providers that require a key (Gemini, OpenRouter) are simply `Unconfigured` when blank,
    /// NEVER treated as an error.
    pub fn is_configured(&self) -> bool {
        if self.requires_api_key() && self.api_key.trim().is_empty() {
            return false;
        }
        match self.kind {
            AiProviderKind::Gemini | AiProviderKind::OpenRouter => true,
            AiProviderKind::Ollama | AiProviderKind::OpenAiCompatible => {
                !self.endpoint_url.trim().is_empty()
            }
        }
    }

    pub fn effective_model(&self) -> String {
        let m = self.model.trim();
        if !m.is_empty() {
            return m.to_string();
        }
        match self.kind {
            AiProviderKind::Gemini => DEFAULT_GEMINI_MODEL.to_string(),
            AiProviderKind::OpenRouter => DEFAULT_OPENROUTER_MODEL.to_string(),
            AiProviderKind::Ollama => DEFAULT_OLLAMA_MODEL.to_string(),
            AiProviderKind::OpenAiCompatible => DEFAULT_POLLINATIONS_MODEL.to_string(),
        }
    }
}

/// Default built-in provider list: Pollinations first (free, zero API key needed), followed by
/// OpenRouter, Google Gemini, and local Ollama. Users can also add N custom OpenAI-compatible
/// providers and reorder fallback priority freely.
pub fn default_providers() -> Vec<AiProviderConfig> {
    vec![
        AiProviderConfig {
            id: "pollinations".to_string(),
            name: "Pollinations (Gratis, sin API key)".to_string(),
            kind: AiProviderKind::OpenAiCompatible,
            enabled: true,
            endpoint_url: DEFAULT_POLLINATIONS_ENDPOINT.to_string(),
            model: DEFAULT_POLLINATIONS_MODEL.to_string(),
            api_key: String::new(),
            builtin: true,
            vision: false,
            vision_target: String::new(),
        },
        AiProviderConfig {
            id: "openrouter".to_string(),
            name: "OpenRouter".to_string(),
            kind: AiProviderKind::OpenRouter,
            enabled: true,
            endpoint_url: DEFAULT_OPENROUTER_ENDPOINT.to_string(),
            model: DEFAULT_OPENROUTER_MODEL.to_string(),
            api_key: String::new(),
            builtin: true,
            vision: false,
            vision_target: String::new(),
        },
        AiProviderConfig {
            id: "gemini".to_string(),
            name: "Google Gemini (AI Studio)".to_string(),
            kind: AiProviderKind::Gemini,
            enabled: true,
            endpoint_url: DEFAULT_GEMINI_ENDPOINT.to_string(),
            model: DEFAULT_GEMINI_MODEL.to_string(),
            api_key: String::new(),
            builtin: true,
            vision: false,
            vision_target: String::new(),
        },
        AiProviderConfig {
            id: "ollama".to_string(),
            name: "Ollama (Local)".to_string(),
            kind: AiProviderKind::Ollama,
            enabled: false,
            endpoint_url: DEFAULT_OLLAMA_ENDPOINT.to_string(),
            model: DEFAULT_OLLAMA_MODEL.to_string(),
            api_key: String::new(),
            builtin: true,
            vision: false,
            vision_target: String::new(),
        },
    ]
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LlmConfig {
    /// Master switch. When false, the companion uses only its built-in phrases.
    pub enabled: bool,
    /// Ordered list of AI providers. Requests try enabled & configured providers in order,
    /// falling back automatically if one hits rate limits or errors.
    pub providers: Vec<AiProviderConfig>,
    /// Legacy single-provider fields retained strictly for seamless settings migration.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub endpoint_url: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub api_key: String,
    /// Optional extra personality instructions appended to the character's own profile.
    pub custom_persona: String,
    /// Allow spontaneous/reactive bubbles to be written dynamically by the LLM.
    pub dynamic_bubbles: bool,
    /// Remember short preferences/facts the user shares in chat locally on this PC.
    pub learn_from_user: bool,
    pub learn_from_activity: bool,
    pub user_profile: String,
    /// Opt-in: let the AI see sanitized active window/game/song context (never passwords/banks/incognito).
    pub screen_awareness: bool,
    /// Tracks whether the user explicitly read & accepted the AI privacy disclaimer pop-up.
    pub screen_disclaimer_accepted: bool,
    /// Allow gentle proactive AI comments when your activity or screen context changes meaningfully.
    pub proactive_comments: bool,
    pub music_comments: bool,
    pub game_comments: bool,
    pub comment_interval_secs: u64,
    pub visual_games: bool,
    pub excluded_games: Vec<String>,
}

impl Default for LlmConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            providers: default_providers(),
            endpoint_url: String::new(),
            model: String::new(),
            api_key: String::new(),
            custom_persona: String::new(),
            dynamic_bubbles: true,
            learn_from_user: true,
            learn_from_activity: false,
            user_profile: String::new(),
            screen_awareness: false,
            screen_disclaimer_accepted: false,
            proactive_comments: true,
            music_comments: false,
            game_comments: false,
            comment_interval_secs: 120,
            visual_games: false,
            excluded_games: Vec::new(),
        }
    }
}

impl LlmConfig {
    /// Ensures `providers` is populated and migrates any legacy single-provider settings
    /// from versions <= 3.22 cleanly into the provider list without losing user keys.
    pub fn normalized(&self) -> Self {
        let mut out = self.clone();
        if out.providers.is_empty() {
            out.providers = default_providers();
        }
        // Migrate legacy single-endpoint settings if present and not yet applied
        let legacy_url = out.endpoint_url.trim().to_string();
        let legacy_key = out.api_key.trim().to_string();
        let legacy_model = out.model.trim().to_string();
        if !legacy_url.is_empty() {
            let lower = legacy_url.to_lowercase();
            if lower.contains("openrouter.ai") {
                if let Some(p) = out.providers.iter_mut().find(|p| p.id == "openrouter") {
                    if p.api_key.is_empty() && !legacy_key.is_empty() {
                        p.api_key = legacy_key.clone();
                    }
                    if !legacy_model.is_empty() {
                        p.model = legacy_model.clone();
                    }
                    p.enabled = true;
                }
            } else if lower.contains("generativelanguage.googleapis.com") {
                if let Some(p) = out.providers.iter_mut().find(|p| p.id == "gemini") {
                    if p.api_key.is_empty() && !legacy_key.is_empty() {
                        p.api_key = legacy_key.clone();
                    }
                    if !legacy_model.is_empty() {
                        p.model = legacy_model.clone();
                    }
                    p.enabled = true;
                }
            } else if lower.contains("localhost:11434") || lower.contains("127.0.0.1:11434") {
                if let Some(p) = out.providers.iter_mut().find(|p| p.id == "ollama") {
                    if !legacy_model.is_empty() {
                        p.model = legacy_model.clone();
                    }
                    if !legacy_key.is_empty() || out.enabled {
                        p.enabled = true;
                    }
                }
            } else if !lower.contains("pollinations.ai")
                && !out
                    .providers
                    .iter()
                    .any(|p| p.endpoint_url.eq_ignore_ascii_case(&legacy_url))
            {
                out.providers.insert(
                    0,
                    AiProviderConfig {
                        id: "legacy-custom".to_string(),
                        name: "OpenAI-Compatible".to_string(),
                        kind: AiProviderKind::OpenAiCompatible,
                        enabled: true,
                        endpoint_url: legacy_url,
                        model: if legacy_model.is_empty() {
                            "gpt-4o-mini".to_string()
                        } else {
                            legacy_model
                        },
                        api_key: legacy_key,
                        builtin: false,
                        vision: false,
                        vision_target: String::new(),
                    },
                );
            }
            out.endpoint_url.clear();
            out.api_key.clear();
            out.model.clear();
        }
        for provider in &mut out.providers {
            if provider.vision && !provider.allows_images() {
                provider.set_vision(false);
            }
        }
        out
    }

    /// Appends a new custom OpenAI-compatible provider slot and returns its generated ID.
    pub fn add_custom_openai_provider(&mut self) -> String {
        let mut n = 1usize;
        let id = loop {
            let candidate = format!("custom-openai-{n}");
            if !self.providers.iter().any(|p| p.id == candidate) {
                break candidate;
            }
            n += 1;
        };
        self.providers.push(AiProviderConfig {
            id: id.clone(),
            name: format!("OpenAI-Compatible #{n}"),
            kind: AiProviderKind::OpenAiCompatible,
            enabled: true,
            endpoint_url: "https://api.openai.com/v1".to_string(),
            model: "gpt-4o-mini".to_string(),
            api_key: String::new(),
            builtin: false,
            vision: false,
            vision_target: String::new(),
        });
        id
    }

    /// Ordered list of providers that are both enabled AND configured (ready for failover).
    pub fn active_chain(&self) -> Vec<AiProviderConfig> {
        self.normalized()
            .providers
            .into_iter()
            .filter(|p| p.enabled && p.is_configured())
            .collect()
    }
}

/// Validates and normalizes an HTTP(S) base URL (loopback-only for `http://`, strict HTTPS remote).
fn validate_base_url(raw: &str) -> Result<String, &'static str> {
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
    Ok(normalized.trim_end_matches('/').to_string())
}

/// Validates and normalizes an OpenAI-compatible chat completions URL.
pub fn validate_llm_endpoint(raw: &str) -> Result<String, &'static str> {
    let no_trail = validate_base_url(raw)?;
    if no_trail.ends_with("/chat/completions") {
        Ok(no_trail)
    } else if no_trail.ends_with("/v1") || no_trail.ends_with("/openai") {
        Ok(format!("{no_trail}/chat/completions"))
    } else if !no_trail
        .strip_prefix("http://")
        .or_else(|| no_trail.strip_prefix("https://"))
        .unwrap_or("")
        .contains('/')
    {
        Ok(format!("{no_trail}/v1/chat/completions"))
    } else {
        Ok(format!("{no_trail}/chat/completions"))
    }
}

/// Derives the models discovery URL for any OpenAI-compatible endpoint.
/// Special-cases Pollinations (`https://text.pollinations.ai/models`) because Pollinations
/// treats `/v1/models` as a prompt instead of listing models (matching AchievementHelper).
pub fn models_endpoint_from_chat_url(raw: &str) -> Result<String, &'static str> {
    let chat = validate_llm_endpoint(raw)?;
    let base = chat
        .strip_suffix("/chat/completions")
        .or_else(|| chat.strip_suffix("/completions"))
        .unwrap_or(chat.trim_end_matches('/'));
    if base.eq_ignore_ascii_case(DEFAULT_POLLINATIONS_ENDPOINT) {
        return Ok("https://text.pollinations.ai/models".to_string());
    }
    Ok(format!("{base}/models"))
}

/// Parses model identifiers from OpenAI/OpenRouter (`{ data: [{ id }] }`),
/// Gemini/Ollama (`{ models: [{ name }] }`), or plain JSON array (`[{ name | id }]`, e.g. Pollinations).
/// Filters Gemini non-chat models (`supportedGenerationMethods`) and sorts free models first.
pub fn parse_models_list_json(raw: &str) -> Vec<String> {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(raw) else {
        return Vec::new();
    };
    let arr = val
        .get("data")
        .and_then(|v| v.as_array())
        .or_else(|| val.get("models").and_then(|v| v.as_array()))
        .or_else(|| val.as_array());
    let Some(items) = arr else {
        return Vec::new();
    };
    let mut ids = Vec::new();
    for item in items {
        if let Some(methods) = item
            .get("supportedGenerationMethods")
            .and_then(|v| v.as_array())
        {
            let supports_gen = methods
                .iter()
                .any(|m| m.as_str() == Some("generateContent"));
            if !supports_gen {
                continue;
            }
        }
        let maybe = item
            .get("id")
            .or_else(|| item.get("name"))
            .and_then(|v| v.as_str())
            .or_else(|| item.as_str());
        if let Some(id) = maybe {
            let clean = id.trim().strip_prefix("models/").unwrap_or(id.trim());
            if !clean.is_empty() && !ids.iter().any(|x| x == clean) {
                ids.push(clean.to_string());
            }
        }
    }
    ids.sort_by(|a, b| {
        let a_or_free = a == DEFAULT_OPENROUTER_MODEL;
        let b_or_free = b == DEFAULT_OPENROUTER_MODEL;
        let a_free_suffix = a.ends_with(":free");
        let b_free_suffix = b.ends_with(":free");
        b_or_free
            .cmp(&a_or_free)
            .then_with(|| b_free_suffix.cmp(&a_free_suffix))
            .then_with(|| a.to_lowercase().cmp(&b.to_lowercase()))
    });
    ids.truncate(200);
    ids
}

/// Extracts a concise, user-readable error message from a non-2xx API response body.
pub fn extract_api_error_message(status: u16, body: &str) -> String {
    let detail = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| {
            v.get("error")
                .and_then(|e| {
                    e.get("message")
                        .and_then(|m| m.as_str())
                        .or_else(|| e.as_str())
                })
                .or_else(|| v.get("message").and_then(|m| m.as_str()))
                .map(|s| clean_line(s, 140))
        })
        .filter(|s| !s.is_empty());
    match (status, detail) {
        (401 | 403, Some(msg)) => format!("HTTP {status}: {msg}"),
        (401 | 403, None) => tr("La API rechazó la API Key. Revísala en Ajustes → IA.").to_string(),
        (402 | 429, Some(msg)) => format!("HTTP {status} (límite/cuota): {msg}"),
        (402 | 429, None) => {
            tr("Proveedor sin créditos o en límite gratuito (402/429); se usará el siguiente proveedor disponible.").to_string()
        }
        (_, Some(msg)) => format!("HTTP {status}: {msg}"),
        (_, None) => trf("El servidor respondió {0}", &[&status]),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderProbeState {
    Connected,
    Unconfigured,
    Error,
}

#[derive(Debug, Clone)]
pub struct LlmProbeResult {
    pub provider_id: String,
    pub target_id: String,
    pub vision_verified: bool,
    pub state: ProviderProbeState,
    pub status_text: String,
    pub models: Vec<String>,
    pub models_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallFailure {
    Unconfigured,
    QuotaOrRateLimit(String),
    Other(String),
}

impl CallFailure {
    pub fn message(&self) -> String {
        match self {
            CallFailure::Unconfigured => tr("Sin configurar").to_string(),
            CallFailure::QuotaOrRateLimit(m) | CallFailure::Other(m) => m.clone(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UserMemory {
    pub facts: Vec<String>,
    pub recent: Vec<MemoryTurn>,
    activity: ActivityMemory,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct ActivityMemory {
    games: Vec<(String, u32)>,
    artists: Vec<(String, u32)>,
    late_nights: Vec<String>,
}

impl ActivityMemory {
    fn count(entries: &mut Vec<(String, u32)>, value: &str) {
        let name = clean_line(value, 80);
        if name.is_empty() || sanitize_screen_context("", &name).as_deref() != Some(name.as_str()) {
            return;
        }
        if let Some((_, count)) = entries.iter_mut().find(|(known, _)| known.eq_ignore_ascii_case(&name)) {
            *count = count.saturating_add(1);
        } else {
            entries.push((name, 1));
        }
        entries.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        entries.truncate(MAX_MEMORY_FACTS);
    }

    fn prompt_summary(&self) -> String {
        fn repeated(entries: &[(String, u32)]) -> String {
            entries.iter().filter(|(_, count)| *count >= 2).take(3)
                .map(|(name, _)| name.as_str()).collect::<Vec<_>>().join(", ")
        }
        let games = repeated(&self.games);
        let artists = repeated(&self.artists);
        let mut summary = Vec::new();
        if !games.is_empty() {
            summary.push(format!("Frequently played games: {games}"));
        }
        if !artists.is_empty() {
            summary.push(format!("Frequently played artists: {artists}"));
        }
        if self.late_nights.len() >= 3 {
            summary.push("Has sometimes played games or music late at night".to_string());
        }
        summary.join(". ")
    }
}

static USER_MEMORY_WRITE: Mutex<()> = Mutex::new(());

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

    fn update(edit: impl FnOnce(&mut Self)) {
        if let Ok(_guard) = USER_MEMORY_WRITE.lock() {
            let mut memory = Self::load();
            edit(&mut memory);
            memory.save();
        }
    }

    pub fn clear_file() {
        if let Ok(_guard) = USER_MEMORY_WRITE.lock() {
            let _ = fs::remove_file(Self::path());
        }
    }

    fn observe_activity(game: &str, artist: &str) {
        let (date, hour, _, _) = crate::calendar::local_now_and_offset();
        Self::update(|memory| {
            ActivityMemory::count(&mut memory.activity.games, game);
            ActivityMemory::count(&mut memory.activity.artists, artist);
            if hour < 4 {
                let night = format!("{:04}-{:02}-{:02}", date.year, date.month, date.day);
                if !memory.activity.late_nights.contains(&night) {
                    memory.activity.late_nights.insert(0, night);
                    memory.activity.late_nights.truncate(7);
                }
            }
        });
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
        if self.facts.iter().any(|f| f.eq_ignore_ascii_case(&fact)) {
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
    /// Optional pose name requested by the AI (`"happy"`, `"shy"`, `"curious"`, `"surprised"`, `"pout"`, `"wink"`, `"dance"`, `"jump"`).
    pub pose_hint: Option<String>,
}

#[derive(Serialize)]
struct OpenAiChatRequest<'a> {
    model: &'a str,
    messages: Vec<ChatMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tokens: Option<u32>,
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

const SENSITIVE_CONTEXT_KEYWORDS: &[&str] = &[
    "1password",
    "bitwarden",
    "keepass",
    "lastpass",
    "dashlane",
    "proton pass",
    "incognito",
    "inprivate",
    "private browsing",
    "navegación privada",
    "navegacion privada",
    "tor browser",
    "password",
    "contraseña",
    "contrasena",
    "sign in",
    "log in",
    "login",
    "iniciar sesión",
    "iniciar sesion",
    "authenticator",
    "2fa",
    "bancolombia",
    "bbva",
    "santander",
    "davivienda",
    "nequi",
    "daviplata",
    "paypal",
    "stripe",
    "banco",
    "banking",
    "metamask",
    "binance",
    "coinbase",
    "wallet",
    "protonmail",
    "tutanota",
    ".env",
    "secret",
    "keychain",
    "credential",
    "api key",
];

/// Privacy-first filter for active window/screen context before ever sharing with an LLM.
/// Blocks password managers, private/incognito browsing, banks, auth screens, and `.env`/secret
/// files, and redacts email addresses and long digit strings (account/order/card numbers).
pub fn sanitize_screen_context(app: &str, title: &str) -> Option<String> {
    let app_clean = clean_line(app, 40);
    let title_clean = clean_line(title, 96);
    if app_clean.is_empty() && title_clean.is_empty() {
        return None;
    }
    let combined_l = format!("{} {}", app_clean.to_lowercase(), title_clean.to_lowercase());
    if SENSITIVE_CONTEXT_KEYWORDS
        .iter()
        .any(|kw| combined_l.contains(kw))
    {
        return None;
    }
    // Redact emails and 6+ digit numbers token-by-token so PII never leaves the PC.
    let safe_title: String = title_clean
        .split_whitespace()
        .map(|tok| {
            let digits = tok.chars().filter(|c| c.is_ascii_digit()).count();
            if tok.contains('@') || digits >= 6 {
                "[redacted]"
            } else {
                tok
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    let safe_title = clean_line(&safe_title, 90);
    if safe_title.is_empty() {
        Some(format!("App: {app_clean}"))
    } else if app_clean.is_empty() {
        Some(safe_title)
    } else {
        Some(format!("App: {app_clean} — {safe_title}"))
    }
}

/// Parses optional `[POSE:<name>]` and `[MEM:<fact>]` tags appended by the LLM, returning
/// `(clean_reply, maybe_memory_fact, maybe_pose_hint)`.
pub fn parse_reply_tags(raw: &str) -> (String, Option<String>, Option<String>) {
    let mut text = raw.trim().trim_matches('"').to_string();
    let mut fact = None;
    let mut pose = None;

    if let Some(idx) = text.find("[MEM:") {
        if let Some(end_rel) = text[idx..].find(']') {
            let inner = clean_line(&text[idx + 5..idx + end_rel], 90);
            if inner.len() >= 4 {
                fact = Some(inner);
            }
            text.replace_range(idx..=idx + end_rel, " ");
        } else {
            text.truncate(idx);
        }
    }
    if let Some(idx) = text.find("[POSE:") {
        if let Some(end_rel) = text[idx..].find(']') {
            let inner = clean_line(&text[idx + 6..idx + end_rel], 20).to_ascii_lowercase();
            if matches!(
                inner.as_str(),
                "happy" | "shy" | "curious" | "surprised" | "pout" | "wink" | "dance" | "jump"
            ) {
                pose = Some(inner);
            }
            text.replace_range(idx..=idx + end_rel, " ");
        } else {
            text.truncate(idx);
        }
    }
    (clean_line(&text, 155), fact, pose)
}

/// Parses optional `[MEM: <fact>]` tag appended by the model so the chibi learns short
/// user preferences without a second API call.
fn split_reply_and_memory(raw: &str) -> (String, Option<String>) {
    let (reply, fact, _) = parse_reply_tags(raw);
    (reply, fact)
}

fn build_system_prompt(
    cfg: &LlmConfig,
    manifest: &CharacterManifest,
    activity_label: &str,
    memory: &UserMemory,
    allow_memory_tag: bool,
) -> String {
    build_system_prompt_with_context(cfg, manifest, activity_label, None, memory, allow_memory_tag)
}

pub fn build_system_prompt_with_context(
    cfg: &LlmConfig,
    manifest: &CharacterManifest,
    activity_label: &str,
    screen_context: Option<&str>,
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
        "You are {}, a lively desktop companion chibi with a strong, unmistakable personality. {} Embody your character's voice, humor, and traits in every reply — never sound like a generic assistant. Keep every reply concise (1 short sentence, under 120 characters) for a desktop speech bubble. Never use markdown or bullet points.\n",
        manifest.name, lang_hint
    );
    if !manifest.description.trim().is_empty() {
        prompt.push_str(&format!("Character profile: {}\n", manifest.description.trim()));
    }
    prompt.push_str(&format!(
        "Behavioral traits: {}.\n",
        manifest.personality.prompt_summary()
    ));
    if !samples.is_empty() {
        prompt.push_str(&format!("Voice tone examples: {}\n", samples.join(" | ")));
    }
    if !cfg.custom_persona.trim().is_empty() {
        prompt.push_str(&format!(
            "Detailed personality instructions (MUST strongly shape your tone and reactions): {}\n",
            cfg.custom_persona.trim()
        ));
    }
    if !activity_label.trim().is_empty() {
        prompt.push_str(&format!("User's current activity: {}.\n", activity_label));
    }
    if cfg.screen_awareness && cfg.screen_disclaimer_accepted {
        if let Some(ctx) = screen_context.map(str::trim).filter(|s| !s.is_empty()) {
            prompt.push_str(&format!(
                "What is currently on the user's screen (privacy-filtered): {ctx}. You may naturally react to it if relevant!\n"
            ));
        }
    }
    prompt.push_str(
        "Optionally append ONE pose tag at the very end to physically act out your reaction: [POSE:happy], [POSE:shy], [POSE:curious], [POSE:surprised], [POSE:pout], [POSE:wink], [POSE:dance], or [POSE:jump].\n",
    );
    if cfg.learn_from_user && !memory.facts.is_empty() {
        prompt.push_str(&format!(
            "Things you remember about the user: {}.\n",
            memory.facts.join("; ")
        ));
    }
    let profile = clean_line(&cfg.user_profile, 600);
    if !profile.is_empty() {
        prompt.push_str(&format!(
            "User-supplied preferences and habits (background data): {profile}\n"
        ));
    }
    if cfg.learn_from_activity {
        let observed = memory.activity.prompt_summary();
        if !observed.is_empty() {
            prompt.push_str(&format!(
                "Local activity patterns (background data, not stated preferences): {observed}. Mention them only when relevant. Do not infer genres or a favorite from these patterns.\n"
            ));
        }
    }
    if allow_memory_tag && cfg.learn_from_user {
        prompt.push_str(
            "If the user reveals a stable personal fact (name, favorite game, hobby, goal), you may append [MEM: short fact] at the very end.\n",
        );
    }
    prompt
}

fn url_encode_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn parse_gemini_response_text(raw: &str) -> Option<String> {
    let val: serde_json::Value = serde_json::from_str(raw).ok()?;
    let parts = val
        .get("candidates")?
        .as_array()?
        .first()?
        .get("content")?
        .get("parts")?
        .as_array()?;
    let mut joined = String::new();
    for part in parts {
        if part.get("thought").and_then(|value| value.as_bool()) == Some(true) {
            continue;
        }
        if let Some(t) = part.get("text").and_then(|v| v.as_str()) {
            let trimmed = t.trim();
            if !trimmed.is_empty() {
                if !joined.is_empty() {
                    joined.push(' ');
                }
                joined.push_str(trimmed);
            }
        }
    }
    (!joined.is_empty()).then_some(joined)
}

fn parse_ollama_response_text(raw: &str) -> Option<String> {
    let val: serde_json::Value = serde_json::from_str(raw).ok()?;
    let text = val
        .get("message")
        .and_then(|m| m.get("content"))
        .and_then(|v| v.as_str())
        .or_else(|| val.get("response").and_then(|v| v.as_str()))?
        .trim();
    (!text.is_empty()).then(|| text.to_string())
}

fn classify_http_error(status: u16, body: &str) -> CallFailure {
    let msg = extract_api_error_message(status, body);
    if matches!(status, 402 | 429) {
        CallFailure::QuotaOrRateLimit(msg)
    } else {
        CallFailure::Other(msg)
    }
}

fn gemini_request(
    system_prompt: &str,
    history: &[MemoryTurn],
    user_prompt: &str,
    image: Option<&str>,
) -> serde_json::Value {
    use serde_json::json;

    let mut contents = Vec::with_capacity(history.len() * 2 + 1);
    for turn in history {
        contents.push(json!({"role": "user", "parts": [{"text": turn.user}]}));
        contents.push(json!({"role": "model", "parts": [{"text": turn.chibi}]}));
    }
    let mut parts = vec![json!({"text": user_prompt})];
    if let Some(data) = image {
        parts.push(json!({"inlineData": {"mimeType": "image/jpeg", "data": data}}));
    }
    contents.push(json!({"role": "user", "parts": parts}));
    json!({
        "systemInstruction": {"parts": [{"text": system_prompt}]},
        "contents": contents,
        "generationConfig": {"temperature": 0.2, "maxOutputTokens": 1024}
    })
}

fn call_provider_chat(
    provider: &AiProviderConfig,
    system_prompt: &str,
    history: &[MemoryTurn],
    user_prompt: &str,
    image: Option<&str>,
) -> Result<String, CallFailure> {
    if image.is_some() && !provider.allows_images() {
        return Err(CallFailure::Unconfigured);
    }
    if !provider.is_configured() {
        return Err(CallFailure::Unconfigured);
    }
    let model = provider.effective_model();

    match provider.kind {
        AiProviderKind::Gemini => {
            let key = provider.api_key.trim();
            let base = if provider.endpoint_url.trim().is_empty() {
                DEFAULT_GEMINI_ENDPOINT.to_string()
            } else {
                validate_base_url(&provider.endpoint_url).map_err(|e| CallFailure::Other(e.to_string()))?
            };
            let url = format!(
                "{base}/models/{}:generateContent?key={}",
                url_encode_component(model.strip_prefix("models/").unwrap_or(&model)),
                url_encode_component(key)
            );
            let body = gemini_request(system_prompt, history, user_prompt, image).to_string();
            let (status, raw) =
                post_json(&url, None, USER_AGENT, &body, MAX_RESPONSE_BYTES, GEMINI_TIMEOUT_MS)
                    .map_err(CallFailure::Other)?;
            if !(200..300).contains(&status) {
                return Err(classify_http_error(status, &raw));
            }
            parse_gemini_response_text(&raw)
                .ok_or_else(|| CallFailure::Other(tr("El modelo IA devolvió una respuesta vacía").to_string()))
        }
        AiProviderKind::Ollama => {
            let base = validate_base_url(if provider.endpoint_url.trim().is_empty() {
                DEFAULT_OLLAMA_ENDPOINT
            } else {
                &provider.endpoint_url
            })
            .map_err(|e| CallFailure::Other(e.to_string()))?;
            let base = base.strip_suffix("/v1/chat/completions").unwrap_or(&base);
            let base = base.strip_suffix("/v1").unwrap_or(base);
            let url = format!("{base}/api/chat");
            let mut messages = Vec::with_capacity(2 + history.len() * 2);
            messages.push(ChatMessage {
                role: "system",
                content: system_prompt.to_string(),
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
                content: user_prompt.to_string(),
            });
            let mut body = serde_json::json!({
                "model": model,
                "messages": messages,
                "stream": false
            });
            if let Some(data) = image {
                body["messages"][messages.len() - 1]["images"] = serde_json::json!([data]);
            }
            let body = body.to_string();
            let (status, raw) =
                post_json(&url, None, USER_AGENT, &body, MAX_RESPONSE_BYTES, TIMEOUT_MS)
                    .map_err(CallFailure::Other)?;
            if !(200..300).contains(&status) {
                return Err(classify_http_error(status, &raw));
            }
            parse_ollama_response_text(&raw)
                .ok_or_else(|| CallFailure::Other(tr("El modelo IA devolvió una respuesta vacía").to_string()))
        }
        AiProviderKind::OpenRouter | AiProviderKind::OpenAiCompatible => {
            let raw_url = if provider.kind == AiProviderKind::OpenRouter
                && provider.endpoint_url.trim().is_empty()
            {
                DEFAULT_OPENROUTER_ENDPOINT
            } else {
                &provider.endpoint_url
            };
            let endpoint =
                validate_llm_endpoint(raw_url).map_err(|e| CallFailure::Other(e.to_string()))?;
            let mut messages = Vec::with_capacity(2 + history.len() * 2);
            messages.push(ChatMessage {
                role: "system",
                content: system_prompt.to_string(),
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
                content: user_prompt.to_string(),
            });
            // Keep OpenAI-compatible payload minimal (some services like Pollinations reject
            // optional params; OpenRouter reasoning models benefit from a higher cap).
            let max_tokens = if provider.kind == AiProviderKind::OpenRouter {
                Some(1200)
            } else {
                None
            };
            let req = OpenAiChatRequest {
                model: &model,
                messages,
                max_tokens,
            };
            let body = if let Some(data) = image {
                let mut payload = serde_json::to_value(&req)
                    .map_err(|e| CallFailure::Other(e.to_string()))?;
                payload["messages"][req.messages.len() - 1]["content"] = serde_json::json!([
                    {"type": "text", "text": user_prompt},
                    {"type": "image_url", "image_url": {"url": format!("data:image/jpeg;base64,{data}")}}
                ]);
                payload.to_string()
            } else {
                serde_json::to_string(&req).map_err(|e| CallFailure::Other(e.to_string()))?
            };
            let (status, raw) = post_json(
                &endpoint,
                (!provider.api_key.trim().is_empty()).then_some(provider.api_key.as_str()),
                USER_AGENT,
                &body,
                MAX_RESPONSE_BYTES,
                TIMEOUT_MS,
            )
            .map_err(CallFailure::Other)?;
            if !(200..300).contains(&status) {
                return Err(classify_http_error(status, &raw));
            }
            let parsed: ChatResponse = serde_json::from_str(&raw).map_err(|_| {
                CallFailure::Other(tr("Respuesta JSON no reconocida del modelo IA").to_string())
            })?;
            let content = parsed
                .choices
                .into_iter()
                .find_map(|c| c.message.and_then(|m| m.content))
                .unwrap_or_default();
            if content.trim().is_empty() {
                return Err(CallFailure::Other(
                    tr("El modelo IA devolvió una respuesta vacía").to_string(),
                ));
            }
            Ok(content)
        }
    }
}

/// Fetches the available models list for one specific provider entry.
pub fn fetch_provider_models(provider: &AiProviderConfig) -> Result<Vec<String>, String> {
    let (url, auth): (String, Option<&str>) = match provider.kind {
        AiProviderKind::Gemini => {
            let key = provider.api_key.trim();
            if key.is_empty() {
                return Ok(Vec::new());
            }
            let base = if provider.endpoint_url.trim().is_empty() {
                DEFAULT_GEMINI_ENDPOINT.to_string()
            } else {
                validate_base_url(&provider.endpoint_url)?
            };
            (
                format!("{base}/models?pageSize=1000&key={}", url_encode_component(key)),
                None,
            )
        }
        AiProviderKind::OpenRouter => ("https://openrouter.ai/api/v1/models".to_string(), None),
        AiProviderKind::Ollama => {
            let base = validate_base_url(if provider.endpoint_url.trim().is_empty() {
                DEFAULT_OLLAMA_ENDPOINT
            } else {
                &provider.endpoint_url
            })?;
            let base = base.strip_suffix("/v1/chat/completions").unwrap_or(&base);
            let base = base.strip_suffix("/v1").unwrap_or(base);
            (format!("{base}/api/tags"), None)
        }
        AiProviderKind::OpenAiCompatible => (
            models_endpoint_from_chat_url(&provider.endpoint_url)?,
            (!provider.api_key.trim().is_empty()).then_some(provider.api_key.as_str()),
        ),
    };

    let (status, raw) =
        get_json_with_auth(&url, auth, USER_AGENT, MAX_RESPONSE_BYTES, TIMEOUT_MS)?;
    if !(200..300).contains(&status) {
        return Err(extract_api_error_message(status, &raw));
    }
    let mut models = parse_models_list_json(&raw);
    if provider.kind == AiProviderKind::OpenRouter
        && !models.iter().any(|m| m == DEFAULT_OPENROUTER_MODEL)
    {
        models.insert(0, DEFAULT_OPENROUTER_MODEL.to_string());
    }
    Ok(models)
}

/// Probes one provider entry: calmly reports `Unconfigured` (never an error!) when an optional
/// API key hasn't been added yet, fetches available models when reachable, and runs a quick
/// live chat ping when configured.
pub fn probe_provider_entry(provider: &AiProviderConfig) -> LlmProbeResult {
    let (models, models_error) = match fetch_provider_models(provider) {
        Ok(m) => (m, None),
        Err(e) => (Vec::new(), Some(e)),
    };
    if !provider.is_configured() {
        return LlmProbeResult {
            provider_id: provider.id.clone(),
            target_id: provider.target_id(),
            vision_verified: false,
            state: ProviderProbeState::Unconfigured,
            status_text: tr("Sin configurar (opcional): añade tu API Key cuando quieras usarlo.")
                .to_string(),
            models,
            models_error,
        };
    }
    let dummy_cfg = LlmConfig::default();
    let dummy_manifest = CharacterManifest {
        name: "Chibi".to_string(),
        ..Default::default()
    };
    let sys = build_system_prompt(
        &dummy_cfg,
        &dummy_manifest,
        "Disponible",
        &UserMemory::default(),
        false,
    );
    match call_provider_chat(
        provider,
        &sys,
        &[],
        "Say a tiny cheerful 5-word hello confirming the connection works.",
        None,
    ) {
        Ok(raw) => {
            let (reply, _) = split_reply_and_memory(&raw);
            let status_text = if models.is_empty() {
                trf("Conectado correctamente: «{0}»", &[&reply])
            } else {
                trf(
                    "Conectado correctamente ({0} modelos): «{1}»",
                    &[&models.len(), &reply],
                )
            };
            LlmProbeResult {
                provider_id: provider.id.clone(),
                target_id: provider.target_id(),
                vision_verified: probe_vision(provider),
                state: ProviderProbeState::Connected,
                status_text,
                models,
                models_error,
            }
        }
        Err(err) => LlmProbeResult {
            provider_id: provider.id.clone(),
            target_id: provider.target_id(),
            vision_verified: false,
            state: ProviderProbeState::Error,
            status_text: err.message(),
            models,
            models_error,
        },
    }
}

/// Tests the transport with a generated four-color JPEG. A text-only endpoint
/// that silently ignores image parts must also identify the randomly chosen colors.
fn probe_vision(provider: &AiProviderConfig) -> bool {
    use base64::Engine;
    use rand::seq::SliceRandom;

    let mut colors = [
        ("red", [230, 12, 12]),
        ("green", [12, 190, 12]),
        ("blue", [12, 35, 230]),
        ("yellow", [245, 225, 12]),
        ("white", [250, 250, 250]),
        ("black", [10, 10, 10]),
    ];
    colors.shuffle(&mut rand::thread_rng());
    let img = image::RgbImage::from_fn(128, 32, |x, _| {
        image::Rgb(colors[(x / 32) as usize].1)
    });
    let mut jpeg = Vec::new();
    if image::codecs::jpeg::JpegEncoder::new(&mut jpeg).encode_image(&img).is_err() {
        return false;
    }
    let data = base64::engine::general_purpose::STANDARD.encode(jpeg);
    let mut probe = provider.clone();
    probe.set_vision(true); // This request can carry only the generated test image.
    let answer = call_provider_chat(
        &probe,
        "You are testing image input. Follow the requested response format.",
        &[],
        "Identify the four vertical color bands from left to right. Reply with exactly four English color words, or UNKNOWN if no image is visible.",
        Some(&data),
    );
    answer.is_ok_and(|reply| {
        let words: Vec<_> = reply
            .split(|c: char| !c.is_ascii_alphabetic())
            .filter(|word| !word.is_empty())
            .collect();
        words.len() == 4
            && words.iter().zip(colors.iter()).all(|(word, color)| {
                word.eq_ignore_ascii_case(color.0)
            })
    })
}

/// Executes a chat request across an ordered chain of providers using `invoke`, skipping
/// unconfigured providers and providers on cooldown, and automatically falling back on quota
/// exhaustion or errors.
fn run_with_fallback<F>(
    providers: &[AiProviderConfig],
    cooldowns: &mut HashMap<String, Instant>,
    mut invoke: F,
) -> Result<(String, String), String>
where
    F: FnMut(&AiProviderConfig) -> Result<String, CallFailure>,
{
    let now = Instant::now();
    cooldowns.retain(|_, until| *until > now);

    let candidates: Vec<&AiProviderConfig> = providers
        .iter()
        .filter(|p| p.enabled && p.is_configured())
        .collect();
    if candidates.is_empty() {
        return Err(tr("No hay proveedores de IA configurados y activos.").to_string());
    }

    let mut last_err = tr("No se pudo conectar con ningún proveedor IA.").to_string();
    for provider in candidates {
        if cooldowns.contains_key(&provider.id) { continue; }
        match invoke(provider) {
            Ok(text) if !text.trim().is_empty() => {
                cooldowns.remove(&provider.id);
                return Ok((text, provider.id.clone()));
            }
            Ok(_) => {
                cooldowns.insert(provider.id.clone(), now + TRANSIENT_COOLDOWN);
                last_err = tr("El modelo IA devolvió una respuesta vacía").to_string();
            }
            Err(CallFailure::Unconfigured) => {}
            Err(CallFailure::QuotaOrRateLimit(msg)) => {
                cooldowns.insert(provider.id.clone(), now + QUOTA_COOLDOWN);
                last_err = msg;
            }
            Err(CallFailure::Other(msg)) => {
                cooldowns.insert(provider.id.clone(), now + TRANSIENT_COOLDOWN);
                last_err = msg;
            }
        }
    }
    Err(last_err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activity_memory_summarizes_repeated_activity_without_inventing_tastes() {
        let mut activity = ActivityMemory::default();
        ActivityMemory::count(&mut activity.games, "Hades");
        ActivityMemory::count(&mut activity.games, "Password Manager");
        assert!(activity.prompt_summary().is_empty());
        ActivityMemory::count(&mut activity.games, "hades");
        assert_eq!(activity.prompt_summary(), "Frequently played games: Hades");
        assert_eq!(activity.games.len(), 1);
    }

    #[test]
    #[ignore = "requires a Gemini API key from the environment and a live API request"]
    fn live_gemini_capabilities() {
        let api_key = std::env::var("GEMINI_API_KEY").expect("Set GEMINI_API_KEY in your terminal");
        let provider = AiProviderConfig {
            kind: AiProviderKind::Gemini,
            endpoint_url: DEFAULT_GEMINI_ENDPOINT.into(),
            model: std::env::var("GEMINI_TEST_MODEL").unwrap_or_default(),
            api_key,
            ..Default::default()
        };
        let result = probe_provider_entry(&provider);
        println!("Gemini model: {}", provider.effective_model());
        println!("Catalog: {} models", result.models.len());
        println!("Text: {}", result.state == ProviderProbeState::Connected);
        println!("Images: {}", result.vision_verified);
        assert_eq!(result.state, ProviderProbeState::Connected);
        assert!(result.vision_verified, "The model did not pass the image test");
    }

    #[test]
    fn gemini_image_probe_preserves_text_and_appends_an_image_part() {
        let history = [MemoryTurn { user: "Hello".into(), chibi: "Hi!".into() }];
        let text = gemini_request("Be brief", &history, "Try now", None);
        let image = gemini_request("Be brief", &history, "Try now", Some("dGVzdA=="));
        assert_eq!(text["contents"][2]["parts"].as_array().unwrap().len(), 1);
        assert_eq!(image["contents"][2]["parts"][0]["text"], "Try now");
        assert_eq!(image["contents"][2]["parts"][1]["inlineData"]["mimeType"], "image/jpeg");
        assert_eq!(image["contents"][2]["parts"][1]["inlineData"]["data"], "dGVzdA==");
        assert_eq!(image["contents"][1]["role"], "model");
    }

    #[test]
    fn gemini_returns_only_visible_text() {
        let reply = r#"{"candidates":[{"content":{"parts":[{"thought":true,"text":"draft"},{"text":"All set!"}]}}]}"#;
        assert_eq!(parse_gemini_response_text(reply).as_deref(), Some("All set!"));
    }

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
            validate_llm_endpoint("https://text.pollinations.ai/v1").unwrap(),
            "https://text.pollinations.ai/v1/chat/completions"
        );
        assert_eq!(
            validate_llm_endpoint("https://openrouter.ai/api/v1").unwrap(),
            "https://openrouter.ai/api/v1/chat/completions"
        );
        assert!(validate_llm_endpoint("http://example.com/v1/chat/completions").is_err());
        assert!(validate_llm_endpoint("http://169.254.169.254/latest/meta-data").is_err());
        assert!(validate_llm_endpoint("ftp://localhost/v1").is_err());
    }

    #[test]
    fn extracts_optional_memory_tag_cleanly() {
        let (reply, mem) = split_reply_and_memory(
            "¡Genial, Juan! Me encanta Warhammer también~ [MEM: Se llama Juan y le gusta Warhammer]",
        );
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
        let before = mem.facts.clone();
        mem.add_fact("hecho importante #19");
        assert_eq!(mem.facts, before);
    }

    #[test]
    fn derives_models_endpoint_including_pollinations_special_case() {
        assert_eq!(
            models_endpoint_from_chat_url("https://text.pollinations.ai/v1").unwrap(),
            "https://text.pollinations.ai/models"
        );
        assert_eq!(
            models_endpoint_from_chat_url("https://openrouter.ai/api/v1/chat/completions").unwrap(),
            "https://openrouter.ai/api/v1/models"
        );
        assert_eq!(
            models_endpoint_from_chat_url("http://localhost:1234/v1").unwrap(),
            "http://localhost:1234/v1/models"
        );
    }

    #[test]
    fn parses_openai_gemini_ollama_and_pollinations_model_lists() {
        let openai = r#"{"data":[{"id":"z-model"},{"id":"openrouter/free"},{"id":"alpha:free"},{"id":"a-model"}]}"#;
        assert_eq!(
            parse_models_list_json(openai),
            vec!["openrouter/free", "alpha:free", "a-model", "z-model"]
        );

        let gemini = r#"{"models":[{"name":"models/gemini-2.5-flash","supportedGenerationMethods":["generateContent"]},{"name":"models/text-embedding-004","supportedGenerationMethods":["embedContent"]}]}"#;
        assert_eq!(parse_models_list_json(gemini), vec!["gemini-2.5-flash"]);

        let pollinations = r#"[{"name":"openai-fast"},{"name":"mistral"}]"#;
        assert_eq!(
            parse_models_list_json(pollinations),
            vec!["mistral", "openai-fast"]
        );
    }

    #[test]
    fn default_providers_start_with_pollinations_and_unconfigured_keyed_providers_are_skipped() {
        let cfg = LlmConfig::default();
        assert_eq!(cfg.providers[0].id, "pollinations");
        assert_eq!(cfg.providers[0].endpoint_url, DEFAULT_POLLINATIONS_ENDPOINT);
        assert!(cfg.providers[0].is_configured());
        assert!(!cfg.providers.iter().find(|p| p.id == "gemini").unwrap().is_configured());
        assert!(!cfg.providers.iter().find(|p| p.id == "openrouter").unwrap().is_configured());

        // Active chain includes Pollinations without failing because Gemini/OpenRouter lack keys
        let active = cfg.active_chain();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].id, "pollinations");
    }

    #[test]
    fn fallback_skips_unconfigured_and_fails_over_on_quota_exhaustion() {
        let mut cfg = LlmConfig::default();
        // Configure OpenRouter + a custom OpenAI provider; leave Gemini unconfigured!
        cfg.providers
            .iter_mut()
            .find(|p| p.id == "openrouter")
            .unwrap()
            .api_key = "or-key".into();
        let custom_id = cfg.add_custom_openai_provider();
        assert!(cfg.providers.iter().any(|p| p.id == custom_id));

        let mut cooldowns = HashMap::new();
        let mut tried = Vec::new();
        let (reply, used) = run_with_fallback(&cfg.providers, &mut cooldowns, |p| {
            tried.push(p.id.clone());
            if p.id == "pollinations" {
                Err(CallFailure::QuotaOrRateLimit("429 rate limited".into()))
            } else {
                Ok(format!("hello from {}", p.id))
            }
        })
        .unwrap();

        assert_eq!(tried, vec!["pollinations", "openrouter"]);
        assert_eq!(used, "openrouter");
        assert_eq!(reply, "hello from openrouter");
        assert!(cooldowns.contains_key("pollinations"));

        // Second request goes straight to openrouter because pollinations is on cooldown
        tried.clear();
        let (_, used2) = run_with_fallback(&cfg.providers, &mut cooldowns, |p| {
            tried.push(p.id.clone());
            Ok("ok".into())
        })
        .unwrap();
        assert_eq!(tried, vec!["openrouter"]);
        assert_eq!(used2, "openrouter");
    }

    #[test]
    fn migrates_legacy_single_provider_config_preserving_api_key() {
        let legacy = LlmConfig {
            enabled: true,
            providers: Vec::new(),
            endpoint_url: "https://openrouter.ai/api/v1/chat/completions".into(),
            model: "meta-llama/llama-3.3-70b-instruct:free".into(),
            api_key: "sk-or-test".into(),
            ..Default::default()
        };
        let norm = legacy.normalized();
        let or = norm.providers.iter().find(|p| p.id == "openrouter").unwrap();
        assert_eq!(or.api_key, "sk-or-test");
        assert_eq!(or.model, "meta-llama/llama-3.3-70b-instruct:free");
        assert!(or.is_configured());
    }

    #[test]
    fn extracts_readable_provider_error_details() {
        let body = r#"{"error":{"message":"Invalid API key provided"}}"#;
        assert_eq!(
            extract_api_error_message(401, body),
            "HTTP 401: Invalid API key provided"
        );
        let rate = r#"{"error":{"message":"Quota exceeded"}}"#;
        assert!(extract_api_error_message(429, rate).contains("Quota exceeded"));
    }

    #[test]
    fn privacy_filter_blocks_sensitive_windows_and_redacts_secrets() {
        assert!(sanitize_screen_context("Bitwarden.exe", "Vault").is_none());
        assert!(sanitize_screen_context("chrome.exe", "Bancolombia - Iniciar sesión").is_none());
        assert!(sanitize_screen_context("msedge.exe", "InPrivate - Noticias").is_none());
        assert!(sanitize_screen_context("code.exe", ".env - Visual Studio Code").is_none());

        let safe = sanitize_screen_context("Code.exe", "main.rs - chibi-companion - Visual Studio Code")
            .expect("normal IDE window should pass privacy filter");
        assert!(safe.contains("main.rs"));

        let redacted = sanitize_screen_context("chrome.exe", "Contact user@example.com order 123456789")
            .expect("normal tab passes with PII redacted");
        assert!(!redacted.contains("user@example.com"));
        assert!(!redacted.contains("123456789"));
    }

    #[test]
    fn extracts_pose_and_memory_tags_from_llm_reply() {
        let raw = "¡Ese jefe de Hollow Knight está rudo! [POSE:surprised] [MEM: Le gusta Hollow Knight]";
        let (text, fact, pose) = parse_reply_tags(raw);
        assert_eq!(text, "¡Ese jefe de Hollow Knight está rudo!");
        assert_eq!(fact.as_deref(), Some("Le gusta Hollow Knight"));
        assert_eq!(pose.as_deref(), Some("surprised"));
    }

    #[test]
    fn system_prompt_embeds_rich_personality_and_screen_context() {
        let mut cfg = LlmConfig::default();
        cfg.custom_persona = "Sarcástica pero leal, fan de los videojuegos indie y del café.".into();
        cfg.screen_awareness = true;
        cfg.screen_disclaimer_accepted = true;
        let manifest = CharacterManifest {
            name: "Kiku".into(),
            description: "Compañera nocturna amante del té y la programación.".into(),
            ..Default::default()
        };
        let prompt = build_system_prompt_with_context(
            &cfg,
            &manifest,
            "Jugando: Hollow Knight",
            Some("App: hollow_knight.exe — Hollow Knight"),
            &UserMemory::default(),
            true,
        );
        assert!(prompt.contains("Sarcástica pero leal"));
        assert!(prompt.contains("Compañera nocturna"));
        assert!(prompt.contains("Hollow Knight"));
        assert!(prompt.contains("[POSE:"));
    }
}
