# Chibi Companion — Platform & UX Upgrades Design

**Date:** 2026-12-29  
**Branch:** `feat/chibi-link-cf-games-ux`  
**Status:** Approved (updated with Saved/Favorite Rooms)  

---

## 1. Intent & Why

User testing surfaced four high-impact gaps in Chibi Companion:

1. **Chibi Link reliability:** `ntfy.sh` causes one-way visibility, ghost peers on abrupt disconnects, and strict 250 msg/day IP limits. Users need a dedicated, free-tier, DDoS-protected, zero-knowledge relay supporting many simultaneous rooms without exposing home IPs.
2. **Screen-bottom ergonomics & delight:** Dragging a chibi *below* the bottom edge leaves it stuck buried off-screen (gravity only restores from above). Users want the chibi to never get buried, while allowing a playful **1/3 edge-hiding peek** gesture.
3. **Readability & polish:** Long game/music status pills overflow on a single line, music mode does not display the track & artist, and fixed bubble durations are too fast for some readers (especially for longer notifications).
4. **Interactive games & extensible Game Store:** Current chibi games are non-interactive cutscenes. Users want lively built-in mini-games (**Tic-Tac-Toe**, **Cup/Shell Game**, **Upgraded Ball Game**) plus optional downloadable **Chess (+ Chess.com daily turn notifications)** and **Minesweeper** extensions published in `Vasitos/chibi-extensions` under a dedicated `games` tag.

---

## 2. Goals, Non-Goals & Anti-Goals

### Goals
- **Zero-knowledge E2EE security preserved everywhere:** Client-side `ChaCha20-Poly1305` (AEAD) with 160-bit CSPRNG pairing codes; relay never sees plaintext, never stores messages on disk/SQLite, and never exposes user IPs to peers.
- **Cloudflare Workers Free Plan verified & scalable:** 1 Durable Object per hashed room (`chibi-v1-<32 hex>`), WebSocket Hibernation API (`0 GB-s` idle compute, `20:1` incoming WS frame billing, `0` SQLite rows), supporting **thousands of daily active users / hundreds–thousands of concurrent rooms** for `$0/month`.
- **Zero buried chibis + cute 1/3 edge-hiding pose:** Smooth floor clamping and edge-peek hiding state for both main and peer chibis.
- **Readable 2-line nameplates + song/artist display + user-adjustable bubble duration.**
- **Interactive built-in mini-games** (Tic-Tac-Toe, Shell/Cup Game, Upgraded Ball Game) + **sandboxed downloadable game extensions** (Chess with Chess.com daily turn alerts & Minesweeper) with `0` arbitrary native code execution and `0` idle RAM when uninstalled.

### Non-Goals
- Automating or submitting moves directly into live Chess.com matches (violates Chess.com ToS / anti-cheat; Chess.com API is strictly read-only).
- Raw WebRTC P2P direct IP connections (exposes home IPs and breaks behind CGNAT/symmetric NAT without paid TURN).
- Embedding a heavy WASM runtime for downloadable games.

### Anti-Goals (Failure Modes to Prevent)
- Breaking backward compatibility with existing `ntfy.sh` relay URLs or older Chibi Link clients.
- Exceeding Cloudflare Free Plan SQLite or duration quotas via unnecessary storage writes or non-hibernating WebSockets.
- Leaking private characters (`aura`, `lenis`, `.chibipack`) into public repositories.
- High idle CPU/RAM when mini-games or game extensions are closed.

---

## 3. Approaches Considered

### Track 1 — Chibi Link Server
- **Option A (Selected): Cloudflare Worker + SQLite-class Durable Objects using WebSocket Hibernation API (Zero-Knowledge E2EE).**
  - *Trade-off:* Requires deploying the Worker once to a Cloudflare account (Free Plan `$0/month`).
  - *Why chosen:* Native Cloudflare L3/L4/L7 DDoS protection, zero IP exposure between peers, 1 isolated DO per room (unlimited rooms), instant bidirectional presence replay on connect via `ws.serializeAttachment()` (0 SQLite writes), and instant server-side disconnect broadcast on `webSocketClose()` (eliminates ghost peers). Full fallback to `ntfy.sh` remains intact.
- **Option B (Rejected): Pure WebRTC P2P + signaling Worker.** Exposes users' home IPs and fails for ~25–30% of symmetric NAT/CGNAT users without paid TURN servers.

### Track 4 — Downloadable Game Extensions
- **Option A (Selected): Signed `.chibiext` game packages (`kind = "game"`, `games` tag in `Vasitos/chibi-extensions`) unlocking native Rust/egui Studio tabs.**
  - *Trade-off:* New game types require an app release, while metadata/skins/presets update via the extension catalog.
  - *Why chosen:* 100% sandboxed (zero arbitrary code execution), <50 KB downloads, 0 MB idle RAM when not installed, native 60 FPS egui UI, and clean integration with the Chibi Companion desktop notification system.
- **Option B (Rejected): Embedded WASM game runtime.** Adds +10–15 MB binary bloat and complexity with no practical benefit for these curated games.

---

## 4. Detailed Architecture (By Track)

### Track 1: Cloudflare Workers E2EE Relay (`relay-worker/`) + Rust Client Upgrade
1. **Cloudflare Worker + Durable Object (`relay-worker/`):**
   - `wrangler.jsonc` configured with `migrations: [{ tag: "v1", new_sqlite_classes: ["ChibiRoom"] }]` (Free Plan compatible).
   - **Routing:**
     - `GET /<topic>/ws` (WebSocket upgrade) → routes to `env.CHIBI_ROOMS.getByName(topic)`.
     - `POST /<topic>` (HTTP one-shot publish for Chibi Studio & backward compatibility) → forwards encrypted `v1:...` frame into `env.CHIBI_ROOMS.getByName(topic)`.
     - `GET /health` → lightweight `200 OK` JSON status (`{ "ok": true }`).
   - **Security & DDoS / Abuse Guards:**
     - Strict topic regex: `^chibi-v1-[0-9a-f]{32}$` (rejects invalid topics with `400` before touching DOs).
     - Max **6 concurrent WebSockets per room** (`429` if exceeded).
     - Max **4,096 bytes per frame/body** (`413` if exceeded).
     - Strict `v1:` ciphertext prefix check + ASCII/base64url validation (rejects malformed garbage).
     - Per-socket sliding-window rate limit (max 30 frames / 10 s; closes abusive sockets with `1008`).
     - Zero plaintext inspection, zero IP logging, zero IP forwarding to peers, zero SQLite storage writes.
   - **Zero-Ghost & Zero-One-Way Sync Protocol (compatible with existing JSON envelope!):**
     - Uses the exact same wire JSON envelope shape (`{"id":"...","event":"open|message|leave","time":...,"message":"v1:..."}`) so `ChibiLinkClient` works seamlessly with **both** Cloudflare Workers and `ntfy.sh`!
     - Each socket's latest encrypted presence/hello frame (`v1:...`) + optional opaque `sid` tag is stored in `ws.serializeAttachment(...)` (survives hibernation, 0 SQLite rows!).
     - On WebSocket `accept()`: sends `{"event":"open","time":...}`, immediately replays every OTHER connected socket's `lastPresence` attachment to the newcomer (instant 2-way visibility!), and accepts client-sent `v1:...` frames directly over the WebSocket (`20:1` Cloudflare Free Plan quota!).
     - On `webSocketClose()` / `webSocketError()`: immediately broadcasts `{"event":"leave","sid":"<opaque_sid>","time":...}` to remaining peers in the room (instant ghost removal!).
   - **Free Plan Capacity Proof:**
     - Workers Free Plan includes **100,000 DO requests/day**, **20:1 incoming WebSocket message ratio** (2,000,000 incoming WS frames/day), **0-cost outgoing messages & pings**, **13,000 GB-s/day** with **0 GB-s during hibernation**, and **unlimited DO room instances**.
     - Typical active user (~200 WS frames/day ÷ 20 + ~2 handshakes = ~12 DO requests/day) → **~5,000–8,000 daily active users / 2,500+ concurrent rooms for `$0/month`**.
   - **Rust Client (`src/http_client.rs`, `src/chibi_link.rs`, `src/studio/views/chibi_link.rs`):**
     - Add bidirectional WebSocket send support (`WinHttpWebSocketSend` on Windows; clean HTTPS `POST` fallback on Unix/legacy `ntfy.sh`), plus handle `"event": "leave"` to remove disconnected peers immediately!
     - **Saved & Favorite Rooms (`LinkConfig.saved_rooms: Vec<SavedRoom>`):**
       - Users stay connected to **1 active room at a time**, while each group has its own completely isolated Durable Object room on Cloudflare.
       - Users can save rooms locally with a friendly name (e.g. `"Pareja"`, `"Amigos"`), star favorites (`★`), switch rooms with 1 click (gracefully sending `"bye"` to the previous room before connecting to the new one), rename, or delete saved rooms — stored strictly locally in `settings.json` (never sent to the relay).
     - Keep `ntfy.sh` 100% supported if configured as custom relay URL; add deploy guide + GitHub Actions workflow for `relay-worker/` so Vasitos can deploy to Cloudflare in 1 click and update `DEFAULT_RELAY_URL` once live (or test locally with `wrangler dev` / Vitest!).

### Track 2: Bottom-Edge Clamp, 1/3 Edge-Hiding Gesture, 2-Line Nameplates, Song/Artist & Reading Duration
1. **Bottom-Edge Clamp & 1/3 Hiding Gesture (`src/state.rs`, `src/peer_chibi.rs`, `src/window.rs`, `src/window_unix.rs`):**
   - Define `hide_depth_px = (size as f32 / 3.0).round()` and `max_pos_y = floor_y(area) + hide_depth_px`.
   - During drag, clamp `pos_y` to `[area.top - pad_top, max_pos_y + 18.0]` so the chibi can never be dragged off the bottom of the monitor.
   - New `CompanionState::Hiding` (rendered using `SpriteKey::Peek` / crouched downward bob with subtle eye-peek animation + cute bubble/sparkle when tucked!):
     - When released below `floor_y(area) + 12.0`:
       - Smoothly springs into **`floor_y(area) + hide_depth_px`** (exactly 1/3 tucked behind the bottom edge!) and enters `CompanionState::Hiding` (peeking over the taskbar edge!).
       - Clicking, dragging up, or triggering any activity/timer automatically pops the chibi back up onto `floor_y(area)` with a playful hop!
       - Same bottom-edge clamp (`<= floor_y + size/3`) applied to `PeerChibiModel` so friend/extra chibis can never get buried either!
2. **2-Line Compact Nameplates & Music Song/Artist (`src/music.rs`, `src/state.rs`, `src/peer_chibi.rs`, `src/renderer.rs`, `src/chibi_link.rs`):**
   - Add `pub artist: String` to `ActivityStatus` (`src/music.rs`) populated from `MediaSessionSnapshot` (Windows GSMTC + Linux MPRIS).
   - Expand `WirePayload.act` sanitization limit from `36` → `96` chars (still tiny inside 4 KB E2EE packets) so full game/song titles transmit cleanly without premature cut-off.
   - Format music activity as `"Escuchando: <song> de <artist>"` (or `"Escuchando: <song>"` when artist is empty).
   - Upgrade `PeerChibiModel::nameplate_lines() -> (String, Option<String>)` and `renderer::draw_peer_name_badge`:
     - When detail exists (e.g. `"Jugando: The Binding of Isaac: Repentance"` or `"Escuchando: Blinding Lights de The Weeknd"`), render a clean, compact **2-line pill**:
       - Line 1 (header, crisp): `● UeboRight · Jugando:` or `● UeboRight · Escuchando:`
       - Line 2 (detail, muted/accent, max ~34 chars with clean ellipsis): `The Binding of Isaac: Repentance` or `Blinding Lights de The Weeknd`
     - When idle or short status (`Música`, `Estudiando`, `Disponible`), keep the compact 1-line pill!
3. **Configurable Bubble & Notification Duration (`src/config.rs`, `src/state.rs`, `src/peer_chibi.rs`, `src/studio/mod.rs`):**
   - Add `pub bubble_duration_scale: f32` (default `1.0`, clamped `0.5..=3.0`) to `Settings`.
   - Helper `Settings::scaled_bubble_duration(base_secs: f32, text: &str) -> f32`: computes reading-friendly minimum (`base_secs.max(2.5 + word_count * 0.35)` for important notifications) multiplied by `bubble_duration_scale`!
   - Expose a clean slider + preset chips (`Rápido 0.7x`, `Normal 1.0x`, `Cómodo 1.5x`, `Lento 2.0x`, `Muy lento 2.5x`) in **Settings → General**.

### Track 3: Upgraded Interactive Mini-Games (Built-in Chibi Studio `Juegos` View + Live Chibi Reactions)
- Add a dedicated **`Juegos` (Games)** view in Chibi Studio (and quick-launch from chibi right-click menu) hosting 3 lively, interactive mini-games where your active chibi visibly animates & reacts:
  1. **3 en raya (Tic-Tac-Toe):**
     - Crisp 3×3 themed board with animated X/O marks, difficulty selector (`Casual`, `Normal`, `Imbatible` via minimax), score tracker (Tú / Chibi / Empates), chibi sprite portrait reacting to turns/wins/losses, and live win-line highlight + desktop chibi reaction!
  2. **¿Dónde está la bolita? (Cup / Shell Game):**
     - Smooth 60 FPS animated 3-cup shuffle (curved swap arcs using `egui::Painter`!), escalating rounds/speed (`Nivel 1..10`), streak counter, lift-cup reveal animation showing the ball, and playful chibi teasing/cheering!
  3. **Juego de la pelota mejorado (Interactive Ball Rally):**
     - Upgrade both the interactive Studio court mini-game (click/bounce physics with spin, combo multiplier, power-ups, chibi diving/jumping catches & particles) AND livelier desktop ball-throw arcs/spin/combos in `ball_game.rs` / `state.rs`!

### Track 4: Downloadable Game Extensions (`Ajedrez` & `Buscaminas`) in `Vasitos/chibi-extensions`
1. **Extension System Upgrade (`src/extensions.rs`, `src/plugin_host.rs`, `src/studio/views/extensions.rs`, `src/studio/mod.rs`):**
   - Support `kind = "game"` in `ExtensionEntry` & `.chibiext` manifests (with `game_id: "chess" | "minesweeper"`), verified by SHA-256 just like characters/themes/sounds.
   - Add a **`Juegos`** sub-tab inside **Extensions** so users browse, install, enable/disable, or uninstall game extensions cleanly.
   - Installed & enabled game extensions dynamically appear as playable tabs inside the **Juegos** section of Chibi Studio (0 UI clutter and 0 background polling when not installed!).
2. **Ajedrez Extension (`chess`):**
   - **Full playable Chess engine** in pure Rust (`src/games/chess.rs`): complete legal move generation (castling, en passant, promotion, check, checkmate, stalemate, 50-move / threefold), interactive board with legal-move dots, last-move highlight, move history (SAN/algebraic), undo, and playable AI opponent (`Fácil / Normal / Retador` via alpha-beta search with piece-square tables) with live chibi commentary!
   - **Safe Chess.com Read-Only Integration (`https://api.chess.com/pub/...`):**
     - User enters their public Chess.com username (zero password/OAuth/cookies needed!).
     - **Daily Games Turn Notifier (background poller, gentle 3-min cadence, active ONLY when Chess extension is installed & username configured):** polls `/pub/player/{user}/games/to-move` and triggers a chibi speech bubble + optional ping sound whenever it becomes your turn in any long-duration Daily game (honoring the user's configured reading duration!) with opponent name & 1-click button to open the game on Chess.com.
     - **Playable Chess.com Daily Puzzle:** fetches `/pub/puzzle` (FEN + PGN solution) so you can solve today's official Chess.com puzzle right inside Chibi Studio with your chibi cheering you on!
     - **Profile / ELO card & Recent Games Replay:** fetches `/pub/player/{user}/stats` and latest monthly archive so you can inspect your ratings and step through your recent games.
3. **Buscaminas Extension (`minesweeper`):**
   - **Expert Minesweeper engine** (`src/games/minesweeper.rs`):
     - Guaranteed safe first click (3×3 zero-opening cascade so you never die on click 1!).
     - Classic presets: Principiante (`9×9`, 10 minas), Intermedio (`16×16`, 40 minas), Experto (`30×16`, 99 minas), plus Custom.
     - **Chording** (middle-click, double-click, or click on a satisfied numbered cell reveals all unflagged neighbors instantly!).
     - **Smart Hint Solver** (uses classic Minesweeper deterministic constraint logic — 1-1 / 1-2 patterns & subset deduction — so your chibi can give a real logical hint when you're stuck!).
     - Best-time records per difficulty, 3BV efficiency score, flag counter, and live chibi reactions (nervous sweat near mines, celebration on clear, shocked pose on explosion!).
4. **`Vasitos/chibi-extensions` Publication:**
   - Package `chess.chibiext` and `minesweeper.chibiext` in `Vasitos/chibi-extensions/games/` (or `plugins/games/`), update the extension catalog schema & scripts to emit `kind: "game"` + `tags: ["games"]`, create the `games` tag/release, and open PRs on both `Vasitos/chibi-companion` and `Vasitos/chibi-extensions`.

---

## 5. Verification Plan

- **Cloudflare Worker (`relay-worker/`):** Automated unit/integration tests (Vitest + Cloudflare Workers pool / Node tests) verifying: topic validation, 4 KB payload cap, 6-peer room cap, sliding-window rate limiting, E2EE opaque broadcast, instant `lastPresence` replay to late joiners, and instant `leave` broadcast on socket close.
- **Rust (`chibi-companion`):** Full TDD unit tests for `Hiding` state + bottom-edge clamp, 2-line nameplate formatting + music artist extraction, scaled bubble durations, Tic-Tac-Toe minimax, Cup Game state transitions, Chess legal moves/checkmate/PGN/Chess.com JSON parsing, Minesweeper safe-first-click/chording/hint solver, and `"game"` extension install/unlock; followed by `cargo test` + `cargo build --release` + GitHub Actions CI (Windows & Linux).
- **Privacy Guard:** Zero private characters (`aura`, `lenis`, `.chibipack`) staged or pushed in either repository.
