// The painting, off the page's thread: the WebAssembly module (from web/wasm) given the file's bytes and the
// tolerances, its outputs sent back. The page sends the module compiled (the one-file page has it inside); served,
// it may send none, and the worker fetches pkg/untessellator_web.wasm. A fresh instance each painting, so the memory
// of the last one is let go; the page stops a painting by ending this worker. The instance that painted is kept, the
// worker idle, while its painting is shown: asked (`kind: 'solid'`), it builds the painting's solid as STEP; asked
// (`kind: 'faults'`), it says where the painting's borders lie off its surfaces; asked (`kind: 'gaps'`), where the
// solid built differs from the mesh; asked (`kind: 'surfacesSolid'`, `'surfacesGaps'`), the same of the solid built
// from the surfaces alone (experimental); asked (`kind: 'body'`), it paints one body of the painting anew, the others kept
// (a solid of several bodies is painted body by body); asked (`kind: 'patch'`), it gives a patch of the painting to
// draw (the Surfaces state); asked (`kind: 'edit…'`), it edits the painting by hand (the Edit state), or opens the
// file to be painted by hand and keeps the painting made.
let compiled = null;

// the seams drawn on the page (barriers.js), given to instance `w`: `pairs`, each seam edge as the two facets it lies
// between (a Uint32Array; none: no seams). The NG painter's walks then cross none of them (web/wasm/src/lib.rs, seams)
function seamsTo(w, pairs) {
  if (!w.seams) return;
  const p = pairs?.length ? pairs : new Uint32Array(0), at = w.seams(p.length >> 1);
  if (p.length) new Uint32Array(w.memory.buffer, at, p.length & ~1).set(p.subarray(0, p.length & ~1));
}

// the module `name` (in pkg/), asked of the page (app.js, newWorker): { want: name }, answered { given: name, module } or
// { given: name, error }. This worker is started from a Blob, and loads nothing itself
function fromPage(name) {
  return new Promise((done, fail) => {
    const answer = (e) => {
      if (e.data?.given !== name) return;
      self.removeEventListener('message', answer);
      if (e.data.error) fail(new Error(e.data.error)); else done(e.data.module);
    };
    self.addEventListener('message', answer);
    self.postMessage({ want: name });
  });
}

async function moduleOf(given) {
  if (given) return given;
  if (!compiled) {
    compiled = await fromPage('untessellator_web.wasm');
  }
  return compiled;
}

// the instance that painted last, while its painting succeeded: it keeps the painting for its solid (`solidWith`); a
// new painting lets it go
let painted = null;

// the painting on an instance of `module`: { glb, report, info, secs } or { error }; `told` is given each event the
// module tells as it runs (env.tell: a step begun or ended, a note, how far the painting is); `seams`: the seams drawn,
// barriers to the NG painter (seamsTo). The instance is kept when it painted (`painted`)
async function paintWith(module, bytes, tol, face, flow, told = () => {}, seams = null) {
  painted = null;
  let w = null;
  const env = {
    // the page's clock for the steps' times (seconds): the core reads none of its own
    now: () => performance.now() / 1000,
    tell: (ptr, len) => { try { told(JSON.parse(new TextDecoder().decode(new Uint8Array(w.memory.buffer, ptr, len)))); } catch { /* a progress line lost */ } },
  };
  w = (await WebAssembly.instantiate(module, { env })).exports;
  const at = w.input(bytes.length);
  new Uint8Array(w.memory.buffer, at, bytes.length).set(bytes);
  seamsTo(w, seams);
  const t0 = performance.now();
  const failed = w.paint(tol, face, flow ?? 0);
  const secs = (performance.now() - t0) / 1000;
  const out = paintingOf(w, failed, secs);
  if (!out.error) painted = w;
  return out;
}
// a painting's outputs as the instance `w` left them (`failed`: its call's answer): { glb, report, info, secs, clouds,
// overlaps, sharing, bodies } or { error }
function paintingOf(w, failed, secs) {
  // the memory may have grown during the painting: read through its buffer as it is now
  const take = (ptr, len) => new Uint8Array(w.memory.buffer, ptr, len).slice();
  const text = (ptr, len) => new TextDecoder().decode(take(ptr, len));
  const info = JSON.parse(text(w.info_ptr(), w.info_len()));
  if (failed) return { error: info.error ?? 'the painting failed' };
  const glb = take(w.glb_ptr(), w.glb_len());
  const report = JSON.parse(text(w.report_ptr(), w.report_len()));
  // the regions' sparse clouds (20 bytes a point: its centroid, three f32; its region, a u32; its group, a u32)
  const clouds = take(w.clouds_ptr(), w.clouds_len()).buffer;
  // the perimeters of the regions that share facets with another (six f32 an edge: its two ends)
  const overlaps = take(w.overlaps_ptr(), w.overlaps_len()).buffer;
  // those regions' facets, one region's after the other (u32; info.sharing tells each)
  const sharing = take(w.sharing_ptr(), w.sharing_len()).buffer;
  // each facet's body, of bodies painted apart (a u32, numbered as report.bodies; empty: the mesh painted whole)
  const bodies = take(w.bodies_ptr(), w.bodies_len()).buffer;
  return { glb: glb.buffer, report, info, secs, clouds, overlaps, sharing, bodies };
}
// the buffers of a painting's answer, to hand over
const paintingMoved = (out) => [out.glb, out.clouds, out.overlaps, out.sharing, out.bodies].filter(Boolean);

// one body of the painting kept (`painted`) painted anew, the others kept as they are (web/wasm/src/lib.rs,
// paint_body): `a.body` its number in report.bodies, `a.tol`, `a.face` its own tolerances (0 or none: read from the
// body), `a.flow` and `a.seams` as a painting's. It answers as a painting does (paintingOf), the events told as that
// painting's were; refused, { error, kept }: `kept` whether the painting kept is still there, as it was
function bodyWith(a) {
  const w = painted;
  if (!w) return { error: 'no painting kept: paint again', kept: false };
  const t0 = performance.now();
  let failed;
  try {
    seamsTo(w, a.seams);
    failed = w.paint_body(a.body, a.tol ?? 0, a.face ?? 0, a.flow ?? 0);
  } catch (err) {
    // a trap (the module stopped): the instance is of no more use
    painted = null;
    return { error: String(err?.message ?? err), broken: true, kept: false };
  }
  const out = paintingOf(w, failed, (performance.now() - t0) / 1000);
  // refused, the module leaves the outputs of the painting kept where they were; with none kept they are empty
  if (out.error) out.kept = w.glb_len() > 0;
  if (out.error && !out.kept) painted = null;
  return out;
}

// the solid of the painting kept (`painted`), its STEP product named `name`, the B-rep check giving up at most
// `budget` percent of the mesh's area (0 to 100; null or undefined: the module's default, check_budget()): { step (the STEP text's UTF-8 bytes, a
// buffer), edges, vertices, facets, demotions (what the solid is made of: web/wasm/src/lib.rs, Solid), info, secs } or
// { error, defects (where the mesh is no solid; empty when that is not why) }; nothing is painted again
function solidWith(name, budget) {
  const w = painted;
  if (!w) return { error: 'no painting kept for its solid: paint again' };
  const bytes = new TextEncoder().encode(name ?? '');
  const t0 = performance.now();
  let failed;
  try {
    const at = w.input(bytes.length);
    new Uint8Array(w.memory.buffer, at, bytes.length).set(bytes);
    failed = w.solid(budget ?? w.check_budget());
  } catch (err) {
    // a trap (the module stopped): the instance is of no more use
    painted = null;
    return { error: String(err?.message ?? err), broken: true };
  }
  const secs = (performance.now() - t0) / 1000;
  const take = (ptr, len) => new Uint8Array(w.memory.buffer, ptr, len).slice();
  const info = JSON.parse(new TextDecoder().decode(take(w.info_ptr(), w.info_len())));
  if (failed) return { error: info.error ?? 'the solid could not be built', defects: take(w.defects_ptr(), w.defects_len()).buffer, secs };
  return {
    step: take(w.step_ptr(), w.step_len()).buffer,
    edges: take(w.solid_edges_ptr(), w.solid_edges_len()).buffer,
    vertices: take(w.solid_vertices_ptr(), w.solid_vertices_len()).buffer,
    facets: take(w.solid_facets_ptr(), w.solid_facets_len()).buffer,
    demotions: take(w.solid_demotions_ptr(), w.solid_demotions_len()).buffer,
    info,
    secs,
  };
}
// a patch of the painting kept (`painted`), group `group`'s (web/wasm/src/patches.rs): { control (12 bytes a control
// point), grid (24 bytes a point: the point and its normal), lines (28 bytes a knot line's segment: its ends, its
// direction), info (degrees, net, knots, breaks, domain, grid, vertices, worst, rms, tol) } or { error }
function patchWith(group) {
  const w = painted;
  if (!w) return { error: 'no painting kept: paint again' };
  let failed;
  try { failed = w.patch(group); } catch (err) { painted = null; return { error: String(err?.message ?? err), broken: true }; }
  const take = (ptr, len) => new Uint8Array(w.memory.buffer, ptr, len).slice();
  const info = JSON.parse(new TextDecoder().decode(take(w.info_ptr(), w.info_len())));
  if (failed) return { error: info.error ?? 'no patch on that group' };
  return { control: take(w.patch_control_ptr(), w.patch_control_len()).buffer, grid: take(w.patch_grid_ptr(), w.patch_grid_len()).buffer, lines: take(w.patch_lines_ptr(), w.patch_lines_len()).buffer, info };
}
const patchMoved = (out) => [out.control, out.grid, out.lines].filter(Boolean);

// the buffers of an answer of solidWith, faultsWith, gapsWith or their surfaces' kin, to hand over
const solidMoved = (out) => [out.step, out.edges, out.edgeInfo, out.vertices, out.facets, out.demotions, out.defects, out.corners, out.pairs, out.points, out.vectors].filter(Boolean);

// the solid of the painting kept (`painted`) built from its surfaces alone (experimental), its STEP product named
// `name`: { step, edges (as solidWith's), edgeInfo (each edge's making and away), vertices (each with its away,
// conditioning and faces' count: web/wasm/src/lib.rs, SurfSolid), info, secs } or { error, at (where; null), more,
// secs }; built once a painting, nothing painted again
function surfacesSolidWith(name) {
  const w = painted;
  if (!w) return { error: 'no painting kept for its solid: paint again', at: null };
  const bytes = new TextEncoder().encode(name ?? '');
  const t0 = performance.now();
  let failed;
  try {
    const at = w.input(bytes.length);
    new Uint8Array(w.memory.buffer, at, bytes.length).set(bytes);
    failed = w.surfaces_solid();
  } catch (err) {
    painted = null;
    return { error: String(err?.message ?? err), broken: true };
  }
  const secs = (performance.now() - t0) / 1000;
  const take = (ptr, len) => new Uint8Array(w.memory.buffer, ptr, len).slice();
  const info = JSON.parse(new TextDecoder().decode(take(w.info_ptr(), w.info_len())));
  if (failed) return { error: info.error ?? 'the solid could not be built from the surfaces', at: info.at ?? null, more: info.more ?? 0, secs };
  return {
    step: take(w.surf_step_ptr(), w.surf_step_len()).buffer,
    edges: take(w.surf_edges_ptr(), w.surf_edges_len()).buffer,
    edgeInfo: take(w.surf_edge_info_ptr(), w.surf_edge_info_len()).buffer,
    vertices: take(w.surf_vertices_ptr(), w.surf_vertices_len()).buffer,
    info,
    secs,
  };
}
// where the solid built from the surfaces differs from the mesh, as gapsWith says it of the other
function surfacesGapsWith() {
  const w = painted;
  if (!w) return { error: 'no painting kept: paint again' };
  const t0 = performance.now();
  let failed;
  try { failed = w.surfaces_gaps(); } catch (err) { painted = null; return { error: String(err?.message ?? err), broken: true }; }
  const secs = (performance.now() - t0) / 1000;
  const take = (ptr, len) => new Uint8Array(w.memory.buffer, ptr, len).slice();
  const info = JSON.parse(new TextDecoder().decode(take(w.info_ptr(), w.info_len())));
  if (failed) return { error: info.error ?? 'the gaps could not be measured' };
  return { facets: take(w.surf_gap_facets_ptr(), w.surf_gap_facets_len()).buffer, vectors: take(w.surf_gap_vectors_ptr(), w.surf_gap_vectors_len()).buffer, info, secs };
}

// where the solid built last of the painting kept (`painted`) differs from its mesh (web/wasm/src/gap.rs): { facets
// (each facet's face of the solid on a surface), vectors (from points of each such facet to its surface), info (each
// face's group, the volume it adds and takes, its largest gap), secs } or { error }
function gapsWith() {
  const w = painted;
  if (!w) return { error: 'no painting kept: paint again' };
  const t0 = performance.now();
  let failed;
  try { failed = w.gaps(); } catch (err) { painted = null; return { error: String(err?.message ?? err), broken: true }; }
  const secs = (performance.now() - t0) / 1000;
  const take = (ptr, len) => new Uint8Array(w.memory.buffer, ptr, len).slice();
  const info = JSON.parse(new TextDecoder().decode(take(w.info_ptr(), w.info_len())));
  if (failed) return { error: info.error ?? 'the gaps could not be measured' };
  return { facets: take(w.gap_facets_ptr(), w.gap_facets_len()).buffer, vectors: take(w.gap_vectors_ptr(), w.gap_vectors_len()).buffer, info, secs };
}

// where the painting kept (`painted`) goes wrong: its borders against its surfaces (no shell built, so an open mesh
// too): { points (the border vertices off their surfaces), corners, pairs (web/wasm/src/lib.rs, Faults), info, secs }
// or { error }
function faultsWith() {
  const w = painted;
  if (!w) return { error: 'no painting kept: paint again' };
  const t0 = performance.now();
  let failed;
  try { failed = w.faults(); } catch (err) { painted = null; return { error: String(err?.message ?? err), broken: true }; }
  const secs = (performance.now() - t0) / 1000;
  const take = (ptr, len) => new Uint8Array(w.memory.buffer, ptr, len).slice();
  const info = JSON.parse(new TextDecoder().decode(take(w.info_ptr(), w.info_len())));
  if (failed) return { error: info.error ?? 'the borders could not be judged' };
  return {
    points: take(w.fault_vertices_ptr(), w.fault_vertices_len()).buffer,
    corners: take(w.fault_corners_ptr(), w.fault_corners_len()).buffer,
    pairs: take(w.fault_pairs_ptr(), w.fault_pairs_len()).buffer,
    info,
    secs,
  };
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

// experimental: the facets grouped by likeness (the NG flow's first stage), on an instance of `module`: { likeness (three f32 a facet, one a side,
// 0 unlike to 1 the same; NaN no facet across), owner (each facet's group, u32), outlines (the groups' perimeters' sides, u32), info, secs } or { error }
async function likenessWith(module, bytes) {
  const env = { now: () => performance.now() / 1000, tell: () => {} };
  const w = (await WebAssembly.instantiate(module, { env })).exports;
  const at = w.input(bytes.length);
  new Uint8Array(w.memory.buffer, at, bytes.length).set(bytes);
  const t0 = performance.now();
  const failed = w.likeness();
  const secs = (performance.now() - t0) / 1000;
  const take = (ptr, len) => new Uint8Array(w.memory.buffer, ptr, len).slice();
  const info = JSON.parse(new TextDecoder().decode(take(w.info_ptr(), w.info_len())));
  if (failed) return { error: info.error ?? 'the likeness could not be read' };
  return { likeness: take(w.likeness_ptr(), w.likeness_len()).buffer, owner: take(w.like_owner_ptr(), w.like_owner_len()).buffer, outlines: take(w.like_outlines_ptr(), w.like_outlines_len()).buffer, info, secs };
}

// experimental: the mesh's borders alone, before any painting (untessellator_core::borders), on an instance of `module`:
// { lines (six f32 an edge, its ends, the chains' edges one chain's after the other), chains (nine f32 a chain: class, edges,
// length, closed, the bends across, left and right, the two allowances), info, secs } or { error }
async function bordersWith(module, bytes) {
  const env = { now: () => performance.now() / 1000, tell: () => {} };
  const w = (await WebAssembly.instantiate(module, { env })).exports;
  const at = w.input(bytes.length);
  new Uint8Array(w.memory.buffer, at, bytes.length).set(bytes);
  const t0 = performance.now();
  const failed = w.borders();
  const secs = (performance.now() - t0) / 1000;
  const take = (ptr, len) => new Uint8Array(w.memory.buffer, ptr, len).slice();
  const info = JSON.parse(new TextDecoder().decode(take(w.info_ptr(), w.info_len())));
  if (failed) return { error: info.error ?? 'the borders could not be read' };
  return { lines: take(w.border_lines_ptr(), w.border_lines_len()).buffer, chains: take(w.border_chains_ptr(), w.border_chains_len()).buffer, info, secs };
}

// experimental: the mesh's borders read by fronts (untessellator_core::waves), on an instance of `module`: { edges
// (fifteen f32 an edge, see waves_of in web/wasm/src/lib.rs), info, secs } or { error }
async function wavesWith(module, bytes) {
  const env = { now: () => performance.now() / 1000, tell: () => {} };
  const w = (await WebAssembly.instantiate(module, { env })).exports;
  const at = w.input(bytes.length);
  new Uint8Array(w.memory.buffer, at, bytes.length).set(bytes);
  const t0 = performance.now();
  const failed = w.waves();
  const secs = (performance.now() - t0) / 1000;
  const take = (ptr, len) => new Uint8Array(w.memory.buffer, ptr, len).slice();
  const info = JSON.parse(new TextDecoder().decode(take(w.info_ptr(), w.info_len())));
  if (failed) return { error: info.error ?? 'the borders could not be read' };
  return { edges: take(w.wave_edges_ptr(), w.wave_edges_len()).buffer, info, secs };
}

// experimental: where fronts from every facet were stopped, on an instance of `module`: { edges (eight f32 an edge, see fronts_of in
// web/wasm/src/lib.rs), secs } or { error }
async function frontsWith(module, bytes) {
  const env = { now: () => performance.now() / 1000, tell: () => {} };
  const w = (await WebAssembly.instantiate(module, { env })).exports;
  const at = w.input(bytes.length);
  new Uint8Array(w.memory.buffer, at, bytes.length).set(bytes);
  const t0 = performance.now(), failed = w.fronts(), secs = (performance.now() - t0) / 1000;
  const take = (ptr, len) => new Uint8Array(w.memory.buffer, ptr, len).slice();
  if (failed) return { error: JSON.parse(new TextDecoder().decode(take(w.info_ptr(), w.info_len()))).error ?? 'the fronts could not be read' };
  return { edges: take(w.wave_edges_ptr(), w.wave_edges_len()).buffer, secs };
}

// experimental: the regions between the mesh's borders, read by merging (untessellator_core::merged), on an instance of
// `module`: { owner (u32 a facet), stats (two f32 a region: facets, area), lines (seven f32 an edge drawn: its ends, its
// kind), info, secs } or { error }
async function regionsWith(module, bytes) {
  const env = { now: () => performance.now() / 1000, tell: () => {} };
  const w = (await WebAssembly.instantiate(module, { env })).exports;
  const at = w.input(bytes.length);
  new Uint8Array(w.memory.buffer, at, bytes.length).set(bytes);
  const t0 = performance.now();
  const failed = w.regions();
  const secs = (performance.now() - t0) / 1000;
  const take = (ptr, len) => new Uint8Array(w.memory.buffer, ptr, len).slice();
  const info = JSON.parse(new TextDecoder().decode(take(w.info_ptr(), w.info_len())));
  if (failed) return { error: info.error ?? 'the regions could not be read' };
  return { owner: take(w.region_owner_ptr(), w.region_owner_len()).buffer, stats: take(w.region_stats_ptr(), w.region_stats_len()).buffer, lines: take(w.region_lines_ptr(), w.region_lines_len()).buffer, info, secs };
}

// the debug module (pkg/untessellator_web_debug.wasm: the steps feature), fetched once when the page first debugs
let compiledDebug = null;
async function debugModule() {
  if (!compiledDebug) {
    compiledDebug = await fromPage('untessellator_web_debug.wasm');
  }
  return compiledDebug;
}

// the debugger: the painting recorded decision by decision on an instance of the debug module, the fine events numbered
// `from` to `to` (none: only the coarse ones, an index; Infinity: all), the clock read every `sample` events, the seams
// drawn (`a.seams`) barriers as in the painting:
// { steps (40 bytes an event, see web/wasm/src/debug.rs), lists (u32 facets), times (f64 pairs: event, seconds),
// info, secs } or { error }
async function stepsWith(bytes, a) {
  const env = { now: () => performance.now() / 1000, tell: () => {} };
  const w = (await WebAssembly.instantiate(await debugModule(), { env })).exports;
  const at = w.input(bytes.length);
  new Uint8Array(w.memory.buffer, at, bytes.length).set(bytes);
  seamsTo(w, a.seams);
  const t0 = performance.now();
  const failed = w.steps(a.tol ?? 0, a.face ?? 0, a.flow ?? 0, a.from ?? 0, a.to ?? 0, a.sample ?? 256, a.most ?? 5e6);
  const secs = (performance.now() - t0) / 1000;
  const take = (ptr, len) => new Uint8Array(w.memory.buffer, ptr, len).slice();
  const info = JSON.parse(new TextDecoder().decode(take(w.info_ptr(), w.info_len())));
  if (failed) return { error: info.error ?? 'the recording failed' };
  return { steps: take(w.steps_ptr(), w.steps_len()).buffer, lists: take(w.step_lists_ptr(), w.step_lists_len()).buffer, times: take(w.step_times_ptr(), w.step_times_len()).buffer, info, secs };
}

// the file's facets (STL or OpenCTM) for the preview, on an instance of `module`: { triangles (each facet's three
// corners, nine f32, in the order the painting counts the facets, those that repeat another left out), info } or { error }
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

// experimental, manual painting: one instance kept from `manualOpen` on (the mesh read and its tolerances found once),
// each facet clicked explored on it (`manualExplore`: { facets (u32, the walk's region), info, and with `debug` the
// recording: steps, lists, times }), `manualReset` letting every region go. With `debug` the instance is the debug
// module's, each walk recorded
let manual = null;
async function manualWith(module, bytes, a) {
  const take = (w, ptr, len) => new Uint8Array(w.memory.buffer, ptr, len).slice();
  const infoOf = (w) => JSON.parse(new TextDecoder().decode(take(w, w.info_ptr(), w.info_len())));
  if (a.kind === 'manualOpen') {
    manual = null;
    const env = { now: () => performance.now() / 1000, tell: () => {} };
    const w = (await WebAssembly.instantiate(a.debug ? await debugModule() : module, { env })).exports;
    const at = w.input(bytes.length);
    new Uint8Array(w.memory.buffer, at, bytes.length).set(bytes);
    const failed = w.manual_open(a.tol ?? 0, a.face ?? 0);
    const info = infoOf(w);
    if (failed) return [{ error: info.error ?? 'the mesh could not be opened' }, []];
    manual = { w, debug: !!a.debug };
    return [{ info, debug: manual.debug }, []];
  }
  if (!manual) return [{ error: 'no mesh opened for manual painting' }, []];
  const w = manual.w;
  if (a.kind === 'manualReset') { w.manual_reset(); return [{ reset: true }, []]; }
  const failed = w.manual_explore(a.seed, a.which ?? 0, manual.debug ? 1 : 0);
  const info = infoOf(w);
  if (failed) return [{ error: info.error ?? 'the walk failed' }, []];
  const out = { info, facets: take(w, w.manual_ptr(), w.manual_len()).buffer };
  if (info.recorded) Object.assign(out, { steps: take(w, w.steps_ptr(), w.steps_len()).buffer, lists: take(w, w.step_lists_ptr(), w.step_lists_len()).buffer, times: take(w, w.step_times_ptr(), w.step_times_len()).buffer });
  return [out, [out.facets, out.steps, out.lists, out.times].filter(Boolean)];
}

// the Edit state (web/wasm/src/edit.rs): `editStart` opens the painting kept (`painted`) for editing; `editOpen` the
// file's bytes on a new instance of `module`, nothing painted, which keeps the painting once applied (`painted`); then
// each operation on it by its kind (`editBucket`, its walk stopped at the seams drawn (`seams`, as a painting's),
// `editBrush` with `samples` (five numbers each: the facet, the point hit and the brush's radius there), `editStrokeEnd`, `editRemove`,
// `editRetype`, `editMerge` (the regions `regions` made one, fitted by Auto from `facet`), `editRemoveListed` (each of
// `regions` removed), `editRetypeListed` (each of `regions` fitted as `type`), `editUndo`, `editRedo`, `editClear`, `editDiscard`, `editRemoveDemoted`: the faces the solid built
// last demoted to facets unpainted; `editPaintRest`, the facets no region holds painted by the NG loop, its walks
// stopped at the seams drawn as the bucket's, the regions there kept; `editPatchSpace`, the space a patch would take round `facet`, nothing changed;
// `editPatch`, that space made a patch (`swept`: a linear extrusion) at `tol` (mm; 0: the mesh's, as `editStrokeEnd`'s new patch); both bounded by
// the seams drawn as the bucket is; `editPatchTol`, patch region `region` fitted again at `tol`; `editPatchStep`, its net one step finer (`finer`) or coarser, its tolerance found; `editPatchAuto`, its automatic layout on or off (`auto`); `editPatchGuides`, patch region
// `region`'s U and V curves set to `words` (a Uint32Array, as edit.rs's edit_patch_guides reads it) and its patch fitted
// again to follow them):
// { info, changes (two u32 a facet changed, or for editPatchSpace one of the space: its number and its region now;
// u32::MAX unpainted), dist (28 bytes a facet of each patch region the info lists: its number, u32, and six f32, the
// signed distances of its corners and its sides' middles from the patch), secs } or { error };
// a brush's samples in one answer, the regions their calls said all in `info.regions`. `editApply` answers as a
// painting does (paintingOf), and `editRestore` too, `editSave` gives the painting to keep; `editClose` lets the editing go; `editPatchDrawn` answers as `patch` does (patchWith),
// patch region `region`'s patch to draw
async function editWith(a) {
  if (a.kind === 'editOpen' || a.kind === 'editRestore') {
    painted = null;
    const w = (await WebAssembly.instantiate(a.module, { env: { now: () => performance.now() / 1000, tell: () => {} } })).exports;
    const at = w.input(a.bytes.length);
    new Uint8Array(w.memory.buffer, at, a.bytes.length).set(a.bytes);
    painted = w;
  }
  const w = painted;
  if (!w) return { error: 'no painting kept: paint again' };
  const take = (ptr, len) => new Uint8Array(w.memory.buffer, ptr, len).slice();
  const infoOf = () => JSON.parse(new TextDecoder().decode(take(w.info_ptr(), w.info_len())));
  const t0 = performance.now();
  try {
    if (a.kind === 'editApply') {
      const failed = w.edit_apply();
      return paintingOf(w, failed, (performance.now() - t0) / 1000);
    }
    // the painting being edited, else the one kept, as store.js keeps it: { data (a buffer), info }
    if (a.kind === 'editSave') {
      if (w.save()) return { error: infoOf().error ?? 'the painting could not be saved' };
      return { data: take(w.saved_ptr(), w.saved_len()).buffer, info: infoOf() };
    }
    // a painting so saved (`saved`) made again on the file's bytes, on an instance of its own, which keeps it
    if (a.kind === 'editRestore') {
      const at = w.saved(a.saved.length);
      new Uint8Array(w.memory.buffer, at, a.saved.length).set(a.saved);
      const failed = w.restore();
      const out = paintingOf(w, failed, (performance.now() - t0) / 1000);
      if (out.error) painted = null;
      return out;
    }
    if (a.kind === 'editClose') { w.edit_close(); return { closed: true }; }
    if (a.kind === 'editPatchDrawn') {
      if (w.edit_patch_drawn(a.region)) return { error: infoOf().error ?? 'no patch to draw' };
      return { control: take(w.patch_control_ptr(), w.patch_control_len()).buffer, grid: take(w.patch_grid_ptr(), w.patch_grid_len()).buffer, lines: take(w.patch_lines_ptr(), w.patch_lines_len()).buffer, info: infoOf() };
    }
    if (a.kind === 'editBrush') {
      const s = a.samples, changes = [], regions = new Map();
      let info = null, region;
      for (let i = 0; i + 4 < s.length; i += 5) {
        if (w.edit_brush(s[i], s[i + 1], s[i + 2], s[i + 3], s[i + 4], a.target)) return { error: infoOf().error ?? 'the brush failed' };
        info = infoOf();
        region ??= info.region;
        for (const r of info.regions) regions.set(r.region, r);
        changes.push(take(w.edit_ptr(), w.edit_len()));
      }
      const all = new Uint8Array(changes.reduce((n, c) => n + c.length, 0));
      changes.reduce((at, c) => { all.set(c, at); return at + c.length; }, 0);
      return { info: { ...(info ?? {}), region, regions: [...regions.values()] }, changes: all.buffer, secs: (performance.now() - t0) / 1000 };
    }
    // the regions an operation on several takes, written where the module reads them (edit.rs's edit_list)
    const listTo = (regions) => {
      const words = Uint32Array.from(regions ?? []), at = w.edit_list(words.length);
      new Uint32Array(w.memory.buffer, at, words.length).set(words);
    };
    const call = {
      editOpen: () => w.edit_open(a.tol ?? 0, a.face ?? 0),
      editStart: () => w.edit_from_painting(),
      editBucket: () => { seamsTo(w, a.seams); return w.edit_bucket(a.facet); },
      editStrokeEnd: () => w.edit_stroke_end(a.type ?? 0, a.tol ?? 0),
      editRemove: () => w.edit_remove(a.region),
      editRetype: () => w.edit_retype(a.region, a.type ?? 0, a.facet ?? -1, a.tol ?? 0),
      editMerge: () => { listTo(a.regions); return w.edit_merge(a.facet ?? -1); },
      editRemoveListed: () => { listTo(a.regions); return w.edit_remove_listed(); },
      editRetypeListed: () => { listTo(a.regions); return w.edit_retype_listed(a.type ?? 0, a.tol ?? 0); },
      editUndo: () => w.edit_undo(),
      editRedo: () => w.edit_redo(),
      editClear: () => w.edit_clear(),
      editDiscard: () => w.edit_discard(),
      editRemoveDemoted: () => w.edit_remove_demoted(),
      editPaintRest: () => { seamsTo(w, a.seams); return w.edit_paint_rest(); },
      editPatchSpace: () => { seamsTo(w, a.seams); return w.edit_patch_space(a.facet); },
      editPatch: () => { seamsTo(w, a.seams); return a.swept ? w.edit_extrusion(a.facet, a.tol ?? 0) : w.edit_patch(a.facet, a.tol ?? 0); },
      editPatchTol: () => w.edit_patch_tol(a.region, a.tol ?? 0),
      editPatchStep: () => w.edit_patch_step(a.region, a.finer ? 1 : 0),
      editPatchAuto: () => w.edit_patch_auto(a.region, a.auto ? 1 : 0),
      editPatchGuides: () => {
        const words = a.words ?? new Uint32Array(1), at = w.edit_guides(words.length);
        new Uint32Array(w.memory.buffer, at, words.length).set(words);
        return w.edit_patch_guides(a.region);
      },
    }[a.kind];
    if (!call) return { error: `no such edit: ${a.kind}` };
    const failed = call();
    const info = infoOf();
    if (failed && a.kind === 'editOpen') painted = null;
    if (failed) return { error: info.error ?? 'the edit failed' };
    return { info, changes: take(w.edit_ptr(), w.edit_len()).buffer, dist: take(w.edit_dist_ptr(), w.edit_dist_len()).buffer, secs: (performance.now() - t0) / 1000 };
  } catch (err) {
    // a trap (the module stopped): the instance is of no more use
    painted = null;
    return { error: String(err?.message ?? err), broken: true };
  }
}
// the buffers of an answer of editWith, to hand over
const editMoved = (out) => [out.changes, out.dist, out.glb, out.clouds, out.overlaps, out.sharing, out.bodies, out.control, out.grid, out.lines, out.data].filter(Boolean);

// where pairs of fitted surfaces meet (the Surface view; web/wasm/src/meet.rs), on one instance kept: `a.jobs`, each its
// request as the module reads it (`data`, a Float64Array) and `reach`: { id, met: [the module's info, or { error }] }
let meeting = null;
async function meetWith(module, a) {
  meeting ??= (await WebAssembly.instantiate(module, { env: { now: () => performance.now() / 1000, tell: () => {} } })).exports;
  return { id: a.id, met: metBy(meeting, a) };
}
// the same on the instance that keeps the painting, for pairs with a patch or an extrusion of it (which only it has)
function meetKeptWith(a) {
  if (!painted) return { error: 'no painting kept: paint again' };
  try { return { met: metBy(painted, a) }; } catch (err) { painted = null; return { error: String(err?.message ?? err), broken: true }; }
}
function metBy(w, a) {
  const met = [];
  for (const { data, reach } of a.jobs) {
    const bytes = new Uint8Array(data.buffer, data.byteOffset, data.byteLength), at = w.input(bytes.length);
    new Uint8Array(w.memory.buffer, at, bytes.length).set(bytes);
    w.meet(a.tol, reach);
    met.push(JSON.parse(new TextDecoder().decode(new Uint8Array(w.memory.buffer, w.info_ptr(), w.info_len()).slice())));
  }
  return met;
}

// experimental: the shapes that can be made (untessellator_shapes::catalogue), on an instance of `module`: { catalogue }
async function shapesWith(module) {
  const env = { now: () => performance.now() / 1000, tell: () => {} };
  const w = (await WebAssembly.instantiate(module, { env })).exports;
  w.shapes();
  return { catalogue: JSON.parse(new TextDecoder().decode(new Uint8Array(w.memory.buffer, w.info_ptr(), w.info_len()).slice())) };
}

// experimental: the shape at `index` of the catalogue made from `values` (its parameters', then the changes'), on an
// instance of `module`: { stl (the bytes of a binary STL), info } or { error }
async function generateWith(module, { index, values }) {
  const env = { now: () => performance.now() / 1000, tell: () => {} };
  const w = (await WebAssembly.instantiate(module, { env })).exports;
  const at = w.input(values.length * 8), view = new DataView(w.memory.buffer, at, values.length * 8);
  values.forEach((v, i) => view.setFloat64(8 * i, v, true));
  const failed = w.generate(index);
  const take = (ptr, len) => new Uint8Array(w.memory.buffer, ptr, len).slice();
  const info = JSON.parse(new TextDecoder().decode(take(w.info_ptr(), w.info_len())));
  if (failed) return { error: info.error ?? 'the shape could not be made' };
  return { stl: take(w.stl_ptr(), w.stl_len()).buffer, info };
}

// an experiment (or the facets, `triangles`) by its kind: its answer, and the buffers to hand over
async function labWith(kind, module, bytes, a) {
  if (kind === 'meet') return [await meetWith(module, a), []];
  if (kind.startsWith('manual')) return manualWith(module, bytes, { ...a, kind });
  if (kind === 'triangles') { const out = await trianglesWith(module, bytes); return [out, out.triangles ? [out.triangles] : []]; }
  if (kind === 'shapes') return [await shapesWith(module), []];
  if (kind === 'generate') { const out = await generateWith(module, a); return [out, out.stl ? [out.stl] : []]; }
  if (kind === 'steps') { const out = await stepsWith(bytes, a); return [out, [out.steps, out.lists, out.times].filter(Boolean)]; }
  if (kind === 'likeness') { const out = await likenessWith(module, bytes); return [out, [out.likeness, out.owner, out.outlines].filter(Boolean)]; }
  if (kind === 'waves') { const out = await wavesWith(module, bytes); return [out, [out.edges].filter(Boolean)]; }
  if (kind === 'fronts') { const out = await frontsWith(module, bytes); return [out, [out.edges].filter(Boolean)]; }
  if (kind === 'borders') { const out = await bordersWith(module, bytes); return [out, [out.lines, out.chains].filter(Boolean)]; }
  if (kind === 'regions') { const out = await regionsWith(module, bytes); return [out, [out.owner, out.stats, out.lines].filter(Boolean)]; }
  const out = await planesWith(module, bytes, a.tol);
  return [out, [out.owner].filter(Boolean)];
}

if (typeof WorkerGlobalScope !== 'undefined' && self instanceof WorkerGlobalScope) {
  self.onmessage = async (e) => {
    // a module it asked for (fromPage)
    if (e.data.given) return;
    const { bytes, tol, face, flow, module, kind, seams } = e.data;
    try {
      // the solid of the painting this worker made (kept idle for it since)
      if (kind === 'patch') {
        const out = patchWith(e.data.group);
        self.postMessage(out, patchMoved(out));
        return;
      }
      if (kind === 'meetKept') { self.postMessage(meetKeptWith(e.data)); return; }
      if (kind === 'solid' || kind === 'faults' || kind === 'gaps' || kind === 'surfacesSolid' || kind === 'surfacesGaps') {
        const out = kind === 'solid' ? solidWith(e.data.name, e.data.budget) : kind === 'gaps' ? gapsWith() : kind === 'surfacesSolid' ? surfacesSolidWith(e.data.name) : kind === 'surfacesGaps' ? surfacesGapsWith() : faultsWith();
        self.postMessage(out, solidMoved(out));
        return;
      }
      // one body of the painting this worker made, painted anew
      if (kind === 'body') {
        const out = bodyWith(e.data);
        self.postMessage(out, paintingMoved(out));
        return;
      }
      // the painting kept edited by hand (the Edit state), or the file opened to be painted by hand
      if (kind?.startsWith('edit')) {
        const out = await editWith({ ...e.data, module: kind === 'editOpen' || kind === 'editRestore' ? await moduleOf(module) : null });
        self.postMessage(out, editMoved(out));
        return;
      }
      if (kind) {
        const [out, moved] = await labWith(kind, await moduleOf(module), bytes, e.data);
        self.postMessage(out, moved);
        return;
      }
      const out = await paintWith(await moduleOf(module), bytes, tol, face, flow, (event) => self.postMessage({ event }), seams);
      self.postMessage(out, paintingMoved(out));
    } catch (err) {
      // a trap (the module stopped) or a load failure
      self.postMessage({ error: String(err?.message ?? err) });
    }
  };
} else {
  // on the page's own thread (no worker could start): the same painting, called directly
  self.untessellatorPaint = paintWith;
  self.untessellatorSolid = solidWith;
  self.untessellatorFaults = faultsWith;
  self.untessellatorGaps = gapsWith;
  self.untessellatorSurfacesSolid = surfacesSolidWith;
  self.untessellatorSurfacesGaps = surfacesGapsWith;
  self.untessellatorBody = bodyWith;
  self.untessellatorPatch = patchWith;
  self.untessellatorMeetKept = meetKeptWith;
  // (not untessellatorEdit: that is the Edit state's own, edit.js)
  self.untessellatorEditing = async (a) => editWith({ ...a, module: a.kind === 'editOpen' || a.kind === 'editRestore' ? await moduleOf(a.module) : null });
  // a new file: the painting kept on the page's thread let go
  self.untessellatorForget = () => { painted = null; };
  self.untessellatorLab = async (kind, module, bytes, a) => (await labWith(kind, module, bytes, a))[0];
}
