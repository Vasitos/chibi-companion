//! System tray icon. Every backend turns its menu into [`TrayCommand`]s and hands them
//! to one callback, so the rest of the Studio does not know which one is in use.

use chibi_companion::config::PerformancePreset;
use chibi_companion::i18n::tr;
use image::RgbaImage;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    OpenStudio,
    LaunchChibi,
    SetPreset(PerformancePreset),
    Quit,
}

pub type OnCommand = Box<dyn Fn(TrayCommand) + Send + Sync>;

const TOOLTIP: &str = "Chibi Studio";

/// Menu entries in order, translated when shown; `None` is a separator.
const MENU: &[Option<(&str, TrayCommand)>] = &[
    Some(("Abrir Chibi Studio", TrayCommand::OpenStudio)),
    Some(("Lanzar / Mostrar Chibi", TrayCommand::LaunchChibi)),
    None,
    Some((
        "Rendimiento: Eco",
        TrayCommand::SetPreset(PerformancePreset::Eco),
    )),
    Some((
        "Rendimiento: Balanceado",
        TrayCommand::SetPreset(PerformancePreset::Balanced),
    )),
    Some((
        "Rendimiento: Fluido",
        TrayCommand::SetPreset(PerformancePreset::Smooth),
    )),
    None,
    Some(("Salir completamente", TrayCommand::Quit)),
];

/// Keeps the tray icon visible while alive.
pub struct TrayHandle {
    _backend: backend::Backend,
}

impl TrayHandle {
    /// `None` when the desktop has no tray: the caller must not hide its window then.
    /// Must be called on the main thread, once the event loop exists.
    pub fn spawn(icon: &RgbaImage, on_command: OnCommand) -> Option<Self> {
        match backend::spawn(icon, on_command) {
            Ok(_backend) => Some(Self { _backend }),
            Err(e) => {
                eprintln!("Bandeja del sistema no disponible: {e}");
                None
            }
        }
    }
}

pub use backend::{exit_process, refresh_menu};

/// StatusNotifierItem over D-Bus, served from ksni's own thread.
#[cfg(target_os = "linux")]
mod backend {
    use super::*;
    use ksni::blocking::{Handle, TrayMethods};
    use ksni::menu::StandardItem;

    pub type Backend = Handle<StudioTray>;

    pub struct StudioTray {
        icon: ksni::Icon,
        on_command: OnCommand,
    }

    impl ksni::Tray for StudioTray {
        fn id(&self) -> String {
            "chibi-studio".into()
        }

        fn title(&self) -> String {
            TOOLTIP.into()
        }

        fn icon_pixmap(&self) -> Vec<ksni::Icon> {
            vec![self.icon.clone()]
        }

        fn tool_tip(&self) -> ksni::ToolTip {
            ksni::ToolTip {
                title: TOOLTIP.into(),
                ..Default::default()
            }
        }

        fn activate(&mut self, _x: i32, _y: i32) {
            (self.on_command)(TrayCommand::OpenStudio);
        }

        fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
            MENU.iter()
                .map(|entry| match *entry {
                    None => ksni::MenuItem::Separator,
                    Some((label, command)) => StandardItem {
                        label: tr(label).into(),
                        activate: Box::new(move |tray: &mut Self| (tray.on_command)(command)),
                        ..Default::default()
                    }
                    .into(),
                })
                .collect()
        }
    }

    pub fn spawn(icon: &RgbaImage, on_command: OnCommand) -> Result<Backend, String> {
        let argb = icon.pixels().flat_map(|p| {
            let [r, g, b, a] = p.0;
            [a, r, g, b]
        });
        let icon = ksni::Icon {
            width: icon.width() as i32,
            height: icon.height() as i32,
            data: argb.collect(),
        };
        StudioTray { icon, on_command }
            .spawn()
            .map_err(|e| e.to_string())
    }

    /// Shows the menu in the current language.
    pub fn refresh_menu(tray: &TrayHandle) {
        tray._backend.update(|_| {});
    }

    /// The window closes normally; this only covers a compositor that keeps a hidden
    /// or minimized window from drawing, which would otherwise ignore the request.
    pub fn exit_process(close_window: impl FnOnce()) {
        close_window();
        std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_millis(1500));
            std::process::exit(0);
        });
    }
}

/// Native Win32 / Cocoa icon; events arrive on the main thread.
#[cfg(any(target_os = "windows", target_os = "macos"))]
mod backend {
    use super::*;
    use std::cell::RefCell;
    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{
        Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    };

    thread_local! {
        /// Kept where [`exit_process`] can drop it: Windows leaves a ghost icon behind
        /// when a process ends without removing its own.
        static TRAY: RefCell<Option<TrayIcon>> = const { RefCell::new(None) };
    }

    pub struct Backend;

    impl Drop for Backend {
        fn drop(&mut self) {
            TRAY.with(|t| t.borrow_mut().take());
        }
    }

    fn menu() -> Result<Menu, String> {
        let menu = Menu::new();
        for (i, entry) in MENU.iter().enumerate() {
            match entry {
                None => menu.append(&PredefinedMenuItem::separator()),
                Some((label, _)) => {
                    menu.append(&MenuItem::with_id(i.to_string(), tr(label), true, None))
                }
            }
            .map_err(|e| e.to_string())?;
        }
        Ok(menu)
    }

    /// Shows the menu in the current language.
    pub fn refresh_menu(_tray: &TrayHandle) {
        if let Ok(menu) = menu() {
            TRAY.with(|t| {
                if let Some(tray) = &*t.borrow() {
                    tray.set_menu(Some(Box::new(menu)));
                }
            });
        }
    }

    pub fn spawn(icon: &RgbaImage, on_command: OnCommand) -> Result<Backend, String> {
        let icon = Icon::from_rgba(icon.as_raw().clone(), icon.width(), icon.height())
            .map_err(|e| e.to_string())?;
        let tray = TrayIconBuilder::new()
            .with_tooltip(TOOLTIP)
            .with_icon(icon)
            .with_menu(Box::new(menu()?))
            .with_menu_on_left_click(cfg!(target_os = "macos"))
            .build()
            .map_err(|e| e.to_string())?;
        TRAY.with(|t| *t.borrow_mut() = Some(tray));

        let on_command = std::sync::Arc::new(on_command);
        let on_click = std::sync::Arc::clone(&on_command);
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            let index = event.id.0.parse::<usize>().ok();
            if let Some(Some((_, command))) = index.and_then(|i| MENU.get(i)) {
                on_command(*command);
            }
        }));
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            let left_click = matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            );
            // On macOS a click already opens the menu.
            if left_click && cfg!(target_os = "windows") {
                on_click(TrayCommand::OpenStudio);
            }
        }));
        Ok(Backend)
    }

    /// Exits directly: a hidden window on Windows never runs its update function, so
    /// asking it to close would do nothing.
    pub fn exit_process(_close_window: impl FnOnce()) {
        TRAY.with(|t| t.borrow_mut().take());
        std::process::exit(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_offers_every_command() {
        let commands: Vec<_> = MENU.iter().flatten().map(|(_, c)| *c).collect();
        assert_eq!(
            commands,
            [
                TrayCommand::OpenStudio,
                TrayCommand::LaunchChibi,
                TrayCommand::SetPreset(PerformancePreset::Eco),
                TrayCommand::SetPreset(PerformancePreset::Balanced),
                TrayCommand::SetPreset(PerformancePreset::Smooth),
                TrayCommand::Quit,
            ]
        );
    }
}
