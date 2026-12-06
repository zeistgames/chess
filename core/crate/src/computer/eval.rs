// SPDX-License-Identifier: AGPL-3.0-or-later
//! The evaluation: a tapered integer score in centipawns, from the side to move.
//!
//! Terms, each with a middlegame and an endgame weight, blended by how much material is left: material and piece
//! squares (kept up to date by the board as moves are made), mobility, king safety (attackers near the king and
//! the pawns in front of it), pawn structure (doubled, isolated, connected and passed pawns), rooks on open files
//! and the seventh rank, the bishop pair, and a little for having the move. Every weight was chosen for Zeist.
use super::board::{Position, WHITE};
use super::tables::*;

const MOB_MG: [i32; 7] = [0, 0, 4, 5, 2, 1, 0];
const MOB_EG: [i32; 7] = [0, 0, 4, 5, 4, 2, 0];
const MOB_BASE: [i32; 7] = [0, 0, 4, 6, 7, 13, 0];
const ATTACK_WEIGHT: [i32; 7] = [0, 0, 2, 2, 3, 5, 0];
const PASSED_MG: [i32; 8] = [0, 4, 8, 14, 26, 44, 70, 0];
const PASSED_EG: [i32; 8] = [0, 10, 16, 28, 48, 80, 125, 0];
const CONNECTED: [i32; 8] = [0, 0, 6, 8, 12, 20, 32, 0];

pub fn evaluate(p: &Position) -> i32 {
    let t = tables();
    let c = |piece: i32| p.count[piece as usize];
    let dist = |a: i32, b: i32| t.dist[(a - b + 119) as usize];
    let (mut mg, mut eg) = (p.mg, p.eg);

    // Pawn files, indexed file + 1 so that files -1 and 8 read as empty.
    let (mut w_min, mut w_max, mut w_cnt) = ([8i32; 10], [-1i32; 10], [0i32; 10]);
    let (mut b_min, mut b_max, mut b_cnt) = ([8i32; 10], [-1i32; 10], [0i32; 10]);
    // One pass over the board: pawn files, and a list of the pawns and of the other pieces (kings left out).
    let (mut pawns, mut np) = ([0i32; 16], 0);
    let (mut pieces, mut nq) = ([0i32; 32], 0);
    for sq in (0..128i32).filter(|s| s & 0x88 == 0) {
        let q = p.board[sq as usize];
        if q == 0 {
            continue;
        }
        let kind = q & 7;
        if kind != PAWN {
            if kind != KING {
                pieces[nq] = sq;
                nq += 1;
            }
            continue;
        }
        pawns[np] = sq;
        np += 1;
        let (f, r) = (((sq & 7) + 1) as usize, sq >> 4);
        if q == PAWN {
            w_cnt[f] += 1;
            w_min[f] = w_min[f].min(r);
            w_max[f] = w_max[f].max(r);
        } else {
            b_cnt[f] += 1;
            b_min[f] = b_min[f].min(r);
            b_max[f] = b_max[f].max(r);
        }
    }

    let (wk, bk) = (p.king[0], p.king[1]);
    // Attacks on the black and white king zones.
    let (mut w_attackers, mut w_weight, mut b_attackers, mut b_weight) = (0, 0, 0, 0);

    for i in 0..np + nq {
        let sq = if i < np { pawns[i] } else { pieces[i - np] };
        let q = p.board[sq as usize];
        let (kind, color) = (q & 7, q >> 3);
        let (f, r) = (sq & 7, sq >> 4);
        if kind == PAWN {
            let fi = (f + 1) as usize;
            if color == WHITE {
                if w_cnt[fi] > 1 && r == w_min[fi] {
                    mg -= 10 * (w_cnt[fi] - 1);
                    eg -= 20 * (w_cnt[fi] - 1);
                }
                if w_cnt[fi - 1] == 0 && w_cnt[fi + 1] == 0 {
                    mg -= 10;
                    eg -= 15;
                } else if p.at(sq - 15) == PAWN || p.at(sq - 17) == PAWN || p.at(sq + 1) == PAWN || p.at(sq - 1) == PAWN {
                    mg += CONNECTED[r as usize];
                    eg += CONNECTED[r as usize];
                }
                if b_max[fi - 1] <= r && b_max[fi] <= r && b_max[fi + 1] <= r {
                    mg += PASSED_MG[r as usize];
                    let mut e = PASSED_EG[r as usize];
                    let front = sq + 16;
                    if r >= 3 {
                        e += (dist(front, bk) * 5 - dist(front, wk) * 2) * (r - 2);
                    }
                    if p.at(front) != 0 {
                        e -= e >> 2;
                    }
                    eg += e;
                }
            } else {
                let rr = 7 - r;
                let black = PAWN | 8;
                if b_cnt[fi] > 1 && r == b_max[fi] {
                    mg += 10 * (b_cnt[fi] - 1);
                    eg += 20 * (b_cnt[fi] - 1);
                }
                if b_cnt[fi - 1] == 0 && b_cnt[fi + 1] == 0 {
                    mg += 10;
                    eg += 15;
                } else if p.at(sq + 15) == black || p.at(sq + 17) == black || p.at(sq + 1) == black || p.at(sq - 1) == black {
                    mg -= CONNECTED[rr as usize];
                    eg -= CONNECTED[rr as usize];
                }
                if w_min[fi - 1] >= r && w_min[fi] >= r && w_min[fi + 1] >= r {
                    mg -= PASSED_MG[rr as usize];
                    let mut e = PASSED_EG[rr as usize];
                    let front = sq - 16;
                    if rr >= 3 {
                        e += (dist(front, wk) * 5 - dist(front, bk) * 2) * (rr - 2);
                    }
                    if p.at(front) != 0 {
                        e -= e >> 2;
                    }
                    eg -= e;
                }
            }
            continue;
        }
        // Mobility: squares not held by own pieces and not covered by enemy pawns. Attacks near the enemy king.
        let enemy_king = if color == WHITE { bk } else { wk };
        let enemy_pawn = if color == WHITE { PAWN | 8 } else { PAWN };
        let (pawn_a, pawn_b) = if color == WHITE { (15, 17) } else { (-15, -17) };
        let covered = |s: i32| ((s + pawn_a) & 0x88 == 0 && p.at(s + pawn_a) == enemy_pawn) || ((s + pawn_b) & 0x88 == 0 && p.at(s + pawn_b) == enemy_pawn);
        let (mut mob, mut zone) = (0, 0);
        if kind == KNIGHT {
            for o in N_OFF {
                let s = sq + o;
                if s & 0x88 != 0 {
                    continue;
                }
                let v = p.board[s as usize];
                if v != 0 && v >> 3 == color {
                    continue;
                }
                if dist(s, enemy_king) <= 1 {
                    zone += 1;
                }
                if !covered(s) {
                    mob += 1;
                }
            }
        } else {
            let start = if kind == ROOK { 4 } else { 0 };
            let end = if kind == BISHOP { 4 } else { 8 };
            for i in start..end {
                let o = if i < 4 { B_OFF[i] } else { R_OFF[i - 4] };
                let mut s = sq + o;
                while s & 0x88 == 0 {
                    let v = p.board[s as usize];
                    if v != 0 && v >> 3 == color {
                        break;
                    }
                    if dist(s, enemy_king) <= 1 {
                        zone += 1;
                    }
                    if !covered(s) {
                        mob += 1;
                    }
                    if v != 0 {
                        break;
                    }
                    s += o;
                }
            }
        }
        let sign = if color == WHITE { 1 } else { -1 };
        let k = kind as usize;
        mg += sign * (mob - MOB_BASE[k]) * MOB_MG[k];
        eg += sign * (mob - MOB_BASE[k]) * MOB_EG[k];
        if zone != 0 {
            if color == WHITE {
                w_attackers += 1;
                w_weight += ATTACK_WEIGHT[k] * zone.min(3);
            } else {
                b_attackers += 1;
                b_weight += ATTACK_WEIGHT[k] * zone.min(3);
            }
        }
        if kind == ROOK {
            let fi = (f + 1) as usize;
            let (own, their) = if color == WHITE { (w_cnt[fi], b_cnt[fi]) } else { (b_cnt[fi], w_cnt[fi]) };
            if own == 0 {
                mg += sign * if their != 0 { 12 } else { 25 };
                eg += sign * if their != 0 { 6 } else { 10 };
            }
            let rr = if color == WHITE { r } else { 7 - r };
            let kr = if color == WHITE { bk >> 4 } else { 7 - (wk >> 4) };
            if rr == 6 && kr == 7 {
                mg += sign * 15;
                eg += sign * 25;
            }
        }
    }

    // King safety, in the middlegame only: attackers near the king, and the pawns in front of it.
    if w_attackers >= 2 && c(QUEEN) != 0 {
        mg += t.safety[w_weight.min(63) as usize];
    }
    if b_attackers >= 2 && c(QUEEN | 8) != 0 {
        mg -= t.safety[b_weight.min(63) as usize];
    }
    mg += shelter(p, wk, 0) - shelter(p, bk, 1);

    if c(BISHOP) >= 2 {
        mg += 30;
        eg += 50;
    }
    if c(BISHOP | 8) >= 2 {
        mg -= 30;
        eg -= 50;
    }

    let phase = p.phase.min(PHASE_TOTAL);
    let mut v = (mg * phase + eg * (PHASE_TOTAL - phase)) / PHASE_TOTAL;

    // Endgames: drive a lone king to the edge; scale down advantages that cannot be turned into a win.
    let (w_pawns, b_pawns) = (c(PAWN), c(PAWN | 8));
    let w_np = c(KNIGHT) * 3 + c(BISHOP) * 3 + c(ROOK) * 5 + c(QUEEN) * 9;
    let b_np = c(KNIGHT | 8) * 3 + c(BISHOP | 8) * 3 + c(ROOK | 8) * 5 + c(QUEEN | 8) * 9;
    let manhattan = ((wk & 7) - (bk & 7)).abs() + ((wk >> 4) - (bk >> 4)).abs();
    if b_pawns == 0 && b_np == 0 && w_np >= 5 {
        v += 10 * t.center[bk as usize] + 4 * (14 - manhattan) + 200;
    } else if w_pawns == 0 && w_np == 0 && b_np >= 5 {
        v -= 10 * t.center[wk as usize] + 4 * (14 - manhattan) + 200;
    }
    if v > 0 && w_pawns == 0 && w_np - b_np <= 3 {
        v >>= 3;
    } else if v < 0 && b_pawns == 0 && b_np - w_np <= 3 {
        v = -((-v) >> 3);
    } else if c(BISHOP) == 1 && c(BISHOP | 8) == 1 && w_np == 3 && b_np == 3 && opposite_bishops(p) {
        v /= 2;
    }

    (if p.side == WHITE { v } else { -v }) + 10
}

fn opposite_bishops(p: &Position) -> bool {
    let (mut w, mut k) = (-1, -1);
    for sq in (0..128i32).filter(|s| s & 0x88 == 0) {
        let q = p.board[sq as usize];
        if q == BISHOP {
            w = ((sq >> 4) + (sq & 7)) & 1;
        } else if q == (BISHOP | 8) {
            k = ((sq >> 4) + (sq & 7)) & 1;
        }
    }
    w != k
}

/// Pawns in front of a king on its first two ranks: a bonus for each, a penalty for each missing one.
fn shelter(p: &Position, k: i32, color: i32) -> i32 {
    let r = k >> 4;
    let rr = if color == WHITE { r } else { 7 - r };
    if rr > 1 {
        return -20;
    }
    let fwd = if color == WHITE { 16 } else { -16 };
    let pawn = PAWN | (color << 3);
    let mut s = 0;
    let f = k & 7;
    for df in -1..=1 {
        let ff = f + df;
        if !(0..=7).contains(&ff) {
            continue;
        }
        let one = k + df + fwd;
        let two = one + fwd;
        if p.at(one) == pawn {
            s += 12;
        } else if p.at(two) == pawn {
            s += 6;
        } else {
            s -= 12;
        }
    }
    s
}
