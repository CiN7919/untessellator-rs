// Untessellator in the browser: open an STL (or OpenCTM), preview it, paint it with the core crate built for
// WebAssembly (worker.js, pkg/untessellator_web.wasm) at the tolerances given or read from the mesh, and show the
// painting by group, type, fit verdict, deviation and face distance, as the command line's report viewer does.
import * as THREE from 'three';
import { OrbitControls } from 'three/addons/controls/OrbitControls.js';
import { GLTFLoader } from 'three/addons/loaders/GLTFLoader.js';
import { STLLoader } from 'three/addons/loaders/STLLoader.js';

const $ = (id) => document.getElementById(id);
window.untessellatorReady = true;

// ── the scene ───────────────────────────────────────────────────────────────
const view = $('view');
const renderer = new THREE.WebGLRenderer({ antialias: true });
renderer.setPixelRatio(window.devicePixelRatio);
view.append(renderer.domElement);
const scene = new THREE.Scene();
scene.background = new THREE.Color(getComputedStyle(document.documentElement).getPropertyValue('--bg').trim());
const camera = new THREE.PerspectiveCamera(40, 1, 0.01, 1e7);
const controls = new OrbitControls(camera, renderer.domElement);
scene.add(new THREE.HemisphereLight(0xffffff, 0x404050, 1.6));
const sun = new THREE.DirectionalLight(0xffffff, 1.6);
camera.add(sun); sun.position.set(1, 1, 2); scene.add(camera);
const root = new THREE.Group();
scene.add(root);
function resize() {
  const w = view.clientWidth, h = view.clientHeight;
  renderer.setSize(w, h, false);
  camera.aspect = w / Math.max(1, h);
  camera.updateProjectionMatrix();
}
new ResizeObserver(resize).observe(view);
resize();
renderer.setAnimationLoop(() => { controls.update(); renderer.render(scene, camera); });

// the camera on the part: looking at its middle from a little above, the whole of it in view
// the part's size (its box's diagonal), for the camera's near plane and the closest zoom
let partSize = 1;
// the part's box's centre: the empty-space zoom aims at the cursor on the plane through it, facing the camera
const partMid = new THREE.Vector3();
function frame(obj) {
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
  const box = new THREE.Box3().setFromObject(root);
  if (box.isEmpty()) return;
  const c = box.getCenter(new THREE.Vector3()), r = Math.max(box.getSize(new THREE.Vector3()).length(), 1e-9) / 2;
  const dir = camera.position.clone().sub(controls.target).normalize();
  controls.target.copy(c);
  camera.position.copy(c).addScaledVector(dir, 1.2 * r / Math.sin(THREE.MathUtils.degToRad(camera.fov / 2)));
  camera.near = partSize / 1000; camera.updateProjectionMatrix();
  controls.update();
}
addEventListener('keydown', (e) => {
  if (e.target.closest?.('input, textarea')) return;
  if (e.key === 'Escape' || e.key === 'Home') { frameAgain(); e.preventDefault(); }
});

// ── navigation, the report viewer's ─────────────────────────────────────────
// Orbit (free, trackball-like) about the point of the part under the cursor (the nearest one the ray meets), or about the view's centre over
// empty space. OrbitControls keeps pan (the right button); its own rotation, always about its target, is off. Camera
// and target turn together about the pivot, so the target stays in front of the camera and the view does not jump.
controls.enableRotate = false;
const pivotMark = new THREE.Mesh(new THREE.SphereGeometry(1, 16, 12),
  new THREE.MeshBasicMaterial({ color: 0xffc685, depthTest: false, transparent: true, opacity: 0.85 }));
pivotMark.renderOrder = 999;
pivotMark.visible = false;
scene.add(pivotMark);
const navRay = new THREE.Raycaster(), navPtr = new THREE.Vector2();
let orbit = null, pressed = null;
function pickPoint(e) {
  const r = renderer.domElement.getBoundingClientRect();
  navPtr.set(((e.clientX - r.left) / r.width) * 2 - 1, -((e.clientY - r.top) / r.height) * 2 + 1);
  navRay.setFromCamera(navPtr, camera);
  return navRay.intersectObject(root, true).find((h) => h.object.isMesh)?.point;
}
renderer.domElement.addEventListener('pointerdown', (e) => {
  if (e.button !== 0 || e.ctrlKey || e.metaKey || e.shiftKey) return;
  pressed = [e.clientX, e.clientY];
  const pivot = pickPoint(e) ?? controls.target.clone();
  orbit = { x: e.clientX, y: e.clientY, pivot };
  pivotMark.position.copy(pivot);
  pivotMark.scale.setScalar(camera.position.distanceTo(pivot) * 0.006);
  // the drag followed outside the canvas too (a pointer the browser does not know cannot be captured: no matter)
  try { renderer.domElement.setPointerCapture(e.pointerId); } catch { /* none */ }
});
renderer.domElement.addEventListener('pointermove', (e) => {
  if (!orbit) return;
  const h = renderer.domElement.clientHeight || 1;
  const yaw = -2 * Math.PI * (e.clientX - orbit.x) / h, pitch = -2 * Math.PI * (e.clientY - orbit.y) / h;
  orbit.x = e.clientX; orbit.y = e.clientY;
  if (Math.abs(e.clientX - pressed[0]) + Math.abs(e.clientY - pressed[1]) > 4) pivotMark.visible = true;
  // free rotation: about the screen's own axes (its up for a sideways drag, its right for an up-down one), no axis
  // kept vertical and no stop at the poles; the camera's up turns with it, so the view never flips
  const right = new THREE.Vector3().setFromMatrixColumn(camera.matrixWorld, 0);
  const up = new THREE.Vector3().setFromMatrixColumn(camera.matrixWorld, 1);
  const q = new THREE.Quaternion().setFromAxisAngle(up, yaw).multiply(new THREE.Quaternion().setFromAxisAngle(right, pitch));
  for (const p of [camera.position, controls.target]) p.sub(orbit.pivot).applyQuaternion(q).add(orbit.pivot);
  camera.up.applyQuaternion(q).normalize();
  camera.lookAt(controls.target);
});
const endOrbit = () => { orbit = null; pivotMark.visible = false; };
renderer.domElement.addEventListener('pointerup', endOrbit);
renderer.domElement.addEventListener('pointercancel', endOrbit);
// Zoom about the point of the part under the cursor (over empty space, the point under it at the part's
// middle depth): camera and target move toward the point together, a wheel notch to their distance / ZOOM_STEP or back out to
// x ZOOM_STEP, so the point stays under the cursor. OrbitControls' own zoom, about its target, is off. It never goes through
// a body: in, it stops ZOOM_CLOSEST x the part's size short of the point, the near plane drawn in with it (ZOOM_NEAR
// of the distance) so the surface is not cut open; out, it backs off no further than the first body behind the camera.
controls.enableZoom = false;
// a notch: the distance to the point under the cursor divided (in) or multiplied (out) by ZOOM_STEP
const ZOOM_STEP = 1.3, ZOOM_NOTCH = 100, ZOOM_CLOSEST = 1e-6, ZOOM_NEAR = 0.05;
const behind = new THREE.Raycaster();
renderer.domElement.addEventListener('wheel', (e) => {
  e.preventDefault();
  // a notch: 100 pixels, or 3 lines; a trackpad's smaller steps zoom as much less
  const delta = e.deltaY * (e.deltaMode === 1 ? ZOOM_NOTCH / 3 : e.deltaMode === 2 ? ZOOM_NOTCH * 10 : 1);
  if (!delta) return;
  const f = Math.min(ZOOM_STEP, Math.max(1 / ZOOM_STEP, Math.pow(ZOOM_STEP, delta / ZOOM_NOTCH)));
  let at = pickPoint(e);
  if (!at) {
    // over empty space: the point under the cursor at the part's middle depth (the plane facing the camera through
    // its box's centre, halfway between its nearest and farthest points along the view), so it stays under the
    // cursor as a point of the part does; that plane behind the camera or along the ray: the target's depth instead
    const view = camera.getWorldDirection(new THREE.Vector3());
    const plane = new THREE.Plane().setFromNormalAndCoplanarPoint(view, partMid);
    const hit = partMid.clone().sub(camera.position).dot(view) > 0 ? navRay.ray.intersectPlane(plane, new THREE.Vector3()) : null;
    at = hit ?? navRay.ray.origin.clone().addScaledVector(navRay.ray.direction, camera.position.distanceTo(controls.target));
  }
  const dist = camera.position.distanceTo(at);
  let to = dist * f;
  if (f < 1) to = Math.max(to, partSize * ZOOM_CLOSEST);
  else {
    // the first body behind the camera, on the line from the point through it
    behind.set(camera.position, camera.position.clone().sub(at).normalize());
    behind.near = 0; behind.far = to - dist;
    const hit = behind.intersectObject(root, true).find((h) => h.object.isMesh);
    if (hit) to = dist + hit.distance * 0.9;
  }
  if (!(dist > 0) || Math.abs(to - dist) <= 1e-12 * partSize) return;
  const g = to / dist;
  for (const p of [camera.position, controls.target]) p.sub(at).multiplyScalar(g).add(at);
  camera.near = Math.min(partSize / 1000, Math.max(partSize * 1e-8, to * ZOOM_NEAR));
  camera.updateProjectionMatrix();
  camera.lookAt(controls.target);
  controls.update();
}, { passive: false });
function clearRoot() {
  root.traverse((o) => { o.geometry?.dispose(); if (o.material) [].concat(o.material).forEach((m) => m.dispose()); });
  root.clear();
}

// ── colours (the report viewer's) ───────────────────────────────────────────
// a type's colour (export::report::type_rgb)
const TYPE_RGB = { plane: [0.25, 0.50, 0.93], cylinder: [0.11, 0.67, 0.58], cone: [0.62, 0.35, 0.85], sphere: [0.98, 0.76, 0.20], torus: [0.95, 0.35, 0.48], freeform: [0.55, 0.38, 0.27], unpainted: [0.6, 0.6, 0.62] };
const typeColor = (t) => new THREE.Color().setRGB(...(TYPE_RGB[t ?? 'freeform'] ?? TYPE_RGB.freeform), THREE.SRGBColorSpace);
const VERDICTS = { on: ['#0ca30c', 'On its surface'], maybe: ['#fab219', 'Doubtful'], off: ['#d03b3b', 'Likely wrong'], none: ['#6b6b6b', 'No surface'] };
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
const S = { file: null, bytes: null, report: null, info: null, secs: 0, mode: 'mesh', meshes: [], preview: null, worker: null, picked: null };

function status(text, kind = '') {
  const el = $('status');
  el.textContent = text;
  el.className = 'small ' + kind;
}

// ── opening a file ──────────────────────────────────────────────────────────
async function open(file) {
  if (!file) { status('No file was given (the file chooser returned none).', 'error'); return; }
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
  S.file = file; S.bytes = bytes; S.report = null; S.info = null; S.meshes = []; S.picked = null;
  $('fileName').textContent = `${file.name} (${(file.size / 1048576).toFixed(2)} MB)`;
  $('paint').disabled = false;
  $('used').textContent = ''; $('summary').innerHTML = ''; $('picked').innerHTML = '';
  setModes(false);
  clearRoot();
  // the preview: an STL as it is, grey; an OpenCTM is shown once painted
  if (/\.ctm$/i.test(file.name)) {
    status(`${file.name}: no preview for OpenCTM; paint it to see it.`);
    return;
  }
  try {
    const geo = new STLLoader().parse(S.bytes.buffer.slice(0));
    if (!geo.getAttribute('position')?.count) throw new Error('no triangles found in it');
    const mesh = new THREE.Mesh(geo, new THREE.MeshStandardMaterial({ color: PREVIEW, flatShading: true, side: THREE.DoubleSide, roughness: 0.7 }));
    root.add(mesh);
    S.preview = mesh;
    addEdges();
    frame(root);
    status(`${file.name}: ${geo.getAttribute('position').count / 3} triangles. Set the tolerances (or leave them empty: auto) and paint.`);
  } catch (err) {
    status(`${file.name}: no preview, it cannot be read as an STL (${err.message ?? err}). Painting may still read it.`, 'error');
  }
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
const drop = $('drop');
for (const t of ['dragenter', 'dragover']) drop.addEventListener(t, (e) => { e.preventDefault(); drop.classList.add('over'); });
for (const t of ['dragleave', 'drop']) drop.addEventListener(t, () => drop.classList.remove('over'));
drop.addEventListener('drop', (e) => { e.preventDefault(); e.stopPropagation(); opening(e.dataTransfer.files[0]); });
addEventListener('dragover', (e) => e.preventDefault());
addEventListener('drop', (e) => { e.preventDefault(); opening(e.dataTransfer.files[0]); });

// ── painting (in the worker) ────────────────────────────────────────────────
function stopWorker() {
  S.worker?.terminate();
  S.worker = null;
  $('cancel').disabled = true;
  $('paint').disabled = !S.bytes;
}
$('cancel').addEventListener('click', () => { stopWorker(); status('Cancelled.'); });
// the one-file page (web/build.sh's dist/untessellator.html) carries the module and the worker inside it
// (window.UNTESSELLATOR: the module in base64, the worker's source); served, the worker is worker.js beside the page
const ONE = window.UNTESSELLATOR ?? null;
let compiled = null;
function wasmModule() {
  if (!ONE) return Promise.resolve(null);
  compiled ??= WebAssembly.compile(Uint8Array.from(atob(ONE.wasm), (c) => c.charCodeAt(0)));
  return compiled;
}
function newWorker() {
  if (!ONE) return new Worker(new URL('worker.js', import.meta.url));
  return new Worker(URL.createObjectURL(new Blob([ONE.worker], { type: 'text/javascript' })));
}
// the painting on the page's own thread, when no worker can start (the page is still while it runs)
async function paintHere(module, bytes, tol, face) {
  if (!self.untessellatorPaint) {
    if (!ONE) throw new Error('no worker could start');
    (0, eval)(ONE.worker);
  }
  return self.untessellatorPaint(module, bytes, tol, face);
}
async function finish(out) {
  const { error, glb, report, info, secs } = out;
  if (error) { status(`Painting failed: ${error}`, 'error'); return; }
  S.report = report; S.info = info; S.secs = secs;
  await showPainting(glb);
  status(`Painted in ${secs.toFixed(1)} s.`);
}
$('paint').addEventListener('click', async () => {
  if (!S.bytes) return;
  const num = (id) => { const v = parseFloat($(id).value); return Number.isFinite(v) && v > 0 ? v : 0; };
  const tol = num('tol'), face = num('face');
  stopWorker();
  $('paint').disabled = true;
  const started = performance.now();
  status(`Painting ${S.file.name}…`, 'busy');
  let module;
  try { module = await wasmModule(); } catch (err) { stopWorker(); status(`The WebAssembly module did not load: ${err.message ?? err}`, 'error'); return; }
  const onThread = async () => {
    clearInterval(tick);
    stopWorker();
    $('paint').disabled = true;
    status(`Painting ${S.file.name} on the page's thread (no worker could start; the page is still until it ends)…`, 'busy');
    await new Promise((r) => setTimeout(r, 50));
    try { await finish(await paintHere(module, S.bytes.slice(), tol, face)); } catch (err) { status(`Painting failed: ${err.message ?? err}`, 'error'); }
    $('paint').disabled = false;
  };
  let worker;
  try { worker = newWorker(); } catch { onThread(); return; }
  S.worker = worker;
  $('cancel').disabled = false;
  var tick = setInterval(() => { if (S.worker === worker) status(`Painting ${S.file.name}… ${((performance.now() - started) / 1000).toFixed(0)} s`, 'busy'); }, 1000);
  let answered = false;
  worker.onmessage = async (e) => {
    answered = true;
    clearInterval(tick);
    if (S.worker !== worker) return;
    stopWorker();
    await finish(e.data);
  };
  // a worker that fails before it answers (refused on a page opened from disk): the page's own thread instead
  worker.onerror = (e) => { if (S.worker !== worker) return; if (!answered) { e.preventDefault?.(); onThread(); return; } clearInterval(tick); stopWorker(); status(`Painting failed: ${e.message}`, 'error'); };
  // a copy: the bytes stay here for the next painting
  worker.postMessage({ bytes: S.bytes.slice(), tol, face, module });
});

// ── the painting shown ──────────────────────────────────────────────────────
async function showPainting(glb) {
  const gltf = await new GLTFLoader().parseAsync(glb, '');
  clearRoot();
  S.preview = null; S.meshes = []; S.picked = null;
  const verdict = new Map(S.report.groups.map((g) => [g.id, g.deviation?.verdict ?? 'none']));
  gltf.scene.updateMatrixWorld(true);
  gltf.scene.traverse((o) => {
    if (!o.isMesh) return;
    const node = o.userData.group !== undefined ? o : o.parent;
    const data = { ...node.userData };
    const geo = o.geometry.clone().applyMatrix4(o.matrixWorld);
    const group = data.group ?? null;
    const mesh = new THREE.Mesh(geo, new THREE.MeshStandardMaterial({ flatShading: true, side: THREE.DoubleSide, roughness: 0.7, vertexColors: false }));
    mesh.userData = { group, type: data.type ?? 'unpainted', groupColor: o.material.color.clone(), verdict: group === null ? 'none' : verdict.get(group) ?? 'none', base: geo };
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
  frame(root);
  setModes(true);
  setMode(S.mode === 'mesh' ? 'group' : S.mode);
  summarize();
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

// the mesh's edges, drawn over it when asked
function addEdges() {
  const shown = $('edges').checked;
  const mat = new THREE.LineBasicMaterial({ color: 0x000000, transparent: true, opacity: 0.35 });
  for (const m of [...root.children]) {
    if (!m.isMesh) continue;
    const lines = new THREE.LineSegments(new THREE.WireframeGeometry(m.userData.base ?? m.geometry), mat);
    lines.visible = shown; lines.raycast = () => {}; lines.userData.edges = true;
    root.add(lines);
  }
  for (const m of root.children) if (m.isMesh) { m.material.polygonOffset = true; m.material.polygonOffsetFactor = 1; m.material.polygonOffsetUnits = 1; }
}
$('edges').addEventListener('change', (e) => { for (const o of root.children) if (o.userData.edges) o.visible = e.target.checked; });

// ── the views ───────────────────────────────────────────────────────────────
function setModes(painted) {
  for (const b of document.querySelectorAll('#modes button')) b.disabled = b.dataset.mode !== 'mesh' && !painted;
  if (!painted) setMode('mesh');
}
for (const b of document.querySelectorAll('#modes button')) b.addEventListener('click', () => setMode(b.dataset.mode));
function setMode(mode) {
  S.mode = mode;
  for (const b of document.querySelectorAll('#modes button')) b.setAttribute('aria-pressed', String(b.dataset.mode === mode));
  for (const m of S.meshes) {
    const u = m.userData, hi = S.picked !== null && u.group === S.picked;
    m.geometry = mode === 'face' && u.faceGeo ? u.faceGeo : u.base;
    const vc = mode === 'deviation' || mode === 'face';
    m.material.vertexColors = vc;
    m.material.color = vc ? new THREE.Color(0xffffff)
      : mode === 'type' ? typeColor(u.type)
      : mode === 'fit' ? new THREE.Color(VERDICTS[u.verdict]?.[0] ?? VERDICTS.none[0])
      : mode === 'mesh' ? PREVIEW.clone()
      : u.groupColor.clone();
    m.material.emissive = new THREE.Color(hi ? 0x333333 : 0x000000);
    m.material.needsUpdate = true;
  }
  legend();
}

function legend() {
  const el = $('legend'), r = S.report;
  if (!r || S.mode === 'mesh') { el.innerHTML = ''; return; }
  const sw = (c) => `<span class="sw" style="background:${c}"></span>`;
  const ramp = (from, unit, what) => `<div class="small">${what}</div><div class="ramp" style="background:linear-gradient(90deg,${HEAT_STOPS.join(',')})"></div>
    <div class="ramp-labels">${HEAT_STOPS.map((_, i) => `<span>1e${from + i}${unit}</span>`).join('')}</div>
    <div class="key">${sw('#6b6b6b')}<span>No surface</span><span></span></div>`;
  if (S.mode === 'group') el.innerHTML = `<div class="small">${r.groups.length} groups, each in a colour of its own. Click one for its surface.</div>`;
  else if (S.mode === 'type') {
    const n = { ...r.types, unpainted: r.unpainted };
    el.innerHTML = `<div class="key">${Object.keys(TYPE_RGB).map((t) => `${sw('#' + typeColor(t).getHexString(THREE.SRGBColorSpace))}<span>${t}</span><span>${n[t] ?? 0}</span>`).join('')}</div>`;
  } else if (S.mode === 'fit') {
    const count = {};
    for (const g of r.groups) count[g.deviation?.verdict ?? 'none'] = (count[g.deviation?.verdict ?? 'none'] ?? 0) + 1;
    el.innerHTML = `<div class="small">Each group by its farthest corner from its surface, against the bars (on: within ${fmt(r.deviation.onBar)} of the diagonal, doubtful: within ${fmt(r.deviation.offBar)}).</div>
      <div class="key">${Object.entries(VERDICTS).map(([k, [c, label]]) => `${sw(c)}<span>${label}</span><span>${count[k] ?? 0} groups</span>`).join('')}</div>`;
  } else if (S.mode === 'deviation') el.innerHTML = ramp(HEAT.deviation, '', "Each corner's distance from its group's surface, by the part's diagonal");
  else if (S.mode === 'face') el.innerHTML = ramp(HEAT.face, ' mm', "Distance from its group's surface at each facet's corners and edge midpoints (the facet split in four), in mm");
}

const fmt = (x) => (x === null || x === undefined || !Number.isFinite(+x) ? '–' : +x === 0 ? '0' : Math.abs(x) < 1e-3 || Math.abs(x) >= 1e5 ? (+x).toExponential(2) : (+x).toPrecision(4));
const pct = (x) => `${(100 * x).toFixed(1)}%`;

function summarize() {
  const r = S.report, i = S.info, d = r.deviation;
  const types = Object.entries(r.types).filter(([, n]) => n).map(([t, n]) => `${n} ${t}`).join(', ');
  $('used').innerHTML = `Used: point ${fmt(i.tol)} mm (${fmt(i.tolRel)} of the diagonal${i.tolGiven ? ', as given' : ', auto'}),
    face ${i.faceTol ? fmt(i.faceTol) + ' mm' : `each chord's sag${i.faceFloor ? ', at least ' + fmt(i.faceFloor) + ' mm' : ''}`}`;
  $('summary').innerHTML = `<table>
    <tr><td>Triangles</td><td>${r.triangles}</td></tr>
    <tr><td>Groups</td><td>${r.groups.length}${types ? ` (${types})` : ''}, ${r.unpainted} unpainted</td></tr>
    <tr><td>Outline</td><td>${fmt(r.outline.turns)} turns, perimeter ${fmt(r.outline.perimeter)}</td></tr>
    <tr><td>On surface</td><td>${pct(d.on)} of the area, doubtful ${pct(d.maybe)}, likely wrong ${pct(d.off)}, none ${pct(d.none)}</td></tr>
    <tr><td>Deviation</td><td>worst ${fmt(d.worstRel)}, RMS ${fmt(d.rmsRel)} of the diagonal (${fmt(r.diagonal)} mm)</td></tr>
    <tr><td>Time</td><td>${S.secs.toFixed(1)} s</td></tr></table>`;
}

// ── picking a group ─────────────────────────────────────────────────────────
const ray = new THREE.Raycaster(), ptr = new THREE.Vector2();
let down = null;
renderer.domElement.addEventListener('pointerdown', (e) => { down = [e.clientX, e.clientY]; });
renderer.domElement.addEventListener('pointerup', (e) => {
  if (!down || Math.hypot(e.clientX - down[0], e.clientY - down[1]) > 4 || !S.report) return;
  const r = renderer.domElement.getBoundingClientRect();
  ptr.set(((e.clientX - r.left) / r.width) * 2 - 1, -((e.clientY - r.top) / r.height) * 2 + 1);
  ray.setFromCamera(ptr, camera);
  const hit = ray.intersectObjects(S.meshes, false)[0];
  const g = hit?.object.userData.group ?? null;
  S.picked = g === S.picked ? null : g;
  setMode(S.mode);
  showPicked();
});
function showPicked() {
  const el = $('picked');
  const g = S.picked === null ? null : S.report.groups.find((x) => x.id === S.picked);
  if (!g) { el.innerHTML = ''; return; }
  const surf = g.surface ? Object.entries(g.surface).filter(([k]) => k !== 'type').map(([k, v]) => `${k} ${Array.isArray(v) ? `(${v.map(fmt).join(', ')})` : fmt(v)}`).join('<br>') : 'none';
  const d = g.deviation ?? {};
  el.innerHTML = `<b>${g.name}</b> · ${g.type ?? 'no surface'} · ${g.triangles} triangles, area ${fmt(g.area)}<br>
    ${surf}<br>deviation: ${VERDICTS[d.verdict]?.[1] ?? '–'}, worst ${fmt(d.max)}, RMS ${fmt(d.rms)}${d.tol ? `, its tolerance ${fmt(d.tol)}` : ''}`;
}

// started: the status says so (until now it read "Starting…", from the page)
status('Ready: open an STL or OpenCTM file.');
