// SPDX-License-Identifier: AGPL-3.0-or-later
//! The Zeist chess computer: levels and the seeded move choice. No clocks and no randomness: the same start,
//! moves, level and seed give the same move on every platform, so a game can be replayed and checked.
//!
//! Levels 1 to 8 each search to a fixed depth (2 plies at levels 1 and 2, 3 at 3 and 4, 4 at 5 and 6, 5 at 7 and
//! 8) and then every capture sequence, then pick among the moves whose score is within `margin` centipawns of
//! the best one, by score plus a seeded amount of up to `noise`. `nodes` is a safety cap.
pub mod board;
mod eval;
pub mod search;
mod tables;

pub use board::Position;
pub use search::{Found, Limits, Line, MATE, Searcher, mix32};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Level {
    pub depth: i32,
    pub nodes: i64,
    pub margin: i32,
    pub noise: i32,
}
pub const LEVELS: [Level; 8] = [
    Level { depth: 2, nodes: 20000, margin: 200, noise: 200 },
    Level { depth: 2, nodes: 20000, margin: 100, noise: 100 },
    Level { depth: 3, nodes: 20000, margin: 150, noise: 150 },
    Level { depth: 3, nodes: 20000, margin: 70, noise: 70 },
    Level { depth: 4, nodes: 60000, margin: 90, noise: 90 },
    Level { depth: 4, nodes: 20000, margin: 20, noise: 20 },
    Level { depth: 5, nodes: 100000, margin: 60, noise: 60 },
    Level { depth: 5, nodes: 100000, margin: 15, noise: 15 },
];
/// The full engine: always its best move.
pub const FULL: Level = Level { depth: 64, nodes: 250000, margin: 0, noise: 0 };

/// A level by number, 1 to 8.
pub fn level(number: i32) -> Level {
    LEVELS[(number.clamp(1, 8) - 1) as usize]
}
/// The salt for one move: the seed and the ply mixed into 32 bits.
pub fn move_salt(seed: u32, ply: u32) -> u32 {
    mix32(seed ^ ply.wrapping_add(1).wrapping_mul(0x9e3779b1))
}

/// The board after a start position and moves in UCI, with every earlier position that a repetition could reach.
pub fn position_of(start: &str, moves: &[&str]) -> Result<Position, String> {
    let mut p = Position::from_fen(start).ok_or("bad start position")?;
    for text in moves {
        let m = p.parse_uci(text);
        if m == 0 {
            return Err(format!("illegal move in history: {text}"));
        }
        p.make(m);
    }
    p.trim_history();
    Ok(p)
}

/// The computer's search at a level. The ply is the number of moves played.
pub fn think(searcher: &mut Searcher, start: &str, moves: &[&str], level: Level, seed: u32, on_depth: &mut dyn FnMut(&Line)) -> Result<Found, String> {
    let p = position_of(start, moves)?;
    let limits = Limits { depth: level.depth, nodes: level.nodes, margin: level.margin, noise: level.noise, salt: move_salt(seed, moves.len() as u32) };
    Ok(searcher.search(&p, limits, on_depth))
}
