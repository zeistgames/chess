// SPDX-License-Identifier: AGPL-3.0-or-later
//! Positions as FEN, moves as UCI ("e2e4", "e7e8q") and as SAN ("Nf3", "exd5", "O-O", "e8=Q+").
use crate::position::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FenError {
    /// Not six fields, or a field that cannot be read.
    Shape,
    /// The board is not eight ranks of eight squares.
    Board,
    /// Not exactly one king a side.
    Kings,
    /// A pawn on the first or eighth rank.
    Pawns,
    /// An en passant square that the side to move could not have.
    EnPassant,
    /// The side that just moved left its own king attacked.
    Check,
}

const LETTERS: &[u8; 7] = b" pnbrqk";

pub(crate) fn square_name(sq: u8) -> String {
    format!("{}{}", (b'a' + file(sq)) as char, 8 - rank(sq))
}
pub(crate) fn parse_square(s: &[u8]) -> Option<u8> {
    match s {
        [f @ b'a'..=b'h', r @ b'1'..=b'8'] => Some((b'8' - r) * 16 + (f - b'a')),
        _ => None,
    }
}
fn kind_from(letter: u8) -> Option<u8> {
    LETTERS.iter().position(|&l| l == letter.to_ascii_lowercase()).filter(|&k| k > 0).map(|k| k as u8)
}

impl Move {
    pub fn uci(&self) -> String {
        let mut out = square_name(self.from) + &square_name(self.to);
        if self.promotion != 0 {
            out.push(LETTERS[usize::from(self.promotion)] as char);
        }
        out
    }
    pub fn from_name(&self) -> String {
        square_name(self.from)
    }
    pub fn to_name(&self) -> String {
        square_name(self.to)
    }
    /// The letter of the kind a pawn becomes, if it promotes.
    pub fn promotion_letter(&self) -> Option<char> {
        (self.promotion != 0).then(|| LETTERS[usize::from(self.promotion)] as char)
    }
    pub fn is_capture(&self) -> bool {
        self.captured != 0
    }
    /// "king" or "queen" for castling on that side.
    pub fn castle(&self) -> Option<&'static str> {
        match self.kind {
            MoveKind::CastleKingSide => Some("king"),
            MoveKind::CastleQueenSide => Some("queen"),
            _ => None,
        }
    }
}

impl Position {
    /// Reads a FEN of six fields. Castling rights the board cannot have (the king or rook is not at home) are
    /// dropped, and so is an en passant square with no pawn that passed it or none beside it to take.
    pub fn from_fen(fen: &str) -> Result<Position, FenError> {
        let fields: Vec<&str> = fen.split_ascii_whitespace().collect();
        let [placement, turn, castling, en_passant, half, number] = fields[..] else { return Err(FenError::Shape) };
        let mut pos = Position {
            board: [0; 128],
            turn: match turn {
                "w" => Color::White,
                "b" => Color::Black,
                _ => return Err(FenError::Shape),
            },
            castling: [0; 2],
            en_passant: NO_SQUARE,
            half_moves: half.parse().map_err(|_| FenError::Shape)?,
            move_number: number.parse().ok().filter(|&n| n > 0).ok_or(FenError::Shape)?,
            kings: [NO_SQUARE; 2],
        };
        let rows: Vec<&str> = placement.split('/').collect();
        if rows.len() != 8 {
            return Err(FenError::Board);
        }
        let mut kings = [0; 2];
        for (r, row) in rows.iter().enumerate() {
            let mut f = 0usize;
            let mut number_before = false;
            for c in row.bytes() {
                if c.is_ascii_digit() {
                    if number_before || c == b'0' || c == b'9' {
                        return Err(FenError::Board);
                    }
                    f += usize::from(c - b'0');
                    number_before = true;
                    continue;
                }
                number_before = false;
                let kind = kind_from(c).ok_or(FenError::Board)?;
                if f > 7 {
                    return Err(FenError::Board);
                }
                let color = if c.is_ascii_uppercase() { Color::White } else { Color::Black };
                if kind == PAWN && (r == 0 || r == 7) {
                    return Err(FenError::Pawns);
                }
                let sq = r * 16 + f;
                pos.board[sq] = piece(color, kind);
                if kind == KING {
                    kings[color as usize] += 1;
                    pos.kings[color as usize] = sq as u8;
                }
                f += 1;
            }
            if f != 8 {
                return Err(FenError::Board);
            }
        }
        if kings != [1, 1] {
            return Err(FenError::Kings);
        }
        if castling != "-" {
            for c in castling.bytes() {
                let (color, side, king, rook) = match c {
                    b'K' => (Color::White, KING_SIDE, E1, H1),
                    b'Q' => (Color::White, QUEEN_SIDE, E1, A1),
                    b'k' => (Color::Black, KING_SIDE, E8, H8),
                    b'q' => (Color::Black, QUEEN_SIDE, E8, A8),
                    _ => return Err(FenError::Shape),
                };
                if pos.board[usize::from(king)] == piece(color, KING) && pos.board[usize::from(rook)] == piece(color, ROOK) {
                    pos.castling[color as usize] |= side;
                }
            }
        }
        if en_passant != "-" {
            let sq = parse_square(en_passant.as_bytes()).ok_or(FenError::Shape)?;
            // White to move takes on the sixth rank, Black on the third.
            let (want, passed_from, stands): (u8, i16, i16) = if pos.turn == Color::White { (2, -16, 16) } else { (5, 16, -16) };
            if rank(sq) != want {
                return Err(FenError::EnPassant);
            }
            let them = pos.turn.other();
            let at = |d: i16| pos.board[(i16::from(sq) + d) as usize];
            let beside = |d: i16| {
                let s = i16::from(sq) + stands + d;
                s & 0x88 == 0 && pos.board[s as usize] == piece(pos.turn, PAWN)
            };
            if at(0) == 0 && at(passed_from) == 0 && at(stands) == piece(them, PAWN) && (beside(-1) || beside(1)) {
                pos.en_passant = sq;
            }
        }
        if pos.attacked(pos.king(pos.turn.other()), pos.turn) {
            return Err(FenError::Check);
        }
        Ok(pos)
    }
    /// A position from a board given square by square, numbered 0 (a8) to 63 (h1), with the castling rights as
    /// `[K, Q, k, q]` and the en passant square by the same number. Read as `from_fen` reads a FEN: a right the
    /// board cannot have and an en passant square nobody can take on are dropped, and with `check` the same board
    /// is refused where `from_fen` would refuse it. Without `check` nothing is refused: for what a side could do in
    /// a position where it is not to move.
    pub fn from_board(board: &[Option<(Color, u8)>; 64], turn: Color, castling: [bool; 4], en_passant: Option<u8>, half_moves: u32, check: bool) -> Result<Position, FenError> {
        let mut pos = Position { board: [0; 128], turn, castling: [0; 2], en_passant: NO_SQUARE, half_moves, move_number: 1, kings: [NO_SQUARE; 2] };
        let mut kings = [0; 2];
        for (index, square) in board.iter().enumerate() {
            let Some((color, kind)) = *square else { continue };
            if !(PAWN..=KING).contains(&kind) {
                return Err(FenError::Board);
            }
            let sq = (index / 8) * 16 + index % 8;
            if check && kind == PAWN && (index < 8 || index >= 56) {
                return Err(FenError::Pawns);
            }
            pos.board[sq] = piece(color, kind);
            if kind == KING {
                kings[color as usize] += 1;
                pos.kings[color as usize] = sq as u8;
            }
        }
        if check && kings != [1, 1] {
            return Err(FenError::Kings);
        }
        let rights = [(Color::White, KING_SIDE, E1, H1), (Color::White, QUEEN_SIDE, E1, A1), (Color::Black, KING_SIDE, E8, H8), (Color::Black, QUEEN_SIDE, E8, A8)];
        for (&(color, side, king, rook), _) in rights.iter().zip(castling).filter(|(_, on)| *on) {
            if pos.board[usize::from(king)] == piece(color, KING) && pos.board[usize::from(rook)] == piece(color, ROOK) {
                pos.castling[color as usize] |= side;
            }
        }
        if let Some(index) = en_passant.filter(|&i| i < 64) {
            let sq = (index / 8) * 16 + index % 8;
            let (want, passed_from, stands): (u8, i16, i16) = if pos.turn == Color::White { (2, -16, 16) } else { (5, 16, -16) };
            let them = pos.turn.other();
            let at = |d: i16| pos.board[(i16::from(sq) + d) as usize];
            let beside = |d: i16| {
                let s = i16::from(sq) + stands + d;
                s & 0x88 == 0 && pos.board[s as usize] == piece(pos.turn, PAWN)
            };
            if rank(sq) != want {
                if check {
                    return Err(FenError::EnPassant);
                }
            } else if at(0) == 0 && at(passed_from) == 0 && at(stands) == piece(them, PAWN) && (beside(-1) || beside(1)) {
                pos.en_passant = sq;
            }
        }
        if check && pos.attacked(pos.king(pos.turn.other()), pos.turn) {
            return Err(FenError::Check);
        }
        Ok(pos)
    }
    /// The castling rights as `[K, Q, k, q]`.
    pub fn castling_rights(&self) -> [bool; 4] {
        let [w, b] = self.castling;
        [w & KING_SIDE != 0, w & QUEEN_SIDE != 0, b & KING_SIDE != 0, b & QUEEN_SIDE != 0]
    }
    /// The square a pawn may be taken on in passing, numbered 0 (a8) to 63 (h1), or none.
    pub fn en_passant_index(&self) -> Option<u8> {
        (self.en_passant != NO_SQUARE).then(|| rank(self.en_passant) * 8 + file(self.en_passant))
    }
    pub fn start() -> Position {
        Position::from_fen(START_FEN).expect("the usual start is a position")
    }

    fn fields(&self, counters: bool) -> String {
        let mut out = String::with_capacity(90);
        for r in 0..8u8 {
            let mut empty = 0;
            for f in 0..8u8 {
                let p = self.board[usize::from(r * 16 + f)];
                if p == 0 {
                    empty += 1;
                    continue;
                }
                if empty > 0 {
                    out.push((b'0' + empty) as char);
                    empty = 0;
                }
                let letter = LETTERS[usize::from(kind_of(p))];
                out.push(if color_of(p) == Color::White { letter.to_ascii_uppercase() } else { letter } as char);
            }
            if empty > 0 {
                out.push((b'0' + empty) as char);
            }
            if r < 7 {
                out.push('/');
            }
        }
        out.push_str(if self.turn == Color::White { " w " } else { " b " });
        let before = out.len();
        for (color, side, letter) in [(0, KING_SIDE, 'K'), (0, QUEEN_SIDE, 'Q'), (1, KING_SIDE, 'k'), (1, QUEEN_SIDE, 'q')] {
            if self.castling[color] & side != 0 {
                out.push(letter);
            }
        }
        if out.len() == before {
            out.push('-');
        }
        out.push(' ');
        // The en passant square is written only when the capture is legal.
        if self.can_take_en_passant() {
            out.push_str(&square_name(self.en_passant));
        } else {
            out.push('-');
        }
        if counters {
            out.push_str(&format!(" {} {}", self.half_moves, self.move_number));
        }
        out
    }
    pub fn fen(&self) -> String {
        self.fields(true)
    }
    /// The position as the repetition rule counts it: the first four FEN fields.
    pub fn key(&self) -> String {
        self.fields(false)
    }

    /// The legal move with this UCI text.
    pub fn find_uci(&self, uci: &str) -> Option<Move> {
        let b = uci.as_bytes();
        if !(4..=5).contains(&b.len()) {
            return None;
        }
        let (from, to) = (parse_square(&b[0..2])?, parse_square(&b[2..4])?);
        let promotion = match b.get(4) {
            None => 0,
            Some(&c @ (b'q' | b'r' | b'b' | b'n')) => kind_from(c)?,
            Some(_) => return None,
        };
        self.legal().into_iter().find(|m| m.from == from && m.to == to && m.promotion == promotion)
    }

    /// A move in SAN, given every legal move of this position.
    pub fn san(&self, m: Move, legal: &[Move]) -> String {
        let mut out = String::with_capacity(8);
        match m.kind {
            MoveKind::CastleKingSide => out.push_str("O-O"),
            MoveKind::CastleQueenSide => out.push_str("O-O-O"),
            _ => {
                if m.piece != PAWN {
                    out.push((LETTERS[usize::from(m.piece)] as char).to_ascii_uppercase());
                    // Another piece of the same kind that can go to the same square: say which this one is, by
                    // file if that settles it, else by rank, else by both.
                    let (mut others, mut same_rank, mut same_file) = (0, 0, 0);
                    for o in legal.iter().filter(|o| o.piece == m.piece && o.to == m.to && o.from != m.from) {
                        others += 1;
                        same_rank += usize::from(rank(o.from) == rank(m.from));
                        same_file += usize::from(file(o.from) == file(m.from));
                    }
                    if others > 0 {
                        let name = square_name(m.from);
                        if same_rank > 0 && same_file > 0 {
                            out.push_str(&name);
                        } else if same_file > 0 {
                            out.push_str(&name[1..]);
                        } else {
                            out.push_str(&name[..1]);
                        }
                    }
                }
                if m.captured != 0 {
                    if m.piece == PAWN {
                        out.push((b'a' + file(m.from)) as char);
                    }
                    out.push('x');
                }
                out.push_str(&square_name(m.to));
                if m.promotion != 0 {
                    out.push('=');
                    out.push((LETTERS[usize::from(m.promotion)] as char).to_ascii_uppercase());
                }
            }
        }
        let next = self.make(m);
        if next.in_check() {
            out.push(if next.legal().is_empty() { '#' } else { '+' });
        }
        out
    }

    /// The legal move a SAN text means. Check marks, "!" and "?" are ignored, "0-0" is read as castling, and a
    /// capture may be written without its "x". Coordinate forms such as "e2e4", "Ng1-f3" and "e7e8q" are read too.
    pub fn find_san(&self, text: &str) -> Option<Move> {
        fn strip(s: &str) -> String {
            let s = s.trim_end_matches(['?', '!']);
            let s = s.strip_suffix(['+', '#']).unwrap_or(s);
            s.replacen('=', "", 1)
        }
        let mut want = strip(text.trim());
        if want == "0-0" {
            want = "O-O".into();
        } else if want == "0-0-0" {
            want = "O-O-O".into();
        }
        let legal = self.legal();
        let sans: Vec<String> = legal.iter().map(|&m| strip(&self.san(m, &legal))).collect();
        if let Some(i) = sans.iter().position(|s| *s == want) {
            return Some(legal[i]);
        }
        if let Some(i) = sans.iter().position(|s| s.replacen('x', "", 1) == want) {
            return Some(legal[i]);
        }
        // [piece] from [x or -] to [promotion]
        let b = want.as_bytes();
        let (kind, rest) = match b.first() {
            Some(&c) if b"PNBRQKpnrqk".contains(&c) && b.len() > 4 => (kind_from(c), &b[1..]),
            _ => (None, b),
        };
        let from = parse_square(rest.get(0..2)?)?;
        let rest = match rest.get(2) {
            Some(b'x' | b'-') => &rest[3..],
            _ => &rest[2..],
        };
        let to = parse_square(rest.get(0..2)?)?;
        let promotion = match rest.get(2) {
            None => None,
            Some(&c) if rest.len() == 3 => Some(kind_from(c).filter(|k| (KNIGHT..=QUEEN).contains(k))?),
            Some(_) => return None,
        };
        legal.into_iter().find(|m| m.from == from && m.to == to && kind.is_none_or(|k| k == m.piece) && promotion.is_none_or(|p| p == m.promotion))
    }
}
