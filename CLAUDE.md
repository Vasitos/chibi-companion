# CLAUDE.md

Read and follow [AGENTS.md](AGENTS.md) as the canonical project guide for architecture, performance invariants, SOLID cross-platform rules, Conventional Commits / Semantic Release, and verification commands.

## Mandatory Release Notes & i18n Checklist for Claude

1. **Multilingual Release Notes (`assets/release_notes.toml`):**
   - Whenever you implement a `feat:` or user-visible `fix:`, you **MUST** update `assets/release_notes.toml` in **all 3 languages** (`[es]`, `[en]`, `[ja]`) with concise, user-facing highlights (see `.agents/skills/chibi-release-notes/SKILL.md`).
   - Never leave one language outdated or copy-paste English into `es`/`ja`.
2. **App & Web i18n (`es` / `en` / `ja`):**
   - Any new UI string in Chibi Studio or companion menus belongs in `src/i18n.rs` in all 3 languages.
   - Any new copy on the website belongs in `docs/web/js/i18n.js` in all 3 languages and must pass `node docs/web/tests/check.mjs`.
3. **Commit discipline:**
   - Use `chore:` / `docs:` for internal tweaks so GitHub Actions skips builds (0 runner minutes).
   - Never manually bump `Cargo.toml` for releases — `.github/workflows/release.yml` handles Semantic Release automatically.
