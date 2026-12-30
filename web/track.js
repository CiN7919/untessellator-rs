// Seam lines found, not drawn (experimental, what Barriers suggests): the fronts (untessellator_core::waves) say where a border surely
// is, the seam tracker (seam.js) runs on from there, and a line stays that the fronts bear out along enough of it. No page, no
// three.js: plain data in and out, so that Node imports it too.
import { FOLD_COST, FOLD_FLOOR_DEG, TURN_COST, edgeBetween, solve } from './seam.js';

// the share of a line's length the fronts were stopped at, for it to stay
export const BORNE = 0.2;
// and the share that keeps it wherever it ends: one borne out less must end well at both ends (settled)
export const SURE = 0.8;
// how far a loose end is joined, by its line's length
export const REACH = 0.2;
// a border shows across it: the line folds this many times as much as the edges beside it (FOLD_LEAST degrees at the least), or the
// surface bends this unlike on its two sides (0 alike, 1 one side flat or bent the other way)
export const OUT = 3, UNLIKE = 0.3;
const FOLD_LEAST = 0.05;
// a side's bend is told from the facets this many steps from the edge, no farther along it than this many of its lengths
const BEND_STEPS = 3, BEND_ALONG = 2.5;
// the tracker run on past a leap of the edges' length: what is kept is judged by its ends, and cut there most end in a face
const WHOLE = { leap: 0, low: false };
// the lines started, at most
export const LINES_MAX = 1500;

// the fronts' edges on the mesh as seam.js reads it (`M`): by its edge, the row of `rows` (`stride` numbers each, the first six
// the edge's two ends, in the mesh's coordinates); -1 where none
export function matched(M, rows, stride) {
  const f = new Float32Array(3), u = new Uint32Array(f.buffer), at = new Map();
  const key = (a, o) => { for (let k = 0; k < 3; k++) f[k] = a[o + k] === 0 ? 0 : a[o + k]; return `${u[0]},${u[1]},${u[2]}`; };
  for (let v = 0; v < M.V; v++) at.set(key(M.vx, 3 * v), v);
  const of = new Int32Array(M.E).fill(-1);
  for (let i = 0; i < rows.length / stride; i++) {
    const a = at.get(key(rows, stride * i)), b = at.get(key(rows, stride * i + 3));
    const e = a === undefined || b === undefined ? -1 : edgeBetween(M, a, b);
    if (e >= 0) of[e] = i;
  }
  return of;
}

// The lines: from each edge the fronts were stopped at that no line before it ran along, the surest first, tracked both ways.
// `row(e)`: of M's edge e, { i (its row), crease, front (whether the fronts were stopped there), score, length }, or null.
// Each line: { edges (rows, creases left out), start (the row it began at), length, share (of it, the fronts'), kept, ends (why
// it stopped at each: seam.js's REASONS), loose (for each end, whether it lies in the midst of a face; once settled), borne (its
// share is enough, and a border shows across it), joined (not kept by itself, but its loose ends come to a border over the edges `ways`), whole (M's own edges it runs over, in order, those of `ways` at its ends) }.
export function lines(...given) {
  const all = tracking(...given);
  for (;;) { const step = all.next(); if (step.done) return step.value; }
}
// the same a line at a time, for a page that is not to stand still meanwhile: gives { done, of } (starts) after each, the lines in the end
export function* tracking(M, row, least = BORNE, sure = SURE, reach = REACH, how = WHOLE, out = OUT, unlike = UNLIKE) {
  const starts = [];
  for (let e = 0; e < M.E; e++) { const r = M.crease[e] ? null : row(e); if (r?.front && !r.crease) starts.push([e, r]); }
  starts.sort((a, b) => b[1].score - a[1].score || b[1].length - a[1].length);
  const run = new Set(), all = [];
  for (const [k, [e, r]] of starts.entries()) {
    if (run.has(e)) continue;
    if (all.length >= LINES_MAX) break;
    const l = solve(M, { lines: [{ id: 0, bases: [{ e, stop: false }] }] }, how)[0], edges = [];
    let length = 0, front = 0;
    for (const x of l.edges) {
      const q = x >= 0 ? row(x) : null;
      if (!q || q.crease) continue;
      run.add(x);
      edges.push(q.i);
      length += q.length;
      if (q.front) front += q.length;
    }
    const share = length > 0 ? front / length : 0;
    const borne = share >= least && shows(M, l.edges.filter((x) => x >= 0 && !M.crease[x]), out, unlike);
    all.push({ edges, start: r.i, length, share, borne, kept: borne, joined: false, ways: [], ends: l.ends.map((x) => x.reason), verts: l.verts, path: new Set(l.edges), tips: [l.edges[0], l.edges[l.edges.length - 1]], way: l.edges });
    yield { done: k + 1, of: starts.length };
  }
  settled(M, all, sure);
  join(M, all, reach);
  return all.map(({ verts, path, tips, to, way, ...l }) => ({ ...l, whole: l.joined ? [...to[0].edges, ...way, ...[...to[1].edges].reverse()] : way, ways: l.ways.map((e) => row(e)).filter((q) => q && !q.crease).map((q) => q.i) }));
}

// Whether a border shows across the line of edges E: a mesh's own rows of edges run as smoothly as a border, but fold like the rows
// beside them and lie on one surface. (A row within BEND_STEPS facets of a border sees the border's bend too.)
const median = (a) => (a.length ? a.sort((x, y) => x - y)[a.length >> 1] : NaN);
export function shows(M, E, out = OUT, unlike = UNLIKE) {
  const own = new Set(E), beside = [];
  for (const v of new Set(E.flatMap((e) => [M.ea[e], M.eb[e]]))) for (let i = M.vstart[v]; i < M.vstart[v + 1]; i++) { const e = M.vedge[i]; if (!own.has(e) && !M.crease[e]) beside.push(Math.abs(M.fold[e])); }
  if (median(E.map((e) => Math.abs(M.fold[e]))) >= out * ((median(beside) || 0) + FOLD_LEAST)) return true;
  const two = E.map((e) => [bend(M, e, 0), bend(M, e, 1)]).filter((b) => b.every(Number.isFinite));
  return median(two.map(([a, b]) => Math.abs(a - b) / (Math.abs(a) + Math.abs(b) + 1e-9))) >= unlike;
}
// How the surface bends away from edge e on its side k (radians a length, square to the edge; NaN where nothing shows): the turn of
// the facets' normals against the way from the facet beside the edge, by least squares.
function bend(M, e, k) {
  const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2], sub = (a, b) => [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
  const P = (v) => [M.vx[3 * v], M.vx[3 * v + 1], M.vx[3 * v + 2]], normal = (f) => [M.fn[3 * f], M.fn[3 * f + 1], M.fn[3 * f + 2]];
  const middle = (f) => { const c = [0, 1, 2].map((j) => P(M.corner[3 * f + j])); return [0, 1, 2].map((i) => (c[0][i] + c[1][i] + c[2][i]) / 3); };
  const f = M.ef[2 * e + k];
  if (f < 0 || !M.fok[f]) return NaN;
  const a = P(M.ea[e]), g = sub(P(M.eb[e]), a), L = Math.hypot(...g), u = g.map((x) => x / L), n = normal(f), at = middle(f);
  let w = [n[1] * u[2] - n[2] * u[1], n[2] * u[0] - n[0] * u[2], n[0] * u[1] - n[1] * u[0]];
  const size = Math.hypot(...w) * (dot(w, sub(at, a)) > 0 ? 1 : -1);
  w = w.map((x) => x / size);
  let xx = 0, xy = 0, ring = [f];
  const seen = new Set(ring);
  for (let s = 0; s < BEND_STEPS; s++) {
    const next = [];
    for (const h of ring) for (let j = 0; j < 3; j++) {
      const x = M.fedge[3 * h + j];
      if (x < 0 || x === e || M.crease[x]) continue;
      const q = M.ef[2 * x] === h ? M.ef[2 * x + 1] : M.ef[2 * x];
      if (q < 0 || seen.has(q)) continue;
      const d = sub(middle(q), at), t = dot(d, w);
      if (t < 0 || Math.abs(dot(d, u)) > BEND_ALONG * L) continue;
      seen.add(q); next.push(q);
      const m = normal(q);
      xx += t * t; xy += t * Math.atan2(dot(m, w), dot(m, n));
    }
    ring = next;
  }
  return xx > 0 ? xy / xx : NaN;
}

// A border parts two faces: it ends at a crease, at its own start or on another border, not in the midst of a face. A line that
// does is not sure, but where the fronts bear it out nearly all along. An end on another line is one only where the two part
// there: lines running into one another along the same edges do not vouch for each other. Each line dropped may leave another's
// end loose, so until none is.
const endOf = (l, k) => l.verts[k ? l.verts.length - 1 : 0];
function settled(M, all, sure) {
  let kept = all.filter((l) => l.kept);
  for (let was = -1; was !== kept.length;) {
    was = kept.length;
    const by = through(kept);
    for (const l of all) l.loose = [0, 1].map((k) => l.ends[k] !== 'closed' && !M.creaseV[endOf(l, k)] && !by.get(endOf(l, k))?.some((o) => o !== l && !o.path.has(l.tips[k])));
    for (const l of kept) l.kept = l.share >= sure || !l.loose.some(Boolean);
    kept = kept.filter((l) => l.kept);
  }
}
// by vertex, the lines through it
function through(all) {
  const by = new Map();
  for (const l of all) for (const v of l.verts) { if (!by.has(v)) by.set(v, []); by.get(v).push(l); }
  return by;
}

// The loose ends of the lines not sure but borne out enough, JOINED: each to the crease or the line of `all` cheapest to come to
// over the mesh's edges, for `reach` times the line's own length at most, a turn and an edge folding unlike the line costing
// as in seam.js's route. A line whose ends all come to a crease, to a line sure or to one joined so itself is `joined`, and `ways`
// the edges its ends went over.
function join(M, all, reach) {
  const unsure = all.filter((l) => l.borne && !l.kept), by = through(all.filter((l) => l.borne));
  for (const l of unsure) l.to = [0, 1].map((k) => (l.loose[k] ? way(M, l, k, by, reach) : { edges: [], lines: null }));
  let left = unsure.filter((l) => l.to.every(Boolean));
  for (let was = -1; was !== left.length;) {
    was = left.length;
    const on = new Set(left);
    left = left.filter((l) => l.to.every((t) => !t.lines || t.lines.some((o) => o.kept || on.has(o))));
  }
  for (const l of left) { l.joined = true; l.ways = l.to.flatMap((t) => t.edges); }
}
// from the line's end k: { edges, lines (those come to; null: a crease) }, or null
function way(M, l, k, by, reach) {
  const P = (v) => [M.vx[3 * v], M.vx[3 * v + 1], M.vx[3 * v + 2]], from = (a, b) => { const p = P(a), q = P(b); return [q[0] - p[0], q[1] - p[1], q[2] - p[2]]; };
  const size = (d) => Math.hypot(...d), own = new Set(l.verts), n = l.verts.length;
  let long = 0, folds = 0;
  for (let i = 1; i < n; i++) long += size(from(l.verts[i - 1], l.verts[i]));
  for (const e of l.path) folds += Math.max(0, M.fold[e]);
  const fold = folds / l.path.size, mean = long / (n - 1), most = reach * long;
  const start = endOf(l, k), before = l.verts[k ? n - 2 : 1];
  // by vertex, the cheapest way there: its cost, the vertex before and the edge
  const best = new Map([[start, { cost: 0, v: before, e: -1 }]]), open = new Set([start]);
  while (open.size) {
    let v = -1;
    for (const x of open) if (v < 0 || best.get(x).cost < best.get(v).cost) v = x;
    open.delete(v);
    const at = best.get(v);
    const lines = by.get(v)?.filter((o) => o !== l && !(v === start && o.path.has(l.tips[k])));
    if (v !== start ? M.creaseV[v] || lines?.length : lines?.length) {
      const edges = [];
      for (let x = v; best.get(x).e >= 0; x = best.get(x).v) edges.push(best.get(x).e);
      return { edges, lines: M.creaseV[v] ? null : lines };
    }
    const d = from(at.v, v);
    for (let i = M.vstart[v]; i < M.vstart[v + 1]; i++) {
      const e = M.vedge[i], w = M.ea[e] === v ? M.eb[e] : M.ea[e];
      if (own.has(w)) continue;
      const g = from(v, w), L = size(g), cos = (d[0] * g[0] + d[1] * g[1] + d[2] * g[2]) / (size(d) * L);
      const unlike = Math.min(1, Math.abs(M.fold[e] - fold) / Math.max(FOLD_FLOOR_DEG, fold));
      const cost = at.cost + L * (1 + FOLD_COST * unlike) + TURN_COST * mean * Math.acos(Math.max(-1, Math.min(1, cos)));
      if (cost <= most && !(best.get(w)?.cost <= cost)) { best.set(w, { cost, v, e }); open.add(w); }
    }
  }
  return null;
}

// the vertices edges `run` of M go over, one after the other
export function verts(M, run) {
  const has = (e, v) => M.ea[e] === v || M.eb[e] === v, other = (e, v) => (M.ea[e] === v ? M.eb[e] : M.ea[e]);
  if (!run.length) return [];
  const out = [run.length > 1 && has(run[1], M.ea[run[0]]) && !has(run[1], M.eb[run[0]]) ? M.eb[run[0]] : M.ea[run[0]]];
  for (const e of run) out.push(other(e, out[out.length - 1]));
  return out;
}

// The base edges a seam drawn by hand would run over just the edges `run` from: one alone where the tracker goes that way from it by
// itself; else the two outer ones, each a stop, and between them as many as it takes. { bases, same (whether it then does) }
export function basesOf(M, run) {
  const want = new Set(run), over = (bases) => new Set(solve(M, { lines: [{ id: 0, bases }] })[0].edges);
  const same = (got) => got.size === want.size && [...want].every((e) => got.has(e));
  const one = [{ e: run[run.length >> 1], stop: false }];
  if (same(over(one))) return { bases: one, same: true };
  let at = run.length > 1 ? [0, run.length - 1] : [0];
  for (;;) {
    const bases = at.map((i) => ({ e: run[i], stop: i === 0 || i === run.length - 1 })), got = over(bases);
    if (same(got)) return { bases, same: true };
    const more = [];
    for (let k = 1; k < at.length; k++) if (at[k] - at[k - 1] > 1 && run.slice(at[k - 1] + 1, at[k]).some((e) => !got.has(e))) more.push((at[k] + at[k - 1]) >> 1);
    if (!more.length) return { bases, same: false };
    at = [...at, ...more].sort((a, b) => a - b);
  }
}
