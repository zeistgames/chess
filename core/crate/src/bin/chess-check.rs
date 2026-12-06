// SPDX-License-Identifier: AGPL-3.0-or-later
//! For the checks. `perft FEN DEPTH` prints a count. `games SEED COUNT PLIES` plays seeded random games and
//! prints, for every position, one JSON line with everything another implementation can be compared against.
use zeist_chess::{Game, Position};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("perft") => {
            let pos = Position::from_fen(&args[1]).expect("a FEN");
            println!("{}", pos.perft(args[2].parse().expect("a depth")));
        }
        Some("games") => {
            let mut seed: u32 = args[1].parse().expect("a seed");
            let mut random = move || {
                seed = seed.wrapping_add(0x6D2B79F5);
                let mut t = (seed ^ (seed >> 15)).wrapping_mul(1 | seed);
                t = (t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t))) ^ t;
                t ^ (t >> 14)
            };
            let (count, plies): (u32, u32) = (args[2].parse().expect("a count"), args[3].parse().expect("plies"));
            for game in 0..count {
                let mut g = Game::new(Position::start());
                for _ in 0..=plies {
                    let pos = *g.position();
                    let legal = pos.legal();
                    let list: Vec<String> = legal
                        .iter()
                        .map(|m| format!("[\"{}\",\"{}\",{},{}]", m.uci(), pos.san(*m, &legal), m.is_capture(), m.castle().map_or("null".into(), |c| format!("\"{c}\""))))
                        .collect();
                    let outcome = g.outcome();
                    println!(
                        "{{\"game\":{game},\"fen\":\"{}\",\"check\":{},\"legal\":[{}],\"outcome\":{},\"last\":{}}}",
                        pos.fen(),
                        pos.in_check(),
                        list.join(","),
                        outcome.map_or("null".into(), |o| format!("[\"{}\",\"{}\"]", o.result(), o.reason.name())),
                        g.moves().last().map_or("null".into(), |p| format!("[\"{}\",\"{}\"]", p.uci, p.san)),
                    );
                    if outcome.is_some() || legal.is_empty() {
                        break;
                    }
                    let m = legal[(random() as usize) % legal.len()];
                    g.play(&m.uci()).expect("a legal move plays");
                }
            }
        }
        // `think` reads lines of "LEVEL SEED move move ..." (level 0 is the full engine at 20,000 nodes, 10 at 1,500,000) and prints
        // the move, score, depth and nodes for each.
        Some("think") => {
            use zeist_chess::computer::{FULL, Level, Searcher, level, think};
            let mut searcher = Searcher::new(18);
            for line in std::io::stdin().lines() {
                let line = line.expect("a line");
                let mut words = line.split_ascii_whitespace();
                let (number, seed): (i32, u32) = (words.next().expect("a level").parse().expect("a level"), words.next().expect("a seed").parse().expect("a seed"));
                let moves: Vec<&str> = words.collect();
                let at = match number {
                    0 => Level { nodes: 20000, ..FULL },
                    10 => Level { nodes: 1500000, ..FULL },
                    n => level(n),
                };
                let r = think(&mut searcher, zeist_chess::START_FEN, &moves, at, seed, &mut |_| {}).expect("a legal game");
                println!("{} {} {} {}", r.uci.unwrap_or("none".into()), r.score, r.depth, r.nodes);
            }
        }
        // `uci` answers UCI lines from standard input; `rules` answers one rules request a line.
        Some("uci") => {
            let mut uci = zeist_chess::uci::Uci::default();
            for line in std::io::stdin().lines() {
                uci.handle(&line.expect("a line"), &mut |out| println!("{out}"));
            }
        }
        Some("rules") => {
            for line in std::io::stdin().lines() {
                println!("{}", zeist_chess::wasm::rules(&line.expect("a line")));
            }
        }
        Some("perft-computer") => {
            let mut p = zeist_chess::computer::Position::from_fen(&args[1]).expect("a FEN");
            println!("{}", p.perft(args[2].parse().expect("a depth")));
        }
        _ => eprintln!("usage: chess-check perft FEN DEPTH | perft-computer FEN DEPTH | games SEED COUNT PLIES | think"),
    }
}
