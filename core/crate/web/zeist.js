// SPDX-License-Identifier: AGPL-3.0-or-later
//
// The Zeist chess computer as a UCI worker: one line per message in, one line per message out. A classic worker
// script. It loads zeist_chess.wasm from beside itself; lines that arrive before it is ready wait their turn.
(function () {
	"use strict";
	const waiting = [];
	let run = null;
	const encoder = new TextEncoder(), decoder = new TextDecoder();

	function start(instance) {
		const x = instance.exports;
		run = (line) => {
			const bytes = encoder.encode(line);
			const ptr = x.zc_alloc(bytes.length);
			new Uint8Array(x.memory.buffer, ptr, bytes.length).set(bytes);
			try { x.zc_uci(ptr, bytes.length); } finally { x.zc_free(ptr, bytes.length); }
		};
		for (const line of waiting.splice(0)) run(line);
	}

	let memory = null;
	const imports = { env: { zc_post: (ptr, len) => self.postMessage(decoder.decode(new Uint8Array(memory.buffer, ptr, len))) } };
	const url = new URL("zeist_chess.wasm", self.location.href);
	const loaded = (result) => { memory = result.instance.exports.memory; start(result.instance); };
	const plain = () => fetch(url).then((r) => r.arrayBuffer()).then((bytes) => WebAssembly.instantiate(bytes, imports));
	(WebAssembly.instantiateStreaming ? WebAssembly.instantiateStreaming(fetch(url), imports).catch(plain) : plain())
		.then(loaded)
		.catch((e) => self.postMessage(`info string could not load the engine: ${e && e.message}`));

	self.onmessage = (e) => {
		for (const line of String(e.data).split("\n")) {
			if (!line.trim()) continue;
			if (run) run(line);
			else waiting.push(line);
		}
	};
})();
