//! The program runs as two kinds of process, the desktop pet (`--companion`) and Chibi
//! Studio. These helpers let each one detect and launch the other.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::config::Settings;
use crate::i18n::{tr, trf};

pub mod usage;

/// Runs only the desktop pet.
pub const COMPANION_FLAG: &str = "--companion";
/// Opens Chibi Studio, which is also the default.
pub const STUDIO_FLAG: &str = "--studio";

/// Each companion locks its own `.chibi-companion.<pid>.lock`.
const COMPANION_LOCK: &str = ".chibi-companion.";
const STUDIO_LOCK: &str = ".chibi-studio.lock";

/// Path of a small runtime file stored next to `settings.json`.
pub fn runtime_file(name: &str) -> PathBuf {
    Settings::settings_path().with_file_name(name)
}

pub fn runtime_dir() -> PathBuf {
    let mut path = Settings::settings_path();
    path.pop();
    path
}

/// Marks this companion as running while the returned file is alive. The OS releases
/// the lock even after a crash, so the PID in the name can never be a stale one.
pub fn mark_companion_running() -> Option<File> {
    handle_termination();
    mark_running(&runtime_dir(), std::process::id())
}

pub fn is_studio_running() -> bool {
    is_locked(&runtime_file(STUDIO_LOCK))
}

pub fn is_companion_running() -> bool {
    !running_companions(&runtime_dir()).is_empty()
}

/// One launch at a time: each one waits until its companion is detectable, so two
/// quick requests can never leave two on screen.
static LAUNCHING: Mutex<()> = Mutex::new(());

/// Shows the active character. `Ok(false)` when a companion was already on screen.
pub fn ensure_companion() -> Result<bool, String> {
    let _guard = LAUNCHING.lock();
    if is_companion_running() {
        return Ok(false);
    }
    launch(&[COMPANION_FLAG]).map(|_| true)
}

/// Shows `character`, closing any other companion first.
pub fn replace_companion(character: &str) -> Result<(), String> {
    let _guard = LAUNCHING.lock();
    stop_all(&runtime_dir(), stop_process)?;
    launch(&[COMPANION_FLAG, "--character", character])
}

/// Closes every companion; they are forced to end if they do not react in time.
pub fn stop_companions() -> Result<(), String> {
    let _guard = LAUNCHING.lock();
    stop_all(&runtime_dir(), stop_process)
}

fn stop_all(dir: &Path, stop: impl Fn(u32, bool)) -> Result<(), String> {
    for force in [false, true] {
        for pid in running_companions(dir) {
            stop(pid, force);
        }
        if wait_until(Duration::from_secs(2), || running_companions(dir).is_empty()) {
            return Ok(());
        }
    }
    Err(tr("No se pudo cerrar el chibi que ya estaba en pantalla").into())
}

fn launch(args: &[&str]) -> Result<(), String> {
    spawn_self(args)?;
    if wait_until(Duration::from_secs(8), is_companion_running) {
        Ok(())
    } else {
        Err(tr("El chibi no llegó a iniciarse").into())
    }
}

fn wait_until(limit: Duration, done: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while !done() {
        if start.elapsed() > limit {
            return false;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    true
}

/// Lets a companion that is asked to stop restore Do Not Disturb before exiting.
#[cfg(unix)]
mod termination {
    use std::sync::atomic::{AtomicBool, Ordering};

    static REQUESTED: AtomicBool = AtomicBool::new(false);

    extern "C" fn on_sigterm(_: libc::c_int) {
        REQUESTED.store(true, Ordering::Relaxed);
    }

    pub fn handle_termination() {
        let handler = on_sigterm as extern "C" fn(libc::c_int);
        unsafe { libc::signal(libc::SIGTERM, handler as libc::sighandler_t) };
    }

    pub fn termination_requested() -> bool {
        REQUESTED.load(Ordering::Relaxed)
    }

    pub fn stop_process(pid: u32, force: bool) {
        let signal = if force { libc::SIGKILL } else { libc::SIGTERM };
        unsafe { libc::kill(pid as libc::pid_t, signal) };
    }
}

#[cfg(windows)]
mod termination {
    use windows::core::w;
    use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
    use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowExW, GetWindowThreadProcessId, PostMessageW, WM_CLOSE,
    };

    /// The companion window already handles `WM_CLOSE`.
    pub fn handle_termination() {}

    pub fn stop_process(pid: u32, force: bool) {
        unsafe {
            if force {
                if let Ok(process) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                    let _ = TerminateProcess(process, 1);
                    let _ = CloseHandle(process);
                }
                return;
            }
            let mut window = HWND::default();
            while let Ok(next) =
                FindWindowExW(HWND::default(), window, w!("ChibiCompanionCustomWnd"), None)
            {
                window = next;
                let mut owner = 0;
                GetWindowThreadProcessId(window, Some(&mut owner));
                if owner == pid {
                    // The first one starts the goodbye animation, the second skips it.
                    let _ = PostMessageW(window, WM_CLOSE, WPARAM(0), LPARAM(0));
                    let _ = PostMessageW(window, WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
        }
    }
}

#[cfg(unix)]
pub use termination::termination_requested;
use termination::{handle_termination, stop_process};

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

fn mark_running(dir: &Path, pid: u32) -> Option<File> {
    // Locked before it gets its final name, so nobody mistakes it for an abandoned one.
    let tmp = dir.join(format!("{COMPANION_LOCK}{pid}.tmp"));
    let file = open_lock(&tmp)?;
    file.lock().ok()?;
    std::fs::rename(&tmp, dir.join(format!("{COMPANION_LOCK}{pid}.lock"))).ok()?;
    Some(file)
}

/// PIDs of the companions alive now. Removes the files left by those that ended.
fn running_companions(dir: &Path) -> Vec<u32> {
    let mut pids = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let pid = name
            .to_str()
            .and_then(|n| n.strip_prefix(COMPANION_LOCK)?.strip_suffix(".lock"))
            .and_then(|pid| pid.parse::<u32>().ok());
        match pid {
            Some(pid) if is_locked(&entry.path()) => pids.push(pid),
            Some(_) => drop(std::fs::remove_file(entry.path())),
            None => {}
        }
    }
    pids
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

/// Launches another process of this same program.
pub fn spawn_self(args: &[&str]) -> Result<(), String> {
    let mut cmd = Command::new(self_exe().map_err(|e| e.to_string())?);
    cmd.args(args);
    // Set here and not in `spawn_reaped`, whose callers choose their own flags.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows::Win32::System::Threading::{CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS};
        cmd.creation_flags((DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP).0);
    }
    spawn_reaped(cmd).map_err(|e| trf("No se pudo abrir Chibi Companion: {0}", &[&e]))
}

/// Where this program is installed, also right after an update.
pub fn self_exe() -> std::io::Result<PathBuf> {
    std::env::current_exe().map(|exe| installed_path(&exe))
}

/// After an update, Linux reports a program that is still running as `X.old` or
/// `X (deleted)`; `X` is the new version.
fn installed_path(exe: &Path) -> PathBuf {
    let Some(text) = exe.to_str() else {
        return exe.to_path_buf();
    };
    let text = text.strip_suffix(" (deleted)").unwrap_or(text);
    PathBuf::from(text.strip_suffix(".old").unwrap_or(text))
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
    fn finds_the_new_version_after_an_update() {
        for exe in [
            "/a/Chibi",
            "/a/Chibi.old",
            "/a/Chibi (deleted)",
            "/a/Chibi.old (deleted)",
        ] {
            assert_eq!(installed_path(Path::new(exe)), Path::new("/a/Chibi"));
        }
    }

    #[test]
    fn stop_all_closes_every_companion_and_forces_the_stubborn_ones() {
        let dir = std::env::temp_dir().join(format!("chibi_stop_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let polite = Mutex::new(mark_running(&dir, 51));
        let stubborn = Mutex::new(mark_running(&dir, 52));
        let stopped = stop_all(&dir, |pid, force| match (pid, force) {
            (51, false) => drop(polite.lock().unwrap().take()),
            (52, true) => drop(stubborn.lock().unwrap().take()),
            _ => {}
        });
        assert_eq!(stopped, Ok(()));
        assert!(running_companions(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn running_companions_lists_only_live_ones() {
        let dir = std::env::temp_dir().join(format!("chibi_locks_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".chibi-companion.7.lock"), "").unwrap();
        std::fs::write(dir.join("settings.json"), "{}").unwrap();
        assert!(running_companions(&dir).is_empty());
        assert!(!dir.join(".chibi-companion.7.lock").exists());

        let first = mark_running(&dir, 41).unwrap();
        let second = mark_running(&dir, 42).unwrap();
        let mut pids = running_companions(&dir);
        pids.sort_unstable();
        assert_eq!(pids, [41, 42]);
        drop(first);
        assert_eq!(running_companions(&dir), [42]);
        drop(second);
        assert!(running_companions(&dir).is_empty());
        assert!(dir.join("settings.json").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
