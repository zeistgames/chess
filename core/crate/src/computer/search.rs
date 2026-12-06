// SPDX-License-Identifier: AGPL-3.0-or-later
//! The search. No clocks, no randomness, integers only, so the same position, limits and salt give the same
//! move on every platform. Limits are a depth and a node count; nothing depends on time.
//!
//! Iterative deepening principal-variation alpha-beta with aspiration windows, a fixed-size transposition table
//! (cleared before every search, so a search depends only on its position and history), quiescence search over
//! captures and queen promotions with static exchange pruning, check extension, null-move pruning, reverse
//! futility and futility pruning, late-move pruning and reductions, and move ordering by the table move,
//! captures by static exchange, killer moves, counter moves and history.
use super::board::{FLAG_EP, Position, move_uci};
use super::eval::evaluate;
use super::tables::*;

pub const MATE: i32 = 30000;
const INF: i32 = 32000;
const MATE_BOUND: i32 = MATE - 1000;
const MAX_PLY: usize = 96;
/// Minor pieces equal, so trading one for the other is not a loss.
const SEE_VALUE: [i32; 7] = [0, 100, 325, 325, 500, 975, 20000];
const BOUND_UPPER: i8 = 1;
const BOUND_LOWER: i8 = 2;
const BOUND_EXACT: i8 = 3;

/// The search ran out of nodes.
struct Abort;
type Scored = Result<i32, Abort>;

/// MurmurHash3's 32-bit finalizer, for turning a salt and a move into an even spread of bits.
pub fn mix32(mut h: u32) -> u32 {
    h ^= h >> 16;
    h = h.wrapping_mul(0x85ebca6b);
    h ^= h >> 13;
    h = h.wrapping_mul(0xc2b2ae35);
    h ^= h >> 16;
    h
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub depth: i32,
    pub score: i32,
    pub nodes: i64,
    pub pv: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// 0 when there is no legal move.
    pub mv: i32,
    pub uci: Option<String>,
    /// Centipawns, for the side to move.
    pub score: i32,
    pub depth: i32,
    pub nodes: i64,
    pub pv: Vec<String>,
    /// One line for each finished depth.
    pub info: Vec<Line>,
}
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Plies, up to 64.
    pub depth: i32,
    pub nodes: i64,
    /// For the levels: choose among the moves within `margin` centipawns of the best, by score plus an amount of
    /// up to `noise` drawn from `salt`.
    pub margin: i32,
    pub noise: i32,
    pub salt: u32,
}

pub struct Searcher {
    tt_mask: usize,
    tt_key: Vec<i32>,
    tt_move: Vec<i32>,
    tt_score: Vec<i16>,
    tt_depth: Vec<i8>,
    tt_flag: Vec<i8>,
    moves: Vec<i32>,
    scores: Vec<i32>,
    killers: Vec<i32>,
    history: Vec<i32>,
    counter: Vec<i32>,
    evals: Vec<i16>,
    pv: Vec<i32>,
    pv_len: Vec<usize>,
    prev_move: Vec<i32>,
    /// Static evaluations by position key, so a position met again in the same search is not evaluated twice.
    ev_lo: Vec<i32>,
    ev_hi: Vec<i32>,
    ev_val: Vec<i16>,
    ev_set: Vec<bool>,
    nodes: i64,
    max_nodes: i64,
    root_sp: usize,
}

const EV_SIZE: usize = 1 << 16;

impl Searcher {
    pub fn new(tt_bits: u32) -> Searcher {
        let size = 1usize << tt_bits;
        Searcher {
            tt_mask: size - 1,
            tt_key: vec![0; size],
            tt_move: vec![0; size],
            tt_score: vec![0; size],
            tt_depth: vec![0; size],
            tt_flag: vec![0; size],
            moves: vec![0; MAX_PLY * 256],
            scores: vec![0; MAX_PLY * 256],
            killers: vec![0; MAX_PLY * 2],
            history: vec![0; 2 * 128 * 128],
            counter: vec![0; 16 * 128],
            evals: vec![0; MAX_PLY],
            pv: vec![0; MAX_PLY * MAX_PLY],
            pv_len: vec![0; MAX_PLY],
            prev_move: vec![0; MAX_PLY],
            ev_lo: vec![0; EV_SIZE],
            ev_hi: vec![0; EV_SIZE],
            ev_val: vec![0; EV_SIZE],
            ev_set: vec![false; EV_SIZE],
            nodes: 0,
            max_nodes: 0,
            root_sp: 0,
        }
    }

    fn evaluate(&mut self, p: &Position) -> i32 {
        let i = (p.lo as u32 as usize) & (EV_SIZE - 1);
        if self.ev_set[i] && self.ev_hi[i] == p.hi && self.ev_lo[i] == p.lo {
            return i32::from(self.ev_val[i]);
        }
        let v = evaluate(p);
        self.ev_set[i] = true;
        self.ev_lo[i] = p.lo;
        self.ev_hi[i] = p.hi;
        self.ev_val[i] = v as i16;
        v
    }

    fn clear(&mut self) {
        self.tt_key.fill(0);
        self.tt_move.fill(0);
        self.tt_score.fill(0);
        self.tt_depth.fill(0);
        self.tt_flag.fill(0);
        self.killers.fill(0);
        self.history.fill(0);
        self.counter.fill(0);
        self.ev_set.fill(false);
    }

    /// Searches a position. `on_depth` hears each finished depth.
    pub fn search(&mut self, p: &Position, limits: Limits, on_depth: &mut dyn FnMut(&Line)) -> Found {
        if limits.margin > 0 || limits.noise > 0 {
            // A margin widens the root's scout windows, and a scout can then fail low on a mating move that the
            // plain search, with its own windows, proves. So the plain search runs first, with the same depth and
            // nodes; when it finds a forced mate, its move is played. Otherwise the margin pass runs from a cleared
            // table, exactly as it would alone. The node count is both passes'.
            let plain = self.run(p.clone(), Limits { margin: 0, noise: 0, salt: 0, ..limits }, &mut |_| {});
            if plain.score >= MATE_BOUND {
                return plain;
            }
            let mut r = self.run(p.clone(), limits, on_depth);
            r.nodes += plain.nodes;
            return r;
        }
        self.run(p.clone(), limits, on_depth)
    }

    fn run(&mut self, mut p: Position, limits: Limits, on_depth: &mut dyn FnMut(&Line)) -> Found {
        let Limits { depth, nodes, margin, noise, salt } = limits;
        self.clear();
        self.nodes = 0;
        self.max_nodes = nodes;
        self.root_sp = p.sp();
        let mut root_moves = p.legal_moves();
        let n = root_moves.len();
        if n == 0 {
            return Found { mv: 0, uci: None, score: if p.in_check() { -MATE } else { 0 }, depth: 0, nodes: 0, pv: Vec::new(), info: Vec::new() };
        }
        let mut root_scores = vec![0i32; n];
        let mut exact = vec![false; n];
        // What the last finished depth found: scores, which are exact, the moves in order, depth, pv.
        let mut done: Option<(Vec<i32>, Vec<bool>, Vec<i32>, i32, Vec<String>)> = None;
        let first = root_moves[0];
        let mut info = Vec::new();
        let max_depth = depth.clamp(1, 64);
        let mut prev_score: i32 = 0;
        for d in 1..=max_depth {
            let (mut alpha, mut beta, mut delta) = (-INF, INF, 30);
            if d >= 4 && margin == 0 && prev_score.abs() < MATE_BOUND {
                alpha = prev_score - delta;
                beta = prev_score + delta;
            }
            let mut finished = None;
            loop {
                let Ok(score) = self.root(&mut p, &root_moves, &mut root_scores, &mut exact, d, alpha, beta, margin) else { break };
                if score <= alpha {
                    alpha = (-INF).max(alpha - delta);
                    delta *= 2;
                } else if score >= beta {
                    beta = INF.min(beta + delta);
                    delta *= 2;
                } else {
                    finished = Some(score);
                    break;
                }
                if delta > 600 {
                    alpha = -INF;
                    beta = INF;
                }
            }
            let Some(score) = finished else { break };
            // Order the root moves by score for the next depth: a stable insertion sort.
            for i in 1..n {
                let (m, s, e) = (root_moves[i], root_scores[i], exact[i]);
                let mut j = i;
                while j > 0 && root_scores[j - 1] < s {
                    root_moves[j] = root_moves[j - 1];
                    root_scores[j] = root_scores[j - 1];
                    exact[j] = exact[j - 1];
                    j -= 1;
                }
                root_moves[j] = m;
                root_scores[j] = s;
                exact[j] = e;
            }
            prev_score = score;
            let mut pv: Vec<String> = self.pv[..self.pv_len[0]].iter().map(|&m| move_uci(m)).collect();
            if pv.first() != Some(&move_uci(root_moves[0])) {
                pv = vec![move_uci(root_moves[0])];
            }
            let line = Line { depth: d, score: root_scores[0], nodes: self.nodes, pv: pv.clone() };
            on_depth(&line);
            info.push(line);
            done = Some((root_scores.clone(), exact.clone(), root_moves.clone(), d, pv));
            // A mate found within the depth.
            if score.abs() >= MATE_BOUND && d >= 2 && MATE - score.abs() < d {
                break;
            }
            if n == 1 && d >= 2 {
                break;
            }
        }
        let Some((scores, exact, moves, depth, pv)) = done else {
            return Found { mv: first, uci: Some(move_uci(first)), score: 0, depth: 0, nodes: self.nodes, pv: vec![move_uci(first)], info };
        };
        let mut pick = 0;
        if margin > 0 || noise > 0 {
            // Among the moves whose exact score is within margin of the best, take the highest score plus noise.
            let top = scores[0];
            let mut pick_value = -INF * 2;
            for i in 0..n {
                if i > 0 && (!exact[i] || scores[i] < top - margin) {
                    continue;
                }
                let extra = if noise != 0 { (mix32(salt ^ (moves[i] as u32).wrapping_mul(0x9e3779b1)) % (noise as u32 + 1)) as i32 } else { 0 };
                let v = scores[i] + extra;
                if v > pick_value {
                    pick_value = v;
                    pick = i;
                }
            }
        }
        let best = moves[pick];
        Found { mv: best, uci: Some(move_uci(best)), score: scores[pick], depth, nodes: self.nodes, pv: if pick == 0 { pv } else { vec![move_uci(best)] }, info }
    }

    #[allow(clippy::too_many_arguments)]
    fn root(&mut self, p: &mut Position, moves: &[i32], scores: &mut [i32], exact: &mut [bool], depth: i32, alpha: i32, beta: i32, margin: i32) -> Scored {
        let alpha0 = alpha;
        let mut best = -INF;
        self.pv_len[0] = 0;
        let n = moves.len();
        for i in 0..n {
            let m = moves[i];
            p.make(m);
            self.prev_move[1] = m;
            let s;
            if i == 0 {
                s = -self.negamax(p, depth - 1, -beta, -alpha0, 1, true, true)?;
                exact[0] = s > alpha0 && s < beta;
            } else {
                let lim = alpha0.max(best - margin);
                let mut v = -self.negamax(p, depth - 1, -lim - 1, -lim, 1, false, true)?;
                if v > lim && v < beta {
                    v = -self.negamax(p, depth - 1, -beta, -lim, 1, true, true)?;
                }
                exact[i] = v > lim && v < beta;
                s = v;
            }
            p.unmake();
            scores[i] = s;
            if s > best {
                best = s;
                self.pv[0] = m;
                for k in 1..self.pv_len[1] {
                    self.pv[k] = self.pv[MAX_PLY + k];
                }
                self.pv_len[0] = self.pv_len[1].max(1);
            }
            if s >= beta {
                for k in i + 1..n {
                    scores[k] = -INF;
                    exact[k] = false;
                }
                break;
            }
        }
        Ok(best)
    }

    #[allow(clippy::too_many_arguments)]
    fn negamax(&mut self, p: &mut Position, mut depth: i32, mut alpha: i32, beta: i32, ply: usize, is_pv: bool, allow_null: bool) -> Scored {
        let t = tables();
        self.pv_len[ply] = ply;
        if ply >= MAX_PLY - 1 {
            return Ok(self.evaluate(p));
        }
        self.nodes += 1;
        if self.nodes > self.max_nodes {
            return Err(Abort);
        }
        if p.halfmove >= 100 || p.repeated(self.root_sp) || p.insufficient() {
            return Ok(0);
        }
        // Mate distance pruning.
        let iply = ply as i32;
        let (m_alpha, m_beta) = (alpha.max(-MATE + iply), beta.min(MATE - iply - 1));
        if m_alpha >= m_beta {
            return Ok(m_alpha);
        }
        let in_check = p.in_check();
        if in_check {
            depth += 1;
        }
        if depth <= 0 {
            self.nodes -= 1;
            return self.quiesce(p, alpha, beta, ply);
        }

        let slot = (p.lo as u32 as usize) & self.tt_mask;
        let mut tt_move = 0;
        if self.tt_key[slot] == p.hi && self.tt_flag[slot] != 0 {
            tt_move = self.tt_move[slot];
            if !is_pv && i32::from(self.tt_depth[slot]) >= depth {
                let mut s = i32::from(self.tt_score[slot]);
                if s > MATE_BOUND {
                    s -= iply;
                } else if s < -MATE_BOUND {
                    s += iply;
                }
                let f = self.tt_flag[slot];
                if f == BOUND_EXACT || (f == BOUND_LOWER && s >= beta) || (f == BOUND_UPPER && s <= alpha) {
                    return Ok(s);
                }
            }
        }

        let static_eval = if in_check { -INF } else { self.evaluate(p) };
        self.evals[ply] = static_eval as i16;
        let improving = !in_check && ply >= 2 && static_eval > i32::from(self.evals[ply - 2]);

        if !is_pv && !in_check {
            // Reverse futility: far enough above beta that a quiet move will not bring it back.
            if depth <= 6 && static_eval - 80 * depth + (if improving { 30 } else { 0 }) >= beta && beta.abs() < MATE_BOUND {
                return Ok(static_eval);
            }
            // Null move: if passing still holds beta, a real move will too. Not with only king and pawns.
            if allow_null && depth >= 3 && static_eval >= beta && has_pieces(p, p.side) {
                let r = 3 + depth / 6 + 2.min((static_eval - beta) / 200);
                p.make_null();
                self.prev_move[ply + 1] = 0;
                let s = self.negamax(p, depth - 1 - r, -beta, -beta + 1, ply + 1, false, false);
                p.unmake_null();
                let s = -s?;
                if s >= beta {
                    return Ok(if s >= MATE_BOUND { beta } else { s });
                }
            }
        }

        // Internal iterative reduction: without a table move, a deep node is searched a ply shallower.
        if tt_move == 0 && depth >= 5 {
            depth -= 1;
        }

        let base = ply * 256;
        let n = p.gen_moves(&mut self.moves, base, true);
        self.score_moves(p, base, n, tt_move, ply, false);
        let alpha0 = alpha;
        let (mut best, mut best_move, mut legal, mut quiets_tried) = (-INF, 0, 0, 0);
        let futile = !is_pv && !in_check && depth <= 3 && static_eval + 90 + 100 * depth <= alpha;
        let lmp_limit = 3 + depth * depth * if improving { 2 } else { 1 };
        let prev = self.prev_move[ply];
        for i in base..n {
            let m = self.pick(i, n);
            let quiet = is_quiet(p, m);
            if legal > 0 && quiet && !in_check && best > -MATE_BOUND {
                if futile {
                    continue;
                }
                if !is_pv && depth <= 4 && quiets_tried >= lmp_limit {
                    continue;
                }
            }
            if !p.make(m) {
                p.unmake();
                continue;
            }
            legal += 1;
            if quiet {
                quiets_tried += 1;
            }
            self.prev_move[ply + 1] = m;
            let gives_check = p.in_check();
            let searched = (|| -> Scored {
                if legal == 1 {
                    return Ok(-self.negamax(p, depth - 1, -beta, -alpha, ply + 1, is_pv, true)?);
                }
                let mut r = 0;
                if depth >= 3 && quiet && !in_check && !gives_check && legal > (if is_pv { 3 } else { 2 }) {
                    r = t.lmr[(depth.min(63) * 64 + legal.min(63)) as usize];
                    if is_pv {
                        r -= 1;
                    }
                    if !improving {
                        r += 1;
                    }
                    if m == self.killers[ply * 2] || m == self.killers[ply * 2 + 1] {
                        r -= 1;
                    }
                    let h = self.history[((p.side ^ 1) * 16384 + (m & 16383)) as usize];
                    if h > 4000 {
                        r -= 1;
                    } else if h < -4000 {
                        r += 1;
                    }
                    r = r.max(0);
                    if r > depth - 2 {
                        r = depth - 2;
                    }
                }
                let mut s = -self.negamax(p, depth - 1 - r, -alpha - 1, -alpha, ply + 1, false, true)?;
                if r > 0 && s > alpha {
                    s = -self.negamax(p, depth - 1, -alpha - 1, -alpha, ply + 1, false, true)?;
                }
                if is_pv && s > alpha && s < beta {
                    s = -self.negamax(p, depth - 1, -beta, -alpha, ply + 1, true, true)?;
                }
                Ok(s)
            })();
            p.unmake();
            let s = searched?;
            if s > best {
                best = s;
                best_move = m;
                if s > alpha {
                    alpha = s;
                    if is_pv {
                        let (row, next) = (ply * MAX_PLY, (ply + 1) * MAX_PLY);
                        self.pv[row + ply] = m;
                        for k in ply + 1..self.pv_len[ply + 1] {
                            self.pv[row + k] = self.pv[next + k];
                        }
                        self.pv_len[ply] = self.pv_len[ply + 1];
                    }
                    if s >= beta {
                        if quiet {
                            self.reward(p, m, ply, depth, prev, base, i);
                        }
                        break;
                    }
                }
            }
        }
        if legal == 0 {
            return Ok(if in_check { -MATE + iply } else { 0 });
        }

        let flag = if best >= beta { BOUND_LOWER } else if best > alpha0 { BOUND_EXACT } else { BOUND_UPPER };
        self.tt_key[slot] = p.hi;
        self.tt_move[slot] = best_move;
        self.tt_score[slot] = (if best > MATE_BOUND { best + iply } else if best < -MATE_BOUND { best - iply } else { best }) as i16;
        self.tt_depth[slot] = depth as i8;
        self.tt_flag[slot] = flag;
        Ok(best)
    }

    fn quiesce(&mut self, p: &mut Position, mut alpha: i32, beta: i32, ply: usize) -> Scored {
        self.nodes += 1;
        if self.nodes > self.max_nodes {
            return Err(Abort);
        }
        if ply >= MAX_PLY - 1 {
            return Ok(self.evaluate(p));
        }
        let in_check = p.in_check();
        let mut best;
        if in_check {
            best = -MATE + ply as i32;
        } else {
            best = self.evaluate(p);
            if best >= beta {
                return Ok(best);
            }
            // Even a queen would not help.
            if best + 1100 < alpha {
                return Ok(best);
            }
            if best > alpha {
                alpha = best;
            }
        }
        let base = ply * 256;
        let n = p.gen_moves(&mut self.moves, base, in_check);
        self.score_moves(p, base, n, 0, ply, true);
        let stand = best;
        for i in base..n {
            let m = self.pick(i, n);
            if !in_check {
                let victim = if m >> 17 == FLAG_EP { PAWN } else { p.board[((m >> 7) & 127) as usize] & 7 };
                if (m >> 14) & 7 == 0 && stand + SEE_VALUE[victim as usize] + 150 <= alpha {
                    continue;
                }
                // Loses material by exchange.
                if self.scores[i] < 0 {
                    continue;
                }
            }
            if !p.make(m) {
                p.unmake();
                continue;
            }
            let s = self.quiesce(p, -beta, -alpha, ply + 1);
            p.unmake();
            let s = -s?;
            if s > best {
                best = s;
                if s > alpha {
                    alpha = s;
                    if s >= beta {
                        break;
                    }
                }
            }
        }
        Ok(best)
    }

    /// Move scores: table move first, then winning and even captures and queen promotions by victim and attacker,
    /// then killers, the counter move, quiet moves by history, and captures that lose material last.
    fn score_moves(&mut self, p: &mut Position, base: usize, n: usize, tt_move: i32, ply: usize, captures: bool) {
        let (k1, k2) = (self.killers[ply * 2], self.killers[ply * 2 + 1]);
        let prev = self.prev_move[ply];
        let prev_to = (prev >> 7) & 127;
        let cm = if prev != 0 { self.counter[(p.board[prev_to as usize] * 128 + prev_to) as usize] } else { 0 };
        let hist = p.side * 16384;
        for i in base..n {
            let m = self.moves[i];
            if m == tt_move {
                self.scores[i] = 1 << 30;
                continue;
            }
            let (to, promo) = ((m >> 7) & 127, (m >> 14) & 7);
            let victim = if m >> 17 == FLAG_EP { PAWN } else { p.board[to as usize] & 7 };
            self.scores[i] = if victim != 0 || promo != 0 {
                let attacker = p.board[(m & 127) as usize] & 7;
                let mut s = (1 << 26) + SEE_VALUE[victim as usize] * 16 - attacker + if promo == QUEEN { 9000 } else { 0 };
                if promo != 0 && promo != QUEEN {
                    s = -(1 << 26) + promo;
                } else if victim != 0 && SEE_VALUE[attacker as usize] > SEE_VALUE[victim as usize] && see(p, m) < 0 {
                    s = if captures { -1 } else { -(1 << 25) + SEE_VALUE[victim as usize] };
                }
                s
            } else if m == k1 {
                1 << 24
            } else if m == k2 {
                (1 << 24) - 1
            } else if m == cm {
                (1 << 24) - 2
            } else {
                self.history[(hist + (m & 16383)) as usize]
            };
        }
    }

    fn pick(&mut self, i: usize, n: usize) -> i32 {
        let (mut bi, mut bs) = (i, self.scores[i]);
        for j in i + 1..n {
            if self.scores[j] > bs {
                bs = self.scores[j];
                bi = j;
            }
        }
        if bi != i {
            self.moves.swap(i, bi);
            self.scores[bi] = self.scores[i];
            self.scores[i] = bs;
        }
        self.moves[i]
    }

    /// A quiet move that caused a cutoff: a killer, the counter move to the last move, and more history; the
    /// quiet moves tried before it get less.
    #[allow(clippy::too_many_arguments)]
    fn reward(&mut self, p: &Position, m: i32, ply: usize, depth: i32, prev: i32, base: usize, at: usize) {
        let k = ply * 2;
        if self.killers[k] != m {
            self.killers[k + 1] = self.killers[k];
            self.killers[k] = m;
        }
        if prev != 0 {
            let to = (prev >> 7) & 127;
            self.counter[(p.board[to as usize] * 128 + to) as usize] = m;
        }
        let bonus = 1600.min(depth * depth * 16);
        let side = p.side * 16384;
        let add = |history: &mut Vec<i32>, mm: i32, b: i32| {
            let idx = (side + (mm & 16383)) as usize;
            // b - h * |b| / 16384, cut toward zero.
            let h = i64::from(history[idx]);
            history[idx] += ((i64::from(b) * 16384 - h * i64::from(b.abs())) / 16384) as i32;
        };
        add(&mut self.history, m, bonus);
        for j in base..at {
            let o = self.moves[j];
            if o != m && is_quiet(p, o) {
                add(&mut self.history, o, -bonus);
            }
        }
    }
}

fn has_pieces(p: &Position, side: i32) -> bool {
    let o = side << 3;
    [KNIGHT, BISHOP, ROOK, QUEEN].iter().map(|k| p.count[(k | o) as usize]).sum::<i32>() > 0
}
fn is_quiet(p: &Position, m: i32) -> bool {
    p.board[((m >> 7) & 127) as usize] == 0 && (m >> 14) & 7 == 0 && m >> 17 != FLAG_EP
}

/// Static exchange: the material won or lost by a capture after every recapture on its square, least valuable
/// piece first. The board is restored before returning.
fn see(p: &mut Position, m: i32) -> i32 {
    let (from, to) = (m & 127, (m >> 7) & 127);
    let mut gain = [0i32; 40];
    let mut removed: Vec<(i32, i32)> = Vec::with_capacity(32);
    let mut side = p.side;
    let mut depth = 0usize;
    gain[0] = SEE_VALUE[(p.board[to as usize] & 7) as usize];
    let mut attacker_sq = from;
    let mut attacker_value = SEE_VALUE[(p.board[from as usize] & 7) as usize];
    loop {
        depth += 1;
        gain[depth] = attacker_value - gain[depth - 1];
        removed.push((attacker_sq, p.board[attacker_sq as usize]));
        p.board[attacker_sq as usize] = 0;
        side ^= 1;
        if (-gain[depth - 1]).max(gain[depth]) < 0 {
            break;
        }
        attacker_sq = least_attacker(p, to, side);
        if attacker_sq < 0 {
            break;
        }
        attacker_value = SEE_VALUE[(p.board[attacker_sq as usize] & 7) as usize];
    }
    for &(sq, piece) in removed.iter().rev() {
        p.board[sq as usize] = piece;
    }
    depth -= 1;
    while depth > 0 {
        gain[depth - 1] = -(-gain[depth - 1]).max(gain[depth]);
        depth -= 1;
    }
    gain[0]
}

fn least_attacker(p: &Position, sq: i32, side: i32) -> i32 {
    let c = side << 3;
    let pawn = PAWN | c;
    let spots = if side == 0 { [sq - 15, sq - 17] } else { [sq + 15, sq + 17] };
    for s in spots {
        if s & 0x88 == 0 && p.at(s) == pawn {
            return s;
        }
    }
    for o in N_OFF {
        let s = sq + o;
        if s & 0x88 == 0 && p.at(s) == (KNIGHT | c) {
            return s;
        }
    }
    let (mut best_sq, mut best_kind) = (-1, 7);
    for i in 0..8 {
        let o = if i < 4 { B_OFF[i] } else { R_OFF[i - 4] };
        let mut s = sq + o;
        while s & 0x88 == 0 {
            let v = p.at(s);
            if v != 0 {
                if v >> 3 == side {
                    let kind = v & 7;
                    let ok = kind == QUEEN || if i < 4 { kind == BISHOP } else { kind == ROOK };
                    if ok && kind < best_kind {
                        best_kind = kind;
                        best_sq = s;
                    }
                }
                break;
            }
            s += o;
        }
    }
    if best_sq >= 0 {
        return best_sq;
    }
    for o in K_OFF {
        let s = sq + o;
        if s & 0x88 == 0 && p.at(s) == (KING | c) {
            return s;
        }
    }
    -1
}
