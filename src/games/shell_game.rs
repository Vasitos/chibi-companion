//! Animated Shell Game ("¿Dónde está la bolita?") with identical unlabeled cups,
//! selectable difficulty modes (3/4/5 cups), escalating speed + feints every round,
//! and smooth 3D-depth curved swap trajectories.

use rand::Rng;

const BASE_Y: f32 = 0.62;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShellDifficulty {
    /// 3 cups, gentle pace, gradual ramp.
    Relaxed,
    /// 3 cups, escalates speed & swap count every consecutive win.
    #[default]
    Classic,
    /// 4 cups, fast swaps + deceptive feints.
    Expert,
    /// 5 cups, lightning swaps + frequent feints.
    Master,
}

impl ShellDifficulty {
    pub fn cup_count(self) -> usize {
        match self {
            ShellDifficulty::Relaxed | ShellDifficulty::Classic => 3,
            ShellDifficulty::Expert => 4,
            ShellDifficulty::Master => 5,
        }
    }

    fn base_swaps(self) -> usize {
        match self {
            ShellDifficulty::Relaxed => 4,
            ShellDifficulty::Classic => 6,
            ShellDifficulty::Expert => 8,
            ShellDifficulty::Master => 11,
        }
    }

    fn base_duration_secs(self) -> f32 {
        match self {
            ShellDifficulty::Relaxed => 0.44,
            ShellDifficulty::Classic => 0.34,
            ShellDifficulty::Expert => 0.25,
            ShellDifficulty::Master => 0.19,
        }
    }

    fn min_duration_secs(self) -> f32 {
        match self {
            ShellDifficulty::Relaxed => 0.22,
            ShellDifficulty::Classic => 0.15,
            ShellDifficulty::Expert => 0.12,
            ShellDifficulty::Master => 0.10,
        }
    }

    fn feint_chance(self, level: u32) -> f32 {
        let ramp = (level.saturating_sub(1) as f32) * 0.03;
        match self {
            ShellDifficulty::Relaxed => 0.0,
            ShellDifficulty::Classic => (0.08 + ramp).min(0.28),
            ShellDifficulty::Expert => (0.20 + ramp).min(0.42),
            ShellDifficulty::Master => (0.28 + ramp).min(0.50),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShellPhase {
    #[default]
    Ready,
    Showing,
    Shuffling,
    Guessing,
    Reveal { guessed: usize, won: bool },
}

#[derive(Debug, Clone, Copy)]
pub struct SwapStep {
    pub a: usize,
    pub b: usize,
    /// When true, the two cups dart halfway toward each other and snap back (deceptive feint!).
    pub feint: bool,
}

#[derive(Debug, Clone)]
pub struct ShellGame {
    pub difficulty: ShellDifficulty,
    pub phase: ShellPhase,
    /// Slot index `0..cup_count` currently occupied by each cup ID `0..cup_count`.
    pub cup_slots: Vec<usize>,
    /// Cup ID hiding the golden orb.
    pub ball_cup: usize,
    pub level: u32,
    pub streak: u32,
    pub best_streak: u32,
    pub phase_t: f32,
    /// Active swap `(step, progress 0..=1)`.
    pub active_swap: Option<(SwapStep, f32)>,
    pub remaining_swaps: Vec<SwapStep>,
}

impl Default for ShellGame {
    fn default() -> Self {
        Self::new()
    }
}

impl ShellGame {
    pub fn new() -> Self {
        Self::with_difficulty(ShellDifficulty::Classic)
    }

    pub fn with_difficulty(difficulty: ShellDifficulty) -> Self {
        let n = difficulty.cup_count();
        Self {
            difficulty,
            phase: ShellPhase::Ready,
            cup_slots: (0..n).collect(),
            ball_cup: n / 2,
            level: 1,
            streak: 0,
            best_streak: 0,
            phase_t: 0.0,
            active_swap: None,
            remaining_swaps: Vec::new(),
        }
    }

    pub fn set_difficulty(&mut self, difficulty: ShellDifficulty) {
        if self.difficulty == difficulty {
            return;
        }
        let best = self.best_streak;
        *self = Self::with_difficulty(difficulty);
        self.best_streak = best;
    }

    pub fn cup_count(&self) -> usize {
        self.cup_slots.len()
    }

    fn slot_x(&self, slot: usize) -> f32 {
        let n = self.cup_count().max(2);
        let pad = match n {
            3 => 0.20,
            4 => 0.15,
            _ => 0.12,
        };
        let span = 1.0 - pad * 2.0;
        pad + span * (slot as f32 / (n - 1) as f32)
    }

    pub fn start_round(&mut self) {
        let mut rng = rand::thread_rng();
        let n = self.difficulty.cup_count();
        self.cup_slots = (0..n).collect();
        self.ball_cup = rng.gen_range(0..n);
        self.phase = ShellPhase::Showing;
        self.phase_t = 0.0;
        self.active_swap = None;

        // Every round escalates swaps & speed!
        let swaps = (self.difficulty.base_swaps() + self.level as usize * 2).min(28);
        let feint_p = self.difficulty.feint_chance(self.level);
        self.remaining_swaps.clear();
        let mut prev_pair = (99usize, 99usize);
        for i in 0..swaps {
            let mut a = rng.gen_range(0..n);
            let mut b = (a + rng.gen_range(1..n)) % n;
            if a > b {
                std::mem::swap(&mut a, &mut b);
            }
            if (a, b) == prev_pair {
                b = (b + 1) % n;
                if a == b {
                    a = (a + 1) % n;
                }
                if a > b {
                    std::mem::swap(&mut a, &mut b);
                }
            }
            prev_pair = (a, b);
            // Keep first and last step real swaps so the ball always moves convincingly
            let feint = i > 0 && i + 1 < swaps && rng.gen::<f32>() < feint_p;
            self.remaining_swaps.push(SwapStep { a, b, feint });
        }
    }

    pub fn swap_duration_secs(&self) -> f32 {
        let base = self.difficulty.base_duration_secs();
        let min_d = self.difficulty.min_duration_secs();
        (base - (self.level.saturating_sub(1) as f32) * 0.022).clamp(min_d, base)
    }

    pub fn tick(&mut self, dt: f32) {
        let dt = dt.clamp(0.0, 0.1);
        self.phase_t += dt;
        match self.phase {
            ShellPhase::Showing => {
                let show_secs = (1.15 - (self.level.saturating_sub(1) as f32) * 0.04).clamp(0.70, 1.15);
                if self.phase_t >= show_secs {
                    self.phase = ShellPhase::Shuffling;
                    self.phase_t = 0.0;
                    if let Some(step) = self.remaining_swaps.pop() {
                        self.active_swap = Some((step, 0.0));
                    } else {
                        self.phase = ShellPhase::Guessing;
                    }
                }
            }
            ShellPhase::Shuffling => {
                let dur = self.swap_duration_secs();
                if let Some((step, ref mut prog)) = self.active_swap {
                    *prog += dt / dur;
                    if *prog >= 1.0 {
                        if !step.feint {
                            self.cup_slots.swap(step.a, step.b);
                        }
                        self.active_swap = self.remaining_swaps.pop().map(|next| (next, 0.0));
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
        if self.phase != ShellPhase::Guessing || cup_id >= self.cup_count() {
            return None;
        }
        let won = cup_id == self.ball_cup;
        if won {
            self.streak += 1;
            self.best_streak = self.best_streak.max(self.streak);
            self.level = (self.level + 1).min(15);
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

    /// Returns normalized `(x, y, depth_scale, lift)` for `cup_id` with smooth 3D arcs
    /// (`depth_scale > 1.0` means cup passes in front; `< 1.0` passes behind).
    pub fn cup_visual_state(&self, cup_id: usize) -> (f32, f32, f32, f32) {
        let idx = cup_id.min(self.cup_count().saturating_sub(1));
        let mut x = self.slot_x(self.cup_slots[idx]);
        let mut y = BASE_Y;
        let mut depth_scale = 1.0_f32;

        if let (ShellPhase::Shuffling, Some((step, prog))) = (self.phase, self.active_swap) {
            let t = prog.clamp(0.0, 1.0);
            let motion = if step.feint {
                // Dart 42% across and snap back cleanly
                (t * std::f32::consts::PI).sin() * 0.42
            } else {
                t * t * (3.0 - 2.0 * t)
            };
            let arc = (t * std::f32::consts::PI).sin() * 0.14;
            if cup_id == step.a {
                let x0 = self.slot_x(self.cup_slots[step.a]);
                let x1 = self.slot_x(self.cup_slots[step.b]);
                x = x0 + (x1 - x0) * motion;
                y -= arc;
                depth_scale = 1.0 - (t * std::f32::consts::PI).sin() * 0.06;
            } else if cup_id == step.b {
                let x0 = self.slot_x(self.cup_slots[step.b]);
                let x1 = self.slot_x(self.cup_slots[step.a]);
                x = x0 + (x1 - x0) * motion;
                y += arc * 0.78;
                depth_scale = 1.0 + (t * std::f32::consts::PI).sin() * 0.08;
            }
        }

        let lift = match self.phase {
            ShellPhase::Showing if cup_id == self.ball_cup => {
                let k = (self.phase_t / 0.28).clamp(0.0, 1.0);
                let show_secs = (1.15 - (self.level.saturating_sub(1) as f32) * 0.04).clamp(0.70, 1.15);
                let back_start = show_secs - 0.30;
                let back = if self.phase_t > back_start {
                    1.0 - ((self.phase_t - back_start) / 0.30).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                0.22 * k * back
            }
            ShellPhase::Reveal { guessed, .. }
                if cup_id == guessed || cup_id == self.ball_cup =>
            {
                0.24 * (self.phase_t / 0.22).clamp(0.0, 1.0)
            }
            _ => 0.0,
        };
        (x, y - lift, depth_scale, lift)
    }

    pub fn cup_visual_xy(&self, cup_id: usize) -> (f32, f32) {
        let (x, y, _, _) = self.cup_visual_state(cup_id);
        (x, y)
    }

    pub fn ball_visual_xy(&self) -> (f32, f32) {
        let (cx, _, _, _) = self.cup_visual_state(self.ball_cup);
        (cx, BASE_Y + 0.07)
    }

    pub fn ball_is_visible(&self) -> bool {
        matches!(self.phase, ShellPhase::Showing | ShellPhase::Reveal { .. })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_game_shuffles_cups_and_escalates_difficulty_and_modes() {
        let mut g = ShellGame::new();
        assert_eq!(g.cup_count(), 3);
        let d1 = g.swap_duration_secs();
        g.start_round();
        assert_eq!(g.phase, ShellPhase::Showing);
        for _ in 0..500 {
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
        assert!(g.swap_duration_secs() < d1, "round 2 must shuffle faster than round 1");

        // Expert has 4 cups and Master has 5 cups
        g.set_difficulty(ShellDifficulty::Expert);
        assert_eq!(g.cup_count(), 4);
        g.set_difficulty(ShellDifficulty::Master);
        assert_eq!(g.cup_count(), 5);

        g.start_round();
        for _ in 0..800 {
            g.tick(0.05);
            if g.phase == ShellPhase::Guessing {
                break;
            }
        }
        let wrong = (g.ball_cup + 1) % g.cup_count();
        assert_eq!(g.guess_cup(wrong), Some(false));
        assert_eq!(g.streak, 0);
        assert_eq!(g.best_streak, 1);
    }
}
