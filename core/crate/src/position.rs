// SPDX-License-Identifier: AGPL-3.0-or-later
//! One position: the board, making a move, what attacks a square, and every legal move.

pub const START_FEN: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

pub const PAWN: u8 = 1;
pub const KNIGHT: u8 = 2;
pub const BISHOP: u8 = 3;
pub const ROOK: u8 = 4;
pub const QUEEN: u8 = 5;
pub const KING: u8 = 6;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Color {
    White = 0,
    Black = 1,
}
impl Color {
    pub fn other(self) -> Color {
        if self == Color::White { Color::Black } else { Color::White }
    }
}

/// A piece on a square: its kind in the low three bits, 8 added for Black. 0 is an empty square.
pub(crate) const BLACK_BIT: u8 = 8;
pub(crate) fn piece(color: Color, kind: u8) -> u8 {
    kind | if color == Color::Black { BLACK_BIT } else { 0 }
}
pub(crate) fn kind_of(p: u8) -> u8 {
    p & 7
}
pub(crate) fn color_of(p: u8) -> Color {
    if p & BLACK_BIT != 0 { Color::Black } else { Color::White }
}

pub(crate) const NO_SQUARE: u8 = 0xff;
pub(crate) const KING_SIDE: u8 = 1;
pub(crate) const QUEEN_SIDE: u8 = 2;
pub(crate) const A8: u8 = 0;
pub(crate) const E8: u8 = 4;
pub(crate) const H8: u8 = 7;
pub(crate) const A1: u8 = 112;
pub(crate) const E1: u8 = 116;
pub(crate) const H1: u8 = 119;

const KNIGHT_STEPS: [i16; 8] = [-18, -33, -31, -14, 18, 33, 31, 14];
const BISHOP_STEPS: [i16; 4] = [-17, -15, 17, 15];
const ROOK_STEPS: [i16; 4] = [-16, 1, 16, -1];
const ALL_STEPS: [i16; 8] = [-17, -16, -15, 1, 17, 16, 15, -1];
const PROMOTIONS: [u8; 4] = [KNIGHT, BISHOP, ROOK, QUEEN];

fn on_board(sq: i16) -> bool {
    sq & 0x88 == 0 && (0..128).contains(&sq)
}
pub(crate) fn rank(sq: u8) -> u8 {
    sq >> 4
}
pub(crate) fn file(sq: u8) -> u8 {
    sq & 7
}

/// A move. `captured` is the kind taken (0 for none), `promotion` the kind a pawn becomes (0 for none).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Move {
    pub from: u8,
    pub to: u8,
    pub piece: u8,
    pub captured: u8,
    pub promotion: u8,
    pub kind: MoveKind,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MoveKind {
    Plain,
    /// A pawn's two squares from its starting rank.
    Double,
    EnPassant,
    CastleKingSide,
    CastleQueenSide,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Position {
    pub(crate) board: [u8; 128],
    pub(crate) turn: Color,
    /// Castling rights for White then Black, as `KING_SIDE | QUEEN_SIDE`.
    pub(crate) castling: [u8; 2],
    /// The square a pawn passed over on its last move, when an enemy pawn stands beside it; else none.
    pub(crate) en_passant: u8,
    /// Plies since the last capture or pawn move.
    pub(crate) half_moves: u32,
    pub(crate) move_number: u32,
    pub(crate) kings: [u8; 2],
}

impl Position {
    pub fn turn(&self) -> Color {
        self.turn
    }
    pub fn half_moves(&self) -> u32 {
        self.half_moves
    }
    /// The piece on a square numbered 0 (a8) to 63 (h1), row by row: `(color, kind)`.
    pub fn at(&self, index: usize) -> Option<(Color, u8)> {
        let p = self.board[(index / 8) * 16 + index % 8];
        (p != 0).then(|| (color_of(p), kind_of(p)))
    }
    pub(crate) fn king(&self, color: Color) -> u8 {
        self.kings[color as usize]
    }

    /// Whether any piece of `by` attacks the square.
    pub fn attacked(&self, sq: u8, by: Color) -> bool {
        let at = |s: i16| if on_board(s) { self.board[s as usize] } else { 0 };
        let sq = i16::from(sq);
        // A white pawn attacks up the board, so it stands one rank below the square it attacks.
        let behind: i16 = if by == Color::White { 16 } else { -16 };
        if at(sq + behind - 1) == piece(by, PAWN) || at(sq + behind + 1) == piece(by, PAWN) {
            return true;
        }
        if KNIGHT_STEPS.iter().any(|d| at(sq + d) == piece(by, KNIGHT)) || ALL_STEPS.iter().any(|d| at(sq + d) == piece(by, KING)) {
            return true;
        }
        let slides = |steps: &[i16], kind: u8| {
            steps.iter().any(|d| {
                let mut s = sq + d;
                while on_board(s) {
                    let p = self.board[s as usize];
                    if p != 0 {
                        return p == piece(by, kind) || p == piece(by, QUEEN);
                    }
                    s += d;
                }
                false
            })
        };
        slides(&BISHOP_STEPS, BISHOP) || slides(&ROOK_STEPS, ROOK)
    }
    pub fn in_check(&self) -> bool {
        self.king(self.turn) != NO_SQUARE && self.attacked(self.king(self.turn), self.turn.other())
    }

    /// Every move that follows how the pieces move, including ones that leave the mover's king attacked.
    pub(crate) fn pseudo(&self, out: &mut Vec<Move>) {
        let us = self.turn;
        let them = us.other();
        let (forward, home, last): (i16, u8, u8) = if us == Color::White { (-16, 6, 0) } else { (16, 1, 7) };
        let mut add = |from: u8, to: u8, kind_moved: u8, captured: u8, kind: MoveKind| {
            if kind_moved == PAWN && rank(to) == last {
                for promotion in PROMOTIONS {
                    out.push(Move { from, to, piece: kind_moved, captured, promotion, kind });
                }
            } else {
                out.push(Move { from, to, piece: kind_moved, captured, promotion: 0, kind });
            }
        };
        for from in (0u8..120).filter(|s| s & 0x88 == 0) {
            let p = self.board[usize::from(from)];
            if p == 0 || color_of(p) != us {
                continue;
            }
            let here = i16::from(from);
            let moved = kind_of(p);
            if moved == PAWN {
                let one = here + forward;
                if on_board(one) && self.board[one as usize] == 0 {
                    add(from, one as u8, PAWN, 0, MoveKind::Plain);
                    let two = one + forward;
                    if rank(from) == home && self.board[two as usize] == 0 {
                        add(from, two as u8, PAWN, 0, MoveKind::Double);
                    }
                }
                for side in [forward + if us == Color::White { -1 } else { 1 }, forward + if us == Color::White { 1 } else { -1 }] {
                    let to = here + side;
                    if !on_board(to) {
                        continue;
                    }
                    let target = self.board[to as usize];
                    if target != 0 && color_of(target) == them {
                        add(from, to as u8, PAWN, kind_of(target), MoveKind::Plain);
                    } else if to as u8 == self.en_passant {
                        add(from, to as u8, PAWN, PAWN, MoveKind::EnPassant);
                    }
                }
                continue;
            }
            let (steps, far): (&[i16], bool) = match moved {
                KNIGHT => (&KNIGHT_STEPS, false),
                BISHOP => (&BISHOP_STEPS, true),
                ROOK => (&ROOK_STEPS, true),
                QUEEN => (&ALL_STEPS, true),
                _ => (&ALL_STEPS, false),
            };
            for d in steps {
                let mut to = here + d;
                while on_board(to) {
                    let target = self.board[to as usize];
                    if target == 0 {
                        add(from, to as u8, moved, 0, MoveKind::Plain);
                    } else {
                        if color_of(target) == them {
                            add(from, to as u8, moved, kind_of(target), MoveKind::Plain);
                        }
                        break;
                    }
                    if !far {
                        break;
                    }
                    to += d;
                }
            }
        }
        // Castling: the right is held, the squares between are empty, and the king is not attacked where it
        // stands, where it passes or where it lands.
        let king = self.king(us);
        let rights = self.castling[us as usize];
        if king != NO_SQUARE && rights != 0 {
            let empty = |s: u8| self.board[usize::from(s)] == 0;
            let safe = |s: u8| !self.attacked(s, them);
            if rights & KING_SIDE != 0 && empty(king + 1) && empty(king + 2) && safe(king) && safe(king + 1) && safe(king + 2) {
                add(king, king + 2, KING, 0, MoveKind::CastleKingSide);
            }
            if rights & QUEEN_SIDE != 0 && empty(king - 1) && empty(king - 2) && empty(king - 3) && safe(king) && safe(king - 1) && safe(king - 2) {
                add(king, king - 2, KING, 0, MoveKind::CastleQueenSide);
            }
        }
    }

    /// The position after a move generated for this position. The move is not checked again.
    pub fn make(&self, m: Move) -> Position {
        let mut next = *self;
        let us = self.turn;
        let them = us.other();
        let b = &mut next.board;
        b[usize::from(m.to)] = if m.promotion != 0 { piece(us, m.promotion) } else { b[usize::from(m.from)] };
        b[usize::from(m.from)] = 0;
        match m.kind {
            MoveKind::EnPassant => b[usize::from(if us == Color::White { m.to + 16 } else { m.to - 16 })] = 0,
            MoveKind::CastleKingSide => {
                b[usize::from(m.to - 1)] = b[usize::from(m.to + 1)];
                b[usize::from(m.to + 1)] = 0;
            }
            MoveKind::CastleQueenSide => {
                b[usize::from(m.to + 1)] = b[usize::from(m.to - 2)];
                b[usize::from(m.to - 2)] = 0;
            }
            _ => {}
        }
        if m.piece == KING {
            next.kings[us as usize] = m.to;
            next.castling[us as usize] = 0;
        }
        // A rook that leaves its corner, or is taken there, ends the right on that side.
        let corners = |c: Color| if c == Color::White { (A1, H1) } else { (A8, H8) };
        let (queen_rook, king_rook) = corners(us);
        if m.from == queen_rook {
            next.castling[us as usize] &= !QUEEN_SIDE;
        } else if m.from == king_rook {
            next.castling[us as usize] &= !KING_SIDE;
        }
        let (queen_rook, king_rook) = corners(them);
        if m.to == queen_rook {
            next.castling[them as usize] &= !QUEEN_SIDE;
        } else if m.to == king_rook {
            next.castling[them as usize] &= !KING_SIDE;
        }
        next.en_passant = NO_SQUARE;
        if m.kind == MoveKind::Double {
            let beside = |s: i16| on_board(s) && next.board[s as usize] == piece(them, PAWN);
            if beside(i16::from(m.to) - 1) || beside(i16::from(m.to) + 1) {
                next.en_passant = if us == Color::White { m.to + 16 } else { m.to - 16 };
            }
        }
        next.half_moves = if m.piece == PAWN || m.captured != 0 { 0 } else { self.half_moves + 1 };
        if us == Color::Black {
            next.move_number += 1;
        }
        next.turn = them;
        next
    }

    /// Every legal move, in board order from a8.
    pub fn legal(&self) -> Vec<Move> {
        let mut moves = Vec::with_capacity(48);
        self.pseudo(&mut moves);
        let us = self.turn;
        if self.king(us) == NO_SQUARE {
            return moves;
        }
        moves.retain(|&m| {
            let next = self.make(m);
            !next.attacked(next.king(us), us.other())
        });
        moves
    }
    /// Whether an en passant capture is legal now.
    pub fn can_take_en_passant(&self) -> bool {
        self.en_passant != NO_SQUARE && self.legal().iter().any(|m| m.kind == MoveKind::EnPassant)
    }
    /// Neither side can ever give mate: bare kings, a king and one knight or bishop against a king, or only
    /// bishops that all stand on squares of one color.
    pub fn insufficient(&self) -> bool {
        let (mut total, mut knights, mut bishops, mut light, mut dark) = (0, 0, 0, 0, 0);
        for sq in (0u8..120).filter(|s| s & 0x88 == 0) {
            let p = self.board[usize::from(sq)];
            if p == 0 {
                continue;
            }
            total += 1;
            match kind_of(p) {
                KNIGHT => knights += 1,
                BISHOP => {
                    bishops += 1;
                    if (rank(sq) + file(sq)) % 2 == 0 { light += 1 } else { dark += 1 }
                }
                _ => {}
            }
        }
        total == 2 || (total == 3 && (knights == 1 || bishops == 1)) || (total == bishops + 2 && (light == 0 || dark == 0))
    }
    /// The number of positions after every line of `depth` legal moves.
    pub fn perft(&self, depth: u32) -> u64 {
        if depth == 0 {
            return 1;
        }
        let moves = self.legal();
        if depth == 1 {
            return moves.len() as u64;
        }
        moves.iter().map(|&m| self.make(m).perft(depth - 1)).sum()
    }
}
