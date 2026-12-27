//! Games two linked chibis play on their own. Nothing is sent over the network: every PC
//! derives the same game, players and winner from the clock and the ids of the group.

use crate::ball_game::{player_index, Line};
use crate::character::SpriteKey;
use crate::peer_chibi::PeerChibiModel;
use crate::state::{CompanionModel, CompanionState, ParticleKind, WorkArea};

/// One game in each of these, at a different moment every time.
const SLOT_SECS: i64 = 4 * 60;
const START_WINDOW_SECS: i64 = 20;
/// Friends doing the same thing start a game right away, but not again until this passes.
const FORCED_COOLDOWN_SECS: i64 = 10 * 60;
/// Long enough for the news to reach every PC.
const FORCED_AFTER_SECS: i64 = 6;
const MAX_SECS: f32 = 40.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameKind {
    Ball,
    RockPaperScissors,
    Tag,
    DanceOff,
    Versus,
    Movie,
}

/// What someone is doing, when it is something to play along with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mood {
    Free,
    Gaming,
    Music,
    Watching,
}

impl Mood {
    /// `None` while studying, chatting or asleep: nobody gets interrupted.
    fn from_label(label: &str) -> Option<Self> {
        match label {
            "Disponible" | "Bailando" => Some(Self::Free),
            "Jugando" => Some(Self::Gaming),
            "Escuchando música" => Some(Self::Music),
            "Viendo algo" => Some(Self::Watching),
            _ => None,
        }
    }

    fn game(self, everyone_free: bool, seed: u64) -> GameKind {
        const FREE: [GameKind; 4] = [
            GameKind::RockPaperScissors,
            GameKind::Tag,
            GameKind::DanceOff,
            GameKind::Ball,
        ];
        match self {
            Self::Free => FREE[(seed % if everyone_free { 4 } else { 3 }) as usize],
            Self::Gaming => GameKind::Versus,
            Self::Music => GameKind::DanceOff,
            Self::Watching => GameKind::Movie,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub kind: GameKind,
    pub players: [String; 2],
    pub seed: u64,
}

/// Decides when a game starts.
#[derive(Default)]
pub struct Schedule {
    checked: i64,
    slot: i64,
    together: Option<([String; 2], Mood)>,
    together_since: i64,
    forced: bool,
    last_forced: i64,
}

impl Schedule {
    /// `group` has the id and activity of everyone, us included, and `now` is Unix time.
    pub fn next(&mut self, now: i64, group: &[(&str, &str)]) -> Option<Plan> {
        if now == self.checked {
            return None;
        }
        self.checked = now;
        let mut moods: Vec<_> = group
            .iter()
            .map(|(sid, label)| (*sid, Mood::from_label(label)))
            .collect();
        moods.sort_unstable_by_key(|(sid, _)| *sid);
        let mut pairs = Vec::new();
        for (i, (a, mood)) in moods.iter().enumerate() {
            for (b, other) in &moods[i + 1..] {
                if let (Some(mood), true) = (mood, mood == other) {
                    pairs.push(([a.to_string(), b.to_string()], *mood));
                }
            }
        }
        let everyone_free = moods.iter().all(|(_, m)| *m == Some(Mood::Free));
        let ids: Vec<_> = moods.iter().map(|(sid, _)| *sid).collect();
        let plan = |(players, mood): &([String; 2], Mood), seed: u64| Plan {
            kind: mood.game(everyone_free, seed >> 24),
            players: players.clone(),
            seed,
        };

        let together = pairs.iter().find(|(_, mood)| *mood != Mood::Free).cloned();
        if together != self.together {
            self.together = together;
            self.together_since = now;
            self.forced = false;
        }
        if let Some(pair) = &self.together {
            let due = now - self.together_since >= FORCED_AFTER_SECS;
            if due && !self.forced && now - self.last_forced >= FORCED_COOLDOWN_SECS {
                self.forced = true;
                self.last_forced = now;
                return Some(plan(pair, seed(&ids, now / FORCED_COOLDOWN_SECS)));
            }
        }

        let slot = now / SLOT_SECS;
        let seed = seed(&ids, slot);
        let margin = (SLOT_SECS - START_WINDOW_SECS) as u64;
        let start = slot * SLOT_SECS + (seed % margin) as i64;
        if slot == self.slot || !(start..start + START_WINDOW_SECS).contains(&now) {
            return None;
        }
        self.slot = slot;
        let pick = (seed >> 8) as usize % pairs.len().max(1);
        pairs.get(pick).map(|pair| plan(pair, seed))
    }
}

/// FNV-1a: unlike the standard hasher, it gives the same number in every build.
fn seed(ids: &[&str], when: i64) -> u64 {
    let bytes = ids.iter().flat_map(|id| id.bytes().chain([0]));
    let mut h = 0xcbf2_9ce4_8422_2325_u64;
    for b in bytes.chain(when.to_le_bytes()) {
        h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
    h ^ (h >> 32)
}

/// A game between two chibis; `None` is ours.
pub struct Duel {
    kind: GameKind,
    players: [Option<String>; 2],
    /// Index in `players`. In a game of tag, the one who chases.
    winner: usize,
    hands: [Line; 2],
    t: f32,
    /// When the result was known.
    over_at: Option<f32>,
    life: f32,
    started: bool,
    /// Where the runner is heading in a game of tag, and the middle of the playground.
    dir: f32,
    center: f32,
    pub lines: Vec<(Option<String>, Line)>,
}

impl Duel {
    pub fn new(plan: &Plan, my_sid: &str) -> Self {
        const HANDS: [Line; 3] = [Line::Rock, Line::Paper, Line::Scissors];
        let winner = (plan.seed >> 16) as usize % 2;
        let hand = (plan.seed >> 20) as usize % 3;
        let mut hands = [HANDS[hand]; 2];
        hands[winner] = HANDS[(hand + 1) % 3]; // Each one beats the one before it.
        Self {
            kind: plan.kind,
            players: plan.players.clone().map(|sid| (sid != my_sid).then_some(sid)),
            winner,
            hands,
            t: 0.0,
            over_at: None,
            life: MAX_SECS,
            started: false,
            dir: 0.0,
            center: 0.0,
            lines: Vec::new(),
        }
    }

    /// `false` when the game is over.
    pub fn tick(
        &mut self,
        dt: f32,
        me: &mut CompanionModel,
        friends: &mut [&mut PeerChibiModel],
        area: WorkArea,
    ) -> bool {
        me.play_pose = None;
        for friend in friends.iter_mut() {
            friend.play_pose = None;
        }
        let dt = dt.clamp(0.0, 0.05);
        self.life -= dt;
        let [Some(a), Some(b)] = [0, 1].map(|i| player_index(&self.players[i], friends)) else {
            return false;
        };
        let ended = self.over_at.is_some_and(|over_at| self.t >= over_at + 3.6);
        if ended || self.life <= 0.0 || me.closing || me.is_visually_hidden() {
            return false;
        }
        if matches!(me.state, CompanionState::Walk | CompanionState::Run) {
            me.enter_state(CompanionState::Idle, 6.0, area);
        }
        let mut cast = Cast { me, friends, area };
        let players = [a, b];

        if !self.started || self.kind != GameKind::Tag {
            let ready = players.map(|p| p == 0 || cast.friends[p - 1].run_to_play_spot(dt, cast.me, area));
            if !self.started && ready != [true; 2] {
                return true;
            }
        }
        if !self.started {
            self.started = true;
            self.center = (cast.x(a) + cast.x(b)) * 0.5;
            let away = cast.x(players[1 - self.winner]) - cast.x(players[self.winner]);
            self.dir = if away < 0.0 { -1.0 } else { 1.0 };
        }
        let before = self.t;
        self.t += dt;
        let t = self.t;
        let at = |secs: f32| before < secs && t >= secs;

        if let Some(over_at) = self.over_at {
            let shared = matches!(self.kind, GameKind::DanceOff | GameKind::Movie);
            for (i, p) in players.into_iter().enumerate() {
                let happy = shared || i == self.winner;
                cast.pose(p, if happy { SpriteKey::Happy } else { SpriteKey::Pout }, false);
            }
            if at(over_at + 0.9) && self.kind != GameKind::Movie {
                let line = if shared { Line::GameWin } else { Line::GameLose };
                self.say(1 - self.winner, line);
            }
            return true;
        }

        let mut done = false;
        match self.kind {
            GameKind::RockPaperScissors => {
                if at(0.1) {
                    self.say(0, Line::Invite);
                }
                if at(1.7) {
                    self.say(1, Line::Accept);
                }
                if at(3.6) {
                    self.say(0, Line::Countdown);
                    self.say(1, Line::Countdown);
                }
                if at(3.7) || at(4.2) || at(4.7) {
                    players.iter().for_each(|p| cast.squash(*p, 0.88, 1.14));
                }
                if at(5.2) {
                    self.say(0, self.hands[0]);
                    self.say(1, self.hands[1]);
                }
                if t >= 5.2 {
                    players.iter().for_each(|p| cast.pose(*p, SpriteKey::Surprised, false));
                }
                done = t >= 7.0;
            }
            GameKind::DanceOff => {
                let together = t >= 6.0;
                for (i, p) in players.into_iter().enumerate() {
                    if together || (t >= 3.0) == (i == 1) {
                        cast.dance(p, t);
                        if at(1.0) || at(2.2) || at(4.0) || at(5.2) || at(6.5) || at(7.8) {
                            cast.burst(p, ParticleKind::MusicNote, 2);
                        }
                    }
                }
                if at(0.1) {
                    self.say(0, Line::Dance);
                }
                if at(3.0) {
                    self.say(1, Line::Dance);
                }
                done = t >= 9.0;
            }
            GameKind::Versus | GameKind::Movie => {
                let (pose, line) = match self.kind {
                    GameKind::Versus => (SpriteKey::Gaming, Line::Versus),
                    _ => (SpriteKey::Popcorn, Line::Movie),
                };
                players.iter().for_each(|p| cast.pose(*p, pose, false));
                for (secs, who) in [(0.1, 0), (3.2, 1), (6.4, 0)] {
                    if at(secs) {
                        self.say(who, line);
                    }
                }
                done = t >= 9.4;
            }
            GameKind::Tag => {
                let (chaser, runner) = (players[self.winner], players[1 - self.winner]);
                if at(0.1) {
                    self.say(self.winner, Line::Chase);
                }
                if at(1.4) {
                    self.say(1 - self.winner, Line::Flee);
                }
                if t >= 1.8 {
                    let size = cast.me.settings.size as f32;
                    let tired = t >= 7.5;
                    let speed = size * if tired { 0.9 } else { 2.3 };
                    let moved = cast.run(runner, self.dir * speed * dt);
                    let x = cast.x(runner);
                    if !moved || (x - self.center) * self.dir > size * 2.2 {
                        self.dir = -self.dir;
                    }
                    let gap = x - cast.x(chaser);
                    let step = size * 1.8 * dt;
                    cast.run(chaser, gap.clamp(-step, step));
                    if gap.abs() < size * 0.55 {
                        // Jumps over the one who chases, until it gets tired.
                        cast.pose(runner, SpriteKey::Jump, self.dir < 0.0);
                        done = tired;
                    }
                }
            }
            GameKind::Ball => return false,
        }
        if done {
            self.over_at = Some(t);
            if self.kind != GameKind::Movie {
                self.say(self.winner, Line::GameWin); // Nobody wins a movie.
            }
            let winner = players[self.winner];
            cast.burst(winner, ParticleKind::Sparkle, 6);
            cast.squash(winner, 0.88, 1.14);
            cast.me.toy_catch_sound_pending |= winner == 0;
        }
        true
    }

    fn say(&mut self, who: usize, line: Line) {
        self.lines.push((self.players[who].clone(), line));
    }
}

/// Everyone on screen by number: 0 is our chibi, `n` is `friends[n - 1]`.
struct Cast<'a, 'b> {
    me: &'a mut CompanionModel,
    friends: &'a mut [&'b mut PeerChibiModel],
    area: WorkArea,
}

impl Cast<'_, '_> {
    fn x(&self, player: usize) -> f32 {
        match player {
            0 => self.me.pos_x + self.me.window_width() as f32 * 0.5,
            _ => {
                let f = &self.friends[player - 1];
                f.pos_x + f.window_width() as f32 * 0.5
            }
        }
    }

    fn pose(&mut self, player: usize, key: SpriteKey, flip: bool) {
        match player {
            0 => self.me.play_pose = Some((key, flip)),
            _ => self.friends[player - 1].play_pose = Some((key, flip)),
        }
    }

    fn squash(&mut self, player: usize, x: f32, y: f32) {
        match player {
            0 => self.me.trigger_squash(x, y),
            _ => {
                let f = &mut self.friends[player - 1];
                (f.squash_x, f.squash_y) = (x, y);
            }
        }
    }

    fn burst(&mut self, player: usize, kind: ParticleKind, count: usize) {
        match player {
            0 => self.me.spawn_burst(kind, count),
            _ => self.friends[player - 1].spawn_burst(kind, count),
        }
    }

    fn dance(&mut self, player: usize, t: f32) {
        self.pose(player, SpriteKey::Dance, (t * 1.6) as i32 % 2 == 1);
        match player {
            0 => {
                self.me.tilt_deg = (t * 9.0).sin() * 8.0;
                self.me.hop_offset_y = -(t * 5.2).sin().abs() * 11.0;
            }
            // Same sway and hops, without the greeting pose.
            _ => self.friends[player - 1].wave_boost_timer = 0.1,
        }
    }

    /// `false` at the edge of the screen or in the user's hand.
    fn run(&mut self, player: usize, dx: f32) -> bool {
        self.pose(player, SpriteKey::Run, dx < 0.0);
        match player {
            0 => {
                let held = matches!(
                    self.me.state,
                    CompanionState::Drag | CompanionState::Fall | CompanionState::HardLand
                );
                let before = self.me.pos_x;
                if !held {
                    let min = (self.area.left - self.me.pad_x + 6) as f32;
                    let max = (self.area.right - self.me.window_width() + self.me.pad_x - 6) as f32;
                    self.me.pos_x = (before + dx).clamp(min, max.max(min));
                }
                self.me.pos_x != before
            }
            _ => {
                let f = &mut self.friends[player - 1];
                let before = f.pos_x;
                if !f.dragging && !f.falling {
                    f.pos_x += dx;
                    f.clamp_to_area(self.area);
                }
                f.pos_x != before
            }
        }
    }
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
    const DAY: i64 = 24 * 3600;

    /// Every game that starts in a day, with the second it does.
    fn day(group: &[(&str, &str)]) -> Vec<(i64, Plan)> {
        let mut schedule = Schedule::default();
        (20_000 * DAY..20_001 * DAY)
            .filter_map(|now| Some((now, schedule.next(now, group)?)))
            .collect()
    }

    #[test]
    fn every_pc_plans_the_same_games() {
        let games = day(&[("a", "Disponible"), ("b", "Disponible"), ("c", "Disponible")]);
        let other = day(&[("c", "Disponible"), ("a", "Disponible"), ("b", "Bailando")]);
        assert_eq!(games, other);
        assert_eq!(games.len() as i64, DAY / SLOT_SECS);
        for kind in [
            GameKind::Ball,
            GameKind::RockPaperScissors,
            GameKind::Tag,
            GameKind::DanceOff,
        ] {
            assert!(games.iter().filter(|(_, g)| g.kind == kind).count() > 20, "{kind:?}");
        }
        for player in ["a", "b", "c"] {
            assert!(games.iter().any(|(_, g)| g.players.iter().any(|p| p == player)));
        }
        let firsts = games.iter().filter(|(_, g)| (g.seed >> 16) % 2 == 0).count();
        assert!((games.len() / 3..games.len() * 2 / 3).contains(&firsts), "unfair: {firsts}");
    }

    #[test]
    fn doing_the_same_thing_starts_its_own_game_at_once() {
        for (activity, kind) in [
            ("Jugando", GameKind::Versus),
            ("Escuchando música", GameKind::DanceOff),
            ("Viendo algo", GameKind::Movie),
        ] {
            let games = day(&[("a", activity), ("b", activity)]);
            assert_eq!(games[0].0, 20_000 * DAY + FORCED_AFTER_SECS);
            assert!(games.iter().all(|(_, g)| g.kind == kind));
        }
        for busy in ["Estudiando / Trabajando", "En Pomodoro (No molestar)", "Chateando"] {
            assert!(day(&[("a", busy), ("b", busy)]).is_empty());
        }
        assert!(day(&[("a", "Jugando"), ("b", "Disponible")]).is_empty());
        assert!(day(&[("a", "Jugando")]).is_empty());
    }

    #[test]
    fn every_game_ends_with_a_winner_who_says_so() {
        for kind in [
            GameKind::RockPaperScissors,
            GameKind::Tag,
            GameKind::DanceOff,
            GameKind::Versus,
            GameKind::Movie,
        ] {
            // Both results, and both in the corner where our chibi lives by default.
            for (seed, x) in [(0, 800.0), (1 << 16, 800.0), (0, 1580.0), (1 << 16, 1580.0)] {
                let mut me = CompanionModel::new(Settings::default(), AREA, &Default::default());
                (me.visual_opacity, me.pos_x) = (1.0, x);
                let mut friend = PeerChibiModel::new(me.settings.size);
                (friend.sid, friend.visible) = ("b".into(), true);
                friend.place_beside(me.pos_x, me.window_width(), AREA);
                let plan = Plan {
                    kind,
                    players: ["a".into(), "b".into()],
                    seed,
                };
                let mut duel = Duel::new(&plan, "a");
                let mut frames = 0;
                while duel.tick(1.0 / 60.0, &mut me, &mut [&mut friend], AREA) {
                    frames += 1;
                }
                let secs = frames as f32 / 60.0;
                assert!((8.0..25.0).contains(&secs), "{kind:?} lasted {secs} s");
                let winner = [None, Some("b".to_string())][(seed >> 16) as usize].clone();
                let said = duel.lines.contains(&(winner, Line::GameWin));
                assert_eq!(said, kind != GameKind::Movie, "{kind:?}");
                assert!(me.play_pose.is_none() && friend.play_pose.is_none(), "{kind:?}");
                assert!(!duel.tick(0.1, &mut me, &mut [], AREA), "nobody left to play with");
            }
        }
    }

    #[test]
    fn the_winning_hand_beats_the_other() {
        let beats = [
            (Line::Rock, Line::Scissors),
            (Line::Paper, Line::Rock),
            (Line::Scissors, Line::Paper),
        ];
        for seed in 0..64_u64 {
            let plan = Plan {
                kind: GameKind::RockPaperScissors,
                players: ["a".into(), "b".into()],
                seed: seed << 16,
            };
            let duel = Duel::new(&plan, "a");
            assert!(beats.contains(&(duel.hands[duel.winner], duel.hands[1 - duel.winner])));
        }
    }
}
