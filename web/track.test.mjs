import test from 'node:test';
import assert from 'node:assert/strict';
import { readMesh, solve } from './seam.js';
import { basesOf, lines, matched, shows, tracking, verts, BORNE, SURE, REACH } from './track.js';

// a plane, then an arc of 10° a chord, then a plane, in rows along y; the joins at chords 3 and 9
function sheet() {
  const p = [[0, 0]], rows = 6, tri = [];
  let turn = 0;
  for (let i = 0; i < 12; i++) {
    if (i >= 3 && i < 9) turn += 5;
    p.push([p[i][0] + Math.cos((turn * Math.PI) / 180), p[i][1] + Math.sin((turn * Math.PI) / 180)]);
    if (i >= 3 && i < 9) turn += 5;
  }
  const v = (i, k) => [p[i][0], k, p[i][1]];
  for (let i = 0; i < 12; i++) for (let k = 0; k < rows; k++) tri.push(v(i, k), v(i + 1, k), v(i + 1, k + 1), v(i, k), v(i + 1, k + 1), v(i, k + 1));
  return { M: readMesh(new Float32Array(tri.flat())), x: p.map((q) => Math.fround(q[0])) };
}
// the edges as the fronts give them: six numbers each
const rowsOf = (M) => Float32Array.from({ length: 6 * M.E }, (_, i) => M.vx[3 * (i % 6 < 3 ? M.ea : M.eb)[Math.floor(i / 6)] + (i % 3)]);

test('the fronts edges are found on the mesh', () => {
  const { M } = sheet();
  assert.deepEqual([...matched(M, rowsOf(M), 6)], Array.from({ length: M.E }, (_, e) => e));
  assert.ok([...matched(M, rowsOf(M).map((x) => x + 1), 6)].every((x) => x === -1));
});

test('one edge of a seam gives the whole of it, and stays only where the fronts bear it out', () => {
  const { M, x } = sheet();
  const on = (e, c) => M.vx[3 * M.ea[e]] === x[c] && M.vx[3 * M.eb[e]] === x[c], y = (e) => Math.min(M.vx[3 * M.ea[e] + 1], M.vx[3 * M.eb[e] + 1]);
  // three of the six edges of one join, one of the other's
  const front = (e) => (on(e, 3) && y(e) < 3) || (on(e, 9) && y(e) === 2);
  const row = (e) => ({ i: e, crease: M.ecount[e] !== 2, front: front(e), score: on(e, 3) ? 1 : 0.8, length: 1 });
  const got = lines(M, row);
  assert.equal(got.length, 2);
  assert.ok(got.every((l, k) => l.edges.length === 6 && l.edges.every((e) => on(e, k ? 9 : 3)) && l.ends.every((r) => r === 'crease')));
  assert.deepEqual(got.map((l) => l.kept), [true, false]);
  assert.ok(Math.abs(got[0].share - 0.5) < 1e-9 && Math.abs(got[1].share - 1 / 6) < 1e-9);
});

test('a line that ends in the midst of a face stays only where the fronts bear out nearly all of it', () => {
  // a flat sheet with a line of vertices along y at x = 1 up to y = 3, where its rows end: nothing goes on (flat: no border
  // shows across it, so that is not asked, `out` 0)
  const tri = [], q = (a, b, c, d) => tri.push(a, b, c, a, c, d);
  for (let y = 0; y < 3; y++) { q([0, y, 0], [1, y, 0], [1, y + 1, 0], [0, y + 1, 0]); q([1, y, 0], [2, y, 0], [2, y + 1, 0], [1, y + 1, 0]); }
  tri.push([0, 3, 0], [1, 3, 0], [0, 5, 0], [1, 3, 0], [2, 3, 0], [2, 5, 0], [1, 3, 0], [2, 5, 0], [0, 5, 0]);
  const M = readMesh(new Float32Array(tri.flat())), on = (e) => M.vx[3 * M.ea[e]] === 1 && M.vx[3 * M.eb[e]] === 1;
  const got = (many) => lines(M, (e) => ({ i: e, crease: M.ecount[e] !== 2, front: on(e) && Math.min(M.vx[3 * M.ea[e] + 1], M.vx[3 * M.eb[e] + 1]) < many, score: 1, length: 1 }), BORNE, SURE, REACH, undefined, 0);
  const [two] = got(2), [three] = got(3);
  assert.equal(two.edges.length, 3);
  assert.deepEqual([two.kept, two.loose.filter(Boolean).length], [false, 1]);
  assert.equal(three.kept, true);
});

test('a loose end is joined to a border near by, and only that near', () => {
  // the flat sheet of rows, its line along y at x = 1; the fronts were stopped along half of it, up to its middle
  // (flat: whether a border shows across it is not asked, `out` 0)
  const tri = [], n = 12;
  for (let y = 0; y < n; y++) for (let x = 0; x < 3; x++) {
    // from y = 9 on the line's vertices step aside by more than the tracker follows
    const at = (i, j) => [i + (i === 1 && j === n - 1 ? 0.75 : 0), j, 0];
    tri.push(at(x, y), at(x + 1, y), at(x + 1, y + 1), at(x, y), at(x + 1, y + 1), at(x, y + 1));
  }
  const M = readMesh(new Float32Array(tri.flat())), low = (e) => Math.min(M.vx[3 * M.ea[e] + 1], M.vx[3 * M.eb[e] + 1]);
  const on = (e) => M.vx[3 * M.ea[e]] === 1 && M.vx[3 * M.eb[e]] === 1;
  const row = (e) => ({ i: e, crease: M.ecount[e] !== 2, front: on(e) && low(e) < 6, score: 1, length: 1 });
  const [far] = lines(M, row, 0.3, 0.8, 1, undefined, 0), [near] = lines(M, row, 0.3, 0.8, 0.01, undefined, 0);
  assert.deepEqual([far.kept, far.loose.filter(Boolean).length], [false, 1]);
  assert.equal(far.joined, true);
  assert.ok(far.ways.length >= 1 && far.ways.every((e) => !far.edges.includes(e)));
  assert.deepEqual([near.joined, near.ways.length], [false, 0]);
});

test('a border shows by its fold, or by the surface bending unlike on its two sides', () => {
  const { M, x } = sheet(), at = (c) => Array.from({ length: M.E }, (_, e) => e).filter((e) => M.vx[3 * M.ea[e]] === x[c] && M.vx[3 * M.eb[e]] === x[c]);
  // by the bend alone: where the plane turns into the arc and back, not in the midst of either (a row next to
  // a join sees it too: the bend is told from a few facets)
  assert.deepEqual([1, 3, 6, 9, 11].map((c) => shows(M, at(c), Infinity)), [false, true, false, true, false]);
  // by the fold alone: a row of a flat piece has none
  assert.deepEqual([1, 3].map((c) => shows(M, at(c), undefined, Infinity)), [false, true]);
});

test('a line over a flat piece stays out however sure the fronts are', () => {
  const { M, x } = sheet(), on = (e) => M.vx[3 * M.ea[e]] === x[1] && M.vx[3 * M.eb[e]] === x[1];
  const [l] = lines(M, (e) => ({ i: e, crease: M.ecount[e] !== 2, front: on(e), score: 1, length: 1 }));
  assert.deepEqual([l.share, l.borne, l.kept, l.joined], [1, false, false, false]);
});

test('a line found is given whole, in order, and a seam drawn from its base edges runs over just it', () => {
  const { M, x } = sheet(), at = (e, c) => M.vx[3 * M.ea[e]] === x[c] && M.vx[3 * M.eb[e]] === x[c];
  const row = (e) => ({ i: e, crease: M.ecount[e] !== 2, front: at(e, 3), score: 1, length: 1 });
  const steps = tracking(M, row), first = steps.next();
  assert.deepEqual(first, { value: { done: 1, of: 6 }, done: false });
  const [l] = lines(M, row), vs = verts(M, l.whole);
  assert.equal(vs.length, 7);
  assert.equal(new Set(vs).size, 7);
  l.whole.forEach((e, k) => assert.ok(at(e, 3) && [M.ea[e], M.eb[e]].every((v) => v === vs[k] || v === vs[k + 1])));
  const over = (bases) => [...solve(M, { lines: [{ id: 0, bases }] })[0].edges].sort((a, b) => a - b), sorted = (es) => [...es].sort((a, b) => a - b);
  // the whole line: one base edge does; a part of it, or a way round a corner: stops at its ends, and what it takes between
  const whole = basesOf(M, l.whole), part = basesOf(M, l.whole.slice(1, 5));
  assert.deepEqual([whole.same, whole.bases.length, whole.bases[0].stop], [true, 1, false]);
  assert.equal(part.same, true);
  assert.deepEqual(over(part.bases), sorted(l.whole.slice(1, 5)));
  const across = Array.from({ length: M.E }, (_, e) => e).filter((e) => { const y = (v) => M.vx[3 * v + 1], X = (v) => M.vx[3 * v]; return y(M.ea[e]) === y(M.eb[e]) && y(M.ea[e]) === M.vx[3 * vs[2] + 1] && Math.min(X(M.ea[e]), X(M.eb[e])) >= x[3] - 1e-6 && Math.max(X(M.ea[e]), X(M.eb[e])) <= x[5] + 1e-6; }).sort((a, b) => Math.min(M.vx[3 * M.ea[a]], M.vx[3 * M.eb[a]]) - Math.min(M.vx[3 * M.ea[b]], M.vx[3 * M.eb[b]]));
  const bent = [...l.whole.slice(0, 2), ...across], got = basesOf(M, bent);
  assert.equal(across.length, 2);
  assert.equal(got.same, true);
  assert.deepEqual(over(got.bases), sorted(bent));
});
