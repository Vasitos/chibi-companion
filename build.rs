// After changing assets/app-icon.png, rebuild the .ico used by Windows:
// magick assets/app-icon.png -define icon:auto-resize=256,64,48,32,24,16 assets/app-icon.ico
fn main() {
    println!("cargo:rerun-if-changed=assets/app-icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("assets/app-icon.ico");
        if let Err(e) = resource.compile() {
            println!("cargo:warning=The executable will have no icon: {e}");
        }
    }
}
