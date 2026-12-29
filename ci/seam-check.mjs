// How well the page's seam tracker (web/seam.js) follows the true smooth borders between CAD faces: on request, never
// the gate. ci/seam-check.sh dumps the truth first (tests/gallery/seams.rs: each part's facets as the page hands them
// to readMesh, and each facet's true face); this reads it, finds the borders and tracks each from one base edge.
//
// A border: a maximal chain of mesh edges that are no crease (as readMesh marks them), whose two facets carry two
// different faces, the same pair along the chain, linked through each vertex where exactly two edges of that pair meet
// and that lies on no crease (the tracker stops at one); four edges or more; a closed chain is a loop. Left out, and
// counted: a border any of whose vertices touches a facet of no face (a freeform face, unlabelled), and label noise: a
// staircase, two vertices one after the other turning ZIG_DEG or more the opposite ways (the labels stepping across
// slivers along a tangent border or a sliver face, where no chain of edges is the border), and a fold-back, a vertex
// turning more than FOLD_BACK_DEG (an island of a few facets labelled with a surface they lie near, or a jog).
//
// Each border is tracked three times, a line of one base edge each (solve, no stop): `end-a` from its first edge,
// `end-b` from its last (a loop: the edge it was found from, and the one before it), `middle` from its middle edge. The
// two sides of the base edge are judged apart, against the border's edges from the base edge on, that way, to the
// border's end vertex (a loop: round to the base edge's other vertex). A closed line (its ends met) is a cycle: a side
// runs round it, whichever end tracked it, when that takes it along the border to its end.
//   exact          every edge the border's, to its end vertex, and no further (a loop: the line closes on it)
//   ran on         exact to the end, then further: `ran on along a border` when the first edge past the end lies
//                  between two faces itself (the line went on along another pair, past a smooth junction of three
//                  faces), `ran on into a face` when it has one face both sides
//   early          every edge the border's, but it stops before the end (`reason`, the end's stop reason)
//   wrong          it leaves the border before its end (`miss`: how far the vertex it went to lies from the border's
//                  next one, over the border's mean edge)
// `at`: how many of the border's edges the side followed before it stopped or left (ran on: how many edges past the end).
// At the step where the side went wrong, stopped early or ran on, the line as it then stood is replayed through
// choose and fitEnd (`replay`: `second`, the whole line before it, or `first`, from the base edge, whichever decides
// as the run did; `differs` when neither does): the fit the end had (`fit`: line, circle, joined, open, first), how
// choose decided (`by`: dev, fold, on the curve, stop:<why>, crease), the deviation of the edge taken and of the
// border's own next edge, that edge's rank among the candidates (0: none) and how many candidates were near ties.
//
// The assisted fixes (`--fixes`; about six minutes more over the annotated set, for its routes): a side that ran on gets
// a stop-flagged base edge at the border's end (its base edge and the border's last edge that way, flagged; that side
// judged as it runs itself), a side early or wrong one more base edge, the border's edge just past where it stopped or
// left. `fix` is the side's class on that line (`turned`: the line ran the other way round).
//
// Each border's curve, from its own vertices: `line` when a straight line holds all of them, `circle` when a circle
// does (a least-squares plane and circle), `other` else; tight (`curve`) within seam.js's fitThrough tolerance (16 x the
// coordinates' rounding, or a millionth of the border's size) and loose (`curve_loose`) within a thousandth of its size.
// Also: its edges' mean length (`rel_edge`: over the mesh's mean edge), its turning per vertex (`turn_mean`,
// `turn_max`, degrees), the curve's deviation from the line and the circle over its size, the circle's radius, and
// what its end that way is (`end_type`: a crease vertex, or a junction of three faces or more).
//
// node ci/seam-check.mjs [--sets gallery,annotated,testdata] [--name NAME] [--only id,id | --parts FILE] [--fixes]
//                        [--options JSON] [--tracker FILE] [--jobs N] [--truth DIR] [--out DIR]
//   --only: parts whose id holds one of these; --parts: the ids listed in FILE, exactly
//   --options: an object handed to solve as its third argument (solve(M, model, options)), for a tracker with options
//   --tracker: another seam.js to measure (its readMesh, solve, choose and fitEnd)
//   writes <out>/<NAME>.tsv (default target/seam-check/run.tsv: one row a side, in a fixed order, nothing timed) and
//   prints the summary
// node ci/seam-check.mjs --summary a.tsv          the summary of a run written before
// node ci/seam-check.mjs --compare a.tsv b.tsv    the class transitions from a to b, and the sides that changed

import { readFileSync, writeFileSync, existsSync, readdirSync, mkdirSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { Worker, isMainThread, parentPort, workerData } from 'node:worker_threads';
import { availableParallelism } from 'node:os';

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const NONE = 0xffffffff;
const DEG = 180 / Math.PI;
const COLUMNS = ['set', 'part', 'border', 'closed', 'kinds', 'edges', 'length', 'mean_edge', 'rel_edge', 'turn_mean',
  'turn_max', 'steps', 'curve', 'curve_loose', 'line_dev', 'circle_dev', 'radius', 'end_type', 'seed', 'side', 'expected',
  'class', 'at', 'reason', 'fit', 'by', 'dev_taken', 'dev_true', 'true_rank', 'near', 'miss', 'replay', 'fix'];
const ZIG_DEG = 20, FOLD_BACK_DEG = 90;
const CLASSES = ['exact', 'ran on along a border', 'ran on into a face', 'early', 'wrong'];

// ── geometry ────────────────────────────────────────────────────────────────
const sub = (a, b) => [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
const norm = (a) => Math.hypot(a[0], a[1], a[2]);
const angle = (a, b) => Math.atan2(norm(cross(a, b)), dot(a, b)) * DEG;

// a symmetric 3x3 matrix's eigenvectors (Jacobi), by eigenvalue ascending: [[value, vector], ...]
function eigen3(A) {
  const a = A.map((r) => r.slice()), V = [[1, 0, 0], [0, 1, 0], [0, 0, 1]];
  for (let sweep = 0; sweep < 50; sweep++) {
    const off = Math.abs(a[0][1]) + Math.abs(a[0][2]) + Math.abs(a[1][2]);
    if (off < 1e-30) break;
    for (const [p, q] of [[0, 1], [0, 2], [1, 2]]) {
      if (Math.abs(a[p][q]) < 1e-300) continue;
      const th = (a[q][q] - a[p][p]) / (2 * a[p][q]);
      const t = Math.sign(th || 1) / (Math.abs(th) + Math.sqrt(th * th + 1)), c = 1 / Math.sqrt(t * t + 1), s = t * c;
      for (let k = 0; k < 3; k++) { const x = a[k][p], y = a[k][q]; a[k][p] = c * x - s * y; a[k][q] = s * x + c * y; }
      for (let k = 0; k < 3; k++) { const x = a[p][k], y = a[q][k]; a[p][k] = c * x - s * y; a[q][k] = s * x + c * y; }
      for (let k = 0; k < 3; k++) { const x = V[k][p], y = V[k][q]; V[k][p] = c * x - s * y; V[k][q] = s * x + c * y; }
    }
  }
  return [0, 1, 2].map((i) => [a[i][i], [V[0][i], V[1][i], V[2][i]]]).sort((x, y) => x[0] - y[0]);
}

// the farthest of the points P from their least-squares line, and from their least-squares circle (its plane, then
// the circle in it: algebraic, then a few Gauss-Newton steps on the distances), with its radius
function curveFit(P) {
  const n = P.length, c = [0, 0, 0];
  for (const p of P) for (let k = 0; k < 3; k++) c[k] += p[k] / n;
  const C = [[0, 0, 0], [0, 0, 0], [0, 0, 0]];
  for (const p of P) { const d = sub(p, c); for (let i = 0; i < 3; i++) for (let j = 0; j < 3; j++) C[i][j] += d[i] * d[j]; }
  const ev = eigen3(C), dir = ev[2][1], nrm = ev[0][1], u = ev[2][1], v = ev[1][1];
  let lineDev = 0;
  for (const p of P) { const d = sub(p, c), t = dot(d, dir); lineDev = Math.max(lineDev, norm(sub(d, dir.map((x) => x * t)))); }
  // the circle in the plane through c spanned by u, v
  const Q = P.map((p) => { const d = sub(p, c); return [dot(d, u), dot(d, v), dot(d, nrm)]; });
  let scale = 0;
  for (const q of Q) scale = Math.max(scale, Math.hypot(q[0], q[1]));
  scale ||= 1;
  // algebraic: x^2 + y^2 + D x + E y + F = 0, in coordinates over `scale`
  const N = [[0, 0, 0], [0, 0, 0], [0, 0, 0]], r = [0, 0, 0];
  for (const q of Q) {
    const x = q[0] / scale, y = q[1] / scale, row = [x, y, 1], z = -(x * x + y * y);
    for (let i = 0; i < 3; i++) { r[i] += row[i] * z; for (let j = 0; j < 3; j++) N[i][j] += row[i] * row[j]; }
  }
  const sol = solve3(N, r);
  let circleDev = Infinity, radius = NaN;
  if (sol) {
    let cx = -sol[0] / 2, cy = -sol[1] / 2, R = Math.sqrt(Math.max(0, cx * cx + cy * cy - sol[2]));
    // Gauss-Newton on sum (|q - c| - R)^2
    for (let it = 0; it < 20 && R > 0 && R < 1e9; it++) {
      const J = [[0, 0, 0], [0, 0, 0], [0, 0, 0]], g = [0, 0, 0];
      for (const q of Q) {
        const x = q[0] / scale - cx, y = q[1] / scale - cy, d = Math.hypot(x, y) || 1e-300, res = d - R;
        const row = [-x / d, -y / d, -1];
        for (let i = 0; i < 3; i++) { g[i] += row[i] * res; for (let j = 0; j < 3; j++) J[i][j] += row[i] * row[j]; }
      }
      const step = solve3(J, g.map((x) => -x));
      if (!step) break;
      cx += step[0]; cy += step[1]; R += step[2];
      if (Math.abs(step[0]) + Math.abs(step[1]) + Math.abs(step[2]) < 1e-15) break;
    }
    if (R > 0 && R < 1e9) {
      circleDev = 0;
      for (const q of Q) circleDev = Math.max(circleDev, Math.abs(q[2]), Math.abs(Math.hypot(q[0] - cx * scale, q[1] - cy * scale) - R * scale));
      radius = R * scale;
    }
  }
  return { lineDev, circleDev, radius };
}
function solve3(A, b) {
  const m = A.map((row, i) => [...row, b[i]]);
  for (let i = 0; i < 3; i++) {
    let p = i;
    for (let k = i + 1; k < 3; k++) if (Math.abs(m[k][i]) > Math.abs(m[p][i])) p = k;
    if (!(Math.abs(m[p][i]) > 1e-300)) return null;
    [m[i], m[p]] = [m[p], m[i]];
    for (let k = 0; k < 3; k++) if (k !== i) { const f = m[k][i] / m[i][i]; for (let j = i; j < 4; j++) m[k][j] -= f * m[i][j]; }
  }
  return [m[0][3] / m[0][0], m[1][3] / m[1][1], m[2][3] / m[2][2]];
}

// ── one part ────────────────────────────────────────────────────────────────
function readU32(path) { const b = readFileSync(path); return new Uint32Array(b.buffer.slice(b.byteOffset, b.byteOffset + b.byteLength)); }
function readF32(path) { const b = readFileSync(path); return new Float32Array(b.buffer.slice(b.byteOffset, b.byteOffset + b.byteLength)); }

// the truth borders of mesh M under the facets' labels `lab`: { borders, dropped (unlabelled), short }
function borders(M, lab) {
  const other = (e, v) => (M.ea[e] === v ? M.eb[e] : M.ea[e]);
  const key = new Float64Array(M.E).fill(-1);
  for (let e = 0; e < M.E; e++) {
    if (M.crease[e]) continue;
    const a = lab[M.ef[2 * e]], b = lab[M.ef[2 * e + 1]];
    if (a !== b) key[e] = a < b ? a * 4294967296 + b : b * 4294967296 + a;
  }
  // a vertex touching a facet of no face
  const unl = new Uint8Array(M.V);
  for (let f = 0; f < M.n; f++) if (lab[f] === NONE) for (let k = 0; k < 3; k++) unl[M.corner[3 * f + k]] = 1;
  // the edge of e's pair after e at v: the other one, when exactly two meet there and v is on no crease
  const next = (e, v) => {
    if (M.creaseV[v]) return -1;
    let found = -1, count = 0;
    for (let i = M.vstart[v]; i < M.vstart[v + 1]; i++) {
      const g = M.vedge[i];
      if (key[g] === key[e]) { count++; if (g !== e) found = g; }
    }
    return count === 2 ? found : -1;
  };
  const seen = new Uint8Array(M.E), out = [];
  let dropped = 0, short = 0;
  for (let e0 = 0; e0 < M.E; e0++) {
    if (key[e0] < 0 || seen[e0]) continue;
    // back to the chain's first vertex (or round a loop to e0)
    let cur = e0, v = M.ea[e0], closed = false;
    for (let guard = 0; guard <= M.E; guard++) {
      const n = next(cur, v);
      if (n < 0) break;
      if (n === e0) { closed = true; break; }
      cur = n; v = other(n, v);
    }
    let start = cur, sv = v;
    if (closed) { start = e0; sv = M.ea[e0]; }
    const verts = [sv], edges = [];
    cur = start; v = sv;
    for (let guard = 0; guard <= M.E; guard++) {
      edges.push(cur); seen[cur] = 1;
      const w = other(cur, v);
      verts.push(w);
      const n = next(cur, w);
      if (n < 0 || n === start) break;
      cur = n; v = w;
    }
    const k = key[e0], la = Math.floor(k / 4294967296), lb = k % 4294967296;
    if (verts.some((x) => unl[x])) { dropped++; continue; }
    if (edges.length < 4) { short++; continue; }
    out.push({ verts, edges, closed, labels: [la, lb] });
  }
  return { borders: out, dropped, short };
}

// a border's own measures: length, mean edge, turning, curve class
function describe(M, b) {
  const P = (v) => [M.vx[3 * v], M.vx[3 * v + 1], M.vx[3 * v + 2]];
  const pts = (b.closed ? b.verts.slice(0, -1) : b.verts).map(P);
  let length = 0;
  for (let i = 1; i < b.verts.length; i++) length += norm(sub(P(b.verts[i]), P(b.verts[i - 1])));
  // the turn at each vertex (degrees) and its sense (the unit binormal)
  const turns = [], senses = [];
  const m = b.verts.length;
  const turnAt = (u, v, w) => {
    const d0 = sub(P(v), P(u)), d1 = sub(P(w), P(v)), x = cross(d0, d1), l = norm(x);
    turns.push(angle(d0, d1)); senses.push(l > 0 ? x.map((c) => c / l) : [0, 0, 0]);
  };
  for (let i = 1; i < m - 1; i++) turnAt(b.verts[i - 1], b.verts[i], b.verts[i + 1]);
  if (b.closed) turnAt(b.verts[m - 2], b.verts[0], b.verts[1]);
  // steps: two vertices one after the other each turning ZIG_DEG or more, the opposite ways (a staircase)
  let steps = 0;
  for (let i = 0; i + 1 < turns.length; i++) if (turns[i] >= ZIG_DEG && turns[i + 1] >= ZIG_DEG && dot(senses[i], senses[i + 1]) < 0) steps++;
  const lo = [Infinity, Infinity, Infinity], hi = [-Infinity, -Infinity, -Infinity];
  for (const p of pts) for (let k = 0; k < 3; k++) { lo[k] = Math.min(lo[k], p[k]); hi[k] = Math.max(hi[k], p[k]); }
  const size = norm(sub(hi, lo));
  const fit = curveFit(pts);
  const tight = Math.max(16 * M.noise, 1e-6 * size), loose = Math.max(16 * M.noise, 1e-3 * size);
  const cls = (tol) => (fit.lineDev <= tol ? 'line' : fit.circleDev <= tol ? 'circle' : 'other');
  return {
    length, mean: length / b.edges.length, turnMean: turns.length ? turns.reduce((a, x) => a + x, 0) / turns.length : 0,
    turnMax: turns.length ? Math.max(...turns) : 0, curve: cls(tight), loose: cls(loose),
    lineDev: fit.lineDev / (size || 1), circleDev: fit.circleDev / (size || 1), radius: fit.radius, steps,
  };
}

// the line `r` seen from its base edge at index bx, `side` ('fwd': its own way, 'back': reversed): its vertices and
// edges that way, the base edge's index in them, and T, the side's edges past the base edge. A closed line (its ends
// met) is a cycle, when `cyclic`: T runs round it from the base edge back to the base edge, whichever end tracked it.
function orient(r, bx, side, cyclic = true) {
  let verts = r.verts, edges = r.edges;
  if (side === 'back') { verts = [...verts].reverse(); edges = [...edges].reverse(); bx = edges.length - 1 - bx; }
  const L = edges.length;
  if (cyclic && L > 2 && verts[0] === verts[L]) {
    verts = [...verts.slice(bx, L), ...verts.slice(0, bx + 1)];
    edges = [...edges.slice(bx), ...edges.slice(0, bx)];
    return { verts, edges, bx: 0, T: edges.slice(1), closed: true };
  }
  return { verts, edges, bx, T: edges.slice(bx + 1), closed: false };
}

// judges one side: `T` its tracked edges in order, `X` the border's edges that way to the end; `lab` to tell what the
// first edge past the end is
function judge(M, lab, T, X) {
  let i = 0;
  while (i < T.length && i < X.length && T[i] === X[i]) i++;
  if (i < X.length) return { cls: i === T.length ? 'early' : 'wrong', at: i };
  if (i === T.length) return { cls: 'exact', at: i };
  const e = T[i], a = lab[M.ef[2 * e]], b = lab[M.ef[2 * e + 1]];
  return { cls: a !== b ? 'ran on along a border' : 'ran on into a face', at: T.length - i };
}

function runPart(set, id, dir, solve, seam, opts, fixes) {
  const pos = readF32(join(dir, `${id}.pos`)), lab = readU32(join(dir, `${id}.lab`));
  const kinds = readFileSync(join(dir, `${id}.kinds`), 'utf8').split('\n').filter((x) => x);
  const M = seam.readMesh(pos);
  if (lab.length !== M.n) throw new Error(`${id}: ${lab.length} labels for ${M.n} facets`);
  const found = borders(M, lab);
  const rows = [];
  const fmt = (x, d = 4) => (x === null || x === undefined || Number.isNaN(x) ? '' : Number.isFinite(x) ? +x.toPrecision(d) + '' : 'inf');
  let staircase = 0, foldBack = 0;
  found.borders.forEach((b, bi) => {
    const d = describe(M, b);
    // label noise, not a border the mesh's edges follow: left out. A staircase, the faces' labels stepping across
    // slivers; a fold-back, a vertex turning more than FOLD_BACK_DEG (an island of a few facets labelled with a
    // surface they happen to lie near, or a jog of the labels at a sliver); a circle in four chords or more turns
    // 90 degrees a vertex at most
    if (d.steps > 0) { staircase++; return; }
    if (d.turnMax > FOLD_BACK_DEG) { foldBack++; return; }
    const n = b.edges.length;
    const where = new Map(b.edges.map((e, k) => [e, k]));
    const endType = (v) => (M.creaseV[v] ? 'crease' : 'junction');
    const kindPair = b.labels.map((l) => kinds[l] ?? '?').sort().join('|');
    // the border's edges from its edge k on, `dir` +1 (its own way: from verts[k + 1]) or -1 (from verts[k])
    const expected = (k, way) => {
      const X = [];
      if (b.closed) { for (let j = 1; j < n; j++) X.push(b.edges[(k + way * j + n) % n]); return X; }
      if (way > 0) for (let j = k + 1; j < n; j++) X.push(b.edges[j]);
      else for (let j = k - 1; j >= 0; j--) X.push(b.edges[j]);
      return X;
    };
    for (const [seed, k] of [['end-a', 0], ['end-b', n - 1], ['middle', (n - 1) >> 1]]) {
      const base = b.edges[k];
      const res = solve(M, { lines: [{ id: 1, bases: [{ e: base, stop: false }] }] }, opts)[0];
      const bix = res.bases[0];
      // the line's forward runs the border's own way when its base edge starts at the border's verts[k]
      const same = res.verts[bix] === b.verts[k];
      for (const [side, end] of [['fwd', 1], ['back', 0]]) {
        const way = (side === 'fwd') === same ? 1 : -1;
        const X = expected(k, way);
        let view = orient(res, bix, side, false), j = judge(M, lab, view.T, X);
        // a closed line: the side runs round it, whichever end tracked it, when that follows the border to its end (else
        // it is judged by its own edges: the line closed before it got there)
        const round = orient(res, bix, side);
        if (round.closed) {
          const jr = judge(M, lab, round.T, X);
          if (jr.cls === 'exact' || jr.cls.startsWith('ran on')) { view = round; j = jr; }
        }
        const T = view.T;
        const reason = res.ends[end].reason;
        // a loop: a side that stopped on its own line, the line holding the loop's edges and no others, closes it
        if (b.closed && j.cls === 'early' && (reason === 'closed' || reason === 'self')) {
          const own = res.edges.filter((e) => e >= 0);
          if (own.length === n && own.every((e) => where.has(e))) j = { cls: 'exact', at: X.length };
        }
        // the line as it stood where the side failed, replayed
        let fit = '', by = '', devTaken = null, devTrue = null, rank = null, near = null, replay = '', miss = null;
        if (j.cls !== 'exact') {
          const { verts, edges, bx, closed } = view;
          const step = j.cls.startsWith('ran on') ? X.length : j.at;
          const taken = T[step];
          // wrong: how far the vertex it went to lies from the border's own next one, over the border's mean edge
          if (j.cls === 'wrong') {
            const from = verts[bx + 1 + step], to = (e) => (M.ea[e] === from ? M.eb[e] : M.ea[e]);
            const p = to(taken), q = to(X[step]);
            miss = Math.hypot(M.vx[3 * p] - M.vx[3 * q], M.vx[3 * p + 1] - M.vx[3 * q + 1], M.vx[3 * p + 2] - M.vx[3 * q + 2]) / d.mean;
          }
          // the line as it stood: the whole line before the side's end (the side tracked second), else from the vertex
          // before the base edge or from the base edge (tracked first: the other end not yet there), whichever decides
          // as the run did (`replay`: second, first or differs; loop: a side of a closed line, run by the other end)
          let pick = null;
          for (const [s0, name] of [[0, 'second'], [Math.max(0, bx - 1), 'first'], [bx, 'first']]) {
            const line = verts.slice(s0, bx + 2 + step), le = edges.slice(s0, bx + 1 + step);
            const crease = M.creaseV[line[line.length - 1]] === 1;
            const c = crease ? null : seam.choose(M, line, le, opts);
            const same = crease ? taken === undefined : c.stop ? taken === undefined && c.stop === reason : c.e === taken;
            if (!pick) pick = { line, c, name: closed ? 'loop' : 'differs' };
            if (same) { pick = { line, c, name }; break; }
          }
          const f = seam.fitEnd ? seam.fitEnd(M, pick.line) : null;
          fit = !f ? '' : f.open ? 'open' : f.joined ? 'joined' : f.c ? 'circle' : f.first ? 'first' : 'line';
          // the way on measured from the harmonic curve (a tracker with harmonics): its count
          if (pick.c?.harm && pick.c.by !== 'harmonics' && pick.c.by !== 'low harmonics') fit = `harmonic ${pick.c.harm.K}`;
          replay = pick.name;
          const c = pick.c;
          if (!c) by = 'crease';
          else {
            const sorted = c.cands;
            by = c.stop ? `stop:${c.stop}` : c.by ?? 'dev';
            near = sorted.filter((x) => x.dev <= (f?.first ? seam.DEV_FIRST_DEG : seam.DEV_MAX_DEG) && x.dev <= seam.TIE_RATIO * sorted[0].dev + seam.TIE_DEG).length;
            if (taken !== undefined) devTaken = sorted.find((x) => x.e === taken)?.dev ?? null;
            if (step < X.length) {
              const r = sorted.findIndex((x) => x.e === X[step]);
              if (r >= 0) { devTrue = sorted[r].dev; rank = r + 1; } else rank = 0;
            }
          }
        }
        // the assisted fix
        let fix = '';
        if (fixes && j.cls !== 'exact') {
          let bases;
          const lineWay = (a, z) => (side === 'fwd' ? [a, z] : [z, a]);
          if (j.cls.startsWith('ran on')) {
            const last = X.length ? X[X.length - 1] : base;
            bases = last === base ? [{ e: base, stop: true }] : lineWay({ e: base, stop: false }, { e: last, stop: true });
          } else bases = lineWay({ e: base, stop: false }, { e: X[j.at], stop: false });
          const r2 = solve(M, { lines: [{ id: 1, bases }] }, opts)[0];
          // this side runs from the base edge on: its edges past the base edge that way, the second base edge's included
          const bx2 = side === 'fwd' ? r2.bases[0] : r2.bases[r2.bases.length - 1];
          const same2 = r2.verts[bx2] === b.verts[k];
          const way2 = (side === 'fwd') === same2 ? 1 : -1;
          if (way2 !== way) fix = 'turned';
          else {
            let j2 = judge(M, lab, orient(r2, bx2, side, false).T, X);
            if (b.closed && j2.cls === 'early') {
              const own = r2.edges.filter((e) => e >= 0);
              if (own.length === n && own.every((e) => where.has(e))) j2 = { cls: 'exact', at: X.length };
            }
            fix = j2.cls;
          }
        }
        rows.push([set, id, bi, b.closed ? 1 : 0, kindPair, n, fmt(d.length), fmt(d.mean), fmt(d.mean / M.meanLen, 3),
          fmt(d.turnMean, 3), fmt(d.turnMax, 3), d.steps, d.curve, d.loose, fmt(d.lineDev, 3), fmt(d.circleDev, 3), fmt(d.radius),
          endType(way > 0 ? b.verts[b.verts.length - 1] : b.verts[0]) + (b.closed ? '-loop' : ''), seed, side, X.length,
          j.cls, j.at, reason, fit, by, fmt(devTaken, 3), fmt(devTrue, 3), rank ?? '', near ?? '', fmt(miss, 3), replay, fix].join('\t'));
      }
    }
  });
  return { rows, facets: M.n, borders: found.borders.length, dropped: found.dropped, short: found.short, staircase, foldBack };
}

// ── reading a run ───────────────────────────────────────────────────────────
function readRun(path) {
  const lines = readFileSync(path, 'utf8').split('\n').filter((l) => l && !l.startsWith('#'));
  const head = lines.shift().split('\t');
  const rows = lines.map((l) => Object.fromEntries(l.split('\t').map((x, i) => [head[i], x])));
  const meta = {};
  for (const l of readFileSync(path, 'utf8').split('\n')) {
    const m = /^# (\w+) (.*)$/.exec(l);
    if (m) meta[m[1]] = m[2];
  }
  return { rows, meta };
}

function table(title, groups, rowsOf) {
  // groups: [label, rows]; columns: CLASSES
  const out = [title];
  const w = Math.max(18, ...groups.map(([g]) => g.length));
  out.push(`  ${''.padEnd(w)} ${'sides'.padStart(6)}  ${CLASSES.map((c) => c.replace('ran on along a border', 'ran on (border)').replace('ran on into a face', 'ran on (face)').padStart(17)).join('')}`);
  for (const [g, rows] of groups) {
    const c = Object.fromEntries(CLASSES.map((k) => [k, 0]));
    for (const r of rowsOf(rows)) c[r.class]++;
    const tot = rowsOf(rows).length;
    out.push(`  ${g.padEnd(w)} ${String(tot).padStart(6)}  ${CLASSES.map((k) => `${c[k]} ${tot ? `(${(100 * c[k] / tot).toFixed(1)}%)` : ''}`.padStart(17)).join('')}`);
  }
  return out.join('\n');
}

function summary({ rows, meta }) {
  const out = [];
  const sets = [...new Set(rows.map((r) => r.set))];
  for (const s of sets) {
    const R = rows.filter((r) => r.set === s);
    const parts = new Set(R.map((r) => r.part)).size;
    const nb = new Set(R.map((r) => `${r.part}/${r.border}`)).size;
    const loops = new Set(R.filter((r) => r.closed === '1').map((r) => `${r.part}/${r.border}`)).size;
    out.push(`\n${s}: ${meta[`${s}_parts`] ?? parts} parts with truth (${parts} with borders), ${nb} borders (${loops} loops), ${meta[`${s}_facets`] ?? '?'} facets; ` +
      `left out: ${meta[`${s}_dropped`] ?? '?'} borders touching facets of no face, ${meta[`${s}_short`] ?? '?'} under four edges, ${meta[`${s}_staircase`] ?? '?'} staircases, ${meta[`${s}_foldback`] ?? '?'} fold-backs; ${meta[`${s}_skipped`] ?? '?'} parts with no truth`);
    for (const [seed, S] of [['ends (each of its two)', R.filter((r) => r.seed.startsWith('end'))], ['middle', R.filter((r) => r.seed === 'middle')]]) {
      const per = seed === 'middle' ? 2 : 4;
      const groups = [['all', S], ['  line', S.filter((r) => r.curve === 'line')], ['  circle', S.filter((r) => r.curve === 'circle')], ['  other', S.filter((r) => r.curve === 'other')],
        ['  (loose) line', S.filter((r) => r.curve_loose === 'line')], ['  (loose) circle', S.filter((r) => r.curve_loose === 'circle')], ['  (loose) other', S.filter((r) => r.curve_loose === 'other')]];
      out.push(table(`  seeded at the border's ${seed} (${S.length / per} borders, ${S.length} sides), by curve class (tight; loose):`, groups, (x) => x));
      const early = S.filter((r) => r.class === 'early');
      const why = {};
      for (const r of early) why[r.reason] = (why[r.reason] ?? 0) + 1;
      out.push(`    early, why: ${Object.entries(why).sort((a, b) => b[1] - a[1]).map(([k, v]) => `${k} ${v}`).join(', ') || 'none'}`);
      const fixed = (cls, ok) => {
        const F = S.filter((r) => cls(r.class) && r.fix);
        if (!F.length) return '';
        const good = F.filter((r) => ok(r.fix)).length;
        return `${good} of ${F.length}`;
      };
      const ranOn = fixed((c) => c.startsWith('ran on'), (f) => f === 'exact');
      const failing = fixed((c) => c === 'early' || c === 'wrong', (f) => f === 'exact');
      const failingEnd = fixed((c) => c === 'early' || c === 'wrong', (f) => f === 'exact' || f.startsWith('ran on'));
      if (ranOn || failing) out.push(`    fixes: a stop at the border's end makes exact ${ranOn || '-'} sides that ran on; one more base edge past where it left makes exact ${failing || '-'} early or wrong sides (to the end, ran on included: ${failingEnd || '-'})`);
    }
  }
  return out.join('\n');
}

function compare(a, b) {
  const key = (r) => `${r.set}\t${r.part}\t${r.border}\t${r.seed}\t${r.side}`;
  const A = new Map(a.rows.map((r) => [key(r), r])), B = new Map(b.rows.map((r) => [key(r), r]));
  const cls = [...CLASSES, '(missing)'];
  const m = new Map();
  const changed = [];
  for (const k of new Set([...A.keys(), ...B.keys()])) {
    const x = A.get(k)?.class ?? '(missing)', y = B.get(k)?.class ?? '(missing)';
    m.set(`${x}\t${y}`, (m.get(`${x}\t${y}`) ?? 0) + 1);
    if (x !== y) changed.push([k, x, y]);
  }
  const short = (c) => c.replace('ran on along a border', 'ran on (border)').replace('ran on into a face', 'ran on (face)');
  const out = ['class transitions (rows: before, columns: after)'];
  out.push(`  ${''.padEnd(16)}${cls.map((c) => short(c).padStart(16)).join('')}`);
  for (const x of cls) {
    if (!cls.some((y) => m.get(`${x}\t${y}`))) continue;
    out.push(`  ${short(x).padEnd(16)}${cls.map((y) => String(m.get(`${x}\t${y}`) ?? 0).padStart(16)).join('')}`);
  }
  out.push(`\n${changed.length} sides changed class:`);
  changed.sort((p, q) => (p[0] < q[0] ? -1 : 1));
  for (const [k, x, y] of changed) {
    const [set, part, border, seed, side] = k.split('\t');
    const r = B.get(k) ?? A.get(k);
    out.push(`  ${set} ${part} border ${border} (${r.curve}, ${r.kinds}, ${r.edges} edges) ${seed} ${side}: ${short(x)} -> ${short(y)}`);
  }
  return out.join('\n');
}

// ── the run ─────────────────────────────────────────────────────────────────
function args(argv) {
  const o = { sets: null, name: 'run', only: null, options: {}, fixes: false, jobs: Math.max(1, availableParallelism() - 1), truth: join(ROOT, 'target/seam-truth'), out: join(ROOT, 'target/seam-check'), compare: null, summary: null, tracker: join(ROOT, 'web/seam.js') };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i], v = () => argv[++i];
    if (a === '--sets') o.sets = v().split(',');
    else if (a === '--name') o.name = v();
    else if (a === '--only') o.only = v().split(',');
    else if (a === '--options') o.options = JSON.parse(v());
    else if (a === '--fixes') o.fixes = true;
    else if (a === '--jobs') o.jobs = Math.max(1, +v());
    else if (a === '--truth') o.truth = resolve(v());
    else if (a === '--out') o.out = resolve(v());
    else if (a === '--compare') o.compare = [v(), v()];
    else if (a === '--summary') o.summary = v();
    else if (a === '--parts') o.only = readFileSync(v(), 'utf8').split(/[\s,]+/).filter((x) => x).map((x) => `=${x}`);
    else if (a === '--tracker') o.tracker = resolve(v());
    else throw new Error(`unknown argument ${a} (see the head of ci/seam-check.mjs)`);
  }
  return o;
}

async function main() {
  const o = args(process.argv.slice(2));
  if (o.compare) { console.log(compare(readRun(o.compare[0]), readRun(o.compare[1]))); return; }
  if (o.summary) { console.log(summary(readRun(o.summary))); return; }
  const t0 = Date.now();
  const sets = o.sets ?? ['gallery', 'annotated', 'testdata'].filter((s) => existsSync(join(o.truth, s)));
  const jobs = [];
  const meta = {};
  for (const s of sets) {
    const dir = join(o.truth, s);
    if (!existsSync(dir)) throw new Error(`${dir}: no truth (run ci/seam-check.sh, which dumps it)`);
    const ids = readdirSync(dir).filter((f) => f.endsWith('.pos')).map((f) => f.slice(0, -4))
      .filter((id) => !o.only || o.only.some((x) => (x.startsWith('=') ? id === x.slice(1) : id.includes(x)))).sort();
    const skipped = existsSync(join(dir, 'skipped.tsv')) ? readFileSync(join(dir, 'skipped.tsv'), 'utf8').split('\n').filter((x) => x).length : 0;
    meta[`${s}_parts`] = ids.length; meta[`${s}_skipped`] = skipped;
    meta[`${s}_facets`] = 0; meta[`${s}_dropped`] = 0; meta[`${s}_short`] = 0; meta[`${s}_staircase`] = 0; meta[`${s}_foldback`] = 0;
    for (const id of ids) jobs.push({ set: s, id, dir, size: readFileSync(join(dir, `${id}.lab`)).length });
  }
  // largest first, so the slowest part does not come last
  jobs.sort((a, b) => b.size - a.size);
  const results = new Map();
  let next = 0, done = 0;
  const workers = Math.min(o.jobs, jobs.length);
  await Promise.all(Array.from({ length: workers }, () => new Promise((ok, fail) => {
    const w = new Worker(fileURLToPath(import.meta.url), { workerData: { options: o.options, fixes: o.fixes, tracker: o.tracker } });
    const feed = () => { if (next < jobs.length) w.postMessage(jobs[next++]); else w.terminate().then(ok); };
    w.on('message', (m) => {
      results.set(`${m.set}\t${m.id}`, m);
      done++;
      if (m.error) console.error(`  ${m.set} ${m.id}: ${m.error}`);
      if (done % 50 === 0 || done === jobs.length) process.stderr.write(`  ${done}/${jobs.length} parts\n`);
      feed();
    });
    w.on('error', fail);
    feed();
  })));
  const rows = [];
  const errors = [];
  for (const j of [...jobs].sort((a, b) => (a.set === b.set ? (a.id < b.id ? -1 : 1) : sets.indexOf(a.set) - sets.indexOf(b.set)))) {
    const m = results.get(`${j.set}\t${j.id}`);
    if (m.error) { errors.push(`${j.set} ${j.id}: ${m.error}`); continue; }
    rows.push(...m.rows);
    meta[`${j.set}_facets`] += m.facets; meta[`${j.set}_dropped`] += m.dropped; meta[`${j.set}_short`] += m.short; meta[`${j.set}_staircase`] += m.staircase; meta[`${j.set}_foldback`] += m.foldBack;
  }
  mkdirSync(o.out, { recursive: true });
  const path = join(o.out, `${o.name}.tsv`);
  const head = [`# seam-check ${o.name}: ${o.tracker.startsWith(ROOT) ? o.tracker.slice(ROOT.length + 1) : o.tracker} against the truth borders (ci/seam-check.mjs); options ${JSON.stringify(o.options)}`,
    ...Object.entries(meta).map(([k, v]) => `# ${k} ${v}`)];
  writeFileSync(path, [...head, COLUMNS.join('\t'), ...rows, ''].join('\n'));
  console.log(summary(readRun(path)));
  if (errors.length) console.log(`\n${errors.length} part(s) failed:\n  ${errors.join('\n  ')}`);
  const cost = [...results.values()].reduce((a, m) => (m.cost ? { steps: a.steps + m.cost.steps, counts: a.counts + m.cost.counts } : a), { steps: 0, counts: 0 });
  if (cost.steps) console.log(`\nharmonics: ${cost.counts} harmonic counts over ${cost.steps} choices with harmonics on (${(cost.counts / cost.steps).toFixed(3)} a choice)`);
  console.log(`\nwrote ${path} (${rows.length} sides) in ${((Date.now() - t0) / 1000).toFixed(0)} s of the wall clock, ${workers} workers`);
}

async function worker() {
  const { options, fixes, tracker } = workerData;
  const seam = await import(tracker);
  parentPort.on('message', (job) => {
    try {
      const s0 = seam.stats ? { ...seam.stats } : null;
      const r = runPart(job.set, job.id, job.dir, seam.solve, seam, options, fixes);
      const cost = s0 ? { steps: seam.stats.steps - s0.steps, counts: seam.stats.counts - s0.counts } : null;
      parentPort.postMessage({ set: job.set, id: job.id, ...r, cost });
    } catch (e) {
      parentPort.postMessage({ set: job.set, id: job.id, error: String(e?.stack ?? e) });
    }
  });
}

// run as a script (or as its own worker); imported, it only gives its pieces (to look at one border by hand)
export { borders, describe, judge, orient, runPart, readF32, readU32 };
if (!isMainThread && workerData?.tracker) worker();
else if (isMainThread && resolve(process.argv[1] ?? '') === fileURLToPath(import.meta.url)) main().catch((e) => { console.error(e); process.exit(1); });
