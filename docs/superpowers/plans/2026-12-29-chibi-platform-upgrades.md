# Chibi Companion — Platform & UX Upgrades Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Deliver a free-tier Cloudflare Workers Durable Objects E2EE relay + Saved/Favorite Rooms, bottom-edge clamping + 1/3 edge-hiding gesture + 2-line nameplates + song/artist display + configurable bubble duration, interactive built-in mini-games (Tic-Tac-Toe, Cup/Shell Game, Upgraded Ball Game), and downloadable Chess (+ Chess.com daily turn notifications) & Minesweeper extensions published in `Vasitos/chibi-extensions` under the `games` tag.

**Architecture:** Track 1 adds a zero-knowledge Cloudflare Worker + Hibernating Durable Object (`relay-worker/`) compatible with Chibi Link's JSON envelope + `leave` events, plus local `SavedRoom` favorites in `LinkConfig`. Track 2 refines desktop physics (`Hiding` 1/3 tuck), 2-line `draw_peer_name_badge` with GSMTC/MPRIS artist metadata, and `bubble_duration_scale`. Track 3 & 4 introduce `src/games/` (pure Rust game engines with 0 idle RAM) exposed via a new Chibi Studio `Juegos` view and signed `"game"` `.chibiext` packages published in `Vasitos/chibi-extensions`.

**Tech Stack:** Rust (`eframe`/`egui` 0.31, `tiny-skia`, `chacha20poly1305`, WinHTTP / `ureq`), TypeScript Cloudflare Workers + Durable Objects (`wrangler`, Vitest), GitHub Actions & `gh` CLI.

**Spec:** [docs/superpowers/specs/2026-12-29-chibi-platform-upgrades-design.md](file:///C:/Users/juanm/.gemini/antigravity/scratch/chibi-companion/v3-rust-custom-characters/docs/superpowers/specs/2026-12-29-chibi-platform-upgrades-design.md)

## Global Constraints

- Zero-knowledge E2EE: all Chibi Link payloads remain client-encrypted with `ChaCha20-Poly1305` (AEAD); relay never inspects plaintext, never writes SQLite/disk, and never leaks user IPs.
- Cloudflare Workers Free Plan safe: 1 DO per hashed room (`^chibi-v1-[0-9a-f]{32}$`), WebSocket Hibernation API (`ws.serializeAttachment`), max 6 sockets/room, max 4,096 B/frame, per-socket rate limit (30 frames / 10 s), 0 SQLite rows.
- Backward compatibility: `ntfy.sh` custom relay URLs and older Chibi Link clients continue to work seamlessly.
- All new user-facing UI strings MUST use `tr(...)` / `trf(...)` with matching ES/EN/JA entries in `src/i18n.rs` (passing `i18n::tests::code_and_translations_match`).
- Cross-platform: Windows (`window.rs` / WinHTTP) and Linux/macOS (`window_unix.rs` / `ureq`) must both compile cleanly with 0 warnings.
- Privacy guard: NEVER stage or commit private characters (`aura`, `lenis`, `.chibipack`) in any repository.

## Review Focus

- **Malformed / abusive relay frames or oversized payloads (> 4 KB) or > 6 peers in one Cloudflare room:** Worker must reject cleanly (`400`/`413`/`429` or WS close `1008`) without crashing or leaking other rooms' traffic.
- **Switching between Saved/Favorite Rooms while connected:** Must cleanly send `"bye"` to the old room, swap pairing code/relay without losing the previous saved room, and never duplicate entries when saving the same pairing code twice.
- **Dragging chibi far below monitor bottom (or switching monitors / disabling gravity):** Both main chibi and peer chibis must clamp cleanly to `floor_y + size/3`, enter `Hiding` gently, and pop back up on click/activity without ever getting stranded off-screen.
- **Very long game titles / song+artist strings or empty artist:** Nameplate pill must wrap cleanly onto 2 lines (truncating gracefully on line 2 only) without clipping outside the transparent window or covering the chibi's head, and fall back to `<song>` when artist is empty.
- **Uninstalled game extensions / offline Chess.com API:** Chess & Minesweeper tabs and the Chess.com daily-turn poller must stay 100% dormant (0 network requests, 0 tabs) until the user installs & enables the corresponding `.chibiext` game package, and Chess.com 404/network errors must never panic or block the UI.

---

### Task 1: Cloudflare Workers + Durable Objects Zero-Knowledge E2EE Relay (`relay-worker/`)

**Files:**
- Create: `relay-worker/package.json`
- Create: `relay-worker/tsconfig.json`
- Create: `relay-worker/wrangler.jsonc`
- Create: `relay-worker/src/index.ts`
- Create: `relay-worker/src/room.ts`
- Create: `relay-worker/test/room.test.ts`
- Create: `relay-worker/README.md`

**Interfaces:**
- Produces HTTP/WS endpoints compatible with `ChibiLinkClient`:
  - `GET /health` → `200 {"ok":true,"engine":"chibi-link-cf-v1"}`
  - `GET /<topic>/ws?sid=<optional_opaque_sid>` → WebSocket upgrade (`101`) using Hibernation API (`ctx.acceptWebSocket`), emits `{"event":"open","time":<unix>}` followed by any active peer's encrypted `lastPresence` attachment, forwards incoming `v1:...` frames to all sockets in the room, and broadcasts `{"event":"leave","sid":"<sid>","time":<unix>}` on `webSocketClose`/`webSocketError`.
  - `POST /<topic>` → accepts `v1:...` body (≤ 4,096 B) and broadcasts `{"id":"...","event":"message","time":<unix>,"message":"v1:..."}` to all connected room sockets (supports Chibi Studio one-shot chat & fallback).

- [ ] **Step 1: Write failing Worker/Room unit tests in `relay-worker/test/room.test.ts`**
  - Verify: invalid topic rejected (`400`), >4096 B rejected (`413`), non-`v1:` rejected (`400`), 7th peer rejected (`429`), per-socket burst >30 frames/10s closed (`1008`), joining peer immediately receives existing peer's encrypted `lastPresence`, and closing socket broadcasts `leave` event with opaque `sid`.
- [ ] **Step 2: Run tests (`npm test`) and verify failure**
- [ ] **Step 3: Implement `relay-worker/src/index.ts`, `relay-worker/src/room.ts`, `wrangler.jsonc`, and `README.md`**
  - Use `DurableObject` (`new_sqlite_classes: ["ChibiRoom"]` for Free Plan eligibility, 0 SQLite writes), `ws.serializeAttachment` / `ws.deserializeAttachment` for hibernatable state.
- [ ] **Step 4: Run `npm test` and verify all tests pass**
- [ ] **Step 5: Commit `relay-worker/`**

---

### Task 2: Chibi Link Client Bidirectional WS + `leave` Handling + Saved/Favorite Rooms

**Files:**
- Modify: `src/http_client.rs` (add `stream_realtime_duplex` with `WinHttpWebSocketSend` on Windows + clean outbound frame channel; preserve `ntfy.sh` fallback)
- Modify: `src/chibi_link.rs` (`SavedRoom` struct on `LinkConfig`, `upsert_saved_room`, `toggle_favorite_room`, `remove_saved_room`, `switch_to_saved_room`, handle `env.event == "leave"` to remove peer immediately, pass `?sid=<my_sid>` on WS connect, expand `act` limit `36 → 96`)
- Modify: `src/studio/views/chibi_link.rs` (Saved Rooms / Favorites section: save current room with name, star/unstar favorites sorted first, 1-click switch room, delete saved room)
- Modify: `src/i18n.rs` (ES/EN/JA translations)

**Interfaces:**
- Produces:
  - `pub struct SavedRoom { pub id: String, pub label: String, pub pairing_code: String, pub relay_url: String, pub favorite: bool, pub last_used_unix: i64 }`
  - `LinkConfig::save_current_room(&mut self, label: &str) -> Result<(), &'static str>`
  - `LinkConfig::switch_to_room(&mut self, room_id: &str) -> bool`
  - `LinkConfig::toggle_favorite_room(&mut self, room_id: &str)`
  - `LinkConfig::remove_saved_room(&mut self, room_id: &str)`

- [ ] **Step 1: Write failing unit tests in `src/chibi_link.rs`**
  - `saved_rooms_save_dedup_favorite_sort_and_switch_cleanly`
  - `leave_event_removes_peer_immediately_without_waiting_for_timeout`
  - `long_activity_labels_preserve_game_and_song_titles`
- [ ] **Step 2: Run `cargo test --lib chibi_link` and verify failure**
- [ ] **Step 3: Implement `SavedRoom` methods, `leave` handling, `?sid=` query param, and Studio Saved Rooms UI + i18n**
- [ ] **Step 4: Run `cargo test` and verify pass**
- [ ] **Step 5: Commit**

---

### Task 3: Bottom-Edge Clamp, 1/3 Edge-Hiding Gesture (`Hiding`), 2-Line Nameplates, Song+Artist & Reading Duration

**Files:**
- Modify: `src/config.rs` (`pub bubble_duration_scale: f32` default `1.0` clamped `0.5..=3.0`, `Settings::scaled_bubble_duration(base_secs: f32, text: &str) -> f32`)
- Modify: `src/music.rs` (`pub artist: String` on `ActivityStatus`, populated from `MediaSessionSnapshot` on Windows GSMTC + Unix MPRIS)
- Modify: `src/state.rs` (`CompanionState::Hiding`, `hide_depth_px()`, `max_bottom_y(area)`, clamp drag `pos_y`, spring into 1/3 hide when released below floor, pop-up on click/drag-up/activity, `active_track_title`/`active_track_artist` + `"Escuchando: <song> de <artist>"`, apply `scaled_bubble_duration` in `say()` and `show_important_bubble()`)
- Modify: `src/peer_chibi.rs` (bottom-edge clamp in `clamp_to_area` & `on_drag_release`, `PeerChibiModel::nameplate_lines() -> (String, Option<String>)`, apply `scaled_bubble_duration` for peer bubbles)
- Modify: `src/renderer.rs` (2-line compact `draw_peer_name_badge` with graceful truncation on line 2 + smooth edge-peek visual offset/bob for `CompanionState::Hiding`)
- Modify: `src/window.rs`, `src/window_unix.rs` (clamp drag Y to `max_bottom_y` on both main & peer windows, pass `bubble_duration_scale` to peer bubbles, propagate `artist` from `ActivityStatus`)
- Modify: `src/studio/mod.rs` (Settings → General slider + presets for bubble/notification reading duration)
- Modify: `src/i18n.rs` (ES/EN/JA translations)

**Interfaces:**
- Produces:
  - `CompanionState::Hiding`
  - `Settings::scaled_bubble_duration(&self, base_secs: f32, text: &str) -> f32`
  - `PeerChibiModel::nameplate_lines(&self) -> (String, Option<String>)`

- [ ] **Step 1: Write failing unit tests in `src/state.rs`, `src/peer_chibi.rs`, `src/config.rs`, and `src/music.rs`**
  - `dragging_below_floor_clamps_and_enters_one_third_hiding_then_pops_up_on_click`
  - `peer_chibi_never_gets_buried_below_one_third_edge`
  - `nameplate_lines_splits_long_game_and_music_into_two_clean_lines`
  - `scaled_bubble_duration_respects_user_scale_and_reading_length`
- [ ] **Step 2: Run targeted `cargo test` and verify failure**
- [ ] **Step 3: Implement physics clamp + `Hiding`, `artist` propagation, 2-line badge renderer, and reading-duration setting + UI**
- [ ] **Step 4: Run `cargo test` and verify pass**
- [ ] **Step 5: Commit**

---

### Task 4: Built-in Interactive Mini-Games (`src/games/` + Studio `Juegos` View)

**Files:**
- Create: `src/games/mod.rs`
- Create: `src/games/tic_tac_toe.rs` (3×3 board, Casual/Normal/Imbatible minimax AI, score tracker, chibi reaction mood)
- Create: `src/games/shell_game.rs` (3-cup animated shuffle state machine with curved swap interpolation, escalating levels/streak, reveal animation)
- Create: `src/games/ball_rally.rs` (interactive physics ball-rally mini-game with gravity, bounce, spin, combo counter, chibi dive/catch animation & particle bursts)
- Create: `src/studio/views/games.rs` (Studio `Juegos` view hosting the 3 built-in games + dynamic tabs for installed game extensions)
- Modify: `src/lib.rs`, `src/studio/mod.rs`, `src/studio/views/mod.rs`, `src/ball_game.rs`, `src/i18n.rs`

**Interfaces:**
- Produces:
  - `games::tic_tac_toe::{TicTacToe, Difficulty, Outcome}`
  - `games::shell_game::{ShellGame, ShellPhase}`
  - `games::ball_rally::BallRally`
  - `studio::views::games::GamesView` (with slot hooks for `"chess"` and `"minesweeper"` extension tabs)

- [ ] **Step 1: Write failing unit tests in `src/games/tic_tac_toe.rs`, `shell_game.rs`, `ball_rally.rs`**
  - `imbatible_ai_never_loses_and_blocks_winning_threats`
  - `shell_game_shuffles_cup_positions_and_scores_correct_guesses`
  - `ball_rally_tracks_bounces_combos_and_reset_on_miss`
- [ ] **Step 2: Run `cargo test --lib games` and verify failure**
- [ ] **Step 3: Implement the 3 interactive mini-games, livelier desktop ball spin/combo, and Studio `Juegos` view + i18n**
- [ ] **Step 4: Run `cargo test` and verify pass**
- [ ] **Step 5: Commit**

---

### Task 5: Downloadable Game Extension System + Chess (+ Chess.com Daily Turn Notifier) & Minesweeper

**Files:**
- Create: `src/games/chess.rs` (full legal move engine, castling/en passant/promotion/check/checkmate/stalemate, alpha-beta AI, FEN/PGN parser, Chess.com Public API read-only client: `/pub/player/{user}/games/to-move`, `/pub/puzzle`, `/pub/player/{user}/stats`, `/pub/player/{user}/games/archives`)
- Create: `src/games/minesweeper.rs` (guaranteed 3×3 safe first click, Beginner/Intermediate/Expert/Custom, chording, 3BV & best-time records, deterministic constraint-deduction hint solver)
- Modify: `src/extensions.rs` (support `kind = "game"`, `tags: Vec<String>`, `install_game_extension`)
- Modify: `src/plugin_host.rs` (`game_id: Option<String>` on `PluginManifest`, `installed_game_ids()`)
- Modify: `src/config.rs` (`chess_com_username: String`, `chess_turn_alerts: bool`, `minesweeper_best_secs: BTreeMap<String, u32>`)
- Modify: `src/studio/views/extensions.rs` (add `Juegos` sub-tab to browse/install/enable/uninstall game extensions from catalog)
- Modify: `src/studio/views/games.rs` (dynamically show `Ajedrez` and `Buscaminas` tabs ONLY when their respective `.chibiext` game extension is installed & enabled; render interactive Chess board + Chess.com Daily Turn / Puzzle / Stats panel and interactive Minesweeper grid + Chording + Hint button)
- Modify: `src/window.rs`, `src/window_unix.rs` (gentle 3-min background Chess.com `/games/to-move` poller ONLY when `"chess"` extension is enabled + username is set; fires chibi bubble with `scaled_bubble_duration` + optional sound when it's your turn!)
- Modify: `src/i18n.rs`, `assets/release_notes.toml`

**Interfaces:**
- Produces:
  - `games::chess::{ChessGame, ChessComClient, DailyTurnGame, DailyPuzzle, PlayerStats}`
  - `games::minesweeper::{Minesweeper, Difficulty, HintMove}`
  - `plugin_host::is_game_extension_enabled(enabled_plugins: &[String], game_id: &str) -> bool`

- [ ] **Step 1: Write failing unit tests in `src/games/chess.rs`, `src/games/minesweeper.rs`, and `src/extensions.rs`**
  - `chess_enforces_legal_moves_castling_en_passant_promotion_and_checkmate`
  - `chess_com_parses_to_move_daily_games_and_daily_puzzle_json`
  - `minesweeper_first_click_is_always_safe_zero_and_chording_reveals_neighbors`
  - `minesweeper_hint_solver_finds_deterministic_safe_cell_and_mine`
  - `game_extension_remains_locked_until_installed_and_enabled`
- [ ] **Step 2: Run `cargo test` and verify failure**
- [ ] **Step 3: Implement Chess engine + Chess.com safe read-only integration, Minesweeper engine, `"game"` extension support, Studio UI tabs, desktop Chess.com turn poller, and i18n**
- [ ] **Step 4: Run full `cargo test` + `cargo build --release` and verify 0 failures & 0 warnings**
- [ ] **Step 5: Commit**

---

### Task 6: Publish `chess.chibiext` & `minesweeper.chibiext` to `Vasitos/chibi-extensions` (with `games` Tag) + Open PRs

**Files (in `Vasitos/chibi-extensions`):**
- Create: `games/chess/extension.toml`
- Create: `games/minesweeper/extension.toml`
- Modify: catalog generator / `extensions.json` to emit `kind: "game"` & `tags: ["games"]`
- Create release/tag `games` (or PR + workflow trigger for `games` tag) in `Vasitos/chibi-extensions`

- [ ] **Step 1: Inspect `Vasitos/chibi-extensions` scripts & workflow to match exact packaging conventions**
- [ ] **Step 2: Create `chess` and `minesweeper` game extension packages, validate SHA-256 & manifest schema**
- [ ] **Step 3: Push feature branch & open PR on `Vasitos/chibi-extensions` (and verify privacy guard: 0 private characters)**
- [ ] **Step 4: Push `feat/chibi-link-cf-games-ux` & open PR on `Vasitos/chibi-companion`, watch Windows + Ubuntu Linux CI until 100% GREEN**
