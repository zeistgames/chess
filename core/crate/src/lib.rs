// SPDX-License-Identifier: AGPL-3.0-or-later
//! The rules of chess. A `Position` is one board with whose turn it is, the castling rights, the en passant
//! square and the two counters; a `Game` is a start position and the moves played from it, and knows how the
//! game ends. No dependencies, no clock, no randomness: the same calls give the same answers everywhere.
//!
//! Squares are numbered the 0x88 way from a8 (0) to h1 (119): the rank is `sq >> 4` counted from the eighth,
//! the file `sq & 7`. Moves are generated in board order from a8, which is the order `legal` returns them in.

pub mod computer;
mod game;
mod notation;
pub mod pgn;
mod position;
mod queries;
pub mod uci;
pub mod wasm;

pub use game::{Game, Outcome, Played, Reason};
pub use notation::FenError;
pub use queries::{Audit, Refusal};
pub use position::{Color, Move, MoveKind, Position, START_FEN, BISHOP, KING, KNIGHT, PAWN, QUEEN, ROOK};
