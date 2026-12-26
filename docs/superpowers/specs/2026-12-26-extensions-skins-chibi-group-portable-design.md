# Design Spec — Mihon Extensions, Multi-Skin Packs, Chibi Group & Windows Portable Auto-Update

**Date:** 2026-12-26  
**Repo:** `Vasitos/chibi-companion`

## 1. Goals
1. **Lightweight default install + Mihon-style Extensions & Character Manager:**
   - Default installers/packages ship only `mochi-cat` and `sunny-star`.
   - Official additional packs (`drx-akali-elite`, `rias`, `reizon`, and future packs) are packaged as `.chibipack` assets in GitHub Releases alongside an `extensions.json` index.
   - Chibi Studio adds an **Extensions / Explore** view where users can browse the official catalog, add external extension repos (by HTTPS URL to an `extensions.json` or by importing a local `.json`/`.chibipack` file), install packs in 1 click (SHA-256 verified), and uninstall unwanted characters from the Gallery (always keeping at least 1 character installed).
2. **Multi-Skin `.chibipack`:**
   - A single character pack can declare optional `[[skins]]` (`id`, `name`, `dir = "skins/<id>"`) in `character.toml`.
   - Each skin overrides any subset of sprites and falls back to the character's base `sprites/` for unchanged poses.
   - Active skin per character is persisted in `settings.json` (`active_skins`) and switchable live from Chibi Studio and the companion right-click menu.
3. **Chibi Group + Activity Announcements + Interactive Messaging:**
   - Evolve E2EE Chibi Link from 1 peer to a room of up to **4 simultaneous friend chibis** (user-configurable `1..=4`, hard-capped at `4` to bound RAM/CPU).
   - Optional `announce_peer_activity` toggle: when a friend starts listening to music, watching video/series, or gaming, their chibi announces it in a localized speech bubble.
   - Improved interactive messaging: Chibi Studio's Chibi Link/Group view shows live group members, recent message inbox, message composer, and quick reaction buttons (`wave`, `heart`, `cheer`); companion menus provide quick access to messages, reactions, skins, and group status.
4. **Windows Portable Mode with Auto-Update:**
   - Windows `.zip` ships with a `portable.marker` file next to `ChibiCompanion.exe`.
   - When `portable.marker` is present, settings/runtime files live in `<exe_dir>/data/` and characters in `<exe_dir>/characters/` (zero writes to `%APPDATA%`).
   - In-place 1-click SHA-256 self-updater preserves `portable.marker`, `data/`, and `characters/` while replacing `ChibiCompanion.exe`.

## 2. Hard Invariants
- Preserve lazy LRU `SpriteCache`, Transform-based flip, `clock_dt` vs `phys_dt`, `Condvar` background threads, and bounded `GlyphCache`.
- Preserve `APP_ICON_PNG` as official brand icon everywhere.
- Never break Windows Win32 compilation (`src/window.rs`, `src/dialogs.rs`).
- Never commit private packs (`aura.chibipack`, `lenis.chibipack`) to GitHub.
- Maintain strict ES / EN / JA parity in `src/i18n.rs`, `assets/release_notes.toml`, and `docs/web/js/i18n.js`.
