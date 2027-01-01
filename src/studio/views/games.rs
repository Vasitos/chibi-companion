//! Interactive Games Arena in Chibi Studio:
//! Built-in lively mini-games (Tic-Tac-Toe, Shell/Cup Game, Ball Rally) +
//! dynamic tabs unlocked when downloadable game extensions (`chess`, `minesweeper`) are installed.

use std::sync::mpsc::{self, Receiver};

use chibi_companion::games::ball_rally::BallRally;
use chibi_companion::games::chess::{
    fetch_daily_puzzle, fetch_daily_turn_games, fetch_player_stats, ChessGame, ChessMove,
    ChessStatus, Color as ChessColor, DailyPuzzle, DailyTurnGame, PlayerStats,
};
use chibi_companion::games::minesweeper::{
    Difficulty as MineDifficulty, HintKind, MineStatus, Minesweeper,
};
use chibi_companion::games::shell_game::{ShellDifficulty, ShellGame, ShellPhase};
use chibi_companion::games::{emit_game_reaction, tic_tac_toe::{Cell, Difficulty as TttDifficulty, Outcome, TicTacToe}};
use chibi_companion::i18n::{tr, trf};
use chibi_companion::plugin_host;
use eframe::egui::{
    self, Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2,
};

use crate::studio::theme_bridge::{color, success, warning};
use crate::studio::widgets::{badge, card, chip, muted, primary, section, title};
use crate::studio::Cx;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActiveGameTab {
    #[default]
    TicTacToe,
    ShellGame,
    BallRally,
    Chess,
    Minesweeper,
}

enum ChessFetchMsg {
    Done {
        turns: Result<Vec<DailyTurnGame>, String>,
        puzzle: Result<DailyPuzzle, String>,
        stats: Result<PlayerStats, String>,
    },
}

pub struct GamesView {
    tab: ActiveGameTab,
    ttt: TicTacToe,
    shell: ShellGame,
    ball: BallRally,
    // Downloadable Chess extension state (only used when installed & enabled)
    chess: ChessGame,
    chess_selected: Option<usize>,
    chess_ai_depth: u8,
    chess_user_draft: String,
    chess_user_synced: bool,
    chess_turns: Vec<DailyTurnGame>,
    chess_puzzle: Option<DailyPuzzle>,
    chess_stats: Option<PlayerStats>,
    chess_status_msg: Option<String>,
    chess_loading: bool,
    chess_rx: Option<Receiver<ChessFetchMsg>>,
    // Downloadable Minesweeper extension state
    mine: Minesweeper,
    mine_recorded_win: bool,
    last_frame_t: Option<f64>,
    /// Last live reaction spoken by the desktop chibi during gameplay.
    chibi_reaction: String,
    ball_last_combo: u32,
}

impl Default for GamesView {
    fn default() -> Self {
        Self {
            tab: ActiveGameTab::TicTacToe,
            ttt: TicTacToe::default(),
            shell: ShellGame::default(),
            ball: BallRally::default(),
            chess: ChessGame::default(),
            chess_selected: None,
            chess_ai_depth: 2,
            chess_user_draft: String::new(),
            chess_user_synced: false,
            chess_turns: Vec::new(),
            chess_puzzle: None,
            chess_stats: None,
            chess_status_msg: None,
            chess_loading: false,
            chess_rx: None,
            mine: Minesweeper::default(),
            mine_recorded_win: false,
            last_frame_t: None,
            chibi_reaction: String::new(),
            ball_last_combo: 0,
        }
    }
}

impl GamesView {
    pub fn select_by_key(&mut self, key: &str) {
        self.tab = match key.trim() {
            "shell" => ActiveGameTab::ShellGame,
            "ball" => ActiveGameTab::BallRally,
            "chess" => ActiveGameTab::Chess,
            "minesweeper" => ActiveGameTab::Minesweeper,
            _ => ActiveGameTab::TicTacToe,
        };
    }

    fn react(&mut self, pose: &str, msg: impl Into<String>, particles: &str, dur: f32) {
        let msg = msg.into();
        self.chibi_reaction = msg.clone();
        emit_game_reaction(pose, &msg, particles, dur);
    }
    fn poll_chess_bg(&mut self) {
        let Some(rx) = &self.chess_rx else {
            return;
        };
        if let Ok(ChessFetchMsg::Done {
            turns,
            puzzle,
            stats,
        }) = rx.try_recv()
        {
            self.chess_loading = false;
            self.chess_rx = None;
            let mut errs = Vec::new();
            match turns {
                Ok(list) => self.chess_turns = list,
                Err(e) => errs.push(e),
            }
            if let Ok(pz) = puzzle {
                self.chess_puzzle = Some(pz);
            }
            if let Ok(st) = stats {
                self.chess_stats = Some(st);
            }
            self.chess_status_msg = errs.into_iter().next();
        }
    }

    pub fn flush(&mut self, ctx: &egui::Context, cx: &mut Cx) {
        let user = self.chess_user_draft.trim();
        if self.chess_user_synced && user != cx.settings.chess_com_username
            && cx.update_settings(|s| s.chess_com_username = user.to_owned())
        {
            self.fetch_chess_com(user.to_owned(), ctx.clone());
        }
    }

    fn fetch_chess_com(&mut self, username: String, ctx: egui::Context) {
        if self.chess_loading {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.chess_rx = Some(rx);
        self.chess_loading = true;
        self.chess_status_msg = None;
        std::thread::spawn(move || {
            let puzzle = fetch_daily_puzzle();
            let (turns, stats) = if username.trim().is_empty() {
                (Ok(Vec::new()), Ok(PlayerStats::default()))
            } else {
                (fetch_daily_turn_games(&username), fetch_player_stats(&username))
            };
            let _ = tx.send(ChessFetchMsg::Done {
                turns,
                puzzle,
                stats,
            });
            ctx.request_repaint();
        });
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        self.poll_chess_bg();
        if !self.chess_user_synced {
            self.chess_user_draft = cx.settings.chess_com_username.clone();
            self.chess_user_synced = true;
        }

        let p = cx.palette();
        let now = ui.ctx().input(|i| i.time);
        let dt = self
            .last_frame_t
            .map(|prev| (now - prev) as f32)
            .unwrap_or(0.016)
            .clamp(0.0, 0.05);
        self.last_frame_t = Some(now);

        let plugins_root = plugin_host::plugins_dir();
        let has_chess = plugin_host::is_game_extension_enabled(
            &plugins_root,
            &cx.settings.enabled_plugins,
            "chess",
        );
        let has_mine = plugin_host::is_game_extension_enabled(
            &plugins_root,
            &cx.settings.enabled_plugins,
            "minesweeper",
        );
        if (self.tab == ActiveGameTab::Chess && !has_chess)
            || (self.tab == ActiveGameTab::Minesweeper && !has_mine)
        {
            self.tab = ActiveGameTab::TicTacToe;
        }

        ui.horizontal_wrapped(|ui| {
            title(
                ui,
                &p,
                tr("Juegos con tu chibi"),
                tr("Minijuegos interactivos y animados para jugar directo con tu compañero"),
            );
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            let mut tabs = vec![
                (ActiveGameTab::TicTacToe, tr("3 en raya"), false),
                (ActiveGameTab::ShellGame, tr("¿Dónde está la bolita?"), false),
                (ActiveGameTab::BallRally, tr("Pelota interactiva"), false),
            ];
            if has_chess {
                tabs.push((ActiveGameTab::Chess, tr("Ajedrez"), !self.chess_turns.is_empty()));
            }
            if has_mine {
                tabs.push((ActiveGameTab::Minesweeper, tr("Buscaminas"), false));
            }
            for (tab, label, marked) in tabs {
                if chip(ui, &p, label, self.tab == tab, marked).clicked() {
                    self.tab = tab;
                }
            }
        });
        if !has_chess || !has_mine {
            ui.add_space(2.0);
            muted(
                ui,
                &p,
                tr("¿Quieres Ajedrez (con avisos de Chess.com) o Buscaminas? Descárgalos desde Extensiones → Juegos."),
            );
        }
        if !self.chibi_reaction.is_empty() {
            ui.add_space(6.0);
            egui::Frame::new()
                .fill(color(p.surface))
                .stroke(egui::Stroke::new(1.0_f32, color(p.accent).gamma_multiply(0.55)))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        badge(ui, tr("Tu chibi dice"), color(p.accent));
                        ui.label(RichText::new(&self.chibi_reaction).color(color(p.text)));
                    });
                });
        }
        ui.add_space(10.0);

        egui::ScrollArea::vertical()
            .id_salt("games_scroll")
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(940.0) - 8.0);
                match self.tab {
                    ActiveGameTab::TicTacToe => self.ui_tic_tac_toe(ui, cx),
                    ActiveGameTab::ShellGame => self.ui_shell_game(ui, cx, dt),
                    ActiveGameTab::BallRally => self.ui_ball_rally(ui, cx, dt),
                    ActiveGameTab::Chess => self.ui_chess(ui, cx),
                    ActiveGameTab::Minesweeper => self.ui_minesweeper(ui, cx, dt),
                }
            });
    }

    fn ui_tic_tac_toe(&mut self, ui: &mut Ui, cx: &Cx) {
        let p = cx.palette();
        card(&p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                section(ui, tr("3 en raya"));
                ui.add_space(12.0);
                for (diff, label) in [
                    (TttDifficulty::Casual, tr("Casual")),
                    (TttDifficulty::Normal, tr("Normal")),
                    (TttDifficulty::Unbeatable, tr("Imbatible")),
                ] {
                    if chip(ui, &p, label, self.ttt.difficulty == diff, false).clicked() {
                        self.ttt.difficulty = diff;
                        self.ttt.reset_round();
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(tr("Nueva ronda")).clicked() {
                        self.ttt.reset_round();
                    }
                });
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                badge(ui, &trf("Tú: {0}", &[&self.ttt.player_wins]), success(&p));
                badge(ui, &trf("Chibi: {0}", &[&self.ttt.chibi_wins]), color(p.accent));
                badge(ui, &trf("Empates: {0}", &[&self.ttt.draws]), color(p.text_muted));
            });
            ui.add_space(10.0);

            let status_text = match self.ttt.outcome {
                Outcome::InProgress => tr("Tu turno (X) — ¡elige una casilla!"),
                Outcome::PlayerWin(_) => tr("¡Ganaste esta ronda! Tu chibi aplaude feliz~"),
                Outcome::ChibiWin(_) => tr("¡Tu chibi ganó esta vez! ¿Revancha?"),
                Outcome::Draw => tr("¡Empate cerrado! Nadie cedió ni un paso."),
            };
            ui.label(RichText::new(status_text).strong().color(color(p.accent)));
            ui.add_space(10.0);

            let board_size = 276.0;
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(board_size), Sense::hover());
            let cell_w = board_size / 3.0;
            let painter = ui.painter_at(rect);

            let win_line = match self.ttt.outcome {
                Outcome::PlayerWin(l) | Outcome::ChibiWin(l) => Some(l),
                _ => None,
            };

            for i in 0..9 {
                let row = (i / 3) as f32;
                let col = (i % 3) as f32;
                let cr = Rect::from_min_size(
                    Pos2::new(rect.left() + col * cell_w + 4.0, rect.top() + row * cell_w + 4.0),
                    Vec2::splat(cell_w - 8.0),
                );
                let resp = ui.interact(cr, ui.id().with(("ttt_cell", i)), Sense::click());
                let is_win_cell = win_line.is_some_and(|l| l.contains(&i));
                let bg = if is_win_cell {
                    color(p.accent).gamma_multiply(0.24)
                } else if resp.hovered()
                    && self.ttt.board[i] == Cell::Empty
                    && self.ttt.outcome == Outcome::InProgress
                {
                    color(p.hover)
                } else {
                    color(p.bg)
                };
                painter.rect_filled(cr, CornerRadius::same(12), bg);
                painter.rect_stroke(
                    cr,
                    CornerRadius::same(12),
                    Stroke::new(
                        if is_win_cell { 2.2_f32 } else { 1.2_f32 },
                        if is_win_cell {
                            color(p.accent)
                        } else {
                            color(p.border)
                        },
                    ),
                    StrokeKind::Inside,
                );

                let c = cr.center();
                let r = cell_w * 0.26;
                match self.ttt.board[i] {
                    Cell::Player => {
                        let st = Stroke::new(5.0_f32, success(&p));
                        painter.line_segment([c - Vec2::splat(r), c + Vec2::splat(r)], st);
                        painter.line_segment(
                            [Pos2::new(c.x + r, c.y - r), Pos2::new(c.x - r, c.y + r)],
                            st,
                        );
                    }
                    Cell::Chibi => {
                        painter.circle_stroke(c, r, Stroke::new(5.0_f32, color(p.accent)));
                    }
                    Cell::Empty => {}
                }

                if resp.clicked() && self.ttt.play_player(i) {
                    match self.ttt.outcome {
                        Outcome::PlayerWin(_) => self.react(
                            "surprised",
                            tr("¡Me ganaste en 3 en raya! ¡Qué buena jugada!"),
                            "sparkle",
                            4.5,
                        ),
                        Outcome::ChibiWin(_) => self.react(
                            "dance",
                            tr("¡Gané yo en 3 en raya! ¿Quieres la revancha?"),
                            "heart",
                            4.5,
                        ),
                        Outcome::Draw => self.react(
                            "wink",
                            tr("¡Empate! Estamos muy parejos en 3 en raya~"),
                            "sparkle",
                            3.8,
                        ),
                        Outcome::InProgress => self.react(
                            "curious",
                            tr("Mmm… ¡ahora me toca a mí!"),
                            "sparkle",
                            2.4,
                        ),
                    }
                }
            }

            if let Some(line) = win_line {
                let center_of = |idx: usize| {
                    Pos2::new(
                        rect.left() + ((idx % 3) as f32 + 0.5) * cell_w,
                        rect.top() + ((idx / 3) as f32 + 0.5) * cell_w,
                    )
                };
                let strike_color = match self.ttt.outcome {
                    Outcome::PlayerWin(_) => success(&p),
                    _ => color(p.accent),
                };
                painter.line_segment(
                    [center_of(line[0]), center_of(line[2])],
                    Stroke::new(4.5_f32, strike_color.gamma_multiply(0.85)),
                );
            }
        });
    }

    fn ui_shell_game(&mut self, ui: &mut Ui, cx: &Cx, dt: f32) {
        let p = cx.palette();
        self.shell.tick(dt);
        if matches!(
            self.shell.phase,
            ShellPhase::Showing | ShellPhase::Shuffling | ShellPhase::Reveal { .. }
        ) {
            ui.ctx().request_repaint();
        }

        card(&p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                section(ui, tr("¿Dónde está la bolita?"));
                ui.add_space(8.0);
                for (diff, label) in [
                    (ShellDifficulty::Relaxed, tr("Relajado (3)")),
                    (ShellDifficulty::Classic, tr("Clásico (3)")),
                    (ShellDifficulty::Expert, tr("Experto (4)")),
                    (ShellDifficulty::Master, tr("Maestro (5)")),
                ] {
                    if chip(ui, &p, label, self.shell.difficulty == diff, false).clicked() {
                        self.shell.set_difficulty(diff);
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary(ui, &p, tr("Mezclar vasos")).clicked() {
                        self.shell.start_round();
                        self.react(
                            "wink",
                            trf(
                                "¡Nivel {0}! Sigue la bolita dorada sin parpadear~",
                                &[&self.shell.level],
                            ),
                            "sparkle",
                            3.5,
                        );
                    }
                });
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                badge(ui, &trf("Nivel {0}", &[&self.shell.level]), color(p.accent));
                badge(ui, &trf("Racha: {0}", &[&self.shell.streak]), success(&p));
                badge(
                    ui,
                    &trf("Mejor racha: {0}", &[&self.shell.best_streak]),
                    warning(&p),
                );
                badge(
                    ui,
                    &format!("{:.2}s", self.shell.swap_duration_secs()),
                    color(p.text_muted),
                );
            });
            ui.add_space(8.0);

            let prompt = match self.shell.phase {
                ShellPhase::Ready => tr("Pulsa «Mezclar vasos» y sigue con la vista la bolita dorada. Cada victoria sube la velocidad y añade engaños."),
                ShellPhase::Showing => tr("¡Mira bien dónde la esconde tu chibi!"),
                ShellPhase::Shuffling => tr("Mezclando… ¡no la pierdas de vista!"),
                ShellPhase::Guessing => tr("¿En qué recipiente quedó la bolita? Haz clic para elegir."),
                ShellPhase::Reveal { won: true, .. } => tr("¡Acertaste! Tu chibi salta sorprendido — ¡subes de nivel y va más rápido!"),
                ShellPhase::Reveal { won: false, .. } => tr("¡Te engañó! Estaba bajo otro vaso. ¡Inténtalo otra vez!"),
            };
            ui.label(RichText::new(prompt).strong().color(color(p.accent)));
            ui.add_space(10.0);

            let stage_w = ui.available_width().min(620.0);
            let stage_h = 250.0;
            let (stage, _) = ui.allocate_exact_size(Vec2::new(stage_w, stage_h), Sense::hover());
            let painter = ui.painter_at(stage);

            // Velvet casino tabletop with soft overhead spotlight and gold trim
            let felt_bg = Color32::from_rgb(16, 36, 32);
            let felt_surface = Color32::from_rgb(22, 54, 46);
            let gold_trim = Color32::from_rgb(224, 182, 86);
            painter.rect_filled(stage, CornerRadius::same(16), felt_bg);
            // Soft overhead spotlight glow
            painter.circle_filled(
                Pos2::new(stage.center().x, stage.top() + stage_h * 0.44),
                stage_w * 0.34,
                Color32::from_rgba_unmultiplied(245, 210, 115, 16),
            );
            // Felt table deck
            let table_y = stage.top() + stage_h * 0.78;
            let deck = Rect::from_min_max(
                Pos2::new(stage.left() + 8.0, table_y - 12.0),
                Pos2::new(stage.right() - 8.0, stage.bottom() - 8.0),
            );
            painter.rect_filled(deck, CornerRadius::same(10), felt_surface);
            painter.line_segment(
                [
                    Pos2::new(stage.left() + 14.0, table_y - 12.0),
                    Pos2::new(stage.right() - 14.0, table_y - 12.0),
                ],
                Stroke::new(2.0_f32, gold_trim.gamma_multiply(0.55)),
            );
            painter.rect_stroke(
                stage,
                CornerRadius::same(16),
                Stroke::new(1.6_f32, gold_trim.gamma_multiply(0.5)),
                StrokeKind::Inside,
            );

            // Golden orb with glow halo & specular shine (visible on Showing & Reveal)
            if self.shell.ball_is_visible() {
                let (bx, by) = self.shell.ball_visual_xy();
                let bp = Pos2::new(stage.left() + bx * stage_w, stage.top() + by * stage_h);
                painter.circle_filled(
                    Pos2::new(bp.x, table_y + 2.0),
                    15.0,
                    Color32::from_rgba_unmultiplied(0, 0, 0, 85),
                );
                painter.circle_filled(
                    bp,
                    20.0,
                    Color32::from_rgba_unmultiplied(255, 214, 72, 42),
                );
                painter.circle_filled(bp, 13.5, Color32::from_rgb(248, 196, 36));
                painter.circle_stroke(
                    bp,
                    13.5,
                    Stroke::new(1.8_f32, Color32::from_rgb(168, 110, 12)),
                );
                painter.circle_filled(
                    Pos2::new(bp.x - 4.0, bp.y - 4.5),
                    4.2,
                    Color32::from_rgba_unmultiplied(255, 255, 240, 220),
                );
            }

            // Depth-sort all identical cups (front cup draws cleanly over back cup!)
            let n_cups = self.shell.cup_count();
            let mut order: Vec<usize> = (0..n_cups).collect();
            order.sort_by(|&a, &b| {
                self.shell
                    .cup_visual_state(a)
                    .2
                    .partial_cmp(&self.shell.cup_visual_state(b).2)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });

            let base_half_w = match n_cups {
                3 => 36.0_f32,
                4 => 31.0_f32,
                _ => 27.0_f32,
            };
            let base_half_h = 37.0_f32;

            for cup_id in order {
                let (nx, ny, depth_scale, lift) = self.shell.cup_visual_state(cup_id);
                let cx_pos = stage.left() + nx * stage_w;
                let cy_pos = stage.top() + ny * stage_h;
                let hw = base_half_w * depth_scale;
                let hh = base_half_h * depth_scale;

                let cup_rect =
                    Rect::from_center_size(Pos2::new(cx_pos, cy_pos), Vec2::new(hw * 2.2, hh * 2.3));
                let resp = ui.interact(
                    cup_rect,
                    ui.id().with(("shell_cup", cup_id)),
                    Sense::click(),
                );
                let hovered = resp.hovered() && self.shell.phase == ShellPhase::Guessing;
                let hover_lift = if hovered { 6.0 } else { 0.0 };
                let draw_y = cy_pos - hover_lift;

                // Soft table drop shadow (shrinks when lifted)
                let sh_factor = (1.0 - lift * 1.8).clamp(0.45, 1.0);
                let sh_rect = Rect::from_center_size(
                    Pos2::new(cx_pos, table_y + 2.0),
                    Vec2::new(hw * 2.05 * sh_factor, 14.0 * sh_factor),
                );
                painter.rect_filled(
                    sh_rect,
                    CornerRadius::same(7),
                    Color32::from_rgba_unmultiplied(0, 0, 0, (105.0 * sh_factor) as u8),
                );

                // Rich 3D-shaded identical crimson/gold cup (ZERO numbers!)
                let (body_col, hi_col, rim_col) = match self.shell.phase {
                    ShellPhase::Reveal { guessed, won } if cup_id == guessed => {
                        if won {
                            (
                                Color32::from_rgb(38, 152, 98),
                                Color32::from_rgb(94, 214, 152),
                                gold_trim,
                            )
                        } else {
                            (
                                Color32::from_rgb(138, 42, 54),
                                Color32::from_rgb(184, 72, 84),
                                Color32::from_rgb(176, 120, 126),
                            )
                        }
                    }
                    _ if hovered => (
                        Color32::from_rgb(206, 62, 86),
                        Color32::from_rgb(245, 134, 152),
                        Color32::from_rgb(255, 224, 128),
                    ),
                    _ => (
                        Color32::from_rgb(176, 44, 68),
                        Color32::from_rgb(228, 102, 124),
                        gold_trim,
                    ),
                };

                let top_hw = hw * 0.72;
                let pts = vec![
                    Pos2::new(cx_pos - top_hw, draw_y - hh),
                    Pos2::new(cx_pos + top_hw, draw_y - hh),
                    Pos2::new(cx_pos + hw, draw_y + hh),
                    Pos2::new(cx_pos - hw, draw_y + hh),
                ];
                painter.add(egui::Shape::convex_polygon(
                    pts,
                    body_col,
                    Stroke::new(1.8_f32, Color32::from_rgba_unmultiplied(40, 10, 18, 180)),
                ));

                // Left specular sheen stripe for cylindrical 3D depth
                let sheen = vec![
                    Pos2::new(cx_pos - top_hw * 0.68, draw_y - hh + 4.0),
                    Pos2::new(cx_pos - top_hw * 0.28, draw_y - hh + 4.0),
                    Pos2::new(cx_pos - hw * 0.36, draw_y + hh - 5.0),
                    Pos2::new(cx_pos - hw * 0.72, draw_y + hh - 5.0),
                ];
                painter.add(egui::Shape::convex_polygon(
                    sheen,
                    hi_col.gamma_multiply(0.38),
                    Stroke::NONE,
                ));

                // Right subtle shading band
                let shade = vec![
                    Pos2::new(cx_pos + top_hw * 0.38, draw_y - hh + 4.0),
                    Pos2::new(cx_pos + top_hw * 0.92, draw_y - hh + 4.0),
                    Pos2::new(cx_pos + hw * 0.92, draw_y + hh - 5.0),
                    Pos2::new(cx_pos + hw * 0.44, draw_y + hh - 5.0),
                ];
                painter.add(egui::Shape::convex_polygon(
                    shade,
                    Color32::from_rgba_unmultiplied(15, 5, 10, 62),
                    Stroke::NONE,
                ));

                // Metallic gold top cap & bottom rim (identical on every cup!)
                painter.line_segment(
                    [
                        Pos2::new(cx_pos - top_hw, draw_y - hh),
                        Pos2::new(cx_pos + top_hw, draw_y - hh),
                    ],
                    Stroke::new(3.6_f32, rim_col),
                );
                let base_rim = Rect::from_center_size(
                    Pos2::new(cx_pos, draw_y + hh),
                    Vec2::new(hw * 2.14, 7.0),
                );
                painter.rect_filled(base_rim, CornerRadius::same(3), rim_col);

                // Identical decorative golden diamond emblem on every cup (zero giveaway!)
                let dm = 6.5 * depth_scale;
                let diamond = vec![
                    Pos2::new(cx_pos, draw_y - dm),
                    Pos2::new(cx_pos + dm * 0.85, draw_y),
                    Pos2::new(cx_pos, draw_y + dm),
                    Pos2::new(cx_pos - dm * 0.85, draw_y),
                ];
                painter.add(egui::Shape::convex_polygon(
                    diamond,
                    rim_col.gamma_multiply(0.88),
                    Stroke::NONE,
                ));

                if resp.clicked() && self.shell.phase == ShellPhase::Guessing {
                    if let Some(won) = self.shell.guess_cup(cup_id) {
                        if won {
                            self.react(
                                "jump",
                                trf(
                                    "¡Ojo de halcón! Racha de {0} — ahora va más rápido~",
                                    &[&self.shell.streak],
                                ),
                                "sparkle",
                                4.5,
                            );
                        } else {
                            self.react(
                                "wink",
                                tr("¡Jeje, te despisté! Estaba en el otro vaso~"),
                                "heart",
                                4.0,
                            );
                        }
                    }
                }
            }
        });
    }

    fn ui_ball_rally(&mut self, ui: &mut Ui, cx: &Cx, dt: f32) {
        let p = cx.palette();
        self.ball.tick(dt);
        if self.ball.active || !self.ball.particles.is_empty() {
            ui.ctx().request_repaint();
        }

        card(&p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                section(ui, tr("Pelota interactiva"));
                ui.add_space(10.0);
                badge(ui, &trf("Combo: {0}", &[&self.ball.combo]), success(&p));
                badge(
                    ui,
                    &trf("Récord: {0}", &[&self.ball.best_combo]),
                    warning(&p),
                );
            });
            muted(
                ui,
                &p,
                tr("Haz clic sobre la pelota (o en la cancha) para lanzarla y mantener el combo vivo con tu chibi."),
            );
            ui.add_space(8.0);

            let cw = ui.available_width().min(560.0);
            let ch = 260.0;
            let (court, resp) = ui.allocate_exact_size(Vec2::new(cw, ch), Sense::click());
            let painter = ui.painter_at(court);

            painter.rect_filled(court, CornerRadius::same(14), color(p.bg));
            painter.rect_stroke(
                court,
                CornerRadius::same(14),
                Stroke::new(1.2_f32, color(p.border)),
                StrokeKind::Inside,
            );
            let floor_y = court.top() + ch * 0.90;
            painter.line_segment(
                [Pos2::new(court.left() + 14.0, floor_y), Pos2::new(court.right() - 14.0, floor_y)],
                Stroke::new(2.0_f32, color(p.border)),
            );

            for (idx, &(tx, ty)) in self.ball.trail.iter().enumerate() {
                let frac = (idx + 1) as f32 / (self.ball.trail.len().max(1) as f32);
                let pos = Pos2::new(court.left() + tx * cw, court.top() + ty * ch);
                painter.circle_filled(
                    pos,
                    12.0 * frac,
                    color(p.accent).gamma_multiply(0.24 * frac),
                );
            }

            let chibi_px = Pos2::new(
                court.left() + self.ball.chibi_x * cw,
                floor_y - 22.0 - self.ball.chibi_hop * 22.0,
            );
            painter.circle_filled(chibi_px, 18.0, color(p.accent));
            painter.circle_stroke(chibi_px, 18.0, Stroke::new(2.0_f32, color(p.text)));
            painter.circle_filled(Pos2::new(chibi_px.x - 5.5, chibi_px.y - 3.0), 2.5, color(p.accent_text));
            painter.circle_filled(Pos2::new(chibi_px.x + 5.5, chibi_px.y - 3.0), 2.5, color(p.accent_text));

            let bp = Pos2::new(
                court.left() + self.ball.ball_x * cw,
                court.top() + self.ball.ball_y * ch,
            );
            painter.circle_filled(bp, 15.0, Color32::from_rgb(255, 118, 138));
            painter.circle_stroke(bp, 15.0, Stroke::new(2.0_f32, Color32::from_rgb(255, 240, 245)));
            let sx = self.ball.ball_spin.cos() * 11.0;
            let sy = self.ball.ball_spin.sin() * 11.0;
            painter.line_segment(
                [Pos2::new(bp.x - sx, bp.y - sy), Pos2::new(bp.x + sx, bp.y + sy)],
                Stroke::new(2.5_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 185)),
            );

            for pt in &self.ball.particles {
                let pp = Pos2::new(court.left() + pt.x * cw, court.top() + pt.y * ch);
                let a = (pt.life * 2.0).clamp(0.0, 1.0);
                painter.circle_filled(pp, 3.5 * a + 1.5, warning(&p).gamma_multiply(a));
            }

            if resp.clicked() {
                if let Some(pos) = resp.interact_pointer_pos() {
                    let nx = ((pos.x - court.left()) / cw).clamp(0.0, 1.0);
                    let ny = ((pos.y - court.top()) / ch).clamp(0.0, 1.0);
                    self.ball.kick_at(nx, ny);
                }
            }
            if self.ball.combo > self.ball_last_combo && self.ball.combo % 5 == 0 {
                self.react(
                    "jump",
                    trf("¡Combo de {0}! ¡Qué buen ritmo llevamos!", &[&self.ball.combo]),
                    "sparkle",
                    3.5,
                );
            } else if self.ball.combo == 0 && self.ball_last_combo >= 3 {
                self.react(
                    "pout",
                    trf("¡Uy, cayó la pelota! Llegamos a {0} seguidas~", &[&self.ball_last_combo]),
                    "sparkle",
                    3.5,
                );
            }
            self.ball_last_combo = self.ball.combo;
        });
    }

    fn ui_chess(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let p = cx.palette();

        // 1. Chess.com Safe Read-Only Integration Card (Daily Turn Alerts, Puzzle, Stats)
        card(&p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            section(ui, tr("Conexión segura con Chess.com (solo lectura)"));
            muted(
                ui,
                &p,
                tr("Usa la API pública oficial de Chess.com sin contraseña ni riesgo de baneo: avisa cuando es tu turno en partidas diarias, muestra tu ELO y carga el reto diario."),
            );
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(tr("Usuario de Chess.com:"));
                let username = ui.add(
                    egui::TextEdit::singleline(&mut self.chess_user_draft)
                        .hint_text("ej. hikaru")
                        .desired_width(180.0),
                );
                if username.lost_focus() {
                    self.flush(ui.ctx(), cx);
                }
                if ui
                    .add_enabled(!self.chess_loading, egui::Button::new(tr("Sincronizar ahora")))
                    .clicked()
                {
                    let user = self.chess_user_draft.trim().to_string();
                    self.fetch_chess_com(user, ui.ctx().clone());
                }
            });
            let mut alerts = cx.settings.chess_turn_alerts;
            if ui
                .checkbox(
                    &mut alerts,
                    tr("Avisarme en el chibi cuando sea mi turno en partidas diarias de Chess.com"),
                )
                .changed()
            {
                cx.update_settings(|s| s.chess_turn_alerts = alerts);
            }
            if let Some(err) = &self.chess_status_msg {
                ui.label(RichText::new(err).small().color(Color32::from_rgb(239, 68, 68)));
            }
            if let Some(st) = &self.chess_stats {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if let Some(r) = st.daily {
                        badge(ui, &format!("Daily: {r}"), color(p.accent));
                    }
                    if let Some(r) = st.rapid {
                        badge(ui, &format!("Rapid: {r}"), success(&p));
                    }
                    if let Some(r) = st.blitz {
                        badge(ui, &format!("Blitz: {r}"), warning(&p));
                    }
                    if let Some(r) = st.bullet {
                        badge(ui, &format!("Bullet: {r}"), color(p.text_muted));
                    }
                });
            }
            if !self.chess_turns.is_empty() {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(trf(
                        "¡Es tu turno en {0} partida(s) diaria(s)!",
                        &[&self.chess_turns.len()],
                    ))
                    .strong()
                    .color(success(&p)),
                );
                for g in &self.chess_turns {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(trf("Contra {0}", &[&g.opponent]));
                        ui.hyperlink_to(tr("Abrir en Chess.com"), &g.url);
                    });
                }
            }
            if let Some(pz) = self.chess_puzzle.clone() {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(trf("Reto diario: {0}", &[&pz.title])).strong());
                    if ui.button(tr("Cargar en tablero")).clicked() {
                        if let Some(loaded) = ChessGame::from_fen(&pz.fen) {
                            self.chess = loaded;
                            self.chess_selected = None;
                        }
                    }
                    ui.hyperlink_to("Chess.com", &pz.url);
                });
            }
        });
        ui.add_space(10.0);

        // 2. Playable Chess Board vs Chibi
        card(&p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                section(ui, tr("Ajedrez contra tu chibi"));
                ui.add_space(10.0);
                for (depth, label) in [
                    (1u8, tr("Casual")),
                    (2u8, tr("Normal")),
                    (3u8, tr("Retador")),
                ] {
                    if chip(ui, &p, label, self.chess_ai_depth == depth, false).clicked() {
                        self.chess_ai_depth = depth;
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(tr("Reiniciar tablero")).clicked() {
                        self.chess = ChessGame::new();
                        self.chess_selected = None;
                    }
                });
            });
            ui.add_space(6.0);
            let status = match self.chess.status {
                ChessStatus::Playing => {
                    if self.chess.turn == ChessColor::White {
                        tr("Turno de Blancas (tú)")
                    } else {
                        tr("Turno de Negras (Chibi)")
                    }
                }
                ChessStatus::Check => tr("¡Jaque!"),
                ChessStatus::Checkmate(ChessColor::White) => tr("¡Jaque mate! Ganaste la partida."),
                ChessStatus::Checkmate(ChessColor::Black) => tr("¡Jaque mate! Tu chibi ganó esta partida."),
                ChessStatus::Stalemate => tr("Tablas por ahogado."),
            };
            ui.label(RichText::new(status).strong().color(color(p.accent)));
            ui.add_space(8.0);

            let sq_px = 46.0_f32;
            let board_px = sq_px * 8.0;
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(board_px), Sense::hover());
            let painter = ui.painter_at(rect);
            let legal_targets: Vec<ChessMove> = self
                .chess_selected
                .map(|s| self.chess.legal_moves_from(s))
                .unwrap_or_default();

            let light_sq = Color32::from_rgb(238, 224, 200);
            let dark_sq = Color32::from_rgb(168, 130, 98);

            for sq in 0..64 {
                let r = sq / 8;
                let c = sq % 8;
                let cr = Rect::from_min_size(
                    Pos2::new(rect.left() + c as f32 * sq_px, rect.top() + r as f32 * sq_px),
                    Vec2::splat(sq_px),
                );
                let resp = ui.interact(cr, ui.id().with(("chess_sq", sq)), Sense::click());
                let is_light = (r + c) % 2 == 0;
                let mut bg = if is_light { light_sq } else { dark_sq };
                if self.chess.last_move.is_some_and(|(a, b)| a == sq || b == sq) {
                    bg = bg.blend(Color32::from_rgba_unmultiplied(246, 214, 92, 110));
                }
                if self.chess_selected == Some(sq) {
                    bg = bg.blend(color(p.accent).gamma_multiply(0.45));
                }
                painter.rect_filled(cr, CornerRadius::ZERO, bg);

                if legal_targets.iter().any(|m| m.to == sq) {
                    painter.circle_filled(
                        cr.center(),
                        if self.chess.board[sq].is_some() { 18.0 } else { 6.5 },
                        color(p.accent).gamma_multiply(0.55),
                    );
                }

                if let Some(piece) = self.chess.board[sq] {
                    let fg = if piece.color == ChessColor::White {
                        Color32::from_rgb(255, 255, 255)
                    } else {
                        Color32::from_rgb(28, 24, 30)
                    };
                    let outline = if piece.color == ChessColor::White {
                        Color32::from_rgb(40, 32, 36)
                    } else {
                        Color32::from_rgb(245, 240, 232)
                    };
                    // Crisp piece badge with subtle contrast halo so pieces read cleanly in any font
                    painter.circle_filled(
                        cr.center(),
                        16.5,
                        if piece.color == ChessColor::White {
                            Color32::from_rgba_unmultiplied(32, 26, 36, 150)
                        } else {
                            Color32::from_rgba_unmultiplied(255, 248, 236, 130)
                        },
                    );
                    painter.text(
                        cr.center(),
                        egui::Align2::CENTER_CENTER,
                        piece.kind.glyph(piece.color),
                        egui::FontId::proportional(24.0),
                        fg,
                    );
                    painter.text(
                        Pos2::new(cr.right() - 7.0, cr.bottom() - 8.0),
                        egui::Align2::CENTER_CENTER,
                        piece.kind.ascii(piece.color),
                        egui::FontId::proportional(9.5),
                        outline,
                    );
                }

                if resp.clicked()
                    && matches!(self.chess.status, ChessStatus::Playing | ChessStatus::Check)
                {
                    if self.chess_selected.is_some() {
                        if let Some(mv) = legal_targets.iter().copied().find(|m| m.to == sq) {
                            if self.chess.make_move(mv) {
                                self.chess_selected = None;
                                // Chibi replies immediately as Black!
                                if self.chess.turn == ChessColor::Black
                                    && matches!(
                                        self.chess.status,
                                        ChessStatus::Playing | ChessStatus::Check
                                    )
                                {
                                    if let Some(ai_mv) = self.chess.best_ai_move(self.chess_ai_depth)
                                    {
                                        self.chess.make_move(ai_mv);
                                    }
                                }
                                match self.chess.status {
                                    ChessStatus::Checkmate(ChessColor::White) => self.react(
                                        "surprised",
                                        tr("¡Jaque mate! ¡Me venciste en ajedrez, gran maestro!"),
                                        "sparkle",
                                        5.0,
                                    ),
                                    ChessStatus::Checkmate(ChessColor::Black) => self.react(
                                        "dance",
                                        tr("¡Jaque mate! ¡Gané esta partida de ajedrez!"),
                                        "heart",
                                        5.0,
                                    ),
                                    ChessStatus::Check => self.react(
                                        "surprised",
                                        tr("¡Jaque! ¡Cuidado con ese rey!"),
                                        "sparkle",
                                        3.2,
                                    ),
                                    ChessStatus::Stalemate => self.react(
                                        "wink",
                                        tr("¡Tablas! Una partida muy reñida~"),
                                        "sparkle",
                                        4.0,
                                    ),
                                    ChessStatus::Playing => {}
                                }
                                continue;
                            }
                        }
                    }
                    if self.chess.board[sq].is_some_and(|pc| pc.color == self.chess.turn) {
                        self.chess_selected = Some(sq);
                    } else {
                        self.chess_selected = None;
                    }
                }
            }
            painter.rect_stroke(
                rect,
                CornerRadius::ZERO,
                Stroke::new(1.5_f32, color(p.border)),
                StrokeKind::Outside,
            );
        });
    }

    fn ui_minesweeper(&mut self, ui: &mut Ui, cx: &mut Cx, dt: f32) {
        let p = cx.palette();
        self.mine.tick(dt);
        if self.mine.status == MineStatus::Playing {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
        }
        if self.mine.status == MineStatus::Won && !self.mine_recorded_win {
            self.mine_recorded_win = true;
            let key = self.mine.difficulty.key().to_string();
            let secs = self.mine.elapsed_secs.round().max(1.0) as u32;
            let is_record = cx
                .settings
                .minesweeper_best_secs
                .get(&key)
                .map(|&old| secs < old)
                .unwrap_or(true);
            if is_record {
                cx.update_settings(|s| {
                    s.minesweeper_best_secs.insert(key.clone(), secs);
                });
            }
        }

        card(&p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                section(ui, tr("Buscaminas"));
                ui.add_space(10.0);
                for (diff, label) in [
                    (MineDifficulty::Beginner, tr("Principiante (9×9)")),
                    (MineDifficulty::Intermediate, tr("Intermedio (16×16)")),
                    (MineDifficulty::Expert, tr("Experto (30×16)")),
                ] {
                    if chip(ui, &p, label, self.mine.difficulty == diff, false).clicked() {
                        self.mine = Minesweeper::new(diff);
                        self.mine_recorded_win = false;
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(tr("Nueva partida")).clicked() {
                        self.mine = Minesweeper::new(self.mine.difficulty);
                        self.mine_recorded_win = false;
                    }
                    if ui
                        .add_enabled(
                            self.mine.status == MineStatus::Playing,
                            egui::Button::new(tr("Pista lógica")),
                        )
                        .clicked()
                    {
                        self.mine.last_hint = self.mine.suggest_hint();
                    }
                });
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                badge(
                    ui,
                    &trf("Minas: {0}", &[&self.mine.remaining_mines()]),
                    color(p.accent),
                );
                badge(
                    ui,
                    &trf("Tiempo: {0}s", &[&(self.mine.elapsed_secs as u32)]),
                    color(p.text_muted),
                );
                if self.mine.three_bv > 0 {
                    badge(ui, &format!("3BV: {}", self.mine.three_bv), warning(&p));
                }
                if let Some(&best) = cx
                    .settings
                    .minesweeper_best_secs
                    .get(self.mine.difficulty.key())
                {
                    badge(ui, &trf("Récord: {0}s", &[&best]), success(&p));
                }
            });
            muted(
                ui,
                &p,
                tr("Primer clic siempre seguro con apertura en cascada. Clic izquierdo abre (o chord en números completos), clic derecho coloca bandera."),
            );
            if self.mine.status == MineStatus::Won {
                ui.label(
                    RichText::new(tr("¡Tablero despejado! Tu chibi celebra tu victoria~"))
                        .strong()
                        .color(success(&p)),
                );
            } else if self.mine.status == MineStatus::Lost {
                ui.label(
                    RichText::new(tr("¡Boom! Tocaste una mina. ¡Intenta otra vez!"))
                        .strong()
                        .color(Color32::from_rgb(239, 68, 68)),
                );
            }
            ui.add_space(8.0);

            let cell_px = if self.mine.width > 18 { 24.0_f32 } else { 28.0_f32 };
            egui::ScrollArea::horizontal().show(ui, |ui| {
                let grid_w = cell_px * self.mine.width as f32;
                let grid_h = cell_px * self.mine.height as f32;
                let (rect, _) = ui.allocate_exact_size(Vec2::new(grid_w, grid_h), Sense::hover());
                let painter = ui.painter_at(rect);

                for y in 0..self.mine.height {
                    for x in 0..self.mine.width {
                        let idx = self.mine.idx(x, y);
                        let cell = self.mine.cells[idx];
                        let cr = Rect::from_min_size(
                            Pos2::new(
                                rect.left() + x as f32 * cell_px + 1.0,
                                rect.top() + y as f32 * cell_px + 1.0,
                            ),
                            Vec2::splat(cell_px - 2.0),
                        );
                        let resp = ui.interact(cr, ui.id().with(("mine", x, y)), Sense::click());
                        let is_hint = self.mine.last_hint.filter(|h| h.x == x && h.y == y);

                        let fill = if cell.revealed {
                            if cell.has_mine {
                                Color32::from_rgb(220, 60, 60)
                            } else {
                                color(p.bg)
                            }
                        } else if let Some(h) = is_hint {
                            match h.kind {
                                HintKind::Safe => success(&p).gamma_multiply(0.38),
                                HintKind::Mine => Color32::from_rgb(239, 68, 68).gamma_multiply(0.38),
                            }
                        } else if resp.hovered() {
                            color(p.hover)
                        } else {
                            color(p.surface)
                        };
                        painter.rect_filled(cr, CornerRadius::same(4), fill);
                        painter.rect_stroke(
                            cr,
                            CornerRadius::same(4),
                            Stroke::new(
                                if is_hint.is_some() { 1.8_f32 } else { 1.0_f32 },
                                if is_hint.is_some() {
                                    color(p.accent)
                                } else {
                                    color(p.border)
                                },
                            ),
                            StrokeKind::Inside,
                        );

                        if cell.revealed {
                            if cell.has_mine {
                                painter.circle_filled(cr.center(), cell_px * 0.24, Color32::BLACK);
                            } else if cell.adjacent > 0 {
                                let num_col = match cell.adjacent {
                                    1 => Color32::from_rgb(59, 130, 246),
                                    2 => Color32::from_rgb(34, 197, 94),
                                    3 => Color32::from_rgb(239, 68, 68),
                                    4 => Color32::from_rgb(139, 92, 246),
                                    5 => Color32::from_rgb(217, 119, 6),
                                    6 => Color32::from_rgb(6, 182, 212),
                                    _ => color(p.text),
                                };
                                painter.text(
                                    cr.center(),
                                    egui::Align2::CENTER_CENTER,
                                    cell.adjacent.to_string(),
                                    egui::FontId::proportional(cell_px * 0.54),
                                    num_col,
                                );
                            }
                        } else if cell.flagged {
                            painter.text(
                                cr.center(),
                                egui::Align2::CENTER_CENTER,
                                "F",
                                egui::FontId::proportional(cell_px * 0.52),
                                Color32::from_rgb(239, 68, 68),
                            );
                        }

                        if resp.clicked() {
                            let prev_status = self.mine.status;
                            if cell.revealed && cell.adjacent > 0 {
                                self.mine.chord(x, y);
                            } else {
                                self.mine.reveal(x, y);
                            }
                            if self.mine.status != prev_status {
                                match self.mine.status {
                                    MineStatus::Won => self.react(
                                        "jump",
                                        trf(
                                            "¡Despejaste todo el Buscaminas en {0}s! ¡Crack!",
                                            &[&(self.mine.elapsed_secs as u32)],
                                        ),
                                        "sparkle",
                                        5.0,
                                    ),
                                    MineStatus::Lost => self.react(
                                        "surprised",
                                        tr("¡BOOM! Pisaste una mina~ ¿Otra partida?"),
                                        "sparkle",
                                        4.0,
                                    ),
                                    _ => {}
                                }
                            }
                        } else if resp.secondary_clicked() {
                            self.mine.toggle_flag(x, y);
                        }
                    }
                }
            });
        });
    }
}
