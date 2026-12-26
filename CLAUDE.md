# CLAUDE.md

@AGENTS.md

AGENTS.md (imported above) is the canonical guide: module map, invariants, commits, releases and verification commands. This file adds what Claude must keep in mind on top of it.

## The app is a microkernel

- **Kernel** (this repo): `CompanionModel` (`src/state.rs`), `Renderer` (`src/renderer.rs`), platform windows, and the extension host `PluginHost` (`src/plugin_host.rs`). It provides mechanisms: events, poses, particles, toys, sounds.
- **Extensions** (sibling repo `../chibi-extensions`): characters, themes, sound packs and `.chibiext` plugins. They are data only (TOML, images, fonts); a plugin never runs native code.
- **Flow:** kernel emits a `PluginEvent` → `PluginHost::dispatch` → matching `[[rules]]` return `PluginAction`s → `action_allowed` drops any action whose `PluginCapability` the manifest did not declare → `CompanionModel::apply_plugin_actions` runs the rest.

### Where a feature goes

1. Content, phrases or behavior the existing events and actions can express → a plugin in `../chibi-extensions`. No change here.
2. The plugin needs something missing (event, action, pose, toy, user setting) → **extend the kernel; that is allowed and expected.** Do not drop the feature because the plugin format lacks it.
3. Keep that extension generic: add the mechanism here and leave the phrases and personality in the plugin. Never special-case a plugin ID in the kernel.

### Extending the kernel for plugins

- Add the event, pose, or toy in `src/plugin_host.rs` / `src/state.rs`. A new kind of action also needs a `PluginCapability` and a branch in `action_allowed`.
- Old manifests must keep working: new manifest fields need serde defaults, and unknown events or names are ignored, never an error.
- Plugins get only what an event carries. Never hand them window titles, messages, file names or URLs.
- Dormant plugins cost no CPU: no threads or polling per plugin, and dispatch from the existing `tick`.
- Cover both `src/window.rs` (Windows) and `src/window_unix.rs` + `src/unix_menu.rs` when a menu entry, command or Chibi Link reaction is involved.
- Leave a unit test in `src/plugin_host.rs`.
- In `../chibi-extensions`: set the plugin's `min_app_version` to the **next** release (check the latest one with `gh release list`; local tags and `Cargo.toml` can be stale) and update `docs/EXTENSIONS_GUIDE.md` and `.agents/skills/create-plugin-ext/SKILL.md`.
- Release this repo first, then push the extension that depends on it.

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
