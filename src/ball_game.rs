//! Catch between our chibi and the linked friends. Each PC plays its own game after a
//! single `toy_ball` reaction, so the throws themselves are never sent over the network.

use rand::seq::SliceRandom;

use crate::character::{PlayPhrases, SpriteKey};
use crate::i18n::tr;
use crate::peer_chibi::PeerChibiModel;
use crate::state::{CompanionModel, CompanionState, DesktopToy, ParticleKind, ToyKind, WorkArea};

const THROWS: u8 = 8;
const FLIGHT_SECS: f32 = 0.85;
/// Pause with the ball in hand, in flight units like `BallGame::t`.
const HOLD: f32 = 1.0;
const MAX_SECS: f32 = 45.0;
const RADIUS: f32 = 12.0;

/// What a player has to say at some point of a game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Line {
    Ready,
    Throw,
    Catch,
    Win,
    Invite,
    Accept,
    Countdown,
    Rock,
    Paper,
    Scissors,
    GameWin,
    GameLose,
    Chase,
    Flee,
    Dance,
    Versus,
    Movie,
}

impl Line {
    /// `None` when the character has nothing to say.
    pub fn text(self, phrases: &PlayPhrases) -> Option<String> {
        let pool = match self {
            Self::Ready => &phrases.ball_ready,
            Self::Throw => &phrases.ball_throw,
            Self::Catch => &phrases.ball_catch,
            Self::Win => &phrases.ball_win,
            Self::Invite => &phrases.game_invite,
            Self::Accept => &phrases.game_accept,
            Self::GameWin => &phrases.game_win,
            Self::GameLose => &phrases.game_lose,
            Self::Chase => &phrases.tag_chase,
            Self::Flee => &phrases.tag_run,
            Self::Dance => &phrases.dance_off,
            Self::Versus => &phrases.versus,
            Self::Movie => &phrases.movie,
            Self::Countdown => return Some(tr("¡Piedra, papel…!").into()),
            Self::Rock => return Some(tr("¡Piedra!").into()),
            Self::Paper => return Some(tr("¡Papel!").into()),
            Self::Scissors => return Some(tr("¡Tijera!").into()),
        };
        pool.choose(&mut rand::thread_rng()).cloned()
    }
}

pub struct BallGame {
    /// Friend ids; `None` is our own chibi.
    holder: Option<String>,
    target: Option<String>,
    /// Below 0 the ball is in the holder's hands, from 0 to 1 it is in the air.
    t: f32,
    throws_left: u8,
    life: f32,
    /// Lines not spoken yet. Each player uses the phrases of their own character.
    pub lines: Vec<(Option<String>, Line)>,
}

impl BallGame {
    pub fn start(
        thrower: Option<&str>,
        me: &mut CompanionModel,
        friends: &mut [&mut PeerChibiModel],
        area: WorkArea,
    ) -> Self {
        me.active_toy = None;
        me.enter_state(CompanionState::Idle, 6.0, area);
        for friend in friends.iter_mut() {
            friend.wave_boost_timer = 0.0;
        }
        let holder = thrower.map(str::to_owned);
        let target = next_player(&holder, friends);
        Self {
            lines: vec![(holder.clone(), Line::Throw), (target.clone(), Line::Ready)],
            target,
            holder,
            t: -HOLD,
            throws_left: THROWS,
            life: MAX_SECS,
        }
    }

    /// Someone tossed another ball: the same game goes on for longer.
    pub fn extend(&mut self) {
        self.throws_left = THROWS;
        self.life = MAX_SECS;
    }

    /// `false` when the game is over.
    pub fn tick(
        &mut self,
        dt: f32,
        me: &mut CompanionModel,
        friends: &mut [&mut PeerChibiModel],
        area: WorkArea,
    ) -> bool {
        me.passing_ball = None;
        for friend in friends.iter_mut() {
            friend.ball = None;
            friend.play_pose = None;
        }
        let dt = dt.clamp(0.0, 0.05);
        self.life -= dt;
        let (Some(from), Some(to)) = (
            player_index(&self.holder, friends),
            player_index(&self.target, friends),
        ) else {
            return false; // Someone in the middle of a throw left.
        };
        if self.life <= 0.0
            || from == to
            || me.closing
            || me.is_visually_hidden()
            || !me.settings.toys_enabled
        {
            return false;
        }

        if matches!(me.state, CompanionState::Walk | CompanionState::Run) {
            me.enter_state(CompanionState::Idle, 6.0, area);
        }
        let mut arrived = vec![true];
        for friend in friends.iter_mut() {
            arrived.push(friend.run_to_play_spot(dt, me, area));
        }

        // The ball waits in hand until everyone is in place, so no gap is left between the windows.
        self.t += dt / FLIGHT_SECS;
        if self.t >= 0.0 && self.t < dt / FLIGHT_SECS && !arrived.iter().all(|a| *a) {
            self.t = -f32::EPSILON;
        }
        if self.t >= 1.0 {
            self.t = -HOLD;
            self.throws_left = self.throws_left.saturating_sub(1);
            self.holder = self.target.take();
            self.target = next_player(&self.holder, friends);
            // In turns, so each player comments a catch in one round and a throw in the next.
            let round = self.throws_left as usize / (friends.len() + 1);
            let line = if round % 2 == 0 { Line::Catch } else { Line::Throw };
            let over = to == 0 && self.throws_left == 0;
            if !over {
                self.lines.push((self.holder.clone(), line));
            }
            if to == 0 {
                me.enter_state(CompanionState::Happy, HOLD * FLIGHT_SECS, area);
                me.trigger_squash(1.10, 0.90);
                me.spawn_burst(ParticleKind::Sparkle, 3);
                if over {
                    self.lines.push((None, Line::Win));
                    let friends = friends.iter().map(|f| (Some(f.sid.clone()), Line::Win));
                    self.lines.extend(friends);
                    me.enter_state(CompanionState::Happy, 3.0, area);
                    me.toy_catch_sound_pending = true;
                    return false;
                }
            } else {
                let friend = &mut friends[to - 1];
                (friend.squash_x, friend.squash_y) = (1.10, 0.90);
                friend.spawn_burst(ParticleKind::Sparkle, 3);
            }
            return true;
        }
        if from > 0 && arrived[from] && self.t < 0.0 {
            friends[from - 1].play_pose = Some((SpriteKey::Happy, false));
        }

        let size = me.settings.size as f32;
        let body = |i: usize| match i {
            0 => (
                me.pos_x + me.window_width() as f32 * 0.5,
                me.pos_y + me.pad_top as f32,
            ),
            _ => {
                let f = &friends[i - 1];
                (
                    f.pos_x + f.window_width() as f32 * 0.5,
                    f.pos_y + f.pad_top as f32,
                )
            }
        };
        let ((x0, y0), (x1, y1)) = (body(from), body(to));
        let reach = (x1 - x0).signum() * size * 0.26;
        let (x0, x1) = (x0 + reach, x1 - reach);
        let hand = size * 0.62;
        // High enough to pass over whoever is in between, without leaving the windows.
        let ceiling = friends.iter().map(|f| f.pos_y).fold(me.pos_y, f32::max) + RADIUS + 4.0;
        let top = y0.min(y1) + hand - ceiling;
        let arc = ((x1 - x0).abs() * 0.45).clamp(size * 0.2, top.max(size * 0.2));
        let t = self.t.max(0.0);
        let x = x0 + (x1 - x0) * t;
        let y = y0 + (y1 - y0) * t + hand - arc * 4.0 * t * (1.0 - t);

        // Drawn at the same place in every window: each one shows the part it covers.
        me.passing_ball = Some(ball_at(x - me.pos_x, y - me.pos_y));
        for friend in friends.iter_mut() {
            friend.ball = Some(ball_at(x - friend.pos_x, y - friend.pos_y));
        }
        true
    }
}

fn ball_at(x: f32, y: f32) -> DesktopToy {
    DesktopToy {
        kind: ToyKind::Ball,
        x,
        y,
        vx: 0.0,
        vy: 0.0,
        radius: RADIUS,
        bounces: 0,
        life: 1.0,
    }
}

/// 0 is our chibi, `n` is `friends[n - 1]`.
pub fn player_index(player: &Option<String>, friends: &[&mut PeerChibiModel]) -> Option<usize> {
    match player {
        None => Some(0),
        Some(sid) => friends.iter().position(|f| f.sid == *sid).map(|i| i + 1),
    }
}

fn next_player(player: &Option<String>, friends: &[&mut PeerChibiModel]) -> Option<String> {
    let next = player_index(player, friends).map_or(0, |i| (i + 1) % (friends.len() + 1));
    next.checked_sub(1).map(|i| friends[i].sid.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Settings;

    const AREA: WorkArea = WorkArea {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1040,
    };
    const DT: f32 = 1.0 / 60.0;

    fn group(friends: usize) -> (CompanionModel, Vec<PeerChibiModel>) {
        let mut me = CompanionModel::new(Settings::default(), AREA, &Default::default());
        me.visual_opacity = 1.0;
        me.pos_x = 800.0;
        let peers = (0..friends)
            .map(|i| {
                let mut p = PeerChibiModel::new(me.settings.size);
                (p.sid, p.place, p.visible) = (format!("p{i}"), i, true);
                p.place_beside(me.pos_x, me.window_width(), AREA);
                p
            })
            .collect();
        (me, peers)
    }

    /// Plays a whole game and returns who held the ball, in order.
    fn play(me: &mut CompanionModel, peers: &mut [PeerChibiModel], thrower: Option<&str>) -> Vec<usize> {
        let mut friends: Vec<_> = peers.iter_mut().collect();
        let mut game = BallGame::start(thrower, me, &mut friends, AREA);
        let mut held = vec![player_index(&game.holder, &friends).unwrap()];
        for _ in 0..(60.0 * MAX_SECS) as usize {
            let running = game.tick(DT, me, &mut friends, AREA);
            let holder = player_index(&game.holder, &friends).unwrap();
            if held.last() != Some(&holder) {
                held.push(holder);
            }
            if !running {
                assert!(me.passing_ball.is_none() && friends.iter().all(|f| f.ball.is_none()));
                return held;
            }
            // Some window always shows the whole ball.
            let inside = |b: &Option<DesktopToy>, w: i32, h: i32| {
                b.as_ref().is_none_or(|b| {
                    (RADIUS..=w as f32 - RADIUS).contains(&b.x)
                        && (RADIUS..=h as f32 - RADIUS).contains(&b.y)
                })
            };
            assert!(
                inside(&me.passing_ball, me.window_width(), me.window_height())
                    || friends.iter().any(|f| inside(&f.ball, f.window_width(), f.window_height())),
                "the ball vanished between two windows: {:?} t={} {:?}",
                (&game.holder, &game.target), game.t, me.passing_ball
            );
        }
        panic!("the game never ended");
    }

    #[test]
    fn the_ball_goes_back_and_forth_and_ends_with_us() {
        let (mut me, mut peers) = group(1);
        assert_eq!(play(&mut me, &mut peers, None), [0, 1, 0, 1, 0, 1, 0, 1, 0]);
        assert!(me.toy_catch_sound_pending);
        let mut friends: Vec<_> = peers.iter_mut().collect();
        let mut game = BallGame::start(None, &mut me, &mut friends, AREA);
        while game.tick(DT, &mut me, &mut friends, AREA) {}
        let friend = || Some("p0".to_string());
        assert_eq!(game.lines[..2], [(None, Line::Throw), (friend(), Line::Ready)]);
        assert_eq!(game.lines[game.lines.len() - 2..], [(None, Line::Win), (friend(), Line::Win)]);
        for line in [Line::Throw, Line::Catch] {
            for player in [None, friend()] {
                assert!(game.lines.contains(&(player, line)));
            }
        }
        // A friend who was dragged far away runs back before the first throw.
        peers[0].pos_x = 1500.0;
        assert_eq!(play(&mut me, &mut peers, Some("p0"))[..3], [1, 0, 1]);
        assert!((peers[0].pos_x - me.pos_x).abs() < 400.0);
    }

    #[test]
    fn everyone_in_the_group_gets_the_ball() {
        for x in [800.0, 1580.0] {
            let (mut me, mut peers) = group(3);
            me.pos_x = x;
            assert_eq!(play(&mut me, &mut peers, None)[..5], [0, 1, 2, 3, 0]);
        }
    }

    #[test]
    fn the_game_stops_when_the_friend_leaves_or_toys_are_off() {
        let (mut me, mut peers) = group(1);
        let mut friends: Vec<_> = peers.iter_mut().collect();
        let mut game = BallGame::start(None, &mut me, &mut friends, AREA);
        assert!(game.tick(DT, &mut me, &mut friends, AREA));
        assert!(!game.tick(DT, &mut me, &mut [], AREA));
        assert!(me.passing_ball.is_none());
        let mut game = BallGame::start(None, &mut me, &mut friends, AREA);
        me.settings.toys_enabled = false;
        assert!(!game.tick(DT, &mut me, &mut friends, AREA));
    }
}
