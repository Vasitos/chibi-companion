//! Pure-Rust Chess engine + safe read-only Chess.com Public API integration
//! (Daily Games turn alerts via `/pub/player/{user}/games/to-move`, Daily Puzzle & Stats).

use serde::Deserialize;
use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::http_client;
use crate::i18n::{tr, trf};

const CHESS_COM_USER_AGENT: &str = "ChibiCompanion/3.24 (https://github.com/Vasitos/chibi-companion)";
const START_FEN: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Color {
    White,
    Black,
}

impl Color {
    pub fn opposite(self) -> Self {
        match self {
            Color::White => Color::Black,
            Color::Black => Color::White,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PieceKind {
    Pawn,
    Knight,
    Bishop,
    Rook,
    Queen,
    King,
}

impl PieceKind {
    pub fn value(self) -> i32 {
        match self {
            PieceKind::Pawn => 100,
            PieceKind::Knight => 320,
            PieceKind::Bishop => 330,
            PieceKind::Rook => 500,
            PieceKind::Queen => 900,
            PieceKind::King => 20_000,
        }
    }

    pub fn glyph(self, color: Color) -> &'static str {
        match (color, self) {
            (Color::White, PieceKind::King) => "♔",
            (Color::White, PieceKind::Queen) => "♕",
            (Color::White, PieceKind::Rook) => "♖",
            (Color::White, PieceKind::Bishop) => "♗",
            (Color::White, PieceKind::Knight) => "♘",
            (Color::White, PieceKind::Pawn) => "♙",
            (Color::Black, PieceKind::King) => "♚",
            (Color::Black, PieceKind::Queen) => "♛",
            (Color::Black, PieceKind::Rook) => "♜",
            (Color::Black, PieceKind::Bishop) => "♝",
            (Color::Black, PieceKind::Knight) => "♞",
            (Color::Black, PieceKind::Pawn) => "♟",
        }
    }

    pub fn ascii(self, color: Color) -> &'static str {
        match (color, self) {
            (Color::White, PieceKind::King) => "K",
            (Color::White, PieceKind::Queen) => "Q",
            (Color::White, PieceKind::Rook) => "R",
            (Color::White, PieceKind::Bishop) => "B",
            (Color::White, PieceKind::Knight) => "N",
            (Color::White, PieceKind::Pawn) => "P",
            (Color::Black, PieceKind::King) => "k",
            (Color::Black, PieceKind::Queen) => "q",
            (Color::Black, PieceKind::Rook) => "r",
            (Color::Black, PieceKind::Bishop) => "b",
            (Color::Black, PieceKind::Knight) => "n",
            (Color::Black, PieceKind::Pawn) => "p",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Piece {
    pub color: Color,
    pub kind: PieceKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChessMove {
    pub from: usize,
    pub to: usize,
    pub promotion: Option<PieceKind>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChessStatus {
    Playing,
    Check,
    Checkmate(Color),
    Stalemate,
}

#[derive(Debug, Clone)]
pub struct ChessGame {
    pub board: [Option<Piece>; 64],
    pub turn: Color,
    pub castling: [bool; 4], // [WK, WQ, BK, BQ]
    pub en_passant: Option<usize>,
    pub status: ChessStatus,
    pub history: Vec<String>,
    pub last_move: Option<(usize, usize)>,
}

impl Default for ChessGame {
    fn default() -> Self {
        Self::new()
    }
}

fn sq_name(sq: usize) -> String {
    let file = (b'a' + (sq % 8) as u8) as char;
    let rank = (b'8' - (sq / 8) as u8) as char;
    format!("{file}{rank}")
}

fn parse_sq(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    if b.len() != 2 || !(b'a'..=b'h').contains(&b[0]) || !(b'1'..=b'8').contains(&b[1]) {
        return None;
    }
    let file = (b[0] - b'a') as usize;
    let rank = (b[1] - b'1') as usize;
    Some((7 - rank) * 8 + file)
}

impl ChessGame {
    pub fn new() -> Self {
        Self::from_fen(START_FEN).expect("valid start FEN")
    }

    pub fn from_fen(fen: &str) -> Option<Self> {
        let parts: Vec<&str> = fen.split_whitespace().collect();
        if parts.len() < 4 {
            return None;
        }
        let mut board = [None; 64];
        let mut sq = 0usize;
        for ch in parts[0].chars() {
            if ch == '/' {
                continue;
            }
            if let Some(d) = ch.to_digit(10) {
                sq += d as usize;
                continue;
            }
            if sq >= 64 {
                return None;
            }
            let color = if ch.is_ascii_uppercase() {
                Color::White
            } else {
                Color::Black
            };
            let kind = match ch.to_ascii_lowercase() {
                'p' => PieceKind::Pawn,
                'n' => PieceKind::Knight,
                'b' => PieceKind::Bishop,
                'r' => PieceKind::Rook,
                'q' => PieceKind::Queen,
                'k' => PieceKind::King,
                _ => return None,
            };
            board[sq] = Some(Piece { color, kind });
            sq += 1;
        }
        if sq != 64 {
            return None;
        }
        let turn = match parts[1] {
            "w" => Color::White,
            "b" => Color::Black,
            _ => return None,
        };
        let c = parts[2];
        let castling = [
            c.contains('K'),
            c.contains('Q'),
            c.contains('k'),
            c.contains('q'),
        ];
        let en_passant = if parts[3] == "-" {
            None
        } else {
            parse_sq(parts[3])
        };
        let mut g = Self {
            board,
            turn,
            castling,
            en_passant,
            status: ChessStatus::Playing,
            history: Vec::new(),
            last_move: None,
        };
        g.refresh_status();
        Some(g)
    }

    pub fn is_in_check(&self, color: Color) -> bool {
        let Some(king_sq) = self
            .board
            .iter()
            .position(|p| matches!(p, Some(Piece { color: c, kind: PieceKind::King }) if *c == color))
        else {
            return false;
        };
        self.is_square_attacked(king_sq, color.opposite())
    }

    fn is_square_attacked(&self, target: usize, by: Color) -> bool {
        let tr = (target / 8) as i32;
        let tc = (target % 8) as i32;

        // Pawn attacks
        let pawn_row = if by == Color::White { tr + 1 } else { tr - 1 };
        if (0..8).contains(&pawn_row) {
            for dc in [-1, 1] {
                let pc = tc + dc;
                if (0..8).contains(&pc) {
                    let sq = (pawn_row * 8 + pc) as usize;
                    if matches!(self.board[sq], Some(Piece { color, kind: PieceKind::Pawn }) if color == by)
                    {
                        return true;
                    }
                }
            }
        }

        // Knight attacks
        for (dr, dc) in [
            (-2, -1), (-2, 1), (-1, -2), (-1, 2),
            (1, -2), (1, 2), (2, -1), (2, 1),
        ] {
            let r = tr + dr;
            let c = tc + dc;
            if (0..8).contains(&r) && (0..8).contains(&c) {
                if matches!(self.board[(r * 8 + c) as usize], Some(Piece { color, kind: PieceKind::Knight }) if color == by)
                {
                    return true;
                }
            }
        }

        // King attacks
        for dr in -1..=1 {
            for dc in -1..=1 {
                if dr == 0 && dc == 0 {
                    continue;
                }
                let r = tr + dr;
                let c = tc + dc;
                if (0..8).contains(&r) && (0..8).contains(&c) {
                    if matches!(self.board[(r * 8 + c) as usize], Some(Piece { color, kind: PieceKind::King }) if color == by)
                    {
                        return true;
                    }
                }
            }
        }

        // Orthogonal rays (Rook / Queen)
        for (dr, dc) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
            let mut r = tr + dr;
            let mut c = tc + dc;
            while (0..8).contains(&r) && (0..8).contains(&c) {
                if let Some(p) = self.board[(r * 8 + c) as usize] {
                    if p.color == by && matches!(p.kind, PieceKind::Rook | PieceKind::Queen) {
                        return true;
                    }
                    break;
                }
                r += dr;
                c += dc;
            }
        }

        // Diagonal rays (Bishop / Queen)
        for (dr, dc) in [(-1, -1), (-1, 1), (1, -1), (1, 1)] {
            let mut r = tr + dr;
            let mut c = tc + dc;
            while (0..8).contains(&r) && (0..8).contains(&c) {
                if let Some(p) = self.board[(r * 8 + c) as usize] {
                    if p.color == by && matches!(p.kind, PieceKind::Bishop | PieceKind::Queen) {
                        return true;
                    }
                    break;
                }
                r += dr;
                c += dc;
            }
        }
        false
    }

    fn pseudo_moves_from(&self, sq: usize) -> Vec<ChessMove> {
        let mut out = Vec::new();
        let Some(piece) = self.board[sq] else {
            return out;
        };
        if piece.color != self.turn {
            return out;
        }
        let r = (sq / 8) as i32;
        let c = (sq % 8) as i32;
        let opp = piece.color.opposite();

        match piece.kind {
            PieceKind::Pawn => {
                let dir = if piece.color == Color::White { -1 } else { 1 };
                let start_rank = if piece.color == Color::White { 6 } else { 1 };
                let promo_rank = if piece.color == Color::White { 0 } else { 7 };

                let r1 = r + dir;
                if (0..8).contains(&r1) {
                    let s1 = (r1 * 8 + c) as usize;
                    if self.board[s1].is_none() {
                        if r1 == promo_rank {
                            for pk in [PieceKind::Queen, PieceKind::Rook, PieceKind::Bishop, PieceKind::Knight] {
                                out.push(ChessMove { from: sq, to: s1, promotion: Some(pk) });
                            }
                        } else {
                            out.push(ChessMove { from: sq, to: s1, promotion: None });
                            if r == start_rank {
                                let s2 = ((r + dir * 2) * 8 + c) as usize;
                                if self.board[s2].is_none() {
                                    out.push(ChessMove { from: sq, to: s2, promotion: None });
                                }
                            }
                        }
                    }
                    for dc in [-1, 1] {
                        let nc = c + dc;
                        if !(0..8).contains(&nc) {
                            continue;
                        }
                        let cap_sq = (r1 * 8 + nc) as usize;
                        let is_enemy = self.board[cap_sq].is_some_and(|p| p.color == opp);
                        let is_ep = self.en_passant == Some(cap_sq);
                        if is_enemy || is_ep {
                            if r1 == promo_rank {
                                for pk in [PieceKind::Queen, PieceKind::Rook, PieceKind::Bishop, PieceKind::Knight] {
                                    out.push(ChessMove { from: sq, to: cap_sq, promotion: Some(pk) });
                                }
                            } else {
                                out.push(ChessMove { from: sq, to: cap_sq, promotion: None });
                            }
                        }
                    }
                }
            }
            PieceKind::Knight => {
                for (dr, dc) in [
                    (-2, -1), (-2, 1), (-1, -2), (-1, 2),
                    (1, -2), (1, 2), (2, -1), (2, 1),
                ] {
                    let (nr, nc) = (r + dr, c + dc);
                    if (0..8).contains(&nr) && (0..8).contains(&nc) {
                        let to = (nr * 8 + nc) as usize;
                        if self.board[to].is_none_or(|p| p.color == opp) {
                            out.push(ChessMove { from: sq, to, promotion: None });
                        }
                    }
                }
            }
            PieceKind::Bishop | PieceKind::Rook | PieceKind::Queen => {
                let dirs: &[(i32, i32)] = match piece.kind {
                    PieceKind::Bishop => &[(-1, -1), (-1, 1), (1, -1), (1, 1)],
                    PieceKind::Rook => &[(-1, 0), (1, 0), (0, -1), (0, 1)],
                    _ => &[
                        (-1, -1), (-1, 1), (1, -1), (1, 1),
                        (-1, 0), (1, 0), (0, -1), (0, 1),
                    ],
                };
                for &(dr, dc) in dirs {
                    let (mut nr, mut nc) = (r + dr, c + dc);
                    while (0..8).contains(&nr) && (0..8).contains(&nc) {
                        let to = (nr * 8 + nc) as usize;
                        match self.board[to] {
                            None => out.push(ChessMove { from: sq, to, promotion: None }),
                            Some(p) => {
                                if p.color == opp {
                                    out.push(ChessMove { from: sq, to, promotion: None });
                                }
                                break;
                            }
                        }
                        nr += dr;
                        nc += dc;
                    }
                }
            }
            PieceKind::King => {
                for dr in -1..=1 {
                    for dc in -1..=1 {
                        if dr == 0 && dc == 0 {
                            continue;
                        }
                        let (nr, nc) = (r + dr, c + dc);
                        if (0..8).contains(&nr) && (0..8).contains(&nc) {
                            let to = (nr * 8 + nc) as usize;
                            if self.board[to].is_none_or(|p| p.color == opp) {
                                out.push(ChessMove { from: sq, to, promotion: None });
                            }
                        }
                    }
                }
                // Castling
                if !self.is_square_attacked(sq, opp) {
                    if piece.color == Color::White && sq == 60 {
                        if self.castling[0]
                            && self.board[61].is_none()
                            && self.board[62].is_none()
                            && !self.is_square_attacked(61, opp)
                            && !self.is_square_attacked(62, opp)
                        {
                            out.push(ChessMove { from: 60, to: 62, promotion: None });
                        }
                        if self.castling[1]
                            && self.board[59].is_none()
                            && self.board[58].is_none()
                            && self.board[57].is_none()
                            && !self.is_square_attacked(59, opp)
                            && !self.is_square_attacked(58, opp)
                        {
                            out.push(ChessMove { from: 60, to: 58, promotion: None });
                        }
                    } else if piece.color == Color::Black && sq == 4 {
                        if self.castling[2]
                            && self.board[5].is_none()
                            && self.board[6].is_none()
                            && !self.is_square_attacked(5, opp)
                            && !self.is_square_attacked(6, opp)
                        {
                            out.push(ChessMove { from: 4, to: 6, promotion: None });
                        }
                        if self.castling[3]
                            && self.board[3].is_none()
                            && self.board[2].is_none()
                            && self.board[1].is_none()
                            && !self.is_square_attacked(3, opp)
                            && !self.is_square_attacked(2, opp)
                        {
                            out.push(ChessMove { from: 4, to: 2, promotion: None });
                        }
                    }
                }
            }
        }
        out
    }

    fn apply_unchecked(&self, mv: ChessMove) -> Self {
        let mut next = self.clone();
        let Some(mut piece) = next.board[mv.from].take() else {
            return next;
        };
        let ep_sq = next.en_passant;
        next.en_passant = None;

        // En passant capture removes captured pawn
        if piece.kind == PieceKind::Pawn && Some(mv.to) == ep_sq {
            let cap_sq = if piece.color == Color::White {
                mv.to + 8
            } else {
                mv.to - 8
            };
            next.board[cap_sq] = None;
        }
        // Double pawn push sets en passant square
        if piece.kind == PieceKind::Pawn && mv.from.abs_diff(mv.to) == 16 {
            next.en_passant = Some((mv.from + mv.to) / 2);
        }
        // Castling moves the rook too
        if piece.kind == PieceKind::King {
            match (mv.from, mv.to) {
                (60, 62) => {
                    next.board[61] = next.board[63].take();
                }
                (60, 58) => {
                    next.board[59] = next.board[56].take();
                }
                (4, 6) => {
                    next.board[5] = next.board[7].take();
                }
                (4, 2) => {
                    next.board[3] = next.board[0].take();
                }
                _ => {}
            }
        }
        // Promotion
        if let Some(promo) = mv.promotion {
            piece.kind = promo;
        }
        next.board[mv.to] = Some(piece);

        // Update castling rights
        if mv.from == 60 || mv.to == 60 {
            next.castling[0] = false;
            next.castling[1] = false;
        }
        if mv.from == 4 || mv.to == 4 {
            next.castling[2] = false;
            next.castling[3] = false;
        }
        if mv.from == 63 || mv.to == 63 {
            next.castling[0] = false;
        }
        if mv.from == 56 || mv.to == 56 {
            next.castling[1] = false;
        }
        if mv.from == 7 || mv.to == 7 {
            next.castling[2] = false;
        }
        if mv.from == 0 || mv.to == 0 {
            next.castling[3] = false;
        }

        next.turn = self.turn.opposite();
        next.last_move = Some((mv.from, mv.to));
        next
    }

    pub fn legal_moves_from(&self, sq: usize) -> Vec<ChessMove> {
        let mover = self.turn;
        self.pseudo_moves_from(sq)
            .into_iter()
            .filter(|&mv| !self.apply_unchecked(mv).is_in_check(mover))
            .collect()
    }

    pub fn all_legal_moves(&self) -> Vec<ChessMove> {
        let mut all = Vec::with_capacity(32);
        for sq in 0..64 {
            if self.board[sq].is_some_and(|p| p.color == self.turn) {
                all.extend(self.legal_moves_from(sq));
            }
        }
        all
    }

    fn refresh_status(&mut self) {
        let in_check = self.is_in_check(self.turn);
        let has_moves = !self.all_legal_moves().is_empty();
        self.status = match (in_check, has_moves) {
            (true, false) => ChessStatus::Checkmate(self.turn.opposite()),
            (false, false) => ChessStatus::Stalemate,
            (true, true) => ChessStatus::Check,
            (false, true) => ChessStatus::Playing,
        };
    }

    pub fn make_move(&mut self, mv: ChessMove) -> bool {
        let legal = self.legal_moves_from(mv.from);
        let chosen = legal.into_iter().find(|m| {
            m.to == mv.to
                && (m.promotion == mv.promotion
                    || (mv.promotion.is_none() && m.promotion == Some(PieceKind::Queen)))
        });
        let Some(valid_mv) = chosen else {
            return false;
        };
        let label = format!("{}{}", sq_name(valid_mv.from), sq_name(valid_mv.to));
        let mut next = self.apply_unchecked(valid_mv);
        next.history.push(label);
        next.refresh_status();
        *self = next;
        true
    }

    fn evaluate(&self) -> i32 {
        match self.status {
            ChessStatus::Checkmate(Color::White) => return 100_000,
            ChessStatus::Checkmate(Color::Black) => return -100_000,
            ChessStatus::Stalemate => return 0,
            _ => {}
        }
        let mut score = 0i32;
        for (sq, cell) in self.board.iter().enumerate() {
            let Some(p) = cell else { continue };
            let r = (sq / 8) as i32;
            let c = (sq % 8) as i32;
            let center_bonus = (3 - (r - 3).abs().min((r - 4).abs())
                + 3 - (c - 3).abs().min((c - 4).abs()))
                * match p.kind {
                    PieceKind::Pawn => 4,
                    PieceKind::Knight | PieceKind::Bishop => 7,
                    PieceKind::Queen => 3,
                    _ => 0,
                };
            let val = p.kind.value() + center_bonus;
            if p.color == Color::White {
                score += val;
            } else {
                score -= val;
            }
        }
        score
    }

    fn alphabeta(&self, depth: u8, mut alpha: i32, mut beta: i32, maximizing: bool) -> i32 {
        if depth == 0 || matches!(self.status, ChessStatus::Checkmate(_) | ChessStatus::Stalemate) {
            return self.evaluate();
        }
        let mut moves = self.all_legal_moves();
        // Move ordering: captures first for much faster alpha-beta pruning
        moves.sort_by_key(|m| if self.board[m.to].is_some() { 0 } else { 1 });
        if maximizing {
            let mut best = i32::MIN + 1;
            for mv in moves {
                let mut child = self.apply_unchecked(mv);
                if depth == 1 {
                    child.refresh_status();
                }
                let v = child.alphabeta(depth - 1, alpha, beta, false);
                best = best.max(v);
                alpha = alpha.max(best);
                if beta <= alpha {
                    break;
                }
            }
            best
        } else {
            let mut best = i32::MAX - 1;
            for mv in moves {
                let mut child = self.apply_unchecked(mv);
                if depth == 1 {
                    child.refresh_status();
                }
                let v = child.alphabeta(depth - 1, alpha, beta, true);
                best = best.min(v);
                beta = beta.min(best);
                if beta <= alpha {
                    break;
                }
            }
            best
        }
    }

    /// Computes a strong tactical reply using alpha-beta search (depth 2..=3 is instant in Rust).
    pub fn best_ai_move(&self, depth: u8) -> Option<ChessMove> {
        let moves = self.all_legal_moves();
        if moves.is_empty() {
            return None;
        }
        let maximizing = self.turn == Color::White;
        let search_depth = depth.clamp(1, 3);
        let mut best_mv = moves[0];
        let mut best_score = if maximizing { i32::MIN + 1 } else { i32::MAX - 1 };

        for mv in moves {
            let mut child = self.apply_unchecked(mv);
            child.refresh_status();
            let v = child.alphabeta(search_depth - 1, i32::MIN + 1, i32::MAX - 1, !maximizing);
            if (maximizing && v > best_score) || (!maximizing && v < best_score) {
                best_score = v;
                best_mv = mv;
            }
        }
        Some(best_mv)
    }
}

// -----------------------------------------------------------------------------
// Safe Read-Only Chess.com Public API (`https://api.chess.com/pub/...`)
// -----------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DailyTurnGame {
    pub url: String,
    pub opponent: String,
    pub last_activity: u64,
    pub move_by: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DailyPuzzle {
    pub title: String,
    pub url: String,
    pub fen: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlayerStats {
    pub daily: Option<u32>,
    pub rapid: Option<u32>,
    pub blitz: Option<u32>,
    pub bullet: Option<u32>,
}

pub fn sanitize_chess_username(raw: &str) -> Option<String> {
    let clean: String = raw
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(32)
        .collect();
    if clean.len() < 2 {
        None
    } else {
        Some(clean)
    }
}

fn player_from_profile_url(url: &str) -> String {
    url.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("rival")
        .to_string()
}

pub fn parse_to_move_json(json: &str, username: &str) -> Result<Vec<DailyTurnGame>, String> {
    let val: serde_json::Value =
        serde_json::from_str(json).map_err(|e| trf("Respuesta de Chess.com no válida: {0}", &[&e]))?;
    let games = val
        .get("games")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let me = username.trim().to_ascii_lowercase();
    let mut out = Vec::new();
    for g in games {
        let Some(url) = g.get("url").and_then(|v| v.as_str()) else {
            continue;
        };
        let white = g
            .get("white")
            .and_then(|v| v.as_str())
            .map(player_from_profile_url)
            .unwrap_or_default();
        let black = g
            .get("black")
            .and_then(|v| v.as_str())
            .map(player_from_profile_url)
            .unwrap_or_default();
        let opponent = if white.to_ascii_lowercase() == me {
            black
        } else {
            white
        };
        out.push(DailyTurnGame {
            url: url.to_string(),
            opponent: if opponent.is_empty() {
                "Chess.com".to_string()
            } else {
                opponent
            },
            last_activity: g.get("last_activity").and_then(|v| v.as_u64()).unwrap_or(0),
            move_by: g.get("move_by").and_then(|v| v.as_u64()).unwrap_or(0),
        });
    }
    Ok(out)
}

pub fn parse_daily_puzzle_json(json: &str) -> Result<DailyPuzzle, String> {
    serde_json::from_str::<DailyPuzzle>(json)
        .map_err(|e| trf("No se pudo leer el reto diario de Chess.com: {0}", &[&e]))
}

pub fn parse_player_stats_json(json: &str) -> Result<PlayerStats, String> {
    let val: serde_json::Value =
        serde_json::from_str(json).map_err(|e| trf("Respuesta de Chess.com no válida: {0}", &[&e]))?;
    let rating = |key: &str| {
        val.get(key)
            .and_then(|m| m.get("last"))
            .and_then(|l| l.get("rating"))
            .and_then(|r| r.as_u64())
            .map(|r| r as u32)
    };
    Ok(PlayerStats {
        daily: rating("chess_daily"),
        rapid: rating("chess_rapid"),
        blitz: rating("chess_blitz"),
        bullet: rating("chess_bullet"),
    })
}

pub fn fetch_daily_turn_games(username: &str) -> Result<Vec<DailyTurnGame>, String> {
    let user = sanitize_chess_username(username)
        .ok_or_else(|| tr("Ingresa tu usuario público de Chess.com").to_string())?;
    let url = format!("https://api.chess.com/pub/player/{user}/games/to-move");
    let raw = http_client::get_text(&url, CHESS_COM_USER_AGENT, 256 * 1024, 10_000)
        .ok_or_else(|| tr("No se pudo consultar Chess.com (revisa el usuario o tu red)").to_string())?;
    parse_to_move_json(&raw, &user)
}

pub fn fetch_daily_puzzle() -> Result<DailyPuzzle, String> {
    let raw = http_client::get_text(
        "https://api.chess.com/pub/puzzle",
        CHESS_COM_USER_AGENT,
        64 * 1024,
        10_000,
    )
    .ok_or_else(|| tr("No se pudo descargar el puzzle diario de Chess.com").to_string())?;
    parse_daily_puzzle_json(&raw)
}

pub fn fetch_player_stats(username: &str) -> Result<PlayerStats, String> {
    let user = sanitize_chess_username(username)
        .ok_or_else(|| tr("Ingresa tu usuario público de Chess.com").to_string())?;
    let url = format!("https://api.chess.com/pub/player/{user}/stats");
    let raw = http_client::get_text(&url, CHESS_COM_USER_AGENT, 128 * 1024, 10_000)
        .ok_or_else(|| tr("No se pudo consultar Chess.com (revisa el usuario o tu red)").to_string())?;
    parse_player_stats_json(&raw)
}

/// Gentle background poller (every 3 minutes) that notifies your chibi when it is your turn
/// in a long-duration Chess.com Daily game. Spawns ZERO threads when disabled or uninstalled.
pub struct ChessTurnMonitor {
    username: String,
    enabled: bool,
    alerts: Arc<Mutex<VecDeque<DailyTurnGame>>>,
    wake: Arc<(Mutex<bool>, Condvar)>,
    handle: Option<JoinHandle<()>>,
}

impl Default for ChessTurnMonitor {
    fn default() -> Self {
        Self::new()
    }
}

impl ChessTurnMonitor {
    pub fn new() -> Self {
        Self {
            username: String::new(),
            enabled: false,
            alerts: Arc::new(Mutex::new(VecDeque::new())),
            wake: Arc::new((Mutex::new(false), Condvar::new())),
            handle: None,
        }
    }

    pub fn reconfigure(&mut self, enabled: bool, raw_username: &str) {
        let user = sanitize_chess_username(raw_username).unwrap_or_default();
        let effective = enabled && !user.is_empty();
        if effective == self.enabled && user == self.username {
            return;
        }
        self.stop();
        self.enabled = effective;
        self.username = user.clone();
        if !effective {
            return;
        }
        let alerts = Arc::clone(&self.alerts);
        let wake = Arc::new((Mutex::new(false), Condvar::new()));
        self.wake = Arc::clone(&wake);
        self.handle = thread::Builder::new()
            .name("chess-turn-poller".to_string())
            .spawn(move || {
                let mut seen: HashSet<(String, u64)> = HashSet::new();
                loop {
                    if let Ok(games) = fetch_daily_turn_games(&user) {
                        for g in games {
                            let sig = (g.url.clone(), g.last_activity);
                            if seen.insert(sig) {
                                if let Ok(mut q) = alerts.lock() {
                                    if q.len() < 8 {
                                        q.push_back(g);
                                    }
                                }
                            }
                        }
                    }
                    let (lock, cvar) = &*wake;
                    let Ok(guard) = lock.lock() else {
                        break;
                    };
                    let Ok((stopped, _)) =
                        cvar.wait_timeout_while(guard, Duration::from_secs(180), |s| !*s)
                    else {
                        break;
                    };
                    if *stopped {
                        break;
                    }
                }
            })
            .ok();
    }

    pub fn pop_alert(&self) -> Option<DailyTurnGame> {
        self.alerts.lock().ok()?.pop_front()
    }

    pub fn stop(&mut self) {
        let (lock, cvar) = &*self.wake;
        if let Ok(mut s) = lock.lock() {
            *s = true;
        }
        cvar.notify_all();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for ChessTurnMonitor {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sq(name: &str) -> usize {
        parse_sq(name).unwrap()
    }

    #[test]
    fn chess_enforces_legal_moves_castling_en_passant_promotion_and_checkmate() {
        // Fool's mate checkmate detection
        let mut g = ChessGame::new();
        assert!(g.make_move(ChessMove { from: sq("f2"), to: sq("f3"), promotion: None }));
        assert!(g.make_move(ChessMove { from: sq("e7"), to: sq("e5"), promotion: None }));
        assert!(g.make_move(ChessMove { from: sq("g2"), to: sq("g4"), promotion: None }));
        assert!(g.make_move(ChessMove { from: sq("d8"), to: sq("h4"), promotion: None }));
        assert_eq!(g.status, ChessStatus::Checkmate(Color::Black));

        // Castling from FEN
        let mut castle = ChessGame::from_fen("r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1").unwrap();
        assert!(castle.make_move(ChessMove { from: sq("e1"), to: sq("g1"), promotion: None }));
        assert_eq!(castle.board[sq("g1")].unwrap().kind, PieceKind::King);
        assert_eq!(castle.board[sq("f1")].unwrap().kind, PieceKind::Rook);

        // En passant capture from FEN
        let mut ep = ChessGame::from_fen("4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 1").unwrap();
        assert!(ep.make_move(ChessMove { from: sq("e5"), to: sq("d6"), promotion: None }));
        assert!(ep.board[sq("d5")].is_none());
        assert_eq!(ep.board[sq("d6")].unwrap().kind, PieceKind::Pawn);

        // Pawn promotion
        let mut promo = ChessGame::from_fen("4k3/P7/8/8/8/8/8/4K3 w - - 0 1").unwrap();
        assert!(promo.make_move(ChessMove {
            from: sq("a7"),
            to: sq("a8"),
            promotion: Some(PieceKind::Queen),
        }));
        assert_eq!(promo.board[sq("a8")].unwrap().kind, PieceKind::Queen);
    }

    #[test]
    fn chess_com_parses_to_move_daily_games_and_daily_puzzle_json() {
        let to_move_json = r#"{
            "games": [
                {
                    "url": "https://www.chess.com/game/daily/123456",
                    "move_by": 1798700000,
                    "last_activity": 1798600000,
                    "white": "https://api.chess.com/pub/player/juanplayer",
                    "black": "https://api.chess.com/pub/player/grandmaster_friend"
                }
            ]
        }"#;
        let games = parse_to_move_json(to_move_json, "JuanPlayer").unwrap();
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].opponent, "grandmaster_friend");
        assert_eq!(games[0].url, "https://www.chess.com/game/daily/123456");

        let puzzle_json = r#"{
            "title": "Mate in 2",
            "url": "https://www.chess.com/daily-chess-puzzle",
            "fen": "r1bqkb1r/pppp1ppp/2n2n2/4p2Q/2B1P3/8/PPPP1PPP/RNB1K1NR w KQkq - 4 4"
        }"#;
        let puzzle = parse_daily_puzzle_json(puzzle_json).unwrap();
        assert_eq!(puzzle.title, "Mate in 2");
        assert!(ChessGame::from_fen(&puzzle.fen).is_some());

        let stats_json = r#"{
            "chess_daily": { "last": { "rating": 1420 } },
            "chess_rapid": { "last": { "rating": 1355 } }
        }"#;
        let stats = parse_player_stats_json(stats_json).unwrap();
        assert_eq!(stats.daily, Some(1420));
        assert_eq!(stats.rapid, Some(1355));
        assert_eq!(stats.blitz, None);
    }
}
