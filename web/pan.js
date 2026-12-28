// The pan's arithmetic (app.js's navigation): how far the camera moves for a drag, so that the point grabbed stays
// under the cursor; and how long a pixel is on the part, which the Edit state's brush is sized by (edit.js). No page and no three.js, so that Node can test it.

// How long a pixel is `depth` in front of the camera along its view, in a view `height` pixels high of `fov` degrees up
// and down
export function pixelAt(depth, fov, height) {
  return 2 * depth * Math.tan((fov * Math.PI) / 360) / Math.max(1, height);
}

// The camera's move, [along its right, along its up], for a drag of `dx`, `dy` pixels (right and down positive) in a
// view `height` pixels high of `fov` degrees up and down, with the point grabbed `depth` in front of the camera along
// its view: a pixel is as long there across as it is up, whatever the view's aspect.
export function panShift(dx, dy, depth, fov, height) {
  const pixel = pixelAt(depth, fov, height);
  return [-dx * pixel, dy * pixel];
}
