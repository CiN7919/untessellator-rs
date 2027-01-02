// The mesh as the Barriers state (barriers.js) reads it, and the seam lines drawn on it. No page, no three.js: plain
// typed arrays in, plain data out, so that Node imports it too.
//
// The facets' corners (three a facet, in the painting's order) are welded into vertices by their exact coordinates;
// each pair of welded corners along a facet's side is an edge, with its facets (one, two, or more) and its fold, the
// angle between its two facets' normals. A crease is an edge folding CREASE_DEG or more, or one without exactly two
// facets: the painter sees those. A seam line is a border the user draws where two surfaces meet smoothly, which the
// painter cannot see as a crease: a chain of mesh edges, from welded vertex to welded vertex, so that it can be handed
// to the painter later as a barrier between facets.
//
// A seam line is a list of base edges (mesh edges the user clicked: the line takes each of them, not one beside it),
// each perhaps flagged as a stop. One base edge is a line already. Between two base edges one after the other it runs as
// the line tracked from either alone does, when that comes to the other (along); else it takes the cheapest way over the mesh's edges (route: length, turning and edges folding unlike the line cost more),
// whatever a curve would say: that is what the base edges are for. Past its last base edge it is tracked forward and
// past its first backward (extend): one vertex at a
// time, a curve fitted to the line's last vertices (a straight line, or the circle through them; where the line left
// such a piece at its last vertex, the circle going on from the piece's end with its tangent) and extended past the
// end, the edge whose far vertex lies nearest the curve's way on taken, near ties broken by the edge folding most like
// the line. A first step, from a base edge alone, knows no curve: of the ways within its limit, the one whose way a
// few edges ahead makes with the line a curve of fewest harmonics (a line, a circle or ellipse or helix, a curve two
// surfaces meet in) is taken when one clearly does (see harmonics). A tracked end stops at a crease, at a vertex of
// its own line (it met itself), where no edge continues the curve, or where two do alike; a flagged first or last base
// edge is an end, not tracked past. Another seam line stops nothing: lines cross.

// an edge folding this much or more (degrees) is a crease
export const CREASE_DEG = 30;

// ── tracking ────────────────────────────────────────────────────────────────
// A candidate edge's deviation: the angle (degrees) between it and the nearest way on the fitted curve allows from the
// end vertex: the chord the curve would take over the edge's length, or any chord turning less in the curve's plane,
// down to its tangent (the curve may straighten at any vertex: an arc into a line; its edges may then be of any
// length). On a border the tessellation follows, the next edge lies on the curve (its deviation is the coordinates'
// rounding, far under a degree); the edges inside a face leave it at a triangle's angles.
// No edge within this of the curve's way on: the line stops ("no edge continues the line"). A smooth border's chords
// turn by what the fit predicts; past 15° an edge is no continuation of a curve fitted to the last few vertices.
export const DEV_MAX_DEG = 15;
// the first step from a seed edge has no curve yet, only the edge's direction: a coarse arc's chord may turn up to this
// (a circle in 12 chords turns 30° a chord)
export const DEV_FIRST_DEG = 35;
// two candidates are near-tied when the second deviates less than TIE_RATIO x the first + TIE_DEG: neither the curve
// says which (a 1° margin for the fit's own error on a curve that is no circle)
export const TIE_RATIO = 2, TIE_DEG = 1;
// near ties go to the edge folding most like the line, when its fold is nearer the line's by at least a quarter of the
// line's fold (and FOLD_NOISE_DEG): a seam's edges fold alike, the edges inside a plane not at all, those across a
// curved face's strips by a whole strip's angle
export const FOLD_TIE_FRAC = 0.25, FOLD_NOISE_DEG = 0.1;
// a candidate within this of the curve lies on it: of two such, the shorter is the next vertex along the curve (a
// border passes every vertex on it; the longer one skips one, as a chord across a face does)
export const ON_CURVE_DEG = 0.5;
// the curve is fitted to at most this many of the line's last vertices, within this many times its last edge's length
// (back along the line); fewer when they do not lie on one circle or line (the curve changed: a line into an arc)
export const FIT_COUNT = 6, FIT_SPAN = 12;
// the line's fold: the mean of its last this many edges' folds
export const FOLD_COUNT = 6;

// ── routing between base edges ────────────────────────────────────────────
// A route's cost: each edge's length x (1 + FOLD_COST x how unlike the line's it folds, 0 to 1: the difference over the
// line's fold, at least FOLD_FLOOR_DEG), + TURN_COST mean edge lengths for each radian it turns at a vertex. An edge
// folding unlike the seam costs four times its length: a border is followed rather than cut across a face.
export const FOLD_COST = 3, TURN_COST = 1, FOLD_FLOOR_DEG = 1;
// a route explores only vertices whose distances to its two ends add up to at most ROUTE_REACH x the ends' distance +
// ROUTE_SLACK mean edge lengths (an ellipse about them), and at most ROUTE_STATES directed edges: it cannot wander over
// the whole mesh
export const ROUTE_REACH = 2.5, ROUTE_SLACK = 4, ROUTE_STATES = 400000;

// why an end stopped, in words
export const REASONS = {
  crease: 'reached a crease',
  stop: 'stop edge',
  closed: 'met its other end (a loop)',
  self: 'met itself',
  none: 'no edge continues the line',
  ambiguous: 'two ways on',
  leap: 'the edges are of another length from here on',
  guard: 'length guard (a bug: as long as the mesh has edges)',
};

const now = () => (typeof performance !== 'undefined' ? performance.now() : Date.now());
const DEG = 180 / Math.PI;

// ── reading the mesh ────────────────────────────────────────────────────────
// The facets `pos` (nine numbers each) without those that repeat an earlier one: the same three corners in the same turn,
// whichever they start at, unless two bodies own it (owned). The module leaves out the same ones (untessellator-core,
// mesh.rs, once), so that both count the facets alike. Returns { pos (the array given, where none is left out), repeated
// (how many were left out) }.
export function once(pos) {
  const n = Math.floor(pos.length / 9);
  // the coordinates as float32 bits, -0 as 0
  const cf = new Float32Array(9 * n), bits = new Uint32Array(cf.buffer);
  for (let i = 0; i < 9 * n; i++) cf[i] = pos[i] === 0 ? 0 : pos[i];
  // word i of facet f read from its corner k on; the corner to start at for the least words
  const word = (f, k, i) => bits[9 * f + (3 * k + i) % 9];
  const start = (f) => {
    let best = 0;
    for (let k = 1; k < 3; k++) {
      let i = 0;
      while (i < 9 && word(f, k, i) === word(f, best, i)) i++;
      if (i < 9 && word(f, k, i) < word(f, best, i)) best = k;
    }
    return best;
  };
  // an open-addressing table of the first facet of each turn of corners
  let size = 2;
  while (size < 2 * n) size *= 2;
  const mask = size - 1, table = new Int32Array(size).fill(-1), from = new Uint8Array(n), again = [];
  for (let f = 0; f < n; f++) {
    const a = from[f] = start(f);
    let h = 0;
    for (let i = 0; i < 9; i++) { h = Math.imul(h ^ word(f, a, i), 0x9e3779b1); h ^= h >>> 15; }
    for (h &= mask; ; h = (h + 1) & mask) {
      const g = table[h];
      if (g < 0) { table[h] = f; break; }
      let i = 0;
      while (i < 9 && word(f, a, i) === word(g, from[g], i)) i++;
      if (i === 9) { again.push([g, f]); break; }
    }
  }
  const stays = again.length ? owned(again, n, (f, k) => [0, 1, 2].map((i) => word(f, from[f], 3 * k + i)).join()) : again;
  const gone = new Set(again.filter((_, i) => !stays[i]).map((r) => r[1])), kept = [];
  if (!gone.size) return { pos, repeated: 0 };
  for (let f = 0; f < n; f++) if (!gone.has(f)) kept.push(f);
  const out = new Float32Array(9 * kept.length);
  kept.forEach((f, i) => { for (let k = 0; k < 9; k++) out[9 * i + k] = pos[9 * f + k]; });
  return { pos: out, repeated: n - kept.length };
}

// Of each repeat in `again` (the facet it repeats and its own number), whether it stays, as mesh.rs's owned tells it:
// as many of the facets that stay run a side ahead as run it back, and a facet, there once at least and as often as it
// is given at most, is held to what the others on its sides leave it; until no side tells more. What goes is told
// before what stays, and what is still open then stays as seldom as it may (a body given twice). `named(f, k)`: what
// tells corner k of facet f from others.
function owned(again, n, named) {
  const corners = new Map(), number = new Map(), firsts = new Map();
  const at = (map, key) => { if (!map.has(key)) map.set(key, map.size); return map.get(key); };
  for (const [f] of again) for (let k = 0; k < 3; k++) at(corners, named(f, k));
  // a facet's sides between two of those corners: each's key, and which way the facet runs it (0: from the lower corner)
  const sides = (f) => {
    const c = [0, 1, 2].map((k) => corners.get(named(f, k)));
    return [[c[0], c[1]], [c[1], c[2]], [c[2], c[0]]].filter(([a, b]) => a !== undefined && b !== undefined)
      .map(([a, b]) => [Math.min(a, b) * 2 ** 26 + Math.max(a, b), a < b ? 0 : 1]);
  };
  // the facets there more than once, each told by its first: its sides by number, how often it stays at least and at most
  const of = [], stays = [], repeats = new Uint8Array(n);
  for (const [first, f] of again) {
    const g = at(firsts, first);
    if (g === of.length) { of.push(sides(first).map(([key, way]) => [at(number, key), way])); stays.push([1, 1]); }
    stays[g][1]++;
    repeats[f] = 1;
  }
  // how many facets run each of those sides either way, at least and at most
  const run = Array.from(number, () => [[0, 0], [0, 0]]), on = Array.from(number, () => []);
  for (let f = 0; f < n; f++) for (const [key, way] of sides(f)) {
    if (!number.has(key)) continue;
    const r = run[number.get(key)];
    r[1][way]++;
    if (!repeats[f]) r[0][way]++;
  }
  // the facets on each side, those there most often first; the sides to ask, for what goes, and when nothing more does, for
  // what stays; and the room each had when last asked
  of.map((_, g) => g).sort((a, b) => stays[b][1] - stays[a][1]).forEach((g) => { for (const [s, way] of of[g]) on[s].push([g, way, stays[g][1]]); });
  const ask = [...run.keys()], sure = [...run.keys()], asked = run.map(() => [[Infinity, Infinity], [Infinity, Infinity]]);
  while (ask.length || sure.length) {
    const stay = ask.length ? 0 : 1, s = stay ? sure.pop() : ask.pop();
    for (const way of [0, 1]) {
      const room = Math.max(0, run[s][1][1 - way] - run[s][0][way]);
      if (room >= asked[s][stay][way]) continue;
      asked[s][stay][way] = room;
      for (const [g, w, most] of on[s]) {
        if (most - 1 <= room) break;
        const past = stays[g][1] - stays[g][0] - room;
        if (past <= 0 || (w === way) === (stay === 1)) continue;
        const bound = 1 - stay, by = stay ? past : -past;
        stays[g][bound] += by;
        for (const [q, v] of of[g]) { run[q][bound][v] += by; ask.push(q); sure.push(q); }
      }
    }
  }
  const nth = of.map(() => 0);
  return again.map(([first]) => { const g = firsts.get(first); return ++nth[g] < stays[g][0]; });
}

// `pos`: the facets' corners, nine numbers a facet. Returns the mesh as read: `n` facets, `V` vertices (`vx`, three
// float64 a vertex), `corner` (each corner's vertex), `E` edges (`ea` < `eb` their vertices; `ef`, `es`: two facets an
// edge and which side of each it is, side k running from corner k to corner k+1; -1 where none; `ecount` its facets, one
// that two bodies own counted once; `extra`: each facet past those two with its side, such a one's copies last),
// `fedge` (each facet side's edge, -1 for a side whose two corners
// are one vertex), `fold` (degrees; -1 where not known: a facet with no normal), `crease`, `creaseV` (the vertices on a
// crease), `vstart`/`vedge` (each vertex's edges), `meanLen`, `noise` (the coordinates' rounding), the counts, `secs`.
export function readMesh(pos) {
  const t0 = now();
  const n = Math.floor(pos.length / 9), nc = 3 * n;
  // the corners' coordinates as float32 bits, -0 as 0
  const cf = new Float32Array(3 * nc), bits = new Uint32Array(cf.buffer);
  let big = 0;
  for (let i = 0; i < 3 * nc; i++) {
    const x = pos[i];
    cf[i] = x === 0 ? 0 : x;
    const a = Math.abs(cf[i]);
    if (a > big && a < Infinity) big = a;
  }
  // welding: an open-addressing table of vertices by their three coordinates' bits
  let size = 2;
  while (size < 2 * nc) size *= 2;
  const mask = size - 1, table = new Int32Array(size).fill(-1);
  const corner = new Int32Array(nc), first = new Int32Array(nc);
  let V = 0;
  for (let c = 0; c < nc; c++) {
    const x = bits[3 * c], y = bits[3 * c + 1], z = bits[3 * c + 2];
    let h = (Math.imul(x, 0x9e3779b1) ^ Math.imul(y, 0x85ebca77) ^ Math.imul(z, 0xc2b2ae3d)) >>> 0;
    h = (h ^ (h >>> 15)) & mask;
    for (;;) {
      const t = table[h];
      if (t < 0) { table[h] = V; first[V] = c; corner[c] = V++; break; }
      const o = 3 * first[t];
      if (bits[o] === x && bits[o + 1] === y && bits[o + 2] === z) { corner[c] = t; break; }
      h = (h + 1) & mask;
    }
  }
  const vx = new Float64Array(3 * V);
  for (let v = 0; v < V; v++) for (let k = 0; k < 3; k++) vx[3 * v + k] = cf[3 * first[v] + k];

  // the edges: an open-addressing table by their two vertices
  const ea0 = new Int32Array(nc), eb0 = new Int32Array(nc), ef0 = new Int32Array(2 * nc).fill(-1), es0 = new Uint8Array(2 * nc), ec0 = new Uint16Array(nc);
  const fedge = new Int32Array(nc).fill(-1), extra = new Map();
  table.fill(-1);
  let E = 0;
  for (let f = 0; f < n; f++) {
    for (let k = 0; k < 3; k++) {
      const p = corner[3 * f + k], q = corner[3 * f + (k + 1) % 3];
      if (p === q) continue;
      const a = p < q ? p : q, b = p < q ? q : p;
      let h = (Math.imul(a, 0x9e3779b1) ^ Math.imul(b, 0x85ebca77)) >>> 0;
      h = (h ^ (h >>> 15)) & mask;
      let e;
      for (;;) {
        const t = table[h];
        if (t < 0) { e = E++; table[h] = e; ea0[e] = a; eb0[e] = b; break; }
        if (ea0[t] === a && eb0[t] === b) { e = t; break; }
        h = (h + 1) & mask;
      }
      const cnt = ec0[e];
      if (cnt < 2) { ef0[2 * e + cnt] = f; es0[2 * e + cnt] = k; } else {
        if (!extra.has(e)) extra.set(e, []);
        extra.get(e).push([f, k]);
      }
      if (cnt < 65535) ec0[e] = cnt + 1;
      fedge[3 * f + k] = e;
    }
  }
  const ea = ea0.slice(0, E), eb = eb0.slice(0, E), ef = ef0.slice(0, 2 * E), es = es0.slice(0, 2 * E), ecount = ec0.slice(0, E);
  // a wall two bodies own has each facet once for either, lying on each other: the surface goes on from one facet to the
  // next there as in any wall, so an edge has the first body's, and the copies come last. Of the facets on one edge those
  // that run it the same way to the same third corner are one
  for (const [e, past] of extra) {
    const firsts = [], copies = [], seen = new Set();
    for (const [f, k] of [[ef[2 * e], es[2 * e]], [ef[2 * e + 1], es[2 * e + 1]], ...past]) {
      const is = 2 * corner[3 * f + (k + 2) % 3] + (corner[3 * f + k] === ea[e] ? 0 : 1);
      (seen.has(is) ? copies : firsts).push([f, k]);
      seen.add(is);
    }
    if (!copies.length) continue;
    for (let j = 0; j < 2; j++) [ef[2 * e + j], es[2 * e + j]] = firsts[j] ?? [-1, 0];
    ecount[e] = firsts.length;
    extra.set(e, [...firsts.slice(2), ...copies]);
  }

  // the facets' normals (a facet too thin for one: none)
  const fn = new Float64Array(3 * n), fok = new Uint8Array(n);
  let degenerate = 0;
  for (let f = 0; f < n; f++) {
    const a = 3 * corner[3 * f], b = 3 * corner[3 * f + 1], c = 3 * corner[3 * f + 2];
    const ux = vx[b] - vx[a], uy = vx[b + 1] - vx[a + 1], uz = vx[b + 2] - vx[a + 2];
    const wx = vx[c] - vx[a], wy = vx[c + 1] - vx[a + 1], wz = vx[c + 2] - vx[a + 2];
    const nx = uy * wz - uz * wy, ny = uz * wx - ux * wz, nz = ux * wy - uy * wx;
    const l = Math.hypot(nx, ny, nz), side = Math.max(ux * ux + uy * uy + uz * uz, wx * wx + wy * wy + wz * wz);
    // twice the area against the longest side's square: under 1e-10, the normal is the coordinates' rounding
    if (!(l > 1e-10 * side) || !(l < Infinity)) { degenerate++; continue; }
    fn[3 * f] = nx / l; fn[3 * f + 1] = ny / l; fn[3 * f + 2] = nz / l; fok[f] = 1;
  }
  // the folds and the creases
  const fold = new Float32Array(E).fill(-1), crease = new Uint8Array(E), creaseV = new Uint8Array(V);
  let creases = 0, open = 0, over = 0, unknown = 0, lenSum = 0;
  for (let e = 0; e < E; e++) {
    const f0 = ef[2 * e], f1 = ef[2 * e + 1];
    if (ecount[e] === 2 && fok[f0] && fok[f1]) {
      const a = 3 * f0, b = 3 * f1;
      const cx = fn[a + 1] * fn[b + 2] - fn[a + 2] * fn[b + 1], cy = fn[a + 2] * fn[b] - fn[a] * fn[b + 2], cz = fn[a] * fn[b + 1] - fn[a + 1] * fn[b];
      fold[e] = Math.atan2(Math.hypot(cx, cy, cz), fn[a] * fn[b] + fn[a + 1] * fn[b + 1] + fn[a + 2] * fn[b + 2]) * DEG;
    } else if (ecount[e] === 2) unknown++;
    if (ecount[e] === 1) open++;
    if (ecount[e] > 2) over++;
    if (ecount[e] !== 2 || fold[e] >= CREASE_DEG) { crease[e] = 1; creaseV[ea[e]] = 1; creaseV[eb[e]] = 1; creases++; }
    lenSum += Math.hypot(vx[3 * eb[e]] - vx[3 * ea[e]], vx[3 * eb[e] + 1] - vx[3 * ea[e] + 1], vx[3 * eb[e] + 2] - vx[3 * ea[e] + 2]);
  }
  // each vertex's edges
  const vstart = new Int32Array(V + 1);
  for (let e = 0; e < E; e++) { vstart[ea[e] + 1]++; vstart[eb[e] + 1]++; }
  for (let v = 0; v < V; v++) vstart[v + 1] += vstart[v];
  const vedge = new Int32Array(2 * E), fill = vstart.slice(0, V);
  for (let e = 0; e < E; e++) { vedge[fill[ea[e]]++] = e; vedge[fill[eb[e]]++] = e; }
  // the coordinates' rounding: two float32 steps at the largest coordinate
  const noise = 2 * big * Math.pow(2, -23);
  return {
    n, V, E, vx, corner, ea, eb, ef, es, ecount, extra, fedge, fn, fok, fold, crease, creaseV, vstart, vedge,
    meanLen: E ? lenSum / E : 1, noise,
    counts: { facets: n, vertices: V, edges: E, creases, open, over, degenerate, unknown },
    // scratch for the router and the tracker, made once a mesh
    work: null,
    secs: (now() - t0) / 1000,
  };
}

// the edge between vertices a and b (-1: none)
export function edgeBetween(M, a, b) {
  for (let i = M.vstart[a]; i < M.vstart[a + 1]; i++) {
    const e = M.vedge[i];
    if ((M.ea[e] === b && M.eb[e] === a) || (M.eb[e] === b && M.ea[e] === a)) return e;
  }
  return -1;
}
const other = (M, e, v) => (M.ea[e] === v ? M.eb[e] : M.ea[e]);
const dist = (M, a, b) => Math.hypot(M.vx[3 * b] - M.vx[3 * a], M.vx[3 * b + 1] - M.vx[3 * a + 1], M.vx[3 * b + 2] - M.vx[3 * a + 2]);
const distTo = (M, a, p) => Math.hypot(M.vx[3 * a] - p[0], M.vx[3 * a + 1] - p[1], M.vx[3 * a + 2] - p[2]);

// facet f's side nearest point p (an edge; -1 for a facet with no sides)
export function nearestSide(M, f, p) {
  let best = -1, near = Infinity;
  for (let k = 0; k < 3; k++) {
    const e = M.fedge[3 * f + k];
    if (e < 0) continue;
    const a = 3 * M.ea[e], b = 3 * M.eb[e];
    const dx = M.vx[b] - M.vx[a], dy = M.vx[b + 1] - M.vx[a + 1], dz = M.vx[b + 2] - M.vx[a + 2];
    const l2 = dx * dx + dy * dy + dz * dz;
    let t = l2 > 0 ? ((p[0] - M.vx[a]) * dx + (p[1] - M.vx[a + 1]) * dy + (p[2] - M.vx[a + 2]) * dz) / l2 : 0;
    t = Math.max(0, Math.min(1, t));
    const d = Math.hypot(M.vx[a] + t * dx - p[0], M.vx[a + 1] + t * dy - p[1], M.vx[a + 2] + t * dz - p[2]);
    if (d < near) { near = d; best = e; }
  }
  return best;
}

// the scratch arrays of a mesh: stamps over vertices (the line's own, the route's ellipse) and
// over directed edges (the route's costs)
function work(M) {
  if (M.work) return M.work;
  M.work = {
    stamp: 0,
    line: new Int32Array(M.V), block: new Int32Array(M.V),
    cost: new Float64Array(2 * M.E).fill(Infinity), prev: new Int32Array(2 * M.E), seen: new Int32Array(2 * M.E),
  };
  return M.work;
}

// ── the curve fitted to a line's last vertices ──────────────────────────────
// `line`: vertices, its end last. What the line's end is known to run along, or null with fewer than two vertices:
//   { d }                a straight line (unit direction of travel): through three vertices or more, or (`first`) the
//                        two there are
//   { c, nrm, r }        a circle (centre, unit normal, radius): through four vertices or more, or (`joined`) through
//                        the last one from the end of the piece before it, with that piece's tangent there
//   { t, side, turn, k } three vertices on no line, nothing known before them (`open`): the last edge's direction, the
//                        unit vector across it the line turned to, by `turn` radians, and sin(turn) / the last edge
// Exported for ci/seam-check.mjs (which fit a failing end had).
export function fitEnd(M, line) {
  const m = line.length;
  if (m < 2) return null;
  const vx = M.vx, end = line[m - 1];
  const fit = pieceAt(M, line, m - 1);
  if (fit) return fit;
  const P = (v) => [vx[3 * v], vx[3 * v + 1], vx[3 * v + 2]];
  const b = P(line[m - 2]), c = P(end), bc = sub(c, b), lbc = Math.hypot(...bc);
  if (m >= 3 && lbc > 0) {
    const t = bc.map((x) => x / lbc);
    // the piece that ended one vertex back (the last vertex left it: a line into an arc, an arc into another): the
    // curve goes on from its end with its tangent there, so the circle with that tangent through the last vertex
    const before = pieceAt(M, line, m - 2);
    const ab = sub(b, P(line[m - 3])), lab = Math.hypot(...ab);
    const tb = before ? tangentAt(before, b, ab) : lab > 0 ? ab.map((x) => x / lab) : null;
    if (tb) {
      const across = sub(t, tb.map((x) => x * dot(t, tb))), sin = Math.hypot(...across), cos = dot(t, tb);
      // the last edge along that tangent (an arc into a line), or back on itself: its own direction
      if (!(sin > 1e-9) || !(cos > 0)) return { d: t, first: !before };
      const inward = across.map((x) => x / sin);
      if (before) {
        const r = lbc / (2 * sin);
        return { c: [0, 1, 2].map((i) => b[i] + r * inward[i]), nrm: unit(cross(tb, inward)), r, joined: true };
      }
      // nothing known before the three: the line may be an arc through them, an arc begun at the middle one, or a line
      // begun there
      const side = unit(sub(t.map((x) => x * cos), tb));
      return { t, side, turn: Math.atan2(sin, cos), k: sin / lbc, open: true };
    }
  }
  const a = 3 * line[m - 2], e = 3 * end;
  const d = [vx[e] - vx[a], vx[e + 1] - vx[a + 1], vx[e + 2] - vx[a + 2]], l = Math.hypot(...d) || 1;
  return { d: d.map((x) => x / l), first: true };
}
// the piece line[..j] ends on, when its last vertices tell: a straight line through three or more of them, a circle
// through four or more (three lie on a circle always); else null. The window: back from j while within FIT_COUNT
// vertices and FIT_SPAN x the last edge
function pieceAt(M, line, j) {
  if (j < 2) return null;
  let from = j - 1, along = dist(M, line[j - 1], line[j]);
  const last = along;
  while (from > 0 && j + 1 - from < FIT_COUNT) {
    const step = dist(M, line[from - 1], line[from]);
    if (along + step > FIT_SPAN * last) break;
    along += step; from--;
  }
  for (; from <= j - 2; from++) {
    const fit = fitThrough(M, line, from, j);
    if (fit && (fit.d || j - from >= 3)) return fit;
  }
  return null;
}
// a piece's unit tangent at its point p, the way of `along`
function tangentAt(fit, p, along) {
  if (fit.d) return fit.d;
  const t = unit(cross(fit.nrm, sub(p, fit.c)));
  return dot(t, along) < 0 ? t.map((x) => -x) : t;
}
// the line or circle through line[i..j]'s first, middle and last vertices, when all of them lie on it within the
// coordinates' rounding (and a millionth of the window's length); else null
function fitThrough(M, line, i, j) {
  const vx = M.vx, P = (k) => [vx[3 * line[k]], vx[3 * line[k] + 1], vx[3 * line[k] + 2]];
  const a = P(i), b = P((i + j) >> 1), c = P(j);
  const ac = sub(c, a), span = Math.hypot(...ac);
  if (!(span > 0)) return null;
  const tol = Math.max(16 * M.noise, 1e-6 * span);
  const d = ac.map((x) => x / span);
  // straight: every vertex within tol of the line through the first and the last
  let straight = true;
  for (let k = i; k <= j && straight; k++) { const p = sub(P(k), a), t = dot(p, d); if (Math.hypot(p[0] - t * d[0], p[1] - t * d[1], p[2] - t * d[2]) > tol) straight = false; }
  if (straight) return { d };
  const ab = sub(b, a), n = cross(ab, ac), nn = dot(n, n);
  if (!(nn > 0)) return null;
  // the circle through a, b, c: its centre a + (|ab|^2 (ac x n) + |ac|^2 (n x ab)) / (2 |n|^2)
  const u = cross(ac, n), w = cross(n, ab), s1 = dot(ab, ab), s2 = dot(ac, ac);
  const ctr = [a[0] + (s1 * u[0] + s2 * w[0]) / (2 * nn), a[1] + (s1 * u[1] + s2 * w[1]) / (2 * nn), a[2] + (s1 * u[2] + s2 * w[2]) / (2 * nn)];
  const r = Math.hypot(...sub(a, ctr)), nl = Math.sqrt(nn), nrm = n.map((x) => x / nl);
  if (!(r > 0) || !(r < Infinity)) return null;
  for (let k = i; k <= j; k++) {
    const p = sub(P(k), ctr), h = dot(p, nrm), q = [p[0] - h * nrm[0], p[1] - h * nrm[1], p[2] - h * nrm[2]];
    if (Math.abs(h) > tol || Math.abs(Math.hypot(...q) - r) > tol) return null;
  }
  return { c: ctr, nrm, r };
}
const sub = (a, b) => [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
const angle = (a, b) => Math.atan2(Math.hypot(...cross(a, b)), dot(a, b)) * DEG;

// How far (degrees) an edge from the end vertex v (the line coming from u) in direction `dir`, of length L, lies from
// the ways on the fit allows. A straight line: its direction. A circle: any chord from its tangent at v (the curve
// straightens there: an arc into a line) to its own chord of length L (it goes on), all in its plane. Three vertices
// with nothing known before them: from straight on along the last edge (a line begun at the middle one) to the chord
// of the arc begun there with the edge before as its tangent (the circle through the three lies between).
function deviation(M, fit, u, v, dir, L) {
  if (fit.d) return angle(dir, fit.d);
  let t, side, most;
  if (fit.harm) {
    // the harmonic curve: from its tangent at the end to its own chord of length L
    t = fit.harm.T;
    const c = fit.harm.chord(L), across = sub(c, t.map((x) => x * dot(c, t))), l = Math.hypot(...across);
    if (!(l > 1e-12)) return angle(dir, t);
    side = across.map((x) => x / l);
    most = Math.atan2(l, dot(c, t));
  } else if (fit.open) { t = fit.t; side = fit.side; most = fit.turn + Math.asin(Math.min(1, L * fit.k)); } else {
    const p = [M.vx[3 * v], M.vx[3 * v + 1], M.vx[3 * v + 2]], rv = sub(p, fit.c);
    t = tangentAt(fit, p, sub(p, [M.vx[3 * u], M.vx[3 * u + 1], M.vx[3 * u + 2]]));
    side = unit(rv.map((x) => -x));
    // a chord of length L turns from the tangent by half the angle it spans
    most = Math.asin(Math.min(1, L / (2 * fit.r)));
  }
  const q = Math.min(Math.max(Math.atan2(dot(dir, side), dot(dir, t)), 0), most);
  return angle(dir, [0, 1, 2].map((i) => Math.cos(q) * t[i] + Math.sin(q) * side[i]));
}

// ── harmonics ───────────────────────────────────────────────────────────────
// A run of vertices as one smooth curve: p(u) = a + b u + sum_{k=1..K} (A_k cos k theta u + B_k sin k theta u), u each
// vertex's place along the run (over the run's length, from its middle), theta the run's fundamental angle, free.
// K = 0 is a straight line; K = 1 a circle, an ellipse or a helix exactly, whatever their size and the spacing of their
// vertices; two or three harmonics the curves two surfaces meet in and gentle splines, over a window of a few dozen
// vertices. The run's harmonic count: the least K whose best fit passes within the tolerance of every vertex, or -1
// when none up to HARM_MAX does. A curve needing fewer harmonics is the simpler one: along a border the run keeps its
// count, and an edge leaving it into a face (a turn at a triangle's angle, or a zigzag between two rows of facets)
// needs more of them, or none fits.
// The fit (a nonlinear least squares on the points' distances from the curve): theta from a grid of half octaves
// about the run's own turning (at each theta the coefficients are a linear least squares) at the places the chord
// lengths give, and at the places the equi-affine length gives (an ellipse's angle); then the coefficients, theta and
// every place together by damped Gauss-Newton steps, so that chords of unlike lengths along the curve are no error.
export const HARM_MAX = 3;
// K harmonics are fitted to HARM_SPARE vertices more than they have freedoms in a plane: each vertex gives two
// equations and has one place of its own along the curve, and the curve has 4K + 4 coefficients in the plane, theta
// (for K > 0), less two (the places may be shifted and scaled with the coefficients alike); so a vertex more than
// 4K + 2 (+ 1) leaves one equation over. With fewer vertices than that, K harmonics fit any path: no count
export const HARM_SPARE = 5;
export const harmonicLeast = (K) => 4 * K + 2 + (K > 0 ? 1 : 0) + HARM_SPARE;
// a window holds the line's last HARM_WINDOW vertices at most, with the way ahead
export const HARM_WINDOW = 24;
// a vertex lies on the fitted curve within HARM_TOL of the window's mean edge (or 16 x the coordinates' rounding): an
// edge leaving the curve by a degree ends 0.017 of its length off it
export const HARM_TOL = 0.005;
// the fundamental angle over a window: HARM_THETA_MIN (radians) at least, below which a harmonic's cosine and sine are
// the constant and the drift again (theta -> 0: no fit to tell apart), and a whole turn at most (its harmonics cover
// more)
export const HARM_THETA_MIN = 0.2;
// the fit is refined by HARM_STEPS damped Gauss-Newton steps at most, till its farthest point is HARM_SETTLED x the
// tolerance from it (residuals below that are alike: two ways are not told apart by them)
export const HARM_STEPS = 30, HARM_SETTLED = 0.1;
// a fit whose farthest point lies HARM_HOPELESS x the tolerance off at the first places is not refined: moving points
// along the curve does not bring a curve that far off within the tolerance
export const HARM_HOPELESS = 50;
// the ways from a first step (two vertices: no curve known yet; by default) or a near tie (on request): each candidate
// followed HARM_LOOK edges ahead by the curve alone (no harmonics), and the window (the line's last vertices, the
// candidate, its way ahead) counted; the candidate needing fewest harmonics wins, or at the same count the one whose
// residual is under HARM_MARGIN x every other's; else the step is settled as without harmonics. Ten edges ahead and
// the line's two vertices count one harmonic (harmonicLeast)
export const HARM_LOOK = 10, HARM_MARGIN = 0.25;
// on request (`harmonicA`), the way on from an end with no line or circle known (three vertices of no piece) is the
// harmonic curve's, where the window without its last vertex leads on to that vertex within HARM_ON_DEG (the curve
// has not changed at the end): the angle a vertex on the curve may lie off a tangent chord
export const HARM_ON_DEG = 0.5;
const NO_HARM = { harmonic: false };

// the least squares solution of A C = Y (A: n x m, row-major; Y: n x 3), by Householder reflections; null when a column
// of A is (numerically) a combination of the others
function lsq(A, n, m, Y) {
  const a = Float64Array.from(A), y = Float64Array.from(Y), rd = new Float64Array(m);
  for (let j = 0; j < m; j++) {
    let cn = 0, s = 0;
    for (let i = 0; i < n; i++) cn += A[i * m + j] * A[i * m + j];
    for (let i = j; i < n; i++) s += a[i * m + j] * a[i * m + j];
    const nrm = Math.sqrt(s);
    if (!(nrm > 1e-11 * Math.sqrt(cn))) return null;
    const alpha = a[j * m + j] > 0 ? -nrm : nrm;
    a[j * m + j] -= alpha;
    let vv = 0;
    for (let i = j; i < n; i++) vv += a[i * m + j] * a[i * m + j];
    if (!(vv > 0)) return null;
    for (let k = j + 1; k < m; k++) {
      let d = 0;
      for (let i = j; i < n; i++) d += a[i * m + j] * a[i * m + k];
      const f = (2 * d) / vv;
      for (let i = j; i < n; i++) a[i * m + k] -= f * a[i * m + j];
    }
    for (let c = 0; c < 3; c++) {
      let d = 0;
      for (let i = j; i < n; i++) d += a[i * m + j] * y[i * 3 + c];
      const f = (2 * d) / vv;
      for (let i = j; i < n; i++) y[i * 3 + c] -= f * a[i * m + j];
    }
    rd[j] = alpha;
  }
  const C = new Float64Array(m * 3);
  for (let c = 0; c < 3; c++) {
    for (let j = m - 1; j >= 0; j--) {
      let s = y[j * 3 + c];
      for (let k = j + 1; k < m; k++) s -= a[j * m + k] * C[k * 3 + c];
      C[j * 3 + c] = s / rd[j];
    }
  }
  return C;
}
// the curve's point, first and second derivatives (by u) at u: three arrays of three
function curveAt(C, K, th, u) {
  const p = [C[0] + C[3] * u, C[1] + C[4] * u, C[2] + C[5] * u], d1 = [C[3], C[4], C[5]], d2 = [0, 0, 0];
  for (let k = 1; k <= K; k++) {
    const w = k * th, c = Math.cos(w * u), s = Math.sin(w * u), o = 6 * k;
    for (let i = 0; i < 3; i++) {
      const A = C[o + i], B = C[o + 3 + i];
      p[i] += A * c + B * s;
      d1[i] += w * (B * c - A * s);
      d2[i] -= w * w * (A * c + B * s);
    }
  }
  return [p, d1, d2];
}
// the K-harmonic fit at angle th to points Q (n x 3, centred and over the run's length) at places u: { C, rss, res
// (the farthest point's distance) }, or null
function fitAt(Q, u, n, K, th) {
  const m = 2 + 2 * K, A = new Float64Array(n * m);
  for (let i = 0; i < n; i++) {
    A[i * m] = 1; A[i * m + 1] = u[i];
    for (let k = 1; k <= K; k++) { A[i * m + 2 * k] = Math.cos(k * th * u[i]); A[i * m + 2 * k + 1] = Math.sin(k * th * u[i]); }
  }
  const X = lsq(A, n, m, Q);
  if (!X) return null;
  // C as [a, b, A_1, B_1, ...], three numbers each
  const C = X;
  let rss = 0, res = 0;
  for (let i = 0; i < n; i++) {
    const p = curveAt(C, K, th, u[i])[0];
    const d2 = (p[0] - Q[3 * i]) ** 2 + (p[1] - Q[3 * i + 1]) ** 2 + (p[2] - Q[3 * i + 2]) ** 2;
    rss += d2; res = Math.max(res, d2);
  }
  return { C, rss, res: Math.sqrt(res) };
}
// each point moved to the curve's nearest point about its place (two Newton steps), its places kept in order
function reproject(Q, u, n, K, th, C) {
  const out = Float64Array.from(u);
  for (let i = 0; i < n; i++) {
    let t = u[i];
    for (let it = 0; it < 2; it++) {
      const [p, d1, d2] = curveAt(C, K, th, t), r = [p[0] - Q[3 * i], p[1] - Q[3 * i + 1], p[2] - Q[3 * i + 2]];
      const g = dot(r, d1), h = dot(d1, d1) + dot(r, d2);
      if (!(h > 0)) break;
      t -= g / h;
    }
    out[i] = Number.isFinite(t) ? t : u[i];
  }
  for (let i = 1; i < n; i++) if (!(out[i] > out[i - 1])) return u;
  return out;
}
// a K-harmonic fit (at angle th, points Q at places u, as fitAt gave it) refined at once in its coefficients, its
// angle and each point's place along it, by damped Gauss-Newton steps on the points' distances from the curve (each
// place eliminated from the normal equations, one small dense system a step): { th, f, u }
function refine(Q, u0, n, K, th0, f0, tol) {
  const m = 2 + 2 * K, N = 3 * m + 1;
  let u = Float64Array.from(u0), th = th0, C = Float64Array.from(f0.C), rss = f0.rss, lam = 1e-3;
  const phi = new Float64Array(m), dphi = new Float64Array(m), tphi = new Float64Array(m);
  const S = new Float64Array(N * N), g = new Float64Array(N);
  const D = new Float64Array(n), gu = new Float64Array(n), Bi = new Float64Array(n * N);
  const basis = (x, t) => {
    phi[0] = 1; phi[1] = x; dphi[0] = 0; dphi[1] = 1; tphi[0] = 0; tphi[1] = 0;
    for (let k = 1; k <= K; k++) {
      const c = Math.cos(k * t * x), sn = Math.sin(k * t * x);
      phi[2 * k] = c; phi[2 * k + 1] = sn;
      dphi[2 * k] = -k * t * sn; dphi[2 * k + 1] = k * t * c;
      tphi[2 * k] = -k * x * sn; tphi[2 * k + 1] = k * x * c;
    }
  };
  const rssOf = (Cn, tn, un) => {
    let sum = 0, most = 0;
    for (let i = 0; i < n; i++) {
      basis(un[i], tn);
      let d2 = 0;
      for (let c = 0; c < 3; c++) { let p = -Q[3 * i + c]; for (let j = 0; j < m; j++) p += phi[j] * Cn[3 * j + c]; d2 += p * p; }
      sum += d2; most = Math.max(most, d2);
    }
    return [sum, Math.sqrt(most)];
  };
  for (let it = 0, tries = 0; it < HARM_STEPS && tries < 4 * HARM_STEPS; tries++) {
    S.fill(0); g.fill(0);
    for (let i = 0; i < n; i++) {
      basis(u[i], th);
      const r = [0, 0, 0], d = [0, 0, 0], gt = [0, 0, 0];
      for (let c = 0; c < 3; c++) {
        let p = -Q[3 * i + c], dp = 0, tp = 0;
        for (let j = 0; j < m; j++) { const x = C[3 * j + c]; p += phi[j] * x; dp += dphi[j] * x; tp += tphi[j] * x; }
        r[c] = p; d[c] = dp; gt[c] = tp;
      }
      // the dense block (coefficients, angle) and its gradient
      for (let c = 0; c < 3; c++) {
        for (let j = 0; j < m; j++) {
          const a = 3 * j + c;
          g[a] += phi[j] * r[c];
          for (let k = j; k < m; k++) S[a * N + 3 * k + c] += phi[j] * phi[k];
          S[a * N + N - 1] += phi[j] * gt[c];
        }
        g[N - 1] += gt[c] * r[c];
        S[N * N - 1] += gt[c] * gt[c];
      }
      // the place's column: d, coupled to the block by b = J_i^T d
      D[i] = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
      gu[i] = d[0] * r[0] + d[1] * r[1] + d[2] * r[2];
      for (let j = 0; j < m; j++) for (let c = 0; c < 3; c++) Bi[i * N + 3 * j + c] = phi[j] * d[c];
      Bi[i * N + N - 1] = gt[0] * d[0] + gt[1] * d[1] + gt[2] * d[2];
    }
    for (let a = 0; a < N; a++) for (let k = 0; k < a; k++) S[a * N + k] = S[k * N + a];
    // the places eliminated (Marquardt's damping on every diagonal)
    const M2 = new Float64Array(N * N), rhs = new Float64Array(N);
    for (let a = 0; a < N; a++) { rhs[a] = -g[a]; for (let k = 0; k < N; k++) M2[a * N + k] = S[a * N + k]; M2[a * N + a] += lam * (S[a * N + a] + 1e-12); }
    for (let i = 0; i < n; i++) {
      const Di = D[i] * (1 + lam) + 1e-12;
      for (let a = 0; a < N; a++) {
        const ba = Bi[i * N + a];
        if (ba === 0) continue;
        rhs[a] += (ba * gu[i]) / Di;
        for (let k = 0; k < N; k++) M2[a * N + k] -= (ba * Bi[i * N + k]) / Di;
      }
    }
    const dx = solveDense(M2, rhs, N);
    if (!dx) { lam *= 10; continue; }
    const Cn = Float64Array.from(C), un = new Float64Array(n);
    for (let a = 0; a < N - 1; a++) Cn[a] += dx[a];
    const tn = th + dx[N - 1];
    let ok = tn >= HARM_THETA_MIN && tn <= 2 * Math.PI;
    for (let i = 0; i < n && ok; i++) {
      let dot = 0;
      for (let a = 0; a < N; a++) dot += Bi[i * N + a] * dx[a];
      un[i] = u[i] - (gu[i] + dot) / (D[i] * (1 + lam) + 1e-12);
      if (!Number.isFinite(un[i]) || (i && !(un[i] > un[i - 1]))) ok = false;
    }
    const [sum] = ok ? rssOf(Cn, tn, un) : [Infinity];
    if (sum < rss) {
      const gain = (rss - sum) / rss;
      C = Cn; th = tn; u = un; rss = sum; lam = Math.max(lam / 3, 1e-9); it++;
      // settled; or the farthest point well within the tolerance (no step changes the count); or slow far outside it
      if (gain < 1e-4 || (it % 3 === 0 && (rssOf(C, th, u)[1] <= HARM_SETTLED * tol || (gain < 0.01 && rss > 9 * n * tol * tol)))) break;
    } else lam *= 4;
  }
  const [sum, res] = rssOf(C, th, u);
  return { th, u, f: { C, rss: sum, res } };
}
// x solving A x = y (A: N x N, row-major, overwritten) by Gaussian elimination with partial pivoting; null when singular
function solveDense(A, y, N) {
  const x = Float64Array.from(y);
  for (let c = 0; c < N; c++) {
    let p = c;
    for (let r = c + 1; r < N; r++) if (Math.abs(A[r * N + c]) > Math.abs(A[p * N + c])) p = r;
    if (!(Math.abs(A[p * N + c]) > 1e-300)) return null;
    if (p !== c) {
      for (let k = 0; k < N; k++) { const t = A[c * N + k]; A[c * N + k] = A[p * N + k]; A[p * N + k] = t; }
      const t = x[c]; x[c] = x[p]; x[p] = t;
    }
    for (let r = c + 1; r < N; r++) {
      const f = A[r * N + c] / A[c * N + c];
      if (f === 0) continue;
      for (let k = c; k < N; k++) A[r * N + k] -= f * A[c * N + k];
      x[r] -= f * x[c];
    }
  }
  for (let c = N - 1; c >= 0; c--) {
    let v = x[c];
    for (let k = c + 1; k < N; k++) v -= A[c * N + k] * x[k];
    x[c] = v / A[c * N + c];
    if (!Number.isFinite(x[c])) return null;
  }
  return x;
}
// the best fit of K harmonics to points P (arrays of three): { K, th, C, u, res, scale, centre } in the points' own
// units, or null with too few points
function harmonicFit(P, K, tol = 0) {
  const n = P.length;
  if (n < harmonicLeast(K)) return null;
  const s = new Float64Array(n);
  for (let i = 1; i < n; i++) s[i] = s[i - 1] + Math.hypot(...sub(P[i], P[i - 1]));
  const L = s[n - 1];
  if (!(L > 0)) return null;
  const ctr = [0, 1, 2].map((k) => P.reduce((a, p) => a + p[k], 0) / n);
  const Q = new Float64Array(3 * n);
  for (let i = 0; i < n; i++) for (let k = 0; k < 3; k++) Q[3 * i + k] = (P[i][k] - ctr[k]) / L;
  let u = s.map((x) => x / L - 0.5);
  const done = (th, f) => ({ K, th, C: f.C, u, res: f.res * L, scale: L, centre: ctr });
  if (K === 0) {
    let f = fitAt(Q, u, n, 0, 0);
    if (!f) return null;
    u = reproject(Q, u, n, 0, 0, f.C);
    f = fitAt(Q, u, n, 0, 0) ?? f;
    return done(0, f);
  }
  // theta: about the run's turning (a circle's whole angle over the window)
  let turning = 0;
  const turn = new Float64Array(n);
  for (let i = 1; i < n - 1; i++) { turn[i] = angle(sub(P[i], P[i - 1]), sub(P[i + 1], P[i])) / DEG; turning += turn[i]; }
  const lo = HARM_THETA_MIN, hi = 2 * Math.PI, clamp = (x) => Math.min(hi, Math.max(lo, x));
  const seed = clamp(turning / K);
  // theta at the places u0: the best of a grid of half octaves, narrowed by a golden section search on log theta to
  // a fiftieth; then refined with the rest
  const search = (u0) => {
    const rssAt = (th) => fitAt(Q, u0, n, K, th)?.rss ?? Infinity;
    const grid = [];
    for (let j = -4; j <= 4; j++) { const th = clamp(seed * 2 ** (j / 2)); if (!grid.length || th > grid[grid.length - 1] * 1.0001) grid.push(th); }
    const vals = grid.map(rssAt);
    let b = 0;
    for (let j = 1; j < grid.length; j++) if (vals[j] < vals[b]) b = j;
    let th = grid[b];
    if (grid.length > 1) {
      let x = Math.log(grid[Math.max(0, b - 1)]), z = Math.log(grid[Math.min(grid.length - 1, b + 1)]);
      const g = (Math.sqrt(5) - 1) / 2;
      let p = z - g * (z - x), q = x + g * (z - x), fp = rssAt(Math.exp(p)), fq = rssAt(Math.exp(q));
      while (z - x > 0.02) {
        if (fp < fq) { z = q; q = p; fq = fp; p = z - g * (z - x); fp = rssAt(Math.exp(p)); } else { x = p; p = q; fp = fq; q = x + g * (z - x); fq = rssAt(Math.exp(q)); }
      }
      if (Math.min(fp, fq) < vals[b]) th = Math.exp(fp < fq ? p : q);
    }
    const f = fitAt(Q, u0, n, K, th);
    if (!f) return null;
    // far off at the places as they are: no refinement brings it within (the places move the points along the curve,
    // not across it)
    if (f.res > HARM_HOPELESS * (tol / L)) return { th, f, u: u0 };
    // then the curve, its angle and the points' places all at once (least squares on the points' distances)
    return refine(Q, u0, n, K, th, f, tol / L);
  };
  // the places from two starts: the chord lengths (a circle's or a helix's angle), and the equi-affine length, each
  // chord x the cube root of the curvature at it (an ellipse's angle, whatever its spacing); the better fit kept
  const byChord = search(u);
  let best = byChord;
  if (turning > 0 && !(byChord && byChord.f.res * L <= tol)) {
    const k = new Float64Array(n);
    for (let i = 1; i < n - 1; i++) k[i] = turn[i] / ((s[i + 1] - s[i - 1]) / 2);
    k[0] = k[1]; k[n - 1] = k[n - 2];
    const floor = 1e-3 * (turning / L);
    const a = new Float64Array(n);
    for (let i = 1; i < n; i++) a[i] = a[i - 1] + (s[i] - s[i - 1]) * Math.cbrt(Math.max(floor, (k[i - 1] + k[i]) / 2));
    const byAffine = a[n - 1] > 0 ? search(a.map((x) => x / a[n - 1] - 0.5)) : null;
    if (byAffine && (!best || byAffine.f.rss < best.f.rss)) best = byAffine;
  }
  if (!best) return null;
  u = best.u;
  const th = best.th, f = best.f;
  return done(th, f);
}
// points P's harmonic count within `tol`: { K (-1: none up to `most`), fit (the passing one, or the closest), res }; from
// `least` harmonics (fewer known not to do: a part of the points needs that many)
export function harmonicCount(P, tol, most = HARM_MAX, least = 0) {
  stats.counts++;
  let best = null;
  for (let K = least; K <= Math.min(most, HARM_MAX); K++) {
    const f = harmonicFit(P, K, tol);
    if (!f) { if (K > 0) break; continue; }
    if (f.res <= tol) return { K, fit: f, res: f.res };
    if (!best || f.res < best.res) best = f;
  }
  return { K: -1, fit: best, res: best ? best.res : Infinity };
}
// a run of vertices' points and its tolerance (HARM_TOL x its mean edge, or the coordinates' rounding)
function runOf(M, verts) {
  const P = verts.map((v) => [M.vx[3 * v], M.vx[3 * v + 1], M.vx[3 * v + 2]]);
  let len = 0;
  for (let i = 1; i < P.length; i++) len += Math.hypot(...sub(P[i], P[i - 1]));
  return { P, tol: Math.max(16 * M.noise, (HARM_TOL * len) / Math.max(1, P.length - 1)) };
}
// a fitted curve's way on from the end of its points: { T (unit tangent there), chord(L) (unit chord of the curve's
// next length L) }, or null
function wayOn(f) {
  const ue = f.u[f.u.length - 1], [a, d1] = curveAt(f.C, f.K, f.th, ue), sp = Math.hypot(...d1);
  if (!(sp > 0)) return null;
  const T = d1.map((x) => x / sp);
  const chord = (L) => {
    // the place along the curve where its chord from the end is L long (a few secant steps from the tangent's)
    const want = L / f.scale;
    let du = want / sp, c = T;
    for (let it = 0; it < 4; it++) {
      const d = sub(curveAt(f.C, f.K, f.th, ue + du)[0], a), l = Math.hypot(...d);
      if (!(l > 0)) break;
      c = d.map((x) => x / l);
      du *= want / l;
    }
    return c;
  };
  return { T, chord };
}
// the harmonic way on from the line's end, or null. The window: the line's last vertices, HARM_WINDOW at most, fewer
// where the longer one is not describable; and the curve must not have changed at its end: the window without its
// last vertex, counted alone, must lead on to that vertex (its last edge within HARM_ON_DEG of the way on it gives).
// A line run into an arc, or an arc into a spline, holds a few vertices of the new curve at most: harmonics fitted
// over both bend wherever the points let them, and their way on is no guide (today's guesses are then the better)
function harmonicWay(M, line) {
  const m = line.length;
  for (const want of [HARM_WINDOW, 12, harmonicLeast(0) + 1]) {
    const n = Math.min(m, want);
    if (n < harmonicLeast(0) + 1 || (want !== HARM_WINDOW && n >= Math.min(m, HARM_WINDOW))) continue;
    const verts = line.slice(m - n), run = runOf(M, verts);
    // the window without its last vertex, counted with the whole window's tolerance
    const h0 = harmonicCount(run.P.slice(0, n - 1), run.tol);
    if (h0.K < 0) continue;
    const w0 = wayOn(h0.fit), last = sub(run.P[n - 1], run.P[n - 2]), L = Math.hypot(...last);
    if (!w0 || !(L > 0) || angle(last, w0.chord(L)) > HARM_ON_DEG) return null;
    const h = harmonicCount(run.P, run.tol, HARM_MAX, h0.K);
    if (h.K < 0) continue;
    const w = wayOn(h.fit);
    if (!w) return null;
    return { harm: { K: h.K, n, res: h.res, T: w.T, chord: w.chord } };
  }
  return null;
}
// a tie settled by harmonics: of `pool` (candidates at the end of `line`), the one whose window (the line's last
// vertices, the candidate and its way ahead) needs fewest harmonics, or clearly the least residual at the same count;
// { c, info } or null when none is clearly so
function byHarmonics(M, line, edges, pool, opts) {
  const keep = HARM_WINDOW - 1 - HARM_LOOK;
  const tail = line.slice(-keep), tailE = edges.slice(-keep);
  const ways = pool.map((c) => {
    const l = [...tail, c.w], e = [...tailE, c.e];
    for (let s = 0; s < HARM_LOOK; s++) {
      if (M.creaseV[l[l.length - 1]] === 1) break;
      const r = choose(M, l, e, NO_HARM);
      if (r.stop || l.includes(r.w)) break;
      l.push(r.w); e.push(r.e);
    }
    return { c, l, look: l.length - tail.length - 1 };
  });
  // the same number of vertices for each: the shortest way ahead (on request, `harmonicDead: 'lose'`, the longest, a
  // way ending before it not describable); too few to count a straight line by, no opinion
  const dead = opts?.harmonicDead === 'lose';
  const look = dead ? Math.max(...ways.map((x) => x.look)) : Math.min(...ways.map((x) => x.look));
  for (const back of [tail.length, 6, 2]) {
    if (back > tail.length || back + 1 + look < harmonicLeast(0)) continue;
    const runs = ways.map((x) => runOf(M, x.l.slice(tail.length - back, tail.length + 1 + look)));
    // the line's own vertices alone, at the loosest of the windows' tolerances: no window needs fewer harmonics, and
    // none is describable when they are not
    const own = harmonicCount(runs[0].P.slice(0, back), Math.max(...runs.map((r) => r.tol)));
    if (back >= 3 && own.K < 0) continue;
    // each counted from there, up to the fewest harmonics found so far (needing more, it has lost)
    let most = HARM_MAX;
    const counted = ways.map((x, i) => {
      if (x.look < look) return { ...x, K: Infinity, res: Infinity, n: 0, tol: 0 };
      const { P, tol } = runs[i], verts = P;
      const h = harmonicCount(P, tol, most, Math.max(0, own.K));
      if (h.K >= 0) most = h.K;
      return { ...x, K: h.K < 0 ? Infinity : h.K, res: h.res, n: verts.length, tol };
    });
    counted.sort((a, b) => a.K - b.K || a.res - b.res);
    const [b0, b1] = counted;
    if (b0.K === Infinity) continue;
    const info = { K: b0.K, n: b0.n, res: b0.res, look };
    const floor = HARM_SETTLED * b0.tol;
    if (b0.K < b1.K || Math.max(b0.res, floor) <= HARM_MARGIN * Math.max(b1.res, floor)) return { c: b0.c, info };
    break;
  }
  // the count does not say: the way whose harmonics are lowest, when it has LOW_LOOK edges ahead to show them (`low`: false on
  // request, not)
  if (opts?.low === false || tail.length > 2 || look < LOW_LOOK) return null;
  const low = ways.map((x) => ({ c: x.c, w: wiggle(runOf(M, x.l.slice(0, tail.length + 1 + look)).P) })).sort((a, b) => a.w - b.w);
  return low[0].w < LOW_MARGIN * low[1].w ? { c: low[0].c, info: { K: -1, n: tail.length + 1 + look, res: low[0].w, look } } : null;
}

// the line's fold: the mean of its last FOLD_COUNT known folds (-1: none known)
function lineFold(M, edges) {
  let s = 0, k = 0;
  for (let i = edges.length - 1; i >= 0 && k < FOLD_COUNT; i--) { const f = edges[i] >= 0 ? M.fold[edges[i]] : -1; if (f >= 0) { s += f; k++; } }
  return k ? s / k : -1;
}

// ── tracking ────────────────────────────────────────────────────────────────
// One step's choice at the end of `line` (its edges `edges`): { e, w } the edge taken and its far vertex, or { stop }
// with the reason. Exported for the tests (`cands` the candidates weighed, `by` what settled it).
// Harmonics: a first step (two vertices, no curve known: every way within its limit is open) with two ways or more
// goes to the one whose way ahead needs fewest harmonics with the line, when one clearly does (`by: 'harmonics'`,
// `harm`: its count K, window n, residual res, the edges ahead look), or whose harmonics are clearly the lowest (`by: 'low
// harmonics'`: K -1, `res` how much it wiggles; `opts.low: false`, not); else, and at every later step, as without
// harmonics. `opts`: { harmonic: false } chooses without them; `harmonicB`: where they weigh in, 'first' (the
// default), 'after' (also near ties the fold does not settle) or 'before' (also every near tie, before the fold);
// `harmonicA: true` measures the deviations at an end with no line or circle known from the harmonic curve's way on
// (`harm` then says its count). The defaults are the ones that measured best against true borders (ci/seam-check.sh).
export function choose(M, line, edges, opts) {
  const harm = opts?.harmonic !== false;
  const order = opts?.harmonicB ?? 'first';
  if (harm) stats.steps++;
  const m = line.length, v = line[m - 1], u = line[m - 2];
  let fit = fitEnd(M, line);
  // no piece known at the end (on request): the harmonic curve's way on, where the window is describable
  let way = null;
  if (harm && opts?.harmonicA === true && fit.open) {
    way = harmonicWay(M, line);
    if (way) fit = way;
  }
  const limit = fit.first ? DEV_FIRST_DEG : DEV_MAX_DEG;
  const lf = lineFold(M, edges);
  const cands = [];
  for (let i = M.vstart[v]; i < M.vstart[v + 1]; i++) {
    const e = M.vedge[i], w = other(M, e, v);
    if (w === u) continue;
    const L = dist(M, v, w);
    if (!(L > 0)) continue;
    const dir = [M.vx[3 * w] - M.vx[3 * v], M.vx[3 * w + 1] - M.vx[3 * v + 1], M.vx[3 * w + 2] - M.vx[3 * v + 2]];
    const dev = deviation(M, fit, u, v, dir, L);
    const f = M.fold[e];
    cands.push({ e, w, L, dev, fd: f >= 0 && lf >= 0 ? Math.abs(f - lf) : null });
  }
  cands.sort((a, b) => a.dev - b.dev);
  const hw = way ? { K: way.harm.K, n: way.harm.n, res: way.harm.res } : undefined;
  const out = (c, by) => ({ e: c.e, w: c.w, cands, by, harm: hw });
  if (!cands.length || cands[0].dev > limit) return { stop: 'none', cands, harm: hw };
  const best = cands[0];
  // the candidates the curve does not tell apart: within the limit and near the best one
  const near = cands.filter((c) => c.dev <= limit && c.dev <= TIE_RATIO * best.dev + TIE_DEG);
  // harmonics: a first step's ways within its limit, or a tie
  const pool = fit.first ? cands.filter((c) => c.dev <= limit) : near;
  const harmonics = () => {
    const h = byHarmonics(M, line, edges, pool, opts);
    return h ? { e: h.c.e, w: h.c.w, cands, by: h.info.K < 0 ? 'low harmonics' : 'harmonics', harm: h.info } : null;
  };
  // where harmonics weigh in: 'before' the fold, 'after' it (a first step's ways within its limit but not near ties:
  // before), 'first' as 'after' but on first steps alone
  const useB = harm && order && pool.length > 1 && (order !== 'first' || fit.first);
  if (useB && (order === 'before' || near.length === 1)) { const h = harmonics(); if (h) return h; }
  if (near.length === 1) return out(best);
  // a line or circle its vertices have shown, and just one edge on it: that one, however it folds (a border's fold may change along
  // it, as where a cylinder meets a sphere; `curveFirst`: false on request, the fold is asked first)
  const known = !fit.first && !fit.open && !fit.joined && !fit.harm;
  if (opts?.curveFirst !== false && known && best.dev <= ON_CURVE_DEG && near[1].dev > ON_CURVE_DEG) return out(best, 'on the curve');
  // near ties: the edge folding most like the line, when that is clear
  const foldTie = Math.max(FOLD_NOISE_DEG, FOLD_TIE_FRAC * Math.max(lf, 0));
  let tied = near;
  if (near.every((c) => c.fd !== null)) {
    const byFold = [...near].sort((a, b) => a.fd - b.fd);
    if (byFold[1].fd - byFold[0].fd >= foldTie) return out(byFold[0], 'fold');
    tied = byFold.filter((c) => c.fd - byFold[0].fd < foldTie);
    if (tied.length === 1) return out(tied[0], 'fold');
  }
  if (useB && order !== 'before') { const h = harmonics(); if (h) return h; }
  // still tied: on the curve, the nearest vertex along it; one on it and the others off, that one
  const on = tied.filter((c) => c.dev <= ON_CURVE_DEG);
  if (on.length >= 1 && (on.length === tied.length || on.length === 1)) {
    const pick = on.reduce((a, b) => (b.L < a.L ? b : a));
    return out(pick, 'on the curve');
  }
  return { stop: 'ambiguous', cands, harm: hw };
}
// what the harmonics cost (for ci/seam-check.mjs): choices made with harmonics on, and harmonic counts run
export const stats = { steps: 0, counts: 0 };

// `line` (vertices, its end last) and `edges` (between them) extended in place from its end until it stops; `stopAt(v)`
// says why it stops at vertex v (a crease; null: it does not). The line's vertices are stamped in
// `W.line` with `mark`. Returns the reason.
function extend(M, line, edges, stopAt, mark, opts) {
  const W = work(M);
  for (let steps = 0; ; steps++) {
    const v = line[line.length - 1];
    const why = stopAt(v);
    if (why) return why;
    if (line.length > 2 && v === line[0]) return 'closed';
    if (steps > M.E) return 'guard';
    const c = choose(M, line, edges, opts);
    if (c.stop) return c.stop;
    // a vertex of its own line: the end stops there (its other end: a loop)
    if (W.line[c.w] === mark && c.w !== line[0]) { line.push(c.w); edges.push(c.e); return 'self'; }
    line.push(c.w); edges.push(c.e);
    W.line[c.w] = mark;
  }
}

// ── how high a line's harmonics are ─────────────────────────────────────────
// A run of points off its own chord, as sines along it of 1 to LOW_MAX half waves (least squares at the points): each one's
// amplitude over the run's length. The count of harmonics says how many a curve needs, not how strong the high ones are; a
// border's curve is slow, whatever its size, and leaving it is quick. So `wiggle` weighs each by its number's cube.
export const LOW_MAX = 10;
// a first step goes by it over this many edges ahead at least, to a way wiggling less than this times the next
export const LOW_LOOK = 3, LOW_MARGIN = 0.9;
export function spectrum(P) {
  const n = P.length, s = [0];
  for (let i = 1; i < n; i++) s.push(s[i - 1] + Math.hypot(...sub(P[i], P[i - 1])));
  const L = s[n - 1], K = Math.min(LOW_MAX, n - 2);
  if (K < 1 || !(L > 0)) return [];
  const A = new Float64Array(K * K), B = [0, 1, 2].map(() => new Float64Array(K)), chord = sub(P[n - 1], P[0]);
  for (let i = 1; i < n - 1; i++) {
    const u = s[i] / L, w = (s[i + 1] - s[i - 1]) / (2 * L), off = sub(P[i], P[0]).map((x, k) => (x - u * chord[k]) / L);
    const b = Array.from({ length: K }, (_, k) => Math.sin((k + 1) * Math.PI * u));
    for (let j = 0; j < K; j++) {
      for (let k = 0; k < K; k++) A[j * K + k] += w * b[j] * b[k];
      for (let k = 0; k < 3; k++) B[k][j] += w * b[j] * off[k];
    }
  }
  // points unevenly apart may leave some of the waves untold: those stay small
  for (let j = 0; j < K; j++) A[j * K + j] += 1e-4;
  const C = B.map((y) => solveDense(Float64Array.from(A), y, K));
  return C.every(Boolean) ? Array.from({ length: K }, (_, j) => Math.hypot(C[0][j], C[1][j], C[2][j])) : [];
}
export const wiggle = (P) => Math.hypot(...spectrum(P).map((x, k) => (k + 1) ** 3 * x));
// ── where a border ends ─────────────────────────────────────────────────────
// A mesher cuts one border's curve evenly and the next one's by its own measure, so a line that runs on smoothly past its border's
// end most often shows it by the length of its edges: one LEAP times as long or as short as the LEAP_RUN before it, themselves alike
// (within LEAP_EVEN). Past edge `from`, the line's last base edge that way; the run before may reach back over it, for the line's
// other side shows the border's measure as well (`leapOver`: false on request, not: the leaps just past the base edge go unseen).
// A border's own curve may be cut once more, at a vertex the facets beside it needed, or end in what its even edges left over. So a
// short edge is no leap where it is but a scrap of the border (`leapScrap`: false on request, every short edge is one): fewer than
// LEAP_RUN short edges, and past them the line back at its length, or at a crease, having folded to the last as it did.
export const LEAP = 4, LEAP_RUN = 3, LEAP_EVEN = 1.5;
function leap(M, line, edges, from, times, why, opts) {
  const L = edges.map((_, i) => dist(M, line[i], line[i + 1])), n = L.length;
  const scrap = (i, lo, hi) => {
    let k = i;
    while (k < n && L[k] <= lo / times) k++;
    if (k - i >= LEAP_RUN) return false;
    if (k < n) return L[k] < times * hi;
    const f = lineFold(M, edges.slice(0, i)), alike = Math.max(FOLD_NOISE_DEG, FOLD_TIE_FRAC * f);
    return why === 'crease' && edges.slice(i).every((e) => Math.abs(M.fold[e] - f) <= alike);
  };
  for (let i = Math.max(LEAP_RUN, from + (opts?.leapOver === false ? LEAP_RUN : 1)); i < n; i++) {
    const run = L.slice(i - LEAP_RUN, i), lo = Math.min(...run), hi = Math.max(...run);
    if (hi > LEAP_EVEN * lo) continue;
    if (L[i] >= times * hi || (L[i] <= lo / times && (opts?.leapScrap === false || !scrap(i, lo, hi)))) return i;
  }
  return n;
}

// ── routing ─────────────────────────────────────────────────────────────────
// The cheapest way from vertex a to vertex b over the mesh's edges ({ verts: a..b, cost }), or null: a shortest-path search over
// directed edges, the cost as said at FOLD_COST; `ref` the line's fold (-1: not known, no fold cost), `inDir` the
// direction the line arrives at a in (null: none, no turning cost for the first edge), `blocked(v)` a vertex the route
// may not pass through (it may start or end on one).
export function route(M, a, b, ref, inDir, blocked) {
  if (a === b) return { verts: [a], cost: 0 };
  const W = work(M), vx = M.vx;
  const reach = ROUTE_REACH * dist(M, a, b) + ROUTE_SLACK * M.meanLen;
  W.stamp++;
  const st = W.stamp;
  // within the ellipse: stamped as tested (block = st: in, -st: out)
  const inside = (v) => {
    if (W.block[v] === st) return true;
    if (W.block[v] === -st) return false;
    const ok = dist(M, v, a) + dist(M, v, b) <= reach;
    W.block[v] = ok ? st : -st;
    return ok;
  };
  const floor = Math.max(ref, FOLD_FLOOR_DEG);
  const edgeCost = (e, L) => {
    if (ref < 0) return L;
    const f = M.fold[e];
    const unlike = f < 0 ? 0.5 : Math.min(1, Math.abs(f - ref) / floor);
    return L * (1 + FOLD_COST * unlike);
  };
  const turn = (d0, d1) => (d0 ? TURN_COST * M.meanLen * angle(d0, d1) / DEG : 0);
  const dirOf = (p, q) => { const d = [vx[3 * q] - vx[3 * p], vx[3 * q + 1] - vx[3 * p + 1], vx[3 * q + 2] - vx[3 * p + 2]], l = Math.hypot(...d) || 1; return d.map((x) => x / l); };
  // directed edge s = 2e + (0: ea to eb, 1: eb to ea); a binary heap of [cost, s]
  const heapC = [], heapS = [], touched = [];
  const push = (c, s) => {
    let i = heapC.length; heapC.push(c); heapS.push(s);
    while (i > 0) { const p = (i - 1) >> 1; if (heapC[p] <= c) break; heapC[i] = heapC[p]; heapS[i] = heapS[p]; i = p; }
    heapC[i] = c; heapS[i] = s;
  };
  const pop = () => {
    const c = heapC[0], s = heapS[0], lc = heapC.pop(), ls = heapS.pop();
    if (heapC.length) {
      let i = 0;
      for (;;) {
        const l = 2 * i + 1, r = l + 1;
        let m = i, mc = lc;
        if (l < heapC.length && heapC[l] < mc) { m = l; mc = heapC[l]; }
        if (r < heapC.length && heapC[r] < mc) { m = r; mc = heapC[r]; }
        if (m === i) break;
        heapC[i] = heapC[m]; heapS[i] = heapS[m]; i = m;
      }
      heapC[i] = lc; heapS[i] = ls;
    }
    return [c, s];
  };
  const head = (s) => (s & 1 ? M.ea[s >> 1] : M.eb[s >> 1]);
  const tail = (s) => (s & 1 ? M.eb[s >> 1] : M.ea[s >> 1]);
  const relax = (s, c, from) => {
    if (W.seen[s] !== st) { W.seen[s] = st; W.cost[s] = Infinity; touched.push(s); }
    if (c < W.cost[s]) { W.cost[s] = c; W.prev[s] = from; push(c, s); }
  };
  for (let i = M.vstart[a]; i < M.vstart[a + 1]; i++) {
    const e = M.vedge[i], w = other(M, e, a);
    if (!inside(w)) continue;
    const s = 2 * e + (M.ea[e] === a ? 0 : 1), L = dist(M, a, w);
    relax(s, edgeCost(e, L) + turn(inDir, dirOf(a, w)), -1);
  }
  let found = -1, states = 0;
  while (heapC.length) {
    const [c, s] = pop();
    if (c > W.cost[s]) continue;
    const v = head(s);
    if (v === b) { found = s; break; }
    if (++states > ROUTE_STATES) break;
    if (blocked(v)) continue;
    const d0 = dirOf(tail(s), v);
    for (let i = M.vstart[v]; i < M.vstart[v + 1]; i++) {
      const e = M.vedge[i];
      if (e === s >> 1) continue;
      const w = other(M, e, v);
      if (w === a || !inside(w)) continue;
      const L = dist(M, v, w);
      relax(2 * e + (M.ea[e] === v ? 0 : 1), c + edgeCost(e, L) + turn(d0, dirOf(v, w)), s);
    }
  }
  if (found < 0) return null;
  const out = [];
  for (let s = found; s >= 0; s = W.prev[s]) out.push(head(s));
  out.push(a);
  return { verts: out.reverse(), cost: W.cost[found] };
}

// ── the lines ───────────────────────────────────────────────────────────────
// A line runs through its base edges in order, each of them an edge of the line itself (not a vertex it passes: the
// line takes that very edge), routed from the end of one to the start of the next, and is tracked on past its last
// base edge (forward) and back past its first (backward), each end until its own stop. One base edge is a line already:
// it is tracked both ways from it. A stop flag makes a base edge an end: the line is not tracked back past a flagged
// first one, nor on past a flagged last one; a flag on a base edge between two others has no effect (said: `idle`).
// An end that comes to a vertex of its own line stops there ('closed' at the line's other end, 'self' elsewhere); a
// route never passes a vertex of its line twice (`crossing`: where the base edges would force it).
// Which way a base edge is run: the first two, the way round of each that makes the route between them cheapest (the
// turn into the second counted); each one after, the cheaper end to come to it at.
// Every line of `model` ({ lines: [{ id, bases: [{ e, stop }] }] }) as it runs on mesh M: its routes (each avoiding the
// creases and its own line), then its tracked ends (each stopping at a crease or its own line). The lines do not know
// of each other: one crosses another and runs along it freely. A pure function of the model: the same model, the same
// lines. `opts` goes to each step's choice (choose): { harmonic: false } tracks without harmonics; `leap`, `leapOver`,
// `leapScrap`: where a line ends (leap); { along: false } joins base edges by the cheapest route always.
// Each line: { id, verts, edges (-1 where two base edges could not be joined), bases (each base edge's index in
// edges), ends ([the backward end, the forward end]: { reason, at }; 'stop' at a flagged base edge), length, idle (the
// flagged base edges between two others), broken (the base edges not joined to the next one: their index), crossing
// (the base edges the next one could not be come to without crossing the line) }.
export function solve(M, model, opts) {
  const W = work(M);
  const out = [];
  const stopAt = (v) => (M.creaseV[v] === 1 ? 'crease' : null);
  const dir = (p, q) => unit(sub(vp(M, q), vp(M, p)));
  for (const l of model.lines ?? []) {
    const ways = l.bases.slice(1).map((b, k) => (opts?.along === false ? null : along(M, l.bases[k].e, b.e, opts)));
    W.stamp++;
    const own = W.stamp;
    const all = l.bases, line = [], edges = [], bases = [], broken = [], crossing = [];
    // the way from the line's end `from` (arriving in direction `inDir`) to base edge e entered at its end `tail`:
    // { verts, cost } with the turn into the edge counted, or null
    const way = (from, inDir, e, tail, ref) => {
      const head = other(M, e, tail);
      if (W.line[head] === own || (tail !== from && W.line[tail] === own)) return null;
      const r = route(M, from, tail, ref, inDir, (v) => M.creaseV[v] === 1 || W.line[v] === own || v === head);
      if (!r) return null;
      const n = r.verts.length, last = n >= 2 ? dir(r.verts[n - 2], r.verts[n - 1]) : inDir;
      return { verts: r.verts, cost: r.cost + TURN_COST * M.meanLen * angle(last, dir(tail, head)) / DEG, head };
    };
    const take = (w, e) => {
      for (let q = 1; q < w.verts.length; q++) { edges.push(edgeBetween(M, w.verts[q - 1], w.verts[q])); line.push(w.verts[q]); W.line[w.verts[q]] = own; }
      bases.push(edges.length); edges.push(e); line.push(w.head); W.line[w.head] = own;
    };
    // the first base edge: from its first vertex to its second, unless the second base edge is nearer the other way
    const e0 = all[0].e;
    let a0 = M.ea[e0], b0 = M.eb[e0], first = null;
    if (ways[0]) {
      const v = ways[0], n = v.length;
      a0 = v[0]; b0 = v[1];
      first = { w: { verts: v.slice(1, n - 1), head: v[n - 1] } };
    } else if (all.length > 1) {
      const e1 = all[1].e, ref = lineFold(M, [e0]);
      W.line[a0] = W.line[b0] = own;
      for (const [t0, h0] of [[a0, b0], [b0, a0]]) for (const t1 of [M.ea[e1], M.eb[e1]]) {
        const w = way(h0, dir(t0, h0), e1, t1, ref);
        if (w && (!first || w.cost < first.w.cost)) first = { t0, h0, w };
      }
      if (first) { a0 = first.t0; b0 = first.h0; }
    }
    line.push(a0, b0); edges.push(e0); bases.push(0);
    W.line[a0] = W.line[b0] = own;
    for (let k = 1; k < all.length; k++) {
      const e = all[k].e, m = line.length, from = line[m - 1];
      let best = k === 1 ? first?.w ?? null : null;
      const v = k > 1 ? ways[k - 1] : null;
      if (v && v[1] === from && v[0] === line[m - 2] && v.slice(2).every((x) => W.line[x] !== own)) best = { verts: v.slice(1, -1), head: v[v.length - 1] };
      else if (k > 1) {
        const ref = lineFold(M, edges), inDir = dir(line[m - 2], from);
        for (const t of [M.ea[e], M.eb[e]]) { const w = way(from, inDir, e, t, ref); if (w && (!best || w.cost < best.cost)) best = w; }
      }
      if (best) { take(best, e); continue; }
      // not joined: the edge put after a gap, as it lies (a vertex of it on the line already: it would cross it)
      const ea = M.ea[e], eb = M.eb[e];
      ((W.line[ea] === own && ea !== from) || (W.line[eb] === own && eb !== from) ? crossing : broken).push(k - 1);
      edges.push(-1); line.push(ea); bases.push(edges.length); edges.push(e); line.push(eb);
      W.line[ea] = W.line[eb] = own;
    }
    const idle = [];
    all.forEach((p, k) => { if (p.stop && k > 0 && k < all.length - 1) idle.push(k); });
    const stopFirst = all[0].stop, stopLast = all[all.length - 1].stop;
    // a base edge alone: the edges either side of it that lie with it on one line or circle, when just one pair does
    if (line.length === 2 && !stopFirst && !stopLast) {
      const pair = seedPair(M, line[0], line[1]);
      if (pair) {
        line.unshift(pair.p); edges.unshift(pair.ep); bases[0] = 1;
        line.push(pair.q); edges.push(pair.eq);
        W.line[pair.p] = W.line[pair.q] = own;
      }
    }
    // the tracked ends: first the one with the straighter way on (a base edge alone says nothing of the curve: the end
    // tracked second has the first one's vertices to fit it to), whichever way round the edge lies
    const flip = () => { line.reverse(); edges.reverse(); };
    const ahead = (stop) => { if (stop) return Infinity; const c = choose(M, line, edges, opts); return c.stop ? Infinity : c.cands.find((x) => x.e === c.e).dev; };
    const devFwd = ahead(stopLast);
    flip();
    const backFirst = ahead(stopFirst) < devFwd;
    let fwd, back, shift;
    if (backFirst) {
      const n = line.length;
      back = stopFirst ? 'stop' : extend(M, line, edges, stopAt, own, opts);
      shift = line.length - n;
      flip();
      fwd = stopLast ? 'stop' : extend(M, line, edges, stopAt, own, opts);
    } else {
      flip();
      fwd = stopLast ? 'stop' : extend(M, line, edges, stopAt, own, opts);
      const n = line.length;
      flip();
      back = stopFirst ? 'stop' : extend(M, line, edges, stopAt, own, opts);
      shift = line.length - n;
      flip();
    }
    // each tracked end taken back to where the edges' length leaps, but for a line that closed on itself (`leap`: 0 on request, not)
    const times = opts?.leap ?? LEAP;
    if (times && fwd !== 'closed' && back !== 'closed') {
      const trim = (base, why) => { const n = leap(M, line, edges, base, times, why, opts); if (n >= edges.length) return false; edges.length = n; line.length = n + 1; return true; };
      if (!stopLast && trim(bases[bases.length - 1] + shift, fwd)) fwd = 'leap';
      flip();
      const n = edges.length;
      if (!stopFirst && trim(n - 1 - (bases[0] + shift), back)) { back = 'leap'; shift -= n - edges.length; }
      flip();
    }
    // (shift: the backward end's edges come before the first base edge)
    let length = 0;
    for (let k = 1; k < line.length; k++) length += dist(M, line[k - 1], line[k]);
    out.push({ id: l.id, verts: line, edges, bases: bases.map((p) => p + shift), ends: [{ reason: back, at: line[0] }, { reason: fwd, at: line[line.length - 1] }], length, idle, broken, crossing });
  }
  return out;
}
// The way from base edge e to base edge f as the line tracked from either alone runs (e's first vertex to f's last), or null: when
// neither comes to the other, or it strays farther than a route may (ROUTE_REACH). A click on a line, or past where it ended, so adds
// to it and leaves it as it ran; the route is for the edges tracking does not come to.
function along(M, e, f, opts) {
  if (e === f) return null;
  for (const from of [e, f]) {
    const r = solve(M, { lines: [{ id: 0, bases: [{ e: from, stop: false }] }] }, { ...opts, leap: 0 })[0], i = r.edges.indexOf(e), j = r.edges.indexOf(f);
    if (i < 0 || j < 0) continue;
    const v = i < j ? r.verts.slice(i, j + 2) : r.verts.slice(j, i + 2).reverse(), a = v[1], b = v[v.length - 2];
    const reach = ROUTE_REACH * dist(M, a, b) + ROUTE_SLACK * M.meanLen;
    if (new Set(v).size === v.length && v.every((x) => dist(M, x, a) + dist(M, x, b) <= reach)) return v;
  }
  return null;
}
// The one way on from both ends of edge a-b at once: the vertices p before a and q after b (each within DEV_FIRST_DEG
// of the edge's direction, neither end at a crease) such that p, a, b, q lie on one straight line or one circle; null
// when no pair does, or more than one (the edge alone then, an end at a time)
function seedPair(M, a, b) {
  if (M.creaseV[a] === 1 || M.creaseV[b] === 1) return null;
  const d = unit(sub(vp(M, b), vp(M, a)));
  const round = (v, from, sign) => {
    const out = [];
    for (let i = M.vstart[v]; i < M.vstart[v + 1]; i++) {
      const e = M.vedge[i], w = other(M, e, v);
      if (w !== from && angle(sub(vp(M, w), vp(M, v)).map((x) => sign * x), d) <= DEV_FIRST_DEG) out.push([w, e]);
    }
    return out;
  };
  let found = null;
  for (const [p, ep] of round(a, b, -1)) for (const [q, eq] of round(b, a, 1)) {
    if (p === q || !fitThrough(M, [p, a, b, q], 0, 3)) continue;
    if (found) return null;
    found = { p, ep, q, eq };
  }
  return found;
}
const vp = (M, v) => [M.vx[3 * v], M.vx[3 * v + 1], M.vx[3 * v + 2]];
const unit = (a) => { const l = Math.hypot(...a) || 1; return a.map((x) => x / l); };

// where a new base edge e goes among a line's base edges (`res`: the line as solve gave it): where it lies along the
// line as it runs now. An edge of the line: among the base edges either side of it. Any other: where the line's vertex
// nearest its middle lies. Its index in the base edges (0: before the first; bases.length: after the last)
export function placeOf(M, res, e) {
  const { verts, edges, bases } = res;
  let at = edges.indexOf(e);
  if (at < 0) {
    const mid = vp(M, M.ea[e]).map((x, i) => (x + M.vx[3 * M.eb[e] + i]) / 2);
    let near = Infinity, v = 0;
    for (let i = 0; i < verts.length; i++) { const d = distTo(M, verts[i], mid); if (d < near) { near = d; v = i; } }
    // vertex v lies after the edges before it: edge i runs from vertex i to vertex i + 1
    at = v - 0.5;
  }
  let k = 0;
  while (k < bases.length && bases[k] < at) k++;
  return k;
}

// the line's edges as barriers between facets: each { edge, facets: [f0, f1, ...], sides: [s0, s1, ...] } (a facet's side
// k runs from its corner k to corner k+1)
export function edgeFacets(M, e) {
  const facets = [], sides = [];
  for (let k = 0; k < Math.min(2, M.ecount[e]); k++) { facets.push(M.ef[2 * e + k]); sides.push(M.es[2 * e + k]); }
  for (const [f, s] of M.extra.get(e) ?? []) { facets.push(f); sides.push(s); }
  return { edge: e, facets, sides };
}

// the regions' borders on mesh `M` (readMesh's): its edges between facets of unlike `owner` (a number a facet; `none`: in
// no region), and a region's edges of one facet, as segments (six numbers each), each edge once. Of more than two facets
// (bodies lying on each other) it is none where each region on one side of it goes on on the other, as two bodies' own
// regions do on a wall they share; nor, as any edge, where all of them have one owner, however many run it each way
export function regionBorders(M, owner, none) {
  const first = new Int32Array(M.E).fill(-1), on = new Uint8Array(M.E);
  for (let c = 0; c < 3 * M.n; c++) {
    const e = M.fedge[c], f = Math.floor(c / 3);
    if (e < 0) continue;
    if (first[e] < 0) first[e] = f;
    else if (owner[f] !== owner[first[e]]) on[e] = 1;
  }
  for (const e of M.extra.keys()) {
    if (!on[e]) continue;
    const { facets, sides } = edgeFacets(M, e), by = [[], []];
    facets.forEach((f, i) => by[M.corner[3 * f + sides[i]] === M.ea[e] ? 0 : 1].push(owner[f]));
    const [ahead, back] = by.map((of) => of.sort((a, b) => a - b).join());
    on[e] = ahead === back ? 0 : 1;
  }
  const seg = [];
  for (let e = 0; e < M.E; e++) {
    if (!on[e] && !(M.ecount[e] === 1 && owner[first[e]] !== none)) continue;
    for (const v of [M.ea[e], M.eb[e]]) seg.push(M.vx[3 * v], M.vx[3 * v + 1], M.vx[3 * v + 2]);
  }
  return new Float32Array(seg);
}
