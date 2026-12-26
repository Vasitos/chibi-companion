# DRX Akali (Elite), Resource Optimization, Demo GIFs & Docs Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add a complete 27-sprite **DRX Akali (Elite)** chibi character pack, slash `chibi-companion`'s RAM/CPU/wakeup footprint across all platforms, generate real engine-rendered demo GIFs, and publish a full Spanish documentation suite + upgraded `README.md` in a single PR.

**Architecture:** We optimize the existing pure-CPU Rust stack (`tiny-skia` + `fontdue` + Win32/`winit`+`softbuffer`) without adding runtime crate dependencies: `LoadedCharacter` switches to a bounded lazy LRU cache with display-aware decode sizing and transform-based horizontal flipping; `Renderer` caches rasterized glyphs; `CompanionModel` drives adaptive frame pacing (`16ms`/`50ms`/`66ms`/`250ms`) and blank-frame skipping; and background monitors switch to `Condvar::wait_timeout_while`. A `dev-dependencies`-only Cargo example renders real animated GIFs and prints reproducible performance benchmarks, while Nano Banana (`image-generator`) produces the 27 DRX Akali (Elite) sprites cleaned via `--prepare-sprites`.

**Tech Stack:** Rust 2021, `tiny-skia`, `fontdue`, `image`, `winit`/`softbuffer` (Unix), `windows` (Win32), `gif` (dev-dependency only), Nano Banana (`image-generator` subagent).

**Spec:** `docs/superpowers/specs/2026-12-25-drx-akali-perf-docs-design.md`

## Global Constraints

- Rust edition 2021; **zero new runtime dependencies** in `[dependencies]` (any GIF encoding crate goes strictly in `[dev-dependencies]`).
- Must preserve full backward compatibility with all existing character packs (`mochi-cat`, `sunny-star`, `reizon`, `rias`, `_template`) and `character.toml` schema.
- Cross-platform compilation must remain clean for both `#[cfg(target_os = "windows")]` and `#[cfg(not(target_os = "windows"))]`; verify on Linux with `cargo test`, `cargo clippy --all-targets`, and `cargo build --release`.
- **DRX Akali (Elite)** must strictly match the **Elite Chroma** colorway: metallic gold, white, and deep navy tactical jacket/outfit + vibrant glowing blue/cyan spiky high-ponytail hair with white cross emblem + dark futuristic ninja mask with cyan/gold accents, in 2-head anime chibi proportions matching `characters/rias/sprites/idle.png`, output as 27 transparent `512x512` PNGs via `--prepare-sprites`.
- All user-facing documentation (`README.md`, `docs/*.md`, and `characters/drx-akali-elite/character.toml` phrases) must be in **Spanish**.
- Work on dedicated feature branch `feat/drx-akali-elite-perf-docs` (or isolated git worktree) and commit frequently; never commit raw uncleaned sprite folders.

## Review Focus

1. **Display size resize invalidating cached sprites:** If the user changes chibi size (e.g. `120` → `300`), `LoadedCharacter` must detect the new `target_decode_px` and evict/re-decode cached sprites at the higher resolution rather than stretching stale low-res bitmaps. (Pinned in Task 1.)
2. **Missing optional sprites in partial packs:** Lazy resolution must still follow the exact semantic fallback chain (`Run → Walk → Idle`, `Gaming → Music → Idle`, etc.) without failing or doing repeated disk reads when optional sprites don't exist. (Pinned in Task 1.)
3. **Glyph cache eviction under varied Unicode text:** If speech bubbles display >256 distinct `(char, size)` pairs (Spanish accents, punctuation, numbers), the glyph cache must cap memory cleanly without panicking or rendering tofu boxes. (Pinned in Task 2.)
4. **Adaptive frame pacing never starves transitions or Stopwatch:** Entering `Walk`, `Drag`, `Fall`, spawning particles, fading bubbles, or running `StudyTimerMode::Stopwatch` must immediately return `16ms` (60 FPS); hidden opacity (`<= 0.002`) must return `250ms`. (Pinned in Task 3.)
5. **Background thread shutdown latency & `CalendarMonitor` force-refresh:** Calling `stop()` on `WindowsActivityDetector`, `CalendarMonitor`, or `ChibiLinkClient` (or `update_config()` on `CalendarMonitor`) must wake the sleeping `Condvar` immediately (< 100ms), never hanging for the full 20–30s poll interval. (Pinned in Task 4.)

---

### Task 1: Lazy LRU Sprite Cache & Memory Optimization (`src/character.rs`)

**Files:**
- Modify: `src/character.rs`
- Test: `src/character.rs` (`#[cfg(test)] mod tests`)

**Interfaces:**
- Consumes: `tiny_skia::Pixmap`, `image::imageops::FilterType`
- Produces:
  - `LoadedCharacter::with_sprite<R>(&self, key: SpriteKey, display_size: i32, f: impl FnOnce(&Pixmap) -> R) -> R`
  - `LoadedCharacter::approx_sprite_ram_bytes(&self) -> usize`
  - `LoadedCharacter::cached_sprite_count(&self) -> usize`
  - `LoadedCharacter::target_decode_px(display_size: i32) -> u32` (computes `((display_size.max(64) as u32) * 3 / 2).clamp(256, 512)`)

- [ ] **Step 1: Write failing unit tests in `src/character.rs`**

Add tests in `src/character.rs` `mod tests`:
- `lazy_cache_loads_only_idle_initially_and_evicts_lru`: loads `characters/rias` via `load_character`, asserts `cached_sprite_count() == 1` (`Idle`), asserts `approx_sprite_ram_bytes() < 2 * 1024 * 1024`, then accesses 12 distinct `SpriteKey`s at `display_size = 195` and asserts `cached_sprite_count() <= 9` (1 pinned `Idle` + max 8 LRU) and `approx_sprite_ram_bytes() < 5 * 1024 * 1024`.
- `resize_updates_target_decode_px_and_redecodes`: loads `characters/rias`, calls `with_sprite(SpriteKey::Idle, 160, |pm| pm.width())` (expects `<= 256`), then calls `with_sprite(SpriteKey::Idle, 340, |pm| pm.width())` (expects `512`).
- `missing_optional_sprites_follow_fallback_chain`: constructs a temp dir with only `idle.png` and `walk.png`, loads it, calls `with_sprite(SpriteKey::Run, 195, ...)` and verifies it resolves to `Walk` (not `Idle`), and `with_sprite(SpriteKey::Gaming, 195, ...)` resolves to `Idle`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test character::tests -- --nocapture`
Expected: FAIL (methods `with_sprite`, `approx_sprite_ram_bytes`, `cached_sprite_count` do not exist yet).

- [ ] **Step 3: Implement lazy LRU sprite cache in `src/character.rs`**

Refactor `LoadedCharacter`:
- Remove `normal: HashMap<SpriteKey, Pixmap>`, `flipped: HashMap<SpriteKey, Pixmap>`, and full-res `idle_rgba_cache`.
- Store `sprite_paths: HashMap<SpriteKey, PathBuf>`, `cache: RefCell<SpriteCache>` (holding `target_px: u32`, `tick: u64`, `idle: Pixmap`, `entries: HashMap<SpriteKey, (Pixmap, u64)>`, `max_entries: usize = 8`), and `#[cfg(target_os = "windows")] tray_rgba_64: Option<image::RgbaImage>` (pre-cropped/resized 64x64 once at load time).
- Remove `flip_horizontal()`.
- Implement `resolve_key(&self, key: SpriteKey) -> SpriteKey` using the exact existing fallback chain against `self.sprite_paths`.
- Implement `with_sprite<R>(&self, key: SpriteKey, display_size: i32, f: impl FnOnce(&Pixmap) -> R) -> R`:
  - Compute `desired = Self::target_decode_px(display_size)`.
  - If `cache.target_px != desired`, clear `cache.entries` and re-decode `cache.idle` at `desired` (if `SpriteKey::Idle` has a path; for `fallback_builtin_character()` keep its built-in `Pixmap`).
  - Resolve `effective = self.resolve_key(key)`.
  - If `effective == SpriteKey::Idle`, call `f(&cache.idle)`.
  - Else look up or decode+resize (`FilterType::Triangle` when source > `desired`) into `cache.entries`, evicting the smallest `last_used` tick when `entries.len() >= max_entries`.
- Implement `approx_sprite_ram_bytes(&self) -> usize` (sum of `pm.data().len()` for `idle` + all `entries`) and `cached_sprite_count(&self) -> usize` (`1 + entries.len()`).

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test character::tests -- --nocapture`
Expected: PASS (all character tests green).

- [ ] **Step 5: Commit**

```bash
git add src/character.rs
git commit -m "perf(character): replace eager 54-pixmap preload with lazy LRU cache and display-aware scaling"
```

---

### Task 2: Transform-Based Horizontal Flip & Font Glyph Cache (`src/renderer.rs`)

**Files:**
- Modify: `src/renderer.rs`
- Test: `src/renderer.rs` (`#[cfg(test)] mod tests`)

**Interfaces:**
- Consumes: `LoadedCharacter::with_sprite(key, display_size, f)` from Task 1.
- Produces:
  - `Renderer::glyph_cache_len(&self) -> usize`
  - `Renderer::render_rgba_frame(&mut self, model: &CompanionModel, character: &LoadedCharacter) -> Option<&[u8]>` (returns `Some(self.pixmap.data())` when visible, `None` when transparent — used by both platform backends and Task 6 demo GIF renderer).

- [ ] **Step 1: Write failing unit tests in `src/renderer.rs`**

Add `#[cfg(test)] mod tests` in `src/renderer.rs`:
- `glyph_cache_reuses_and_caps_entries`: creates a `Renderer::new(320, 320)`, renders a `CompanionModel` with a speech bubble twice, asserts `glyph_cache_len() > 0` and stays identical on the second render; then renders many distinct strings with >300 unique `(char, size)` pairs and asserts `glyph_cache_len() <= 256`.
- `horizontal_flip_mirrors_sprite_pixels`: renders an asymmetric character sprite with `facing_right = true` and `facing_right = false` and verifies the rendered RGBA pixels are non-empty and horizontally mirrored relative to the sprite center.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test renderer::tests -- --nocapture`
Expected: FAIL (`glyph_cache_len` / `render_rgba_frame` not defined, or compile error from Task 1 `get_sprite` removal).

- [ ] **Step 3: Implement transform flip & glyph cache in `src/renderer.rs`**

- Add `glyph_cache: HashMap<(char, u32), (fontdue::Metrics, Vec<u8>)>` to `Renderer` with cap `MAX_GLYPH_CACHE = 256` (clear or evict half when full).
- Update `layout_supported_glyphs` and `layout_tracked_glyphs` to take `&mut HashMap<(char, u32), (fontdue::Metrics, Vec<u8>)>` and reuse cached `(Metrics, Vec<u8>)` slices instead of calling `font.rasterize` every frame.
- In `render_scene`, call `character.with_sprite(key, model.settings.size, |src| { ... })` and apply `let flip_sign = if flip { -1.0 } else { 1.0 };` in `post_scale(scale_src_x * sx * flip_sign, scale_src_y * sy)`.
- Expose `pub fn glyph_cache_len(&self) -> usize` and `pub fn render_rgba_frame(&mut self, model: &CompanionModel, character: &LoadedCharacter) -> Option<&[u8]>`.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test renderer::tests -- --nocapture`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add src/renderer.rs
git commit -m "perf(renderer): flip sprites via Transform and add bounded fontdue glyph cache"
```

---

### Task 3: Adaptive Frame Rate & Blank-Frame Skipping (`src/state.rs`, `src/window.rs`, `src/window_unix.rs`)

**Files:**
- Modify: `src/state.rs`
- Modify: `src/window.rs`
- Modify: `src/window_unix.rs`
- Test: `src/state.rs` (`#[cfg(test)] mod tests`)

**Interfaces:**
- Consumes: `Renderer::render_rgba_frame` / existing `render` & `render_to_argb_u32`.
- Produces:
  - `CompanionModel::recommended_frame_interval_ms(&self) -> u32`
  - `CompanionModel::is_visually_hidden(&self) -> bool`

- [ ] **Step 1: Write failing unit tests in `src/state.rs`**

Add tests in `src/state.rs`:
- `adaptive_frame_interval_matches_activity_tiers`:
  - Hidden (`visual_opacity = 0.0`, `state = Idle`) → `250`
  - Sleep (`state = Sleep`, `visual_opacity = 1.0`, no particles, settled squash/hop/tilt) → `66`
  - Calm idle (`state = Idle`, `visual_opacity = 1.0`, no particles, settled) → `50`
  - Active walk (`state = Walk`) → `16`
  - Calm idle with active particle (`spawn_burst(ParticleKind::Heart, 1)`) → `16`
  - Calm study with `Stopwatch` running → `16`

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test state::tests::adaptive_frame_interval -- --nocapture`
Expected: FAIL (`recommended_frame_interval_ms` not found).

- [ ] **Step 3: Implement `recommended_frame_interval_ms` & wire both window backends**

- In `src/state.rs`:
  - `pub fn is_visually_hidden(&self) -> bool { self.visual_opacity <= 0.002 && self.state != CompanionState::Intro }`
  - `pub fn recommended_frame_interval_ms(&self) -> u32`: returns `250` when `is_visually_hidden()`, `16` when high-motion state, active particles, active stopwatch, non-settled squash/tilt/hop/slide (`(squash_x - 1.0).abs() > 0.005 || (squash_y - 1.0).abs() > 0.005 || tilt_deg.abs() > 0.1 || hop_offset_y.abs() > 0.2 || slide_offset_y.abs() > 0.2`), or fading bubble (`bubble_timer > 0.0 && bubble_timer < 0.5`), `66` for `Sleep`, and `50` for calm resting/activity states (`Idle`, `SittingIdle`, `Relax`, `Drinking`, `Snack`, `Music`, `MusicHype`, `Popcorn`, `Study`, `Curious`, `Peek`, `Gaming`).
- In `src/window.rs` (Win32):
  - Track `current_timer_ms: u32` and `last_frame_blank: bool` in `AppState`.
  - On `WM_TIMER`, after `model.tick(...)`, update `SetTimer(hwnd, TIMER_ID, next_ms, None)` only if `next_ms != st.current_timer_ms`.
  - In `render_and_present`, if `st.model.is_visually_hidden() && st.last_frame_blank`, return early without calling `renderer.render()` or `UpdateLayeredWindow`; otherwise render and update `st.last_frame_blank = st.model.is_visually_hidden()`.
- In `src/window_unix.rs`:
  - Replace fixed `FRAME_INTERVAL` with `let frame_interval = Duration::from_millis(self.model.recommended_frame_interval_ms() as u64);`.
  - Track `last_frame_blank: bool`; skip `request_redraw()` / `present_frame()` when hidden and already blank.

- [ ] **Step 4: Run tests and clippy to verify**

Run: `cargo test && cargo clippy --all-targets`
Expected: PASS with zero errors.

- [ ] **Step 5: Commit**

```bash
git add src/state.rs src/window.rs src/window_unix.rs
git commit -m "perf(loop): add adaptive frame pacing (60/20/15/4 FPS) and blank-frame skip"
```

---

### Task 4: Zero-Wakeup `Condvar` Background Threads (`src/music.rs`, `src/calendar.rs`, `src/chibi_link.rs`)

**Files:**
- Modify: `src/music.rs`
- Modify: `src/calendar.rs`
- Modify: `src/chibi_link.rs`
- Test: `src/music.rs`, `src/calendar.rs`, `src/chibi_link.rs`

**Interfaces:**
- Preserves all existing public signatures (`WindowsActivityDetector::start/stop`, `CalendarMonitor::start/update_config/stop`, `ChibiLinkClient::new/reconfigure/Drop`).

- [ ] **Step 1: Write failing unit tests for instant `Condvar` wake/stop**

Add tests:
- In `src/music.rs`: `stop_wakes_sleeping_detector_immediately` — starts `WindowsActivityDetector::start(Duration::from_secs(30), Duration::from_secs(1))`, sleeps 30ms, calls `stop()`, asserts `stop()` completes in `< 200ms`.
- In `src/calendar.rs`: `stop_wakes_sleeping_calendar_immediately` — starts `CalendarMonitor::start(CalendarConfig::default())`, sleeps 30ms, calls `stop()`, asserts `stop()` completes in `< 200ms`.

- [ ] **Step 2: Run tests to verify current behavior / baseline**

Run: `cargo test stop_wakes_sleeping -- --nocapture`
Expected: `calendar` currently takes up to 400ms (may fail `< 200ms` assertion).

- [ ] **Step 3: Replace short `thread::sleep` loops with `Arc<(Mutex<...>, Condvar)>`**

- `src/music.rs`: replace `stop_flag: Arc<AtomicBool>` wait loop (`120ms` sleep) with `wake: Arc<(Mutex<bool>, Condvar)>` and `cvar.wait_timeout_while(guard, poll_interval, |stopped| !*stopped)`. `stop()` locks, sets `true`, and calls `cvar.notify_all()`.
- `src/calendar.rs`: replace `400ms` sleep loop with `wake: Arc<(Mutex<(bool, bool)>, Condvar)>` (`(stopped, force_refresh)`). `update_config()` sets `force_refresh = true` and notifies; `stop()` sets `stopped = true` and notifies.
- `src/chibi_link.rs`: replace `250ms` backoff sleep loop with `Arc<(Mutex<bool>, Condvar)>` notified on stop/reconfigure.

- [ ] **Step 4: Run all tests**

Run: `cargo test`
Expected: PASS (all tests including instant-stop `< 200ms` tests pass).

- [ ] **Step 5: Commit**

```bash
git add src/music.rs src/calendar.rs src/chibi_link.rs
git commit -m "perf(threads): replace short-sleep polling loops with Condvar wait_timeout"
```

---

### Task 5: DRX Akali (Elite) Chibi Pack (`characters/drx-akali-elite/`)

**Files:**
- Create: `characters/drx-akali-elite/character.toml`
- Create: `characters/drx-akali-elite/sprites/*.png` (27 cleaned `512x512` transparent PNGs matching `rias`: `idle`, `blink`, `sitting_idle`, `wave`, `walk`, `run`, `happy`, `jump`, `wink`, `shy`, `pout`, `angry`, `surprised`, `cry`, `sleep`, `relax`, `drinking`, `snack`, `drag`, `fall`, `climb`, `music`, `popcorn`, `study`, `curious`, `peek`, `gaming`)
- Test: `src/character.rs` (`drx_akali_elite_pack_loads_all_27_sprites`)

**Interfaces:**
- Consumes: `ChibiCompanion --prepare-sprites <in_dir> <out_dir>`, `image-generator` subagent (Nano Banana).
- Produces: complete `characters/drx-akali-elite/` pack discoverable by `discover_characters`.

- [ ] **Step 1: Build release binary for `--prepare-sprites` & generate master `idle` sprite**

- Run `cargo build --release` so `target/release/ChibiCompanion` is ready.
- Dispatch `image-generator` (Nano Banana) to generate the master `idle.png` into scratch dir (`<artifact_dir>/scratch/drx_akali_raw/idle.png`) with the exact **DRX Akali (Elite Chroma)** prompt: 2-head anime chibi matching `characters/rias/sprites/idle.png`, glowing cyan/sky-blue spiky high ponytail with white cross emblem and dragon-crest hair ornament, dark navy futuristic ninja mask with gold/cyan trim, white + deep navy tactical cropped jacket with prominent **metallic gold** Worlds Champion trim and glowing cyan/gold chest cross, dark tactical pants with gold accents, white/gold/navy futuristic boots, seated/standing cute idle pose centered on solid pure `#FFFFFF` white background, crisp dark lineart, cel-shaded, no text, no watermark.
- Visually inspect `idle.png` with `read_file` to confirm strict Elite Chroma fidelity (gold/white/navy outfit + cyan-blue hair + chibi style). Regenerate if needed before proceeding.

- [ ] **Step 2: Generate remaining 26 poses in parallel batches using master `idle.png` reference**

Dispatch `image-generator` subagents in parallel batches (e.g., 6–7 sprites per batch, 4 batches) referencing `<artifact_dir>/scratch/drx_akali_raw/idle.png` so character identity, Elite Chroma gold/white/navy outfit, cyan hair, and chibi proportions stay 100% consistent across:
- Batch A (core motion): `blink`, `sitting_idle`, `wave`, `walk`, `run`, `jump`, `climb`
- Batch B (emotions 1): `happy`, `wink`, `shy`, `pout`, `angry`, `surprised`, `cry`
- Batch C (rest & food): `sleep`, `relax`, `drinking`, `snack`, `popcorn`, `drag`, `fall`
- Batch D (activities): `music`, `study`, `curious`, `peek`, `gaming`

- [ ] **Step 3: Clean & normalize all 27 sprites with `--prepare-sprites`**

Run:
```bash
./target/release/ChibiCompanion --prepare-sprites <scratch>/drx_akali_raw characters/drx-akali-elite/sprites
```
Visually spot-check cleaned sprites (`idle.png`, `happy.png`, `gaming.png`, `music.png`, `sleep.png`, `angry.png`) using `read_file` to verify clean transparency, no stray white halos, and consistent proportions.

- [ ] **Step 4: Write `characters/drx-akali-elite/character.toml` and pack validation test**

Create `characters/drx-akali-elite/character.toml` with:
- `name = "DRX Akali (Elite)"`, `author = "Community Pack"`, `version = "1.0.0"`, `default_size = 195`, `music_silent = true`
- All 27 `[sprites]` entries (`music_hype = "sprites/music.png"`)
- Custom Spanish `[phrases]` fitting Akali / DRX Worlds Champion personality.
Add unit test `drx_akali_elite_pack_loads_all_27_sprites` in `src/character.rs` asserting `load_character` succeeds, `manifest.name == "DRX Akali (Elite)"`, and all 27 sprite files exist and decode as `512x512`.

- [ ] **Step 5: Run test and commit**

Run: `cargo test drx_akali_elite_pack_loads_all_27_sprites -- --nocapture`
Expected: PASS.
```bash
git add characters/drx-akali-elite src/character.rs
git commit -m "feat(characters): add DRX Akali (Elite) chibi pack with 27 sprites"
```

---

### Task 6: Real Engine Demo GIFs & Reproducible Perf Benchmark (`src/lib.rs`, `examples/render_demos.rs`, `assets/demos/*.gif`)

**Files:**
- Modify: `Cargo.toml` (add `[dev-dependencies] gif = "0.13"` only)
- Create: `src/lib.rs` (re-export `character`, `config`, `music`, `renderer`, `state`, `theme`, `calendar`, `chibi_link` for examples/benchmarks)
- Modify: `src/main.rs` (keep binary entry point clean)
- Create: `examples/render_demos.rs`
- Create: `assets/demos/drx-akali-showcase.gif`, `assets/demos/interactions-physics.gif`, `assets/demos/study-and-themes.gif`

**Interfaces:**
- Consumes: `LoadedCharacter`, `Renderer::render_rgba_frame`, `CompanionModel`, `ThemePalette`.
- Produces: 3 loopable animated GIFs in `assets/demos/` (< 1.5 MB each) + printed reproducible `--release` benchmark report (RAM bytes, cold vs cached render µs, adaptive FPS intervals).

- [ ] **Step 1: Add `gif = "0.13"` under `[dev-dependencies]` and expose `src/lib.rs`**

Verify `cargo build --release` still builds `ChibiCompanion` with zero extra runtime dependencies.

- [ ] **Step 2: Write `examples/render_demos.rs`**

Implements:
1. Offscreen frame compositor over a sleek subtle dark/light desktop backdrop card with transparent-blended chibi, particles, Pomodoro Study HUD, and speech bubbles rendered directly by `Renderer::render_rgba_frame`.
2. Generates 3 GIFs in `assets/demos/`:
   - `drx-akali-showcase.gif`: DRX Akali (Elite) cycling idle → wave + greeting bubble → happy + hearts → gaming → music → sleep.
   - `interactions-physics.gif`: DRX Akali (Elite) walking, drag pendulum tilt, drop bounce with squash/stretch, headpat hearts.
   - `study-and-themes.gif`: Study Mode Pomodoro HUD + bubbles across Midnight, Sakura, and Ocean palettes with DRX Akali (Elite) & Rias.
3. Runs reproducible `--release` performance benchmark printing:
   - Sprite RAM: eager 54×`512x512` baseline (`56,623,104 B` / `54.0 MiB`) vs lazy LRU `approx_sprite_ram_bytes()` at startup and after 12 poses.
   - Render latency (µs/frame) with speech bubble + Pomodoro HUD on cold vs cached glyphs.
   - Adaptive frame pacing intervals (`16ms` / `50ms` / `66ms` / `250ms`) and theoretical idle redraw reduction (`60 FPS → 20/15/0 FPS`).

- [ ] **Step 3: Run example in release mode and visually inspect generated GIFs**

Run: `cargo run --release --example render_demos`
Inspect output sizes (`ls -lh assets/demos/`) and verify all 3 GIFs exist, are non-empty, and under 1.5 MB each.

- [ ] **Step 4: Commit**

```bash
git add Cargo.toml Cargo.lock src/lib.rs src/main.rs examples/render_demos.rs assets/demos/
git commit -m "docs(demos): add engine-rendered demo GIFs and reproducible performance benchmark example"
```

---

### Task 7: Spanish Documentation Suite & Upgraded `README.md` (`README.md`, `docs/*.md`)

**Files:**
- Create: `docs/ARCHITECTURE.md`
- Create: `docs/PERFORMANCE.md`
- Create: `docs/FEATURES.md`
- Create: `docs/CHARACTER_CREATION.md`
- Modify: `README.md`

**Interfaces:**
- Consumes: benchmark numbers and GIF paths from Task 6 (`assets/demos/*.gif`), DRX Akali (Elite) pack from Task 5.
- Produces: complete Spanish documentation suite and modern `README.md`.

- [ ] **Step 1: Write the 4 Spanish docs in `docs/`**

- `docs/ARCHITECTURE.md`: diagram/module map, `CompanionModel` state machine, `Renderer` pipeline, Win32 vs `winit`+`softbuffer` backends, background monitors.
- `docs/PERFORMANCE.md`: exact explanation of all 4 optimization pillars (lazy LRU sprite cache, transform flip, adaptive FPS + blank skip, glyph cache, `Condvar` threads) + exact measured numbers from `cargo run --release --example render_demos` and instructions to reproduce them.
- `docs/FEATURES.md`: complete Spanish guide covering Activity Detection, Study Mode + Auto-DND, 6 UI Themes, Universal `.ics` Calendar, and E2EE Chibi Link.
- `docs/CHARACTER_CREATION.md`: creator handbook covering `SPRITE_STANDARD.md`, `--prepare-sprites`, `character.toml`, and tips for consistent chibi packs.

- [ ] **Step 2: Upgrade `README.md`**

- Embed the 3 demo GIFs (`assets/demos/drx-akali-showcase.gif`, `assets/demos/interactions-physics.gif`, `assets/demos/study-and-themes.gif`).
- Update character roster to highlight **5 personajes incluidos** featuring **DRX Akali (Elite)** (27 sprites).
- Add measured resource-optimization highlights table linking to `docs/PERFORMANCE.md`.
- Add Documentation index linking to `docs/FEATURES.md`, `docs/PERFORMANCE.md`, `docs/CHARACTER_CREATION.md`, `docs/ARCHITECTURE.md`, and `SPRITE_STANDARD.md`.

- [ ] **Step 3: Verify links, tests, clippy, and release build**

Run: `cargo test && cargo clippy --all-targets && cargo build --release`
Expected: All tests pass, zero clippy errors, release build succeeds.

- [ ] **Step 4: Commit**

```bash
git add README.md docs/ARCHITECTURE.md docs/PERFORMANCE.md docs/FEATURES.md docs/CHARACTER_CREATION.md
git commit -m "docs: upgrade README with demo GIFs, DRX Akali Elite, metrics and docs/ guides"
```
