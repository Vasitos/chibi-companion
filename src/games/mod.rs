//! Interactive mini-games & live desktop-chibi game reaction bridge.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::config::{data_dir, write_atomic};

pub mod ball_rally;
pub mod chess;
pub mod minesweeper;
pub mod shell_game;
pub mod tic_tac_toe;

const REACTION_FILE: &str = "game_reaction.json";
const LAUNCH_GAME_FILE: &str = "launch_game.txt";

/// Lightweight IPC event emitted by mini-games so the live desktop chibi reacts with
/// matching poses, particles, and in-character dialogue in real time.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GameReactionEvent {
    pub seq: u64,
    pub pose: String,
    pub message: String,
    pub particles: String,
    pub duration_secs: f32,
}

fn reaction_path() -> PathBuf {
    data_dir().join(REACTION_FILE)
}

fn launch_game_path() -> PathBuf {
    data_dir().join(LAUNCH_GAME_FILE)
}

/// Writes an atomic live reaction signal that the running desktop chibi picks up within ~200ms.
pub fn emit_game_reaction(pose: &str, message: &str, particles: &str, duration_secs: f32) {
    let seq = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(1);
    let ev = GameReactionEvent {
        seq,
        pose: pose.to_string(),
        message: message.to_string(),
        particles: particles.to_string(),
        duration_secs: duration_secs.clamp(1.5, 10.0),
    };
    if let Ok(json) = serde_json::to_string(&ev) {
        let _ = write_atomic(&reaction_path(), json.as_bytes());
    }
}

/// Requests Chibi Studio to open directly on a specific mini-game tab (e.g. `"ttt"`, `"shell"`,
/// `"ball"`, `"chess"`, `"minesweeper"`). Consumed once by Studio.
pub fn request_open_game(game_key: &str) {
    let _ = write_atomic(&launch_game_path(), game_key.trim().as_bytes());
}

/// Consumes any pending game-launch request written by the desktop chibi's right-click menu.
pub fn take_requested_game() -> Option<String> {
    let path = launch_game_path();
    let raw = fs::read_to_string(&path).ok()?;
    let _ = fs::remove_file(&path);
    let key = raw.trim().to_string();
    (!key.is_empty()).then_some(key)
}

/// Ultra-lightweight file-mtime watcher polled by the desktop chibi (~0.001ms per 200ms).
pub struct GameReactionWatcher {
    path: PathBuf,
    last_seq: u64,
    last_check: Instant,
}

impl Default for GameReactionWatcher {
    fn default() -> Self {
        Self::new()
    }
}

impl GameReactionWatcher {
    pub fn new() -> Self {
        let path = reaction_path();
        let initial_seq = fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<GameReactionEvent>(&s).ok())
            .map(|e| e.seq)
            .unwrap_or(0);
        Self {
            path,
            last_seq: initial_seq,
            last_check: Instant::now(),
        }
    }

    pub fn poll(&mut self) -> Option<GameReactionEvent> {
        if self.last_check.elapsed() < Duration::from_millis(200) {
            return None;
        }
        self.last_check = Instant::now();
        let raw = fs::read_to_string(&self.path).ok()?;
        let ev: GameReactionEvent = serde_json::from_str(&raw).ok()?;
        if ev.seq > self.last_seq {
            self.last_seq = ev.seq;
            Some(ev)
        } else {
            None
        }
    }
}
