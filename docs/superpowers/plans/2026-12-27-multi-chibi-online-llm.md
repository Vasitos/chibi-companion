# Multi-Chibi, Chibi Link Fixes, LLM Models/Status & Grouped Extensions — Implementation Plan

> **For agentic workers:** Follow strict TDD (RED → verify fail → minimal GREEN → full `cargo test` → commit) and `verification-before-completion`.

**Goal:** Fix all 3 Chibi Link online bugs, add LLM connection status + model list fetching, add Multi-Chibi + Primary Chibi in-process, organize Extensions into Default/Official/Unofficial groups (adding Aina publicly), fix Amon/Raiden Mei/Aina sprites, and open a PR on `Vasitos/chibi-companion`.

**Architecture:** All state lives in `Settings` (`extra_characters`, `LinkConfig`, `LlmConfig`), synced live via `SettingsWatcher`. `LocalCompanionGroup` mirrors `PeerGroup` for up to 4 extra local chibis on Windows & Unix. `ChibiLinkClient` adds `"bye"` packets, live `set_share_private_preview`, compact paced RAM previews, and deterministic post-open `"hello"`.

**Tech Stack:** Rust (`eframe`/`egui`, `tiny-skia`, Win32/WinHTTP, `winit`/`ureq`, `chacha20poly1305`), GitHub Actions (`extensions.yml`, `release.yml`), ComfyUI Qwen-Image-Edit-2509 GGUF.

**Spec:** `docs/superpowers/specs/2026-12-27-multi-chibi-online-llm-design.md`

## Global Constraints
- Never modify `Cargo.toml` version manually.
- Keep `aura` and `lenis` strictly private (never staged/committed).
- Maintain 100% ES/EN/JA translation parity in `src/i18n.rs`.
- Keep both Windows and Unix builds green with zero failing tests.

## Review Focus
- Rapid disconnect then reconnect within 2 seconds: `"bye"` timestamp must not suppress a newer `"hello"` with higher `ts`.
- Toggling `share_private_preview` while already connected must immediately allow preview TX without reconnecting.
- Providers returning HTTP 401/404 or non-JSON errors must surface readable error text in Studio UI (never panic or hang).
- Selecting an extra chibi that is already the Primary Chibi must never spawn a duplicate window on screen.
- Installing an Unofficial/Default extension must preserve backwards compatibility with catalogs missing the `group` field.

---

### Task 1: Chibi Link Online Fixes (TDD)
**Files:** `src/chibi_link.rs`, `src/character.rs`, `src/peer_chibi.rs`, `src/config.rs`, `src/window.rs`, `src/window_unix.rs`
- [ ] Step 1 (RED): Add unit tests in `src/chibi_link.rs` & `src/peer_chibi.rs` for: (a) `"bye"` immediately removing a peer & rejecting older cached presence, while allowing newer reconnect `"hello"`; (b) live `set_share_private_preview(true)` enabling preview TX without reconnect; (c) preview request retry after cooldown when still missing; (d) `ONLINE_TIMEOUT` & `HEARTBEAT_INTERVAL` bounds.
- [ ] Step 2: Run `cargo test chibi_link` & verify RED.
- [ ] Step 3 (GREEN): Implement `"bye"` TX/RX (`send_bye_now` on disconnect/Drop + `departed: BTreeMap<String, i64>`), live `set_share_private_preview`, 128px quantized PNG preview + 140ms TX chunk pacing, proactive idle preview broadcast on peer hello, retryable preview requests (20s cooldown), post-open `"hello"` + 90s heartbeat + 3.5m online timeout + `?since=10m`, and wire into `window.rs` & `window_unix.rs`.
- [ ] Step 4: Run `cargo test` & verify GREEN.

### Task 2: LLM Live Status, Error Details & Selectable Model List (TDD)
**Files:** `src/http_client.rs`, `src/llm.rs`, `src/studio/mod.rs`, `src/studio/views/performance.rs`, `src/i18n.rs`
- [ ] Step 1 (RED): Add unit tests in `src/llm.rs` for `models_endpoint_from_chat_url(...)`, `parse_models_list_json(...)` (OpenAI/OpenRouter/Gemini/Ollama formats), and `extract_api_error_message(...)`.
- [ ] Step 2: Run `cargo test llm` & verify RED.
- [ ] Step 3 (GREEN): Add `get_json_with_auth` and detailed HTTP error body extraction in `src/http_client.rs`; implement `fetch_available_models` & `probe_provider` (connection test + models fetch) in `src/llm.rs`; update `Event::LlmProbed` in `src/studio/mod.rs` and `llm_card` in `src/studio/views/performance.rs` to auto-probe on preset click & show live status banner (`Conectado ✓` / `Error ✗`) + model selector dropdown while keeping editable text input.
- [ ] Step 4: Run `cargo test` & verify GREEN.

### Task 3: Multi-Chibi + Primary Chibi (Approach A — TDD)
**Files:** `src/config.rs`, `src/state.rs`, `src/local_chibis.rs` (new), `src/lib.rs`, `src/window.rs`, `src/window_unix.rs`, `src/studio/views/gallery.rs`, `src/i18n.rs`
- [ ] Step 1 (RED): Add unit tests in `src/local_chibis.rs` & `src/config.rs` verifying `Settings::extra_characters` deduplication, exclusion of `active_character` (Primary), max-4 cap, and `LocalChibiGroup::sync` add/remove/position stability.
- [ ] Step 2: Run `cargo test local_chibis` & verify RED.
- [ ] Step 3 (GREEN): Implement `LocalChibiGroup<V>` (reusing `PeerChibiModel`-style lightweight per-slot state, idle/walk/gravity/drag physics, zero extra processes), wire rendering & mouse drag/click on Windows (`src/window.rs`) and Unix (`src/window_unix.rs`), ensure Chibi Link ALWAYS broadcasts the Primary Chibi (`active_character`), and add Multi-Chibi controls ("En pantalla" toggle + ★ "Principal" selector + active companions bar) in `src/studio/views/gallery.rs`.
- [ ] Step 4: Run `cargo test` & verify GREEN.

### Task 4: Grouped Extensions Catalog (`Default Companions`, `Official`, `Unofficial`) + Aina Public Pack
**Files:** `src/extensions.rs`, `src/studio/views/extensions.rs`, `extensions/aina/` (copy from verified pack), `characters/*/character.toml`, `extensions/*/character.toml`, `.github/workflows/extensions.yml`, `.github/workflows/release.yml`, `src/i18n.rs`
- [ ] Step 1 (RED): Add unit tests in `src/extensions.rs` for `ExtensionGroup` (`DefaultCompanions`, `Official`, `Unofficial`) serialization, fallback defaults, and grouping order.
- [ ] Step 2: Run `cargo test extensions` & verify RED.
- [ ] Step 3 (GREEN): Add `group` field to `ExtensionEntry` & `character.toml` manifests (`mochi-cat`/`sunny-star` -> `default`, `kiku` -> `official`, `reizon`/`aina`/`rias`/`klein-moretti`/`amon`/`raiden-mei` -> `unofficial`), include `mochi-cat` & `sunny-star` in `extensions.yml` + `release.yml` catalog generation, and render clean grouped sections in `src/studio/views/extensions.rs`.
- [ ] Step 4: Run `cargo test` & verify GREEN.

### Task 5: Visual Sprite Fixes (Aina `relax`, Raiden Mei 28/28, Amon 28/28)
**Files:** `extensions/aina/sprites/relax.png` (+ repack `Downloads/aina.chibipack`), `extensions/raiden-mei/sprites/*.png`, `extensions/amon/sprites/*.png`
- [ ] Step 1: Fix `aina/relax.png` tail anatomy & visually verify via `read_file`.
- [ ] Step 2: Generate & visually verify brand-new `raiden-mei/sprites/idle.png` (NO ahoge, purple glove on RIGHT hand / viewer's LEFT, bare LEFT hand / viewer's RIGHT with purple cuff, purple chest-to-left-shoulder band, black boots), then generate all 27 poses & verify full contact sheet (including boots on `blink.png`).
- [ ] Step 3: Regenerate Amon's poses enforcing his crystal monocle on his RIGHT eye (viewer's LEFT) across all 28 sprites & visually verify full contact sheet.

### Task 6: Final Verification, Push Feature Branch & Open Pull Request
- [ ] Run full `cargo test` & `cargo build --release` (0 errors, 0 failures, i18n parity 100%).
- [ ] Audit `git status` & `git diff origin/main` to confirm ZERO private files (`aura`/`lenis`).
- [ ] Push `feat/multi-chibi-llm-online-fixes` and open Pull Request on `Vasitos/chibi-companion` with full summary & verification checklist.
