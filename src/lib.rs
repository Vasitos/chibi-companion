pub mod ball_game;
pub mod calendar;
pub mod character;
pub mod chibi_link;
pub mod chibipack;
pub mod config;
pub mod extensions;
pub mod guest_characters;
pub mod http_client;
pub mod i18n;
pub mod mini_games;
pub mod music;
pub mod peer_chibi;
pub mod plugin_host;
pub mod process;
pub mod release_notes;
pub mod renderer;
pub mod sound;
pub mod sound_packs;
pub mod sprite_prep;
pub mod state;
pub mod theme;
pub mod theme_packs;
pub mod updater;
pub mod weather;
pub mod wellness;

/// Official app icon, 256x256. Never the active character.
pub const APP_ICON_PNG: &[u8] = include_bytes!("../assets/app-icon.png");
