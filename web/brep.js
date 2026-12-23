// The B-rep state: what the painted part's solid (the B-rep) is made of and where its making goes wrong, drawn over the
// painting with a dashboard of its own beside the Surfaces one. Three sources, each the module's (web/wasm/src/lib.rs):
// the borders against the surfaces (`faults()`: brep::conflicts_located, no shell built, so an open mesh too), the solid
// as built (`solid()`, the build the STEP button downloads: its edges by curve, its vertices, its faces left as facets),
// and, when the mesh is no solid, where (`solid()` refused: brep::defects_located). Asked for, a fourth: where the
// solid's volume differs from the mesh's (`gaps()`, gap.rs): the part drawn by its facets, each moved toward the face
// of the solid it lies in (as far as the gap between them, times a factor chosen) and coloured by that gap, with the
// faces that add volume and those that take it listed. Taken from app.js as the debugger takes what it needs:
// `brepState(deps)` gives the state, app.js calls it where the painting changes.
import * as THREE from 'three';
import { C, KINDS, GAP, drawKit } from './brepdraw.js';
// a face on a B-spline surface: a patch, or a linear extrusion
const splined = (kind) => kind === 'patch' || kind === 'extrusion';

// the share of the area the B-rep check could give up (the info's `budget`, in percent), for people
export const budgetText = (p) => `${Number.isInteger(p) ? p : +Number(p).toFixed(2)}%`;
// what the B-rep check did, in the command line's words (the info's `check`), and why it did not repair the file where
// it did not (the budget, as against no face left to give up): '' where it gave up nothing and none was to be given
// up (a solid valid at once, or none blamed on a face)
export function checkSaid(i) {
  const c = i?.check;
  const over = `the next face would pass the ${budgetText(i?.budget ?? 0)} of the area it may give up`;
  if (c && !(c.givenUp > 0) && c.ended === 'budget') return `the B-rep check gave up nothing: ${over.replace('next', 'first')}`;
  if (!c || !(c.givenUp > 0)) return '';
  const what = `${c.givenUp} faces, ${(100 * c.area).toFixed(2)}% of the area`;
  if (c.kept) return `the B-rep check gave up ${what}`;
  const why = c.ended === 'budget' ? over : c.ended === 'nothing' ? 'no face blamed is left to give up' : c.ended === 'refused' ? 'a round was refused' : '';
  return `the check gave up ${what}, and did not repair the file${why ? ` (${why})` : ''}: nothing kept`;
}

// what the STEP file's checks find that a modeller may refuse it for (the info's `found`), a line a kind: how many and
// the largest, with its records and place; `noted`: the kinds alone that do not make it an invalid solid (a splinter of
// a face, a surface that folds back on itself at an edge)
export function foundSaid(i, noted = false) {
  const of = (i?.found ?? []).filter((c) => (c.fails && !noted) || c.warns);
  return of.map((c) => (noted ? c.says : `${c.says}: ${c.all > 1 ? 'the largest ' : ''}${c.at[0]?.text ?? ''}`));
}

export function brepState(d) {
  const { $, S, scene, camera, controls, wideSegments, cloudPoints, DISC, groupOf, borderOf, keptRun, solidBuild, status, escHtml, fmt, showSurfaces, fixInEdit, lab, partSize, wideLines } = d;
  const group = new THREE.Group();
  scene.add(group);
  // `on`: the state entered; `k`: the painting kept it was filled for; `faults`, `solid`: the module's answers (null
  // while asked); `rows`: the dashboard's rows, each with its items and drawn objects; `at`: each row's item framed;
  // `said`: the marker clicked; `looked`: the one the camera was last brought to
  // `volume`: the volume view asked for; `gaps`: the module's answer for it (null while asked, or not asked);
  // `gapsFor`: the painting kept it was asked for; `exag`: how many times its gaps are drawn (null: not chosen yet)
  const B = { on: false, k: null, meshes: null, faults: null, solid: null, rows: [], shown: {}, at: {}, said: null, looked: null, mark: null, times: {}, volume: false, gaps: null, gapsFor: null, exag: null, gapMesh: null };
  // the state, for the page's walk-throughs
  window.untessellatorBrep = B;
  // which rows are drawn, by their ids (what is off by default)
  const OFF = new Set(['tangent', 'vertices', 'none']);
  const shownRow = (id) => B.shown[id] ?? !OFF.has(id);
  const panel = $('brepPanel');
  // the volume view's mesh, apart from the rows' objects (they are drawn again at each change; it is not)
  const gapShow = new THREE.Group();
  gapShow.visible = false;
  scene.add(gapShow);
  // the drawing shared with the solid from the surfaces (brepdraw.js)
  const { colour, f32, u32, v3, records, clear, dots, throughLines, outline, fill, markAt, mm3, signed, readGaps, exagAuto, exagMost, exagSaid, gapClear, gapPlace, gapDraw, gapFacet, boxOf, mid, halfway, sw, frameOn } = drawKit(d, B, group, gapShow);

  const NONE_ID = 0xffffffff;
  const name = (id) => groupOf(id)?.name ?? `group ${id}`;
  const names = (ids) => (ids.length <= 2 ? ids.map(name).join(' and ') : `${ids.slice(0, -1).map(name).join(', ')} and ${name(ids.at(-1))}`);

  function readFaults(out) {
    const vs = records(out.points, 40), cs = records(out.corners, 32), ps = records(out.pairs, 12);
    const vertices = [], corners = [], pairs = [];
    for (let i = 0; i < vs.n; i++) {
      const o = 40 * i;
      vertices.push({ cls: u32(vs.dv, o), groups: [u32(vs.dv, o + 4), u32(vs.dv, o + 8)], at: v3(vs.dv, o + 12), meet: v3(vs.dv, o + 24), by: f32(vs.dv, o + 36) });
    }
    for (let i = 0; i < cs.n; i++) {
      const o = 32 * i, n = u32(cs.dv, o + 12);
      const ids = [0, 1, 2, 3].map((k) => u32(cs.dv, o + 16 + 4 * k)).filter((g) => g !== NONE_ID);
      corners.push({ at: v3(cs.dv, o), count: n, groups: ids });
    }
    for (let i = 0; i < ps.n; i++) {
      const o = 12 * i, flags = u32(ps.dv, o + 8);
      pairs.push({ groups: [u32(ps.dv, o), u32(ps.dv, o + 4)], sameKind: !!(flags & 1), within: !!(flags & 2), facing: !!(flags & 4) });
    }
    return { info: out.info, vertices, corners, pairs };
  }
  function readSolid(out) {
    if (out.error) {
      const ds = records(out.defects, 40), defects = [];
      for (let i = 0; i < ds.n; i++) {
        const o = 40 * i, p = [v3(ds.dv, o + 4), v3(ds.dv, o + 16), v3(ds.dv, o + 28)];
        defects.push({ cls: u32(ds.dv, o), points: Number.isNaN(p[2][0]) ? p.slice(0, 2) : p });
      }
      return { error: out.error, defects };
    }
    const es = records(out.edges, 32), vs = records(out.vertices, 12), fs = records(out.facets, 44), ms = records(out.demotions, 16);
    // each edge's segments, by its kind
    const edges = new Map();
    for (let i = 0; i < es.n; i++) {
      const o = 32 * i, e = u32(es.dv, o + 28);
      if (!edges.has(e)) edges.set(e, { kind: u32(es.dv, o + 24), seg: [] });
      edges.get(e).seg.push(...v3(es.dv, o), ...v3(es.dv, o + 12));
    }
    const vertices = [];
    for (let i = 0; i < vs.n; i++) vertices.push(v3(vs.dv, 12 * i));
    const demotions = [];
    for (let i = 0; i < ms.n; i++) {
      const at = v3(ms.dv, 16 * i);
      // which group's face it was, and its kind (the info's `demotions`, in the records' order)
      const said = out.info?.demotions?.[i] ?? {};
      demotions.push({ at: Number.isNaN(at[0]) ? null : at, faces: u32(ms.dv, 16 * i + 12), tris: [], group: said.group ?? null, kind: said.kind ?? null, reason: said.reason ?? 'missed' });
    }
    const loose = [];
    for (let i = 0; i < fs.n; i++) {
      const o = 44 * i, tri = [v3(fs.dv, o), v3(fs.dv, o + 12), v3(fs.dv, o + 24)];
      if (u32(fs.dv, o + 36) === 0) demotions[u32(fs.dv, o + 40)]?.tris.push(tri);
      else loose.push(tri);
    }
    return { info: out.info, edges: [...edges.entries()].map(([id, e]) => ({ id, ...e })), vertices, demotions, loose };
  }
  // of the faces demoted, those the B-rep check gave up (each demotion's reason: the defect's kind), for the summary
  const byCheck = (Z) => {
    const n = Z.demotions.filter((m) => m.reason !== 'missed').length;
    return n ? `, ${n} of them given up by the B-rep check` : '';
  };
  const capital = (t) => t.charAt(0).toUpperCase() + t.slice(1);
  // the patches the solid gave up (faces on a B-spline patch demoted to facets), named for the summary
  function demotedPatches(Z) {
    const given = Z.demotions.filter((m) => splined(m.kind));
    if (!given.length) return '';
    const named = given.map((m) => (m.group == null ? 'a patch' : name(m.group)));
    return `, ${named.length <= 2 ? named.join(' and ') : `${named.slice(0, -1).join(', ')} and ${named.at(-1)}`} among them (${given.length === 1 ? 'a patch' : 'patches'} given up)`;
  }
  // the facets with no surface in pieces, the facets of each sharing a corner, the largest first
  function pieces(tris) {
    const parent = tris.map((_, i) => i), root = (i) => { while (parent[i] !== i) i = parent[i] = parent[parent[i]]; return i; };
    const first = new Map();
    tris.forEach((t, i) => { for (const p of t) { const k = p.join(); if (first.has(k)) parent[root(i)] = root(first.get(k)); else first.set(k, i); } });
    const of = new Map();
    tris.forEach((t, i) => { const r = root(i); if (!of.has(r)) of.set(r, []); of.get(r).push(t); });
    return [...of.values()].sort((a, b) => b.length - a.length);
  }

  // the gaps of the painting kept `k`, asked once its solid is built; drawn when they come
  async function askGaps(k) {
    if (!k || B.gapsFor === k) return;
    B.gapsFor = k;
    const out = await keptRun(k, { kind: 'gaps' }).catch((err) => ({ error: String(err?.message ?? err) }));
    if (B.k !== k) return;
    B.gaps = out.error ? { error: out.error } : readGaps(out);
    B.times.gaps = out.error ? null : out.secs ?? null;
    gapDraw(); redraw(); render();
  }
  // the volume view on or off
  function volumeShown(on) {
    B.volume = on;
    if (on && B.solid && !B.solid.error) { if (B.gaps) gapDraw(); else askGaps(B.k); } else gapClear();
    if (!on && ['adds', 'takes'].includes(B.framed?.row)) { B.said = null; B.framed = null; }
    gapShow.visible = on && group.visible;
    redraw(); render();
  }

  // ── the rows: what each class is, its items (worst first where measured) and how it is drawn ──
  function rows() {
    const out = [], F = B.faults && !B.faults.error ? B.faults : null, Z = B.solid;
    // `level`: error (the file is no valid solid with it, or there is no solid for it), warn (a surface that does not fit,
    // faces left as facets, what a modeller may refuse) or info (what the solid is made of, nothing wrong)
    const row = (section, id, label, col, items, draw, more = {}) => out.push({ section, id, label, col, items, draw, level: section === 'mesh' ? 'error' : section === 'borders' && id !== 'tangent' ? 'warn' : 'info', ...more });
    if (F) {
      const i = F.info, of = (cls) => F.vertices.filter((v) => v.cls === cls);
      const vItem = (v, what) => ({ at: v.at, pts: v.cls === 1 ? [v.at, v.meet] : [v.at], groups: v.groups, text: what(v) });
      const off = of(1).sort((a, b) => b.by - a.by).map((v) => vItem(v, (x) => `Vertex off the intersection of ${name(x.groups[0])} and ${name(x.groups[1])} by ${fmt(x.by)} mm`));
      row('borders', 'off', 'off the intersection', C.off, off,
        (items) => [...throughLines(items.flatMap((x) => [...x.pts[0], ...x.pts[1]]), C.off, 2), ...dots(items.map((x) => x.at), C.off)],
        { title: 'Border vertices off a surface where the two surfaces meet within a facet of them: the border runs off their intersection. Each drawn with a line to where the two meet; the farthest first', shape: 'dot' });
      row('borders', 'unmet', 'surfaces do not meet', C.unmet, of(2).map((v) => vItem(v, (x) => `Vertex where the surfaces of ${name(x.groups[0])} and ${name(x.groups[1])} do not meet near it`)),
        (items) => dots(items.map((x) => x.at), C.unmet), { title: 'Border vertices off a surface, the two surfaces meeting nowhere near: the edge there does not close', shape: 'dot' });
      row('borders', 'corners', 'corners not closing', C.corner,
        F.corners.map((k) => ({ at: k.at, pts: [k.at], groups: k.groups, text: `Corner where the surfaces of ${names(k.groups)}${k.count > k.groups.length ? ` and ${k.count - k.groups.length} more` : ''} do not meet near it` })),
        (items) => dots(items.map((x) => x.at), C.corner, 11), { title: 'Corners (three groups or more) whose surfaces meet nowhere near them', shape: 'dot' });
      const pairs = F.pairs.filter((p) => p.facing).map((p) => {
        const chains = borderOf(p.groups[0], p.groups[1]), pts = chains.flat();
        const c = chains[0] ?? [];
        return { at: c[Math.floor(c.length / 2)] ?? (pts.length ? mid(pts) : [0, 0, 0]), pts: pts.length ? pts : [[0, 0, 0]], chains, groups: p.groups,
          text: `One face painted as two: ${name(p.groups[0])} and ${name(p.groups[1])} (one's surface holds the other whole, facing along)` };
      });
      row('borders', 'pairs', 'one face painted as two', C.pair, pairs,
        (items) => { const seg = []; for (const x of items) for (const ch of x.chains) for (let k = 1; k < ch.length; k++) seg.push(...ch[k - 1], ...ch[k]); return seg.length ? throughLines(seg, C.pair, 5) : []; },
        { title: 'Neighbouring groups one of whose surfaces holds the other whole, facing along too (the painter\'s own merge test): their shared border drawn thick', shape: 'line' });
      row('borders', 'tangent', 'near tangent, not judged', C.tangent, of(0).map((v) => vItem(v, (x) => `Vertex where the surfaces of ${name(x.groups[0])} and ${name(x.groups[1])} are near tangent: not judged`)),
        (items) => dots(items.map((x) => x.at), C.tangent, 7), { title: 'Border vertices off a surface where the two surfaces are so near tangent that their intersection is unsure past a facet: not judged', shape: 'dot' });
    }
    if (Z && !Z.error) {
      for (let k = 0; k < 3; k++) {
        const edges = Z.edges.filter((e) => e.kind === k), col = [C.line, C.circle, C.bspline][k];
        const pts = (e) => { const p = []; for (let i = 0; i < e.seg.length; i += 3) p.push(e.seg.slice(i, i + 3)); return p; };
        row('solid', ['lines', 'circles', 'bsplines'][k], `edges as ${['lines', 'circles', 'B-splines'][k]}`, col,
          edges.map((e) => { const p = pts(e); return { at: halfway(p), pts: p, text: `Edge ${e.id + 1} of the solid: a ${KINDS[k]}` }; }),
          () => (edges.length ? outline(edges.flatMap((e) => e.seg), col) : []), { title: `The solid's edges whose curve is a ${KINDS[k]}: bright where the part does not hide them, faint behind it`, shape: 'line' });
      }
      row('solid', 'vertices', 'vertices', C.vertex, Z.vertices.map((p, i) => ({ at: p, pts: [p], text: `Vertex ${i + 1} of the solid` })),
        (items) => { if (!items.length) return []; const c = cloudPoints(); const col = new Float32Array(3 * items.length); const w = colour('#ffffff'); for (let i = 0; i < items.length; i++) w.toArray(col, 3 * i); c.set(new Float32Array(items.flatMap((x) => x.at)), col); for (const o of c.objects) { o.visible = true; o.userData.clouds = false; } return c.objects; },
        { title: 'The solid\'s vertices, where its edges end (hidden behind the part)', shape: 'dot' });
      const dem = Z.demotions.map((m) => ({ ...m, n: m.tris.length })).sort((a, b) => b.n - a.n);
      row('solid', 'demoted', 'faces demoted to facets', C.demoted,
        dem.map((m) => ({ at: m.at ?? mid(m.tris.flat()), pts: m.tris.flat(), groups: m.group == null ? [] : [m.group],
          text: m.reason !== 'missed'
            ? `${m.group == null ? (splined(m.kind) ? 'A patch' : 'A face on a surface') : name(m.group)} given up by the B-rep check, left as ${m.n} facets: the STEP file's checks find ${m.reason} at it${m.at ? ' here' : ''}`
            : splined(m.kind)
            ? `${m.group == null ? 'A patch' : name(m.group)} became ${m.n} facets: a neighbour's facets are curved, or its neighbours' surfaces do not meet it near the mesh${m.at ? ' here' : ''}`
            : `${m.group == null ? 'A face on a surface' : `${name(m.group)}, a face on a surface,`} left as ${m.n} facets: the surfaces of the faces round it do not meet near the mesh${m.at ? ' here' : ''}` })),
        (items) => (dem.length ? [...fill(dem.flatMap((m) => m.tris), C.demoted, 0.5), ...dots(items.map((x) => x.at), C.demoted)] : []),
        { title: 'Faces on a surface in the painting that the solid leaves as facets: because the surfaces round them do not meet near the mesh (a fault), or given up by the B-rep check for a defect the STEP file\'s checks found at them. The dot is where they missed or where the defect is; the largest first', shape: 'fill', level: 'warn' });
      const checks = Z.info.found ?? [], of = Z.info.foundFaces ?? {};
      const segs = new Map(checks.length ? Z.edges.map((e) => [e.id, e.seg]) : []);
      for (const c of checks) {
        const col = c.fails ? C.fails : c.warns ? C.warns : C.noted;
        const items = c.at.map((x) => {
          const groups = [...new Set(x.faces.map((f) => of[f]?.group).filter((g) => g != null))];
          const facets = x.faces.filter((f) => of[f]?.group == null).length;
          const where = [groups.length ? names(groups) : '', facets ? `${facets} ${facets === 1 ? 'facet' : 'facets'} of no group` : ''].filter(Boolean).join(' and ');
          return { at: x.p, pts: [x.p], groups, faces: x.faces, text: `${where ? `${where}: ` : ''}${c.name}, ${x.text}` };
        });
        row('checks', `check-${c.name}`, c.says.replace(/^\d+ /, ''), col, items, (its) => {
          const edges = new Set(its.flatMap((x) => x.faces.flatMap((f) => of[f]?.edges ?? [])));
          const seg = [...edges].flatMap((e) => segs.get(e) ?? []);
          return [...(seg.length ? throughLines(seg, col, 3) : []), ...dots(its.map((x) => x.at), col)];
        }, { title: `${c.fails ? 'Makes the file no valid solid' : c.warns ? /-off-mesh$/.test(c.name) ? 'A warning: the file is a valid solid, but it leaves the mesh there' : 'A warning: the file is a valid solid with it, but a modeller may refuse the face' : 'Noted: the file is a valid solid with it'}. The faces concerned outlined, a dot where it is; the largest first${c.all > items.length ? `, the first ${items.length} of ${c.all}` : ''}. The numbers are the STEP file's records`, count: c.all, shape: 'line', level: c.fails ? 'error' : c.warns ? 'warn' : 'info' });
      }
      const loose = pieces(Z.loose);
      row('solid', 'none', 'facets with no surface', C.none,
        loose.map((p) => ({ at: mid(p.flat()), pts: p.flat(), text: `${p.length} facets with no trusted surface, each a planar face of the solid` })),
        () => (Z.loose.length ? fill(Z.loose, C.none, 0.55) : []), { title: 'Facets on no trusted surface (freeform, unpainted or likely wrong), each a planar face of the solid: stepped through by piece (facets sharing a corner), the largest first', count: Z.loose.length, shape: 'fill', level: 'warn' });
    }
    const G = B.volume && B.gaps && !B.gaps.error && Z && !Z.error ? B.gaps : null;
    if (G) {
      const net = (f) => f.added + f.removed, least = 1e-6 * (G.info.added - G.info.removed);
      const item = (f) => {
        const both = f.added > least && -f.removed > least ? ` (${signed(f.added, mm3)} where it lies outside them, ${signed(f.removed, mm3)} where inside)` : '';
        return { face: f, at: f.at, pts: f.box, groups: f.group == null ? [] : [f.group],
          text: `${f.group == null ? 'A face' : name(f.group)}: the solid's face ${net(f) > 0 ? 'adds' : 'takes'} ${mm3(Math.abs(net(f)))} ${net(f) > 0 ? 'to' : 'from'} the mesh's volume${both}. ${f.facets} facets over ${fmt(f.area)} mm², the largest gap ${fmt(Math.abs(f.worst))} mm (${f.worst > 0 ? 'outside' : 'inside'} the facets) at the ring` };
      };
      const adds = G.info.faces.filter((f) => net(f) > least).sort((a, b) => net(b) - net(a));
      const takes = G.info.faces.filter((f) => net(f) < -least).sort((a, b) => net(a) - net(b));
      const sum = (fs) => fs.reduce((x, f) => x + net(f), 0);
      row('volume', 'adds', 'faces adding volume', GAP.adds, adds.map(item), () => [],
        { title: `The faces whose surface lies outside the mesh's facets on the whole (a round face bulging past its chords): ${signed(sum(adds), mm3)} together; what each adds to the mesh's volume, the most first`, shape: 'fill', plain: true });
      row('volume', 'takes', 'faces taking volume', GAP.takes, takes.map(item), () => [],
        { title: `The faces whose surface lies inside the mesh's facets on the whole (a hole's wall, a fillet in a corner): ${signed(sum(takes), mm3)} together; what each takes from the mesh's volume, the most first`, shape: 'fill', plain: true });
    }
    if (Z?.error && Z.defects.length) {
      const cls = [['open', 'open edges (one facet)', C.open], ['crowded', 'edges of more than two facets', C.crowded], ['sameWay', 'edges two facets run the same way', C.sameWay], ['stacked', 'facets lying on another', C.stacked]];
      cls.forEach(([id, label, col], k) => {
        const items = Z.defects.filter((x) => (k === 3 ? x.cls >= 3 : x.cls === k)).map((x) => ({ at: mid(x.points), pts: x.points, text: k === 3 ? `A facet lying on another${x.cls === 4 ? ', the same way round' : ''}` : `An edge ${label.replace(/^edges /, '').replace(/^open edges \(one facet\)/, 'of one facet only')}`.replace('An edge of one facet only', 'An open edge: one facet only') }));
        row('mesh', id, label, col, items, (its) => {
          if (!its.length) return [];
          const seg = [];
          for (const x of its) { const p = x.pts; for (let i = 0; i < p.length; i++) if (p.length > 2 || i === 0) seg.push(...p[i], ...p[(i + 1) % p.length]); }
          return [...throughLines(seg, col, 3), ...dots(its.map((x) => x.at), col, 8)];
        }, { title: `Where the mesh is no solid: ${label}`, shape: k === 3 ? 'fill' : 'line' });
      });
    }
    return out;
  }
  function redraw() {
    clear();
    B.rows = rows();
    for (const r of B.rows) {
      r.objects = r.items.length ? r.draw(r.items) : [];
      for (const o of r.objects) { o.visible = shownRow(r.id); group.add(o); }
    }
    const at = B.said ?? B.rows.find((r) => r.id === B.framed?.row)?.items[B.at[B.framed?.row]];
    markAt(at?.at ?? null);
  }

  // ── the dashboard ────────────────────────────────────────────────────────
  // the volumes to compare: the mesh's (as the builder closed it), the solid's (read back from its faces) and the
  // solid's less the mesh's, also in per cent of the mesh's
  function volumes(i) {
    const mesh = i.meshVolume, solid = i.volume, known = Number.isFinite(mesh), both = known && Number.isFinite(solid);
    const delta = both ? `${signed(solid - mesh, mm3)}${mesh ? ` (${signed((100 * (solid - mesh)) / mesh, (x) => (x === 0 ? '0' : x.toPrecision(3)))}%)` : ''}` : '–';
    return `<table class="brep-vol">
      <tr title="The volume the mesh encloses (its bodies' less their voids'), its facets as the solid's builder closed them"><td>Mesh volume</td><td>${known ? mm3(mesh) : '–'}</td></tr>
      <tr title="The solid's volume, measured from its faces as read back from the STEP text"><td>B-rep volume</td><td>${Number.isFinite(solid) ? mm3(solid) : 'not measured'}</td></tr>
      <tr title="The B-rep's volume less the mesh's: what the surfaces add to the facets (a round face bulges past its chords) or take from them, also in per cent of the mesh's volume"><td>Delta</td><td>${delta}</td></tr></table>`;
  }
  // the volume view's own lines: what the faces add and take against the delta, the colours' scale, how many times
  // the gaps are drawn
  function gapSummary(G, i) {
    const net = G.info.added + G.info.removed, delta = Number.isFinite(i.volume) && Number.isFinite(i.meshVolume) ? i.volume - i.meshVolume : null;
    const rest = delta === null ? null : delta - net;
    const most = exagMost(G), k = B.exag ?? exagAuto(G);
    return `<div>Between the facets and the solid's faces: ${signed(net, mm3)} (${signed(G.info.added, mm3)} where the faces lie outside the facets, ${signed(G.info.removed, mm3)} where inside).${rest === null ? '' : ` The rest of the delta, ${signed(rest, mm3)}, lies along the faces' borders.`}</div>
      <div class="brep-scale" title="Each point's colour: the gap between the facet and the solid's face there. Blue: the face inside the facet; orange: outside it; the colours run to all but the largest fiftieth of the gaps, by the gap's square root"><span>−${fmt(G.scale)}</span><span class="bar"></span><span>+${fmt(G.scale)} mm</span></div>
      <div>The largest gap ${fmt(G.largest)} mm.</div>
      <div class="dash-row"><label class="edit-size" title="How many times its size each gap is drawn: at ×1 the points lie on the solid's faces">Gaps drawn <input type="range" data-exag min="0" max="100" value="${Math.round(100 * Math.log(k) / Math.log(most))}"></label><span class="n" data-exag-said>${exagSaid(k)}</span></div>`;
  }
  // the verdict, on top: a valid solid or not, with the read-back summary, or why there is none
  function verdict(k, Z) {
    if (!k) return '';
    if (!Z) return '<div class="brep-verdict">Building the solid…</div>';
    const box = (level, sign, title, text) => `<div class="brep-verdict ${level}"><b>${sign} ${title}</b>${text ? `<div>${escHtml(text)}</div>` : ''}</div>`;
    if (Z.error) return box('error', '✕', 'No solid', Z.error);
    const i = Z.info, back = (i.readBack ?? `not read back (${i.readBackError})`).replace(/\s*\n\s*/g, '; ');
    if (i.blockers?.length) return box('error', '✕', 'Not a valid solid', `${i.blockers.join('; ')}. Read back: ${back}`);
    if (i.readBack == null || !i.closed) return box('warn', '⚠', 'Not confirmed as a valid solid', back);
    return box('ok', '✓', 'Valid solid', back);
  }
  // what the marker framed or clicked is, under its row
  function saidHtml() {
    const g = B.said.groups?.filter((id) => id !== NONE_ID) ?? [];
    const level = B.rows.find((r) => r.id === B.framed?.row)?.level, defect = level === 'error' || level === 'warn';
    return `<div class="brep-said">${escHtml(B.said.text)}${g.length ? `<div class="dash-row">${defect ? '<button data-fix title="Open Edit with the regions of this defect selected">Fix in Edit</button>' : ''}<button data-surfaces title="Choose these groups in Surfaces and turn Surfaces on: their whole surfaces drawn, and the curves they meet in">Show their surfaces</button></div>` : ''}</div>`;
  }
  // (its count by itself only where the way through them does not say it: none, or more than are listed)
  function rowHtml(r) {
    const n = r.items.length, i = Math.min(B.at[r.id] ?? 0, Math.max(0, n - 1));
    const step = n ? `<span class="brep-step"><button data-prev="${r.id}" title="The one before (frame it)">‹</button><button data-go="${r.id}" title="Frame it">${i + 1} of ${n}</button><button data-next="${r.id}" title="The next (frame it)">›</button></span>` : '';
    return `<div class="dash-row brep-row${n ? '' : ' zero'}" title="${escHtml(r.title ?? '')}">${r.plain ? '' : `<input type="checkbox" data-show="${r.id}"${shownRow(r.id) ? ' checked' : ''}>`}${sw(r.col, r.shape)}<span>${escHtml(r.label)}</span>${n && (r.count ?? n) === n ? '' : `<span class="n">${r.count ?? n}</span>`}${step}</div>${B.said && B.framed?.row === r.id ? saidHtml() : ''}`;
  }
  // the defects: the errors, then the warnings, those found alone; the kinds looked for and not found on one line
  const LEVELS = [['error', '✕', 'Errors', (Z) => (Z?.error ? 'why the mesh is no solid' : 'the file is no valid solid with them')],
    ['warn', '⚠', 'Warnings', () => 'surfaces that do not fit, or faces to look at']];
  function defectsHtml(F, Z) {
    const waiting = !F || !Z, of = (level) => B.rows.filter((r) => r.level === level), some = (r) => (r.count ?? r.items.length) > 0;
    let html = '', found = 0;
    for (const [level, sign, title, what] of LEVELS) {
      const rs = of(level).filter(some);
      if (!rs.length) continue;
      found += rs.length;
      html += `<div class="brep-group ${level}"><div class="brep-level"><b>${sign} ${title}</b> ${what(Z)}</div>${rs.map(rowHtml).join('')}</div>`;
    }
    if (F?.error) html += `<div class="error">The borders were not judged: ${escHtml(F.error)}</div>`;
    const none = [...of('error'), ...of('warn')].filter((r) => !some(r)).map((r) => r.label);
    if (waiting) html += `<div>${F ? 'Building the solid…' : 'Judging the borders…'}</div>`;
    else if (none.length) html += `<div class="brep-none">✓ ${found || F.error || Z.error || Z.info.blockers?.length ? 'Not found' : 'None found'}: ${escHtml(none.join(', '))}.</div>`;
    return `<div class="dash-head brep-part"><b>Defects</b></div>${html}`;
  }
  // the information: how the borders were judged, what the solid is made of, its volumes and where they differ
  function infoHtml(F, Z) {
    const of = (section) => B.rows.filter((r) => r.level === 'info' && r.section === section).map(rowHtml).join('');
    let html = '<div class="dash-head brep-part"><b>Information</b></div>';
    if (F && !F.error) {
      const far = F.info.misplaced ? ` The farthest off the intersection by ${fmt(F.info.misplacedBy)} mm.` : '';
      const held = F.info.heldReach - F.info.heldFacing;
      html += `<div class="dash-head"><b>Borders</b></div><div>${F.info.on} of ${F.info.vertices} border vertices lie on both surfaces; ${F.info.cornersUnclosed} of ${F.info.corners} corners do not close.${far}${held ? ` ${held} more ${held === 1 ? 'pair' : 'pairs'} of neighbours held at their corners only (not drawn).` : ''}</div>${of('borders')}`;
    }
    if (Z && !Z.error) {
      const i = Z.info, n = B.rows.find((x) => x.id === 'none')?.items.length ?? 0;
      html += `<div class="dash-head"><b>The solid</b></div><div>${i.bodies} ${i.bodies === 1 ? 'body' : 'bodies'}, ${i.surfaceFaces} faces on surfaces${i.patchFaces ? ` (${i.patchFaces} on ${i.patchFaces === 1 ? 'a B-spline surface' : 'B-spline surfaces'})` : ''} and ${i.facetFaces} facets, ${i.edges} edges.${i.demoted ? ` ${i.demoted} ${i.demoted === 1 ? 'face' : 'faces'} demoted to ${i.demotedFacets} facets${demotedPatches(Z)}${byCheck(Z)}.` : ''}${checkSaid(i) && !i.check.kept ? ` ${capital(checkSaid(i))}.` : ''}${n ? ` The facets with no surface in ${n} ${n === 1 ? 'piece' : 'pieces'}.` : ''}</div>`;
      html += of('solid');
      const noted = of('checks');
      if (noted) html += `<div class="dash-head"><b>Noted in the STEP file</b></div>${noted}`;
      html += `<div class="brep-volume"><div class="dash-head"><b>Volume</b></div>${volumes(i)}<div class="dash-row"><label title="Where the volume differs: the part drawn by its facets, each moved toward the face of the solid it lies in and coloured by the gap between the two: orange where the solid's face lies outside the facet (it adds volume there), blue where inside (it takes). The other colourings are not drawn meanwhile"><input type="checkbox" data-volume${B.volume ? ' checked' : ''}> Show where it differs: the gaps between the facets and the solid's faces</label></div>`;
      if (B.volume) html += !B.gaps ? '<div>Measuring…</div>' : B.gaps.error ? `<div class="error">${escHtml(B.gaps.error)}</div>` : gapSummary(B.gaps, i);
      html += `${of('volume')}</div>`;
    }
    return html;
  }
  function render() {
    const k = B.k, F = B.faults, Z = B.solid;
    let html = `<div class="dash-title"><b>Check</b><span class="count"></span><button class="close" data-close title="Leave Check">×</button></div>${verdict(k, Z)}${k ? defectsHtml(F, Z) : ''}${(F && !F.error) || (Z && !Z.error) ? infoHtml(F, Z) : ''}`;
    // what was clicked where no row is framed for it (a face of no gap)
    if (B.said && !B.rows.some((r) => r.id === B.framed?.row)) html += saidHtml();
    const t = [B.times.faults != null ? `borders judged in ${B.times.faults.toFixed(2)} s` : '', B.times.solid != null ? `solid built in ${B.times.solid.toFixed(2)} s` : '', B.volume && B.times.gaps != null ? `gaps measured in ${B.times.gaps.toFixed(2)} s` : ''].filter(Boolean).join(', ');
    if (t) html += `<div class="brep-times">${t}</div>`;
    panel.innerHTML = html;
  }
  panel.addEventListener('input', (e) => {
    const G = B.gaps;
    if (e.target.dataset?.exag === undefined || !G || G.error) return;
    B.exag = exagMost(G) ** (e.target.value / 100);
    const said = panel.querySelector('[data-exag-said]');
    if (said) said.textContent = exagSaid(B.exag);
    gapPlace(B.exag);
  });
  panel.addEventListener('change', (e) => {
    if (e.target.dataset?.volume !== undefined) { volumeShown(e.target.checked); return; }
    const id = e.target.dataset?.show;
    if (!id) return;
    B.shown[id] = e.target.checked;
    for (const o of B.rows.find((r) => r.id === id)?.objects ?? []) o.visible = e.target.checked;
  });
  panel.addEventListener('click', (e) => {
    const b = e.target.closest('button');
    if (!b) return;
    const d = b.dataset;
    if (d.close !== undefined) { leave(); return; }
    if (d.surfaces !== undefined && B.said?.groups) { showSurfaces(B.said.groups.filter((id) => id !== NONE_ID)); return; }
    if (d.fix !== undefined && B.said?.groups) {
      const item = B.said;
      // a marker clicked on the part is brought into view as one stepped to is
      if (B.looked !== item) frameOn(item.pts);
      fixInEdit(item.groups.filter((id) => id !== NONE_ID), item.text);
      return;
    }
    const id = d.prev ?? d.next ?? d.go, r = B.rows.find((x) => x.id === id);
    if (!r?.items.length) return;
    const n = r.items.length;
    // the first press of a row not framed yet frames the one it shows
    const moved = B.framed?.row === id;
    B.at[id] = ((B.at[id] ?? 0) + (moved ? (d.prev ? n - 1 : d.next ? 1 : 0) : 0)) % n;
    // stepping shows the row
    if (!shownRow(id)) { B.shown[id] = true; for (const o of r.objects) o.visible = true; }
    const item = r.items[B.at[id]];
    B.framed = { row: id };
    B.said = B.looked = item;
    frameOn(item.pts);
    markAt(item.at);
    render();
  });

  // ── asking the module ────────────────────────────────────────────────────
  // the status strip kept at its height while the solid is built for the state (its text changes, its lines may not)
  function holdStrip(on) {
    const el = $('status');
    el.style.minHeight = on ? `${el.offsetHeight}px` : '';
  }
  async function ask(k) {
    const t0 = performance.now();
    const faults = await keptRun(k, { kind: 'faults' }).catch((err) => ({ error: String(err?.message ?? err) }));
    if (B.k !== k) return;
    B.faults = faults.error ? { error: faults.error } : readFaults(faults);
    B.times.faults = faults.secs ?? (performance.now() - t0) / 1000;
    B.times.faultsAt = (performance.now() - t0) / 1000;
    redraw(); render();
    // the solid as the STEP button builds it, once for both
    const before = { html: $('status').innerHTML, cls: $('status').className };
    const ours = !k.built && !k.refused && !k.building;
    if (ours) holdStrip(true);
    const out = await solidBuild(k);
    if (ours) holdStrip(false);
    if (B.k !== k) return;
    B.solid = readSolid(out);
    B.times.solid = out.secs ?? null;
    B.times.solidAt = (performance.now() - t0) / 1000;
    // built for the state alone: the painting's own status back (the dashboard says what was built, or why not; the
    // STEP button's tooltip too)
    if (ours) {
      const el = $('status');
      el.className = before.cls; el.innerHTML = before.html;
    }
    redraw(); render();
    if (B.volume && !B.solid.error) askGaps(k);
  }
  // the state as the painting kept allows: filled for it (asked once a painting), shown in the painting's view only
  function sync() {
    // the painting kept once it is the one shown
    const k = S.solid?.shown ? S.solid : null, show = B.on && !!k && !lab.view && !!S.report;
    panel.hidden = !show;
    group.visible = show;
    gapShow.visible = show && B.volume;
    if (!B.on) return;
    if (k !== B.k) {
      B.k = k; B.faults = null; B.solid = null; B.said = null; B.at = {}; B.framed = null; B.times = {};
      B.gaps = null; B.gapsFor = null; B.exag = null; gapClear();
      B.meshes = S.meshes;
      clear(); B.rows = [];
      if (k) {
        // the solid the STEP button built already: drawn at once
        if (k.built?.out || k.refused) B.solid = readSolid(k.built?.out ?? { error: k.refused, defects: k.defects });
        ask(k);
      }
      render();
      return;
    }
    // a new painting shown for the same kept one (its meshes): the borders drawn on them again
    if (B.meshes !== S.meshes && S.meshes.length) { B.meshes = S.meshes; redraw(); render(); }
  }
  function enter() {
    if (!S.solid?.shown || lab.view) return;
    B.on = true;
    $('brep').setAttribute('aria-pressed', 'true');
    B.k = null;
    sync();
  }
  function leave() {
    B.on = false;
    $('brep').setAttribute('aria-pressed', 'false');
    B.k = null;
    clear(); B.rows = [];
    B.gaps = null; B.gapsFor = null; B.exag = null; gapClear();
    sync();
  }
  // the button: as the STEP button's painting allows (`why`: the STEP button's reason there is none, or null)
  function button(why) {
    const b = $('brep');
    b.disabled = why !== null;
    b.title = why === null ? 'Check: what the solid is made of and where its making goes wrong, over the part: borders off their surfaces\' intersections, the solid\'s edges and faces left as facets, and where a mesh is no solid' : `Check: ${why}`;
    sync();
  }
  // a click on the part: the marker nearest under it (within a few pixels) said in the dashboard; false when none
  function click(e) {
    if (!B.on || panel.hidden) return false;
    const r = d.renderer.domElement.getBoundingClientRect(), v = new THREE.Vector3();
    let best = null, bestD = 10;
    for (const row of B.rows) {
      if (!shownRow(row.id) || row.section === 'solid' && row.id !== 'demoted') continue;
      row.items.forEach((it, i) => {
        v.set(...it.at).project(camera);
        if (v.z > 1) return;
        const dx = (v.x + 1) / 2 * r.width + r.left - e.clientX, dy = (1 - v.y) / 2 * r.height + r.top - e.clientY, dd = Math.hypot(dx, dy);
        if (dd < bestD) { bestD = dd; best = { row: row.id, i, it }; }
      });
    }
    if (!best) {
      // the volume view: the face of the facet under the pointer said (beside the part, or while Surfaces chooses by
      // the click: the click as ever)
      const t = d.surfacesOn() ? undefined : gapFacet(e);
      if (t === undefined) return false;
      const G = B.gaps, f = G.faces[G.face[t]];
      let found = null;
      for (const row of B.rows) if (row.section === 'volume') row.items.forEach((it, i) => { if (it.face === f) found = { row: row.id, i, it }; });
      if (found) { B.at[found.row] = found.i; B.framed = { row: found.row }; B.said = found.it; }
      else {
        B.framed = null;
        B.said = { at: null, groups: f?.group == null ? [] : [f.group], text: f ? `${f.group == null ? 'A face' : name(f.group)}: the solid's face neither adds to the mesh's volume nor takes from it (${f.facets} facets, the largest gap ${fmt(Math.abs(f.worst))} mm)` : 'A facet the solid keeps as a facet: no gap' };
      }
      markAt(B.said.at ?? null);
      render();
      return true;
    }
    B.at[best.row] = best.i;
    B.framed = { row: best.row };
    B.said = best.it;
    markAt(best.it.at);
    render();
    return true;
  }
  // where on the screen a row's item framed is (client pixels; null when none): for the page's walk-throughs
  B.screenOf = (id) => {
    const row = B.rows.find((x) => x.id === id), it = row?.items[B.at[id] ?? 0];
    if (!it) return null;
    const r = d.renderer.domElement.getBoundingClientRect(), v = new THREE.Vector3(...it.at).project(camera);
    return [(v.x + 1) / 2 * r.width + r.left, (1 - v.y) / 2 * r.height + r.top];
  };
  $('brep').addEventListener('click', () => (B.on ? leave() : enter()));
  // `covers`: the volume view is drawn, the part by its own mesh (app.js draws the painting under it no more)
  return { group, sync, button, click, enter, leave, get on() { return B.on; }, get covers() { return gapShow.visible && !!B.gapMesh; } };
}
