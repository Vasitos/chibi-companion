//! Helpers shared by the `ChibiCompanion` and `ChibiStudio` binaries to find,
//! detect and launch each other.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::config::Settings;

/// Executable names, including the lowercase ones used by Linux system packages.
pub const COMPANION: &[&str] = &["ChibiCompanion", "chibi-companion"];
pub const STUDIO: &[&str] = &["ChibiStudio", "chibi-studio"];

const COMPANION_LOCK: &str = ".chibi-companion.lock";
const STUDIO_LOCK: &str = ".chibi-studio.lock";

/// Path of a small runtime file stored next to `settings.json`.
pub fn runtime_file(name: &str) -> PathBuf {
    Settings::settings_path().with_file_name(name)
}

/// Marks the companion as running while the returned file is alive. The OS releases
/// the lock even after a crash, so unlike a PID file it can never go stale.
pub fn mark_companion_running() -> Option<File> {
    mark_running(&runtime_file(COMPANION_LOCK))
}

pub fn is_companion_running() -> bool {
    is_locked(&runtime_file(COMPANION_LOCK))
}

pub enum StudioInstance {
    /// Keep the file alive for as long as the Studio runs.
    First(Option<File>),
    AlreadyRunning,
}

pub fn claim_studio() -> StudioInstance {
    match open_lock(&runtime_file(STUDIO_LOCK)) {
        Some(f) => match f.try_lock() {
            Err(TryLockError::WouldBlock) => StudioInstance::AlreadyRunning,
            _ => StudioInstance::First(Some(f)),
        },
        None => StudioInstance::First(None),
    }
}

/// Shared, so several companions can run at once; blocks at most for the instant
/// another process spends inside [`is_locked`].
fn mark_running(path: &Path) -> Option<File> {
    let file = open_lock(path)?;
    file.lock_shared().ok()?;
    Some(file)
}

fn is_locked(path: &Path) -> bool {
    open_lock(path).is_some_and(|f| matches!(f.try_lock(), Err(TryLockError::WouldBlock)))
}

fn open_lock(path: &Path) -> Option<File> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
        .ok()
}

/// Launches the executable that sits next to the current one.
pub fn spawn_sibling(names: &[&str]) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe.parent().ok_or("Ruta del ejecutable no válida")?;
    let path = names
        .iter()
        .map(|n| dir.join(format!("{n}{}", std::env::consts::EXE_SUFFIX)))
        .find(|p| p.is_file())
        .ok_or_else(|| format!("No se encontró {} junto a la aplicación", names[0]))?;
    spawn_reaped(Command::new(path)).map_err(|e| format!("No se pudo abrir {}: {e}", names[0]))
}

/// Starts a detached process and collects its exit status, so it never lingers as a
/// zombie on Unix.
pub fn spawn_reaped(mut cmd: Command) -> std::io::Result<()> {
    let mut child = cmd.spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presence_lasts_until_every_companion_exits() {
        let path = std::env::temp_dir().join(format!("chibi_lock_{}", std::process::id()));
        assert!(!is_locked(&path));
        let first = mark_running(&path);
        let second = mark_running(&path);
        assert!(first.is_some() && second.is_some());
        drop(first);
        assert!(is_locked(&path));
        drop(second);
        assert!(!is_locked(&path));
        let _ = std::fs::remove_file(&path);
    }
}
