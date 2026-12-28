// The workflow's steps (steps.js): what each says, and which is next.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { seamKey, stepsOf } from './steps.js';

const painted = { open: true, painted: true, groups: 42, seams: 0 };
const texts = (s) => { const { next, ...steps } = stepsOf(s); return [...Object.values(steps).map((x) => x.text), next]; };

test('the way through, a step after the other', () => {
  assert.deepEqual(texts({}), ['optional', 'no file', 'optional', '', '', null]);
  assert.deepEqual(texts({ open: true, seams: 1 }), ['1 seam', 'not painted', 'optional', '', '', 'paint']);
  assert.deepEqual(texts({ ...painted, running: true }), ['optional', 'painting…', 'optional', '', '', null]);
  assert.deepEqual(texts(painted), ['optional', '42 groups', 'optional', 'not checked', '', 'check']);
  assert.deepEqual(texts({ ...painted, building: true }), ['optional', '42 groups', 'optional', 'building…', '', null]);
  assert.deepEqual(texts({ ...painted, info: { blockers: [], demoted: 0 } }), ['optional', '42 groups', 'optional', 'valid solid', 'ready', 'export']);
});

test('problems found lead back to Edit, and an edit to Check', () => {
  const bad = { ...painted, info: { blockers: ['open edges', 'x'], demoted: 3 } };
  assert.deepEqual(texts(bad), ['optional', '42 groups', 'optional', 'not valid', 'not valid', 'edit']);
  assert.equal(stepsOf(bad).check.title, 'Not a valid solid: open edges; x');
  assert.deepEqual(texts({ ...bad, editing: true, pending: true }), ['optional', '42 groups', 'not applied', 'not checked', '', 'check']);
  assert.deepEqual(texts({ ...painted, edited: true, outdated: true }), ['optional', '42 groups', 'edited', 'out of date', '', 'check']);
});

test('faces left as facets are said of a valid solid; no solid leads nowhere', () => {
  assert.equal(stepsOf({ ...painted, info: { blockers: [], demoted: 3 } }).check.text, 'valid, 3 as facets');
  const none = stepsOf({ ...painted, refused: 'open edges' });
  assert.equal(none.check.title, 'No solid: open edges');
  assert.equal(none.next, null);
});

test('a painting made before its seams or fields changed is old, and Paint is next', () => {
  for (const [more, text] of [[{ seamsMoved: true }, 'seams changed'], [{ fields: true }, 'settings changed']]) {
    const s = stepsOf({ ...painted, info: { blockers: [], demoted: 0 }, ...more });
    assert.deepEqual([s.paint.text, s.paint.tone, s.next], [text, 'old', 'paint']);
  }
});

test('painting by hand from nothing is not told to paint', () => {
  assert.equal(stepsOf({ open: true, editing: true }).next, null);
});

test('the seams compared: the same in any order, none for the classic pipeline', () => {
  assert.equal(seamKey([1, 2, 3, 4], 1), seamKey([4, 3, 2, 1], 1));
  assert.notEqual(seamKey([1, 2], 1), seamKey([1, 3], 1));
  assert.equal(seamKey([1, 2], 0), '');
  assert.equal(seamKey([], 1), '');
});
