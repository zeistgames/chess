// SPDX-License-Identifier: AGPL-3.0-or-later
// The rules of chess, answered by the Zeist chess crate (core/wasm). Loaded once here, so every importer stays synchronous.
import { init, Game, START, parsePosition } from './wasm/rules.js';
const wasm = new URL('./wasm/zeist_chess.wasm', import.meta.url);
await init(typeof process !== 'undefined' && process.versions?.node ? (await import('node:fs')).readFileSync(wasm) : wasm);
export { Game, START, parsePosition };
