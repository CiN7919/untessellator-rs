// The Edit state: a painting made or changed by hand, with a dashboard of its own beside the Surfaces and B-rep ones.
// The editing is the module's (web/wasm/src/edit.rs), in the instance that keeps the painting shown (the worker that
// painted, or the page's own thread), or, with only a file open, in a new one that opens it and keeps the painting
// made. While editing, the page draws one mesh of the input, each facet coloured by its region as the bar's colouring
// says, the facets each operation changed coloured again. Leaving applies the edits: the painting edited becomes the
// painting shown and kept, as a painting does (app.js's finish), so the report, the colourings, Surfaces, B-rep and
// STEP take it. Taken from app.js as brep.js is: `editState(deps)` gives the state, app.js calls it where the page
// changes. Its dashboard's Remove demoted faces unpaints the faces the painting's solid demoted to facets (B-rep's row
// "faces demoted to facets"), the solid built first when it is not (app.js's solidBuild, the one STEP and B-rep use);
// its Paint the rest paints the facets no region holds as the bar's Paint paints a part (the NG loop, whatever the
// Pipeline select says), the regions there kept as they are, one step to undo; Paint extrusions and Paint patches beside it
// paint only the linear extrusions or the freeform faces read among those facets, and leave the others.
// Its tool Add patch lights the space under the pointer a patch would take (bounded by creases and the seams drawn),
// and a click fits a patch, a B-spline surface, to it (web/wasm/src/patch.rs through edit.rs): a region like any
// other, but the page cannot measure from a patch's numbers, so the module gives its facets' distances (`dist`).
// The arrow on its button opens a list, Patch or Extrusion: what the tool adds (`make`), a linear extrusion fitted to the
// same space instead.
// Its tool Select keeps a selection of regions (a click, Shift or Ctrl to add or take out), lit over the part; the
// right-click menu on several merges them into one (fitted by Auto), fits them all as one kind, or removes them, each
// one step (edit_merge, edit_retype_listed, edit_remove_listed).
// A patch region's menu offers Edit patch: the Patch mode, its dashboard in Edit's place ("Patch N"), where U and V
// curves are drawn on the patch's facets as Barriers draws seams (lines.js's tools; the patch's facets read alone, so a
// curve is tracked to the patch's border). Each change sends the curves to the module (edit_patch_guides through the
// worker), which fits the patch again with each a line of one parameter (a U curve one of v, a V curve one of u) and
// says which it followed; one step of Edit's to undo. Its surface, control net and knot lines are drawn over the part
// as Surfaces draws a patch (app.js's drawPatch, from edit_patch_drawn). Done or Escape goes back to Edit.
// A linear extrusion's menu offers Edit extrusion: the same mode without U curves and the automatic layout, its V curves
// called sweep lines: lines along the sweep, which fix its direction (RFC 0007).
import * as THREE from 'three';

const NONE = 0xffffffff;
// the kinds by their numbers in the module's calls (0: Auto; 6 a patch and 7 a linear extrusion, which Auto never chooses)
const KINDS = ['auto', 'plane', 'cylinder', 'cone', 'sphere', 'torus', 'patch', 'extrusion'];
// a region on a B-spline surface, which the page cannot measure from: a patch, or a linear extrusion (one straight along a direction)
const splined = (kind) => kind === 'patch' || kind === 'extrusion';
// a patch's fit against the painting's tolerance (lines.js, fitShade): what the badge says, and its tooltip
const SHADE_NAME = { fits: 'fits', below: 'finer than asked', above: 'past the tolerance' };
const SHADE_TITLE = {
  fits: 'Green: the patch holds its vertices within the painting\'s tolerance.',
  below: 'Blue: the patch is more than twice finer than the painting\'s tolerance asks; a coarser net may do.',
  above: 'Yellow to red: the vertices lie past the painting\'s tolerance, red at four times it or more.',
};
// the dashboard's icons: lines.js's, which the Barriers state draws with too
const TOOLS = {
  select: 'Nothing is painted here: drag to orbit, click a region to select it and read what it is; Shift or Ctrl with the click adds it to the selection or takes it out. Right-click a selected region for the menu: of several, merge them into one, change the type of all, or remove them (Delete too). Escape, or a click off the regions, selects none.',
  bucket: 'Click an unpainted facet: one walk over the unpainted facets makes it a region. Right-click a region for its menu.',
  brush: 'Drag on the part to paint: pressed on a region it grows, on unpainted facets (or with Shift) a new region. [ and ] size the brush. Right-drag orbits, middle-drag pans; with Space held the left drag orbits.',
  eraser: 'Drag on the part to unpaint. [ and ] size the eraser. Right-drag orbits, middle-drag pans; with Space held the left drag orbits.',
  wipe: 'Click a region to remove it whole; drag on, and each region the pointer crosses goes. Right-drag orbits, middle-drag pans; with Space held the left drag orbits.',
  patch: 'Point at the part: the space a patch would take is lit, up to the creases, the seams drawn in Barriers and the painted regions\' borders. Click to fit a patch (a B-spline surface) to it: a new region. On a painted region the space is within that region, and the patch takes its place. Right-click a region for its menu.',
  extrusion: 'Point at the part: the space an extrusion would take is lit, up to the creases, the seams drawn in Barriers and the painted regions\' borders. Click to fit an extrusion (a profile swept straight along one direction, which is found) to it: a new region. On a painted region the space is within that region, and the extrusion takes its place. A flat space takes none. Right-click a region for its menu.',
};
// the buttons that paint the unpainted facets, in the order to use them: the two that read one kind of face among them,
// then the one that paints all that is left. `title`: with `n` facets unpainted
const FILLS = {
  extrusions: { kind: 'editPaintExtrusions', icon: 'extrusion', label: 'Paint extrusions', wait: 'Looking for extrusions…',
    title: (n) => `Find the linear extrusions among the ${n} unpainted facets (a gear's flanks, a cam, a moulding) and paint each as one region. The regions there and all other facets stay as they are. Found only where the mesh's vertices lie on the face to the file's precision, as a CAD program's do.` },
  patches: { kind: 'editPaintPatches', icon: 'patch', label: 'Paint patches', wait: 'Looking for patches…',
    title: (n) => `Find the freeform faces among the ${n} unpainted facets, those bent both ways, and paint each as one patch (a B-spline surface). The regions there and all other facets stay as they are.` },
  rest: { kind: 'editPaintRest', icon: 'rest', label: 'Paint the rest', wait: 'Painting the rest…',
    title: (n) => `Paint the ${n} unpainted facets as Paint paints a part, the regions there kept as they are: none fitted again, no facet of theirs taken. The NG loop, its walks the Bucket's (stopped at the seams drawn), whatever the Pipeline select says.` },
};
// what the tool Add patch adds, in the list its button opens
const MAKES = { patch: 'a free-form B-spline surface', extrusion: 'a profile swept straight along one direction, which is found' };
// a patch's facets: the place of each of the page's twelve Face distance points (a, ab, ca, ab, b, bc, ca, bc, c, ab,
// bc, ca) among the module's six distances a facet (corners 0, 1, 2, then the middles of sides 0-1, 1-2, 2-0)
const PATCH_AT = [0, 3, 5, 3, 1, 4, 5, 4, 2, 3, 4, 5];
// the brush's radius in pixels on the screen, by the slider (0 to 1000): logarithmic, 3 to 300. The same at any zoom:
// zoomed in, the brush takes less of the part
const SLIDE = { from: Math.log10(3), to: Math.log10(300), steps: 1000 };

// the signed distance of (x, y, z) from surface s ({ kind, p, cos, sin }: surface.rs's Surface::distance, as the
// debugger measures)
export function surfDist(s, x, y, z) {
  const p = s.p;
  switch (s.kind) {
    case 'plane': return (x - p[0]) * p[3] + (y - p[1]) * p[4] + (z - p[2]) * p[5];
    case 'sphere': return Math.hypot(x - p[0], y - p[1], z - p[2]) - p[3];
    default: {
      const dx = x - p[3], dy = y - p[4], dz = z - p[5], t = dx * p[0] + dy * p[1] + dz * p[2];
      const rx = dx - t * p[0], ry = dy - t * p[1], rz = dz - t * p[2], r = Math.hypot(rx, ry, rz);
      if (s.kind === 'cylinder') return r - p[6];
      if (s.kind === 'cone') return r * s.cos - t * s.sin;
      if (r < 1e-12) return Math.hypot(t, p[6]) - p[7];
      return Math.hypot(dx - (p[6] * rx) / r, dy - (p[6] * ry) / r, dz - (p[6] * rz) / r) - p[7];
    }
  }
}
// a surface as surfDist measures from it: the module's numbers (`p`) of a kind
export const surfOf = (kind, p) => (kind ? { kind, p, cos: Math.cos(p[6]), sin: Math.sin(p[6]) } : null);
// a patch as colourFacet reads it: no numbers to measure from, but each facet's six distances from it as the module
// measured them (`dist`, six a facet by its number: corners 0, 1, 2, then its sides' middles; NaN where not known)
export const patchOf = (dist) => ({ kind: 'patch', dist });

// facet `f`'s colours in `c.colors` as the colouring `c.view` asks (Plain, Group, Type, Deviation, Face distance): its
// three corners, or under Face distance its twelve (the facet split in four through its edges' midpoints, as
// splitGeometry makes it). `s` its region's surface (surfOf, or patchOf; null: none yet), `held` whether a region holds it, `col`
// its region's own colour (Group). The facets no region holds in the preview's grey. For manual painting and Edit
// alike; `c`: { view, pos (the facets' corners, three a facet), colors, diag (the part's diagonal), tmp (a Color),
// PREVIEW, NO_SURFACE, typeColor, heatAt, HEAT }
export function colourFacet(c, f, s, held, col) {
  const { view, pos, colors } = c, per = view === 'face' ? 12 : 3;
  const flat = (k) => { for (let q = 0; q < per; q++) colors.setXYZ(per * f + q, k.r, k.g, k.b); };
  if (view === 'mesh') { flat(c.PREVIEW); return; }
  if (view === 'type') { flat(s ? c.typeColor(s.kind) : c.PREVIEW); return; }
  if (view !== 'deviation' && view !== 'face') { flat(held && col ? col : c.PREVIEW); return; }
  if (!s) { flat(held ? c.NO_SURFACE : c.PREVIEW); return; }
  const corner = (k) => [pos.getX(3 * f + k), pos.getY(3 * f + k), pos.getZ(3 * f + k)];
  const tmp = c.tmp;
  // a patch's distances as the module measured them (NaN: not known, coloured as no surface)
  const patch = s.kind === 'patch' ? (q) => s.dist?.[6 * f + q] ?? NaN : null;
  const known = (d, k) => { if (Number.isFinite(d)) return true; colors.setXYZ(k, c.NO_SURFACE.r, c.NO_SURFACE.g, c.NO_SURFACE.b); return false; };
  if (view === 'deviation') {
    for (let k = 0; k < 3; k++) {
      const d = Math.abs(patch ? patch(k) : surfDist(s, ...corner(k)));
      if (!known(d, 3 * f + k)) continue;
      c.heatAt(d > 0 ? Math.max(-12, Math.log10(d / c.diag)) : -12, c.HEAT.deviation, tmp);
      colors.setXYZ(3 * f + k, tmp.r, tmp.g, tmp.b);
    }
    return;
  }
  if (patch) {
    for (let q = 0; q < 12; q++) {
      const d = patch(PATCH_AT[q]);
      if (!known(d, 12 * f + q)) continue;
      c.heatAt(Math.log10(Math.max(Math.abs(d), 1e-30)), c.HEAT.face, tmp);
      colors.setXYZ(12 * f + q, tmp.r, tmp.g, tmp.b);
    }
    return;
  }
  const [a, b, e] = [0, 1, 2].map(corner), mid = (u, v) => [(u[0] + v[0]) / 2, (u[1] + v[1]) / 2, (u[2] + v[2]) / 2];
  const at = [a, mid(a, b), mid(e, a), mid(a, b), b, mid(b, e), mid(e, a), mid(b, e), e, mid(a, b), mid(b, e), mid(e, a)];
  for (let q = 0; q < 12; q++) {
    c.heatAt(Math.log10(Math.max(Math.abs(surfDist(s, ...at[q])), 1e-30)), c.HEAT.face, tmp);
    colors.setXYZ(12 * f + q, tmp.r, tmp.g, tmp.b);
  }
}
// the Face distance view's geometry of facets `pos` (three corners a facet): each facet split in four through its edges'
// midpoints, twelve corners, with a colour each
export function splitGeometry(pos) {
  const n = pos.count / 3, P = new Float32Array(n * 36), v = (f, k) => new THREE.Vector3().fromBufferAttribute(pos, 3 * f + k);
  let w = 0;
  for (let f = 0; f < n; f++) {
    const a = v(f, 0), b = v(f, 1), c = v(f, 2), ab = a.clone().lerp(b, 0.5), bc = b.clone().lerp(c, 0.5), ca = c.clone().lerp(a, 0.5);
    for (const q of [a, ab, ca, ab, b, bc, ca, bc, c, ab, bc, ca]) { q.toArray(P, w); w += 3; }
  }
  const geo = new THREE.BufferGeometry();
  geo.setAttribute('position', new THREE.BufferAttribute(P, 3));
  geo.setAttribute('color', new THREE.BufferAttribute(new Float32Array(n * 36), 3));
  geo.computeVertexNormals();
  return geo;
}

export function editState(d) {
  const { $, S, scene, root, camera, renderer, pixelAt, keptRun, newWorker, wasmModule, ONE, solidKeep, solidAgain, solidBuild, finish, status, escHtml, fmt, lab,
    facetsGeometry, groupColorOf, planeColor, typeColor, heatAt, HEAT, PREVIEW, NO_SURFACE, fieldNum, flowAsked, meetLeave, brep, debugApplies, setMode, barState, seamPairs, seamsShown, edgeLook, borderLines,
    seam, curve, lines, wideSegments, wideLines, DISC, navKey, partSize, drawPatch, SURFACE_MAT, KNOT_COLOURS, edited = () => {} } = d;
  // the left button given to the view (Alt, or Space held: app.js): no tool takes its press or its click
  const navOn = (e) => e.altKey || navKey();
  const group = new THREE.Group();
  group.visible = false;
  scene.add(group);
  // `on`: the state entered; `k`: the instance the editing is in (the painting kept's, or one of its own from the
  // input: `from`); `owner`: each facet's region (NONE unpainted); `regions`: each region's record by its number;
  // `tool`, `kind` (a new region's, 0 Auto), `slide` (the brush's size); `said`: the last thing said; `stroke`: the
  // brush's stroke under way; `busy`: an operation waiting for its answer; `building`: the solid being built for Remove
  // demoted faces (busy meanwhile); `painting`: which of FILLS waits for its answer (null: none); `dist`: each facet's six distances from its patch (patchOf), as last given;
  // `space`: the space Add patch lights ({ facets (a Set), mesh }), `hover` its requests (`at` the facet under the
  // pointer, `want` the one to ask for next, `asking` a request under way); `sel`: the regions selected (the Select
  // tool's; none with another tool), `selMesh` what shows them (selDraw); `seams`: the seams drawn in Barriers shown
  // (the dashboard's box), `make` what the tool Add patch adds (MAKES), `makeMenu` its list open, `seamCount` how many there are, `seamMesh` their lines (seamDraw)
  const E = { on: false, k: null, from: null, n: 0, owner: null, regions: new Map(), tool: 'bucket', make: 'patch', makeMenu: false, kind: 0, slide: Math.round(SLIDE.steps * (Math.log10(15) - SLIDE.from) / (SLIDE.to - SLIDE.from)),
    said: '', error: false, building: false, painting: null, count: 0, unpainted: 0, undo: 0, redo: 0, changed: false, stroke: null, rays: [], busy: 0, gen: 0, whole: null, opening: false, leaving: null, geo: null, faceGeo: null, mesh: null, pick: null, ring: null, edges: null, times: [], dist: null, space: null, hover: { at: null, want: null, asking: false }, sel: new Set(), selMesh: null, seams: true, seamCount: 0, seamMesh: null, borderMesh: null, sides: null };
  // the state, for the page's walk-throughs
  window.untessellatorEdit = E;
  const panel = $('editPanel'), menu = $('editMenu'), icon = lines.icon;
  const diag = () => E.geo?.boundingBox?.getSize(new THREE.Vector3()).length() || 1;
  const radiusPx = () => Math.pow(10, SLIDE.from + (SLIDE.to - SLIDE.from) * E.slide / SLIDE.steps);
  // the brush's radius on the part at `point`: as long as its pixels are at that depth now
  const radiusAt = (point) => radiusPx() * pixelAt(Math.max(0, point.clone().sub(camera.position).dot(camera.getWorldDirection(new THREE.Vector3()))),
    camera.fov, renderer.domElement.clientHeight);

  // ── the module ───────────────────────────────────────────────────────────
  // one request to the instance editing (one after the other: keptRun's queue), counted while it waits
  // (an editing let go with a request unanswered, its instance ended, leaves none waiting in the next: `gen`)
  function run(msg) {
    const gen = E.gen, done = () => { if (E.gen === gen) E.busy--; };
    E.busy++;
    return keptRun(E.k, msg).then((out) => { done(); return out; }, (err) => { done(); return { error: String(err?.message ?? err) }; });
  }
  // an answer taken in: the facets it changed and the regions it said, coloured again; what it said, in the dashboard
  // (`first`: the editing's opening, which changes nothing)
  function take(out, quiet = false, first = false) {
    if (out.error) { say(out.error, true); return false; }
    const i = out.info, ch = new Uint32Array(out.changes ?? new ArrayBuffer(0)), touched = new Set();
    // a facet that changed region: its distances from a patch no more known, until the answer gives them
    for (let j = 0; j + 1 < ch.length; j += 2) { if (E.owner[ch[j]] !== ch[j + 1]) E.dist.fill(NaN, 6 * ch[j], 6 * ch[j] + 6); E.owner[ch[j]] = ch[j + 1]; touched.add(ch[j]); }
    // the facets of each patch region the answer said: their distances from it (28 bytes a facet: its number, six f32)
    const dist = new DataView(out.dist ?? new ArrayBuffer(0));
    for (let o = 0; o + 28 <= dist.byteLength; o += 28) {
      const f = dist.getUint32(o, true);
      if (f >= E.n) continue;
      for (let q = 0; q < 6; q++) E.dist[6 * f + q] = dist.getFloat32(o + 4 + 4 * q, true);
      touched.add(f);
    }
    // the regions whose surface changed: all their facets coloured again (their kind, their distances)
    const resurfaced = new Set();
    for (const r of i.regions ?? []) {
      const old = E.regions.get(r.region);
      if (!old || old.kind !== r.kind || String(old.p) !== String(r.p)) resurfaced.add(r.region);
      E.regions.set(r.region, { ...r, s: splined(r.kind) ? patchOf(E.dist) : surfOf(r.kind, r.p), col: old?.col ?? (r.group != null ? groupColorOf(r.group) : planeColor(r.region)) });
    }
    for (const r of i.gone ?? []) E.regions.delete(r);
    if (resurfaced.size && S.mode !== 'mesh' && S.mode !== 'group') for (let f = 0; f < E.n; f++) if (resurfaced.has(E.owner[f])) touched.add(f);
    for (const k of ['count', 'unpainted', 'undo', 'redo']) if (i[k] != null) E[k] = i[k];
    if (i.changed != null) { E.changed = i.changed; if (!first) edited(); }
    recolour(touched);
    // the space lit ends at the regions' borders as they were: asked again as the pointer moves
    if (touched.size) unlight();
    if (touched.size) borderAsk();
    // the selection: the regions of it still there, their facets as they are now
    if (E.sel.size) selDraw();
    // the Patch mode's patch: its curves and its drawing as the module has them now (after an undo, say)
    if (P.on) patchSync();
    // a patch refused: said as a refusal, nothing changed
    if (!quiet && i.said) say(i.said, i.refused != null);
    else render();
    return true;
  }
  // said in the dashboard shown (Edit's, or the Patch mode's)
  function say(text, error) { if (P.on) { P.said = text; P.error = error; } else { E.said = text; E.error = error; } render(); }

  // ── drawing ──────────────────────────────────────────────────────────────
  // the input's facets, each its colour, the facets' edges as the Edges toggle says, the brush's ring
  function build() {
    E.geo = facetsGeometry();
    E.geo.computeBoundingBox();
    const n = E.geo.getAttribute('position').count / 3;
    E.n = n;
    E.geo.setAttribute('color', new THREE.BufferAttribute(new Float32Array(9 * n), 3));
    E.mesh = new THREE.Mesh(E.geo, new THREE.MeshStandardMaterial({ vertexColors: true, flatShading: true, side: THREE.DoubleSide, roughness: 0.7, polygonOffset: true, polygonOffsetFactor: 1, polygonOffsetUnits: 1 }));
    E.mesh.raycast = () => {};
    // drawn: its colours are on the screen as they were then
    E.mesh.onAfterRender = () => { if (E.whole === E.mesh?.geometry.getAttribute('color')) E.whole = null; };
    // picked on the facets as read (the split ones of Face distance are four a facet)
    E.pick = new THREE.Mesh(E.geo);
    E.edges = new THREE.LineSegments(new THREE.WireframeGeometry(E.geo), new THREE.LineBasicMaterial({ color: 0x000000, transparent: true, opacity: 0.35 }));
    // shown as the Edges button says (app.js, edgeLook; a press there finds them by `userData.edges`)
    E.edges.userData.edges = true; edgeLook(E.edges); E.edges.raycast = () => {};
    E.ring = new THREE.Mesh(new THREE.RingGeometry(0.92, 1, 64), new THREE.MeshBasicMaterial({ color: 0xffffff, side: THREE.DoubleSide, depthTest: false, transparent: true, opacity: 0.9 }));
    const halo = new THREE.Mesh(new THREE.RingGeometry(1, 1.06, 64), new THREE.MeshBasicMaterial({ color: 0x000000, side: THREE.DoubleSide, depthTest: false, transparent: true, opacity: 0.6 }));
    E.ring.add(halo);
    E.ring.renderOrder = halo.renderOrder = 998;
    E.ring.visible = false; E.ring.raycast = () => {}; halo.raycast = () => {};
    group.add(E.mesh, E.edges, E.ring);
    seamDraw();
    E.owner = new Uint32Array(n).fill(NONE);
    E.dist = new Float32Array(6 * n).fill(NaN);
  }
  // the seams drawn in Barriers, looking as they do there: the tools' walks stop at them. Drawn once an editing (they
  // change in the Barriers state alone, and entering it leaves this one); with what is half transparent, over the
  // selection's tint and outline and under a patch's curves
  function seamDraw() {
    const s = seamsShown();
    E.seamCount = s?.count ?? 0;
    if (!s?.pos.length) return;
    E.seamMesh = new THREE.Group();
    E.seamMesh.visible = E.seams;
    E.seamMesh.add(wideSegments(s.pos, new THREE.Color(0x000000), s.look.halo, 6), wideSegments(s.pos, new THREE.Color(s.look.color), s.look.core, 7));
    for (const c of E.seamMesh.children) c.material.transparent = true;
    group.add(E.seamMesh);
  }
  // the regions' borders as the Regions toggle says (app.js, borderLines), under the selection's outline (selDraw)
  // (`borderMesh`; `sides`: the mesh's edges, read once an editing, when first shown)
  function borderDraw() {
    borderDrop();
    if (!E.geo || !$('borders').checked) return;
    E.sides ??= seam.readMesh(E.geo.getAttribute('position').array);
    const seg = seam.regionBorders(E.sides, E.owner, NONE);
    if (!seg.length) return;
    E.borderMesh = new THREE.Group();
    E.borderMesh.add(...borderLines(seg));
    group.add(E.borderMesh);
  }
  function borderDrop() {
    if (!E.borderMesh) return;
    for (const c of E.borderMesh.children) { wideLines.delete(c.userData.wide); c.geometry.dispose(); c.material.dispose(); }
    group.remove(E.borderMesh);
    E.borderMesh = null;
  }
  // drawn again with the next frame: a stroke's answers may come several a frame
  let borderDue = false;
  function borderAsk() {
    if (borderDue || !$('borders').checked) return;
    borderDue = true;
    requestAnimationFrame(() => { borderDue = false; borderDraw(); });
  }
  function unbuild() {
    selDrop();
    borderDrop();
    for (const c of E.seamMesh?.children ?? []) wideLines.delete(c.userData.wide);
    group.traverse((o) => { o.geometry?.dispose(); if (o.material) [].concat(o.material).forEach((m) => m.dispose()); });
    group.clear();
    E.faceGeo?.dispose();
    Object.assign(E, { geo: null, faceGeo: null, mesh: null, pick: null, ring: null, edges: null, owner: null, whole: null, dist: null, space: null, hover: { at: null, want: null, asking: false }, selMesh: null, seamMesh: null, seamCount: 0, vid: null, sides: null });
    E.regions = new Map();
    E.sel = new Set();
  }
  // the facets `which` coloured again (all: null), as the bar's colouring says
  function recolour(which = null) {
    if (!E.mesh) return;
    const view = S.mode;
    if (view === 'face' && !E.faceGeo) { E.faceGeo = splitGeometry(E.geo.getAttribute('position')); which = null; }
    const geo = view === 'face' ? E.faceGeo : E.geo;
    if (E.mesh.geometry !== geo) { E.mesh.geometry = geo; which = null; }
    if (E.view !== view) { E.view = view; which = null; }
    const colors = geo.getAttribute('color');
    const c = { view, pos: E.geo.getAttribute('position'), colors, diag: diag(), tmp: new THREE.Color(), PREVIEW, NO_SURFACE, typeColor: kindColour, heatAt, HEAT };
    const one = (f) => { const r = E.regions.get(E.owner[f]); colourFacet(c, f, r?.s ?? null, !!r, r?.col); };
    const per = (view === 'face' ? 12 : 3) * 3;
    if (which === null) {
      for (let f = 0; f < E.n; f++) one(f);
      // the whole of it sent to the screen: no range narrows that until it is drawn (`whole`)
      colors.clearUpdateRanges?.();
      E.whole = colors;
    } else {
      if (!which.size) return;
      let lo = Infinity, hi = -1;
      for (const f of which) { one(f); if (f < lo) lo = f; if (f > hi) hi = f; }
      // only the facets changed sent to the screen again, with the ranges still waiting (two answers may come between
      // two frames; the renderer lets the ranges go once sent)
      if (E.whole !== colors) colors.addUpdateRange?.(lo * per, (hi - lo + 1) * per);
    }
    colors.needsUpdate = true;
  }
  const kinds = new Map();
  const kindColour = (k) => { if (!kinds.has(k)) kinds.set(k, typeColor(k)); return kinds.get(k); };

  // ── the dashboard ────────────────────────────────────────────────────────
  const name = (r) => { const v = E.regions.get(r), k = v?.kind ?? 'region'; return `${k[0].toUpperCase()}${k.slice(1)} ${r + 1}`; };
  function render() {
    if (!E.on) { panel.hidden = true; return; }
    panel.hidden = false;
    if (P.on) { renderPatch(); return; }
    const tool = (t, label, title, look = t) => `<button data-tool="${t}" data-makes="${look}" aria-pressed="${E.tool === t}" title="${title}">${icon(look)}<span>${label}</span></button>`;
    const adds = `<div class="edit-split">${tool('patch', `Add ${E.make}`, `Add ${E.make}: the space under the pointer, up to the creases, the seams drawn and the painted regions, is lit; a click fits ${E.make === 'patch' ? 'a patch' : 'an extrusion'} (${MAKES[E.make]}) to it`, E.make)}<button class="edit-more" data-makemenu aria-haspopup="menu" aria-expanded="${E.makeMenu}" aria-label="Add patch or extrusion" title="Choose what is added: a patch or an extrusion">${icon('more')}</button>${E.makeMenu
      ? `<div class="edit-makes" role="menu">${Object.keys(MAKES).map((m) => `<button role="menuitemradio" data-make="${m}" aria-checked="${E.make === m}" title="${MAKES[m][0].toUpperCase()}${MAKES[m].slice(1)}">${icon(m)}<span>${m[0].toUpperCase()}${m.slice(1)}</span></button>`).join('')}</div>` : ''}</div>`;
    const wait = E.opening ? 'Opening…' : E.leaving ? 'Applying the edits…' : E.building ? 'Building the solid, to find the faces it demotes…' : E.painting ? FILLS[E.painting].wait : '';
    panel.innerHTML = `<div class="dash-title"><b>Edit</b><span class="count">${E.opening ? '' : `${E.count} regions, ${E.unpainted} unpainted`}</span><button class="close" data-close title="Leave Edit: the edits applied, the painting edited shown">×</button></div>
      <div class="edit-toolgrid" role="group" aria-label="Tool">${tool('select', 'Select', 'Select: the mouse paints nothing; a drag orbits, a click selects a region (Shift or Ctrl: several); the right-click menu merges, retypes or removes those selected')}${tool('bucket', 'Bucket', 'Bucket: click an unpainted facet, one walk makes a region')}${tool('brush', 'Brush', 'Brush: drag on the part to paint')}${tool('eraser', 'Eraser', 'Eraser: drag on the part to unpaint')}${tool('wipe', 'Region eraser', 'Region eraser: click a region to remove it whole (the right-click menu\'s Remove region); drag to remove each region the pointer crosses')}${adds}</div>
      <div class="edit-hint">${TOOLS[E.tool === 'patch' ? E.make : E.tool]}</div>
      <div class="dash-row"><label title="A brushed new region's kind: Auto reads it from the facets (the NG walk on them alone); Patch fits a B-spline surface to them; Extrusion a profile swept straight along one direction, which is found">New region <select data-kind>${KINDS.map((k, i) => `<option value="${i}"${i === E.kind ? ' selected' : ''}>${k[0].toUpperCase()}${k.slice(1)}</option>`).join('')}</select></label></div>
      <div class="dash-row${E.tool === 'brush' || E.tool === 'eraser' ? '' : ' edit-idle'}"><label class="edit-size" title="The brush's and the eraser's radius on the screen, in pixels, the same at any zoom: zoom in to paint finer ([ and ] too)">Size <input type="range" data-size min="0" max="${SLIDE.steps}" value="${E.slide}"></label><span class="n">${Math.round(radiusPx())} px</span></div>${E.seamCount ? `
      <div class="dash-row"><label title="The seams drawn in Barriers, shown over the part: Bucket, Paint the rest and Add patch stop at them"><input type="checkbox" data-seams${E.seams ? ' checked' : ''}> Barriers</label><span class="n">${E.seamCount} seam${E.seamCount === 1 ? '' : 's'}</span></div>` : ''}
      <div class="edit-actions"><button data-undo title="Undo (Ctrl+Z)"${E.undo ? '' : ' disabled'}>${icon('undo')}<span>Undo</span></button><button data-redo title="Redo (Ctrl+Shift+Z)"${E.redo ? '' : ' disabled'}>${icon('redo')}<span>Redo</span></button></div>
      <div class="edit-fill" role="group" aria-labelledby="editFillHead"><div class="edit-fill-head" id="editFillHead"></div>${Object.entries(FILLS).map(([k, f]) => `<button data-fill="${k}">${icon(f.icon)}<span>${f.label}</span></button>`).join('')}</div>
      <div class="edit-actions"><button data-demoted>${icon('demoted')}<span>Remove demoted faces</span></button><button class="danger" data-clear title="Unpaint every facet (undoable)"${E.count ? '' : ' disabled'}>${icon('clear')}<span>Clear all</span></button><button class="danger" data-discard title="Back to the painting as it was on entering Edit (undoable)"${E.changed ? '' : ' disabled'}>${icon('discard')}<span>Discard edits</span></button></div>
      <div class="edit-said${E.error ? ' error' : ''}">${escHtml(wait || E.said || (E.changed ? 'Edited: leaving applies the edits.' : 'Nothing changed yet.'))}</div>`;
    demotedButton();
    fillButtons();
  }
  // the buttons that paint the unpainted facets: whether they are offered and why not (the line over them, their titles),
  // the one that works marked
  function fillButtons() {
    const head = panel.querySelector('.edit-fill-head');
    if (!head) return;
    const n = E.unpainted, none = !E.opening && !n;
    const why = E.opening ? 'opening…' : E.painting ? FILLS[E.painting].wait : none ? 'every facet is painted. Erase or remove a region first' : null;
    head.textContent = none ? 'Every facet is painted: erase or remove a region to paint it again' : 'Paint the unpainted facets';
    for (const b of panel.querySelectorAll('[data-fill]')) {
      const f = FILLS[b.dataset.fill];
      b.disabled = why !== null;
      b.classList.toggle('working', E.painting === b.dataset.fill);
      b.title = why !== null ? `${f.label}: ${why}` : `${f.title(n)} One step to undo; it cannot be cancelled while it runs`;
    }
  }
  // Remove demoted faces: its label (the count once the solid is known), whether it is offered and why not (its title)
  const ROW = 'Check\'s row "faces demoted to facets"';
  function demotedButton() {
    const b = panel.querySelector('[data-demoted]');
    if (!b) return;
    const k = E.k, n = k?.built?.info?.demoted;
    const why = E.from === 'input' ? 'painting from nothing: there is no solid, so no face demoted'
      : !k ? 'no painting kept'
      : k.refused ? `the mesh is no solid (${k.refused}), so no face demoted`
      : n === 0 ? `the solid demoted no face (${ROW} is empty)`
      : E.building ? 'the solid is being built…'
      : null;
    b.disabled = why !== null || E.opening;
    b.lastElementChild.textContent = n > 0 ? `Remove demoted faces (${n})` : 'Remove demoted faces';
    b.title = why !== null ? `Remove demoted faces: ${why}`
      : `Unpaint the ${n > 0 ? `${n} ` : ''}faces the solid demoted to facets (${ROW}): faces on a surface whose neighbours' surfaces do not meet near the mesh, or that the B-rep check gave up for a defect the STEP file's checks found at them. Each region that loses facets is fitted again, one left with none goes; a face whose region was changed since entering Edit is left. One step to undo; then repaint them with Bucket or Brush`
        + (k.built ? '' : k.building ? '. The solid is being built: a click waits for it' : '. The solid is not built yet: a click builds it first (as Export and Check do)');
  }
  function toolTo(t) {
    E.tool = t; wiping = false;
    if (t !== 'select') unselect();
    if (E.ring) E.ring.visible = false;
    if (t !== 'patch') unlight();
    render();
  }
  // the list of what Add patch adds, opened (its entry chosen focused) or closed; a press anywhere else closes it, the
  // arrow keys go through it
  function makeMenu(open) {
    E.makeMenu = open;
    render();
    panel.querySelector(open ? '.edit-makes [aria-checked="true"]' : '[data-makemenu]')?.focus();
  }
  addEventListener('pointerdown', (e) => {
    if (!E.makeMenu || e.target.closest?.('.edit-makes, [data-makemenu]')) return;
    // the list alone goes: the dashboard drawn again here would take the button pressed from under its click
    E.makeMenu = false;
    panel.querySelector('.edit-makes')?.remove();
    panel.querySelector('[data-makemenu]')?.setAttribute('aria-expanded', 'false');
  }, true);
  panel.addEventListener('keydown', (e) => {
    const all = [...panel.querySelectorAll('.edit-makes button')], at = all.indexOf(e.target);
    if (at < 0 || (e.key !== 'ArrowDown' && e.key !== 'ArrowUp')) return;
    e.preventDefault();
    e.stopPropagation();
    all[(at + 1) % all.length].focus();
  });
  panel.addEventListener('click', (e) => {
    const b = e.target.closest('button');
    if (!b || b.disabled) return;
    const v = b.dataset;
    if (v.close !== undefined) { leave(); return; }
    if (v.tool) { toolTo(v.tool); return; }
    if (v.makemenu !== undefined) { makeMenu(!E.makeMenu); return; }
    if (v.make) { E.make = v.make; E.makeMenu = false; toolTo('patch'); panel.querySelector('[data-makemenu]')?.focus(); return; }
    if (v.undo !== undefined) op({ kind: 'editUndo' });
    else if (v.redo !== undefined) op({ kind: 'editRedo' });
    else if (v.clear !== undefined) op({ kind: 'editClear' });
    else if (v.discard !== undefined) op({ kind: 'editDiscard' });
    else if (v.demoted !== undefined) removeDemoted();
    else if (v.fill) fill(v.fill);
  });
  panel.addEventListener('change', (e) => {
    if (P.on) return;
    if (e.target.dataset.kind !== undefined) E.kind = +e.target.value;
    if (e.target.dataset.seams !== undefined) { E.seams = e.target.checked; if (E.seamMesh) E.seamMesh.visible = E.seams; }
  });
  panel.addEventListener('input', (e) => {
    if (e.target.dataset.size === undefined) return;
    E.slide = +e.target.value;
    panel.querySelector('.edit-size + .n').textContent = `${Math.round(radiusPx())} px`;
  });
  // one operation (not while a stroke or another waits): its answer taken in
  async function op(msg) {
    if (!E.on || E.opening || E.leaving || E.stroke || E.busy) return;
    // the seams it read are those the painting was made with from then on, when it did something (a step to undo)
    const seams = msg.seams ? d.seamsNow() : null, before = E.undo;
    take(await run(msg));
    if (seams !== null && E.undo > before) { E.seamKey = seams; edited(); }
  }

  // Remove demoted faces: the solid of the painting entered on built first when it is not (the Edit state busy
  // meanwhile, the status strip kept at its height), then the faces it demoted unpainted, one step
  async function removeDemoted() {
    if (!E.on || E.opening || E.leaving || E.stroke || E.busy || E.from !== 'painting' || !E.k) return;
    const k = E.k, gen = E.gen;
    if (!k.built && !k.refused) {
      const el = $('status'), before = { html: el.innerHTML, cls: el.className }, ours = !k.building;
      E.busy++; E.building = true;
      render();
      if (ours) el.style.minHeight = `${el.offsetHeight}px`;
      try { await solidBuild(k); } finally {
        if (ours) el.style.minHeight = '';
        if (E.gen === gen) { E.busy--; E.building = false; }
      }
      // built for this alone: the painting's own status back (the dashboard says what was found)
      if (ours && S.solid === k) { el.className = before.cls; el.innerHTML = before.html; }
      if (!E.on || E.gen !== gen) return;
      if (k.refused) { say(`No solid: ${k.refused}`, true); return; }
      if (!k.built) { say('No solid: no answer', true); return; }
      if (!(k.built.info.demoted > 0)) { say('The solid demoted no face: nothing to unpaint.', false); return; }
    }
    op({ kind: 'editRemoveDemoted' });
  }

  // the facets no region holds painted, as `what` of FILLS says, one step (the Edit state busy meanwhile, the dashboard
  // saying so)
  async function fill(what) {
    if (!E.on || E.opening || E.leaving || E.stroke || E.busy || !E.unpainted) return;
    const gen = E.gen;
    E.painting = what;
    render();
    try { await op({ kind: FILLS[what].kind, seams: seamPairs() }); } finally {
      if (E.gen === gen) E.painting = null;
    }
    if (E.on && E.gen === gen) render();
  }

  // ── where the pointer is ─────────────────────────────────────────────────
  const ray = new THREE.Raycaster(), ptr = new THREE.Vector2();
  // the facet under (x, y) (client pixels) and the point hit: { facet, point, normal } or null
  function hitAt(x, y) {
    if (!E.pick) return null;
    const r = renderer.domElement.getBoundingClientRect();
    ptr.set(((x - r.left) / r.width) * 2 - 1, -((y - r.top) / r.height) * 2 + 1);
    ray.setFromCamera(ptr, camera);
    const h = ray.intersectObject(E.pick, false)[0];
    return h && h.faceIndex != null ? { facet: h.faceIndex, point: h.point, normal: h.face.normal } : null;
  }
  // the brush's ring on the part at `hit`, its radius, facing the facet's normal
  function ringAt(hit) {
    if (!E.ring) return;
    const show = !!hit && (E.tool === 'brush' || E.tool === 'eraser' || E.tool === 'wipe') && !E.leaving && !navKey();
    E.ring.visible = show;
    if (!show) return;
    const n = hit.normal.clone().normalize();
    // at the point itself, not lifted off it (it is drawn over everything): zoomed in, any lift is many pixels
    E.ring.position.copy(hit.point);
    E.ring.lookAt(hit.point.clone().add(n));
    ringSize();
    E.ring.material.color.set(E.tool === 'eraser' || E.tool === 'wipe' ? 0xff6b6b : 0xffffff);
  }
  // the ring as large as the brush is at its point, asked each frame (app.js): the camera moves under a pointer at rest
  function ringSize() {
    if (E.ring?.visible) E.ring.scale.setScalar(Math.max(1e-9 * diag(), radiusAt(E.ring.position)));
  }

  // ── Add patch ────────────────────────────────────────────────────────────
  // the pointer over the part (`hit`; null: off it): the space under it lit. Asked of the module (editPatchSpace, with
  // the seams drawn) only once the pointer is on a facet outside the space lit, one request at a time: the latest
  // facet the pointer reached asked once the one under way answers. Nothing lit off the part or while an operation
  // (a click's patch) runs
  function hoverAt(hit) {
    const h = E.hover;
    h.at = hit ? hit.facet : null;
    if (!hit || E.busy || E.opening || E.leaving) { unlight(); h.want = null; return; }
    if (E.space?.facets.has(hit.facet)) { h.want = null; return; }
    h.want = hit.facet;
    askSpace();
  }
  async function askSpace() {
    const h = E.hover;
    if (h.asking || h.want === null || !E.k) return;
    const facet = h.want, gen = E.gen;
    h.want = null; h.asking = true;
    const out = await keptRun(E.k, { kind: 'editPatchSpace', facet, seams: seamPairs() }).catch((err) => ({ error: String(err?.message ?? err) }));
    if (E.gen !== gen) return;
    h.asking = false;
    if (!E.on || E.tool !== 'patch') return;
    if (out.error) { unlight(); return; }
    const ch = new Uint32Array(out.changes ?? new ArrayBuffer(0)), facets = new Set();
    for (let j = 0; j < ch.length; j += 2) facets.add(ch[j]);
    // lit only while the pointer is still on the part, no operation under way, and on that space
    if (h.at !== null && !E.busy && facets.has(h.at)) light(facets);
    else if (h.at === null || E.busy) unlight();
    // the pointer went on outside it meanwhile: asked again
    if (h.at !== null && !facets.has(h.at) && h.want === null) h.want = h.at;
    askSpace();
  }
  // the space `facets` lit over the facets' own colours
  function light(facets) {
    unlight();
    E.space = { facets, mesh: lit(facets, facets.size, 0xffffff, 0.4) };
  }
  // the `n` facets `facets` drawn over their own colours in `color`: the mesh, added to the state's
  function lit(facets, n, color, opacity) {
    const from = E.geo.getAttribute('position'), pos = new Float32Array(9 * n);
    let w = 0;
    for (const f of facets) for (let q = 0; q < 9; q++) pos[w++] = from.array[9 * f + q];
    const geo = new THREE.BufferGeometry();
    geo.setAttribute('position', new THREE.BufferAttribute(pos, 3));
    const mesh = new THREE.Mesh(geo, new THREE.MeshBasicMaterial({ color, transparent: true, opacity, depthWrite: false, side: THREE.DoubleSide, polygonOffset: true, polygonOffsetFactor: -1, polygonOffsetUnits: -1 }));
    mesh.raycast = () => {};
    mesh.renderOrder = 3;
    group.add(mesh);
    return mesh;
  }
  function unlight() {
    if (!E.space) return;
    group.remove(E.space.mesh);
    E.space.mesh.geometry.dispose(); E.space.mesh.material.dispose();
    E.space = null;
  }

  // ── the selection (the Select tool's) ────────────────────────────────────
  // the regions selected lit, those gone meanwhile (removed, merged away, undone) selected no more
  // (`selMesh`: their facets under a light tint, and each one's outline, a yellow line edged black, whatever the
  // colouring; `vid`: each facet corner's vertex, the corners at one place welded, read once)
  function selDraw() {
    selDrop();
    for (const r of [...E.sel]) if (!E.regions.has(r)) E.sel.delete(r);
    if (!E.sel.size || !E.geo) return;
    const pos = E.geo.getAttribute('position').array;
    if (!E.vid) {
      const ids = new Map();
      E.vid = new Uint32Array(3 * E.n);
      for (let c = 0; c < 3 * E.n; c++) {
        const key = `${pos[3 * c]},${pos[3 * c + 1]},${pos[3 * c + 2]}`;
        let id = ids.get(key);
        if (id === undefined) { id = ids.size; ids.set(key, id); }
        E.vid[c] = id;
      }
      E.vids = ids.size;
    }
    // a region's outline: its facets' sides that no other facet of it shares
    const facets = [], sides = new Map();
    for (let f = 0; f < E.n; f++) {
      const r = E.owner[f];
      if (!E.sel.has(r)) continue;
      facets.push(f);
      for (let k = 0; k < 3; k++) {
        const a = E.vid[3 * f + k], b = E.vid[3 * f + (k + 1) % 3], key = Math.min(a, b) * E.vids + Math.max(a, b);
        let of = sides.get(key);
        if (!of) sides.set(key, of = []);
        const at = of.findIndex((x) => x.r === r);
        if (at >= 0) of[at].n++; else of.push({ r, n: 1, c: 3 * f + k, d: 3 * f + (k + 1) % 3 });
      }
    }
    const seg = [];
    for (const of of sides.values()) for (const x of of) if (x.n === 1) seg.push(pos[3 * x.c], pos[3 * x.c + 1], pos[3 * x.c + 2], pos[3 * x.d], pos[3 * x.d + 1], pos[3 * x.d + 2]);
    E.selMesh = new THREE.Group();
    group.add(E.selMesh);
    E.selMesh.add(lit(facets, facets.length, 0xffffff, 0.28));
    if (seg.length) E.selMesh.add(wideSegments(seg, new THREE.Color(0x000000), 6, 4), wideSegments(seg, new THREE.Color(0xffd23f), 3, 5));
    E.selFacets = facets.length;
  }
  function selDrop() {
    if (!E.selMesh) return;
    for (const c of E.selMesh.children) { if (c.userData.wide) wideLines.delete(c.userData.wide); c.geometry.dispose(); c.material.dispose(); }
    group.remove(E.selMesh);
    E.selMesh = null; E.selFacets = 0;
  }
  function unselect() { if (!E.sel.size && !E.selMesh) return; E.sel.clear(); selDraw(); }
  // the selection's facets and its worst deviation
  function selSum() {
    let facets = 0, worst = 0;
    for (const r of E.sel) { const v = E.regions.get(r); facets += v?.facets ?? 0; if (v?.worst > worst) worst = v.worst; }
    return { facets, worst };
  }
  // what is selected, said
  function selSay() {
    const n = E.sel.size;
    if (!n) { say('Nothing selected.', false); return; }
    if (n === 1) { const r = [...E.sel][0], v = E.regions.get(r); say(`${name(r)}: ${v.facets} facets, worst deviation ${fmt(v.worst)} mm.`, false); return; }
    const { facets, worst } = selSum();
    say(`${n} regions selected: ${facets} facets, worst deviation ${fmt(worst)} mm. Right-click one of them to merge them, change their type or remove them.`, false);
  }
  // one operation on the regions selected (`msg` with them), `wait` said until its answer
  function selOp(msg, wait) {
    if (!E.sel.size || !E.on || E.opening || E.leaving || E.stroke || E.busy) return;
    say(wait, false);
    op({ ...msg, regions: [...E.sel] });
  }


  // ── the Patch mode: a patch's U and V curves ─────────────────────────────
  // `on`: the mode entered on patch region `region`; `M`: its facets read alone (seam.readMesh), `of` their numbers in
  // the painting, `border` its border and what lies beside it (lines.readBorder), for the curves along it (walls), `pick` the mesh to pick them on; `model`, `res`, `chosen`, `arm` (with `way`, the curves Add makes:
  // 'u' or 'v'), `hover`, `menu`, `drawn`: the lines' (lines.js's lineTools); `data`: the patch drawn (edit_patch_drawn:
  // { info, grid, control, lines }, or { error }); `boxes`: what of it is drawn; `sending`: the curves sent, the answer
  // awaited (one at a time); `fit`: the next curve is one through vertices (lines.js), `tol` the tolerance typed for such
  // (null: the patch's own), `wait` those the module has not got: of one point yet, or off the mesh (lines.curveTaken)
  const P = { on: false, region: null, M: null, of: null, border: null, pick: null, model: { lines: [], next: 1 }, res: [], chosen: null, arm: false, way: 'u', hover: null, menu: null, since: null,
    undo: [], redo: [], drawn: { lines: [], hover: [] }, said: '', error: false, data: null, boxes: { surface: true, net: false, knots: true }, sending: false, fit: false, tol: null, wait: [],
    group: new THREE.Group(), show: new THREE.Group() };
  P.group.visible = P.show.visible = false;
  scene.add(P.group, P.show);
  E.patch = P;
  const PHELP = {
    first: 'Click an edge inside the patch: the curve is tracked from it both ways, up to the patch\'s border (or a crease). Or click an edge of its border: that wall, from corner to corner (or, on a border without corners, to where the face beside it changes), becomes the curve. Escape, or a right click and Cancel, ends Add. Where no edges run along it, a right click\'s menu has Fit curve through vertices.',
    firstFit: 'Click the vertices the curve passes by, one after the other: a smooth curve is fitted through them over the facets, held to them and to the mesh within its tolerance. It ends at the first and the last: end it on the border to run right across. A right click for the menu: Track edges goes back to edges.',
    fitted: 'A click on a vertex adds a point where it lies along the curve; on a point again: takes it away. A right click for the menu: Apply (done), Cancel, and what can be done with the point or the curve under the pointer (a curvature break too).',
    drawing: 'Click more edges the curve must run along; a click on one of them again takes it away. A right click for the menu: Apply (this curve done, the next click begins another), Cancel (this curve dropped), and what can be done with the edge under the pointer.',
    chosen: 'A click on an edge adds it to the active curve, which then runs along it (on one of its base edges again: takes it away). A right click for the menu: Apply (done), Cancel (what was done to the curve since it became active undone), and what can be done with the edge or the curve under the pointer (a curvature break too, but for a wall). Escape: no curve active.',
    sweptFirst: 'Click an edge that runs along the sweep, inside the extrusion or on its border.',
    swept: 'Add a sweep line to set the direction, or right-click a side of the border to set it as a guide: V along the sweep, U an end square to it.',
    none: 'Add U curve or Add V curve, then click an edge inside the patch, or a wall (an edge of its border): a U curve becomes a line of one v of the surface (running along u), a V curve a line of one u. Each change fits the patch again. A right click on an edge, a curve or the border for its menu (Set border as U guide, as V guide).',
  };
  // a curve's colour: its knot lines' (app.js's KNOT_COLOURS: those of one u red, of one v blue), so a U curve (one v)
  // is blue and a V curve red; one the fit did not follow grey; the active one wider, the others thinner while one is;
  // one marked a curvature break edged white, not black
  const WAY_COLOUR = { u: `#${KNOT_COLOURS[1].getHexString()}`, v: `#${KNOT_COLOURS[0].getHexString()}` };
  const curveName = (id) => { const l = P.model.lines.find((x) => x.id === id); return swept() && l?.way !== 'u' ? `Sweep line ${id}` : `${(l?.way ?? P.way).toUpperCase()} curve ${id}`; };
  const borderLabel = (w) => `Set border as ${w.toUpperCase()} guide`;
  const borderTitle = (w) => (swept()
    ? w === 'v' ? 'This side of the border, from corner to corner, runs along the sweep: the extrusion\'s direction is then its' : 'This side of the border, from corner to corner, is an end cut square to the sweep: the extrusion\'s direction is then square to it'
    : `This side of the border, from corner to corner, becomes a line of one ${w === 'u' ? 'v of the surface (running along u)' : 'u of the surface (running along v)'}`);
  // the tracker, with the curves along the border run along it
  const PSEAM = { ...seam, REASONS: { ...seam.REASONS, ...lines.WALL_REASONS }, solve: (M, model) => lines.solveCurves(M, P.border, seam, model) };
  const isWall = (l) => !!P.border && lines.onBorder(P.border, l);
  // a fitted curve's tolerance: typed, else the patch's own (single precision, as the module keeps it)
  const patchCurveTol = () => Math.fround(P.tol ?? E.regions.get(P.region)?.tol ?? E.tol);
  const PT = lines.lineTools(P, { THREE, group: P.group, camera, renderer, wideSegments, wideLines, DISC, seam: PSEAM, curve, curveTol: patchCurveTol, parts: false, loops: false, partSize, menuEl: $('patchMenu'), name: curveName, get word() { return swept() ? 'sweep line' : 'curve'; },
    add: () => (swept() ? 'Add sweep line' : `Add ${P.way.toUpperCase()} curve`), first: () => (P.fit ? PHELP.firstFit : swept() ? PHELP.sweptFirst : PHELP.first),
    // the menu begins a curve of either way (an extrusion's: a sweep line, a V curve)
    kinds: () => (swept() ? [{ key: 'v', label: 'sweep line', add: 'Add sweep line' }] : ['u', 'v'].map((w) => ({ key: w, label: `${w.toUpperCase()} curve`, add: `Add ${w.toUpperCase()} curve` }))), kind: (w) => { P.way = w === 'v' ? 'v' : 'u'; },
    on: () => E.on && P.on, busy: () => !!(E.busy || P.sending || E.opening || E.leaving), say, render: () => render(),
    look: (r, active) => {
      const l = P.model.lines.find((x) => x.id === r.id), off = l?.use && l.use !== 'used';
      const color = off ? '#9a9aa4' : WAY_COLOUR[l?.way ?? 'u'];
      const edge = l?.jump ? 0xffffff : 0x000000;
      return active ? { halo: 8, core: 5, color, edge } : P.chosen === null ? { halo: 6, core: 3.4, color, edge } : { halo: 4, core: 2.2, color, edge };
    },
    // the border set as a guide, a side of it from corner to corner (a wall): a patch's either way; an extrusion's too, a
    // V one along the sweep, a U one an end cut square to it
    borders: () => ['u', 'v'].map((w) => ({ key: w, label: borderLabel(w), title: borderTitle(w) })),
    refuse: (e, l) => lines.curveRefuses(P.M, P.border, l, e),
    unjoined: (l) => (isWall(l) ? 'Not added: a corner of the border lies between. A wall is one side of the patch; mark the next one as a curve of its own.' : null),
    newLine: () => ({ way: P.way, jump: false }), over: true,
    // a curve marked a curvature break: the surface's curvature may jump across it (a flat running tangent into a
    // fillet), its level a double knot of the patch (C1 there); a wall has nothing across it to break from (one marked
    // before the patch shrank to it can be marked smooth)
    // (nor has an extrusion's U line, across the sweep); a wall may be turned to the other way
    menu: (l) => [...(isWall(l) ? [{ key: 'way', label: borderLabel(l.way === 'u' ? 'v' : 'u'), title: borderTitle(l.way === 'u' ? 'v' : 'u') }] : []), ...((isWall(l) || (swept() && l.way === 'u')) && !l.jump ? [] : [l.jump
      ? { key: 'jump', label: 'Smooth here', title: 'The surface is smooth across this curve: its curvature does not jump here' }
      : { key: 'jump', label: 'Curvature breaks here', title: 'The surface\'s curvature jumps across this curve (as where a flat runs tangent into a fillet): the surface is made to bend freely there, its knot doubled along it' }])],
    menuAct: (key, id) => {
      const l = P.model.lines.find((x) => x.id === id);
      if (key === 'way' && l) { const way = l.way === 'u' ? 'v' : 'u'; PT.change(id, { way, jump: false }, () => `The border set as a ${way.toUpperCase()} guide: ${curveName(id)}`); }
      if (key === 'jump' && l) PT.change(id, { jump: !l.jump }, () => `${curveName(id)} ${l.jump ? 'marked smooth' : 'marked a curvature break'}`);
    },
    commit: (model, said) => patchSend(model, said) });
  PT.listen(() => PHELP.none);
  // for scripted checks (as Barriers' project): a point's client pixels and the facet of the part hit there (-1: none)
  P.project = (p) => {
    const q = new THREE.Vector3(...p).project(camera), r = renderer.domElement.getBoundingClientRect();
    const x = (q.x + 1) / 2 * r.width + r.left, y = (1 - q.y) / 2 * r.height + r.top;
    return [x, y, q.z <= 1 ? hitAt(x, y)?.facet ?? -1 : -1];
  };

  // whether the region the mode is on is a linear extrusion: no curves, no layout; what the mode calls it
  const swept = () => E.regions.get(P.region)?.kind === 'extrusion';
  const what = () => (swept() ? 'extrusion' : 'patch');
  const idle = () => (swept() ? PHELP.swept : PHELP.none);
  // the mode entered on patch or extrusion region `r` (its menu's Edit patch, Edit extrusion): its facets read alone, its curves the module's
  function patchEnter(r) {
    const v = E.regions.get(r);
    if (!E.on || P.on || !v || !splined(v.kind) || E.opening || E.leaving || E.stroke || E.busy) return;
    Object.assign(P, { on: true, region: r, M: null, of: null, border: null, chosen: null, arm: false, hover: null, menu: null, said: '', error: false, data: null, sending: false, fit: false, tol: null, wait: [] });
    unlight(); unselect(); ringAt(null); hideMenu();
    P.group.visible = P.show.visible = true;
    patchSync(true);
    say(`${name(r)}: ${idle()}`, false);
  }
  // back to Edit (Done, Escape; `quiet`: the editing ends)
  function patchLeave(quiet = false) {
    if (!P.on) return;
    P.on = false;
    PT.closeMenu();
    PT.drop3(P.drawn.lines); PT.drop3(P.drawn.hover);
    unshow();
    P.pick?.geometry.dispose();
    Object.assign(P, { M: null, of: null, border: null, pick: null, model: { lines: [], next: 1 }, res: [], chosen: null, arm: false, hover: null, data: null });
    P.group.visible = P.show.visible = false;
    renderer.domElement.style.cursor = '';
    if (!quiet) say(`Patch mode left; ${E.changed ? 'leaving Edit applies the edits.' : 'nothing changed yet.'}`, false);
  }
  // the patch as the module has it now: its facets read again when they changed, its curves from its info (each with
  // what the fit made of it), drawn, its drawing asked for. The region no more a patch: the mode left
  function patchSync(read = false) {
    const r = P.region, v = E.regions.get(r), M0 = P.M;
    if (!v || !splined(v.kind)) { patchLeave(true); say(`${name(r)} is no more a patch or an extrusion: back to Edit.`, true); return; }
    renderer.domElement.style.cursor = 'crosshair';
    const R = lines.regionFacets(E.geo.getAttribute('position').array, E.owner, r);
    if (read || !P.of || R.of.length !== P.of.length || R.of.some((f, i) => f !== P.of[i])) {
      P.M = seam.readMesh(R.pos); P.of = R.of;
      P.pick?.geometry.dispose();
      const geo = new THREE.BufferGeometry();
      geo.setAttribute('position', new THREE.BufferAttribute(R.pos, 3));
      P.pick = new THREE.Mesh(geo);
    }
    // what lies beside it may have changed with its facets the same
    P.border = lines.readBorder(P.M, P.of, seam, E.geo.getAttribute('position').array, E.owner, r);
    // the curves are numbered again: the active one is the one like it (its way, its base edges), at its place first;
    // none like it (a step of the history changed or took it, the facets were read again): no curve active. What the
    // menu's Cancel keeps (`since`) goes with it
    PT.closeMenu();
    if (swept()) P.way = 'v';
    const old = P.model.lines.find((l) => l.id === P.chosen) ?? null, at = old ? P.model.lines.indexOf(old) : -1, mine = P.since?.id === P.chosen, again = M0 !== P.M;
    P.model = lines.curvesModel(P.M, P.of, seam, v.guides ?? [], P.border);
    // those the module has not got come after its own, while the mesh they were clicked on is the one shown
    if (again) P.wait = [];
    for (const l of P.wait) P.model.lines.push({ ...l, id: P.model.next++ });
    PT.solve();
    const like = (l) => !again && !!old && l.way === old.way && String(l.points) === String(old.points) && l.tol === old.tol && l.bases.length === old.bases.length && l.bases.every((p, k) => p.e === old.bases[k].e && !p.stop === !old.bases[k].stop);
    const now = old ? (P.model.lines[at] && like(P.model.lines[at]) ? P.model.lines[at] : P.model.lines.find(like)) ?? null : null;
    P.chosen = now?.id ?? null;
    if (mine && now) P.since.id = now.id; else if (mine) P.since = null;
    PT.draw();
    patchDrawn();
  }
  // a change of the curves (lines.js's): sent to the module, the patch fitted again to follow them. Refused (the buffer
  // not read), the curves stay as they were; no patch fitted with them (info `unfitted`: why), they are the region's
  // all the same, none followed yet, its surface the one it had
  async function patchSend(model, said) {
    if (!P.on) return;
    if (E.busy || P.sending) { say(`Wait: the ${what()} is being fitted.`, true); return; }
    const r = P.region, gen = E.gen, wordsOf = (m, res) => lines.curveWords(P.M, P.of, seam, m, res, P.border, curve);
    // the module's curves first, in their order, then those it does not get yet
    const res = PT.solved(model), waits = (l) => PT.isCurve(l) && !lines.curveTaken(l, res.find((x) => x.id === l.id)), had = P.wait;
    const wait = model.lines.filter(waits);
    model.lines = [...model.lines.filter((l) => !waits(l)), ...wait];
    const words = wordsOf(model, res);
    // nothing changed for the module (a curve's first point, one off the mesh): no fit, no step
    if (String(words) === String(wordsOf(P.model, P.res))) {
      Object.assign(P, { wait, model });
      PT.solve();
      PT.draw();
      say(said(), wait.some((l) => l.id === P.chosen && l.points.length > 1));
      return;
    }
    P.wait = wait;
    // the line chosen kept by its place among the curves (the module's numbers them again)
    const at = model.lines.findIndex((l) => l.id === P.chosen), sent = P.chosen, mine = P.since?.id === sent, since = P.since;
    P.sending = true;
    say(`Fitting the ${what()} to the ${swept() ? 'sweep lines' : 'curves'}…`, false);
    const out = await run({ kind: 'editPatchGuides', region: r, words });
    if (E.gen !== gen) return;
    P.sending = false;
    if (!P.on || P.region !== r) return;
    if (out.error) { P.wait = had; say(out.error, true); return; }
    // what the tools said of the change, on the model sent (its line numbers)
    const before = P.model;
    P.model = model; P.res = res;
    const told = said();
    P.model = before;
    if (out.info.refused != null) P.wait = had;
    // the active curve is the one sent at its place, unless another was made active meanwhile
    const still = P.chosen === sent;
    take(out, true);
    if (P.on && at >= 0 && still && out.info.refused == null) {
      P.chosen = P.model.lines[at]?.id ?? null;
      if (mine && P.chosen !== null) P.since = { ...since, id: P.chosen };
      PT.draw();
    }
    const bad = out.info.refused != null || out.info.unfitted != null;
    say(bad ? `${out.info.said}.`.replace(/\.\.$/, '.') : `${told.replace(/\.$/, "")}. ${out.info.said}.`, bad);
  }
  // the patch fitted again at the tolerance `tol` (mm; 0: the painting's), one step; refused, nothing changes
  async function patchTol(tol) {
    if (!P.on) return;
    if (E.busy || P.sending) { say(`Wait: the ${what()} is being fitted.`, true); return; }
    const r = P.region, gen = E.gen;
    P.sending = true;
    say(`Fitting the ${what()} at ${tol > 0 ? `${fmt(tol)} mm` : `the painting's tolerance (${fmt(E.tol)} mm)`}…`, false);
    const out = await run({ kind: 'editPatchTol', region: r, tol });
    if (E.gen !== gen) return;
    P.sending = false;
    if (!P.on || P.region !== r) return;
    if (out.error) { say(out.error, true); return; }
    take(out, true);
    say(`${out.info.said}.`.replace(/\.\.$/, '.'), out.info.refused != null);
  }
  // the patch's net one step finer or coarser, its tolerance found by the module, one step; no such net, nothing changes
  async function patchStep(finer) {
    if (!P.on) return;
    if (E.busy || P.sending) { say(`Wait: the ${what()} is being fitted.`, true); return; }
    const r = P.region, gen = E.gen;
    P.sending = true;
    say(`Looking for the next ${finer ? 'finer' : 'coarser'} net…`, false);
    const out = await run({ kind: 'editPatchStep', region: r, finer });
    if (E.gen !== gen) return;
    P.sending = false;
    if (!P.on || P.region !== r) return;
    if (out.error) { say(out.error, true); return; }
    take(out, true);
    say(`${out.info.said}.`.replace(/\.\.$/, '.'), out.info.refused != null);
  }
  // the automatic layout switched on or off, the patch fitted again so, one step; refused, nothing changes
  async function patchAuto(auto) {
    if (!P.on) return;
    if (E.busy || P.sending) { say(`Wait: the ${what()} is being fitted.`, true); return; }
    const r = P.region, gen = E.gen;
    P.sending = true;
    say(auto ? 'Fitting the patch with the automatic layout…' : 'Fitting the patch laid by your curves alone…', false);
    const out = await run({ kind: 'editPatchAuto', region: r, auto });
    if (E.gen !== gen) return;
    P.sending = false;
    if (!P.on || P.region !== r) return;
    if (out.error) { say(out.error, true); return; }
    take(out, true);
    say(`${out.info.said}.`.replace(/\.\.$/, '.'), out.info.refused != null);
  }
  // the patch's drawing asked of the module (one at a time with the rest), then drawn
  async function patchDrawn() {
    const r = P.region, gen = E.gen;
    const out = await run({ kind: 'editPatchDrawn', region: r });
    if (E.gen !== gen || !P.on || P.region !== r) return;
    P.data = out.error ? { error: out.error } : { info: out.info, grid: new Float32Array(out.grid), control: new Float32Array(out.control), lines: new DataView(out.lines) };
    patchShow();
    render();
  }
  function unshow() {
    for (const c of [...P.show.children]) {
      if (c.userData.wide) { wideLines.delete(c.userData.wide); c.material.dispose(); }
      c.geometry?.dispose();
    }
    P.show.clear();
  }
  // the patch drawn over the part as the boxes say (app.js's drawPatch, as Surfaces draws a patch)
  function patchShow() {
    unshow();
    if (!P.on || !P.data?.info) return;
    drawPatch(P.data, SURFACE_MAT.clone(), { ...P.boxes, into: P.show });
  }
  // Escape: Add patch's list closed, the menu closed, else Add let go, else no curve active, else the mode left; in Edit itself, with regions
  // selected, none selected; true when it took the key (false: the view is framed, as ever)
  function escape() {
    if (E.on && !P.on && E.makeMenu) { makeMenu(false); return true; }
    if (E.on && !P.on && E.sel.size) { hideMenu(); unselect(); selSay(); return true; }
    if (!E.on || !P.on) return false;
    if (P.menu) PT.closeMenu();
    else if (P.arm) PT.arm(false);
    else if (P.chosen !== null) PT.done();
    else patchLeave();
    return true;
  }
  // the Patch mode's dashboard: the curves, what of the patch is drawn, its numbers
  function renderPatch() {
    const r = P.region, i = P.data?.info, n = P.model.lines.length, own = E.regions.get(r)?.tol ?? null;
    const reg = E.regions.get(r), shade = lines.fitShade(reg?.worst, E.tol), unsure = lines.unsureNote(i, fmt);
    const auto = E.regions.get(r)?.auto !== false, lost = (E.regions.get(r)?.guides?.length ?? 0) - (n - P.wait.length), sw = swept(), it = what();
    const rows = P.res.map((x) => {
      const l = P.model.lines.find((q) => q.id === x.id), edges = x.edges.filter((e) => e >= 0).length, way = l?.way ?? 'u';
      const off = PT.isCurve(l) && !lines.curveTaken(l, x), runs = PT.isCurve(l) ? `fitted through ${l.points.length} ${l.points.length === 1 ? 'vertex' : 'vertices'}` : `${edges} edges (${l?.bases.length ?? 0} base)`;
      const used = off ? (l.points.length < 2 ? 'click its next vertex' : `not taken: ${x.why}`) : l?.use == null ? 'not fitted yet' : l.use === 'used' ? 'followed' : `not followed: ${l.why}`;
      return `<div class="barp-line${x.id === P.chosen ? ' chosen' : ''}" data-curve="${x.id}" title="${escHtml(PT.lineText(x))}"><span class="chip" style="background:${l?.use && l.use !== 'used' ? '#9a9aa4' : WAY_COLOUR[way]}">${sw && way === 'v' ? 'S' : way.toUpperCase()}${x.id}</span>
        <span class="txt"><span class="n">${x.wall ? '<b title="Along the patch\'s border: that side of it is laid along one parameter">a wall</b>, ' : ''}${x.length.toFixed(1)} mm, ${runs}${l?.jump ? ', <b title="Its curvature may jump across it: a double knot along it">a curvature break</b>' : ''}</span><br><span class="${off || (l?.use && l.use !== 'used') ? 'note' : 'ends'}">${escHtml(used)}</span></span>
        <button class="danger" data-unc="${x.id}" title="Remove ${curveName(x.id)}">${icon('clear')}</button></div>`;
    }).join('');
    const box = (k, label, title) => `<label title="${title}"><input type="checkbox" data-pbox="${k}"${P.boxes[k] ? ' checked' : ''}> ${label}</label>`;
    const nums = !P.data ? `<div class="edit-hint">Drawing the ${it}…</div>` : P.data.error ? `<div class="error">${escHtml(P.data.error)}</div>`
      : `<div>${sw ? `A profile of degree ${i.degree[0]} with ${i.net[0]} control points (${i.breaks[0].length - 2} inner knots), swept straight` : `B-spline, degree ${i.degree.join(' × ')}, a net of ${i.net.join(' × ')} control points (${i.breaks[0].length - 2} and ${i.breaks[1].length - 2} inner knots)`}</div>
        <div>${i.facets} facets, ${i.vertices} vertices: worst ${fmt(i.worst)} mm, RMS ${fmt(i.rms)} mm from it; tolerance ${fmt(i.tol)} mm</div>${unsure ? `<div class="note">${escHtml(unsure)}</div>` : ''}`;
    const chosen = P.model.lines.find((l) => l.id === P.chosen), fitting = PT.isCurve(chosen), curveTol = fitting ? chosen.tol : patchCurveTol();
    const help = fitting ? PHELP.fitted : P.arm && P.chosen === null && P.fit ? PHELP.firstFit : P.arm ? (P.chosen === null ? PHELP.first : PHELP.drawing) : P.chosen !== null ? PHELP.chosen : PHELP.none;
    const add = (w) => `<button data-padd="${w}" aria-pressed="${P.arm && P.way === w}" title="Add ${w.toUpperCase()} curve: click an edge inside the patch, and the curve is tracked both ways from it to the patch's border; or an edge of the border, and it is that wall. It becomes a line of one ${w === 'u' ? 'v (running along u)' : 'u (running along v)'} of the surface. More clicks add the edges it must run along; a right click opens the menu: Apply (the curve done), Cancel (the curve dropped)">${icon(w)}<span>Add ${w.toUpperCase()} curve</span></button>`;
    const word = sw ? 'sweep line' : 'curve';
    const addSwept = `<button data-padd="v" data-sweep aria-pressed="${P.arm}" title="Add sweep line: click an edge that runs along the sweep, inside the extrusion or on its border, and the line is tracked both ways from it. The extrusion's direction is then the line's, exactly. More clicks add the edges it must run along; a right click opens the menu">${icon('v')}<span>Add sweep line</span></button>`;
    panel.innerHTML = `<div class="dash-title"><b>${escHtml(name(r))}</b><span class="count">${n} ${word}${n === 1 ? '' : 's'}</span><button class="close" data-pdone title="Done: back to Edit (Escape too)">×</button></div>
      <div class="edit-actions edit-tools" role="group" aria-label="${sw ? 'Sweep lines' : 'Curves'}">${sw ? addSwept : add('u') + add('v')}</div>
      ${sw && !fitting && !P.fit ? '' : `<div class="edit-hint">${help}</div>`}
      ${P.fit || fitting ? `<div class="dash-row"><label title="How far (mm) a fitted curve may pass from the vertices between its ends, and from the mesh. Empty: the ${it}'s tolerance">Curve tolerance <input type="number" min="0" step="any" data-pcurvetol value="${Number(curveTol.toPrecision(3))}"${P.sending ? ' disabled' : ''}> mm</label></div>` : ''}
      <div class="barp-lines">${rows || `<div class="edit-hint">${sw ? 'No sweep lines yet: the direction is found from the facets.' : auto ? 'No curves yet: the patch is fitted as Add patch fits it.' : 'No curves yet, and the automatic layout is off: the border is laid evenly round a circle, its corners not found, and nothing turns it. Draw curves or mark walls to lay it.'}</div>`}${lost > 0 ? `<div class="edit-hint">${lost} ${word}${lost === 1 ? '' : 's'} no longer on the ${it}'s facets: not followed, and dropped at the next change of the ${word}s (Undo takes that back).</div>` : ''}</div>
      ${sw ? '' : `<div class="dash-row"><label title="On: what your curves do not lay, the patch lays itself: the corners of its border are found and joined by straight sides, and with no curve its longest side runs along u. Off: only your curves lay it (walls, and curves drawn inside); the rest of the border lies evenly round a circle. One step to undo"><input type="checkbox" data-pauto${auto ? ' checked' : ''}${P.sending ? ' disabled' : ''}> Automatic layout</label></div>`}
      <div class="dash-row">${box('surface', 'Surface', `The ${it}'s surface over the part`)}${box('net', 'Control net', 'Its control points, joined along both ways')}${box('knots', 'Knot lines', 'Its knot lines, where one polynomial piece meets the next: red those of one u (running along v), blue those of one v')}</div>
      <div class="dash-row patch-res" title="The ${it}'s resolution: how many control points its net has. Coarser and Finer fit it again with the next net that has fewer or more, and the tolerance is found, not asked: how far the vertices lie from that net (one step to undo; no such net, nothing changes)"><span>Resolution</span><button data-pstep="0" title="Coarser: the next net with fewer control points"${P.sending ? ' disabled' : ''}>−</button><button data-pstep="1" title="Finer: the next net with more control points"${P.sending ? ' disabled' : ''}>+</button>${shade ? `<span class="fit-shade" style="background:${shade.colour}" title="${escHtml(SHADE_TITLE[shade.band])} The vertices lie within ${fmt(reg?.worst)} mm of the ${it}; the painting's tolerance is ${fmt(E.tol)} mm (${shade.ratio.toFixed(2)} of it).${unsure ? ` ${escHtml(unsure)}` : ''}">${fmt(reg?.worst)} mm · ${SHADE_NAME[shade.band]}${unsure ? ', unsure between vertices' : ''}</span>` : ''}<span class="grow"></span><button data-pptolback title="This ${it} fitted again at the painting's tolerance (${fmt(E.tol)} mm)"${own == null || own === E.tol || P.sending ? ' disabled' : ''}>Reset</button></div>
      <div class="patch-numbers">${nums}</div>
      <div class="edit-actions"><button data-undo title="Undo (Ctrl+Z): Edit's last step"${E.undo ? '' : ' disabled'}>${icon('undo')}<span>Undo</span></button><button data-redo title="Redo (Ctrl+Shift+Z)"${E.redo ? '' : ' disabled'}>${icon('redo')}<span>Redo</span></button><button data-pdone title="Back to Edit (Escape too)">${icon('done')}<span>Done</span></button></div>
      <div class="edit-said${P.error ? ' error' : ''}">${escHtml(P.sending ? `Fitting the ${it}…` : P.said || idle())}</div>`;
  }
  panel.addEventListener('click', (e) => {
    if (!P.on) return;
    const b = e.target.closest('button'), row = e.target.closest('[data-curve]');
    if (b?.disabled) return;
    const v = b?.dataset ?? {};
    if (v.pdone !== undefined) { patchLeave(); return; }
    if (v.pptolback !== undefined) { patchTol(0); return; }
    if (v.pstep !== undefined) { patchStep(v.pstep === '1'); return; }
    // the curves are not touched while the patch is fitted to them (their numbers change with the answer)
    if ((v.padd !== undefined || v.unc !== undefined || (row && !b)) && (E.busy || P.sending)) { say(`Wait: the ${what()} is being fitted.`, true); return; }
    if (v.padd !== undefined) { if (P.arm && P.way === v.padd) PT.arm(false); else { P.way = v.padd; PT.arm(true); } return; }
    if (v.unc !== undefined) { PT.removeLine(+v.unc); return; }
    if (row && !b) PT.choose(+row.dataset.curve);
  });
  panel.addEventListener('change', (e) => {
    if (P.on && e.target.dataset?.pauto !== undefined) { patchAuto(e.target.checked); return; }
    if (P.on && e.target.dataset?.pcurvetol !== undefined) {
      const text = e.target.value.trim(), given = Number(text), l = P.model.lines.find((x) => x.id === P.chosen);
      if (e.target.validity?.badInput || (text && !(given > 0 && Number.isFinite(given)))) { say(`A curve's tolerance is a positive number of millimetres (empty: the ${what()}'s).`, true); return; }
      P.tol = text ? given : null;
      if (PT.isCurve(l)) PT.change(l.id, { tol: patchCurveTol() }, () => PT.lineText(PT.lineOf(l.id)));
      else say(`The next curves are fitted within ${Number(patchCurveTol().toPrecision(3))} mm.`, false);
      return;
    }
    const k = e.target.dataset?.pbox;
    if (!P.on || k === undefined) return;
    P.boxes[k] = e.target.checked;
    patchShow();
  });

  // ── the brush ────────────────────────────────────────────────────────────
  // a left press with the brush or the eraser on the part (no Alt, no Space held): a stroke begins, the press taken from the orbit
  // (app.js asks here first); false: not ours
  function press(e) {
    if (P.on) return false;
    if (E.on && e.button === 0 && !navOn(e) && E.tool === 'wipe') return wipePress(e);
    if (!E.on || e.button !== 0 || navOn(e) || (E.tool !== 'brush' && E.tool !== 'eraser')) return false;
    const hit = hitAt(e.clientX, e.clientY);
    if (!hit) return false;
    if (E.opening || E.leaving || E.stroke || E.busy) return true;
    // the brush pressed on a region grows it; on an unpainted facet, or with Shift, it starts a new one
    const held = E.owner[hit.facet];
    const target = E.tool === 'eraser' ? -2 : e.shiftKey || held === NONE ? -1 : held;
    E.rays = [];
    E.stroke = { target, samples: [], sent: false, last: [e.clientX, e.clientY], up: false, moves: 0, t0: performance.now() };
    sample(hit);
    try { renderer.domElement.setPointerCapture(e.pointerId); } catch { /* none */ }
    pump();
    return true;
  }
  // the radius goes with each sample: the depth changes along a stroke, and the wheel may zoom in the middle of one
  function sample(hit) { E.stroke.samples.push(hit.facet, hit.point.x, hit.point.y, hit.point.z, radiusAt(hit.point)); }
  // the region eraser: pressed on the part (the press taken from the orbit, as the brush's), the region under the
  // pointer is removed whole, as the menu's Remove region does; dragged on, each region the pointer crosses, one step to
  // undo each. The ring is the eraser's, but only the region at its centre goes. One request at a time: while one
  // waits nothing is asked, and the pointer still on a region when its answer comes asks for that one
  let wiping = false;
  function wipeAt(hit, tell) {
    const r = E.owner[hit.facet];
    if (r === NONE || !E.regions.has(r)) { if (tell) say(`Facet ${hit.facet} is unpainted: no region to remove.`, false); return; }
    op({ kind: 'editRemove', region: r });
  }
  function wipePress(e) {
    const hit = hitAt(e.clientX, e.clientY);
    if (!hit) return false;
    if (E.opening || E.leaving || E.stroke) return true;
    wiping = true;
    try { renderer.domElement.setPointerCapture(e.pointerId); } catch { /* none */ }
    wipeAt(hit, true);
    return true;
  }
  // the pointer moved: the ring follows it; in a stroke, the points between the last one and here sampled (a fast drag
  // leaves no gaps: a sample every third of the ring's radius on the screen)
  function move(e) {
    if (!E.on || P.on) return;
    if (E.tool === 'patch' && !E.stroke) { if (!(e.buttons & 7)) hoverAt(hitAt(e.clientX, e.clientY)); else unlight(); return; }
    if (E.tool !== 'brush' && E.tool !== 'eraser' && E.tool !== 'wipe' && !E.stroke) return;
    const t0 = performance.now();
    const hit = hitAt(e.clientX, e.clientY);
    ringAt(hit);
    // the region eraser dragged (the button still down): the region here goes too
    if (wiping && !(e.buttons & 1)) wiping = false;
    if (wiping && hit) wipeAt(hit, false);
    const st = E.stroke;
    if (!st || st.up) return;
    const [x0, y0] = st.last, dx = e.clientX - x0, dy = e.clientY - y0, len = Math.hypot(dx, dy);
    const steps = Math.max(1, Math.ceil(len / Math.max(2, radiusPx() / 3)));
    for (let i = 1; i < steps; i++) { const h = hitAt(x0 + (dx * i) / steps, y0 + (dy * i) / steps); if (h) sample(h); }
    if (hit) sample(hit);
    st.last = [e.clientX, e.clientY];
    st.moves++;
    // the time the move took here (its rays), for the page's walk-throughs
    E.rays.push(performance.now() - t0);
    pump();
  }
  // the samples gathered sent, one request at a time (the next gathers while one waits); once the button is up and all
  // are answered, the stroke ended: the regions it changed fitted again
  async function pump() {
    const st = E.stroke;
    if (!st || st.sent) return;
    if (st.samples.length) {
      const samples = st.samples;
      st.samples = [];
      st.sent = true;
      const t0 = performance.now();
      const out = await run({ kind: 'editBrush', samples, target: st.target });
      E.times.push({ samples: samples.length / 5, module: out.secs ?? null, round: (performance.now() - t0) / 1000 });
      const t1 = performance.now();
      take(out, true);
      E.times.at(-1).colour = (performance.now() - t1) / 1000;
      st.sent = false;
      if (out.error) st.failed = true;
      pump();
      return;
    }
    if (!st.up) return;
    st.sent = true;
    const out = await run({ kind: 'editStrokeEnd', type: E.kind });
    E.stroke = null;
    take(out);
  }
  function release(e, any = false) {
    const st = E.stroke;
    if (!st || st.up || (!any && e.button !== 0)) return;
    st.up = true;
    pump();
  }

  // ── clicks: the bucket, the region menu ──────────────────────────────────
  let down = null;
  function pointerDown(e) {
    if (!E.on || P.on) return;
    down = { x: e.clientX, y: e.clientY, button: e.button };
    if (e.button === 0 || e.button === 2) hideMenu();
  }
  function pointerUp(e) {
    if (!E.on || P.on) return;
    release(e);
    if (e.button === 0) wiping = false;
    const was = down;
    down = null;
    if (!was || was.button !== e.button || Math.hypot(e.clientX - was.x, e.clientY - was.y) > 4) return;
    if (e.button === 2) { openMenu(e); return; }
    // Select: nothing changes; the region clicked is the selection (with Shift or Ctrl: added to it, or taken out),
    // and said; a click off the regions selects none
    if (e.button === 0 && E.tool === 'select' && !navOn(e)) {
      const hit = hitAt(e.clientX, e.clientY), r = hit ? E.owner[hit.facet] : NONE, more = e.shiftKey || e.ctrlKey || e.metaKey;
      if (!E.regions.has(r)) {
        const had = E.sel.size;
        if (!more) unselect();
        if (hit) say(`Facet ${hit.facet} is unpainted.${more && had ? ' The selection is kept.' : ''}`, false);
        else if (had && !more) selSay();
        return;
      }
      if (!more) { E.sel.clear(); E.sel.add(r); } else if (!E.sel.delete(r)) E.sel.add(r);
      selDraw();
      selSay();
      return;
    }
    if (e.button === 0 && E.tool === 'patch' && !navOn(e)) {
      const hit = hitAt(e.clientX, e.clientY);
      // the space under the pointer made a patch, bounded by the seams drawn as the bucket's walk is; nothing lit meanwhile
      if (hit && !(E.opening || E.leaving || E.stroke || E.busy)) {
        unlight();
        say(`Fitting ${E.make === 'patch' ? 'a patch' : 'an extrusion'}…`, false);
        op({ kind: 'editPatch', facet: hit.facet, seams: seamPairs(), swept: E.make === 'extrusion' });
      }
      return;
    }
    if (e.button === 0 && E.tool === 'bucket' && !navOn(e)) {
      const hit = hitAt(e.clientX, e.clientY);
      // the seams drawn (the Barriers state): the bucket's walk crosses none
      if (hit) op({ kind: 'editBucket', facet: hit.facet, seams: seamPairs() });
    }
  }
  function openMenu(e) {
    const hit = hitAt(e.clientX, e.clientY);
    if (!hit) return;
    const r = E.owner[hit.facet], v = E.regions.get(r);
    if (!v) { say(`Facet ${hit.facet} is unpainted: no region to change.`, false); return; }
    // Select: a right click on a region not selected selects it alone
    if (E.tool === 'select' && !E.sel.has(r)) { E.sel.clear(); E.sel.add(r); selDraw(); }
    const many = E.sel.size > 1 && E.sel.has(r), n = E.sel.size;
    if (many) {
      const { facets, worst } = selSum(), kinds = new Set([...E.sel].map((q) => E.regions.get(q)?.kind)), same = kinds.size === 1 ? [...kinds][0] : null;
      menu.innerHTML = `<div class="edit-menu-head"><b>${n} regions selected</b><br>${facets} facets, worst deviation ${fmt(worst)} mm</div>
      <button data-merge title="One region of them all, the one under the pointer: fitted by Auto (the kind read on their facets, walked from the facet under the pointer), the others gone. One step to undo; change its type after if the kind read is not the one meant">${icon('merge')}<span>Merge into one region</span></button>
      <div class="edit-menu-sub">Change type of all</div>
      <div class="edit-menu-kinds">${KINDS.slice(1).concat('auto').map((k) => `<button data-retypeall="${KINDS.indexOf(k)}"${k === same ? ' aria-pressed="true"' : ''} title="Each of the ${n} fitted as ${k === 'auto' ? 'the kind read on its facets' : `${k === 'extrusion' ? 'an' : 'a'} ${k}`}; one that is refused stays as it is, and is said. One step to undo">${k[0].toUpperCase()}${k.slice(1)}</button>`).join('')}</div>
      <button class="danger" data-removeall title="The ${n} regions removed, their facets unpainted (Delete too). One step to undo">${icon('clear')}<span>Remove ${n} regions</span></button>`;
    } else menu.innerHTML = `<div class="edit-menu-head"><b>${escHtml(name(r))}</b><br>${v.facets} facets, worst deviation ${fmt(v.worst)} mm</div>
      <div class="edit-menu-sub">Change type</div>
      <div class="edit-menu-kinds">${KINDS.slice(1).concat('auto').map((k) => `<button data-retype="${KINDS.indexOf(k)}"${k === v.kind ? ' aria-pressed="true"' : ''}>${k[0].toUpperCase()}${k.slice(1)}</button>`).join('')}</div>
      ${v.kind === 'extrusion' ? `<button data-patchedit="extrusion" title="Draw sweep lines on the extrusion, which fix its direction; change its resolution; its surface, control net and knot lines drawn over the part">${icon('pencil')}<span>Edit extrusion${v.guides?.length ? ` (${v.guides.length} line${v.guides.length === 1 ? '' : 's'})` : ''}</span></button>` : ''}${v.kind === 'patch' ? `<button data-patchedit title="The Patch mode: draw U and V curves on the patch, which its surface then follows (each a line of one parameter); its surface, control net and knot lines drawn over the part">${icon('pencil')}<span>Edit patch${v.guides?.length ? ` (${v.guides.length} curve${v.guides.length === 1 ? '' : 's'})` : ''}</span></button>` : ''}
      <button class="danger" data-remove>${icon('clear')}<span>Remove region</span></button>`;
    menu.dataset.region = r; menu.dataset.facet = hit.facet;
    const box = menu.parentElement.getBoundingClientRect();
    menu.hidden = false;
    const w = menu.offsetWidth, h = menu.offsetHeight;
    menu.style.left = `${Math.min(e.clientX - box.left, box.width - w - 4)}px`;
    menu.style.top = `${Math.min(e.clientY - box.top, box.height - h - 4)}px`;
  }
  function hideMenu() { menu.hidden = true; }
  menu.addEventListener('click', (e) => {
    const b = e.target.closest('button');
    if (!b) return;
    const region = +menu.dataset.region, facet = +menu.dataset.facet;
    hideMenu();
    if (b.dataset.patchedit !== undefined) patchEnter(region);
    else if (b.dataset.remove !== undefined) op({ kind: 'editRemove', region });
    else if (b.dataset.retype !== undefined) op({ kind: 'editRetype', region, type: +b.dataset.retype, facet });
    else if (b.dataset.merge !== undefined) selOp({ kind: 'editMerge', facet }, `Merging ${E.sel.size} regions…`);
    else if (b.dataset.removeall !== undefined) selOp({ kind: 'editRemoveListed' }, `Removing ${E.sel.size} regions…`);
    else if (b.dataset.retypeall !== undefined) selOp({ kind: 'editRetypeListed', type: +b.dataset.retypeall }, `Fitting ${E.sel.size} regions as ${KINDS[+b.dataset.retypeall]}…`);
  });
  const canvas = renderer.domElement;
  canvas.addEventListener('pointerdown', pointerDown);
  canvas.addEventListener('pointermove', move);
  canvas.addEventListener('pointerup', pointerUp);
  canvas.addEventListener('pointercancel', (e) => { release(e, true); down = null; wiping = false; });
  canvas.addEventListener('pointerleave', () => { if (E.ring && !E.stroke) E.ring.visible = false; E.hover.at = null; E.hover.want = null; unlight(); });
  // the browser's own menu: none over the part while editing (a right click opens the region's)
  canvas.addEventListener('contextmenu', (e) => { if (E.on) e.preventDefault(); });
  addEventListener('keydown', (e) => {
    if (!E.on || e.target.closest?.('input, textarea, select')) return;
    const key = e.key.toLowerCase();
    // Space held gives the left button to the view (app.js): the ring gone until the pointer moves with it let go
    if (e.code === 'Space') { if (E.ring && !E.stroke) E.ring.visible = false; return; }
    if ((e.ctrlKey || e.metaKey) && (key === 'z' || key === 'y')) {
      e.preventDefault();
      op({ kind: key === 'y' || e.shiftKey ? 'editRedo' : 'editUndo' });
    } else if (P.on && (e.key === 'Delete' || e.key === 'Backspace') && P.chosen !== null) {
      e.preventDefault();
      if (!(E.busy || P.sending)) PT.removeLine(P.chosen);
    } else if (P.on) {
      // the brush's keys are not the Patch mode's
    } else if (e.key === '[' || e.key === ']') {
      E.slide = Math.max(0, Math.min(SLIDE.steps, E.slide + (e.key === ']' ? 50 : -50)));
      render();
    } else if (e.key === 'Escape') hideMenu();
    else if ((e.key === 'Delete' || e.key === 'Backspace') && E.tool === 'select' && E.sel.size) {
      e.preventDefault();
      hideMenu();
      const n = E.sel.size;
      selOp({ kind: 'editRemoveListed' }, n === 1 ? `Removing ${name([...E.sel][0])}…` : `Removing ${n} regions…`);
    }
  });

  // where facet `f`'s centroid is on the screen (client pixels), and whether that facet is the one seen there: for the
  // page's walk-throughs
  E.screenOf = (f) => {
    const pos = E.geo?.getAttribute('position');
    if (!pos) return null;
    const c = new THREE.Vector3();
    for (let k = 0; k < 3; k++) c.add(new THREE.Vector3().fromBufferAttribute(pos, 3 * f + k));
    c.divideScalar(3).project(camera);
    const r = renderer.domElement.getBoundingClientRect(), x = (c.x + 1) / 2 * r.width + r.left, y = (1 - c.y) / 2 * r.height + r.top;
    return [x, y, c.z < 1 && x > r.left + 2 && x < r.right - 320 && y > r.top + 60 && y < r.bottom - 2 && hitAt(x, y)?.facet === f];
  };
  // the time (ms) a pick at (x, y) takes, the mean of `n`: for the page's walk-throughs
  E.pickTime = (x, y, n = 50) => { const t0 = performance.now(); for (let i = 0; i < n; i++) hitAt(x, y); return (performance.now() - t0) / n; };
  // a facet of region `r` (NONE: an unpainted one) seen on the screen, the nearest the middle of its facets: [x, y, facet]
  E.seenOf = (r, skip = 1) => {
    for (let f = 0; f < E.n; f += skip) {
      if (E.owner[f] !== r) continue;
      const at = E.screenOf(f);
      if (at?.[2]) return [at[0], at[1], f];
    }
    return null;
  };

  // ── entering and leaving ─────────────────────────────────────────────────
  // why Edit is not offered now (null: it is)
  function why() {
    return S.running ? 'not while a painting runs'
      : !S.bytes ? 'once a file is open'
      : lab.view === 'debug' || debugApplies() ? 'not in debug mode'
      : lab.view ? 'in the painting only (← Back to it)'
      : S.report && !S.solid ? 'paint again (the painting shown is no longer kept)'
      : null;
  }
  function button() {
    const b = $('edit'), w = why();
    b.disabled = w !== null || !!E.leaving;
    b.title = w === null
      ? `Edit: paint by hand ${S.report ? 'the painting shown' : 'the part, from nothing'}: Bucket, Brush and Eraser, a right click for a region's menu. Leaving applies the edits`
      : `Edit: ${w}`;
    // a state no more offered (an experiment's view, a painting started): left, the edits applied
    if (E.on && w !== null && !E.leaving) leave();
    // the solid built or refused meanwhile: Remove demoted faces says so
    if (E.on) demotedButton();
  }
  async function enter() {
    if (E.on || why() !== null) return;
    meetLeave();
    if (brep.on) brep.leave();
    E.from = S.report ? 'painting' : 'input';
    const gen = E.gen;
    Object.assign(E, { on: true, opening: true, building: false, painting: null, said: '', error: false, changed: false, count: 0, unpainted: 0, undo: 0, redo: 0, stroke: null, times: [], tol: null, seamKey: null });
    $('edit').setAttribute('aria-pressed', 'true');
    build();
    root.visible = false;
    group.visible = true;
    barState();
    recolour();
    render();
    let out;
    if (E.from === 'painting') {
      E.k = S.solid;
      out = await run({ kind: 'editStart' });
    } else {
      // a new instance of its own: it opens the file, and keeps the painting made once applied
      let worker = null;
      try { worker = newWorker(); } catch { /* the page's own thread */ }
      if (!worker && !self.untessellatorEditing) { if (ONE) (0, eval)(ONE.worker); }
      E.k = { worker, here: !worker };
      out = await run({ kind: 'editOpen', bytes: S.bytes.slice(), module: await wasmModule(), tol: fieldNum('tol'), face: fieldNum('face') });
      if (!out.error && out.info.facets !== E.n) out = { error: `the preview has ${E.n} facets, the module ${out.info.facets}` };
    }
    // left meanwhile (and entered again, perhaps): the answer is no more this editing's
    if (!E.on || E.gen !== gen) return;
    E.opening = false;
    // the tolerance Edit fits at (the module's mesh's): a new patch's unless Patch tolerance says another
    if (!out.error) E.tol = out.info.tol ?? null;
    if (out.error || !take(out, false, true)) { say(`Edit failed: ${out.error ?? 'no answer'}`, true); drop(); status(`Edit failed: ${out.error ?? 'no answer'}`, 'error'); return; }
    E.changed = false;
    say(E.from === 'painting' ? `${E.count} regions from the painting, ${E.unpainted} facets unpainted.` : `Opened: ${E.n} facets, nothing painted. Tolerances: ${out.info.tolerances}.`, false);
  }
  // entered from a defect Check found (its Fix in Edit): the regions of the painting's `groups` selected, `text`, what
  // is wrong there, said. A group with no surface is no region here: its facets are unpainted
  async function fix(groups, text) {
    await enter();
    if (!E.on || E.opening || E.leaving) return;
    toolTo('select');
    E.sel.clear();
    for (const [r, v] of E.regions) if (v.group != null && groups.includes(v.group)) E.sel.add(r);
    selDraw();
    const n = E.sel.size;
    say(`${text}. ${!n ? 'Its facets are unpainted: fill them with Bucket or Brush, or Paint the rest.'
      : `${n === 1 ? 'Its region is' : `${n} regions are`} selected: right-click ${n === 1 ? 'it' : 'one'} to ${n === 1 ? 'change its type or remove it' : 'merge them, change their type or remove them'}.`} Then Check again.`, false);
  }
  // left: the edits applied (when any) as the painting shown and kept; true when left. An apply that fails stays in Edit
  function leave(apply = true) {
    if (!E.on) return Promise.resolve(true);
    if (E.leaving) return E.leaving;
    // set before its body runs (a leave with nothing to wait for would otherwise end before it is set)
    E.leaving = Promise.resolve().then(async () => {
      button(); render(); ringAt(null); hideMenu();
      // the stroke and the requests under way answered first
      while (E.stroke || E.busy) await (E.k?.queue ?? Promise.resolve()).catch(() => {}).then(() => new Promise((r) => setTimeout(r, 10)));
      if (apply && E.changed) {
        const el = $('status');
        el.style.minHeight = `${el.offsetHeight}px`;
        const t0 = performance.now();
        const out = await run({ kind: 'editApply' });
        el.style.minHeight = '';
        if (out.error) {
          E.leaving = null;
          say(`Not applied: ${out.error}`, true);
          button();
          return false;
        }
        const asked = E.from === 'painting' && S.shown ? { tol: S.shown.tol, face: S.shown.face, flow: S.shown.flow, seamKey: E.seamKey ?? S.shown.seamKey } : { tol: fieldNum('tol'), face: fieldNum('face'), flow: flowAsked(), seamKey: d.seamsNow() };
        // the painting kept is the edited one now, in the same instance: its solid built before is stale
        if (E.from === 'painting') solidAgain(E.k); else solidKeep(E.k.worker);
        const k = E.k;
        E.k = null;
        out.secs = (performance.now() - t0) / 1000;
        teardown();
        await finish(out, asked);
        const ed = out.info.edited ?? {};
        const n = ed.regions ?? 0, u = ed.unpainted ?? 0;
        status(`Edited by hand: ${n} region${n === 1 ? '' : 's'} changed, ${u} facet${u === 1 ? '' : 's'} unpainted.`);
        void k;
      } else {
        // the instance of its own ends with the editing; the painting's lets the editing go
        if (E.from === 'input') stopOwn();
        else if (E.k) run({ kind: 'editClose' });
        teardown();
      }
      return true;
    });
    return E.leaving;
  }
  // the instance the editing from the input made, let go (nothing applied)
  function stopOwn() {
    const k = E.k;
    E.k = null;
    if (!k) return;
    k.worker?.terminate();
    if (k.here) self.untessellatorForget?.();
  }
  function teardown() {
    patchLeave(true);
    E.on = false;
    E.leaving = null;
    E.building = false;
    E.painting = null;
    E.stroke = null;
    // the requests still unanswered are this editing's, not the next one's
    E.gen++;
    E.busy = 0;
    hideMenu();
    unbuild();
    group.visible = false;
    root.visible = !lab.view;
    $('edit').setAttribute('aria-pressed', 'false');
    panel.hidden = true;
    barState();
    setMode(S.mode);
  }
  // let go at once, nothing applied (a new file, a new painting: the instance goes with them)
  function drop() {
    if (!E.on) return;
    if (E.from === 'input') stopOwn();
    E.k = null;
    teardown();
  }
  // before a painting started from the bar: the edits not applied, or a painting edited by hand shown, given up only
  // when the user says so; false: not painted
  function mayPaint() {
    if (E.on && E.changed && !confirm('Paint again? The edits not applied yet are lost.')) return false;
    if (!E.on && S.edited && !confirm('The painting shown was edited by hand. Paint again and lose the edits?')) return false;
    drop();
    return true;
  }
  // a click on Surfaces, B-rep, STEP or Back while editing: the edits applied first, then the click as ever
  for (const id of ['surfaces', 'brep', 'step', 'back']) {
    $(id).addEventListener('click', (e) => {
      if (!E.on) return;
      e.stopImmediatePropagation();
      leave().then((left) => { if (left && id !== 'back') $(id).click(); });
    }, true);
  }
  $('edit').addEventListener('click', () => (E.on ? leave() : enter()));
  return { press, ringSize, button, recolour: () => recolour(), borders: borderDraw, mayPaint, drop, leave, enter, fix, escape, get kept() { return E.from === 'input' && !E.changed ? null : E.k; }, get changed() { return E.changed; }, get seamKey() { return E.on ? E.seamKey : null; }, get on() { return E.on; } };
}
