//! Expert pure-Rust Minesweeper engine:
//! - Guaranteed safe 3x3 opening cascade on first click
//! - Classic Beginner/Intermediate/Expert + Custom boards
//! - Chording on satisfied numbered cells
//! - 3BV difficulty metric + deterministic constraint-deduction Hint Solver (1-1 / 1-2 subsets)

use rand::seq::SliceRandom;
use std::collections::{HashSet, VecDeque};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Difficulty {
    #[default]
    Beginner,
    Intermediate,
    Expert,
    Custom { width: usize, height: usize, mines: usize },
}

impl Difficulty {
    pub fn dims(self) -> (usize, usize, usize) {
        match self {
            Difficulty::Beginner => (9, 9, 10),
            Difficulty::Intermediate => (16, 16, 40),
            Difficulty::Expert => (30, 16, 99),
            Difficulty::Custom {
                width,
                height,
                mines,
            } => {
                let w = width.clamp(3, 30);
                let h = height.clamp(2, 24);
                let max_mines = (w * h).saturating_sub(1).max(1);
                (w, h, mines.clamp(1, max_mines))
            }
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Difficulty::Beginner => "beginner",
            Difficulty::Intermediate => "intermediate",
            Difficulty::Expert => "expert",
            Difficulty::Custom { .. } => "custom",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MineStatus {
    #[default]
    Ready,
    Playing,
    Won,
    Lost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HintKind {
    Safe,
    Mine,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HintMove {
    pub x: usize,
    pub y: usize,
    pub kind: HintKind,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct MineCell {
    pub has_mine: bool,
    pub revealed: bool,
    pub flagged: bool,
    pub adjacent: u8,
}

#[derive(Debug, Clone)]
pub struct Minesweeper {
    pub width: usize,
    pub height: usize,
    pub mine_count: usize,
    pub difficulty: Difficulty,
    pub cells: Vec<MineCell>,
    pub status: MineStatus,
    pub elapsed_secs: f32,
    pub three_bv: u32,
    pub last_hint: Option<HintMove>,
}

impl Default for Minesweeper {
    fn default() -> Self {
        Self::new(Difficulty::Beginner)
    }
}

impl Minesweeper {
    pub fn new(difficulty: Difficulty) -> Self {
        let (width, height, mine_count) = difficulty.dims();
        Self {
            width,
            height,
            mine_count,
            difficulty,
            cells: vec![MineCell::default(); width * height],
            status: MineStatus::Ready,
            elapsed_secs: 0.0,
            three_bv: 0,
            last_hint: None,
        }
    }

    pub fn idx(&self, x: usize, y: usize) -> usize {
        y * self.width + x
    }

    pub fn neighbors(&self, x: usize, y: usize) -> Vec<(usize, usize)> {
        let mut out = Vec::with_capacity(8);
        for dy in -1i32..=1 {
            for dx in -1i32..=1 {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let nx = x as i32 + dx;
                let ny = y as i32 + dy;
                if nx >= 0 && ny >= 0 && (nx as usize) < self.width && (ny as usize) < self.height {
                    out.push((nx as usize, ny as usize));
                }
            }
        }
        out
    }

    pub fn remaining_mines(&self) -> i32 {
        let flags = self.cells.iter().filter(|c| c.flagged).count() as i32;
        self.mine_count as i32 - flags
    }

    pub fn tick(&mut self, dt: f32) {
        if self.status == MineStatus::Playing {
            self.elapsed_secs += dt.clamp(0.0, 0.2);
        }
    }

    fn place_mines_safe(&mut self, safe_x: usize, safe_y: usize) {
        let total = self.width * self.height;
        let mut excluded: HashSet<usize> = HashSet::new();
        excluded.insert(self.idx(safe_x, safe_y));
        // Exclude full 3x3 zone when board has enough room for guaranteed zero-opening cascade!
        if total.saturating_sub(9) >= self.mine_count {
            for (nx, ny) in self.neighbors(safe_x, safe_y) {
                excluded.insert(self.idx(nx, ny));
            }
        }
        let mut candidates: Vec<usize> = (0..total).filter(|i| !excluded.contains(i)).collect();
        let mut rng = rand::thread_rng();
        candidates.shuffle(&mut rng);
        for &pos in candidates.iter().take(self.mine_count) {
            self.cells[pos].has_mine = true;
        }
        self.recompute_adjacents();
        self.three_bv = self.compute_3bv();
    }

    fn recompute_adjacents(&mut self) {
        for y in 0..self.height {
            for x in 0..self.width {
                let count = self
                    .neighbors(x, y)
                    .into_iter()
                    .filter(|&(nx, ny)| self.cells[self.idx(nx, ny)].has_mine)
                    .count() as u8;
                let i = self.idx(x, y);
                self.cells[i].adjacent = count;
            }
        }
    }

    /// Computes Bechtel's Board Benchmark Value (3BV): minimum clicks to clear without flags.
    fn compute_3bv(&self) -> u32 {
        let mut visited = vec![false; self.width * self.height];
        let mut clicks = 0u32;
        for y in 0..self.height {
            for x in 0..self.width {
                let i = self.idx(x, y);
                if !visited[i] && !self.cells[i].has_mine && self.cells[i].adjacent == 0 {
                    clicks += 1;
                    let mut q = VecDeque::new();
                    q.push_back((x, y));
                    visited[i] = true;
                    while let Some((cx, cy)) = q.pop_front() {
                        for (nx, ny) in self.neighbors(cx, cy) {
                            let ni = self.idx(nx, ny);
                            if !visited[ni] && !self.cells[ni].has_mine {
                                visited[ni] = true;
                                if self.cells[ni].adjacent == 0 {
                                    q.push_back((nx, ny));
                                }
                            }
                        }
                    }
                }
            }
        }
        for i in 0..self.cells.len() {
            if !self.cells[i].has_mine && !visited[i] {
                clicks += 1;
            }
        }
        clicks
    }

    pub fn reveal(&mut self, x: usize, y: usize) {
        if x >= self.width
            || y >= self.height
            || matches!(self.status, MineStatus::Won | MineStatus::Lost)
        {
            return;
        }
        self.last_hint = None;
        if self.status == MineStatus::Ready {
            self.place_mines_safe(x, y);
            self.status = MineStatus::Playing;
        }
        let start = self.idx(x, y);
        if self.cells[start].flagged || self.cells[start].revealed {
            return;
        }
        if self.cells[start].has_mine {
            self.cells[start].revealed = true;
            for c in &mut self.cells {
                if c.has_mine {
                    c.revealed = true;
                }
            }
            self.status = MineStatus::Lost;
            return;
        }

        // Iterative BFS flood-fill zero cascade
        let mut q = VecDeque::new();
        q.push_back((x, y));
        self.cells[start].revealed = true;
        while let Some((cx, cy)) = q.pop_front() {
            if self.cells[self.idx(cx, cy)].adjacent != 0 {
                continue;
            }
            for (nx, ny) in self.neighbors(cx, cy) {
                let ni = self.idx(nx, ny);
                if !self.cells[ni].revealed && !self.cells[ni].flagged && !self.cells[ni].has_mine {
                    self.cells[ni].revealed = true;
                    if self.cells[ni].adjacent == 0 {
                        q.push_back((nx, ny));
                    }
                }
            }
        }
        self.check_win();
    }

    pub fn toggle_flag(&mut self, x: usize, y: usize) {
        if x >= self.width
            || y >= self.height
            || matches!(self.status, MineStatus::Won | MineStatus::Lost)
        {
            return;
        }
        let i = self.idx(x, y);
        if !self.cells[i].revealed {
            self.cells[i].flagged = !self.cells[i].flagged;
            self.last_hint = None;
        }
    }

    /// Expert chording: clicking a revealed number whose adjacent flags equal its number
    /// opens all remaining unflagged neighbors in one action!
    pub fn chord(&mut self, x: usize, y: usize) {
        if x >= self.width || y >= self.height || self.status != MineStatus::Playing {
            return;
        }
        let i = self.idx(x, y);
        let cell = self.cells[i];
        if !cell.revealed || cell.adjacent == 0 {
            return;
        }
        let neigh = self.neighbors(x, y);
        let flags = neigh
            .iter()
            .filter(|&&(nx, ny)| self.cells[self.idx(nx, ny)].flagged)
            .count() as u8;
        if flags != cell.adjacent {
            return;
        }
        for (nx, ny) in neigh {
            let ni = self.idx(nx, ny);
            if !self.cells[ni].revealed && !self.cells[ni].flagged {
                self.reveal(nx, ny);
                if self.status == MineStatus::Lost {
                    break;
                }
            }
        }
    }

    fn check_win(&mut self) {
        let all_safe_open = self.cells.iter().all(|c| c.has_mine || c.revealed);
        if all_safe_open {
            for c in &mut self.cells {
                if c.has_mine {
                    c.flagged = true;
                }
            }
            self.status = MineStatus::Won;
        }
    }

    /// Deterministic constraint-deduction solver (single-cell + 1-1 / 1-2 subset rules)
    /// that never cheats by peeking at hidden mines — it uses pure Minesweeper logic!
    pub fn suggest_hint(&self) -> Option<HintMove> {
        if self.status != MineStatus::Playing {
            return None;
        }
        struct Constraint {
            hidden: HashSet<(usize, usize)>,
            rem: i32,
        }

        let mut frontier: Vec<Constraint> = Vec::new();
        for y in 0..self.height {
            for x in 0..self.width {
                let c = self.cells[self.idx(x, y)];
                if !c.revealed || c.adjacent == 0 {
                    continue;
                }
                let mut hidden = HashSet::new();
                let mut flagged = 0i32;
                for (nx, ny) in self.neighbors(x, y) {
                    let nc = self.cells[self.idx(nx, ny)];
                    if nc.flagged {
                        flagged += 1;
                    } else if !nc.revealed {
                        hidden.insert((nx, ny));
                    }
                }
                if hidden.is_empty() {
                    continue;
                }
                let rem = c.adjacent as i32 - flagged;
                // Phase 1: direct single-cell deductions
                if rem == 0 {
                    let &(hx, hy) = hidden.iter().next()?;
                    return Some(HintMove {
                        x: hx,
                        y: hy,
                        kind: HintKind::Safe,
                    });
                }
                if rem == hidden.len() as i32 {
                    let &(hx, hy) = hidden.iter().next()?;
                    return Some(HintMove {
                        x: hx,
                        y: hy,
                        kind: HintKind::Mine,
                    });
                }
                if rem > 0 {
                    frontier.push(Constraint { hidden, rem });
                }
            }
        }

        // Phase 2: classic 1-1 / 1-2 pairwise subset deduction
        for i in 0..frontier.len() {
            for j in 0..frontier.len() {
                if i == j {
                    continue;
                }
                let a = &frontier[i];
                let b = &frontier[j];
                if a.hidden.len() < b.hidden.len() && a.hidden.is_subset(&b.hidden) {
                    let diff: Vec<(usize, usize)> = b.hidden.difference(&a.hidden).copied().collect();
                    let rem_diff = b.rem - a.rem;
                    if rem_diff == 0 {
                        let (hx, hy) = diff[0];
                        return Some(HintMove {
                            x: hx,
                            y: hy,
                            kind: HintKind::Safe,
                        });
                    }
                    if rem_diff == diff.len() as i32 {
                        let (hx, hy) = diff[0];
                        return Some(HintMove {
                            x: hx,
                            y: hy,
                            kind: HintKind::Mine,
                        });
                    }
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minesweeper_first_click_is_always_safe_zero_and_chording_reveals_neighbors() {
        let mut g = Minesweeper::new(Difficulty::Beginner);
        g.reveal(4, 4);
        assert_eq!(g.status, MineStatus::Playing);
        let center = g.cells[4 * g.width + 4];
        assert!(!center.has_mine && center.revealed && center.adjacent == 0);
        assert!(g.cells.iter().filter(|c| c.revealed).count() >= 9);
        assert_eq!(g.cells.iter().filter(|c| c.has_mine).count(), 10);

        // Chording on a deterministic 3x3 board with 1 mine at (0,0)
        let mut c = Minesweeper::new(Difficulty::Custom {
            width: 3,
            height: 3,
            mines: 1,
        });
        c.status = MineStatus::Playing;
        c.cells[0].has_mine = true;
        c.cells[1].adjacent = 1;
        c.cells[3].adjacent = 1;
        c.cells[4].adjacent = 1;
        c.cells[1].revealed = true;
        c.cells[0].flagged = true;
        c.chord(1, 0);
        assert!(c.cells[4].revealed, "chording must reveal safe neighbor (1,1)");
    }

    #[test]
    fn minesweeper_hint_solver_finds_deterministic_safe_cell_and_mine() {
        // 1-2 subset pattern along a row:
        // Row 0 (hidden): (0,0), (1,0), (2,0)
        // Row 1 (revealed): (0,1)=1, (1,1)=2 -> hidden(0,1)={(0,0),(1,0)} is subset of hidden(1,1)={(0,0),(1,0),(2,0)}
        // Difference = {(2,0)}, rem diff = 2 - 1 = 1 -> (2,0) MUST be a mine!
        let mut g = Minesweeper::new(Difficulty::Custom {
            width: 3,
            height: 2,
            mines: 2,
        });
        g.status = MineStatus::Playing;
        g.cells[3].revealed = true;
        g.cells[3].adjacent = 1;
        g.cells[4].revealed = true;
        g.cells[4].adjacent = 2;
        g.cells[5].revealed = true;
        g.cells[5].adjacent = 1;

        let hint = g.suggest_hint().expect("must deduce deterministic mine at (2,0)");
        assert_eq!(
            hint,
            HintMove {
                x: 2,
                y: 0,
                kind: HintKind::Mine
            }
        );
    }
}
