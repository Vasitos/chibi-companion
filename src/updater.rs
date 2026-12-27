//! Checks GitHub Releases for a newer version from a background thread that sleeps on a
//! `Condvar`, and decides who tells the user: the character or a desktop notification.

pub mod install;

use std::process::Command;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde::Deserialize;

use crate::character::resolve_characters_dir;
use crate::config::Settings;
use crate::extensions;
use crate::http_client;
use crate::i18n::{tr, trf};
use crate::process::{self, spawn_reaped};
use install::{Asset, InstallState, Package, SelfUpdater};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const LATEST_URL: &str = "https://api.github.com/repos/Vasitos/chibi-companion/releases/latest";
pub const RELEASES_PAGE: &str = "https://github.com/Vasitos/chibi-companion/releases/";
const STARTUP_DELAY: Duration = Duration::from_secs(8);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateInfo {
    pub tag: String,
    pub title: String,
    pub notes: String,
    pub html_url: String,
    /// What to download to update in place, when this system is supported.
    pub package: Option<Box<Package>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum UpdateStatus {
    #[default]
    Unknown,
    Checking,
    UpToDate,
    Available(UpdateInfo),
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UpdateConfig {
    pub enabled: bool,
    pub every_hours: u32,
}

/// Only builds published by GitHub Actions replace themselves without a click, so a local
/// build is never overwritten while someone is testing it.
pub const PUBLISHED_BUILD: bool = option_env!("GITHUB_ACTIONS").is_some();

/// What to install without asking, if the user allows it.
pub fn auto_package(settings: &Settings, info: &UpdateInfo) -> Option<Package> {
    let allowed = settings.auto_check_updates
        && settings.auto_install_updates
        && settings.dismissed_update_version != info.tag;
    info.package.as_deref().filter(|_| allowed).cloned()
}

/// Update monitor of the desktop pet. It has no window to show progress in, so it leaves
/// the installation to Chibi Studio while that is open.
pub fn monitor_for_companion(settings: &Settings) -> UpdateMonitor {
    let installer = SelfUpdater::default();
    let tried = std::cell::RefCell::new(String::new());
    UpdateMonitor::start(settings.into(), move |status, _| {
        if *status == UpdateStatus::Checking {
            return;
        }
        if !process::is_studio_running() {
            update_characters();
        }
        let UpdateStatus::Available(info) = status else {
            return;
        };
        let failed = matches!(installer.state(), InstallState::Error(_));
        if !PUBLISHED_BUILD || (*tried.borrow() == info.tag && !failed) || process::is_studio_running() {
            return;
        }
        if let Some(package) = auto_package(&Settings::load(), info) {
            tried.replace(info.tag.clone());
            installer.start_for_later(package, || {});
        }
    })
}

fn update_characters() {
    let settings = Settings::load();
    if !extensions::may_auto_update(&settings) {
        return;
    }
    let Ok(catalog) = extensions::load_catalog(extensions::OFFICIAL_CATALOG_URL) else {
        return;
    };
    let dir = resolve_characters_dir();
    if !extensions::auto_update(&catalog, &dir, &settings.held_characters).is_empty() {
        // Saving makes the pet look at its files again.
        let _ = Settings::update(|_| {});
    }
}

impl From<&Settings> for UpdateConfig {
    fn from(s: &Settings) -> Self {
        Self {
            enabled: s.auto_check_updates,
            every_hours: s.update_check_hours.clamp(1, 168),
        }
    }
}

/// `(major, minor, patch, is_final)`: a pre-release sorts before its final version.
/// shortcut: two pre-releases of one version compare as equal; GitHub's `latest`
/// endpoint never returns pre-releases.
fn parse_version(text: &str) -> Option<(u64, u64, u64, bool)> {
    let text = text.trim();
    let text = text.strip_prefix(['v', 'V']).unwrap_or(text);
    let text = text.split('+').next()?;
    let (core, pre) = match text.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (text, None),
    };
    let mut parts = core.split('.').map(|p| {
        let digits = !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
        digits.then(|| p.parse().ok()).flatten()
    });
    let version = (
        parts.next()??,
        parts.next()??,
        parts.next()??,
        pre.is_none(),
    );
    (parts.next().is_none() && pre != Some("")).then_some(version)
}

pub fn is_newer_version(current: &str, latest_tag: &str) -> bool {
    match (parse_version(current), parse_version(latest_tag)) {
        (Some(current), Some(latest)) => latest > current,
        _ => false,
    }
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<Asset>,
}

/// `None` when the answer is unusable; the link must point to this project's releases.
fn read_release(json: &str, current: &str) -> Option<UpdateStatus> {
    let release: Release = serde_json::from_str(json).ok()?;
    parse_version(&release.tag_name)?;
    if !is_newer_version(current, &release.tag_name) {
        return Some(UpdateStatus::UpToDate);
    }
    if !release.html_url.starts_with(RELEASES_PAGE) {
        return None;
    }
    Some(UpdateStatus::Available(UpdateInfo {
        title: release.name.unwrap_or_default(),
        notes: release.body.unwrap_or_default(),
        tag: release.tag_name,
        html_url: release.html_url,
        package: install::select_package(&release.assets).map(Box::new),
    }))
}

fn fetch_latest() -> Option<UpdateStatus> {
    let agent = format!("ChibiCompanion/{CURRENT_VERSION}");
    let json = http_client::get_text_as(
        LATEST_URL,
        &agent,
        "application/vnd.github+json",
        512 * 1024,
        10_000,
    )?;
    read_release(&json, CURRENT_VERSION)
}

struct State {
    config: UpdateConfig,
    stopped: bool,
    check_now: bool,
    status: UpdateStatus,
    /// Release already reported during this run.
    announced: String,
    pending: Option<UpdateInfo>,
}

type Shared = Arc<(Mutex<State>, Condvar)>;

fn lock(shared: &Shared) -> MutexGuard<'_, State> {
    shared.0.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct UpdateMonitor {
    shared: Shared,
    handle: Option<JoinHandle<()>>,
}

impl UpdateMonitor {
    /// `on_change` runs on the worker thread after every status change; its second
    /// argument is set only the first time a given release is seen.
    pub fn start(
        config: UpdateConfig,
        on_change: impl Fn(&UpdateStatus, Option<&UpdateInfo>) + Send + 'static,
    ) -> Self {
        Self::start_with(config, STARTUP_DELAY, fetch_latest, on_change)
    }

    fn start_with(
        config: UpdateConfig,
        delay: Duration,
        fetch: impl Fn() -> Option<UpdateStatus> + Send + 'static,
        on_change: impl Fn(&UpdateStatus, Option<&UpdateInfo>) + Send + 'static,
    ) -> Self {
        let shared: Shared = Arc::new((
            Mutex::new(State {
                config,
                stopped: false,
                check_now: false,
                status: UpdateStatus::Unknown,
                announced: String::new(),
                pending: None,
            }),
            Condvar::new(),
        ));
        let bg = Arc::clone(&shared);
        let handle = thread::Builder::new()
            .name("update-monitor".to_string())
            .spawn(move || run(&bg, delay, fetch, on_change))
            .ok();
        Self { shared, handle }
    }

    pub fn status(&self) -> UpdateStatus {
        lock(&self.shared).status.clone()
    }

    /// Newly found release, returned once. Leave it pending while the user is busy.
    pub fn take_announcement(&self) -> Option<UpdateInfo> {
        lock(&self.shared).pending.take()
    }

    pub fn check_now(&self) {
        lock(&self.shared).check_now = true;
        self.shared.1.notify_all();
    }

    pub fn set_config(&self, config: UpdateConfig) {
        lock(&self.shared).config = config;
        self.shared.1.notify_all();
    }

    /// Does not wait for a request in progress, so closing the app is never delayed.
    pub fn stop(&mut self) {
        lock(&self.shared).stopped = true;
        self.shared.1.notify_all();
        self.handle = None;
    }
}

impl Drop for UpdateMonitor {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run(
    shared: &Shared,
    first_delay: Duration,
    fetch: impl Fn() -> Option<UpdateStatus>,
    on_change: impl Fn(&UpdateStatus, Option<&UpdateInfo>),
) {
    let mut last_check: Option<std::time::Instant> = None;
    let started = std::time::Instant::now();
    loop {
        let mut state = lock(shared);
        // Sleep until a check is due, re-evaluating whenever the settings change.
        loop {
            if state.stopped {
                return;
            }
            if state.check_now {
                break;
            }
            let wait = state.config.enabled.then(|| match last_check {
                None => first_delay.saturating_sub(started.elapsed()),
                Some(t) => Duration::from_secs(u64::from(state.config.every_hours) * 3600)
                    .saturating_sub(t.elapsed()),
            });
            state = match wait {
                Some(Duration::ZERO) => break,
                Some(wait) => match shared.1.wait_timeout(state, wait) {
                    Ok((guard, _)) => guard,
                    Err(e) => e.into_inner().0,
                },
                None => shared.1.wait(state).unwrap_or_else(|e| e.into_inner()),
            };
        }
        state.check_now = false;
        state.status = UpdateStatus::Checking;
        drop(state);
        on_change(&UpdateStatus::Checking, None);

        let status = fetch().unwrap_or(UpdateStatus::Failed);
        last_check = Some(std::time::Instant::now());

        let mut state = lock(shared);
        if state.stopped {
            return;
        }
        state.status = status.clone();
        let mut fresh = None;
        if let UpdateStatus::Available(info) = &status {
            if state.announced != info.tag {
                state.announced = info.tag.clone();
                state.pending = Some(info.clone());
                fresh = Some(info);
            }
        }
        drop(state);
        on_change(&status, fresh);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Announcer {
    Chibi,
    Desktop,
    Nobody,
}

/// The character speaks for itself while it is on screen; otherwise the desktop does.
pub fn choose_announcer(tag: &str, dismissed: &str, companion_running: bool) -> Announcer {
    if tag == dismissed {
        Announcer::Nobody
    } else if companion_running {
        Announcer::Chibi
    } else {
        Announcer::Desktop
    }
}

/// Desktop notification backend, one per OS.
pub trait OsNotifier {
    fn command(&self, title: &str, body: &str) -> Command;
}

struct NativeNotifier;

#[cfg(target_os = "linux")]
impl OsNotifier for NativeNotifier {
    fn command(&self, title: &str, body: &str) -> Command {
        let mut cmd = Command::new("notify-send");
        cmd.args(["--app-name=Chibi Studio", "--", title, body]);
        cmd
    }
}

#[cfg(target_os = "macos")]
impl OsNotifier for NativeNotifier {
    fn command(&self, title: &str, body: &str) -> Command {
        // Texts travel as arguments, never as part of the script.
        let mut cmd = Command::new("osascript");
        cmd.args([
            "-e",
            "on run argv",
            "-e",
            "display notification (item 2 of argv) with title (item 1 of argv)",
            "-e",
            "end run",
            title,
            body,
        ]);
        cmd
    }
}

#[cfg(target_os = "windows")]
impl OsNotifier for NativeNotifier {
    fn command(&self, title: &str, body: &str) -> Command {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // Texts travel as environment variables, never as part of the script.
        const SCRIPT: &str = "\
$null = [Windows.UI.Notifications.ToastNotificationManager,Windows.UI.Notifications,ContentType=WindowsRuntime]; \
$x = [Windows.UI.Notifications.ToastNotificationManager]::GetTemplateContent([Windows.UI.Notifications.ToastTemplateType]::ToastText02); \
$t = $x.GetElementsByTagName('text'); \
$null = $t.Item(0).AppendChild($x.CreateTextNode($env:CHIBI_TITLE)); \
$null = $t.Item(1).AppendChild($x.CreateTextNode($env:CHIBI_BODY)); \
$id = '{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\WindowsPowerShell\\v1.0\\powershell.exe'; \
[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier($id).Show([Windows.UI.Notifications.ToastNotification]::new($x))";
        let mut cmd = Command::new("powershell.exe");
        cmd.args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
            .env("CHIBI_TITLE", title)
            .env("CHIBI_BODY", body)
            .creation_flags(CREATE_NO_WINDOW);
        cmd
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
impl OsNotifier for NativeNotifier {
    fn command(&self, title: &str, body: &str) -> Command {
        let mut cmd = Command::new("notify-send");
        cmd.args(["--", title, body]);
        cmd
    }
}

/// Best effort: a missing notification service is not an error worth reporting.
pub fn notify_os_update(title: &str, body: &str) {
    let _ = spawn_reaped(NativeNotifier.command(title, body));
}

/// Opens a release page in the default browser.
pub fn open_release_page(url: &str) -> Result<(), String> {
    if !url.starts_with(RELEASES_PAGE) {
        return Err(tr("Enlace de descarga no válido").to_string());
    }
    let (program, args): (&str, &[&str]) = if cfg!(target_os = "windows") {
        ("rundll32.exe", &["url.dll,FileProtocolHandler", url])
    } else if cfg!(target_os = "macos") {
        ("open", &[url])
    } else {
        ("xdg-open", &[url])
    };
    let mut cmd = Command::new(program);
    cmd.args(args);
    spawn_reaped(cmd).map_err(|e| trf("No se pudo abrir el navegador: {0}", &[&e]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Instant;

    fn info(tag: &str) -> UpdateInfo {
        UpdateInfo {
            tag: tag.into(),
            title: String::new(),
            notes: String::new(),
            html_url: format!("{RELEASES_PAGE}tag/{tag}"),
            package: None,
        }
    }

    const ON: UpdateConfig = UpdateConfig {
        enabled: true,
        every_hours: 6,
    };

    #[test]
    fn installs_by_itself_only_when_allowed() {
        let asset = install::Asset {
            name: "a".into(),
            browser_download_url: String::new(),
            size: 1,
        };
        let package = Package {
            archive: asset.clone(),
            sums: asset,
        };
        let ready = UpdateInfo {
            package: Some(Box::new(package.clone())),
            ..info("v9.0.0")
        };
        let on = Settings::default();
        assert_eq!(auto_package(&on, &ready), Some(package));
        assert_eq!(auto_package(&on, &info("v9.0.0")), None);
        for change in [
            (|s| s.auto_install_updates = false) as fn(&mut Settings),
            |s| s.auto_check_updates = false,
            |s| s.dismissed_update_version = "v9.0.0".into(),
        ] {
            let mut off = Settings::default();
            change(&mut off);
            assert_eq!(auto_package(&off, &ready), None);
        }
    }

    #[test]
    fn compares_semver_tags() {
        for newer in ["v3.6.1", "v3.7.0", "v4.0.0", "3.10.0", "v3.6.1-beta.1"] {
            assert!(is_newer_version("3.6.0", newer), "{newer}");
        }
        for not_newer in ["v3.6.0", "3.6.0+build", "v3.5.9", "v3.6.0-rc.1"] {
            assert!(!is_newer_version("3.6.0", not_newer), "{not_newer}");
        }
        for invalid in [
            "", "latest", "v3", "v4.0", "v4.0.0.0", "v4.x.0", "v+4.0.0", "v4.0.0-",
        ] {
            assert!(!is_newer_version("3.6.0", invalid), "{invalid}");
        }
        assert!(is_newer_version("3.6.0-rc.1", "v3.6.0"));
    }

    #[test]
    fn reads_github_answers_and_rejects_foreign_links() {
        let json = |tag: &str, url: &str| {
            format!(r#"{{"tag_name":"{tag}","html_url":"{url}","name":null,"body":"Notas"}}"#)
        };
        let ours = format!("{RELEASES_PAGE}tag/v3.7.0");
        match read_release(&json("v3.7.0", &ours), "3.6.0") {
            Some(UpdateStatus::Available(i)) => {
                assert_eq!((i.tag, i.notes), ("v3.7.0".into(), "Notas".into()))
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            read_release(&json("v3.6.0", &ours), "3.6.0"),
            Some(UpdateStatus::UpToDate)
        );
        assert_eq!(
            read_release(&json("v9.0.0", "https://evil.test/"), "3.6.0"),
            None
        );
        assert_eq!(read_release("rate limited", "3.6.0"), None);
        assert!(open_release_page("file:///etc/passwd").is_err());
    }

    #[test]
    fn announces_each_release_once() {
        let (tx, rx) = mpsc::channel();
        let monitor = UpdateMonitor::start_with(
            ON,
            Duration::ZERO,
            || Some(UpdateStatus::Available(info("v9.0.0"))),
            move |status, fresh| {
                if *status != UpdateStatus::Checking {
                    let _ = tx.send(fresh.is_some());
                }
            },
        );
        let wait = Duration::from_secs(5);
        assert_eq!(rx.recv_timeout(wait), Ok(true));
        assert_eq!(monitor.take_announcement(), Some(info("v9.0.0")));
        monitor.check_now();
        assert_eq!(rx.recv_timeout(wait), Ok(false));
        assert_eq!(monitor.take_announcement(), None);
        assert_eq!(monitor.status(), UpdateStatus::Available(info("v9.0.0")));
    }

    #[test]
    fn disabled_monitor_only_checks_on_request() {
        let (tx, rx) = mpsc::channel();
        let config = UpdateConfig {
            enabled: false,
            ..ON
        };
        let monitor = UpdateMonitor::start_with(
            config,
            Duration::ZERO,
            move || {
                let _ = tx.send(());
                None
            },
            |_, _| {},
        );
        assert!(rx.recv_timeout(Duration::from_millis(80)).is_err());
        monitor.check_now();
        assert!(rx.recv_timeout(Duration::from_secs(5)).is_ok());
    }

    #[test]
    fn stop_wakes_sleeping_monitor_immediately() {
        let mut monitor =
            UpdateMonitor::start_with(ON, Duration::from_secs(3600), || None, |_, _| {});
        thread::sleep(Duration::from_millis(30));
        let worker = monitor.handle.take().unwrap();
        let start = Instant::now();
        monitor.stop();
        worker.join().unwrap();
        assert!(start.elapsed() < Duration::from_millis(200));
    }

    #[test]
    fn routes_to_chibi_or_desktop() {
        assert_eq!(choose_announcer("v4.0.0", "", true), Announcer::Chibi);
        assert_eq!(
            choose_announcer("v4.0.0", "v3.9.0", false),
            Announcer::Desktop
        );
        assert_eq!(
            choose_announcer("v4.0.0", "v4.0.0", false),
            Announcer::Nobody
        );
        assert_eq!(
            choose_announcer("v4.0.0", "v4.0.0", true),
            Announcer::Nobody
        );
    }
}
