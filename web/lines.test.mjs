// A patch's curves as the Edit state's Patch mode hands them to the module (web/lines.js, with the seam tracker
// web/seam.js), and the lines' right-click menu (what it holds, its Apply and Cancel): node --test web/lines.test.mjs
// (the gate's web step runs it). Synthetic meshes only, built here.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import * as seam from './seam.js';
import * as curve from './curve.js';
import { regionFacets, edgePair, curveWords, curvesModel, curveRefuses, readBorder, solveCurves, fitShade, unsureNote, menuPlan, lineTools, onBorder } from './lines.js';

// a gently curved sheet of n x n cells, two facets a cell, in the painting's order (nine numbers a facet), and a
// strip of walls round it (other facets, another region)
function sheet(n) {
  const at = (i, j) => [i, j, 0.02 * (i - n / 2) ** 2 - 0.01 * (j - n / 2) ** 2];
  const pos = [], owner = [];
  for (let i = 0; i < n; i++) for (let j = 0; j < n; j++) {
    for (const t of [[at(i, j), at(i + 1, j), at(i + 1, j + 1)], [at(i, j), at(i + 1, j + 1), at(i, j + 1)]]) { pos.push(...t.flat()); owner.push(0); }
  }
  // a wall along j = 0, folded down from the sheet: region 1
  for (let i = 0; i < n; i++) {
    const a = at(i, 0), b = at(i + 1, 0), c = [b[0], b[1], b[2] - 3], d = [a[0], a[1], a[2] - 3];
    for (const t of [[a, d, c], [a, c, b]]) { pos.push(...t.flat()); owner.push(1); }
  }
  return { pos: Float32Array.from(pos), owner: Uint32Array.from(owner), n };
}
// the sheet's edge on grid line i = c between rows j and j + 1, as the region's mesh numbers it
function gridEdge(M, c, j) {
  for (let e = 0; e < M.E; e++) {
    const a = M.ea[e], b = M.eb[e];
    const [xa, ya] = [M.vx[3 * a], M.vx[3 * a + 1]], [xb, yb] = [M.vx[3 * b], M.vx[3 * b + 1]];
    if (xa === c && xb === c && Math.min(ya, yb) === j && Math.max(ya, yb) === j + 1) return e;
  }
  return -1;
}
// the module's words read back (as web/wasm/src/edit.rs's curves_read reads them)
function read(w) {
  let at = 0;
  const next = () => w[at++], out = [];
  for (let n = next(), k = 0; k < n; k++) {
    const w0 = next(), way = w0 & 1 ? 'v' : 'u', jump = !!(w0 & 2), b = next(), e = next(), bases = [], edges = [];
    for (let q = 0; q < b; q++) bases.push([next(), next(), next()]);
    for (let q = 0; q < e; q++) edges.push([next(), next()]);
    assert.ok(w0 < 4, 'a way word 0 to 3');
    out.push({ way, jump, bases, edges });
  }
  assert.equal(at, w.length, 'no words after the curves');
  return out;
}

test('a region read alone: its facets in order, its border the mesh border, so a curve stops there', () => {
  const s = sheet(12), R = regionFacets(s.pos, s.owner, 0);
  assert.equal(R.of.length, 2 * 12 * 12);
  assert.deepEqual([...R.of.slice(0, 3)], [0, 1, 2]);
  const M = seam.readMesh(R.pos);
  // a line on i = 6, from one base edge in the middle: tracked to both borders
  const e = gridEdge(M, 6, 5);
  assert.ok(e >= 0);
  const [r] = seam.solve(M, { lines: [{ id: 1, way: 'u', bases: [{ e, stop: false }] }], next: 2 });
  assert.equal(r.edges.filter((x) => x >= 0).length, 12);
  assert.deepEqual(r.ends.map((x) => x.reason), ['crease', 'crease']);
  // its border edges have one facet there: no pair
  const border = gridEdge(M, 0, 3);
  assert.equal(edgePair(M, R.of, seam, border), null);
  assert.deepEqual(edgePair(M, R.of, seam, e).length, 2);
});

test('curves to words and back: the module reads what the page drew, and the page draws again what the module keeps', () => {
  const s = sheet(12), R = regionFacets(s.pos, s.owner, 0), M = seam.readMesh(R.pos);
  const model = { lines: [
    { id: 1, way: 'u', jump: false, bases: [{ e: gridEdge(M, 6, 5), stop: false }] },
    { id: 2, way: 'v', jump: true, bases: [{ e: gridEdge(M, 3, 2), stop: false }, { e: gridEdge(M, 3, 8), stop: true }] },
  ], next: 3 };
  const res = seam.solve(M, model), w = curveWords(M, R.of, seam, model, res), got = read(w);
  assert.equal(got.length, 2);
  assert.deepEqual(got.map((c) => c.way), ['u', 'v']);
  // the second marked a curvature break: its way word 1 + 2
  assert.deepEqual(got.map((c) => c.jump), [false, true]);
  assert.equal(w[1], 0);
  assert.equal(got[0].edges.length, 12);
  assert.deepEqual(got[1].bases.map((b) => b[2]), [0, 1]);
  // each edge's two facets the painting's, of the region, side by side
  for (const c of got) for (const [a, b] of c.edges) { assert.ok(a < b && s.owner[a] === 0 && s.owner[b] === 0); }
  // the stop holds the second's far end: it ends at its base edge on row 8
  assert.equal(res[1].ends[1].reason, 'stop');
  // the module's info (its guides: way and base edges) gives the same lines, solved the same
  const back = curvesModel(M, R.of, seam, got.map((c, k) => ({ way: c.way, jump: c.jump, bases: c.bases, use: k ? 'loose' : 'used', why: k ? 'not followed' : 'used' })));
  assert.deepEqual(back, { lines: model.lines.map((l, k) => ({ ...l, use: k ? 'loose' : 'used', why: k ? 'not followed' : 'used' })), next: 3 });
  assert.deepEqual(seam.solve(M, back).map((r) => r.edges), res.map((r) => r.edges));
});

test('a fitted curve to words and back; one of a single point, or off the mesh, is left out', () => {
  const s = sheet(12), R = regionFacets(s.pos, s.owner, 0), M = seam.readMesh(R.pos);
  const v = (x, y) => { for (let q = 0; q < M.V; q++) if (M.vx[3 * q] === x && M.vx[3 * q + 1] === y) return q; return -1; };
  const tol = Math.fround(0.02), fitted = { id: 1, way: 'v', jump: true, bases: [], points: [v(0, 3), v(5, 5), v(12, 8)], closed: false, tol };
  const c = curve.fitCurve(M, fitted.points, tol);
  assert.ok(c.ok, c.why);
  const model = { lines: [fitted, { ...fitted, id: 2, points: [v(1, 1)] }, { ...fitted, id: 3 }], next: 4 };
  const res = [{ id: 1, curve: c, why: null }, { id: 2, curve: null, why: 'one' }, { id: 3, curve: c, why: 'off the mesh' }];
  const w = curveWords(M, R.of, seam, model, res, null, curve), f = new Float32Array(w.buffer);
  const [n, way, p, x] = w;
  assert.deepEqual([n, way, p, f[4]], [1, 4 + 2 + 1, 3, tol]);
  assert.equal(w.length, 5 + 2 * p + 6 * x);
  // each point a facet of the region and its corner; each crossing on its side, near the curve's place
  const corner = (t, k) => [0, 1, 2].map((q) => s.pos[9 * t + 3 * (k % 3) + q]);
  const points = [0, 1, 2].map((i) => [w[5 + 2 * i], w[6 + 2 * i]]);
  assert.deepEqual(points.map(([t, k]) => corner(t, k).slice(0, 2)), [[0, 3], [5, 5], [12, 8]]);
  for (let i = 0; i < x; i++) {
    const o = 5 + 2 * p + 6 * i, [t, k, share] = [w[o], w[o + 1], f[o + 2]], a = corner(t, k), b = corner(t, k + 1);
    assert.ok(s.owner[t] === 0 && k < 3 && share >= 0 && share <= 1);
    assert.ok(Math.hypot(...a.map((q, j) => q + share * (b[j] - q) - f[o + 3 + j])) < 0.1);
  }
  const back = curvesModel(M, R.of, seam, [{ way: 'v', jump: true, points, tol, bases: [], use: 'used', why: 'used' }]);
  assert.deepEqual(back, { lines: [{ ...fitted, use: 'used', why: 'used' }], next: 2 });
  // it is no wall, though it has no base edge off the border
  assert.equal(onBorder({ place: [] }, fitted), false);
});

test('a curve whose base edges left the region is dropped; none: no words but the count', () => {
  const s = sheet(8), R = regionFacets(s.pos, s.owner, 0), M = seam.readMesh(R.pos);
  // facets of the wall (region 1) are not the region's
  const wall = s.owner.indexOf(1);
  assert.deepEqual(curvesModel(M, R.of, seam, [{ way: 'u', bases: [[wall, wall + 1, 0]] }]), { lines: [], next: 1 });
  assert.deepEqual([...curveWords(M, R.of, seam, { lines: [], next: 1 }, [])], [0]);
});

// the edge between the sheet's grid points (i, j) and (i2, j2)
function edgeAt(M, i, j, i2, j2) {
  const v = (x, y) => { for (let q = 0; q < M.V; q++) if (M.vx[3 * q] === x && M.vx[3 * q + 1] === y) return q; return -1; };
  return seam.edgeBetween(M, v(i, j), v(i2, j2));
}
const one = (e, more = {}) => ({ lines: [{ id: 1, way: 'u', jump: false, bases: [{ e, stop: false }], ...more }], next: 2 });

test('a wall: from one border edge the whole side, corner to corner; its words name the faces beside it, and come back', () => {
  const s = sheet(12), R = regionFacets(s.pos, s.owner, 0), M = seam.readMesh(R.pos);
  const B = readBorder(M, R.of, seam, s.pos, s.owner, 0);
  assert.equal(B.loop.length, 48);
  assert.equal(B.stops.filter((x) => x === 'corner').length, 4);
  // along j = 0 region 1 lies beside it; along i = 12 the mesh ends
  for (const [e, region] of [[edgeAt(M, 5, 0, 6, 0), 1], [edgeAt(M, 12, 3, 12, 4), null]]) {
    const model = one(e), [r] = solveCurves(M, B, seam, model);
    assert.ok(r.wall && r.edges.length === 12 && r.verts.length === 13);
    assert.deepEqual(r.ends.map((x) => x.reason), ['corner', 'corner']);
    assert.equal(r.edges[r.bases[0]], e);
    const [c] = read(curveWords(M, R.of, seam, model, [r], B));
    assert.equal(c.edges.length, 12);
    for (const [a, b] of c.edges) {
      assert.equal(s.owner[a], 0);
      if (region === null) assert.ok(b >= 0xfffffffd); else assert.equal(s.owner[b], region);
    }
    const back = curvesModel(M, R.of, seam, [{ way: 'u', jump: false, bases: c.bases }], B);
    assert.deepEqual(back.lines.map((l) => l.bases), model.lines.map((l) => l.bases));
    // without the border read, no pair: as before walls
    assert.deepEqual([...curveWords(M, R.of, seam, model, [r])], [0]);
  }
  // inner curves are tracked as they were, beside a wall
  const e = gridEdge(M, 6, 5), both = { lines: [...one(edgeAt(M, 5, 0, 6, 0)).lines, { id: 2, way: 'v', jump: false, bases: [{ e, stop: false }] }], next: 3 };
  const res = solveCurves(M, B, seam, both);
  assert.deepEqual([res[0].wall, res[1].wall], [true, undefined]);
  assert.deepEqual(res[1], seam.solve(M, { lines: [both.lines[1]] })[0]);
});

test('a wall runs corner to corner whatever is beside it; stop flags hold it; base edges never join round a corner', () => {
  const s = sheet(12);
  // the wall's half past i = 6 another region's
  for (let f = 2 * 12 * 12 + 2 * 6; f < s.owner.length; f++) s.owner[f] = 2;
  const R = regionFacets(s.pos, s.owner, 0), M = seam.readMesh(R.pos), B = readBorder(M, R.of, seam, s.pos, s.owner, 0);
  const at = (i) => edgeAt(M, i, 0, i + 1, 0), solve = (...bases) => solveCurves(M, B, seam, one(0, { bases }))[0];
  const whole = solve({ e: at(2), stop: false });
  assert.equal(whole.edges.length, 12);
  assert.deepEqual(whole.ends.map((x) => x.reason), ['corner', 'corner']);
  const order = B.place[at(2)] < B.place[at(8)] ? [at(2), at(8)] : [at(8), at(2)];
  assert.equal(solve({ e: order[0], stop: true }, { e: order[1], stop: true }).edges.length, 7);
  // past a corner: not joined
  const round = solve({ e: at(2), stop: false }, { e: edgeAt(M, 12, 3, 12, 4), stop: false }), other = solve({ e: edgeAt(M, 12, 3, 12, 4), stop: false }, { e: at(2), stop: false });
  assert.ok(round.broken.length === 1 && other.broken.length === 1);
});

test('what a click may not take: a wall\'s curve inner edges, an inner curve the border, any a hole\'s border', () => {
  const s = sheet(12);
  // a hole: the four cells about (6, 6) another region's
  for (const [i, j] of [[5, 5], [5, 6], [6, 5], [6, 6]]) for (const k of [0, 1]) s.owner[2 * (12 * i + j) + k] = 3;
  const R = regionFacets(s.pos, s.owner, 0), M = seam.readMesh(R.pos), B = readBorder(M, R.of, seam, s.pos, s.owner, 0);
  assert.equal(B.loop.length, 48);
  const wall = edgeAt(M, 5, 0, 6, 0), inner = gridEdge(M, 2, 5), hole = edgeAt(M, 5, 5, 6, 5);
  const [w, c] = [one(wall).lines[0], one(inner).lines[0]];
  assert.equal(curveRefuses(M, B, null, wall), null);
  assert.equal(curveRefuses(M, B, null, inner), null);
  assert.match(curveRefuses(M, B, null, hole), /hole/);
  assert.equal(curveRefuses(M, B, w, edgeAt(M, 7, 0, 8, 0)), null);
  assert.match(curveRefuses(M, B, w, inner), /is a wall/);
  assert.match(curveRefuses(M, B, c, wall), /inside the patch/);
});

test('a border with no corner: a wall runs between the changes of the face beside it, or between its base edges only', () => {
  // a flat disc of 24 spokes and 3 rings
  const pos = [], at = (k, j) => [k * Math.cos(j * Math.PI / 12), k * Math.sin(j * Math.PI / 12), 0];
  for (let k = 0; k < 3; k++) for (let j = 0; j < 24; j++) {
    const q = [at(k, j), at(k + 1, j), at(k + 1, (j + 1) % 24), at(k, (j + 1) % 24)];
    pos.push(...q[0], ...q[1], ...q[2]);
    if (k) pos.push(...q[0], ...q[2], ...q[3]);
  }
  const P = Float32Array.from(pos), owner = new Uint32Array(P.length / 9), R = regionFacets(P, owner, 0), M = seam.readMesh(R.pos);
  const B = readBorder(M, R.of, seam, P, owner, 0), run = (...k) => solveCurves(M, B, seam, one(0, { bases: k.map((i) => ({ e: B.loop[i], stop: false })) }))[0];
  assert.ok(B.loop.length === 24 && B.stops.every((x) => x === null));
  assert.equal(run(3).edges.length, 1);
  assert.equal(run(20, 2).edges.length, 7);
  assert.deepEqual(run(20, 2).ends.map((x) => x.reason), ['smooth', 'smooth']);
  // the outer ring two other regions', a third of it and the rest: the disc within has two changes beside it
  const last = 24 + 2 * 24;
  for (let f = last; f < owner.length; f++) owner[f] = f < last + 16 ? 1 : 2;
  const R2 = regionFacets(P, owner, 0), M2 = seam.readMesh(R2.pos), B2 = readBorder(M2, R2.of, seam, P, owner, 0);
  const cuts = B2.stops.map((x, i) => (x ? i : -1)).filter((i) => i >= 0);
  assert.deepEqual(cuts.map((i) => B2.stops[i]), ['neighbour', 'neighbour']);
  const r = solveCurves(M2, B2, seam, one(B2.loop[(cuts[0] + 1) % 24]))[0];
  assert.ok([8, 16].includes(r.edges.length));
  assert.deepEqual(r.ends.map((x) => x.reason), ['neighbour', 'neighbour']);
});

test('a patch\'s fit against the painting\'s tolerance: green within it, blue more than twice finer, yellow to red past it', () => {
  assert.equal(fitShade(0.01, 0.01).band, 'fits');
  assert.equal(fitShade(0.005, 0.01).band, 'fits');
  assert.equal(fitShade(0.0049, 0.01).band, 'below');
  assert.equal(fitShade(0, 0.01).band, 'below');
  const [near, far, beyond] = [0.0101, 0.04, 4].map((w) => fitShade(w, 0.01));
  assert.deepEqual([near.band, far.band, beyond.band], ['above', 'above', 'above']);
  assert.match(near.colour, /^hsl\(48 /);
  assert.match(far.colour, /^hsl\(0 /);
  assert.equal(far.colour, beyond.colour);
  for (const [w, t] of [[NaN, 1], [1, 0], [1, -1], [-1, 1], [undefined, 1], [1, Infinity]]) assert.equal(fitShade(w, t), null);
});

// ── the right click's menu ─────────────────────────────────────────────────
const KINDS = [{ key: '', label: 'seam', add: 'Add seam' }];
const keys = (items) => items.map((x) => `${x.key}${x.disabled ? '-' : ''}`);

test('the menu, nothing tracked: only what the pointer is on, or Add', () => {
  const none = menuPlan({ word: 'seam', add: 'Add seam', arm: false, active: null, t: null, kinds: KINDS });
  assert.equal(none.track, null);
  assert.equal(none.here, null);
  assert.deepEqual(keys(none.rest), ['arm:']);
  const line = menuPlan({ word: 'seam', add: 'Add seam', arm: false, active: null, t: { kind: 'line', name: 'Seam 2' }, kinds: KINDS, more: [{ key: 'jump', label: 'J', title: '' }] });
  assert.equal(line.track, null);
  assert.deepEqual(keys(line.here.items), ['choose', 'mx:jump', 'unline']);
  const free = menuPlan({ word: 'seam', add: 'Add seam', arm: false, active: null, t: { kind: 'free', why: null, whyBase: null }, kinds: KINDS });
  assert.deepEqual(keys(free.here.items), ['new:']);
  // an edge no line takes: said on the button, which does nothing
  const crease = menuPlan({ word: 'seam', add: 'Add seam', arm: false, active: null, t: { kind: 'free', why: 'a crease', whyBase: null }, kinds: KINDS });
  assert.deepEqual(keys(crease.here.items), ['new:-']);
  assert.equal(crease.here.items[0].title, 'a crease');
});

test('the menu, Add pressed and no line begun: Apply has nothing to keep, Cancel ends Add', () => {
  const p = menuPlan({ word: 'seam', add: 'Add seam', arm: true, active: null, t: null, kinds: KINDS });
  assert.deepEqual(keys(p.track.items), ['apply-', 'cancel']);
  assert.match(p.track.items[1].title, /Ends Add seam/);
  assert.equal(p.here, null);
  assert.deepEqual(p.rest, []);
});

test('the menu, a line tracked: Apply and Cancel first, then what the pointer is on', () => {
  const active = { name: 'Seam 1', fresh: true, changed: false, back: true };
  const base = menuPlan({ word: 'seam', add: 'Add seam', arm: true, active, kinds: KINDS, t: { kind: 'base', name: 'Seam 1', index: 1, count: 3, stop: false, outer: false } });
  assert.deepEqual(keys(base.track.items), ['apply', 'cancel']);
  assert.match(base.track.head, /being drawn/);
  // a stop between two base edges does nothing: not offered
  assert.deepEqual(keys(base.here.items), ['flag-', 'unbase', 'unline']);
  const outer = menuPlan({ word: 'seam', add: 'Add seam', arm: false, active: { ...active, fresh: false }, kinds: KINDS, t: { kind: 'base', name: 'Seam 1', index: 0, count: 3, stop: true, outer: true } });
  assert.match(outer.track.head, /active$/);
  assert.equal(outer.here.items[0].label, 'Remove stop');
  const edge = menuPlan({ word: 'seam', add: 'Add seam', arm: false, active, kinds: KINDS, t: { kind: 'edge', name: 'Seam 1', tail: false } });
  assert.deepEqual(keys(edge.here.items), ['stop-', 'base', 'unline']);
  // an edge on no line: one more base edge of the active line, or a line of each kind begun from it
  const uv = [{ key: 'u', label: 'U curve', add: 'Add U curve' }, { key: 'v', label: 'V curve', add: 'Add V curve' }];
  const free = menuPlan({ word: 'curve', add: 'Add U curve', arm: false, active, kinds: uv, t: { kind: 'free', why: null, whyBase: 'not on this wall' } });
  assert.deepEqual(keys(free.here.items), ['base-', 'new:u', 'new:v']);
  assert.deepEqual(free.rest, []);
});

test('the menu on the border: it is set as a guide of either way, whatever the next line is', () => {
  const uv = [{ key: 'u', label: 'U curve', add: 'Add U curve' }, { key: 'v', label: 'V curve', add: 'Add V curve' }];
  const base = { word: 'curve', add: 'Add U curve', arm: false, active: null, kinds: uv, borders: [{ key: 'u', label: 'Set border as U guide', title: 'U' }, { key: 'v', label: 'Set border as V guide', title: 'V' }] };
  const t = { kind: 'free', border: true, vertex: true, why: null, whyBase: null, whyBorder: null };
  assert.deepEqual(keys(menuPlan({ ...base, t }).here.items), ['border:u', 'border:v']);
  assert.deepEqual(keys(menuPlan({ ...base, fit: true, t }).here.items), ['border:u', 'border:v', 'new:u', 'new:v']);
  // just beside the part no vertex is meant
  assert.deepEqual(keys(menuPlan({ ...base, fit: true, t: { ...t, vertex: false } }).here.items), ['border:u', 'border:v']);
  // a hole's: said on the buttons
  assert.deepEqual(keys(menuPlan({ ...base, t: { ...t, whyBorder: 'a hole' } }).here.items), ['border:u-', 'border:v-']);
  // an active wall takes one more edge of its side too
  const active = { name: 'U curve 1', fresh: false, changed: false, back: true };
  assert.deepEqual(keys(menuPlan({ ...base, active, t }).here.items), ['base', 'border:u', 'border:v']);
  assert.match(menuPlan({ ...base, active, t }).here.items[1].title, /U curve 1 is done and kept/);
});

test('set from the menu the border is a wall of that way, Add pressed or not', () => {
  const S = sheet(8), R = regionFacets(S.pos, S.owner, 0), M = seam.readMesh(R.pos), border = readBorder(M, R.of, seam, S.pos, S.owner, 0);
  const { B, pick } = tools(M, { seam: { ...seam, solve: (m, model) => solveCurves(m, border, seam, model) }, newLine: () => ({ way: 'u', jump: false }),
    borders: () => ['u', 'v'].map((key) => ({ key, label: key, title: key })), refuse: (e, l) => curveRefuses(M, border, l, e) });
  const e = gridEdge(M, 0, 3);
  assert.ok(pick({ kind: 'free', edge: e, border: true }, 'border:v'));
  const [l] = B.model.lines;
  assert.deepEqual([l.way, l.jump, l.bases], ['v', false, [{ e, stop: false }]]);
  assert.ok(B.res[0].wall && B.res[0].edges.length === 8, 'the whole side');
  assert.equal(B.arm, false);
});

// the tools over a state, with nothing of the page: what is drawn goes nowhere, the menu is driven by its buttons' keys
function tools(M, more = {}) {
  const B = { M, pick: null, model: { lines: [], next: 1 }, res: [], chosen: null, arm: false, hover: null, menu: null, since: null, undo: [], redo: [], drawn: { lines: [], hover: [] }, said: '' };
  const Stub = class { constructor(g, m) { this.geometry = g; this.material = m ?? {}; this.userData = {}; } setAttribute() {} clone() { return this; } dispose() {} };
  const THREE = { Vector3: Stub, Vector2: Stub, Raycaster: Stub, Color: Stub, BufferGeometry: Stub, BufferAttribute: Stub, Points: Stub, PointsMaterial: Stub };
  let click = null;
  const menuEl = { hidden: true, style: {}, innerHTML: '', offsetWidth: 0, offsetHeight: 0, parentElement: { getBoundingClientRect: () => ({ left: 0, top: 0, width: 800, height: 600 }) },
    addEventListener: (what, f) => { if (what === 'click') click = f; } };
  const T = lineTools(B, { THREE, group: { add() {}, remove() {} }, camera: {}, renderer: { domElement: { style: {} } }, wideSegments: () => new Stub(new Stub(), new Stub()), wideLines: new Set(), DISC: null, seam, partSize: () => 1,
    menuEl, on: () => true, busy: () => false, say: (text) => { B.said = text; }, render() {}, name: (id) => `Seam ${id}`, word: 'seam', add: () => 'Add seam', first: () => 'first', look: () => ({ halo: 1, core: 1, color: '#fff' }), crease: 'a crease', ...more });
  // the menu opened on `t` and its button `key` clicked (as the page: refused when it is not there or disabled)
  const pick = (t, key) => {
    T.openMenu(t, 10, 10);
    const b = new RegExp(`<button data-m="${key}"( disabled)?`).exec(menuEl.innerHTML);
    assert.ok(b, `no ${key} in the menu: ${menuEl.innerHTML}`);
    click({ target: { closest: () => ({ dataset: { m: key }, disabled: !!b[1] }) } });
    return !b[1];
  };
  return { B, T, pick, menuEl };
}
const basesOf = (B, id) => B.model.lines.find((l) => l.id === id)?.bases.map((p) => [p.e, p.stop]);

test('the menu on a mesh: Apply keeps the line, Cancel drops one being drawn and puts one made active back', () => {
  const S = sheet(8), R = regionFacets(S.pos, S.owner, 0), M = seam.readMesh(R.pos);
  const { B, T, pick, menuEl } = tools(M);
  const e = (c, j) => { const x = gridEdge(M, c, j); assert.ok(x >= 0); return x; };
  // Add pressed, no line begun: Apply is not to be had, Cancel lets Add go
  T.arm(true);
  assert.equal(pick(null, 'apply'), false);
  assert.equal(B.arm, true);
  pick(null, 'cancel');
  assert.equal(B.arm, false);
  assert.equal(menuEl.hidden, true);
  // a line begun from the menu on an edge on no line, then dropped by Cancel: nothing of it kept, Add still pressed
  T.arm(true);
  pick({ kind: 'free', edge: e(4, 3) }, 'new:');
  assert.equal(B.model.lines.length, 1);
  assert.equal(B.chosen, 1);
  pick(null, 'cancel');
  assert.equal(B.model.lines.length, 0);
  assert.equal(B.chosen, null);
  assert.equal(B.arm, true);
  // begun again and applied: kept, let go, the next click begins another
  T.armClick(e(4, 3));
  const id = B.chosen;
  pick(null, 'apply');
  assert.equal(B.chosen, null);
  assert.equal(B.arm, true);
  assert.deepEqual(basesOf(B, id), [[e(4, 3), false]]);
  T.arm(false);
  // made active from the menu on its line, changed (a base edge more, a stop), cancelled: as it was, let go, one step
  const r = T.lineOf(id), on = r.edges.find((x) => x >= 0 && x !== e(4, 3));
  assert.deepEqual(T.plan({ kind: 'line', id, edge: on }).here.items.map((x) => x.key), ['choose', 'unline']);
  pick({ kind: 'line', id, edge: on }, 'choose');
  assert.equal(B.chosen, id);
  assert.match(T.plan(null).track.items[1].title, /Nothing of Seam \d+ changed/);
  pick({ kind: 'edge', id, edge: on }, 'base');
  assert.equal(basesOf(B, id).length, 2);
  T.flag(id, 0);
  assert.match(T.plan(null).track.items[1].title, /put back as it was/);
  const steps = B.undo.length;
  pick(null, 'cancel');
  assert.deepEqual(basesOf(B, id), [[e(4, 3), false]]);
  assert.equal(B.chosen, null);
  assert.equal(B.undo.length, steps + 1);
  // Undo takes the Cancel back
  T.step(B.undo, B.redo);
  assert.equal(basesOf(B, id).length, 2);
  // made active and applied with a change: the change stays
  T.choose(id);
  T.flag(id, 0);
  const kept = basesOf(B, id);
  pick(null, 'apply');
  assert.deepEqual(basesOf(B, id), kept);
  assert.equal(B.chosen, null);
  // made active with nothing changed: Cancel only lets it go, no step
  T.choose(id);
  const n = B.undo.length;
  pick(null, 'cancel');
  assert.equal(B.undo.length, n);
  assert.equal(B.chosen, null);
  assert.deepEqual(basesOf(B, id), kept);
});

test('the menu goes with the lines it was opened on; what Cancel keeps is the active line\'s or nothing', () => {
  const S = sheet(8), R = regionFacets(S.pos, S.owner, 0), M = seam.readMesh(R.pos);
  const { B, T, menuEl } = tools(M);
  const e = gridEdge(M, 4, 3);
  T.armClick(e);
  const id = B.chosen;
  T.flag(id, 0);
  // open on its base edge, then a step of the history: closed, so no button acts on a base edge that is no more
  T.openMenu({ kind: 'base', id, index: 0, edge: e }, 10, 10);
  assert.equal(menuEl.hidden, false);
  T.step(B.undo, B.redo);
  assert.equal(menuEl.hidden, true);
  assert.equal(B.menu, null);
  // a stop asked of a base edge that is not there: nothing, no throw
  const n = B.undo.length;
  T.flag(id, 7);
  T.flag(99, 0);
  assert.equal(B.undo.length, n);
  // what is kept names another line (the caller numbered its lines again): Cancel changes nothing, the line is let go
  T.arm(false);
  T.choose(id);
  T.flag(id, 0);
  B.since.id = 99;
  assert.match(T.plan(null).track.items[1].title, /cannot be put back/);
  const kept = basesOf(B, id), steps = B.undo.length;
  T.cancel();
  assert.deepEqual(basesOf(B, id), kept);
  assert.equal(B.undo.length, steps);
  assert.equal(B.chosen, null);
});

// ── curves fitted through vertices (curve.js) ──────────────────────────────
test('the menu switches between tracking and fitting, where the caller has curves', () => {
  const base = { word: 'seam', add: 'Add seam', arm: true, active: null, t: null, kinds: KINDS };
  assert.deepEqual(keys(menuPlan(base).rest), []);
  assert.deepEqual(keys(menuPlan({ ...base, fit: false }).rest), ['fit']);
  assert.deepEqual(keys(menuPlan({ ...base, fit: true }).rest), ['track']);
  const active = { name: 'Seam 1', fresh: true, changed: true, back: true, curve: true };
  const point = menuPlan({ ...base, fit: true, active, t: { kind: 'point', name: 'Seam 1', index: 0, count: 2, closed: false } });
  assert.deepEqual(keys(point.here.items), ['unpoint', 'loop-', 'unline']);
  assert.deepEqual(keys(menuPlan({ ...base, fit: true, active, t: { kind: 'curve', name: 'Seam 1', count: 3, closed: false } }).here.items), ['point', 'loop', 'unline']);
  // a curve active takes points whatever the next line is to be
  assert.deepEqual(keys(menuPlan({ ...base, fit: false, active, t: { kind: 'free', why: null, whyBase: null } }).here.items), ['point', 'new:']);
});

test('a curve drawn point by point beside a tracked line: its edges shut, its points put in order, undone, cancelled', () => {
  const S = sheet(8), R = regionFacets(S.pos, S.owner, 0), M = seam.readMesh(R.pos);
  const { B, T, pick } = tools(M, { curve, curveTol: () => 0.05 });
  // the border's vertices in order: two far apart, and one between them
  const loop = readBorder(M, R.of, seam, S.pos, S.owner, 0).verts, n = loop.length, inner = Array.from({ length: M.V }, (_, v) => v).filter((v) => !M.creaseV[v]);
  T.arm(true);
  T.armClick(gridEdge(M, 4, 3));
  const tracked = T.lineOf(1).edges;
  T.apply();
  pick(null, 'fit');
  assert.equal(B.fit, true);
  T.act({ kind: 'fit', vertex: loop[0] });
  assert.equal(B.chosen, 2);
  // one point is no line: Apply keeps on, Add let go drops it
  T.apply();
  assert.equal(B.chosen, 2);
  T.arm(false);
  assert.deepEqual(B.model.lines.map((l) => l.id), [1]);
  T.arm(true);
  T.act({ kind: 'fit', vertex: loop[0] });
  const id = B.chosen;
  T.act({ kind: 'point', id, vertex: loop[n >> 1] });
  const r = T.lineOf(id);
  assert.ok(r.curve.ok && r.edges.length > 0 && r.length > 0, B.said);
  assert.deepEqual(T.lineOf(1).edges, tracked);
  const near = inner.reduce((a, b) => (Math.abs(curve.fitCurve(M, [loop[0], b, loop[n >> 1]], 0.05).length - r.length) < Math.abs(curve.fitCurve(M, [loop[0], a, loop[n >> 1]], 0.05).length - r.length) ? b : a));
  T.act({ kind: 'point', id, vertex: near });
  assert.deepEqual(T.modelOf(id).points, [loop[0], near, loop[n >> 1]]);
  T.step(B.undo, B.redo);
  assert.deepEqual(T.modelOf(id).points, [loop[0], loop[n >> 1]]);
  T.step(B.redo, B.undo);
  pick({ kind: 'point', id, index: 1, vertex: near }, 'loop');
  assert.equal(T.modelOf(id).closed, true);
  pick({ kind: 'point', id, index: 1, vertex: near }, 'unpoint');
  assert.equal(T.modelOf(id).closed, false);
  T.apply();
  // made active, a point taken away, cancelled: as it was
  T.choose(id);
  T.addPoint(id, near);
  T.cancel();
  assert.deepEqual(T.modelOf(id).points, [loop[0], loop[n >> 1]]);
  // the switch back: the next is tracked, the curve stays one
  T.choose(id);
  pick(null, 'track');
  assert.ok(!B.fit && T.isCurve(T.modelOf(id)) && B.chosen === id);
});

test('a patch its vertices do not tell between them is said to be, any other not', () => {
  const fmt = (x) => x.toFixed(3);
  for (const info of [undefined, null, {}, { unsure: false, between: 1 }]) assert.equal(unsureNote(info, fmt), '');
  assert.match(unsureNote({ unsure: true, between: 0.0042 }, fmt), /^Unsure between its vertices: .*0\.004 mm/);
  assert.doesNotMatch(unsureNote({ unsure: true, between: null }, fmt), /null|NaN|undefined/);
});
