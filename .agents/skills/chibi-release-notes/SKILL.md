---
name: chibi-release-notes
description: Use whenever implementing a feat or user-visible fix in Chibi Companion to update the multilingual What's New release notes in assets/release_notes.toml (ES, EN, JA) before committing or releasing.
---

# Chibi Companion Multilingual Release Notes

Chibi Studio shows a localized **"What's New"** modal once after every version upgrade. Its primary source is the embedded file `assets/release_notes.toml`, which works **100% offline** in Spanish (`es`), English (`en`), and Japanese (`ja`).

## When to update `assets/release_notes.toml`

- **Always update** for any `feat:` or user-visible `fix:` / `perf:` commit that will trigger a Semantic Release on `main`.
- **Skip** for `chore:` or `docs:` internal commits.

## Rules

1. Keep **3 to 6 concise bullets** per language under `[es].highlights`, `[en].highlights`, and `[ja].highlights`.
2. Write for **end users**, not developers:
   - Good: `"Gravedad real para el chibi de tu amigo: ahora cae suavemente hasta la barra de tareas."`
   - Bad: `"Fixed PeerChibiModel::tick vel_y integration in commit abc1234."`
3. Maintain **strict 3-language parity**: every bullet in `[es]` must have an idiomatic equivalent in `[en]` and `[ja]`, and all 3 `title` and `highlights` fields must be non-empty.
4. Keep the TOML valid and verify with `cargo test` (which asserts `assets/release_notes.toml` parses cleanly and has non-empty `es`, `en`, and `ja` sections).
