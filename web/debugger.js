// The step-by-step debugger (experimental bar, Debug): the painting recorded decision by decision by the debug module
// (pkg/untessellator_web_debug.wasm, the core's `steps` feature; see web/wasm/src/debug.rs), played back on the mesh.
//
// First an index: the painting recorded with its coarse events only (stages, regions, explorations), and the clock read
// every so many events, which gives the timeline its times (the index runs at nearly the painting's own speed). Then the
// decisions in full from the first up to a chunk's worth; stepping or jumping past them records further (the painting
// is deterministic: the same decision has the same number on every run). Each decision moves a state (each facet's
// region, the region explored and its border, the regions' clouds and surfaces); snapshots of it every KEY events make
// stepping back and jumping quick. The bar's colourings (Plain, Group, Type, Deviation, Face distance) show the
// state at the decision selected: each region's facets, its kind and its surface as they are then.

const REC = 40; // bytes an event
const NONE = 0xffffffff;
const KEY = 1000; // events between snapshots
const CHUNK = 400000; // events recorded at a time past the last loaded

// `ctx.recorded` (optional): a recording made already (the worker's steps answer: { steps, lists, times, info }), played
// in place of recording the painting; `ctx.before` its start ({ owner: each facet's region key, -1 none; surf, size:
// Maps by key }), `ctx.back` ({ label, go }) a button out of it, `ctx.closed` told when the debugger closes otherwise
export async function start(ctx) {
  const { THREE, $, S, labMesh, labPanel, labStatus, labRoot, renderer, camera, controls, planeColor, PREVIEW, lab } = ctx;
  const labRun = ctx.recorded ? async () => ctx.recorded : ctx.labRun;
  const LEVELS = ['very unlikely', 'possible', 'likely', 'highly likely'];
  // what its bin shows of hypothesis `h`'s surface: a plane's facets, else its places and their arc
  const seenOf = (h) => (h.kind === 'plane' ? `${h.snap.places} facets` : `${h.snap.nEff.toFixed(2)} effective places of ${h.snap.places} along its curvature, over ${h.snap.arc.toFixed(1)}°${Number.isNaN(h.snap.taper) ? '' : `, its radius changing by ${h.snap.taper.toFixed(2)} × how far they lie off it${h.snap.taper >= 3 ? '' : ' (under 3: it may as well be a cylinder, so only possible)'}`}`);
  const num = (id) => { const v = parseFloat($(id).value); return Number.isFinite(v) && v > 0 ? v : 0; };
  const tol = num('tol'), face = num('face'), flow = ctx.flowAsked();

  // ── the index: coarse events and the clock ──────────────────────────────────
  labStatus(`Debugger: recording ${S.file.name}'s index…`, 'busy');
  const index = await labRun('steps', { tol, face, flow, from: 0, to: 0, sample: 64 });
  if (index.error) { labStatus(`Debugger failed: ${index.error}`, 'error'); return; }
  const info = index.info;
  const count = info.count;
  const C = Object.fromEntries(info.codes.map((n, i) => [n, i]));
  // steps::Change's names, in order (debug.rs)
  const K = info.kinds, R = info.refused, CHANGES = info.changes;
  const T = new Float64Array(index.times);
  let tSeq = new Float64Array(T.length / 2), tAt = new Float64Array(T.length / 2);
  for (let i = 0; i < tSeq.length; i++) { tSeq[i] = T[2 * i]; tAt[i] = T[2 * i + 1]; }
  const t0 = tAt.length ? tAt[0] : 0, tEnd = tAt.length ? tAt[tAt.length - 1] - t0 : 1;
  // an event's time (seconds from the first reading), interpolated between the index's readings round it
  const timeOf = (seq) => {
    if (!tSeq.length) return 0;
    let lo = 0, hi = tSeq.length - 1;
    if (seq <= tSeq[0]) return 0;
    if (seq >= tSeq[hi]) return tAt[hi] - t0;
    while (hi - lo > 1) { const m = (lo + hi) >> 1; if (tSeq[m] <= seq) lo = m; else hi = m; }
    const f = (seq - tSeq[lo]) / Math.max(1e-9, tSeq[hi] - tSeq[lo]);
    return tAt[lo] + f * (tAt[hi] - tAt[lo]) - t0;
  };
  // the index's coarse events, decoded: the timeline's stage bands and marks
  const coarse = decode(index.steps);
  const strings = info.strings; // the index's strings; each recording has its own (records name them by index)
  // the stages and, inside them, their phases (a pass's merges, its seeding, ...), each a band
  const stages = [];
  {
    const open = [];
    for (const e of coarse) {
      if (e.code !== C.stage && e.code !== C.phase) continue;
      const phase = e.code === C.phase;
      if (e.sub) open.push({ from: e.seq, name: phase ? strings[e.a] : `${strings[e.a]} ${strings[e.b]}`, depth: open.length, phase });
      else { const s = open.pop(); if (s) { s.to = e.seq; stages.push(s); } }
    }
  }
  const explores = coarse.filter((e) => e.code === C.explore_begun).map((e) => e.seq);
  // the timed events, each a bar from its start (its end less what it took) to its end: the attempts (a merge, a
  // simpler kind, a refit, an exploring fit) and, a row below, every fit of a region's facets as a kind
  const attempts = coarse.filter((e) => [C.tried, C.refit, C.explore_fit, C.explore_level, C.explore_check].includes(e.code));
  const fits = coarse.filter((e) => e.code === C.fitted);
  // the work that decides nothing but takes time (facets tested, pieces found, scores measured), a row of its own
  const works = coarse.filter((e) => e.code === C.worked);
  const timed = new Set([C.tried, C.refit, C.explore_fit, C.explore_level, C.explore_check, C.fitted, C.worked]);
  // the NG walk's hypotheses' changes (born, proven, refitted, refit refused, ...: steps::Change), each a
  // mark at every zoom; refits the brightest
  const hypChanges = coarse.filter((e) => e.code === C.explore_hypothesis);
  const CHANGE_COL = ['#2f6fdb', '#1a7f37', '#00c853', '#ff6d00', '#9e9e9e', '#5b9be6', '#8e44ad', '#c0392b', '#7f8c8d', '#000000', '#16a085', '#d50000'];
  // the timed events' starts as readings too: the decisions before one (by number) were made before it began, so
  // they are not spread over the time it took (the clock is read at its end, not between the decisions before it). A
  // start goes just before its event's number; one round others (an attempt round its fits) begins before them, so
  // its reading is raised to theirs: the readings never go back in time.
  {
    const pts = [];
    for (let i = 0; i < tSeq.length; i++) pts.push([tSeq[i], tAt[i]]);
    for (const e of [...attempts, ...fits, ...works]) if (e.y > 0) pts.push([e.seq - 0.5, timeOf(e.seq) + t0 - e.y]);
    pts.sort((a, b) => a[0] - b[0]);
    for (let i = 1; i < pts.length; i++) pts[i][1] = Math.max(pts[i][1], pts[i - 1][1]);
    tSeq = Float64Array.from(pts, (p) => p[0]);
    tAt = Float64Array.from(pts, (p) => p[1]);
  }

  // ── the full recording, from the first event up to `loaded` ─────────────────
  let rec = null; // { ev (decoded), lists (Uint32Array), strings, loaded }
  async function load(to) {
    labStatus(`Debugger: recording the decisions up to ${to.toLocaleString()} of ${count.toLocaleString()}…`, 'busy');
    let out;
    try { out = await labRun('steps', { tol, face, flow, from: 0, to, sample: 1e12 }); } catch (err) { out = { error: err.message ?? String(err) }; }
    if (out.error) { labStatus(`Debugger failed: ${out.error}`, 'error'); return false; }
    rec = { ev: decode(out.steps).filter((e) => e.seq < to), lists: new Uint32Array(out.lists), strings: out.info.strings, loaded: Math.min(to, count), truncated: out.info.truncated };
    keys.length = 0;
    labStatus(`Debugger: ${rec.ev.length.toLocaleString()} decisions loaded of ${count.toLocaleString()}${rec.truncated ? ' (cut short: too many)' : ''}.`);
    return true;
  }

  // ── the mesh, coloured by the state ─────────────────────────────────────────
  if (!labMesh(null, 'Debugger')) return;
  lab.view = 'debug';
  ctx.opened();
  const mesh = labRoot.children.find((o) => o.isMesh);
  const geo = mesh.geometry;
  const n = geo.getAttribute('position').count / 3;
  if (n !== info.facets) { labStatus(`Debugger: the preview has ${n} facets, the recording ${info.facets}.`, 'error'); return; }
  const colors = geo.getAttribute('color');
  const pos = geo.getAttribute('position');
  const centroid = (f) => new THREE.Vector3(
    (pos.getX(3 * f) + pos.getX(3 * f + 1) + pos.getX(3 * f + 2)) / 3,
    (pos.getY(3 * f) + pos.getY(3 * f + 1) + pos.getY(3 * f + 2)) / 3,
    (pos.getZ(3 * f) + pos.getZ(3 * f + 1) + pos.getZ(3 * f + 2)) / 3);

  // the state the decisions move
  // regions by key: a region of the fill by its number; `surf` each one's surface
  // now ({ kind, p: its numbers, on: the distance its corners are on it within }), `size` its facets
  const before = ctx.before;
  const fresh = () => ({ owner: before ? Int32Array.from(before.owner) : new Int32Array(n).fill(-1), reached: new Int32Array(n).fill(-1), clouds: new Map(), explore: null, stages: [], surf: new Map(before?.surf ?? []), size: new Map(before?.size ?? []), hyps: new Map(), scout: null, phase: null, decided: [] });
  let st = fresh();
  let at = 0; // the next event to apply (rec.ev index): the state is after rec.ev[at - 1]
  const keys = []; // [index, state], every KEY events
  const list = (b, c) => rec.lists.subarray(b, b + c);
  const grow = (r, k) => { if (r >= 0) st.size.set(r, (st.size.get(r) ?? 0) + k); };
  // a surface's nine numbers (web/wasm/src/debug.rs: its eight, then `on`), at `at` in the lists
  const numbersAt = (at, n = 9) => { const dv = new DataView(rec.lists.buffer, rec.lists.byteOffset), p = new Float64Array(n); for (let i = 0; i < n; i++) p[i] = dv.getFloat64(4 * (at + 2 * i), true); return p; };
  // a scouting's snapshot (web/wasm/src/debug.rs, ExploreScouted)
  function scoutedOf(e) {
    const dv = new DataView(rec.lists.buffer, rec.lists.byteOffset), q = (i) => dv.getFloat64(4 * (e.d + 2 * i), true);
    const last = Number.isNaN(q(3)) ? null : { facet: q(3), from: q(4), alike: q(5), cost: q(6) };
    const kinds = Array.from({ length: e.sub }, (_, k) => ({ kind: K[k], at: q(7 + 4 * k), misfits: q(8 + 4 * k), pending: !!q(9 + 4 * k), by: Number.isNaN(q(10 + 4 * k)) ? null : q(10 + 4 * k) }));
    return { size: e.a, waiting: e.b, most: q(0), tries: q(1), reach: q(2), last, kinds, area: q(7 + 4 * e.sub) };
  }
  // whether the scouting goes on (it is all done before any surface is tried), then the kinds unsettled
  const scoutingOn = (s) => s.size < s.most && s.waiting > 0;
  function scoutingWords(s) {
    if (scoutingOn(s)) return 'goes on, no surface tried yet';
    const left = s.kinds.filter((k) => k.pending).length;
    const end = s.size >= s.most ? 'done' : 'done: no open neighbour left';
    return left ? `${end}, ${left} kind${left > 1 ? 's' : ''} unsettled` : `${end}, every kind settled`;
  }
  const cloudOf = (r) => { if (!st.clouds.has(r)) st.clouds.set(r, new Set()); return st.clouds.get(r); };
  function apply(e) {
    switch (e.code) {
      case C.stage: if (e.sub) st.stages = [...st.stages, `${rec.strings[e.a]} ${rec.strings[e.b]}`]; else st.stages = st.stages.slice(0, -1); break;
      case C.fill_begun:
        st.owner.fill(-1); st.reached.fill(-1); st.clouds = new Map(); st.explore = null;
        for (const m of [st.surf, st.size]) for (const k of [...m.keys()]) if (k >= 0) m.delete(k);
        return true;
      // the regions may overlap: a facet of several is shown as it is painted, the largest one's; a region's size is all it holds
      case C.region_added:
        for (const f of list(e.b, e.c)) if (st.owner[f] < 0 || st.size.get(st.owner[f]) < e.c) st.owner[f] = e.a;
        grow(e.a, e.c);
        return true;
      case C.reached: st.reached[e.b] = e.a; break;
      case C.given: grow(st.owner[e.b], -1); st.owner[e.b] = e.a; grow(e.a, 1); st.reached[e.b] = -1; break;
      case C.released: grow(st.owner[e.b], -1); st.owner[e.b] = -1; break;
      case C.merged:
        for (let f = 0; f < n; f++) if (st.owner[f] === e.a) st.owner[f] = e.b;
        grow(e.b, st.size.get(e.a) ?? 0); st.size.delete(e.a); st.surf.delete(e.a); st.clouds.delete(e.a);
        return true;
      case C.surfaced: {
        const p = numbersAt(e.b), kind = K[e.sub];
        st.surf.set(e.a, { kind, p, on: p[8], cos: Math.cos(p[6]), sin: Math.sin(p[6]) });
        // the colours of its facets change in the views that show the surface
        return view !== 'mesh' && view !== 'group';
      }
      case C.cloud: {
        const c = cloudOf(e.a === NONE ? -1 : e.a);
        if (e.sub === 0) c.add(e.b); else if (e.sub === 1) { c.delete(e.c); c.add(e.b); } else c.delete(e.b);
        break;
      }
      case C.cloud_set: st.clouds.set(e.a, new Set(list(e.b, e.c))); break;
      case C.explore_begun: st.explore = { seed: e.b, facets: new Set([e.b]), border: new Set(), held: new Set() }; st.hyps = new Map(); st.scout = { now: null, last: null, region: [{ facet: e.b, seq: e.seq }], shut: [0, 0, 0], tries: {} }; st.decided = []; return true;
      // the NG walk's hypotheses (each entry replaced, never changed: the snapshots share them)
      case C.explore_hypothesis: {
        const h = st.hyps.get(e.a) ?? { id: e.a, born: e.seq, snap: null, changes: [] };
        st.hyps.set(e.a, { ...h, kind: K[e.sub & 0xff], changes: [...h.changes, { seq: e.seq, change: e.sub >> 8, other: e.d, bin: e.b, size: e.c }] });
        break;
      }
      case C.explore_bin: {
        const h = st.hyps.get(e.a) ?? { id: e.a, born: e.seq, snap: null, changes: [] };
        const dv = new DataView(rec.lists.buffer, rec.lists.byteOffset), q = new Float64Array(29);
        for (let i = 0; i < 29; i++) q[i] = dv.getFloat64(4 * (e.d + 2 * i), true);
        const kind = K[e.sub & 0xff], p = q.slice(0, 8);
        st.hyps.set(e.a, { ...h, kind, snap: { seq: e.seq, facets: list(e.b, e.c), s: { kind, p, cos: Math.cos(p[6]), sin: Math.sin(p[6]) }, proven: !!(e.sub & 256), starved: !!(e.sub & 512), ended: !!(e.sub & 1024), level: (e.sub >> 11) & 3, misses: q[8], followed: q[9], bornWith: q[10], fittedAt: q[11], arc: q[12], nEff: q[13], places: q[14], fitDev: q[15], limit: q[16], fresh: q[17], taper: q[18], area: q[19], noise: q[20], spread: q[21], span: q[22], rough: q[23], perimeters: q[24], score: q[25], faceAvg: q[26], faceMax: q[27], base: q[28] } });
        break;
      }
      // a facet not in a hypothesis's bin: counted by why, the farthest of each, the last kept
      case C.explore_missed: {
        const h = st.hyps.get(e.a) ?? { id: e.a, born: e.seq, snap: null, changes: [] };
        const m = h.missed ?? { n: [0, 0, 0, 0, 0], far: [0, 0, 0, 0, 0], last: null };
        const n = m.n.slice(), far = m.far.slice();
        n[e.sub]++; far[e.sub] = Math.max(far[e.sub], e.x);
        st.hyps.set(e.a, { ...h, missed: { n, far, last: { seq: e.seq, facet: e.b, sub: e.sub, x: e.x, most: e.c / 1e3 } } });
        break;
      }
      // a hypothesis's counters between its snapshots, as the walk holds them (the facet into its bin when it joined)
      case C.explore_tally: {
        const h = st.hyps.get(e.a);
        if (!h?.snap) break;
        const snap = { ...h.snap, fresh: e.c, misses: e.d, followed: e.x, area: e.y };
        if (e.sub & 1) { snap.facets = [...h.snap.facets, e.b]; st.explore?.held.add(e.b); }
        st.hyps.set(e.a, { ...h, snap });
        break;
      }
      // why the last facet joined a hypothesis's bin: the decision, for the details' link
      case C.explore_admitted: {
        const h = st.hyps.get(e.a);
        const [noise, spread, span] = numbersAt(e.d, 15).slice(12);
        if (h) st.hyps.set(e.a, { ...h, snap: h.snap && { ...h.snap, noise, spread, span }, admitted: { seq: e.seq, facet: e.b } });
        break;
      }
      // the choices among the hypotheses, each its steps in words (replaced, never changed, as the hypotheses)
      case C.explore_deciding: {
        const step = { seq: e.seq, words: decidingWords(e) }, all = st.decided, now = all[all.length - 1];
        // a round's, up to its end (8; of the widest round all there is), then the walk's
        const begins = e.sub === 0 || !now || now.over;
        const choice = begins ? { name: e.sub === 0 && e.b ? 'The winner' : `Round ${all.length + 1}`, steps: [step] } : { ...now, steps: [...now.steps, step] };
        st.decided = [...(begins ? all : all.slice(0, -1)), { ...choice, over: e.sub === 8 }];
        break;
      }
      case C.explore_joined: if (st.explore) { st.explore.facets.add(e.b); st.explore.border.delete(e.b); } break;
      case C.explore_reached: st.explore?.border.add(e.b); break;
      // the scouting (replaced, never changed, as the hypotheses): its last snapshot, its region in the order the facets
      // joined it (each with its decision), the last facet scouted, the steps
      // refused by why, each kind's fits tried for a birth (the fits of the births' phase; the others are refits)
      case C.explore_scouted: {
        const now = scoutedOf(e);
        st.scout = { ...st.scout, now, last: now.last ? { ...now.last, seq: e.seq } : st.scout?.last ?? null, region: now.last ? [...(st.scout?.region ?? []), { facet: now.last.facet, seq: e.seq }] : st.scout?.region ?? [] };
        break;
      }
      case C.explore_refused: if (st.scout && e.sub < 3) { const shut = st.scout.shut.slice(); shut[e.sub]++; st.scout = { ...st.scout, shut }; } break;
      case C.phase: st.phase = e.sub ? rec.strings[e.a] : null; break;
      case C.explore_fit:
        if (st.scout && st.phase === 'exploring: births') st.scout = { ...st.scout, tries: { ...st.scout.tries, [K[e.sub & 0xff]]: [...(st.scout.tries[K[e.sub & 0xff]] ?? []), { seq: e.seq, size: e.a, on: e.b, far: e.x, why: rec.strings[e.d], held: !!(e.sub >> 8) }] } };
        break;
      case C.explore_ended: { const was = st.explore; st.explore = null; return was ? [...was.facets, ...was.border, ...was.held] : true; }
      default: break;
    }
    return false;
  }
  const cloneOf = (s) => ({ owner: s.owner.slice(), surf: new Map(s.surf), size: new Map(s.size), reached: s.reached.slice(), clouds: new Map([...s.clouds].map(([k, v]) => [k, new Set(v)])), explore: s.explore && { seed: s.explore.seed, facets: new Set(s.explore.facets), border: new Set(s.explore.border), held: new Set(s.explore.held) }, stages: s.stages, hyps: new Map(s.hyps), scout: s.scout, phase: s.phase, decided: s.decided });
  // the state after the first `i` events: from the snapshot at or before, then forward
  function goTo(i) {
    i = Math.max(0, Math.min(i, rec.ev.length));
    if (i < at || i - at > KEY) {
      let k = keys.length - 1;
      while (k >= 0 && keys[k][0] > i) k--;
      if (k >= 0) { at = keys[k][0]; st = cloneOf(keys[k][1]); } else { at = 0; st = fresh(); }
    }
    while (at < i) step1();
    repaintAll();
  }
  // one event forward; returns the facets to paint again (true: all)
  function step1() {
    if (at % KEY === 0 && (!keys.length || keys[keys.length - 1][0] < at)) keys.push([at, cloneOf(st)]);
    const e = rec.ev[at++];
    return apply(e);
  }

  // ── the views ───────────────────────────────────────────────────────────────
  // as the bar's colourings on a painting: Plain (the facets grey), Group (a colour each region), Type (its kind),
  // Deviation (each corner's distance from its region's surface, by the diagonal), Face distance (at each facet's
  // corners and edge midpoints, in mm). The decision's facets, the region explored and the borders over them all.
  const { typeColor, heatAt, HEAT, HEAT_STOPS, NO_SURFACE } = ctx.views;
  let view = ctx.view;
  geo.computeBoundingBox();
  const diag = geo.boundingBox.getSize(new THREE.Vector3()).length() || 1;
  const COL = { explore: new THREE.Color(0xff9f1c), border: new THREE.Color(0xffe08a), held: new THREE.Color(0x8bc34a), reached: new THREE.Color(0xfff4c2), now: new THREE.Color(0xff00d4), from: new THREE.Color(0x00d0ff) };
  const regionColor = new Map();
  const colorOfRegion = (r) => { if (!regionColor.has(r)) regionColor.set(r, planeColor(r)); return regionColor.get(r); };
  const TYPE = Object.fromEntries([...K, 'unpainted'].map((k) => [k, typeColor(k)]));
  let hl = []; // the facets highlighted now
  const cur = () => (at > 0 ? rec.ev[at - 1] : null);
  // facet f's region's key (null: none)
  const keyOf = (f) => (st.owner[f] >= 0 ? st.owner[f] : null);
  // the signed distance of (x, y, z) from surface s (surface.rs's Surface::distance)
  function dist(s, x, y, z) {
    const p = s.p;
    switch (s.kind) {
      case 'plane': return (x - p[0]) * p[3] + (y - p[1]) * p[4] + (z - p[2]) * p[5];
      case 'sphere': return Math.hypot(x - p[0], y - p[1], z - p[2]) - p[3];
      default: {
        const dx = x - p[3], dy = y - p[4], dz = z - p[5], t = dx * p[0] + dy * p[1] + dz * p[2];
        const rx = dx - t * p[0], ry = dy - t * p[1], rz = dz - t * p[2], r = Math.hypot(rx, ry, rz);
        if (s.kind === 'cylinder') return r - p[6];
        if (s.kind === 'cone') return r * s.cos - t * s.sin;
        // a torus: from the point of its spine circle nearest
        if (r < 1e-12) return Math.hypot(t, p[6]) - p[7];
        return Math.hypot(dx - (p[6] * rx) / r, dy - (p[6] * ry) / r, dz - (p[6] * rz) / r) - p[7];
      }
    }
  }
  const corner = (f, k) => [pos.getX(3 * f + k), pos.getY(3 * f + k), pos.getZ(3 * f + k)];
  // Face distance: each facet split in four, its colours apart (made when first shown)
  let faceGeo = null, faceColors = null;
  function faceGeometry() {
    if (faceGeo) return faceGeo;
    const P = new Float32Array(n * 36), v = (f, k) => new THREE.Vector3().fromBufferAttribute(pos, 3 * f + k);
    let w = 0;
    const put = (q) => { q.toArray(P, w); w += 3; };
    for (let f = 0; f < n; f++) {
      const a = v(f, 0), b = v(f, 1), c = v(f, 2), ab = a.clone().lerp(b, 0.5), bc = b.clone().lerp(c, 0.5), ca = c.clone().lerp(a, 0.5);
      for (const q of [a, ab, ca, ab, b, bc, ca, bc, c, ab, bc, ca]) put(q);
    }
    faceGeo = new THREE.BufferGeometry();
    faceGeo.setAttribute('position', new THREE.BufferAttribute(P, 3));
    faceColors = new THREE.BufferAttribute(new Float32Array(n * 36), 3);
    faceGeo.setAttribute('color', faceColors);
    faceGeo.computeVertexNormals();
    return faceGeo;
  }
  const tmp = new THREE.Color();
  function flat(f, c) {
    if (view === 'face') for (let k = 0; k < 12; k++) faceColors.setXYZ(12 * f + k, c.r, c.g, c.b);
    else for (let k = 0; k < 3; k++) colors.setXYZ(3 * f + k, c.r, c.g, c.b);
  }
  function paint(f) {
    const e = cur();
    if (e && hl.length && f === hl[0]) return flat(f, COL.now);
    if (e && hl.length > 1 && f === hl[1]) return flat(f, COL.from);
    if (st.explore?.facets.has(f)) return flat(f, COL.explore);
    if (st.explore?.held.has(f)) return flat(f, COL.held);
    if (st.explore?.border.has(f)) return flat(f, COL.border);
    if (st.owner[f] < 0 && st.reached[f] >= 0) return flat(f, COL.reached);
    const k = keyOf(f), s = k === null ? null : st.surf.get(k);
    switch (view) {
      case 'mesh': return flat(f, PREVIEW);
      case 'group': return flat(f, k === null ? PREVIEW : colorOfRegion(k));
      case 'type': return flat(f, s ? TYPE[s.kind] : TYPE.unpainted);
      case 'deviation': {
        if (!s) return flat(f, NO_SURFACE);
        for (let c = 0; c < 3; c++) {
          const d = Math.abs(dist(s, ...corner(f, c)));
          heatAt(d > 0 ? Math.max(-12, Math.log10(d / diag)) : -12, HEAT.deviation, tmp);
          colors.setXYZ(3 * f + c, tmp.r, tmp.g, tmp.b);
        }
        return;
      }
      case 'face': {
        if (!s) return flat(f, NO_SURFACE);
        const [a, b, c] = [0, 1, 2].map((q) => corner(f, q));
        const mid = (u, v) => [(u[0] + v[0]) / 2, (u[1] + v[1]) / 2, (u[2] + v[2]) / 2];
        const at = [a, mid(a, b), mid(c, a), mid(a, b), b, mid(b, c), mid(c, a), mid(b, c), c, mid(a, b), mid(b, c), mid(c, a)];
        for (let q = 0; q < 12; q++) {
          heatAt(Math.log10(Math.max(Math.abs(dist(s, ...at[q])), 1e-30)), HEAT.face, tmp);
          faceColors.setXYZ(12 * f + q, tmp.r, tmp.g, tmp.b);
        }
        return;
      }
      default: return flat(f, PREVIEW);
    }
  }
  const touchColors = () => { if (view === 'face') faceColors.needsUpdate = true; else colors.needsUpdate = true; };
  function repaintAll() {
    hl = highlightOf(cur());
    for (let f = 0; f < n; f++) paint(f);
    touchColors();
    showNow();
  }
  // the colouring `v` chosen (the bar's)
  function setView(v) {
    view = v;
    mesh.geometry = view === 'face' ? faceGeometry() : geo;
    // chosen while the decisions are still loading: shown once they are (goTo paints them all)
    if (rec) repaintAll();
  }
  lab.setView = setView;
  if (view === 'face') mesh.geometry = faceGeometry();
  const facetEvent = (e) => e && [C.reached, C.not_reached, C.given, C.released, C.cloud, C.explore_joined, C.explore_reached, C.explore_refused, C.explore_begun, C.explore_ended, C.explore_missed, C.explore_admitted, C.explore_tally].includes(e.code);
  function highlightOf(e) {
    if (!facetEvent(e)) return [];
    const two = [C.reached, C.not_reached, C.explore_reached, C.explore_refused, C.explore_admitted].includes(e.code);
    return two ? [e.b, e.c] : [e.b];
  }

  // the cloud of the region the decision is about (or the region explored), as dots
  const dots = new THREE.Points(new THREE.BufferGeometry(), new THREE.PointsMaterial({ size: 9, sizeAttenuation: false, color: 0x111111 }));
  dots.raycast = () => {};
  labRoot.add(dots);
  function showCloud(e) {
    const r = !e ? null : e.code === C.cloud ? (e.a === NONE ? -1 : e.a) : [C.reached, C.not_reached, C.given, C.released, C.refit, C.cloud_set, C.region_added].includes(e.code) ? e.a : null;
    const set = r === null ? null : st.clouds.get(r);
    const p = [];
    for (const f of set ?? []) { const c = centroid(f); p.push(c.x, c.y, c.z); }
    dots.geometry.setAttribute('position', new THREE.Float32BufferAttribute(p, 3));
    dots.geometry.computeBoundingSphere();
    showClouds();
  }
  // the Points toggle: every region's cloud at the decision selected, a region's dots in its colour (the region
  // explored's in its own), as the painting's clouds are drawn
  const all = ctx.cloudPoints();
  for (const p of all.objects) labRoot.add(p);
  $('clouds').disabled = false;
  function showClouds() {
    if (!$('clouds').checked) return;
    const p = [], c = [];
    for (const [r, set] of st.clouds) {
      const col = r < 0 ? COL.explore : colorOfRegion(r);
      for (const f of set) { const q = centroid(f); p.push(q.x, q.y, q.z); c.push(col.r, col.g, col.b); }
    }
    all.set(new Float32Array(p), new Float32Array(c));
  }
  lab.cloudsShown = showClouds;

  // the facet selected's region (when it has one) outlined: its edges with no facet of the region across, a black line
  // 1.5 px wide, kept as the region changes
  let nb = null; // each facet's three neighbours by its edges (corner k to k + 1; -1: none), made when first needed
  function neighbours() {
    if (nb) return nb;
    const id = new Map(), vid = new Int32Array(3 * n);
    for (let i = 0; i < 3 * n; i++) {
      const key = `${pos.getX(i)},${pos.getY(i)},${pos.getZ(i)}`;
      let v = id.get(key);
      if (v === undefined) { v = id.size; id.set(key, v); }
      vid[i] = v;
    }
    nb = new Int32Array(3 * n).fill(-1);
    const open = new Map(), V = id.size;
    for (let f = 0; f < n; f++) for (let k = 0; k < 3; k++) {
      const a = vid[3 * f + k], b = vid[3 * f + (k + 1) % 3], key = Math.min(a, b) * V + Math.max(a, b);
      const o = open.get(key);
      if (o === undefined) open.set(key, 3 * f + k);
      else { nb[3 * f + k] = Math.floor(o / 3); nb[o] = f; open.delete(key); }
    }
    return nb;
  }
  let outline = null;
  function showOutline() {
    const v = $('dbgFacet')?.value ?? '', f = v === '' ? -1 : +v;
    const r = f >= 0 && f < n ? keyOf(f) : null;
    if (outline) outline.visible = false;
    if (r === null) return;
    const adj = neighbours(), seg = [];
    for (let t = 0; t < n; t++) {
      if (keyOf(t) !== r) continue;
      for (let k = 0; k < 3; k++) {
        const u = adj[3 * t + k];
        if (u >= 0 && keyOf(u) === r) continue;
        const i = 3 * t + k, j = 3 * t + (k + 1) % 3;
        seg.push(pos.getX(i), pos.getY(i), pos.getZ(i), pos.getX(j), pos.getY(j), pos.getZ(j));
      }
    }
    if (!seg.length) return;
    if (!outline) { outline = ctx.wideSegments(seg, new THREE.Color(0x000000), 1.5, 3); labRoot.add(outline); }
    // a new geometry each time: three.js keeps an instanced geometry's count of segments from its first drawing
    else { const g = new outline.geometry.constructor().setPositions(seg); outline.geometry.dispose(); outline.geometry = g; }
    outline.visible = true;
  }

  // ── the words for a decision ────────────────────────────────────────────────
  const reg = (r) => (r === NONE ? 'none' : `region ${r}`);
  const ms = (s) => (s >= 1 ? `${s.toFixed(2)} s` : `${(1000 * s).toFixed(2)} ms`);
  const why = (e) => {
    const r = R[e.sub];
    if (r === 'taken') return e.d === NONE ? 'outside the facets explored' : `region ${e.d} has it`;
    if (r === 'bend') return `the edge bends ${e.x.toFixed(1)}°, past the most exploring crosses`;
    if (r === 'off') return `off the surface: its farthest corner ${e.x.toFixed(2)} × the region's tolerance`;
    if (r === 'crease') return 'their sizes differ too much across a curve (a size crease)';
    if (r === 'barrier') return 'the edge between them is a seam drawn (a barrier)';
    if (r === 'soft') return `a soft barrier: its far corner ${e.x.toFixed(1)} tolerances off the curve the region's bends show`;
    return r;
  };
  // in words; `s` the strings of the recording it comes from (the index's or the full one's)
  // why a facet is not in a hypothesis's bin (Event::ExploreMissed), with its number
  const missWords = (sub, x, most) => [
    `a corner ${x.toFixed(2)} × its kind's tolerance off it`,
    `an edge's midpoint ${x.toFixed(2)} × what that edge allows off it (a bin holds up to 1)`,
    `it faces ${x.toFixed(1)}° past what its edges allow, its centre off it too`,
    `across the edge it was tested at it bends ${x.toFixed(2)}° otherwise than the surface does (the hypothesis's noise allows ${most?.toFixed(2)}°)`,
    'it faces the other side of the surface than a facet of the bin beside it: the back of a sheet, or another body\'s face on the same surface',
  ][sub] ?? `why ${sub}`;
  // how far a facet's centroid lies from hypothesis `id`'s surface, and on which side (Event::ExploreMissed, ExploreAdmitted)
  function centroidWords(id, d, tol) {
    const side = d === 0 || (st.hyps.get(id)?.kind ?? 'plane') === 'plane' ? '' : d > 0 ? ', outside it' : ', inside it';
    return `Its centroid lies ${d.toExponential(3)} from the surface (${Math.abs(d / tol).toFixed(2)} × the tolerance${side})`;
  }
  // why a facet joined a hypothesis's bin (explore_admitted), in words: its cost, and its test's measures against their limits
  function admittedWords(e) {
    const dv = new DataView(rec.lists.buffer, rec.lists.byteOffset), q = [];
    for (let i = 0; i < 16; i++) q.push(dv.getFloat64(4 * (e.d + 2 * i), true));
    const [weight, alike, cost, corner, limit, tol, edge, lean, centre, most, bend, bendMost, noise, spread, span, centroid] = q;
    const x = (v) => v.toExponential(3), ok = (pass) => (pass ? 'passes' : 'FAILS');
    const leanW = Number.isNaN(lean)
      ? 'facing not asked (its edges tested within a fixed distance)'
      : lean <= 0
        ? `facing: within what its edges allow (${lean.toFixed(2)}°) — ${ok(true)}`
        : `facing: leans ${lean.toFixed(2)}° past what its edges allow, its centre ${x(centre)} off within ${x(most)} — ${ok(centre <= most)}`;
    return `Facet ${e.b} joins hypothesis ${e.a}'s bin, beside its facet ${e.c}. Why it first: its cost ${cost.toFixed(3)} the least of the bin's open neighbours held: ${(corner / limit).toFixed(3)} (its corner off, in the limit) + ${(weight * (1 - alike)).toFixed(3)} (${weight}, by how likely the surface is, × 1 less its likeness ${alike.toFixed(3)} to facet ${e.c}). Its test: farthest corner ${x(corner)} off (${(corner / tol).toFixed(2)} × the kind's tolerance ${x(tol)}), the limit ${x(limit)} (${(limit / tol).toFixed(2)} ×) — ${ok(corner <= limit)}; farthest edge midpoint ${edge.toFixed(3)} × what it allows (up to 1) — ${ok(edge <= 1)}; ${leanW}; across the edge to facet ${e.c} it bends ${bend.toFixed(2)}° otherwise than the surface does, the hypothesis's noise allowing ${bendMost.toFixed(2)}° — ${ok(bend <= bendMost)} (the noise with it: ${noise.toFixed(2)}°). ${centroidWords(e.a, centroid, tol)}; the spread (span) with it: ${x(spread)} (${x(span)}).`;
  }
  // a step of the choice among the hypotheses (web/wasm/src/debug.rs, deciding), in words: what it finds and why
  // how many numbers fix a surface of each kind: no more facets tell nothing of it (spread_ng::free_parameters)
  const FREE = { plane: 3, sphere: 4, cylinder: 5, cone: 6, torus: 7 };
  // how much the spread counts in a score against the deviation, as a power (explore_ng.rs's SPREAD_WEIGHT)
  const SPREAD_WEIGHT = 0.1;
  function decidingWords(e) {
    const [p, q, r] = numbersAt(e.d, 4), x = (v) => v.toExponential(3), yes = !!e.b;
    const open = e.c === 1 ? 'one hypothesis open' : `${e.c} hypotheses open`;
    const name = (id) => { const h = st.hyps.get(id); return `#${id}${h ? ` ${h.kind}` : ''}`; };
    const times = (a, b) => (b > 0 && Number.isFinite(a / b) ? `, ${(a / b).toFixed(2)} times as good` : '');
    switch (e.sub) {
      case 0: return yes
        ? `The walk is over: the winner is chosen among the ${open}.`
        : `Every kind has had its turn with a hold limit of at most ${x(p)}: is there a clear winner among the ${open}?`;
      case 1: { const [, , , dev, face, base] = numbersAt(e.d, 6), curved = K[e.b >> 3] !== 'plane', least = `the least for so many facets (${e.c <= FREE[K[e.b >> 3]] ? 'the tolerance: too few to tell' : 'the rounding of the mesh'})`, as = (v) => (v > q ? x(v) : `counted as ${x(q)}, ${least}`); return `#${e.a} ${K[e.b >> 3]}: ${LEVELS[e.b & 3]}, ${e.b & 4 ? 'proven' : 'not proven'}. Its facets' farthest corner lies ${as(dev)} off it, their average face distance is ${as(face)}, their spread ${as(p)}; its score against planes${curved ? '' : ' and among them'}: its ${e.c} facets over the farthest corner off, in the mesh's tolerance: ${base.toPrecision(4)}${curved ? `; among curves, over the average face distance × the spread to the power ${SPREAD_WEIGHT} too (in the tolerance): ${r.toPrecision(4)}` : ''} (the higher the better).`; }
      case 4: return `${name(e.a)} is the best of its group: of those as good as the highest score, the simplest kind, then the first.`;
      case 5: {
        const takes = !!(e.c & 1), by = (e.c >> 1) & 3, among = e.c >> 3, a = name(e.a), b = name(e.b);
        const which = ['Among planes (no face distance, no spread)', 'Among curves (with the face distance and the spread)', 'The best plane against the best curve (no face distance, no spread)'][among] ?? '';
        // as good as the highest score: the same score, or each measure the score counts within the noise of that one's (the
        // smaller deviation of the two, at least the corners' rounding)
        const asGood = 'as good as the highest score (the same score, or each measure within the noise of that one\'s)';
        if (by === 0) {
          if (takes) return `${which}: ${a} takes the lead from ${b}: its score ${p.toPrecision(4)} is higher than ${q.toPrecision(4)}${times(p, q)}.`;
          if (q >= p) return `${which}: ${b} keeps the lead over ${a}: its score ${q.toPrecision(4)} is higher than ${p.toPrecision(4)}${times(q, p)}.`;
          return `${which}: ${b} keeps the lead over ${a}: ${b} is ${asGood} and ${a} is not, though ${a}'s score ${p.toPrecision(4)} is higher than ${b}'s ${q.toPrecision(4)}.`;
        }
        if (by === 1) return takes ? `${which}: ${a} takes the lead from ${b}: both are ${asGood} (${x(p)} against ${x(q)}), and it is the simpler kind.` : `${which}: ${b} keeps the lead over ${a}: both are ${asGood} (${x(q)} against ${x(p)}), and it is the simpler kind.`;
        return `${which}: ${b} keeps the lead over ${a}: both are ${asGood} (${x(q)} against ${x(p)}), and of the same kind; it was there first.`;
      }
      case 6: return e.a === NONE ? 'None competed: there is no best.' : `The best: ${name(e.a)}.`;
      case 7: {
        const mark = yes ? '✓' : '✗', so = yes ? '' : ' Not a clear winner.';
        switch (e.c) {
          case 1: return `${mark} Proven? ${yes ? 'Yes: its shape shows in its facets.' : 'No: its shape does not show in its facets.'}${so}`;
          case 2: return `${mark} Safe from the next round? A surface found only there lies farther off than this round's limit, so it would need ${p < 1e6 ? Math.ceil(p).toLocaleString() : x(p)} facets to lie as near for each (safe from ${q} on).${so}`;
          default: return `${mark} Holds the facets round the seed? ${yes ? `Yes, all of the first ${p} scouted.` : `No: facet ${q}, one of the first ${p} scouted, is not in its bin.`}${so}`;
        }
      }
      case 8: return yes ? 'A clear winner: no further round.'
        : Number.isNaN(p) ? 'This round had the widest hold limit there is: no further round.'
          : `No clear winner: another round, with a hold limit of at most ${x(p)}.`;
      case 9: return `${name(e.a)} wins. ${yes ? 'Fitted a last time on all of its facets, and that surface is taken.' : 'A last fit on all of its facets is not taken (none, or it does not hold them all closely enough): its surface stays as it was.'}`;
      case 10: return e.c === 1 ? 'No winner: the seed on its own plane.' : `No winner: a plane on the first ${e.c} facets scouted.`;
      case 11: return yes
        ? `${name(e.a)} competes not: an edge midpoint of a facet of it lies ${x(p)} off it past the sag its chord has on it, more than the face tolerance read from the bends, ${x(q)}.`
        : `${name(e.a)} competes not: a facet of it lies ${x(p)} off it at its farthest point (a corner or an edge midpoint), past the face tolerance ${x(q)}.`;
      case 12: return `${name(e.a)} competes not: its tube is wider than the circle it is carried round, so it comes to a point on its axis, and the axis runs through one of its facets.`;
      default: return `step ${e.sub}`;
    }
  }
  function say(e, s = rec.strings) {
    if (!e) return 'The start: nothing decided yet.';
    switch (e.code) {
      case C.stage: return `${e.sub ? 'Begins' : 'Ends'}: step ${s[e.a]}, ${s[e.b]}.`;
      case C.fill_begun: return "The game's fill begins.";
      case C.region_added: return `Region ${e.a}, a ${K[e.sub]}, joins the fill on ${e.c} facets.`;
      case C.reached: return `Facet ${e.b} (beside ${e.c}) put on region ${e.a}'s border: its surface holds it; score ${e.x.toFixed(4)}.`;
      case C.not_reached: return `Facet ${e.b} (beside ${e.c}) not on region ${e.a}'s border: ${why(e)}.`;
      case C.given: return `Facet ${e.b} goes to region ${e.a}: ${['the best-scored on its border', 'claimed by an overfill', 'moved onto the surface beside it, past where the two meet (the borders)'][e.sub] ?? 'given'}${e.c !== NONE ? `, from region ${e.c}` : ''}.`;
      case C.released: return `Region ${e.a} gives up facet ${e.b}.`;
      case C.merged: return `Region ${e.a} merges into region ${e.b}${e.sub ? `, on a ${K[e.sub - 1]} fitted on both` : `, on region ${e.b}'s surface`}.`;
      case C.refit: return `Region ${e.a} fitted again as a ${K[e.sub & 0xff]} on ${e.b} facets, as ${s[e.d]} (${e.c} facets then): ${e.sub >> 8 ? 'kept (it holds every facet)' : 'dropped (some facet off it)'}; its worst corner ${e.x.toFixed(2)} × tolerance; ${ms(e.y)}.`;
      case C.cloud: return `${e.a === NONE ? 'The explored region' : `Region ${e.a}`}'s cloud: facet ${e.b} ${['added', `takes the place of facet ${e.c} (the closest pair's)`, 'dropped'][e.sub]}.`;
      case C.cloud_set: return `Region ${e.a}'s cloud picked whole: ${e.c} facets.`;
      case C.explore_begun: return `Exploring begins from facet ${e.b}.`;
      case C.explore_joined: return `Facet ${e.b} joins the explored region (${e.a} facets now).`;
      case C.explore_reached: return `Facet ${e.b} (beside ${e.c}) put on the explored region's border: the edge bends ${e.x.toFixed(2)}°.`;
      case C.explore_refused: return `Facet ${e.b} (beside ${e.c}) not on the explored region's border: ${why(e)}.`;
      case C.explore_level: return `Exploring's level ended on ${e.a} facets: ${e.b ? `the walk met ${e.b} soft barriers, the nearest ${e.x.toFixed(2)} × tolerance past what the curve allows` : 'no neighbour left to cross'}; ${ms(e.y)}.`;
      case C.explore_check: return e.sub ? `The last result holds the ${e.b} facets joined since its fit: it stands on ${e.a} facets, no fit; ${ms(e.y)}.` : `Facet ${e.c} of the ${e.b} joined since the last fit lies ${e.x.toFixed(2)} × tolerance off it (or faces off it): fitted again on ${e.a} facets; ${ms(e.y)}.`;
      case C.explore_fit: return `${K[e.sub & 0xff]} on the region of ${e.a} facets, fitted on ${e.b}: ${s[e.d]}; its farthest corner ${e.x.toFixed(2)} × tolerance, ${e.c} facets facing off it: ${e.sub >> 8 ? 'ALIVE' : 'dead'}; ${ms(e.y)}.`;
      case C.explore_verdict: return `At ${e.a} facets: ${e.sub ? `a ${K[e.sub - 1]} alive` : 'no kind alive'}: ${s[e.b]}.`;
      case C.explore_ended: return `Exploring from facet ${e.b} ends: a ${K[e.sub]} on ${e.a} of the ${e.c} facets it grew over.`;
      case C.phase: return `${e.sub ? 'Begins' : 'Ends'}: ${s[e.a]}.`;
      case C.explore_checkpoint: return `Checkpoint at ${e.a} facets scouted: ${e.b} hypotheses open, ${e.c} of those facets in no bin.`;
      case C.explore_hypothesis: return `Hypothesis ${e.a}, a ${K[e.sub & 0xff]}: ${CHANGES[e.sub >> 8] ?? e.sub >> 8}${e.d !== NONE ? ` ${e.sub >> 8 === 13 ? 'from' : 'by'} hypothesis ${e.d}` : ''} (its bin ${e.b} facets, ${e.c} scouted).`;
      case C.explore_deciding: return decidingWords(e);
      case C.explore_admitted: return admittedWords(e);
      case C.explore_tally: return `Hypothesis ${e.a}: ${e.sub & 1 ? `facet ${e.b} into its bin, ` : ''}${e.c} new facets, ${e.d} misses, joined by following ${e.x}.`;
      case C.explore_missed: return `Facet ${e.b} not in hypothesis ${e.a}'s bin: ${missWords(e.sub, e.x, e.c / 1e3)}; its hold limit ${e.y.toFixed(2)} × tolerance. ${centroidWords(e.a, ...numbersAt(e.d, 2))}.`;
      case C.explore_bin: return `Hypothesis ${e.a} now: a ${K[e.sub & 0xff]} on ${e.c} facets${e.sub & 256 ? ', proven' : ''}${e.sub & 512 ? ', finished' : ''}${e.sub & 1024 ? ', ended' : ''}.`;
      case C.explore_scouted: { const q = scoutedOf(e); return `Scouting now: ${q.size} facets, ${q.waiting} neighbours waiting; ${scoutingWords(q)}.`; }
      case C.fitted: return `${fitWords(e, s)} (on ${e.a} facets; ${ms(e.y)}).`;
      case C.surfaced: return `Region ${e.a}: on a ${K[e.sub]} now, within ${numbersAt(e.b)[8].toPrecision(3)}.`;
      case C.tried: return `${e.sub ? '✓' : '✗'} ${s[e.c]}${e.a !== NONE ? `: region ${e.a}` : ''}${e.b !== NONE ? ` with region ${e.b}` : ''} (${Math.round(e.x)} ${s[e.c] === 'overfill' ? 'facets claimed' : 'facets'}): ${s[e.d]}; ${ms(e.y)}.`;
      case C.worked: return `Work: ${s[e.c]} (${e.a.toLocaleString()}); ${ms(e.y)}.`;
      default: return `event ${info.codes[e.code] ?? e.code}`;
    }
  }

  // ── the panel ───────────────────────────────────────────────────────────────
  // the playing buttons' icons, in the button's colour (no character has a triangle with one bar at its tip)
  const icon = (d) => `<svg viewBox="0 0 12 12" aria-hidden="true" style="width:0.75em;height:0.75em;fill:currentColor;stroke:none;vertical-align:-0.05em"><path d="${d}"/></svg>`;
  const ICONS = {
    first: icon('M0 1h2v10H0zM7 1v10L2 6zM12 1v10L7 6z'),
    back: icon('M1 1h2v10H1zM11 1v10L3.5 6z'),
    play: icon('M2 0.5v11l9-5.5z'),
    pause: icon('M2 1h3v10H2zM7 1h3v10H7z'),
    step: icon('M9 1h2v10H9zM1 1v10l7.5-5z'),
  };
  labPanel('Debugger', `${ctx.back ? `<button id="dbgBackTo">${ctx.back.label}</button>` : ''}
    <div class="dbg-ctl">
      <button id="dbgFirst" title="The start" aria-label="The start">${ICONS.first}</button>
      <button id="dbgBack" title="One decision back" aria-label="One decision back">${ICONS.back}</button>
      <button id="dbgPlay" title="Play / pause" aria-label="Play / pause">${ICONS.play}</button>
      <button id="dbgStep" title="One decision on" aria-label="One decision on">${ICONS.step}</button>
      <select id="dbgSpeed" title="Decisions a second while playing">
        <option value="2">2/s</option><option value="10">10/s</option><option value="50" selected>50/s</option><option value="300">300/s</option><option value="3000">3000/s</option><option value="1e9">as fast as it goes</option>
      </select>
    </div>
    <div class="dbg-ctl">
      <select id="dbgKind" title="Run on to the next decision of this kind">${info.codes.map((c, i) => `<option value="${i}">${c.replace(/_/g, ' ')}</option>`).join('')}</select>
      <button id="dbgNext" title="Run on to the next decision of the kind chosen (and the facet, the region, when given)">Next ⏭</button>
    </div>
    <div class="dbg-ctl small">
      <label>facet <input type="number" id="dbgFacet" min="0" style="width:6em" title="Only decisions about this facet (click one in the preview)"></label>
      <label>region <input type="number" id="dbgRegion" min="0" style="width:4em" title="Only decisions about this region"></label>
    </div>
    <div id="dbgSay" class="dbg-say"></div>
    <div id="dbgWhere" class="small"></div>
    <div id="dbgFacetLog" class="small dbg-log"></div>
    <div class="small dbg-key">
      <span class="sw" style="background:#ff00d4"></span>the facet decided
      <span class="sw" style="background:#00d0ff"></span>beside it
      <span class="sw" style="background:#ff9f1c"></span>explored
      <span class="sw" style="background:#ffe08a"></span>its border
      <span class="sw" style="background:#8bc34a"></span>past it, in a hypothesis's bin
      <span class="sw" style="background:#fff4c2"></span>on a region's border; ● the cloud
    </div>
    <div id="dbgLegend" class="dbg-legend"></div>`);
  // this debugger's own play button: once it has left the page, the panel is another's (opened over this one without
  // closing it), and this debugger retires at its next event (retire)
  const mine = $('dbgPlay');
  const stale = () => !mine.isConnected;
  // the view's key, at the decision selected
  function legend() {
    const sw = (c) => `<span class="sw" style="background:${typeof c === 'string' ? c : '#' + c.getHexString(THREE.SRGBColorSpace)}"></span>`;
    const live = [...st.size].filter(([, m]) => m > 0).map(([k]) => k);
    const ramp = (from, unit, what) => `<div class="small">${what}</div><div class="ramp" style="background:linear-gradient(90deg,${HEAT_STOPS.join(',')})"></div>
      <div class="ramp-labels">${HEAT_STOPS.map((_, i) => `<span>1e${from + i}${unit}</span>`).join('')}</div>
      <div class="key">${sw(NO_SURFACE)}<span>No surface</span><span></span></div>`;
    const tally = (of) => { const m = {}; for (const k of live) { const t = of(k); m[t] = (m[t] ?? 0) + 1; } return m; };
    let html = '';
    if (view === 'group') html = `<div class="small">${live.length} regions now, each in a colour of its own.</div>`;
    else if (view === 'type') {
      const m = tally((k) => st.surf.get(k)?.kind ?? 'unpainted');
      html = `<div class="key">${[...K, 'unpainted'].map((t) => `${sw(TYPE[t])}<span>${t}</span><span>${m[t] ?? 0}</span>`).join('')}</div>`;
    } else if (view === 'deviation') html = ramp(HEAT.deviation, '', "Each corner's distance from its region's surface now, by the part's diagonal");
    else if (view === 'face') html = ramp(HEAT.face, ' mm', "Distance from its region's surface now at each facet's corners and edge midpoints, in mm");
    $('dbgLegend').innerHTML = html;
  }
  function showNow() {
    const e = cur();
    $('dbgSay').textContent = say(e);
    legend();
    $('dbgWhere').textContent = e ? `decision ${e.seq.toLocaleString()} of ${count.toLocaleString()} · ${timeOf(e.seq).toFixed(4)} s · ${st.stages.join(' › ') || 'between stages'}` : `${count.toLocaleString()} decisions in all`;
    showCloud(e);
    showOutline();
    sp.refresh();
    // the decision selected kept in view: the view follows it when it leaves
    if (e && (where(e.seq) < v0 || where(e.seq) > v1)) { const span = v1 - v0, u = where(e.seq); v0 = Math.min(Math.max(0, u - span / 2), 1 - span); v1 = v0 + span; }
    drawTimeline();
  }

  // ── stepping and playing ────────────────────────────────────────────────────
  let playing = null;
  async function forward(k = 1) {
    if (at + k > rec.ev.length) {
      if (rec.loaded >= count || rec.truncated) { k = rec.ev.length - at; if (k <= 0) { pause(); return false; } }
      else { const here = at; if (!(await load(Math.min(count, rec.loaded + CHUNK)))) return false; st = fresh(); at = 0; goTo(here); }
    }
    const touched = new Set(hl);
    let all = false;
    for (let i = 0; i < k; i++) {
      const r = step1();
      if (r === true) all = true; else if (Array.isArray(r)) for (const f of r) touched.add(f);
      const e = cur();
      if (e && facetEvent(e)) { touched.add(e.b); if (e.code !== C.given) touched.add(e.c); }
    }
    hl = highlightOf(cur());
    if (all) repaintAll();
    else { for (const f of touched) if (f >= 0 && f < n) paint(f); for (const f of hl) paint(f); touchColors(); showNow(); }
    return true;
  }
  const filters = () => ({ facet: $('dbgFacet').value === '' ? null : +$('dbgFacet').value, region: $('dbgRegion').value === '' ? null : +$('dbgRegion').value });
  const about = (e, { facet, region }) => (facet === null || (facetEvent(e) && (e.b === facet || e.c === facet))) && (region === null || ([C.reached, C.not_reached, C.given, C.released, C.refit, C.cloud, C.cloud_set, C.region_added, C.surfaced].includes(e.code) && e.a === region) || ((e.code === C.merged || e.code === C.tried) && (e.a === region || e.b === region)));
  async function next() {
    const kind = +$('dbgKind').value, f = filters();
    for (;;) {
      let i = at;
      while (i < rec.ev.length && !(rec.ev[i].code === kind && about(rec.ev[i], f))) i++;
      if (i < rec.ev.length) { goTo(i + 1); return; }
      if (rec.loaded >= count || rec.truncated) { labStatus('Debugger: no such decision further on.'); return; }
      const here = at;
      if (!(await load(Math.min(count, rec.loaded + CHUNK)))) return;
      at = 0; st = fresh(); goTo(here);
    }
  }
  function pause() { if (playing) cancelAnimationFrame(playing.raf); playing = null; mine.innerHTML = ICONS.play; }
  function play() {
    if (playing) { pause(); return; }
    mine.innerHTML = ICONS.pause;
    playing = { last: performance.now(), owed: 0 };
    const f = filters();
    const tick = async (now) => {
      if (!playing) return;
      if (stale()) { retire(); return; }
      const rate = +$('dbgSpeed').value;
      playing.owed += Math.min(rate * (now - playing.last) / 1000, 20000);
      playing.last = now;
      let k = Math.floor(playing.owed);
      playing.owed -= k;
      // a breakpoint: a facet or a region given stops the playing at its next decision
      if (k > 0 && (f.facet !== null || f.region !== null)) {
        let i = at, j = 0;
        while (j < k && i < rec.ev.length && !about(rec.ev[i], f)) { i++; j++; }
        if (j < k && i < rec.ev.length) { await forward(j + 1); pause(); return; }
      }
      if (k > 0 && !(await forward(k))) { pause(); return; }
      if (playing) playing.raf = requestAnimationFrame(tick);
    };
    playing.raf = requestAnimationFrame(tick);
  }
  $('dbgFirst').onclick = () => { pause(); goTo(0); };
  $('dbgBack').onclick = () => { pause(); goTo(at - 1); };
  $('dbgStep').onclick = () => { pause(); forward(1); };
  $('dbgPlay').onclick = play;
  $('dbgFacet').addEventListener('change', showOutline);
  $('dbgNext').onclick = () => { pause(); next(); };

  // a facet clicked: its decisions (those loaded), each a jump
  const ray = new THREE.Raycaster(), ptr = new THREE.Vector2();
  let down = null;
  const onDown = (e) => { if (stale()) { retire(); return; } down = [e.clientX, e.clientY]; };
  const onUp = (e) => {
    if (stale()) { retire(); return; }
    if (!rec || !down || Math.hypot(e.clientX - down[0], e.clientY - down[1]) > 4) return;
    const r = renderer.domElement.getBoundingClientRect();
    ptr.set(((e.clientX - r.left) / r.width) * 2 - 1, -((e.clientY - r.top) / r.height) * 2 + 1);
    ray.setFromCamera(ptr, camera);
    const hit = ray.intersectObject(mesh, false)[0];
    if (!hit) return;
    const f = view === 'face' ? Math.floor(hit.faceIndex / 4) : hit.faceIndex;
    $('dbgFacet').value = f;
    showOutline();
    const mine = [];
    for (let i = 0; i < rec.ev.length && mine.length < 200; i++) { const x = rec.ev[i]; if (facetEvent(x) && (x.b === f || x.c === f)) mine.push(i); }
    $('dbgFacetLog').innerHTML = `<b>Facet ${f}</b>: ${st.owner[f] >= 0 ? `region ${st.owner[f]}` : 'no region'} now; ${mine.length} decisions loaded about it${mine.length === 200 ? ' (the first 200)' : ''}:` +
      `<ol>${mine.map((i) => `<li><a href="#" data-i="${i}">${rec.ev[i].seq.toLocaleString()}</a> ${say(rec.ev[i])}</li>`).join('')}</ol>`;
    for (const a of $('dbgFacetLog').querySelectorAll('a[data-i]')) a.onclick = (ev) => { ev.preventDefault(); pause(); goTo(+a.dataset.i + 1); };
  };
  renderer.domElement.addEventListener('pointerdown', onDown);
  renderer.domElement.addEventListener('pointerup', onUp);

  // ── the timeline ────────────────────────────────────────────────────────────
  // the whole painting by time (or by decision number), its rows top to bottom: the stages and their phases (a band
  // each, by depth); the attempts (a bar each, from start to end: a merge tried, a simpler kind, a refit, an exploring
  // fit; green done, red not); every fit of a region's facets as a kind (a bar each, by kind; pale when none came
  // out); the work round them that decides nothing (a bar each, the work inside another over it); the fill's decisions
  // and exploring's (a mark each, zoomed in far enough, else how many there are, the darker the more); what is loaded
  // in full. The wheel
  // zooms round the pointer, a drag pans (on the playhead: moves it, the decision under it selected as it goes), a double click on a decision or a bar turns the view onto its facets (the
  // camera looking at them face on, near). The pointer names what is under it: a mark, a
  // bar, or a stretch with nothing recorded (how long, between which decisions, inside which stage); a click
  // selects it. ← → step, + − zoom, 0 all, when the timeline has the focus.
  const bar = document.createElement('div');
  bar.className = 'dbg-bar';
  bar.innerHTML = `<canvas tabindex="0"></canvas><div class="dbg-axis">
    <label><input type="checkbox" id="dbgByTime" checked> by time</label>
    <button id="dbgZoomOut" title="Zoom out (−)">−</button><button id="dbgZoomIn" title="Zoom in round the decision selected (+)">+</button><button id="dbgZoomAll" title="All of it (0)">all</button><button id="dbgCopy" title="Copy every decision recorded, each in full words as the panel tells it, to the clipboard (records them all first)">copy</button>
    <span id="dbgSpan" class="small"></span><span id="dbgHover" class="small dbg-hover"></span></div>`;
  ctx.stage.appendChild(bar);
  // a stale debugger's timeline (its panel another's) takes no event: it retires instead
  for (const type of ['pointerdown', 'pointermove', 'pointerup', 'pointerleave', 'dblclick', 'wheel', 'click', 'change', 'keydown']) {
    bar.addEventListener(type, (ev) => { if (stale()) { ev.stopImmediatePropagation(); ev.preventDefault(); retire(); } }, { capture: true });
  }
  const cv = bar.querySelector('canvas');
  const byTime = () => $('dbgByTime').checked;
  let v0 = 0, v1 = 1; // the stretch [v0, v1] of the whole (0..1) in view
  const MARKS = 30000; // the most decisions drawn a mark each
  // band rows (stages, then phases), as many as they go deep: a walk alone has its phases only, exploring's own phases
  // in a painting lie inside the passes'
  const BANDS = Math.min(6, stages.reduce((d, s) => Math.max(d, s.depth + 1), 1));
  const PHASES = stages.reduce((d, s) => (s.phase ? Math.min(d, s.depth) : d), BANDS); // the first row with a phase
  const ROW = { attempts: BANDS, fits: BANDS + 1, work: BANDS + 2, fill: BANDS + 3, explore: BANDS + 4, hyps: BANDS + 5, loaded: BANDS + 6 };
  const ROWS = BANDS + 7;
  const where = (seq) => (byTime() ? timeOf(seq) / Math.max(tEnd, 1e-12) : seq / Math.max(count, 1));
  const whereAt = (t) => t / Math.max(tEnd, 1e-12); // a time (seconds from the start) on the whole
  // the decision number at a point of the whole (fractional; by time between the clock's readings)
  const seqAt = (u) => {
    if (!byTime()) return u * count;
    const t = u * tEnd + t0;
    if (!tSeq.length) return 0;
    if (t <= tAt[0]) return tSeq[0];
    let lo = 0, hi = tSeq.length - 1;
    if (t >= tAt[hi]) return tSeq[hi];
    while (hi - lo > 1) { const m = (lo + hi) >> 1; if (tAt[m] <= t) lo = m; else hi = m; }
    return tSeq[lo] + ((t - tAt[lo]) / Math.max(tAt[hi] - tAt[lo], 1e-15)) * (tSeq[hi] - tSeq[lo]);
  };
  // the rows' captions take a gutter on the left; the timeline the rest
  const GUTTER = () => 72 * devicePixelRatio;
  const toX = (u, w) => GUTTER() + ((u - v0) / (v1 - v0)) * (w - GUTTER());
  const xOf = (seq, w) => toX(where(seq), w);
  const uOfX = (x, w) => v0 + ((x - GUTTER()) / (w - GUTTER())) * (v1 - v0);
  // the first of `list` (by sequence number) at or past `seq`
  const firstIn = (list, seq) => { let lo = 0, hi = list.length; while (lo < hi) { const m = (lo + hi) >> 1; if (list[m].seq < seq) lo = m + 1; else hi = m; } return lo; };
  const firstAt = (seq) => (rec ? firstIn(rec.ev, seq) : 0);
  // a timed event's span on the whole: by time from its start to its end, by number a point
  const spanOf = (e) => (byTime() ? [whereAt(Math.max(0, timeOf(e.seq) - e.y)), where(e.seq)] : [where(e.seq), where(e.seq)]);
  const BAND = ['#5b8def', '#e8a33d', '#4bb57c', '#c45bd6', '#d65b5b', '#5bc4d6'];
  const WORK_COL = ['#6c8ebf', '#b07d3c', '#5d9c7a', '#9673a6', '#b85c5c', '#4f9aa8', '#8a8f3c']; // by what the work is
  const KIND_COL = ['#7f8c8d', '#2f6fdb', '#e67e22', '#8e44ad', '#16a085'];
  const MARK = {
    stage: ['#555', 'fill'], fill_begun: ['#000', 'fill'], region_added: ['#1a7f37', 'fill'], reached: ['#2f9a3c', 'fill'],
    not_reached: ['#b05a5a', 'fill'], given: ['#2f6fdb', 'fill'], released: ['#d65b5b', 'fill'], merged: ['#8e44ad', 'fill'], cloud: ['#8a4fd0', 'fill'],
    cloud_set: ['#8e5ed6', 'fill'], explore_begun: ['#ff7b00', 'explore'], explore_joined: ['#ff9f1c', 'explore'], explore_reached: ['#d99a00', 'explore'],
    explore_refused: ['#9a6a45', 'explore'], explore_verdict: ['#c0392b', 'explore'], explore_ended: ['#ff7b00', 'explore'],
    explore_level: ['#d99a00', 'explore'], explore_check: ['#c0392b', 'explore'],
    surfaced: ['#16a085', 'fill'], explore_checkpoint: ['#000', 'explore'], explore_bin: ['#5b9be6', 'explore'],
    explore_missed: ['#d65b5b', 'explore'], explore_tally: ['#9aa5b1', 'explore'], explore_admitted: ['#1a7f37', 'explore'],
    explore_scouted: ['#ffb84d', 'explore'], explore_deciding: ['#000', 'explore'],
  };
  // how many decisions each pixel column of the two decisions' rows holds, kept while the view stays as it is (the
  // pointer moving draws it again)
  let dense = null;
  function density(w, from, to) {
    const key = `${w} ${v0} ${v1} ${byTime()} ${rec.loaded} ${from} ${to}`;
    if (dense?.key === key) return dense;
    dense = { key, fill: new Uint32Array(w), explore: new Uint32Array(w) };
    for (let i = from; i < to; i++) {
      const e = rec.ev[i], m = MARK[info.codes[e.code]], x = m ? Math.floor(xOf(e.seq, w)) : -1;
      if (x >= GUTTER() && x < w) dense[m[1]][x]++;
    }
    return dense;
  }
  // the attempt a fit was made for (an exploring fit, a refit, a merge or a try): attempts are recorded as they end,
  // with the time they took; remembered by the fit's decision
  const judgedBy = new Map();
  const attemptOf = (e) => {
    if (!judgedBy.has(e.seq)) {
      // the innermost: the first to end after the fit whose time began before it (those round it end later)
      const t = timeOf(e.seq);
      let q = null;
      for (let i = firstIn(attempts, e.seq), k = 0; i < attempts.length && k < 64 && !q; i++, k++) {
        if (timeOf(attempts[i].seq) - attempts[i].y <= t + 1e-9) q = attempts[i];
      }
      judgedBy.set(e.seq, q);
    }
    return judgedBy.get(e.seq);
  };
  // the fits made inside each attempt (those it is the innermost attempt of), found once for all of them: an attempt's
  // time less theirs is its own (its checks, its choosing)
  let nestedMap = null;
  const nestedOf = (q) => {
    if (!nestedMap) { nestedMap = new Map(); for (const f of fits) { const a = attemptOf(f); if (a) { if (!nestedMap.has(a)) nestedMap.set(a, []); nestedMap.get(a).push(f); } } }
    return nestedMap.get(q) ?? [];
  };
  // an attempt's time in the fits inside it, by kind, and its own
  const nestedWords = (q) => {
    const inner = nestedOf(q);
    if (!inner.length || !q.y) return '';
    const byKind = new Map();
    for (const f of inner) byKind.set(f.sub, (byKind.get(f.sub) ?? 0) + f.y);
    const inFits = inner.reduce((t, f) => t + f.y, 0);
    const kinds = [...byKind].sort((a, b) => b[1] - a[1]).map(([k, t]) => `${ms(t)} the ${K[k]} fit${inner.filter((f) => f.sub === k).length > 1 ? 's' : ''}`).join(', ');
    return ` Of its ${ms(q.y)}: ${ms(inFits)} (${(100 * inFits / q.y).toFixed(0)}%) in the ${inner.length} fit${inner.length > 1 ? 's' : ''} inside it (${kinds}), ${ms(Math.max(0, q.y - inFits))} its own.`;
  };
  // a fit's verdict: accepted, and why (the fitter's answer, then the attempt's that used it)
  const fitVerdict = (e, s) => {
    if (e.c !== 1) return [false, s[e.b]];
    const q = attemptOf(e);
    if (!q) return [true, 'fitted (not judged)'];
    if (q.code === C.explore_fit) return q.sub >> 8 ? [true, `${strings[q.d]} (its farthest corner ${q.x.toFixed(2)} × tolerance)`] : [false, `${strings[q.d]} (its farthest corner ${q.x.toFixed(2)} × tolerance, ${q.c} facets facing off it)`];
    if (q.code === C.refit) return q.sub >> 8 ? [true, 'it holds every facet of the region'] : [false, `some facet off it (its worst corner ${q.x.toFixed(2)} × tolerance)`];
    return [q.sub === 1, `${strings[q.c]}: ${strings[q.d]}`];
  };
  // a fit in words: its kind, accepted or rejected, and why
  // an attempt's words on its bar: what it was and its reason (the index's strings: attempts are coarse events)
  const attemptWords = (e) => {
    if (e.code === C.tried) return `${strings[e.c]}: ${strings[e.d]}`;
    if (e.code === C.refit) return `refit ${K[e.sub & 0xff]}: ${strings[e.d]}`;
    if (e.code === C.explore_fit) return `${K[e.sub & 0xff]}: ${strings[e.d]}`;
    if (e.code === C.explore_level) return e.b ? `level ended: ${e.b} soft barriers, nearest ${e.x.toFixed(1)} tol past the curve` : 'level ended: no neighbour left';
    if (e.code === C.explore_check) return e.sub ? `the last result holds the ${e.b} joined: no fit` : `facet ${e.c} off the last result by ${e.x.toFixed(1)} tol: fit`;
    return info.codes[e.code].replace(/_/g, ' ');
  };
  const fitWords = (e, s) => {
    const [ok, why] = fitVerdict(e, s);
    return `${K[e.sub][0].toUpperCase()}${K[e.sub].slice(1)} ${ok ? '✓ accepted' : '✗ rejected'}: ${why}`;
  };
  const okOf = (e) => (e.code === C.tried ? e.sub === 1 : e.code === C.refit ? e.sub >> 8 === 1 : e.code === C.explore_fit ? e.sub >> 8 === 1 : e.code === C.explore_level ? true : e.code === C.explore_check ? e.sub === 1 : e.code === C.worked ? true : e.c === 1);
  // a band's label for `room` pixels: its full name, else (a stage) its number alone, else the name cut short with
  // an ellipsis; none when not even a letter and the ellipsis fit (the pointer still names it)
  function fitted(g, s, room) {
    const fits_ = (t) => g.measureText(t).width <= room;
    if (fits_(s.name)) return s.name;
    const number = s.phase ? null : s.name.split(' ')[0];
    const cut = (t) => {
      let lo = 1, hi = t.length - 1, best = null;
      while (lo <= hi) { const m = (lo + hi) >> 1, c = t.slice(0, m).trimEnd() + '…'; if (fits_(c)) { best = c; lo = m + 1; } else hi = m - 1; }
      return best;
    };
    if (number && fits_(number)) { const longer = cut(s.name); return longer && longer.length > number.length + 2 ? longer : number; }
    return cut(number ?? s.name);
  }
  let hover = null; // what the pointer is on: { e, from: 'rec' | 'index' } or null
  function drawTimeline() {
    const w = (cv.width = cv.clientWidth * devicePixelRatio), h = (cv.height = cv.clientHeight * devicePixelRatio);
    const g = cv.getContext('2d');
    g.clearRect(0, 0, w, h);
    const row = h / ROWS;
    // the text in the page's own colour (its theme's: dark on light, light on dark)
    const TEXT = getComputedStyle(document.documentElement).getPropertyValue('--text').trim() || '#222';
    g.font = `bold ${Math.round(Math.min(row * 0.68, 13 * devicePixelRatio))}px sans-serif`;
    // the stages and phases, a row a depth
    for (const s of stages) {
      if (s.depth >= BANDS) continue;
      const a = xOf(s.from, w), b = xOf(s.to, w);
      if (b < GUTTER() || a > w) continue;
      const x0 = Math.max(GUTTER(), a), x1 = Math.min(w + 2, Math.max(a + 1, b));
      g.fillStyle = s.phase ? '#9aa5b1' : BAND[s.depth % BAND.length];
      g.globalAlpha = 0.8;
      g.fillRect(x0, s.depth * row, x1 - x0, row * 0.92);
      g.globalAlpha = 1;
      const room = Math.min(x1, w) - x0 - 6, text = fitted(g, s, room);
      if (text) {
        // white, edged dark so it stands out on the pale bands too
        g.lineWidth = 3 * devicePixelRatio; g.lineJoin = 'round'; g.strokeStyle = 'rgba(0,0,0,0.55)';
        g.strokeText(text, x0 + 3, s.depth * row + row * 0.72);
        g.fillStyle = '#fff'; g.fillText(text, x0 + 3, s.depth * row + row * 0.72);
      }
    }
    // the attempts and the fits, a bar each (by time: as long as each took)
    // `nested`: bars inside others, recorded before those round them: drawn from the last, the inner over the outer,
    // and every one past the view's end looked at (a long one may begin inside it)
    const bars = (list, r, col, label, nested = false) => {
      const from = Math.max(0, firstIn(list, Math.floor(seqAt(v0))) - 1), to = nested ? list.length : Math.min(list.length, firstIn(list, Math.ceil(seqAt(v1)) + 1) + 1);
      for (let k = from; k < to; k++) {
        const e = list[nested ? to - 1 - (k - from) : k], [a, b] = spanOf(e);
        const x0 = toX(a, w), x1 = toX(b, w);
        if (x1 < 0 || x0 > w) continue;
        g.fillStyle = col(e);
        g.globalAlpha = okOf(e) ? 0.9 : 0.4;
        g.fillRect(x0, r * row + 1, Math.max(1, x1 - x0), row - 2);
        g.globalAlpha = 1;
        // an attempt: the fits inside it drawn over it in their kinds' colours, its own time left in its colour
        if (r === ROW.attempts && byTime()) {
          for (const f of nestedOf(e)) {
            const [fa, fb] = spanOf(f), fx0 = toX(fa, w), fx1 = toX(fb, w);
            if (fx1 - fx0 < 1) continue;
            g.fillStyle = KIND_COL[f.sub] ?? '#888';
            g.fillRect(fx0, r * row + 0.25 * row, fx1 - fx0, 0.5 * row);
          }
        }
        // its words, cut to the bar, where it is wide enough for some
        const room = Math.min(x1, w) - Math.max(x0, GUTTER()) - 6;
        if (label && room > 24 * devicePixelRatio) {
          let text = label(e);
          if (g.measureText(text).width > room) {
            let lo = 1, hi = text.length - 1, best = '';
            while (lo <= hi) { const m = (lo + hi) >> 1, c = text.slice(0, m).trimEnd() + '…'; if (g.measureText(c).width <= room) { best = c; lo = m + 1; } else hi = m - 1; }
            text = best;
          }
          if (text) {
            const tx = Math.max(x0, GUTTER()) + 3, ty = r * row + row * 0.72;
            g.lineWidth = 3 * devicePixelRatio; g.lineJoin = 'round'; g.strokeStyle = 'rgba(0,0,0,0.55)';
            g.strokeText(text, tx, ty);
            g.fillStyle = '#fff'; g.fillText(text, tx, ty);
          }
        }
      }
      g.globalAlpha = 1;
    };
    bars(attempts, ROW.attempts, (e) => (okOf(e) ? '#2e9e4f' : '#d64545'), attemptWords);
    bars(fits, ROW.fits, (e) => KIND_COL[e.sub] ?? '#888', (e) => fitWords(e, strings));
    bars(works, ROW.work, (e) => WORK_COL[e.c % WORK_COL.length], (e) => strings[e.c], true);
    // the hypotheses' changes, refits drawn last (on top) and wider
    {
      const tall = row - 2, x0 = GUTTER();
      for (const pass of [0, 1]) {
        for (let i = firstIn(hypChanges, Math.floor(seqAt(v0))); i < hypChanges.length; i++) {
          const e = hypChanges[i], x = xOf(e.seq, w);
          if (x > w) break;
          const change = e.sub >> 8, refit = change === 2 || change === 3;
          if (x < x0 || refit !== !!pass) continue;
          g.fillStyle = CHANGE_COL[change] ?? '#888';
          const wide = (refit ? 3 : 1) * devicePixelRatio;
          g.fillRect(Math.floor(x - wide / 2), ROW.hyps * row + 1, wide, tall);
        }
      }
    }
    // the decisions: a mark each when few enough are in view, else the explorations' ticks and a word
    const from = firstAt(Math.floor(seqAt(v0))), to = firstAt(Math.ceil(seqAt(v1)) + 1);
    if (rec && to - from <= MARKS) {
      for (let i = from; i < to; i++) {
        const e = rec.ev[i], m = MARK[info.codes[e.code]];
        if (!m) continue;
        g.fillStyle = m[0];
        g.fillRect(Math.floor(xOf(e.seq, w)), ROW[m[1]] * row + 1, Math.max(1, Math.min(6 * devicePixelRatio, w / Math.max(1, to - from) - 1)), row - 2);
      }
    } else {
      // past the loaded ones: the explorations begun, all the index tells of them
      g.fillStyle = '#888';
      for (const q of explores) { const x = xOf(q, w); if (x >= 0 && x <= w && !(rec && q < rec.loaded)) g.fillRect(x, ROW.explore * row, 1, row * 0.8); }
      if (rec) {
        const many = density(w, from, to);
        for (const [name, col] of [['fill', '#2f6fdb'], ['explore', '#ff7b00']]) {
          const most = Math.log1p(many[name].reduce((a, b) => Math.max(a, b), 0)) || 1;
          g.fillStyle = col;
          many[name].forEach((c, x) => { if (c) { g.globalAlpha = 0.25 + 0.75 * Math.log1p(c) / most; g.fillRect(x, ROW[name] * row + 1, 1, row - 2); } });
          g.globalAlpha = 1;
        }
      }
    }
    if (rec) { g.fillStyle = '#5b9be6'; const x = xOf(Math.max(0, rec.loaded - 1), w); g.fillRect(GUTTER(), ROW.loaded * row + 2, Math.max(0, Math.min(w, x) - GUTTER()), row - 4); }
    g.clearRect(0, BANDS * row, GUTTER(), (ROWS - BANDS) * row);
    g.fillStyle = TEXT;
    if (PHASES > 0) g.fillText('steps', 4, row * 0.72);
    if (PHASES < BANDS) g.fillText('phases', 4, PHASES * row + row * 0.72);
    for (const [r, caption] of [[ROW.attempts, 'attempts'], [ROW.fits, 'fits'], [ROW.work, 'work'], [ROW.fill, 'the fill'], [ROW.explore, 'exploring'], [ROW.hyps, 'hypotheses'], [ROW.loaded, 'loaded']]) {
      g.fillStyle = TEXT;
      g.fillText(caption, 4, r * row + row * 0.72);
    }
    // what the pointer is on, and the decision selected (where the playing is)
    if (hover?.e) {
      const [a, b] = hover.e.y && timed.has(hover.e.code) ? spanOf(hover.e) : [where(hover.e.seq), where(hover.e.seq)];
      g.strokeStyle = '#00a0d0'; g.lineWidth = 2 * devicePixelRatio;
      g.strokeRect(toX(a, w) - 3, BANDS * row, Math.max(6, toX(b, w) - toX(a, w) + 6), (ROWS - BANDS - 1) * row);
    } else if (hover?.gap) {
      g.fillStyle = 'rgba(0,160,208,0.15)';
      g.fillRect(toX(hover.gap[0], w), BANDS * row, Math.max(1, toX(hover.gap[1], w) - toX(hover.gap[0], w)), (ROWS - BANDS - 1) * row);
    }
    const e = rec && cur();
    if (e) { const x = xOf(e.seq, w); g.fillStyle = '#ff00d4'; g.fillRect(x - devicePixelRatio, 0, 2 * devicePixelRatio, h); }
    const span = seqAt(v1) - seqAt(v0);
    const many = rec && to - from > MARKS ? ' (by how many: zoom in for each)' : '';
    $('dbgSpan').textContent = v1 - v0 < 1 || many ? `×${(1 / (v1 - v0)).toFixed(v1 - v0 > 0.1 ? 1 : 0)} · ${Math.round(span).toLocaleString()} decisions${byTime() ? `, ${ms((v1 - v0) * tEnd)}` : ''}${many}` : '';
  }
  // what is at pixel (x, y): a bar of the attempts' or the fits' row, a decision's mark, else the stretch with nothing
  // recorded round it
  function at_(x, y, w, h) {
    if (x < GUTTER()) return null;
    const r = Math.floor((y / h) * ROWS), u = uOfX(x, w), tol = (v1 - v0) * (4 * devicePixelRatio / w);
    const onBar = (list) => {
      const i = firstIn(list, Math.floor(seqAt(u)));
      for (const k of [i - 1, i, i + 1, i + 2]) { const e = list[k]; if (!e) continue; const [a, b] = spanOf(e); if (u >= a - tol && u <= b + tol) return e; }
      return null;
    };
    // a band: its stage or phase
    if (r < BANDS) {
      const seq = seqAt(u), band = stages.find((q) => q.depth === r && q.from <= seq && seq <= q.to);
      if (band) return { band };
    }
    if (r === ROW.attempts) { const e = onBar(attempts); if (e) return { e, from: 'index' }; }
    if (r === ROW.fits) { const e = onBar(fits); if (e) return { e, from: 'index' }; }
    // the innermost work there: the first to end past the pointer that began before it
    if (r === ROW.work) {
      for (let i = Math.max(0, firstIn(works, Math.floor(seqAt(u))) - 1); i < works.length; i++) {
        const [a, b] = spanOf(works[i]);
        if (u >= a - tol && u <= b + tol) return { e: works[i], from: 'index' };
      }
    }
    // a hypothesis's change: the nearest within a few pixels, a refit before any other there
    if (r === ROW.hyps) {
      const i = firstIn(hypChanges, Math.floor(seqAt(u)));
      let best = null, bd = 6 * devicePixelRatio;
      for (let k = Math.max(0, i - 40); k < Math.min(hypChanges.length, i + 40); k++) {
        const e = hypChanges[k], change = e.sub >> 8, d = Math.abs(xOf(e.seq, w) - x) - (change === 2 || change === 3 ? 2 * devicePixelRatio : 0);
        if (d < bd) { bd = d; best = e; }
      }
      if (best) return { e: best, from: 'index' };
    }
    // a mark: on the decisions' rows only, the row's own kinds
    if (rec && (r === ROW.fill || r === ROW.explore)) {
      const mine = (e) => MARK[info.codes[e.code]] && ROW[MARK[info.codes[e.code]][1]] === r;
      const from = firstAt(Math.floor(seqAt(v0))), to = firstAt(Math.ceil(seqAt(v1)) + 1);
      if (to - from <= MARKS) {
        const i = firstAt(seqAt(u));
        let best = null, bd = 6 * devicePixelRatio;
        for (let k = Math.max(from, i - 40); k < Math.min(to, i + 40); k++) { if (!mine(rec.ev[k])) continue; const d = Math.abs(xOf(rec.ev[k].seq, w) - x); if (d < bd) { bd = d; best = rec.ev[k]; } }
        if (best) return { e: best, from: 'rec' };
      }
    }
    // nothing there: the stretch between the decisions round it (loaded: every decision; past them: the index's)
    const seq = seqAt(u);
    const list = rec && seq < rec.loaded ? rec.ev : coarse;
    const k = firstIn(list, seq);
    const before = list[k - 1], after = list[k];
    if (!before || !after) return null;
    const ta = timeOf(before.seq), tb = timeOf(after.seq);
    return { gap: byTime() ? [whereAt(ta), whereAt(tb)] : [where(before.seq), where(after.seq)], before, after, list, dt: tb - ta };
  }
  const xyAt = (ev) => { const r = cv.getBoundingClientRect(); return [((ev.clientX - r.left) / r.width) * cv.width, ((ev.clientY - r.top) / r.height) * cv.height]; };
  function zoom(factor, u) {
    const span = Math.min(1, Math.max((v1 - v0) * factor, 8 / Math.max(count, 8), 1e-7));
    let a = u - (u - v0) * (span / (v1 - v0));
    a = Math.min(Math.max(0, a), 1 - span);
    v0 = a; v1 = a + span;
    drawTimeline();
  }
  const selectedU = () => (rec && cur() ? where(cur().seq) : (v0 + v1) / 2);
  const kindOf = (e) => info.codes[e.code].replace(/_/g, ' ');
  function describe(hit, x, w) {
    if (!hit) return '';
    if (hit.band) {
      const b = hit.band, dt = timeOf(b.to) - timeOf(b.from);
      const inside = (list) => firstIn(list, b.to) - firstIn(list, b.from);
      return `${b.phase ? 'phase' : 'step'} ${b.name}: ${ms(dt)} (${(100 * dt / Math.max(tEnd, 1e-12)).toFixed(1)}% of the painting), decisions ${b.from.toLocaleString()}–${b.to.toLocaleString()}; ${inside(attempts)} attempts, ${inside(fits)} fits taking ${ms(fits.slice(firstIn(fits, b.from), firstIn(fits, b.to)).reduce((t, e) => t + e.y, 0))}`;
    }
    if (hit.e) {
      const s = hit.from === 'index' ? strings : rec.strings;
      const nested = [C.tried, C.refit, C.explore_fit].includes(hit.e.code) ? nestedWords(hit.e) : '';
      return `${hit.e.seq.toLocaleString()} · ${timeOf(hit.e.seq).toFixed(6)} s · ${say(hit.e, s)}${nested}`;
    }
    const seq = Math.round(seqAt(uOfX(x, w)));
    const inside = stages.filter((q) => q.from <= seq && seq <= q.to).sort((a, b) => a.depth - b.depth).map((q) => q.name).join(' › ');
    const bars = [...attempts, ...fits, ...works].filter((e) => { const [a, b] = spanOf(e); const u = uOfX(x, w); return u >= a && u <= b; });
    // the longest (the outermost) first: what the time goes on there
    const named = (e) => (e.code === C.tried || e.code === C.worked ? strings[e.c] : e.code === C.fitted ? `${K[e.sub]} fit` : e.code === C.explore_fit || e.code === C.refit ? `${kindOf(e)} (${K[e.sub & 0xff]})` : kindOf(e));
    const busy = bars.sort((p, q) => q.y - p.y).map((e) => `${named(e)} (${ms(e.y)})`).join(' › ');
    const known = hit.list === coarse && rec && seq >= rec.loaded ? ' (decisions past the loaded ones not shown: click to load them)' : '';
    return `${busy ? `inside ${busy}: no decision` : 'nothing recorded'} for ${ms(hit.dt)}, between ${hit.before.seq.toLocaleString()} (${kindOf(hit.before)}) and ${hit.after.seq.toLocaleString()} (${kindOf(hit.after)}) · in ${inside || 'no stage'}${known}`;
  }
  // selects decision `seq` (its state just after it), recording further first when it is past the loaded ones
  async function selectSeq(seq) {
    pause();
    if (seq >= rec.loaded && rec.loaded < count) { if (!(await load(Math.min(count, seq + CHUNK)))) return; at = 0; st = fresh(); }
    goTo(firstAt(seq) + 1);
  }
  cv.addEventListener('wheel', (ev) => { ev.preventDefault(); zoom(Math.exp(ev.deltaY * (ev.deltaMode ? 0.05 : 0.0015)), uOfX(xyAt(ev)[0], cv.width)); }, { passive: false });
  let drag = null;
  // the playhead (the decision selected's line) under x: within a few pixels
  const onPlayhead = (x) => { const e = rec && cur(); return !!e && Math.abs(x - xOf(e.seq, cv.width)) <= 5 * devicePixelRatio; };
  // dragging the playhead: the decision under the pointer selected as it moves (the latest only, one at a time)
  let scrubTo = null, scrubbing = false;
  async function scrub(seq) {
    scrubTo = seq;
    if (scrubbing) return;
    scrubbing = true;
    while (scrubTo !== null) { const q = scrubTo; scrubTo = null; await selectSeq(q); }
    scrubbing = false;
  }
  const seqOfX = (x) => Math.max(0, Math.min(count - 1, Math.round(seqAt(uOfX(x, cv.width)))));
  cv.addEventListener('pointerdown', (ev) => {
    const [x] = xyAt(ev);
    drag = { x: ev.clientX, v0, v1, moved: false, playhead: onPlayhead(x) };
    cv.setPointerCapture(ev.pointerId);
  });
  cv.addEventListener('pointermove', (ev) => {
    const [x, y] = xyAt(ev);
    cv.style.cursor = drag?.playhead || (!drag && onPlayhead(x)) ? 'ew-resize' : '';
    if (drag?.playhead) {
      if (Math.abs(ev.clientX - drag.x) > 1) drag.moved = true;
      if (drag.moved) scrub(seqOfX(x));
      return;
    }
    if (drag) {
      const dx = ((ev.clientX - drag.x) / cv.getBoundingClientRect().width) * (drag.v1 - drag.v0);
      if (Math.abs(ev.clientX - drag.x) > 3) drag.moved = true;
      if (drag.moved) { const s = drag.v1 - drag.v0; v0 = Math.min(Math.max(0, drag.v0 - dx), 1 - s); v1 = v0 + s; }
    }
    hover = at_(x, y, cv.width, cv.height);
    $('dbgHover').textContent = describe(hover, x, cv.width);
    $('dbgHover').title = $('dbgHover').textContent;
    drawTimeline();
  });
  cv.addEventListener('pointerleave', () => { hover = null; drawTimeline(); });
  cv.addEventListener('pointerup', async (ev) => {
    const d = drag; drag = null;
    const [x, y] = xyAt(ev);
    if (d?.playhead) { if (d.moved) scrub(seqOfX(x)); return; }
    if (!d || d.moved) return;
    const hit = at_(x, y, cv.width, cv.height);
    // a mark or a bar: that decision; a stretch with nothing: the decision before it; elsewhere (a band): the decision
    // there. Selecting never zooms (the wheel, + − and "all" do)
    if (hit?.e) { await selectSeq(hit.e.seq); return; }
    if (hit?.gap) { await selectSeq(hit.before.seq); return; }
    await selectSeq(seqOfX(x));
  });
  // a decision or a bar double clicked: selected, and the view turned onto the facets it is about
  cv.addEventListener('dblclick', async (ev) => {
    const [x, y] = xyAt(ev);
    const hit = at_(x, y, cv.width, cv.height);
    if (!hit?.e) return;
    await selectSeq(hit.e.seq);
    // a fit: the attempt round it (its regions), else the region explored
    let e = cur();
    if (e && e.code === C.fitted) e = attempts.find((q) => { const [a, b] = spanOf(q); const u = where(e.seq); return q.seq >= e.seq && a <= u && u <= b; }) ?? e;
    lookAt(featureOf(e));
  });

  // ── the view onto a feature ───────────────────────────────────────────────────
  const regionFacets = (r) => { const out = []; for (let f = 0; f < n; f++) if (st.owner[f] === r) out.push(f); return out; };
  // the facets decision `e` is about, in the state just after it
  function featureOf(e) {
    if (!e) return [];
    const explored = () => (st.explore ? [...st.explore.facets] : []);
    switch (e.code) {
      case C.reached: case C.not_reached: case C.explore_reached: case C.explore_refused: return [e.b, e.c].filter((f) => f < n);
      case C.given: case C.released: case C.cloud: case C.explore_missed: return [e.b];
      case C.region_added: return list(e.b, e.c);
      case C.refit: case C.cloud_set: return regionFacets(e.a);
      case C.merged: return regionFacets(e.b);
      case C.tried: return [...regionFacets(e.a), ...(e.b !== NONE ? regionFacets(e.b) : [])];
      case C.surfaced: return e.a === NONE ? [] : regionFacets(e.a);
      case C.explore_begun: case C.explore_ended: { const f = explored(); return f.length ? f : [e.b]; }
      case C.explore_joined: case C.explore_fit: case C.explore_verdict: case C.explore_level: case C.explore_check: case C.fitted: return explored();
      default: return [];
    }
  }
  // the camera turned onto `facets`: looking at their middle along their area-weighted normal (from where it looks
  // now when they face every way: a closed region), as near as fits them in view; moved there over a moment
  let flight = null;
  function lookAt(facets) {
    if (!facets.length) return;
    const box = new THREE.Box3(), a = new THREE.Vector3(), b = new THREE.Vector3(), c = new THREE.Vector3(), nsum = new THREE.Vector3();
    for (const f of facets) {
      a.fromBufferAttribute(pos, 3 * f); b.fromBufferAttribute(pos, 3 * f + 1); c.fromBufferAttribute(pos, 3 * f + 2);
      box.expandByPoint(a); box.expandByPoint(b); box.expandByPoint(c);
      nsum.add(b.clone().sub(a).cross(c.clone().sub(a))); // twice the area, along the normal
    }
    let area2 = 0;
    for (const f of facets) { a.fromBufferAttribute(pos, 3 * f); b.fromBufferAttribute(pos, 3 * f + 1); c.fromBufferAttribute(pos, 3 * f + 2); area2 += b.clone().sub(a).cross(c.clone().sub(a)).length(); }
    const mid = box.getCenter(new THREE.Vector3());
    const r = Math.max(box.getSize(new THREE.Vector3()).length() / 2, 1e-9);
    const now = camera.position.clone().sub(controls.target).normalize();
    // facing one way: along it; facing every way (a closed region, a cylinder all round): as the camera looks now
    const dir = nsum.length() > 0.3 * area2 ? nsum.normalize() : now;
    // straight along the up axis the orbit is at its pole: tilted a little towards where the camera looks from now
    if (Math.abs(dir.dot(camera.up)) > 0.98) {
      const side = now.clone().projectOnPlane(camera.up);
      if (side.lengthSq() > 1e-12) dir.addScaledVector(side.normalize(), 0.25).normalize();
    }
    const dist = (1.6 * r) / Math.sin(THREE.MathUtils.degToRad(camera.fov / 2));
    const from = { pos: camera.position.clone(), target: controls.target.clone() };
    const to = { pos: mid.clone().addScaledVector(dir, dist), target: mid };
    camera.near = Math.min(camera.near, dist / 50);
    camera.updateProjectionMatrix();
    if (flight) cancelAnimationFrame(flight);
    const t0 = performance.now(), T = 450;
    const step = (t) => {
      const k = Math.min(1, (t - t0) / T), e = k * k * (3 - 2 * k);
      camera.position.lerpVectors(from.pos, to.pos, e);
      controls.target.lerpVectors(from.target, to.target, e);
      controls.update();
      flight = k < 1 ? requestAnimationFrame(step) : null;
    };
    flight = requestAnimationFrame(step);
  }
  cv.addEventListener('keydown', (ev) => {
    const k = { ArrowLeft: () => { pause(); goTo(at - 1); }, ArrowRight: () => { pause(); forward(1); }, '+': () => zoom(0.5, selectedU()), '=': () => zoom(0.5, selectedU()), '-': () => zoom(2, selectedU()), 0: () => { v0 = 0; v1 = 1; drawTimeline(); } }[ev.key];
    if (k) { ev.preventDefault(); k(); }
  });
  $('dbgZoomIn').onclick = () => zoom(0.25, selectedU());
  $('dbgZoomOut').onclick = () => zoom(4, selectedU());
  $('dbgZoomAll').onclick = () => { v0 = 0; v1 = 1; drawTimeline(); };
  $('dbgCopy').onclick = () => copyAll();
  // every decision, one line each: its number, time, kind and words, as the panel tells it when it is the one selected
  // (the words read the state then: played again from the start in a state of its own, the one shown kept)
  async function copyAll() {
    pause();
    if (rec.loaded < count && !rec.truncated) {
      const here = at;
      if (!(await load(count))) return;
      st = fresh(); at = 0; goTo(here);
    }
    labStatus(`Debugger: writing ${rec.ev.length.toLocaleString()} decisions…`, 'busy');
    await new Promise((r) => setTimeout(r));
    const kept = st, lines = [`${S.file?.name ?? 'part'}: ${rec.ev.length.toLocaleString()} decisions of ${count.toLocaleString()}${rec.truncated ? ' (cut short: too many)' : ''}`];
    st = fresh();
    try {
      for (const e of rec.ev) {
        apply(e);
        lines.push(`${e.seq}\t${timeOf(e.seq).toFixed(6)} s\t${kindOf(e)}\t${say(e)}`);
      }
    } finally { st = kept; }
    const text = lines.join('\n');
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      // no clipboard API (a page not served securely): the old way, through a text area selected
      const t = Object.assign(document.createElement('textarea'), { value: text });
      document.body.appendChild(t); t.select();
      const ok = document.execCommand('copy');
      t.remove();
      if (!ok) { labStatus('Debugger: the clipboard refused the copy.', 'error'); return; }
    }
    labStatus(`Debugger: ${(lines.length - 1).toLocaleString()} decisions copied (${(text.length / 1e6).toFixed(1)} MB of text).`);
  }
  $('dbgByTime').onchange = () => { v0 = 0; v1 = 1; drawTimeline(); };

  // ── the NG window: the walk's hypotheses at the decision selected ───────
  // one picked: its statistics, its bin drawn whole in its colour, the other bins and the mesh faded; none: every
  // open bin half shown. Opened by itself when the recording has hypotheses, or by the panel's button
  const sp = (() => {
    const has = () => rec?.ev.some((e) => e.code === C.explore_hypothesis);
    const win = document.createElement('div');
    win.className = 'sp-win';
    win.hidden = true;
    win.innerHTML = `<div class="sp-head"><b>NG walk</b><span id="spWhere" class="small"></span><label class="small"><input type="checkbox" id="spEnded"> ended</label><button id="spClose" title="Close">×</button></div><details id="spScout" class="sp-scout small" open><summary></summary><div></div></details><div id="spList" class="sp-list"></div><details id="spWhy" class="sp-scout small" open><summary></summary><div></div></details><div id="spStats" class="sp-stats small"></div>`;
    ctx.stage.appendChild(win);
    const group = new THREE.Group();
    labRoot.add(group);
    let picked = null, shownAt = -1; // picked: a hypothesis's number, or SCOUT
    const SCOUT = 'scout';
    const colorOf = (id) => planeColor(id * 3 + 1);
    // dragged by its head
    const head = win.querySelector('.sp-head');
    head.addEventListener('pointerdown', (ev) => {
      if (ev.target.closest('button, input, label')) return;
      const r = win.getBoundingClientRect(), box = ctx.stage.getBoundingClientRect(), dx = ev.clientX - r.left, dy = ev.clientY - r.top;
      const move = (m) => { win.style.left = `${Math.max(0, m.clientX - box.left - dx)}px`; win.style.top = `${Math.max(0, m.clientY - box.top - dy)}px`; };
      const up = () => { removeEventListener('pointermove', move); removeEventListener('pointerup', up); };
      addEventListener('pointermove', move); addEventListener('pointerup', up);
    });
    const clearGroup = () => { group.traverse((o) => { o.geometry?.dispose(); o.material?.dispose(); }); group.clear(); };
    const fade = (on) => { mesh.material.transparent = on; mesh.material.opacity = on ? 0.22 : 1; mesh.material.depthWrite = !on; mesh.material.needsUpdate = true; };
    function binMesh(facets, col, opacity) {
      const P = new Float32Array(facets.length * 9);
      facets.forEach((f, i) => { for (let k = 0; k < 3; k++) { P[9 * i + 3 * k] = pos.getX(3 * f + k); P[9 * i + 3 * k + 1] = pos.getY(3 * f + k); P[9 * i + 3 * k + 2] = pos.getZ(3 * f + k); } });
      const g = new THREE.BufferGeometry();
      g.setAttribute('position', new THREE.BufferAttribute(P, 3));
      g.computeVertexNormals();
      const m = new THREE.MeshStandardMaterial({ color: col, flatShading: true, side: THREE.DoubleSide, roughness: 0.6, transparent: opacity < 1, opacity, depthWrite: opacity >= 1, polygonOffset: true, polygonOffsetFactor: opacity >= 1 ? -2 : -1, polygonOffsetUnits: -4 });
      const o = new THREE.Mesh(g, m);
      o.raycast = () => {};
      o.renderOrder = opacity >= 1 ? 1 : 2;
      return o;
    }
    // its state (live, starved, ended; born before its first snapshot) and, apart from it, whether it is proven
    const stateOf = (h) => (!h.snap ? 'born' : h.snap.ended ? 'ended' : h.snap.starved ? 'finished' : 'live');
    const provenOf = (h) => !!h.snap?.proven;
    const fmtN = (x) => (Math.abs(x) >= 1e4 || (Math.abs(x) < 1e-3 && x !== 0) ? x.toExponential(3) : +x.toFixed(4));
    function surfaceWords(s) {
      const v = (a, b) => `(${[...s.p.slice(a, b)].map(fmtN).join(', ')})`;
      switch (s.kind) {
        case 'plane': return `origin ${v(0, 3)}, normal ${v(3, 6)}`;
        case 'sphere': return `centre ${v(0, 3)}, radius ${fmtN(s.p[3])}`;
        case 'cylinder': return `axis ${v(0, 3)} through ${v(3, 6)}, radius ${fmtN(s.p[6])}`;
        case 'cone': return `axis ${v(0, 3)}, apex ${v(3, 6)}, half angle ${fmtN((s.p[6] * 180) / Math.PI)}°`;
        case 'torus': return `axis ${v(0, 3)}, centre ${v(3, 6)}, radii ${fmtN(s.p[6])} and ${fmtN(s.p[7])}`;
        default: return '';
      }
    }
    const mm = (x) => (x === 0 ? '0' : x.toExponential(2));
    // an area (model units squared): four digits, with a power of ten where they would not fit
    const mm2 = (x) => (x === 0 ? '0' : x >= 1e5 || x < 1e-2 ? x.toExponential(2) : x >= 1e3 ? x.toFixed(0) : x.toPrecision(4));
    function stats(h) {
      const sn = h.snap, region = st.explore?.facets.size ?? 0;
      if (!sn) return `<b>Hypothesis ${h.id}</b>: no snapshot yet (a recording without bins).`;
      const mine = new Set(sn.facets), shared = [];
      for (const o of st.hyps.values()) {
        if (o.id === h.id || !o.snap || o.snap.ended) continue;
        let k = 0;
        for (const f of o.snap.facets) if (mine.has(f)) k++;
        if (k) shared.push(`${swatchOf(colorOf(o.id))}#${o.id}: ${k}`);
      }
      const hist = h.changes.map((c) => {
        const i = rec.ev.findIndex((x) => x.seq === c.seq);
        return `<a href="#" data-i="${i}">${c.seq.toLocaleString()}</a> ${CHANGES[c.change] ?? c.change}${c.other !== NONE ? ` ${c.change === 13 ? 'from' : c.change === 15 ? 'against' : 'by'} #${c.other}` : ''}${c.change === 15 ? ' (its area grew by a smaller factor than its deviation)' : ''} · bin ${c.bin} of ${c.size}`;
      }).join('<br>');
      return `<b>${swatchOf(colorOf(h.id))}Hypothesis ${h.id}</b>, a ${h.kind}: ${stateOf(h)}, ${provenOf(h) ? 'proven' : 'not proven'}<br>
        bin ${sn.facets.length} facets${region ? ` (${((100 * sn.facets.length) / region).toFixed(1)}% of the region's ${region})` : ''}<br>
        born at decision ${h.born.toLocaleString()} on ${sn.bornWith} facets; last fitted at ${sn.fittedAt}; ${sn.facets.length - sn.fittedAt} facets gained since (fitted again each time its bin doubles)<br>
        <b>${LEVELS[sn.level]}</b>${['', ': its facets leave its shape open', '', ''][sn.level]}; ${seenOf(h)} (measured as its bin grows); its fit's deviation ${mm(sn.fitDev)}, a facet joining it held to ${mm(sn.limit)}<br>
        misses ${sn.misses} (facets beside its bin its surface does not hold), joined by following ${sn.followed}<br>
        ${h.admitted ? `the last facet into its bin: <a href="#" data-i="${rec.ev.findIndex((x) => x.seq === h.admitted.seq)}">facet ${h.admitted.facet}</a> (click: why it joined)` : 'no facet joined its bin by the walk yet'}<br>
        ${missedWords(h)}<br>
        ${surfaceWords(sn.s)}<br>
        shares facets with ${shared.length ? shared.join(', ') : 'no other open bin'}<br>
        <div class="sp-hist"><b>Its changes</b> (click to go there)<br>${hist}</div>`;
    }
    // the scouting (the walk with no surface to follow): its counts, and what it knows of each kind
    function scoutShown() {
      const box = $('spScout'), c = st.scout, s = c?.now;
      box.hidden = !s;
      if (!s) return;
      const link = (seq, words) => `<a href="#" data-i="${rec.ev.findIndex((x) => x.seq === seq)}">${words}</a>`;
      const l = c.last, shut = ["another region's", 'degenerate', 'too sharp a bend'].map((w, i) => (c.shut[i] ? `${c.shut[i]} ${w}` : '')).filter(Boolean);
      const rows = s.kinds.map((k) => {
        // each pass's last fit (its births are tried on fewer facets until one holds), the pass's others in its title
        const passes = new Map();
        for (const t of c.tries[k.kind] ?? []) passes.set(t.size, [...(passes.get(t.size) ?? []), t]);
        const said = (t) => `${t.why.replace(/^(misfit|too few to tell): /, '')}${!t.held && t.far > 0 ? ` (${t.far < 1e4 ? t.far.toFixed(1) : t.far.toExponential(1)} × tol)` : ''}`;
        const fits = [...passes].map(([size, of]) => { const t = of[of.length - 1]; return `<span title="${of.map((x) => `on ${x.on}: ${said(x)}`).join('\n')}">${link(t.seq, `${size}`)} ${t.held ? '✓' : '✗'} on ${t.on}: ${said(t)}</span>`; });
        const state = k.pending ? (k.by === null ? 'unsettled' : `unsettled (#${k.by} unsure)`) : k.by !== null ? `settled: #${k.by}` : 'ruled out';
        return `<span>${k.kind}</span><span>${state}</span><span>${k.at || '–'}</span><span>${k.misfits} of ${s.tries}</span><span>${fits.length ? fits.join('<br>') : k.at ? 'none: the facets show too little of it' : '–'}</span>`;
      }).join('');
      box.querySelector('summary').innerHTML = `<b>Scouting</b> (unguided) · ${s.size} of at most ${s.most} facets · ${scoutingWords(s)}`;
      box.querySelector('div').innerHTML = `neighbours waiting ${s.waiting}, the cheapest next: nearest the seed, one unlike the facet beside it counted as farther<br>
        farthest from the seed ${mm(s.reach)}; steps refused: ${shut.length ? shut.join(', ') : 'none'}<br>
        ${l ? `last facet: ${link(l.seq, `facet ${l.facet}`)} beside ${l.from}, likeness ${l.alike.toFixed(3)}, cost ${mm(l.cost)}` : 'only the seed yet'}
        <div class="sp-kinds" title="Tried at: the facets scouted when a birth of the kind was last tried; misfits: how many times no surface of the kind held them, ruled out at the last (or when a better surface took its facets). Fits: the last of each pass, on how many facets and how far the farthest corner lay; the others of the pass on hovering"><span>kind</span><span>state</span><span>tried at</span><span>misfits</span><span>fits for a birth, by pass</span>${rows}</div>`;
    }
    // the scouting's row, above the hypotheses': picked as they are
    // hypothesis `h`'s bin: its facets, (old+new) once new ones joined since it was last refitted, finished or forked
    function binOf(h) {
      const n = h.snap?.facets.length ?? h.changes[h.changes.length - 1]?.bin ?? 0, fresh = h.snap?.fresh ?? 0;
      return fresh ? `(${n - fresh}+${fresh})` : `${n}`;
    }
    function scoutRow() {
      const s = st.scout?.now;
      if (!s) return '';
      const on = scoutingOn(s);
      return `<div class="sp-row${picked === SCOUT ? ' on' : ''}" data-id="${SCOUT}" title="The region scouted (no surface to follow): click to see it alone">${swatchOf(COL.explore)}<span>scouting</span><span class="sp-state">${on ? 'live' : 'done'}</span><span></span><span>${s.size}</span><span>${mm2(s.area)}</span><span>–</span><span>–</span><span>–</span><span>–</span><span>–</span><span>–</span><span>–</span><span>–</span><span>–</span><span></span></div>`;
    }
    function scoutStats(c) {
      const grown = c.region.map((g, i) => `<a href="#" data-i="${firstAt(g.seq)}" title="${i ? `joined ${i + 1}.` : 'the seed'}">${g.facet}</a>`).join(' ');
      return `<b>${swatchOf(COL.explore)}Scouting</b>: ${c.region.length} facets, drawn whole; step through the decisions to see them join<div class="sp-hist"><b>Its facets in the order they joined</b> (the seed first; click to go there)<br>${grown}</div>`;
    }
    // the choices among the hypotheses so far, step by step, the last one's end in view
    function whyShown() {
      const box = $('spWhy'), all = st.decided;
      box.hidden = !all.length;
      if (!all.length) return;
      const now = rec.ev[at - 1]?.seq;
      box.querySelector('summary').innerHTML = `<b>How the winner is chosen</b>, step by step (click one to go there)`;
      box.querySelector('div').innerHTML = all.map((c) => `<b>${c.name}</b><ol>${c.steps.map((s) => `<li${s.seq === now ? ' class="on"' : ''}><a href="#" data-i="${firstAt(s.seq)}">${s.words}</a></li>`).join('')}</ol>`).join('');
      box.scrollTop = box.scrollHeight;
    }
    // the facets tested against it and left out of its bin, by why, the farthest of each; the last one a link
    function missedWords(h) {
      const m = h.missed;
      if (!m) return 'no facet left out of its bin yet';
      const what = ['corner off', 'edge off', 'facing off', 'bent off', 'facing the other side'], unit = ['× tol', '× allowed', '°', '°', ''];
      const parts = m.n.map((k, i) => (k ? `${what[i]} ${k} (farthest ${m.far[i].toFixed(2)} ${unit[i]})` : '')).filter(Boolean);
      const l = m.last, i = rec.ev.findIndex((x) => x.seq === l.seq);
      return `left out of its bin: ${parts.join(', ')}; the last, <a href="#" data-i="${i}">facet ${l.facet}</a>: ${missWords(l.sub, l.x, l.most)}`;
    }
    const swatchOf = (c) => `<span class="sw" style="background:#${c.getHexString(THREE.SRGBColorSpace)}"></span>`;
    function refresh(force = false) {
      if (win.hidden) return;
      if (!force && shownAt === at) return;
      shownAt = at;
      const all = [...st.hyps.values()].sort((a, b) => a.id - b.id);
      const showEnded = $('spEnded').checked;
      const list = all.filter((h) => showEnded || stateOf(h) !== 'ended' || h.id === picked);
      const open = all.filter((h) => stateOf(h) !== 'ended');
      const inBins = new Set();
      for (const h of open) if (h.snap) for (const f of h.snap.facets) inBins.add(f);
      const region = st.explore?.facets.size ?? 0;
      $('spWhere').textContent = st.explore ? ` · ${open.length} open of ${all.length} · region ${region}, ${Math.max(0, region - inBins.size)} in no bin` : ' · no walk now';
      scoutShown();
      const header = '<div class="sp-row sp-th" title="State: live, finished (nothing left beside it within its limit; a fork goes on from it with a limit twice as wide, up to the cap of the round) or ended; proven: its shape shows in its facets (profile and arcs), apart from its state; bin: the facets it holds, (old + new) when new ones joined since it was last born, refitted, finished or forked; area: that of the facets it holds (model units squared); likely: how likely it is what its facets are of, by the rule of its kind on its places, their arc, its proof and a cone by its taper (it decides nothing of which wins); places: the effective places its points take along its curvature (a torus: round its axis or its tube, the fewer; a plane: its facets), measured as its bin grows; deviation: the deviation of its fit as the walk holds it (for a plane at least the tolerance of the diagonal); limit: its hold limit now, how far off it a facet joining it may lie: the deviation of its fit (at least the tolerance) x 1.1, twice as much for each fork, at most the cap of the round, never wider than it was (both model units, as the walk holds them); noise: how far, in degrees, its facets bend otherwise than its surface across their edges, the mean, begun at 5 as if one edge had shown it (a facet bending by more than 4 x as much, and at least 4, does not join); spread (span): how evenly its facets lie off its surface, by the distances of their centroids from it, each with its side: their standard deviation, and in brackets the largest less the least (model units); next to nothing for an even mesh on its own surface; the standard deviation (at least the rounding of the mesh, or the tolerance on no more facets than its kind has free parameters: 3 for a plane, 4 a sphere, 5 a cylinder, 6 a cone, 7 a torus) counts in the score the winner is chosen by, to the power 0.1; roughness: how rough the closed perimeters of its facets are, and in brackets how many there are: at each corner the perimeter turns by 180° less the angles of the facets held there, whatever that comes to, and these turns are squared, summed and the root taken (a closed tube 0, a patch with sharp corners or a ragged edge more); as of its last snapshot, not each facet; nothing is decided by it; face distance avg (max): how far off it its facets lie, each by the farthest of its corners and edge midpoints (on a curve a chord lies off it by its sag there): the average over its facets, and in brackets the largest (model units), as of its last snapshot; score (vs planes): what hypotheses are compared by, the highest the best; the best plane is chosen by its facets over how far off the farthest of their corners lies alone, the best curve by the score with the face distance and the spread too, and the two by the first (in brackets for a curve; a plane shows that one alone): the facets held over how far off the farthest of their corners lies (not the deviation column: that one is of its fit), over the average face distance and the spread as above to the power 0.1, both in the tolerance of the mesh (each at least its least), as of its last snapshot"><span></span><span>hypothesis</span><span>state</span><span>proven</span><span>bin</span><span>area</span><span>likely</span><span>places</span><span>deviation</span><span>limit</span><span>noise</span><span>spread (span)</span><span>roughness</span><span>face distance avg (max)</span><span>score (vs planes)</span><span>last change</span></div>';
      const scouting = scoutRow();
      $('spList').innerHTML = scouting || list.length ? header + scouting + list.map((h) => {
        const last = h.changes[h.changes.length - 1], sn = h.snap;
        return `<div class="sp-row${h.id === picked ? ' on' : ''}${stateOf(h) === 'ended' ? ' ended' : ''}" data-id="${h.id}">${swatchOf(colorOf(h.id))}<span>#${h.id} ${h.kind}${h.changes[0]?.change === 13 ? ` (fork of #${h.changes[0].other})` : ''}</span><span class="sp-state">${stateOf(h)}</span><span>${provenOf(h) ? '✓' : ''}</span><span>${binOf(h)}</span><span>${sn ? mm2(sn.area) : '–'}</span><span>${h.snap ? LEVELS[h.snap.level] : '–'}</span><span>${h.snap ? h.snap.nEff.toFixed(1) : '–'}</span><span>${sn ? mm(sn.fitDev) : '–'}</span><span>${sn ? mm(sn.limit) : '–'}</span><span>${sn ? `${sn.noise.toFixed(2)}°` : '–'}</span><span>${sn ? `${mm(sn.spread)} (${mm(sn.span)})` : '–'}</span><span>${sn ? `${sn.rough.toFixed(sn.rough < 9.95 ? 1 : 0)}° (${sn.perimeters})` : '–'}</span><span>${sn ? `${mm(sn.faceAvg)} (${mm(sn.faceMax)})` : '–'}</span><span>${sn ? (h.kind === 'plane' ? sn.base.toPrecision(3) : `${sn.score.toPrecision(3)} (${sn.base.toPrecision(3)})`) : '–'}</span><span class="small">${last ? CHANGES[last.change] ?? '' : ''}</span></div>`;
      }).join('') : '<div class="small">No hypotheses now.</div>';
      for (const row of $('spList').querySelectorAll('.sp-row[data-id]')) row.onclick = () => { const id = row.dataset.id === SCOUT ? SCOUT : +row.dataset.id; picked = id === picked ? null : id; refresh(true); };
      whyShown();
      const h = picked === null ? null : st.hyps.get(picked);
      const scouted = picked === SCOUT && st.scout?.now ? st.scout : null;
      $('spStats').innerHTML = h ? stats(h) : scouted ? scoutStats(scouted) : '<span class="small">Click a hypothesis, or the scouting, for its statistics; it is drawn whole, the rest faded.</span>';
      for (const a of win.querySelectorAll('#spStats a[data-i], #spScout a[data-i], #spWhy a[data-i]')) a.onclick = (ev) => { ev.preventDefault(); const i = +a.dataset.i; if (i >= 0) { pause(); goTo(i + 1); } };
      // the preview
      clearGroup();
      fade(!!h || !!scouted);
      for (const o of open) {
        if (!o.snap || o.id === picked) continue;
        group.add(binMesh(o.snap.facets, colorOf(o.id), h || scouted ? 0.15 : 0.5));
      }
      if (h?.snap) group.add(binMesh(h.snap.facets, colorOf(h.id), 1));
      if (scouted) group.add(binMesh(scouted.region.map((g) => g.facet), COL.explore, 1));
    }
    function show(on) {
      win.hidden = !on;
      if ($('dbgSp')) $('dbgSp').setAttribute('aria-pressed', String(on));
      if (on) refresh(true); else { clearGroup(); fade(false); }
    }
    $('spClose').onclick = () => show(false);
    $('spEnded').onchange = () => refresh(true);
    return { refresh: (f) => refresh(f), show, has, shown: () => !win.hidden, close: () => { clearGroup(); fade(false); win.remove(); labRoot.remove(group); } };
  })();
  {
    const b = document.createElement('button');
    b.id = 'dbgSp'; b.textContent = 'NG walk'; b.title = "The NG walk's hypotheses at the decision selected, in a window of their own";
    b.onclick = () => sp.show(!sp.shown());
    $('labPanel').prepend(b);
  }

  // ── go ───────────────────────────────────────────────────────────────────────
  const themed = new MutationObserver(() => (stale() ? retire() : drawTimeline()));
  themed.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] });
  // what this debugger holds outside its panel let go: its timeline, listeners, playing and windows
  let retired = false;
  function letGo() {
    retired = true;
    themed.disconnect();
    if (flight) cancelAnimationFrame(flight);
    pause();
    bar.remove();
    renderer.domElement.removeEventListener('pointerdown', onDown);
    renderer.domElement.removeEventListener('pointerup', onUp);
    faceGeo?.dispose();
    sp.close();
  }
  const cleanup = () => {
    letGo();
    lab.cleanup = null;
    lab.setView = null;
    lab.cloudsShown = null;
    if (!backing) ctx.closed?.();
  };
  lab.cleanup = cleanup;
  // its panel another's: only what it holds let go (the lab's hooks, if still its own, cleared; the page's state is
  // the other's to keep)
  function retire() {
    if (retired) return;
    letGo();
    if (lab.cleanup === cleanup) { lab.cleanup = null; lab.setView = null; lab.cloudsShown = null; }
  }
  let backing = false;
  if (ctx.back) $('dbgBackTo').onclick = () => { backing = true; lab.cleanup?.(); ctx.back.go(); };
  // the whole painting recorded (as far as it may be), the timeline at its end; too much for the module at once, the
  // first CHUNK decisions (the rest loaded as the playing reaches them); none, the debugger closed
  if (!(await load(count)) && !(count > CHUNK && (await load(CHUNK)))) { lab.cleanup?.(); return; }
  goTo(rec.ev.length);
  if (sp.has()) sp.show(true);
  if (rec.loaded < count) labStatus(`Debugger: the whole painting was too much to record at once: the first ${rec.ev.length.toLocaleString()} decisions loaded of ${count.toLocaleString()}, the rest as the playing reaches them.`);

  // the 40-byte records (web/wasm/src/debug.rs), decoded
  function decode(buffer) {
    const dv = new DataView(buffer), out = new Array(Math.floor(buffer.byteLength / REC));
    for (let i = 0; i < out.length; i++) {
      const o = i * REC;
      out[i] = {
        seq: dv.getUint32(o, true) + dv.getUint32(o + 4, true) * 4294967296,
        code: dv.getUint16(o + 8, true), sub: dv.getUint16(o + 10, true),
        a: dv.getUint32(o + 12, true), b: dv.getUint32(o + 16, true), c: dv.getUint32(o + 20, true), d: dv.getUint32(o + 24, true),
        x: dv.getFloat32(o + 28, true), y: dv.getFloat32(o + 32, true),
      };
    }
    return out;
  }
}
