//! Strict, fail-closed foreground game window ownership verification.
//!
//! Unlike passive activity classification in `crate::music` (which intentionally keeps
//! `ActivityKind::Gaming` active when Steam's `RunningAppID` is set even while the user
//! alt-tabs to Discord or a browser), visual window capture MUST verify that the *actual
//! foreground window* being captured is positively owned by a game process, both before
//! and immediately after reading pixels.
//!
//! Design invariants:
//! - Never trust a desktop/root/shell window or our own companion/Studio process.
//! - Reject browsers, chat apps, password managers, IDEs, terminals, launchers/storefronts,
//!   media players, and non-game Steam utilities (Wallpaper Engine, VTube Studio, etc.).
//! - Require a non-zero PID and a resolved executable path; missing or wrapper-only ownership
//!   fails closed as `AmbiguousOwnership`.
//! - Re-verify exact `(window_id, pid, executable_path)` equality after capture so an
//!   alt-tab or window replacement during capture immediately discards the frame.

use crate::music::clean_game_display_name;

use super::CaptureError;

/// Minimum width/height in pixels for a window to be considered a valid capturable game surface.
pub const MIN_GAME_WINDOW_DIMENSION: u32 = 64;

/// Pixel geometry of a target window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WindowBounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Raw OS-reported metadata for the currently active foreground window.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ForegroundWindowInfo {
    /// OS window handle (`HWND` as `u64` on Windows, X11 `Window` ID as `u64` on Linux).
    pub window_id: u64,
    /// Owning process ID (`0` means unknown/ambiguous -> always rejected).
    pub pid: u32,
    /// Process basename (e.g. `eldenring.exe` or `Celeste.bin.x86_64`).
    pub process_name: String,
    /// Full resolved executable path (`QueryFullProcessImageNameW` or `/proc/<pid>/exe`).
    pub executable_path: String,
    /// Optional command-line arguments (used solely to disambiguate wrapper runtimes like
    /// Proton/Wine or Java Minecraft; never logged or sent over the network).
    pub command_line: Option<String>,
    /// OS window class (`GetClassNameW` on Windows, `WM_CLASS` instance/class on X11).
    pub window_class: String,
    /// Window title (`GetWindowTextW` or `_NET_WM_NAME`).
    pub window_title: String,
    /// Client/surface bounds of the window.
    pub bounds: WindowBounds,
    /// `true` when the window is minimized/iconic/hidden.
    pub is_minimized: bool,
    /// `true` when the window is not mapped/visible on screen.
    pub is_visible: bool,
    /// `true` when DWM-cloaked (virtual desktop / hidden UWP) or equivalent.
    pub is_cloaked: bool,
    /// `true` when this handle refers to the desktop, root window, or OS shell surface.
    pub is_desktop_or_shell: bool,
    /// `true` when the window sets an anti-capture / protected display affinity.
    pub is_protected_from_capture: bool,
    /// `true` when the OS reports an exclusive D3D fullscreen state (`QUNS_RUNNING_D3D_FULL_SCREEN`).
    pub is_d3d_fullscreen: bool,
    /// Optional Steam AppID resolved directly from the window itself (e.g. X11 `WM_CLASS`
    /// `steam_app_<appid>`). Never populated from global background Steam state alone!
    pub window_steam_appid: Option<u32>,
    /// Optional resolved Steam display name for `window_steam_appid`.
    pub window_steam_game_name: Option<String>,
}

/// How a foreground window was positively identified as a game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GameMatchReason {
    /// Window directly carries a verified Steam AppID (e.g., `steam_app_<appid>`).
    SteamWindowAppId(u32),
    /// Owning executable lives inside a verified game library path (`steamapps/common/<Game>`,
    /// `Epic Games/<Game>`, `Riot Games/<Game>`, `GOG Games/<Game>`, etc.).
    GameLibraryPath,
    /// Owning executable matches an allowlisted known game binary or Unreal Shipping binary.
    KnownGameExecutable,
    /// Owning executable matches a user/caller explicitly allowlisted game executable.
    ExplicitAllowlist,
    /// Wrapper runtime (e.g., `javaw.exe` / `java` / `wine64-preloader`) corroborated by
    /// an unambiguous game launch target (game library path or Minecraft client args/title).
    CorroboratedGameRuntime,
    /// Exclusive D3D fullscreen window with verified non-system, non-denied process ownership.
    D3dFullscreenVerifiedProcess,
}

/// Positively verified game window identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedGameWindow {
    pub window_id: u64,
    pub pid: u32,
    pub process_name: String,
    pub executable_path: String,
    pub window_class: String,
    pub window_title: String,
    pub game_name: String,
    pub bounds: WindowBounds,
    pub match_reason: GameMatchReason,
}

/// Caller policy controlling strict game window verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameIdentificationPolicy {
    /// Optional expected game name (e.g. from `ActivityStatus.game_name`). When set, capture
    /// fails closed with `CaptureError::TargetGameMismatch` unless the foreground window's
    /// verified game identity matches.
    pub expected_game_name: Option<String>,
    /// Optional exact window ID pin. When set, only that exact OS window handle may be captured.
    pub expected_window_id: Option<u64>,
    /// Additional user-approved game executable basenames (case-insensitive, e.g. `"mygame.exe"`).
    pub extra_allowed_executables: Vec<String>,
    /// Allow `QUNS_RUNNING_D3D_FULL_SCREEN` on Windows to positively identify an unknown game
    /// binary *only* when the process has verified ownership and is not in any deny-list.
    pub allow_d3d_fullscreen_heuristic: bool,
    /// Process ID to treat as "self" (defaults to `std::process::id()`).
    pub self_pid: u32,
}

impl Default for GameIdentificationPolicy {
    fn default() -> Self {
        Self {
            expected_game_name: None,
            expected_window_id: None,
            extra_allowed_executables: Vec::new(),
            allow_d3d_fullscreen_heuristic: true,
            self_pid: std::process::id(),
        }
    }
}

/// Steam utilities/wallpapers that have Steam AppIDs or live in `steamapps/common`
/// but are strictly NOT games.
pub const IGNORED_STEAM_TOOL_APPIDS: &[u32] = &[
    250820,  // SteamVR
    388080,  // Borderless Gaming
    400040,  // ShareX
    431960,  // Wallpaper Engine
    629520,  // Soundpad
    719950,  // OVRdrop / utilities
    993090,  // Lossless Scaling
    1009850, // OVR Toolkit
    1325860, // VTube Studio
];

const IGNORED_LIBRARY_FOLDERS: &[&str] = &[
    "steamworks shared",
    "steamlinuxruntime",
    "steamlinuxruntime_soldier",
    "steamlinuxruntime_sniper",
    "steamlinuxruntime_medic",
    "steam controller configs",
    "wallpaper_engine",
    "lossless scaling",
    "soundpad",
    "vtube studio",
    "steamvr",
    "sharex",
    "borderless gaming",
    "ovr toolkit",
    "directx",
    "redist",
    "_commonredist",
];

/// Executables that MUST NEVER be captured as games (even if their title contains a game name
/// or they enter fullscreen).
const DENIED_PROCESSES: &[&str] = &[
    // Companion itself
    "chibicompanion",
    "chibicompanion.exe",
    // Browsers
    "chrome",
    "chrome.exe",
    "chromium",
    "chromium-browser",
    "google-chrome",
    "msedge",
    "msedge.exe",
    "firefox",
    "firefox.exe",
    "firefox-bin",
    "librewolf",
    "brave",
    "brave.exe",
    "brave-browser",
    "opera",
    "opera.exe",
    "vivaldi",
    "vivaldi.exe",
    "vivaldi-bin",
    "arc",
    "arc.exe",
    "zen",
    "zen.exe",
    "zen-bin",
    "safari",
    "epiphany",
    // Messaging / Chat / Video calls
    "discord",
    "discord.exe",
    "vesktop",
    "whatsapp",
    "whatsapp.exe",
    "whatsapp.root.exe",
    "telegram",
    "telegram.exe",
    "telegram-desktop",
    "slack",
    "slack.exe",
    "teams",
    "teams.exe",
    "ms-teams.exe",
    "signal",
    "signal.exe",
    "signal-desktop",
    "messenger.exe",
    "zoom",
    "zoom.exe",
    "skype",
    "skype.exe",
    // Password managers / Auth / Security
    "1password",
    "1password.exe",
    "bitwarden",
    "bitwarden.exe",
    "keepass",
    "keepass.exe",
    "keepassxc",
    "keepassxc.exe",
    "lastpass",
    "lastpass.exe",
    "enpass",
    "enpass.exe",
    "authy",
    "authy.exe",
    // IDEs / Editors / Terminals / Office
    "code",
    "code.exe",
    "code-oss",
    "cursor",
    "cursor.exe",
    "windsurf",
    "windsurf.exe",
    "antigravity",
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
    "zed",
    "zed.exe",
    "sublime_text",
    "sublime_text.exe",
    "notepad.exe",
    "notepad++.exe",
    "kate",
    "gedit",
    "windowsterminal.exe",
    "wt.exe",
    "powershell.exe",
    "pwsh",
    "pwsh.exe",
    "cmd.exe",
    "konsole",
    "alacritty",
    "kitty",
    "wezterm-gui",
    "gnome-terminal-server",
    "xterm",
    "foot",
    "ghostty",
    "winword.exe",
    "excel.exe",
    "powerpnt.exe",
    "onenote.exe",
    "obsidian",
    "obsidian.exe",
    "notion",
    "notion.exe",
    "soffice.bin",
    "acrobat.exe",
    "acrord32.exe",
    "okular",
    "evince",
    "figma.exe",
    "blender",
    "blender.exe",
    // Media players & streaming/capture tools
    "vlc",
    "vlc.exe",
    "mpv",
    "mpv.exe",
    "mpc-hc.exe",
    "mpc-hc64.exe",
    "mpc-be.exe",
    "potplayer.exe",
    "potplayermini64.exe",
    "spotify",
    "spotify.exe",
    "obs",
    "obs64.exe",
    "obs32.exe",
    "sharex.exe",
    "flameshot",
    "spectacle",
    // Storefronts & Launchers (NOT the game itself!)
    "steam",
    "steam.exe",
    "steamwebhelper",
    "steamwebhelper.exe",
    "epicgameslauncher.exe",
    "epicwebhelper.exe",
    "riotclientux.exe",
    "riotclientservices.exe",
    "battle.net.exe",
    "eadesktop.exe",
    "upc.exe",
    "galaxyclient.exe",
    "playnite.desktopapp.exe",
    "playnite.fullscreenapp.exe",
    "lutris",
    "heroic",
    "bottles",
    "prism launcher",
    "prismlauncher",
    "prismlauncher.exe",
    "multimc",
    "multimc.exe",
    // OS Shells / Compositors / File Managers / System
    "explorer.exe",
    "dwm.exe",
    "searchhost.exe",
    "shellexperiencehost.exe",
    "startmenuexperiencehost.exe",
    "lockapp.exe",
    "logonui.exe",
    "taskmgr.exe",
    "systemsettings.exe",
    "applicationframehost.exe",
    "plasmashell",
    "kwin_wayland",
    "kwin_x11",
    "gnome-shell",
    "mutter",
    "xfdesktop",
    "xfwm4",
    "i3",
    "sway",
    "hyprland",
    "dolphin",
    "nautilus",
    "thunar",
    "nemo",
    "xorg",
    "xwayland",
    "xvfb",
    // Non-game Steam utilities
    "wallpaper32.exe",
    "wallpaper64.exe",
    "ui32.exe",
    "vtube studio.exe",
    "losslessscaling.exe",
    "soundpad.exe",
];

/// Generic runtime / wrapper processes that are ambiguous on their own and require
/// strong corroborating game evidence (game library path, `steam_app_<appid>`, or
/// verified Minecraft runtime).
const AMBIGUOUS_WRAPPER_PROCESSES: &[&str] = &[
    "java",
    "java.exe",
    "javaw",
    "javaw.exe",
    "wine",
    "wine64",
    "wine-preloader",
    "wine64-preloader",
    "wineserver",
    "python",
    "python3",
    "python.exe",
    "pythonw.exe",
    "node",
    "node.exe",
    "electron",
    "electron.exe",
    "dotnet",
    "dotnet.exe",
    "mono",
    "mono-sgen",
    "bash",
    "sh",
    "zsh",
    "fish",
];

/// Allowlisted dedicated game executables (lowercase).
const KNOWN_GAME_EXECUTABLES: &[&str] = &[
    "valorant-win64-shipping.exe",
    "valorant.exe",
    "league of legends.exe",
    "minecraft.windows.exe",
    "robloxplayerbeta.exe",
    "fortniteclient-win64-shipping.exe",
    "genshinimpact.exe",
    "starrail.exe",
    "zenlesszonezero.exe",
    "cs2.exe",
    "cs2",
    "csgo.exe",
    "dota2.exe",
    "dota2",
    "eldenring.exe",
    "cyberpunk2077.exe",
    "gta5.exe",
    "fivem.exe",
    "overwatch.exe",
    "r5apex.exe",
    "rocketleague.exe",
    "terraria.exe",
    "terraria.bin.x86_64",
    "stardew valley.exe",
    "stardewvalley",
    "hollow_knight.exe",
    "hollow_knight.x86_64",
    "celeste.exe",
    "celeste.bin.x86_64",
    "osu!.exe",
    "osu!",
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
    "retroarch",
    "pcsx2-qt.exe",
    "pcsx2-qt",
    "rpcs3.exe",
    "rpcs3",
    "ryujinx.exe",
    "ryujinx",
    "yuzu.exe",
    "cemu.exe",
    "ppssppwindows64.exe",
];

/// Extracts a verified game name from well-known game install directory structures
/// (Steam, Epic Games, GOG, Riot Games, Battle.net, XboxGames, Lutris/Heroic),
/// rejecting Proton/SteamLinuxRuntime and non-game Steam utilities.
pub fn game_from_install_path(full_path: &str) -> Option<String> {
    if full_path.trim().is_empty() {
        return None;
    }
    let norm = full_path.replace('\\', "/");
    let lower = norm.to_lowercase();
    for marker in [
        "/steamapps/common/",
        "/epic games/",
        "/gog games/",
        "/riot games/",
        "/xboxgames/",
        "/games/heroic/",
        "/games/lutris/",
    ] {
        if let Some(pos) = lower.find(marker) {
            let after = &norm[pos + marker.len()..];
            let folder = after.split('/').next().unwrap_or("").trim();
            if folder.is_empty() {
                continue;
            }
            let folder_l = folder.to_lowercase();
            if folder_l.starts_with("proton")
                || folder_l.starts_with("steamlinuxruntime")
                || folder_l.contains("riot client")
                || folder_l.contains("vanguard")
                || IGNORED_LIBRARY_FOLDERS.iter().any(|ig| folder_l == *ig)
            {
                continue;
            }
            let cleaned = clean_game_display_name(folder);
            if !cleaned.is_empty() {
                return Some(cleaned);
            }
        }
    }
    None
}

/// Parses a Linux Steam/Proton `WM_CLASS` value like `"steam_app_686060"` into its AppID.
pub fn parse_steam_window_appid(window_class: &str) -> Option<u32> {
    for token in window_class.split(|c: char| c == '\0' || c.is_whitespace() || c == ',' || c == ':')
    {
        let lower = token.trim().to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("steam_app_") {
            if let Ok(appid) = rest.parse::<u32>() {
                if appid > 0 {
                    return Some(appid);
                }
            }
        }
    }
    None
}

fn normalized_process_basename(info: &ForegroundWindowInfo) -> String {
    let from_path = info
        .executable_path
        .rsplit(['/', '\\'])
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let chosen = from_path.unwrap_or_else(|| info.process_name.trim());
    chosen.to_ascii_lowercase()
}

fn is_denied_process(proc_l: &str, class_l: &str, exe_l: &str) -> bool {
    if DENIED_PROCESSES.iter().any(|p| proc_l == *p) {
        return true;
    }
    // Reject Windows system binaries directly under \windows\system32 or \windows\syswow64
    // and Linux system shell/compositor daemons.
    if exe_l.contains("/windows/system32/")
        || exe_l.contains("/windows/syswow64/")
        || exe_l.contains("/windows/explorer.exe")
    {
        return true;
    }
    // Reject known Windows/X11 desktop/shell window classes.
    if matches!(
        class_l,
        "progman"
            | "workerw"
            | "shell_traywnd"
            | "shell_secondarytraywnd"
            | "windows.ui.core.corewindow"
            | "chibicompanioncustomwnd"
            | "plasmashell"
    ) {
        return true;
    }
    false
}

fn is_ambiguous_wrapper(proc_l: &str) -> bool {
    AMBIGUOUS_WRAPPER_PROCESSES.iter().any(|w| proc_l == *w)
}

fn looks_like_minecraft_java(info: &ForegroundWindowInfo) -> bool {
    let title_l = info.window_title.to_ascii_lowercase();
    let title_ok = title_l == "minecraft"
        || title_l.starts_with("minecraft ")
        || title_l.starts_with("minecraft*")
        || title_l.starts_with("minecraft:");
    if !title_ok {
        return false;
    }
    if let Some(cmd) = info.command_line.as_deref() {
        let cmd_l = cmd.to_ascii_lowercase();
        if cmd_l.contains("net.minecraft.client.main.main")
            || cmd_l.contains("cpw.mods.bootstraplauncher")
            || cmd_l.contains("net.fabricmc.loader")
            || cmd_l.contains("org.quiltmc.loader")
            || cmd_l.contains("/.minecraft/")
            || cmd_l.contains("\\.minecraft\\")
        {
            return true;
        }
        // If cmdline is available and does NOT look like Minecraft, fail closed!
        return false;
    }
    // Without cmdline (e.g. Windows where we only have exe/title/class), require LWJGL/GLFW
    // window class (`GLFW30` or `LWJGL`) so a random Java Swing/Swing-editor app titled
    // "Minecraft..." can never match!
    let class_l = info.window_class.to_ascii_lowercase();
    class_l.contains("glfw") || class_l.contains("lwjgl")
}

fn normalize_game_token(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Checks whether a verified game name satisfies an optional caller-specified expected game name.
pub fn game_names_match(verified: &str, expected: &str) -> bool {
    let a = normalize_game_token(verified);
    let b = normalize_game_token(expected);
    if a.is_empty() || b.is_empty() {
        return false;
    }
    a == b || (a.len() >= 4 && b.len() >= 4 && (a.contains(&b) || b.contains(&a)))
}

/// Positively verifies that `info` represents a capturable, unambiguously owned foreground
/// game window under `policy`. Always fails closed on any ambiguity or non-game ownership.
pub fn verify_game_window(
    info: &ForegroundWindowInfo,
    policy: &GameIdentificationPolicy,
) -> Result<VerifiedGameWindow, CaptureError> {
    if info.is_desktop_or_shell || info.window_id == 0 {
        return Err(CaptureError::DesktopCaptureForbidden);
    }
    if info.is_protected_from_capture {
        return Err(CaptureError::WindowProtected);
    }
    if !info.is_visible || info.is_minimized || info.is_cloaked {
        return Err(CaptureError::WindowNotCapturable(
            "foreground window is minimized, hidden, or cloaked".into(),
        ));
    }
    if info.bounds.width < MIN_GAME_WINDOW_DIMENSION
        || info.bounds.height < MIN_GAME_WINDOW_DIMENSION
    {
        return Err(CaptureError::WindowNotCapturable(format!(
            "window bounds {}x{} below minimum {}x{}",
            info.bounds.width,
            info.bounds.height,
            MIN_GAME_WINDOW_DIMENSION,
            MIN_GAME_WINDOW_DIMENSION
        )));
    }
    if let Some(expected_id) = policy.expected_window_id {
        if info.window_id != expected_id {
            return Err(CaptureError::TargetGameMismatch {
                expected: format!("window:{expected_id}"),
                actual: format!("window:{}", info.window_id),
            });
        }
    }

    // Ownership checks: PID and executable path MUST be present and non-self.
    if info.pid == 0 {
        return Err(CaptureError::AmbiguousOwnership(
            "foreground window has missing or zero PID".into(),
        ));
    }
    if info.pid == policy.self_pid {
        return Err(CaptureError::NotAGameWindow(
            "refusing to capture Chibi Companion itself".into(),
        ));
    }
    let exe_trimmed = info.executable_path.trim();
    if exe_trimmed.is_empty() {
        return Err(CaptureError::AmbiguousOwnership(
            "unable to resolve owning executable path for foreground window".into(),
        ));
    }

    let proc_l = normalized_process_basename(info);
    let class_l = info.window_class.trim().to_ascii_lowercase();
    let exe_norm_l = exe_trimmed.replace('\\', "/").to_ascii_lowercase();

    if proc_l.is_empty() {
        return Err(CaptureError::AmbiguousOwnership(
            "empty process basename".into(),
        ));
    }

    if is_denied_process(&proc_l, &class_l, &exe_norm_l) {
        return Err(CaptureError::NotAGameWindow(format!(
            "denied non-game process '{proc_l}'"
        )));
    }

    // Explicit Steam AppID attached directly to this window (`steam_app_<appid>`).
    let window_appid = info
        .window_steam_appid
        .or_else(|| parse_steam_window_appid(&info.window_class));
    if let Some(appid) = window_appid {
        if IGNORED_STEAM_TOOL_APPIDS.contains(&appid) {
            return Err(CaptureError::NotAGameWindow(format!(
                "Steam AppID {appid} is an excluded non-game utility"
            )));
        }
    }

    // Positive identification chain (ordered strongest -> strictest heuristic):
    let (match_reason, game_name) = if let Some(appid) = window_appid {
        let name = info
            .window_steam_game_name
            .as_deref()
            .map(clean_game_display_name)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                info.command_line
                    .as_deref()
                    .and_then(game_from_install_path)
            })
            .or_else(|| game_from_install_path(exe_trimmed))
            .or_else(|| {
                let t = clean_game_display_name(&info.window_title);
                (!t.is_empty()).then_some(t)
            })
            .unwrap_or_else(|| format!("Steam #{appid}"));
        (GameMatchReason::SteamWindowAppId(appid), name)
    } else if let Some(path_game) = game_from_install_path(exe_trimmed) {
        (GameMatchReason::GameLibraryPath, path_game)
    } else if policy
        .extra_allowed_executables
        .iter()
        .any(|allowed| allowed.trim().eq_ignore_ascii_case(&proc_l))
    {
        let name = fallback_game_name(info, &proc_l);
        (GameMatchReason::ExplicitAllowlist, name)
    } else if KNOWN_GAME_EXECUTABLES.iter().any(|g| *g == proc_l)
        || proc_l.ends_with("-win64-shipping.exe")
        || proc_l.ends_with("-win64-test.exe")
    {
        let name = fallback_game_name(info, &proc_l);
        (GameMatchReason::KnownGameExecutable, name)
    } else if is_ambiguous_wrapper(&proc_l) {
        // Wrapper processes (java, wine, python, electron...) NEVER pass on heuristic alone;
        // require explicit corroborated game evidence.
        if let Some(cmd_game) = info
            .command_line
            .as_deref()
            .and_then(game_from_install_path)
        {
            (GameMatchReason::CorroboratedGameRuntime, cmd_game)
        } else if matches!(proc_l.as_str(), "java" | "java.exe" | "javaw" | "javaw.exe")
            && looks_like_minecraft_java(info)
        {
            (
                GameMatchReason::CorroboratedGameRuntime,
                "Minecraft".to_string(),
            )
        } else {
            return Err(CaptureError::AmbiguousOwnership(format!(
                "wrapper runtime '{proc_l}' lacks corroborated game ownership"
            )));
        }
    } else if policy.allow_d3d_fullscreen_heuristic
        && info.is_d3d_fullscreen
        && !info.window_title.trim().is_empty()
    {
        let name = fallback_game_name(info, &proc_l);
        (GameMatchReason::D3dFullscreenVerifiedProcess, name)
    } else {
        return Err(CaptureError::NotAGameWindow(format!(
            "foreground process '{proc_l}' is not positively identified as a game"
        )));
    };

    if let Some(expected) = policy
        .expected_game_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if !game_names_match(&game_name, expected) {
            return Err(CaptureError::TargetGameMismatch {
                expected: expected.to_string(),
                actual: game_name,
            });
        }
    }

    Ok(VerifiedGameWindow {
        window_id: info.window_id,
        pid: info.pid,
        process_name: if info.process_name.trim().is_empty() {
            proc_l
        } else {
            info.process_name.trim().to_string()
        },
        executable_path: exe_trimmed.to_string(),
        window_class: info.window_class.trim().to_string(),
        window_title: info.window_title.trim().to_string(),
        game_name,
        bounds: info.bounds,
        match_reason,
    })
}

/// Post-capture TOCTOU verification: confirms the foreground window immediately after pixel
/// read is STILL the exact same verified game window (same OS window handle, same PID, same
/// executable path, still visible/unminimized/uncloaked, and still passing policy).
pub fn verify_post_capture_same_window(
    pre: &VerifiedGameWindow,
    post: &ForegroundWindowInfo,
    policy: &GameIdentificationPolicy,
) -> Result<(), CaptureError> {
    if post.is_desktop_or_shell
        || post.window_id == 0
        || post.window_id != pre.window_id
        || post.pid != pre.pid
        || !post.is_visible
        || post.is_minimized
        || post.is_cloaked
        || post.is_protected_from_capture
    {
        return Err(CaptureError::FocusChangedDuringCapture);
    }

    // Executable path must match exactly (guards against rare PID reuse or process swap).
    if post.executable_path.trim() != pre.executable_path {
        return Err(CaptureError::FocusChangedDuringCapture);
    }

    // Re-run full game verification so policy/ownership invariants still hold post-capture.
    let rechecked = verify_game_window(post, policy).map_err(|_| CaptureError::FocusChangedDuringCapture)?;
    if rechecked.window_id != pre.window_id || rechecked.pid != pre.pid {
        return Err(CaptureError::FocusChangedDuringCapture);
    }
    Ok(())
}

fn fallback_game_name(info: &ForegroundWindowInfo, proc_l: &str) -> String {
    let from_title = clean_game_display_name(&info.window_title);
    if from_title.len() >= 2 {
        return from_title;
    }
    let from_proc = clean_game_display_name(proc_l);
    if !from_proc.is_empty() {
        return from_proc;
    }
    "Game".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_window() -> ForegroundWindowInfo {
        ForegroundWindowInfo {
            window_id: 0x1001,
            pid: 4242,
            process_name: "eldenring.exe".into(),
            executable_path: r"D:\SteamLibrary\steamapps\common\ELDEN RING\Game\eldenring.exe".into(),
            command_line: None,
            window_class: "ELDEN RING".into(),
            window_title: "ELDEN RING™".into(),
            bounds: WindowBounds {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            },
            is_minimized: false,
            is_visible: true,
            is_cloaked: false,
            is_desktop_or_shell: false,
            is_protected_from_capture: false,
            is_d3d_fullscreen: false,
            window_steam_appid: None,
            window_steam_game_name: None,
        }
    }

    #[test]
    fn positively_identifies_steam_library_game() {
        let win = base_window();
        let verified = verify_game_window(&win, &GameIdentificationPolicy::default()).unwrap();
        assert_eq!(verified.game_name, "ELDEN RING");
        assert_eq!(verified.match_reason, GameMatchReason::GameLibraryPath);
    }

    #[test]
    fn rejects_desktop_and_shell_windows() {
        let mut win = base_window();
        win.is_desktop_or_shell = true;
        assert_eq!(
            verify_game_window(&win, &GameIdentificationPolicy::default()),
            Err(CaptureError::DesktopCaptureForbidden)
        );
    }

    #[test]
    fn rejects_browsers_chats_and_password_managers_even_with_game_titles() {
        for (proc_name, exe, title) in [
            ("chrome.exe", r"C:\Program Files\Google\Chrome\Application\chrome.exe", "ELDEN RING Wiki - Google Chrome"),
            ("Discord.exe", r"C:\Users\u\AppData\Local\Discord\Discord.exe", "Minecraft - Discord"),
            ("1password", "/opt/1Password/1password", "Steam - 1Password"),
            ("steam.exe", r"C:\Program Files (x86)\Steam\steam.exe", "Steam"),
            ("wallpaper64.exe", r"C:\Steam\steamapps\common\wallpaper_engine\wallpaper64.exe", "Wallpaper Engine"),
        ] {
            let mut win = base_window();
            win.process_name = proc_name.into();
            win.executable_path = exe.into();
            win.window_title = title.into();
            win.is_d3d_fullscreen = true;
            assert!(
                matches!(
                    verify_game_window(&win, &GameIdentificationPolicy::default()),
                    Err(CaptureError::NotAGameWindow(_))
                ),
                "expected {proc_name} to be rejected"
            );
        }
    }

    #[test]
    fn rejects_ambiguous_missing_pid_or_exe_or_uncorroborated_wrapper() {
        let mut no_pid = base_window();
        no_pid.pid = 0;
        assert!(matches!(
            verify_game_window(&no_pid, &GameIdentificationPolicy::default()),
            Err(CaptureError::AmbiguousOwnership(_))
        ));

        let mut no_exe = base_window();
        no_exe.executable_path.clear();
        assert!(matches!(
            verify_game_window(&no_exe, &GameIdentificationPolicy::default()),
            Err(CaptureError::AmbiguousOwnership(_))
        ));

        let mut bare_java = base_window();
        bare_java.process_name = "javaw.exe".into();
        bare_java.executable_path = r"C:\Program Files\Java\bin\javaw.exe".into();
        bare_java.window_class = "SunAwtFrame".into();
        bare_java.window_title = "Minecraft Notes Editor".into();
        bare_java.is_d3d_fullscreen = false;
        assert!(matches!(
            verify_game_window(&bare_java, &GameIdentificationPolicy::default()),
            Err(CaptureError::AmbiguousOwnership(_))
        ));

        // Proton wine64-preloader running a non-game app fails closed!
        let mut bare_wine = base_window();
        bare_wine.process_name = "wine64-preloader".into();
        bare_wine.executable_path = "/home/u/.local/share/Steam/steamapps/common/Proton - Experimental/files/bin/wine64-preloader".into();
        bare_wine.command_line = Some("C:\\windows\\notepad.exe".into());
        bare_wine.window_class = "notepad.exe".into();
        bare_wine.window_title = "Notepad".into();
        assert!(matches!(
            verify_game_window(&bare_wine, &GameIdentificationPolicy::default()),
            Err(CaptureError::AmbiguousOwnership(_))
        ));
    }

    #[test]
    fn proton_steam_window_class_and_minecraft_java_corroborated_pass() {
        let mut proton = base_window();
        proton.process_name = "wine64-preloader".into();
        proton.executable_path = "/home/u/.local/share/Steam/steamapps/common/Proton - Experimental/files/bin/wine64-preloader".into();
        proton.command_line = Some(r"Z:\home\u\.local\share\Steam\steamapps\common\Mewgenics\mewgenics.exe".into());
        proton.window_class = "steam_app_686060".into();
        proton.window_title = "Mewgenics".into();
        let v = verify_game_window(&proton, &GameIdentificationPolicy::default()).unwrap();
        assert_eq!(v.match_reason, GameMatchReason::SteamWindowAppId(686060));
        assert_eq!(v.game_name, "Mewgenics");

        let mut mc = base_window();
        mc.process_name = "java".into();
        mc.executable_path = "/usr/lib/jvm/java-21/bin/java".into();
        mc.command_line = Some("/usr/lib/jvm/java-21/bin/java -Xmx4G net.minecraft.client.main.Main --version 1.21.4".into());
        mc.window_class = "Minecraft* 1.21.4".into();
        mc.window_title = "Minecraft* 1.21.4".into();
        let v_mc = verify_game_window(&mc, &GameIdentificationPolicy::default()).unwrap();
        assert_eq!(v_mc.match_reason, GameMatchReason::CorroboratedGameRuntime);
        assert_eq!(v_mc.game_name, "Minecraft");
    }

    #[test]
    fn rejects_ignored_steam_utility_appid() {
        let mut win = base_window();
        win.process_name = "wine64-preloader".into();
        win.executable_path = "/usr/bin/wine64-preloader".into();
        win.window_class = "steam_app_431960".into(); // Wallpaper Engine
        win.window_title = "Wallpaper Engine".into();
        assert!(matches!(
            verify_game_window(&win, &GameIdentificationPolicy::default()),
            Err(CaptureError::NotAGameWindow(_))
        ));
    }

    #[test]
    fn post_capture_verification_rejects_focus_or_pid_swap() {
        let pre_info = base_window();
        let policy = GameIdentificationPolicy::default();
        let pre = verify_game_window(&pre_info, &policy).unwrap();

        // Same window -> passes
        assert_eq!(verify_post_capture_same_window(&pre, &pre_info, &policy), Ok(()));

        // Different HWND -> fails closed
        let mut alt_tab = pre_info.clone();
        alt_tab.window_id = 0x9999;
        assert_eq!(
            verify_post_capture_same_window(&pre, &alt_tab, &policy),
            Err(CaptureError::FocusChangedDuringCapture)
        );

        // Different PID -> fails closed
        let mut pid_swap = pre_info.clone();
        pid_swap.pid = 7777;
        assert_eq!(
            verify_post_capture_same_window(&pre, &pid_swap, &policy),
            Err(CaptureError::FocusChangedDuringCapture)
        );

        // Minimized mid-capture -> fails closed
        let mut minimized = pre_info.clone();
        minimized.is_minimized = true;
        assert_eq!(
            verify_post_capture_same_window(&pre, &minimized, &policy),
            Err(CaptureError::FocusChangedDuringCapture)
        );
    }

    #[test]
    fn expected_game_name_blocks_mismatched_game() {
        let win = base_window();
        let mut policy = GameIdentificationPolicy::default();
        policy.expected_game_name = Some("Stardew Valley".into());
        assert!(matches!(
            verify_game_window(&win, &policy),
            Err(CaptureError::TargetGameMismatch { .. })
        ));

        policy.expected_game_name = Some("Elden Ring".into());
        assert!(verify_game_window(&win, &policy).is_ok());
    }
}
