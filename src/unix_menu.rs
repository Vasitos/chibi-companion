//! Cross-platform themed context menu for Linux & macOS (SRP/OCP).
//!
//! Drawn directly onto the existing `tiny-skia` scene pixmap using `ab_glyph` and
//! `ThemePalette` (all 6 built-in themes), requiring zero extra OS windows,
//! zero extra dependencies, and zero changes to the Windows Win32 backend.

use tiny_skia::{
    Color, FillRule, LineJoin, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform,
};

use crate::character::CharacterEntry;
use crate::config::ActionPace;
use crate::i18n::{tr, trf};
use chibi_companion::plugin_host::PluginMenuCommand;
use crate::renderer::TextFont;
use crate::sound::AlarmSoundPreset;
use crate::state::{CompanionState, StudyTimerMode};
use crate::theme::{ThemeId, ThemePalette};

const MENU_WIDTH: f32 = 236.0;
const HEADER_HEIGHT: f32 = 30.0;
const ROW_HEIGHT: f32 = 26.0;
const PAD_X: f32 = 10.0;
const PAD_Y: f32 = 6.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuPage {
    Root,
    Characters,
    Study,
    Themes,
    Sounds,
    Gestures,
    Toys,
    Plugins,
    ChibiLink,
    Settings,
    Pace,
    Size,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuAction {
    SelectCharacter(String),
    ReloadCharacters,
    StartPomodoro,
    StartCountdown,
    StartStopwatch,
    ToggleStudyPause,
    ResetStudy,
    StopStudy,
    TogglePomodoroDnd,
    SelectTheme(ThemeId),
    SelectSound(AlarmSoundPreset),
    TriggerGesture(CompanionState, bool),
    SpawnToy(crate::state::ToyKind),
    RunPluginCommand(PluginMenuCommand),
    SetSize(i32),
    SetActionPace(ActionPace),
    ToggleAutoMusic,
    ToggleAutoActivity,
    ToggleAutoMove,
    Opinion,
    ToggleBubbles,
    ToggleChibiLink,
    CheckChibiLinkPeer,
    NewChibiLinkCode,
    ForgetChibiLink,
    ToggleGravity,
    ToggleAutostart,
    OpenStudio,
    GoHome,
    Quit,
}

#[derive(Debug, Clone)]
enum ItemEffect {
    Navigate(MenuPage),
    Action(MenuAction),
}

#[derive(Debug, Clone)]
struct MenuItem {
    label: String,
    active: bool,
    submenu: bool,
    danger: bool,
    effect: ItemEffect,
}

pub struct MenuSnapshot<'a> {
    pub characters: &'a [CharacterEntry],
    pub active_character_id: &'a str,
    pub active_character_name: &'a str,
    pub active_theme: ThemeId,
    pub active_sound: AlarmSoundPreset,
    pub active_pace: ActionPace,
    pub study_mode: StudyTimerMode,
    pub study_running: bool,
    pub pomodoro_dnd: bool,
    pub auto_music: bool,
    pub auto_activity: bool,
    pub auto_move: bool,
    pub ai_enabled: bool,
    pub show_bubbles: bool,
    pub size_px: i32,
    pub gravity: bool,
    pub autostart: bool,
    pub link_connected: bool,
    pub link_has_saved: bool,
    pub link_peer_name: &'a str,
    pub plugin_commands: &'a [PluginMenuCommand],
}

pub struct UnixContextMenu {
    open: bool,
    page: MenuPage,
    hovered: Option<usize>,
    canvas_w: f32,
    canvas_h: f32,
}

impl Default for UnixContextMenu {
    fn default() -> Self {
        Self::new()
    }
}

impl UnixContextMenu {
    pub fn new() -> Self {
        Self {
            open: false,
            page: MenuPage::Root,
            hovered: None,
            canvas_w: 347.0,
            canvas_h: 323.0,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn toggle(&mut self, canvas_w: f32, canvas_h: f32) {
        self.canvas_w = canvas_w.max(160.0);
        self.canvas_h = canvas_h.max(160.0);
        if self.open {
            self.close();
        } else {
            self.open = true;
            self.page = MenuPage::Root;
            self.hovered = None;
        }
    }

    pub fn close(&mut self) {
        self.open = false;
        self.page = MenuPage::Root;
        self.hovered = None;
    }

    pub fn update_canvas(&mut self, canvas_w: f32, canvas_h: f32) {
        self.canvas_w = canvas_w.max(160.0);
        self.canvas_h = canvas_h.max(160.0);
    }

    fn title(&self) -> &'static str {
        match self.page {
            MenuPage::Root => "Chibi Companion",
            MenuPage::Characters => tr("Cambiar personaje"),
            MenuPage::Study => tr("Estudio y reloj"),
            MenuPage::Themes => tr("Tema y paleta"),
            MenuPage::Sounds => tr("Sonidos y alarmas"),
            MenuPage::Gestures => tr("Gestos y poses"),
            MenuPage::Toys => tr("Juguetes y juegos"),
            MenuPage::Plugins => tr("Plugins"),
            MenuPage::ChibiLink => "Chibi Link",
            MenuPage::Settings => tr("Ajustes"),
            MenuPage::Pace => tr("Ritmo de acciones"),
            MenuPage::Size => tr("Tamaño del chibi"),
        }
    }

    fn build_items(&self, snap: &MenuSnapshot<'_>) -> Vec<MenuItem> {
        match self.page {
            MenuPage::Root => {
                let char_label = truncate_label(snap.active_character_name, 14);
                let mut items = vec![
                    MenuItem {
                        label: trf("Personaje: {0}", &[&char_label]),
                        active: false,
                        submenu: true,
                        danger: false,
                        effect: ItemEffect::Navigate(MenuPage::Characters),
                    },
                    MenuItem {
                        label: tr("Estudio y reloj").to_string(),
                        active: snap.study_mode != StudyTimerMode::Off,
                        submenu: true,
                        danger: false,
                        effect: ItemEffect::Navigate(MenuPage::Study),
                    },
                    MenuItem {
                        label: if !snap.link_peer_name.is_empty() && snap.link_connected {
                            format!("Chibi Link: {}", truncate_label(snap.link_peer_name, 10))
                        } else {
                            "Chibi Link".to_string()
                        },
                        active: snap.link_connected,
                        submenu: true,
                        danger: false,
                        effect: ItemEffect::Navigate(MenuPage::ChibiLink),
                    },
                    MenuItem {
                        label: tr("Gestos rápidos").to_string(),
                        active: false,
                        submenu: true,
                        danger: false,
                        effect: ItemEffect::Navigate(MenuPage::Gestures),
                    },
                    MenuItem {
                        label: tr("Juguetes y juegos").to_string(),
                        active: false,
                        submenu: true,
                        danger: false,
                        effect: ItemEffect::Navigate(MenuPage::Toys),
                    },
                    MenuItem {
                        label: tr("Abrir Chibi Studio (Ajustes)").to_string(),
                        active: false,
                        submenu: false,
                        danger: false,
                        effect: ItemEffect::Action(MenuAction::OpenStudio),
                    },
                    MenuItem {
                        label: tr("Volver a la esquina").to_string(),
                        active: false,
                        submenu: false,
                        danger: false,
                        effect: ItemEffect::Action(MenuAction::GoHome),
                    },
                    MenuItem {
                        label: tr("Salir").to_string(),
                        active: false,
                        submenu: false,
                        danger: true,
                        effect: ItemEffect::Action(MenuAction::Quit),
                    },
                ];
                if !snap.plugin_commands.is_empty() {
                    let after_toys = 5;
                    items.insert(
                        after_toys,
                        MenuItem {
                            label: tr("Plugins").to_string(),
                            active: false,
                            submenu: true,
                            danger: false,
                            effect: ItemEffect::Navigate(MenuPage::Plugins),
                        },
                    );
                }
                if snap.ai_enabled {
                    items.insert(1, MenuItem {
                        label: tr("¿Qué opinas?").into(),
                        active: false,
                        submenu: false,
                        danger: false,
                        effect: ItemEffect::Action(MenuAction::Opinion),
                    });
                }
                items
            }
            MenuPage::Characters => {
                let mut items = vec![back_item()];
                for ch in snap.characters.iter().take(7) {
                    items.push(MenuItem {
                        label: truncate_label(&ch.name, 22),
                        active: ch.id == snap.active_character_id,
                        submenu: false,
                        danger: false,
                        effect: ItemEffect::Action(MenuAction::SelectCharacter(ch.id.clone())),
                    });
                }
                items.push(MenuItem {
                    label: tr("Recargar personajes").to_string(),
                    active: false,
                    submenu: false,
                    danger: false,
                    effect: ItemEffect::Action(MenuAction::ReloadCharacters),
                });
                items
            }
            MenuPage::Study => {
                let mut items = vec![
                    back_item(),
                    MenuItem {
                        label: tr("Pomodoro (Enfoque + DND)").to_string(),
                        active: matches!(
                            snap.study_mode,
                            StudyTimerMode::PomodoroFocus | StudyTimerMode::PomodoroBreak
                        ),
                        submenu: false,
                        danger: false,
                        effect: ItemEffect::Action(MenuAction::StartPomodoro),
                    },
                    MenuItem {
                        label: tr("Temporizador").to_string(),
                        active: snap.study_mode == StudyTimerMode::Countdown,
                        submenu: false,
                        danger: false,
                        effect: ItemEffect::Action(MenuAction::StartCountdown),
                    },
                    MenuItem {
                        label: tr("Cronómetro").to_string(),
                        active: snap.study_mode == StudyTimerMode::Stopwatch,
                        submenu: false,
                        danger: false,
                        effect: ItemEffect::Action(MenuAction::StartStopwatch),
                    },
                ];
                if snap.study_mode != StudyTimerMode::Off {
                    items.push(MenuItem {
                        label: if snap.study_running {
                            tr("Pausar").to_string()
                        } else {
                            tr("Reanudar").to_string()
                        },
                        active: false,
                        submenu: false,
                        danger: false,
                        effect: ItemEffect::Action(MenuAction::ToggleStudyPause),
                    });
                    items.push(MenuItem {
                        label: tr("Reiniciar").to_string(),
                        active: false,
                        submenu: false,
                        danger: false,
                        effect: ItemEffect::Action(MenuAction::ResetStudy),
                    });
                    items.push(MenuItem {
                        label: tr("Detener estudio").to_string(),
                        active: false,
                        submenu: false,
                        danger: true,
                        effect: ItemEffect::Action(MenuAction::StopStudy),
                    });
                }
                items.push(MenuItem {
                    label: truncate_label(tr("Modo No Molestar en Pomodoro"), 22),
                    active: snap.pomodoro_dnd,
                    submenu: false,
                    danger: false,
                    effect: ItemEffect::Action(MenuAction::TogglePomodoroDnd),
                });
                items
            }
            MenuPage::Themes => {
                let mut items = vec![back_item()];
                for &theme in ThemeId::ALL {
                    items.push(MenuItem {
                        label: truncate_label(theme.display_name(), 22),
                        active: theme == snap.active_theme,
                        submenu: false,
                        danger: false,
                        effect: ItemEffect::Action(MenuAction::SelectTheme(theme)),
                    });
                }
                items
            }
            MenuPage::Sounds => {
                let mut items = vec![back_item()];
                for &preset in &AlarmSoundPreset::ALL {
                    items.push(MenuItem {
                        label: truncate_label(preset.display_name(), 22),
                        active: preset == snap.active_sound,
                        submenu: false,
                        danger: false,
                        effect: ItemEffect::Action(MenuAction::SelectSound(preset)),
                    });
                }
                items
            }
            MenuPage::Toys => std::iter::once(back_item())
                .chain(crate::state::ToyKind::ALL.into_iter().map(|kind| MenuItem {
                    label: kind.menu_label().to_string(),
                    active: false,
                    submenu: false,
                    danger: false,
                    effect: ItemEffect::Action(MenuAction::SpawnToy(kind)),
                }))
                .collect(),
            MenuPage::Plugins => std::iter::once(back_item())
                .chain(snap.plugin_commands.iter().map(|cmd| MenuItem {
                    label: truncate_label(&cmd.label, 26),
                    active: false,
                    submenu: false,
                    danger: false,
                    effect: ItemEffect::Action(MenuAction::RunPluginCommand(cmd.clone())),
                }))
                .collect(),
            MenuPage::Gestures => vec![
                back_item(),
                MenuItem {
                    label: tr("Lanzar pelotita").to_string(),
                    active: false,
                    submenu: false,
                    danger: false,
                    effect: ItemEffect::Action(MenuAction::SpawnToy(crate::state::ToyKind::Ball)),
                },
                MenuItem {
                    label: tr("Lanzar galleta").to_string(),
                    active: false,
                    submenu: false,
                    danger: false,
                    effect: ItemEffect::Action(MenuAction::SpawnToy(
                        crate::state::ToyKind::Cookie,
                    )),
                },
                MenuItem {
                    label: tr("Saludar").to_string(),
                    active: false,
                    submenu: false,
                    danger: false,
                    effect: ItemEffect::Action(MenuAction::TriggerGesture(
                        CompanionState::Wave,
                        true,
                    )),
                },
                MenuItem {
                    label: tr("Bailar").to_string(),
                    active: false,
                    submenu: false,
                    danger: false,
                    effect: ItemEffect::Action(MenuAction::TriggerGesture(
                        CompanionState::Dance,
                        true,
                    )),
                },
                MenuItem {
                    label: tr("Feliz").to_string(),
                    active: false,
                    submenu: false,
                    danger: false,
                    effect: ItemEffect::Action(MenuAction::TriggerGesture(
                        CompanionState::Happy,
                        true,
                    )),
                },
                MenuItem {
                    label: tr("Guiño").to_string(),
                    active: false,
                    submenu: false,
                    danger: false,
                    effect: ItemEffect::Action(MenuAction::TriggerGesture(
                        CompanionState::Wink,
                        true,
                    )),
                },
                MenuItem {
                    label: tr("Modo gamer").to_string(),
                    active: false,
                    submenu: false,
                    danger: false,
                    effect: ItemEffect::Action(MenuAction::TriggerGesture(
                        CompanionState::Gaming,
                        false,
                    )),
                },
                MenuItem {
                    label: tr("Tomar té").to_string(),
                    active: false,
                    submenu: false,
                    danger: false,
                    effect: ItemEffect::Action(MenuAction::TriggerGesture(
                        CompanionState::Drinking,
                        true,
                    )),
                },
                MenuItem {
                    label: tr("Comer galleta").to_string(),
                    active: false,
                    submenu: false,
                    danger: false,
                    effect: ItemEffect::Action(MenuAction::TriggerGesture(
                        CompanionState::Snack,
                        true,
                    )),
                },
                MenuItem {
                    label: tr("Siesta").to_string(),
                    active: false,
                    submenu: false,
                    danger: false,
                    effect: ItemEffect::Action(MenuAction::TriggerGesture(
                        CompanionState::Sleep,
                        false,
                    )),
                },
            ],
            MenuPage::Settings => vec![
                back_item(),
                MenuItem {
                    label: truncate_label(tr("Detectar música"), 22),
                    active: snap.auto_music,
                    submenu: false,
                    danger: false,
                    effect: ItemEffect::Action(MenuAction::ToggleAutoMusic),
                },
                MenuItem {
                    label: truncate_label(tr("Detectar juegos, series y estudio"), 22),
                    active: snap.auto_activity,
                    submenu: false,
                    danger: false,
                    effect: ItemEffect::Action(MenuAction::ToggleAutoActivity),
                },
                MenuItem {
                    label: truncate_label(tr("Movimiento automático"), 22),
                    active: snap.auto_move,
                    submenu: false,
                    danger: false,
                    effect: ItemEffect::Action(MenuAction::ToggleAutoMove),
                },
                MenuItem {
                    label: tr("Ritmo de acciones").to_string(),
                    active: false,
                    submenu: true,
                    danger: false,
                    effect: ItemEffect::Navigate(MenuPage::Pace),
                },
                MenuItem {
                    label: if snap.gravity {
                        tr("Gravedad: Sí").to_string()
                    } else {
                        tr("Gravedad: No").to_string()
                    },
                    active: snap.gravity,
                    submenu: false,
                    danger: false,
                    effect: ItemEffect::Action(MenuAction::ToggleGravity),
                },
                MenuItem {
                    label: truncate_label(tr("Mensajitos bonitos"), 22),
                    active: snap.show_bubbles,
                    submenu: false,
                    danger: false,
                    effect: ItemEffect::Action(MenuAction::ToggleBubbles),
                },
                MenuItem {
                    label: if snap.autostart {
                        tr("Auto-inicio: Sí").to_string()
                    } else {
                        tr("Auto-inicio: No").to_string()
                    },
                    active: snap.autostart,
                    submenu: false,
                    danger: false,
                    effect: ItemEffect::Action(MenuAction::ToggleAutostart),
                },
                MenuItem {
                    label: trf("Tamaño: {0} px", &[&snap.size_px]),
                    active: false,
                    submenu: true,
                    danger: false,
                    effect: ItemEffect::Navigate(MenuPage::Size),
                },
            ],
            MenuPage::Pace => {
                let mut items = vec![back_item()];
                for &pace in &ActionPace::ALL {
                    items.push(MenuItem {
                        label: truncate_label(pace.display_name(), 22),
                        active: pace == snap.active_pace,
                        submenu: false,
                        danger: false,
                        effect: ItemEffect::Action(MenuAction::SetActionPace(pace)),
                    });
                }
                items
            }
            MenuPage::Size => {
                let mut items = vec![back_item()];
                for (label, px) in [
                    (tr("Pequeña (145 px)"), 145),
                    (tr("Mediana (190 px)"), 190),
                    (tr("Grande (235 px)"), 235),
                    (tr("Extra grande (285 px)"), 285),
                ] {
                    items.push(MenuItem {
                        label: label.to_string(),
                        active: (snap.size_px - px).abs() <= 10,
                        submenu: false,
                        danger: false,
                        effect: ItemEffect::Action(MenuAction::SetSize(px)),
                    });
                }
                items
            }
            MenuPage::ChibiLink => {
                let mut items = vec![back_item()];
                if snap.link_has_saved {
                    items.push(MenuItem {
                        label: if snap.link_connected {
                            tr("Desconectar Chibi Link").to_string()
                        } else {
                            tr("Conectar").to_string()
                        },
                        active: snap.link_connected,
                        submenu: false,
                        danger: false,
                        effect: ItemEffect::Action(MenuAction::ToggleChibiLink),
                    });
                }
                items.push(MenuItem {
                    label: if snap.link_connected {
                        if !snap.link_peer_name.is_empty() {
                            truncate_label(snap.link_peer_name, 22)
                        } else {
                            tr("Conectado (esperando amigo...)").to_string()
                        }
                    } else {
                        tr("Desconectado (sin tráfico)").to_string()
                    },
                    active: snap.link_connected,
                    submenu: false,
                    danger: false,
                    effect: ItemEffect::Action(MenuAction::CheckChibiLinkPeer),
                });
                items.push(MenuItem {
                    label: truncate_label(tr("Generar código nuevo..."), 22),
                    active: false,
                    submenu: false,
                    danger: false,
                    effect: ItemEffect::Action(MenuAction::NewChibiLinkCode),
                });
                items.push(MenuItem {
                    label: tr("Abrir Chibi Studio").to_string(),
                    active: false,
                    submenu: false,
                    danger: false,
                    effect: ItemEffect::Action(MenuAction::OpenStudio),
                });
                if snap.link_has_saved {
                    items.push(MenuItem {
                        label: tr("Olvidar última conexión").to_string(),
                        active: false,
                        submenu: false,
                        danger: true,
                        effect: ItemEffect::Action(MenuAction::ForgetChibiLink),
                    });
                }
                items
            }
        }
    }

    fn layout_rect(&self, item_count: usize) -> (f32, f32, f32, f32) {
        let w = MENU_WIDTH.min(self.canvas_w - 12.0).max(150.0);
        let max_h = (self.canvas_h - 12.0).max(80.0);
        let content_h = HEADER_HEIGHT + PAD_Y * 2.0 + (item_count as f32) * ROW_HEIGHT;
        let h = content_h.min(max_h);
        let x = ((self.canvas_w - w) * 0.5).max(6.0);
        let y = ((self.canvas_h - h) * 0.5).max(6.0);
        (x, y, w, h)
    }

    /// Rows shrink on small companions so the last entries ("Salir") stay reachable.
    fn row_height(menu_h: f32, item_count: usize) -> f32 {
        ((menu_h - HEADER_HEIGHT - PAD_Y * 2.0) / item_count.max(1) as f32).min(ROW_HEIGHT)
    }

    fn hit_test_row(&self, mx: f32, my: f32, item_count: usize) -> Option<usize> {
        let (x, y, w, h) = self.layout_rect(item_count);
        if mx < x || mx > x + w || my < y || my > y + h {
            return None;
        }
        let rows_top = y + HEADER_HEIGHT + PAD_Y;
        if my < rows_top {
            return None;
        }
        let idx = ((my - rows_top) / Self::row_height(h, item_count)).floor() as isize;
        if idx >= 0 && (idx as usize) < item_count {
            Some(idx as usize)
        } else {
            None
        }
    }

    pub fn on_cursor_moved(&mut self, mx: f32, my: f32, snap: &MenuSnapshot<'_>) -> bool {
        if !self.open {
            return false;
        }
        let count = self.build_items(snap).len();
        let next = self.hit_test_row(mx, my, count);
        if next != self.hovered {
            self.hovered = next;
            true
        } else {
            false
        }
    }

    pub fn on_left_click(&mut self, mx: f32, my: f32, snap: &MenuSnapshot<'_>) -> Option<MenuAction> {
        if !self.open {
            return None;
        }
        let items = self.build_items(snap);
        let (x, y, w, h) = self.layout_rect(items.len());
        if mx < x || mx > x + w || my < y || my > y + h {
            self.close();
            return None;
        }
        let idx = self.hit_test_row(mx, my, items.len())?;
        match &items[idx].effect {
            ItemEffect::Navigate(page) => {
                self.page = *page;
                self.hovered = None;
                None
            }
            ItemEffect::Action(action) => {
                let act = action.clone();
                self.close();
                Some(act)
            }
        }
    }

    pub fn draw(
        &self,
        pixmap: &mut Pixmap,
        font: Option<&TextFont>,
        snap: &MenuSnapshot<'_>,
        pal: &ThemePalette,
    ) {
        if !self.open {
            return;
        }
        let items = self.build_items(snap);
        let (x, y, w, h) = self.layout_rect(items.len());

        // Drop shadow
        if let Some(shadow) = rounded_rect(x + 2.0, y + 4.0, w, h, 12.0) {
            let mut sp = Paint::default();
            sp.anti_alias = true;
            sp.set_color(Color::from_rgba8(6, 4, 12, 125));
            pixmap.fill_path(&shadow, &sp, FillRule::Winding, Transform::identity(), None);
        }

        // Card background + border
        if let Some(card) = rounded_rect(x, y, w, h, 12.0) {
            let mut bg = Paint::default();
            bg.anti_alias = true;
            bg.set_color(Color::from_rgba8(pal.bg[0], pal.bg[1], pal.bg[2], 246));
            pixmap.fill_path(&card, &bg, FillRule::Winding, Transform::identity(), None);

            let mut border = Paint::default();
            border.anti_alias = true;
            border.set_color(Color::from_rgba8(
                pal.border[0],
                pal.border[1],
                pal.border[2],
                245,
            ));
            let stroke = Stroke {
                width: 1.5,
                line_join: LineJoin::Round,
                ..Default::default()
            };
            pixmap.stroke_path(&card, &border, &stroke, Transform::identity(), None);
        }

        // Header bar tint & divider
        if let Some(hdr) = rounded_rect(x + 1.5, y + 1.5, w - 3.0, HEADER_HEIGHT - 1.5, 10.0) {
            let mut hp = Paint::default();
            hp.anti_alias = true;
            hp.set_color(Color::from_rgba8(
                pal.surface[0],
                pal.surface[1],
                pal.surface[2],
                235,
            ));
            pixmap.fill_path(&hdr, &hp, FillRule::Winding, Transform::identity(), None);
        }
        if let Some(rect) = Rect::from_xywh(x + 8.0, y + HEADER_HEIGHT, w - 16.0, 1.0) {
            let mut dp = Paint::default();
            dp.set_color(Color::from_rgba8(pal.border[0], pal.border[1], pal.border[2], 190));
            pixmap.fill_rect(rect, &dp, Transform::identity(), None);
        }

        if let Some(font) = font {
            draw_text_simple(
                pixmap,
                font,
                self.title(),
                x + PAD_X + 2.0,
                y + 20.0,
                12.5,
                pal.accent,
            );
        }

        // Rows
        let row_h = Self::row_height(h, items.len());
        let rows_top = y + HEADER_HEIGHT + PAD_Y;
        for (i, item) in items.iter().enumerate() {
            let ry = rows_top + (i as f32) * row_h;
            let is_hovered = self.hovered == Some(i);
            if is_hovered {
                if let Some(hl) = rounded_rect(x + 5.0, ry + 1.0, w - 10.0, row_h - 2.0, 7.0) {
                    let mut hp = Paint::default();
                    hp.anti_alias = true;
                    hp.set_color(Color::from_rgba8(
                        pal.hover[0],
                        pal.hover[1],
                        pal.hover[2],
                        245,
                    ));
                    pixmap.fill_path(&hl, &hp, FillRule::Winding, Transform::identity(), None);
                }
            }

            // Active accent dot
            if item.active {
                if let Some(dot_r) = Rect::from_xywh(x + 11.0, ry + row_h * 0.5 - 3.0, 6.0, 6.0)
                {
                    if let Some(dot) = PathBuilder::from_oval(dot_r) {
                        let mut ap = Paint::default();
                        ap.anti_alias = true;
                        ap.set_color(Color::from_rgba8(
                            pal.accent[0],
                            pal.accent[1],
                            pal.accent[2],
                            255,
                        ));
                        pixmap.fill_path(&dot, &ap, FillRule::Winding, Transform::identity(), None);
                    }
                }
            }

            if let Some(font) = font {
                let text_rgb = if item.danger {
                    [245, 105, 120]
                } else if item.active {
                    pal.accent
                } else {
                    pal.text
                };
                let text_x = if item.active { x + 22.0 } else { x + PAD_X + 2.0 };
                draw_text_simple(pixmap, font, &item.label, text_x, ry + row_h * 0.5 + 4.5, 12.0, text_rgb);

                if item.submenu {
                    draw_text_simple(
                        pixmap,
                        font,
                        ">",
                        x + w - 18.0,
                        ry + row_h * 0.5 + 4.5,
                        12.0,
                        pal.text_muted,
                    );
                }
            }
        }
    }
}

fn back_item() -> MenuItem {
    MenuItem {
        label: tr("< Volver").to_string(),
        active: false,
        submenu: false,
        danger: false,
        effect: ItemEffect::Navigate(MenuPage::Root),
    }
}

fn truncate_label(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('.');
        out
    }
}

fn draw_text_simple(
    pixmap: &mut Pixmap,
    font: &TextFont,
    text: &str,
    start_x: f32,
    baseline_y: f32,
    font_px: f32,
    rgb: [u8; 3],
) {
    let pw = pixmap.width() as i32;
    let ph = pixmap.height() as i32;
    let data = pixmap.data_mut();
    let (tr, tg, tb) = (rgb[0] as f32, rgb[1] as f32, rgb[2] as f32);
    let mut pen_x = start_x;

    for ch in text.chars() {
        if ch.is_whitespace() {
            let (m, _) = font.rasterize(' ', font_px);
            pen_x += m.advance_width;
            continue;
        }
        if !font.has_glyph(ch) {
            continue;
        }
        let (metrics, bitmap) = font.rasterize(ch, font_px);
        let ox = (pen_x + metrics.xmin as f32).round() as i32;
        let oy = (baseline_y - metrics.height as f32 - metrics.ymin as f32).round() as i32;
        for row in 0..metrics.height as i32 {
            let py = oy + row;
            if py < 0 || py >= ph {
                continue;
            }
            for col in 0..metrics.width as i32 {
                let px = ox + col;
                if px < 0 || px >= pw {
                    continue;
                }
                let cov = bitmap[(row as usize) * metrics.width + (col as usize)];
                if cov == 0 {
                    continue;
                }
                let sa = cov as f32 / 255.0;
                let inv = 1.0 - sa;
                let idx = ((py as usize) * (pw as usize) + (px as usize)) * 4;
                data[idx] = (tr * sa + data[idx] as f32 * inv).clamp(0.0, 255.0) as u8;
                data[idx + 1] = (tg * sa + data[idx + 1] as f32 * inv).clamp(0.0, 255.0) as u8;
                data[idx + 2] = (tb * sa + data[idx + 2] as f32 * inv).clamp(0.0, 255.0) as u8;
                data[idx + 3] =
                    ((sa * 255.0) + data[idx + 3] as f32 * inv).clamp(0.0, 255.0) as u8;
            }
        }
        pen_x += metrics.advance_width;
    }
}

fn rounded_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let r = r.min(w * 0.45).min(h * 0.45);
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.quad_to(x + w, y, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.quad_to(x + w, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.quad_to(x, y + h, x, y + h - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();
    pb.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn sample_chars() -> Vec<CharacterEntry> {
        vec![
            CharacterEntry {
                id: "drx-akali-elite".to_string(),
                name: "DRX Akali (Elite)".to_string(),
                dir: PathBuf::from("characters/drx-akali-elite"),
            },
            CharacterEntry {
                id: "rias".to_string(),
                name: "Rias".to_string(),
                dir: PathBuf::from("characters/rias"),
            },
        ]
    }

    #[test]
    fn menu_navigates_to_characters_and_selects_akali() {
        let chars = sample_chars();
        let snap = MenuSnapshot {
            characters: &chars,
            active_character_id: "rias",
            active_character_name: "Rias",
            active_theme: ThemeId::Dark,
            active_sound: AlarmSoundPreset::Chime,
            active_pace: ActionPace::Normal,
            study_mode: StudyTimerMode::Off,
            study_running: false,
            pomodoro_dnd: true,
            auto_music: true,
            auto_activity: true,
            auto_move: true,
            ai_enabled: false,
            show_bubbles: true,
            size_px: 195,
            gravity: true,
            autostart: false,
            link_connected: false,
            link_has_saved: false,
            link_peer_name: "",
            plugin_commands: &[],
        };
        let mut menu = UnixContextMenu::new();
        menu.toggle(347.0, 323.0);
        assert!(menu.is_open());

        // Click row 0 ("Personaje: ...") -> navigates to Characters submenu
        let (x, y, _, _) = menu.layout_rect(menu.build_items(&snap).len());
        let act = menu.on_left_click(x + 40.0, y + HEADER_HEIGHT + PAD_Y + 10.0, &snap);
        assert!(act.is_none());
        assert_eq!(menu.page, MenuPage::Characters);

        // Row 0 is "< Volver", row 1 is "DRX Akali (Elite)"
        let (cx, cy, _, _) = menu.layout_rect(menu.build_items(&snap).len());
        let selected = menu.on_left_click(
            cx + 40.0,
            cy + HEADER_HEIGHT + PAD_Y + ROW_HEIGHT + 10.0,
            &snap,
        );
        assert_eq!(
            selected,
            Some(MenuAction::SelectCharacter("drx-akali-elite".to_string()))
        );
        assert!(!menu.is_open());
    }

    #[test]
    fn plugin_commands_get_their_own_page() {
        let chars = sample_chars();
        let commands = [PluginMenuCommand {
            plugin_id: "p".into(),
            command_id: "hi".into(),
            label: "Hi".into(),
        }];
        let snap = MenuSnapshot {
            characters: &chars,
            active_character_id: "rias",
            active_character_name: "Rias",
            active_theme: ThemeId::Dark,
            active_sound: AlarmSoundPreset::Chime,
            active_pace: ActionPace::Normal,
            study_mode: StudyTimerMode::Off,
            study_running: false,
            pomodoro_dnd: true,
            auto_music: true,
            auto_activity: true,
            auto_move: true,
            ai_enabled: false,
            show_bubbles: true,
            size_px: 120,
            gravity: true,
            autostart: false,
            link_connected: false,
            link_has_saved: false,
            link_peer_name: "",
            plugin_commands: &commands,
        };
        let mut menu = UnixContextMenu::new();
        let root = menu.build_items(&snap);
        assert_eq!(root.len(), 9);
        assert!(matches!(root[4].effect, ItemEffect::Navigate(MenuPage::Toys)));
        assert!(matches!(root[5].effect, ItemEffect::Navigate(MenuPage::Plugins)));
        menu.page = MenuPage::Plugins;
        assert!(matches!(
            &menu.build_items(&snap)[1].effect,
            ItemEffect::Action(MenuAction::RunPluginCommand(c)) if c == &commands[0]
        ));
    }

    #[test]
    fn studio_and_quit_stay_reachable_on_the_smallest_companion() {
        let chars = sample_chars();
        let snap = MenuSnapshot {
            characters: &chars,
            active_character_id: "rias",
            active_character_name: "Rias",
            active_theme: ThemeId::Dark,
            active_sound: AlarmSoundPreset::Chime,
            active_pace: ActionPace::Normal,
            study_mode: StudyTimerMode::Off,
            study_running: false,
            pomodoro_dnd: true,
            auto_music: true,
            auto_activity: true,
            auto_move: true,
            ai_enabled: true,
            show_bubbles: true,
            size_px: 120,
            gravity: true,
            autostart: false,
            link_connected: false,
            link_has_saved: false,
            link_peer_name: "",
            plugin_commands: &[],
        };
        let menu = UnixContextMenu::new();
        assert!(matches!(menu.build_items(&snap)[1].effect, ItemEffect::Action(MenuAction::Opinion)));
        for (from_end, expected) in [(3, MenuAction::OpenStudio), (1, MenuAction::Quit)] {
            let mut menu = UnixContextMenu::new();
            menu.toggle(272.0, 248.0);
            let count = menu.build_items(&snap).len();
            let (x, y, _, h) = menu.layout_rect(count);
            let row = UnixContextMenu::row_height(h, count);
            let my = y + HEADER_HEIGHT + PAD_Y + row * ((count - from_end) as f32 + 0.5);
            assert_eq!(menu.on_left_click(x + 40.0, my, &snap), Some(expected));
        }
    }

    #[test]
    fn menu_closes_on_outside_click_and_draws_cleanly() {
        let chars = sample_chars();
        let snap = MenuSnapshot {
            characters: &chars,
            active_character_id: "drx-akali-elite",
            active_character_name: "DRX Akali (Elite)",
            active_theme: ThemeId::Ocean,
            active_sound: AlarmSoundPreset::Chime,
            active_pace: ActionPace::Normal,
            study_mode: StudyTimerMode::PomodoroFocus,
            study_running: true,
            pomodoro_dnd: true,
            auto_music: true,
            auto_activity: true,
            auto_move: true,
            ai_enabled: false,
            show_bubbles: true,
            size_px: 195,
            gravity: true,
            autostart: false,
            link_connected: false,
            link_has_saved: false,
            link_peer_name: "",
            plugin_commands: &[],
        };
        let mut menu = UnixContextMenu::new();
        menu.toggle(347.0, 323.0);

        let mut pm = Pixmap::new(347, 323).expect("valid pixmap");
        menu.draw(&mut pm, None, &snap, &ThemeId::Ocean.palette());
        assert!(pm.data().iter().any(|&b| b != 0));

        let act = menu.on_left_click(2.0, 2.0, &snap);
        assert!(act.is_none());
        assert!(!menu.is_open());
    }

    #[test]
    fn menu_navigates_to_chibi_link_and_toggles() {
        let chars = sample_chars();
        let snap = MenuSnapshot {
            characters: &chars,
            active_character_id: "rias",
            active_character_name: "Rias",
            active_theme: ThemeId::Dark,
            active_sound: AlarmSoundPreset::Chime,
            active_pace: ActionPace::Normal,
            study_mode: StudyTimerMode::Off,
            study_running: false,
            pomodoro_dnd: true,
            auto_music: true,
            auto_activity: true,
            auto_move: true,
            ai_enabled: false,
            show_bubbles: true,
            size_px: 195,
            gravity: true,
            autostart: false,
            link_connected: true,
            link_has_saved: true,
            link_peer_name: "Lenis",
            plugin_commands: &[],
        };
        let mut menu = UnixContextMenu::new();
        menu.toggle(347.0, 323.0);
        let items = menu.build_items(&snap);
        let link_idx = items
            .iter()
            .position(|it| it.label.starts_with("Chibi Link"))
            .expect("Chibi Link entry in root menu");
        let (x, y, _, h) = menu.layout_rect(items.len());
        let row = UnixContextMenu::row_height(h, items.len());
        let act = menu.on_left_click(x + 40.0, y + HEADER_HEIGHT + PAD_Y + row * (link_idx as f32 + 0.5), &snap);
        assert!(act.is_none());
        assert_eq!(menu.page, MenuPage::ChibiLink);

        // Row 1 is ToggleChibiLink (row 0 is Back)
        let sub_items = menu.build_items(&snap);
        let (sx, sy, _, sh) = menu.layout_rect(sub_items.len());
        let srow = UnixContextMenu::row_height(sh, sub_items.len());
        assert_eq!(
            menu.on_left_click(sx + 40.0, sy + HEADER_HEIGHT + PAD_Y + srow * 1.5, &snap),
            Some(MenuAction::ToggleChibiLink)
        );
    }
}
