// SPDX-License-Identifier: AGPL-3.0-or-later
//! The crate as a WebAssembly module with plain exports. A host writes a request as UTF-8 into memory it got
//! from `zc_alloc`, calls `zc_rules` or `zc_uci`, and frees it with `zc_free`. `zc_rules` leaves its answer, one
//! JSON value, at `zc_result_ptr` for `zc_result_len` bytes until the next call. `zc_uci` takes one UCI line and
//! hands each line of its answer to the host's `zc_post` as it is produced.
//!
//! Requests to `zc_rules`, the first word the verb, the rest after one space:
//!   open FEN            a game from a position            {"id":N,"snap":S} or {"error":"fen"}
//!   play ID UCI         plays a move                      {"move":{"uci","san"},"snap":S} or {"move":null}
//!   san ID TEXT         plays a move written in SAN       the same
//!   undo ID             takes the last move back          the same
//!   close ID            forgets a game                    {}
//!   read TEXT           a pasted FEN or PGN               see `read`
//!   attacks FEN         what each piece attacks           {"squares":[null or {"attacks":[..],"rays":[[..]]}, x64]}
//!   reach FEN           where each piece could go          {"squares":[[..], x64]} on an open board (moves entered early)
//!   canmate FEN         who could still give mate          {"w":bool,"b":bool}
//!   audit FEN           what the FEN said that was dropped {"castling":"Kq","enPassant":null|"no-pawn"|"no-taker",
//!                                                           "counts":null|{"side":"w","problem":"pieces"}} or {"error":..}
//! Squares in attacks and reach are numbered 0 (a8) to 63 (h1), as in the board.
//! S is everything a board needs: fen, turn, key, board (64 entries from a8, "" or "wK"), legal (every move with
//! uci, from, to, san, capture, promotion, castle, rook (the castling rook's [from, to], else null), taken (the square
//! of a pawn taken en passant, else null)), check (the checked king's square or null) and outcome.
use crate::notation::square_name;
use crate::position::{Color, KING, piece};
use crate::uci::Uci;
use crate::queries::index;
use crate::{FenError, Game, Played, Position, pgn};
use std::cell::RefCell;

#[derive(Default)]
struct Host {
    games: Vec<Option<Game>>,
    result: Vec<u8>,
    #[cfg_attr(not(all(target_arch = "wasm32", feature = "wasm-api")), allow(dead_code))]
    uci: Option<Uci>,
}
thread_local! {
    static HOST: RefCell<Host> = RefCell::default();
}

fn quoted(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
fn list(items: impl Iterator<Item = String>) -> String {
    format!("[{}]", items.collect::<Vec<_>>().join(","))
}

fn snap(game: &Game) -> String {
    let pos = game.position();
    let turn = if pos.turn() == Color::White { "w" } else { "b" };
    let board = list((0..64).map(|i| match pos.at(i) {
        Some((color, kind)) => format!("\"{}{}\"", if color == Color::White { 'w' } else { 'b' }, b" PNBRQK"[usize::from(kind)] as char),
        None => "\"\"".into(),
    }));
    let legal = pos.legal();
    let moves = list(legal.iter().map(|m| {
        format!(
            "{{\"uci\":\"{}\",\"from\":\"{}\",\"to\":\"{}\",\"san\":\"{}\",\"capture\":{},\"promotion\":{},\"castle\":{},\"rook\":{},\"taken\":{}}}",
            m.uci(),
            m.from_name(),
            m.to_name(),
            pos.san(*m, &legal),
            m.is_capture(),
            m.promotion_letter().map_or("null".into(), |c| format!("\"{c}\"")),
            m.castle().map_or("null".into(), |c| format!("\"{c}\"")),
            m.rook_move().map_or("null".into(), |(a, b)| format!("[\"{}\",\"{}\"]", square_name(a), square_name(b))),
            m.taken_en_passant().map_or("null".into(), |s| format!("\"{}\"", square_name(s))),
        )
    }));
    let check = if pos.in_check() {
        let king = (0..120u8).find(|&s| s & 0x88 == 0 && pos.board[usize::from(s)] == piece(pos.turn(), KING));
        king.map_or("null".into(), |s| format!("\"{}\"", square_name(s)))
    } else {
        "null".into()
    };
    let outcome = game.outcome().map_or("null".into(), |o| {
        let winner = o.winner.map_or("null", |c| if c == Color::White { "\"w\"" } else { "\"b\"" });
        format!("{{\"result\":\"{}\",\"reason\":\"{}\",\"winner\":{}}}", o.result(), o.reason.name(), winner)
    });
    format!("{{\"fen\":\"{}\",\"turn\":\"{turn}\",\"key\":\"{}\",\"board\":{board},\"legal\":{moves},\"check\":{check},\"outcome\":{outcome}}}", pos.fen(), pos.key())
}
fn played(game: &Game, m: Option<Played>) -> String {
    match m {
        Some(m) => format!("{{\"move\":{{\"uci\":\"{}\",\"san\":\"{}\"}},\"snap\":{}}}", m.uci, m.san, snap(game)),
        None => "{\"move\":null}".into(),
    }
}

/// A pasted position. A FEN gives {"kind":"fen","start"}; a FEN with only its first fields has the usual rest
/// filled in. A PGN gives {"kind":"pgn","start","moves","san","fens"}. Otherwise {"error"}: "empty", "fen" (not a
/// legal position), "over" (the game is already over there), "start" (a PGN whose FEN tag is not a legal
/// position) or "unreadable".
fn read(text: &str) -> String {
    let text = text.trim();
    let error = |kind: &str| format!("{{\"error\":\"{kind}\"}}");
    if text.is_empty() {
        return error("empty");
    }
    let first = text.split_ascii_whitespace().next().unwrap_or("");
    let rows: Vec<&str> = first.split('/').collect();
    if rows.len() == 8 && rows.iter().all(|r| !r.is_empty() && r.bytes().all(|c| b"pnbrqkPNBRQK12345678".contains(&c))) {
        let mut parts: Vec<&str> = text.split_ascii_whitespace().collect();
        for (i, usual) in ["w", "-", "-", "0", "1"].iter().enumerate() {
            if parts.len() < i + 2 {
                parts.push(usual);
            }
        }
        let Ok(start) = Position::from_fen(&parts[..6].join(" ")) else { return error("fen") };
        if parts.len() > 6 {
            return error("fen");
        }
        if Game::new(start).outcome().is_some() {
            return error("over");
        }
        return format!("{{\"kind\":\"fen\",\"start\":\"{}\"}}", start.fen());
    }
    let pgn = match pgn::read(text) {
        Ok(pgn) => pgn,
        Err(pgn::PgnError::Start) => return error("start"),
        Err(pgn::PgnError::Moves) => return error("unreadable"),
    };
    if pgn.game.moves().is_empty() && !pgn.tags.iter().any(|(name, _)| name == "FEN") {
        return error("unreadable");
    }
    let mut replay = Game::new(*pgn.game.start());
    let mut fens = vec![quoted(&replay.position().fen())];
    for m in pgn.game.moves() {
        replay.play(&m.uci);
        fens.push(quoted(&replay.position().fen()));
    }
    format!(
        "{{\"kind\":\"pgn\",\"start\":\"{}\",\"moves\":{},\"san\":{},\"fens\":[{}]}}",
        pgn.game.start().fen(),
        list(pgn.game.moves().iter().map(|m| quoted(&m.uci))),
        list(pgn.game.moves().iter().map(|m| quoted(&m.san))),
        fens.join(",")
    )
}

fn squares_of(squares: &[u8]) -> String {
    list(squares.iter().map(|&s| index(s).to_string()))
}
/// One answer per square from a8 to h1, each given its 0x88 number.
fn every_square(f: impl Fn(u8) -> String) -> String {
    list((0u8..64).map(|i| f((i / 8) * 16 + i % 8)))
}
/// The questions asked of a position given as a FEN: attacks, reach, canmate, audit.
fn about(verb: &str, fen: &str) -> Option<String> {
    if verb == "audit" {
        return Some(match Position::audit(fen) {
            Ok(a) => format!(
                "{{\"castling\":\"{}\",\"enPassant\":{},\"counts\":{}}}",
                a.castling_dropped,
                a.en_passant.map_or("null".into(), |r| format!("\"{r}\"")),
                a.counts.map_or("null".into(), |(c, p)| format!("{{\"side\":\"{}\",\"problem\":\"{p}\"}}", if c == Color::White { 'w' } else { 'b' })),
            ),
            Err(e) => format!("{{\"error\":\"{}\"}}", fen_error(e)),
        });
    }
    if !matches!(verb, "attacks" | "reach" | "canmate") {
        return None;
    }
    let pos = match Position::from_fen(fen) {
        Ok(pos) => pos,
        Err(e) => return Some(format!("{{\"error\":\"{}\"}}", fen_error(e))),
    };
    Some(match verb {
        "attacks" => format!(
            "{{\"squares\":{}}}",
            every_square(|sq| {
                if pos.at(usize::from(index(sq))).is_none() {
                    return "null".into();
                }
                let rays = list(pos.rays_from(sq).iter().map(|r| squares_of(r)));
                format!("{{\"attacks\":{},\"rays\":{rays}}}", squares_of(&pos.attacks_from(sq)))
            })
        ),
        "reach" => format!("{{\"squares\":{}}}", every_square(|sq| squares_of(&pos.reach_from(sq)))),
        _ => format!("{{\"w\":{},\"b\":{}}}", pos.can_mate(Color::White), pos.can_mate(Color::Black)),
    })
}

/// One request to the rules. Public so the same text interface can be checked without WebAssembly.
pub fn rules(request: &str) -> String {
    let (verb, rest) = request.split_once(' ').unwrap_or((request, ""));
    HOST.with_borrow_mut(|host| {
        if verb == "open" {
            return match Position::from_fen(rest) {
                Ok(start) => {
                    let game = Game::new(start);
                    let text = snap(&game);
                    let id = host.games.iter().position(Option::is_none).unwrap_or_else(|| {
                        host.games.push(None);
                        host.games.len() - 1
                    });
                    host.games[id] = Some(game);
                    format!("{{\"id\":{id},\"snap\":{text}}}")
                }
                Err(e) => format!("{{\"error\":\"{}\"}}", fen_error(e)),
            };
        }
        if verb == "read" {
            return read(rest);
        }
        if let Some(answer) = about(verb, rest) {
            return answer;
        }
        let (id, rest) = rest.split_once(' ').unwrap_or((rest, ""));
        let Some(slot) = id.parse::<usize>().ok().and_then(|id| host.games.get_mut(id)) else { return "{\"error\":\"game\"}".into() };
        if verb == "close" {
            *slot = None;
            return "{}".into();
        }
        let Some(game) = slot.as_mut() else { return "{\"error\":\"game\"}".into() };
        match verb {
            "play" => {
                let m = game.play(rest);
                played(game, m)
            }
            "san" => {
                let m = game.play_san(rest);
                played(game, m)
            }
            "undo" => {
                let m = game.undo();
                played(game, m)
            }
            _ => "{\"error\":\"verb\"}".into(),
        }
    })
}
fn fen_error(e: FenError) -> &'static str {
    match e {
        FenError::Shape => "shape",
        FenError::Board => "board",
        FenError::Kings => "kings",
        FenError::Pawns => "pawns",
        FenError::EnPassant => "en-passant",
        FenError::Check => "check",
    }
}

#[cfg_attr(feature = "wasm-api", unsafe(no_mangle))]
pub extern "C" fn zc_alloc(len: usize) -> *mut u8 {
    let mut buffer = Vec::<u8>::with_capacity(len.max(1));
    let ptr = buffer.as_mut_ptr();
    std::mem::forget(buffer);
    ptr
}
/// # Safety
/// `ptr` and `len` must be what `zc_alloc` was asked for and returned.
#[cfg_attr(feature = "wasm-api", unsafe(no_mangle))]
pub unsafe extern "C" fn zc_free(ptr: *mut u8, len: usize) {
    drop(unsafe { Vec::from_raw_parts(ptr, 0, len.max(1)) });
}
unsafe fn text<'a>(ptr: *const u8, len: usize) -> &'a str {
    std::str::from_utf8(unsafe { std::slice::from_raw_parts(ptr, len) }).unwrap_or("")
}
/// # Safety
/// `ptr` must point at `len` readable bytes.
#[cfg_attr(feature = "wasm-api", unsafe(no_mangle))]
pub unsafe extern "C" fn zc_rules(ptr: *const u8, len: usize) {
    let answer = rules(unsafe { text(ptr, len) });
    HOST.with_borrow_mut(|host| host.result = answer.into_bytes());
}
#[cfg_attr(feature = "wasm-api", unsafe(no_mangle))]
pub extern "C" fn zc_result_ptr() -> *const u8 {
    HOST.with_borrow(|host| host.result.as_ptr())
}
#[cfg_attr(feature = "wasm-api", unsafe(no_mangle))]
pub extern "C" fn zc_result_len() -> usize {
    HOST.with_borrow(|host| host.result.len())
}

#[cfg(all(target_arch = "wasm32", feature = "wasm-api"))]
#[link(wasm_import_module = "env")]
unsafe extern "C" {
    fn zc_post(ptr: *const u8, len: usize);
}
/// # Safety
/// `ptr` must point at `len` readable bytes.
#[cfg(all(target_arch = "wasm32", feature = "wasm-api"))]
#[cfg_attr(feature = "wasm-api", unsafe(no_mangle))]
pub unsafe extern "C" fn zc_uci(ptr: *const u8, len: usize) {
    let line = unsafe { text(ptr, len) }.to_string();
    // Taken out while it runs, so a line posted mid-search finds nothing borrowed.
    let mut uci = HOST.with_borrow_mut(|host| host.uci.take()).unwrap_or_default();
    uci.handle(&line, &mut |out| unsafe { zc_post(out.as_ptr(), out.len()) });
    HOST.with_borrow_mut(|host| host.uci = Some(uci));
}
