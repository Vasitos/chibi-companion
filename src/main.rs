#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use chibi_companion::{
    calendar, character, chibi_link, config, i18n, llm, music, peer_chibi, process, renderer,
    sound, sprite_prep, state, theme, updater, weather,
};
#[cfg(target_os = "windows")]
mod dialogs;
mod dnd;
mod startup;
mod studio;
#[cfg(target_os = "windows")]
mod themed_menu;

#[cfg(not(target_os = "windows"))]
use chibi_companion::platform;
#[cfg(not(target_os = "windows"))]
mod unix_menu;

#[cfg(target_os = "windows")]
mod window;
#[cfg(not(target_os = "windows"))]
#[path = "window_unix.rs"]
mod window;

use std::path::PathBuf;
use std::time::Duration;

fn main() {
    #[cfg(target_os = "windows")]
    unsafe {
        use windows::Win32::UI::HiDpi::{
            SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        };
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let args: Vec<String> = std::env::args().collect();

    if let Some(pos) = args.iter().position(|a| a == "--prepare-sprites") {
        if let (Some(in_dir), Some(out_dir)) = (args.get(pos + 1), args.get(pos + 2)) {
            let result =
                sprite_prep::prepare_folder(&PathBuf::from(in_dir), &PathBuf::from(out_dir));
            let log_path = PathBuf::from(out_dir).join("prepare_sprites_log.txt");
            match result {
                Ok(n) => {
                    let _ = std::fs::write(log_path, format!("OK: Prepared {n} sprites.\n"));
                }
                Err(e) => {
                    let _ = std::fs::write(log_path, format!("ERROR: {e}\n"));
                    std::process::exit(1);
                }
            }
            return;
        }
    }

    if args.iter().any(|a| a == "--test-music") {
        let mut det = music::WindowsActivityDetector::start(
            Duration::from_millis(350),
            Duration::from_secs(2),
        );
        std::thread::sleep(Duration::from_millis(1200));
        let st = det.get_status();
        det.stop();
        let out_path = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("music_test_result.txt")))
            .unwrap_or_else(|| PathBuf::from("music_test_result.txt"));
        let report = format!(
            "kind={:?}\nis_playing={}\npeak={:.4}\nsource={}\ntitle={}\nfg_app={}\nfg_title={}\nsessions_found={}\n",
            st.kind,
            st.is_playing,
            st.peak,
            st.source,
            st.title,
            st.foreground_app,
            st.foreground_title,
            st.sessions_found
        );
        let _ = std::fs::write(out_path, report);
        return;
    }

    if let Some(pos) = args.iter().position(|a| a == "--character") {
        if let Some(id) = args.get(pos + 1) {
            let mut settings = config::Settings::load();
            settings.active_character = id.clone();
            settings.save();
        }
    }

    i18n::set_language(config::Settings::load().language);
    updater::install::clean_old_version();
    startup::upgrade_autostart("ChibiCompanion");
    let boot_settings = config::Settings::load();
    if !boot_settings.autostart_initialized {
        if boot_settings.start_with_os {
            let _ = startup::set_autostart_enabled("ChibiCompanion", true);
        }
        let _ = config::Settings::update(|s| s.autostart_initialized = true);
    }
    if !boot_settings.included_characters_restored {
        character::restore_included_characters(&character::resolve_characters_dir());
        let _ = config::Settings::update(|s| s.included_characters_restored = true);
    }

    // The desktop pet runs in its own process, so it never loads the Studio's OpenGL.
    if args.iter().any(|a| a == process::COMPANION_FLAG) {
        // Held until exit so Chibi Studio can tell that the companion is running.
        let _presence = process::mark_companion_running();
        window::run_app();
    } else if let Err(e) = studio::run() {
        eprintln!("Chibi Studio: {e}");
        std::process::exit(1);
    }
}
