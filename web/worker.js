// The painting, off the page's thread: the WebAssembly module (from web/wasm) given the file's bytes and the
// tolerances, its outputs sent back. The page sends the module compiled (the one-file page has it inside); served,
// it may send none, and the worker fetches pkg/untessellator_web.wasm. A fresh instance each painting, so the memory
// of the last one is let go; the page stops a painting by ending this worker.
let compiled = null;

async function moduleOf(given) {
  if (given) return given;
  if (!compiled) {
    const res = await fetch(new URL('pkg/untessellator_web.wasm', self.location.href));
    if (!res.ok) throw new Error(`pkg/untessellator_web.wasm: ${res.status} (run web/build.sh first)`);
    compiled = await WebAssembly.compile(await res.arrayBuffer());
  }
  return compiled;
}

// the painting on an instance of `module`: { glb, report, info, secs } or { error }
async function paintWith(module, bytes, tol, face) {
  const w = (await WebAssembly.instantiate(module, {})).exports;
  const at = w.input(bytes.length);
  new Uint8Array(w.memory.buffer, at, bytes.length).set(bytes);
  const t0 = performance.now();
  const failed = w.paint(tol, face);
  const secs = (performance.now() - t0) / 1000;
  // the memory may have grown during the painting: read through its buffer as it is now
  const take = (ptr, len) => new Uint8Array(w.memory.buffer, ptr, len).slice();
  const text = (ptr, len) => new TextDecoder().decode(take(ptr, len));
  const info = JSON.parse(text(w.info_ptr(), w.info_len()));
  if (failed) return { error: info.error ?? 'the painting failed' };
  const glb = take(w.glb_ptr(), w.glb_len());
  const report = JSON.parse(text(w.report_ptr(), w.report_len()));
  return { glb: glb.buffer, report, info, secs };
}

if (typeof WorkerGlobalScope !== 'undefined' && self instanceof WorkerGlobalScope) {
  self.onmessage = async (e) => {
    const { bytes, tol, face, module } = e.data;
    try {
      const out = await paintWith(await moduleOf(module), bytes, tol, face);
      self.postMessage(out, out.glb ? [out.glb] : []);
    } catch (err) {
      // a trap (the module stopped) or a load failure
      self.postMessage({ error: String(err?.message ?? err) });
    }
  };
} else {
  // on the page's own thread (no worker could start): the same painting, called directly
  self.untessellatorPaint = paintWith;
}
