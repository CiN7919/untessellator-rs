// The pan's arithmetic (app.js's navigation): how far the camera moves for a drag, so that the point grabbed stays
// under the cursor. No page and no three.js, so that Node can test it.

// The camera's move, [along its right, along its up], for a drag of `dx`, `dy` pixels (right and down positive) in a
// view `height` pixels high of `fov` degrees up and down, with the point grabbed `depth` in front of the camera along
// its view: a pixel is as long there across as it is up, whatever the view's aspect.
export function panShift(dx, dy, depth, fov, height) {
  const pixel = 2 * depth * Math.tan((fov * Math.PI) / 360) / Math.max(1, height);
  return [-dx * pixel, dy * pixel];
}
