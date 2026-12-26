# Design Spec: Chibi Studio Desktop App, `.chibipack` Format, Cross-OS System Tray & Performance Settings

**Date:** 2026-12-25  
**Repository:** `Vasitos/chibi-companion`  
**Branch / PR:** `feat/drx-akali-elite-perf-docs` (PR #1)  
**Executor:** Claude via Orca Orchestration (`--agent claude`)

---

## 1. Intent & Goals

Take `chibi-companion` to the next level in the same PR by adding:
1. **`ChibiStudio` (Native Rust Desktop App via `eframe`/`egui`):** A modern, fluid, ultra-efficient desktop studio where users can browse, **create**, **edit**, preview, and **share** chibi characters — with **Dark Mode**, **Light Mode**, and all **6 app color palettes** (`Dark`, `Light`, `Sakura`, `Lavender`, `Matcha`, `Ocean`) from `src/theme.rs`.
2. **`.chibipack` Portable Sharing Format (`src/chibipack.rs`):** Safe, single-file ZIP archive format for exporting and importing complete character packs (`pack_meta.json` + `character.toml` + `sprites/*.png` + SHA-256 integrity hash + strict anti-zip-slip validation).
3. **Cross-OS System Tray & Close-to-Tray (`src/studio/tray.rs`):** Closing the Studio window hides it to the system tray (like Discord / antivirus) on **Windows, macOS, and Linux** rather than quitting the app. Tray menu offers *Open Studio*, *Launch/Show Chibi*, *Performance Preset*, and *Quit Completely*.
4. **Performance Settings (`PerformanceConfig` in `src/config.rs`):** User-tunable presets (`Eco`, `Balanced`, `Smooth`, `Custom`) controlling active/idle/sleep FPS caps, sprite decode resolution cap, LRU cache capacity, particles toggle, and activity polling interval — wired directly into both `ChibiCompanion` and `ChibiStudio` so low-spec PCs stay silky smooth and ultralight.

---

## 2. Architecture & SOLID Boundaries

### 2.1 Binary & Module Structure (Zero Bloat on `ChibiCompanion`)
- Keep `ChibiCompanion` (`src/main.rs`) completely free of `eframe`/`egui` runtime overhead (just add an `"Abrir Chibi Studio"` item in the Unix context menu and Windows menu/CLI that spawns the sibling `ChibiStudio` binary).
- Add a dedicated binary `[[bin]] name = "ChibiStudio" path = "src/bin/chibi_studio.rs"` in `Cargo.toml` backed by `src/studio/`:
  - `src/chibipack.rs` (in `lib.rs`): `.chibipack` export/import + validation + unit tests.
  - `src/config.rs` (in `lib.rs`): `PerformancePreset` + `PerformanceConfig` persisted in `settings.json` (`#[serde(default)]`, 100% backward compatible).
  - `src/studio/mod.rs`: `StudioApp` (`eframe::App`), reactive repainting (`0%` CPU when idle/hidden), close-to-tray interception (`ViewportCommand::CancelClose` + `Visible(false)`).
  - `src/studio/theme_bridge.rs`: Maps `ThemeId` / `ThemePalette` 1:1 to `egui::Visuals` (Dark/Light mode + all 6 palettes, custom rounded card/button/input styling, crisp typography & spacing).
  - `src/studio/tray.rs`: SOLID `TrayBackend` abstraction:
    - `#[cfg(target_os = "linux")]`: `ksni` (pure Rust StatusNotifierItem over D-Bus — works natively on KDE Plasma, GNOME, Waybar with zero GTK loop conflict).
    - `#[cfg(any(target_os = "windows", target_os = "macos"))]`: `tray-icon` (native Win32 `Shell_NotifyIcon` / macOS `NSStatusItem`).
  - `src/studio/views/gallery.rs`: Character grid, live preview thumbnails, activate, `.chibipack` import/export, launch `ChibiCompanion`.
  - `src/studio/views/editor.rs`: Live pose & multi-frame animation preview, metadata editor, phrases editor, `[animations]` frame/FPS editor, per-pose sprite replacement (with optional white-bg auto-clean via `sprite_prep`), save `character.toml`.
  - `src/studio/views/creator.rs`: Guided wizard to create a new character pack from raw PNG/JPG files using `sprite_prep::prepare_folder`, preview, save & share as `.chibipack`.
  - `src/studio/views/performance.rs`: Dark/Light mode + 6-palette picker, Performance Presets (`Eco`, `Balanced`, `Smooth`, `Custom`), sliders/toggles with live estimated RAM/CPU readout, save to `settings.json`.

### 2.2 `.chibipack` Format Specification
- Standard Deflate ZIP file with `.chibipack` extension.
- Contents:
  - `pack_meta.json`: `{ "format_version": 1, "id": "...", "name": "...", "author": "...", "version": "...", "sprite_count": N, "sha256": "..." }`
  - `character.toml`
  - `sprites/<name>.png` (or `.webp`)
- Security & Validation:
  - Reject absolute paths, `..` traversal, symlinks, files outside `character.toml`/`pack_meta.json`/`sprites/`, > 64 entries, or > 32 MiB uncompressed total.
  - Validate `sprites/idle.png` exists and `character.toml` parses cleanly.
  - Verify SHA-256 digest of `character.toml` + sorted sprite bytes on import.

### 2.3 Performance Settings Wiring (`src/config.rs`, `src/state.rs`, `src/character.rs`)
- `PerformancePreset`: `Eco`, `Balanced` (default), `Smooth`, `Custom`.
- `PerformanceConfig`:
  - `preset: PerformancePreset`
  - `active_fps: u32` (Eco: 30, Balanced: 60, Smooth: 60)
  - `idle_fps: u32` (Eco: 12, Balanced: 20, Smooth: 30)
  - `sleep_fps: u32` (Eco: 8, Balanced: 15, Smooth: 15)
  - `max_sprite_px: u32` (Eco: 256, Balanced: 512, Smooth: 512)
  - `sprite_cache_slots: usize` (Eco: 4, Balanced: 8, Smooth: 12)
  - `particles_enabled: bool` (Eco: false, Balanced: true, Smooth: true)
  - `animations_enabled: bool` (Eco: false, Balanced: true, Smooth: true)
  - `activity_poll_ms: u64` (Eco: 3000, Balanced: 1200, Smooth: 800)
- `CompanionModel::recommended_frame_interval_ms()` respects `settings.performance` (`1000 / active_fps`, `1000 / idle_fps`, `1000 / sleep_fps`).
- `CompanionModel::spawn_burst()` is a no-op when `!settings.performance.particles_enabled`.
- `LoadedCharacter::with_sprite_frame()` respects `max_sprite_px`, `sprite_cache_slots`, and `animations_enabled`.

---

## 3. Constraints & Verification

- **Cross-platform safety:** Do NOT break `src/window.rs` (Windows Win32) or `src/window_unix.rs` (Linux Wayland/X11 & macOS). Keep `src/sprite_prep.rs` exposed in `src/lib.rs` so `ChibiStudio` reuses it cleanly.
- **UI/UX Quality:** Clean modern layout, crisp spacing, rounded cards, subtle borders, smooth hover states, consistent Spanish copy, instant Dark/Light + 6-palette theme switching.
- **Verification:**
  - Unit tests for `.chibipack` roundtrip, zip-slip rejection, corrupt hash rejection, `PerformancePreset` defaults & state/character integration, and `Studio` theme mapping.
  - `cargo test`, `cargo clippy --all-targets`, `cargo build --release` (both `ChibiCompanion` and `ChibiStudio` binaries!).
  - Push all commits to `feat/drx-akali-elite-perf-docs` (PR #1).
