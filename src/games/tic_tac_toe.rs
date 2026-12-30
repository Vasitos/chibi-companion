//! Interactive 3-en-raya (Tic-Tac-Toe) against your Chibi with Casual, Normal & Unbeatable (minimax) AI.

use rand::seq::SliceRandom;
use rand::Rng;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Difficulty {
    Casual,
    #[default]
    Normal,
    Unbeatable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Cell {
    #[default]
    Empty,
    Player,
    Chibi,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Outcome {
    #[default]
    InProgress,
    PlayerWin([usize; 3]),
    ChibiWin([usize; 3]),
    Draw,
}

pub const WIN_LINES: [[usize; 3]; 8] = [
    [0, 1, 2],
    [3, 4, 5],
    [6, 7, 8],
    [0, 3, 6],
    [1, 4, 7],
    [2, 5, 8],
    [0, 4, 8],
    [2, 4, 6],
];

#[derive(Debug, Clone)]
pub struct TicTacToe {
    pub board: [Cell; 9],
    pub difficulty: Difficulty,
    pub outcome: Outcome,
    pub player_wins: u32,
    pub chibi_wins: u32,
    pub draws: u32,
    pub last_move: Option<usize>,
}

impl Default for TicTacToe {
    fn default() -> Self {
        Self::new(Difficulty::Normal)
    }
}

impl TicTacToe {
    pub fn new(difficulty: Difficulty) -> Self {
        Self {
            board: [Cell::Empty; 9],
            difficulty,
            outcome: Outcome::InProgress,
            player_wins: 0,
            chibi_wins: 0,
            draws: 0,
            last_move: None,
        }
    }

    pub fn reset_round(&mut self) {
        self.board = [Cell::Empty; 9];
        self.outcome = Outcome::InProgress;
        self.last_move = None;
    }

    pub fn play_player(&mut self, idx: usize) -> bool {
        if idx >= 9 || self.outcome != Outcome::InProgress || self.board[idx] != Cell::Empty {
            return false;
        }
        self.board[idx] = Cell::Player;
        self.last_move = Some(idx);
        if self.finish_if_ended() {
            return true;
        }
        if let Some(ai_idx) = self.pick_chibi_move() {
            self.board[ai_idx] = Cell::Chibi;
            self.last_move = Some(ai_idx);
            self.finish_if_ended();
        }
        true
    }

    fn finish_if_ended(&mut self) -> bool {
        let next = evaluate_board(&self.board);
        if next != Outcome::InProgress {
            self.outcome = next;
            match next {
                Outcome::PlayerWin(_) => self.player_wins += 1,
                Outcome::ChibiWin(_) => self.chibi_wins += 1,
                Outcome::Draw => self.draws += 1,
                Outcome::InProgress => {}
            }
            return true;
        }
        false
    }

    fn pick_chibi_move(&self) -> Option<usize> {
        let empty: Vec<usize> = (0..9).filter(|&i| self.board[i] == Cell::Empty).collect();
        if empty.is_empty() {
            return None;
        }
        let mut rng = rand::thread_rng();
        match self.difficulty {
            Difficulty::Casual => {
                if rng.gen::<f32>() < 0.35 {
                    self.tactical_move().or_else(|| empty.choose(&mut rng).copied())
                } else {
                    empty.choose(&mut rng).copied()
                }
            }
            Difficulty::Normal => {
                if rng.gen::<f32>() < 0.80 {
                    self.tactical_move()
                        .or_else(|| self.best_chibi_move())
                        .or_else(|| empty.choose(&mut rng).copied())
                } else {
                    empty.choose(&mut rng).copied()
                }
            }
            Difficulty::Unbeatable => self.best_chibi_move(),
        }
    }

    fn tactical_move(&self) -> Option<usize> {
        // 1. Immediate win
        for &target in &[Cell::Chibi, Cell::Player] {
            for line in WIN_LINES {
                let marks = [self.board[line[0]], self.board[line[1]], self.board[line[2]]];
                let count = marks.iter().filter(|&&c| c == target).count();
                let empties = marks.iter().filter(|&&c| c == Cell::Empty).count();
                if count == 2 && empties == 1 {
                    for &pos in &line {
                        if self.board[pos] == Cell::Empty {
                            return Some(pos);
                        }
                    }
                }
            }
        }
        None
    }

    /// Optimal minimax move for `Cell::Chibi`.
    pub fn best_chibi_move(&self) -> Option<usize> {
        let mut board = self.board;
        let mut best_score = i32::MIN;
        let mut best_idx = None;
        for i in 0..9 {
            if board[i] == Cell::Empty {
                board[i] = Cell::Chibi;
                let score = minimax(&mut board, false, 0);
                board[i] = Cell::Empty;
                if score > best_score {
                    best_score = score;
                    best_idx = Some(i);
                }
            }
        }
        best_idx
    }
}

pub fn evaluate_board(board: &[Cell; 9]) -> Outcome {
    for line in WIN_LINES {
        let a = board[line[0]];
        if a != Cell::Empty && a == board[line[1]] && a == board[line[2]] {
            return match a {
                Cell::Player => Outcome::PlayerWin(line),
                Cell::Chibi => Outcome::ChibiWin(line),
                Cell::Empty => Outcome::InProgress,
            };
        }
    }
    if board.iter().all(|&c| c != Cell::Empty) {
        Outcome::Draw
    } else {
        Outcome::InProgress
    }
}

fn minimax(board: &mut [Cell; 9], chibi_turn: bool, depth: i32) -> i32 {
    match evaluate_board(board) {
        Outcome::ChibiWin(_) => return 10 - depth,
        Outcome::PlayerWin(_) => return depth - 10,
        Outcome::Draw => return 0,
        Outcome::InProgress => {}
    }
    if chibi_turn {
        let mut best = i32::MIN;
        for i in 0..9 {
            if board[i] == Cell::Empty {
                board[i] = Cell::Chibi;
                best = best.max(minimax(board, false, depth + 1));
                board[i] = Cell::Empty;
            }
        }
        best
    } else {
        let mut best = i32::MAX;
        for i in 0..9 {
            if board[i] == Cell::Empty {
                board[i] = Cell::Player;
                best = best.min(minimax(board, true, depth + 1));
                board[i] = Cell::Empty;
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unbeatable_ai_blocks_immediate_winning_threats_and_takes_wins() {
        let mut g = TicTacToe::new(Difficulty::Unbeatable);
        // Player threatens top row (0, 1 -> 2)
        g.board[0] = Cell::Player;
        g.board[1] = Cell::Player;
        g.board[4] = Cell::Chibi;
        assert_eq!(g.best_chibi_move(), Some(2));

        // Chibi has winning move at 5 (3, 4 = Chibi)
        let mut g2 = TicTacToe::new(Difficulty::Unbeatable);
        g2.board[0] = Cell::Player;
        g2.board[1] = Cell::Player;
        g2.board[3] = Cell::Chibi;
        g2.board[4] = Cell::Chibi;
        assert_eq!(g2.best_chibi_move(), Some(5));
    }

    #[test]
    fn player_move_updates_board_and_triggers_chibi_reply_until_outcome() {
        let mut g = TicTacToe::new(Difficulty::Unbeatable);
        assert!(g.play_player(4));
        assert_eq!(g.board[4], Cell::Player);
        assert_eq!(g.board.iter().filter(|&&c| c == Cell::Chibi).count(), 1);
        assert!(!g.play_player(4), "cannot play on occupied square");
    }
}
