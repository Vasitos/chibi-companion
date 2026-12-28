# AGENTS.md — Guide for AI Coding Agents

## Project Overview

**Chibi Companion** (`Vasitos/chibi-companion`) is a native, cross-platform desktop companion written in Rust 2021 — zero Electron, zero external runtimes.

- **Website:** https://vasitos.github.io/chibi-companion/ (static site in `docs/web/`, multilingual ES/EN/JA)
- **Single unified binary (`ChibiCompanion`):**
  - Default (`ChibiCompanion` or `--studio`): launches **Chibi Studio** (`eframe`/`egui`), system tray (close-to-tray), and the desktop companion.
  - `--companion`: launches only the ultralight desktop pet (used by OS autostart).
  - Passing a `.chibipack` path imports it directly.
  - `--prepare-sprites <in> <out>`: CLI white-background removal & `512×512` centering (also available visually inside Studio's 3-step Creator wizard).

## Architecture & Module Map

- `src/lib.rs`: shared library crate (`calendar`, `character`, `chibi_link`, `chibipack`, `config`, `http_client`, `music`, `peer_chibi`, `process`, `renderer`, `sound`, `sprite_prep`, `state`, `theme`, `updater`).
- `src/main.rs`: CLI entrypoint & mode dispatch (`Studio` vs `--companion`).
- `src/state.rs`: companion state machine (`CompanionModel`), physics (`clock_dt` vs `phys_dt` split), adaptive FPS tiers, Pomodoro/Timer/Stopwatch, particles, and optional `HighDropReaction`.
- `src/character.rs`: character discovery, `character.toml` manifest, semantic sprite fallback chain, multi-frame `[animations]`, lazy LRU `SpriteCache`, and `HighDropReaction` opt-in capability trait.
- `src/chibi_link.rs` + `src/peer_chibi.rs` + `src/guest_characters.rs`: E2EE Chibi Link. The sender id is stable per install (Studio and companion share it); `PeerGroup` keeps one chibi per friend for both window backends, and characters that are not installed are borrowed into `.link-guests/` and deleted when the friend leaves.
- `src/ball_game.rs`: catch between linked chibis. Each PC simulates its own game from one `toy_ball` reaction; the ball is drawn at the same screen position in every chibi window.
- `src/mini_games.rs`: the other games between linked chibis (rock paper scissors, tag, dance-off, versus, movie). Every PC derives the same plan from the clock and the group ids, so nothing extra is sent; two friends gaming, listening to music or watching at once start the matching game.
- `src/renderer.rs`: `tiny-skia` software renderer, Transform-based horizontal flip, word-wrapping speech bubbles, bounded `fontdue` `GlyphCache` (`MAX_GLYPH_CACHE = 256`), and peer chibi rendering.
- `src/window.rs`: Windows native transparent layered window (`UpdateLayeredWindow`) + Win32 tray/menu. **Never break Windows compilation or Win32 APIs when editing Linux/Unix code.**
- `src/window_unix.rs` + `src/platform/` + `src/unix_menu.rs`: SOLID cross-platform Unix layer (`wayland.rs` `Argb8888` + `org_kde_plasma_shell` `Onscreendisplay` + direct drag; `softbuffer_backend.rs` fallback; themed right-click context menu).
- `src/studio/`: `eframe`/`egui` desktop app (`views/{gallery,editor,creator,performance}.rs`, `tray.rs`, `file_icon.rs`, `preview.rs`, `theme_bridge.rs`).
- `src/chibipack.rs`: `.chibipack` ZIP format (max 64 files / 32 MiB, anti zip-slip, image validation, SHA-256 verification in memory).
- `src/updater.rs` + `src/updater/install.rs`: GitHub Releases polling, smart routing (active chibi vs OS notification), and 1-click SHA-256 verified self-updater.
- `src/extensions.rs`: extension catalogs, verified installs, older versions and character auto-update. It runs on every check of the `UpdateMonitor`, only replaces packs whose `content_hash` was published (never the user's edits) and skips `held_characters`.
- `docs/web/`: zero-dependency static showcase website (`index.html`, `css/`, `js/{app,chibi,characters,i18n,release,states,toml}.js`, `tests/check.mjs`).
- `README.md` (English) and `README.es.md`: keep both in step. Their demos are `assets/demos/kiku-*.webp`, with `-en` and `-es` versions when they show app text.

## Hard Invariants (Do Not Break)

1. **Performance budgets:**
   - Never eagerly decode all character sprites or pre-allocate flipped copies; keep `SpriteCache` lazy + LRU-bounded and flip via `tiny_skia::Transform`.
   - Keep `clock_dt` (timers) separate from clamped `phys_dt` (physics) so adaptive FPS / sleep never slows Pomodoro or Sleep timers.
   - Background threads (`music`, `calendar`, `updater`) must sleep on `Condvar::wait_timeout_while`, not `thread::sleep` polling loops.
   - `GlyphCache` must stay bounded to `MAX_GLYPH_CACHE` after blitting.
2. **SOLID cross-platform isolation:**
   - Keep OS-specific windowing/surface logic behind `src/platform/` traits (`FramePresenter`, `OverlayDecorator`); do not leak Wayland/X11 assumptions into `src/window.rs` or `src/state.rs`.
   - New character capabilities (like `HighDropReaction`) must be opt-in traits/defaults so legacy packs never break.
3. **Brand icon:**
   - Always use `assets/app-icon.png` / `assets/app-icon.ico` (`APP_ICON_PNG`) for the app window, tray, `.exe`, and `.chibipack` association — never substitute a character sprite.
4. **Web checks, app i18n & multilingual Release Notes parity:**
   - Every key in `docs/web/js/i18n.js` (`STRINGS.es`, `STATE_EVENTS.es`, `CHARACTERS.*.phrases`) must exist in `es`, `en`, and `ja`.
   - Every user-visible string in `src/i18n.rs` must exist in `es`, `en`, and `ja`.
   - Before shipping any `feat:` or user-visible `fix:`, **update `assets/release_notes.toml`** in all 3 languages (`[es]`, `[en]`, `[ja]`) with 3–6 concise, user-friendly bullet points (follow `.agents/skills/chibi-release-notes/SKILL.md`). This powers the offline-first post-update **"What's New"** modal in Chibi Studio.

## Git, CI & Semantic Release Rules

This repo uses **Conventional Commits** for automatic **Semantic Release** in `.github/workflows/release.yml`:

| Commit prefix | CI (`ci.yml`) | Release (`release.yml`) | SemVer bump |
| --- | :---: | :---: | :---: |
| `chore:` / `docs:` | Skipped on push to `main` | Skipped (0 runner minutes) | None |
| `fix:` / `perf:` / `refactor:` | Runs | Publishes release | Patch (`vX.Y.Z+1`) |
| `feat:` | Runs | Publishes release | Minor (`vX.Y+1.0`) |
| `feat!:` / `BREAKING CHANGE:` | Runs | Publishes release | Major (`vX+1.0.0`) |

- **Use `chore:` or `docs:`** for internal tweaks, CI tuning, README/AGENTS updates, or anything that should NOT trigger builds or a release.
- **macOS and Fedora builds** in `release.yml` are currently disabled (`if: false`) to keep releases fast and conserve GitHub Actions minutes (currently shipping Windows, Ubuntu/Debian, and Arch Linux).
- **Never manually bump `Cargo.toml` version** for releases — `release.yml` computes the next SemVer from commits since the last `v*` tag and injects it into `Cargo.toml` during each build job.
- **`pages.yml`** only runs when `docs/web/**` changes or after a successful release (to regenerate `docs/web/releases.json`).
- **`extensions.yml`** publishes `extensions/**` packs to the rolling `extensions-catalog` release (`--latest=false`, ~15 s, zero Rust builds). Commits that only touch `extensions/**` skip `ci.yml` and `release.yml` so new/updated packs never bump the app version.
- **Included characters** are `mochi-cat`, `reizon`, `rias` and `sunny-star`: they ship inside the app and stay there. Never move or remove one unless the owner names it.

## Verification Commands

Always run these before claiming work is done:

```bash
# Rust unit tests (lib + bin)
cargo test

# Static web checks (links, IDs, sprites, TOML generator, releases, ES/EN/JA i18n parity)
node docs/web/tests/check.mjs

# Release build (when verifying binary packaging or perf)
cargo build --release
```
