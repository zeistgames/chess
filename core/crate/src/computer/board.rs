// SPDX-License-Identifier: AGPL-3.0-or-later
//! The computer's own board: a position it can make moves on and take them back, with the running material
//! score and position key the search needs. Integers only.
//!
//! Squares are 0x88 from a1: sq = rank * 16 + file, a1 = 0, h8 = 119. A piece is kind | color << 3 (color 0
//! White, 1 Black). A move is from | to << 7 | promotion kind << 14 | flag << 17, flag 0 plain, 1 double pawn
//! push, 2 en passant, 3 castling. The order moves are generated in is part of how the computer plays.
use super::tables::*;

pub const WHITE: i32 = 0;
pub const BLACK: i32 = 1;
pub const FLAG_DOUBLE: i32 = 1;
pub const FLAG_EP: i32 = 2;
pub const FLAG_CASTLE: i32 = 3;

fn mk(from: i32, to: i32, promo: i32, flag: i32) -> i32 {
    from | (to << 7) | (promo << 14) | (flag << 17)
}
pub fn sq_name(sq: i32) -> String {
    format!("{}{}", (b'a' + (sq & 7) as u8) as char, (sq >> 4) + 1)
}
pub fn sq_parse(s: &[u8]) -> i32 {
    match s {
        [f @ b'a'..=b'h', r @ b'1'..=b'8'] => i32::from(r - b'1') * 16 + i32::from(f - b'a'),
        _ => -1,
    }
}
pub fn move_uci(m: i32) -> String {
    let promo = ["", "", "n", "b", "r", "q", "", ""][((m >> 14) & 7) as usize];
    sq_name(m & 127) + &sq_name((m >> 7) & 127) + promo
}

struct Undo {
    mv: i32,
    cap: i32,
    castle: i32,
    ep: i32,
    half: i32,
    mg: i32,
    eg: i32,
    phase: i32,
    lo: i32,
    hi: i32,
}

pub struct Position {
    pub board: [i32; 128],
    pub side: i32,
    pub castle: i32,
    /// The en passant target square, set only when a pawn could take there; else -1.
    pub ep: i32,
    pub halfmove: i32,
    pub fullmove: i32,
    pub king: [i32; 2],
    /// Pieces on the board by piece code.
    pub count: [i32; 16],
    /// Material and square values, White minus Black.
    pub mg: i32,
    pub eg: i32,
    pub phase: i32,
    pub lo: i32,
    pub hi: i32,
    /// The key of every position since the root of the history; the last is the current one.
    hist: Vec<(i32, i32)>,
    undo: Vec<Undo>,
}

impl Clone for Position {
    /// A copy to search on: the same position and earlier keys, with nothing to take back.
    fn clone(&self) -> Self {
        Position { hist: self.hist.clone(), undo: Vec::new(), ..*self }
    }
}

impl Position {
    /// The piece on a square, or 0 for an empty square or any number that is not a square.
    pub fn at(&self, sq: i32) -> i32 {
        if (0..128).contains(&sq) { self.board[sq as usize] } else { 0 }
    }
    /// How many positions deep the history is.
    pub fn sp(&self) -> usize {
        self.hist.len() - 1
    }

    fn put(&mut self, piece: i32, sq: i32) {
        let t = tables();
        let i = (piece * 128 + sq) as usize;
        self.board[sq as usize] = piece;
        self.count[piece as usize] += 1;
        self.mg += t.pst_mg[i];
        self.eg += t.pst_eg[i];
        self.phase += PHASE_WEIGHT[(piece & 7) as usize];
        self.lo ^= t.z_lo[i];
        self.hi ^= t.z_hi[i];
        if piece & 7 == KING {
            self.king[(piece >> 3) as usize] = sq;
        }
    }

    /// A position from FEN, or None if it is not a legal position.
    pub fn from_fen(fen: &str) -> Option<Position> {
        let t = tables();
        let mut p = Position {
            board: [0; 128],
            side: WHITE,
            castle: 0,
            ep: -1,
            halfmove: 0,
            fullmove: 1,
            king: [0; 2],
            count: [0; 16],
            mg: 0,
            eg: 0,
            phase: 0,
            lo: 0,
            hi: 0,
            hist: Vec::new(),
            undo: Vec::new(),
        };
        let parts: Vec<&str> = fen.split_ascii_whitespace().collect();
        if parts.len() < 4 || parts.len() > 6 {
            return None;
        }
        let rows: Vec<&str> = parts[0].split('/').collect();
        if rows.len() != 8 {
            return None;
        }
        for (i, row) in rows.iter().enumerate() {
            let rank = 7 - i as i32;
            let mut f = 0;
            for ch in row.bytes() {
                if (b'1'..=b'8').contains(&ch) {
                    f += i32::from(ch - b'0');
                    continue;
                }
                let kind = b"pnbrqk".iter().position(|&l| l == ch.to_ascii_lowercase())? as i32;
                if f > 7 {
                    return None;
                }
                p.put((kind + 1) | if ch.is_ascii_lowercase() { 8 } else { 0 }, rank * 16 + f);
                f += 1;
            }
            if f != 8 {
                return None;
            }
        }
        if p.count[KING as usize] != 1 || p.count[(KING | 8) as usize] != 1 {
            return None;
        }
        for f in 0..8 {
            if p.board[f] & 7 == PAWN || p.board[112 + f] & 7 == PAWN {
                return None;
            }
        }
        p.side = match parts[1] {
            "w" => WHITE,
            "b" => BLACK,
            _ => return None,
        };
        if parts[2] != "-" {
            for ch in parts[2].bytes() {
                p.castle |= match ch {
                    b'K' => 1,
                    b'Q' => 2,
                    b'k' => 4,
                    b'q' => 8,
                    _ => return None,
                };
            }
        }
        // Keep only the rights the king and rook are still placed for.
        let b = &p.board;
        let mut castle = p.castle;
        if b[4] != KING {
            castle &= !3;
        }
        if b[7] != ROOK {
            castle &= !1;
        }
        if b[0] != ROOK {
            castle &= !2;
        }
        if b[116] != (KING | 8) {
            castle &= !12;
        }
        if b[119] != (ROOK | 8) {
            castle &= !4;
        }
        if b[112] != (ROOK | 8) {
            castle &= !8;
        }
        p.castle = castle;
        p.lo ^= t.zc_lo[castle as usize];
        p.hi ^= t.zc_hi[castle as usize];
        if parts[3] != "-" {
            let e = sq_parse(parts[3].as_bytes());
            if e < 0 || (e >> 4) != if p.side == WHITE { 5 } else { 2 } {
                return None;
            }
            p.set_ep(e);
        }
        p.halfmove = match parts.get(4) {
            Some(s) => s.parse().ok().filter(|&n: &i32| n >= 0)?,
            None => 0,
        };
        p.fullmove = match parts.get(5) {
            Some(s) => s.parse().ok().filter(|&n: &i32| n >= 1)?,
            None => 1,
        };
        if p.side == BLACK {
            p.lo ^= t.zs_lo;
            p.hi ^= t.zs_hi;
        }
        // The side not to move may not be in check.
        if p.attacked(p.king[(p.side ^ 1) as usize], p.side) {
            return None;
        }
        p.hist.push((p.lo, p.hi));
        Some(p)
    }

    /// Sets the en passant square only if a pawn of the side to move stands next to the pawn that just moved.
    fn set_ep(&mut self, e: i32) {
        let t = tables();
        let pawn_sq = if self.side == WHITE { e - 16 } else { e + 16 };
        let mine = PAWN | (self.side << 3);
        if self.at(pawn_sq) != (PAWN | ((self.side ^ 1) << 3)) {
            return;
        }
        if ((pawn_sq - 1) & 0x88 == 0 && self.at(pawn_sq - 1) == mine) || ((pawn_sq + 1) & 0x88 == 0 && self.at(pawn_sq + 1) == mine) {
            self.ep = e;
            self.lo ^= t.ze_lo[(e & 7) as usize];
            self.hi ^= t.ze_hi[(e & 7) as usize];
        }
    }

    /// Is sq attacked by a piece of color `by`?
    pub fn attacked(&self, sq: i32, by: i32) -> bool {
        let c = by << 3;
        if by == WHITE {
            if ((sq - 15) & 0x88 == 0 && self.at(sq - 15) == PAWN) || ((sq - 17) & 0x88 == 0 && self.at(sq - 17) == PAWN) {
                return true;
            }
        } else if ((sq + 15) & 0x88 == 0 && self.at(sq + 15) == (PAWN | 8)) || ((sq + 17) & 0x88 == 0 && self.at(sq + 17) == (PAWN | 8)) {
            return true;
        }
        for o in N_OFF {
            let t = sq + o;
            if t & 0x88 == 0 && self.at(t) == (KNIGHT | c) {
                return true;
            }
        }
        for o in K_OFF {
            let t = sq + o;
            if t & 0x88 == 0 && self.at(t) == (KING | c) {
                return true;
            }
        }
        let (bi, qu, ro) = (BISHOP | c, QUEEN | c, ROOK | c);
        for (offs, slider) in [(B_OFF, bi), (R_OFF, ro)] {
            for o in offs {
                let mut t = sq + o;
                while t & 0x88 == 0 {
                    let p = self.at(t);
                    if p != 0 {
                        if p == slider || p == qu {
                            return true;
                        }
                        break;
                    }
                    t += o;
                }
            }
        }
        false
    }
    pub fn in_check(&self) -> bool {
        self.attacked(self.king[self.side as usize], self.side ^ 1)
    }

    /// Writes pseudo-legal moves into list from index n and returns the new end. With `all` false: only captures
    /// and queen promotions (for the quiescence search).
    pub fn gen_moves(&self, list: &mut [i32], mut n: usize, all: bool) -> usize {
        let b = &self.board;
        let us = self.side;
        let them = us ^ 1;
        let mut push = |m: i32| {
            list[n] = m;
            n += 1;
        };
        let mut sq = 0i32;
        while sq < 128 {
            if sq & 8 != 0 {
                sq += 8;
                continue;
            }
            let here = sq;
            sq += 1;
            let p = b[here as usize];
            if p == 0 || p >> 3 != us {
                continue;
            }
            let kind = p & 7;
            let sq = here;
            if kind == PAWN {
                let fwd = if us == WHITE { 16 } else { -16 };
                let rank = sq >> 4;
                let last = rank == if us == WHITE { 6 } else { 1 };
                let t = sq + fwd;
                if self.at(t) == 0 {
                    if last {
                        push(mk(sq, t, QUEEN, 0));
                        if all {
                            push(mk(sq, t, KNIGHT, 0));
                            push(mk(sq, t, ROOK, 0));
                            push(mk(sq, t, BISHOP, 0));
                        }
                    } else if all {
                        push(mk(sq, t, 0, 0));
                        if rank == (if us == WHITE { 1 } else { 6 }) && self.at(t + fwd) == 0 {
                            push(mk(sq, t + fwd, 0, FLAG_DOUBLE));
                        }
                    }
                }
                for k in [-1, 1] {
                    let c = t + k;
                    if c & 0x88 != 0 {
                        continue;
                    }
                    let q = self.at(c);
                    if q != 0 && q >> 3 == them {
                        if last {
                            push(mk(sq, c, QUEEN, 0));
                            if all {
                                push(mk(sq, c, KNIGHT, 0));
                                push(mk(sq, c, ROOK, 0));
                                push(mk(sq, c, BISHOP, 0));
                            }
                        } else {
                            push(mk(sq, c, 0, 0));
                        }
                    } else if c == self.ep {
                        push(mk(sq, c, 0, FLAG_EP));
                    }
                }
            } else if kind == KNIGHT || kind == KING {
                let offs = if kind == KNIGHT { N_OFF } else { K_OFF };
                for o in offs {
                    let t = sq + o;
                    if t & 0x88 != 0 {
                        continue;
                    }
                    let q = b[t as usize];
                    if q == 0 {
                        if all {
                            push(mk(sq, t, 0, 0));
                        }
                    } else if q >> 3 == them {
                        push(mk(sq, t, 0, 0));
                    }
                }
                if kind == KING && all && self.castle != 0 {
                    self.gen_castles(&mut push, sq);
                }
            } else {
                let start = if kind == ROOK { 4 } else { 0 };
                let end = if kind == BISHOP { 4 } else { 8 };
                for i in start..end {
                    let o = if i < 4 { B_OFF[i] } else { R_OFF[i - 4] };
                    let mut t = sq + o;
                    while t & 0x88 == 0 {
                        let q = b[t as usize];
                        if q == 0 {
                            if all {
                                push(mk(sq, t, 0, 0));
                            }
                        } else {
                            if q >> 3 == them {
                                push(mk(sq, t, 0, 0));
                            }
                            break;
                        }
                        t += o;
                    }
                }
            }
        }
        n
    }

    fn gen_castles(&self, push: &mut dyn FnMut(i32), k: i32) {
        let b = &self.board;
        let them = self.side ^ 1;
        if self.side == WHITE {
            if k != 4 {
                return;
            }
            if self.castle & 1 != 0 && b[5] == 0 && b[6] == 0 && b[7] == ROOK && !self.attacked(4, them) && !self.attacked(5, them) && !self.attacked(6, them) {
                push(mk(4, 6, 0, FLAG_CASTLE));
            }
            if self.castle & 2 != 0 && b[3] == 0 && b[2] == 0 && b[1] == 0 && b[0] == ROOK && !self.attacked(4, them) && !self.attacked(3, them) && !self.attacked(2, them) {
                push(mk(4, 2, 0, FLAG_CASTLE));
            }
        } else {
            if k != 116 {
                return;
            }
            let rook = ROOK | 8;
            if self.castle & 4 != 0 && b[117] == 0 && b[118] == 0 && b[119] == rook && !self.attacked(116, them) && !self.attacked(117, them) && !self.attacked(118, them) {
                push(mk(116, 118, 0, FLAG_CASTLE));
            }
            if self.castle & 8 != 0 && b[115] == 0 && b[114] == 0 && b[113] == 0 && b[112] == rook && !self.attacked(116, them) && !self.attacked(115, them) && !self.attacked(114, them) {
                push(mk(116, 114, 0, FLAG_CASTLE));
            }
        }
    }

    fn shift(&mut self, piece: i32, from: i32, to: i32) {
        let t = tables();
        let i = (piece * 128) as usize;
        let (f, d) = (from as usize, to as usize);
        self.board[d] = piece;
        self.board[f] = 0;
        self.mg += t.pst_mg[i + d] - t.pst_mg[i + f];
        self.eg += t.pst_eg[i + d] - t.pst_eg[i + f];
        self.lo ^= t.z_lo[i + f] ^ t.z_lo[i + d];
        self.hi ^= t.z_hi[i + f] ^ t.z_hi[i + d];
    }
    fn remove(&mut self, piece: i32, sq: i32) {
        let t = tables();
        let i = (piece * 128 + sq) as usize;
        self.board[sq as usize] = 0;
        self.count[piece as usize] -= 1;
        self.mg -= t.pst_mg[i];
        self.eg -= t.pst_eg[i];
        self.phase -= PHASE_WEIGHT[(piece & 7) as usize];
        self.lo ^= t.z_lo[i];
        self.hi ^= t.z_hi[i];
    }

    /// Makes a pseudo-legal move. Returns false if it leaves the mover's king in check; take it back with
    /// `unmake` either way.
    pub fn make(&mut self, m: i32) -> bool {
        let t = tables();
        let (from, to, promo, flag) = (m & 127, (m >> 7) & 127, (m >> 14) & 7, m >> 17);
        let us = self.side;
        let p = self.board[from as usize];
        let mut undo = Undo { mv: m, cap: 0, castle: self.castle, ep: self.ep, half: self.halfmove, mg: self.mg, eg: self.eg, phase: self.phase, lo: self.lo, hi: self.hi };
        let cap;
        if flag == FLAG_EP {
            let cs = if us == WHITE { to - 16 } else { to + 16 };
            cap = self.board[cs as usize];
            self.remove(cap, cs);
        } else {
            cap = self.board[to as usize];
            if cap != 0 {
                self.remove(cap, to);
            }
        }
        undo.cap = cap;
        self.undo.push(undo);
        self.shift(p, from, to);
        if promo != 0 {
            self.remove(p, to);
            self.put(promo | (us << 3), to);
        }
        if p & 7 == KING {
            self.king[us as usize] = to;
            if flag == FLAG_CASTLE {
                let rook = ROOK | (us << 3);
                if to > from {
                    self.shift(rook, from + 3, from + 1);
                } else {
                    self.shift(rook, from - 4, from - 1);
                }
            }
        }
        let nc = self.castle & t.castle_mask[from as usize] & t.castle_mask[to as usize];
        if nc != self.castle {
            self.lo ^= t.zc_lo[self.castle as usize] ^ t.zc_lo[nc as usize];
            self.hi ^= t.zc_hi[self.castle as usize] ^ t.zc_hi[nc as usize];
            self.castle = nc;
        }
        if self.ep >= 0 {
            self.lo ^= t.ze_lo[(self.ep & 7) as usize];
            self.hi ^= t.ze_hi[(self.ep & 7) as usize];
            self.ep = -1;
        }
        self.halfmove = if cap != 0 || p & 7 == PAWN { 0 } else { self.halfmove + 1 };
        if us == BLACK {
            self.fullmove += 1;
        }
        self.side = us ^ 1;
        self.lo ^= t.zs_lo;
        self.hi ^= t.zs_hi;
        if flag == FLAG_DOUBLE {
            self.set_ep((from + to) >> 1);
        }
        self.hist.push((self.lo, self.hi));
        !self.attacked(self.king[us as usize], us ^ 1)
    }

    pub fn unmake(&mut self) {
        self.hist.pop();
        let u = self.undo.pop().expect("a move to take back");
        let m = u.mv;
        let (from, to, promo, flag) = (m & 127, (m >> 7) & 127, (m >> 14) & 7, m >> 17);
        let us = self.side ^ 1;
        self.side = us;
        let mut p = self.board[to as usize];
        if promo != 0 {
            self.count[p as usize] -= 1;
            p = PAWN | (us << 3);
            self.count[p as usize] += 1;
        }
        self.board[from as usize] = p;
        self.board[to as usize] = 0;
        if p & 7 == KING {
            self.king[us as usize] = from;
            if flag == FLAG_CASTLE {
                let rook = ROOK | (us << 3);
                if to > from {
                    self.board[(from + 3) as usize] = rook;
                    self.board[(from + 1) as usize] = 0;
                } else {
                    self.board[(from - 4) as usize] = rook;
                    self.board[(from - 1) as usize] = 0;
                }
            }
        }
        if u.cap != 0 {
            let cs = if flag == FLAG_EP { if us == WHITE { to - 16 } else { to + 16 } } else { to };
            self.board[cs as usize] = u.cap;
            self.count[u.cap as usize] += 1;
        }
        if us == BLACK {
            self.fullmove -= 1;
        }
        self.castle = u.castle;
        self.ep = u.ep;
        self.halfmove = u.half;
        self.mg = u.mg;
        self.eg = u.eg;
        self.phase = u.phase;
        self.lo = u.lo;
        self.hi = u.hi;
    }

    /// Passing the turn, for the search's null-move test. The move counter is reset so repetition checks stop
    /// here.
    pub fn make_null(&mut self) {
        let t = tables();
        self.undo.push(Undo { mv: 0, cap: 0, castle: self.castle, ep: self.ep, half: self.halfmove, mg: self.mg, eg: self.eg, phase: self.phase, lo: self.lo, hi: self.hi });
        if self.ep >= 0 {
            self.lo ^= t.ze_lo[(self.ep & 7) as usize];
            self.hi ^= t.ze_hi[(self.ep & 7) as usize];
            self.ep = -1;
        }
        self.side ^= 1;
        self.lo ^= t.zs_lo;
        self.hi ^= t.zs_hi;
        self.halfmove = 0;
        self.hist.push((self.lo, self.hi));
    }
    pub fn unmake_null(&mut self) {
        self.hist.pop();
        let u = self.undo.pop().expect("a pass to take back");
        self.side ^= 1;
        self.ep = u.ep;
        self.halfmove = u.half;
        self.lo = u.lo;
        self.hi = u.hi;
    }

    /// For the search: is this position a draw by repetition? A position seen before at or after `root` (inside
    /// the search) counts at once; one seen only before the search must have been seen twice there.
    pub fn repeated(&self, root: usize) -> bool {
        let sp = self.sp() as i64;
        let stop = sp - i64::from(self.halfmove);
        let mut before = 0;
        let mut i = sp - 2;
        while i >= stop && i >= 0 {
            if self.hist[i as usize] == (self.lo, self.hi) {
                if i as usize >= root {
                    return true;
                }
                before += 1;
                if before == 2 {
                    return true;
                }
            }
            i -= 2;
        }
        false
    }

    /// Neither side can ever mate: no pawns, rooks or queens, and either at most one minor piece in all, or only
    /// bishops, all on squares of one color.
    pub fn insufficient(&self) -> bool {
        let c = |piece: i32| self.count[piece as usize];
        if c(PAWN) + c(PAWN | 8) + c(ROOK) + c(ROOK | 8) + c(QUEEN) + c(QUEEN | 8) != 0 {
            return false;
        }
        let minors = c(KNIGHT) + c(KNIGHT | 8) + c(BISHOP) + c(BISHOP | 8);
        if minors <= 1 {
            return true;
        }
        if c(KNIGHT) + c(KNIGHT | 8) != 0 {
            return false;
        }
        let (mut light, mut dark) = (0, 0);
        for sq in (0..128i32).filter(|s| s & 0x88 == 0) {
            if self.board[sq as usize] & 7 == BISHOP {
                if ((sq >> 4) + (sq & 7)) & 1 != 0 { light += 1 } else { dark += 1 }
            }
        }
        light == 0 || dark == 0
    }

    /// Every legal move, in generation order.
    pub fn legal_moves(&mut self) -> Vec<i32> {
        let mut list = [0i32; 256];
        let n = self.gen_moves(&mut list, 0, true);
        let mut out = Vec::with_capacity(n);
        for &m in &list[..n] {
            if self.make(m) {
                out.push(m);
            }
            self.unmake();
        }
        out
    }
    /// The legal move written in UCI text, or 0.
    pub fn parse_uci(&mut self, text: &str) -> i32 {
        self.legal_moves().into_iter().find(|&m| move_uci(m) == text).unwrap_or(0)
    }

    /// Keeps only the history since the last capture or pawn move, which is all repetition can reach.
    pub fn trim_history(&mut self) {
        let keep = self.halfmove.max(0) as usize;
        if self.sp() > keep {
            let drop = self.sp() - keep;
            self.hist.drain(..drop);
        }
        self.undo.clear();
    }
    pub fn perft(&mut self, depth: u32) -> u64 {
        if depth == 0 {
            return 1;
        }
        let mut list = [0i32; 256];
        let n = self.gen_moves(&mut list, 0, true);
        let mut total = 0;
        for &m in &list[..n] {
            if self.make(m) {
                total += self.perft(depth - 1);
            }
            self.unmake();
        }
        total
    }
}
