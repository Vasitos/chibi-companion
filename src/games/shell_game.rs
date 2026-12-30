//! Animated 3-cup Shell Game ("¿Dónde está la bolita?") with smooth curved swap trajectories.

use rand::Rng;

const SLOT_X: [f32; 3] = [0.20, 0.50, 0.80];
const BASE_Y: f32 = 0.58;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShellPhase {
    #[default]
    Ready,
    Showing,
    Shuffling,
    Guessing,
    Reveal { guessed: usize, won: bool },
}

#[derive(Debug, Clone)]
pub struct ShellGame {
    pub phase: ShellPhase,
    /// Slot index (0, 1, 2) currently occupied by each cup ID (0, 1, 2).
    pub cup_slots: [usize; 3],
    /// Cup ID (0, 1, 2) hiding the ball.
    pub ball_cup: usize,
    pub level: u32,
    pub streak: u32,
    pub best_streak: u32,
    pub phase_t: f32,
    /// Active swap `(cup_a, cup_b, progress 0..=1)`.
    pub active_swap: Option<(usize, usize, f32)>,
    pub remaining_swaps: Vec<(usize, usize)>,
}

impl Default for ShellGame {
    fn default() -> Self {
        Self::new()
    }
}

impl ShellGame {
    pub fn new() -> Self {
        Self {
            phase: ShellPhase::Ready,
            cup_slots: [0, 1, 2],
            ball_cup: 1,
            level: 1,
            streak: 0,
            best_streak: 0,
            phase_t: 0.0,
            active_swap: None,
            remaining_swaps: Vec::new(),
        }
    }

    pub fn start_round(&mut self) {
        let mut rng = rand::thread_rng();
        self.cup_slots = [0, 1, 2];
        self.ball_cup = rng.gen_range(0..3);
        self.phase = ShellPhase::Showing;
        self.phase_t = 0.0;
        self.active_swap = None;

        let swaps = (4 + self.level as usize * 2).min(18);
        self.remaining_swaps.clear();
        let mut prev_pair = (9usize, 9usize);
        for _ in 0..swaps {
            let mut a = rng.gen_range(0..3);
            let mut b = (a + rng.gen_range(1..3)) % 3;
            if a > b {
                std::mem::swap(&mut a, &mut b);
            }
            if (a, b) == prev_pair {
                b = (b + 1) % 3;
                if a == b {
                    a = (a + 1) % 3;
                }
                if a > b {
                    std::mem::swap(&mut a, &mut b);
                }
            }
            prev_pair = (a, b);
            self.remaining_swaps.push((a, b));
        }
    }

    fn swap_duration_secs(&self) -> f32 {
        (0.42 - (self.level.saturating_sub(1) as f32) * 0.028).clamp(0.17, 0.42)
    }

    pub fn tick(&mut self, dt: f32) {
        let dt = dt.clamp(0.0, 0.1);
        self.phase_t += dt;
        match self.phase {
            ShellPhase::Showing => {
                if self.phase_t >= 1.15 {
                    self.phase = ShellPhase::Shuffling;
                    self.phase_t = 0.0;
                    if let Some((a, b)) = self.remaining_swaps.pop() {
                        self.active_swap = Some((a, b, 0.0));
                    } else {
                        self.phase = ShellPhase::Guessing;
                    }
                }
            }
            ShellPhase::Shuffling => {
                let dur = self.swap_duration_secs();
                if let Some((a, b, ref mut prog)) = self.active_swap {
                    *prog += dt / dur;
                    if *prog >= 1.0 {
                        self.cup_slots.swap(a, b);
                        self.active_swap = self.remaining_swaps.pop().map(|(na, nb)| (na, nb, 0.0));
                        if self.active_swap.is_none() {
                            self.phase = ShellPhase::Guessing;
                            self.phase_t = 0.0;
                        }
                    }
                } else {
                    self.phase = ShellPhase::Guessing;
                    self.phase_t = 0.0;
                }
            }
            _ => {}
        }
    }

    pub fn guess_cup(&mut self, cup_id: usize) -> Option<bool> {
        if self.phase != ShellPhase::Guessing || cup_id >= 3 {
            return None;
        }
        let won = cup_id == self.ball_cup;
        if won {
            self.streak += 1;
            self.best_streak = self.best_streak.max(self.streak);
            self.level = (self.level + 1).min(10);
        } else {
            self.streak = 0;
            self.level = 1;
        }
        self.phase = ShellPhase::Reveal {
            guessed: cup_id,
            won,
        };
        self.phase_t = 0.0;
        Some(won)
    }

    /// Returns normalized `(x, y)` coordinates in `[0..1]` for cup `cup_id` including
    /// smooth curved swap arcs and cup-lift animations.
    pub fn cup_visual_xy(&self, cup_id: usize) -> (f32, f32) {
        let mut x = SLOT_X[self.cup_slots[cup_id.min(2)]];
        let mut y = BASE_Y;

        if let (ShellPhase::Shuffling, Some((a, b, prog))) = (self.phase, self.active_swap) {
            let t = prog.clamp(0.0, 1.0);
            let smooth = t * t * (3.0 - 2.0 * t);
            let arc = (t * std::f32::consts::PI).sin() * 0.16;
            if cup_id == a {
                let x0 = SLOT_X[self.cup_slots[a]];
                let x1 = SLOT_X[self.cup_slots[b]];
                x = x0 + (x1 - x0) * smooth;
                y -= arc;
            } else if cup_id == b {
                let x0 = SLOT_X[self.cup_slots[b]];
                let x1 = SLOT_X[self.cup_slots[a]];
                x = x0 + (x1 - x0) * smooth;
                y += arc * 0.72;
            }
        }

        // Lift cup to show the ball before shuffling and on reveal
        let lift = match self.phase {
            ShellPhase::Showing if cup_id == self.ball_cup => {
                let k = (self.phase_t / 0.32).clamp(0.0, 1.0);
                let back = if self.phase_t > 0.80 {
                    1.0 - ((self.phase_t - 0.80) / 0.35).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                0.20 * k * back
            }
            ShellPhase::Reveal { guessed, .. }
                if cup_id == guessed || cup_id == self.ball_cup =>
            {
                0.22 * (self.phase_t / 0.25).clamp(0.0, 1.0)
            }
            _ => 0.0,
        };
        (x, y - lift)
    }

    pub fn ball_visual_xy(&self) -> (f32, f32) {
        let (cx, _) = self.cup_visual_xy(self.ball_cup);
        (cx, BASE_Y + 0.09)
    }

    pub fn ball_is_visible(&self) -> bool {
        matches!(self.phase, ShellPhase::Showing | ShellPhase::Reveal { .. })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_game_shuffles_cups_and_scores_correct_and_wrong_guesses() {
        let mut g = ShellGame::new();
        g.start_round();
        assert_eq!(g.phase, ShellPhase::Showing);
        for _ in 0..400 {
            g.tick(0.05);
            if g.phase == ShellPhase::Guessing {
                break;
            }
        }
        assert_eq!(g.phase, ShellPhase::Guessing);
        let winner = g.ball_cup;
        assert_eq!(g.guess_cup(winner), Some(true));
        assert_eq!(g.streak, 1);
        assert_eq!(g.best_streak, 1);
        assert_eq!(g.level, 2);

        g.start_round();
        for _ in 0..600 {
            g.tick(0.05);
            if g.phase == ShellPhase::Guessing {
                break;
            }
        }
        let wrong = (g.ball_cup + 1) % 3;
        assert_eq!(g.guess_cup(wrong), Some(false));
        assert_eq!(g.streak, 0);
        assert_eq!(g.best_streak, 1);
    }
}
