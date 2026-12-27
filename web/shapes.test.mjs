// Generate's values, what it asks of the module and the file's name (shapes.js), on a small catalogue.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { asked, begun, grouped, latest, nameOf, told } from './shapes.js';

const number = (id, def, min, max, whole = false) => ({ id, name: id, unit: '', default: def, min, max, whole });
const catalogue = {
  shapes: [
    { id: 'plane', name: 'Plane', what: '', params: [number('width', 4, 0.001, 100), number('nx', 4, 1, 50, true)] },
    { id: 'sphere', name: 'Sphere', what: '', params: [number('radius', 5, 0.001, 100)] },
  ],
  changes: [number('noise', 0, 0, 10), number('seed', 1, 0, 100, true)],
};

test('it begins with the defaults, or with what was kept where that still fits', () => {
  const fresh = begun(catalogue, null);
  assert.deepEqual(fresh, { shape: 'plane', values: { plane: { width: 4, nx: 4 }, sphere: { radius: 5 } }, changes: { noise: 0, seed: 1 } });
  const kept = { shape: 'sphere', values: { plane: { width: 7, nx: 2.5, gone: 3 }, sphere: { radius: 1000 } }, changes: { noise: null, seed: 9 } };
  assert.deepEqual(begun(catalogue, kept), { shape: 'sphere', values: { plane: { width: 7, nx: 4 }, sphere: { radius: 5 } }, changes: { noise: 0, seed: 9 } });
  for (const bad of [{}, { shape: 'none', values: 3, changes: 'x' }, []]) assert.deepEqual(begun(catalogue, bad), fresh);
});

test('the shapes are listed under their groups, in the catalogue\'s order', () => {
  const of = (id, group) => ({ id, group });
  const shapes = [of('plane', 'Basic'), of('cone', 'Basic'), of('loft', 'Curved')];
  assert.deepEqual(grouped(shapes), [{ name: 'Basic', shapes: shapes.slice(0, 2) }, { name: 'Curved', shapes: shapes.slice(2) }]);
  assert.deepEqual(grouped([]), []);
});

test('the module is asked by place, the changes after the shape\'s own numbers', () => {
  const state = begun(catalogue, { shape: 'sphere', changes: { noise: 0.5 } });
  assert.deepEqual(asked(catalogue, state), { index: 1, values: [5, 0.5, 1] });
  state.shape = 'plane';
  assert.deepEqual(asked(catalogue, state), { index: 0, values: [4, 4, 0.5, 1] });
});

test('the file is named by the shape and what is not its default', () => {
  const state = begun(catalogue, null);
  assert.equal(nameOf(catalogue, state), 'plane.stl');
  state.values.plane.width = 7.5;
  state.changes.noise = 0.01;
  assert.equal(nameOf(catalogue, state), 'plane-width7.5-noise0.01.stl');
});

test('of the changes that come while one is made, only the newest is made next', async () => {
  const did = [], free = [];
  const make = latest((job) => { did.push(job); return new Promise((r) => { free.push(r); }); });
  const all = make(1);
  make(2);
  assert.equal(make(3), all);
  assert.deepEqual(did, [1]);
  free[0]();
  await new Promise((r) => { setTimeout(r); });
  assert.deepEqual(did, [1, 3]);
  free[1]();
  await all;
  make(4);
  assert.deepEqual(did, [1, 3, 4]);
  // one that fails does not stop those after it
  const failing = latest(async (job) => { if (job === 'bad') throw new Error('no'); did.push(job); });
  await assert.rejects(failing('bad'));
  await failing('good');
  assert.equal(did.at(-1), 'good');
});

test('the parameters copied are the shape chosen and all its numbers, the defaults too', () => {
  const state = begun(catalogue, null);
  state.values.plane.width = 7.5;
  state.changes.noise = 0.01;
  assert.equal(told(catalogue, state), '{"shape":"plane","params":{"width":7.5,"nx":4},"changes":{"noise":0.01,"seed":1}}');
});
