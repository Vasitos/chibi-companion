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

fn main() {
    println!("cargo:rerun-if-changed=assets/app-icon.ico");
    println!("cargo:rerun-if-changed=characters/mochi-cat");
    println!("cargo:rerun-if-changed=characters/sunny-star");

    // Embed the two lightweight default characters (~1.2 MB total) so a single standalone
    // Portable .exe works out-of-the-box in any empty folder without needing a ZIP archive.
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let chars_root = manifest_dir.join("characters");
    let mut files = Vec::new();
    for id in ["mochi-cat", "sunny-star"] {
        collect_files(&chars_root, &chars_root.join(id), &mut files);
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
