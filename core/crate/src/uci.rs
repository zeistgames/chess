// SPDX-License-Identifier: AGPL-3.0-or-later
//! UCI for the Zeist chess computer, one line in and lines out.
//!
//! Options: Level 1 to 10 (default 10) and Seed (default 0). Levels 1 to 8 are Zeist's own. Levels 9 and 10 are
//! the full engine, every move its best; they differ only in the node limit the app sends. No clock is read:
//!   go nodes N    searches N nodes at the level's choice rules
//!   go depth N    searches to depth N
//!   go            (with or without clock fields, which are ignored) uses the level's own fixed budget
//! The seed for a move is mixed with the number of moves given after `position`, so the same position, moves,
//! level and seed always give the same bestmove.
use crate::computer::{self, FULL, Limits, MATE, Position, Searcher};
use crate::START_FEN;

pub struct Uci {
    level: i32,
    seed: u32,
    start: String,
    moves: Vec<String>,
    searcher: Searcher,
}
impl Default for Uci {
    fn default() -> Self {
        Uci { level: 10, seed: 0, start: START_FEN.into(), moves: Vec::new(), searcher: Searcher::new(18) }
    }
}

/// What JavaScript's Number makes of a decimal word, as far as this protocol needs it.
fn number(word: Option<&&str>) -> f64 {
    word.and_then(|w| w.parse::<f64>().ok()).filter(|n| n.is_finite()).unwrap_or(f64::NAN)
}
/// JavaScript's `x | 0`.
fn int(n: f64) -> i32 {
    if n.is_finite() { (n.trunc() as i64).rem_euclid(1 << 32) as u32 as i32 } else { 0 }
}

impl Uci {
    /// Handles one line. Every answer goes to `post`, one line a call.
    pub fn handle(&mut self, line: &str, post: &mut dyn FnMut(&str)) {
        let words: Vec<&str> = line.split_ascii_whitespace().collect();
        match words.first().copied() {
            Some("uci") => {
                post("id name Zeist 1.2");
                post("id author Amrith");
                post("option name Level type spin default 10 min 1 max 10");
                post("option name Seed type spin default 0 min 0 max 4294967295");
                post("uciok");
            }
            Some("isready") => post("readyok"),
            Some("ucinewgame") => {
                self.start = START_FEN.into();
                self.moves.clear();
            }
            Some("setoption") => {
                let at = |word: &str| words.iter().position(|w| *w == word);
                let from = at("name").map_or(0, |i| i + 1);
                let to = at("value").filter(|&i| i > 0).unwrap_or(words.len());
                let name = words.get(from..to).unwrap_or(&[]).join(" ").to_lowercase();
                let value = number(words.get(at("value").map_or(0, |i| i + 1)));
                if name == "level" && value.is_finite() {
                    self.level = int(value).clamp(1, 10);
                } else if name == "seed" && value.is_finite() {
                    self.seed = int(value) as u32;
                } else {
                    post(&format!("info string unknown option {name}"));
                }
            }
            Some("position") => self.position(&words, post),
            Some("go") => self.go(&words, post),
            _ => {}
        }
    }

    fn position(&mut self, words: &[&str], post: &mut dyn FnMut(&str)) {
        let mut i = 1;
        let start = match words.get(i).copied() {
            Some("startpos") => {
                i += 1;
                START_FEN.to_string()
            }
            Some("fen") => {
                let fen = words[(i + 1).min(words.len())..(i + 7).min(words.len())].join(" ");
                if Position::from_fen(&fen).is_none() {
                    post("info string illegal fen");
                    return;
                }
                i += 7;
                while i < words.len() && words[i] != "moves" {
                    i += 1;
                }
                fen
            }
            _ => return,
        };
        let mut moves = Vec::new();
        if words.get(i) == Some(&"moves") {
            let mut p = Position::from_fen(&start).expect("checked above");
            for text in &words[i + 1..] {
                let m = p.parse_uci(text);
                if m == 0 {
                    post(&format!("info string illegal move {text}"));
                    break;
                }
                p.make(m);
                moves.push(text.to_string());
            }
        }
        self.start = start;
        self.moves = moves;
    }

    fn go(&mut self, words: &[&str], post: &mut dyn FnMut(&str)) {
        let mut level = if self.level > 8 { FULL } else { computer::level(self.level) };
        let after = |word: &str| words.iter().position(|w| *w == word).filter(|&i| i > 0).map(|i| number(words.get(i + 1)));
        if let Some(depth) = after("depth") {
            level.depth = int(depth).clamp(1, 64);
            level.nodes = 1_000_000_000;
        }
        if let Some(nodes) = after("nodes") {
            level.nodes = i64::from(int(nodes).max(1));
        }
        let moves: Vec<&str> = self.moves.iter().map(String::as_str).collect();
        let Ok(p) = computer::position_of(&self.start, &moves) else { return };
        let limits = Limits { depth: level.depth, nodes: level.nodes, margin: level.margin, noise: level.noise, salt: computer::move_salt(self.seed, moves.len() as u32) };
        let found = self.searcher.search(&p, limits, &mut |x| {
            let score = if x.score.abs() >= MATE - 1000 {
                format!("mate {}", if x.score > 0 { (MATE - x.score + 1) >> 1 } else { -((MATE + x.score) >> 1) })
            } else {
                format!("cp {}", x.score)
            };
            post(&format!("info depth {} score {} nodes {} pv {}", x.depth, score, x.nodes, x.pv.join(" ")));
        });
        post(&format!("bestmove {}", found.uci.as_deref().unwrap_or("0000")));
    }
}
