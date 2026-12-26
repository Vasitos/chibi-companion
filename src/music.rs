//! Smart non-blocking cross-platform activity & media context detector in pure Rust.
//! Distinguishes:
//!  1. `ActivityKind::Watching` — Series, anime, movies, YouTube videos, Twitch, or WhatsApp statuses/videos -> Popcorn mode!
//!  2. `ActivityKind::Music`    — Dedicated music players (ytm-rs, Spotify, Apple Music, etc.) or browser music sites -> Silent headphones mode!
//!  3. `ActivityKind::Chatting` — WhatsApp, Discord, Telegram, Slack, Teams -> Clumsy cute peeking!
//!  4. `ActivityKind::Studying` — Coding IDEs, Office/PDF/Notes, or browser study/work tabs -> Study/Curiosity mode!

use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[cfg(target_os = "windows")]
use windows::core::PWSTR;
#[cfg(target_os = "windows")]
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
#[cfg(target_os = "windows")]
use windows::Win32::Foundation::CloseHandle;
#[cfg(target_os = "windows")]
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
#[cfg(target_os = "windows")]
use windows::Win32::Media::Audio::{
    eRender, IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
};
#[cfg(target_os = "windows")]
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
};
#[cfg(target_os = "windows")]
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
#[cfg(target_os = "windows")]
use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN};
#[cfg(target_os = "windows")]
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActivityKind {
    #[default]
    None,
    Music,
    Watching,
    Chatting,
    Studying,
    Gaming,
}

#[derive(Debug, Clone, Default)]
pub struct ActivityStatus {
    pub kind: ActivityKind,
    pub is_playing: bool,
    pub peak: f32,
    pub source: String,
    pub title: String,
    pub foreground_app: String,
    pub foreground_title: String,
    pub sessions_found: u32,
}

#[derive(Debug, Clone, Default)]
pub struct MediaSessionSnapshot {
    pub source: String,
    pub title: String,
    pub artist: String,
    pub album: String,
}

const DEDICATED_MUSIC_APPS: &[&str] = &[
    "ytm-rs",
    "spotify",
    "applemusic",
    "itunes",
    "tidal",
    "deezer",
    "youtubemusic",
    "youtube-music",
    "youtube music",
    "pear-desktop",
    "pear",
    "amazon music",
    "soundcloud",
    "foobar2000",
    "aimp",
    "winamp",
    "musicbee",
    "music.ui",
    "clementine",
    "strawberry",
    "qobuz",
];

const BROWSER_IDENTIFIERS: &[&str] = &[
    "chrome", "msedge", "edge", "firefox", "brave", "opera", "vivaldi", "arc", "zen",
];

const DEDICATED_VIDEO_OR_CHAT_APPS: &[&str] = &[
    "whatsapp",
    "vlc",
    "mpv",
    "mpc-hc",
    "mpc-be",
    "potplayer",
    "netflix",
    "disney",
    "primevideo",
    "stremio",
    "plex",
    "crunchyroll",
    "kodi",
    "telegram",
    "tiktok",
    "disneyplus",
    "movies",
    "video.ui",
];

const BROWSER_MUSIC_KEYWORDS: &[&str] = &[
    "youtube music",
    "music.youtube",
    "spotify",
    "soundcloud",
    "deezer",
    "tidal",
    "apple music",
    "bandcamp",
    "mixcloud",
    "pandora",
    "amazon music",
    "last.fm",
    "lo-fi",
    "lofi",
    "radio edit",
    "official audio",
    "official music",
    "full album",
    "playlist",
    "soundtrack",
    " ost",
];

const WATCHING_TITLE_KEYWORDS: &[&str] = &[
    "netflix",
    "crunchyroll",
    "disney+",
    "disney plus",
    "prime video",
    "hbo max",
    "animeflv",
    "jkanime",
    "tioanime",
    "monoschinos",
    "cuevana",
    "pelisplus",
    "stremio",
    "plex",
    "twitch",
    "kick.com",
    "pluto tv",
    "ver capitulo",
    "episodio",
    "temporada",
    "tiktok",
];

const GAME_PROCESSES: &[&str] = &[
    "valorant-win64-shipping.exe",
    "valorant.exe",
    "league of legends.exe",
    "leagueclientux.exe",
    "minecraft.windows.exe",
    "robloxplayerbeta.exe",
    "fortniteclient-win64-shipping.exe",
    "genshinimpact.exe",
    "starrail.exe",
    "zenlesszonezero.exe",
    "cs2.exe",
    "csgo.exe",
    "dota2.exe",
    "eldenring.exe",
    "cyberpunk2077.exe",
    "gta5.exe",
    "fivem.exe",
    "overwatch.exe",
    "r5apex.exe",
    "rocketleague.exe",
    "terraria.exe",
    "stardew valley.exe",
    "hollow_knight.exe",
    "celeste.exe",
    "osu!.exe",
    "brawlhalla.exe",
    "among us.exe",
    "balatro.exe",
    "hades.exe",
    "hades2.exe",
    "helldivers2.exe",
    "palworld-win64-shipping.exe",
    "lethal company.exe",
    "repo.exe",
    "retroarch.exe",
    "dolphin.exe",
    "pcsx2-qt.exe",
    "rpcs3.exe",
    "ryujinx.exe",
    "yuzu.exe",
    "cemu.exe",
    "ppssppwindows64.exe",
    "minecraft",
    "terraria",
    "stardewvalley",
    "retroarch",
    "osu!",
];

const GAME_TITLE_KEYWORDS: &[&str] = &[
    "minecraft",
    "valorant",
    "league of legends",
    "fortnite",
    "genshin impact",
    "honkai: star rail",
    "zenless zone zero",
    "counter-strike 2",
    "dota 2",
    "elden ring",
    "cyberpunk 2077",
    "grand theft auto",
    "rocket league",
    "stardew valley",
    "hollow knight",
    "terraria",
    "roblox",
    "balatro",
    "palworld",
    "apex legends",
    "overwatch 2",
    "brawlhalla",
    "among us",
    "osu!",
];

const CHAT_PROCESSES: &[&str] = &[
    "whatsapp.exe",
    "whatsapp.root.exe",
    "discord.exe",
    "telegram.exe",
    "slack.exe",
    "ms-teams.exe",
    "teams.exe",
    "messenger.exe",
    "signal.exe",
    "viber.exe",
    "skype.exe",
];

const CHAT_TITLE_KEYWORDS: &[&str] = &[
    "whatsapp",
    "discord",
    "telegram",
    "messenger",
    "microsoft teams",
    "slack",
    "instagram • chats",
    "direct •",
    "mensajes",
];

const STUDY_WORK_PROCESSES: &[&str] = &[
    "code.exe",
    "cursor.exe",
    "windsurf.exe",
    "antigravity.exe",
    "devenv.exe",
    "idea64.exe",
    "pycharm64.exe",
    "clion64.exe",
    "rustrover64.exe",
    "webstorm64.exe",
    "goland64.exe",
    "rider64.exe",
    "studio64.exe",
    "sublime_text.exe",
    "notepad++.exe",
    "zed.exe",
    "windowsterminal.exe",
    "wt.exe",
    "powershell.exe",
    "pwsh.exe",
    "cmd.exe",
    "githubdesktop.exe",
    "winword.exe",
    "excel.exe",
    "powerpnt.exe",
    "onenote.exe",
    "obsidian.exe",
    "notion.exe",
    "anki.exe",
    "acrobat.exe",
    "acrord32.exe",
    "foxitpdfreader.exe",
    "sumatrapdf.exe",
    "soffice.bin",
    "figma.exe",
    "blender.exe",
    "matlab.exe",
    "rstudio.exe",
];

const STUDY_TITLE_KEYWORDS: &[&str] = &[
    "google docs",
    "documentos de google",
    "google sheets",
    "hojas de cálculo",
    "google slides",
    "presentaciones de google",
    "notion",
    "overleaf",
    "wikipedia",
    "github",
    "stack overflow",
    "stackoverflow",
    "coursera",
    "udemy",
    "edx",
    "khan academy",
    "duolingo",
    "moodle",
    "classroom",
    "canvas",
    "blackboard",
    "chatgpt",
    "claude",
    "gemini",
    "deepseek",
    ".pdf",
    "trello",
    "jira",
    "linear",
    "figma",
    "canva",
    "miro",
    "colab",
    "kaggle",
    "docs.rs",
    "rust-lang",
    "apuntes",
    "estudio",
    "tarea",
    "curso",
    "visual studio",
];

pub struct WindowsActivityDetector {
    status: Arc<Mutex<ActivityStatus>>,
    wake: Arc<(Mutex<bool>, Condvar)>,
    handle: Option<JoinHandle<()>>,
}

impl WindowsActivityDetector {
    pub fn start(poll_interval: Duration, stop_grace: Duration) -> Self {
        let status = Arc::new(Mutex::new(ActivityStatus::default()));
        let wake = Arc::new((Mutex::new(false), Condvar::new()));

        let status_bg = Arc::clone(&status);
        let wake_bg = Arc::clone(&wake);

        let handle = thread::Builder::new()
            .name("activity-detector".to_string())
            .spawn(move || {
                #[cfg(target_os = "windows")]
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                }

                let mut last_media_kind: ActivityKind = ActivityKind::None;
                let mut last_media_ts: Option<Instant> = None;

                while !wake_bg.0.lock().map(|g| *g).unwrap_or(true) {
                    let (playing_sessions, sessions_found) = probe_media_sessions();
                    let peak = probe_audio_peak();
                    let (fg_app, fg_title) = probe_foreground_window();
                    let d3d_fullscreen = probe_d3d_fullscreen();

                    let (raw_kind, source, title) = classify_activity_full(
                        &playing_sessions,
                        peak,
                        &fg_app,
                        &fg_title,
                        d3d_fullscreen,
                    );

                    let now = Instant::now();
                    let effective_kind = match raw_kind {
                        ActivityKind::Music | ActivityKind::Watching => {
                            last_media_kind = raw_kind;
                            last_media_ts = Some(now);
                            raw_kind
                        }
                        other => {
                            if let Some(prev) = last_media_ts {
                                if now.duration_since(prev) < stop_grace
                                    && matches!(
                                        last_media_kind,
                                        ActivityKind::Music | ActivityKind::Watching
                                    )
                                {
                                    last_media_kind
                                } else {
                                    other
                                }
                            } else {
                                other
                            }
                        }
                    };

                    let is_music = effective_kind == ActivityKind::Music;
                    let next = ActivityStatus {
                        kind: effective_kind,
                        is_playing: is_music,
                        peak: if is_music {
                            if peak > 0.01 {
                                peak
                            } else {
                                0.55
                            }
                        } else {
                            peak
                        },
                        source,
                        title,
                        foreground_app: fg_app,
                        foreground_title: fg_title,
                        sessions_found,
                    };

                    if let Ok(mut guard) = status_bg.lock() {
                        *guard = next;
                    }

                    let (lock, cvar) = &*wake_bg;
                    let Ok(guard) = lock.lock() else {
                        break;
                    };
                    let Ok((stopped_guard, _)) =
                        cvar.wait_timeout_while(guard, poll_interval, |stopped| !*stopped)
                    else {
                        break;
                    };
                    if *stopped_guard {
                        break;
                    }
                }

                #[cfg(target_os = "windows")]
                unsafe {
                    CoUninitialize();
                }
            })
            .ok();

        Self {
            status,
            wake,
            handle,
        }
    }

    pub fn get_status(&self) -> ActivityStatus {
        self.status
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn stop(&mut self) {
        let (lock, cvar) = &*self.wake;
        if let Ok(mut stopped) = lock.lock() {
            *stopped = true;
        }
        cvar.notify_all();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for WindowsActivityDetector {
    fn drop(&mut self) {
        self.stop();
    }
}

#[allow(dead_code)]
pub fn classify_activity(
    playing_sessions: &[MediaSessionSnapshot],
    peak: f32,
    fg_app: &str,
    fg_title: &str,
) -> (ActivityKind, String, String) {
    classify_activity_full(playing_sessions, peak, fg_app, fg_title, false)
}

pub fn classify_activity_full(
    playing_sessions: &[MediaSessionSnapshot],
    peak: f32,
    fg_app: &str,
    fg_title: &str,
    d3d_fullscreen: bool,
) -> (ActivityKind, String, String) {
    let fg_app_l = fg_app.to_lowercase();
    let fg_title_l = fg_title.to_lowercase();

    // 0. Gaming detection (100% passive, anti-cheat safe):
    //    Known game executables, D3D fullscreen games, or non-browser game titles.
    let is_browser_fg = BROWSER_IDENTIFIERS.iter().any(|k| fg_app_l.contains(k));
    let is_game_proc = GAME_PROCESSES.iter().any(|p| fg_app_l == *p)
        || fg_app_l.ends_with("-win64-shipping.exe");
    let is_game_title = !is_browser_fg && GAME_TITLE_KEYWORDS.iter().any(|k| fg_title_l.contains(k));
    let is_d3d_game = d3d_fullscreen && !is_browser_fg && !DEDICATED_VIDEO_OR_CHAT_APPS.iter().any(|k| fg_app_l.contains(k));

    if is_game_proc || is_game_title || is_d3d_game {
        return (ActivityKind::Gaming, fg_app.to_string(), fg_title.to_string());
    }

    let is_whatsapp_fg = fg_app_l.contains("whatsapp") || fg_title_l.contains("whatsapp");
    let is_dedicated_music_fg = DEDICATED_MUSIC_APPS.iter().any(|k| fg_app_l.contains(k));

    // 1. Inspect active GSMTC media sessions FIRST (fixes Spotify + WhatsApp chat,
    //    Spotify Web in Chrome/Edge, Spotify PWA, and background browser video tabs!).
    let mut dedicated_music_candidate: Option<(String, String)> = None;
    let mut dedicated_video_candidate: Option<(String, String)> = None;
    let mut browser_music_candidate: Option<(String, String)> = None;
    let mut browser_video_candidate: Option<(String, String)> = None;

    for s in playing_sessions {
        let src_l = s.source.to_lowercase();
        let title_l = s.title.to_lowercase();
        let artist_l = s.artist.to_lowercase();
        let album_l = s.album.to_lowercase();

        // Dedicated music apps (Spotify Desktop/Store, ytm-rs, Apple Music, Tidal, etc.) -> ALWAYS Music
        if DEDICATED_MUSIC_APPS.iter().any(|k| src_l.contains(k)) {
            dedicated_music_candidate = Some((s.source.clone(), s.title.clone()));
            continue;
        }

        // Dedicated video/chat apps (WhatsApp, Netflix, VLC, Crunchyroll, etc.) -> ALWAYS Watching
        if DEDICATED_VIDEO_OR_CHAT_APPS.iter().any(|k| src_l.contains(k)) {
            dedicated_video_candidate = Some((s.source.clone(), s.title.clone()));
            continue;
        }

        // Browsers (Chrome, Edge, Firefox, Brave, Opera, Spotify PWA):
        // Distinguish music streaming (Spotify Web, YouTube Music, SoundCloud, Apple Music Web,
        // tracks with AlbumTitle or Spotify's "Track • Artist" tab title) from series/video tabs.
        if BROWSER_IDENTIFIERS.iter().any(|k| src_l.contains(k)) {
            let meta_combined = format!("{title_l} {artist_l} {album_l}");
            let fg_for_browser = if is_browser_fg { &fg_title_l } else { "" };

            let looks_like_whatsapp =
                meta_combined.contains("whatsapp") || fg_for_browser.contains("whatsapp");
            let meta_looks_like_series =
                WATCHING_TITLE_KEYWORDS.iter().any(|k| meta_combined.contains(k));
            let fg_looks_like_series = !fg_for_browser.is_empty()
                && WATCHING_TITLE_KEYWORDS.iter().any(|k| fg_for_browser.contains(k));
            let has_music_keyword = BROWSER_MUSIC_KEYWORDS
                .iter()
                .any(|k| meta_combined.contains(k) || fg_for_browser.contains(k));
            // Spotify Web / Apple Music Web / Tidal Web always set AlbumTitle in MediaSession API
            // (and Spotify Web sets tab title to "Track • Artist" when playing, dropping the word "Spotify"!)
            let has_album_metadata = !album_l.trim().is_empty() && !artist_l.trim().is_empty();
            let spotify_web_bullet_tab =
                !fg_for_browser.is_empty() && (fg_title.contains(" • ") || fg_title.contains(" · "))
                    && !artist_l.trim().is_empty();

            let looks_like_music = !looks_like_whatsapp
                && !meta_looks_like_series
                && (has_music_keyword
                    || has_album_metadata
                    || (spotify_web_bullet_tab && !fg_looks_like_series));

            if looks_like_music {
                browser_music_candidate = Some((s.source.clone(), s.title.clone()));
            } else {
                browser_video_candidate = Some((s.source.clone(), s.title.clone()));
            }
            continue;
        }

        // Unknown media app: if video keywords in title -> Watching, else Music
        if WATCHING_TITLE_KEYWORDS.iter().any(|k| title_l.contains(k)) {
            dedicated_video_candidate = Some((s.source.clone(), s.title.clone()));
        } else {
            dedicated_music_candidate = Some((s.source.clone(), s.title.clone()));
        }
    }

    // Priority resolution:
    // A. Dedicated video player actively playing -> Watching (Popcorn)
    if let Some((src, title)) = dedicated_video_candidate {
        return (ActivityKind::Watching, src, title);
    }

    // B. Dedicated music player (Spotify, Apple Music, ytm-rs, etc.) actively playing -> Music!
    //    Only yield to Watching if the user has a browser IN FOREGROUND actively playing a series/video.
    if let Some((src, title)) = dedicated_music_candidate {
        let fg_browser_watching = is_browser_fg
            && browser_video_candidate.is_some()
            && (WATCHING_TITLE_KEYWORDS.iter().any(|k| fg_title_l.contains(k))
                || fg_title_l.contains("youtube")
                || is_whatsapp_fg);
        if fg_browser_watching {
            if let Some((vsrc, vtitle)) = browser_video_candidate {
                return (ActivityKind::Watching, vsrc, vtitle);
            }
        }
        return (ActivityKind::Music, src, title);
    }

    // C. Browser music session (Spotify Web, YouTube Music, etc.) -> Music!
    if let Some((src, title)) = browser_music_candidate {
        let fg_explicit_watching = is_browser_fg
            && (WATCHING_TITLE_KEYWORDS.iter().any(|k| fg_title_l.contains(k)) || is_whatsapp_fg)
            && browser_video_candidate.is_some();
        if !fg_explicit_watching {
            return (ActivityKind::Music, src, title);
        }
    }

    // D. Browser video / series session -> Watching (Popcorn)
    if let Some((src, title)) = browser_video_candidate {
        return (ActivityKind::Watching, src, title);
    }

    // E. WhatsApp in foreground with active audio (when NO dedicated music player is playing!) -> Watching status
    if is_whatsapp_fg && peak > 0.004 {
        return (
            ActivityKind::Watching,
            fg_app.to_string(),
            fg_title.to_string(),
        );
    }

    // F. Streaming/series site open in foreground even if paused/buffering -> Popcorn!
    //    (Never trigger if a dedicated music app like Spotify is in the foreground!)
    if !is_dedicated_music_fg && WATCHING_TITLE_KEYWORDS.iter().any(|k| fg_title_l.contains(k)) {
        return (
            ActivityKind::Watching,
            fg_app.to_string(),
            fg_title.to_string(),
        );
    }

    // 4. Messaging / Chat apps (WhatsApp, Discord, Telegram, Messenger, Slack, Teams...) -> Clumsy cute peeking!
    let is_chat_proc = CHAT_PROCESSES.iter().any(|p| fg_app_l == *p) || fg_app_l.contains("whatsapp");
    let is_chat_title = CHAT_TITLE_KEYWORDS.iter().any(|k| fg_title_l.contains(k));
    if is_chat_proc || is_chat_title {
        return (
            ActivityKind::Chatting,
            fg_app.to_string(),
            fg_title.to_string(),
        );
    }

    // 5. Work / Study apps or browser study tabs -> Studying / Curious!
    let is_study_proc = STUDY_WORK_PROCESSES.iter().any(|p| fg_app_l == *p);
    let is_study_title = STUDY_TITLE_KEYWORDS.iter().any(|k| fg_title_l.contains(k));
    if is_study_proc || is_study_title {
        return (
            ActivityKind::Studying,
            fg_app.to_string(),
            fg_title.to_string(),
        );
    }

    (ActivityKind::None, String::new(), String::new())
}

#[cfg(target_os = "windows")]
fn probe_media_sessions() -> (Vec<MediaSessionSnapshot>, u32) {
    let mgr_op = match GlobalSystemMediaTransportControlsSessionManager::RequestAsync() {
        Ok(op) => op,
        Err(_) => return (Vec::new(), 0),
    };
    let manager = match mgr_op.get() {
        Ok(m) => m,
        Err(_) => return (Vec::new(), 0),
    };

    let mut out = Vec::new();
    let sessions = match manager.GetSessions() {
        Ok(s) => s,
        Err(_) => return (out, 0),
    };
    let count = sessions.Size().unwrap_or(0);

    for i in 0..count {
        if let Ok(session) = sessions.GetAt(i) {
            if let Some(snap) = read_playing_session(&session) {
                out.push(snap);
            }
        }
    }
    (out, count)
}

#[cfg(target_os = "windows")]
fn read_playing_session(
    session: &windows::Media::Control::GlobalSystemMediaTransportControlsSession,
) -> Option<MediaSessionSnapshot> {
    let info = session.GetPlaybackInfo().ok()?;
    let status = info.PlaybackStatus().ok()?;
    if status != GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing {
        return None;
    }
    let source = session
        .SourceAppUserModelId()
        .map(|s| s.to_string())
        .unwrap_or_default();
    let (title, artist, album) = session
        .TryGetMediaPropertiesAsync()
        .ok()
        .and_then(|op| op.get().ok())
        .map(|props| {
            let t = props.Title().map(|s| s.to_string()).unwrap_or_default();
            let a = props.Artist().map(|s| s.to_string()).unwrap_or_default();
            let al = props.AlbumTitle().map(|s| s.to_string()).unwrap_or_default();
            (t, a, al)
        })
        .unwrap_or_default();

    Some(MediaSessionSnapshot {
        source,
        title,
        artist,
        album,
    })
}

#[cfg(target_os = "windows")]
fn probe_foreground_window() -> (String, String) {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return (String::new(), String::new());
        }

        let mut title_buf = [0u16; 512];
        let tlen = GetWindowTextW(hwnd, &mut title_buf);
        let title = if tlen > 0 {
            String::from_utf16_lossy(&title_buf[..tlen as usize])
        } else {
            String::new()
        };

        let mut pid: u32 = 0;
        let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let mut proc_name = String::new();
        if pid != 0 {
            if let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                let mut path_buf = [0u16; 512];
                let mut size = path_buf.len() as u32;
                if QueryFullProcessImageNameW(
                    handle,
                    PROCESS_NAME_WIN32,
                    PWSTR(path_buf.as_mut_ptr()),
                    &mut size,
                )
                .is_ok()
                {
                    let full = String::from_utf16_lossy(&path_buf[..size as usize]);
                    if let Some(fname) = std::path::Path::new(&full).file_name() {
                        proc_name = fname.to_string_lossy().to_string();
                    }
                }
                let _ = CloseHandle(handle);
            }
        }

        (proc_name, title)
    }
}

#[cfg(target_os = "windows")]
fn probe_audio_peak() -> f32 {
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            match CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) {
                Ok(e) => e,
                Err(_) => return 0.0,
            };
        let collection = match enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) {
            Ok(c) => c,
            Err(_) => return 0.0,
        };
        let count = match collection.GetCount() {
            Ok(n) => n,
            Err(_) => return 0.0,
        };

        let mut max_peak: f32 = 0.0;
        for i in 0..count {
            if let Ok(device) = collection.Item(i) {
                if let Ok(meter) = device.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None) {
                    if let Ok(p) = meter.GetPeakValue() {
                        if p > max_peak {
                            max_peak = p;
                        }
                    }
                }
            }
        }
        max_peak
    }
}

#[cfg(target_os = "linux")]
fn probe_media_sessions() -> (Vec<MediaSessionSnapshot>, u32) {
    let out = match std::process::Command::new("playerctl")
        .args([
            "-a",
            "metadata",
            "--format",
            "{{status}}\t{{playerName}}\t{{title}}\t{{artist}}",
        ])
        .output()
    {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).to_string(),
        _ => return (Vec::new(), 0),
    };

    let mut sessions = Vec::new();
    let mut total = 0u32;
    for line in out.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() >= 2 {
            total += 1;
            if parts[0].eq_ignore_ascii_case("Playing") {
                sessions.push(MediaSessionSnapshot {
                    source: parts[1].to_string(),
                    title: parts.get(2).copied().unwrap_or_default().to_string(),
                    artist: parts.get(3).copied().unwrap_or_default().to_string(),
                    album: String::new(),
                });
            }
        }
    }
    (sessions, total)
}

#[cfg(target_os = "linux")]
fn probe_foreground_window() -> (String, String) {
    let title = std::process::Command::new("xdotool")
        .args(["getactivewindow", "getwindowname"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    let app = std::process::Command::new("xdotool")
        .args(["getactivewindow", "getwindowclassname"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    (app, title)
}

#[cfg(target_os = "linux")]
fn probe_audio_peak() -> f32 {
    0.0
}

#[cfg(target_os = "macos")]
fn probe_media_sessions() -> (Vec<MediaSessionSnapshot>, u32) {
    let mut sessions = Vec::new();
    for (app, script) in [
        (
            "Spotify",
            r#"if application "Spotify" is running then tell application "Spotify" to if player state is playing then return (name of current track) & "\t" & (artist of current track)"#,
        ),
        (
            "Music",
            r#"if application "Music" is running then tell application "Music" to if player state is playing then return (name of current track) & "\t" & (artist of current track)"#,
        ),
    ] {
        if let Ok(o) = std::process::Command::new("osascript")
            .args(["-e", script])
            .output()
        {
            if o.status.success() {
                let text = String::from_utf8_lossy(&o.stdout).trim().to_string();
                if !text.is_empty() {
                    let mut split = text.splitn(2, '\t');
                    sessions.push(MediaSessionSnapshot {
                        source: app.to_string(),
                        title: split.next().unwrap_or_default().to_string(),
                        artist: split.next().unwrap_or_default().to_string(),
                        album: String::new(),
                    });
                }
            }
        }
    }
    let count = sessions.len() as u32;
    (sessions, count)
}

#[cfg(target_os = "macos")]
fn probe_foreground_window() -> (String, String) {
    let script = r#"tell application "System Events"
        set frontApp to name of first application process whose frontmost is true
        return frontApp
    end tell"#;
    let app = std::process::Command::new("osascript")
        .args(["-e", script])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    (app.clone(), app)
}

#[cfg(target_os = "macos")]
fn probe_audio_peak() -> f32 {
    0.0
}

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
fn probe_media_sessions() -> (Vec<MediaSessionSnapshot>, u32) {
    (Vec::new(), 0)
}

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
fn probe_foreground_window() -> (String, String) {
    (String::new(), String::new())
}

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
fn probe_audio_peak() -> f32 {
    0.0
}

#[cfg(target_os = "windows")]
fn probe_d3d_fullscreen() -> bool {
    unsafe {
        SHQueryUserNotificationState()
            .map(|st| st == QUNS_RUNNING_D3D_FULL_SCREEN)
            .unwrap_or(false)
    }
}

#[cfg(not(target_os = "windows"))]
fn probe_d3d_fullscreen() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chrome_series_triggers_watching_not_music() {
        let sessions = vec![MediaSessionSnapshot {
            source: "Chrome".into(),
            title: "E1 - La reencarnación".into(),
            artist: "Dead Mount Death Play".into(),
            album: String::new(),
        }];
        let (kind, _, _) = classify_activity(&sessions, 0.2, "chrome.exe", "AnimeFLV - Chrome");
        assert_eq!(kind, ActivityKind::Watching);
    }

    #[test]
    fn whatsapp_status_triggers_watching_not_music() {
        let sessions = vec![MediaSessionSnapshot {
            source: "Chrome".into(),
            title: "WhatsApp".into(),
            artist: "".into(),
            album: String::new(),
        }];
        let (kind, _, _) = classify_activity(&sessions, 0.15, "chrome.exe", "WhatsApp - Chrome");
        assert_eq!(kind, ActivityKind::Watching);

        let (kind2, _, _) = classify_activity(&[], 0.12, "WhatsApp.exe", "WhatsApp");
        assert_eq!(kind2, ActivityKind::Watching);
    }

    #[test]
    fn dedicated_music_app_triggers_music() {
        let sessions = vec![MediaSessionSnapshot {
            source: "ytm-rs.exe".into(),
            title: "The Weekend".into(),
            artist: "Michael Gray".into(),
            album: String::new(),
        }];
        let (kind, _, _) = classify_activity(&sessions, 0.3, "code.exe", "main.rs - VS Code");
        assert_eq!(kind, ActivityKind::Music);
    }

    #[test]
    fn spotify_desktop_web_and_whatsapp_combo_trigger_music_not_watching() {
        // 1. Spotify Desktop playing while user chats on WhatsApp -> Music (NOT Popcorn!)
        let spotify_desktop = vec![MediaSessionSnapshot {
            source: "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify".into(),
            title: "Blinding Lights".into(),
            artist: "The Weeknd".into(),
            album: "After Hours".into(),
        }];
        let (k1, _, _) = classify_activity(&spotify_desktop, 0.25, "WhatsApp.exe", "WhatsApp");
        assert_eq!(k1, ActivityKind::Music);

        // 2. Spotify Desktop playing while a muted background browser tab also has a session -> Music!
        let spotify_plus_bg_tab = vec![
            MediaSessionSnapshot {
                source: "Spotify.exe".into(),
                title: "Starboy".into(),
                artist: "The Weeknd".into(),
                album: "Starboy".into(),
            },
            MediaSessionSnapshot {
                source: "Chrome".into(),
                title: "Some background video".into(),
                artist: "".into(),
                album: "".into(),
            },
        ];
        let (k2, _, _) = classify_activity(&spotify_plus_bg_tab, 0.22, "Code.exe", "main.rs - VS Code");
        assert_eq!(k2, ActivityKind::Music);

        // 3. Spotify Web in Chrome (drops "Spotify" from title when playing, sets AlbumTitle) -> Music!
        let spotify_web = vec![MediaSessionSnapshot {
            source: "Chrome".into(),
            title: "Bohemian Rhapsody".into(),
            artist: "Queen".into(),
            album: "A Night At The Opera".into(),
        }];
        let (k3, _, _) = classify_activity(
            &spotify_web,
            0.20,
            "chrome.exe",
            "Bohemian Rhapsody • Queen - Google Chrome",
        );
        assert_eq!(k3, ActivityKind::Music);

        // Even after switching to another app while Spotify Web keeps playing -> Music!
        let (k4, _, _) = classify_activity(&spotify_web, 0.20, "Code.exe", "notes.md - VS Code");
        assert_eq!(k4, ActivityKind::Music);
    }

    #[test]
    fn whatsapp_chatting_triggers_peeking_and_status_triggers_popcorn() {
        let (chat_kind, _, _) = classify_activity(&[], 0.0, "WhatsApp.exe", "WhatsApp");
        assert_eq!(chat_kind, ActivityKind::Chatting);

        let (web_chat, _, _) = classify_activity(&[], 0.0, "chrome.exe", "(2) WhatsApp - Google Chrome");
        assert_eq!(web_chat, ActivityKind::Chatting);

        let (discord_chat, _, _) = classify_activity(&[], 0.0, "Discord.exe", "#general - Discord");
        assert_eq!(discord_chat, ActivityKind::Chatting);

        let (status_kind, _, _) = classify_activity(&[], 0.12, "WhatsApp.exe", "WhatsApp");
        assert_eq!(status_kind, ActivityKind::Watching);
    }

    #[test]
    fn vscode_or_docs_triggers_studying() {
        let (k1, _, _) = classify_activity(&[], 0.0, "Code.exe", "chibi_companion - VS Code");
        assert_eq!(k1, ActivityKind::Studying);

        let (k2, _, _) = classify_activity(&[], 0.0, "chrome.exe", "Apuntes - Google Docs");
        assert_eq!(k2, ActivityKind::Studying);
    }

    #[test]
    fn games_and_d3d_fullscreen_trigger_gaming_mode() {
        let (k1, _, _) = classify_activity(&[], 0.2, "VALORANT-Win64-Shipping.exe", "VALORANT");
        assert_eq!(k1, ActivityKind::Gaming);

        let (k2, _, _) = classify_activity(&[], 0.1, "javaw.exe", "Minecraft 1.21.4");
        assert_eq!(k2, ActivityKind::Gaming);

        let (k3, _, _) = classify_activity_full(&[], 0.1, "MyIndieGame.exe", "Indie Game", true);
        assert_eq!(k3, ActivityKind::Gaming);

        // Watching a Minecraft video on Chrome must NOT trigger Gaming
        let (k4, _, _) = classify_activity(&[], 0.1, "chrome.exe", "Minecraft Let's Play - YouTube");
        assert_ne!(k4, ActivityKind::Gaming);
    }

    #[test]
    fn stop_wakes_sleeping_detector_immediately() {
        let mut detector =
            WindowsActivityDetector::start(Duration::from_secs(30), Duration::from_secs(1));
        thread::sleep(Duration::from_millis(30));
        let start = Instant::now();
        detector.stop();
        let elapsed = start.elapsed();
        assert!(
            elapsed < Duration::from_secs(5),
            "stop() took {:?}, expected < 5s (well below the 30s poll interval)",
            elapsed
        );
    }
}
