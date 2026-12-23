// The solid from the surfaces (experimental, RFC 0006): the painting kept built into a solid from its groups'
// surfaces alone (`surfaces_solid()`, brep::build_from_surfaces), the mesh read only as each face's points, so a mesh
// that is no solid is built all the same. A view of its own on the experimental bar: the part's facets in the
// painting's colours, faded, the solid's edges and corners over them, those away from the mesh past their tolerance
// (times the slider's factor) highlighted, and a dashboard: the solid (built or refused, and where), its volume
// against the mesh's, its tolerance against the gaps between the facets and its faces (`surfaces_gaps()`: max added,
// max removed), its intersections by class, and B-rep's volume view on it. The drawing is B-rep's (brepdraw.js).
// Taken from app.js as brep.js is: `surfSolidState(deps)` gives the state, app.js calls it where the painting changes.
import * as THREE from 'three';
import { C, KINDS, GAP, drawKit } from './brepdraw.js';

// away from the mesh: the edges thick, the corners ringed; placed by the points and tangent: grey, observed only
const AWAY = '#d55e00', AWAY_CORNER = '#cc79a7', PLACED = '#8d8d8d', TANGENT = '#9a9a9a';
const HOW = ['in closed form', 'through its contacts', 'bridged across a gap in the mesh'];
// a corner placed by the points: past this conditioning its surfaces do not fix it (brep::PLACED_BY_POINTS)
const PLACED_BY_POINTS = 1000;
// an edge whose surfaces cross under this angle (degrees) is tangent
const TANGENT_DEG = 1;

export function surfSolidState(d) {
  const { $, S, camera, groupOf, keptRun, status, escHtml, fmt, showSurfaces, lab, labRoot, labPanel, labClear, labPressed, hidePainting, leaveOthers, solidOffer, cloudPoints, partSize } = d;
  const group = new THREE.Group(), gapShow = new THREE.Group();
  gapShow.visible = false;
  // `on`: the view shown; `k`: the painting kept it was built for; `solid`: the module's answer read (null while
  // asked); `gaps`: the gaps' (null while asked); `rows`, `shown`, `at`, `said`, `framed`: as B-rep's; `limit`: the
  // slider's factor of the tolerance past which an edge or corner is away
  const Z = { on: false, k: null, solid: null, gaps: null, gapsFor: null, rows: [], shown: {}, at: {}, said: null, framed: null, mark: null, times: {}, volume: false, exag: null, gapMesh: null, limit: 1 };
  window.untessellatorSurfSolid = Z;
  const K = drawKit(d, Z, group, gapShow);
  const { colour, f32, u32, v3, records, clear, dots, throughLines, outline, markAt, mm3, signed, readGaps, exagAuto, exagMost, exagSaid, gapClear, gapPlace, gapDraw, gapFacet, halfway, sw, frameOn } = K;
  const OFF = new Set(['vertices', 'tangent']);
  const shownRow = (id) => Z.shown[id] ?? !OFF.has(id);
  const NONE_ID = 0xffffffff;
  const name = (id) => (id === NONE_ID ? 'a face' : groupOf(id)?.name ?? `group ${id}`);
  const names = (ids) => (ids.length <= 2 ? ids.map(name).join(' and ') : `${ids.slice(0, -1).map(name).join(', ')} and ${name(ids.at(-1))}`);
  const TITLE = 'Solid from surfaces';

  // ── the module's answer ──────────────────────────────────────────────────
  function readSolid(out) {
    if (out.error) return { error: out.error, at: out.at ?? null, more: out.more ?? 0 };
    const es = records(out.edges, 32), is = records(out.edgeInfo, 40), vs = records(out.vertices, 28);
    const segs = new Map();
    for (let i = 0; i < es.n; i++) {
      const o = 32 * i, e = u32(es.dv, o + 28);
      if (!segs.has(e)) segs.set(e, []);
      segs.get(e).push(...v3(es.dv, o), ...v3(es.dv, o + 12));
    }
    const edges = [];
    for (let i = 0; i < is.n; i++) {
      const o = 40 * i, seg = segs.get(i) ?? [], pts = [];
      for (let j = 0; j < seg.length; j += 3) pts.push(seg.slice(j, j + 3));
      let length = 0;
      for (let j = 6; j <= seg.length; j += 6) length += Math.hypot(seg[j - 3] - seg[j - 6], seg[j - 2] - seg[j - 5], seg[j - 1] - seg[j - 4]);
      edges.push({ id: i, kind: u32(is.dv, o), groups: [u32(is.dv, o + 4), u32(is.dv, o + 8)], away: f32(is.dv, o + 12), where: v3(is.dv, o + 16), tol: f32(is.dv, o + 28), angle: f32(is.dv, o + 32), how: u32(is.dv, o + 36), seg, pts, length });
    }
    const vertices = [];
    for (let i = 0; i < vs.n; i++) {
      const o = 28 * i;
      vertices.push({ id: i, at: v3(vs.dv, o), away: f32(vs.dv, o + 12), tol: f32(vs.dv, o + 16), cond: f32(vs.dv, o + 20), faces: u32(vs.dv, o + 24) });
    }
    return { info: out.info, step: out.step, edges, vertices };
  }
  // past the limit: away more than the tolerance times the slider's factor (not measured: past it)
  const past = (x) => !(x.away <= x.tol * Z.limit);
  const ratio = (x) => (x.tol > 0 ? x.away / x.tol : x.away);

  // ── the rows ─────────────────────────────────────────────────────────────
  function rows() {
    const out = [], Y = Z.solid;
    const row = (section, id, label, col, items, draw, more = {}) => out.push({ section, id, label, col, items, draw, ...more });
    if (Y?.error) {
      if (Y.at) row('solid', 'refused', 'where it was refused', AWAY, [{ at: Y.at, pts: [Y.at], text: `Refused here: ${Y.error}` }], (items) => dots(items.map((x) => x.at), AWAY, 13), { title: 'Where the build from the surfaces stopped', shape: 'dot' });
      return out;
    }
    if (!Y) return out;
    const edgeItem = (e) => ({ at: e.away > 0 && Number.isFinite(e.where[0]) && past(e) ? e.where : halfway(e.pts), pts: e.pts, groups: e.groups.filter((g) => g !== NONE_ID), edge: e,
      text: `Edge ${e.id + 1}: a ${KINDS[e.kind] ?? 'curve'} between ${names(e.groups)}, found ${HOW[e.how] ?? ''}; ${fmt(e.length)} mm long; ${Number.isFinite(e.away) ? `away from the mesh by up to ${fmt(e.away)} mm (${ratio(e).toPrecision(3)}x its tolerance ${fmt(e.tol)} mm) at the ring` : 'away from the mesh: not measured'}; its surfaces cross there at ${Number.isFinite(e.angle) ? e.angle.toFixed(1) : '?'}°` });
    for (let k = 0; k < 3; k++) {
      const edges = Y.edges.filter((e) => e.kind === k), col = [C.line, C.circle, C.bspline][k];
      row('cross', ['lines', 'circles', 'bsplines'][k], `edges as ${['lines', 'circles', 'B-splines'][k]}`, col, edges.map(edgeItem),
        () => (edges.length ? outline(edges.flatMap((e) => e.seg), col) : []), { title: `The solid's edges whose curve is a ${KINDS[k]}: bright where the part does not hide them, faint behind it`, shape: 'line' });
    }
    const away = Y.edges.filter(past).sort((a, b) => ratio(b) - ratio(a));
    row('cross', 'away', 'edges away from the mesh', AWAY, away.map(edgeItem),
      (items) => [...throughLines(items.flatMap((x) => x.edge.seg), AWAY, 4), ...dots(items.map((x) => x.at), AWAY)],
      { title: 'Edges farther from the borders of their faces\' facets than their tolerance times the factor below: the surfaces put them where the mesh is not (the wrong branch, a corner slid along a tangency, a gap in the mesh bridged). The farthest first, its farthest point dotted', shape: 'line' });
    const cornerItem = (v) => ({ at: v.at, pts: [v.at], vertex: v,
      text: `${v.faces >= 3 ? `Corner of ${v.faces} faces` : 'The vertex of a closed edge'}: ${Number.isFinite(v.away) ? `away from the mesh by ${fmt(v.away)} mm (${ratio(v).toPrecision(3)}x its tolerance ${fmt(v.tol)} mm)` : 'away: not measured'}${v.faces >= 3 ? `; it moves ${Number.isFinite(v.cond) ? v.cond.toPrecision(3) : 'without bound'} times its surfaces' error${v.cond > PLACED_BY_POINTS ? ' (its surfaces near tangent: the points placed it)' : ''}` : ''}` });
    const corners = Y.vertices.filter((v) => v.faces >= 3);
    const awayC = corners.filter(past).sort((a, b) => ratio(b) - ratio(a));
    row('cross', 'awayCorners', 'corners away from the mesh', AWAY_CORNER, awayC.map(cornerItem), (items) => dots(items.map((x) => x.at), AWAY_CORNER, 12),
      { title: 'Corners farther from the borders of their faces\' facets than their tolerance times the factor below; the farthest first', shape: 'dot' });
    const tangent = Y.edges.filter((e) => e.angle < TANGENT_DEG).sort((a, b) => a.angle - b.angle);
    row('cross', 'tangent', 'tangent edges', TANGENT, tangent.map(edgeItem), (items) => throughLines(items.flatMap((x) => x.edge.seg), TANGENT, 2),
      { title: `Edges whose two surfaces cross at under ${TANGENT_DEG}°: where the surfaces meet is unsure along them, and their corners are the points' to place`, shape: 'line' });
    const placed = corners.filter((v) => v.cond > PLACED_BY_POINTS).sort((a, b) => b.cond - a.cond);
    row('cross', 'placed', 'corners placed by the points', PLACED, placed.map(cornerItem), (items) => dots(items.map((x) => x.at), PLACED, 7),
      { title: `Corners whose surfaces do not fix them (they move over ${PLACED_BY_POINTS} times their surfaces' error): the faces' points placed them. Observed, not faults`, shape: 'dot' });
    row('cross', 'vertices', 'vertices', C.vertex, Y.vertices.map(cornerItem),
      (items) => { if (!items.length) return []; const c = cloudPoints(); const col = new Float32Array(3 * items.length); const w = colour('#ffffff'); for (let i = 0; i < items.length; i++) w.toArray(col, 3 * i); c.set(new Float32Array(items.flatMap((x) => x.at)), col); for (const o of c.objects) { o.visible = true; o.userData.clouds = false; } return c.objects; },
      { title: 'The solid\'s vertices, where its edges end (hidden behind the part)', shape: 'dot' });
    // the faces whose largest gap to the facets is past the tolerance, outward and inward (the gaps measured)
    const G = Z.gaps && !Z.gaps.error ? Z.gaps : null, tol = Y.info.tolerance;
    if (G) {
      const faceItem = (f) => ({ face: f, at: f.at, pts: f.box, groups: f.group == null ? [] : [f.group],
        text: `${f.group == null ? 'A face' : name(f.group)}: its largest gap to its facets ${fmt(Math.abs(f.worst))} mm ${f.worst > 0 ? 'outside them (the solid adds there)' : 'inside them (the solid takes there)'}, against the tolerance ${fmt(tol)} mm; ${signed(f.added, mm3)} added and ${signed(f.removed, mm3)} taken over ${f.facets} facets` });
      const outward = G.info.faces.filter((f) => f.worst > tol).sort((a, b) => b.worst - a.worst);
      const inward = G.info.faces.filter((f) => f.worst < -tol).sort((a, b) => a.worst - b.worst);
      row('tolerance', 'outward', 'faces outside the facets past it', GAP.adds, outward.map(faceItem), () => [], { title: 'The faces lying outside their facets by more than the tolerance somewhere; the farthest first', shape: 'fill', plain: true });
      row('tolerance', 'inward', 'faces inside the facets past it', GAP.takes, inward.map(faceItem), () => [], { title: 'The faces lying inside their facets by more than the tolerance somewhere; the farthest first', shape: 'fill', plain: true });
    }
    return out;
  }
  function redraw() {
    clear();
    Z.rows = rows();
    for (const r of Z.rows) {
      r.objects = r.items.length ? r.draw(r.items) : [];
      for (const o of r.objects) { o.visible = shownRow(r.id); group.add(o); }
    }
    const at = Z.said ?? Z.rows.find((r) => r.id === Z.framed?.row)?.items[Z.at[Z.framed?.row]];
    markAt(at?.at ?? null);
  }

  // ── the dashboard ────────────────────────────────────────────────────────
  const pct = (x, of) => (of ? ` (${signed((100 * x) / of, (y) => (y === 0 ? '0' : y.toPrecision(3)))}%)` : '');
  const limitSaid = () => `×${Z.limit < 1 ? Z.limit.toFixed(2) : Z.limit.toPrecision(2)}`;
  function volumes(i) {
    const mesh = Number.isFinite(i.meshVolume) ? i.meshVolume : null, facets = i.facetsVolume, solid = i.volume;
    const base = mesh ?? (Number.isFinite(facets) ? facets : null);
    const other = Z.k?.built?.info?.volume;
    const delta = base != null && Number.isFinite(solid) ? `${signed(solid - base, mm3)}${pct(solid - base, base)}` : '–';
    return `<table class="brep-vol">
      <tr title="${mesh != null ? 'The volume the mesh encloses, its facets closed as a solid' : 'The mesh is no solid: the facets\' own signed volume as given, whatever their holes and stacks (approximate)'}"><td>${mesh != null ? 'Mesh volume' : 'Facets\' volume (approximate)'}</td><td>${base != null ? mm3(base) : '–'}</td></tr>
      <tr title="The solid's volume, measured from its faces as read back from the STEP text"><td>Solid's volume</td><td>${Number.isFinite(solid) ? mm3(solid) : 'not measured'}</td></tr>
      <tr title="The solid's volume less the mesh's (or the facets'), also in per cent of it"><td>Delta</td><td>${delta}</td></tr>
      <tr title="The volume of the solid the mesh build makes of the same painting, once the STEP button has built it${Number.isFinite(other) && Number.isFinite(solid) ? `; this one ${signed(solid - other, mm3)} against it` : ''}"><td>Mesh build's</td><td>${Number.isFinite(other) ? mm3(other) : Z.k?.refused ? 'refused' : 'not built'}</td></tr></table>`;
  }
  function tolerance(Y) {
    const tol = Y.info.tolerance, G = Z.gaps;
    let html = `<div>The solid's tolerance ${fmt(tol)} mm (the widest of its faces' own).</div>`;
    if (!G) return `${html}<div>Measuring the gaps…</div>`;
    if (G.error) return `${html}<div class="error">${escHtml(G.error)}</div>`;
    const faces = G.info.faces, out = faces.reduce((m, f) => (f.worst > (m?.worst ?? 0) ? f : m), null), inn = faces.reduce((m, f) => (f.worst < (m?.worst ?? 0) ? f : m), null);
    const line = (label, f, id, title) => `<div class="dash-row" title="${title}"><span>${label}</span><span class="n${f && Math.abs(f.worst) > tol ? ' error' : ''}">${f ? `${fmt(Math.abs(f.worst))} mm` : 'none'}</span>${f ? `<span class="brep-step"><button data-face="${id}" title="Frame it">${escHtml(f.group == null ? 'a face' : name(f.group))}</button></span>` : ''}</div>`;
    html += line('Max added', out, 'out', 'The largest gap where the solid lies outside the mesh\'s facets: red past the tolerance');
    html += line('Max removed', inn, 'in', 'The largest gap where the solid lies inside the mesh\'s facets: red past the tolerance');
    const net = G.info.added + G.info.removed, i = Y.info, base = Number.isFinite(i.meshVolume) ? i.meshVolume : null;
    const rest = base != null && Number.isFinite(i.volume) ? i.volume - base - net : null;
    html += `<div>Between the facets and the solid's faces: ${signed(G.info.added, mm3)} added, ${signed(G.info.removed, mm3)} removed.${rest === null ? '' : ` The rest of the delta, ${signed(rest, mm3)}, lies along the faces' borders.`}</div>`;
    return html;
  }
  function render() {
    if (!Z.on) return;
    const k = Z.k, Y = Z.solid;
    let html = `<div class="dash-title"><b>${TITLE}</b><span class="count"></span><button class="close" data-close title="Leave ${TITLE}">×</button></div>`;
    html += `<div class="dash-head"><b>The solid</b></div>`;
    if (!k) html += '<div>Paint the part first: the solid is built from its painting.</div>';
    else if (!Y) html += '<div>Building the solid from the surfaces…</div>';
    else if (Y.error) {
      html += `<div class="brep-verdict"><span class="warn-sign">⚠</span> Refused: ${escHtml(Y.error)}${Y.more ? ` (and ${Y.more} more)` : ''}</div>`;
      if (Y.at) html += `<div class="dash-row"><span class="brep-step"><button data-go="refused" title="Frame where it was refused">where</button></span></div>`;
    } else {
      const i = Y.info, bad = i.readBack == null || !i.closed || i.blockers?.length;
      html += `<div class="brep-verdict">${bad ? '<span class="warn-sign">⚠</span> ' : ''}${escHtml((i.readBack ?? `not read back (${i.readBackError})`).replace(/\s*\n\s*/g, '; '))}</div>`;
      const kinds = Object.entries(i.faces).filter(([, n]) => n > 0).map(([kind, n]) => `${n} ${n === 1 ? kind : kind === 'torus' ? 'tori' : kind === 'patch' ? 'patches' : `${kind}s`}`).join(', ');
      html += `<div>${i.bodies} ${i.bodies === 1 ? 'body' : 'bodies'}, ${i.closed ? 'closed' : 'not closed'} as read back; ${i.surfaceFaces} faces (${kinds}); ${i.edges} edges (${i.lines} lines, ${i.circles} circles, ${i.bsplines} B-splines: ${i.closedForm} in closed form, ${i.contacts} through their contacts, ${i.bridged} bridged); ${i.corners} corners, ${i.placed} placed by the points.</div>`;
      if (i.checks) html += `<div title="The checks a modeller's reader makes of the file">Checks: ${escHtml(i.checks)}</div>`;
      if (i.blockers?.length) html += `<div class="error">Not a valid solid: ${escHtml(i.blockers.join('; '))}</div>`;
      html += `<div class="dash-row"><button data-download title="Download the solid built from the surfaces as STEP (${escHtml(stem())}-surfaces.step)">Download STEP</button></div>`;
      html += `<div class="dash-head"><b>Volume</b></div>${volumes(i)}`;
      html += `<div class="dash-head"><b>Tolerance</b></div>${tolerance(Y)}`;
    }
    const step = (r) => {
      const n = r.items.length, i = Math.min(Z.at[r.id] ?? 0, Math.max(0, n - 1));
      const nav = n ? `<span class="brep-step"><button data-prev="${r.id}" title="The one before (frame it)">‹</button><button data-go="${r.id}" title="Frame it">${i + 1} of ${n}</button><button data-next="${r.id}" title="The next (frame it)">›</button></span>` : '';
      return `<div class="dash-row brep-row${n ? '' : ' zero'}" title="${escHtml(r.title ?? '')}">${r.plain ? '' : `<input type="checkbox" data-show="${r.id}"${shownRow(r.id) ? ' checked' : ''}>`}${sw(r.col, r.shape)}<span>${escHtml(r.label)}</span><span class="n">${n}</span>${nav}</div>`;
    };
    for (const r of Z.rows.filter((x) => x.section === 'tolerance')) html += step(r);
    if (Y && !Y.error) {
      html += `<div class="dash-head"><b>Intersections</b></div>`;
      html += `<div class="dash-row"><label class="edit-size" title="How far from the mesh an edge or corner may lie, as a multiple of its tolerance, before it is drawn as away: ×1 the tolerance its faces were painted to; down to ×0.1 to see what is near it, up to ×10 to see only the worst">Away past <input type="range" data-limit min="0" max="100" value="${Math.round(50 + 50 * Math.log10(Z.limit))}"></label><span class="n" data-limit-said>${limitSaid()}</span></div>`;
      for (const r of Z.rows.filter((x) => x.section === 'cross')) html += step(r);
      const worst = [...Y.edges, ...Y.vertices.filter((v) => v.faces >= 3)].filter((x) => Number.isFinite(x.away)).sort((a, b) => ratio(b) - ratio(a))[0];
      if (worst) html += `<div>The farthest from the mesh: ${worst.pts ? `edge ${worst.id + 1}` : `corner ${worst.id + 1}`}, ${fmt(worst.away)} mm, ${ratio(worst).toPrecision(3)}x its tolerance ${fmt(worst.tol)} mm.</div>`;
      html += `<div class="dash-head"><b>Where the volume differs</b></div><div class="dash-row"><label title="The part drawn by its facets, each moved toward the face of the solid it lies in and coloured by the gap between the two: orange where the solid's face lies outside the facet (it adds volume there), blue where inside (it takes)"><input type="checkbox" data-volume${Z.volume ? ' checked' : ''}> Draw the gaps between the facets and the solid's faces</label></div>`;
      if (Z.volume && Z.gaps && !Z.gaps.error) {
        const G = Z.gaps, most = exagMost(G), x = Z.exag ?? exagAuto(G);
        html += `<div class="brep-scale" title="Each point's colour: the gap between the facet and the solid's face there. Blue: the face inside the facet; orange: outside it"><span>−${fmt(G.scale)}</span><span class="bar"></span><span>+${fmt(G.scale)} mm</span></div>`;
        html += `<div class="dash-row"><label class="edit-size" title="How many times its size each gap is drawn">Gaps drawn <input type="range" data-exag min="0" max="100" value="${Math.round(100 * Math.log(x) / Math.log(most))}"></label><span class="n" data-exag-said>${exagSaid(x)}</span></div>`;
      }
    } else for (const r of Z.rows.filter((x) => x.section === 'solid')) html += step(r);
    if (Z.said) {
      const g = Z.said.groups?.filter((id) => id !== NONE_ID) ?? [];
      html += `<div class="brep-said">${escHtml(Z.said.text)}${g.length ? `<div class="dash-row"><button data-surfaces title="Choose these groups in Surfaces and turn Surfaces on: their whole surfaces drawn, and the curves they meet in">Show their surfaces</button></div>` : ''}</div>`;
    }
    const t = [Z.times.solid != null ? `built in ${Z.times.solid.toFixed(2)} s` : '', Z.times.gaps != null ? `gaps measured in ${Z.times.gaps.toFixed(2)} s` : ''].filter(Boolean).join(', ');
    if (t) html += `<div class="brep-times">${t}</div>`;
    panel.innerHTML = html;
    panel.hidden = false;
  }
  const stem = () => (S.file?.name ?? 'part').replace(/\.[^.]*$/, '') || 'part';
  // the dashboard: on the right, as B-rep's (index.html's surfPanel); the side panel says what the view is
  const panel = $('surfPanel');
  const mine = () => Z.on && lab.view === 'surfaces';
  panel.addEventListener('input', (e) => {
    if (!mine()) return;
    if (e.target.dataset?.limit !== undefined) {
      Z.limit = 10 ** ((e.target.value - 50) / 50);
      const said = panel.querySelector('[data-limit-said]');
      if (said) said.textContent = limitSaid();
      Z.said = null; Z.framed = null;
      redraw();
      // the counts again, the slider kept where it is
      for (const r of Z.rows) {
        const el = panel.querySelector(`[data-show="${r.id}"]`)?.parentElement?.querySelector('.n');
        if (el) el.textContent = String(r.items.length);
      }
      return;
    }
    const G = Z.gaps;
    if (e.target.dataset?.exag === undefined || !G || G.error) return;
    Z.exag = exagMost(G) ** (e.target.value / 100);
    const said = panel.querySelector('[data-exag-said]');
    if (said) said.textContent = exagSaid(Z.exag);
    gapPlace(Z.exag);
  });
  panel.addEventListener('change', (e) => {
    if (!mine()) return;
    if (e.target.dataset?.limit !== undefined) { render(); return; }
    if (e.target.dataset?.volume !== undefined) {
      Z.volume = e.target.checked;
      if (Z.volume && Z.gaps && !Z.gaps.error) gapDraw(); else gapClear();
      gapShow.visible = Z.volume;
      // the gaps drawn by the facets in place of the faded ones
      if (Z.faded) Z.faded.visible = !Z.volume;
      render();
      return;
    }
    const id = e.target.dataset?.show;
    if (!id) return;
    Z.shown[id] = e.target.checked;
    for (const o of Z.rows.find((r) => r.id === id)?.objects ?? []) o.visible = e.target.checked;
  });
  panel.addEventListener('click', async (e) => {
    if (!mine()) return;
    const b = e.target.closest('button');
    if (!b) return;
    const ds = b.dataset;
    if (ds.close !== undefined) { labClear(); return; }
    if (ds.surfaces !== undefined && Z.said?.groups) { const g = Z.said.groups.filter((id) => id !== NONE_ID); labClear(); showSurfaces(g); return; }
    if (ds.download !== undefined && Z.solid?.step) {
      const name = `${stem()}-surfaces.step`;
      await solidOffer({ blob: new Blob([Z.solid.step], { type: 'application/step' }), name, info: Z.solid.info });
      return;
    }
    if (ds.face !== undefined && Z.gaps && !Z.gaps.error) {
      const faces = Z.gaps.info.faces, tol = Z.solid?.info?.tolerance ?? 0;
      const f = faces.reduce((m, x) => ((ds.face === 'out' ? x.worst > (m?.worst ?? 0) : x.worst < (m?.worst ?? 0)) ? x : m), null);
      if (!f) return;
      Z.framed = null;
      Z.said = { at: f.at, pts: f.box, groups: f.group == null ? [] : [f.group], text: `${f.group == null ? 'A face' : name(f.group)}: its largest gap to its facets ${fmt(Math.abs(f.worst))} mm ${f.worst > 0 ? 'outside' : 'inside'} them${Math.abs(f.worst) > tol ? ', past the tolerance' : ''}` };
      frameOn(f.box); markAt(f.at); render();
      return;
    }
    const id = ds.prev ?? ds.next ?? ds.go, r = Z.rows.find((x) => x.id === id);
    if (!r?.items.length) return;
    const n = r.items.length, moved = Z.framed?.row === id;
    Z.at[id] = ((Z.at[id] ?? 0) + (moved ? (ds.prev ? n - 1 : ds.next ? 1 : 0) : 0)) % n;
    if (!shownRow(id)) { Z.shown[id] = true; for (const o of r.objects) o.visible = true; }
    const item = r.items[Z.at[id]];
    Z.framed = { row: id };
    Z.said = item;
    frameOn(item.pts);
    markAt(item.at);
    render();
  });

  // ── asking the module ────────────────────────────────────────────────────
  async function ask(k) {
    const out = await keptRun(k, { kind: 'surfacesSolid', name: `${stem()}-surfaces` }).catch((err) => ({ error: String(err?.message ?? err), at: null }));
    if (Z.k !== k) return;
    Z.solid = readSolid(out);
    Z.times.solid = out.secs ?? null;
    status(Z.solid.error ? `Solid from surfaces: refused: ${Z.solid.error}` : `Solid from surfaces: ${Z.solid.info.solid}`, Z.solid.error ? 'error' : '');
    redraw(); render();
    if (Z.solid.error) return;
    const gaps = await keptRun(k, { kind: 'surfacesGaps' }).catch((err) => ({ error: String(err?.message ?? err) }));
    if (Z.k !== k) return;
    Z.gaps = gaps.error ? { error: gaps.error } : readGaps(gaps);
    Z.times.gaps = gaps.error ? null : gaps.secs ?? null;
    if (Z.volume) gapDraw();
    redraw(); render();
  }
  // the part's facets in the painting's colours, faded, the solid drawn over them
  function faded() {
    const out = new THREE.Group(), white = new THREE.Color(0xffffff);
    for (const m of S.meshes ?? []) {
      if (!m.geometry) continue;
      m.updateWorldMatrix(true, false);
      const geo = m.geometry.clone().applyMatrix4(m.matrixWorld);
      const c = (m.userData.groupColor ?? new THREE.Color(0x9a9a9a)).clone().lerp(white, 0.55);
      const mesh = new THREE.Mesh(geo, new THREE.MeshStandardMaterial({ color: c, flatShading: true, side: THREE.DoubleSide, roughness: 0.8, polygonOffset: true, polygonOffsetFactor: 2, polygonOffsetUnits: 4 }));
      out.add(mesh);
    }
    return out;
  }
  function enter() {
    const k = S.solid?.shown ? S.solid : null;
    if (!k) { status(`${TITLE}: paint the part first`, 'error'); return; }
    leaveOthers();
    if (lab.view) labClear();
    Z.on = true; Z.k = k; Z.solid = null; Z.gaps = null; Z.said = null; Z.framed = null; Z.at = {}; Z.times = {}; Z.exag = null; Z.volume = false;
    Z.faded = faded();
    labRoot.add(Z.faded, group, gapShow);
    group.visible = true;
    gapShow.visible = false;
    hidePainting();
    lab.view = 'surfaces';
    lab.cleanup = leave;
    labPressed('labSurfSolid');
    labPanel(TITLE, `<div>The painting's solid built from its groups' surfaces alone (RFC 0006): the mesh read only as each face's points, so a mesh that is no solid is built all the same.</div><div style="margin-top:6px">Over the part, faded in the painting's colours: the solid's edges by kind, those away from the mesh past their tolerance drawn thick, the corners away ringed. Its dashboard is on the right.</div>`);
    redraw(); render();
    ask(k);
  }
  // left by labClear (← Back, the button again, another experiment): labRoot's objects are disposed there
  function leave() {
    panel.hidden = true;
    Z.on = false; Z.k = null; Z.solid = null; Z.gaps = null; Z.said = null; Z.mark = null; Z.gapMesh = null; Z.rows = []; Z.faded = null;
    lab.cleanup = null;
  }
  // a new painting kept while shown: built for it again
  function sync() {
    if (!Z.on) return;
    const k = S.solid?.shown ? S.solid : null;
    if (k === Z.k) return;
    if (!k) { labClear(); return; }
    labClear();
    enter();
  }
  // the button: as the STEP button's painting allows (`why`: the reason there is none, or null)
  function button(why) {
    const b = $('labSurfSolid');
    if (!b) return;
    b.disabled = why !== null && !Z.on;
    b.title = why === null || Z.on ? `${TITLE} (experimental): the painting's solid built from its surfaces alone, whether or not the mesh is a solid; a dashboard of its edges and corners away from the mesh, its volume and its tolerance` : `${TITLE}: ${why}`;
  }
  // a click on the part: the marker nearest under it (within a few pixels) said in the dashboard; false when none
  function click(e) {
    if (!mine()) return false;
    const r = d.renderer.domElement.getBoundingClientRect(), v = new THREE.Vector3();
    let best = null, bestD = 10;
    for (const row of Z.rows) {
      if (!shownRow(row.id) || row.plain) continue;
      row.items.forEach((it, i) => {
        v.set(...it.at).project(camera);
        if (v.z > 1) return;
        const dx = (v.x + 1) / 2 * r.width + r.left - e.clientX, dy = (1 - v.y) / 2 * r.height + r.top - e.clientY, dd = Math.hypot(dx, dy);
        if (dd < bestD) { bestD = dd; best = { row: row.id, i, it }; }
      });
    }
    if (!best) {
      const t = gapFacet(e);
      if (t === undefined) return false;
      const G = Z.gaps, f = G.faces[G.face[t]];
      Z.framed = null;
      Z.said = { at: null, groups: f?.group == null ? [] : [f.group], text: f ? `${f.group == null ? 'A face' : name(f.group)}: its largest gap to its facets ${fmt(Math.abs(f.worst))} mm (${f.worst > 0 ? 'outside' : 'inside'} them); ${signed(f.added, mm3)} added, ${signed(f.removed, mm3)} taken` : 'A facet on no face of the solid' };
      markAt(null); render();
      return true;
    }
    Z.at[best.row] = best.i;
    Z.framed = { row: best.row };
    Z.said = best.it;
    markAt(best.it.at);
    render();
    return true;
  }
  $('labSurfSolid')?.addEventListener('click', () => (mine() ? labClear() : enter()));
  return { sync, button, click, enter, get on() { return mine(); } };
}
