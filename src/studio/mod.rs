//! Studio exits on close. The resident companion owns the tray and can reopen it.

mod file_icon;
mod preview;
mod theme_bridge;
#[cfg(not(windows))]
pub(crate) mod tray;
mod views;
mod widgets;

use std::future::Future;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use chibi_companion::character::{
    load_manifest, resolve_characters_dir, CharacterEntry, SpriteKey,
};
use chibi_companion::chibipack::{self, PackMeta};
use chibi_companion::config::{write_atomic, Settings};
use chibi_companion::extensions::may_auto_update;
use chibi_companion::i18n::{self, tr, trf};
use chibi_companion::process::{self, StudioInstance};
use chibi_companion::release_notes::{is_news, release_notes};
use chibi_companion::theme::{resolve_palette, CharacterThemeManifest, ThemePalette};
use chibi_companion::updater::install::{
    clean_abandoned_downloads, clean_old_version, InstallState, Package, SelfUpdater, UPDATED_FLAG,
};
use chibi_companion::updater::{
    auto_package, choose_announcer, notify_os_update, open_release_page, Announcer, UpdateInfo,
    UpdateMonitor, UpdateStatus, CURRENT_VERSION, PUBLISHED_BUILD, RELEASES_PAGE,
};
use chibi_companion::APP_ICON_PNG;
use eframe::egui::{self, RichText, ViewportCommand};

use theme_bridge::color;
use widgets::{muted, nav_item, primary, Icon};

const PORT_FILE: &str = ".chibi-studio.port";
const LAUNCHING: &str = "Llamando a tu chibi…";
/// Sent to the running Studio to close it; connecting without it shows its window.
const QUIT_MESSAGE: &[u8] = b"quit";

/// Results of background work, tray clicks and file dialogs.
pub enum Event {
    Show,
    Quit(TcpStream),
    /// Repaint only; the state is read from the update monitor and installer.
    UpdateStatus,
    /// The app is looking for updates, so the characters do too.
    CheckExtensions,
    Picked(Purpose, Option<PathBuf>),
    Imported(Result<PackMeta, String>),
    /// The companion was launched; holds the text to show.
    Companion(Result<String, String>),
    Exported(Result<PathBuf, String>),
    SpriteSaved {
        id: String,
        pose: SpriteKey,
        as_frame: bool,
        result: Result<String, String>,
    },
    DraftReady(Result<(), String>),
    LlmProbed(chibi_companion::llm::LlmProbeResult),
    LinkSent {
        room: String,
        message: Option<String>,
        result: Result<(), String>,
    },
    LlmModelsLoaded(String, String, Result<Vec<String>, String>),
    ZonePicked(Option<chibi_companion::config::MovementZone>),
}

/// What an open file dialog is for.
pub enum Purpose {
    ImportPack,
    ExportPack(PathBuf),
    EditorSprite { pose: SpriteKey, frame: bool },
    CreatorFolder,
    CreatorPose(SpriteKey),
    CreatorThemeFont,
    ImportThemePack,
    ImportSoundPack,
    ImportPlugin,
    AlarmSound,
}

/// Navigation asked for by a view.
pub enum Request {
    Gallery,
    Create,
    Edit(CharacterEntry),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum View {
    Gallery,
    Extensions,
    Editor,
    Creator,
    Link,
    Games,
    QualityOfLife,
    Performance,
    Settings,
}

/// Store only navigation, never drafts, link credentials or arbitrary paths.
#[derive(serde::Serialize, serde::Deserialize)]
struct Resume {
    view: View,
    character: Option<String>,
}

impl Resume {
    fn take(path: &std::path::Path) -> Option<Self> {
        let bytes = std::fs::read(path).ok()?;
        std::fs::remove_file(path).ok()?;
        serde_json::from_slice(&bytes).ok()
    }
}

const RESUME_FILE: &str = ".chibi-studio-resume.json";

/// Sends events to the window from any thread.
#[derive(Clone)]
struct Remote {
    ctx: egui::Context,
    tx: Sender<Event>,
    #[cfg(target_os = "windows")]
    hwnd: isize,
}

impl Remote {
    fn send(&self, event: Event) {
        let _ = self.tx.send(event);
        self.ctx.request_repaint();
    }

    fn show(&self) {
        // Windows never repaints a hidden window, so `Event::Show` alone would stay
        // unread; make the window visible first.
        #[cfg(target_os = "windows")]
        unsafe {
            use windows::Win32::Foundation::HWND;
            use windows::Win32::UI::WindowsAndMessaging::{ShowWindowAsync, SW_SHOW};
            let _ = ShowWindowAsync(HWND(self.hwnd as *mut _), SW_SHOW);
        }
        self.send(Event::Show);
    }
}

struct Toast {
    text: String,
    error: bool,
    until: Instant,
}

fn load_active_theme(
    characters_dir: &std::path::Path,
    settings: &Settings,
) -> Option<CharacterThemeManifest> {
    if let Some(pack_id) = settings
        .active_theme_pack
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if let Some(installed) =
            chibi_companion::theme_packs::load_theme_pack(&chibi_companion::theme_packs::themes_dir(), pack_id)
        {
            return Some(installed.manifest.theme);
        }
        if let Some(builtin) = chibi_companion::theme_packs::builtin_catalog()
            .into_iter()
            .find(|t| t.id == pack_id)
        {
            return Some(builtin.theme);
        }
    }
    load_character_theme(characters_dir, &settings.active_character)
}

fn load_character_theme(characters_dir: &std::path::Path, active_id: &str) -> Option<CharacterThemeManifest> {
    let dir = characters_dir.join(active_id);
    if !dir.is_dir() {
        return None;
    }
    load_manifest(&dir, active_id).theme
}

fn load_active_theme_font(
    characters_dir: &std::path::Path,
    settings: &Settings,
    theme: Option<&CharacterThemeManifest>,
) -> Option<Vec<u8>> {
    if let Some(pack_id) = settings
        .active_theme_pack
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let installed = chibi_companion::theme_packs::load_theme_pack(
            &chibi_companion::theme_packs::themes_dir(),
            pack_id,
        )?;
        let path = installed.font_path()?;
        let meta = std::fs::metadata(&path).ok()?;
        if meta.len() > 2 * 1024 * 1024 {
            return None;
        }
        return std::fs::read(&path).ok();
    }
    let rel = theme?.font.as_deref()?.trim();
    if rel.is_empty() || rel.contains("..") || rel.starts_with('/') || rel.contains('\\') {
        return None;
    }
    let path = characters_dir.join(&settings.active_character).join(rel);
    let meta = std::fs::metadata(&path).ok()?;
    if meta.len() > 2 * 1024 * 1024 {
        return None;
    }
    std::fs::read(&path).ok()
}

fn apply_active_theme(
    ctx: &egui::Context,
    characters_dir: &std::path::Path,
    settings: &Settings,
    theme: Option<&CharacterThemeManifest>,
    include_japanese: bool,
) {
    let use_custom = settings.active_theme_pack.is_some() || settings.use_character_theme;
    let palette = resolve_palette(settings.theme, use_custom, theme);
    let (radius, font) = if use_custom {
        let r = theme.and_then(|t| t.corner_radius);
        let f = load_active_theme_font(characters_dir, settings, theme);
        (r, f)
    } else {
        (None, None)
    };
    theme_bridge::apply_theme(ctx, palette, radius, font, include_japanese);
}

/// State and services shared by every view.
pub struct Cx {
    remote: Remote,
    pub settings: Settings,
    pub characters_dir: PathBuf,
    pub active_character_theme: Option<CharacterThemeManifest>,
    pub request: Option<Request>,
    pub gallery_dirty: bool,
    pub updates: UpdateMonitor,
    /// Whether the What's New window is open.
    pub whats_new: bool,
    /// Whether Japanese text has been shown, so its font must stay loaded.
    japanese_font: bool,
    toasts: Vec<Toast>,
    /// Label of the running background task or open dialog; one at a time.
    busy: Option<&'static str>,
}

impl Cx {
    pub fn palette(&self) -> ThemePalette {
        let use_custom =
            self.settings.active_theme_pack.is_some() || self.settings.use_character_theme;
        resolve_palette(
            self.settings.theme,
            use_custom,
            self.active_character_theme.as_ref(),
        )
    }

    pub fn refresh_character_theme(&mut self) {
        let prev = self.palette();
        let prev_font = self
            .active_character_theme
            .as_ref()
            .and_then(|t| t.font.clone());
        self.active_character_theme = load_active_theme(&self.characters_dir, &self.settings);
        let next = self.palette();
        let next_font = self
            .active_character_theme
            .as_ref()
            .and_then(|t| t.font.clone());
        if next != prev || next_font != prev_font {
            let jp = self.japanese_font || i18n::current() == i18n::Lang::Ja;
            apply_active_theme(
                &self.remote.ctx,
                &self.characters_dir,
                &self.settings,
                self.active_character_theme.as_ref(),
                jp,
            );
        }
    }

    pub fn is_busy(&self) -> bool {
        self.busy.is_some()
    }

    pub fn toast(&mut self, text: impl Into<String>) {
        self.push_toast(text.into(), false, 4);
    }

    pub fn error(&mut self, text: impl Into<String>) {
        self.push_toast(text.into(), true, 9);
    }

    fn push_toast(&mut self, text: String, error: bool, secs: u64) {
        self.toasts.push(Toast {
            text,
            error,
            until: Instant::now() + Duration::from_secs(secs),
        });
    }

    /// Returns whether the change was saved; failures are shown to the user.
    pub fn update_settings(&mut self, edit: impl FnOnce(&mut Settings)) -> bool {
        match Settings::update(edit) {
            Ok(settings) => {
                self.set_settings(settings);
                true
            }
            Err(e) => {
                self.error(e);
                false
            }
        }
    }

    fn set_settings(&mut self, settings: Settings) {
        let prev_palette = self.palette();
        let prev_use_char = self.settings.use_character_theme;
        let prev_char = self.settings.active_character.clone();
        let prev_pack = self.settings.active_theme_pack.clone();
        if settings.language != self.settings.language {
            i18n::set_language(settings.language);
        }
        if settings.active_character != self.settings.active_character
            || settings.active_theme_pack != self.settings.active_theme_pack
        {
            self.active_character_theme = load_active_theme(&self.characters_dir, &settings);
        }
        self.updates.set_config((&settings).into());
        self.settings = settings;
        let next_palette = self.palette();
        if next_palette != prev_palette
            || self.settings.use_character_theme != prev_use_char
            || self.settings.active_character != prev_char
            || self.settings.active_theme_pack != prev_pack
        {
            let jp = self.japanese_font || i18n::current() == i18n::Lang::Ja;
            apply_active_theme(
                &self.remote.ctx,
                &self.characters_dir,
                &self.settings,
                self.active_character_theme.as_ref(),
                jp,
            );
        }
    }

    pub fn launch_companion(&mut self) {
        self.background(LAUNCHING, || {
            let text = |launched| match launched {
                true => tr("¡Aquí está tu chibi!").to_string(),
                false => tr("Tu chibi ya está en pantalla").to_string(),
            };
            Event::Companion(process::ensure_companion().map(text))
        });
    }

    /// Makes a character the active one and puts it on screen right away.
    pub fn activate(&mut self, id: &str, name: &str) {
        let (id, name) = (id.to_string(), name.to_string());
        if self.update_settings(|s| s.set_primary_character(&id)) {
            self.background(LAUNCHING, move || {
                let shown = process::replace_companion(&id);
                Event::Companion(shown.map(|_| trf("{0} ya está en pantalla", &[&name])))
            });
        }
    }

    fn import_pack(&mut self, path: PathBuf) {
        let dir = self.characters_dir.clone();
        self.background(tr("Importando personaje…"), move || {
            Event::Imported(chibipack::import_chibipack(&path, &dir))
        });
    }

    pub fn background(
        &mut self,
        label: &'static str,
        work: impl FnOnce() -> Event + Send + 'static,
    ) {
        if self.is_busy() {
            return;
        }
        self.busy = Some(label);
        let remote = self.remote.clone();
        std::thread::spawn(move || remote.send(work()));
    }

    /// Waits for a native dialog off the UI thread, keeping the window responsive.
    pub fn pick(
        &mut self,
        purpose: Purpose,
        dialog: impl Future<Output = Option<rfd::FileHandle>> + Send + 'static,
    ) {
        self.background(tr("Esperando el diálogo de archivos…"), move || {
            let picked = pollster::block_on(dialog);
            Event::Picked(purpose, picked.map(|f| f.path().to_path_buf()))
        });
    }

    pub fn export_dialog(&mut self, entry: &CharacterEntry) {
        let dialog = rfd::AsyncFileDialog::new()
            .set_title(tr("Exportar personaje"))
            .add_filter("Chibi pack", &[chibipack::EXTENSION])
            .set_file_name(format!("{}.{}", entry.id, chibipack::EXTENSION));
        self.pick(Purpose::ExportPack(entry.dir.clone()), dialog.save_file());
    }
}

pub fn image_dialog() -> rfd::AsyncFileDialog {
    rfd::AsyncFileDialog::new()
        .set_title(tr("Elegir imagen"))
        .add_filter(tr("Imágenes"), &["png", "jpg", "jpeg", "webp"])
}

pub fn pose_stem(key: SpriteKey) -> &'static str {
    let found = SpriteKey::ALL.iter().find(|(k, _)| *k == key);
    found.map(|(_, stem)| *stem).unwrap_or("idle")
}

pub fn pose_label(key: SpriteKey) -> &'static str {
    match key {
        SpriteKey::Idle => tr("Reposo (idle)"),
        SpriteKey::Blink => tr("Parpadeo"),
        SpriteKey::SittingIdle => tr("Sentado"),
        SpriteKey::Wave => tr("Saludo"),
        SpriteKey::Walk => tr("Caminar"),
        SpriteKey::Run => tr("Correr"),
        SpriteKey::Happy => tr("Feliz"),
        SpriteKey::Jump => tr("Salto"),
        SpriteKey::Wink => tr("Guiño"),
        SpriteKey::Shy => tr("Tímido"),
        SpriteKey::Pout => tr("Puchero"),
        SpriteKey::Angry => tr("Enfadado"),
        SpriteKey::Surprised => tr("Sorpresa"),
        SpriteKey::Cry => tr("Llanto"),
        SpriteKey::Sleep => tr("Dormir"),
        SpriteKey::Relax => tr("Relax"),
        SpriteKey::Drinking => tr("Beber"),
        SpriteKey::Snack => tr("Merienda"),
        SpriteKey::Drag => tr("Arrastrado"),
        SpriteKey::Fall => tr("Caída"),
        SpriteKey::Climb => tr("Trepar"),
        SpriteKey::Music => tr("Música"),
        SpriteKey::MusicHype => tr("Música intensa"),
        SpriteKey::Popcorn => tr("Palomitas"),
        SpriteKey::Study => tr("Estudio"),
        SpriteKey::Curious => tr("Curioso"),
        SpriteKey::Peek => tr("Espiar"),
        SpriteKey::Gaming => tr("Gamer"),
        SpriteKey::Dance => tr("Baile"),
        SpriteKey::HardLand => tr("Caída alta"),
    }
}

enum Leave {
    Minimize,
    Close,
    Quit(TcpStream),
}

struct StudioApp {
    pending: Option<Leave>,
    cx: Cx,
    events: Receiver<Event>,
    view: View,
    gallery: views::gallery::Gallery,
    extensions: views::extensions::Extensions,
    editor: views::editor::Editor,
    creator: views::creator::Creator,
    link: views::chibi_link::ChibiLink,
    games: views::games::GamesView,
    qol: views::qol::QualityOfLife,
    performance: views::performance::Performance,
    installer: SelfUpdater,
    /// Release already installed (or tried) without asking.
    auto_tried: String,
    /// The installation in progress was not started by a click.
    auto_installing: bool,
    force_quit: bool,
    was_focused: bool,
    about_open: bool,
    was_minimized: bool,
    welcome_open: bool,
    welcome_nickname: String,
    tour_step: Option<usize>,
}

impl StudioApp {
    fn new(cc: &eframe::CreationContext<'_>, listener: Option<TcpListener>) -> Self {
        let settings = Settings::load();
        let characters_dir = resolve_characters_dir();
        let active_character_theme = load_active_theme(&characters_dir, &settings);
        let japanese_font = i18n::current() == i18n::Lang::Ja;
        apply_active_theme(
            &cc.egui_ctx,
            &characters_dir,
            &settings,
            active_character_theme.as_ref(),
            japanese_font,
        );

        let (tx, events) = channel();
        let remote = Remote {
            ctx: cc.egui_ctx.clone(),
            tx,
            #[cfg(target_os = "windows")]
            hwnd: window_handle(cc),
        };
        if let Some(listener) = listener {
            let remote = remote.clone();
            std::thread::spawn(move || {
                for connection in listener.incoming().flatten() {
                    if asks_to_quit(&connection) {
                        remote.send(Event::Quit(connection));
                    } else {
                        remote.show();
                    }
                }
            });
        }
        let updates = {
            let remote = remote.clone();
            UpdateMonitor::start((&settings).into(), move |status, fresh| {
                if *status == UpdateStatus::Checking {
                    remote.send(Event::CheckExtensions);
                }
                if let Some(info) = fresh {
                    let dismissed = Settings::load().dismissed_update_version;
                    let running = process::is_companion_running();
                    if choose_announcer(&info.tag, &dismissed, running) == Announcer::Desktop {
                        let body = trf("Nueva versión {0} disponible", &[&info.tag]);
                        notify_os_update("Chibi Companion", &body);
                    }
                }
                remote.send(Event::UpdateStatus);
            })
        };

        let welcome_open = settings.needs_nickname_welcome();
        let tour_step = (!settings.tour_done).then_some(0);
        let welcome_nickname = if settings
            .chibi_link
            .nickname
            .trim()
            .eq_ignore_ascii_case("Mi Chibi")
        {
            String::new()
        } else {
            settings.chibi_link.nickname.clone()
        };

        let mut view = View::Gallery;
        let mut editor = views::editor::Editor::default();
        if let Some(resume) = Resume::take(&process::runtime_file(RESUME_FILE))
            .filter(|_| settings.release_studio_on_minimize)
        {
            view = resume.view;
            if let Some(id) = resume.character {
                let entry = chibi_companion::character::discover_characters(&characters_dir)
                    .into_iter()
                    .find(|e| e.id == id);
                if !entry.is_some_and(|e| editor.open(e).is_ok()) {
                    view = View::Gallery;
                }
            }
        }

        Self {
            link: views::chibi_link::ChibiLink::new(&settings.chibi_link),
            games: views::games::GamesView::default(),
            qol: Default::default(),
            performance: views::performance::Performance::new(&settings),
            cx: Cx {
                remote,
                settings,
                characters_dir,
                active_character_theme,
                request: None,
                gallery_dirty: true,
                updates,
                whats_new: false,
                japanese_font,
                toasts: Vec::new(),
                busy: None,
            },
            events,
            view,
            pending: None,
            about_open: false,
            was_minimized: false,
            gallery: Default::default(),
            extensions: Default::default(),
            editor,
            creator: Default::default(),
            installer: SelfUpdater::default(),
            auto_tried: String::new(),
            auto_installing: false,
            force_quit: false,
            was_focused: true,
            welcome_open,
            welcome_nickname,
            tour_step,
        }
    }

    /// The companion and the tray can change settings behind this window's back.
    fn reload_settings(&mut self) {
        let fresh = Settings::load();
        self.performance
            .sync(&self.cx.settings.performance, &fresh.performance);
        self.link
            .sync(&self.cx.settings.chibi_link, &fresh.chibi_link);
        self.cx.set_settings(fresh);
    }

    fn handle_event(&mut self, ctx: &egui::Context, event: Event) {
        let cx = &mut self.cx;
        if !matches!(
            event,
            Event::Show | Event::Quit(_) | Event::UpdateStatus | Event::CheckExtensions
                | Event::LinkSent { .. }
        ) {
            cx.busy = None;
        }
        match event {
            Event::Show => {
                self.was_minimized = true;
                // Another launch may have just imported a pack.
                cx.gallery_dirty = true;
                ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(ViewportCommand::Focus);
            }
            Event::Quit(stream) => self.request_leave(ctx, Leave::Quit(stream)),
            Event::UpdateStatus | Event::Picked(_, None) => {}
            Event::CheckExtensions => {
                let auto = may_auto_update(&cx.settings).then(|| {
                    let mut held = cx.settings.held_characters.clone();
                    if self.editor.has_unsaved_changes() {
                        held.extend(self.editor.character_id().map(str::to_owned));
                    }
                    held
                });
                self.extensions.refresh_catalogs(cx, auto, ctx.clone());
            }
            Event::Picked(purpose, Some(path)) => self.picked(purpose, path),
            Event::Imported(Ok(meta)) => {
                cx.gallery_dirty = true;
                cx.toast(trf("{0} importado como «{1}»", &[&meta.name, &meta.id]));
            }
            Event::Exported(Ok(path)) => cx.toast(trf("Guardado en {0}", &[&path.display()])),
            Event::Companion(Ok(text)) => cx.toast(text),
            Event::Imported(Err(e)) | Event::Exported(Err(e)) | Event::Companion(Err(e)) => {
                cx.error(e)
            }
            Event::SpriteSaved {
                id,
                pose,
                as_frame,
                result,
            } => match result {
                Ok(rel) => {
                    cx.gallery_dirty = true;
                    cx.toast(trf("Imagen guardada en {0}", &[&rel]));
                    self.editor.sprite_saved(&id, pose, rel, as_frame);
                    self.editor.save_changes(cx);
                }
                Err(e) => cx.error(e),
            },
            Event::DraftReady(result) => self.creator.draft_ready(cx, result),
            Event::LinkSent { room, message, result } => self.link.send_finished(cx, room, message, result),
            Event::LlmProbed(res) => {
                self.performance.apply_llm_probe(res, cx);
            }
            Event::LlmModelsLoaded(id, catalog, result) => {
                self.performance.apply_llm_models(id, catalog, result);
            }
            Event::ZonePicked(Some(zone)) => {
                if cx.update_settings(|s| {
                    s.movement_mode = chibi_companion::config::MovementMode::CustomZone;
                    s.movement_zone = zone;
                    s.auto_move = true;
                }) {
                    let w = (zone.right - zone.left).abs();
                    let h = (zone.bottom - zone.top).abs();
                    cx.toast(trf("Zona invisible guardada ({0}×{1} px)", &[&w, &h]));
                }
            }
            Event::ZonePicked(None) => {}
        }
    }

    fn picked(&mut self, purpose: Purpose, path: PathBuf) {
        let cx = &mut self.cx;
        match purpose {
            Purpose::ImportPack => cx.import_pack(path),
            Purpose::ExportPack(char_dir) => {
                cx.background(tr("Exportando personaje…"), move || {
                    // The dialog already asked about replacing `path`, so the extension is
                    // only added when that cannot hit a different existing file.
                    let with_ext = path.with_extension(chibipack::EXTENSION);
                    let path = if path.extension().is_none() && !with_ext.exists() {
                        with_ext
                    } else {
                        path
                    };
                    Event::Exported(chibipack::export_chibipack(&char_dir, &path).map(|_| path))
                })
            }
            Purpose::EditorSprite { pose, frame } => {
                self.editor.import_image(cx, pose, frame, path)
            }
            Purpose::CreatorFolder => self.creator.folder_picked(cx, &path),
            Purpose::CreatorPose(pose) => self.creator.image_picked(pose, path),
            Purpose::CreatorThemeFont => self.creator.theme_font_picked(path),
            Purpose::ImportThemePack => {
                match chibi_companion::theme_packs::import_theme_pack(
                    &path,
                    &chibi_companion::theme_packs::themes_dir(),
                ) {
                    Ok(manifest) => {
                        let id = manifest.id.clone();
                        let name = manifest.name.clone();
                        cx.update_settings(|s| s.active_theme_pack = Some(id.clone()));
                        cx.toast(trf("Tema «{0}» importado y activado", &[&name]));
                    }
                    Err(e) => cx.error(e),
                }
            }
            Purpose::ImportSoundPack => {
                match chibi_companion::sound_packs::import_sound_pack(
                    &path,
                    &chibi_companion::sound_packs::sound_packs_dir(),
                ) {
                    Ok(manifest) => {
                        let id = manifest.id.clone();
                        let name = manifest.name.clone();
                        cx.update_settings(|s| s.active_sound_pack = Some(id.clone()));
                        cx.toast(trf("Pack de sonidos «{0}» importado y activado", &[&name]));
                    }
                    Err(e) => cx.error(e),
                }
            }
            Purpose::ImportPlugin => {
                match chibi_companion::plugin_host::import_plugin(
                    &path,
                    &chibi_companion::plugin_host::plugins_dir(),
                ) {
                    Ok(manifest) => {
                        let id = manifest.id.clone();
                        let name = manifest.name.clone();
                        cx.update_settings(|s| {
                            if !s.enabled_plugins.iter().any(|p| p == &id) {
                                s.enabled_plugins.push(id.clone());
                            }
                        });
                        cx.toast(trf("Plugin «{0}» importado y activado", &[&name]));
                    }
                    Err(e) => cx.error(e),
                }
            }
            Purpose::AlarmSound => views::performance::alarm_picked(cx, &path),
        }
    }

    fn pending_changes(&self) -> Vec<View> {
        let mut changes = Vec::new();
        if self
            .performance
            .has_unsaved_changes(&self.cx.settings.performance)
        {
            changes.push(View::Performance);
        }
        if self.link.config_changed(&self.cx.settings.chibi_link) {
            changes.push(View::Link);
        }
        if self.editor.has_unsaved_changes() {
            changes.push(View::Editor);
        }
        changes
    }

    fn request_leave(&mut self, ctx: &egui::Context, action: Leave) {
        if self.force_quit {
            return;
        }
        self.flush_view_settings(ctx);
        if self.performance.has_unsaved_changes(&self.cx.settings.performance) {
            self.performance.save(&mut self.cx);
        }
        self.editor.save_changes(&mut self.cx);
        if self.pending.is_some() || !self.pending_changes().is_empty() {
            self.pending.get_or_insert(action);
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
            return;
        }
        self.complete_leave(ctx, action);
    }

    fn complete_leave(&mut self, ctx: &egui::Context, action: Leave) {
        if matches!(action, Leave::Minimize) {
            if !self.release_on_minimize(ctx) {
                self.was_minimized = true;
                ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
            }
            return;
        }
        if self.creator.has_unsaved_changes() {
            self.view = View::Creator;
            self.cx
                .error(tr("Guarda o descarta los cambios antes de cerrar"));
        } else if let Some(label) = self.cx.busy.filter(|label| *label != LAUNCHING) {
            self.cx
                .error(trf("Todavía no se puede cerrar: {0}", &[&label]));
        } else if !self.update_blocks_closing() {
            if let Leave::Quit(mut stream) = action {
                let _ = stream.write_all(b"ok");
            }
            self.close_for_good(ctx);
            return;
        }
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
    }

    fn confirm_leave(&mut self, ctx: &egui::Context) {
        let Some(action) = &self.pending else { return };
        let changes = self.pending_changes();
        let question = match action {
            Leave::Minimize => tr("¿Quieres guardar los cambios antes de minimizar Studio?"),
            Leave::Close => tr("¿Quieres guardar los cambios antes de cerrar Studio?"),
            Leave::Quit(_) => tr("¿Quieres guardar los cambios antes de salir de la aplicación?"),
        };
        let p = self.cx.palette();
        let mut cancel = false;
        let modal = egui::Modal::new("confirm_leave".into())
            .frame(widgets::card(&p).inner_margin(egui::Margin::same(24)))
            .show(ctx, |ui| {
                ui.set_width(420.0);
                ui.heading(tr("Cambios sin guardar"));
                ui.add_space(8.0);
                ui.label(question);
                for view in &changes {
                    let name = match view {
                        View::Performance => tr("Rendimiento"),
                        View::Link => "Chibi Link",
                        View::Editor => tr("Editor"),
                        _ => continue,
                    };
                    muted(ui, &p, format!("• {name}"));
                }
                ui.add_space(12.0);
                ui.horizontal_wrapped(|ui| {
                    if primary(ui, &p, tr("Guardar cambios")).clicked() {
                        Some(true)
                    } else if ui.button(tr("Descartar")).clicked() {
                        Some(false)
                    } else {
                        if ui.button(tr("Cancelar")).clicked() {
                            cancel = true;
                        }
                        None
                    }
                })
                .inner
            });
        if cancel || modal.should_close() {
            self.pending = None;
            return;
        }
        let Some(save) = modal.inner else { return };
        let action = self.pending.take().unwrap();
        for view in changes {
            let cx = &mut self.cx;
            let enabled = cx.settings.chibi_link.enabled;
            if save {
                let saved = match view {
                    View::Performance => self.performance.save(cx),
                    View::Link => self.link.save(cx, enabled),
                    View::Editor => self.editor.save_changes(cx),
                    _ => false,
                };
                if !saved {
                    self.view = view;
                    return;
                }
            } else {
                match view {
                    View::Performance => self.performance.discard(&cx.settings),
                    View::Link => self.link.discard_config(&cx.settings.chibi_link),
                    View::Editor => self.editor.discard_changes(),
                    _ => {}
                }
            }
        }
        self.complete_leave(ctx, action);
    }

    /// Ends the process, with nothing left to save.
    fn close_for_good(&mut self, ctx: &egui::Context) {
        self.force_quit = true;
        ctx.send_viewport_cmd(ViewportCommand::Close);
        // Closing takes one more frame, and Wayland gives none to a minimized window: the
        // main thread stays blocked inside the graphics driver, whose exit handlers would
        // block too.
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_secs(2));
            #[cfg(unix)]
            unsafe {
                libc::_exit(0)
            };
            #[cfg(not(unix))]
            std::process::exit(0);
        });
    }

    fn release_on_minimize(&mut self, ctx: &egui::Context) -> bool {
        if self.force_quit
            || !self.cx.settings.release_studio_on_minimize
            || !self.can_restart()
            || self.installer.is_working()
            || self.welcome_open
            || self.extensions.has_pending_work()
            || self.link.has_unsaved_changes(&self.cx.settings.chibi_link)
            || !process::is_companion_running()
        {
            return false;
        }
        let resume = Resume {
            view: self.view,
            character: if self.view == View::Editor {
                self.editor.character_id().map(str::to_owned)
            } else {
                None
            },
        };
        let Ok(bytes) = serde_json::to_vec(&resume) else {
            return false;
        };
        if write_atomic(&process::runtime_file(RESUME_FILE), &bytes).is_err() {
            return false;
        }
        self.force_quit = true;
        ctx.send_viewport_cmd(ViewportCommand::Close);
        true
    }

    fn flush_view_settings(&mut self, ctx: &egui::Context) {
        match self.view {
            View::Link => self.link.flush(&mut self.cx),
            View::Settings => self.performance.flush_llm(&mut self.cx),
            View::QualityOfLife => self.qol.flush(&mut self.cx),
            View::Games => self.games.flush(ctx, &mut self.cx),
            _ => {}
        }
    }

    fn sidebar(&mut self, ctx: &egui::Context) {
        let p = self.cx.palette();
        egui::SidePanel::left("sidebar")
            .exact_width(206.0)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(color(p.surface))
                    .inner_margin(egui::Margin::symmetric(12, 20)),
            )
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("Chibi Studio")
                            .size(20.0)
                            .color(color(p.accent)),
                    );
                });
                ui.add_space(14.0);
                let icon_style = if self.cx.settings.use_character_theme {
                    self.cx
                        .active_character_theme
                        .as_ref()
                        .map(|t| t.icon_style)
                        .unwrap_or_default()
                } else {
                    chibi_companion::theme::ThemeIconStyle::Default
                };
                let ext_updates = self.extensions.pending_updates().len();
                for (view, icon, text) in [
                    (View::Gallery, Icon::Gallery, tr("Galería")),
                    (View::Extensions, Icon::Extensions, tr("Extensiones")),
                    (View::Editor, Icon::Editor, tr("Editor")),
                    (View::Creator, Icon::Creator, tr("Crear personaje")),
                    (View::Link, Icon::Link, "Chibi Link"),
                    (View::Games, Icon::Games, tr("Juegos")),
                    (View::QualityOfLife, Icon::QualityOfLife, tr("Calidad de vida")),
                    (View::Performance, Icon::Performance, tr("Rendimiento")),
                    (View::Settings, Icon::Settings, tr("Ajustes")),
                ] {
                    let resp = nav_item(ui, &p, icon, icon_style, text, self.view == view);
                    if view == View::Extensions && ext_updates > 0 {
                        let r = resp.rect;
                        let badge_rect = egui::Rect::from_center_size(
                            egui::pos2(r.right() - 18.0, r.center().y),
                            egui::vec2(22.0, 18.0),
                        );
                        let (bg_c, fg_c) = if self.view == view {
                            (color(p.accent_text), color(p.accent))
                        } else {
                            (color(p.accent), color(p.accent_text))
                        };
                        ui.painter().rect_filled(badge_rect, 9.0, bg_c);
                        ui.painter().text(
                            badge_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            ext_updates.to_string(),
                            egui::FontId::proportional(11.0),
                            fg_c,
                        );
                    }
                    if resp.clicked() {
                        if view != self.view {
                            self.flush_view_settings(ctx);
                        }
                        self.view = view;
                    }
                }
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    if nav_item(
                        ui,
                        &p,
                        Icon::Info,
                        icon_style,
                        tr("Información"),
                        self.about_open,
                    )
                    .clicked()
                    {
                        self.about_open = true;
                    }
                    if self.cx.settings.release_studio_on_minimize
                        && nav_item(
                            ui,
                            &p,
                            Icon::Minimize,
                            icon_style,
                            tr("Minimizar Studio"),
                            false,
                        )
                        .clicked()
                    {
                        self.request_leave(ctx, Leave::Minimize);
                    }
                    if let Some(label) = self.cx.busy {
                        muted(ui, &p, tr(label));
                    }
                });
            });
    }

    fn about(&mut self, ctx: &egui::Context) {
        if !self.about_open {
            return;
        }
        let p = self.cx.palette();
        let modal = egui::Modal::new("about".into())
            .frame(widgets::card(&p).inner_margin(egui::Margin::same(24)))
            .show(ctx, |ui| {
                ui.set_width(360.0);
                ui.heading("Chibi Companion");
                ui.add_space(10.0);
                egui::Grid::new("app_details")
                    .spacing([22.0, 9.0])
                    .show(ui, |ui| {
                        for (label, value) in [
                            (tr("Versión"), format!("v{CURRENT_VERSION}")),
                            (tr("Autores"), "Vasitos Corp".to_owned()),
                            (tr("Creador"), "AagneyLenis".to_owned()),
                            (tr("Licencia"), "MIT".to_owned()),
                            (
                                tr("Sistema"),
                                format!("{} · {}", std::env::consts::OS, std::env::consts::ARCH),
                            ),
                        ] {
                            muted(ui, &p, label);
                            ui.label(value);
                            ui.end_row();
                        }
                    });
                ui.add_space(12.0);
                ui.separator();
                ui.horizontal(|ui| {
                    ui.hyperlink_to(
                        tr("Sitio web"),
                        "https://vasitos.github.io/chibi-companion/",
                    );
                    ui.hyperlink_to(
                        tr("Código fuente"),
                        "https://github.com/Vasitos/chibi-companion",
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        primary(ui, &p, tr("Entendido")).clicked()
                    })
                    .inner
                })
                .inner
            });
        if modal.inner || modal.should_close() {
            self.about_open = false;
        }
    }

    fn extension_update_banner(&mut self, ctx: &egui::Context) {
        if self.view == View::Extensions || !self.extensions.banner_visible() {
            return;
        }
        let updates = self.extensions.pending_updates();
        let headline = if updates.len() == 1 {
            let (name, cur, next) = &updates[0];
            trf(
                "Actualización disponible para «{0}» (v{1} → v{2})",
                &[name, cur, next],
            )
        } else {
            trf(
                "Hay {0} actualizaciones de personajes disponibles",
                &[&updates.len()],
            )
        };
        let p = self.cx.palette();
        let mut go_extensions = false;
        let mut dismiss = false;
        egui::TopBottomPanel::top("extension_update_banner")
            .frame(
                egui::Frame::new()
                    .fill(color(p.surface))
                    .stroke(egui::Stroke::new(1.0_f32, color(p.accent)))
                    .inner_margin(egui::Margin::symmetric(20, 10)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(headline).strong().color(color(p.text)));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(tr("Cerrar")).clicked() {
                            dismiss = true;
                        }
                        if primary(ui, &p, tr("Ir a Extensiones")).clicked() {
                            go_extensions = true;
                        }
                    });
                });
            });
        if go_extensions {
            self.view = View::Extensions;
        } else if dismiss {
            self.extensions.dismiss_banner();
        }
    }

    /// A download nobody asked for can be dropped; it is tried again later.
    fn update_blocks_closing(&self) -> bool {
        let droppable = matches!(
            self.installer.state(),
            InstallState::Downloading(_) | InstallState::Verifying
        );
        self.installer.is_working() && !(self.auto_installing && droppable)
    }

    fn auto_install(&mut self) {
        if !PUBLISHED_BUILD || self.installer.is_working() {
            return;
        }
        let UpdateStatus::Available(info) = self.cx.updates.status() else {
            return;
        };
        if self.auto_tried == info.tag {
            return;
        }
        if let Some(package) = auto_package(&self.cx.settings, &info) {
            self.auto_tried = info.tag;
            self.auto_installing = true;
            let remote = self.cx.remote.clone();
            self.installer
                .start_for_later(package, move || remote.send(Event::UpdateStatus));
        }
    }

    fn update_banner(&mut self, ctx: &egui::Context) {
        let UpdateStatus::Available(info) = self.cx.updates.status() else {
            return;
        };
        let working = self.installer.is_working();
        if info.tag == self.cx.settings.dismissed_update_version && !working {
            return;
        }
        let p = self.cx.palette();
        egui::TopBottomPanel::top("update_banner")
            .frame(
                egui::Frame::new()
                    .fill(color(p.hover))
                    .inner_margin(egui::Margin::symmetric(22, 12)),
            )
            .show(ctx, |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !working {
                        self.update_buttons(ui, &info);
                    }
                    ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                        self.update_progress(ui, &info);
                    });
                });
            });
    }

    fn update_buttons(&mut self, ui: &mut egui::Ui, info: &UpdateInfo) {
        let p = self.cx.palette();
        if self.installer.state() == InstallState::Ready {
            if primary(ui, &p, tr("Reiniciar ahora")).clicked() {
                self.installer.restart();
                ui.ctx().request_repaint();
            }
            if ui.link(tr("Notas de la versión")).clicked() {
                self.open_release(&info.html_url);
            }
            return;
        }
        // Without a package for this system, the release page is the only way.
        let text = match info.package {
            Some(_) => tr("Actualizar ahora"),
            None => tr("Descargar"),
        };
        if primary(ui, &p, text).clicked() {
            match &info.package {
                Some(package) => {
                    let remote = self.cx.remote.clone();
                    self.auto_installing = false;
                    self.installer.start(Package::clone(package), move || {
                        remote.send(Event::UpdateStatus)
                    });
                }
                None => self.open_release(&info.html_url),
            }
        }
        if ui.button(tr("Ignorar esta versión")).clicked() {
            let tag = info.tag.clone();
            self.cx
                .update_settings(|s| s.dismissed_update_version = tag);
        }
        if info.package.is_some() && ui.link(tr("Notas de la versión")).clicked() {
            self.open_release(&info.html_url);
        }
    }

    fn open_release(&mut self, url: &str) {
        if let Err(e) = open_release_page(url) {
            self.cx.error(e);
        }
    }

    fn update_progress(&self, ui: &mut egui::Ui, info: &UpdateInfo) {
        let p = self.cx.palette();
        ui.spacing_mut().item_spacing.y = 4.0;
        let state = self.installer.state();
        let (headline, detail) = match &state {
            InstallState::Idle => (
                trf("Nueva versión {0} disponible", &[&info.tag]),
                release_summary(&info.title, &info.notes, &info.tag),
            ),
            InstallState::Downloading(percent) => (
                trf("Descargando {0}… {1} %", &[&info.tag, &percent]),
                String::new(),
            ),
            InstallState::Verifying => (tr("Verificando la descarga…").into(), String::new()),
            InstallState::Installing => (tr("Instalando…").into(), String::new()),
            InstallState::Ready => (
                trf("{0} está lista", &[&info.tag]),
                tr("Se usará la próxima vez que abras la app").into(),
            ),
            InstallState::Restarting if self.can_restart() => {
                (tr("Reiniciando…").into(), String::new())
            }
            InstallState::Restarting => (
                trf("{0} está lista", &[&info.tag]),
                tr("Se reiniciará cuando guardes o descartes los cambios del editor").into(),
            ),
            InstallState::Error(e) => (tr("No se pudo actualizar").into(), e.clone()),
        };
        ui.label(headline);
        if let InstallState::Downloading(percent) = state {
            let bar = egui::ProgressBar::new(f32::from(percent) / 100.0).desired_height(6.0);
            ui.add(bar.fill(color(p.accent)));
        }
        if !detail.is_empty() {
            let is_error = matches!(state, InstallState::Error(_));
            let tint = if is_error {
                theme_bridge::danger(&p)
            } else {
                color(p.text_muted)
            };
            let label = egui::Label::new(RichText::new(detail).small().color(tint));
            ui.add(if is_error {
                label.wrap()
            } else {
                label.truncate()
            });
        }
    }

    fn can_restart(&self) -> bool {
        !self.cx.is_busy()
            && self.pending.is_none()
            && self.pending_changes().is_empty()
            && !self.creator.has_unsaved_changes()
    }

    /// Hands over to the freshly installed version once nothing would be lost.
    fn finish_update(&mut self, ctx: &egui::Context) {
        if self.force_quit
            || self.installer.state() != InstallState::Restarting
            || !self.can_restart()
        {
            return;
        }
        match self.installer.relaunch() {
            Ok(()) => self.close_for_good(ctx),
            Err(e) => self.cx.error(e),
        }
    }

    /// What changed in this version, opened after an update or from the settings.
    fn whats_new(&mut self, ctx: &egui::Context) {
        if !self.cx.whats_new {
            return;
        }
        let p = self.cx.palette();
        let notes = release_notes(i18n::current());
        let mut open_page = false;
        let modal = egui::Modal::new("whats_new".into())
            .frame(widgets::card(&p).inner_margin(egui::Margin::same(24)))
            .show(ctx, |ui| {
                ui.set_width(520.0);
                ui.horizontal(|ui| {
                    ui.heading(&notes.title);
                    widgets::badge(ui, &format!("v{CURRENT_VERSION}"), color(p.accent));
                });
                ui.add_space(4.0);
                // Leaves room for the title and buttons in the smallest window.
                egui::ScrollArea::vertical()
                    .max_height(ctx.screen_rect().height() - 220.0)
                    .show(ui, |ui| {
                        for highlight in &notes.highlights {
                            ui.horizontal_top(|ui| {
                                ui.label(RichText::new("•").color(color(p.accent)));
                                ui.add(egui::Label::new(highlight).wrap());
                            });
                        }
                    });
                ui.add_space(8.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let close = primary(ui, &p, tr("¡Entendido!")).clicked();
                    open_page = ui.link(tr("Ver todos los cambios en GitHub")).clicked();
                    close
                })
                .inner
            });
        if open_page {
            self.open_release(&format!("{RELEASES_PAGE}tag/v{CURRENT_VERSION}"));
        }
        if modal.inner || modal.should_close() {
            self.cx.whats_new = false;
            if self.cx.settings.last_seen_version != CURRENT_VERSION {
                self.cx
                    .update_settings(|s| s.last_seen_version = CURRENT_VERSION.to_string());
            }
        }
    }

    /// Friendly one-time welcome prompt so new or recently updated users set a recognizable
    /// nickname for future Chibi Link / Chibi Group (Chibi Peer) sessions.
    fn welcome_modal(&mut self, ctx: &egui::Context) {
        if !self.welcome_open || self.cx.whats_new {
            return;
        }
        let p = self.cx.palette();
        let mut save_clicked = false;
        let mut skip_clicked = false;
        let modal = egui::Modal::new("welcome_nickname".into())
            .frame(widgets::card(&p).inner_margin(egui::Margin::same(24)))
            .show(ctx, |ui| {
                ui.set_width(480.0);
                ui.horizontal(|ui| {
                    ui.heading(tr("¡Bienvenido a Chibi Companion!"));
                    widgets::badge(ui, "Chibi Peer", color(p.accent));
                });
                ui.add_space(6.0);
                ui.add(
                    egui::Label::new(tr(
                        "Elige un nombre o apodo para que tus amigos te reconozcan fácilmente en futuras sesiones de Chibi Link y Chibi Group. Podrás cambiarlo cuando quieras.",
                    ))
                    .wrap(),
                );
                ui.add_space(10.0);
                widgets::text_field(
                    ui,
                    &p,
                    tr("Tu nombre o apodo"),
                    &mut self.welcome_nickname,
                );
                let clean: String = self
                    .welcome_nickname
                    .trim()
                    .chars()
                    .take(24)
                    .collect();
                if ui.input(|i| i.key_pressed(egui::Key::Enter)) && !clean.is_empty() {
                    save_clicked = true;
                }
                ui.add_space(10.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled_ui(!clean.is_empty(), |ui| {
                            primary(ui, &p, tr("Guardar y continuar"))
                        })
                        .inner
                        .clicked()
                    {
                        save_clicked = true;
                    }
                    if ui.button(tr("Ahora no")).clicked() {
                        skip_clicked = true;
                    }
                });
            });

        if save_clicked {
            let clean: String = self.welcome_nickname.trim().chars().take(24).collect();
            if !clean.is_empty() {
                let before = self.cx.settings.chibi_link.clone();
                if self.cx.update_settings(|s| {
                    s.chibi_link.nickname = clean.clone();
                    s.onboarding_done = true;
                }) {
                    self.link.sync(&before, &self.cx.settings.chibi_link);
                    self.welcome_open = false;
                    self.cx
                        .toast(trf("¡Listo, {0}! Tu apodo ya está guardado", &[&clean]));
                }
            }
        } else if skip_clicked || modal.should_close() {
            self.welcome_open = false;
            self.cx.update_settings(|s| s.onboarding_done = true);
        }
    }

    fn tour_modal(&mut self, ctx: &egui::Context) {
        if self.welcome_open || self.cx.whats_new || self.about_open {
            return;
        }
        let Some(step) = self.tour_step else {
            return;
        };
        let steps: [(View, &str, &str); 5] = [
            (
                View::Gallery,
                tr("1/5 · Galería y skins"),
                tr("Haz clic en cualquier tarjeta para activar tu chibi, cambia de skin o abre Detalles para ver su tema y licencia."),
            ),
            (
                View::Extensions,
                tr("2/5 · Extensiones y módulos"),
                tr("Descarga personajes oficiales, temas independientes, packs de sonidos y activa Bienestar, Clima/AQI o plugins .chibiext."),
            ),
            (
                View::Creator,
                tr("3/5 · Crea tu propio chibi"),
                tr("Diseña tu personaje en 3 pasos visuales con limpieza automática de fondo, tema propio, fuente y licencia — sin tocar código."),
            ),
            (
                View::Link,
                tr("4/5 · Chibi Link y juguetes"),
                tr("Conecta con amigos o grupos cifrados E2EE, chatea en vivo y lanza pelotitas o galletas para que todos los chibis jueguen juntos."),
            ),
            (
                View::Settings,
                tr("5/5 · Atajos y rendimiento"),
                tr("Configura atajos de teclado (B pelotita, G galleta, N personaje, P Pomodoro) y ajusta el consumo de CPU/RAM a tu gusto."),
            ),
        ];
        let total = steps.len();
        let cur = step.min(total - 1);
        let (target_view, heading, body) = steps[cur];
        self.view = target_view;

        let p = self.cx.palette();
        let mut finish = false;
        let mut next_step: Option<usize> = Some(cur);

        egui::Window::new(tr("Tour rápido de Chibi Studio"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -24.0])
            .default_width(470.0)
            .show(ctx, |ui| {
                ui.add_space(2.0);
                ui.label(
                    egui::RichText::new(heading)
                        .size(16.0)
                        .strong()
                        .color(color(p.accent)),
                );
                ui.add_space(4.0);
                ui.add(egui::Label::new(body).wrap());
                ui.add_space(10.0);

                // Step progress dots
                ui.horizontal(|ui| {
                    for i in 0..total {
                        let c = if i == cur {
                            color(p.accent)
                        } else {
                            color(p.border)
                        };
                        let (r, _) =
                            ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                        ui.painter().circle_filled(r.center(), 4.0, c);
                    }
                });
                ui.add_space(10.0);

                ui.horizontal(|ui| {
                    if ui.button(tr("Saltar tour")).clicked() {
                        finish = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if cur + 1 < total {
                            if widgets::primary(ui, &p, tr("Siguiente")).clicked() {
                                next_step = Some(cur + 1);
                            }
                        } else if widgets::primary(ui, &p, tr("¡Empezar!")).clicked() {
                            finish = true;
                        }
                        if cur > 0 && ui.button(tr("Anterior")).clicked() {
                            next_step = Some(cur - 1);
                        }
                    });
                });
            });

        if finish {
            self.tour_step = None;
            self.view = View::Gallery;
            self.cx.update_settings(|s| s.tour_done = true);
        } else {
            self.tour_step = next_step;
        }
    }

    fn show_toasts(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        self.cx.toasts.retain(|t| t.until > now);
        let Some(next) = self.cx.toasts.iter().map(|t| t.until).min() else {
            return;
        };
        ctx.request_repaint_after(next - now);
        let p = self.cx.palette();
        egui::Area::new("toasts".into())
            .anchor(egui::Align2::RIGHT_BOTTOM, [-20.0, -20.0])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                let mut closed = None;
                for (i, toast) in self.cx.toasts.iter().enumerate() {
                    let tint = if toast.error {
                        theme_bridge::danger(&p)
                    } else {
                        color(p.accent)
                    };
                    let frame = widgets::card(&p)
                        .inner_margin(egui::Margin::symmetric(16, 12))
                        .stroke(egui::Stroke::new(1.5_f32, tint));
                    let shown = frame.show(ui, |ui| {
                        ui.set_max_width(380.0);
                        ui.label(&toast.text);
                    });
                    let clicked = shown.response.interact(egui::Sense::click()).clicked();
                    closed = closed.or(clicked.then_some(i));
                }
                if let Some(i) = closed {
                    self.cx.toasts.remove(i);
                }
            });
    }
}

impl eframe::App for StudioApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(event) = self.events.try_recv() {
            self.handle_event(ctx, event);
        }
        let replaced = self.extensions.poll_bg(&mut self.cx);
        self.qol.poll_bg();
        self.editor.reload_replaced(&replaced);
        self.auto_install();
        self.finish_update(ctx);
        if !self.force_quit && ctx.input(|i| i.viewport().close_requested()) {
            self.request_leave(ctx, Leave::Close);
            if !self.force_quit {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            }
        }

        let focused = ctx.input(|i| i.focused);
        if focused && !self.was_focused {
            self.reload_settings();
        }
        // Some window managers report the minimized state just after focus loss.
        if self.was_focused
            && !focused
            && (self.cx.settings.release_studio_on_minimize || !self.pending_changes().is_empty())
        {
            ctx.request_repaint_after(Duration::from_millis(300));
        }
        self.was_focused = focused;
        let minimized = ctx.input(|i| i.viewport().minimized == Some(true));
        if minimized && !self.was_minimized {
            if self.pending.is_none() && self.pending_changes().is_empty() {
                self.release_on_minimize(ctx);
            } else {
                self.request_leave(ctx, Leave::Minimize);
            }
        }
        self.was_minimized = minimized;
        if std::mem::take(&mut self.cx.gallery_dirty) {
            self.gallery.refresh(&self.cx.characters_dir);
            self.cx.refresh_character_theme();
            self.extensions
                .refresh_pending_updates(&self.cx.characters_dir, &self.cx.settings.held_characters);
        }

        self.sidebar(ctx);
        if self.view != View::Performance {
            self.performance.stop_monitoring();
        }
        if let Some(game_key) = chibi_companion::games::take_requested_game() {
            self.view = View::Games;
            self.games.select_by_key(&game_key);
        }
        self.update_banner(ctx);
        self.extension_update_banner(ctx);
        let p = self.cx.palette();
        let active_theme = if self.cx.settings.use_character_theme {
            self.cx.active_character_theme.as_ref()
        } else {
            None
        };
        let show_bg_motif = active_theme.is_some_and(|t| {
            t.animated_background && t.motif != chibi_companion::theme::ThemeMotif::Default
        });
        let active_motif = if show_bg_motif {
            active_theme.map(|t| t.motif).unwrap_or_default()
        } else {
            chibi_companion::theme::ThemeMotif::Default
        };
        let motif_colors: Vec<String> = if show_bg_motif {
            active_theme
                .map(|t| t.particle_colors.clone())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let animate_motif =
            show_bg_motif && self.was_focused && self.cx.settings.performance.particles_enabled;
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(color(p.bg))
                    .inner_margin(egui::Margin::same(22)),
            )
            .show(ctx, |ui| {
                widgets::paint_theme_motif(
                    ctx,
                    ui.painter(),
                    ui.max_rect(),
                    active_motif,
                    &p,
                    &motif_colors,
                    animate_motif,
                );
                match self.view {
                    View::Gallery => self.gallery.ui(ui, &mut self.cx),
                    View::Extensions => self.extensions.ui(ui, &mut self.cx),
                    View::Editor => self.editor.ui(ui, &mut self.cx),
                    View::Creator => self.creator.ui(ui, &mut self.cx),
                    View::Link => self.link.ui(ui, &mut self.cx),
                    View::Games => self.games.ui(ui, &mut self.cx),
                    View::QualityOfLife => self.qol.ui(ui, &mut self.cx),
                    View::Performance => self.performance.ui(ui, &mut self.cx),
                    View::Settings => {
                        if self.performance.settings_ui(ui, &mut self.cx) {
                            self.view = View::Performance;
                        }
                    }
                }
            });

        self.editor.autosave(ctx, &mut self.cx);
        self.performance.autosave_llm(ctx, &mut self.cx);
        match self.cx.request.take() {
            Some(Request::Gallery) => self.view = View::Gallery,
            Some(Request::Create) => self.view = View::Creator,
            Some(Request::Edit(entry)) => {
                if self.editor.save_changes(&mut self.cx) {
                    match self.editor.open(entry) {
                        Ok(()) => self.view = View::Editor,
                        Err(e) => self.cx.error(e),
                    }
                } else {
                    self.view = View::Editor;
                }
            }
            None => {}
        }
        self.about(ctx);
        self.whats_new(ctx);
        self.welcome_modal(ctx);
        self.tour_modal(ctx);
        self.confirm_leave(ctx);
        self.show_toasts(ctx);
        if !self.cx.japanese_font && theme_bridge::needs_japanese_font(ctx) {
            self.cx.japanese_font = true;
            apply_active_theme(
                ctx,
                &self.cx.characters_dir,
                &self.cx.settings,
                self.cx.active_character_theme.as_ref(),
                true,
            );
            ctx.request_repaint();
        }
        if self.view != View::Editor {
            self.editor.release_preview();
        }
        if self.view != View::Creator {
            self.creator.release_preview();
        }
    }
}

/// First useful line of the release notes, without Markdown heading marks.
fn release_summary(title: &str, notes: &str, tag: &str) -> String {
    let line = std::iter::once(title)
        .chain(notes.lines())
        .map(|l| l.trim_start_matches(['#', '*', '-', ' ']).trim())
        .find(|l| !l.is_empty() && *l != tag)
        .unwrap_or(tr("Consulta las novedades en la página de descarga"));
    line.chars().take(160).collect()
}

/// Official app icon, the same whatever character is active.
pub(crate) fn app_icon(size: u32) -> image::RgbaImage {
    let icon = image::load_from_memory(APP_ICON_PNG).expect("the embedded icon is a valid PNG");
    icon.resize_exact(size, size, image::imageops::FilterType::Lanczos3)
        .to_rgba8()
}

#[cfg(target_os = "windows")]
fn window_handle(cc: &eframe::CreationContext<'_>) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match cc.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
        _ => 0,
    }
}

/// Asks the Studio that is already running to show its window.
fn show_running_instance() -> Result<(), String> {
    let port = std::fs::read_to_string(process::runtime_file(PORT_FILE))
        .ok()
        .and_then(|t| t.trim().parse::<u16>().ok())
        .ok_or(tr("ya está abierto"))?;
    let mut stream = TcpStream::connect(("127.0.0.1", port))
        .map_err(|e| trf("ya está abierto, pero no responde: {0}", &[&e]))?;
    let _ = stream.flush();
    Ok(())
}

/// Wait off the UI thread. Dropping the socket cancels the whole-app quit.
pub fn quit_running_instance(confirmed: impl FnOnce() + Send + 'static) {
    if matches!(process::claim_studio(), StudioInstance::First(_)) {
        confirmed();
        return;
    }
    let port = std::fs::read_to_string(process::runtime_file(PORT_FILE))
        .ok()
        .and_then(|t| t.trim().parse::<u16>().ok());
    if let Some(port) = port {
        std::thread::spawn(move || {
            if let Ok(mut stream) = send_quit(port) {
                if quit_confirmed(&mut stream) {
                    confirmed();
                }
            }
        });
    }
}

fn quit_confirmed(stream: &mut TcpStream) -> bool {
    let mut reply = [0; 2];
    stream.read_exact(&mut reply).is_ok() && &reply == b"ok"
}

fn send_quit(port: u16) -> std::io::Result<TcpStream> {
    let address = (std::net::Ipv4Addr::LOCALHOST, port).into();
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_millis(500))?;
    stream.write_all(QUIT_MESSAGE)?;
    Ok(stream)
}

fn asks_to_quit(stream: &TcpStream) -> bool {
    let mut message = Vec::new();
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let _ = stream
        .take(QUIT_MESSAGE.len() as u64)
        .read_to_end(&mut message);
    message == QUIT_MESSAGE
}

/// Loopback only. Connecting can do nothing but show or close the window.
fn listen_for_instances() -> Option<TcpListener> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).ok()?;
    let port = listener.local_addr().ok()?.port();
    let path = process::runtime_file(PORT_FILE);
    write_atomic(&path, port.to_string().as_bytes()).ok()?;
    Some(listener)
}

pub fn run() -> Result<(), String> {
    let updated = std::env::args().any(|a| a == UPDATED_FLAG);
    // Passed by the file manager when a .chibipack is opened.
    let pack = std::env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .find(|p| p.extension().is_some_and(|e| e == chibipack::EXTENSION));
    let patience = Duration::from_secs(if updated { 10 } else { 0 });
    let started = Instant::now();
    let instance = loop {
        match process::claim_studio() {
            StudioInstance::First(lock) => break lock,
            // The version being replaced is still closing.
            StudioInstance::AlreadyRunning if started.elapsed() < patience => {
                std::thread::sleep(Duration::from_millis(100));
            }
            StudioInstance::AlreadyRunning => {
                if let Some(Err(e)) =
                    pack.map(|path| chibipack::import_chibipack(&path, &resolve_characters_dir()))
                {
                    rfd::MessageDialog::new()
                        .set_level(rfd::MessageLevel::Error)
                        .set_title("Chibi Studio")
                        .set_description(e)
                        .show();
                }
                if let Err(e) = process::ensure_companion() {
                    eprintln!("Chibi Studio: {e}");
                }
                return show_running_instance();
            }
        }
    };
    clean_old_version();
    clean_abandoned_downloads();
    let last_seen = Settings::load().last_seen_version;
    let news = is_news(&last_seen, updated);
    if !news && last_seen != CURRENT_VERSION {
        let seen = |s: &mut Settings| s.last_seen_version = CURRENT_VERSION.to_string();
        if let Err(e) = Settings::update(seen) {
            eprintln!("Chibi Studio: {e}");
        }
    }
    let listener = listen_for_instances();
    std::thread::spawn(file_icon::register);
    let companion = std::thread::spawn(move || {
        let shown = if updated || news {
            // Still running the previous version.
            process::replace_companion(&Settings::load().active_character)
        } else {
            process::ensure_companion().map(|_| ())
        };
        if let Err(e) = shown {
            eprintln!("Chibi Studio: {e}");
        }
    });
    let icon = app_icon(256);

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Chibi Studio")
            .with_app_id("chibi-companion")
            .with_inner_size([1120.0, 740.0])
            .with_min_inner_size([860.0, 560.0])
            .with_icon(egui::IconData {
                width: icon.width(),
                height: icon.height(),
                rgba: icon.into_raw(),
            }),
        depth_buffer: 0,
        stencil_buffer: 0,
        multisampling: 0,
        ..Default::default()
    };
    let result = eframe::run_native(
        "Chibi Studio",
        options,
        Box::new(move |cc| {
            let mut app = StudioApp::new(cc, listener);
            app.cx.whats_new = news;
            if let Some(path) = pack {
                app.cx.import_pack(path);
            }
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| e.to_string());
    // Even if the window could not open, the companion must have time to appear.
    let _ = companion.join();
    // A tray quit or update must not launch a new companion on the way out.
    drop(instance);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resume_is_consumed_once_even_when_corrupt() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(RESUME_FILE);
        let resume = Resume {
            view: View::Editor,
            character: Some("sunny".into()),
        };
        write_atomic(&path, &serde_json::to_vec(&resume).unwrap()).unwrap();
        let restored = Resume::take(&path).unwrap();
        assert_eq!(restored.view, View::Editor);
        assert_eq!(restored.character, resume.character);
        assert!(Resume::take(&path).is_none());
        std::fs::write(&path, b"{").unwrap();
        assert!(Resume::take(&path).is_none());
        assert!(!path.exists());
    }

    #[test]
    fn every_pose_has_a_unique_label() {
        let labels: std::collections::HashSet<_> =
            SpriteKey::ALL.iter().map(|(k, _)| pose_label(*k)).collect();
        assert_eq!(labels.len(), SpriteKey::ALL.len());
    }

    #[test]
    fn only_the_quit_message_closes_a_running_studio() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        send_quit(port).unwrap();
        assert!(asks_to_quit(&listener.accept().unwrap().0));
        drop(TcpStream::connect(("127.0.0.1", port)).unwrap());
        assert!(!asks_to_quit(&listener.accept().unwrap().0));
    }

    #[test]
    fn tray_quit_requires_explicit_confirmation() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        for confirmed in [false, true] {
            let mut client = send_quit(port).unwrap();
            let mut studio = listener.accept().unwrap().0;
            assert!(asks_to_quit(&studio));
            if confirmed {
                studio.write_all(b"ok").unwrap();
            }
            drop(studio);
            assert_eq!(quit_confirmed(&mut client), confirmed);
        }
    }

    #[test]
    fn release_summary_skips_empty_and_repeated_lines() {
        assert_eq!(
            release_summary("v3.7.0", "\n## Novedades\n- a", "v3.7.0"),
            "Novedades"
        );
        assert_eq!(release_summary("Gran cambio", "x", "v3.7.0"), "Gran cambio");
        assert!(release_summary("", "", "v1.0.0").starts_with("Consulta"));
    }
}
