// SPDX-License-Identifier: AGPL-3.0-or-later
//! Reading a game written as PGN: its tags, then its moves. Comments, variations, move numbers, annotation
//! marks and the result are passed over.
use crate::{Game, Position, START_FEN};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PgnError {
    /// The FEN tag is not a legal position.
    Start,
    /// Something in the moves is not a legal move where it stands, or a comment or variation never closes.
    Moves,
}

pub struct Pgn {
    pub tags: Vec<(String, String)>,
    /// The game from its start, with every move played.
    pub game: Game,
}

pub fn read(text: &str) -> Result<Pgn, PgnError> {
    let bytes = text.as_bytes();
    let mut i = 0;
    let mut tags = Vec::new();
    let space = |i: &mut usize| {
        while *i < bytes.len() && bytes[*i].is_ascii_whitespace() {
            *i += 1;
        }
    };
    // Tags: [Name "value"], each on its own line before the moves.
    loop {
        space(&mut i);
        if bytes.get(i) != Some(&b'[') {
            break;
        }
        let Some(end) = text[i..].find(']') else { return Err(PgnError::Moves) };
        let inside = &text[i + 1..i + end];
        let (name, rest) = inside.split_once(char::is_whitespace).unwrap_or((inside, ""));
        let value = rest.trim().trim_matches('"').replace("\\\"", "\"");
        tags.push((name.to_string(), value));
        i += end + 1;
    }
    let fen = tags.iter().find(|(name, _)| name == "FEN").map(|(_, v)| v.as_str());
    let start = Position::from_fen(fen.unwrap_or(START_FEN)).map_err(|_| PgnError::Start)?;
    let mut game = Game::new(start);
    loop {
        space(&mut i);
        let Some(&c) = bytes.get(i) else { break };
        match c {
            b'{' => i += text[i..].find('}').ok_or(PgnError::Moves)? + 1,
            b';' => i += text[i..].find('\n').unwrap_or(text.len() - i),
            b'(' => {
                // A variation, with any inside it.
                let mut depth = 0;
                loop {
                    match bytes.get(i) {
                        Some(b'(') => depth += 1,
                        Some(b')') => depth -= 1,
                        Some(b'{') => i += text[i..].find('}').ok_or(PgnError::Moves)?,
                        Some(_) => {}
                        None => return Err(PgnError::Moves),
                    }
                    i += 1;
                    if depth == 0 {
                        break;
                    }
                }
            }
            _ => {
                let end = text[i..].find(|ch: char| ch.is_whitespace() || "{}();".contains(ch)).map_or(text.len(), |n| i + n);
                let mut word = &text[i..end];
                i = end.max(i + 1);
                if matches!(word, "1-0" | "0-1" | "1/2-1/2" | "*") {
                    break;
                }
                if word.starts_with('$') {
                    continue;
                }
                // A move number, alone ("12." or "12...") or joined to its move ("12.e4").
                if word.starts_with(|ch: char| ch.is_ascii_digit()) && !word.starts_with("0-0") {
                    word = word.trim_start_matches(|ch: char| ch.is_ascii_digit()).trim_start_matches('.');
                    if word.is_empty() {
                        continue;
                    }
                }
                game.play_san(word).ok_or(PgnError::Moves)?;
            }
        }
    }
    Ok(Pgn { tags, game })
}
