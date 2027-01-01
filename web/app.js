// Untessellator in the browser: open an STL (or OpenCTM), preview it, paint it with the core crate built for
// WebAssembly (worker.js, pkg/untessellator_web.wasm) at the tolerances given or read from the mesh, and show the
// painting coloured by group, type, deviation or face distance, with the fitted surfaces of the groups chosen.
import * as THREE from 'three';
import { OrbitControls } from 'three/addons/controls/OrbitControls.js';
import { GLTFLoader } from 'three/addons/loaders/GLTFLoader.js';
import { STLLoader } from 'three/addons/loaders/STLLoader.js';
import { LineSegments2 } from 'three/addons/lines/LineSegments2.js';
import { LineSegmentsGeometry } from 'three/addons/lines/LineSegmentsGeometry.js';
import { LineMaterial } from 'three/addons/lines/LineMaterial.js';
import { brepState, checkSaid, foundSaid, sheetsSaid } from './brep.js';
import { editState, colourFacet, surfOf, splitGeometry } from './edit.js';
import { navCube } from './navcube.js';
import { panShift, pixelAt } from './pan.js';
import { barrierState } from './barriers.js';
import * as lines from './lines.js';
import * as seam from './seam.js';
import * as track from './track.js';
import * as curve from './curve.js';
import * as store from './store.js';
import { hints } from './hints.js';
import { seamKey, stepsOf } from './steps.js';
import { generateState } from './shapes.js';

const $ = (id) => document.getElementById(id);
// the one-file page (web/build.sh's dist/untessellator.html) carries the module and the worker inside it
// (window.UNTESSELLATOR: the module in base64, the worker's source); served, the worker is worker.js beside the page,
// its source fetched here (null when it did not load: no worker can start)
const ONE = window.UNTESSELLATOR ?? null;
// what the page fetches itself is asked of the server each time (unchanged: answered so, not sent again): a reload, even a
// forced one, may leave these to the browser's cache, and an older module then runs under newer scripts
const FRESH = { cache: 'no-cache' };
const workerSource = ONE ? ONE.worker : await fetch(new URL('worker.js', import.meta.url), FRESH).then((r) => (r.ok ? r.text() : null), () => null);
window.untessellatorReady = true;
hints();

// ── the scene ───────────────────────────────────────────────────────────────
const view = $('view');
const renderer = new THREE.WebGLRenderer({ antialias: true });
renderer.setPixelRatio(window.devicePixelRatio);
view.append(renderer.domElement);
const scene = new THREE.Scene();
// the preview's background: the theme's (--bg), again each time the theme changes
const themeBackground = () => { scene.background = new THREE.Color(getComputedStyle(document.documentElement).getPropertyValue('--bg').trim()); };
themeBackground();
document.getElementById('theme').addEventListener('click', () => {
  const next = document.documentElement.dataset.theme === 'dark' ? 'light' : 'dark';
  document.documentElement.dataset.theme = next;
  try { localStorage.setItem('untessellator-theme', next); } catch { /* not remembered */ }
  themeBackground();
});
const camera = new THREE.PerspectiveCamera(40, 1, 0.01, 1e7);
const controls = new OrbitControls(camera, renderer.domElement);
// the fill: from above along Z, the parts' up (three.js takes Y), and nearly as much from below, so that a part seen
// from underneath is not dark
const fill = new THREE.HemisphereLight(0xffffff, 0xc8c8d4, 1.6);
fill.position.set(0, 0, 1); scene.add(fill);
// the main light goes with the camera, its target too (else it aims at the world's origin, wherever the part is):
// from a little above and to the right of the eye, whichever side is seen
const sun = new THREE.DirectionalLight(0xffffff, 1.6);
sun.position.set(1, 1, 4); camera.add(sun, sun.target); scene.add(camera);
const root = new THREE.Group();
scene.add(root);
// the wide lines' materials (their width is in pixels: they need the canvas's size)
const wideLines = new Set();
const draw = () => {
  surfaceShow.visible = brepShow.visible = root.visible && !lab.view;
  // the B-rep state's volume view draws the part itself (its facets moved toward the solid's faces): the painting
  // is not drawn under it
  const covered = brepShow.visible && brep?.covers;
  if (covered) root.visible = false;
  // the brush's ring keeps its size on the screen whatever moved the camera
  edit?.ringSize();
  renderer.render(scene, camera);
  if (covered) root.visible = true;
};
// the preview's size changed (the window, the side panel shown or hidden, the status strip's lines). A canvas sized is
// emptied, and the observer runs after the frame's drawing: drawn again here, or the frame is shown empty (a blink);
// a change under a pixel sizes nothing
let sized = '';
function resize() {
  const w = view.clientWidth, h = view.clientHeight, now = `${w}x${h}`;
  if (now === sized) return;
  sized = now;
  renderer.setSize(w, h, false);
  for (const m of wideLines) m.resolution.set(w, h);
  camera.aspect = w / Math.max(1, h);
  camera.updateProjectionMatrix();
  if (started) draw();
}
// the scene's parts are made further down: nothing is drawn before the page's script has run through
let started = false;
new ResizeObserver(resize).observe(view);
resize();
// each frame: the navigation cube's turn stepped and the cube turned with the camera, then the scene drawn.
// OrbitControls is not updated here: it moves nothing by itself, and its update would nudge a camera looking
// straight along its polar axis (world Y: the Front and Back views) a millionth off it
let nav = null;
renderer.setAnimationLoop(() => { started = true; nav?.tick(); draw(); });

// the camera on the part: looking at its middle from a little above, the whole of it in view
// the part's size (its box's diagonal), for the camera's near plane and the closest zoom
let partSize = 1;
// the part's box's centre: the empty-space zoom aims at the cursor on the plane through it, facing the camera
const partMid = new THREE.Vector3();
function frame(obj) {
  nav?.stop();
  const box = new THREE.Box3().setFromObject(obj), size = box.getSize(new THREE.Vector3()).length() || 1;
  const mid = box.getCenter(new THREE.Vector3());
  partSize = size; partMid.copy(mid);
  camera.near = size / 1000; camera.far = size * 100; camera.updateProjectionMatrix();
  camera.position.copy(mid).add(new THREE.Vector3(0.6, -0.9, 0.7).normalize().multiplyScalar(size * 1.4));
  camera.up.set(0, 0, 1);
  controls.target.copy(mid);
  controls.update();
}
// the whole part framed again, looking from where the camera is now (Escape or Home)
function frameAgain() {
  // (the body chosen alone, of bodies painted apart)
  const box = new THREE.Box3(), own = S.body === null ? [] : S.meshes.filter((m) => bodyOfMesh(m) === S.body);
  if (own.length) for (const m of own) box.expandByObject(m); else box.setFromObject(root);
  if (box.isEmpty()) return;
  nav?.stop();
  const c = box.getCenter(new THREE.Vector3()), r = Math.max(box.getSize(new THREE.Vector3()).length(), 1e-9) / 2;
  const dir = camera.position.clone().sub(controls.target).normalize();
  controls.target.copy(c);
  camera.position.copy(c).addScaledVector(dir, 1.2 * r / Math.sin(THREE.MathUtils.degToRad(camera.fov / 2)));
  camera.near = partSize / 1000; camera.updateProjectionMatrix();
  controls.update();
}
addEventListener('keydown', (e) => {
  if (e.target.closest?.('input, textarea')) return;
  // a dialog open (the STEP's question, stepAsk) has the keys: its Escape is its Cancel, not taken here
  if (document.querySelector('dialog[open]')) return;
  // the Barriers state's Escape lets its line chosen go first (barriers.js); with none chosen, Escape frames as ever
  if (e.key === 'Escape' && barriers?.escape()) { e.preventDefault(); return; }
  // the Edit state's Patch mode: its menu, its Add, its curve chosen, then the mode itself let go; Edit's selection
  // let go (edit.js)
  if (e.key === 'Escape' && edit?.escape()) { e.preventDefault(); return; }
  if (e.key === 'Escape' || e.key === 'Home') { frameAgain(); e.preventDefault(); }
});

// ── navigation ──────────────────────────────────────────────────────────────
// Orbit (free, trackball-like) about the point of the part under the cursor (the nearest one drawn there), or over
// empty space about the part's middle (restPivot). Camera and target turn together about the pivot, so the target stays
// in front of the camera and the view does not jump. Pan (the middle button; the left with Shift or Ctrl; two fingers)
// holds the point grabbed under the cursor. OrbitControls' own rotation, pan and zoom all go by its target, which these
// leave at any depth: they are off, and it keeps the target only.
// The buttons, the same in every state of the page: a right drag orbits always (a right click that does not move
// still opens a state's menu), a middle drag pans, the wheel zooms; a left drag is the tool's where one takes it (the
// Edit state's brush and erasers on the part), and orbits otherwise. With Space held (the pointer over the view) the
// left button is the view's too, no tool taking it: for a trackpad, or a mouse of one button.
controls.enableRotate = false;
controls.enablePan = false;
let spaceNav = false;
addEventListener('keydown', (e) => {
  if (e.code !== 'Space' || e.target.closest?.('input, textarea, select') || document.querySelector('dialog[open]')) return;
  // only with the pointer over the view: elsewhere Space is the keyboard's (it presses the button focused)
  if (!spaceNav && !renderer.domElement.matches(':hover')) return;
  e.preventDefault();
  spaceNav = true;
});
addEventListener('keyup', (e) => { if (e.code === 'Space' && spaceNav) { e.preventDefault(); spaceNav = false; } });
addEventListener('blur', () => { spaceNav = false; });
const pivotMark = new THREE.Mesh(new THREE.SphereGeometry(1, 16, 12),
  new THREE.MeshBasicMaterial({ color: 0xffc685, depthTest: false, transparent: true, opacity: 0.85 }));
pivotMark.renderOrder = 999;
pivotMark.visible = false;
scene.add(pivotMark);
const navRay = new THREE.Raycaster(), navPtr = new THREE.Vector2();
let orbit = null, pressed = null;
// the meshes drawn: the painting's (in the experiments' views theirs), without a body hidden
const shownMeshes = () => (lab.view ? labRoot : root).children.filter((o) => o.isMesh && o.visible);
// the nearest point drawn under a place of the view (-1..1 both ways): only of the meshes shown, and only between the
// camera's near and far planes (what the near plane cuts away is not drawn, and is not picked)
function pickAt(x, y) {
  navRay.setFromCamera(navPtr.set(x, y), camera);
  const along = navRay.ray.direction.dot(camera.getWorldDirection(new THREE.Vector3())) || 1;
  navRay.near = camera.near / along; navRay.far = camera.far / along;
  return navRay.intersectObjects(shownMeshes(), false)[0]?.point;
}
function pickPoint(e) {
  const r = renderer.domElement.getBoundingClientRect();
  return pickAt(((e.clientX - r.left) / r.width) * 2 - 1, -((e.clientY - r.top) / r.height) * 2 + 1);
}
// the pivot of a drag begun over empty space: the middle of what is shown (its box's centre) while that is in the
// view, so the part turns in place; zoomed in past it, the point drawn at the view's centre, or with none there the
// view's centre at that middle's depth, so what is looked at stays in the view. The target's own depth is the last
// resort only: zooming about the cursor and panning leave it anywhere along the view.
function restPivot() {
  const box = new THREE.Box3();
  for (const m of shownMeshes()) box.expandByObject(m);
  const view = camera.getWorldDirection(new THREE.Vector3());
  if (box.isEmpty()) return controls.target.clone();
  const mid = box.getCenter(new THREE.Vector3()), depth = mid.clone().sub(camera.position).dot(view);
  if (depth > 0) {
    const at = mid.clone().project(camera);
    if (Math.abs(at.x) <= 1 && Math.abs(at.y) <= 1) return mid;
  }
  return pickAt(0, 0) ?? (depth > 0 ? camera.position.clone().addScaledVector(view, depth) : controls.target.clone());
}
// the point under the cursor, for the zoom and the pan: the part's, or over empty space the point under the cursor at the
// part's middle depth (the plane facing the camera through its box's centre, halfway between its nearest and farthest
// points along the view), so it stays under the cursor as a point of the part does; that plane behind the camera: the
// target's depth instead
function pointUnder(e) {
  const at = pickPoint(e);
  if (at) return at;
  const view = camera.getWorldDirection(new THREE.Vector3());
  const plane = new THREE.Plane().setFromNormalAndCoplanarPoint(view, partMid);
  const hit = partMid.clone().sub(camera.position).dot(view) > 0 ? navRay.ray.intersectPlane(plane, new THREE.Vector3()) : null;
  return hit ?? navRay.ray.origin.clone().addScaledVector(navRay.ray.direction, camera.position.distanceTo(controls.target));
}
// the pan under way: the pointer's place (two fingers': their middle) and the point grabbed there; the fingers down
let pan = null;
const fingers = new Map();
const fingersMid = () => {
  const [a, b] = [...fingers.values()];
  return { clientX: (a.clientX + b.clientX) / 2, clientY: (a.clientY + b.clientY) / 2 };
};
function startPan(e) {
  pan = { x: e.clientX, y: e.clientY, at: pointUnder(e) };
  renderer.domElement.classList.add('panning');
}
// camera and target moved together across the view, by as much as the point grabbed needs to follow the pointer (its
// depth read anew each time: the wheel may zoom in the middle of a pan)
function movePan(e) {
  const view = camera.getWorldDirection(new THREE.Vector3()), depth = pan.at.clone().sub(camera.position).dot(view);
  const [right, up] = panShift(e.clientX - pan.x, e.clientY - pan.y, depth > 0 ? depth : camera.position.distanceTo(controls.target),
    camera.fov, renderer.domElement.clientHeight);
  pan.x = e.clientX; pan.y = e.clientY;
  const by = new THREE.Vector3().setFromMatrixColumn(camera.matrixWorld, 0).multiplyScalar(right)
    .addScaledVector(new THREE.Vector3().setFromMatrixColumn(camera.matrixWorld, 1), up);
  camera.position.add(by); controls.target.add(by);
}
function endPan() { pan = null; renderer.domElement.classList.remove('panning'); }
renderer.domElement.addEventListener('pointerdown', (e) => {
  // a press on the view (orbit, pan, a pick, a stroke) ends the navigation cube's turn where it is
  nav?.stop();
  // a second finger: the two pan, and the first turns the view no more
  if (e.pointerType === 'touch') {
    fingers.set(e.pointerId, { clientX: e.clientX, clientY: e.clientY });
    if (fingers.size > 1) {
      endOrbit(); endPan();
      if (fingers.size === 2) startPan(fingersMid());
      return;
    }
  }
  // the middle button pans: not the browser's scrolling by it
  if (e.button === 1) e.preventDefault();
  // the Edit state's brush and erasers take a left press on the part (edit.js); the right button orbits always, the
  // left one where no tool took it and no Shift or Ctrl makes it pan
  if (edit?.press(e)) return;
  if (e.button !== 0 && e.button !== 1 && e.button !== 2) return;
  // the drag followed outside the canvas too (a pointer the browser does not know cannot be captured: no matter)
  try { renderer.domElement.setPointerCapture(e.pointerId); } catch { /* none */ }
  if (e.button === 1 || (e.button === 0 && (e.ctrlKey || e.metaKey || e.shiftKey))) { startPan(e); return; }
  pressed = [e.clientX, e.clientY];
  const pivot = pickPoint(e) ?? restPivot();
  orbit = { x: e.clientX, y: e.clientY, pivot };
  pivotMark.position.copy(pivot);
  pivotMark.scale.setScalar(camera.position.distanceTo(pivot) * 0.006);
});
renderer.domElement.addEventListener('pointermove', (e) => {
  if (fingers.has(e.pointerId)) fingers.set(e.pointerId, { clientX: e.clientX, clientY: e.clientY });
  if (pan) { movePan(fingers.size === 2 ? fingersMid() : e); return; }
  if (!orbit) return;
  const h = renderer.domElement.clientHeight || 1;
  const yaw = -2 * Math.PI * (e.clientX - orbit.x) / h, pitch = -2 * Math.PI * (e.clientY - orbit.y) / h;
  orbit.x = e.clientX; orbit.y = e.clientY;
  if (Math.abs(e.clientX - pressed[0]) + Math.abs(e.clientY - pressed[1]) > 4) pivotMark.visible = true;
  turnView(orbit.pivot, yaw, pitch);
});
// free rotation: about the screen's own axes (its up for a sideways drag, its right for an up-down one), no axis
// kept vertical and no stop at the poles; the camera's up turns with it, so the view never flips. Camera and target
// turn together about the pivot (the view's drag, and the navigation cube's about the target)
function turnView(about, yaw, pitch) {
  const pivot = about.clone();
  const right = new THREE.Vector3().setFromMatrixColumn(camera.matrixWorld, 0);
  const up = new THREE.Vector3().setFromMatrixColumn(camera.matrixWorld, 1);
  const q = new THREE.Quaternion().setFromAxisAngle(up, yaw).multiply(new THREE.Quaternion().setFromAxisAngle(right, pitch));
  for (const p of [camera.position, controls.target]) p.sub(pivot).applyQuaternion(q).add(pivot);
  camera.up.applyQuaternion(q).normalize();
  camera.lookAt(controls.target);
}
const endOrbit = () => { orbit = null; pivotMark.visible = false; };
const endDrag = (e) => { fingers.delete(e.pointerId); endOrbit(); endPan(); };
renderer.domElement.addEventListener('pointerup', endDrag);
renderer.domElement.addEventListener('pointercancel', endDrag);
// Zoom about the point of the part under the cursor (over empty space, the point under it at the part's
// middle depth): camera and target move toward the point together, a wheel notch to their distance / ZOOM_STEP or back out to
// x ZOOM_STEP, so the point stays under the cursor. OrbitControls' own zoom, about its target, is off. In, it never
// goes through a body: it stops ZOOM_CLOSEST x the part's size short of the point, the near plane drawn in with it (ZOOM_NEAR
// of the distance) so the surface is not cut open. Out, nothing stops it: it backs through a wall behind the camera, still
// about the point it began from (zoomedOut), not the wall now in front, whose small distance would make the steps tiny.
controls.enableZoom = false;
// a notch: the distance to the point under the cursor divided (in) or multiplied (out) by ZOOM_STEP
const ZOOM_STEP = 1.3, ZOOM_NOTCH = 100, ZOOM_CLOSEST = 1e-6, ZOOM_NEAR = 0.05;
// the last notch out: the cursor, its point, and where it left the camera (moved since: the point is picked anew)
let zoomedOut = null;
renderer.domElement.addEventListener('wheel', (e) => {
  e.preventDefault();
  nav?.stop();
  // a notch: 100 pixels, or 3 lines; a trackpad's smaller steps zoom as much less
  const delta = e.deltaY * (e.deltaMode === 1 ? ZOOM_NOTCH / 3 : e.deltaMode === 2 ? ZOOM_NOTCH * 10 : 1);
  if (!delta) return;
  const f = Math.min(ZOOM_STEP, Math.max(1 / ZOOM_STEP, Math.pow(ZOOM_STEP, delta / ZOOM_NOTCH)));
  const on = f > 1 && zoomedOut?.x === e.clientX && zoomedOut.y === e.clientY && zoomedOut.camera.distanceTo(camera.position) <= 1e-6 * camera.position.distanceTo(zoomedOut.at);
  const at = on ? zoomedOut.at : pointUnder(e);
  const dist = camera.position.distanceTo(at);
  let to = dist * f;
  if (f < 1) to = Math.max(to, partSize * ZOOM_CLOSEST);
  if (!(dist > 0) || Math.abs(to - dist) <= 1e-12 * partSize) return;
  const g = to / dist;
  for (const p of [camera.position, controls.target]) p.sub(at).multiplyScalar(g).add(at);
  camera.near = Math.min(partSize / 1000, Math.max(partSize * 1e-8, to * ZOOM_NEAR));
  camera.updateProjectionMatrix();
  camera.lookAt(controls.target);
  controls.update();
  zoomedOut = f > 1 ? { x: e.clientX, y: e.clientY, at, camera: camera.position.clone() } : null;
}, { passive: false });
// the navigation cube at the bottom left (navcube.js); its home button frames the part as a file opened
nav = navCube({ $, camera, controls, renderer, turn: turnView, home: () => frame(root.children.length ? root : labRoot) });
function clearRoot() {
  root.traverse((o) => { if (o.userData.wide) wideLines.delete(o.userData.wide); o.geometry?.dispose(); if (o.material) [].concat(o.material).forEach((m) => m.dispose()); });
  root.clear();
}

// ── colours ─────────────────────────────────────────────────────────────────
// a type's colour (export::report::type_rgb)
// (a patch's, a B-spline surface fitted by hand: the report's PATCH_RGB; a linear extrusion's: EXTRUSION_RGB)
const TYPE_RGB = { plane: [0.25, 0.50, 0.93], cylinder: [0.11, 0.67, 0.58], cone: [0.62, 0.35, 0.85], sphere: [0.98, 0.76, 0.20], torus: [0.95, 0.35, 0.48], patch: [0.55, 0.80, 0.25], extrusion: [0.20, 0.75, 0.85], freeform: [0.55, 0.38, 0.27], unpainted: [0.6, 0.6, 0.62] };
const typeColor = (t) => new THREE.Color().setRGB(...(TYPE_RGB[t ?? 'freeform'] ?? TYPE_RGB.freeform), THREE.SRGBColorSpace);
// a group's verdict in words (the report's deviation.verdict), said in its details
const VERDICTS = { on: 'On its surface', maybe: 'Doubtful', off: 'Likely wrong', none: 'No surface' };
// the heat ramp: one stop a decade; the deviation from 1e-7 of the diagonal, the face distance from 1e-6 mm
const HEAT_STOPS = ['#2c5fd6', '#22a6c9', '#3fbf5a', '#f2d43a', '#f0612e', '#b3141b'];
const HEAT_RGB = HEAT_STOPS.map((h) => new THREE.Color(h));
const NO_SURFACE = new THREE.Color('#6b6b6b');
const HEAT = { deviation: -7, face: -6 };
function heatAt(log10, from, out) {
  const x = Math.min(HEAT_RGB.length - 1, Math.max(0, log10 - from));
  const i = Math.min(HEAT_RGB.length - 2, Math.floor(x));
  return out.copy(HEAT_RGB[i]).lerp(HEAT_RGB[i + 1], x - i);
}
const PREVIEW = new THREE.Color(0xc9c3d1);

// ── the state ───────────────────────────────────────────────────────────────
// `mode`: how the mesh is coloured (mesh: plain, group, type, deviation, face), one choice remembered across the
// painting, Manual and the debugger, and across paintings; `shown`: the inputs of the painting shown (its file, tol,
// face, flow), to tell when the fields differ; `framed`: the file the camera was framed on; `pickRay`: the ray the
// group picked was clicked along (and its place among the regions there), to pick it again after a repaint
const S = { file: null, bytes: null, report: null, info: null, secs: 0, mode: 'group', meshes: [], preview: null, worker: null, picked: null, running: false, shown: null, framed: null, pickRay: null, solid: null, body: null, hideOthers: false };
// the B-rep state (brep.js), made once the page's script has run through (at its end)
let brep = null;
// the Edit state (edit.js), made alike
let edit = null;
// the Barriers state (barriers.js), made alike
let barriers = null;

// `warn`: a yellow warning sign before the text (the text itself stays plain text)
function status(text, kind = '', warn = false) {
  const el = $('status');
  if (warn) {
    const sign = document.createElement('span');
    sign.className = 'warn-sign';
    sign.textContent = '⚠ ';
    el.replaceChildren(sign, text);
  } else el.textContent = text;
  el.className = 'status ' + kind;
}

// ── opening a file ──────────────────────────────────────────────────────────
// `kept`: a model kept (store.js, opened's): its file opened with its painting and its seams as they were, not painted
// anew; `stored`: it is one this browser keeps
async function open(file, kept = null, stored = false) {
  if (!file) { status('No file was given (the file chooser returned none).', 'error'); return; }
  if (storageBox.open) storageBox.close();
  // the last change of the model open, saved before it goes
  if (keep.pending) await Promise.race([keep.flush(), new Promise((r) => { setTimeout(r, 3000); })]);
  status(`Reading ${file.name} (${(file.size / 1048576).toFixed(2)} MB)…`, 'busy');
  stopWorker();
  let bytes;
  try {
    bytes = new Uint8Array(await file.arrayBuffer());
  } catch (err) {
    status(`${file.name}: the browser could not read the file (${err.name ?? 'error'}: ${err.message ?? err}). A browser installed as a snap or flatpak may reach only some folders: try a copy of the file in your home folder or Downloads.`, 'error');
    return;
  }
  if (!bytes.length) { status(`${file.name}: the file is empty (0 bytes read).`, 'error'); return; }
  // a model saved here (.untess): its mesh file, with its painting and its seams
  if (store.isPacked(bytes)) {
    try { kept = store.opened(store.unpack(bytes)); } catch (err) { status(`${file.name} could not be opened: ${err.message ?? err}.`, 'error'); return; }
    file = new File([kept.data], kept.model.name);
    bytes = kept.data;
  }
  // a painting being edited by hand goes with the file it was of; the barriers drawn on it too
  edit?.drop();
  barriers?.drop();
  keep.open(kept, stored);
  S.file = file; S.bytes = bytes; S.corners = null; S.repeated = 0; S.clouds = null; S.overlaps = null; S.sharing = []; S.whole = null; $('clouds').disabled = true; S.report = null; S.info = null; S.meshes = []; S.picked = null;
  S.shown = null; S.pickRay = null; S.previewError = null; S.body = null; meetReset(); meetLeave();
  $('fileName').textContent = `${file.name} (${(file.size / 1048576).toFixed(2)} MB)`;
  $('fileName').title = file.name;
  // the start card gone, the bar over the preview and the side panel shown
  document.body.classList.remove('empty');
  $('hint').hidden = true;
  // the tolerances found by the last file's painting are not this one's
  for (const id of ['tol', 'face']) $(id).placeholder = 'auto';
  labOpened();
  $('used').textContent = ''; $('summary').innerHTML = ''; $('detailRows').innerHTML = ''; $('details').hidden = true; $('picked').innerHTML = '';
  setModes();
  clearRoot();
  // the preview, grey: an STL read here; an OpenCTM (compressed) read by the module, its facets in the painting's order
  let triangles = 0;
  if (/\.ctm$/i.test(file.name)) {
    status(`${file.name}: reading the OpenCTM file…`, 'busy');
    let out;
    try { out = await labRun('triangles', {}); } catch (err) { out = { error: err.message ?? String(err) }; }
    if (S.file !== file) return;
    if (out.error) S.previewError = `no preview, it cannot be read as OpenCTM (${out.error})`;
    else { S.corners = new Float32Array(out.triangles); S.repeated = out.info.repeated; }
  }
  if (!S.previewError) {
    try {
      let geo = facetsGeometry();
      if (!geo.getAttribute('position')?.count) throw new Error('no triangles found in it');
      if (!S.corners) {
        // the facets an STL repeats left out, as the module leaves them out: one numbering
        const { pos, repeated } = seam.once(geo.getAttribute('position').array);
        if (repeated) { S.corners = pos; S.repeated = repeated; geo = facetsGeometry(); }
      }
      const mesh = new THREE.Mesh(geo, new THREE.MeshStandardMaterial({ color: PREVIEW, flatShading: true, side: THREE.DoubleSide, roughness: 0.7 }));
      root.add(mesh);
      S.preview = mesh;
      addEdges();
      // the camera framed once a file: a repaint leaves it where it is
      frame(root);
      S.framed = file;
      triangles = geo.getAttribute('position').count / 3;
    } catch (err) {
      S.previewError = `no preview, it cannot be read as an STL (${err.message ?? err})`;
    }
  }
  paintButton();
  const read = S.previewError ? `${file.name}: ${S.previewError}.` : `${file.name}: ${triangles} triangles${leftOut()}.`;
  if (kept) { await reopen(kept); return; }
  // straight on to the painting with the fields as they are (empty: automatic); with debug mode on, Paint + debug
  // records it instead, so nothing starts
  if (debugApplies()) { status(`${read} Debug mode is on: press Paint + debug to record the painting.`, S.previewError ? 'error' : ''); return; }
  paint();
}
// the model kept `o`, its file just opened: its seams drawn and its painting made again, and what was not read said
async function reopen(o) {
  const file = S.file, asked = o.painting?.asked ?? null;
  // the fields as it was painted with
  if (asked) {
    for (const id of ['tol', 'face']) $(id).value = asked[id] || '';
    $('flow').value = asked.flow & 3 ? '1' : '0';
    $('patches').checked = !!(asked.flow & PATCHES);
    $('extrusions').checked = !!(asked.flow & EXTRUSIONS);
    // (a painting kept by an older page may have 4 added, a choice since removed)
    if ((asked.flow & ~(PATCHES | EXTRUSIONS)) > 1) { labShown(true); $('labOverlap').checked = (asked.flow & 3) === 2; }
  }
  let seams = null, failed = null;
  if (o.barriers) { try { seams = await barriers.load(o.barriers); } catch (err) { seams = { error: err.message ?? String(err) }; } }
  if (S.file !== file) return;
  if (o.painting) {
    status(`${file.name}: making its painting again as it was kept…`, 'busy');
    let worker = null, module;
    try { worker = newWorker(); } catch { /* the page's own thread */ }
    if (!worker && !self.untessellatorEditing && ONE) (0, eval)(ONE.worker);
    S.worker = worker; S.running = true;
    paintButton();
    try { module = await wasmModule(); } catch (err) { failed = err.message ?? String(err); }
    const out = failed ? { error: failed } : await keptRun({ worker, here: !worker }, { kind: 'editRestore', bytes: S.bytes.slice(), saved: o.painting.data, module });
    // cancelled, or another file opened meanwhile
    if (S.file !== file || S.worker !== worker || !S.running) return;
    S.worker = null; S.running = false;
    if (out.error) { failed = out.error; worker?.terminate(); paintButton(); } else {
      solidKeep(worker);
      // edited by hand or not: as it was, not as this making says
      if (!o.painting.edited) delete out.info.edited;
      await finish(out, { tol: 0, face: 0, flow: flowAsked(), ...asked, seamKey: seamsNow() }, true);
    }
  }
  if (failed) keep.hold();
  paintButton();
  const said = store.tale(o, buildInfo, seams, failed);
  status(said.text, '', said.warn);
}
// the facets of the open file left out as repeats of another, said (nothing where there are none)
const leftOut = () => (S.repeated ? `; ${S.repeated} more ${S.repeated === 1 ? 'repeats another and is' : 'repeat others and are'} left out` : '');
// the open file's facets as a fresh geometry (each its own three corners, in the painting's order): an OpenCTM's as
// the module read them, an STL's read here, or kept without the facets it repeats
function facetsGeometry() {
  if (!S.corners) return new STLLoader().parse(S.bytes.buffer.slice(0));
  const geo = new THREE.BufferGeometry();
  geo.setAttribute('position', new THREE.BufferAttribute(S.corners, 3));
  geo.computeVertexNormals();
  return geo;
}
// any failure while opening is said in the status line, never swallowed
const opening = (file) => open(file).catch((err) => status(`Opening failed: ${err.name ?? 'error'}: ${err.message ?? err}`, 'error'));
// the file box: what it does said at each step (a file chooser that answers nothing shows as "Choosing a file…")
const fileBox = $('file');
let taken = null;
const fromBox = () => {
  const f = fileBox.files?.[0];
  if (!f || f === taken) return;
  taken = f;
  opening(f);
  // the same file chosen again opens again
  fileBox.value = '';
};
fileBox.addEventListener('click', () => { taken = null; status('Choosing a file… (the browser\'s file chooser should open)', 'busy'); });
fileBox.addEventListener('change', fromBox);
fileBox.addEventListener('input', fromBox);
fileBox.addEventListener('cancel', () => status('No file chosen (the file chooser was closed).'));
$('choose').addEventListener('click', () => fileBox.click());
$('startOpen').addEventListener('click', () => fileBox.click());
// the sample: beside the page (pkg/, copied there by build.sh), or inside the one-file page
$('sample').addEventListener('click', async () => {
  status('Loading the sample bracket…', 'busy');
  try {
    let bytes;
    if (ONE?.sample) bytes = Uint8Array.from(atob(ONE.sample), (c) => c.charCodeAt(0));
    else {
      const r = await fetch(new URL('pkg/SampleBracket.stl', import.meta.url));
      if (!r.ok) throw new Error(`HTTP ${r.status}`);
      bytes = new Uint8Array(await r.arrayBuffer());
    }
    await opening(new File([bytes], 'SampleBracket.stl'));
  } catch (err) { status(`The sample did not load (${err.message ?? err}). Run web/build.sh, which puts it in web/pkg/.`, 'error'); }
});
const drop = $('drop');
for (const t of ['dragenter', 'dragover']) drop.addEventListener(t, (e) => { e.preventDefault(); drop.classList.add('over'); });
for (const t of ['dragleave', 'drop']) drop.addEventListener(t, () => drop.classList.remove('over'));
drop.addEventListener('drop', (e) => { e.preventDefault(); e.stopPropagation(); opening(e.dataTransfer.files[0]); });
addEventListener('dragover', (e) => e.preventDefault());
addEventListener('drop', (e) => { e.preventDefault(); opening(e.dataTransfer.files[0]); });

// ── the model kept (store.js): in this browser as it is edited, and in a file when saved ──
const kept = store.browserStore();
const keep = store.keeper({
  store: kept,
  build: () => buildInfo,
  // edited by hand, or being edited
  current: () => S.file && { name: S.file.name, bytes: S.bytes, edited: !!S.edited || !!(edit?.on && edit.changed), seams: barriers?.count() ?? 0 },
  // the painting in the instance that has it: the one being edited, else the one shown
  async painting() {
    const k = edit?.on ? edit.kept : S.solid;
    if (!k) return null;
    const out = await keptRun(k, { kind: 'editSave' });
    if (out.error) return { error: out.error };
    const asked = S.shown?.file === S.file ? S.shown : { tol: fieldNum('tol'), face: fieldNum('face'), flow: flowAsked() };
    return { format: out.info.format, asked: { tol: asked.tol, face: asked.face, flow: asked.flow }, data: new Uint8Array(out.data) };
  },
  barriers: () => barriers?.save() ?? null,
  say: (text) => status(text, '', true),
  shown: () => keepButton(),
});
window.untessellatorKeep = keep;
// the Save button, and the mark beside the file's name
function keepButton() {
  const b = $('keep'), why = !S.bytes ? 'once a file is open' : S.running ? 'not while a painting runs' : null, { kept: on, stopped } = keep.state;
  b.disabled = why !== null;
  b.title = why ? `Save: ${why}` : 'Save the model as a file (.untess): its mesh, its painting and its seams, to open here, in another browser or on another computer';
  $('kept').hidden = !on && !stopped;
  $('kept').textContent = stopped ? '⚠ not kept' : 'kept';
  $('kept').title = stopped ?? 'This model is kept in this browser, on this computer, as it is edited, until you delete it (Storage). Nothing is sent anywhere. Clearing the browser\'s site data removes it: Save makes a file of it';
}
$('keep').addEventListener('click', async () => {
  const name = S.file.name;
  try {
    const url = URL.createObjectURL(new Blob([await keep.packed()], { type: 'application/octet-stream' })), a = document.createElement('a');
    a.href = url;
    a.download = `${name.replace(/\.[^.]*$/, '') || 'model'}.untess`;
    a.click();
    setTimeout(() => URL.revokeObjectURL(url), 60000);
    status(`Saved ${a.download}: the mesh, its painting and its seams.`);
  } catch (err) { status(`${name} was not saved: ${err.message ?? err}.`, 'error'); }
});
// the Storage panel: the models this browser keeps, each to restore or to delete. The page opens it as it starts when
// there are any (`start`), the Storage button at any time
const storageBox = $('storageBox');
async function storageShow(start = false) {
  // what is still to be saved first, so that the panel shows it
  if (keep.pending) await Promise.race([keep.flush(), new Promise((r) => { setTimeout(r, 3000); })]);
  let all = [], none = kept ? null : 'This browser gives the page no storage: use Save to keep a model in a file.';
  try { if (kept) all = await store.inspect(kept); } catch (err) { none = `The storage could not be read: ${err.message ?? err}.`; }
  await buildShown;
  // a file opened meanwhile, before the start's question: not asked
  if (start && (!all.length || S.file)) return;
  const n = all.length, total = all.reduce((x, m) => x + m.size, 0), open = keep.state;
  $('storageSays').textContent = none ?? (!n ? 'No models are kept in this browser. A model is kept here once you edit it.'
    : `${start ? `You have ${n === 1 ? 'an edited model' : `${n} edited models`} kept in this browser. Restore ${n === 1 ? 'it' : 'one'}?` : `${n} edited model${n === 1 ? '' : 's'} kept in this browser, on this computer only.`} ${sizeText(total)} in all.`);
  $('storageList').innerHTML = all.map(({ model: m, size, painting, seams, newer, refused }) => {
    const here = open.kept && m.id === open.id;
    const holds = [painting === 'hand' ? 'edited painting' : painting ? 'painting' : 'no painting', seams ? `${seams} seam${seams === 1 ? '' : 's'}` : ''].filter(Boolean).join(', ');
    const warn = refused ? `This version cannot open it: ${refused}.` : newer ? `Its last changes, by ${store.buildName(newer.by)}, are in a newer format this version does not read.` : '';
    return `<div class="kept-row"><span><b>${escHtml(m.name)}</b>${here ? ' (open now)' : ''}<br>${refused ? '' : `${holds}<br>`}<small>${escHtml(new Date(m.saved).toLocaleString())} · ${sizeText(size)} · by ${escHtml(store.buildName(m.by))}</small>${warn ? `<br><span class="warn-sign">⚠</span> ${escHtml(warn)}` : ''}</span>
      <button class="primary-outline" data-restore="${escHtml(m.id)}"${here || refused ? ' disabled' : ''} title="${here ? 'This model is open' : 'Open it with its painting and its seams as they were'}">Restore</button><button data-delete="${escHtml(m.id)}" data-name="${escHtml(m.name)}" title="Remove it from this browser's storage (it cannot be brought back)">Delete</button></div>`;
  }).join('');
  if (!storageBox.open) storageBox.showModal();
}
$('storage').addEventListener('click', () => storageShow());
$('storageClose').addEventListener('click', () => storageBox.close());
// a press on the page around it closes it
storageBox.addEventListener('pointerdown', (e) => {
  const b = storageBox.getBoundingClientRect();
  if (e.target === storageBox && (e.clientX < b.left || e.clientX > b.right || e.clientY < b.top || e.clientY > b.bottom)) storageBox.close();
});
$('storageList').addEventListener('click', async (e) => {
  const { restore, delete: gone, name } = e.target.closest('button')?.dataset ?? {};
  if (restore) {
    // edits the browser does not keep (its storage full, or another tab's) would be lost
    if (keep.state.stopped && (S.edited || edit?.changed) && !confirm('The edits of the part open are not kept in this browser. Restore this model and lose them?')) return;
    try {
      const o = store.opened(await store.all(kept, restore));
      await open(new File([o.data], o.model.name), o, true);
    } catch (err) { storageBox.close(); status(`The model could not be restored: ${err.message ?? err}. It stays kept.`, 'error'); }
  } else if (gone) {
    if (!confirm(`Delete ${name} from this browser, with its painting and seams? It cannot be brought back.`)) return;
    try { await keep.drop(gone); status(`Deleted: ${name} is no longer kept in this browser.`); } catch (err) { status(`${name} was not deleted: ${err.message ?? err}.`, 'error'); }
    storageShow();
  }
});
// the page hidden or left: what changed saved at once
document.addEventListener('visibilitychange', () => { if (document.hidden && keep.pending) keep.flush(); });

// ── painting (in the worker) ────────────────────────────────────────────────
// the running painting's worker ended, its clock with it; the painting shown and the instance that keeps it stay as
// they are (a painting starts, is cancelled or fails: the one shown before is still the one shown)
function stopPainting() {
  S.worker?.terminate();
  S.worker = null;
  S.running = false;
  clearInterval(live.tick); live.tick = null;
  paintButton();
}
// that, and the painting kept for its solid let go (a file opens, a painting runs on the page's own thread, or the
// instance that keeps the painting was itself the one stopped)
function stopWorker() {
  stopPainting();
  solidDrop();
}
// Paint asked for (the button, Enter in a field): an editing let go takes the instance it worked in with it
function paintAsked() {
  const editing = edit.on;
  if (!edit.mayPaint()) return;
  if (editing) solidDrop();
  paint();
}
// the numbers in the tolerance fields (0: empty, automatic)
const fieldNum = (id) => { const v = parseFloat($(id).value); return Number.isFinite(v) && v > 0 ? v : 0; };
// debug mode applies: switched on, its bar shown, a served page (the one-file page has no debugger)
const debugApplies = () => $('labDebug').checked && !$('lab').hidden && !ONE;
// what the painting shown was made with, against what Paint would use now: the fields, and the seams drawn
const shownNow = () => (S.shown?.file === S.file ? S.shown : null);
const fieldsDiffer = () => { const p = shownNow(); return !!p && (fieldNum('tol') !== p.tol || fieldNum('face') !== p.face || flowAsked() !== p.flow); };
const seamsNow = () => seamKey(seamPairs(), flowAsked());
const seamsMoved = () => { const p = shownNow(); return !!p && (edit?.seamKey ?? p.seamKey ?? '') !== seamsNow(); };
// the one painting button: Cancel while a painting runs; Paint + debug with debug mode; Repaint, blue, when the
// fields or the seams differ from the painting shown; Paint, blue, when this file has none yet
function paintButton() {
  const b = $('paint'), shown = S.shown?.file === S.file ? S.shown : null;
  const fields = fieldsDiffer(), moved = seamsMoved(), differs = fields || moved;
  const [text, title] = S.running ? ['Cancel', 'Stop the painting']
    : debugApplies() ? ['Paint + debug', 'Paint recording each decision, then play it back in the debugger (debug mode is on)']
    : differs ? ['Repaint', fields ? 'The fields differ from the painting shown: paint again with them' : 'The seams changed since the painting shown: paint again to use them']
    : ['Paint', 'Paint the mesh: find its surfaces (Enter in a tolerance field too)'];
  $('paintText').textContent = text;
  // the classic pipeline reads neither
  $('patches').disabled = $('extrusions').disabled = $('flow').value !== '1';
  b.title = title;
  b.disabled = !S.bytes;
  const starts = S.running && !b.classList.contains('running');
  b.classList.toggle('running', S.running);
  if (starts) paintPanel(true);
  b.classList.toggle('primary', !S.running && (differs || !shown));
  b.classList.toggle('stale', !S.running && differs);
  keepButton();
  stepButton();
}
// the Paint panel: opened and closed by its step's button, and opened as a painting starts, for its Cancel. One step is
// on at a time: opened, it leaves Barriers and Check (Edit is left by the click, its edits applied, or by the painting),
// and the other steps' buttons close it
function paintPanel(on) {
  if (on && barriers?.on) barriers.leave();
  if (on && brep?.on) brep.leave();
  $('paintPanel').hidden = !on;
  $('paintStep').setAttribute('aria-pressed', String(on));
}
$('paintStep').addEventListener('click', async () => {
  const open = $('paintPanel').hidden;
  // edits that could not be applied: Edit stays, saying why
  if (open && edit?.on && !(await edit.leave())) return;
  paintPanel(open);
});
$('paintClose').addEventListener('click', () => paintPanel(false));
for (const id of ['barriers', 'edit', 'brep']) $(id).addEventListener('click', () => paintPanel(false));
for (const id of ['tol', 'face']) {
  $(id).addEventListener('input', paintButton);
  // Enter in a tolerance field paints
  $(id).addEventListener('keydown', (e) => { if (e.key === 'Enter' && S.bytes && !S.running) { e.preventDefault(); paintAsked(); } });
}
for (const id of ['flow', 'patches', 'extrusions', 'labOverlap', 'labDebug']) $(id).addEventListener('change', paintButton);
$('paint').addEventListener('click', () => {
  if (S.running) {
    // a painting of the whole part ran in a worker of its own: the painting shown before is still kept, and the page
    // is as it was before Paint. One body's ran on the instance that keeps the painting: that goes with it
    const whole = !!S.worker;
    if (whole) stopPainting(); else stopWorker();
    liveEnd(false);
    status(!S.report ? 'Cancelled.' : whole ? 'Cancelled: the painting shown is as it was.'
      : 'Cancelled: the painting shown is as it was, but no longer kept (its instance was painting the body): paint again for its STEP, its check or a body alone.');
    return;
  }
  // a painting edited by hand (or being edited) is given up only when the user says so
  paintAsked();
});
// the one-file page's module, given with each request; served, null: the worker asks for the one it needs (newWorker)
let compiled = null;
function wasmModule() {
  if (!ONE) return Promise.resolve(null);
  compiled ??= WebAssembly.compile(Uint8Array.from(atob(ONE.wasm), (c) => c.charCodeAt(0)));
  return compiled;
}
// a module of the served page (`name`, in pkg/), fetched and compiled once, when a worker first asks for it
const served = new Map();
function servedModule(name) {
  if (!served.has(name)) {
    const load = async () => {
      const res = await fetch(new URL(`pkg/${name}`, import.meta.url), FRESH);
      if (!res.ok) throw new Error(`pkg/${name}: ${res.status} (run web/build.sh first)`);
      return WebAssembly.compile(await res.arrayBuffer());
    };
    // one that failed is asked for again the next time
    served.set(name, load().catch((err) => { served.delete(name); throw err; }));
  }
  return served.get(name);
}
// a worker, started from a Blob of its source: only so is it under the page's Content-Security-Policy (index.html), which
// a worker loaded from a URL is not. A Blob has no folder, so the page fetches the modules for it
let workerUrl = null;
function newWorker() {
  if (workerSource === null) throw new Error('worker.js did not load');
  workerUrl ??= URL.createObjectURL(new Blob([workerSource], { type: 'text/javascript' }));
  const worker = new Worker(workerUrl);
  // first of its listeners: a module it asks for is no answer to a request
  worker.addEventListener('message', (e) => {
    const name = e.data?.want;
    if (!name) return;
    e.stopImmediatePropagation();
    servedModule(name).then((module) => worker.postMessage({ given: name, module }), (err) => worker.postMessage({ given: name, error: err.message ?? String(err) }));
  });
  return worker;
}
// the seams drawn in the Barriers state, as the painter takes them (barriers.js, pairs): barriers to the NG pipeline's
// walks, in Paint, the debugger's recording and the Edit state's bucket
const seamPairs = () => barriers?.pairs() ?? new Uint32Array(0);
// the painting on the page's own thread, when no worker can start (the page is still while it runs)
async function paintHere(module, bytes, tol, face, flow, seams) {
  if (!self.untessellatorPaint) {
    if (!ONE) throw new Error('no worker could start');
    (0, eval)(ONE.worker);
  }
  return self.untessellatorPaint(module, bytes, tol, face, flow, told, seams);
}
// ── what the painting is doing, as the module tells it (env.tell) ───────────
const live = { name: '', running: [], started: 0, file: '', tick: null };
function liveStart(file) {
  Object.assign(live, { running: [], started: performance.now(), file });
  $('live-log').innerHTML = ''; $('live-now').textContent = 'Starting…'; liveBar(null);
  $('live').hidden = false;
  // the seconds told while it runs (ended with the painting: liveEnd, stopPainting)
  clearInterval(live.tick);
  live.tick = setInterval(liveNow, 1000);
}
function liveEnd(keep) { clearInterval(live.tick); live.tick = null; if (!keep) $('live').hidden = true; }
// the bar: how far a stage that counts its work is (the facets explored), hidden when none is counting
function liveBar(share) {
  $('live-bar').parentElement.hidden = share == null;
  $('live-bar').style.width = `${(100 * (share ?? 0)).toFixed(1)}%`;
}
function liveLine(cls, html) {
  const log = $('live-log'), li = document.createElement('li');
  li.className = cls; li.innerHTML = html;
  const atEnd = log.scrollTop + log.clientHeight >= log.scrollHeight - 4;
  log.append(li);
  if (atEnd) log.scrollTop = log.scrollHeight;
}
const escHtml = (t) => String(t).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);
function liveNow() {
  const top = live.running.at(-1);
  const secs = ((performance.now() - live.started) / 1000).toFixed(0);
  $('live-now').textContent = top ? `Step ${top.n} ${top.name}…` : 'Starting…';
  status(`Painting ${live.file}… ${secs} s`, 'busy');
}
function told(e) {
  if (e.t === 'begun') {
    live.running.push(e);
  } else if (e.t === 'step') {
    live.running = live.running.filter((r) => r.n !== e.n);
    liveBar(null);
    const depth = e.n.split('.').length - 1;
    liveLine('step', `<span style="padding-left:${depth * 10}px">✓ ${escHtml(e.n)} ${escHtml(e.name)}</span>` +
      `<span class="said" title="${escHtml(e.said)}">${escHtml(e.said)}</span><span class="t">${e.s == null ? '' : e.s.toFixed(2) + ' s'}</span>`);
  } else if (e.t === 'done' && e.total > 0) {
    liveBar(e.done < e.total ? e.done / e.total : null);
  }
  // the notes (what each pass did to each region) are many: the log keeps to the steps
  liveNow();
}
// a painting failed: said with why the preview could not be shown, when it could not (a file not read at all)
const failed = (why) => { $('live-now').textContent = 'Painting failed: see the status above.'; failedStatus(why); };
const failedStatus = (why) => status(`${S.previewError ? `${S.file.name}: ${S.previewError}; ` : ''}${S.previewError ? 'painting' : 'Painting'} failed: ${why}`, 'error');
// `again`: a painting kept, made again as it was (nothing new to keep)
async function finish(out, asked, again = false) {
  const { error, glb, report, info, secs } = out;
  liveEnd(!!error);
  if (error) { failed(error); return; }
  S.shown = { file: S.file, ...asked };
  S.report = report; S.info = info; S.secs = secs; S.clouds = out.clouds ? new DataView(out.clouds) : null;
  // a painting edited by hand (the Edit state): Paint asks before it is lost
  S.edited = !!info.edited;
  if (!again) keep.touched('painting');
  S.overlaps = out.overlaps ? new Float32Array(out.overlaps) : null;
  S.sharing = sharingOf(out);
  await showPainting(glb);
  // the painting kept is the one shown (the B-rep state draws over it from now on)
  if (S.solid) { S.solid.shown = true; brep?.sync(); }
  // each tolerance field left empty shows what was found for it
  const short = (x) => String(+Number(x).toPrecision(3));
  // (of bodies painted apart there is one for each body: the side panel says them)
  if (!asked.tol) $('tol').placeholder = report.bodies?.length ? 'auto: per body' : `auto: ${short(info.tol)}`;
  if (!asked.face) $('face').placeholder = info.faceTol ? `auto: ${short(info.faceTol)}` : 'auto';
  paintButton();
  // the borders judged unhealthy (the report's borders.faults, brep::Conflicts::faults): a warning sign before the status
  const faults = report.borders?.faults ?? [];
  // the seams drawn (asked.seams: their edges, as Paint gave them): how many the walks were stopped by, or that the
  // classic pipeline read none
  const drawn = asked.seams ?? 0, shut = info.barriers, edge = (n) => `${n} seam edge${n === 1 ? '' : 's'}`;
  const seams = !drawn ? '' : shut === undefined ? `; the ${edge(drawn)} drawn not used (the classic pipeline reads no seams)`
    : `; ${edge(shut)} kept as ${shut === 1 ? 'a barrier' : 'barriers'}${shut < drawn ? ` (${drawn - shut} of the ${drawn} drawn are no edges between two facets of this mesh)` : ''}`;
  const repeats = S.repeated ? `; the file repeats ${S.repeated} facet${S.repeated === 1 ? '' : 's'}: left out` : '';
  status(faults.length ? `Painted in ${secs.toFixed(1)} s${seams}${repeats}; borders: ${faults.join('; ')}.` : `Painted in ${secs.toFixed(1)} s${seams}${repeats}.`, '', faults.length > 0 || S.repeated > 0);
}
// the painting, at the fields' tolerances and the pipeline asked for
async function paint() {
  if (!S.bytes || S.running) return;
  // debug mode (the experimental bar shown): the debugger paints instead
  if (debugApplies()) { debug(); return; }
  const pairs = seamPairs();
  const asked = { tol: fieldNum('tol'), face: fieldNum('face'), flow: flowAsked(), seams: pairs.length / 2, seamKey: seamsNow() }, { tol, face, flow } = asked;
  // the painting shown stays kept until this one is painted (cancelled or failed, it is as it was); one whose solid
  // is being built is let go, the building with it
  if (S.solid?.building) stopWorker(); else stopPainting();
  S.running = true;
  paintButton();
  status(`Painting ${S.file.name}…`, 'busy');
  liveStart(S.file.name);
  let module;
  try { module = await wasmModule(); } catch (err) { stopPainting(); liveEnd(false); status(`The WebAssembly module did not load: ${err.message ?? err}`, 'error'); return; }
  const onThread = async () => {
    stopWorker();
    // no cancelling on the page's own thread: the button is still until it ends
    S.running = true;
    paintButton();
    $('paint').disabled = true;
    status(`Painting ${S.file.name} on the page's thread (no worker could start; the page is still until it ends)…`, 'busy');
    await new Promise((r) => setTimeout(r, 50));
    try {
      const out = await paintHere(module, S.bytes.slice(), tol, face, flow, pairs);
      // painted: the instance kept here, for the solid
      if (!out.error) solidKeep(null);
      await finish(out, asked);
    } catch (err) { liveEnd(true); failed(err.message ?? err); }
    S.running = false;
    paintButton();
  };
  let worker;
  try { worker = newWorker(); } catch { onThread(); return; }
  S.worker = worker;
  let answered = false;
  worker.onmessage = async (e) => {
    answered = true;
    // what the painting is doing, while it runs
    if (e.data.event) { if (S.worker === worker) told(e.data.event); return; }
    if (S.worker !== worker) return;
    // painted: the worker kept, idle, for the painting's solid (the one shown before let go); a failed painting's
    // ended, the painting shown before still kept
    if (e.data.error) stopPainting();
    else {
      S.worker = null;
      S.running = false;
      solidKeep(worker);
      paintButton();
    }
    await finish(e.data, asked);
  };
  // a worker that fails before it answers (refused on a page opened from disk): the page's own thread instead
  worker.onerror = (e) => { if (S.worker !== worker) return; if (!answered) { e.preventDefault?.(); onThread(); return; } stopPainting(); liveEnd(true); failed(e.message); };
  // a copy: the bytes stay here for the next painting
  worker.postMessage({ bytes: S.bytes.slice(), tol, face, flow, module, seams: pairs });
}

// ── the painting's solid, as STEP ───────────────────────────────────────────
// The worker that painted (null: the painting ran on the page's thread) keeps the painting while it is shown, so the
// solid is built from it when asked, never painted again: `building` while it is, `built` the file once built
// (downloaded again at once), `refused` why there is none (until the next painting)
const wasChecked = (k) => !!(k?.built || k?.refused || k?.outdated);
function solidKeep(worker) {
  const outdated = wasChecked(S.solid);
  solidDrop();
  S.solid = { worker, here: !worker, building: false, built: null, refused: null, outdated };
  stepButton();
}
// the painting kept replaced by its edit in the same instance (the Edit state): the solid built before is stale
function solidAgain(k) {
  S.solid = { worker: k.worker, here: k.here, building: false, built: null, refused: null, outdated: wasChecked(k) };
  solidRow();
  stepButton();
}
function solidDrop() {
  const k = S.solid;
  if (!k) return;
  S.solid = null;
  k.worker?.terminate();
  if (k.here) self.untessellatorForget?.();
  solidRow();
  stepButton();
}
// the STEP button: enabled once painted, for the painting shown (the fields may differ, an experiment's view may be
// over it); disabled, saying why, while a painting runs or the solid is built, when it was refused, or in the debugger
function stepButton() {
  const b = $('step'), k = S.solid;
  const why = S.running ? 'not while a painting runs'
    // while editing: a click leaves Edit, the edits applied, and goes on with the painting edited (edit.js)
    : edit?.on ? null
    : !k ? (S.report ? 'paint again (the painting shown is no longer kept for its solid)' : 'once painted')
    : lab.view === 'debug' ? 'the debugger\'s recording is shown, not a painting (← Back to the painting)'
    : k.building ? 'the solid is being built…'
    : k.refused ? `no solid for this painting: ${k.refused}`
    : null;
  b.disabled = why !== null;
  b.title = why === null
    ? `Download the painted part as a STEP solid (AP214): each group on its surface becomes a face${k?.built ? ' (built: downloads again at once)' : edit?.on ? ' (the edits applied first)' : ''}`
    : `STEP: ${why}`;
  // the B-rep state: for the same painting, built or not, refused or not; in the painting's view only
  brep?.button(S.running || !k || lab.view === 'debug' ? why : lab.view ? 'in the painting only (← Back to it)' : null);
  bodyButton();
  edit?.button();
  barriers?.button();
  stepsShow();
}
// the workflow's bar: what each step says under its button, and the one to do next marked (steps.js)
function stepsShow() {
  const k = S.solid, on = !!edit?.on;
  const s = stepsOf({ open: !!S.bytes, running: S.running, seams: barriers?.count() ?? 0, painted: !!S.report, groups: S.report?.groups.length ?? 0,
    fields: fieldsDiffer(), seamsMoved: seamsMoved(), edited: !!S.edited, editing: on, pending: on && edit.changed,
    building: !!k?.building, refused: k?.refused ?? null, info: k?.built?.info ?? null, outdated: !!k?.outdated });
  for (const li of $('steps').querySelectorAll('[data-step]')) {
    const name = li.dataset.step, says = $(`says-${name}`);
    says.textContent = s[name].text;
    says.title = s[name].title;
    says.dataset.tone = s[name].tone;
    li.classList.toggle('next', s.next === name);
  }
}
// `n` bytes for people
const sizeText = (n) => (n >= 1048576 ? `${(n / 1048576).toFixed(1)} MB` : `${Math.max(1, Math.round(n / 1024))} kB`);
// the file built downloaded, and said on one line: its name, size and the read-back summary; a warning sign when faces
// were demoted to facets, open sheets lie beside the bodies, the solid did not read back closed or it is no valid solid
// (`blockers`: saved all the same)
function solidSave(built) {
  const a = document.createElement('a');
  a.href = URL.createObjectURL(built.blob);
  a.download = built.name;
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 60000);
  const i = built.info, line = (t) => t.replace(/\s*\n\s*/g, '; ');
  const back = i.readBack != null ? line(i.readBack) : `not read back (${line(i.readBackError ?? 'no reason given')})`;
  const demoted = i.demoted > 0 ? `; ${i.demoted} faces as facets` : '';
  const invalid = i.blockers?.length ? ` though it is not a valid solid (${i.blockers.join('; ')})` : '';
  const check = checkSaid(i) ? `; ${checkSaid(i)}` : '';
  // what a modeller may still refuse a valid solid for
  const risks = invalid ? [] : foundSaid(i, true);
  const noted = risks.length ? `; a modeller may refuse some of its faces (${risks.join('; ')}): Check shows which` : '';
  status(`Saved ${built.name} (${sizeText(built.blob.size)})${invalid}: ${back}${sheetsSaid(i)}${demoted}${check}${noted}`, '', risks.length > 0 || i.demoted > 0 || i.sheets?.length > 0 || i.readBack == null || !i.closed || i.blockers?.length > 0);
}
// the share of the mesh's area the B-rep check may give up, in percent (0 to 100), as set in the STEP question's box:
// every solid built takes it, for other files too, remembered as the theme is; null: the module's default
const BUDGET_KEY = 'untessellator-brep-budget';
const budgetOf = (t) => {
  const v = typeof t === 'string' && t.trim() !== '' ? Number(t) : NaN;
  return Number.isFinite(v) && v >= 0 && v <= 100 ? v : null;
};
let checkBudget = null;
try { checkBudget = budgetOf(localStorage.getItem(BUDGET_KEY) ?? ''); } catch { /* the default */ }
function budgetSet(v) {
  checkBudget = v;
  try { localStorage.setItem(BUDGET_KEY, String(v)); } catch { /* not remembered */ }
}
// asked before a file is downloaded: one that is no valid solid (`blockers`), or one the B-rep check made valid by
// giving faces up (`check.kept`, `givenUp`)
const solidAsked = (i) => i.blockers?.length > 0 || (i.check?.kept && i.check.givenUp > 0);
// what the status says of a file built and asked about
const solidPending = (i) => (i.blockers?.length
  ? `it is not a valid solid (${i.blockers.join('; ')})${checkSaid(i) ? `; ${checkSaid(i)}` : ''}`
  : `it is a valid solid; ${checkSaid(i)}`) + sheetsSaid(i);
// the question's box for the file built (solidAsked), on every click: no valid solid, its reasons (and what the check
// tried); valid, what the check gave up to make it so, the kinds of defects it gave faces up for; the read-back summary
// and the checks folded under them, and the check's budget with Build again (the solid built anew with it, the cached
// one replaced: valid with nothing given up, it is saved at once; else the box asks again of the new one). The file to
// save (Download anyway, Download), or null for Cancel (Esc, a click beside it). While it builds, its buttons and Esc
// do nothing; a box closed all the same leaves the build to finish into the cache, not saved
function stepAsk(built) {
  const d = $('stepAsk'), field = $('stepAskBudget'), why = $('stepAskBudgetWhy');
  let cur = built, busy = false, over = false;
  const fill = (b) => {
    const i = b.info, bad = i.blockers?.length > 0;
    $('stepAskName').textContent = b.name;
    $('stepAskSign').hidden = !bad;
    $('stepAskIs').textContent = bad ? 'is not a valid solid' : 'is a valid solid';
    const c = i.check;
    $('stepAskLead').textContent = bad ? 'A modeller is likely to refuse it or to repair it:'
      : `The B-rep check gave up ${c.givenUp} faces, ${(100 * c.area).toFixed(2)}% of the area, to make it so; the checks found at them:`;
    // and, where the B-rep check gave faces up and went back (or could give none up), that it did and why
    const tried = checkSaid(i) && !c?.kept ? [checkSaid(i)] : [];
    const beside = (i.sheets ?? []).map((t) => `a warning: ${t}`);
    const lines = bad ? [...i.blockers, ...foundSaid(i), ...tried, ...beside] : [...(c.kinds ?? []), ...foundSaid(i).map((t) => `still a warning: ${t}`), ...beside];
    $('stepAskWhy').replaceChildren(...lines.map((t) => Object.assign(document.createElement('li'), { textContent: t })));
    const back = i.readBack != null ? `read back: ${i.readBack}` : `not read back: ${i.readBackError ?? 'no reason given'}`;
    $('stepAskChecks').textContent = `${back}\n\nchecks: ${i.checks ?? 'not run (not read back)'}`;
    d.querySelector('details').open = false;
    const save = $('stepAskSave');
    save.textContent = bad ? 'Download anyway' : 'Download';
    save.className = bad ? 'danger' : 'primary';
    $('stepAskCancel').className = bad ? 'primary' : '';
    field.value = i.budget != null ? String(+Number(i.budget).toFixed(2)) : '';
    field.classList.remove('bad'); field.removeAttribute('aria-invalid'); why.textContent = '';
  };
  const hold = (on) => {
    busy = on;
    d.classList.toggle('busy', on);
    d.setAttribute('aria-busy', String(on));
    for (const b of [$('stepAskSave'), $('stepAskCancel'), $('stepAskAgain')]) b.disabled = on;
    field.disabled = on;
    $('stepAskAgain').textContent = on ? 'Building…' : 'Build again';
  };
  fill(cur);
  return new Promise((done) => {
    const end = (save) => {
      if (over) return;
      over = true;
      d.removeEventListener('close', closed);
      d.removeEventListener('cancel', escape);
      d.removeEventListener('click', beside);
      field.removeEventListener('keydown', enter);
      $('stepAskSave').onclick = $('stepAskCancel').onclick = $('stepAskAgain').onclick = null;
      if (d.open) d.close();
      done(save);
    };
    // Esc closes the dialog: Cancel; not while it builds
    const escape = (e) => { if (busy) e.preventDefault(); };
    const closed = () => end(null);
    // a click on the backdrop lands on the dialog itself, outside its box
    const beside = (e) => {
      if (busy || e.target !== d) return;
      const r = d.getBoundingClientRect();
      if (e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom) end(null);
    };
    const again = async () => {
      if (busy) return;
      const v = budgetOf(field.value);
      if (v === null) {
        field.classList.add('bad'); field.setAttribute('aria-invalid', 'true');
        why.textContent = field.value.trim() === '' && !field.validity.badInput
          ? 'Give the share of the area in percent, from 0 to 100.'
          : 'Not a share of the area: give a number from 0 to 100 (percent).';
        field.focus();
        return;
      }
      budgetSet(v);
      const k = S.solid;
      if (!k) { end(null); return; }
      hold(true);
      // the solid built anew for the same painting kept, the cached one replaced (the B-rep view follows it)
      const fresh = { worker: k.worker, here: k.here, shown: k.shown, queue: k.queue, building: false, built: null, refused: null };
      S.solid = fresh;
      brep?.sync();
      await solidBuild(fresh);
      hold(false);
      const b = fresh.built;
      // closed meanwhile (or the painting let go): kept in the cache, not saved
      if (over || S.solid !== fresh || !b) {
        if (b) status(`${b.name} is built, not saved: ${solidPending(b.info)}`, '', true);
        end(null);
        return;
      }
      cur = b;
      if (!solidAsked(b.info)) { end(b); return; }
      status(`${b.name} is built, not saved yet: ${solidPending(b.info)}`, '', true);
      fill(b);
      (b.info.blockers?.length ? $('stepAskCancel') : $('stepAskSave')).focus();
    };
    const enter = (e) => { if (e.key === 'Enter') { e.preventDefault(); again(); } };
    d.addEventListener('close', closed);
    d.addEventListener('cancel', escape);
    d.addEventListener('click', beside);
    field.addEventListener('keydown', enter);
    $('stepAskSave').onclick = () => end(cur);
    $('stepAskCancel').onclick = () => end(null);
    $('stepAskAgain').onclick = again;
    hold(false);
    d.showModal();
    (cur.info.blockers?.length ? $('stepAskCancel') : $('stepAskSave')).focus();
  });
}
// the file built downloaded, once asked (stepAsk) when it is no valid solid or the check gave faces up to make it so,
// the status saying so meanwhile (not the building it said last); cancelled, the status says it was not saved and why
async function solidOffer(built) {
  if (solidAsked(built.info)) {
    status(`${built.name} is built, not saved yet: ${solidPending(built.info)}`, '', true);
    const out = await stepAsk(built);
    if (!out) {
      // the file the box ended with (built again in it, maybe); still building, or built again and refused, the
      // status says that instead
      const k = S.solid;
      if (k?.building || k?.refused) return;
      const last = k?.built ?? built;
      status(`${last.name} is built, not saved: ${solidPending(last.info)}`, '', true);
      return;
    }
    solidSave(out);
    return;
  }
  solidSave(built);
}
// the Details block's Solid row: the solid built (the command line's solid: line and the read-back summary) or why
// there is none; hidden before it was asked for
function solidRow() {
  const row = $('solidRow');
  if (!row) return;
  const k = S.solid, i = k?.built?.info;
  row.hidden = !i && !k?.refused;
  row.lastElementChild.innerHTML = i
    ? `${i.demoted > 0 || i.sheets?.length || i.readBack == null || !i.closed || i.blockers?.length ? '<span class="warn-sign">⚠</span> ' : ''}${escHtml(i.solid + sheetsSaid(i))}${i.check?.kept && checkSaid(i) ? `; ${escHtml(checkSaid(i))}` : ''}; read back: ${escHtml(i.readBack ?? `failed (${i.readBackError})`)}${i.blockers?.length ? `; not a valid solid: ${escHtml(i.blockers.join('; '))}` : ''}`
    : k?.refused ? `none: ${escHtml(k.refused)}` : '';
}
// a request (`msg`: `kind` 'solid' with its `name`, 'faults', 'gaps', 'patch' with its `group`, 'meetKept' with its `jobs` and `tol`, or an edit's) to the worker kept (or here, on the page's thread),
// one after the other: { step, info, secs, ... } or { error, broken }. A body painted anew (`kind: 'body'`) tells what it is
// doing meanwhile, as a painting does: the worker's events go to `told` (on the page's thread the module tells them
// as that painting's were told)
function keptRun(k, msg, told = () => {}) {
  const run = () => {
    if (k.here) {
      const call = msg.kind === 'solid' ? self.untessellatorSolid && (() => self.untessellatorSolid(msg.name, msg.budget))
        : msg.kind === 'body' ? self.untessellatorBody && (() => self.untessellatorBody(msg))
        : msg.kind.startsWith('edit') ? self.untessellatorEditing && (() => self.untessellatorEditing(msg))
        : msg.kind === 'gaps' ? self.untessellatorGaps
        : msg.kind === 'patch' ? self.untessellatorPatch && (() => self.untessellatorPatch(msg.group))
        : msg.kind === 'meetKept' ? self.untessellatorMeetKept && (() => self.untessellatorMeetKept(msg))
        : self.untessellatorFaults;
      if (!call) return Promise.resolve({ error: 'no painting kept on the page\'s thread' });
      // a moment for the status to show before the page is still
      return new Promise((r) => setTimeout(r, 50)).then(call);
    }
    if (!k.worker) return Promise.resolve({ error: 'the worker that kept the painting failed: paint again' });
    return new Promise((done) => {
      k.worker.onmessage = (e) => { if (e.data.event) told(e.data.event); else done(e.data); };
      k.worker.onerror = (e) => { e.preventDefault?.(); done({ error: e.message ?? 'the worker failed', broken: true }); };
      k.worker.postMessage(msg);
    });
  };
  const asked = (k.queue ?? Promise.resolve()).then(run).catch((err) => ({ error: String(err?.message ?? err), broken: true })).then((out) => {
    // a worker the request broke is of no more use
    if (out.broken && k.worker) { k.worker.terminate(); k.worker = null; }
    return out;
  });
  k.queue = asked;
  return asked;
}
// the solid of the painting kept, built once for whoever asks first (the STEP button, the B-rep state), the status
// counting the seconds meanwhile: the module's answer; `built` or `refused` set (with where the mesh is no solid)
function solidBuild(k) {
  if (k.asked) return k.asked;
  const file = S.file.name, name = file.replace(/\.[^.]*$/, '') || 'part', t0 = performance.now();
  k.building = true;
  stepButton();
  status(`Building the solid of ${file}…`, 'busy');
  const tick = setInterval(() => {
    if (S.solid !== k || !k.building) { clearInterval(tick); return; }
    status(`Building the solid of ${file}… ${((performance.now() - t0) / 1000).toFixed(0)} s`, 'busy');
  }, 1000);
  k.asked = keptRun(k, { kind: 'solid', name, budget: checkBudget }).then((out) => {
    clearInterval(tick);
    // the painting let go meanwhile (a new one, a new file): nothing to say
    if (S.solid !== k) return out;
    k.building = false;
    if (out.error) {
      k.refused = out.error;
      k.defects = out.defects;
      status(`No solid: ${out.error}`, 'error');
    } else k.built = { blob: new Blob([out.step], { type: 'application/step' }), name: `${name}.step`, info: out.info, out };
    solidRow();
    stepButton();
    return out;
  });
  return k.asked;
}
$('step').addEventListener('click', async () => {
  const k = S.solid;
  if (!k || k.building || k.refused || S.running || lab.view === 'debug') return;
  if (k.built) { await solidOffer(k.built); return; }
  await solidBuild(k);
  if (S.solid === k && k.built) await solidOffer(k.built);
});

// ── the painting shown ──────────────────────────────────────────────────────
async function showPainting(glb) {
  const gltf = await new GLTFLoader().parseAsync(glb, '');
  clearRoot();
  // a new painting: the surfaces selection emptied (its groups' ids are the last painting's)
  S.preview = null; S.meshes = []; S.picked = null; sharingShown = []; meetReset();
  // the body chosen stays chosen while the painting has it (one body painted anew, the same file painted again)
  if (!(S.body < (S.report.bodies?.length ?? 0))) S.body = null;
  gltf.scene.updateMatrixWorld(true);
  gltf.scene.traverse((o) => {
    if (!o.isMesh) return;
    const node = o.userData.group !== undefined ? o : o.parent;
    const data = { ...node.userData };
    const geo = o.geometry.clone().applyMatrix4(o.matrixWorld);
    const group = data.group ?? null;
    const mesh = new THREE.Mesh(geo, new THREE.MeshStandardMaterial({ flatShading: true, side: THREE.DoubleSide, roughness: 0.7, vertexColors: false }));
    mesh.userData = { group, type: data.type ?? 'unpainted', groupColor: o.material.color.clone(), base: geo };
    // each corner's deviation colour, from its level (log10 of its distance x the diagonal; -100 off any surface)
    const lv = geo.getAttribute('_level');
    if (lv) {
      const col = new Float32Array(lv.count * 3), c = new THREE.Color();
      for (let i = 0; i < lv.count; i++) { (lv.getX(i) <= -99 ? c.copy(NO_SURFACE) : heatAt(lv.getX(i), HEAT.deviation, c)).toArray(col, 3 * i); }
      geo.setAttribute('color', new THREE.BufferAttribute(col, 3));
    }
    mesh.userData.faceGeo = faceGeometry(geo);
    root.add(mesh);
    S.meshes.push(mesh);
  });
  addEdges();
  addClouds();
  addOverlaps();
  // the camera framed once a file (a file with no preview: on its first painting)
  if (S.framed !== S.file) { frame(root); S.framed = S.file; }
  // the group picked before the repaint picked again: the groups are numbered anew, so along the ray it was clicked on
  if (S.pickRay) {
    ray.set(S.pickRay.origin, S.pickRay.direction);
    const here = regionsAt(ray.intersectObjects(pickable(), false)[0]);
    S.picked = here[Math.min(S.pickRay.at, here.length - 1)] ?? null;
    if (S.picked === null) S.pickRay = null;
  }
  setModes();
  summarize();
  showPicked();
}

// the face-distance view's geometry: each facet split in four through its edges' midpoints, every corner and midpoint
// coloured by its distance from its group's surface (_face: the corner's, and the midpoint's of the edge to the next)
function faceGeometry(geo) {
  const pos = geo.getAttribute('position'), fd = geo.getAttribute('_face');
  if (!fd) return null;
  const nf = pos.count / 3, P = new Float32Array(nf * 4 * 9), C = new Float32Array(nf * 4 * 9);
  const v = (i) => new THREE.Vector3().fromBufferAttribute(pos, i), c = new THREE.Color();
  const color = (d) => (d < 0 ? c.copy(NO_SURFACE) : heatAt(Math.log10(Math.max(d, 1e-30)), HEAT.face, c));
  let w = 0;
  const put = (p, d) => { p.toArray(P, w); color(d).toArray(C, w); w += 3; };
  for (let f = 0; f < nf; f++) {
    const a = v(3 * f), b = v(3 * f + 1), e = v(3 * f + 2);
    const ab = a.clone().lerp(b, 0.5), be = b.clone().lerp(e, 0.5), ea = e.clone().lerp(a, 0.5);
    const [da, dab] = [fd.getX(3 * f), fd.getY(3 * f)], [db, dbe] = [fd.getX(3 * f + 1), fd.getY(3 * f + 1)], [de, dea] = [fd.getX(3 * f + 2), fd.getY(3 * f + 2)];
    put(a, da); put(ab, dab); put(ea, dea);
    put(ab, dab); put(b, db); put(be, dbe);
    put(ea, dea); put(be, dbe); put(e, de);
    put(ab, dab); put(be, dbe); put(ea, dea);
  }
  const g = new THREE.BufferGeometry();
  g.setAttribute('position', new THREE.BufferAttribute(P, 3));
  g.setAttribute('color', new THREE.BufferAttribute(C, 3));
  g.computeVertexNormals();
  return g;
}

// the mesh's edges, drawn over it as the Edges button says: off, dark lines (for a light painting) or light ones (for
// a dark one); one press goes to the next
const EDGE_LOOKS = { dark: { color: 0x000000, opacity: 0.35 }, light: { color: 0xffffff, opacity: 0.6 } };
const EDGE_MODES = ['off', 'dark', 'light'];
let edgeMode = 'off';
// a set of edge lines (`userData.edges`) shown as the mode says
function edgeLook(lines) {
  const look = EDGE_LOOKS[edgeMode];
  lines.visible = !!look && !lines.userData.off;
  if (look) { lines.material.color.setHex(look.color); lines.material.opacity = look.opacity; }
  return lines;
}
function edgesMode(mode) {
  edgeMode = mode;
  const b = $('edges'), next = EDGE_MODES[(EDGE_MODES.indexOf(mode) + 1) % EDGE_MODES.length];
  b.dataset.edges = mode;
  b.setAttribute('aria-pressed', String(mode !== 'off'));
  b.title = `The mesh's edges: ${mode === 'off' ? 'off' : `${mode} lines`}. Press for ${next === 'off' ? 'none' : `${next} lines`}`;
  // the painting's, an experiment's, the Edit state's
  scene.traverse((o) => { if (o.userData.edges) edgeLook(o); });
}
$('edges').addEventListener('click', () => edgesMode(EDGE_MODES[(EDGE_MODES.indexOf(edgeMode) + 1) % EDGE_MODES.length]));
function addEdges() {
  const mat = new THREE.LineBasicMaterial({ color: 0x000000, transparent: true, opacity: 0.35 });
  for (const m of [...root.children]) {
    if (!m.isMesh) continue;
    const lines = new THREE.LineSegments(new THREE.WireframeGeometry(m.userData.base ?? m.geometry), mat);
    lines.raycast = () => {}; lines.userData.edges = true;
    m.userData.lines = lines;
    root.add(edgeLook(lines));
  }
  for (const m of root.children) if (m.isMesh) { m.material.polygonOffset = true; m.material.polygonOffsetFactor = 1; m.material.polygonOffsetUnits = 1; }
}
// round dots: a disc as each point's texture, the corners cut away
const DISC = (() => {
  const disc = document.createElement('canvas'); disc.width = disc.height = 32;
  const g = disc.getContext('2d'); g.fillStyle = '#fff'; g.beginPath(); g.arc(16, 16, 15, 0, 2 * Math.PI); g.fill();
  return new THREE.CanvasTexture(disc);
})();
// clouds' points as round dots with a dark halo (the painting's and the debugger's), shown as the Points toggle says:
// { objects (to add to the scene), set(positions, colours) }
function cloudPoints() {
  const geo = new THREE.BufferGeometry();
  const halo = new THREE.Points(geo, new THREE.PointsMaterial({ size: 10, sizeAttenuation: false, color: 0x000000, map: DISC, alphaTest: 0.5 }));
  const dots = new THREE.Points(geo, new THREE.PointsMaterial({ size: 7, sizeAttenuation: false, vertexColors: true, map: DISC, alphaTest: 0.5 }));
  for (const p of [halo, dots]) {
    // drawn nearer the eye than the surface they lie on by about a dot's width on screen (scale: half the view's
    // height in pixels; projectionMatrix[1][1]: 1 / tan of half the field of view), so a tilted surface does not cut
    // them in half, the dot in front of its halo; a point behind a wall stays hidden
    const px = p === dots ? 16 : 15;
    p.material.onBeforeCompile = (sh) => { sh.vertexShader = sh.vertexShader.replace('#include <project_vertex>', `#include <project_vertex>\n  gl_Position = projectionMatrix * vec4(mvPosition.xyz * (1.0 - ${px}.0 / (projectionMatrix[1][1] * scale)), 1.0);`); };
    p.material.customProgramCacheKey = () => `cloud-${px}`;
    p.raycast = () => {}; p.userData.clouds = true; p.visible = $('clouds').checked;
  }
  return {
    objects: [halo, dots],
    set(pos, col) {
      geo.setAttribute('position', new THREE.BufferAttribute(pos, 3));
      geo.setAttribute('color', new THREE.BufferAttribute(col, 3));
      geo.computeBoundingSphere();
    },
  };
}
// the regions' sparse clouds (S.clouds: 20 bytes a point, its centroid then its region and group) as points, each
// region its own colour, shown as the Points toggle says
function addClouds() {
  const d = S.clouds, n = d ? Math.floor(d.byteLength / 20) : 0;
  $('clouds').disabled = !n;
  if (!n) return;
  const pos = new Float32Array(n * 3), col = new Float32Array(n * 3);
  const regions = new Set();
  for (let k = 0; k < n; k++) {
    for (let a = 0; a < 3; a++) pos[3 * k + a] = d.getFloat32(20 * k + 4 * a, true);
    const r = d.getUint32(20 * k + 12, true);
    regions.add(r);
    planeColor(r).toArray(col, 3 * k);
  }
  const pts = cloudPoints();
  pts.set(pos, col);
  for (const p of pts.objects) root.add(p);
  $('clouds').closest('label').title = `Each region's sparse cloud: ${n} points on ${regions.size} regions (at most 32 a region of up to 512 facets, 64 a larger one), coloured by region`;
}
// the regions that share facets with another (S.overlaps: six numbers an edge), each one's perimeter in white, on a dark
// halo so it reads on light colours too
function addOverlaps() {
  if (!S.overlaps?.length) return;
  root.add(wideSegments(S.overlaps, new THREE.Color(0x000000), 4.5, 1), wideSegments(S.overlaps, new THREE.Color(0xffffff), 2.5, 2));
}
$('clouds').addEventListener('change', (e) => { for (const o of [...root.children, ...labRoot.children]) if (o.userData.clouds) o.visible = e.target.checked; lab.cloudsShown?.(); });

// the regions' borders as thick lines, dark edged light so they read on any colouring, shown as the Regions toggle says:
// under the perimeters of addOverlaps and, in the Edit state, under the selection's outline (edit.js), which is wider
const borderLines = (seg) => [wideSegments(seg, new THREE.Color(0xffffff), 5, 0.5), wideSegments(seg, new THREE.Color(0x111827), 3.5, 0.6)];
// the painting's, made when first shown, and again for a new painting (`meshes`) or another body chosen (`body`): the
// borders of the body chosen alone
const regionLines = { meshes: null, body: null, lines: [] };
function showRegionLines() {
  const on = $('borders').checked && S.meshes.length > 0;
  if (on && (regionLines.meshes !== S.meshes || regionLines.body !== S.body)) {
    for (const l of regionLines.lines) { root.remove(l); wideLines.delete(l.userData.wide); l.geometry.dispose(); l.material.dispose(); }
    const shown = S.meshes.filter((m) => S.body === null || bodyOfMesh(m) === S.body), at = shown.map((m) => m.userData.base.getAttribute('position').array);
    const pos = new Float32Array(at.reduce((n, p) => n + p.length, 0)), owner = new Int32Array(pos.length / 9);
    let w = 0;
    shown.forEach((m, i) => { pos.set(at[i], w); owner.fill(m.userData.group ?? -1, w / 9, (w + at[i].length) / 9); w += at[i].length; });
    const seg = seam.regionBorders(seam.readMesh(pos), owner, -1);
    Object.assign(regionLines, { meshes: S.meshes, body: S.body, lines: seg.length ? borderLines(seg) : [] });
    for (const l of regionLines.lines) root.add(l);
  }
  for (const l of regionLines.lines) l.visible = on;
}
$('borders').addEventListener('change', () => { showRegionLines(); edit?.borders(); });

// ── the views ───────────────────────────────────────────────────────────────
// The bar over the preview: how the mesh is coloured (one choice, S.mode, shared by the painting, Manual and the
// debugger), the view toggles (Edges, Regions, Points), the Surfaces and B-rep states, the side panel's button; at its left end the name of
// an experiment's view and the way back from it
const modeButtons = [...document.querySelectorAll('#modes button[data-mode]')];
const COLOUR_NAMES = { mesh: 'Plain', group: 'Group', type: 'Type', deviation: 'Deviation', face: 'Face distance' };
const pressMode = (mode) => { for (const b of modeButtons) b.setAttribute('aria-pressed', String(b.dataset.mode === mode)); };
// the bar's controls as the view shown allows: the colouring in the painting (once painted), Manual and the debugger,
// greyed in the experiments of their own colours; Surfaces in the painting only, once painted
function barState() {
  const own = !!lab.view && lab.view !== 'manual' && lab.view !== 'debug';
  const regions = lab.view === 'manual' || lab.view === 'debug' || S.meshes.length > 0 || !!edit?.on;
  for (const b of modeButtons) b.disabled = own || (b.dataset.mode !== 'mesh' && !regions);
  $('colour').classList.toggle('off', own);
  $('colour').title = own ? 'This view has colours of its own: the colouring returns with the painting' : '';
  // the colour shown: plain before any painting, else the one chosen
  pressMode(own ? null : regions ? S.mode : 'mesh');
  $('borders').disabled = !!lab.view || (!S.meshes.length && !edit?.on);
  $('surfaces').disabled = !!lab.view || (!S.report && !edit?.on);
  $('surfaces').title = lab.view ? 'Surfaces: in the painting only (← Back to it)' : !S.report ? 'Surfaces: once painted' : 'Surfaces: click groups to choose them; their whole fitted surfaces are drawn, and the curves each two meet in';
  // an experiment's view: its name and the way back; the Edit state (its button pressed names it): the way back
  $('viewName').hidden = !lab.view;
  $('back').hidden = $('backSep').hidden = !lab.view && !edit?.on;
  // the Paint button (an editing left may have been brought up to the seams, or not), and with it the STEP button: none
  // in the debugger's view
  paintButton();
}
// the bar and the colouring after a file opened or a painting shown
function setModes() {
  barState();
  setMode(S.mode);
}
function sidePanel(shown) {
  $('side').hidden = !shown;
  $('sideToggle').setAttribute('aria-pressed', String(shown));
}
// a colouring chosen: remembered, and shown in the view of regions shown (the painting, Manual, the debugger)
for (const b of modeButtons) b.addEventListener('click', () => {
  if (b.disabled) return;
  S.mode = b.dataset.mode;
  pressMode(S.mode);
  if (edit?.on) edit.recolour();
  if (lab.view === 'manual') manualSetView();
  else if (lab.view === 'debug') lab.setView?.(S.mode);
  else if (!lab.view) setMode(S.mode);
});
$('sideToggle').addEventListener('click', () => sidePanel($('side').hidden));
// the painting coloured as `mode` says (plain before it is painted), the groups chosen or picked lit
function setMode(mode) {
  S.mode = mode;
  if (!lab.view) barState();
  $('side-title').textContent = S.report ? `Painting · ${COLOUR_NAMES[mode] ?? mode}` : 'Painting';
  $('side-empty').hidden = !!S.report;
  for (const m of S.meshes) {
    const u = m.userData, hi = meet.on ? meet.chosen.includes(u.group) : S.picked !== null && u.group === S.picked;
    m.geometry = mode === 'face' && u.faceGeo ? u.faceGeo : u.base;
    const vc = mode === 'deviation' || mode === 'face';
    m.material.vertexColors = vc;
    m.material.color = vc ? new THREE.Color(0xffffff)
      : mode === 'type' ? typeColor(u.type)
      : mode === 'mesh' ? PREVIEW.clone()
      : u.groupColor.clone();
    m.material.emissive = new THREE.Color(hi ? 0x333333 : 0x000000);
    // a body chosen: the others dimmed, or hidden, their edges not drawn
    const other = S.body !== null && bodyOfMesh(m) !== S.body;
    m.visible = !(other && S.hideOthers);
    m.material.transparent = other; m.material.opacity = other ? 0.12 : 1; m.material.depthWrite = !other;
    if (u.lines) { u.lines.userData.off = other; edgeLook(u.lines); }
    m.material.needsUpdate = true;
  }
  showRegionLines();
  showSharing();
  showSurface();
  legend();
}

// ── the surface view: the selected group's whole surface, half transparent ──
const surfaceShow = new THREE.Group();
scene.add(surfaceShow);
const SURFACE_MAT = new THREE.MeshStandardMaterial({ color: 0xffc685, transparent: true, opacity: 0.5, side: THREE.DoubleSide, depthWrite: false, roughness: 0.6 });
// a grid of nu x nv quads over (u, v) in [0, 1]^2, its points f(u, v)
function gridGeometry(nu, nv, f) {
  const pos = [], idx = [];
  for (let i = 0; i <= nu; i++) for (let j = 0; j <= nv; j++) pos.push(...f(i / nu, j / nv).toArray());
  for (let i = 0; i < nu; i++) for (let j = 0; j < nv; j++) {
    const a = i * (nv + 1) + j, b = a + nv + 1;
    idx.push(a, b, a + 1, b, b + 1, a + 1);
  }
  const geo = new THREE.BufferGeometry();
  geo.setAttribute('position', new THREE.Float32BufferAttribute(pos, 3));
  geo.setIndex(idx);
  geo.computeVertexNormals();
  return geo;
}
// two unit vectors across `a`
function across(a) {
  const u = new THREE.Vector3().crossVectors(a, Math.abs(a.x) < 0.9 ? new THREE.Vector3(1, 0, 0) : new THREE.Vector3(0, 1, 0)).normalize();
  return [u, new THREE.Vector3().crossVectors(a, u)];
}
// the part's extent along `a` from `o`: [min, max], a little more
function spanAlong(box, o, a) {
  let lo = Infinity, hi = -Infinity;
  for (let k = 0; k < 8; k++) {
    const c = new THREE.Vector3(k & 1 ? box.max.x : box.min.x, k & 2 ? box.max.y : box.min.y, k & 4 ? box.max.z : box.min.z);
    const t = c.sub(o).dot(a);
    lo = Math.min(lo, t); hi = Math.max(hi, t);
  }
  const pad = 0.05 * (hi - lo);
  return [lo - pad, hi + pad];
}
// group `g`'s surface as a mesh: a plane a square the size of the part, a cylinder or a cone across the part along
// its axis (a cone from its apex, on the nappe the group is on), a sphere or a torus whole; null with no surface
function surfaceGeometryOf(g) {
  const s = g?.surface;
  if (!s || !g.type) return null;
  const V = (x) => new THREE.Vector3(...x);
  const at = (o, a, u, v, x, y, z) => o.clone().addScaledVector(u, x).addScaledVector(v, y).addScaledVector(a, z);
  const TAU = 2 * Math.PI;
  const box = new THREE.Box3().setFromObject(root), size = box.getSize(new THREE.Vector3()).length() || 1;
  const own = new THREE.Box3();
  for (const m of S.meshes) if (m.userData.group === g.id) own.expandByObject(m);
  const mid = (own.isEmpty() ? box : own).getCenter(new THREE.Vector3());
  if (g.type === 'plane') {
    const n = V(s.normal).normalize(), [u, v] = across(n);
    const c = mid.clone().addScaledVector(n, -mid.clone().sub(V(s.origin)).dot(n));
    return gridGeometry(1, 1, (x, y) => at(c, n, u, v, (x - 0.5) * size, (y - 0.5) * size, 0));
  }
  if (g.type === 'cylinder') {
    const a = V(s.axis).normalize(), [u, v] = across(a), o = V(s.point), [lo, hi] = spanAlong(box, o, a);
    return gridGeometry(96, 1, (x, y) => at(o, a, u, v, s.radius * Math.cos(TAU * x), s.radius * Math.sin(TAU * x), lo + (hi - lo) * y));
  }
  if (g.type === 'cone') {
    const a = V(s.axis).normalize(), [u, v] = across(a), o = V(s.apex), tan = Math.tan(THREE.MathUtils.degToRad(s.halfAngleDeg));
    const [lo, hi] = spanAlong(box, o, a);
    const side = mid.clone().sub(o).dot(a) >= 0;
    const t0 = side ? Math.max(0, lo) : Math.min(0, hi), t1 = side ? Math.max(0, hi) : Math.min(0, lo);
    return gridGeometry(96, 24, (x, y) => { const t = t0 + (t1 - t0) * y, r = Math.abs(t) * tan; return at(o, a, u, v, r * Math.cos(TAU * x), r * Math.sin(TAU * x), t); });
  }
  if (g.type === 'sphere') {
    const o = V(s.center), a = new THREE.Vector3(0, 0, 1), [u, v] = across(a);
    return gridGeometry(96, 48, (x, y) => { const p = Math.PI * y; return at(o, a, u, v, s.radius * Math.sin(p) * Math.cos(TAU * x), s.radius * Math.sin(p) * Math.sin(TAU * x), s.radius * Math.cos(p)); });
  }
  if (g.type === 'torus') {
    const a = V(s.axis).normalize(), [u, v] = across(a), o = V(s.center), R = s.majorRadius, r = s.minorRadius;
    return gridGeometry(128, 48, (x, y) => { const w = R + r * Math.cos(TAU * y); return at(o, a, u, v, w * Math.cos(TAU * x), w * Math.sin(TAU * x), r * Math.sin(TAU * y)); });
  }
  return null;
}
// The Surfaces state (`on`): the groups chosen (click: one more, or one less), each one's surface drawn, and for each two
// of them the curve their surfaces meet in, as the core's brep module makes a solid's edge (brep::meeting): along the
// points of the border the two share (all its vertices, or as many as asked, spread evenly), or along points picked on
// the part. Its selection is its own, apart from the group picked, and kept when the state is left
// A patch chosen (a B-spline surface fitted by hand) is drawn from the module's `patch(group)` (its grid, its control
// net, its knot lines), asked of the instance that keeps the painting once per patch per painting (`patches`, of the
// painting kept `patchesOf`); where it meets another surface is asked of that instance too (`meetKept`)
const meet = { on: false, chosen: [], picked: new Map(), picking: null, worker: null, id: 0, shared: null, borders: new Map(), curves: new Map(), patches: new Map(), patchesOf: null };
const MEET_KINDS = ['plane', 'cylinder', 'cone', 'sphere', 'torus'];
const MEET_CURVE = new THREE.Color(0xe6007a);
// a group, or a region sharing facets with another (S.sharing), by its id
const groupOf = (id) => S.report?.groups.find((x) => x.id === id) ?? S.sharing.find((x) => x.id === id);
const groupColorOf = (id) => S.meshes.find((m) => m.userData.group === id)?.userData.groupColor ?? (S.sharing.some((x) => x.id === id) ? planeColor(id) : PREVIEW);
const pairKey = (a, b) => (a < b ? `${a}:${b}` : `${b}:${a}`);
// a new painting: nothing chosen, no point picked, no border known
function meetReset() {
  Object.assign(meet, { chosen: [], picking: null, shared: null, id: meet.id + 1, patchesOf: null });
  for (const m of [meet.picked, meet.borders, meet.curves, meet.patches]) m.clear();
}
// a surface as the module reads it: its kind and eight numbers (web/wasm/src/meet.rs), a patch's or an extrusion's 5 and
// its group's id (the instance that keeps the painting has the rest); null with none
function surfaceNumbers(g) {
  if (splined(g?.type)) return [5, g.id, 0, 0, 0, 0, 0, 0, 0];
  const s = g?.surface, kind = MEET_KINDS.indexOf(g?.type);
  if (!s || kind < 0) return null;
  const n = [[s.origin, s.normal], [s.axis, s.point, s.radius], [s.axis, s.apex, THREE.MathUtils.degToRad(s.halfAngleDeg)], [s.center, s.radius], [s.axis, s.center, s.majorRadius, s.minorRadius]][kind].flat();
  return [kind, ...n, ...Array(8 - n.length).fill(0)];
}
// the edges each two groups share, by their pairKey, read off the mesh once: { at (a vertex's place by its key), pairs }
function sharedEdges() {
  if (meet.shared) return meet.shared;
  const at = new Map(), of = new Map(), pairs = new Map();
  for (const m of S.meshes) {
    const id = m.userData.group, pos = m.userData.base.getAttribute('position');
    if (id === null) continue;
    const corner = (i) => { const p = [pos.getX(i), pos.getY(i), pos.getZ(i)], k = p.join(); if (!at.has(k)) at.set(k, p); return k; };
    for (let f = 0; f + 2 < pos.count; f += 3) {
      const c = [corner(f), corner(f + 1), corner(f + 2)];
      for (let k = 0; k < 3; k++) {
        const e = [c[k], c[(k + 1) % 3]].sort(), key = e.join('|'), ids = of.get(key);
        if (!ids) { of.set(key, [id]); continue; }
        if (ids.includes(id)) continue;
        for (const o of ids) { const both = pairKey(o, id); if (!pairs.has(both)) pairs.set(both, []); pairs.get(both).push(e); }
        ids.push(id);
      }
    }
  }
  return (meet.shared = { at, pairs });
}
// the border groups `a` and `b` share: its chains of vertices in order, each a list of points (closed: its first again last)
function borderOf(a, b) {
  const key = pairKey(a, b);
  if (meet.borders.has(key)) return meet.borders.get(key);
  const { at, pairs } = sharedEdges(), next = new Map();
  for (const [p, q] of pairs.get(key) ?? []) {
    for (const [x, y] of [[p, q], [q, p]]) { if (!next.has(x)) next.set(x, new Set()); next.get(x).add(y); }
  }
  // the open chains from their ends (or where the border forks), then the loops left
  const chains = [], walk = (from) => {
    const chain = [from];
    for (let v = from; ;) {
      const to = next.get(v).values().next().value;
      if (to === undefined) break;
      next.get(v).delete(to); next.get(to).delete(v);
      chain.push(to); v = to;
      if (to === from || ends.has(to)) break;
    }
    if (chain.length > 1) chains.push(chain.map((k) => at.get(k)));
  };
  const ends = new Set([...next].filter(([, to]) => to.size !== 2).map(([v]) => v));
  for (const v of ends) while (next.get(v).size) walk(v);
  for (const v of next.keys()) while (next.get(v).size) walk(v);
  meet.borders.set(key, chains);
  return chains;
}
// `n` of a chain's own vertices, those nearest to even spacing along it, its ends kept (a closed one's `n` and its first
// again); all of them when it has no more. Never a point between two: on a chord it lies off the curve the vertices are on
function spread(chain, n) {
  const last = chain.length - 1, closed = last > 1 && chain[0] === chain[last], steps = closed ? n : n - 1;
  if (last <= steps) return chain;
  const far = [0];
  for (let i = 1; i <= last; i++) far.push(far[i - 1] + Math.hypot(...chain[i].map((x, k) => x - chain[i - 1][k])));
  const out = [chain[0]];
  for (let s = 1, i = 1; s < steps; s++, i++) {
    const d = (far[last] * s) / steps, most = last - (steps - s);
    // on to the nearest, leaving a vertex for each still to take
    while (i < most && Math.abs(far[i + 1] - d) <= Math.abs(far[i] - d)) i++;
    out.push(chain[i]);
  }
  out.push(chain[last]);
  return out;
}
// of more groups chosen than this, only the pairs side by side (or with points picked) are met: the others are too many
const MEET_APART = 12;
// (a linear extrusion is one too: a B-spline surface straight along one direction)
const splined = (type) => type === 'patch' || type === 'extrusion';
const isPatch = (id) => splined(groupOf(id)?.type);
// a patch of the painting kept, group `id`'s, as the module gives it (decoded: { info, grid, control, lines }), or
// { pending } while asked, or { error }; asked once per patch per painting, Surfaces drawn again on its answer
function patchData(id) {
  if (meet.patchesOf !== S.solid) { meet.patches.clear(); meet.patchesOf = S.solid; }
  if (meet.patches.has(id)) return meet.patches.get(id);
  if (!S.solid) { const out = { error: 'the painting is no longer kept: paint again to draw its patch' }; meet.patches.set(id, out); return out; }
  const asked = { pending: true }, k = S.solid;
  meet.patches.set(id, asked);
  keptRun(k, { kind: 'patch', group: id }).then((out) => {
    if (meet.patchesOf !== k || meet.patches.get(id) !== asked) return;
    meet.patches.set(id, out.error ? { error: out.error } : {
      info: out.info, grid: new Float32Array(out.grid), control: new Float32Array(out.control), lines: new DataView(out.lines),
    });
    if (meet.on) showSurface();
  });
  return asked;
}
// knot lines' colours: those of one u (running along v), those of one v
const KNOT_COLOURS = [new THREE.Color(0xd62728), new THREE.Color(0x1f77b4)];
// patch `p` (patchData's) drawn into Surfaces: its grid as a surface (`mat`), its control net and its knot lines as
// the boxes say, over the part; or as `how` says ({ surface, net, knots: whether each is drawn; into: the group), as
// the Edit state's Patch mode draws its patch
function drawPatch(p, mat, how = { surface: $('meetSurfaces').checked, net: $('meetNet').checked, knots: $('meetKnots').checked, into: surfaceShow }) {
  const [gu, gv] = p.info.grid, [nu, nv] = p.info.net, pos = new Float32Array(3 * gu * gv), nor = new Float32Array(3 * gu * gv);
  for (let i = 0; i < gu * gv; i++) for (let k = 0; k < 3; k++) { pos[3 * i + k] = p.grid[6 * i + k]; nor[3 * i + k] = p.grid[6 * i + 3 + k]; }
  if (how.surface) {
    const index = [];
    for (let i = 0; i + 1 < gu; i++) for (let j = 0; j + 1 < gv; j++) {
      const a = i * gv + j, b = a + gv;
      index.push(a, b, b + 1, a, b + 1, a + 1);
    }
    const geo = new THREE.BufferGeometry();
    geo.setAttribute('position', new THREE.BufferAttribute(pos, 3));
    geo.setAttribute('normal', new THREE.BufferAttribute(nor, 3));
    geo.setIndex(index);
    how.into.add(Object.assign(new THREE.Mesh(geo, mat), { renderOrder: 5, raycast: () => {} }));
  }
  const over = (l) => { l.material.depthTest = false; l.material.transparent = true; how.into.add(l); };
  if (how.net) {
    const c = p.control, at = (i, j) => [c[3 * (i * nv + j)], c[3 * (i * nv + j) + 1], c[3 * (i * nv + j) + 2]], seg = [];
    for (let i = 0; i < nu; i++) for (let j = 0; j < nv; j++) {
      if (i + 1 < nu) seg.push(...at(i, j), ...at(i + 1, j));
      if (j + 1 < nv) seg.push(...at(i, j), ...at(i, j + 1));
    }
    if (seg.length) over(wideSegments(seg, new THREE.Color(0x303030), 1.5, 9));
    const pts = cloudPoints(), col = new Float32Array(c.length).fill(0.95);
    pts.set(Float32Array.from(c), col);
    for (const o of pts.objects) { o.visible = true; o.userData.clouds = false; o.material.depthTest = false; o.material.transparent = true; o.renderOrder = 12 + (o === pts.objects[1]); how.into.add(o); }
  }
  if (how.knots) {
    const L = p.lines, n = Math.floor(L.byteLength / 28), seg = new Array(6 * n), col = new Array(6 * n);
    for (let s = 0; s < n; s++) {
      const kc = KNOT_COLOURS[L.getUint32(28 * s + 24, true) ? 1 : 0];
      for (let q = 0; q < 6; q++) { seg[6 * s + q] = L.getFloat32(28 * s + 4 * q, true); col[6 * s + q] = [kc.r, kc.g, kc.b][q % 3]; }
    }
    if (n) over(wideSegments(seg, col, 2, 8));
  }
}
// a patch's numbers for the dashboard: its degrees, its net, each way's knots (the distinct values with their
// multiplicities, folded away when long), its domain, its vertices, and their worst and RMS distance from it beside
// its tolerance
function patchBlock(id) {
  const p = patchData(id), name = groupOf(id)?.name ?? `group ${id}`;
  const head = `<div class="dash-row"><span class="sw" style="background:#${groupColorOf(id).getHexString(THREE.SRGBColorSpace)}"></span><b>${escHtml(name)}</b></div>`;
  if (p.pending) return `<div class="meet-pair">${head}…</div>`;
  if (p.error) return `<div class="meet-pair">${head}<span class="error">${escHtml(p.error)}</span></div>`;
  const i = p.info;
  const knots = (k, way) => {
    const m = new Map();
    for (const x of k) m.set(x, (m.get(x) ?? 0) + 1);
    const list = [...m].map(([x, c]) => `${fmt(x)}${c > 1 ? ` ×${c}` : ''}`).join(', ');
    const what = `${way}: ${m.size} distinct of ${k.length}`;
    return m.size > 8 ? `<details><summary>${what}</summary>${list}</details>` : `<div>${what}: ${list}</div>`;
  };
  return `<div class="meet-pair">${head}
    <div>B-spline, degree ${i.degree.join(' × ')}, a net of ${i.net.join(' × ')} control points</div>
    <div class="small">Knots</div>${knots(i.knots[0], 'u')}${knots(i.knots[1], 'v')}
    <div>Domain: u ${fmt(i.domain[0][0])} to ${fmt(i.domain[0][1])}, v ${fmt(i.domain[1][0])} to ${fmt(i.domain[1][1])}</div>
    <div>${i.facets} facets, ${i.vertices} vertices: worst ${fmt(i.worst)} mm, RMS ${fmt(i.rms)} mm from it; tolerance ${i.tol == null ? `${fmt(S.info?.tol)} mm (the mesh's)` : `${fmt(i.tol)} mm`}</div>${i.unsure ? `<div class="note">${escHtml(lines.unsureNote(i, fmt))}</div>` : ''}</div>`;
}
// the pairs of the groups chosen that have surfaces (`patch`: one of the two is a patch or an extrusion):
// { a, b, key, lines (each a list of points), side (they share a border), picked, patch }
function meetPairs() {
  const n = Math.round(Number($('meetPoints').value)), ids = meet.chosen.filter((id) => surfaceNumbers(groupOf(id)));
  const pairs = [];
  for (let i = 0; i < ids.length; i++) for (let j = i + 1; j < ids.length; j++) {
    const [a, b] = [ids[i], ids[j]], key = pairKey(a, b), picked = meet.picked.get(key);
    if (ids.length > MEET_APART && !picked?.length && meet.picking !== key && !sharedEdges().pairs.has(key)) continue;
    const border = borderOf(a, b), lines = picked?.length ? [picked] : border.map((c) => (n >= 2 ? spread(c, n) : c));
    pairs.push({ a, b, key, lines, side: border.length > 0, picked: picked?.length ?? 0, patch: isPatch(a) || isPatch(b) });
  }
  // those side by side first
  return pairs.sort((p, q) => q.side - p.side);
}
// the module's answers for `jobs`, in a worker of its own kept for the next (the page's own thread when none can start)
async function meetRun(args) {
  const module = await wasmModule(), bytes = new Uint8Array(0);
  const here = async () => {
    if (!self.untessellatorLab) { if (!ONE) throw new Error('no worker could start'); (0, eval)(ONE.worker); }
    return self.untessellatorLab('meet', module, bytes, args);
  };
  if (!meet.worker) try { meet.worker = newWorker(); } catch { return here(); }
  const worker = meet.worker;
  return new Promise((done, fail) => {
    const stop = () => { worker.removeEventListener('message', answer); worker.removeEventListener('error', broke); };
    const answer = (e) => { if (e.data.id !== args.id && !e.data.error) return; stop(); done(e.data); };
    const broke = (e) => { e.preventDefault?.(); stop(); worker.terminate(); meet.worker = null; here().then(done, fail); };
    worker.addEventListener('message', answer);
    worker.addEventListener('error', broke);
    worker.postMessage({ kind: 'meet', bytes, module, ...args });
  });
}
// the same of the instance that keeps the painting
const meetKept = async (jobs) => (S.solid ? keptRun(S.solid, { kind: 'meetKept', jobs, tol: S.info.tol }) : { error: 'the painting is no longer kept: paint again' });
// the chosen groups' surfaces drawn, then the curves each two of them meet in as the module answers
function showSurface() {
  for (const c of surfaceShow.children) {
    if (c.userData.wide) { wideLines.delete(c.userData.wide); c.material.dispose(); }
    c.geometry.dispose();
  }
  surfaceShow.clear();
  const id = ++meet.id, on = meet.on && !!S.report && !lab.view;
  $('meet').hidden = !on;
  if (!on) return;
  // the surfaces, unless switched off: then the curves alone over the part
  // a patch whole from its grid, with its net and its knot lines as the boxes say (once the module has answered)
  for (const g of meet.chosen) {
    const mat = SURFACE_MAT.clone();
    if (meet.chosen.length > 1) mat.color.copy(groupColorOf(g));
    if (isPatch(g)) {
      const p = patchData(g);
      if (p.info) drawPatch(p, mat); else mat.dispose();
      continue;
    }
    const geo = $('meetSurfaces').checked ? surfaceGeometryOf(groupOf(g)) : null;
    if (!geo) { mat.dispose(); continue; }
    surfaceShow.add(Object.assign(new THREE.Mesh(geo, mat), { renderOrder: 5, raycast: () => {} }));
  }
  const pairs = meetPairs();
  meet.curves.clear();
  meetPanel(pairs);
  // those with a patch or an extrusion are asked of the instance that keeps the painting, the others of one of their own:
  // each drawn as it is answered
  const asks = [false, true].map((patch) => ({ patch, jobs: [], of: [] }));
  for (const p of pairs) for (const line of p.lines) {
    const { jobs, of } = asks[+p.patch];
    jobs.push({ data: Float64Array.from([...surfaceNumbers(groupOf(p.a)), ...surfaceNumbers(groupOf(p.b)), ...line.flat()]),
      // a border's vertex as far as a solid's edge may move it; a point picked lies as near the curve as a click does
      reach: p.picked ? 0.1 * S.report.diagonal : 100 * S.info.tol });
    of.push(p.key);
  }
  for (const { patch, jobs, of } of asks) if (jobs.length) (patch ? meetKept(jobs) : meetRun({ id, jobs, tol: S.info.tol })).catch((err) => ({ error: err.message ?? String(err) })).then((out) => {
    if (id !== meet.id) return;
    const met = out.met ?? jobs.map(() => ({ error: out.error ?? 'the module failed' }));
    met.forEach((m, k) => { if (!meet.curves.has(of[k])) meet.curves.set(of[k], []); meet.curves.get(of[k]).push(m); });
    drawCurves(met, new Set(of));
    meetPanel(pairs);
  });
}
// the curves `met`, the answers for the pairs `keys`
function drawCurves(met, keys) {
  const seg = [], dots = [], picks = [];
  for (const m of met) {
    for (let i = 3; i < (m.path?.length ?? 0); i += 3) seg.push(...m.path.slice(i - 3, i + 3));
    dots.push(...(m.points ?? []));
  }
  // over the part and the surfaces (as a transparent thing, or the surfaces, drawn last, would cover it): a curve lies
  // inside the part where its facets bulge past it
  const line = (col, width, order) => { const l = wideSegments(seg, col, width, order); l.material.depthTest = false; l.material.transparent = true; surfaceShow.add(l); };
  if (seg.length) { line(new THREE.Color(0xffffff), 6, 10); line(MEET_CURVE, 3, 11); }
  // the points picked where they were clicked, when their pair has no curve to move them onto
  for (const [key, p] of meet.picked) if (keys.has(key) && !(meet.curves.get(key) ?? []).some((m) => m.points)) picks.push(...p.flat());
  const all = [...dots, ...picks];
  if (!all.length) return;
  const pts = cloudPoints(), col = new Float32Array(all.length);
  for (let i = 0; i < all.length; i += 3) (i < dots.length ? MEET_CURVE : NO_SURFACE).toArray(col, i);
  pts.set(new Float32Array(all), col);
  for (const o of pts.objects) { o.visible = true; o.userData.clouds = false; o.material.depthTest = false; o.material.transparent = true; o.renderOrder = 12 + (o === pts.objects[1]); surfaceShow.add(o); }
}
// the panel: the groups chosen, and each two's curve with the points it is made along
function meetPanel(pairs) {
  const all = S.report.groups.length, n = meet.chosen.filter((id) => id < all).length, more = meet.chosen.length - n;
  Object.assign($('meetAll'), { checked: n === all && n > 0, indeterminate: meet.chosen.length > 0 && n < all });
  $('meetCount').textContent = `${n} of ${all}${more ? ` + ${more} overlapped` : ''}`;
  const sw = (id) => `<span class="sw" style="background:#${groupColorOf(id).getHexString(THREE.SRGBColorSpace)}"></span>`;
  const name = (id) => groupOf(id)?.name ?? `group ${id}`;
  $('meetChosen').innerHTML = meet.chosen.map((id) => `<div class="dash-row">${sw(id)}<span>${name(id)}${groupOf(id)?.surface ? '' : ' (no surface)'}</span><button data-drop="${id}" title="Leave it out">×</button></div>`).join('') || 'None yet: click groups on the part.';
  const said = (m) => (m.error ? `<span class="error">${m.error}</span>`
    : `${m.curve === 'circle' ? `circle, radius ${fmt(m.radius)}` : m.curve === 'line' ? `line, ${fmt(m.length)} long` : `B-spline, ${m.control} control points`} · ${m.points.length / 3} points`);
  $('meetPairs').innerHTML = pairs.map((p) => {
    const met = meet.curves.get(p.key) ?? [], on = meet.picking === p.key;
    const what = p.lines.length ? (met.length ? met.map(said).join('<br>') : '…') : 'no shared border: pick points';
    return `<div class="meet-pair"><div class="dash-row">${sw(p.a)}<span>${name(p.a)} × ${name(p.b)}</span>${sw(p.b)}</div>${what}
      <div class="dash-row"><button data-pick="${p.key}" aria-pressed="${on}" title="Click points on the part near where the two meet, in order along it: the curve is made along them instead of the border's. One is enough for a circle">${on ? 'Picking…' : 'Pick points'}</button>${p.picked ? `<span></span><span>${p.picked} picked</span><button data-undo="${p.key}" title="Take the last point back">Undo</button><button data-unpick="${p.key}" title="Back to the border's points">Reset</button>` : ''}</div></div>`;
  }).join('') || (meet.chosen.length > MEET_APART ? 'None of them side by side.' : 'Choose two surfaces or more.');
  // each patch chosen: its numbers
  const patches = meet.chosen.filter(isPatch);
  $('meetPatches').innerHTML = patches.length ? `<div class="dash-head"><b>Patches</b></div>${patches.map(patchBlock).join('')}` : '';
}
$('meet').addEventListener('click', (e) => {
  const d = e.target.closest('button')?.dataset;
  if (!d) return;
  if (e.target.closest('#meetClear')) { meet.chosen = []; meet.picking = null; }
  else if (d.drop !== undefined) { meet.chosen = meet.chosen.filter((id) => id !== +d.drop); }
  else if (d.pick) meet.picking = meet.picking === d.pick ? null : d.pick;
  else if (d.undo) meet.picked.get(d.undo)?.pop();
  else if (d.unpick) { meet.picked.delete(d.unpick); meet.picking = null; }
  meetChanged();
});
// every group chosen, or, with any chosen already, none
$('meetAll').addEventListener('change', () => { meet.chosen = meet.chosen.length ? [] : S.report.groups.map((g) => g.id); meetChanged(); });
$('meetSurfaces').addEventListener('change', () => { if (meet.on) showSurface(); });
for (const id of ['meetNet', 'meetKnots']) $(id).addEventListener('change', () => { if (meet.on) showSurface(); });
$('meetPoints').addEventListener('input', () => { if (meet.on) showSurface(); });
// the choice changed: points are picked only for a pair still chosen
function meetChanged() {
  if (meet.picking && !meet.picking.split(':').every((id) => meet.chosen.includes(+id))) meet.picking = null;
  setMode(S.mode);
}
// into the Surfaces state (the painting's view only): a selection empty starts with the group picked
function meetEnter() {
  if (!S.report || lab.view) return;
  barriers?.leave();
  if (!meet.chosen.length && S.picked !== null) meet.chosen = [S.picked];
  meet.on = true;
  $('surfaces').setAttribute('aria-pressed', 'true');
  setMode(S.mode);
}
// out of it: the surfaces and curves hidden, the selection kept
function meetLeave() {
  if (!meet.on) return;
  meet.on = false;
  meet.picking = null;
  $('surfaces').setAttribute('aria-pressed', 'false');
  if (!lab.view) setMode(S.mode); else showSurface();
}
$('surfaces').addEventListener('click', () => (meet.on ? meetLeave() : meetEnter()));
$('meetClose').addEventListener('click', meetLeave);


function legend() {
  const el = $('legend'), r = S.report;
  if (!r) { el.innerHTML = ''; return; }
  if (S.mode === 'mesh') { el.innerHTML = '<div class="small">The mesh plain, as read. Click a group to see it.</div>'; return; }
  const sw = (c) => `<span class="sw" style="background:${c}"></span>`;
  const ramp = (from, unit, what) => `<div class="small">${what}</div><div class="ramp" style="background:linear-gradient(90deg,${HEAT_STOPS.join(',')})"></div>
    <div class="ramp-labels">${HEAT_STOPS.map((_, i) => `<span>1e${from + i}${unit}</span>`).join('')}</div>
    <div class="key">${sw('#6b6b6b')}<span>No surface</span><span></span></div>`;
  if (S.mode === 'group') el.innerHTML = `<div class="small">${r.groups.length} groups, each in a colour of its own. Click one for its details.</div>`;
  else if (S.mode === 'type') {
    const n = { ...r.types, unpainted: r.unpainted };
    // a patch's key, and an extrusion's, only when the painting has one
    el.innerHTML = `<div class="key">${Object.keys(TYPE_RGB).filter((t) => !splined(t) || n[t]).map((t) => `${sw('#' + typeColor(t).getHexString(THREE.SRGBColorSpace))}<span>${t}</span><span>${n[t] ?? 0}</span>`).join('')}</div>`;
  } else if (S.mode === 'deviation') el.innerHTML = ramp(HEAT.deviation, '', `Each corner's distance from its group's surface, by ${S.report?.bodies?.length ? "its own body's" : "the part's"} diagonal`);
  else if (S.mode === 'face') el.innerHTML = ramp(HEAT.face, ' mm', "Distance from its group's surface at each facet's corners and edge midpoints (the facet split in four), in mm");
}

const fmt = (x) => (x === null || x === undefined || !Number.isFinite(+x) ? '–' : +x === 0 ? '0' : Math.abs(x) < 1e-3 || Math.abs(x) >= 1e5 ? (+x).toExponential(2) : (+x).toPrecision(4));
const pct = (x) => `${(100 * x).toFixed(1)}%`;

// the result in the side panel, then the rest under Details (collapsed): the tolerances used, the outline, the
// borders, the neighbours and the steps
function summarize() {
  // bodies: those painted apart (a solid of several bodies; none of a mesh painted whole)
  const r = S.report, i = S.info, d = r.deviation, bodies = r.bodies ?? [];
  const types = Object.entries(r.types).filter(([, n]) => n).map(([t, n]) => `${n} ${t}`).join(', ');
  $('summary').innerHTML = `<table>
    <tr><td>Triangles</td><td>${r.triangles}</td></tr>${bodies.length ? `
    <tr><td>Bodies</td><td>${bodies.length}, each painted on its own, at its own tolerance</td></tr>` : ''}
    <tr><td>Groups</td><td>${r.groups.length}${types ? ` (${types})` : ''}, ${r.unpainted} unpainted</td></tr>
    <tr><td>On surface</td><td>${pct(d.on)} of the area, doubtful ${pct(d.maybe)}, likely wrong ${pct(d.off)}, none ${pct(d.none)}</td></tr>
    <tr><td>Deviation</td><td>worst ${fmt(d.worstRel)}, RMS ${fmt(d.rmsRel)} ${bodies.length ? "of each body's own diagonal" : `of the diagonal (${fmt(r.diagonal)} mm)`}</td></tr>
    <tr><td>Time</td><td>${S.secs.toFixed(1)} s</td></tr>${i.edited ? `
    <tr><td>Edited</td><td>by hand: ${i.edited.regions} region${i.edited.regions === 1 ? '' : 's'} changed, ${i.edited.unpainted} facet${i.edited.unpainted === 1 ? '' : 's'} unpainted${i.edited.from === 'input' ? ', painted from nothing' : ''}</td></tr>` : ''}</table>`;
  // of bodies painted apart, each body's own point tolerance: the least and the largest of them
  const tols = bodies.map((b) => b.tolerance), least = Math.min(...tols), most = Math.max(...tols);
  const point = bodies.length ? `each body's own, ${least === most ? fmt(most) : `${fmt(least)} to ${fmt(most)}`} mm${i.tolGiven ? ' (as given, or the most a body can take)' : ' (auto)'}`
    : `${fmt(i.tol)} mm (${fmt(i.tolRel)} of the diagonal${i.tolGiven ? ', as given' : ', auto'})`;
  $('used').innerHTML = `Tolerances used: point ${point},
    face ${i.faceTol ? fmt(i.faceTol) + ' mm' : `each chord's sag${i.faceFloor ? ', at least ' + fmt(i.faceFloor) + ' mm' : ''}`}`;
  $('detailRows').innerHTML = `<table>
    <tr><td>Outline</td><td>${fmt(r.outline.turns)} turns, perimeter ${fmt(r.outline.perimeter)}</td></tr>${bordersRows(r.borders)}
    <tr id="solidRow" hidden><td>Solid</td><td></td></tr></table>${stepsList(i.steps ?? [])}`;
  solidRow();
  bodiesPanel();
  $('details').hidden = false;
  // a warning on the borders shown on the collapsed Details too
  $('details').querySelector('summary').innerHTML = `Details${r.borders?.faults?.length ? ' <span class="warn-sign">⚠</span>' : ''}`;
}
// the borders against the surfaces (the report's `borders`, brep::conflicts): the vertices where two groups meet by
// how they lie, the corners whose surfaces do not meet, and the neighbouring pairs one surface holds whole
function bordersRows(b) {
  if (!b) return '';
  const off = b.misplaced ? `${b.misplaced} off the intersection (by up to ${fmt(b.misplacedByRel)} of the diagonal)` : '0 off the intersection';
  return `
    <tr><td>Borders</td><td>${b.faults?.length ? '<span class="warn-sign">⚠</span> ' : ''}${b.on} of ${b.vertices} vertices on both surfaces, ${b.tangent} tangent, ${off},
      ${b.unclosed} where the surfaces do not meet; corners: ${b.cornersUnclosed} of ${b.corners} not closing</td></tr>
    <tr><td>Neighbours</td><td>of ${b.pairs} pairs, one's surface holds the other's corners within the reach in ${b.heldReach}
      (${b.heldReachSameKind} of one kind), within the tolerance in ${b.heldTolerance}, facing too in ${b.heldFacing}</td></tr>`;
}
// the flow's steps as the core told them (pipeline.rs), each with its time by the page's clock, nested by number
function stepsList(steps) {
  if (!steps.length) return '';
  const esc = (t) => String(t).replace(/[&<>]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;' })[c]);
  const rows = steps.map((s) => {
    const depth = s.n.split('.').length - 1;
    const took = s.s == null ? '' : `${s.s.toFixed(2)} s`;
    return `<tr><td style="padding-left:${depth * 10}px;white-space:nowrap">${esc(s.n)} ${esc(s.name)}</td><td class="num">${took}</td></tr>
      <tr><td colspan="2" class="said" style="padding-left:${depth * 10 + 10}px">${esc(s.said)}</td></tr>`;
  });
  return `<details class="steps"><summary>Steps (${steps.length}), as the core ran them</summary><table>${rows.join('')}</table></details>`;
}

// ── the bodies ──────────────────────────────────────────────────────────────
// A solid of several bodies is painted body by body (report.bodies; none of a mesh painted whole), each at its own
// tolerances. The side panel lists them: all shown alike, or one chosen (S.body: its number in report.bodies; null:
// all). The body chosen is framed, the others dimmed, or hidden (S.hideOthers), clicks pick its groups alone, its own
// numbers are shown, and it can be painted anew alone, at a point tolerance of its own, the others kept as they are
// (the worker's `kind: 'body'`). The STEP is always of all the bodies.
// a painted mesh's body (a group's: report.groups, by its id; null: of no body, or the mesh painted whole)
const bodyOfMesh = (m) => (m.userData.group === null ? null : S.report?.groups[m.userData.group]?.body ?? null);
// the meshes a click may pick in: the body chosen alone, else all
const pickable = () => (S.body === null ? S.meshes : S.meshes.filter((m) => bodyOfMesh(m) === S.body));
function bodiesPanel() {
  const el = $('bodies'), bodies = S.report?.bodies ?? [];
  el.hidden = !bodies.length;
  if (!bodies.length) { el.innerHTML = ''; return; }
  const b = S.body === null ? null : bodies[S.body];
  const opts = [`<option value="">All ${bodies.length} bodies</option>`,
    ...bodies.map((v) => `<option value="${v.id}"${v.id === S.body ? ' selected' : ''}>${escHtml(v.name)} · ${v.triangles} triangles</option>`)].join('');
  let own = '';
  if (b) {
    const types = Object.entries(b.types).filter(([, n]) => n).map(([t, n]) => `${n} ${t}`).join(', '), d = b.deviation;
    // its deviations are fractions of its own diagonal: said as lengths
    const mm = (rel) => (rel == null ? '–' : `${fmt(rel * b.diagonal)} mm`);
    own = `<table>
      <tr><td>Triangles</td><td>${b.triangles}</td></tr>
      <tr><td>Size</td><td>${fmt(b.diagonal)} mm (its box's diagonal)</td></tr>
      <tr><td>Groups</td><td>${b.groups.count}${types ? ` (${types})` : ''}</td></tr>
      <tr><td>On surface</td><td>${pct(d.on)} of its area, doubtful ${pct(d.maybe)}, likely wrong ${pct(d.off)}, none ${pct(d.none)}</td></tr>
      <tr><td>Deviation</td><td>worst ${mm(d.worstRel)}, RMS ${mm(d.rmsRel)}</td></tr>
      <tr><td>Tolerance</td><td>point ${fmt(b.tolerance)} mm (${fmt(b.onBar)} of its diagonal)</td></tr></table>
      <div class="body-paint"><label title="How far a vertex of this body may lie from its surface (mm). Empty: read from the body's own bends. The other bodies keep theirs"><span>Point</span> <input type="number" id="bodyTol" min="0" step="any" placeholder="auto: ${+Number(b.tolerance).toPrecision(3)}"></label>
      <button id="bodyPaint" title="Paint this body alone again, at this point tolerance (the face tolerance and the pipeline as in the Paint panel); the other bodies stay as they are">Paint this body</button></div>`;
  }
  el.innerHTML = `<div class="body-row"><b>Bodies</b><select id="body" title="A solid of several bodies is painted body by body, each at its own tolerance. Choose one to see it alone and to paint it again; the STEP is always of all of them">${opts}</select></div>
    <label class="body-hide" title="Hide the bodies not chosen (off: they are shown dimmed)"><input type="checkbox" id="bodyHide"${S.hideOthers ? ' checked' : ''}${b ? '' : ' disabled'}> Hide the other bodies</label>${own}`;
  bodyButton();
}
// the body's Paint button: not while anything runs or is edited, nor without the painting kept
function bodyButton() {
  const b = $('bodyPaint');
  if (!b) return;
  const why = S.running ? 'not while a painting runs' : edit?.on ? 'not while editing' : !S.solid ? 'paint again first (the painting shown is no longer kept)'
    : S.solid.building ? 'not while the solid is built' : null;
  b.disabled = why !== null;
  if (why) b.title = `Paint this body: ${why}`;
}
$('bodies').addEventListener('change', (e) => {
  if (e.target.id === 'body') {
    S.body = e.target.value === '' ? null : +e.target.value;
    // a group of another body is no longer picked
    if (S.body !== null && S.picked !== null && S.report.groups[S.picked]?.body !== S.body) { S.picked = null; S.pickRay = null; showPicked(); }
    bodiesPanel();
    setMode(S.mode);
    frameAgain();
  } else if (e.target.id === 'bodyHide') {
    S.hideOthers = e.target.checked;
    setMode(S.mode);
  }
});
$('bodies').addEventListener('click', (e) => { if (e.target.id === 'bodyPaint') paintBody(); });
$('bodies').addEventListener('keydown', (e) => { if (e.key === 'Enter' && e.target.id === 'bodyTol') { e.preventDefault(); paintBody(); } });
// the body chosen painted anew, alone, on the instance that keeps the painting: the others kept as they are. Refused
// (a tolerance it cannot take), the painting stays as it was
async function paintBody() {
  const k = S.solid, body = S.body, b = S.report?.bodies?.[body];
  if (!b || !k || S.running || k.building || edit?.on || lab.view) return;
  // a painting edited by hand: this body's edits are given up only when the user says so (the other bodies keep theirs)
  const edited = S.edited;
  if (edited && !confirm(`The painting shown was edited by hand. Paint ${b.name} again and lose the edits on it?`)) return;
  const pairs = seamPairs(), tol = fieldNum('bodyTol'), face = fieldNum('face'), flow = flowAsked();
  const what = `${b.name} of ${S.file.name}`;
  S.running = true;
  paintButton(); bodyButton();
  status(`Painting ${what}…`, 'busy');
  liveStart(what);
  const out = await keptRun(k, { kind: 'body', body, tol, face, flow, seams: pairs }, told);
  // let go meanwhile (cancelled, another file): nothing to show
  if (S.solid !== k) return;
  S.running = false;
  if (out.error) {
    liveEnd(false);
    // refused, the painting is as it was; else it is gone with the instance
    if (out.kept) status(`${b.name} not painted: ${out.error}. The painting is as it was.`, 'error');
    else { solidDrop(); status(`${b.name} not painted: ${out.error}. The painting is no longer kept: paint again.`, 'error'); }
    paintButton(); bodyButton();
    return;
  }
  // the painting kept is the new one, in the same instance: its solid built before is stale
  solidAgain(k);
  // (the other bodies were painted with the seams as they were then)
  await finish(out, { tol: S.shown?.tol ?? 0, face, flow, seams: pairs.length / 2, seamKey: S.shown?.seamKey });
  // the other bodies may still be as edited: Paint goes on asking before they are lost
  S.edited = edited;
  stepsShow();
  const now = S.report.bodies?.[body];
  status(`${b.name} painted in ${out.secs.toFixed(1)} s${now ? `, at point ${fmt(now.tolerance)} mm${tol ? '' : ' (auto)'}: ${now.groups.count} groups` : ''}; the other bodies as they were.`);
}

// ── picking a group ─────────────────────────────────────────────────────────
const ray = new THREE.Raycaster(), ptr = new THREE.Vector2();
let down = null;
renderer.domElement.addEventListener('pointerdown', (e) => { down = [e.clientX, e.clientY]; });
renderer.domElement.addEventListener('pointerup', (e) => {
  if (!down || Math.hypot(e.clientX - down[0], e.clientY - down[1]) > 4) return;
  // the Edit state takes its own clicks (edit.js), the Barriers state too (barriers.js): no group picked
  if (edit?.on || barriers?.on) return;
  if (manual.on && lab.view === 'manual') { manualClick(e); return; }
  if (lab.view === 'borders') { bordersClick(e); return; }
  if (lab.view === 'waves') { wavesClick(e); return; }
  if (lab.view === 'regions') { regionsClick(e); return; }
  // any other experiment's view (planes, likeness, the debugger): the painting behind it is not picked in
  if (lab.view || manual.on) return;
  if (!S.report) return;
  // the B-rep state: a marker clicked is said in its dashboard; elsewhere, the click as ever
  if (brep.click(e)) return;
  const r = renderer.domElement.getBoundingClientRect();
  ptr.set(((e.clientX - r.left) / r.width) * 2 - 1, -((e.clientY - r.top) / r.height) * 2 + 1);
  ray.setFromCamera(ptr, camera);
  const hit = ray.intersectObjects(pickable(), false)[0];
  const here = regionsAt(hit);
  if (meet.on) {
    // the Surfaces state: a point for the pair picking them, else the group in or out of those chosen (beside the
    // part: nothing)
    if (!hit) return;
    if (meet.picking) meet.picked.set(meet.picking, [...(meet.picked.get(meet.picking) ?? []), hit.point.toArray()]);
    else if (here.length) {
      // the one chosen here out, the next here in (none after the last)
      const at = here.findLastIndex((id) => meet.chosen.includes(id)), next = here[at + 1];
      meet.chosen = [...meet.chosen.filter((id) => id !== here[at]), ...(next === undefined ? [] : [next])];
    }
    meetChanged();
    return;
  }
  // the next region here after the one picked: the first when it is not here, none after the last
  const at = here.indexOf(S.picked) + 1;
  S.picked = here[at] ?? null;
  // the ray remembered, to pick the same place again after a repaint
  S.pickRay = S.picked === null ? null : { origin: ray.ray.origin.clone(), direction: ray.ray.direction.clone(), at };
  setMode(S.mode);
  showPicked(here);
});
// ── the regions that overlap, picked one after the other ────────────────────
// the regions sharing facets with another (info.sharing, their facets in `sharing`), the largest first, numbered on from the
// groups
function sharingOf({ report, info, sharing }) {
  const all = new Uint32Array(sharing ?? 0);
  let at = 0;
  return (info.sharing ?? []).map((v, i) => ({ ...v, id: report.groups.length + i, name: `Overlapped ${v.type} ${i + 1}`, facets: all.subarray(at, (at += v.triangles)) }));
}
// what a click at `hit` (on the painting, under `ray`) may pick, in turn: the group painted there, then the other regions
// holding its facet, the largest first (the largest of all is the one painted)
function regionsAt(hit) {
  const g = hit?.object.userData.group ?? null;
  if (g === null) return [];
  if (!S.sharing.length) return [g];
  // the facet by its number in the file, as the regions name them: hit on the mesh as read
  S.whole ??= new THREE.Mesh(facetsGeometry(), new THREE.MeshBasicMaterial({ side: THREE.DoubleSide }));
  if (S.whole.geometry.getAttribute('position').count !== 3 * S.info.triangles) return [g];
  const f = ray.intersectObject(S.whole, false)[0]?.faceIndex;
  return [g, ...S.sharing.filter((v) => holds(v.facets, f)).slice(1).map((v) => v.id)];
}
// whether `facets`, ascending, have `f`
function holds(facets, f) {
  let lo = 0, hi = facets.length;
  while (lo < hi) { const m = (lo + hi) >> 1; if (facets[m] < f) lo = m + 1; else hi = m; }
  return facets[lo] === f;
}
// the overlapped regions picked (in the Surfaces state: chosen), each whole in its colour over the painting
let sharingShown = [];
function showSharing() {
  for (const m of sharingShown) { root.remove(m); m.geometry.dispose(); m.material.dispose(); }
  sharingShown = [];
  if (!S.report || !S.sharing.length) return;
  const ids = meet.on ? meet.chosen : [S.picked];
  for (const v of S.sharing) {
    if (!ids.includes(v.id)) continue;
    S.whole ??= new THREE.Mesh(facetsGeometry(), new THREE.MeshBasicMaterial({ side: THREE.DoubleSide }));
    const from = S.whole.geometry.getAttribute('position'), pos = new Float32Array(9 * v.triangles);
    v.facets.forEach((f, i) => { for (let k = 0; k < 3; k++) { pos[9 * i + 3 * k] = from.getX(3 * f + k); pos[9 * i + 3 * k + 1] = from.getY(3 * f + k); pos[9 * i + 3 * k + 2] = from.getZ(3 * f + k); } });
    const geo = new THREE.BufferGeometry();
    geo.setAttribute('position', new THREE.BufferAttribute(pos, 3));
    geo.computeVertexNormals();
    // before the painting (its facets set back by 1), behind the lines drawn over it
    const mat = new THREE.MeshStandardMaterial({ color: groupColorOf(v.id), emissive: 0x333333, flatShading: true, side: THREE.DoubleSide, roughness: 0.7, polygonOffset: true, polygonOffsetFactor: 0.5, polygonOffsetUnits: 0.5 });
    const m = Object.assign(new THREE.Mesh(geo, mat), { raycast: () => {} });
    sharingShown.push(m); root.add(m);
  }
}
// a patch's numbers as the report gives them (its `surface`: type, degree, control, knots; an extrusion's direction), in a line
function patchLine(p) {
  const distinct = (k) => new Set(k ?? []).size;
  if (p.type === 'extrusion') return `linear extrusion along (${p.direction?.map(fmt).join(', ')}): a profile of degree ${p.degree?.[0]}, ${p.control?.[0]} control points, ${distinct(p.knots?.[0])} distinct knots (Surfaces shows it whole)`;
  return `B-spline patch: degree ${p.degree?.join(' × ')}, a net of ${p.control?.join(' × ')} control points, ${distinct(p.knots?.[0])} × ${distinct(p.knots?.[1])} distinct knots (Surfaces shows it whole)`;
}
// the group or region picked; `here`: the regions at the point clicked, in the order clicks pick them
function showPicked(here = []) {
  const el = $('picked');
  const g = S.picked === null ? null : groupOf(S.picked), at = here.indexOf(S.picked);
  if (!g) { el.innerHTML = ''; return; }
  const surf = splined(g.type) && g.surface ? patchLine(g.surface) : g.surface ? Object.entries(g.surface).filter(([k]) => k !== 'type').map(([k, v]) => `${k} ${Array.isArray(v) ? `(${v.map(fmt).join(', ')})` : fmt(v)}`).join('<br>') : 'none';
  const d = g.deviation ?? {};
  el.innerHTML = `<b>${g.name}</b> · ${g.type ?? 'no surface'} · ${g.triangles} triangles, area ${fmt(g.area)}<br>
    ${surf}<br>${g.deviation ? `deviation: ${VERDICTS[d.verdict] ?? '–'}, worst ${fmt(d.max)}, RMS ${fmt(d.rms)}${d.tol ? `, its tolerance ${fmt(d.tol)}` : ''}` : `its tolerance ${fmt(g.tol)}`}${
    here.length > 1 && at >= 0 ? `<br>${at + 1} of ${here.length} overlapping here; click again ${at + 1 < here.length ? 'for the next' : 'to clear'}` : ''}`;
}

// what was built: beside the title whose build it is (a release's tag, master's or a local one's commit, `+changes`
// when its tree had any; gone where GitHub Pages' release picker stands), and all of it in the title's tooltip
let buildInfo = null;
async function showBuild() {
  let b = ONE?.build;
  if (!b) {
    try { const r = await fetch(new URL('pkg/build.json', import.meta.url), FRESH); if (r.ok) b = await r.json(); } catch { /* none */ }
  }
  if (!b) return;
  buildInfo = b;
  const short = (b.commit ?? '').slice(0, 7), day = (b.date ?? '').slice(0, 10);
  // the bar's GitHub link: the repository the page was built from
  if (b.repo) $('github').href = `https://github.com/${b.repo}`;
  const kind = $('buildKind');
  if (kind) {
    kind.textContent = b.kind === 'release' ? b.tag : `${b.kind ?? 'local'} · ${short || '?'}`;
    if (b.dirty) kind.append(Object.assign(document.createElement('span'), { className: 'dirty', textContent: '+changes' }));
  }
  const head = b.tag ? b.tag : b.version ? `${b.version} (unreleased)` : '';
  $('build').title = `Untessellator ${[b.kind === 'release' ? '' : b.kind, head, short + (b.dirty ? '+changes' : ''), day].filter(Boolean).join(' · ')}
version ${b.version || '?'}${b.tag ? `, release ${b.tag}` : ', no release tag'}\ncommit ${b.commit || '?'}${b.dirty ? ' (with uncommitted changes)' : ''}, ${b.date || '?'}\nbuilt ${b.built || '?'}`;
}
const buildShown = showBuild();

// ── experimental features (the bar under the top bar) ──────────────────────
// shown with the flask button, remembered; each experiment shows its result in a view of its own (the painting
// hidden, not lost) and its side panel, named on the bar over the preview; its button again, or ← Back, goes back.
// `button`: the experiment's button shown pressed
const lab = { view: null, worker: null, button: null };
const labRoot = new THREE.Group();
scene.add(labRoot);
function labShown(on) {
  $('lab').hidden = !on;
  $('labToggle').setAttribute('aria-pressed', String(on));
  try { localStorage.setItem('untessellator-lab', on ? '1' : ''); } catch { /* not remembered */ }
}
try { labShown(!!localStorage.getItem('untessellator-lab')); } catch { labShown(false); }
$('labToggle').addEventListener('click', () => { labShown($('lab').hidden); paintButton(); });
// the experiments report in the status strip too, their messages named by them
const labStatus = (text, kind = '') => status(text, kind);
const LAB_BUTTONS = ['labPlanes', 'labLikeness', 'labLikeBorders', 'labBorders', 'labWaves', 'labRegions', 'labManual'];
// the experiment's button pressed (none: null)
function labPressed(id) {
  lab.button = id;
  for (const b of LAB_BUTTONS) $(b).setAttribute('aria-pressed', String(b === id));
}
function labStop() { lab.worker?.terminate(); lab.worker = null; }
function labClear() {
  labStop();
  lab.cleanup?.();
  labRoot.traverse((o) => { if (o.userData.wide) wideLines.delete(o.userData.wide); o.geometry?.dispose(); if (o.material) [].concat(o.material).forEach((m) => m.dispose()); });
  labRoot.clear();
  root.visible = true;
  lab.view = null;
  labPressed(null);
  $('side').classList.remove('lab-on');
  $('labPanel').hidden = true;
  $('clouds').disabled = !(S.clouds && S.clouds.byteLength >= 20);
  // the colourings the debugger or Manual allowed go with them when nothing is painted
  setMode(S.mode);
}
$('back').addEventListener('click', labClear);
// a new file: no experiment's view left from the last
function labOpened() {
  if (lab.view) labClear();
  labStop();
  $('labPlanes').disabled = false;
  $('labLikeness').disabled = false;
  $('labLikeBorders').disabled = false;
  $('labManual').disabled = false;
  $('labBorders').disabled = false;
  $('labWaves').disabled = false;
  wav.file = null;
  wav.picked = -1;
  $('labRegions').disabled = false;
  brd.file = null;
  brd.picked = -1;
  rgn.file = null;
  rgn.picked = -1;
}
// debug mode: the debugger's module is not in the one-file page
$('labDebug').disabled = !!ONE;
// runs `kind` in a worker (the page's own thread when none can start) with `args`: its answer
async function labRun(kind, args) {
  // the debugger's recording is a painting: the seams drawn are its barriers too
  if (kind === 'steps') args = { ...args, seams: seamPairs() };
  const module = await wasmModule();
  const here = async () => {
    if (!self.untessellatorLab) { if (!ONE) throw new Error('no worker could start'); (0, eval)(ONE.worker); }
    return self.untessellatorLab(kind, module, S.bytes.slice(), args);
  };
  let worker;
  try { worker = newWorker(); } catch { return here(); }
  lab.worker = worker;
  return new Promise((done, fail) => {
    worker.onmessage = (e) => { if (lab.worker === worker) labStop(); done(e.data); };
    worker.onerror = (e) => { e.preventDefault?.(); labStop(); here().then(done, fail); };
    worker.postMessage({ kind, bytes: S.bytes.slice(), module, ...args });
  });
}

// Generate: a shape made from numbers (shapes.js), opened as a file is; it needs no file open, and leaves the experiment
// running: its worker, kept while its dialog is open, is apart from labRun's
let shapesWorker = null;
generateState({ $, opening, status, escHtml, view: { THREE, OrbitControls, STLLoader, color: PREVIEW }, stop: () => { shapesWorker?.stop(); }, run: async (kind, args) => {
  const module = await wasmModule(), bytes = new Uint8Array(0);
  const here = async () => {
    if (!self.untessellatorLab) { if (!ONE) throw new Error('no worker could start'); (0, eval)(ONE.worker); }
    return self.untessellatorLab(kind, module, bytes, args);
  };
  if (!shapesWorker) try { shapesWorker = { worker: newWorker() }; } catch { return here(); }
  const mine = shapesWorker, { worker } = mine;
  return new Promise((done, fail) => {
    // stopped (the dialog closed): what was asked is answered, so that nothing waits for it
    mine.stop = () => { worker.terminate(); if (shapesWorker === mine) shapesWorker = null; done({ error: 'stopped' }); };
    worker.onmessage = (e) => done(e.data);
    worker.onerror = (e) => { e.preventDefault?.(); mine.stop = null; worker.terminate(); shapesWorker = null; here().then(done, fail); };
    worker.postMessage({ kind, bytes, module, ...args });
  });
} });
// Planes (PD): the plane detection alone, each plane found its own colour, the facets on none grey
$('labPlanes').addEventListener('click', async () => {
  if (!S.bytes) return;
  if (lab.button === 'labPlanes') { labClear(); return; }
  const v = parseFloat($('tol').value), tol = Number.isFinite(v) && v > 0 ? v : 0;
  $('labPlanes').disabled = true;
  labStatus(`Detecting planes (PD) on ${S.file.name}…`, 'busy');
  let out;
  try { out = await labRun('planes', { tol }); } catch (err) { out = { error: err.message ?? String(err) }; }
  $('labPlanes').disabled = false;
  if (out.error) { labStatus(`Planes (PD) failed: ${out.error}`, 'error'); return; }
  showPlanes(new Uint32Array(out.owner), out.info, out.secs);
});
// Debug mode's Paint: the painting decision by decision (debugger.js; served pages only: the debug module is not in the
// one-file page)
async function debug() {
  $('paint').disabled = true;
  try {
    const { start } = await import('./debugger.js');
    // the colouring chosen on the bar, at the decision selected
    const views = { typeColor, heatAt, HEAT, HEAT_STOPS, NO_SURFACE };
    await start({ THREE, $, S, flowAsked, labRun, labMesh, labPanel, labStatus, labRoot, renderer, camera, controls, planeColor, PREVIEW, lab, views, view: S.mode, opened: barState, cloudPoints, wideSegments, stage: $('viewport') });
    lab.view = 'debug';
  } catch (err) { labStatus(`Debugger failed: ${err.message ?? err}`, 'error'); }
  barState();
  paintButton();
}
// a colour for plane `i`: hues apart by the golden angle
const planeColor = (i) => new THREE.Color().setHSL((i * 0.618033988749895) % 1, 0.62, 0.55, THREE.SRGBColorSpace);
// an experiment's view of the mesh: each facet coloured by its plane (`owner`; none: all grey), the mesh's edges as the
// Edges toggle says; in place of the last experiment's view, the painting hidden. False (and said) when the preview's
// facets are not the detection's
function labMesh(owner, what) {
  const geo = facetsGeometry();
  const n = geo.getAttribute('position').count / 3;
  if (owner && n !== owner.length) { labStatus(`${what}: the preview has ${n} facets, the detection ${owner.length}: not shown.`, 'error'); return false; }
  const colors = new Float32Array(n * 9), c = new THREE.Color();
  for (let f = 0; f < n; f++) {
    c.copy(!owner || owner[f] === 0xffffffff ? PREVIEW : planeColor(owner[f]));
    for (let k = 0; k < 3; k++) colors.set([c.r, c.g, c.b], f * 9 + k * 3);
  }
  geo.setAttribute('color', new THREE.BufferAttribute(colors, 3));
  // the Surfaces state is the painting's: left (its selection kept); the Barriers state too (its lines kept)
  meetLeave();
  barriers?.leave();
  if (lab.view) labClear();
  const mesh = new THREE.Mesh(geo, new THREE.MeshStandardMaterial({ vertexColors: true, flatShading: true, side: THREE.DoubleSide, roughness: 0.7 }));
  mesh.material.polygonOffset = true; mesh.material.polygonOffsetFactor = 2; mesh.material.polygonOffsetUnits = 4;
  labRoot.add(mesh);
  const lines = new THREE.LineSegments(new THREE.WireframeGeometry(geo), new THREE.LineBasicMaterial({ color: 0x000000, transparent: true, opacity: 0.35 }));
  lines.raycast = () => {}; lines.userData.edges = true;
  labRoot.add(edgeLook(lines));
  if (!root.children.length) frame(labRoot);
  root.visible = false;
  return true;
}
function labPanel(title, html) {
  $('labPanel').innerHTML = html + '<div class="small" style="margin-top:8px">Experimental. ← Back, on the bar over the preview, returns to the painting.</div>';
  $('labPanel').hidden = false;
  $('side').classList.add('lab-on');
  $('side-title').textContent = title;
  // the view's name on the bar, the way back beside it
  $('viewName').textContent = title;
  barState();
  sidePanel(true);
}
const swatch = (col) => `<span class="sw" style="background:${typeof col === 'string' ? col : '#' + col.getHexString(THREE.SRGBColorSpace)}"></span>`;
function showPlanes(owner, info, secs) {
  if (!labMesh(owner, 'Planes (PD)')) return;
  lab.view = 'planes';
  labPressed('labPlanes');
  // the side panel: what was found, the largest planes first
  const pct = (a, b) => `${(100 * a / Math.max(1, b)).toFixed(1)}%`;
  const num = (x) => (x == null ? '–' : Number(x).toPrecision(3));
  const top = info.list.slice(0, 15).map((p, i) => `${swatch(planeColor(i))}<span>plane ${i + 1} <span class="small">(${p.normal.map((x) => x.toFixed(2)).join(', ')})</span></span><span>${p.facets}</span>`).join('');
  labPanel('Planes (PD)', `<div class="small">${info.planes} planes holding ${info.held} of ${info.free} facets (${pct(info.held, info.free)}); the rest grey.
    Point tolerance ${num(info.tol)} mm (${num(info.tolRel)} of the diagonal, ${info.tolGiven ? 'as given' : info.fromBends ? "the bends'" : 'the default'}).
    Detection ${info.seconds == null ? '' : info.seconds.toFixed(2) + ' s'}${info.tolSeconds ? `, the tolerance ${info.tolSeconds.toFixed(2)} s` : ''}; ${secs.toFixed(2)} s in all.</div>
    <div class="key">${top}</div>${info.list.length > 15 ? `<div class="small">and ${info.list.length - 15} more</div>` : ''}`);
  labStatus(`Planes (PD): ${info.planes} planes, ${pct(info.held, info.free)} of the facets, in ${secs.toFixed(2)} s.`);
}
// Likeness: how alike each two facets side by side are (similarity::score, as the walks read it), and the groups they make, as
// the NG flow seeds its walks by (painting::likeness); no painting
$('labLikeness').addEventListener('click', () => readLikeness('labLikeness', showLikeness));
$('labLikeBorders').addEventListener('click', () => readLikeness('labLikeBorders', showLikeBorders));
async function readLikeness(button, show) {
  if (!S.bytes) return;
  if (lab.button === button) { labClear(); return; }
  $(button).disabled = true;
  labStatus(`Reading the facets' likeness on ${S.file.name}…`, 'busy');
  let out;
  try { out = await labRun('likeness', {}); } catch (err) { out = { error: err.message ?? String(err) }; }
  $(button).disabled = false;
  if (out.error) { labStatus(`Likeness failed: ${out.error}`, 'error'); return; }
  show(out);
  if (lab.view === 'likeness') labPressed(button);
}
// each facet split in three from its centre, each third the colour of its likeness to the facet across that side: two facets
// side by side show one colour round the edge they share
function showLikeness({ likeness, info, secs }) {
  const sides = new Float32Array(likeness);
  if (!labMesh(null, 'Likeness')) return;
  lab.view = 'likeness';
  const mesh = labRoot.children[0], from = mesh.geometry.getAttribute('position').array, n = from.length / 9;
  if (n !== info.facets) { labClear(); labStatus(`Likeness: the preview has ${n} facets, the reading ${info.facets}: not shown.`, 'error'); return; }
  const pos = new Float32Array(27 * n), col = new Float32Array(27 * n), c = new THREE.Color();
  for (let f = 0; f < n; f++) {
    const mid = [0, 1, 2].map((i) => (from[9 * f + i] + from[9 * f + 3 + i] + from[9 * f + 6 + i]) / 3);
    for (let k = 0; k < 3; k++) {
      const at = 27 * f + 9 * k, a = 9 * f + 3 * k, b = 9 * f + 3 * ((k + 1) % 3), s = sides[3 * f + k];
      pos.set([from[a], from[a + 1], from[a + 2], from[b], from[b + 1], from[b + 2], ...mid], at);
      if (Number.isNaN(s)) c.copy(PREVIEW); else heatAt((1 - s) * (HEAT_STOPS.length - 1), 0, c);
      for (let v = 0; v < 3; v++) col.set([c.r, c.g, c.b], at + 3 * v);
    }
  }
  const geo = new THREE.BufferGeometry();
  geo.setAttribute('position', new THREE.BufferAttribute(pos, 3));
  geo.setAttribute('color', new THREE.BufferAttribute(col, 3));
  geo.computeVertexNormals();
  mesh.geometry.dispose();
  mesh.geometry = geo;
  const stops = [...HEAT_STOPS].reverse();
  labPanel('Likeness', `<div class="small">How alike each two facets side by side are, by their sides and areas, shown round the edge they share:
    ${info.pairs} pairs of ${info.facets} facets. How far they bend apart is not in it.</div>
    <div class="ramp" style="background:linear-gradient(90deg,${stops.join(',')})"></div>
    <div class="ramp-labels">${stops.map((_, i) => `<span>${(i / (stops.length - 1)).toFixed(1)}</span>`).join('')}</div>
    <div class="small">0 unlike, 1 the same</div>`);
  labStatus(`Likeness: ${info.pairs} pairs of facets, in ${secs.toFixed(2)} s.`);
}
// the groups of facets alike, as the NG flow's first stage makes them, the best first: each filled by its value, and its closed
// perimeters each by the value its own roughness gives
// from good to bad
const ROUGH_STOPS = ['#2ca02c', '#f2d43a', '#d62728'], ROUGH_RGB = ROUGH_STOPS.map((h) => new THREE.Color(h));
// `share`: 0 good to 1 bad
function roughColor(share, out) {
  const x = Math.min(1, share) * (ROUGH_RGB.length - 1), i = Math.min(ROUGH_RGB.length - 2, Math.floor(x));
  return out.copy(ROUGH_RGB[i]).lerp(ROUGH_RGB[i + 1], x - i);
}
function showLikeBorders({ info, secs, ...out }) {
  const owner = new Uint32Array(out.owner), outlines = new Uint32Array(out.outlines), { groups, perimeters } = info;
  if (!labMesh(owner, 'Likeness borders')) return;
  lab.view = 'likeness';
  const geo = labRoot.children[0].geometry, col = geo.getAttribute('color'), from = geo.getAttribute('position').array, c = new THREE.Color();
  // green the part's highest, red 0; by the logarithm, as the values run over several powers of ten
  const most = groups[0]?.[3] || 1;
  const colorOf = (x, out) => roughColor(1 - Math.min(1, Math.log1p(x) / Math.log1p(most)), out);
  for (let v = 0; v < col.count; v++) { colorOf(groups[owner[Math.floor(v / 3)]][3], c); col.setXYZ(v, c.r, c.g, c.b); }
  const pos = new Float32Array(6 * outlines.length), cols = new Float32Array(6 * outlines.length);
  let at = 0;
  for (const [, n, value] of perimeters) {
    colorOf(value, c);
    for (const end = at + n; at < end; at++) {
      const i = outlines[at], a = 3 * i, b = 9 * Math.floor(i / 3) + 3 * ((i + 1) % 3);
      pos.set([from[a], from[a + 1], from[a + 2], from[b], from[b + 1], from[b + 2]], 6 * at);
      cols.set([c.r, c.g, c.b, c.r, c.g, c.b], 6 * at);
    }
  }
  if (pos.length) {
    const lines = wideSegments(pos, cols, 5, 2);
    // only the half on the group's own side (a facet's lies left of its sides): along an edge between two groups, both show
    const flip = 'if ( position.x < 0.0 ) offset *= - 1.0;';
    lines.material.onBeforeCompile = (sh) => { sh.vertexShader = sh.vertexShader.replace(flip, `${flip} else offset = vec2( 0.0 );`); };
    // no depth written, or the bands would hide parts of the line drawn over them
    lines.material.depthWrite = false;
    // a thin dark line between the groups: two beside each other may be one colour
    labRoot.add(lines, wideSegments(pos, new THREE.Color(0x111111), 1.2, 3));
  }
  const alone = groups.filter(([n]) => n === 1).length;
  const num = (x) => Number(x.toPrecision(3)).toLocaleString('en-US', { maximumSignificantDigits: 3 });
  const row = ([n, alike, rough, value]) => `${swatch(colorOf(value, new THREE.Color()))}<span>${alike.toFixed(2)} × ${n} / ${num(Math.max(info.roughLeast, rough))}°</span><span>${num(value)}</span>`;
  labPanel('Likeness borders', `<div class="small">Facets side by side joined where more than ${info.least} alike; how far they bend apart is not in it.
    ${groups.length} groups, ${alone} of them one facet.<br>
    Each is filled by the average likeness of its facets side by side × their number / its roughness (at least ${info.roughLeast}°); the roughness is its longest perimeter's, a hole's own shows along its edge. ${perimeters.length} closed perimeters.
    Roughness: how far one turns beyond the one full turn any closed line makes, degrees a corner. 0: a circle, a rectangle; a zigzag, high.</div>
    <div class="ramp" style="background:linear-gradient(90deg,${ROUGH_STOPS.join(',')})"></div>
    <div class="ramp-labels">${ROUGH_STOPS.map((_, i) => `<span>${num(Math.expm1((1 - i / (ROUGH_STOPS.length - 1)) * Math.log1p(most)))}</span>`).join('')}</div>
    <div class="small">The NG flow seeds its walks from the highest down (likeness × facets / roughness):</div>
    <div class="key">${groups.slice(0, 15).map(row).join('')}</div>`);
  labStatus(`Likeness borders: ${groups.length} groups, ${perimeters.length} perimeters, in ${secs.toFixed(2)} s.`);
}

// the pipeline asked for, as the module numbers it (web/wasm/src/lib.rs, asked): 0 the classic, 1 NG, 2 NG with regions
// that may overlap (the experimental bar's choice, off while the bar is hidden); with NG, PATCHES added where the
// freeform faces are to be read as patches first, EXTRUSIONS where the linear extrusions are
const PATCHES = 8, EXTRUSIONS = 16;
function flowAsked() {
  const flow = Number($('flow').value), lab = !$('lab').hidden;
  if (flow !== 1) return flow;
  return (lab && $('labOverlap').checked ? 2 : 1) + ($('patches').checked ? PATCHES : 0) + ($('extrusions').checked ? EXTRUSIONS : 0);
}

// Manual painting (experimental): the mesh opened once in a worker of its own (its tolerances found as the flow finds
// them), then each facet clicked explored from (by the walk of the pipeline chosen in the Paint panel: Classic or ExplorerNg), its facets a region of
// their own coloured as it is found (as the bar's colouring says); with Debug each walk is recorded and its events
// listed. Manual again or ← Back ends it
const manual = { on: false, worker: null, owner: null, regions: [], busy: false, debug: false, geo: null, opened: null, faceGeo: null };
function manualStop() {
  manual.worker?.terminate();
  // the split geometry (Face distance) and the plain one: either may be off the mesh now
  manual.faceGeo?.dispose(); manual.geo?.dispose();
  Object.assign(manual, { on: false, worker: null, owner: null, regions: [], busy: false, geo: null, opened: null, faceGeo: null });
  if (lab.button === 'labManual') labPressed(null);
  lab.cleanup = null;
}
// one request to the manual worker (the page's own thread when none can start; its instance kept there alike)
function manualRun(kind, args = {}) {
  const here = async () => {
    if (!self.untessellatorLab) { if (!ONE) throw new Error('no worker could start'); (0, eval)(ONE.worker); }
    return self.untessellatorLab(kind, await wasmModule(), args.bytes ?? new Uint8Array(0), args);
  };
  if (!manual.worker) {
    try { manual.worker = newWorker(); } catch { return here(); }
  }
  const worker = manual.worker;
  return new Promise((done, fail) => {
    worker.onmessage = (e) => done(e.data);
    worker.onerror = (e) => { e.preventDefault?.(); fail(new Error(e.message || 'the worker failed')); };
    wasmModule().then((module) => worker.postMessage({ kind, module, ...args }), fail);
  });
}
async function manualStart() {
  if (!S.bytes) return;
  if (!labMesh(null, 'Manual')) return;
  lab.view = 'manual';
  manual.on = true;
  lab.cleanup = manualStop;
  labPressed('labManual');
  manual.geo = labRoot.children.find((o) => o.isMesh)?.geometry ?? null;
  manual.owner = new Uint32Array(manual.geo ? manual.geo.getAttribute('position').count / 3 : 0).fill(0xffffffff);
  manualRepaint();
  manual.debug = $('labDebug').checked && !ONE;
  const num = (x) => (x == null ? '' : $(x).value);
  const tol = parseFloat(num('tol')), face = parseFloat(num('face'));
  labStatus(`Manual: opening ${S.file.name}${manual.debug ? ' (debug module: each walk recorded)' : ''}…`, 'busy');
  manualPanel();
  manual.busy = true;
  let out;
  try {
    out = await manualRun('manualOpen', { bytes: S.bytes.slice(), tol: Number.isFinite(tol) && tol > 0 ? tol : 0, face: Number.isFinite(face) && face > 0 ? face : 0, debug: manual.debug });
  } catch (err) { out = { error: err.message ?? String(err) }; }
  manual.busy = false;
  if (!manual.on) return;
  if (out.error) { labStatus(`Manual failed: ${out.error}`, 'error'); manualStop(); return; }
  manual.opened = out.info;
  if (manual.opened.facets !== manual.owner.length) { labStatus(`Manual: the preview has ${manual.owner.length} facets, the module ${manual.opened.facets}.`, 'error'); manualStop(); return; }
  labStatus(`Manual: click a facet to explore from it (${$('flow').selectedOptions[0].text} walk). Opened in ${out.info.seconds.toFixed(2)} s.`);
  manualPanel();
}
$('labManual').addEventListener('click', () => { if (manual.on) labClear(); else manualStart(); });
// region `r`'s walk in the debugger (its timeline), from the regions painted before it; its Back button returns to
// manual painting as it was, Clear ends both
async function manualTimeline(r) {
  const g = manual.regions[r];
  // a timeline opening or open already: not another over it (the first's would be left without its cleanup)
  if (!g?.rec || manual.busy || lab.view !== 'manual') return;
  // the manual mesh and its edges kept aside while the debugger draws its own
  const kept = [...labRoot.children];
  for (const o of kept) labRoot.remove(o);
  lab.view = null; lab.cleanup = null;
  const surf = new Map(), size = new Map();
  for (const h of manual.regions) if (h && h.region !== r && g.before.includes(h.region)) { surf.set(h.region, h.s); size.set(h.region, h.facets); }
  const back = () => {
    labRoot.traverse((o) => { if (o.userData.wide) wideLines.delete(o.userData.wide); o.geometry?.dispose(); if (o.material) [].concat(o.material).forEach((m) => m.dispose()); });
    labRoot.clear();
    for (const o of kept) labRoot.add(o);
    lab.view = 'manual';
    lab.cleanup = manualStop;
    labPressed('labManual');
    manualSetView();
    labStatus(`Manual: back from region ${r + 1}'s timeline.`);
  };
  // the debugger failed to open (or opened only in part): closed as far as it got, its timeline and windows with it,
  // back to manual painting, the failure said (not hidden by the way back's own status)
  let failing = false;
  const fail = (err) => {
    failing = true;
    console.error('Timeline failed:', err);
    if (lab.cleanup && lab.cleanup !== manualStop) lab.cleanup();
    back();
    labStatus(`Timeline failed: ${err?.message ?? err}`, 'error');
  };
  try {
    const { start } = await import('./debugger.js');
    const views = { typeColor, heatAt, HEAT, HEAT_STOPS, NO_SURFACE };
    await start({ THREE, $, S, flowAsked, labRun, labMesh, labPanel, labStatus, labRoot, renderer, camera, controls, planeColor, PREVIEW, lab, views, view: S.mode, opened: barState, cloudPoints, wideSegments, stage: $('viewport'),
      recorded: g.rec, before: { owner: g.before, surf, size }, back: { label: '← Back to manual painting', go: back },
      // Clear: the manual mesh goes too
      closed: () => { if (failing) return; for (const o of kept) { o.geometry?.dispose(); [].concat(o.material ?? []).forEach((m) => m.dispose()); } manualStop(); } });
    if (lab.view !== 'debug') fail('the debugger did not open');
    else labStatus(`Manual: region ${r + 1}'s walk, ${g.rec.info.kept.toLocaleString()} decisions. ← Back returns to manual painting.`);
  } catch (err) { fail(err); }
}
// a click on the mesh while manual painting: the walk from the facet clicked
async function manualClick(e) {
  if (!manual.opened || !manual.geo) { labStatus(manual.busy ? 'Manual: still opening…' : 'Manual: not open.', 'busy'); return; }
  if (manual.busy) { labStatus('Manual: a walk is running…', 'busy'); return; }
  const r = renderer.domElement.getBoundingClientRect();
  ptr.set(((e.clientX - r.left) / r.width) * 2 - 1, -((e.clientY - r.top) / r.height) * 2 + 1);
  ray.setFromCamera(ptr, camera);
  const hit = ray.intersectObjects(labRoot.children.filter((o) => o.isMesh), false)[0];
  if (!hit || hit.faceIndex == null) return;
  const seed = S.mode === 'face' ? Math.floor(hit.faceIndex / 4) : hit.faceIndex;
  if (manual.owner[seed] !== 0xffffffff) { labStatus(`Manual: facet ${seed} is region ${manual.owner[seed] + 1}'s already.`); return; }
  const which = flowAsked();
  manual.busy = true;
  labStatus(`Manual: exploring from facet ${seed}…`, 'busy');
  let out;
  try { out = await manualRun('manualExplore', { seed, which }); } catch (err) { out = { error: err.message ?? String(err) }; }
  manual.busy = false;
  if (!manual.on) return;
  if (out.error) { labStatus(`Manual: ${out.error}`, 'error'); return; }
  const facets = new Uint32Array(out.facets);
  const region = out.info.region;
  // the regions before the walk: the timeline's start
  const before = out.steps ? Int32Array.from(manual.owner, (o) => (o === 0xffffffff ? -1 : o)) : null;
  // a facet of several regions is the largest one's, as the flow paints it
  for (const f of facets) if (f < manual.owner.length && !(manual.regions[manual.owner[f]]?.facets >= facets.length)) manual.owner[f] = region;
  const trace = out.steps ? manualTrace(out) : null;
  const p = out.info.p ?? [];
  const rec = out.steps ? { steps: out.steps, lists: out.lists, times: out.times ?? new ArrayBuffer(0), info: { ...out.info, facets: manual.owner.length } } : null;
  manual.regions[region] = { ...out.info, trace, rec, before, s: { ...surfOf(out.info.kind, p), on: manual.opened.tol } };
  // then the facets that went to the region beside theirs, as the NG flow has it
  const claimed = out.info.claimed ?? [];
  for (const [f, to, from] of claimed) {
    manual.owner[f] = to;
    manual.regions[to].facets++;
    if (from != null) manual.regions[from].facets--;
  }
  const gained = claimed.filter((c) => c[1] === region).length, lost = claimed.filter((c) => c[2] === region).length;
  const moved = (gained ? `, ${gained} claimed beside it` : '') + (lost ? `, ${lost} claimed by regions beside it` : '');
  manualRepaint();
  labStatus(`Manual: region ${region + 1}, ${out.info.kind} on ${facets.length} facets from facet ${seed} (${out.info.explorer})${moved}, ${out.info.seconds.toFixed(3)} s${trace ? `, ${trace.length} events` : ''}.`);
  manualPanel();
}
// the manual mesh coloured as the bar's colouring asks (Plain, Group, Type, Deviation, Face distance): each region by its
// surface; the facets in none the preview's grey (no surface's under Deviation and Face); edit.js's colourFacet, as the
// Edit state colours its regions
function manualRepaint() {
  const mesh = labRoot.children.find((o) => o.isMesh);
  if (!mesh || !manual.geo || !manual.owner) return;
  const view = S.mode, geo = manual.geo, pos = geo.getAttribute('position'), n = manual.owner.length;
  if (!geo.boundingBox) geo.computeBoundingBox();
  const diag = geo.boundingBox.getSize(new THREE.Vector3()).length() || 1;
  if (view === 'face' && !manual.faceGeo) manual.faceGeo = splitGeometry(pos);
  mesh.geometry = view === 'face' ? manual.faceGeo : geo;
  const colors = mesh.geometry.getAttribute('color');
  const c = { view, pos, colors, diag, tmp: new THREE.Color(), PREVIEW, NO_SURFACE, typeColor, heatAt, HEAT };
  for (let f = 0; f < n; f++) {
    const g = manual.regions[manual.owner[f]] ?? null;
    colourFacet(c, f, g?.s ?? null, !!g, g ? planeColor(g.region) : null);
  }
  colors.needsUpdate = true;
}
// the colouring chosen on the bar while manual painting
function manualSetView() {
  pressMode(S.mode);
  manualRepaint();
  manualPanel();
}
// the key of the view shown
function manualKey() {
  const v = S.mode;
  const key = (pairs) => `<div class="key">${pairs.map(([c, t]) => `${swatch(c)}<span>${t}</span><span></span>`).join('')}</div>`;
  if (v === 'type') return key([...new Set(manual.regions.filter(Boolean).map((g) => g.kind))].map((k) => [typeColor(k), k]).concat([[PREVIEW, 'not painted']]));
  if (v === 'deviation') return `<div class="small">Each corner's distance from its region's surface, by ${S.report?.bodies?.length ? "its own body's" : "the part's"} diagonal (10<sup>${HEAT.deviation}</sup> and up).</div>`;
  if (v === 'face') return `<div class="small">How far each facet's edge midpoints lie from its region's surface (mm, 10<sup>${HEAT.face}</sup> and up).</div>`;
  if (v === 'mesh') return '<div class="small">The mesh plain, as read.</div>';
  return '';
}
// a walk's recorded events as lines (40 bytes each: web/wasm/src/debug.rs), the exploring ones in words
function manualTrace(out) {
  const v = new DataView(out.steps), info = out.info, lines = [];
  const NONE = 0xffffffff, kind = (k) => info.kinds[k] ?? k, str = (i) => info.strings[i] ?? i, opt = (x) => (x === NONE ? '–' : x);
  for (let o = 0; o + 40 <= v.byteLength; o += 40) {
    const seq = Number(v.getBigUint64(o, true)), code = v.getUint16(o + 8, true), sub = v.getUint16(o + 10, true);
    const [a, b, c, d] = [12, 16, 20, 24].map((k) => v.getUint32(o + k, true));
    const [x, y] = [28, 32].map((k) => v.getFloat32(o + k, true));
    const name = info.codes[code] ?? `code ${code}`;
    let say;
    switch (name) {
      case 'explore_begun': say = `begun from facet ${b}`; break;
      case 'explore_joined': say = `facet ${b} joined (${a})`; break;
      case 'explore_reached': say = `facet ${b} reached from ${c}, bend ${x.toFixed(1)}°`; break;
      case 'explore_refused': say = `facet ${b} refused from ${c}`; break;
      case 'explore_fit': say = `fit ${kind(sub & 0xff)} on ${b} of ${a}: ${sub >> 8 ? 'held' : 'not'} (${str(d)}), farthest ${x.toExponential(2)}`; break;
      case 'explore_verdict': say = `verdict at ${a}: ${sub ? kind(sub - 1) : 'none'} (${str(b)})`; break;
      case 'explore_ended': say = `ended: ${kind(sub)} on ${a} facets, grown over ${c}`; break;
      case 'explore_checkpoint': say = `checkpoint at ${a}: ${b} open, ${c} orphans`; break;
      case 'explore_hypothesis': say = `hypothesis ${a} ${kind(sub & 0xff)} ${info.changes[sub >> 8] ?? sub >> 8}${d !== NONE ? ` by ${d}` : ''} (bin ${b} of ${c})`; break;
      case 'phase': say = `${str(a)} ${sub ? 'begun' : 'ended'}`; break;
      default: say = `sub ${sub} a ${opt(a)} b ${opt(b)} c ${opt(c)} d ${opt(d)} x ${x} y ${y}`;
    }
    lines.push(`${String(seq).padStart(6)}  ${name.replace(/^explore_/, '').padEnd(12)} ${say}`);
  }
  return lines;
}
// the side panel: the mesh opened, each region found (the last first), with its trace when recorded
function manualPanel() {
  const o = manual.opened;
  const head = o ? `<div class="small">${o.facets} facets; tolerances: ${escHtml(o.tolerances)}.${manual.debug ? ' Debug: each walk recorded.' : ''}</div>` : '<div class="small">Opening…</div>';
  const rows = manual.regions.filter(Boolean).reverse().map((g, i) => {
    const n = manual.regions.length - i;
    const trace = g.trace ? `<details><summary class="small">${g.trace.length} events${g.truncated ? ' (truncated)' : ''}</summary><div class="manual-trace">${escHtml(g.trace.join('\n'))}</div><button class="manual-save" data-region="${n - 1}">Save trace</button></details><button class="manual-timeline" data-region="${n - 1}" title="The walk decision by decision on the mesh, with the debugger's timeline">Timeline</button>` : '';
    return `<div>${swatch(planeColor(g.region))}<b>region ${n}</b> · ${g.kind} · ${g.facets} facets · from ${g.seed} · ${g.explorer} · ${g.seconds.toFixed(3)} s${trace}</div>`;
  }).join('');
  labPanel('Manual painting', `${head}<div class="small">Click a facet to explore from it.</div>${manualKey()}${rows}${manual.regions.length ? '<button id="manualReset">Let every region go</button>' : ''}`);
  $('manualReset')?.addEventListener('click', async () => {
    if (manual.busy) return;
    manual.busy = true;
    try { await manualRun('manualReset'); } catch { /* the regions stay */ }
    manual.busy = false;
    manual.owner.fill(0xffffffff);
    manual.regions = [];
    manualRepaint();
    manualPanel();
  });
  for (const b of $('labPanel').querySelectorAll('.manual-timeline')) b.addEventListener('click', () => manualTimeline(+b.dataset.region));
  for (const b of $('labPanel').querySelectorAll('.manual-save')) {
    b.addEventListener('click', () => {
      const g = manual.regions[+b.dataset.region];
      const { rec, before, ...said } = g;
      const blob = new Blob([JSON.stringify({ file: S.file?.name, ...said }, null, 1)], { type: 'application/json' });
      const a = document.createElement('a');
      a.href = URL.createObjectURL(blob);
      a.download = `${(S.file?.name ?? 'mesh').replace(/\.[^.]*$/, '')}-region${g.region + 1}-trace.json`;
      a.click();
      setTimeout(() => URL.revokeObjectURL(a.href), 1000);
    });
  }
}

// ── Borders (experimental): the mesh's borders read alone, before any painting (borders.rs), drawn over the mesh: each
// chain of edges that continue each other in the colour of its class; the painting is neither run nor changed
const BORDER_CLASSES = [
  // every class opaque: a translucent line is drawn after all opaque ones whatever its order (an inside line's end then
  // covers the crease it meets), and the overlapping ends of its segments darken where they meet
  { label: 'Inside a face', color: '#a3a3a3', width: 1.2, opacity: 1 },
  { label: 'Crease', color: '#d62728', width: 3.5, opacity: 1 },
  { label: 'Tangent join', color: '#1f6fd1', width: 3.5, opacity: 1 },
  { label: 'Undecided', color: '#e08a00', width: 2.6, opacity: 1 },
];
// the last reading (for `file`), the chain picked (-1: none), the switches, the lines drawn
const brd = { file: null, out: null, start: null, picked: -1, hideInside: false, long: false, drawn: [] };
$('labBorders').addEventListener('click', async () => {
  if (!S.bytes) return;
  if (lab.view === 'borders') { labClear(); return; }
  if (brd.file !== S.file || !brd.out) {
    $('labBorders').disabled = true;
    labStatus(`Reading the borders of ${S.file.name}…`, 'busy');
    let out;
    try { out = await labRun('borders', {}); } catch (err) { out = { error: err.message ?? String(err) }; }
    $('labBorders').disabled = false;
    if (out.error) { labStatus(`Borders failed: ${out.error}`, 'error'); return; }
    const chains = new Float32Array(out.chains), n = chains.length / 9, start = new Uint32Array(n + 1);
    for (let i = 0; i < n; i++) start[i + 1] = start[i] + chains[9 * i + 1];
    brd.out = { lines: new Float32Array(out.lines), chains, info: out.info, secs: out.secs };
    brd.start = start;
    brd.file = S.file;
    brd.picked = -1;
  }
  showBorders();
});
// a chain's numbers: its class, edges, length, whether closed, the bends across, left and right, the two allowances
function borderChain(i) {
  const c = brd.out.chains.subarray(9 * i, 9 * i + 9);
  return { cls: c[0], edges: c[1], length: c[2], closed: c[3] === 1, across: c[4], left: c[5], right: c[6], allowLeft: c[7], allowRight: c[8] };
}
const borderShown = (i) => { const c = brd.out.chains; return !(brd.hideInside && c[9 * i] === 0) && !(brd.long && c[9 * i + 1] < 3); };
function showBorders() {
  if (!labMesh(null, 'Borders')) return;
  lab.view = 'borders';
  labPressed('labBorders');
  bordersLines();
  bordersPanel();
  const { info } = brd.out;
  labStatus(`Borders: ${info.chains} chains of ${info.edges} edges, in ${brd.out.secs.toFixed(2)} s.`);
}
// the chains shown, each class's in one set of lines, and the one picked over them
function bordersLines() {
  for (const o of brd.drawn) { labRoot.remove(o); wideLines.delete(o.userData.wide); o.geometry.dispose(); o.material.dispose(); }
  brd.drawn = [];
  const { lines, chains } = brd.out, n = chains.length / 9;
  const per = BORDER_CLASSES.map(() => []);
  for (let i = 0; i < n; i++) {
    if (!borderShown(i)) continue;
    per[chains[9 * i]]?.push(lines.subarray(6 * brd.start[i], 6 * brd.start[i + 1]));
  }
  const add = (parts, color, width, order, opacity) => {
    const size = parts.reduce((s, p) => s + p.length, 0);
    if (!size) return;
    const pos = new Float32Array(size);
    let at = 0;
    for (const p of parts) { pos.set(p, at); at += p.length; }
    const l = wideSegments(pos, new THREE.Color(color), width, order);
    if (opacity < 1) { l.material.transparent = true; l.material.opacity = opacity; }
    labRoot.add(l);
    brd.drawn.push(l);
  };
  // inside first, under the others
  [0, 3, 2, 1].forEach((k, o) => add(per[k], BORDER_CLASSES[k].color, BORDER_CLASSES[k].width, 3 + o, BORDER_CLASSES[k].opacity));
  if (brd.picked >= 0) {
    const i = brd.picked, part = lines.subarray(6 * brd.start[i], 6 * brd.start[i + 1]);
    add([part], '#111111', 8, 8, 1);
    add([part], '#ffe14d', 5, 9, 1);
  }
}
// a click on the mesh: the chain shown nearest the point clicked
function bordersClick(e) {
  const mesh = labRoot.children[0];
  if (!mesh || !brd.out) return;
  const r = renderer.domElement.getBoundingClientRect();
  ptr.set(((e.clientX - r.left) / r.width) * 2 - 1, -((e.clientY - r.top) / r.height) * 2 + 1);
  ray.setFromCamera(ptr, camera);
  const hit = ray.intersectObject(mesh, false)[0];
  if (!hit) { brd.picked = -1; bordersLines(); bordersPanel(); return; }
  const p = hit.point, { lines, chains } = brd.out, n = chains.length / 9;
  const a = new THREE.Vector3(), b = new THREE.Vector3(), q = new THREE.Vector3(), seg = new THREE.Line3();
  let best = -1, near = Infinity;
  for (let i = 0; i < n; i++) {
    if (!borderShown(i)) continue;
    for (let k = brd.start[i]; k < brd.start[i + 1]; k++) {
      a.fromArray(lines, 6 * k); b.fromArray(lines, 6 * k + 3);
      seg.set(a, b).closestPointToPoint(p, true, q);
      const d = q.distanceToSquared(p);
      if (d < near) { near = d; best = i; }
    }
  }
  brd.picked = best;
  bordersLines();
  bordersPanel();
}
function bordersPanel() {
  const { info, chains } = brd.out, n = chains.length / 9;
  const num = (x) => Number(x.toPrecision(4)).toLocaleString('en-US', { maximumSignificantDigits: 4 });
  const deg = (x) => (Number.isNaN(x) ? 'unknown' : `${x.toFixed(2)}°`);
  const shown = BORDER_CLASSES.map(() => [0, 0]);
  for (let i = 0; i < n; i++) if (borderShown(i)) { shown[chains[9 * i]][0]++; shown[chains[9 * i]][1] += chains[9 * i + 2]; }
  const legend = BORDER_CLASSES.map((k, i) => {
    const c = info.classes[i];
    return `${swatch(k.color)}<span>${k.label}</span><span>${c.chains} chains, ${num(c.length)} long</span>`;
  }).join('');
  let picked = '<div class="small">Click on the part: the chain nearest the point is picked.</div>';
  if (brd.picked >= 0) {
    const c = borderChain(brd.picked), k = BORDER_CLASSES[c.cls];
    picked = `<div class="small" style="margin-top:8px"><b>Chain ${brd.picked + 1}</b>: ${swatch(k.color)} ${k.label}<br>
      ${c.edges} edges, ${num(c.length)} long, ${c.closed ? 'closed (it comes round to its start)' : 'open'}<br>
      Bend across it: ${deg(c.across)}<br>
      On its left: ${deg(c.left)} (agrees within ${c.allowLeft.toFixed(3)}°)<br>
      On its right: ${deg(c.right)} (agrees within ${c.allowRight.toFixed(3)}°)</div>`;
  }
  labPanel('Borders', `<div class="small">The lines where one face meets another, read from the mesh alone, before any painting: runs of edges
    each going straight on into the next (turning ${info.turnMost}° at most), each read by the bend across it and the bends its two sides show
    beyond it, cut where the bend crosses ${info.creaseLimit}°. A run bending past that is a crease; under it, a tangent join's sides differ and it bends between them, inside a face it bends as a side does.
    ${info.edges} edges between two facets, in ${info.chains} chains.${info.open || info.shared ? ` Left out: ${[info.open ? `${info.open} edges of one facet (the mesh's open rim)` : '', info.shared ? `${info.shared} of more than two` : ''].filter(Boolean).join(', ')}.` : ''}
    Read in ${brd.out.secs.toFixed(2)} s.</div>
    <div class="key">${legend}</div>
    <label class="small"><input type="checkbox" id="brdHideInside"${brd.hideInside ? ' checked' : ''}> Hide the chains inside faces</label><br>
    <label class="small"><input type="checkbox" id="brdLong"${brd.long ? ' checked' : ''}> Only chains of 3 edges or more</label>
    <div class="small">Shown: ${shown.map((s, i) => `${BORDER_CLASSES[i].label.toLowerCase()} ${s[0]}`).join(', ')}.</div>
    ${picked}`);
  $('brdHideInside').addEventListener('change', (e) => { brd.hideInside = e.target.checked; if (brd.picked >= 0 && !borderShown(brd.picked)) brd.picked = -1; bordersLines(); bordersPanel(); });
  $('brdLong').addEventListener('change', (e) => { brd.long = e.target.checked; if (brd.picked >= 0 && !borderShown(brd.picked)) brd.picked = -1; bordersLines(); bordersPanel(); });
}

// ── Waves (experimental): the mesh's borders read by fronts spreading from every facet (waves.rs), each edge in the colour
// of its class; a click shows the fronts that reached the edge from either side
const WAVE_CLASSES = [
  { label: 'Fronts pass', color: '#a3a3a3', width: 1.2 },
  { label: 'Crease (over 30°)', color: '#d62728', width: 3.5 },
  { label: 'Fronts stopped', color: '#1f6fd1', width: 4 },
  { label: 'Untold', color: '#e08a00', width: 2.6 },
];
const WAVE = 15;
const wav = { file: null, out: null, picked: -1, hideInside: true, drawn: [] };
$('labWaves').addEventListener('click', async () => {
  if (!S.bytes) return;
  if (lab.view === 'waves') { labClear(); return; }
  if (wav.file !== S.file || !wav.out) {
    const file = S.file;
    $('labWaves').disabled = true;
    labStatus(`Sending fronts over ${file.name}…`, 'busy');
    let out;
    try { out = await labRun('waves', {}); } catch (err) { out = { error: err.message ?? String(err) }; }
    $('labWaves').disabled = false;
    if (out.error) { labStatus(`Waves failed: ${out.error}`, 'error'); return; }
    wav.out = { edges: new Float32Array(out.edges), info: out.info, secs: out.secs };
    wav.file = file;
    wav.picked = -1;
  }
  if (!labMesh(null, 'Waves')) return;
  lab.view = 'waves';
  labPressed('labWaves');
  wavesLines();
  wavesPanel();
  labStatus(`Waves: ${wav.out.info.fronts} fronts, in ${wav.out.secs.toFixed(2)} s.`);
});
const waveShown = (i) => !(wav.hideInside && wav.out.edges[WAVE * i + 6] === 0);
function wavesLines() {
  for (const o of wav.drawn) { labRoot.remove(o); wideLines.delete(o.userData.wide); o.geometry.dispose(); o.material.dispose(); }
  wav.drawn = [];
  const { edges } = wav.out, per = WAVE_CLASSES.map(() => []);
  for (let i = 0; i < edges.length / WAVE; i++) if (waveShown(i)) per[edges[WAVE * i + 6]].push(i);
  const add = (list, color, width, order) => {
    if (!list.length) return;
    const pos = new Float32Array(6 * list.length);
    list.forEach((i, k) => pos.set(edges.subarray(WAVE * i, WAVE * i + 6), 6 * k));
    const l = wideSegments(pos, new THREE.Color(color), width, order);
    labRoot.add(l);
    wav.drawn.push(l);
  };
  [0, 3, 1, 2].forEach((k, o) => add(per[k], WAVE_CLASSES[k].color, WAVE_CLASSES[k].width, 3 + o));
  if (wav.picked >= 0) { add([wav.picked], '#111111', 8, 8); add([wav.picked], '#ffe14d', 5, 9); }
}
// a click on the mesh: the edge shown nearest the point clicked
function wavesClick(e) {
  const mesh = labRoot.children[0];
  if (!mesh || !wav.out) return;
  const r = renderer.domElement.getBoundingClientRect();
  ptr.set(((e.clientX - r.left) / r.width) * 2 - 1, -((e.clientY - r.top) / r.height) * 2 + 1);
  ray.setFromCamera(ptr, camera);
  const hit = ray.intersectObject(mesh, false)[0];
  wav.picked = -1;
  if (hit) {
    const { edges } = wav.out, seg = new THREE.Line3(), q = new THREE.Vector3();
    let near = Infinity;
    for (let i = 0; i < edges.length / WAVE; i++) {
      if (!waveShown(i)) continue;
      seg.start.fromArray(edges, WAVE * i); seg.end.fromArray(edges, WAVE * i + 3);
      const d = seg.closestPointToPoint(hit.point, true, q).distanceToSquared(hit.point);
      if (d < near) { near = d; wav.picked = i; }
    }
  }
  wavesLines();
  wavesPanel();
}
function wavesPanel() {
  const { info, edges } = wav.out;
  const legend = WAVE_CLASSES.map((k, i) => `${swatch(k.color)}<span>${k.label}</span><span>${info.classes[i].edges} edges, ${fmt(info.classes[i].length)} long</span>`).join('');
  let picked = '<div class="small">Click on the part: the edge nearest the point is picked.</div>';
  if (wav.picked >= 0) {
    const [cls, bend, a0, s0, a1, s1, score, angle, off] = edges.subarray(WAVE * wav.picked + 6, WAVE * (wav.picked + 1));
    const side = (a, s) => (a > 0 ? `${s.toFixed(1)} of ${a.toFixed(1)} stopped (${(100 * s / a).toFixed(0)}%)` : 'none that knew anything');
    picked = `<div class="small" style="margin-top:8px"><b>Edge ${wav.picked + 1}</b>: ${swatch(WAVE_CLASSES[cls].color)} ${WAVE_CLASSES[cls].label}<br>
      Bend: ${bend.toFixed(3)}°<br>
      Fronts from one side: ${side(a0, s0)}<br>
      From the other: ${side(a1, s1)}<br>
      Angle the two sides' curvatures leave unexplained: ${Number.isNaN(angle) ? 'not known' : `${angle.toFixed(2)}° ± ${off.toFixed(2)}°`}<br>
      Score along its chain: ${Number.isNaN(score) ? 'none' : score.toFixed(2)}</div>`;
  }
  labPanel('Waves', `<div class="small">A short front spreads from every facet, carrying the curvature it has met, and stops where the
    surface no longer bends as it did. An edge where the better informed side's fronts are stopped is a border: mostly a tangent join.
    ${info.fronts} fronts, in ${wav.out.secs.toFixed(2)} s.</div>
    <div class="key">${legend}</div>
    <label class="small"><input type="checkbox" id="wavHideInside"${wav.hideInside ? ' checked' : ''}> Hide the edges the fronts pass</label>
    ${picked}`);
  $('wavHideInside').addEventListener('change', (e) => { wav.hideInside = e.target.checked; if (wav.picked >= 0 && !waveShown(wav.picked)) wav.picked = -1; wavesLines(); wavesPanel(); });
}

// ── Regions (experimental): the regions between the mesh's borders, read before any painting by merging groups of facets
// (merged.rs): each region in its own colour, its borders over it by kind; a click shows the region and its junctions
const REGION_LINES = [
  { label: 'Crease (past the bend limit)', color: '#111111', width: 2.6 },
  { label: 'Border at or under the bend limit', color: '#e6007e', width: 3.2 },
  { label: 'Crease ending inside a region', color: '#ffd400', width: 3.6 },
];
// what each part of the rule tells, for the junctions' list
const DECIDED_SAYS = {
  'crease': 'every edge bends past the bend limit',
  'beside a crease': 'a run beside a crease, and the turning did not hold on both sides of every run',
  "the neighbour's turning": 'one side too small to show anything (one or two facets): its neighbour does not turn into it as its shape predicts',
  'turning': 'a side does not turn into the facets across as its shape predicts',
  'pattern': 'the facets across are less alike than those along it',
  'unlike facets': 'nothing reads there, and the facets across are not alike',
};
// the last reading (for `file`), the region picked (-1: none), each region's junctions (indices into info.junctions)
const rgn = { file: null, out: null, picked: -1, of: null, drawn: [] };
$('labRegions').addEventListener('click', async () => {
  if (!S.bytes) return;
  if (lab.view === 'regions') { labClear(); return; }
  if (rgn.file !== S.file || !rgn.out) {
    $('labRegions').disabled = true;
    labStatus(`Reading the regions of ${S.file.name}…`, 'busy');
    let out;
    try { out = await labRun('regions', {}); } catch (err) { out = { error: err.message ?? String(err) }; }
    $('labRegions').disabled = false;
    if (out.error) { labStatus(`Regions failed: ${out.error}`, 'error'); return; }
    rgn.out = { owner: new Uint32Array(out.owner), stats: new Float32Array(out.stats), lines: new Float32Array(out.lines), info: out.info, secs: out.secs };
    rgn.of = Array.from({ length: out.info.regions }, () => []);
    out.info.junctions.forEach((j, i) => { rgn.of[j[0]]?.push(i); rgn.of[j[1]]?.push(i); });
    rgn.file = S.file;
    rgn.picked = -1;
  }
  showRegions();
});
function showRegions() {
  if (!labMesh(rgn.out.owner, 'Regions')) return;
  lab.view = 'regions';
  labPressed('labRegions');
  regionsColors();
  regionsLines();
  regionsPanel();
  const { info } = rgn.out;
  labStatus(`Regions: ${info.regions} regions of ${info.facets} facets, in ${rgn.out.secs.toFixed(2)} s.`);
}
// each region its own colour; the one picked lighter, the others dimmed
function regionsColors() {
  const geo = labRoot.children[0]?.geometry;
  if (!geo) return;
  const col = geo.getAttribute('color'), owner = rgn.out.owner, c = new THREE.Color(), white = new THREE.Color(0xffffff), grey = new THREE.Color(0x9a9a9a);
  for (let f = 0; f < owner.length; f++) {
    c.copy(planeColor(owner[f]));
    if (rgn.picked >= 0) { if (owner[f] === rgn.picked) c.lerp(white, 0.35); else c.lerp(grey, 0.6); }
    for (let k = 0; k < 3; k++) col.setXYZ(3 * f + k, c.r, c.g, c.b);
  }
  col.needsUpdate = true;
}
function regionsLines() {
  for (const o of rgn.drawn) { labRoot.remove(o); wideLines.delete(o.userData.wide); o.geometry.dispose(); o.material.dispose(); }
  rgn.drawn = [];
  const lines = rgn.out.lines, n = lines.length / 7, per = REGION_LINES.map(() => []);
  for (let i = 0; i < n; i++) { const p = per[lines[7 * i + 6]]; if (p) for (let k = 0; k < 6; k++) p.push(lines[7 * i + k]); }
  // creases first, under the borders at or under the bend limit, the creases inside regions over both
  per.forEach((p, k) => {
    if (!p.length) return;
    const l = wideSegments(new Float32Array(p), new THREE.Color(REGION_LINES[k].color), REGION_LINES[k].width, 3 + k);
    labRoot.add(l);
    rgn.drawn.push(l);
  });
}
function regionsClick(e) {
  const mesh = labRoot.children[0];
  if (!mesh || !rgn.out) return;
  const r = renderer.domElement.getBoundingClientRect();
  ptr.set(((e.clientX - r.left) / r.width) * 2 - 1, -((e.clientY - r.top) / r.height) * 2 + 1);
  ray.setFromCamera(ptr, camera);
  const hit = ray.intersectObject(mesh, false)[0];
  rgn.picked = hit && hit.faceIndex != null ? rgn.out.owner[hit.faceIndex] ?? -1 : -1;
  regionsColors();
  regionsPanel();
}
function regionsPanel() {
  const { info, stats } = rgn.out;
  const num = (x) => Number(x.toPrecision(4)).toLocaleString('en-US', { maximumSignificantDigits: 4 });
  const opt = (x) => (x == null ? 'tells nothing' : `${x.toFixed(2)} of its allowance`);
  const legend = REGION_LINES.map((k, i) => `${swatch(k.color)}<span>${k.label}</span><span>${num(info.length[i])} long</span>`).join('');
  let picked = '<div class="small">Click on the part: the region under the point is picked.</div>';
  if (rgn.picked >= 0) {
    const g = rgn.picked, js = rgn.of[g] ?? [];
    const rows = js.map((i) => info.junctions[i]).sort((a, b) => b[2] - a[2]).slice(0, 40).map((j) => {
      const me = j[0] === g ? 0 : 1, other = j[1 - me], d = info.decided[j[9]];
      const sides = `${j[10 + me]} facets here${j[12 + me] ? ' (turning shown)' : ''}, ${j[11 - me]} there${j[13 - me] ? ' (turning shown)' : ''}`;
      const head = `<div style="margin-top:6px">${swatch(planeColor(other))} <b>region ${other + 1}</b>: ${num(j[2])} long`;
      // a junction all crease reads no run: its length alone
      if (d === 'crease') return `${head}, every edge past the bend limit: <b>a crease</b></div>`;
      return `${head} (${num(j[3])} at or under the bend limit, ${num(j[4])} past it)<br>
        bend ${j[5].toFixed(2)}° (median of its worst run), turning ${opt(j[6])}, pattern ${opt(j[7])}, likeness ${j[8].toFixed(2)}<br>
        ${sides}<br>decided by <b>${d}</b>: ${DECIDED_SAYS[d] ?? ''}</div>`;
    }).join('');
    picked = `<div class="small" style="margin-top:8px"><b>Region ${g + 1}</b> ${swatch(planeColor(g))}: ${stats[2 * g]} facets, area ${num(stats[2 * g + 1])}<br>
      ${js.length} neighbours${js.length > 40 ? ', the 40 longest junctions shown' : ''}:${rows}</div>`;
  }
  labPanel('Regions', `<div class="small">The regions between the mesh's borders, read before any painting: facets joined where they bend no more
    than the rounding (${info.atoms} groups), then groups merged, the surest first, where the junction between them reads inside a face: by the turning
    each side shows, the pattern of the facets along it (where a side shows nothing, its neighbour's turning alone), or, where nothing reads, the facets
    across alike (${info.likeLeast} or more). Edges past ${info.bendMax}° are creases. ${info.merges} merges in ${info.rounds} rounds.<br>
    <b>${info.regions} regions</b> of ${info.facets} facets. Read in ${rgn.out.secs.toFixed(2)} s.</div>
    <div class="key">${legend}</div>
    ${picked}`);
}

// segments `pos` (six numbers each), coloured `col` (one colour: a THREE.Color; else six numbers a segment), `width`
// pixels wide, drawn after the mesh
function wideSegments(pos, col, width, order) {
  const geo = new LineSegmentsGeometry().setPositions(pos);
  if (!(col instanceof THREE.Color)) geo.setColors(col);
  const mat = new LineMaterial({ linewidth: width, vertexColors: !(col instanceof THREE.Color), color: col instanceof THREE.Color ? col : 0xffffff, worldUnits: false });
  mat.resolution.set(view.clientWidth, view.clientHeight);
  // a halo (one colour, drawn first) writes no depth: the coloured lines drawn after it are never hidden by it
  if (col instanceof THREE.Color) mat.depthWrite = false;
  wideLines.add(mat);
  const lines = new LineSegments2(geo, mat);
  lines.raycast = () => {};
  lines.renderOrder = order;
  lines.userData.wide = mat;
  return lines;
}
// ── the B-rep state (brep.js): what the solid is made of and where its making goes wrong, over the part ──
const brepShow = new THREE.Group();
scene.add(brepShow);
// the groups `ids` chosen in Surfaces, and Surfaces on
function showSurfaces(ids) {
  meet.chosen = [...ids];
  meet.picking = null;
  if (meet.on) meetChanged(); else meetEnter();
}
brep = brepState({ $, S, scene: brepShow, camera, controls, renderer, wideSegments, cloudPoints, DISC, groupOf, borderOf, keptRun, solidBuild, status, escHtml, fmt, showSurfaces, fixInEdit: (groups, text) => edit.fix(groups, text), lab, partSize: () => partSize, wideLines, facetsGeometry, surfacesOn: () => meet.on });

// ── the Edit state (edit.js): the painting shown edited by hand, or the part painted by hand from nothing ──
edit = editState({ $, S, scene, root, camera, renderer, pixelAt, keptRun, newWorker, wasmModule, ONE, solidKeep, solidAgain, solidBuild, finish, status, escHtml, fmt, lab,
  facetsGeometry, groupColorOf, planeColor, typeColor, heatAt, HEAT, PREVIEW, NO_SURFACE, fieldNum, flowAsked, meetLeave, brep, debugApplies, setMode, barState, seamPairs, seamsShown: () => barriers?.shown() ?? null, edgeLook, borderLines,
  seam, curve, lines, wideSegments, wideLines, DISC, navKey: () => spaceNav, partSize: () => partSize, drawPatch, SURFACE_MAT, KNOT_COLOURS, seamsNow, edited: () => { keep.touched('painting'); paintButton(); } });
// ── the Barriers state (barriers.js): seam lines drawn by hand over the part, the mesh's creases shown ──
barriers = barrierState({ $, S, scene, camera, renderer, status, escHtml, lab, facetsGeometry, wideSegments, wideLines, DISC, seam, curve, lines, track, fronts: () => labRun('fronts', {}), meetLeave, brep, editOf: () => edit, partSize: () => partSize, paintTol: () => S.info?.tol || fieldNum('tol') || 0, touched: () => { keep.touched('barriers'); paintButton(); }, cornersHash: store.cornersHash });
stepButton();
// started: the status says so (until now it read "Starting…", from the page), and the page's errors are each their own
window.untessellatorStarted = true;
status('Ready: open an STL or OpenCTM file, or try the sample bracket.');
storageShow(true);
