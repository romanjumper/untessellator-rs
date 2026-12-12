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

// the painting on an instance of `module`: { glb, report, info, secs } or { error }; `told` is given each event the
// module tells as it runs (env.tell: a step begun or ended, a note, how far the painting is)
async function paintWith(module, bytes, tol, face, told = () => {}) {
  let w = null;
  const env = {
    // the page's clock for the steps' times (seconds): the core reads none of its own
    now: () => performance.now() / 1000,
    tell: (ptr, len) => { try { told(JSON.parse(new TextDecoder().decode(new Uint8Array(w.memory.buffer, ptr, len)))); } catch { /* a progress line lost */ } },
  };
  w = (await WebAssembly.instantiate(module, { env })).exports;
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
  // the regions' sparse clouds (20 bytes a point: its centroid, three f32; its region, a u32; its group, a u32)
  const clouds = take(w.clouds_ptr(), w.clouds_len()).buffer;
  return { glb: glb.buffer, report, info, secs, clouds };
}

// experimental: the plane detection alone (PD) on an instance of `module`: { owner (each facet's plane, a Uint32Array's
// buffer; 0xffffffff none), info, secs } or { error }
async function planesWith(module, bytes, tol) {
  let w = null;
  const env = { now: () => performance.now() / 1000, tell: () => {} };
  w = (await WebAssembly.instantiate(module, { env })).exports;
  const at = w.input(bytes.length);
  new Uint8Array(w.memory.buffer, at, bytes.length).set(bytes);
  const t0 = performance.now();
  const failed = w.planes(tol);
  const secs = (performance.now() - t0) / 1000;
  const take = (ptr, len) => new Uint8Array(w.memory.buffer, ptr, len).slice();
  const info = JSON.parse(new TextDecoder().decode(take(w.info_ptr(), w.info_len())));
  if (failed) return { error: info.error ?? 'the plane detection failed' };
  return { owner: take(w.planes_ptr(), w.planes_len()).buffer, info, secs };
}

// experimental: the edge detection (ED) on an instance of `module`, the planes (PD) first when `withPlanes`:
// { edges (28 bytes an edge: its ends, six f32, then a u32: 1 crease, 2 a plane's outline, 4 open), owner (each
// facet's plane, when detected), info, secs } or { error }
async function edgesWith(module, bytes, tol, withPlanes, minAngle) {
  const env = { now: () => performance.now() / 1000, tell: () => {} };
  const w = (await WebAssembly.instantiate(module, { env })).exports;
  const at = w.input(bytes.length);
  new Uint8Array(w.memory.buffer, at, bytes.length).set(bytes);
  const t0 = performance.now();
  const failed = w.edges(tol, withPlanes ? 1 : 0, minAngle);
  const secs = (performance.now() - t0) / 1000;
  const take = (ptr, len) => new Uint8Array(w.memory.buffer, ptr, len).slice();
  const info = JSON.parse(new TextDecoder().decode(take(w.info_ptr(), w.info_len())));
  if (failed) return { error: info.error ?? 'the edge detection failed' };
  return { edges: take(w.edges_ptr(), w.edges_len()).buffer, owner: take(w.planes_ptr(), w.planes_len()).buffer, info, secs };
}

// experimental: the potential fields (PF) from the edges (ED) as edgesWith finds them: { fields (8 bytes a facet: its
// jumps to the nearest wall, a u32, 0xffffffff none; then its distance, an f32, infinite none), edges, owner, info, secs }
async function fieldsWith(module, bytes, tol, withPlanes, minAngle) {
  const env = { now: () => performance.now() / 1000, tell: () => {} };
  const w = (await WebAssembly.instantiate(module, { env })).exports;
  const at = w.input(bytes.length);
  new Uint8Array(w.memory.buffer, at, bytes.length).set(bytes);
  const t0 = performance.now();
  const failed = w.fields(tol, withPlanes ? 1 : 0, minAngle);
  const secs = (performance.now() - t0) / 1000;
  const take = (ptr, len) => new Uint8Array(w.memory.buffer, ptr, len).slice();
  const info = JSON.parse(new TextDecoder().decode(take(w.info_ptr(), w.info_len())));
  if (failed) return { error: info.error ?? 'the potential fields failed' };
  return { fields: take(w.fields_ptr(), w.fields_len()).buffer, edges: take(w.edges_ptr(), w.edges_len()).buffer, owner: take(w.planes_ptr(), w.planes_len()).buffer, info, secs };
}

// the file's facets (STL or OpenCTM) for the preview, on an instance of `module`: { triangles (each facet's three
// corners, nine f32, in the order the painting counts the facets), info } or { error }
async function trianglesWith(module, bytes) {
  const env = { now: () => performance.now() / 1000, tell: () => {} };
  const w = (await WebAssembly.instantiate(module, { env })).exports;
  const at = w.input(bytes.length);
  new Uint8Array(w.memory.buffer, at, bytes.length).set(bytes);
  const failed = w.triangles();
  const take = (ptr, len) => new Uint8Array(w.memory.buffer, ptr, len).slice();
  const info = JSON.parse(new TextDecoder().decode(take(w.info_ptr(), w.info_len())));
  if (failed) return { error: info.error ?? 'the file could not be read' };
  return { triangles: take(w.triangles_ptr(), w.triangles_len()).buffer, info };
}

// an experiment (or the facets, `triangles`) by its kind: its answer, and the buffers to hand over
async function labWith(kind, module, bytes, a) {
  if (kind === 'triangles') { const out = await trianglesWith(module, bytes); return [out, out.triangles ? [out.triangles] : []]; }
  const out = kind === 'fields' ? await fieldsWith(module, bytes, a.tol, a.withPlanes, a.minAngle)
    : kind === 'edges' ? await edgesWith(module, bytes, a.tol, a.withPlanes, a.minAngle) : await planesWith(module, bytes, a.tol);
  return [out, [out.owner, out.edges, out.fields].filter(Boolean)];
}

if (typeof WorkerGlobalScope !== 'undefined' && self instanceof WorkerGlobalScope) {
  self.onmessage = async (e) => {
    const { bytes, tol, face, module, kind } = e.data;
    try {
      if (kind) {
        const [out, moved] = await labWith(kind, await moduleOf(module), bytes, e.data);
        self.postMessage(out, moved);
        return;
      }
      const out = await paintWith(await moduleOf(module), bytes, tol, face, (event) => self.postMessage({ event }));
      self.postMessage(out, [out.glb, out.clouds].filter(Boolean));
    } catch (err) {
      // a trap (the module stopped) or a load failure
      self.postMessage({ error: String(err?.message ?? err) });
    }
  };
} else {
  // on the page's own thread (no worker could start): the same painting, called directly
  self.untessellatorPaint = paintWith;
  self.untessellatorLab = async (kind, module, bytes, a) => (await labWith(kind, module, bytes, a))[0];
}
