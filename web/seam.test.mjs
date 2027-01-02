// The seam tracker's harmonics (web/seam.js): node --test web/seam.test.mjs (the gate's web step runs it).
// Synthetic curves and meshes only, built here.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { once, readMesh, regionBorders, solve, choose, harmonicCount, spectrum, wiggle, edgeBetween, edgeFacets, HARM_TOL } from './seam.js';

// a reproducible stream of numbers in [0, 1)
const random = (seed) => () => ((seed = (seed * 16807) % 2147483647) / 2147483647);
// n places in [0, 1] with unlike gaps (each 0.5 to 1.5 of the mean)
function places(n, seed) {
  const rnd = random(seed), gaps = [];
  for (let i = 1; i < n; i++) gaps.push(0.5 + rnd());
  const sum = gaps.reduce((a, b) => a + b, 0), t = [0];
  for (const g of gaps) t.push(t[t.length - 1] + g / sum);
  return t;
}
const f32 = (p) => p.map((x) => Math.fround(x));
const sub = (a, b) => [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
const len = (a) => Math.hypot(...a);
const unit = (a) => { const l = len(a); return a.map((x) => x / l); };
const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
// points of curve c (on [0, 1]) at n irregular places, rounded to float32, and their tolerance as the tracker takes it
function sample(c, n, seed = 7) {
  const P = places(n, seed).map((t) => f32(c(t)));
  let l = 0;
  for (let i = 1; i < n; i++) l += len(sub(P[i], P[i - 1]));
  return { P, tol: Math.max(1e-6, (HARM_TOL * l) / (n - 1)) };
}
const count = (c, n = 24, seed = 7) => { const { P, tol } = sample(c, n, seed); return harmonicCount(P, tol).K; };

const O = [40, -25, 12];
const line = (t) => [O[0] + 30 * t, O[1] + 10 * t, O[2] - 5 * t];
const circle = (r, a0, a1) => (t) => { const a = a0 + (a1 - a0) * t; return [O[0] + r * Math.cos(a), O[1] + r * Math.sin(a), O[2]]; };
const ellipse = (t) => { const a = 3.5 * t; return [O[0] + 20 * Math.cos(a), O[1] + 7 * Math.sin(a), O[2]]; };
const helix = (t) => { const a = 6 * t; return [O[0] + 5 * Math.cos(a), O[1] + 5 * Math.sin(a), O[2] + 8 * t]; };
const twoHarmonics = (t) => { const a = 4 * t; return [10 * Math.cos(a) + 0.5 * Math.cos(2 * a), 10 * Math.sin(a) - 0.5 * Math.sin(2 * a), 0.3 * Math.sin(2 * a)]; };
// two cylinders' meeting curve (radii 10 and 6, axes crossing at right angles): within a small part of an edge of two
// harmonics over a few dozen vertices, not of one
const saddle = (t) => { const a = -1.2 + 2.4 * t; return [O[0] + 6 * Math.cos(a), O[1] + 6 * Math.sin(a), O[2] + Math.sqrt(100 - (6 * Math.sin(a)) ** 2)]; };

test('a facet given again is left out, whichever corner it starts at; its back stays', () => {
  const A = [0, 0, 0], B = [1, 0, 0], C = [0, 1, 0], D = [1, 1, 0.5], minus = [-0, 0, -0];
  const pos = (...facets) => new Float32Array(facets.flat(2));
  const plain = pos([A, B, C], [B, D, C], [A, C, B]);
  // none repeated (the last is the first the other way round): the very array given
  assert.equal(once(plain).pos, plain);
  assert.equal(once(plain).repeated, 0);
  const again = once(pos([A, B, C], [B, C, A], [B, D, C], [C, minus, B], [A, C, B], [C, B, D], [B, A, C]));
  assert.equal(again.repeated, 4);
  assert.deepEqual([...again.pos], [...plain]);
  assert.equal(once(new Float32Array(0)).repeated, 0);
});
test('a facet two bodies own stays, one of a body given twice does not', () => {
  // tetrahedra on one facet, as the module's own test has them (mesh.rs, a_facet_two_bodies_own_stays)
  const O = [0, 0, 0], X = [1, 0, 0], Y = [0, 1, 0];
  const on = (h) => [[O, Y, X], [O, X, [0, 0, h]], [O, [0, 0, h], Y], [X, Y, [0, 0, h]]];
  const count = (...bodies) => { const r = once(new Float32Array(bodies.flat(3))); return [r.pos.length / 9, r.repeated]; };
  assert.deepEqual(count(on(1), on(2)), [8, 0]);
  assert.deepEqual(count(on(1), on(2), on(3)), [12, 0]);
  assert.deepEqual(count(on(1), on(2), on(2)), [8, 4]);
  assert.deepEqual(count(on(1), on(1)), [4, 4]);
  assert.deepEqual(count(on(1), on(1).slice(0, 1)), [4, 1]);
  assert.deepEqual(count(on(1), on(1).slice(0, 3)), [4, 3]);
  // what touches such a wall is told by itself: a body given twice along its side, and a facet beside it given again
  const P = [0.5, -1, 0], Q = [0.5, -0.5, 1], beside = [[X, P, O], [X, O, Q], [X, Q, P], [O, P, Q]];
  assert.deepEqual(count(on(1), on(2), beside, beside), [12, 4]);
  for (let t = 1; t < 4; t++) assert.deepEqual(count(on(1), [on(1)[t]], on(2)), [8, 1]);
});
// two boxes of heights 1 and 2 on one base of n x n squares, each facet of it in the file once for either box: the corners
// as read, and each facet's region (the sides of the two numbered apart, the base 0 and 6)
function sharedBase(n) {
  const pos = [], owner = [];
  const wall = (region, at) => {
    for (let i = 0; i < n; i++) for (let j = 0; j < n; j++) {
      const q = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
      for (const t of [[0, 1, 2], [0, 2, 3]]) { pos.push(...t.flatMap((k) => q[k])); owner.push(region); }
    }
  };
  [1, 2].forEach((h, b) => {
    wall(6 * b, (i, j) => [j, i, 0]);
    wall(6 * b + 1, (i, j) => [i, j, h]);
    wall(6 * b + 2, (i, j) => [i, 0, h * j / n]);
    wall(6 * b + 3, (i, j) => [n - i, n, h * j / n]);
    wall(6 * b + 4, (i, j) => [0, n - i, h * j / n]);
    wall(6 * b + 5, (i, j) => [n, i, h * j / n]);
  });
  return { pos: new Float32Array(pos), owner };
}
test('a seam runs over a wall two bodies own as over any other', () => {
  const n = 6, { pos, owner } = sharedBase(n), { pos: kept, repeated } = once(pos), M = readMesh(kept);
  assert.equal(repeated, 0);
  const vertex = (x, y) => vertexAt(M, [x, y, 0]);
  const inside = edgeBetween(M, vertex(2, 3), vertex(3, 3)), rim = edgeBetween(M, vertex(2, 0), vertex(3, 0));
  assert.deepEqual([M.ecount[inside], M.crease[inside], M.fold[inside]], [2, 0, 0]);
  assert.equal(M.crease[rim], 1);
  // the line goes on across the wall to its rim, and its edges part the facets of either body
  const [line] = solve(M, { lines: [{ id: 1, bases: [{ e: inside }] }] });
  assert.equal(line.edges.filter((e) => e >= 0).length, n);
  for (const e of line.edges) assert.equal(edgeFacets(M, e).facets.length, 4);
  // the regions' borders: each box's twelve edges, and none inside the base
  const seg = regionBorders(M, owner, -1);
  const within = (k) => seg[k] > 0 && seg[k] < n;
  for (let i = 0; i < seg.length; i += 6) {
    assert.ok(!(seg[i + 2] === 0 && seg[i + 5] === 0 && (within(i) || within(i + 3)) && (within(i + 1) || within(i + 4))), `${seg.slice(i, i + 6)}`);
  }
});
test('a straight line needs no harmonics', () => {
  assert.equal(count(line), 0);
});
test('a circle, an ellipse and a helix need one harmonic, however spaced', () => {
  for (const seed of [3, 7, 11]) {
    assert.equal(count(circle(10, 0, 1), 24, seed), 1);
    assert.equal(count(circle(10, 0, 5.2), 24, seed), 1);
    assert.equal(count(circle(60, 0, 0.2), 24, seed), 1);
    assert.equal(count(ellipse, 24, seed), 1);
    assert.equal(count(helix, 24, seed), 1);
  }
});
test('a curve of two harmonics needs two', () => {
  for (const seed of [3, 7, 11]) {
    assert.equal(count(twoHarmonics, 24, seed), 2);
    assert.equal(count(saddle, 24, seed), 2);
  }
});
test('too few vertices to count harmonics by: no count', () => {
  // eleven vertices: one harmonic would fit almost any path through them in a plane (each vertex slides along it)
  assert.equal(count(circle(10, 0, 1), 11), -1);
  assert.equal(count(circle(10, 0, 1), 12), 1);
  assert.equal(count(line, 7), 0);
});
test('a kinked or zigzag path is not describable', () => {
  const kink = (t) => (t < 0.5 ? [20 * t, 0, 0] : [10 + 20 * (t - 0.5) * Math.cos(0.7), 20 * (t - 0.5) * Math.sin(0.7), 0]);
  const zigzag = (t) => [20 * t, Math.round(t * 19) % 2 ? 0.3 : 0, 0];
  assert.equal(count(kink, 20), -1);
  assert.equal(count(zigzag, 20), -1);
});

// Two strips of facets meeting along curve c, sampled at n irregular places: one leaves the curve across it (along its
// bending), the other folded `fold` degrees from going on straight across, each two rows of facets `w` wide. Returns { pos (float32, nine a facet), at
// (the curve's i-th point) }. `even`: at even places. `sliver`: a vertex put next to the curve between its points i and i + 1 (a thin facet
// there, which makes a near tie).
function strips(c, n, { w = 1, fold = 20, seed = 5, sliver = -1, rows = 2, even = false } = {}) {
  const t = even ? Array.from({ length: n }, (_, i) => i / (n - 1)) : places(n, seed), C = t.map(c), D = 1e-4;
  const side = (i, a) => {
    // (the curves are defined a little past their ends)
    const tan = unit(sub(c(t[i] + D), c(t[i] - D)));
    const curv = sub(sub(c(t[i] + D), C[i]), sub(C[i], c(t[i] - D)));
    // a normal across the curve: its bending's, or any one for a straight line
    let nrm = sub(curv, tan.map((x) => x * (curv[0] * tan[0] + curv[1] * tan[1] + curv[2] * tan[2])));
    if (len(nrm) < 1e-12) nrm = cross(tan, Math.abs(tan[2]) < 0.9 ? [0, 0, 1] : [1, 0, 0]);
    nrm = unit(nrm);
    const bin = cross(tan, nrm), r = (a * Math.PI) / 180;
    return nrm.map((x, k) => w * (Math.cos(r) * x + Math.sin(r) * bin[k]));
  };
  // each side `rows` rows of facets (the first row's far vertices inside the mesh, as on a part)
  const tris = [];
  for (const [s, a] of [[0, 0], [1, 180 - fold]]) {
    const R = [C];
    for (let r = 1; r <= rows; r++) R.push(C.map((p, i) => p.map((x, k) => x + r * side(i, a)[k])));
    for (let i = 0; i + 1 < n; i++) {
      for (let r = 0; r < rows; r++) {
        const A = R[r], B = R[r + 1];
        const a0 = A[i], b0 = A[i + 1], p = B[i], q = B[i + 1];
        if (s === 0 && A === C && i === sliver) {
          const m = a0.map((x, k) => (x + b0[k]) / 2 + 0.004 * (p[k] - a0[k] + q[k] - b0[k]));
          tris.push([a0, m, p], [m, b0, q], [m, q, p], [a0, b0, m]);
        } else tris.push(s ? [a0, q, b0] : [a0, b0, q], s ? [a0, p, q] : [a0, q, p]);
      }
    }
  }
  const pos = new Float32Array(9 * tris.length);
  tris.forEach((f, i) => f.forEach((p, k) => p.forEach((x, j) => (pos[9 * i + 3 * k + j] = x))));
  return { pos, C };
}
// the vertex at point p (its float32 coordinates)
function vertexAt(M, p) {
  const q = f32(p);
  for (let v = 0; v < M.V; v++) if (M.vx[3 * v] === q[0] && M.vx[3 * v + 1] === q[1] && M.vx[3 * v + 2] === q[2]) return v;
  return -1;
}
// the curve tracked from its edge i: the line's vertices (its points' indices along the curve, -1 for any other)
function track(c, n, i, opts, mesh = {}) {
  const { pos, C } = strips(c, n, mesh), M = readMesh(pos);
  const vs = C.map((p) => vertexAt(M, p)), e = edgeBetween(M, vs[i], vs[i + 1]);
  assert.ok(e >= 0);
  const res = solve(M, { lines: [{ id: 1, bases: [{ e, stop: false }] }] }, opts)[0];
  const idx = res.verts.map((v) => vs.indexOf(v));
  return idx[0] > idx[idx.length - 1] ? idx.reverse() : idx;
}
const whole = (n) => Array.from({ length: n }, (_, i) => i);

test('a line, a circle, an ellipse and a helix are tracked end to end with harmonics', () => {
  for (const [c, n] of [[line, 30], [circle(10, 0, 4), 40], [ellipse, 40], [helix, 40]]) {
    for (const i of [0, 9, n - 2]) assert.deepEqual(track(c, n, i), whole(n));
  }
});
test('lines and circles are tracked alike with harmonics on and off', () => {
  for (const [c, n] of [[line, 30], [circle(10, 0, 4), 40], [circle(25, 1, 2), 30]]) {
    for (const i of [0, 7, n - 2]) assert.deepEqual(track(c, n, i), track(c, n, i, { harmonic: false }));
  }
});
test('a near tie from a thin facet next to the curve', () => {
  for (const [c, n] of [[ellipse, 40], [helix, 40], [circle(10, 0, 4), 40]]) {
    assert.deepEqual(track(c, n, 3, undefined, { sliver: 20 }), whole(n));
  }
});
test('a border ending at a corner is not tracked on', () => {
  // the curve turns by 60 degrees at its middle point: the tracker stops there (or takes the turn as a crease)
  const corner = (t) => (t < 0.5 ? [O[0] + 20 * t, O[1], O[2]] : [O[0] + 10 + 20 * (t - 0.5) * 0.5, O[1] + 20 * (t - 0.5) * 0.866, O[2]]);
  const got = track(corner, 31, 2);
  assert.ok(got.every((x) => x >= 0 && x <= 15) || got.every((x) => x >= 0), `${got}`);
  assert.ok(got.length <= 16 || got.length === 31, `${got}`);
});
test('a line run into an arc is followed into the arc and not off it', () => {
  // straight for 10 units, then an arc of radius 8 tangent to it
  const lineArc = (t) => {
    const s = 30 * t;
    if (s <= 10) return [O[0] + s, O[1], O[2]];
    const a = (s - 10) / 8;
    return [O[0] + 10 + 8 * Math.sin(a), O[1] + 8 - 8 * Math.cos(a), O[2]];
  };
  for (const opts of [undefined, { harmonic: false }]) {
    const got = track(lineArc, 40, 2, opts);
    assert.ok(got.every((x) => x >= 0), `${got}`);
    for (let k = 1; k < got.length; k++) assert.equal(got[k], got[k - 1] + 1);
  }
});
test('a first step goes the way of fewest harmonics, and says so', () => {
  // a base edge alone: the edges within the first step's wider limit run along the border and across the facets
  for (const [c, K] of [[line, 0], [circle(10, 0, 4), 1], [ellipse, 1]]) {
    const { pos, C } = strips(c, 40, { rows: 7, w: 0.6 }), M = readMesh(pos);
    const vs = C.map((p) => vertexAt(M, p));
    const ln = [vs[10], vs[11]], le = [edgeBetween(M, vs[10], vs[11])];
    const on = choose(M, ln, le), off = choose(M, ln, le, { harmonic: false });
    assert.equal(on.w, vs[12]);
    assert.equal(off.w, vs[12]);
    assert.notEqual(off.by, 'harmonics');
    if (on.by === 'harmonics') assert.ok(on.harm.K === K && on.harm.n >= 7 && on.harm.res >= 0, JSON.stringify(on.harm));
    // along the straight border the ways across end within a few edges: enough to count a line by, and the line's way
    // is the one of no harmonics
    if (c === line) assert.equal(on.by, 'harmonics');
  }
});

test('the one edge on the line\'s circle is taken, however it folds', () => {
  // a vertex just off the circle after its point 20: the edge to it folds as the line does, the circle's own no more
  const { pos, C } = strips(circle(400, 0, 0.1), 40, { sliver: 20, even: true }), M = readMesh(pos), vs = C.map((p) => vertexAt(M, p));
  const ln = vs.slice(14, 21), le = ln.slice(1).map((v, i) => edgeBetween(M, ln[i], v)), own = edgeBetween(M, vs[20], vs[21]);
  const off = choose(M, ln, le).cands.find((c) => c.e !== own);
  M.fold[off.e] = M.fold[le[0]]; M.fold[own] = M.fold[le[0]] / 4;
  assert.ok(off.dev > 0.5 && off.dev < 1, `${off.dev}`);
  assert.equal(choose(M, ln, le).w, vs[21]);
  assert.equal(choose(M, ln, le).by, 'on the curve');
  assert.equal(choose(M, ln, le, { curveFirst: false }).w, off.w);
});

test('a line ends where its edges are suddenly of another length', () => {
  // one straight line, its second half cut in edges ten times as long; from either half, and from the other way round
  const cut = (t) => line(t < 0.5 ? t / 5.5 : 1 / 11 + (t - 0.5) * (20 / 11)), mesh = { even: true, rows: 3 };
  assert.deepEqual(track(cut, 21, 4, undefined, mesh), whole(11));
  assert.deepEqual(track(cut, 21, 15, undefined, mesh), whole(11).map((i) => i + 10));
  assert.deepEqual(track((t) => cut(1 - t), 21, 4, undefined, mesh), whole(11));
  assert.deepEqual(track(cut, 21, 4, { leap: 0 }, mesh), whole(21));
  // twice as long is no leap
  assert.deepEqual(track((t) => line(t < 0.5 ? t / 1.5 : 1 / 3 + (t - 0.5) * (4 / 3)), 21, 4, undefined, mesh), whole(21));
});
test('a line goes on past a leap from a base edge beyond it', () => {
  const cut = (t) => line(t < 0.5 ? t / 5.5 : 1 / 11 + (t - 0.5) * (20 / 11));
  const { pos, C } = strips(cut, 21, { even: true, rows: 3 }), M = readMesh(pos), vs = C.map((p) => vertexAt(M, p));
  const bases = [4, 12].map((i) => ({ e: edgeBetween(M, vs[i], vs[i + 1]), stop: false }));
  const idx = solve(M, { lines: [{ id: 1, bases }] })[0].verts.map((v) => vs.indexOf(v));
  assert.deepEqual(idx[0] > idx[idx.length - 1] ? idx.reverse() : idx, whole(21));
});
test('a leap just past the base edge is seen by the line on its other side', () => {
  const cut = (t) => line(t < 0.5 ? t / 5.5 : 1 / 11 + (t - 0.5) * (20 / 11)), mesh = { even: true, rows: 3 };
  for (const i of [7, 8, 9]) {
    assert.deepEqual(track(cut, 21, i, undefined, mesh), whole(11));
    assert.deepEqual(track((t) => cut(1 - t), 21, 19 - i, undefined, mesh), whole(11).map((k) => k + 10));
  }
  assert.deepEqual(track(cut, 21, 9, { leapOver: false }, mesh), whole(21));
});
// a straight line of edges of these lengths (units of a thirtieth of it), as a curve sampled at even places
const cutBy = (lens) => {
  const s = [0], n = lens.length;
  for (const l of lens) s.push(s[s.length - 1] + l);
  return { n: n + 1, c: (t) => { const x = t * n, i = Math.min(n - 1, Math.max(0, Math.floor(x))); return line((s[i] + (x - i) * lens[i]) / 30); } };
};
test('a short edge in a border cut evenly is no end of it, a border of short edges past it is', () => {
  const even = (k, l = 1) => Array(k).fill(l), mesh = { even: true, rows: 3 };
  const scrap = cutBy([...even(8), 0.1, ...even(8)]);
  assert.deepEqual(track(scrap.c, scrap.n, 2, undefined, mesh), whole(scrap.n));
  assert.deepEqual(track(scrap.c, scrap.n, 14, undefined, mesh), whole(scrap.n));
  assert.deepEqual(track(scrap.c, scrap.n, 2, { leapScrap: false }, mesh), whole(9));
  // what the even edges left over, at the mesh's edge
  const rest = cutBy([...even(8), 0.1]);
  assert.deepEqual(track(rest.c, rest.n, 2, undefined, mesh), whole(rest.n));
  assert.deepEqual(track(rest.c, rest.n, 2, { leapScrap: false }, mesh), whole(9));
  // short edges for good; and one short edge before long ones
  const short = cutBy([...even(8), ...even(8, 0.1)]), long = cutBy([...even(8), 0.1, ...even(4, 6)]);
  assert.deepEqual(track(short.c, short.n, 2, undefined, mesh), whole(9));
  assert.deepEqual(track(long.c, long.n, 2, undefined, mesh), whole(9));
});
test('a second base edge the line comes to by itself leaves it as it ran', () => {
  // the circle's own edge after its point 20 folds unlike the line, the two past a vertex just off it do not: the cheaper route
  const { pos, C } = strips(circle(400, 0, 0.1), 40, { sliver: 20, even: true }), M = readMesh(pos), vs = C.map((p) => vertexAt(M, p));
  const e = (i) => edgeBetween(M, vs[i], vs[i + 1]), f = M.fold[e(5)];
  const m = choose(M, vs.slice(14, 21), [14, 15, 16, 17, 18, 19].map(e)).cands.find((c) => c.e !== e(20)).w;
  M.fold[edgeBetween(M, vs[20], m)] = M.fold[edgeBetween(M, m, vs[21])] = f; M.fold[e(20)] = f / 4;
  const run = (is, opts) => { const x = solve(M, { lines: [{ id: 1, bases: is.map((i) => ({ e: e(i), stop: false })) }] }, opts)[0].verts.map((v) => vs.indexOf(v)); return x[0] > x[x.length - 1] ? x.reverse() : x; };
  assert.deepEqual(run([5]), whole(40));
  for (const is of [[5, 30], [30, 5], [5, 18, 30]]) assert.deepEqual(run(is), whole(40));
  assert.ok(run([5, 30], { along: false }).includes(-1));
});
test('a wave is told by its number and its height, and a quick one costs more than a slow one', () => {
  const wave = (k, h) => Array.from({ length: 33 }, (_, i) => [10 * i / 32, 10 * h * Math.sin((k * Math.PI * i) / 32), 0]);
  const a = spectrum(wave(3, 0.01));
  assert.ok(Math.abs(a[2] - 0.01) < 5e-4, JSON.stringify(a));
  a.forEach((x, k) => k === 2 || assert.ok(x < 5e-4, JSON.stringify(a)));
  assert.ok(wiggle(wave(1, 0.1)) < wiggle(wave(6, 0.01)));
  assert.equal(wiggle([[0, 0, 0], [1, 0, 0]]), 0);
});

test('the regions\' borders: edges between unlike regions and a region\'s rim, each once', () => {
  // a strip of three unit squares, two facets each
  const pos = [0, 1, 2].flatMap((x) => [x, 0, 0, x + 1, 0, 0, x + 1, 1, 0, x, 0, 0, x + 1, 1, 0, x, 1, 0]);
  const M = readMesh(new Float32Array(pos)), NONE = 99;
  const at = (owner) => { const s = regionBorders(M, owner, NONE); return Array.from({ length: s.length / 6 }, (_, i) => [[...s.subarray(6 * i, 6 * i + 3)].join(), [...s.subarray(6 * i + 3, 6 * i + 6)].join()].sort().join(' ')).sort(); };
  // nothing painted: no border
  assert.deepEqual(at([NONE, NONE, NONE, NONE, NONE, NONE]), []);
  // one region: the strip's rim alone
  assert.equal(at([0, 0, 0, 0, 0, 0]).length, 8);
  // two regions: the edge between them too, once
  const two = at([0, 0, 1, 1, 1, 1]);
  assert.equal(two.length, 9);
  assert.equal(two.filter((x) => x === '1,0,0 1,1,0').length, 1);
  // the middle square alone painted: its four sides, not the unpainted facets' rim
  assert.deepEqual(at([NONE, NONE, 5, 5, NONE, NONE]), ['1,0,0 1,1,0', '1,0,0 2,0,0', '1,1,0 2,1,0', '2,0,0 2,1,0']);
  // three facets on one edge, two running it one way: none painted, no border; all in one region, their rims alone; one
  // of them in a region of its own, the edge too
  const fan = readMesh(new Float32Array([[0, 1, 0], [0, -1, 0], [0, 0, 1]].flatMap((p, i) => (i ? [1, 0, 0, 0, 0, 0, ...p] : [0, 0, 0, 1, 0, 0, ...p]))));
  const borders = (owner) => regionBorders(fan, owner, NONE).length / 6;
  assert.deepEqual([[NONE, NONE, NONE], [0, 0, 0], [0, 0, 1]].map(borders), [0, 6, 7]);
});
