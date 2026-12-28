// The pan's arithmetic (web/pan.js): node --test web/pan.test.mjs (the gate's web step runs it).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { panShift, pixelAt } from './pan.js';

const FOV = 40, W = 1300, H = 700;
// where a point (right, up, depth in the camera's axes) is drawn, in pixels, by a camera moved to `at` (right, up)
function drawn(p, at) {
  const k = H / 2 / (p[2] * Math.tan((FOV * Math.PI) / 360));
  return [W / 2 + (p[0] - at[0]) * k, H / 2 - (p[1] - at[1]) * k];
}

test('the point grabbed stays under the cursor, near or far', () => {
  for (const depth of [1e-4, 0.9, 1.4, 5e3]) {
    const p = [0.2 * depth, -0.1 * depth, depth], from = drawn(p, [0, 0]), at = [0, 0];
    let x = from[0], y = from[1];
    for (const [dx, dy] of [[13, -7], [-240, 90], [1, 0], [0, 311]]) {
      const [r, u] = panShift(dx, dy, depth, FOV, H);
      at[0] += r; at[1] += u; x += dx; y += dy;
      const now = drawn(p, at);
      assert.ok(Math.hypot(now[0] - x, now[1] - y) < 1e-6, `depth ${depth}: ${now} for ${[x, y]}`);
    }
  }
});

test('a length of so many pixels is drawn as many, near or far', () => {
  for (const depth of [1e-4, 0.9, 5e3]) {
    const long = 15 * pixelAt(depth, FOV, H), a = drawn([0, 0, depth], [0, 0]), b = drawn([long, 0, depth], [0, 0]);
    assert.ok(Math.abs(b[0] - a[0] - 15) < 1e-6, `depth ${depth}: ${b[0] - a[0]}`);
  }
});

test('a view of no height gives a finite move', () => {
  assert.ok(panShift(3, 4, 1, FOV, 0).every(Number.isFinite));
});
