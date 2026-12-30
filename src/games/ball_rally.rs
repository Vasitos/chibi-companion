//! Interactive physics Ball Rally mini-game with gravity, spin, chibi catching & combo scoring.

use rand::Rng;

#[derive(Debug, Clone, Copy)]
pub struct BallParticle {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub life: f32,
}

#[derive(Debug, Clone)]
pub struct BallRally {
    pub active: bool,
    pub ball_x: f32,
    pub ball_y: f32,
    pub ball_vx: f32,
    pub ball_vy: f32,
    pub ball_spin: f32,
    pub trail: Vec<(f32, f32)>,
    pub chibi_x: f32,
    pub chibi_hop: f32,
    pub chibi_can_assist: bool,
    pub combo: u32,
    pub best_combo: u32,
    pub particles: Vec<BallParticle>,
}

impl Default for BallRally {
    fn default() -> Self {
        Self::new()
    }
}

impl BallRally {
    pub fn new() -> Self {
        Self {
            active: false,
            ball_x: 0.5,
            ball_y: 0.35,
            ball_vx: 0.0,
            ball_vy: 0.0,
            ball_spin: 0.0,
            trail: Vec::new(),
            chibi_x: 0.5,
            chibi_hop: 0.0,
            chibi_can_assist: true,
            combo: 0,
            best_combo: 0,
            particles: Vec::new(),
        }
    }

    /// Click/tap at normalized court coordinates `(nx, ny)` in `0..=1`.
    /// Launches or volleys the ball upward with directional English spin!
    pub fn kick_at(&mut self, nx: f32, ny: f32) -> bool {
        let dx = self.ball_x - nx;
        let dy = self.ball_y - ny;
        let dist = (dx * dx + dy * dy).sqrt();
        if !self.active || dist <= 0.22 {
            self.active = true;
            let mut rng = rand::thread_rng();
            let push_x = if dist < 0.02 {
                rng.gen_range(-0.42..0.42)
            } else {
                (dx * 2.8).clamp(-0.68, 0.68)
            };
            self.ball_vx = push_x;
            self.ball_vy = -1.18 - (self.combo.min(12) as f32 * 0.02);
            self.chibi_can_assist = true;
            self.combo += 1;
            self.best_combo = self.best_combo.max(self.combo);
            self.spawn_burst(self.ball_x, self.ball_y, 7);
            return true;
        }
        false
    }

    fn spawn_burst(&mut self, x: f32, y: f32, count: usize) {
        let mut rng = rand::thread_rng();
        for _ in 0..count {
            let a = rng.gen_range(0.0..std::f32::consts::TAU);
            let spd = rng.gen_range(0.18..0.55);
            self.particles.push(BallParticle {
                x,
                y,
                vx: a.cos() * spd,
                vy: a.sin() * spd - 0.15,
                life: rng.gen_range(0.35..0.65),
            });
        }
        if self.particles.len() > 48 {
            let drain = self.particles.len() - 48;
            self.particles.drain(0..drain);
        }
    }

    pub fn tick(&mut self, dt: f32) {
        let dt = dt.clamp(0.0, 0.05);
        for p in &mut self.particles {
            p.x += p.vx * dt;
            p.y += p.vy * dt;
            p.vy += 0.9 * dt;
            p.life -= dt;
        }
        self.particles.retain(|p| p.life > 0.0);
        self.chibi_hop = (self.chibi_hop - dt * 2.8).max(0.0);

        if !self.active {
            return;
        }

        // Ball physics
        const GRAVITY: f32 = 2.05;
        self.ball_vy += GRAVITY * dt;
        self.ball_x += self.ball_vx * dt;
        self.ball_y += self.ball_vy * dt;
        self.ball_spin += self.ball_vx * dt * 11.0;

        self.trail.push((self.ball_x, self.ball_y));
        if self.trail.len() > 14 {
            self.trail.remove(0);
        }

        // Side & ceiling elastic bounces
        if self.ball_x < 0.07 {
            self.ball_x = 0.07;
            self.ball_vx = self.ball_vx.abs() * 0.88;
        } else if self.ball_x > 0.93 {
            self.ball_x = 0.93;
            self.ball_vx = -self.ball_vx.abs() * 0.88;
        }
        if self.ball_y < 0.08 {
            self.ball_y = 0.08;
            self.ball_vy = self.ball_vy.abs() * 0.65;
        }

        // Chibi chases the ball gently and can perform 1 cooperative volley assist per player kick
        let chase_speed = 0.30;
        let diff = self.ball_x - self.chibi_x;
        self.chibi_x = (self.chibi_x + diff.clamp(-chase_speed * dt, chase_speed * dt))
            .clamp(0.10, 0.90);

        // Chibi dive-volley catch near floor (1 assist per player hit so player stays active!)
        if self.chibi_can_assist && self.ball_vy > 0.0 && self.ball_y >= 0.74 && self.ball_y <= 0.86
        {
            if (self.ball_x - self.chibi_x).abs() <= 0.11 {
                let mut rng = rand::thread_rng();
                self.chibi_can_assist = false;
                self.ball_vy = -1.16;
                self.ball_vx = ((0.5 - self.ball_x) * 0.9 + rng.gen_range(-0.30..0.30))
                    .clamp(-0.65, 0.65);
                self.chibi_hop = 1.0;
                self.combo += 1;
                self.best_combo = self.best_combo.max(self.combo);
                self.spawn_burst(self.ball_x, self.ball_y, 6);
                return;
            }
        }

        // Ground miss -> soft bounce & combo reset
        if self.ball_y >= 0.89 {
            self.ball_y = 0.89;
            self.ball_vy = -self.ball_vy.abs() * 0.48;
            self.ball_vx *= 0.78;
            self.combo = 0;
            if self.ball_vy.abs() < 0.14 {
                self.active = false;
                self.ball_vy = 0.0;
                self.ball_vx = 0.0;
                self.trail.clear();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ball_rally_tracks_bounces_combos_and_resets_on_ground_miss() {
        let mut g = BallRally::new();
        assert!(g.kick_at(0.5, 0.35));
        assert!(g.active);
        assert_eq!(g.combo, 1);
        assert!(g.ball_vy < 0.0, "kick should launch ball upward");

        // Second hit near current ball position increments combo
        let (bx, by) = (g.ball_x, g.ball_y);
        assert!(g.kick_at(bx, by));
        assert_eq!(g.combo, 2);
        assert_eq!(g.best_combo, 2);

        // Let ball fall to ground without clicking -> combo resets, best_combo preserved
        g.chibi_can_assist = false;
        g.ball_x = 0.92;
        g.ball_vx = 0.0;
        for _ in 0..200 {
            g.tick(0.03);
        }
        assert_eq!(g.combo, 0);
        assert_eq!(g.best_combo, 2);
    }
}
