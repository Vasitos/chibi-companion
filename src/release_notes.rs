//! The "What's New" notes built into the app, so they need no connection.

use serde::Deserialize;

use crate::i18n::Lang;
use crate::updater::CURRENT_VERSION;

const NOTES: &str = include_str!("../assets/release_notes.toml");

#[derive(Debug, Clone, Deserialize)]
pub struct ReleaseNotes {
    pub title: String,
    pub highlights: Vec<String>,
}

#[derive(Deserialize)]
struct Translations {
    es: ReleaseNotes,
    en: ReleaseNotes,
    ja: ReleaseNotes,
}

pub fn release_notes(lang: Lang) -> ReleaseNotes {
    let all: Translations = toml::from_str(NOTES).expect("the embedded notes are valid TOML");
    match lang {
        Lang::Es => all.es,
        Lang::En => all.en,
        Lang::Ja => all.ja,
    }
}

/// Whether What's New opens by itself: once per version, and never on a first install,
/// which has no `last_seen` version and was not started by the updater.
pub fn is_news(last_seen: &str, updated: bool) -> bool {
    last_seen != CURRENT_VERSION && (updated || !last_seen.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_are_complete_in_every_language() {
        let all = [Lang::Es, Lang::En, Lang::Ja].map(release_notes);
        for notes in &all {
            assert!(!notes.title.trim().is_empty());
            assert!(!notes.highlights.is_empty());
            assert!(notes.highlights.iter().all(|h| !h.trim().is_empty()));
            assert_eq!(notes.highlights.len(), all[0].highlights.len());
        }
    }

    #[test]
    fn news_open_once_per_upgrade_and_not_on_a_first_install() {
        assert!(!is_news("", false), "first install");
        assert!(
            is_news("", true),
            "updated from a version without this setting"
        );
        assert!(is_news("0.0.1", false), "upgraded by hand");
        assert!(is_news("0.0.1", true), "upgraded by the updater");
        assert!(!is_news(CURRENT_VERSION, false), "already seen");
        assert!(!is_news(CURRENT_VERSION, true), "already seen");
    }
}
