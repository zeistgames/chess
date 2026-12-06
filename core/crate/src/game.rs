// SPDX-License-Identifier: AGPL-3.0-or-later
//! A game: a start position, the moves played, and how it ends.
use crate::position::{Color, Move, Position};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reason {
    Checkmate,
    Stalemate,
    /// Neither side has the pieces to give mate.
    Insufficient,
    /// The same position for the third time.
    Repetition,
    /// A hundred plies with no capture and no pawn move.
    FiftyMove,
}
impl Reason {
    pub fn name(self) -> &'static str {
        match self {
            Reason::Checkmate => "checkmate",
            Reason::Stalemate => "stalemate",
            Reason::Insufficient => "insufficient",
            Reason::Repetition => "repetition",
            Reason::FiftyMove => "fifty-move",
        }
    }
}
/// How a game ended. Draws by repetition and by the fifty-move rule end the game at once; nobody claims them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Outcome {
    pub winner: Option<Color>,
    pub reason: Reason,
}
impl Outcome {
    pub fn result(&self) -> &'static str {
        match self.winner {
            Some(Color::White) => "1-0",
            Some(Color::Black) => "0-1",
            None => "1/2-1/2",
        }
    }
}
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Played {
    pub uci: String,
    pub san: String,
}

#[derive(Clone)]
pub struct Game {
    /// The start, then the position after each move.
    positions: Vec<Position>,
    /// For each position, what the repetition rule compares: the pieces, the side to move, the castling rights,
    /// and the en passant square only when that capture is legal.
    keys: Vec<String>,
    moves: Vec<Played>,
}

impl Game {
    pub fn new(start: Position) -> Game {
        Game { keys: vec![start.key()], positions: vec![start], moves: Vec::new() }
    }
    pub fn position(&self) -> &Position {
        self.positions.last().expect("a game always has its start")
    }
    pub fn start(&self) -> &Position {
        &self.positions[0]
    }
    pub fn moves(&self) -> &[Played] {
        &self.moves
    }
    fn push(&mut self, m: Move) -> Played {
        let now = *self.position();
        let played = Played { uci: m.uci(), san: now.san(m, &now.legal()) };
        let next = now.make(m);
        self.keys.push(next.key());
        self.positions.push(next);
        self.moves.push(played.clone());
        played
    }
    /// Plays a move written as UCI. None, and nothing changes, when it is not legal.
    pub fn play(&mut self, uci: &str) -> Option<Played> {
        self.position().find_uci(uci).map(|m| self.push(m))
    }
    /// Plays a move written as SAN.
    pub fn play_san(&mut self, san: &str) -> Option<Played> {
        self.position().find_san(san).map(|m| self.push(m))
    }
    /// Takes back the last move.
    pub fn undo(&mut self) -> Option<Played> {
        let last = self.moves.pop()?;
        self.positions.pop();
        self.keys.pop();
        Some(last)
    }
    /// How many times the position now on the board has stood, this time included.
    pub fn times_seen(&self) -> usize {
        let now = self.keys.last().expect("a game always has its start");
        self.keys.iter().filter(|k| *k == now).count()
    }
    /// None while the game goes on.
    pub fn outcome(&self) -> Option<Outcome> {
        let pos = self.position();
        let draw = |reason| Some(Outcome { winner: None, reason });
        if pos.legal().is_empty() {
            return if pos.in_check() { Some(Outcome { winner: Some(pos.turn().other()), reason: Reason::Checkmate }) } else { draw(Reason::Stalemate) };
        }
        if pos.insufficient() {
            return draw(Reason::Insufficient);
        }
        let now = self.keys.last().expect("a game always has its start");
        if self.keys.iter().filter(|k| *k == now).count() >= 3 {
            return draw(Reason::Repetition);
        }
        if pos.half_moves() >= 100 {
            return draw(Reason::FiftyMove);
        }
        None
    }
}
