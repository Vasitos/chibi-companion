//! Interactive Games Arena in Chibi Studio:
//! Built-in lively mini-games (Tic-Tac-Toe, Shell/Cup Game, Ball Rally) +
//! dynamic tabs unlocked when downloadable game extensions (Chess, Minesweeper) are installed.

use chibi_companion::games::ball_rally::BallRally;
use chibi_companion::games::shell_game::{ShellGame, ShellPhase};
use chibi_companion::games::tic_tac_toe::{Cell, Difficulty as TttDifficulty, Outcome, TicTacToe};
use chibi_companion::i18n::{tr, trf};
use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};

use crate::studio::theme_bridge::{color, success, warning};
use crate::studio::widgets::{badge, card, chip, muted, primary, section, title};
use crate::studio::Cx;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActiveGameTab {
    #[default]
    TicTacToe,
    ShellGame,
    BallRally,
}

pub struct GamesView {
    tab: ActiveGameTab,
    ttt: TicTacToe,
    shell: ShellGame,
    ball: BallRally,
    last_frame_t: Option<f64>,
}

impl Default for GamesView {
    fn default() -> Self {
        Self {
            tab: ActiveGameTab::TicTacToe,
            ttt: TicTacToe::default(),
            shell: ShellGame::default(),
            ball: BallRally::default(),
            last_frame_t: None,
        }
    }
}

impl GamesView {
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let p = cx.palette();
        let now = ui.ctx().input(|i| i.time);
        let dt = self
            .last_frame_t
            .map(|prev| (now - prev) as f32)
            .unwrap_or(0.016)
            .clamp(0.0, 0.05);
        self.last_frame_t = Some(now);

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
            for (tab, label) in [
                (ActiveGameTab::TicTacToe, tr("3 en raya")),
                (ActiveGameTab::ShellGame, tr("¿Dónde está la bolita?")),
                (ActiveGameTab::BallRally, tr("Pelota interactiva")),
            ] {
                if chip(ui, &p, label, self.tab == tab, false).clicked() {
                    self.tab = tab;
                }
            }
        });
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

                if resp.clicked() {
                    self.ttt.play_player(i);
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
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary(ui, &p, tr("Mezclar vasos")).clicked() {
                        self.shell.start_round();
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
            });
            ui.add_space(8.0);

            let prompt = match self.shell.phase {
                ShellPhase::Ready => tr("Pulsa «Mezclar vasos» y sigue con la vista la bolita dorada."),
                ShellPhase::Showing => tr("¡Mira bien dónde la esconde tu chibi!"),
                ShellPhase::Shuffling => tr("Mezclando… ¡no la pierdas de vista!"),
                ShellPhase::Guessing => tr("¿En qué recipiente quedó la bolita? Haz clic para elegir."),
                ShellPhase::Reveal { won: true, .. } => tr("¡Acertaste! Tu chibi salta sorprendido — subes de nivel."),
                ShellPhase::Reveal { won: false, .. } => tr("¡Casi! Estaba en el otro vaso. ¡Inténtalo otra vez!"),
            };
            ui.label(RichText::new(prompt).strong().color(color(p.accent)));
            ui.add_space(10.0);

            let stage_w = ui.available_width().min(540.0);
            let stage_h = 230.0;
            let (stage, _) = ui.allocate_exact_size(Vec2::new(stage_w, stage_h), Sense::hover());
            let painter = ui.painter_at(stage);

            // Stage tabletop
            painter.rect_filled(stage, CornerRadius::same(14), color(p.bg));
            painter.rect_stroke(
                stage,
                CornerRadius::same(14),
                Stroke::new(1.2_f32, color(p.border)),
                StrokeKind::Inside,
            );
            let table_y = stage.top() + stage_h * 0.75;
            painter.line_segment(
                [Pos2::new(stage.left() + 18.0, table_y), Pos2::new(stage.right() - 18.0, table_y)],
                Stroke::new(2.0_f32, color(p.border)),
            );

            // Draw golden ball when visible
            if self.shell.ball_is_visible() {
                let (bx, by) = self.shell.ball_visual_xy();
                let bp = Pos2::new(stage.left() + bx * stage_w, stage.top() + by * stage_h);
                painter.circle_filled(bp, 14.0, Color32::from_rgb(250, 204, 21));
                painter.circle_stroke(bp, 14.0, Stroke::new(2.0_f32, Color32::from_rgb(180, 120, 10)));
                painter.circle_filled(
                    Pos2::new(bp.x - 4.0, bp.y - 4.0),
                    4.0,
                    Color32::from_rgba_unmultiplied(255, 255, 255, 190),
                );
            }

            // Draw 3 clickable cups sorted by Y for natural depth overlap
            let mut order = [0usize, 1, 2];
            order.sort_by(|&a, &b| {
                self.shell
                    .cup_visual_xy(a)
                    .1
                    .partial_cmp(&self.shell.cup_visual_xy(b).1)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            for cup_id in order {
                let (nx, ny) = self.shell.cup_visual_xy(cup_id);
                let cx_pos = stage.left() + nx * stage_w;
                let cy_pos = stage.top() + ny * stage_h;
                let cup_rect = Rect::from_center_size(Pos2::new(cx_pos, cy_pos), Vec2::new(78.0, 82.0));
                let resp = ui.interact(
                    cup_rect,
                    ui.id().with(("shell_cup", cup_id)),
                    Sense::click(),
                );
                let hovered = resp.hovered() && self.shell.phase == ShellPhase::Guessing;
                let cup_fill = match self.shell.phase {
                    ShellPhase::Reveal { guessed, won } if cup_id == guessed => {
                        if won {
                            success(&p)
                        } else {
                            Color32::from_rgb(239, 68, 68)
                        }
                    }
                    _ if hovered => color(p.accent_hover),
                    _ => color(p.accent),
                };

                // Cup shadow on table
                painter.circle_filled(
                    Pos2::new(cx_pos, table_y + 4.0),
                    24.0,
                    Color32::from_rgba_unmultiplied(0, 0, 0, 45),
                );
                // Trapezoid cup polygon
                let pts = vec![
                    Pos2::new(cx_pos - 26.0, cy_pos - 34.0),
                    Pos2::new(cx_pos + 26.0, cy_pos - 34.0),
                    Pos2::new(cx_pos + 36.0, cy_pos + 34.0),
                    Pos2::new(cx_pos - 36.0, cy_pos + 34.0),
                ];
                painter.add(egui::Shape::convex_polygon(
                    pts,
                    cup_fill,
                    Stroke::new(2.0_f32, color(p.accent_text).gamma_multiply(0.55)),
                ));
                // Decorative rim & stripe
                painter.line_segment(
                    [
                        Pos2::new(cx_pos - 38.0, cy_pos + 34.0),
                        Pos2::new(cx_pos + 38.0, cy_pos + 34.0),
                    ],
                    Stroke::new(4.0_f32, color(p.text).gamma_multiply(0.35)),
                );
                painter.text(
                    Pos2::new(cx_pos, cy_pos + 2.0),
                    egui::Align2::CENTER_CENTER,
                    format!("{}", cup_id + 1),
                    egui::FontId::proportional(17.0),
                    color(p.accent_text),
                );

                if resp.clicked() && self.shell.phase == ShellPhase::Guessing {
                    self.shell.guess_cup(cup_id);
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

            // Court background & floor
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

            // Motion trail
            for (idx, &(tx, ty)) in self.ball.trail.iter().enumerate() {
                let frac = (idx + 1) as f32 / (self.ball.trail.len().max(1) as f32);
                let pos = Pos2::new(court.left() + tx * cw, court.top() + ty * ch);
                painter.circle_filled(
                    pos,
                    12.0 * frac,
                    color(p.accent).gamma_multiply(0.24 * frac),
                );
            }

            // Chibi catcher avatar on the court floor
            let chibi_px = Pos2::new(
                court.left() + self.ball.chibi_x * cw,
                floor_y - 22.0 - self.ball.chibi_hop * 22.0,
            );
            painter.circle_filled(chibi_px, 18.0, color(p.accent));
            painter.circle_stroke(chibi_px, 18.0, Stroke::new(2.0_f32, color(p.text)));
            // Cute eyes on court chibi
            painter.circle_filled(Pos2::new(chibi_px.x - 5.5, chibi_px.y - 3.0), 2.5, color(p.accent_text));
            painter.circle_filled(Pos2::new(chibi_px.x + 5.5, chibi_px.y - 3.0), 2.5, color(p.accent_text));

            // Spinning ball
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

            // Sparkle particles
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
        });
    }
}
