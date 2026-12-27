//! In-app update: download, SHA-256 check and swap of the installed executable.
//!
//! Only the executable is replaced. Characters and settings can live next to it (or
//! inside the macOS bundle) and belong to the user.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::CURRENT_VERSION;
use crate::http_client;
use crate::i18n::{tr, trf};

/// Passed to the new version so it waits for the old one to finish closing.
pub const UPDATED_FLAG: &str = "--updated";

/// Executable names, including the lowercase one used by Linux system packages.
const EXE_NAMES: &[&str] = &["ChibiCompanion", "chibi-companion"];

/// Searched for in the new executable: releases without it only have the desktop pet, so
/// installing one would take Chibi Studio away.
static STUDIO_MARK: &[u8] = b"chibi-companion:includes-chibi-studio";

const SUMS_NAME: &str = "SHA256SUMS.txt";
const STAGING_PREFIX: &str = ".chibi-update-";
const MAX_ARCHIVE_BYTES: u64 = 256 * 1024 * 1024;
const MAX_SUMS_BYTES: u64 = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Asset {
    pub name: String,
    pub browser_download_url: String,
    pub size: u64,
}

/// Files needed to update this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    pub archive: Asset,
    pub sums: Asset,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum InstallState {
    #[default]
    Idle,
    /// Percentage downloaded.
    Downloading(u8),
    Verifying,
    Installing,
    /// Installed; it runs the next time the app starts.
    Ready,
    Restarting,
    Error(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Platform {
    Windows,
    MacOs,
    Arch,
    Fedora,
    Ubuntu,
}

impl Platform {
    fn current() -> Option<Self> {
        if cfg!(target_os = "windows") {
            Some(Self::Windows)
        } else if cfg!(target_os = "macos") {
            Some(Self::MacOs)
        } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            let release = fs::read_to_string("/etc/os-release").unwrap_or_default();
            Some(Self::from_os_release(&release))
        } else {
            None
        }
    }

    /// Derivatives are matched through `ID_LIKE`; unknown distributions get the Ubuntu
    /// build, which targets the oldest system libraries.
    fn from_os_release(text: &str) -> Self {
        let ids: Vec<String> = text
            .lines()
            .filter_map(|l| l.strip_prefix("ID=").or_else(|| l.strip_prefix("ID_LIKE=")))
            .flat_map(|v| v.trim_matches(['"', '\'']).split_whitespace())
            .map(str::to_lowercase)
            .collect();
        let has = |names: &[&str]| ids.iter().any(|id| names.contains(&id.as_str()));
        if has(&["arch"]) {
            Self::Arch
        } else if has(&["fedora", "rhel"]) {
            Self::Fedora
        } else {
            Self::Ubuntu
        }
    }

    fn suffixes(self) -> &'static [&'static str] {
        match self {
            Self::Windows => &["-windows-x86_64.zip", "-windows-x86_64.exe"],
            Self::MacOs => &["-macos-universal.zip"],
            Self::Arch => &["-linux-arch-x86_64.tar.gz", "-linux-ubuntu-x86_64.tar.gz"],
            Self::Fedora => &["-linux-fedora-x86_64.tar.gz", "-linux-ubuntu-x86_64.tar.gz"],
            Self::Ubuntu => &["-linux-ubuntu-x86_64.tar.gz"],
        }
    }
}

/// `None` when the release has nothing installable for this computer.
pub(super) fn select_package(assets: &[Asset]) -> Option<Package> {
    package_for(assets, Platform::current()?)
}

fn package_for(assets: &[Asset], platform: Platform) -> Option<Package> {
    let archive = platform.suffixes().iter().find_map(|suffix| {
        assets.iter().find(|a| {
            // `ChibiCompanion-Setup-…` is the installer, not the program.
            a.name.starts_with("ChibiCompanion-v") && a.name.ends_with(suffix)
        })
    })?;
    let sums = assets.iter().find(|a| a.name == SUMS_NAME)?;
    Some(Package {
        archive: archive.clone(),
        sums: sums.clone(),
    })
}

fn is_github_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    host == "github.com" || host.ends_with(".githubusercontent.com")
}

/// Hash listed for `name` in `sha256sum` output.
fn expected_hash<'a>(sums: &'a str, name: &str) -> Option<&'a str> {
    sums.lines().find_map(|line| {
        let (hash, file) = line.trim().split_once(char::is_whitespace)?;
        let file = file.trim_start().trim_start_matches('*');
        let valid = hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit());
        (valid && file == name).then_some(hash)
    })
}

fn verify(sums: &str, name: &str, actual: &str) -> Result<(), String> {
    match expected_hash(sums, name) {
        Some(expected) if expected.eq_ignore_ascii_case(actual) => Ok(()),
        Some(_) => Err(tr("La descarga está dañada (SHA-256 no coincide). No se cambió nada.").into()),
        None => Err(trf("{0} no incluye {1}. No se cambió nada.", &[&SUMS_NAME, &name])),
    }
}

/// Streams `asset` into `out` and returns its SHA-256.
fn download(
    asset: &Asset,
    max: u64,
    out: &mut dyn Write,
    progress: &dyn Fn(u8),
) -> Result<String, String> {
    if asset.size == 0 || asset.size > max {
        return Err(trf("Tamaño inesperado de {0}", &[&asset.name]));
    }
    let agent = format!("ChibiCompanion/{CURRENT_VERSION}");
    let mut hash = Sha256::new();
    let mut received = 0u64;
    let mut shown = 0;
    http_client::download(
        &asset.browser_download_url,
        &agent,
        is_github_url,
        &mut |chunk| {
            received += chunk.len() as u64;
            if received > asset.size {
                return Err(trf("{0} es más grande de lo anunciado", &[&asset.name]));
            }
            hash.update(chunk);
            let percent = (received * 100 / asset.size) as u8;
            if percent != shown {
                shown = percent;
                progress(percent);
            }
            out.write_all(chunk)
                .map_err(|e| trf("No se pudo guardar la descarga: {0}", &[&e]))
        },
    )?;
    if received != asset.size {
        return Err(tr("La descarga se interrumpió. Inténtalo de nuevo.").to_string());
    }
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Removed on drop, whatever the outcome.
struct Staging(PathBuf);

impl Staging {
    /// Created next to the executables, so moving files into place is atomic. This is
    /// also what detects installations the user cannot write to.
    fn create(install_dir: &Path) -> Result<Self, String> {
        let dir = install_dir.join(format!("{STAGING_PREFIX}{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir(&dir).map_err(|e| match e.kind() {
            std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ReadOnlyFilesystem => {
                format!(
                    "No hay permiso para actualizar {}. Usa el gestor de paquetes de tu \
                     sistema o descarga la nueva versión desde la página de la versión.",
                    install_dir.display()
                )
            }
            _ => trf("No se pudo preparar la actualización: {0}", &[&e]),
        })?;
        Ok(Self(dir))
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn is_our_executable(file_name: &str) -> bool {
    let name = file_name.strip_suffix(std::env::consts::EXE_SUFFIX);
    name.is_some_and(|n| EXE_NAMES.contains(&n))
}

/// Takes the program out of a verified download and leaves it at `new`.
fn extract(archive: &Path, new: &Path) -> Result<(), String> {
    let fail = |e: &dyn std::fmt::Display| trf("No se pudo abrir la actualización: {0}", &[&e]);
    let missing = || fail(&tr("no contiene el programa"));
    if archive.extension().is_some_and(|e| e == "exe") {
        return fs::rename(archive, new).map_err(|e| fail(&e));
    }
    if archive.extension().is_some_and(|e| e == "zip") {
        let file = File::open(archive).map_err(|e| fail(&e))?;
        let mut zip = zip::ZipArchive::new(file).map_err(|e| fail(&e))?;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(|e| fail(&e))?;
            let name = entry.name().rsplit(['/', '\\']).next().unwrap_or("");
            if entry.is_file() && is_our_executable(name) {
                let mut out = File::create(new).map_err(|e| fail(&e))?;
                std::io::copy(&mut entry, &mut out).map_err(|e| fail(&e))?;
                return Ok(());
            }
        }
        return Err(missing());
    }
    let tree = archive.with_file_name("tree");
    fs::create_dir(&tree).map_err(|e| fail(&e))?;
    let status = Command::new("tar")
        .arg("-xzf")
        .arg(archive)
        .arg("-C")
        .arg(&tree)
        .status()
        .map_err(|e| fail(&e))?;
    if !status.success() {
        return Err(fail(&tr("tar terminó con error")));
    }
    // Portable archives hold a single `ChibiCompanion-<version>-…/` folder.
    for folder in fs::read_dir(&tree).map_err(|e| fail(&e))?.flatten() {
        let files = fs::read_dir(folder.path()).into_iter().flatten().flatten();
        for file in files {
            let is_file = file.file_type().is_ok_and(|t| t.is_file());
            if is_file && file.file_name().to_str().is_some_and(is_our_executable) {
                return fs::rename(file.path(), new).map_err(|e| fail(&e));
            }
        }
    }
    Err(missing())
}

fn includes_studio(exe: &Path) -> std::io::Result<bool> {
    let bytes = fs::read(exe)?;
    Ok(bytes
        .windows(STUDIO_MARK.len())
        .any(|window| window == STUDIO_MARK))
}

fn old_path(exe: &Path) -> PathBuf {
    let mut name = exe.as_os_str().to_owned();
    name.push(".old");
    PathBuf::from(name)
}

/// Replaces `target` with `new`, keeping the previous file as `<target>.old`.
fn swap(new: &Path, target: &Path) -> std::io::Result<()> {
    let old = old_path(target);
    match fs::remove_file(&old) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(new, fs::Permissions::from_mode(0o755))?;
        // The target never stops existing: the rename below replaces it in one step.
        if fs::hard_link(target, &old).is_err() {
            fs::copy(target, &old)?;
        }
    }
    // Windows cannot overwrite a running program, but it can rename it.
    #[cfg(not(unix))]
    fs::rename(target, &old)?;

    fs::rename(new, target).inspect_err(|_| {
        let _ = fs::rename(&old, target);
    })
}

fn install(package: &Package, running: &Path, report: &dyn Fn(InstallState)) -> Result<(), String> {
    let install_dir = running.parent().ok_or(tr("Ruta de instalación no válida"))?;
    let staging = Staging::create(install_dir)?;

    report(InstallState::Downloading(0));
    let mut sums = Vec::new();
    download(&package.sums, MAX_SUMS_BYTES, &mut sums, &|_| {})?;
    let sums = String::from_utf8(sums).map_err(|_| trf("{0} no es válido", &[&SUMS_NAME]))?;
    let extension = package.archive.name.rsplit('.').next().unwrap_or("");
    let archive = staging.0.join("update").with_extension(extension);
    let mut file = File::create(&archive).map_err(|e| e.to_string())?;
    let hash = download(&package.archive, MAX_ARCHIVE_BYTES, &mut file, &|percent| {
        report(InstallState::Downloading(percent))
    })?;
    drop(file);

    report(InstallState::Verifying);
    verify(&sums, &package.archive.name, &hash)?;

    report(InstallState::Installing);
    apply(&archive, &staging.0, running)
}

fn apply(archive: &Path, staging: &Path, running: &Path) -> Result<(), String> {
    let new = staging.join("new");
    extract(archive, &new)?;
    if !includes_studio(&new).map_err(|e| e.to_string())? {
        return Err(tr("Esta versión no incluye Chibi Studio. No se cambió nada.").to_string());
    }
    swap(&new, running).map_err(|e| {
        trf("No se pudo reemplazar el programa: {0}. Se conservó la versión anterior.", &[&e])
    })
}

/// Runs the update on a background thread.
pub struct SelfUpdater {
    /// Resolved at startup: on Linux the running file is reported as `.old` after a swap.
    exe: Option<PathBuf>,
    state: Arc<Mutex<InstallState>>,
}

impl Default for SelfUpdater {
    fn default() -> Self {
        Self {
            exe: std::env::current_exe().ok(),
            state: Arc::default(),
        }
    }
}

impl SelfUpdater {
    pub fn state(&self) -> InstallState {
        self.state.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn is_working(&self) -> bool {
        !matches!(
            self.state(),
            InstallState::Idle | InstallState::Ready | InstallState::Error(_)
        )
    }

    /// Installs and then asks for a restart.
    pub fn start(&self, package: Package, on_change: impl Fn() + Send + 'static) {
        self.run(package, InstallState::Restarting, on_change);
    }

    /// Installs without restarting anything. Does nothing where only the package manager
    /// can replace the program.
    pub fn start_for_later(&self, package: Package, on_change: impl Fn() + Send + 'static) {
        let dir = self.exe.as_deref().and_then(Path::parent);
        if !self.is_working() && dir.is_some_and(|d| Staging::create(d).is_ok()) {
            self.run(package, InstallState::Ready, on_change);
        }
    }

    /// Asks for the restart that [`Self::start_for_later`] left pending.
    pub fn restart(&self) {
        if let Ok(mut state) = self.state.lock() {
            if *state == InstallState::Ready {
                *state = InstallState::Restarting;
            }
        }
    }

    fn run(&self, package: Package, done: InstallState, on_change: impl Fn() + Send + 'static) {
        if self.is_working() {
            return;
        }
        let state = Arc::clone(&self.state);
        let report = move |next: InstallState| {
            if let Ok(mut state) = state.lock() {
                *state = next;
            }
            on_change();
        };
        let Some(exe) = self.exe.clone() else {
            report(InstallState::Error(tr("Ruta de instalación no válida").into()));
            return;
        };
        report(InstallState::Downloading(0));
        std::thread::spawn(move || {
            report(match install(&package, &exe, &report) {
                Ok(()) => done,
                Err(e) => InstallState::Error(e),
            });
        });
    }

    /// Starts the new version; the caller must exit right after.
    pub fn relaunch(&self) -> Result<(), String> {
        let started = self
            .exe
            .as_ref()
            .ok_or(tr("Ruta de instalación no válida").to_string())
            .and_then(|exe| {
                Command::new(exe)
                    .arg(UPDATED_FLAG)
                    .spawn()
                    .map_err(|e| trf("Actualizado, pero no se pudo reiniciar: {0}", &[&e]))
            });
        if let (Err(e), Ok(mut state)) = (&started, self.state.lock()) {
            *state = InstallState::Error(e.clone());
        }
        started.map(|_| ())
    }
}

/// Deletes the previous version of the current program, left by [`swap`].
pub fn clean_old_version() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = fs::remove_file(old_path(&exe));
    }
}

/// Deletes downloads abandoned by a crash. Only for the single running Studio, since
/// another process could be in the middle of an update.
pub fn clean_abandoned_downloads() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let entries = exe.parent().and_then(|d| fs::read_dir(d).ok());
    for entry in entries.into_iter().flatten().flatten() {
        if entry
            .file_name()
            .to_string_lossy()
            .starts_with(STAGING_PREFIX)
        {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(name: &str) -> Asset {
        Asset {
            name: name.into(),
            browser_download_url: format!(
                "https://github.com/Vasitos/chibi-companion/releases/download/v4.0.0/{name}"
            ),
            size: 10,
        }
    }

    fn release() -> Vec<Asset> {
        [
            "chibi-companion-4.0.0-1-arch-x86_64.pkg.tar.zst",
            "chibi-companion_4.0.0_ubuntu_amd64.deb",
            "ChibiCompanion-Setup-v4.0.0-windows-x86_64.exe",
            "ChibiCompanion-v4.0.0-linux-arch-x86_64.tar.gz",
            "ChibiCompanion-v4.0.0-linux-fedora-x86_64.tar.gz",
            "ChibiCompanion-v4.0.0-linux-ubuntu-x86_64.tar.gz",
            "ChibiCompanion-v4.0.0-macos-universal.zip",
            "ChibiCompanion-v4.0.0-windows-x86_64.exe",
            "ChibiCompanion-v4.0.0-windows-x86_64.zip",
            "SHA256SUMS.txt",
        ]
        .map(asset)
        .to_vec()
    }

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("chibi_up_{}_{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(dir.join("new")).unwrap();
            Self(dir)
        }
        fn write(&self, rel: &str, text: &str) -> PathBuf {
            let path = self.0.join(rel);
            fs::write(&path, text).unwrap();
            path
        }
        fn read(&self, rel: &str) -> String {
            fs::read_to_string(self.0.join(rel)).unwrap()
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn selects_the_archive_for_each_platform() {
        let assets = release();
        for (platform, expected) in [
            (Platform::Windows, "windows-x86_64.zip"),
            (Platform::MacOs, "macos-universal.zip"),
            (Platform::Arch, "linux-arch-x86_64.tar.gz"),
            (Platform::Fedora, "linux-fedora-x86_64.tar.gz"),
            (Platform::Ubuntu, "linux-ubuntu-x86_64.tar.gz"),
        ] {
            let package = package_for(&assets, platform).unwrap();
            assert_eq!(
                package.archive.name,
                format!("ChibiCompanion-v4.0.0-{expected}")
            );
            assert_eq!(package.sums.name, SUMS_NAME);
        }
        let without = |text: &str| -> Vec<Asset> {
            let keep = |a: &Asset| !a.name.contains(text);
            assets.iter().filter(|a| keep(a)).cloned().collect()
        };
        let fallback = package_for(&without("linux-arch"), Platform::Arch).unwrap();
        assert!(fallback.archive.name.contains("ubuntu"));
        let bare = package_for(&without(".zip"), Platform::Windows).unwrap();
        assert_eq!(
            bare.archive.name,
            "ChibiCompanion-v4.0.0-windows-x86_64.exe"
        );
        assert_eq!(package_for(&without("SHA256"), Platform::Arch), None);
        assert_eq!(package_for(&without("macos"), Platform::MacOs), None);
    }

    #[test]
    fn detects_distributions_and_derivatives() {
        for (text, expected) in [
            ("ID=arch", Platform::Arch),
            ("NAME=x\nID=cachyos\nID_LIKE=arch", Platform::Arch),
            (
                "ID=\"nobara\"\nID_LIKE=\"rhel centos fedora\"",
                Platform::Fedora,
            ),
            ("ID=linuxmint\nID_LIKE=\"ubuntu debian\"", Platform::Ubuntu),
            ("VERSION_ID=arch", Platform::Ubuntu),
            ("", Platform::Ubuntu),
        ] {
            assert_eq!(Platform::from_os_release(text), expected, "{text}");
        }
    }

    #[test]
    fn verifies_against_the_published_hashes() {
        let (a, b) = ("a".repeat(64), "b".repeat(64));
        let sums = format!("{a}  one.zip\n{b} *two.zip\nxyz  three.zip\n");
        assert!(verify(&sums, "one.zip", &a.to_uppercase()).is_ok());
        assert!(verify(&sums, "two.zip", &b).is_ok());
        assert!(verify(&sums, "one.zip", &b)
            .unwrap_err()
            .contains("no coincide"));
        assert!(verify(&sums, "three.zip", "xyz").is_err());
        assert!(verify(&sums, "zip", &a).is_err());
    }

    #[test]
    fn only_github_hosts_are_trusted() {
        assert!(is_github_url("https://github.com/x"));
        assert!(is_github_url(
            "https://release-assets.githubusercontent.com/x?y"
        ));
        for bad in [
            "http://github.com/x",
            "https://github.com.evil.test/x",
            "https://evilgithubusercontent.com/x",
            "https://github.com@evil.test/x",
            "https://evil.test/?.githubusercontent.com",
            "/relative",
        ] {
            assert!(!is_github_url(bad), "{bad}");
        }
    }

    #[test]
    fn swaps_a_program_and_keeps_the_old_one() {
        let dir = TempDir::new("swap");
        let target = dir.write("app", "v1");
        for version in ["v2", "v3"] {
            swap(&dir.write("new/app", version), &target).unwrap();
        }
        assert_eq!(
            (dir.read("app"), dir.read("app.old")),
            ("v3".into(), "v2".into())
        );
        assert!(swap(&dir.0.join("missing"), &target).is_err());
        assert_eq!(dir.read("app"), "v3");
    }

    fn program(version: &str) -> String {
        format!("{version} {}", std::str::from_utf8(STUDIO_MARK).unwrap())
    }

    /// Runs `apply` like a real update and checks that nothing is left behind.
    fn update(dir: &TempDir, archive: &str, running: &Path) -> Result<(), String> {
        let staging = Staging::create(&dir.0).unwrap();
        let staged = staging.0.join(archive);
        fs::copy(dir.0.join(archive), &staged).unwrap();
        let result = apply(&staged, &staging.0, running);
        drop(staging);
        assert!(!staged.exists());
        result
    }

    #[test]
    fn updates_from_a_bare_exe_whatever_its_name() {
        let dir = TempDir::new("exe");
        let running = dir.write("ChibiCompanion-v3.9.0-windows-x86_64.exe", "1");
        dir.write("update.exe", &program("2"));
        update(&dir, "update.exe", &running).unwrap();
        assert_eq!(fs::read_to_string(running).unwrap(), program("2"));
    }

    #[test]
    fn refuses_releases_without_the_studio() {
        let dir = TempDir::new("plan");
        let running = dir.write("app", "1");
        dir.write("update.exe", "2");
        let error = update(&dir, "update.exe", &running).unwrap_err();
        assert!(error.contains("Studio"));
        assert_eq!(dir.read("app"), "1");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn updates_from_a_linux_archive() {
        let dir = TempDir::new("tar");
        let running = dir.write("ChibiCompanion", "1");
        let root = "ChibiCompanion-v4.0.0-linux-arch-x86_64";
        fs::create_dir_all(dir.0.join("src").join(root)).unwrap();
        for name in ["ChibiCompanion", "README.md"] {
            dir.write(&format!("src/{root}/{name}"), &program("2"));
        }
        let status = Command::new("tar")
            .arg("-czf")
            .arg(dir.0.join("update.gz"))
            .arg("-C")
            .arg(dir.0.join("src"))
            .arg(root)
            .status()
            .unwrap();
        assert!(status.success());
        update(&dir, "update.gz", &running).unwrap();
        assert_eq!(dir.read("ChibiCompanion"), program("2"));
        assert_eq!(dir.read("ChibiCompanion.old"), "1");
        assert!(!dir.0.join("README.md").exists());
    }

    #[test]
    fn updates_from_a_zip() {
        let dir = TempDir::new("zip");
        let running = dir.write("app", "1");
        let exe = format!("ChibiCompanion{}", std::env::consts::EXE_SUFFIX);
        for (name, ok) in [(exe.as_str(), true), ("Info.plist", false)] {
            let mut zip = zip::ZipWriter::new(File::create(dir.0.join("update.zip")).unwrap());
            let options = zip::write::SimpleFileOptions::default();
            let name = format!("ChibiCompanion.app/Contents/MacOS/{name}");
            zip.start_file(name, options).unwrap();
            zip.write_all(program("2").as_bytes()).unwrap();
            zip.finish().unwrap();
            assert_eq!(update(&dir, "update.zip", &running).is_ok(), ok);
            assert_eq!(dir.read("app"), program("2"));
        }
    }
}
