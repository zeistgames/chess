// SPDX-License-Identifier: AGPL-3.0-or-later
//! Material and piece-square values in centipawns, the Zobrist keys, and the small lookup tables. Every number
//! was written for Zeist from a few plain rules (pieces like the center, pawns gain as they advance, the king
//! hides in the middlegame and comes out in the endgame). Built once, the same on every platform.
use std::sync::OnceLock;

pub const PAWN: i32 = 1;
pub const KNIGHT: i32 = 2;
pub const BISHOP: i32 = 3;
pub const ROOK: i32 = 4;
pub const QUEEN: i32 = 5;
pub const KING: i32 = 6;

pub const VALUE_MG: [i32; 7] = [0, 90, 320, 330, 480, 950, 0];
pub const VALUE_EG: [i32; 7] = [0, 110, 300, 320, 530, 980, 0];
/// Phase weight of each piece; 24 with every piece on the board, 0 with only kings and pawns.
pub const PHASE_WEIGHT: [i32; 7] = [0, 0, 1, 1, 2, 4, 0];
pub const PHASE_TOTAL: i32 = 24;

pub const N_OFF: [i32; 8] = [33, 31, 18, 14, -14, -18, -31, -33];
pub const K_OFF: [i32; 8] = [17, 16, 15, 1, -1, -15, -16, -17];
pub const B_OFF: [i32; 4] = [17, 15, -15, -17];
pub const R_OFF: [i32; 4] = [16, 1, -1, -16];

/// The value of a piece of `kind` on file f (0 = a) and rank r (0 = its own back rank), seen from its owner.
fn square(kind: i32, f: i32, r: i32, eg: bool) -> i32 {
    let fc = f.min(7 - f);
    let rc = r.min(7 - r);
    let c = fc + rc; // 0 in a corner, 6 in the center
    let (fu, ru) = (f as usize, r as usize);
    match kind {
        PAWN => {
            if eg {
                return [0, 0, 4, 10, 18, 28, 40, 0][ru];
            }
            let mut v = [0, 0, 2, 6, 12, 22, 35, 0][ru];
            if f == 3 || f == 4 {
                v += [0, -6, 2, 10, 16, 8, 0, 0][ru];
            } else if f == 2 || f == 5 {
                v += [0, 0, 2, 4, 6, 4, 0, 0][ru];
            }
            v
        }
        KNIGHT => {
            if eg {
                c * 6 - 18
            } else {
                c * 7 - 18 + if (3..=5).contains(&r) { 6 } else { 0 } - if r == 0 { 6 } else { 0 }
            }
        }
        BISHOP => {
            if eg {
                c * 4 - 12
            } else {
                c * 4 - 10 + if f == r || f == 7 - r { 6 } else { 0 } - if r == 0 { 4 } else { 0 }
            }
        }
        ROOK => {
            if eg {
                if r == 6 { 10 } else { 0 }
            } else {
                (if r == 6 { 16 } else { 0 }) + (if f == 3 || f == 4 { 4 } else { 0 }) - (if f == 0 || f == 7 { 2 } else { 0 })
            }
        }
        QUEEN => {
            if eg { c * 5 - 15 } else { c * 2 - 6 }
        }
        KING => {
            if eg {
                c * 9 - 27
            } else if r == 0 {
                [12, 20, 10, -5, 0, -5, 20, 12][fu]
            } else if r == 1 {
                [4, 6, -6, -12, -12, -6, 6, 4][fu]
            } else {
                (-70).max(-20 * (r - 1) - 12)
            }
        }
        _ => 0,
    }
}

pub struct Tables {
    /// Material plus square by `piece * 128 + sq`, positive for White's pieces and negative for Black's.
    pub pst_mg: Vec<i32>,
    pub pst_eg: Vec<i32>,
    /// Zobrist keys in two 32-bit halves: piece on square, castling rights, en passant file, side to move.
    pub z_lo: Vec<i32>,
    pub z_hi: Vec<i32>,
    pub zc_lo: [i32; 16],
    pub zc_hi: [i32; 16],
    pub ze_lo: [i32; 8],
    pub ze_hi: [i32; 8],
    pub zs_lo: i32,
    pub zs_hi: i32,
    /// A move from or to a square keeps only the castling rights in its mask.
    pub castle_mask: [i32; 128],
    /// Chebyshev distance between two squares, by their 0x88 difference plus 119.
    pub dist: [i32; 240],
    /// Distance of a square from the center, 0 to 6.
    pub center: [i32; 128],
    pub safety: [i32; 64],
    /// Late-move reductions by `depth * 64 + move number`.
    pub lmr: Vec<i32>,
}

pub fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut pst_mg = vec![0; 16 * 128];
        let mut pst_eg = vec![0; 16 * 128];
        for color in 0..2 {
            for kind in 1..=6 {
                let piece = (kind | (color << 3)) as usize;
                for rank in 0..8 {
                    for f in 0..8 {
                        let sq = (rank * 16 + f) as usize;
                        let r = if color == 0 { rank } else { 7 - rank };
                        let sign = if color == 0 { 1 } else { -1 };
                        pst_mg[piece * 128 + sq] = sign * (VALUE_MG[kind as usize] + square(kind, f, r, false));
                        pst_eg[piece * 128 + sq] = sign * (VALUE_EG[kind as usize] + square(kind, f, r, true));
                    }
                }
            }
        }
        // A fixed xorshift32 stream, drawn in a fixed order.
        let mut zs: u32 = 0x2545f491;
        let mut rand32 = move || {
            zs ^= zs << 13;
            zs ^= zs >> 17;
            zs ^= zs << 5;
            zs as i32
        };
        let (mut z_lo, mut z_hi) = (vec![0; 16 * 128], vec![0; 16 * 128]);
        for i in 0..16 * 128 {
            z_lo[i] = rand32();
            z_hi[i] = rand32();
        }
        let (mut zc_lo, mut zc_hi) = ([0; 16], [0; 16]);
        for i in 0..16 {
            zc_lo[i] = rand32();
            zc_hi[i] = rand32();
        }
        let (mut ze_lo, mut ze_hi) = ([0; 8], [0; 8]);
        for i in 0..8 {
            ze_lo[i] = rand32();
            ze_hi[i] = rand32();
        }
        let zs_lo = rand32();
        let zs_hi = rand32();

        let mut castle_mask = [15; 128];
        castle_mask[0] = 15 & !2;
        castle_mask[7] = 15 & !1;
        castle_mask[4] = 15 & !3;
        castle_mask[112] = 15 & !8;
        castle_mask[119] = 15 & !4;
        castle_mask[116] = 15 & !12;

        let mut dist = [0; 240];
        let mut center = [0; 128];
        for a in 0..128i32 {
            if a & 0x88 != 0 {
                continue;
            }
            let (f, r) = (a & 7, a >> 4);
            center[a as usize] = (3 - f).max(f - 4) + (3 - r).max(r - 4);
            for b in 0..128i32 {
                if b & 0x88 != 0 {
                    continue;
                }
                dist[(a - b + 119) as usize] = ((a & 7) - (b & 7)).abs().max(((a >> 4) - (b >> 4)).abs());
            }
        }
        let mut safety = [0; 64];
        for (w, s) in safety.iter_mut().enumerate() {
            *s = 500.min((w as i32 * w as i32 * 3) >> 1);
        }
        // Integer logarithms in quarters of a bit, so no floating-point function is involved.
        let lg4 = |x: u64| {
            let x4 = x * x * x * x;
            let mut k = 0;
            while k < 30 && x4 >= 1u64 << (k + 1) {
                k += 1;
            }
            k as i32
        };
        let mut lmr = vec![0; 64 * 64];
        for d in 1..64u64 {
            for m in 1..64u64 {
                lmr[(d * 64 + m) as usize] = (lg4(d) * lg4(m) + 56) / 75;
            }
        }
        Tables { pst_mg, pst_eg, z_lo, z_hi, zc_lo, zc_hi, ze_lo, ze_hi, zs_lo, zs_hi, castle_mask, dist, center, safety, lmr }
    })
}
