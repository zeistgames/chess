// SPDX-License-Identifier: AGPL-3.0-or-later
//! Questions about a position that the hosts ask besides "which moves are legal": the squares each piece attacks
//! and the lines a slider looks along (for naming tactics), where a piece could go on an open board (for a move
//! entered before its turn), whether a side can still give mate (for a flag that falls), what a FEN said that the
//! board could not back (for checking positions written by hand), and what a move does besides moving its piece.
//!
//! Squares here are numbered 0 (a8) to 63 (h1), row by row, as the board in a snapshot is.
use crate::notation::{FenError, parse_square};
use crate::position::*;

/// 0x88 square to 0..63.
pub(crate) fn index(sq: u8) -> u8 {
    rank(sq) * 8 + file(sq)
}
fn on_board(sq: i16) -> bool {
    sq & 0x88 == 0 && (0..128).contains(&sq)
}

// Directions in the order the tactic cards have always looked along them: rook lines (toward the h-file, the
// a-file, the eighth rank, the first rank), then diagonals (up and right, down and right, up and left, down and left).
const ROOK_LINES: [i16; 4] = [1, -1, -16, 16];
const BISHOP_LINES: [i16; 4] = [-15, 17, -17, 15];
// Knight jumps in the same fixed order.
const JUMPS: [i16; 8] = [-31, -14, 18, 33, 31, 14, -18, -33];

fn lines(kind: u8) -> &'static [i16] {
    const QUEEN_LINES: [i16; 8] = [1, -1, -16, 16, -15, 17, -17, 15];
    match kind {
        ROOK => &ROOK_LINES,
        BISHOP => &BISHOP_LINES,
        QUEEN => &QUEEN_LINES,
        _ => &[],
    }
}

/// What a move does besides moving its piece: the rook's move when castling, the pawn taken en passant.
impl Move {
    /// The rook's (from, to) when the move castles, as 0x88 squares.
    pub fn rook_move(&self) -> Option<(u8, u8)> {
        match self.kind {
            MoveKind::CastleKingSide => Some((self.to + 1, self.to - 1)),
            MoveKind::CastleQueenSide => Some((self.to - 2, self.to + 1)),
            _ => None,
        }
    }
    /// The square of the pawn taken en passant: on the rank the taking pawn left, on the file it went to.
    pub fn taken_en_passant(&self) -> Option<u8> {
        (self.kind == MoveKind::EnPassant).then(|| (self.from & 0x70) | file(self.to))
    }
}

/// Why a move the pieces could make is not legal.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refusal {
    /// A castling made while the king is in check.
    FromCheck,
    /// A castling through a square the other side attacks.
    ThroughCheck,
    /// The mover's king is attacked after the move.
    Check,
}

/// What a FEN asked for that the board could not back, and whether its piece counts could come from a game.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Audit {
    /// Castling letters the FEN gave that were dropped: the king or that rook is not at home.
    pub castling_dropped: String,
    /// Why the FEN's en passant square was dropped: "no-pawn" (no pawn of the side that just moved stands where a
    /// two-square step would have put it, or the squares it passed are not empty) or "no-taker" (no pawn beside it
    /// could take). None when it was kept or the FEN gave none.
    pub en_passant: Option<&'static str>,
    /// A piece count no game can reach, with the side: "pieces" (more than 16), "pawns" (more than 8) or
    /// "promoted" (more pieces beyond the starting set than pawns missing). White is checked first.
    pub counts: Option<(Color, &'static str)>,
}

impl Position {
    /// Every move the pieces could make that is not legal, with why, in the order `legal` lists moves: those that
    /// leave the mover's king attacked, and castling with the right held and the squares between empty, refused
    /// for a king in check, a square it passes attacked, or where it lands.
    pub fn refused(&self) -> Vec<(Move, Refusal)> {
        let mut tried = Vec::with_capacity(48);
        self.pseudo(&mut tried);
        let us = self.turn;
        let mut out: Vec<(Move, Refusal)> = Vec::new();
        for m in tried {
            let next = self.make(m);
            if next.king(us) != NO_SQUARE && next.attacked(next.king(us), us.other()) {
                out.push((m, Refusal::Check));
            }
        }
        let king = self.king(us);
        let rights = self.castling[us as usize];
        if king != NO_SQUARE && rights != 0 {
            let them = us.other();
            let empty = |s: u8| self.board[usize::from(s)] == 0;
            let why = |pass: u8, land: u8| {
                if self.attacked(king, them) {
                    Some(Refusal::FromCheck)
                } else if self.attacked(pass, them) {
                    Some(Refusal::ThroughCheck)
                } else if self.attacked(land, them) {
                    Some(Refusal::Check)
                } else {
                    None
                }
            };
            if rights & KING_SIDE != 0 && empty(king + 1) && empty(king + 2) && let Some(r) = why(king + 1, king + 2) {
                out.push((Move { from: king, to: king + 2, piece: KING, captured: 0, promotion: 0, kind: MoveKind::CastleKingSide }, r));
            }
            if rights & QUEEN_SIDE != 0 && empty(king - 1) && empty(king - 2) && empty(king - 3) && let Some(r) = why(king - 1, king - 2) {
                out.push((Move { from: king, to: king - 2, piece: KING, captured: 0, promotion: 0, kind: MoveKind::CastleQueenSide }, r));
            }
        }
        out
    }

    /// The squares the piece on `sq` (0x88) attacks, in a fixed order: a pawn's two forward diagonals, a knight's
    /// jumps, a king's neighbors, a slider's lines up to and including the first piece on each.
    pub fn attacks_from(&self, sq: u8) -> Vec<u8> {
        let p = self.board[usize::from(sq)];
        if p == 0 {
            return Vec::new();
        }
        let here = i16::from(sq);
        let steps: Vec<i16> = match kind_of(p) {
            PAWN => if color_of(p) == Color::White { vec![-17, -15] } else { vec![15, 17] },
            KNIGHT => JUMPS.to_vec(),
            KING => ROOK_LINES.iter().chain(BISHOP_LINES.iter()).copied().collect(),
            _ => {
                let mut out = Vec::new();
                for d in lines(kind_of(p)) {
                    let mut s = here + d;
                    while on_board(s) {
                        out.push(s as u8);
                        if self.board[s as usize] != 0 {
                            break;
                        }
                        s += d;
                    }
                }
                return out;
            }
        };
        steps.iter().map(|d| here + d).filter(|&s| on_board(s)).map(|s| s as u8).collect()
    }

    /// For a bishop, rook or queen on `sq`: each line it looks along, every square to the edge of the board in
    /// order, pieces or not. Empty for any other square.
    pub fn rays_from(&self, sq: u8) -> Vec<Vec<u8>> {
        let p = self.board[usize::from(sq)];
        if p == 0 {
            return Vec::new();
        }
        lines(kind_of(p))
            .iter()
            .map(|d| {
                let mut ray = Vec::new();
                let mut s = i16::from(sq) + d;
                while on_board(s) {
                    ray.push(s as u8);
                    s += d;
                }
                ray
            })
            .collect()
    }

    /// Where the piece on `sq` could go on an open board, whatever stands in the way: a move entered before its turn
    /// is checked against the rules only when the turn comes. A king on its starting square may castle either way;
    /// a pawn on its starting rank may step two.
    pub fn reach_from(&self, sq: u8) -> Vec<u8> {
        let p = self.board[usize::from(sq)];
        if p == 0 {
            return Vec::new();
        }
        let here = i16::from(sq);
        let white = color_of(p) == Color::White;
        let mut out: Vec<u8> = Vec::new();
        let mut add = |s: i16| {
            if on_board(s) {
                out.push(s as u8);
            }
        };
        match kind_of(p) {
            PAWN => {
                let up: i16 = if white { -16 } else { 16 };
                add(here + up);
                if rank(sq) == if white { 6 } else { 1 } {
                    add(here + 2 * up);
                }
                add(here + up + 1);
                add(here + up - 1);
            }
            KNIGHT => JUMPS.iter().for_each(|d| add(here + d)),
            KING => {
                ROOK_LINES.iter().chain(BISHOP_LINES.iter()).for_each(|d| add(here + d));
                if file(sq) == 4 && rank(sq) == if white { 7 } else { 0 } {
                    add(here + 2);
                    add(here - 2);
                }
            }
            kind => {
                for d in lines(kind) {
                    let mut s = here + d;
                    while on_board(s) {
                        out.push(s as u8);
                        s += d;
                    }
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Whether `color` could still give mate by some series of legal moves, used when the other side's flag falls
    /// (FIDE article 6.9, read so that only certain draws are draws). Never when nothing but kings and bishops on
    /// squares of one color stand on the board. Otherwise a pawn, rook or queen can; two minor pieces can; one
    /// knight or bishop can only when the other side has a piece or pawn to hem its own king in; a bare king cannot.
    pub fn can_mate(&self, color: Color) -> bool {
        let mut count = [[0u32; 7]; 2];
        let (mut only_bishops, mut light, mut dark) = (true, 0, 0);
        for sq in (0u8..120).filter(|s| s & 0x88 == 0) {
            let p = self.board[usize::from(sq)];
            if p == 0 {
                continue;
            }
            count[color_of(p) as usize][usize::from(kind_of(p))] += 1;
            match kind_of(p) {
                KING => {}
                BISHOP => {
                    if (rank(sq) + file(sq)).is_multiple_of(2) { light += 1 } else { dark += 1 }
                }
                _ => only_bishops = false,
            }
        }
        if only_bishops && (light > 0) != (dark > 0) {
            return false;
        }
        let mine = &count[color as usize];
        if mine[usize::from(PAWN)] + mine[usize::from(ROOK)] + mine[usize::from(QUEEN)] > 0 {
            return true;
        }
        let minors = mine[usize::from(KNIGHT)] + mine[usize::from(BISHOP)];
        if minors != 1 {
            return minors >= 2;
        }
        let theirs = &count[color.other() as usize];
        (PAWN..KING).any(|k| theirs[usize::from(k)] > 0)
    }

    /// Reads a FEN as `from_fen` does and says what it dropped or could not have come from a game. The same errors.
    pub fn audit(fen: &str) -> Result<Audit, FenError> {
        let pos = Position::from_fen(fen)?;
        let fields: Vec<&str> = fen.split_ascii_whitespace().collect();
        let mut audit = Audit::default();
        if fields[2] != "-" {
            for c in fields[2].chars() {
                let (color, side) = match c {
                    'K' => (Color::White, KING_SIDE),
                    'Q' => (Color::White, QUEEN_SIDE),
                    'k' => (Color::Black, KING_SIDE),
                    _ => (Color::Black, QUEEN_SIDE),
                };
                if pos.castling[color as usize] & side == 0 && !audit.castling_dropped.contains(c) {
                    audit.castling_dropped.push(c);
                }
            }
        }
        if fields[3] != "-" && pos.en_passant == NO_SQUARE {
            let sq = i16::from(parse_square(fields[3].as_bytes()).ok_or(FenError::Shape)?);
            let (passed_from, stands): (i16, i16) = if pos.turn == Color::White { (-16, 16) } else { (16, -16) };
            let at = |d: i16| pos.board[(sq + d) as usize];
            let passed = at(0) == 0 && at(passed_from) == 0 && at(stands) == piece(pos.turn.other(), PAWN);
            audit.en_passant = Some(if passed { "no-taker" } else { "no-pawn" });
        }
        for color in [Color::White, Color::Black] {
            let mut n = [0i32; 7];
            for sq in (0u8..120).filter(|s| s & 0x88 == 0) {
                let p = pos.board[usize::from(sq)];
                if p != 0 && color_of(p) == color {
                    n[usize::from(kind_of(p))] += 1;
                }
            }
            let pawns = n[usize::from(PAWN)];
            let extra: i32 = [(QUEEN, 1), (ROOK, 2), (BISHOP, 2), (KNIGHT, 2)].iter().map(|&(k, start)| (n[usize::from(k)] - start).max(0)).sum();
            let problem = if n.iter().sum::<i32>() > 16 {
                Some("pieces")
            } else if pawns > 8 {
                Some("pawns")
            } else if extra > 8 - pawns {
                Some("promoted")
            } else {
                None
            };
            if let Some(problem) = problem {
                audit.counts = Some((color, problem));
                break;
            }
        }
        Ok(audit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pos(fen: &str) -> Position {
        Position::from_fen(fen).expect("a legal position")
    }
    fn sq(name: &str) -> u8 {
        parse_square(name.as_bytes()).expect("a square")
    }
    fn names(squares: &[u8]) -> Vec<String> {
        squares.iter().map(|&s| crate::notation::square_name(s)).collect()
    }

    #[test]
    fn attacks_follow_each_piece() {
        let p = pos("4k3/8/8/3q4/8/2N5/4P3/4K3 w - - 0 1");
        assert_eq!(names(&p.attacks_from(sq("e2"))), ["d3", "f3"]);
        assert_eq!(names(&p.attacks_from(sq("c3"))), ["d5", "e4", "e2", "d1", "b1", "a2", "a4", "b5"]);
        assert_eq!(names(&p.attacks_from(sq("e1"))), ["f1", "d1", "e2", "f2", "d2"]);
        // The queen's lines stop at the first piece and include it.
        let q = pos("4k3/8/8/3q4/8/1N6/4P3/4K3 w - - 0 1").attacks_from(sq("d5"));
        assert!(q.contains(&sq("b3")) && !q.contains(&sq("a2")) && q.contains(&sq("h1")) && q.contains(&sq("a8")), "{:?}", names(&q));
        assert_eq!(names(&pos("4k3/8/8/8/8/2p5/8/4K3 w - - 0 1").attacks_from(sq("c3"))), ["b2", "d2"]);
        assert!(p.attacks_from(sq("a8")).is_empty());
    }

    #[test]
    fn rays_run_to_the_edge_through_pieces() {
        let p = pos("4k3/8/8/8/8/8/1P6/R3K3 w - - 0 1");
        let rays = p.rays_from(sq("a1"));
        assert_eq!(rays.len(), 4);
        assert_eq!(names(&rays[0]), ["b1", "c1", "d1", "e1", "f1", "g1", "h1"]);
        assert!(rays[1].is_empty());
        assert_eq!(rays[2].len(), 7);
        assert!(p.rays_from(sq("b2")).is_empty());
        assert_eq!(pos("4k3/8/8/8/8/8/8/1B2K3 w - - 0 1").rays_from(sq("b1")).len(), 4);
    }

    #[test]
    fn reach_ignores_what_stands_in_the_way() {
        let p = pos("r3k2r/8/8/8/8/8/4P3/RN2K3 w - - 0 1");
        assert_eq!(names(&p.reach_from(sq("e2"))), ["e4", "d3", "e3", "f3"]);
        let king = p.reach_from(sq("e1"));
        assert!(king.contains(&sq("g1")) && king.contains(&sq("c1")) && king.contains(&sq("d1")));
        // A rook's reach goes through the knight beside it.
        assert!(p.reach_from(sq("a1")).contains(&sq("h1")));
        assert_eq!(p.reach_from(sq("a8")).len(), 14);
        let black = pos("4k3/3p4/8/8/8/8/8/4K3 w - - 0 1").reach_from(sq("d7"));
        assert_eq!(names(&black), ["c6", "d6", "e6", "d5"]);
    }

    #[test]
    fn who_can_still_mate() {
        let w = |fen: &str| pos(fen).can_mate(Color::White);
        assert!(!w("k7/8/2K5/8/8/8/8/8 b - - 0 1"), "a bare king");
        assert!(!w("k7/8/2KB4/8/8/8/8/8 b - - 0 1"), "king and bishop against a bare king");
        assert!(!w("k7/8/2KN4/8/8/8/8/8 b - - 0 1"), "king and knight against a bare king");
        assert!(w("kn6/2K5/3N4/8/8/8/8/8 b - - 0 1"), "a knight against a knight");
        assert!(w("k7/8/2KR4/8/8/8/8/8 b - - 0 1"), "a rook");
        assert!(w("4k3/8/8/8/8/8/8/2NNK3 w - - 0 1"), "two knights");
        assert!(w("4k3/8/8/8/8/8/7P/4K3 w - - 0 1"), "a pawn");
        assert!(w("k7/p1KB3p/8/8/8/8/8/8 b - - 0 1"), "a lone bishop against pawns");
        assert!(!w("k7/8/2K5/8/8/8/1B6/B7 b - - 0 1"), "two bishops on one color");
        assert!(!w("kb6/8/2K5/8/8/8/8/B7 b - - 0 1"), "bishops on one color, one each");
        assert!(w("k7/8/2K5/8/8/8/B7/B7 b - - 0 1"), "two bishops on opposite colors");
        assert!(w("k1b5/8/2K5/8/8/8/8/B7 b - - 0 1"), "bishops of opposite colors, one each");
        assert!(w("kn6/2K5/8/8/8/8/1B6/B7 b - - 0 1"), "a knight to block with");
        assert!(pos("4k2r/8/8/8/8/8/8/4K3 w - - 0 1").can_mate(Color::Black));
        assert!(!pos("4k2r/8/8/8/8/8/8/4K3 w - - 0 1").can_mate(Color::White));
    }

    #[test]
    fn audit_names_what_was_dropped() {
        let a = Position::audit("4k3/8/8/8/8/8/8/3K3R w K - 0 1").unwrap();
        assert_eq!(a.castling_dropped, "K");
        let a = Position::audit("r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1").unwrap();
        assert_eq!(a, Audit::default());
        assert_eq!(Position::audit("4k3/8/8/8/8/8/8/4K3 w - e6 0 1").unwrap().en_passant, Some("no-pawn"));
        assert_eq!(Position::audit("4k3/8/8/8/8/8/4P3/4K3 b - e3 0 1").unwrap().en_passant, Some("no-pawn"));
        assert_eq!(Position::audit("4k3/8/8/8/4P3/8/8/4K3 b - e3 0 1").unwrap().en_passant, Some("no-taker"));
        assert_eq!(Position::audit("rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 0 1").unwrap().en_passant, Some("no-taker"));
        assert_eq!(Position::audit("4k3/8/8/8/3pP3/8/8/4K3 b - e3 0 1").unwrap().en_passant, None);
        assert_eq!(Position::audit("QQQQQQQQ/QQQQQQQQ/8/8/8/8/8/k1K5 b - - 0 1").unwrap().counts, Some((Color::White, "pieces")));
        assert_eq!(Position::audit("4k3/8/8/8/8/QQ6/PPPPPPPP/4K3 w - - 0 1").unwrap().counts, Some((Color::White, "promoted")));
        assert_eq!(Position::audit("4k3/8/8/8/8/8/8/4K3 w - - 0 1").unwrap().counts, None);
        assert_eq!(Position::audit("4k3/4Q3/8/8/8/8/8/4K3 w - - 0 1"), Err(FenError::Check));
    }

    #[test]
    fn castling_and_en_passant_say_what_else_moves() {
        let p = pos("4k3/8/8/3pP3/8/8/8/R3K2R w KQ d6 0 1");
        let legal = p.legal();
        let find = |uci: &str| legal.iter().find(|m| m.uci() == uci).copied().expect("legal");
        assert_eq!(find("e1g1").rook_move(), Some((sq("h1"), sq("f1"))));
        assert_eq!(find("e1c1").rook_move(), Some((sq("a1"), sq("d1"))));
        assert_eq!(find("e5d6").taken_en_passant(), Some(sq("d5")));
        assert_eq!(find("e1f1").rook_move(), None);
        assert_eq!(find("e1f1").taken_en_passant(), None);
        let b = pos("4k3/8/8/8/3Pp3/8/8/4K3 b - d3 0 1");
        let m = b.legal().into_iter().find(|m| m.uci() == "e4d3").unwrap();
        assert_eq!(m.taken_en_passant(), Some(sq("d4")));
    }

    #[test]
    fn the_text_interface_answers() {
        use crate::wasm::rules;
        let a = rules("attacks 4k3/8/8/8/8/8/4P3/4K3 w - - 0 1");
        assert!(a.starts_with("{\"squares\":[null,null,null,null,{\"attacks\":[5,3,12,13,11],\"rays\":[]}"), "{a}");
        assert!(a.contains("{\"attacks\":[43,45],\"rays\":[]}"), "{a}");
        assert_eq!(rules("canmate 4k2r/8/8/8/8/8/8/4K3 w - - 0 1"), "{\"w\":false,\"b\":true}");
        assert_eq!(rules("canmate 4k3/4Q3/8/8/8/8/8/4K3 w - - 0 1"), "{\"error\":\"check\"}");
        assert_eq!(rules("audit 4k3/8/8/8/8/8/8/3K3R w K e6 0 1"), "{\"castling\":\"K\",\"enPassant\":\"no-pawn\",\"counts\":null}");
        assert_eq!(rules("audit QQQQQQQQ/QQQQQQQQ/8/8/8/8/8/k1K5 b - - 0 1"), "{\"castling\":\"\",\"enPassant\":null,\"counts\":{\"side\":\"w\",\"problem\":\"pieces\"}}");
        let r = rules("reach 4k3/8/8/8/8/8/4P3/4K3 w - - 0 1");
        assert!(r.contains("[36,43,44,45]"), "{r}");
        let open = rules("open 4k3/8/8/3pP3/8/8/8/R3K2R w KQ d6 0 1");
        assert!(open.contains("\"uci\":\"e1g1\",\"from\":\"e1\",\"to\":\"g1\",\"san\":\"O-O\",\"capture\":false,\"promotion\":null,\"castle\":\"king\",\"rook\":[\"h1\",\"f1\"],\"taken\":null"), "{open}");
        assert!(open.contains("\"uci\":\"e5d6\",\"from\":\"e5\",\"to\":\"d6\",\"san\":\"exd6\",\"capture\":true,\"promotion\":null,\"castle\":null,\"rook\":null,\"taken\":\"d5\""), "{open}");
    }
}
