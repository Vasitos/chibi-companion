# Design Spec: Multi-Chibi, Chibi Link Fixes, LLM Status/Models, Grouped Extensions & Sprite Fixes

**Date:** 2026-12-27
**Branch:** `feat/multi-chibi-llm-online-fixes` (delivered via Pull Request on `Vasitos/chibi-companion`)

## 1. Goals & User Intent
1. **LLM DX in Chibi Studio**: Selecting an AI provider or testing/saving shows an explicit live connection status (**Conectado ✓** / **Error ✗** with exact provider error details) and populates a selectable model list fetched from the provider's `/models` endpoint while keeping free-text model entry.
2. **Chibi Link Online Reliability (3 Root-Cause Fixes)**:
   - Private/personal chibis reliably appear in RAM-only E2EE view-only mode (never saved to disk or exportable).
   - Connected friends appear immediately on screen (no silent missed handshakes).
   - Disconnecting or closing the app removes your chibi from your friend's screen immediately (`< 1s` via `"bye"` packet, plus shorter crash-timeout fallback).
3. **Multi-Chibi + Primary Chibi (Approach A — Approved)**:
   - Single lightweight companion process hosts 1 **Primary Chibi** (`active_character`) + up to 4 **Extra Local Chibis** (`extra_characters`, max 5 total on screen).
   - Primary Chibi represents the user in Chibi Link online and owns Pomodoro, LLM, and activity detection.
   - Controlled cleanly from **Chibi Studio → Galería** (pin/unpin extra chibis + set Primary star).
4. **Grouped Extensions Catalog**:
   - `Default Companions` (`group = "default"`): `mochi-cat`, `sunny-star` (still embedded for instant Portable `.exe` launch).
   - `Official` (`group = "official"`): `kiku`.
   - `Unofficial` (`group = "unofficial"`): `reizon`, `aina`, `rias`, `klein-moretti`, `amon`, `raiden-mei`.
   - Aura and Lenis remain strictly private and never enter git.
5. **Sprite Quality Fixes**:
   - **Amon (28/28)**: Iconic crystal monocle present on every single sprite, strictly on his **RIGHT eye** (viewer's LEFT).
   - **Raiden Mei (28/28)**: Zero ahoge/cowlick; purple/blue glove strictly on her **RIGHT hand** (viewer's LEFT), bare **LEFT hand** (viewer's RIGHT) with purple sleeve cuff; purple chest-to-left-shoulder band; shoes restored on `blink.png`.
   - **Aina (`relax.png`)**: Salmon nigiri tail attached naturally at her lower back / tailbone (never near feet/ankles).

## 2. Approaches Considered (Multi-Chibi)
- **Approach A (Chosen)**: In-process multi-window companion slots reusing `PeerSlot`-style lightweight layered windows (~6 MB per extra chibi, 1 tray icon, unified settings/shutdown, zero file-lock contention).
- **Approach B (Rejected)**: Spawning separate OS processes per chibi (multiplies RAM, tray icons, and `settings.json` contention).

## 3. Non-Goals & Constraints
- Zero manual edits to `Cargo.toml` version (CI Semantic Release owns versioning).
- Never commit private packs (`aura`, `lenis`) or user photos.
- All new strings must keep ES/EN/JA i18n parity (`i18n::tests::code_and_translations_match` and `every_translation_is_complete`).
- Both Windows (`window.rs`) and Linux/Unix (`window_unix.rs`) must compile and pass all tests cleanly.
