//! Chibi Studio: browse, create, edit and share characters. Closing the window hides
//! it to the system tray; it only repaints on input or while a preview is playing.

mod file_icon;
mod preview;
mod theme_bridge;
mod tray;
mod views;
mod widgets;

use std::future::Future;
use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use chibi_companion::character::{resolve_characters_dir, CharacterEntry, SpriteKey};
use chibi_companion::chibipack::{self, PackMeta};
use chibi_companion::config::{write_atomic, PerformancePreset, Settings};
use chibi_companion::process::{self, StudioInstance};
use chibi_companion::theme::ThemePalette;
use chibi_companion::updater::install::{
    clean_abandoned_downloads, clean_old_version, InstallState, Package, SelfUpdater, UPDATED_FLAG,
};
use chibi_companion::updater::{
    choose_announcer, notify_os_update, open_release_page, Announcer, UpdateInfo, UpdateMonitor,
    UpdateStatus,
};
use chibi_companion::APP_ICON_PNG;
use eframe::egui::{self, RichText, ViewportCommand};

use theme_bridge::color;
use tray::{TrayCommand, TrayHandle};
use widgets::{muted, nav_item, primary, Icon};

const PORT_FILE: &str = ".chibi-studio.port";
const LAUNCHING: &str = "Llamando a tu chibi…";

/// Results of background work, tray clicks and file dialogs.
pub enum Event {
    Show,
    Quit,
    SettingsChanged,
    /// Repaint only; the state is read from the update monitor and installer.
    UpdateStatus,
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
}

/// What an open file dialog is for.
pub enum Purpose {
    ImportPack,
    ExportPack(PathBuf),
    EditorSprite { pose: SpriteKey, frame: bool },
    CreatorFolder,
    CreatorPose(SpriteKey),
}

/// Navigation asked for by a view.
pub enum Request {
    Gallery,
    Create,
    Edit(CharacterEntry),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Gallery,
    Editor,
    Creator,
    Performance,
}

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

    fn run_tray_command(&self, command: TrayCommand) {
        match command {
            TrayCommand::OpenStudio => self.show(),
            TrayCommand::LaunchChibi => {
                std::thread::spawn(process::ensure_companion);
            }
            TrayCommand::SetPreset(preset) => {
                let _ = set_preset(preset);
                self.send(Event::SettingsChanged);
            }
            TrayCommand::Quit => tray::exit_process(|| self.send(Event::Quit)),
        }
    }
}

fn set_preset(preset: PerformancePreset) -> Result<Settings, String> {
    Settings::update(|s| s.performance = s.performance.with_preset(preset))
}

struct Toast {
    text: String,
    error: bool,
    until: Instant,
}

/// State and services shared by every view.
pub struct Cx {
    remote: Remote,
    pub settings: Settings,
    pub characters_dir: PathBuf,
    pub request: Option<Request>,
    pub gallery_dirty: bool,
    pub updates: UpdateMonitor,
    toasts: Vec<Toast>,
    /// Label of the running background task or open dialog; one at a time.
    busy: Option<&'static str>,
}

impl Cx {
    pub fn palette(&self) -> ThemePalette {
        self.settings.theme.palette()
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
        if settings.theme != self.settings.theme {
            theme_bridge::apply(&self.remote.ctx, settings.theme);
        }
        self.updates.set_config((&settings).into());
        self.settings = settings;
    }

    pub fn launch_companion(&mut self) {
        self.background(LAUNCHING, || {
            let text = |launched| match launched {
                true => "¡Aquí está tu chibi!".to_string(),
                false => "Tu chibi ya está en pantalla".to_string(),
            };
            Event::Companion(process::ensure_companion().map(text))
        });
    }

    /// Makes a character the active one and puts it on screen right away.
    pub fn activate(&mut self, id: &str, name: &str) {
        let (id, name) = (id.to_string(), name.to_string());
        if self.update_settings(|s| s.active_character = id.clone()) {
            self.background(LAUNCHING, move || {
                let shown = process::replace_companion(&id);
                Event::Companion(shown.map(|_| format!("{name} ya está en pantalla")))
            });
        }
    }

    fn import_pack(&mut self, path: PathBuf) {
        let dir = self.characters_dir.clone();
        self.background("Importando personaje…", move || {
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
        self.background("Esperando el diálogo de archivos…", move || {
            let picked = pollster::block_on(dialog);
            Event::Picked(purpose, picked.map(|f| f.path().to_path_buf()))
        });
    }

    pub fn export_dialog(&mut self, entry: &CharacterEntry) {
        let dialog = rfd::AsyncFileDialog::new()
            .set_title("Exportar personaje")
            .add_filter("Chibi pack", &[chibipack::EXTENSION])
            .set_file_name(format!("{}.{}", entry.id, chibipack::EXTENSION));
        self.pick(Purpose::ExportPack(entry.dir.clone()), dialog.save_file());
    }
}

pub fn image_dialog() -> rfd::AsyncFileDialog {
    rfd::AsyncFileDialog::new()
        .set_title("Elegir imagen")
        .add_filter("Imágenes", &["png", "jpg", "jpeg", "webp"])
}

pub fn pose_stem(key: SpriteKey) -> &'static str {
    let found = SpriteKey::ALL.iter().find(|(k, _)| *k == key);
    found.map(|(_, stem)| *stem).unwrap_or("idle")
}

pub fn pose_label(key: SpriteKey) -> &'static str {
    match key {
        SpriteKey::Idle => "Reposo (idle)",
        SpriteKey::Blink => "Parpadeo",
        SpriteKey::SittingIdle => "Sentado",
        SpriteKey::Wave => "Saludo",
        SpriteKey::Walk => "Caminar",
        SpriteKey::Run => "Correr",
        SpriteKey::Happy => "Feliz",
        SpriteKey::Jump => "Salto",
        SpriteKey::Wink => "Guiño",
        SpriteKey::Shy => "Tímido",
        SpriteKey::Pout => "Puchero",
        SpriteKey::Angry => "Enfadado",
        SpriteKey::Surprised => "Sorpresa",
        SpriteKey::Cry => "Llanto",
        SpriteKey::Sleep => "Dormir",
        SpriteKey::Relax => "Relax",
        SpriteKey::Drinking => "Beber",
        SpriteKey::Snack => "Merienda",
        SpriteKey::Drag => "Arrastrado",
        SpriteKey::Fall => "Caída",
        SpriteKey::Climb => "Trepar",
        SpriteKey::Music => "Música",
        SpriteKey::MusicHype => "Música intensa",
        SpriteKey::Popcorn => "Palomitas",
        SpriteKey::Study => "Estudio",
        SpriteKey::Curious => "Curioso",
        SpriteKey::Peek => "Espiar",
        SpriteKey::Gaming => "Gamer",
        SpriteKey::Dance => "Baile",
        SpriteKey::HardLand => "Caída alta",
    }
}

struct StudioApp {
    cx: Cx,
    events: Receiver<Event>,
    view: View,
    gallery: views::gallery::Gallery,
    editor: views::editor::Editor,
    creator: views::creator::Creator,
    performance: views::performance::Performance,
    installer: SelfUpdater,
    /// `None` when the desktop has no tray: closing the window then really quits.
    tray: Option<TrayHandle>,
    can_hide: bool,
    force_quit: bool,
    was_focused: bool,
}

impl StudioApp {
    fn new(
        cc: &eframe::CreationContext<'_>,
        listener: Option<TcpListener>,
        can_hide: bool,
    ) -> Self {
        let settings = Settings::load();
        let characters_dir = resolve_characters_dir();
        theme_bridge::apply(&cc.egui_ctx, settings.theme);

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
                for _connection in listener.incoming().flatten() {
                    remote.show();
                }
            });
        }
        let tray = {
            let remote = remote.clone();
            let icon = app_icon(64);
            TrayHandle::spawn(&icon, Box::new(move |c| remote.run_tray_command(c)))
        };
        let updates = {
            let remote = remote.clone();
            UpdateMonitor::start((&settings).into(), move |_, fresh| {
                if let Some(info) = fresh {
                    let dismissed = Settings::load().dismissed_update_version;
                    let running = process::is_companion_running();
                    if choose_announcer(&info.tag, &dismissed, running) == Announcer::Desktop {
                        let body = format!("Nueva versión {} disponible", info.tag);
                        notify_os_update("Chibi Companion", &body);
                    }
                }
                remote.send(Event::UpdateStatus);
            })
        };

        Self {
            performance: views::performance::Performance::new(&settings),
            cx: Cx {
                remote,
                settings,
                characters_dir,
                request: None,
                gallery_dirty: true,
                updates,
                toasts: Vec::new(),
                busy: None,
            },
            events,
            view: View::Gallery,
            gallery: Default::default(),
            editor: Default::default(),
            creator: Default::default(),
            installer: SelfUpdater::default(),
            tray,
            can_hide,
            force_quit: false,
            was_focused: true,
        }
    }

    /// The companion and the tray can change settings behind this window's back.
    fn reload_settings(&mut self) {
        let fresh = Settings::load();
        self.performance
            .sync(&self.cx.settings.performance, &fresh.performance);
        self.cx.set_settings(fresh);
    }

    fn handle_event(&mut self, ctx: &egui::Context, event: Event) {
        let cx = &mut self.cx;
        if !matches!(
            event,
            Event::Show | Event::Quit | Event::SettingsChanged | Event::UpdateStatus
        ) {
            cx.busy = None;
        }
        match event {
            Event::Show => {
                // Another launch may have just imported a pack.
                cx.gallery_dirty = true;
                ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(ViewportCommand::Focus);
            }
            Event::Quit => {
                self.force_quit = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            Event::SettingsChanged => self.reload_settings(),
            Event::UpdateStatus | Event::Picked(_, None) => {}
            Event::Picked(purpose, Some(path)) => self.picked(purpose, path),
            Event::Imported(Ok(meta)) => {
                cx.gallery_dirty = true;
                cx.toast(format!("{} importado como «{}»", meta.name, meta.id));
            }
            Event::Exported(Ok(path)) => cx.toast(format!("Guardado en {}", path.display())),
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
                    cx.toast(format!("Imagen guardada en {rel}"));
                    self.editor.sprite_saved(&id, pose, rel, as_frame);
                }
                Err(e) => cx.error(e),
            },
            Event::DraftReady(result) => self.creator.draft_ready(cx, result),
        }
    }

    fn picked(&mut self, purpose: Purpose, path: PathBuf) {
        let cx = &mut self.cx;
        match purpose {
            Purpose::ImportPack => cx.import_pack(path),
            Purpose::ExportPack(char_dir) => cx.background("Exportando personaje…", move || {
                // The dialog already asked about replacing `path`, so the extension is
                // only added when that cannot hit a different existing file.
                let with_ext = path.with_extension(chibipack::EXTENSION);
                let path = if path.extension().is_none() && !with_ext.exists() {
                    with_ext
                } else {
                    path
                };
                Event::Exported(chibipack::export_chibipack(&char_dir, &path).map(|_| path))
            }),
            Purpose::EditorSprite { pose, frame } => {
                self.editor.import_image(cx, pose, frame, path)
            }
            Purpose::CreatorFolder => self.creator.folder_picked(cx, &path),
            Purpose::CreatorPose(pose) => self.creator.image_picked(pose, path),
        }
    }

    fn handle_close(&mut self, ctx: &egui::Context) {
        let close = ctx.input(|i| i.viewport().close_requested());
        if !close || self.force_quit || self.tray.is_none() {
            return;
        }
        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        ctx.send_viewport_cmd(if self.can_hide {
            ViewportCommand::Visible(false)
        } else {
            ViewportCommand::Minimized(true)
        });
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
                for (view, icon, text) in [
                    (View::Gallery, Icon::Gallery, "Galería"),
                    (View::Editor, Icon::Editor, "Editor"),
                    (View::Creator, Icon::Creator, "Crear personaje"),
                    (View::Performance, Icon::Performance, "Rendimiento"),
                ] {
                    if nav_item(ui, &p, icon, text, self.view == view).clicked() {
                        self.view = view;
                    }
                }
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    muted(ui, &p, format!("v{}", env!("CARGO_PKG_VERSION")));
                    if let Some(label) = self.cx.busy {
                        muted(ui, &p, label);
                    }
                });
            });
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
        // Without a package for this system, the release page is the only way.
        let text = match info.package {
            Some(_) => "Actualizar ahora",
            None => "Descargar",
        };
        if primary(ui, &p, text).clicked() {
            match &info.package {
                Some(package) => {
                    let remote = self.cx.remote.clone();
                    self.installer.start(Package::clone(package), move || {
                        remote.send(Event::UpdateStatus)
                    });
                }
                None => self.open_release(info),
            }
        }
        if ui.button("Ignorar esta versión").clicked() {
            let tag = info.tag.clone();
            self.cx
                .update_settings(|s| s.dismissed_update_version = tag);
        }
        if info.package.is_some() && ui.link("Notas de la versión").clicked() {
            self.open_release(info);
        }
    }

    fn open_release(&mut self, info: &UpdateInfo) {
        if let Err(e) = open_release_page(&info.html_url) {
            self.cx.error(e);
        }
    }

    fn update_progress(&self, ui: &mut egui::Ui, info: &UpdateInfo) {
        let p = self.cx.palette();
        ui.spacing_mut().item_spacing.y = 4.0;
        let state = self.installer.state();
        let (headline, detail) = match &state {
            InstallState::Idle => (
                format!("Nueva versión {} disponible", info.tag),
                release_summary(&info.title, &info.notes, &info.tag),
            ),
            InstallState::Downloading(percent) => (
                format!("Descargando {}… {percent} %", info.tag),
                String::new(),
            ),
            InstallState::Verifying => ("Verificando la descarga…".into(), String::new()),
            InstallState::Installing => ("Instalando…".into(), String::new()),
            InstallState::Restarting if self.can_restart() => {
                ("Reiniciando…".into(), String::new())
            }
            InstallState::Restarting => (
                format!("{} está lista", info.tag),
                "Se reiniciará cuando guardes o descartes los cambios del editor".into(),
            ),
            InstallState::Error(e) => ("No se pudo actualizar".into(), e.clone()),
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
        !self.cx.is_busy() && !self.editor.has_unsaved_changes()
    }

    /// Hands over to the freshly installed version once nothing would be lost.
    fn finish_update(&mut self) {
        if self.force_quit
            || self.installer.state() != InstallState::Restarting
            || !self.can_restart()
        {
            return;
        }
        match self.installer.relaunch() {
            Ok(()) => {
                self.force_quit = true;
                let remote = self.cx.remote.clone();
                tray::exit_process(move || remote.send(Event::Quit));
            }
            Err(e) => self.cx.error(e),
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
        self.finish_update();
        self.handle_close(ctx);

        let focused = ctx.input(|i| i.focused);
        if focused && !self.was_focused {
            self.reload_settings();
        }
        self.was_focused = focused;
        if std::mem::take(&mut self.cx.gallery_dirty) {
            self.gallery.refresh(&self.cx.characters_dir);
        }

        self.sidebar(ctx);
        self.update_banner(ctx);
        let p = self.cx.palette();
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(color(p.bg))
                    .inner_margin(egui::Margin::same(22)),
            )
            .show(ctx, |ui| match self.view {
                View::Gallery => self.gallery.ui(ui, &mut self.cx),
                View::Editor => self.editor.ui(ui, &mut self.cx),
                View::Creator => self.creator.ui(ui, &mut self.cx),
                View::Performance => self.performance.ui(ui, &mut self.cx),
            });

        match self.cx.request.take() {
            Some(Request::Gallery) => self.view = View::Gallery,
            Some(Request::Create) => self.view = View::Creator,
            Some(Request::Edit(entry)) => match self.editor.open(entry) {
                Ok(()) => self.view = View::Editor,
                Err(e) => self.cx.error(e),
            },
            None => {}
        }
        self.show_toasts(ctx);
    }
}

/// First useful line of the release notes, without Markdown heading marks.
fn release_summary(title: &str, notes: &str, tag: &str) -> String {
    let line = std::iter::once(title)
        .chain(notes.lines())
        .map(|l| l.trim_start_matches(['#', '*', '-', ' ']).trim())
        .find(|l| !l.is_empty() && *l != tag)
        .unwrap_or("Consulta las novedades en la página de descarga");
    line.chars().take(160).collect()
}

/// Official app icon, the same whatever character is active.
fn app_icon(size: u32) -> image::RgbaImage {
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
        .ok_or("ya está abierto")?;
    let mut stream = TcpStream::connect(("127.0.0.1", port))
        .map_err(|e| format!("ya está abierto, pero no responde: {e}"))?;
    let _ = stream.flush();
    Ok(())
}

/// Loopback only. Connecting can do nothing but show the window.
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
    let _instance = loop {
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
    let listener = listen_for_instances();
    std::thread::spawn(file_icon::register);
    let companion = std::thread::spawn(move || {
        let shown = if updated {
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

    // Wayland has no way to hide a window, so XWayland is used whenever it exists.
    // Without it, closing minimizes the window instead.
    let x11 = std::env::var_os("DISPLAY").is_some_and(|d| !d.is_empty());
    let can_hide = !cfg!(target_os = "linux") || x11;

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
        #[cfg(target_os = "linux")]
        event_loop_builder: x11.then(|| -> eframe::EventLoopBuilderHook {
            Box::new(|builder| {
                use winit::platform::x11::EventLoopBuilderExtX11;
                builder.with_x11();
            })
        }),
        ..Default::default()
    };
    let result = eframe::run_native(
        "Chibi Studio",
        options,
        Box::new(move |cc| {
            let mut app = StudioApp::new(cc, listener, can_hide);
            if updated {
                app.cx
                    .toast(concat!("Actualizado a v", env!("CARGO_PKG_VERSION")));
            }
            if let Some(path) = pack {
                app.cx.import_pack(path);
            }
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| e.to_string());
    // Even if the window could not open, the companion must have time to appear.
    let _ = companion.join();
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pose_has_a_unique_label() {
        let labels: std::collections::HashSet<_> =
            SpriteKey::ALL.iter().map(|(k, _)| pose_label(*k)).collect();
        assert_eq!(labels.len(), SpriteKey::ALL.len());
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
