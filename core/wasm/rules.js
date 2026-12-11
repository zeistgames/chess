// SPDX-License-Identifier: AGPL-3.0-or-later
//
// The rules of chess behind one small interface, answered by zeist_chess.wasm.
//
// Call `await init()` once before anything else; every call after that is synchronous.
// Squares are named "a1".."h8". Moves are UCI strings ("e2e4", "e7e8q").

export const START = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';

let x = null;
const encoder = new TextEncoder(), decoder = new TextDecoder();

/**
 * Loads the rules. `source` is the wasm as bytes, a Response or a URL; by default zeist_chess.wasm beside this file.
 * Safe to call more than once.
 */
let loading = null;
export function init(source = new URL('./zeist_chess.wasm', import.meta.url)) {
  loading ||= (async () => {
    const imports = { env: { zc_post() {} } };
    let result;
    if (source instanceof ArrayBuffer || ArrayBuffer.isView(source)) result = await WebAssembly.instantiate(source, imports);
    else {
      const response = source instanceof Response ? source : await fetch(source);
      result = await WebAssembly.instantiate(await response.arrayBuffer(), imports);
    }
    x = result.instance.exports;
  })();
  return loading;
}

function ask(request) {
  if (!x) throw new Error('rules.js: call init() and wait for it first');
  const bytes = encoder.encode(request);
  const ptr = x.zc_alloc(bytes.length);
  new Uint8Array(x.memory.buffer, ptr, bytes.length).set(bytes);
  try { x.zc_rules(ptr, bytes.length); } finally { x.zc_free(ptr, bytes.length); }
  return JSON.parse(decoder.decode(new Uint8Array(x.memory.buffer, x.zc_result_ptr(), x.zc_result_len())));
}

// A game nobody holds any more is forgotten on the other side too.
const forget = typeof FinalizationRegistry === 'function' ? new FinalizationRegistry((id) => { try { ask(`close ${id}`); } catch {} }) : null;

export class Game {
  /** A game from a starting position (FEN), with no moves yet. Throws if the FEN is not a legal position. */
  constructor(fen = START) {
    const r = ask(`open ${fen}`);
    if (r.error) throw new Error(`Invalid FEN: ${r.error}`);
    this._id = r.id;
    this._s = r.snap;
    this._start = r.snap.fen;
    this._moves = [];
    if (forget) forget.register(this, r.id);
  }

  /** A game from a starting position and a list of UCI moves. Throws on the first illegal move. */
  static fromMoves(moves = [], fen = START) {
    const g = new Game(fen);
    for (const m of moves) {
      if (!g.play(m)) throw new Error(`illegal move ${m} at ply ${g._moves.length}`);
    }
    return g;
  }

  /** "w" or "b": who is to move. */
  turn() { return this._s.turn; }

  fen() { return this._s.fen; }

  startFen() { return this._start; }

  /** 64 entries from a8 to h1, row by row: "" for empty, else color and piece, such as "wK" or "bN". */
  board() { return this._s.board.slice(); }

  /**
   * Every legal move: { uci, from, to, san, capture, promotion, castle, rook, taken }. rook is the castling rook's
   * [from, to] and taken the square of a pawn taken en passant; both null otherwise.
   */
  legal() { return this._s.legal.map(m => ({ ...m })); }

  /** Legal moves of the piece on one square. */
  legalFrom(square) { return this._s.legal.filter(m => m.from === String(square).toLowerCase()).map(m => ({ ...m })); }

  _did(r) {
    if (!r.move) return null;
    this._s = r.snap;
    return r.move;
  }

  /** Plays a UCI move. Returns { uci, san } or null when the move is not legal. */
  play(uci) {
    if (typeof uci !== 'string' || !/^[a-h][1-8][a-h][1-8][qrbn]?$/.test(uci)) return null;
    const m = this._did(ask(`play ${this._id} ${uci}`));
    if (m) this._moves.push(m);
    return m;
  }

  /** Plays a move written in SAN ("Nf3", "exd5", "O-O"). Returns { uci, san } or null when it is not legal. */
  playSan(san) {
    if (typeof san !== 'string' || /[\n\r]/.test(san)) return null;
    const m = this._did(ask(`san ${this._id} ${san}`));
    if (m) this._moves.push(m);
    return m;
  }

  /** The position without the move counters (the first four FEN fields), for looking it up. */
  key() { return this._s.key; }

  /** Takes back the last move. Returns it, or null at the start. */
  undo() {
    if (!this._did(ask(`undo ${this._id}`))) return null;
    return this._moves.pop();
  }

  /** The moves so far: [{ uci, san }]. */
  moves() { return this._moves.slice(); }

  inCheck() { return this._s.check !== null; }

  /** The square of the king to move when it is in check, else null. */
  checkSquare() { return this._s.check; }

  /**
   * null while the game goes on. Otherwise { result, reason, winner }:
   * result "1-0", "0-1" or "1/2-1/2"; reason "checkmate", "stalemate", "repetition", "fifty-move" or
   * "insufficient"; winner "w", "b" or null. Draws by repetition and the fifty-move rule end the game
   * at once, without a claim.
   */
  outcome() { return this._s.outcome && { ...this._s.outcome }; }

  /** Everything a board needs to draw this position and take the next move. */
  snapshot() {
    const moves = this._moves;
    return {
      fen: this.fen(),
      start: this._start,
      turn: this.turn(),
      board: this.board(),
      legal: this.legal(),
      check: this.checkSquare(),
      last: moves.length ? moves[moves.length - 1].uci : null,
      moves: moves.map(m => m.uci),
      san: moves.map(m => m.san),
      outcome: this.outcome(),
    };
  }

  /** Whether `color` ("w" or "b") could still give mate by some series of legal moves (for a flag that falls). */
  canMate(color) { return ask(`canmate ${this.fen()}`)[color] === true; }

  /** Counts leaf positions to a depth, through this interface only (for tests). */
  perft(depth) {
    if (depth === 0) return 1;
    const list = this._s.legal;
    if (depth === 1) return list.length;
    let n = 0;
    for (const m of list) {
      this.play(m.uci);
      n += this.perft(depth - 1);
      this.undo();
    }
    return n;
  }
}

/**
 * What each piece attacks in a position (FEN): 64 entries from a8, null for an empty square, else
 * { attacks: [squares], rays: [[squares]] }. A slider's rays are its lines to the edge of the board in order, pieces
 * or not; other pieces have none. Squares are numbered 0 (a8) to 63 (h1), as in board(). Throws on an illegal FEN.
 */
export function attacks(fen) {
  const r = ask(`attacks ${fen}`);
  if (r.error) throw new Error(`Invalid FEN: ${r.error}`);
  return r.squares;
}

/**
 * Where each piece could go on an open board, whatever stands in the way (for a move entered before its turn): 64
 * lists of squares from a8, numbered as in board(). Throws on an illegal FEN.
 */
export function reach(fen) {
  const r = ask(`reach ${fen}`);
  if (r.error) throw new Error(`Invalid FEN: ${r.error}`);
  return r.squares;
}

/**
 * What a FEN asked for that its board could not back: { castling: dropped letters, enPassant: null, "no-pawn" or
 * "no-taker", counts: null or { side, problem: "pieces" | "pawns" | "promoted" } }, or { error } as the Game
 * constructor names it.
 */
export function audit(fen) { return ask(`audit ${fen}`); }

const SENTENCE = {
  empty: 'Paste a FEN or a PGN.',
  fen: 'That FEN does not describe a legal position.',
  over: 'The game is already over in that position.',
  start: 'The PGN starts from a position that is not legal.',
  unreadable: 'That is neither a FEN nor a PGN this app can read.',
};

/**
 * Reads a position someone pasted: a FEN, or a PGN (its moves, from its FEN tag or the usual start).
 * Returns { kind: "fen", start } or { kind: "pgn", start, moves, san, fens }, or { error } with one plain sentence.
 */
export function parsePosition(text) {
  const r = ask(`read ${String(text || '')}`);
  return r.error ? { error: SENTENCE[r.error] || SENTENCE.unreadable } : r;
}
