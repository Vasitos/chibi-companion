// After changing assets/app-icon.png, rebuild the .ico used by Windows:
// magick assets/app-icon.png -define icon:auto-resize=256,64,48,32,24,16 assets/app-icon.ico
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn collect_files(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            collect_files(root, &path, out);
        } else if path.is_file() {
            if let Ok(rel) = path.strip_prefix(root) {
                let rel_str = rel.to_string_lossy().replace('\\', "/");
                out.push((rel_str, path));
            }
        }
    }
}

fn is_excluded_char(manifest_dir: &Path, id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    lower.starts_with('_')
        || lower.starts_with('.')
        || lower == "lenis"
        || lower == "aura"
        || ["kiku", "endercito", "drx-akali-elite"].contains(&lower.as_str())
        || manifest_dir.join("extensions").join(id).is_dir()
}

fn main() {
    println!("cargo:rerun-if-changed=assets/app-icon.ico");
    println!("cargo:rerun-if-changed=characters");

    // Embed all public characters from `characters/` (excluding `_template`, hidden dirs,
    // private local packs `lenis` and `aura`, and the ones of the extension store) so the single-file Portable `.exe`
    // works out-of-the-box with the full public cast.
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let chars_root = manifest_dir.join("characters");
    let mut files = Vec::new();
    if let Ok(rd) = fs::read_dir(&chars_root) {
        let mut dirs: Vec<_> = rd.flatten().collect();
        dirs.sort_by_key(|e| e.file_name());
        for entry in dirs {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let id = entry.file_name().to_string_lossy().to_string();
            if is_excluded_char(&manifest_dir, &id) {
                continue;
            }
            println!("cargo:rerun-if-changed={}", path.display());
            collect_files(&chars_root, &path, &mut files);
        }
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let mut code = String::from("pub const EMBEDDED_DEFAULT_FILES: &[(&str, &[u8])] = &[\n");
    for (rel, abs) in &files {
        println!("cargo:rerun-if-changed={}", abs.display());
        let abs_str = abs.to_string_lossy().replace('\\', "/");
        code.push_str(&format!(
            "    ({rel:?}, include_bytes!({abs_str:?})),\n"
        ));
    }
    code.push_str("];\n");
    fs::write(out_dir.join("embedded_defaults.rs"), code)
        .expect("write embedded_defaults.rs");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("assets/app-icon.ico");
        if let Err(e) = resource.compile() {
            println!("cargo:warning=The executable will have no icon: {e}");
        }
    }
}
