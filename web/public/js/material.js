// SPDX-License-Identifier: AGPL-3.0-or-later
// What each side has taken and who is ahead, from a position (board as core/rules.js gives it: "wP", "bQ", "").
// The same counting as the iPhone app (ios/ZeistChess/Play/Material.swift).

const KINDS = ['P', 'N', 'B', 'R', 'Q'];
const VALUE = { P: 1, N: 3, B: 3, R: 5, Q: 9 };
const START = { P: 8, N: 2, B: 2, R: 2, Q: 1 };

function count(side, board) {
  const c = {};
  for (const p of board) if (p && p[0] === side) c[p[1]] = (c[p[1]] || 0) + 1;
  return c;
}

/** The pieces of side no longer on the board: [{ kind, count }], pawns first. Promoted pieces stand for pawns. */
export function lost(side, board) {
  const c = count(side, board);
  const promoted = ['N', 'B', 'R', 'Q'].reduce((a, k) => a + Math.max(0, (c[k] || 0) - START[k]), 0);
  const out = [];
  for (const k of KINDS) {
    const n = k === 'P' ? Math.max(0, 8 - (c.P || 0) - promoted) : Math.max(0, START[k] - (c[k] || 0));
    if (n > 0) out.push({ kind: k, count: n });
  }
  return out;
}

/** What side has captured: the other side's lost pieces. */
export function captured(side, board) { return lost(side === 'w' ? 'b' : 'w', board); }

/** How far side is ahead in material, or 0. */
export function lead(side, board) {
  let b = 0;
  for (const p of board) if (p && VALUE[p[1]]) b += p[0] === 'w' ? VALUE[p[1]] : -VALUE[p[1]];
  return Math.max(0, side === 'w' ? b : -b);
}
