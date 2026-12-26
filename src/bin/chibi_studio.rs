#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

// Declared here instead of in the library so the companion never links egui.
#[path = "../studio/mod.rs"]
mod studio;

fn main() {
    if let Err(e) = studio::run() {
        eprintln!("Chibi Studio: {e}");
        std::process::exit(1);
    }
}
