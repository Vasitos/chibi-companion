# Design Spec: DRX Akali (Elite) Chibi Pack, Resource Optimization, Demo GIFs & Documentation

**Date:** 2026-12-25  
**Repository:** `Vasitos/chibi-companion`  
**Target Delivery:** Single Pull Request from a dedicated feature branch (`feat/drx-akali-elite-perf-docs`)

---

## 1. Intent & Why

`chibi-companion` is a native cross-platform Rust desktop companion. Right now:
1. The user wants a new **DRX Akali (Elite)** chibi character pack (League of Legends 2022 Worlds DRX skin, **Elite Chroma** — gold, white, and deep navy outfit with glowing blue/cyan hair and futuristic mask) generated via Nano Banana and integrated at the same quality bar as the flagship `rias` pack (27 sprites).
2. Because a desktop companion stays running in the background for hours alongside games, IDEs, and browsers, its **idle RAM and CPU footprint** must be minimal. Profiling the codebase revealed major avoidable overhead: eager loading of 54 full `512x512` RGBA pixmaps (~56 MB RAM), unconditional 60 FPS software redraws even during calm idle/sleep/hidden states, per-frame font glyph rasterization, and short-sleep polling loops in background threads.
3. The project needs richer visual presentation and structured documentation: animated **GIF demos** rendered from the real app engine, an upgraded `README.md`, and dedicated `docs/` guides.

---

## 2. Goals, Non-Goals & Anti-Goals

### Goals
- **DRX Akali (Elite) pack (`characters/drx-akali-elite/`):** 27 consistent, transparent `512x512` PNG sprites following `SPRITE_STANDARD.md` (same coverage as `rias`), cleaned via `--prepare-sprites`, plus `character.toml` with themed Spanish phrases.
- **Deep resource optimization (`src/`):**
  - Cut active character sprite RAM by **75–85%** (from ~56 MB down to ~2–6 MB) without sacrificing visual sharpness.
  - Cut idle/sleep/hidden CPU usage by **60–80%** via adaptive frame pacing, skip-when-hidden/unchanged rendering, and cached font glyph rasterization.
  - Eliminate unnecessary background-thread CPU wakeups via `Condvar::wait_timeout` with instant shutdown.
  - Keep all existing features, visual smoothness during motion, cross-platform support (Windows, macOS, Linux), and zero new crate dependencies.
- **Real demo GIFs (`assets/demos/`):** 3 lightweight, loopable animated GIFs rendered directly through the app's own `Renderer` + `CompanionModel` (via a Cargo example so the release binary stays lean).
- **Documentation & README:** Add `docs/ARCHITECTURE.md`, `docs/PERFORMANCE.md`, `docs/FEATURES.md`, and `docs/CHARACTER_CREATION.md`, and refresh `README.md` with embedded GIFs, the 5-character showcase, and measured optimization impact.
- **Pull Request:** Deliver everything cleanly on a feature branch and open a PR against `main`.

### Non-Goals
- Rewriting the renderer to GPU/OpenGL/WebGPU (must stay pure CPU `tiny-skia` + `softbuffer`/`Win32` for tiny binary size and universal compatibility).
- Changing the `character.toml` schema in any breaking way (all existing packs `mochi-cat`, `sunny-star`, `reizon`, `rias`, and `_template` must continue working identically).
- Altering release CI workflows (`.github/workflows/release.yml`).

### Anti-Goals
- Blurry or aliased sprites from over-aggressive downscaling.
- Stuttering during drag, fall, walk, dance, particles, or stopwatch animations.
- Inconsistent art style or wrong colorway (must be **Elite Chroma**: gold/white/deep navy outfit + vibrant blue/cyan hair, NOT base blue-only jacket).
- Bloating the production `ChibiCompanion` binary with demo-recording code.

---

## 3. Constraints

- **Rust edition 2021**, existing `Cargo.toml` dependencies (no new runtime dependencies for the main binary).
- **Cross-platform compilation:** changes in `window.rs` (Win32 `cfg(target_os = "windows")`) and `window_unix.rs` (`cfg(not(target_os = "windows"))`) must keep both targets clean; on this Linux machine we verify with `cargo test`, `cargo clippy`, `cargo build --release`, and `cargo check`.
- **Sprite standard:** `512x512` RGBA transparent PNGs on disk, feet aligned ~12–16 px from bottom edge, processed through `--prepare-sprites`.
- **Git hygiene:** work on branch `feat/drx-akali-elite-perf-docs` (or isolated worktree), no temporary/raw uncleaned assets committed to the repo.

---

## 4. Approaches Considered

### Option 1: Integral (Selected)
- Full 27-sprite DRX Akali (Elite) pack matching `rias` expressiveness.
- Comprehensive RAM + CPU + wakeup optimizations: remove `flipped` duplication, lazy bounded sprite cache with display-aware decode sizing, drop `idle_rgba_cache` after tray icon creation, adaptive FPS (`16ms` active / `50ms` calm idle / `66ms` sleep / `250ms` hidden), skip redundant presents when hidden, `fontdue` glyph cache in `Renderer`, and `Condvar::wait_timeout` in `music.rs`, `calendar.rs`, and `chibi_link.rs`.
- Real engine-rendered GIFs via Cargo example + full `docs/` suite + upgraded `README.md`.

### Option 2: Compact & Conservative (Rejected)
- 12-pose Akali pack relying heavily on fallbacks; only remove `flipped` and lower idle FPS; minimal docs.
- Rejected because a desktop pet spends ~95% of its life idle, where lazy sprite caching, glyph caching, and `Condvar` wakeups deliver the largest real-world savings, and the user wants DRX Akali (Elite) at full quality.

---

## 5. Detailed Design

### 5.1 DRX Akali (Elite) Character Pack (`characters/drx-akali-elite/`)

- **Visual Specification (DRX Akali — Elite Chroma):**
  - **Proportions & Style:** 2-head anime chibi matching `characters/rias/sprites/idle.png` — crisp dark lineart, vibrant cel-shading, expressive anime eyes, pure white `#FFFFFF` background for clean extraction via `--prepare-sprites`.
  - **Hair & Headgear:** Vibrant glowing cyan/sky-blue hair styled in Akali's signature high spiky ponytail, white/silver cross hair emblem on the front bangs, metallic dragon-crest ornament on the side.
  - **Face Mask:** Sleek dark navy/black futuristic ninja mask covering the lower face with glowing cyan & gold trim accents (for eating/drinking/smiling-open-mouth poses like `snack`, `drinking`, `popcorn`, `happy`, mask can be pulled slightly down around the neck so expressions/food read clearly, while keeping it up on iconic combat/cool/idle/walk/run/gaming/music poses).
  - **Outfit (Elite Chroma):** Asymmetric futuristic streetwear/esports cropped jacket in **white and deep navy** with prominent **metallic gold** Worlds Champion trim, glowing cyan/gold cross emblem on the chest, dark tactical pants with gold/white accents, and futuristic white/gold/navy boots.
  - **Props (where fitting):** Futuristic cyan-and-gold energy kama/kunai for energetic/pose sprites, gaming headset/controller for `gaming`, sleek DRX-themed headphones for `music`, teacup for `drinking`, cookie/snack for `snack`, popcorn tub for `popcorn`, book/notebook for `study`.
- **Workflow for Visual Consistency:**
  1. Invoke the built-in `image-generator` subagent (powered by Nano Banana) to generate the master reference `idle` chibi first, and inspect it visually with `read_file` to verify strict Elite Chroma fidelity (gold/white/deep navy outfit + vibrant cyan-blue hair + dark mask) before generating any other pose. *(Builder call: autonomous visual verification by the agent unless the user asks for a manual pause after `idle.png`.)*
  2. Generate the remaining 26 poses in parallel batches via `image-generator` subagents, passing the master `idle` reference image path so hair, outfit colors, lineart, and proportions remain locked across all 27 sprites.
  3. Run `target/release/ChibiCompanion --prepare-sprites <raw_dir> characters/drx-akali-elite/sprites` to remove white backgrounds, normalize to `512x512` transparent PNGs, and align feet.
  4. Visually spot-check the cleaned sprites and write `characters/drx-akali-elite/character.toml` (`name = "DRX Akali (Elite)"`, `default_size = 195`, `music_silent = true`, full 27-sprite mapping + `music_hype = "sprites/music.png"`, and Spanish Akali/DRX personality phrases).

### 5.2 Resource Optimization (`src/`)

#### A. Sprite RAM Reduction (`src/character.rs` + `src/renderer.rs`)
1. **Remove `flipped: HashMap<SpriteKey, Pixmap>`:**
   - `LoadedCharacter` stores only unflipped sprites.
   - `Renderer::render_scene` applies horizontal mirroring directly in `tiny_skia::Transform`:
     `let flip_sign = if flip { -1.0 } else { 1.0 };`
     `Transform::from_translate(-w * 0.5, -h).post_scale(scale_src_x * sx * flip_sign, scale_src_y * sy).post_rotate(model.tilt_deg).post_translate(anchor_x, anchor_y)`.
   - Instant **50% RAM reduction** and **50% faster character load**.
2. **Lazy LRU Sprite Loading + Display-Aware Scaling:**
   - At `load_character()`, record the resolved `HashMap<SpriteKey, PathBuf>` for all available sprite files, and eagerly decode **only `SpriteKey::Idle`** (validating the pack is loadable).
   - Maintain a small bounded cache (`RefCell<SpriteCache>` with `max_entries = 8` plus `Idle` always pinned) inside `LoadedCharacter`. When `get_sprite(key)` (or `with_sprite(key, |pixmap| ...)`) is called:
     - Resolve the fallback chain using the known `paths` map first (zero disk I/O for missing optional sprites!).
     - If cached at the current target decode dimension, update LRU timestamp and return.
     - Otherwise decode from disk, downscale with `FilterType::Triangle` (or `CatmullRom`) if source exceeds `target_decode_px` (where `target_decode_px = (display_size * 2).clamp(256, 512)` — sharp even on 2x HiDPI while cutting memory 4x at default 195px -> 390px or 256px for small sizes; specifically `let target = ((display_size as u32) * 3 / 2).clamp(256, 512)` gives crisp oversampling at ~292px = ~330 KB per sprite vs 1,048 KB at 512px!).
     - Evict least-recently-used non-`Idle` entry when cache exceeds `8` entries.
     - Total active sprite RAM: `<= 9 * 330 KB ≈ 3 MB` instead of `54 * 1 MB ≈ 56 MB` (**~94% reduction in sprite memory**!).
3. **Eliminate permanent `idle_rgba_cache` (1 MB):**
   - Replace `idle_rgba_cache: Option<image::RgbaImage>` with a tiny pre-cropped `64x64` `Option<image::RgbaImage>` (`16 KB`) created once during `load_character` (on Windows `#[cfg(target_os = "windows")]`), freeing the full `512x512` `RgbaImage` immediately.

#### B. CPU & Render Loop Optimization (`src/state.rs`, `src/renderer.rs`, `src/window.rs`, `src/window_unix.rs`)
1. **Adaptive Frame Rate (`CompanionModel::recommended_frame_interval_ms(&self) -> u32`):**
   - **Hidden / fully transparent** (`visual_opacity <= 0.002` and `state != Intro`): `250 ms` (4 Hz logic tick, 0 rendering).
   - **High-motion / interactive (`16 ms`, ~60 FPS):** `Intro`, `Outro`, `Walk`, `Run`, `Jump`, `Dance`, `Drag`, `Fall`, `Climb`, `Surprised`, `Angry`, `Wave`, `Happy`, `Wink`, `Shy`, `Pout`, `Cry`, or `!particles.is_empty()`, or `study_mode == Stopwatch && study_running`, or non-trivial squash/tilt/hop/slide animation, or bubble fading in/out.
   - **Calm idle / activity (`50 ms`, ~20 FPS):** `Idle`, `SittingIdle`, `Relax`, `Drinking`, `Snack`, `Music`, `MusicHype`, `Popcorn`, `Study`, `Curious`, `Peek`, `Gaming` when no particles/motion are active (breathing sine wave is 2.5 rad/s, which is completely smooth at 20 FPS).
   - **Sleep (`66 ms`, ~15 FPS):** `Sleep` state with slow breathing (`1.6 rad/s`).
   - In `window.rs` (Win32): track `current_timer_ms` and call `SetTimer(hwnd, TIMER_ID, next_ms, None)` only when `next_ms != current_timer_ms`.
   - In `window_unix.rs`: compute `frame_interval = Duration::from_millis(self.model.recommended_frame_interval_ms() as u64)` and schedule `ControlFlow::WaitUntil(now + frame_interval)`.
2. **Skip Redundant Clears/Presents When Hidden:**
   - Track `last_frame_blank: bool` in both `window.rs` and `window_unix.rs`. When `visual_opacity <= 0.002` and `last_frame_blank` is already `true`, skip `render()` and `UpdateLayeredWindow` / `buffer.present()` completely.
3. **Font Glyph Rasterization Cache (`src/renderer.rs`):**
   - Add `glyph_cache: HashMap<(char, u32), (fontdue::Metrics, Vec<u8>)>` inside `Renderer` (keyed by `(ch, (font_px * 10.0).round() as u32)`, capped at 256 entries).
   - Eliminates repeated `font.rasterize()` allocations and CPU work every frame while speech bubbles or the Study HUD are visible.

#### C. Background Thread Wakeup Elimination (`src/music.rs`, `src/calendar.rs`, `src/chibi_link.rs`)
- Replace `while running.load(...) { thread::sleep(120ms/250ms/400ms); }` loops with `Arc<(Mutex<bool>, Condvar)>`:
  - Worker waits with `cvar.wait_timeout_while(guard, wait_duration, |stopped| !*stopped)`.
  - `stop()` sets `*stopped = true` and calls `cvar.notify_all()`, waking threads immediately on exit while generating **zero** intermediate CPU wakeups during normal operation.

### 5.3 Demo GIF Generation (`examples/render_demos.rs` -> `assets/demos/*.gif`)

- Create a self-contained Cargo example (`examples/render_demos.rs`, or `[[example]]` + `src/lib.rs` / `#[path]` reuse of `character`, `renderer`, `state`, `theme`) that instantiates the real `Renderer` and `CompanionModel`, advances ticks deterministically, captures RGBA frames, and encodes them (via `ffmpeg` or Python `Pillow` invoked after dumping PNG frames, or directly using `image`'s GIF encoder if enabled as a `dev-dependency`!).
  - **Best clean approach:** Add `gif` (or `image` with `gif` feature) ONLY under `[dev-dependencies]` (zero impact on production binary size!) so `cargo run --example render_demos` writes optimized animated GIFs directly to `assets/demos/` with zero external tool fragility!
- **3 Demo GIFs (`assets/demos/`):**
  1. `drx-akali-showcase.gif`: DRX Akali (Elite) cycling through signature poses (idle + breathing, wave + speech bubble, happy/wink + particles, gaming, music, sleep).
  2. `interactions-physics.gif`: Drag/pendulum tilt, drop bounce with squash & stretch, headpat hearts, and walking across the desktop.
  3. `study-and-themes.gif`: Study Mode Pomodoro HUD + speech bubbles showcasing multiple UI color palettes (Midnight, Sakura, Ocean) and character switching (DRX Akali Elite & Rias).

### 5.4 Documentation & README (`README.md`, `docs/`)

- **Language:** *(Builder call)* Write `README.md` and all 4 `docs/*.md` guides in **Spanish** to match the existing repository documentation (`README.md`, `SPRITE_STANDARD.md`, `CONTRIBUTING.md`).
- **Performance Metrics Methodology:** *(Builder call)* Measure before/after resource metrics via a reproducible headless Rust benchmark harness (sprite memory footprint in bytes, per-frame render time with/without glyph cache, adaptive FPS rate per state, and background thread wakeup count) run on this Linux environment in `--release` mode, clearly labeling the methodology in `README.md`, `docs/PERFORMANCE.md`, and the PR description.
- **`README.md`:**
  - Modern hero section with embedded demo GIFs (`assets/demos/drx-akali-showcase.gif`, `interactions-physics.gif`, `study-and-themes.gif`).
  - Updated character showcase table featuring **DRX Akali (Elite)** alongside Rias, Reizon, Mochi Cat, and Sunny Star.
  - Performance highlights section with measured before/after metrics (RAM, idle CPU/FPS, wakeups).
  - Clean links to `docs/`.
- **`docs/ARCHITECTURE.md`:** Module map, render pipeline, state machine, cross-platform windowing (Win32 vs `winit`+`softbuffer`), and background monitors.
- **`docs/PERFORMANCE.md`:** Deep dive into the low-resource architecture (lazy LRU sprite cache, transform-based flipping, adaptive frame pacing, glyph caching, `Condvar` background threads, and how to measure).
- **`docs/FEATURES.md`:** Complete user guide for Activity Detection (Gaming/Music/Video/Chat/Study), Study Mode + Auto-DND, 6 UI Themes, Universal `.ics` Calendar, and E2EE Chibi Link.
- **`docs/CHARACTER_CREATION.md`:** Step-by-step creator guide linking `SPRITE_STANDARD.md`, `--prepare-sprites`, `character.toml`, and tips for consistent AI/hand-drawn packs.

---

## 6. Verification & PR Delivery

- Unit tests for:
  - Lazy LRU sprite cache & fallback resolution in `character.rs`.
  - Horizontal flip rendering & glyph cache hit behavior in `renderer.rs`.
  - Adaptive frame interval states in `state.rs`.
  - `Condvar` stop responsiveness in background monitors.
  - `characters/drx-akali-elite/character.toml` manifest parsing and all 27 sprite files present & `512x512` RGBA.
- Full verification commands: `cargo test`, `cargo clippy --all-targets`, `cargo build --release`.
- Open PR on GitHub (`gh pr create`) from `feat/drx-akali-elite-perf-docs` with summary, before/after resource metrics, and preview of DRX Akali (Elite) + GIFs.
