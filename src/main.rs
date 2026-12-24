#![windows_subsystem = "windows"]

mod character;
mod config;
mod music;
mod renderer;
mod sprite_prep;
mod state;
mod window;

use std::path::PathBuf;
use std::time::Duration;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let args: Vec<String> = std::env::args().collect();

    // CLI helper 1: Prepare raw white-background images into clean 512x512 transparent sprites
    if let Some(pos) = args.iter().position(|a| a == "--prepare-sprites") {
        if let (Some(in_dir), Some(out_dir)) = (args.get(pos + 1), args.get(pos + 2)) {
            let result = sprite_prep::prepare_folder(&PathBuf::from(in_dir), &PathBuf::from(out_dir));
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

    // CLI helper 2: Test live Windows music detection
    if args.iter().any(|a| a == "--test-music") {
        let mut det =
            music::WindowsMusicDetector::start(Duration::from_millis(350), Duration::from_secs(2));
        std::thread::sleep(Duration::from_millis(1200));
        let st = det.get_status();
        det.stop();
        let out_path = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("music_test_result.txt")))
            .unwrap_or_else(|| PathBuf::from("music_test_result.txt"));
        let report = format!(
            "is_playing={}\npeak={:.4}\nsource={}\ntitle={}\nsessions_found={}\n",
            st.is_playing, st.peak, st.source, st.title, st.sessions_found
        );
        let _ = std::fs::write(out_path, report);
        return;
    }

    window::run_app();
}
