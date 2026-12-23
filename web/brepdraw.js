// The drawing the B-rep state (brep.js) and the solid from the surfaces' state (surfsolid.js) share, so the two
// dashboards read alike: the module's records read, the markers (dots, lines through the part, the solid's edges as
// its outline, facets filled, the ring round the item framed), the camera framed on an item, and the volume view
// (the part drawn by its facets, each moved toward its face of the solid by its gap and coloured by it). Each state
// makes its own with `drawKit(d, B, group, gapShow)`: its deps, its state (`mark`, `gaps`, `gapMesh`, `exag`,
// `volume` are read and set here), the group its markers go in and the volume view's.
import * as THREE from 'three';

// one colour a class, told apart by colour-blind viewers (Okabe and Ito's palette), each on a black casing so it reads
// over any colouring and either theme: the faults as dots and thick lines, the solid's edges as thin ones (white the
// lines and the vertices, the solid's skeleton), the faces left as facets filled
export const C = {
  off: '#d55e00', unmet: '#cc79a7', corner: '#f0e442', pair: '#56b4e9', tangent: '#9a9a9a',
  line: '#ffffff', circle: '#e69f00', bspline: '#009e73', vertex: '#ffffff', demoted: '#d55e00', none: '#8d8d8d',
  fails: '#d55e00', warns: '#f0e442', noted: '#9a9a9a', open: '#d55e00', crowded: '#cc79a7', sameWay: '#f0e442', stacked: '#56b4e9',
};
export const KINDS = ['line', 'circle', 'B-spline'];
// the volume view: the solid's face outside the mesh's facet (it adds volume), inside it (it takes), on it
export const GAP = { adds: '#d55e00', takes: '#0072b2', none: '#f0f0f0' };
// a curved face's facet is drawn with each side in four: its fifteen points row by row (ROW: each row's first), as
// the module gives their vectors (gap.rs)
const PARTS = 4, ROW = [0, 5, 9, 12, 14];

export function drawKit(d, B, group, gapShow) {
  const { S, camera, controls, wideSegments, DISC, fmt, partSize, wideLines } = d;
  const colour = (c) => new THREE.Color(c);

  // ── reading the module's records ─────────────────────────────────────────
  const f32 = (dv, o) => dv.getFloat32(o, true), u32 = (dv, o) => dv.getUint32(o, true);
  const v3 = (dv, o) => [f32(dv, o), f32(dv, o + 4), f32(dv, o + 8)];
  const records = (buf, size) => { const dv = new DataView(buf ?? new ArrayBuffer(0)); return { dv, n: Math.floor(dv.byteLength / size) }; };

  // ── drawing ──────────────────────────────────────────────────────────────
  function clear() {
    group.traverse((o) => { if (o.userData.wide) wideLines.delete(o.userData.wide); o.geometry?.dispose(); if (o.material && o.material.map !== DISC) o.material.dispose?.(); });
    group.clear();
    B.mark = null;
  }
  // dots `size` pixels wide on a dark halo, through the part (few, drawn last)
  function dots(points, col, size = 9) {
    const geo = new THREE.BufferGeometry();
    geo.setAttribute('position', new THREE.Float32BufferAttribute(points.flat(), 3));
    const halo = new THREE.Points(geo, new THREE.PointsMaterial({ size: size + 4, sizeAttenuation: false, color: 0x000000, map: DISC, alphaTest: 0.5, depthTest: false, transparent: true }));
    const dot = new THREE.Points(geo, new THREE.PointsMaterial({ size, sizeAttenuation: false, color: colour(col), map: DISC, alphaTest: 0.5, depthTest: false, transparent: true }));
    halo.renderOrder = 30; dot.renderOrder = 31;
    for (const p of [halo, dot]) p.raycast = () => {};
    return [halo, dot];
  }
  // lines through the part, on a dark halo
  function throughLines(seg, col, width) {
    const out = [wideSegments(seg, new THREE.Color(0x000000), width + 3, 26), wideSegments(seg, colour(col), width, 27)];
    for (const l of out) { l.material.depthTest = false; l.material.transparent = true; }
    return out;
  }
  // the solid's edges as the part's outline: in front of the part as drawn, behind it faint. Each drawn pulled toward
  // the eye by a little of its distance, so an edge on a curved face (between its facets' chords) is not hidden by them
  function outline(seg, col) {
    const casing = wideSegments(seg, new THREE.Color(0x000000), 4.5, 20), front = wideSegments(seg, colour(col), 2.2, 21), back = wideSegments(seg, colour(col), 1.5, 19);
    for (const [l, key] of [[casing, 'casing'], [front, 'front']]) {
      l.material.onBeforeCompile = (sh) => { sh.vertexShader = sh.vertexShader.replace('vec4 end = modelViewMatrix * vec4( instanceEnd, 1.0 );', 'vec4 end = modelViewMatrix * vec4( instanceEnd, 1.0 );\n\t\t\tstart.xyz *= 0.998; end.xyz *= 0.998;'); };
      l.material.customProgramCacheKey = () => `brep-edge-${key}`;
    }
    Object.assign(back.material, { depthTest: false, transparent: true, opacity: 0.3 });
    return [back, casing, front];
  }
  // facets filled half transparent over the part's own
  function fill(tris, col, opacity) {
    const geo = new THREE.BufferGeometry();
    geo.setAttribute('position', new THREE.Float32BufferAttribute(tris.flat(2), 3));
    const m = new THREE.Mesh(geo, new THREE.MeshBasicMaterial({ color: colour(col), transparent: true, opacity, side: THREE.DoubleSide, depthWrite: false, polygonOffset: true, polygonOffsetFactor: -2, polygonOffsetUnits: -4 }));
    m.renderOrder = 8; m.raycast = () => {};
    return [m];
  }
  // a ring round the item framed or clicked
  const RING = (() => {
    const c = document.createElement('canvas'); c.width = c.height = 64;
    const g = c.getContext('2d');
    g.lineWidth = 10; g.strokeStyle = '#000'; g.beginPath(); g.arc(32, 32, 25, 0, 2 * Math.PI); g.stroke();
    g.lineWidth = 5; g.strokeStyle = '#fff'; g.beginPath(); g.arc(32, 32, 25, 0, 2 * Math.PI); g.stroke();
    return new THREE.CanvasTexture(c);
  })();
  function markAt(p) {
    if (B.mark) { group.remove(B.mark); B.mark.geometry.dispose(); B.mark.material.dispose(); B.mark = null; }
    if (!p) return;
    const geo = new THREE.BufferGeometry();
    geo.setAttribute('position', new THREE.Float32BufferAttribute(p, 3));
    B.mark = new THREE.Points(geo, new THREE.PointsMaterial({ size: 30, sizeAttenuation: false, map: RING, transparent: true, depthTest: false }));
    B.mark.renderOrder = 40; B.mark.raycast = () => {};
    group.add(B.mark);
  }

  // a volume, and a number with its sign
  const mm3 = (x) => `${Math.abs(x) >= 1 ? x.toFixed(3) : fmt(x)} mm³`;
  const signed = (x, said) => `${x > 0 ? '+' : x < 0 ? '−' : ''}${said(Math.abs(x))}`;

  // ── the volume view: where the solid's volume differs from the mesh's ──────
  // the module's answer read: each facet's face, its points' vectors to that face's surface, and the part's facets
  // as points to draw (a facet of a curved face its fifteen, any other its corners)
  function readGaps(out) {
    const face = new Uint32Array(out.facets), vec = new Float32Array(out.vectors), faces = out.info.faces, n = face.length;
    const corners = S.corners ?? d.facetsGeometry().getAttribute('position').array;
    if (corners.length !== 9 * n) return { error: 'the facets shown are not those the solid was built from' };
    // each facet's first point drawn, first vector (none: its face is none) and first triangle drawn
    const point = new Uint32Array(n + 1), from = new Uint32Array(n), tri = new Uint32Array(n + 1);
    let at = 0;
    for (let t = 0; t < n; t++) {
      const f = faces[face[t]], curved = !!f?.curved;
      from[t] = at;
      if (f) at += curved ? 15 : 3;
      point[t + 1] = point[t] + (curved ? 15 : 3);
      tri[t + 1] = tri[t] + (curved ? PARTS * PARTS : 1);
    }
    if (4 * at !== vec.length) return { error: 'the gaps measured are not of these facets' };
    // the gap the colours run to: all but the largest fiftieth of the gaps that are any, so one face far off its
    // facets does not leave the others without colour
    const some = [];
    const step = Math.max(1, Math.floor(at / 200000));
    for (let i = 0; i < at; i += step) { const g = Math.abs(vec[4 * i + 3]); if (g > 0) some.push(g); }
    some.sort((a, b) => a - b);
    const largest = faces.reduce((m, f) => Math.max(m, Math.abs(f.worst)), 0);
    const scale = some.length ? some[Math.min(some.length - 1, Math.floor(0.98 * some.length))] : largest;
    return { info: out.info, faces, face, vec, corners, point, from, tri, scale: scale || largest, largest, secs: out.secs };
  }
  // how many times the gaps are drawn when none was chosen: the gaps the colours run to drawn a fiftieth of the
  // part's size, in round numbers; and the most the slider gives
  function exagAuto(G) {
    if (!(G.scale > 0)) return 1;
    const want = 0.02 * partSize() / G.scale, p = 10 ** Math.floor(Math.log10(Math.max(want, 1)));
    return Math.max(1, Math.min(1e6, [1, 2, 5, 10].map((m) => m * p).find((x) => x >= want * 0.75) ?? 10 * p));
  }
  const exagMost = (G) => Math.max(100, 50 * exagAuto(G));
  const exagSaid = (k) => `×${k < 10 ? +k.toFixed(1) : Math.round(k).toLocaleString('en-US')}`;
  function gapClear() {
    for (const o of [...gapShow.children]) { gapShow.remove(o); o.geometry.dispose(); o.material.dispose(); }
    B.gapMesh = null;
  }
  // every point drawn where it is on its facet, moved by its vector `k` times
  function gapPlace(k) {
    const G = B.gaps, m = B.gapMesh;
    if (!m || !G || G.error) return;
    const pos = m.geometry.getAttribute('position'), p = pos.array, { corners, vec, face, faces, from } = G;
    let o = 0;
    for (let t = 0; t < face.length; t++) {
      const c = 9 * t, f = faces[face[t]];
      let v = f ? 4 * from[t] : -1;
      const put = (wa, wb, wc) => {
        for (let x = 0; x < 3; x++) p[o++] = wa * corners[c + x] + wb * corners[c + 3 + x] + wc * corners[c + 6 + x] + (v < 0 ? 0 : k * vec[v + x]);
        if (v >= 0) v += 4;
      };
      if (f?.curved) for (let j = 0; j <= PARTS; j++) for (let i = 0; i <= PARTS - j; i++) put(1 - (i + j) / PARTS, i / PARTS, j / PARTS);
      else { put(1, 0, 0); put(0, 1, 0); put(0, 0, 1); }
    }
    pos.needsUpdate = true;
    m.geometry.computeBoundingSphere();
    m.geometry.computeBoundingBox();
  }
  // the part as the volume view draws it: its facets (a curved face's in sixteen), each point coloured by its gap
  function gapDraw() {
    gapClear();
    const G = B.gaps;
    if (!B.volume || !G || G.error) return;
    const { face, faces, vec, from, point, tri } = G, n = face.length, nv = point[n];
    const col = new Uint8Array(3 * nv), index = new Uint32Array(3 * tri[n]);
    const none = colour(GAP.none), adds = colour(GAP.adds), takes = colour(GAP.takes), c = new THREE.Color();
    let o = 0;
    for (let t = 0; t < n; t++) {
      const f = faces[face[t]], count = point[t + 1] - point[t], first = point[t];
      for (let i = 0; i < count; i++) {
        const g = f ? vec[4 * (from[t] + i) + 3] : 0;
        // by the gap's square root, so a small gap shows its side too (the scale's bar runs the same)
        c.copy(none).lerp(g > 0 ? adds : takes, G.scale > 0 ? Math.sqrt(Math.min(1, Math.abs(g) / G.scale)) : 0);
        col[3 * (first + i)] = Math.round(255 * c.r); col[3 * (first + i) + 1] = Math.round(255 * c.g); col[3 * (first + i) + 2] = Math.round(255 * c.b);
      }
      if (count === 3) { index[o++] = first; index[o++] = first + 1; index[o++] = first + 2; continue; }
      for (let j = 0; j < PARTS; j++) {
        for (let i = 0; i < PARTS - j; i++) {
          const a = first + ROW[j] + i, b = first + ROW[j + 1] + i;
          index[o++] = a; index[o++] = a + 1; index[o++] = b;
          if (i < PARTS - j - 1) { index[o++] = a + 1; index[o++] = b + 1; index[o++] = b; }
        }
      }
    }
    const geo = new THREE.BufferGeometry();
    geo.setAttribute('position', new THREE.BufferAttribute(new Float32Array(3 * nv), 3));
    geo.setAttribute('color', new THREE.BufferAttribute(col, 3, true));
    geo.setIndex(new THREE.BufferAttribute(index, 1));
    B.gapMesh = new THREE.Mesh(geo, new THREE.MeshStandardMaterial({ vertexColors: true, flatShading: true, side: THREE.DoubleSide, roughness: 0.7 }));
    gapShow.add(B.gapMesh);
    B.exag ??= exagAuto(G);
    gapPlace(B.exag);
  }
  // the facet of the volume view under the pointer (undefined: none)
  const picker = new THREE.Raycaster(), pointer = new THREE.Vector2();
  function gapFacet(e) {
    const G = B.gaps;
    if (!B.gapMesh || !gapShow.visible || !G || G.error) return undefined;
    const r = d.renderer.domElement.getBoundingClientRect();
    pointer.set(((e.clientX - r.left) / r.width) * 2 - 1, -((e.clientY - r.top) / r.height) * 2 + 1);
    picker.setFromCamera(pointer, camera);
    const hit = picker.intersectObject(B.gapMesh, false)[0];
    if (!hit || hit.faceIndex == null) return undefined;
    // the facet whose triangles hold the one hit
    let lo = 0, hi = G.face.length - 1;
    while (lo < hi) { const m = (lo + hi + 1) >> 1; if (G.tri[m] <= hit.faceIndex) lo = m; else hi = m - 1; }
    return lo;
  }

  // ── the rows' places ──
  const boxOf = (pts) => new THREE.Box3().setFromPoints(pts.map((p) => new THREE.Vector3(...p)));
  const mid = (pts) => { const b = boxOf(pts); return b.getCenter(new THREE.Vector3()).toArray(); };
  // the point halfway along a polyline's vertices (between the middle two of an even count)
  const halfway = (p) => (p.length % 2 ? p[(p.length - 1) / 2] : p[p.length / 2 - 1].map((x, k) => (x + p[p.length / 2][k]) / 2));

  // a swatch, outlined (a white one shows on the light theme)
  const sw = (c, shape = '') => `<span class="sw ${shape}" style="background:${c};box-shadow:inset 0 0 0 1px rgba(0,0,0,.45)"></span>`;
  // the camera on `pts`, looking from where it is: the item and some of the part round it in view
  function frameOn(pts) {
    const box = boxOf(pts), c = box.getCenter(new THREE.Vector3());
    const r = Math.max(box.getSize(new THREE.Vector3()).length() / 2, 0.04 * partSize());
    const dir = camera.position.clone().sub(controls.target).normalize();
    const dist = 1.4 * r / Math.sin(THREE.MathUtils.degToRad(camera.fov / 2));
    controls.target.copy(c);
    camera.position.copy(c).addScaledVector(dir, dist);
    camera.near = Math.min(partSize() / 1000, Math.max(partSize() * 1e-8, dist * 0.05));
    camera.updateProjectionMatrix();
    controls.update();
  }
  return { colour, f32, u32, v3, records, clear, dots, throughLines, outline, fill, markAt, mm3, signed, readGaps, exagAuto, exagMost, exagSaid, gapClear, gapPlace, gapDraw, gapFacet, boxOf, mid, halfway, sw, frameOn };
}
