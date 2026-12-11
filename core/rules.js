// SPDX-License-Identifier: AGPL-3.0-or-later
// The rules of chess, from the Zeist chess crate built to WebAssembly (core/wasm). The wasm loads once here, so every
// importer can call the rules synchronously.
import { init, Game, START, parsePosition, attacks, reach, audit } from './wasm/rules.js';
const wasm = new URL('./wasm/zeist_chess.wasm', import.meta.url);
await init(typeof process !== 'undefined' && process.versions?.node ? (await import('node:fs')).readFileSync(wasm) : wasm);
export { Game, START, parsePosition, attacks, reach, audit };
