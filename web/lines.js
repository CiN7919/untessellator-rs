// Lines drawn by hand on the mesh, edge by edge: the Barriers state's seams (barriers.js) and the Edit state's U and V
// curves of a patch (edit.js, its Patch mode) are both made with these tools, and behave alike. A line is a list of
// base edges (mesh edges clicked, each perhaps flagged as a stop), tracked between and past them along the curve its
// edges follow (seam.js: the reading and the tracking). An Add button pressed (`arm`): a click on an edge begins a
// line, more clicks add its base edges, and the next click after it is done begins another. One line is active at a
// time: a click on the part adds the edge there to its base edges (on one of them again: takes it away; its only one:
// the line goes). The others are drawn quieter and take no left clicks; with none active a click on a line makes it
// the active one. A right click (no drag) never acts by itself: it opens a menu (menuPlan), first Apply and Cancel
// for the line being tracked (Apply: done, kept; Cancel: one being drawn goes, one made active is put back as it was
// then; with Add pressed and no line begun, Cancel lets the button go), then what can be done with what is under the
// pointer: a base edge of the active line (a stop flag on its first or last one, the base edge removed), another edge
// of it (a stop or a base edge added), a line not active (made active, removed), an edge of the mesh on no line (a
// base edge of the active line, a new line begun from it); the edge meant is lit while the menu is open.
// `lineTools(B, o)` gives the tools over a state `B` ({ M: the mesh read (seam.readMesh), pick: the mesh to pick on
// (its facets M's), model: { lines: [{ id, bases: [{ e, stop }], ...its own }], next }, res: the lines as they run
// (seam.solve), chosen, arm, hover, menu, undo, redo, drawn: { lines: [], hover: [] } }) and the page's parts `o`:
// { THREE, group (where the lines are drawn), camera, renderer, wideSegments, wideLines, DISC, seam, partSize, menuEl,
// on() and busy() (whether clicks are taken), say(text, error), render(), name(id), word ('seam'), add() (the Add
// button's name), look(r, active) (a line's look: { halo, core, color, edge (the halo's colour, black by default) };
// active: the one chosen), crease (said of a click on an edge no line may take), newLine() (a new line's own fields),
// refuse(e, line) (why edge e may not be a base edge, of `line` of the model or, null, of a new one; null: it may; by
// default no crease may), unjoined(line) (why an edge added to `line` is not joined to it), first() (what is said
// when Add is pressed), kinds() (the lines Add makes, with more than one: [{ key, label ('U curve'), add (its Add
// button's name) }]) and kind(key) (that one taken for the next line),
// commit(model, said) (a change: by default kept here, the model before it kept for Undo), changed() (told after each change so kept, Undo's and Redo's
// too), over (the lines drawn over
// what is half transparent: a patch's surface drawn over the part), menu(l) (more of the right click's menu for line
// `l`, of the model: [{ key, label, title }]) and menuAct(key, id) (one of them clicked on line `id`) }.
// With `curve` (curve.js) and `curveTol()` (mm, a new curve's tolerance) among `o`, a line may instead be a curve fitted
// through vertices (RFC 0008), where the mesh has no line of edges to track: { id, bases: [], points: [vertices], closed,
// tol }. `B.fit`: whether the next line begun is one (the menu's switch); each line keeps its kind. It runs from its
// first point to its last; its `res` is { id, curve (curve.fitCurve's, or null with too few points), edges: those it
// shuts (curve.partedBy; none where the curve is refused), ... }.
// `B.since`: the active line as it was when it became active ({ M, id, was: the line then, null for one begun
// since }); a caller that numbers its lines again keeps `id` with `chosen`, or drops it (Cancel then only lets go).

// What the right click's menu holds, from what is tracked and what the pointer is on (no page in it):
// { track: { head, items } or null, here: { head, items } or null, rest: items }, an item { key, label, title,
// disabled }. `s`: { word, add (the Add button's name), arm, active: null or { name, fresh (begun since Add was
// pressed or from the menu: Cancel drops it), changed (since it became active), back (false: it cannot be put back) },
// t: null or what is under the pointer: { kind: 'base', name, index, count, stop, outer } (a base edge of the active
// line), { kind: 'edge', name, tail } (another edge of it; tail: past its outer base edges), { kind: 'line', name }
// (a line not active), { kind: 'free', why, whyBase } (an edge on no line; why it may begin no line, why it may be no
// base edge of the active one; null: it may), more (the caller's items for the line under the pointer),
// kinds: [{ key, label, add }] }
// the dashboards' and the menus' icons (24 × 24, drawn as the bar's: lines in the text's colour), by tool or action
export const ICONS = {
  select: '<path d="M5 4l5 15 2.5-6.5L19 10z"/>',
  bucket: '<path d="M11 3l8 8-7 7a2 2 0 0 1-2.8 0L4 12.8a2 2 0 0 1 0-2.8z"/><path d="M4.5 11.5h14"/><path d="M20 15c1 1.5 1.5 2.4 1.5 3.2a1.5 1.5 0 0 1-3 0c0-.8.5-1.7 1.5-3.2z"/>',
  brush: '<path d="M9 15l-2-2L18 3l3 3z"/><path d="M7 13c-2.2 0-3.5 1.6-3.5 3.5 0 1.4-.7 2.4-1.5 3 1 .9 2.4 1.5 4 1.5 2.5 0 4-2 4-4.2"/>',
  eraser: '<path d="M8 20l-4.5-4.5a1.5 1.5 0 0 1 0-2.1L13 4l7 7-9 9z"/><path d="M8.5 8.5l7 7"/><path d="M11 20h9"/>',
  wipe: '<path d="M4 7l7-3 8 4 1 8-7 4-8-3z" stroke-dasharray="3 2.6"/><path d="M9.5 9.5l5 5M14.5 9.5l-5 5"/>',
  patch: '<path d="M3 9c4-3 8-3 12 0v10c-4-3-8-3-12 0z"/><path d="M9 6.8v10"/><path d="M19 2.5v6M16 5.5h6"/>',
  extrusion: '<path d="M3 19c0-5 5-1 5-6l8-6c0 5-5 1-5 6z"/><path d="M19 2.5v6M16 5.5h6"/>',
  more: '<path d="M6 9l6 6 6-6"/>',
  undo: '<path d="M9 14L4 9l5-5"/><path d="M4 9h10a6 6 0 0 1 0 12h-3"/>',
  redo: '<path d="M15 14l5-5-5-5"/><path d="M20 9H10a6 6 0 0 0 0 12h3"/>',
  clear: '<path d="M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3"/>',
  discard: '<path d="M4 12a8 8 0 1 0 2.3-5.6L4 8.5"/><path d="M4 4v4.5h4.5"/><path d="M12 8v4l2.5 2"/>',
  rest: '<path d="M4 20L15 9"/><path d="M18 3v5M15.5 5.5h5M7 4v3M5.5 5.5h3M19 13v3M17.5 14.5h3"/>',
  demoted: '<path d="M12 3l8 4.5v9L12 21l-8-4.5v-9z"/><path d="M9 12h6"/>',
  done: '<path d="M5 12.5l4.5 4.5L19 7.5"/>',
  merge: '<path d="M4 5h6v14H4z" opacity=".45"/><path d="M14 5h6v14h-6z" opacity=".45"/><path d="M7 12h10M14.5 9.5L17 12l-2.5 2.5M9.5 9.5L7 12l2.5 2.5"/>',
  u: '<path d="M4 6h16v12H4z" opacity=".45"/><path d="M4 12c5-3.5 11 3.5 16 0"/>',
  v: '<path d="M4 6h16v12H4z" opacity=".45"/><path d="M12 6c-3.5 4 3.5 8 0 12"/>',
  pencil: '<path d="M4 20l4-1 11-11-3-3L5 16z"/><path d="M14 7l3 3"/>',
  suggest: '<path d="M4 18c4-1 6-4 8-8s4-6 8-6" stroke-dasharray="3 2.6"/><path d="M17 14v6M14 17h6"/>',
  seam: '<path d="M4 18c4-1 6-4 8-8s4-6 8-6"/><circle cx="8.5" cy="15.6" r="1.7"/><circle cx="15.5" cy="7" r="1.7"/>',
  cancel: '<path d="M6 6l12 12M18 6L6 18"/>',
  plus: '<path d="M12 5v14M5 12h14"/>',
  minus: '<path d="M5 12h14"/>',
  stop: '<path d="M4 12h9"/><path d="M17 5v14"/>',
  fit: '<path d="M3 18C8 4 14 20 21 6"/><circle cx="3" cy="18" r="1.6"/><circle cx="12" cy="12.4" r="1.6"/><circle cx="21" cy="6" r="1.6"/>',
  loop: '<circle cx="12" cy="12" r="8"/>',
  unstop: '<path d="M4 12h9M17 12h4"/><path d="M17 5v14" stroke-dasharray="2.5 3"/>',
};
export const icon = (k) => `<svg viewBox="0 0 24 24" aria-hidden="true">${ICONS[k]}</svg>`;
// a menu item's icon, by its key (menuPlan's)
const MENU_ICON = { apply: 'done', cancel: 'cancel', unline: 'clear', unbase: 'minus', base: 'plus', stop: 'stop', choose: 'select', new: 'seam', arm: 'seam', fit: 'fit', track: 'seam', point: 'plus', unpoint: 'minus', loop: 'loop' };
const menuIcon = (x) => { const [k, arg] = x.key.split(':'); return k === 'border' ? arg : k === 'flag' ? (x.label === 'Remove stop' ? 'unstop' : 'stop') : MENU_ICON[k]; };
export function menuPlan(s) {
  const { word, arm, active, t } = s, kinds = s.kinds ?? [], more = (s.more ?? []).map((x) => ({ key: `mx:${x.key}`, label: x.label, title: x.title }));
  // `s.fit`: whether the next line is a curve fitted through vertices (undefined: this caller has none)
  const thing = s.fit ? 'vertex' : 'edge';
  let track = null, here = null;
  if (active) {
    track = { head: `<b>${active.name}</b>, ${active.fresh ? 'being drawn' : 'active'}`, items: [
      { key: 'apply', label: 'Apply', title: `${active.name} is done and kept${arm ? `: the next click begins another ${word}` : `: no ${word} active`}` },
      { key: 'cancel', label: 'Cancel', title: active.fresh ? `${active.name} goes: nothing of it is kept`
        : !active.changed ? `Nothing of ${active.name} changed since it became active: it is let go`
        : active.back ? `${active.name} is put back as it was when it became active` : `${active.name} cannot be put back (how it was is no longer known): it is let go as it is` }] };
  } else if (arm) {
    track = { head: `<b>${s.add}</b>: no ${word} begun`, items: [
      { key: 'apply', label: 'Apply', disabled: true, title: `No ${word} begun yet: click ${s.fit ? 'a vertex' : 'an edge'} first` },
      { key: 'cancel', label: 'Cancel', title: `Ends ${s.add}` }] };
  }
  const begin = (why) => kinds.map((k) => ({ key: `new:${k.key}`, label: `New ${k.label} from this ${thing}`, disabled: !!why, title: why ?? `A ${k.label} is ${s.fit ? 'fitted through the vertices clicked, from this one' : 'tracked both ways from this edge'}${active ? `; ${active.name} is done and kept` : ''}` }));
  const unline = { key: 'unline', label: `Remove ${word}` };
  if (t?.kind === 'base') {
    const stop = t.stop ? { key: 'flag', label: 'Remove stop' }
      : { key: 'flag', label: 'Stop here', disabled: !t.outer, title: t.outer ? 'The line stops with this base edge, untracked past it' : 'A base edge between two others is no end of the line: a stop there would do nothing' };
    here = { head: `<b>${t.name}</b>, base edge ${t.index + 1} of ${t.count}${t.stop ? ' (stop)' : ''}`, items: [stop, { key: 'unbase', label: 'Remove base edge' }, ...more, unline] };
  } else if (t?.kind === 'edge') {
    here = { head: `<b>${t.name}</b>, an edge of it`, items: [
      { key: 'stop', label: 'Add stop here', disabled: !t.tail, title: t.tail ? 'The line stops with this edge, untracked past it' : 'Between two of its base edges: a stop there would do nothing (only a tracked end can stop)' },
      { key: 'base', label: 'Add base edge here', title: 'The line is held on this edge' }, ...more, unline] };
  } else if (t?.kind === 'point' || t?.kind === 'curve') {
    const loop = { key: 'loop', label: t.closed ? 'Open the loop' : 'Close the loop', disabled: !t.closed && t.count < 3, title: t.closed ? 'The curve ends at its first and last points again' : t.count < 3 ? 'A loop needs three points or more' : 'The curve goes on from its last point to its first' };
    here = { head: `<b>${t.name}</b>, ${t.kind === 'point' ? `point ${t.index + 1} of ${t.count}` : 'a fitted curve'}`, items: [
      ...(t.kind === 'point' ? [{ key: 'unpoint', label: 'Remove point', title: 'The curve need not pass by this vertex any more' }] : [{ key: 'point', label: 'Add point here', title: 'The curve is held at this vertex, within its tolerance' }]), ...(s.loops === false ? [] : [loop]), ...more, unline] };
  } else if (t?.kind === 'line') {
    here = { head: `<b>${t.name}</b>`, items: [
      { key: 'choose', label: 'Make active', title: `${t.name} takes the clicks${active ? `; ${active.name} is done and kept` : ''}` }, ...more, unline] };
  } else if (t?.kind === 'free' && t.border) {
    // the border: it is what is set, whole between its corners, whatever the next line is to be
    const set = (s.borders ?? []).map((k) => ({ key: `border:${k.key}`, label: k.label, disabled: !!t.whyBorder, title: t.whyBorder ?? `${k.title}${active ? `; ${active.name} is done and kept` : ''}` }));
    here = { head: 'The border here', items: [
      ...(active && !active.curve && !t.whyBase ? [{ key: 'base', label: `Add base edge to ${active.name}`, title: `${active.name} then runs along this edge (as a click on it)` }] : []), ...set, ...(s.fit && t.vertex ? begin(null) : [])] };
  } else if (t?.kind === 'free') {
    here = { head: s.fit || active?.curve ? 'The mesh here' : 'An edge of the mesh', items: [
      ...(active?.curve ? [{ key: 'point', label: `Add point to ${active.name}`, title: `${active.name} then passes by the vertex nearest the pointer (as a click there)` }] : active ? [{ key: 'base', label: `Add base edge to ${active.name}`, disabled: !!t.whyBase, title: t.whyBase ?? `${active.name} then runs along this edge (as a click on it)` }] : []),
      ...begin(t.why)] };
  }
  const rest = arm || active ? [] : kinds.map((k) => ({ key: `arm:${k.key}`, label: k.add, title: `Then click an edge of the ${k.label}` }));
  if (s.fit !== undefined) {
    rest.push(s.fit ? { key: 'track', label: 'Track edges', title: `The next ${word} is tracked along the mesh's edges from an edge clicked` }
      : { key: 'fit', label: 'Fit curve through vertices', title: `The next ${word} is a smooth curve through the vertices clicked, for where no edges run along it` });
  }
  return { track, here, rest };
}

export function lineTools(B, o) {
  const { THREE, group, camera, renderer, wideSegments, wideLines, DISC, seam, partSize, menuEl, say, name } = o;
  // the active line's base edges over it: white; one with a stop red; a stop with no effect grey; the edge a click
  // would take
  const LOOK = {
    base: { halo: 9, core: 5, color: '#ffffff' },
    stop: { halo: 9, core: 5, color: '#ff3b30' },
    idle: { halo: 9, core: 5, color: '#9a9aa4' },
    hover: { halo: 7, core: 4, color: '#2ee6ff' },
    // a curve that cannot be brought onto the mesh: it shuts nothing
    refused: '#ff7a1a',
  };
  const STOP = 0xff3b30, INACTIVE = 0x9a9aa4, NEAR_LINE = 6, NEAR_VERTEX = 12;
  const lineOf = (id) => B.res.find((r) => r.id === id) ?? null;
  const modelOf = (id) => B.model.lines.find((l) => l.id === id) ?? null;
  const v3 = (v) => new THREE.Vector3(B.M.vx[3 * v], B.M.vx[3 * v + 1], B.M.vx[3 * v + 2]);

  // ── the model ────────────────────────────────────────────────────────────
  const isCurve = (l) => !!l?.points;
  // what line `l` holds of its own, copied
  const own = (l) => ({ bases: l.bases.map((p) => ({ e: p.e, stop: p.stop })), ...(isCurve(l) ? { points: [...l.points] } : {}) });
  // each curve fitted once on a mesh, whatever steps the history takes
  const fits = new WeakMap();
  // (`parts` false: the lines shut nothing, they are a patch's guides)
  function fitted(l) {
    if (!fits.has(B.M)) fits.set(B.M, new Map());
    const known = fits.get(B.M), key = `${l.points}|${!!l.closed}|${l.tol}`;
    if (!known.has(key)) {
      const c = o.curve.fitCurve(B.M, l.points, l.tol, !!l.closed);
      known.set(key, { curve: c.samples ? c : null, why: c.ok ? null : c.why, edges: c.ok && o.parts !== false ? o.curve.partedBy(B.M, c).map((x) => x.edge) : [] });
    }
    const f = known.get(key);
    return { id: l.id, ...f, verts: [], bases: [], ends: [], idle: [], broken: [], crossing: [], length: f.curve?.length ?? 0 };
  }
  const copy = (m) => ({ lines: m.lines.map((l) => ({ ...l, ...own(l) })), next: m.next });
  // the lines of `model` as they run, tracked or fitted
  function solved(model) {
    if (!model.lines.some(isCurve)) return seam.solve(B.M, model);
    const tracked = seam.solve(B.M, { ...model, lines: model.lines.filter((l) => !isCurve(l)) });
    return model.lines.map((l) => (isCurve(l) ? fitted(l) : tracked.find((r) => r.id === l.id))).filter(Boolean);
  }
  function solve() {
    B.res = B.M ? solved(B.model) : [];
    if (B.chosen !== null && !lineOf(B.chosen)) B.chosen = null;
  }
  // a change: the model before it kept for Undo, the lines solved again, drawn, and `said` said (or the page's own)
  function commit(model, said) {
    // the menu open is on the lines as they were
    closeMenu();
    if (o.commit) { o.commit(model, said); return; }
    B.undo.push(copy(B.model));
    B.redo = [];
    B.model = model;
    solve();
    draw();
    o.changed?.();
    say(said(), false);
  }
  function step(from, to) {
    if (!from.length) return;
    closeMenu();
    to.push(copy(B.model));
    B.model = from.pop();
    solve();
    draw();
    o.changed?.();
    say(from === B.undo ? 'Undone.' : 'Redone.', false);
  }
  // `model` solved aside, line `id` of it: a change that leaves two base edges unjoined is refused
  const trial = (model, id) => seam.solve(B.M, { ...model, lines: model.lines.filter((l) => !isCurve(l)) }).find((x) => x.id === id);

  // what a line is, in words: its edges, its length, why each end stopped, its flags with no effect, its gaps
  function lineText(r) {
    const l = modelOf(r.id), edges = r.edges.filter((e) => e >= 0).length, n = l?.bases.length ?? 0;
    if (isCurve(l)) {
      const of = `${name(r.id)}: a curve through ${l.points.length} vert${l.points.length === 1 ? 'ex' : 'ices'}`;
      if (l.points.length < 2) return `${of}: click the next one.`;
      return r.why ? `${of}, not taken: ${r.why}` : `${of}, ${r.length.toFixed(1)} mm${l.closed ? ', a loop' : ''}, within ${Number(l.tol.toPrecision(3))} mm of the mesh`;
    }
    const [a, b] = r.ends.map((e) => seam.REASONS[e.reason] ?? e.reason);
    const ends = a === b ? `both ends: ${a}` : `back: ${a}; on: ${b}`;
    const help = r.ends.some((e) => e.reason === 'none' || e.reason === 'ambiguous') ? ' — click the edge it should take' : r.ends.some((e) => e.reason === 'leap') ? ' — click past it to go on' : '';
    const idle = r.idle.length ? `; the stop on base edge ${r.idle.map((k) => k + 1).join(', ')} has no effect (one between two others is no end)` : '';
    const broken = r.broken.length ? `; no way over the edges from base edge ${r.broken.map((k) => `${k + 1} to ${k + 2}`).join(', ')}` : '';
    const crossing = r.crossing.length ? `; base edge ${r.crossing.map((k) => k + 2).join(', ')} would make it cross itself: not joined` : '';
    return `${name(r.id)}: ${edges} edges, ${r.length.toFixed(1)} mm, ${n} base edge${n === 1 ? '' : 's'}; ${ends}${help}${idle}${broken}${crossing}`;
  }

  // ── the operations ───────────────────────────────────────────────────────
  // the Add button pressed or let go: lines are drawn one after the other until it is let go
  function arm(on, first = o.first?.()) {
    const drawing = B.arm && B.chosen !== null && !stub();
    dropStub();
    B.arm = on;
    B.chosen = null;
    closeMenu();
    draw();
    say(on ? first : drawing ? `${o.add()} ended; the ${o.word} is kept.` : `${o.add()} ended.`, false);
  }
  // the active line as it is now kept (`since`), for Cancel: `was` null for a line begun now
  const one = (l) => ({ ...l, ...own(l) });
  function since(id, fresh = false) {
    const l = fresh ? null : modelOf(id);
    B.since = { M: B.M, id, was: l ? one(l) : null };
  }
  // what is kept is the active line's (not another's, after lines were numbered again or the history stepped)
  const held = () => !!B.since && B.since.id === B.chosen;
  // whether line `l` is as `was`: its base edges and its own fields (those newLine gives)
  const same = (l, was) => l.bases.length === was.bases.length && l.bases.every((p, k) => p.e === was.bases[k].e && !p.stop === !was.bases[k].stop)
    && Object.keys(o.newLine?.() ?? {}).every((k) => l[k] === was[k]) && String(l.points) === String(was.points) && !l.closed === !was.closed && l.tol === was.tol;
  // the menu's Apply: the active line is done and kept; while Add is pressed the next click begins another
  function apply() {
    if (B.chosen === null) return;
    if (stub()) { say(`${name(B.chosen)} has one point: click another, or Cancel.`, true); closeMenu(); return; }
    const id = B.chosen;
    B.chosen = null;
    closeMenu();
    draw();
    say(B.arm ? `${name(id)} done. Click ${thing()} of the next ${o.word}.` : `${name(id)} done: no ${o.word} active.`, false);
  }
  // the menu's Cancel: a line being drawn goes; one made active is put back as it was then (its base edges, its stops,
  // its own fields; one change, undone as any), or only let go when nothing of it changed or the mesh under it did;
  // Add stays as it is. With Add pressed and no line begun: Add is let go
  function cancel() {
    const id = B.chosen, l = id === null ? null : modelOf(id), was = B.since?.was ?? null;
    if (!l) { if (B.arm) arm(false); else if (id !== null) { B.chosen = null; draw(); } return; }
    closeMenu();
    const on = B.arm ? ` Click ${thing()} of the next ${o.word}.` : '';
    if (held() && !was) { removeLine(id, `${name(id)} cancelled: nothing of it is kept.${on}`); return; }
    const back = held() && B.since.M === B.M, changed = !was || !back || !same(l, was), said = name(id);
    B.chosen = null;
    if (!changed || !back) { draw(); say(changed ? `${said} let go as it is: how it was is no longer known, it cannot be put back.${on}` : `${said} let go: nothing of it had changed.${on}`, false); return; }
    const m = copy(B.model);
    m.lines[m.lines.findIndex((x) => x.id === id)] = { ...one(was), id };
    commit(m, () => `${said} cancelled: put back as it was.${on}`);
  }
  // why no line takes edge e (a crease, the barrier the line stops at; `l`: of that line of the model, null: of a
  // new one); null: it may
  const refused = (e, l = null) => (o.refuse ? o.refuse(e, l) : B.M.crease[e] ? o.crease : null);
  const crease = (e, l = null) => {
    const why = refused(e, l);
    if (why) say(why, true);
    return !!why;
  };
  // ── a curve's points ──
  const thing = () => (B.fit ? 'a vertex' : 'an edge');
  // the active line a curve of one point: no line yet, so it goes when it is let go
  const stub = () => { const l = B.chosen === null ? null : modelOf(B.chosen); return isCurve(l) && l.points.length < 2; };
  function dropStub() {
    if (!stub()) return;
    const id = B.chosen, m = copy(B.model);
    m.lines = m.lines.filter((x) => x.id !== id);
    B.chosen = null;
    commit(m, () => `${name(id)} had one point only: dropped.`);
  }
  function fitClick(v) {
    const m = copy(B.model), id = m.next++;
    m.lines.push({ id, ...(o.newLine?.() ?? {}), bases: [], points: [v], closed: false, tol: o.curveTol() });
    since(id, true);
    B.chosen = id;
    commit(m, () => lineText(lineOf(id)));
  }
  // vertex v added to curve `id` where it lies along it; one of its points again: taken away (its only one: the line goes)
  function addPoint(id, v) {
    const l = modelOf(id), r = lineOf(id);
    if (!isCurve(l) || !r) return;
    const had = l.points.indexOf(v);
    if (had >= 0) { removePoint(id, had); return; }
    const at = l.points.length < 2 || !r.curve ? l.points.length : o.curve.placeOn(B.M, r.curve, v), m = copy(B.model);
    m.lines.find((x) => x.id === id).points.splice(at, 0, v);
    B.chosen = id;
    commit(m, () => `Point ${at + 1} of ${l.points.length + 1} added. ${lineText(lineOf(id))}`);
  }
  function removePoint(id, k) {
    const l = modelOf(id);
    if (!isCurve(l)) return;
    if (l.points.length <= 1) { removeLine(id, `${name(id)} removed: its only point taken away.`); return; }
    const m = copy(B.model), ml = m.lines.find((x) => x.id === id);
    ml.points.splice(k, 1);
    if (ml.points.length < 3) ml.closed = false;
    commit(m, () => `Point ${k + 1} removed. ${lineText(lineOf(id))}`);
  }
  // the next line begun: a curve fitted through vertices (`on`), or tracked along edges
  function setFit(on) {
    B.fit = on;
    closeMenu();
    draw();
    const next = `The next ${o.word} is ${on ? 'fitted: click the vertices it passes by, one after the other' : 'tracked: click an edge it runs along'}.`;
    say(B.chosen !== null ? `${name(B.chosen)} stays as it is. ${next}` : next, false);
  }
  // (`fields`: what the line is told beside newLine's own)
  function armClick(e, fields = {}) {
    if (crease(e)) return;
    const m = copy(B.model), id = m.next++;
    m.lines.push({ id, ...(o.newLine?.() ?? {}), ...fields, bases: [{ e, stop: false }] });
    since(id, true);
    B.chosen = id;
    commit(m, () => lineText(lineOf(id)));
  }
  // edge e added to line `id`'s base edges (a stop flag on it: `stop`), where it lies along the line as it runs now; a
  // click on one of its base edges again takes that one away (its only one: the line goes)
  function addBase(id, e, stop = false) {
    const r = lineOf(id), l = modelOf(id);
    if (!r || !l) return;
    const had = l.bases.findIndex((p) => p.e === e);
    if (had >= 0) {
      if (!stop) removeBase(id, had);
      else if (!l.bases[had].stop) flag(id, had);
      return;
    }
    if (crease(e, l)) return;
    const at = seam.placeOf(B.M, r, e), m = copy(B.model), ml = m.lines.find((x) => x.id === id);
    ml.bases.splice(at, 0, { e, stop });
    const t = trial(m, id);
    if (t.broken.length || t.crossing.length) { say(o.unjoined?.(l) ?? `Not added: no way over the edges to that edge from its neighbours along ${name(id)} without crossing a crease or the line itself.`, true); return; }
    B.chosen = id;
    commit(m, () => `${stop ? 'Stop edge' : 'Base edge'} ${at + 1} of ${ml.bases.length} added. ${lineText(lineOf(id))}`);
  }
  // base edge k of line `id` removed (none left: the line goes)
  function removeBase(id, k) {
    const l = modelOf(id);
    if (!l) return;
    if (l.bases.length <= 1) { removeLine(id, `${name(id)} removed: its only base edge taken away.${B.arm ? ' Click an edge to begin another.' : ''}`); return; }
    const m = copy(B.model);
    m.lines.find((x) => x.id === id).bases.splice(k, 1);
    const t = trial(m, id);
    if (t.broken.length || t.crossing.length) { say('Not removed: without it there is no way over the edges between its neighbours that crosses no crease and not the line itself.', true); return; }
    commit(m, () => `Base edge ${k + 1} removed. ${lineText(lineOf(id))}`);
  }
  // the stop flag of line `id`'s base edge k set or taken away
  function flag(id, k) {
    const m = copy(B.model), p = m.lines.find((x) => x.id === id)?.bases[k];
    if (!p) return;
    p.stop = !p.stop;
    commit(m, () => `${p.stop ? 'Stop set on' : 'Stop taken from'} base edge ${k + 1}. ${lineText(lineOf(id))}`);
  }
  // line `id`'s own fields (those newLine gives) changed to `fields`
  function change(id, fields, said) {
    const m = copy(B.model), l = m.lines.find((x) => x.id === id);
    if (!l) return;
    Object.assign(l, fields);
    commit(m, said);
  }
  function removeLine(id, said = `${name(id)} removed.`) {
    const m = copy(B.model);
    m.lines = m.lines.filter((x) => x.id !== id);
    if (B.chosen === id) B.chosen = null;
    commit(m, () => said);
  }
  // line `id` made the active one
  function choose(id) {
    if (B.chosen !== id) dropStub();
    if (B.chosen !== id) since(id);
    B.chosen = id;
    B.arm = false;
    closeMenu();
    draw();
    const r = lineOf(id);
    say(r ? `Active: ${lineText(r)}` : '', false);
  }
  // no line active (Done, Escape, a click beside the part)
  function done() {
    if (B.chosen === null) return;
    dropStub();
    B.arm = false;
    B.chosen = null;
    closeMenu();
    draw();
    say(`No ${o.word} active.`, false);
  }

  // ── drawing ──────────────────────────────────────────────────────────────
  function drop3(list) {
    for (const x of list) { group.remove(x); if (x.userData.wide) wideLines.delete(x.userData.wide); x.geometry?.dispose(); x.material?.dispose(); }
    list.length = 0;
  }
  // edges `es` as segments (six numbers an edge)
  function segs(es) {
    const M = B.M, out = new Float32Array(6 * es.length);
    es.forEach((e, i) => { for (let k = 0; k < 3; k++) { out[6 * i + k] = M.vx[3 * M.ea[e] + k]; out[6 * i + 3 + k] = M.vx[3 * M.eb[e] + k]; } });
    return out;
  }
  // where curve `r` runs on the part, as segments: its feet, on the facets, so that no part of it is hidden under them
  function curveSegs(r) {
    const s = r.curve?.samples ?? [], out = new Float32Array(6 * Math.max(0, s.length - 1));
    for (let i = 1; i < s.length; i++) for (let k = 0; k < 3; k++) { out[6 * i - 6 + k] = s[i - 1].q[k]; out[6 * i - 3 + k] = s[i].q[k]; }
    return out;
  }
  // a line as it is drawn, tracked or fitted
  const runs = (r) => (isCurve(modelOf(r.id)) ? curveSegs(r) : segs(r.edges.filter((e) => e >= 0)));
  // a set of lines on a halo, into `list`
  function wide(list, pos, look, order) {
    if (!pos.length) return;
    const halo = wideSegments(pos, new THREE.Color(look.edge ?? 0x000000), look.halo, order), core = wideSegments(pos, new THREE.Color(look.color), look.core, order + 1);
    // drawn with what is half transparent (after what is not), so by their order after it, not dimmed under it
    if (o.over) halo.material.transparent = core.material.transparent = true;
    group.add(halo, core);
    list.push(halo, core);
  }
  // round dots (`round`) or squares at the middles of edges `es`, on a dark halo, seen through the part
  function dots(list, es, color, size, round, order) {
    const M = B.M, pos = new Float32Array(3 * es.length);
    es.forEach((e, i) => { for (let k = 0; k < 3; k++) pos[3 * i + k] = (M.vx[3 * M.ea[e] + k] + M.vx[3 * M.eb[e] + k]) / 2; });
    dotsAt(list, pos, color, size, round, order);
  }
  // the same at vertices `vs`, and at places `pos`
  const vertexDots = (list, vs, color, size, order) => dotsAt(list, Float32Array.from(vs.flatMap((v) => [0, 1, 2].map((k) => B.M.vx[3 * v + k]))), color, size, true, order);
  function dotsAt(list, pos, color, size, round, order) {
    if (!pos.length) return;
    const geo = new THREE.BufferGeometry();
    geo.setAttribute('position', new THREE.BufferAttribute(pos, 3));
    for (const [c, s, order2] of [[0x000000, size + 4, order], [color, size, order + 1]]) {
      const p = new THREE.Points(order2 === order ? geo : geo.clone(), new THREE.PointsMaterial({ color: c, size: s, sizeAttenuation: false, depthTest: false, transparent: true, ...(round ? { map: DISC, alphaTest: 0.5 } : {}) }));
      p.renderOrder = order2; p.raycast = () => {};
      group.add(p); list.push(p);
    }
  }
  // the lines: the active one strong, with its base edges over it (white; one with a stop red, with a square at its
  // middle so that a short one is seen; a stop with no effect grey), the others quieter and without theirs; lines of
  // one look drawn together
  function draw() {
    drop3(B.drawn.lines);
    if (!B.M) return;
    const by = new Map();
    for (const r of B.res) {
      if (isCurve(modelOf(r.id))) continue;
      const active = r.id === B.chosen, look = o.look(r, active), key = `${active}|${look.halo}|${look.core}|${look.color}|${look.edge}`;
      if (!by.has(key)) by.set(key, { look, active, es: [] });
      for (const e of r.edges) if (e >= 0) by.get(key).es.push(e);
    }
    for (const { look, active, es } of by.values()) wide(B.drawn.lines, segs(es), look, active ? 14 : 12);
    for (const r of B.res) {
      if (!isCurve(modelOf(r.id))) continue;
      const active = r.id === B.chosen, look = o.look(r, active);
      // the edges the active one shuts, thin under it
      if (active) wide(B.drawn.lines, segs(r.edges), { ...look, halo: look.halo / 3, core: look.core / 3 }, 12);
      wide(B.drawn.lines, curveSegs(r), r.why ? { ...look, color: LOOK.refused } : look, active ? 14 : 12);
    }
    const l = modelOf(B.chosen), r = lineOf(B.chosen);
    if (isCurve(l)) vertexDots(B.drawn.lines, l.points, 0xffffff, 9, 20);
    else if (l && r) {
      const idle = new Set(r.idle), of = (keep) => l.bases.filter(keep).map((p) => p.e);
      const base = of((p) => !p.stop), stop = of((p, k) => p.stop && !idle.has(k)), off = of((p, k) => idle.has(k));
      wide(B.drawn.lines, segs(base), LOOK.base, 16);
      wide(B.drawn.lines, segs(stop), LOOK.stop, 18);
      wide(B.drawn.lines, segs(off), LOOK.idle, 18);
      dots(B.drawn.lines, base, 0xffffff, 7, true, 20);
      dots(B.drawn.lines, stop, STOP, 11, false, 24);
      dots(B.drawn.lines, off, INACTIVE, 11, false, 24);
    }
    o.render();
  }
  // under the pointer: the edge a click would take (a new line's, or one more base edge of the active line)
  function drawHover() {
    drop3(B.drawn.hover);
    const h = B.hover;
    if (!h || !o.on()) return;
    if (h.edges) { wide(B.drawn.hover, segs(h.edges), LOOK.hover, 32); return; }
    if (h.vertex >= 0) { vertexDots(B.drawn.hover, [h.vertex], 0x2ee6ff, 11, 32); return; }
    if (h.edge === undefined || h.edge < 0) return;
    wide(B.drawn.hover, segs([h.edge]), LOOK.hover, 32);
  }

  // ── where the pointer is ─────────────────────────────────────────────────
  const ray = new THREE.Raycaster(), ptr = new THREE.Vector2();
  function hitAt(x, y) {
    if (!B.pick) return null;
    const r = renderer.domElement.getBoundingClientRect();
    ptr.set(((x - r.left) / r.width) * 2 - 1, -((y - r.top) / r.height) * 2 + 1);
    ray.setFromCamera(ptr, camera);
    const h = ray.intersectObject(B.pick, false)[0];
    return h && h.faceIndex != null ? { facet: h.faceIndex, point: h.point, dist: h.distance } : null;
  }
  // a vertex on the screen: [x, y] client pixels, null behind the camera
  const screen = (v) => screenAt(v3(v));
  function screenAt(at) {
    const p = at.clone().project(camera);
    if (p.z > 1) return null;
    const r = renderer.domElement.getBoundingClientRect();
    return [(p.x + 1) / 2 * r.width + r.left, (1 - p.y) / 2 * r.height + r.top];
  }
  // how far (pixels) (x, y) lies from edge a-b on the screen, and where along it (0 at a, 1 at b); null: behind the camera
  function toEdge(x, y, va, vb) {
    return toSegment(x, y, screen(va), screen(vb));
  }
  function toSegment(x, y, a, b) {
    if (!a || !b) return null;
    const dx = b[0] - a[0], dy = b[1] - a[1], l2 = dx * dx + dy * dy;
    const t = l2 > 0 ? Math.max(0, Math.min(1, ((x - a[0]) * dx + (y - a[1]) * dy) / l2)) : 0;
    return { d: Math.hypot(a[0] + t * dx - x, a[1] + t * dy - y), t };
  }
  // the line nearest (x, y) on the screen within NEAR_LINE pixels, not behind the part there (`hit`): its id and its
  // edge there, or null
  function nearLine(x, y, hit, only = null, among = B.res) {
    let best = null, near = NEAR_LINE;
    // a line farther than the facet hit by a hundredth of the part is behind it
    const cam = camera.position, slack = 0.01 * partSize();
    for (const r of among) {
      if (only !== null && r.id !== only) continue;
      const s = r.curve?.samples ?? [], at = s.map((q) => new THREE.Vector3(...q.q)), on = at.map(screenAt);
      for (let i = 1; i < s.length; i++) {
        const d = toSegment(x, y, on[i - 1], on[i]);
        if (!d || d.d >= near || (hit && at[i - 1].clone().lerp(at[i], d.t).distanceTo(cam) > hit.dist + slack)) continue;
        near = d.d;
        best = { id: r.id, edge: -1 };
      }
      for (let i = 1; i < r.verts.length; i++) {
        if (r.edges[i - 1] < 0) continue;
        const s = toEdge(x, y, r.verts[i - 1], r.verts[i]);
        if (!s || s.d >= near) continue;
        if (hit && v3(r.verts[i - 1]).lerp(v3(r.verts[i]), s.t).distanceTo(cam) > hit.dist + slack) continue;
        near = s.d;
        best = { id: r.id, edge: r.edges[i - 1] };
      }
    }
    return best;
  }
  // the edge of the mesh's border nearest (x, y) on the screen within NEAR_LINE pixels, not behind the part there
  // (`hit`): a click just beside the outline means it as well as one on it; -1: none
  function borderNear(x, y, hit) {
    let best = -1, near = NEAR_LINE;
    for (let e = 0; e < B.M.E; e++) {
      if (B.M.ecount[e] !== 1) continue;
      const a = B.M.ea[e], b = B.M.eb[e], s = toEdge(x, y, a, b);
      if (!s || s.d >= near || (hit && v3(a).lerp(v3(b), s.t).distanceTo(camera.position) > hit.dist + 0.01 * partSize())) continue;
      near = s.d;
      best = e;
    }
    return best;
  }
  // what a left click at (x, y) would do: { kind, ... } (null: nothing). The edge it takes is the side of the facet
  // under the pointer nearest it. With a line active a click on the part only ever adds a base edge to it or takes one
  // of its own away (never makes another line active: no conflicts); with none, a click on a line activates it, or
  // while Add is pressed begins a line
  // the corner of the facet hit nearest the point hit
  function vertexAt(hit) {
    const vs = [0, 1, 2].map((k) => B.M.corner[3 * hit.facet + k]), d = vs.map((v) => v3(v).distanceTo(hit.point));
    return vs[d.indexOf(Math.min(...d))];
  }
  // beside the part: the vertex of a crease (or border) nearest (x, y) on the screen within NEAR_VERTEX pixels, and not
  // behind the part; -1: none. A curve is to end on the part's own outline, which a click easily misses by a pixel
  function vertexBeside(x, y) {
    const near = [], slack = 0.01 * partSize();
    for (let v = 0; v < B.M.V; v++) {
      const at = B.M.creaseV[v] ? screen(v) : null, d = at ? Math.hypot(at[0] - x, at[1] - y) : Infinity;
      if (d <= NEAR_VERTEX) near.push({ v, d, at });
    }
    near.sort((a, b) => a.d - b.d);
    return near.slice(0, 8).find(({ v, at }) => { const h = hitAt(...at); return !h || h.dist >= v3(v).distanceTo(camera.position) - slack; })?.v ?? -1;
  }
  function intent(x, y) {
    if (!B.M) return null;
    const hit = hitAt(x, y);
    const side = () => seam.nearestSide(B.M, hit.facet, hit.point.toArray());
    const vertex = () => vertexAt(hit);
    if (!hit && (isCurve(modelOf(B.chosen)) || (B.arm && B.chosen === null && B.fit))) {
      const v = vertexBeside(x, y);
      if (v >= 0) return B.chosen === null ? { kind: 'fit', vertex: v } : { kind: 'point', id: B.chosen, vertex: v };
    }
    if (B.arm && B.chosen === null) return !hit ? null : B.fit ? { kind: 'fit', vertex: vertex() } : { kind: 'arm', edge: side() };
    if (hit && isCurve(modelOf(B.chosen))) return { kind: 'point', id: B.chosen, vertex: vertex() };
    // beside the part: the active line let go, but not while lines are being drawn (the menu's Apply ends one)
    if (B.chosen !== null) return hit ? { kind: 'base', id: B.chosen, edge: side() } : B.arm ? null : { kind: 'unchoose' };
    const l = nearLine(x, y, hit);
    if (l) return { kind: 'choose', id: l.id };
    // a line only suggested (`o.hints()`: each { id, verts, edges }), after those there are
    const hints = o.hints?.() ?? [], h = hints.length ? nearLine(x, y, hit, null, hints) : null;
    return h ? { kind: 'hint', id: h.id, edges: hints.find((r) => r.id === h.id).edges } : null;
  }
  // what a right click at (x, y) is on, for its menu: a base edge of the active line ({ kind: 'base', id, index,
  // edge }), another edge of it ('edge'), a line not active ('line'), an edge of the mesh on no line ('free': the side
  // of the facet under the pointer nearest it); null: beside the part and near no line. A line within NEAR_LINE pixels
  // is taken first, the active one before the others
  function menuTarget(x, y) {
    if (!B.M) return null;
    const hit = hitAt(x, y), vertex = hit ? vertexAt(hit) : -1;
    const on = (id, edge) => {
      if (id !== B.chosen) return { kind: 'line', id, edge };
      if (isCurve(modelOf(id))) return pointOr(vertex, 'curve');
      const index = modelOf(id)?.bases.findIndex((p) => p.e === edge) ?? -1;
      return index >= 0 ? { kind: 'base', id, index, edge } : { kind: 'edge', id, edge };
    };
    // on a point of the active curve when that vertex is the one meant, else `kind`
    const pointOr = (v, kind) => { const index = modelOf(B.chosen).points.indexOf(v); return index >= 0 ? { kind: 'point', id: B.chosen, index, vertex: v } : { kind, id: B.chosen, vertex: v }; };
    const near = (B.chosen !== null ? nearLine(x, y, hit, B.chosen) : null) ?? nearLine(x, y, hit);
    if (near) return on(near.id, near.edge);
    const outer = o.borders ? borderNear(x, y, hit) : -1;
    if (outer >= 0) return { kind: 'free', edge: outer, border: true, ...(hit ? { vertex } : {}) };
    if (!hit) return null;
    if (isCurve(modelOf(B.chosen)) && modelOf(B.chosen).points.includes(vertex)) return pointOr(vertex, 'curve');
    const e = seam.nearestSide(B.M, hit.facet, hit.point.toArray());
    if (e < 0) return null;
    if (o.borders && B.M.ecount[e] === 1 && !B.res.some((r) => r.edges.includes(e))) return { kind: 'free', edge: e, border: true, vertex };
    const line = (lineOf(B.chosen)?.edges.includes(e) ? lineOf(B.chosen) : null) ?? B.res.find((r) => !r.curve && r.edges.includes(e));
    return line && !line.curve ? on(line.id, e) : B.fit || isCurve(modelOf(B.chosen)) ? { kind: 'free', edge: e, vertex } : { kind: 'free', edge: e };
  }
  function act(it, none) {
    if (!it) { if (!B.arm && B.chosen === null) say(none, false); return; }
    if (it.kind === 'unchoose') { done(); return; }
    if (it.kind === 'choose') { choose(it.id); return; }
    if (it.kind === 'hint') { o.take(it.id); return; }
    if (it.kind === 'fit') { fitClick(it.vertex); return; }
    if (it.kind === 'point') { addPoint(it.id, it.vertex); return; }
    if (it.edge < 0) return;
    if (it.kind === 'arm') armClick(it.edge);
    else if (it.kind === 'base') addBase(it.id, it.edge);
  }

  // ── the right click's menu (as the Edit state's region menu) ─────────────
  // (`o.borders`: what the mesh's border may be set as, each { key (the line's way), label, title }; none: no such items)
  // what it holds: menuPlan's, from the state and what the pointer is on (`t`, menuTarget's). A stop flag is offered on
  // the line's first and last base edges only (each is an end; one between two others is none), and taken away
  // anywhere; "Add stop here" only on an edge of a tracked end (it becomes the outer base edge)
  const kinds = () => o.kinds?.() ?? [{ key: '', label: o.word, add: o.add() }];
  function plan(t) {
    const l = t && t.id !== undefined ? modelOf(t.id) : null, r = l ? lineOf(t.id) : null;
    const cur = B.chosen === null ? null : modelOf(B.chosen), was = held() ? B.since.was : null, known = held() && (!was || B.since.M === B.M);
    let on = null;
    if (t?.kind === 'free') on = { kind: 'free', ...(t.border ? { border: true, vertex: t.vertex !== undefined, whyBorder: refused(t.edge) } : {}), why: B.fit ? null : refused(t.edge), whyBase: cur && !isCurve(cur) ? refused(t.edge, cur) : null };
    else if (l && r && isCurve(l) && (t.kind === 'point' || t.kind === 'curve')) on = { kind: t.kind, name: name(t.id), index: t.index, count: l.points.length, closed: !!l.closed };
    else if (l && r && t.kind === 'base') on = { kind: 'base', name: name(t.id), index: t.index, count: l.bases.length, stop: !!l.bases[t.index]?.stop, outer: t.index === 0 || t.index === l.bases.length - 1 };
    else if (l && r && t.kind === 'edge') { const i = r.edges.indexOf(t.edge); on = { kind: 'edge', name: name(t.id), tail: i < r.bases[0] || i > r.bases[r.bases.length - 1] }; }
    else if (l && r) on = { kind: 'line', name: name(t.id) };
    return menuPlan({ word: o.word, loops: o.loops, borders: o.borders?.(), fit: o.curve ? !!B.fit : undefined, add: o.add(), arm: B.arm, kinds: kinds(), t: on, more: l && on?.kind !== 'free' ? o.menu?.(l) ?? [] : [],
      active: cur ? { name: name(cur.id), curve: isCurve(cur), fresh: known && !was, changed: !known || (!!was && !same(cur, was)), back: known } : null });
  }
  const esc = (x) => String(x ?? '').replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);
  const buttons = (items) => items.map((x) => `<button data-m="${esc(x.key)}"${x.key === 'unline' ? ' class="danger"' : ''}${x.disabled ? ' disabled' : ''}${x.title ? ` title="${esc(x.title)}"` : ''}>${menuIcon(x) ? icon(menuIcon(x)) : ''}<span>${x.label}</span></button>`).join('');
  // the menu at (x, y), on `t` (menuTarget's; null: on nothing): Apply and Cancel side by side first, where the
  // pointer is, then the rest; the edge it is on lit while it is open
  function openMenu(t, x, y) {
    const p = plan(t);
    if (!p.track && !p.here && !p.rest.length) return;
    B.menu = t ?? { kind: 'none' };
    menuEl.innerHTML = [
      p.track ? `<div class="edit-menu-head">${p.track.head}</div><div class="barp-menu-row">${buttons(p.track.items)}</div>` : '',
      p.here ? `<div class="edit-menu-head">${p.here.head}</div>${buttons(p.here.items)}` : '',
      buttons(p.rest)].join('');
    const box = menuEl.parentElement.getBoundingClientRect();
    menuEl.hidden = false;
    const w = menuEl.offsetWidth, h = menuEl.offsetHeight;
    menuEl.style.left = `${Math.max(0, Math.min(x - box.left, box.width - w - 4))}px`;
    menuEl.style.top = `${Math.max(0, Math.min(y - box.top, box.height - h - 4))}px`;
    B.hover = t && (t.edge !== undefined || t.vertex !== undefined) ? { kind: 'menu', edge: t.edge, vertex: t.vertex } : null;
    drawHover();
  }
  function closeMenu() {
    if (B.menu) { B.hover = null; drawHover(); }
    B.menu = null; menuEl.hidden = true;
  }
  menuEl.addEventListener('click', (e) => {
    const b = e.target.closest('button'), t = B.menu;
    if (!b || !t || b.disabled) return;
    closeMenu();
    // nothing while the page is busy (a fit under way): as a click on the part
    if (!o.on() || o.busy()) return;
    const [what, arg] = b.dataset.m.split(':');
    if (what === 'apply') apply();
    else if (what === 'cancel') cancel();
    else if (what === 'arm') { o.kind?.(arg); arm(true); }
    else if (what === 'new') { o.kind?.(arg); dropStub(); if (B.fit) fitClick(t.vertex); else armClick(t.edge); }
    else if (what === 'border') { dropStub(); armClick(t.edge, { way: arg }); }
    else if (what === 'fit' || what === 'track') setFit(what === 'fit');
    else if (what === 'point') addPoint(t.id ?? B.chosen, t.vertex);
    else if (what === 'unpoint') removePoint(t.id, t.index);
    else if (what === 'loop') { const on = !modelOf(t.id)?.closed; change(t.id, { closed: on }, () => `${on ? 'Closed' : 'Opened'}. ${lineText(lineOf(t.id))}`); }
    else if (what === 'mx') o.menuAct?.(arg, t.id);
    else if (what === 'choose') choose(t.id);
    else if (what === 'flag') flag(t.id, t.index);
    else if (what === 'unbase') removeBase(t.id, t.index);
    else if (what === 'unline') removeLine(t.id);
    else if (what === 'stop') addBase(t.id, t.edge, true);
    else if (what === 'base') addBase(t.kind === 'free' ? B.chosen : t.id, t.edge);
  });
  // the browser's own menu: none over ours
  menuEl.addEventListener('contextmenu', (e) => e.preventDefault());

  // ── the pointer ──────────────────────────────────────────────────────────
  // only a press and release that moved 4 pixels or less acts: a left or right drag orbits, a middle drag pans, as ever; a
  // right click opens the menu and changes nothing by itself. `none`: what a click on nothing says
  function listen(none) {
    let down = null, moved = null, frame = 0, shut = null;
    const canvas = renderer.domElement;
    // a press that closed the menu (`shut`: below) only closes it: its click takes no edge
    canvas.addEventListener('pointerdown', (e) => { if (!o.on()) return; down = { x: e.clientX, y: e.clientY, button: e.button, shut: shut === e || !!B.menu }; shut = null; closeMenu(); });
    canvas.addEventListener('pointerup', (e) => {
      if (!o.on()) return;
      const was = down;
      down = null;
      if (!was || was.button !== e.button || Math.hypot(e.clientX - was.x, e.clientY - was.y) > 4 || o.busy()) return;
      if (e.button === 2) { openMenu(menuTarget(e.clientX, e.clientY), e.clientX, e.clientY); return; }
      if (e.button === 0 && !was.shut) act(intent(e.clientX, e.clientY), none());
      hover(e.clientX, e.clientY);
    });
    // the browser's own menu: none over the part while the lines take clicks
    canvas.addEventListener('contextmenu', (e) => { if (o.on()) e.preventDefault(); });
    // the pointer moved: what a click would take shown, once a frame, not while a button is held (orbiting, panning)
    canvas.addEventListener('pointermove', (e) => {
      // the menu open: the edge it is on stays lit
      if (!o.on() || B.menu) return;
      if (e.buttons) { if (B.hover) { B.hover = null; drawHover(); } return; }
      moved = [e.clientX, e.clientY];
      if (!frame) frame = requestAnimationFrame(() => { frame = 0; if (moved) hover(...moved); });
    });
    canvas.addEventListener('pointerleave', () => { moved = null; if (B.menu) return; B.hover = null; drawHover(); });
    // a press anywhere else closes the menu
    addEventListener('pointerdown', (e) => { if (B.menu && !menuEl.contains(e.target)) { shut = e; closeMenu(); } }, true);
  }
  function hover(x, y) {
    if (!o.on() || o.busy() || B.menu) return;
    B.hover = intent(x, y);
    renderer.domElement.style.cursor = B.hover?.kind === 'choose' || B.hover?.kind === 'hint' ? 'pointer' : 'crosshair';
    drawHover();
  }

  return { runs, isCurve, fitClick, addPoint, removePoint, setFit, copy, solve, solved, commit, step, lineText, arm, apply, cancel, armClick, addBase, removeBase, flag, change, removeLine, choose, done, drop3, segs, wide, draw, drawHover, hitAt, screen, nearLine, intent, menuTarget, plan, act, openMenu, closeMenu, listen, hover, lineOf, modelOf };
}

// (kept here for Node to test) what is said of a patch whose vertices do not tell its surface between them (its info's
// `unsure`, `between` in mm); '' where they do
export function unsureNote(info, fmt) {
  if (!info?.unsure) return '';
  const by = info.between == null ? '' : ` Fitted again with less smoothing it moves by ${fmt(info.between)} mm between them.`;
  return `Unsure between its vertices: its net is about as fine as they are.${by} Raise the tolerance, or use a finer mesh.`;
}
// how a patch's fit stands against the painting's tolerance: its vertices' worst distance `worst` over `tol` (mm).
// 'fits' (green): within it, and no more than twice finer; 'below' (blue): more than twice finer than asked;
// 'above': past it, yellow at the tolerance through orange to red at four times it and beyond. { band, colour, ratio },
// or null when either is no positive number
export function fitShade(worst, tol) {
  const w = Number(worst), t = Number(tol);
  if (!(Number.isFinite(w) && w >= 0 && Number.isFinite(t) && t > 0)) return null;
  const ratio = w / t;
  if (ratio > 1) {
    const k = Math.min(1, Math.log2(ratio) / 2);
    return { band: 'above', colour: `hsl(${Math.round(48 * (1 - k))} 88% ${Math.round(46 - 4 * k)}%)`, ratio };
  }
  return ratio >= 0.5 ? { band: 'fits', colour: '#2e9e4f', ratio } : { band: 'below', colour: '#2f7fd6', ratio };
}

// ── a patch's curves as the module takes them (edit.js's Patch mode; web/wasm/src/edit.rs, edit_patch_guides) ──
// The facets of region `region` (`owner`: each facet's region) out of the facets' corners `pos` (nine numbers a facet,
// the painting's order): { pos (theirs, as seam.readMesh reads them), of (each one's number in the painting) }. Read
// alone, the patch's border is the mesh's border, so a curve tracked on them stops there as at a crease
export function regionFacets(pos, owner, region) {
  const of = [];
  for (let f = 0; f < owner.length; f++) if (owner[f] === region) of.push(f);
  const out = new Float32Array(9 * of.length);
  of.forEach((f, i) => { for (let q = 0; q < 9; q++) out[9 * i + q] = pos[9 * f + q]; });
  return { pos: out, of: Uint32Array.from(of) };
}
// a facet's side k with no facet beside it, as the second facet of an edge: OPEN + k (edit.rs's OPEN)
const OPEN = 0xfffffffd;
// The patch's border, for the curves drawn along it (walls): `M` the region's facets read alone, `of` their numbers in
// the painting, `pos` and `owner` the painting's facets' corners and regions. { out (each edge of M: the facet beside
// it out of the region, by its number; -1: none, or an inner edge), loop (the outer border's edges in order, the way
// the facets turn: the longest loop, as the core takes it), verts (the vertex each begins at), place (each edge's
// place in it; -1: not on it), stops (what a wall tracked along it stops at, at the vertex each edge begins at: null, or
// 'corner' (the border turns there by a crease's angle, either way); and, of a border with fewer than two corners,
// 'neighbour' (the face beside it changes: another region, or none) or 'meets' (a crease between the faces beside it
// comes to the border there)). A side of the patch is what lies between two corners, whatever is beside it: the core
// lays it whole, and a part of it marked bends the rest }
export function readBorder(M, of, seam, pos, owner, region) {
  const out = new Int32Array(M.E).fill(-1), place = new Int32Array(M.E).fill(-1), next = new Map();
  for (let e = 0; e < M.E; e++) if (M.ecount[e] === 1) next.set(M.corner[3 * M.ef[2 * e] + M.es[2 * e]], e);
  // the loops, the longest kept
  const from = (e) => M.corner[3 * M.ef[2 * e] + M.es[2 * e]], to = (e) => M.corner[3 * M.ef[2 * e] + (M.es[2 * e] + 1) % 3];
  const long = (e) => Math.hypot(...[0, 1, 2].map((k) => M.vx[3 * M.ea[e] + k] - M.vx[3 * M.eb[e] + k]));
  const seen = new Set();
  let loop = [], most = 0;
  for (const first of next.values()) {
    const l = [];
    let sum = 0;
    for (let e = first; e !== undefined && !seen.has(e); e = next.get(to(e))) { seen.add(e); l.push(e); sum += long(e); }
    if (sum > most) { most = sum; loop = l; }
  }
  loop.forEach((e, i) => { place[e] = i; });
  // the facets out of the region with a corner on its border: read as a mesh of their own, for the creases among them
  const key = (x, y, z) => `${x === 0 ? 0 : x},${y === 0 ? 0 : y},${z === 0 ? 0 : z}`, at = new Map(), xs = new Set();
  for (const v of next.keys()) { const p = [M.vx[3 * v], M.vx[3 * v + 1], M.vx[3 * v + 2]]; at.set(key(...p), v); xs.add(p[0]); }
  const vertex = (f, k) => { const o = 9 * f + 3 * k; return xs.has(pos[o]) ? at.get(key(pos[o], pos[o + 1], pos[o + 2])) ?? -1 : -1; };
  const ring = [];
  for (let f = 0; f < owner.length; f++) {
    if (owner[f] === region) continue;
    const v = [vertex(f, 0), vertex(f, 1), vertex(f, 2)];
    if (v[0] < 0 && v[1] < 0 && v[2] < 0) continue;
    ring.push(f);
    for (let k = 0; k < 3; k++) {
      const a = v[k], b = v[(k + 1) % 3], e = a >= 0 && b >= 0 ? seam.edgeBetween(M, a, b) : -1;
      if (e >= 0 && M.ecount[e] === 1 && out[e] < 0) out[e] = f;
    }
  }
  const rp = new Float32Array(9 * ring.length);
  ring.forEach((f, i) => { for (let q = 0; q < 9; q++) rp[9 * i + q] = pos[9 * f + q]; });
  const R = seam.readMesh(rp), met = new Set();
  for (let e = 0; e < R.E; e++) {
    if (R.ecount[e] < 2 || !R.crease[e]) continue;
    for (const v of [R.ea[e], R.eb[e]]) { const w = at.get(key(R.vx[3 * v], R.vx[3 * v + 1], R.vx[3 * v + 2])); if (w !== undefined) met.add(w); }
  }
  // the region's angle at each vertex: pi where its border runs straight on
  const angle = new Float64Array(M.V);
  const P = (v) => [M.vx[3 * v], M.vx[3 * v + 1], M.vx[3 * v + 2]];
  for (let f = 0; f < M.n; f++) for (let k = 0; k < 3; k++) {
    const [p, q, r] = [0, 1, 2].map((d) => P(M.corner[3 * f + (k + d) % 3])), a = q.map((x, i) => x - p[i]), b = r.map((x, i) => x - p[i]);
    const c = Math.hypot(a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]);
    angle[M.corner[3 * f + k]] += Math.atan2(c, a[0] * b[0] + a[1] * b[1] + a[2] * b[2]);
  }
  const beside = (e) => (out[e] < 0 ? -1 : owner[out[e]]);
  const stops = loop.map((e, i) => {
    const v = from(e), before = loop[(i + loop.length - 1) % loop.length];
    if (Math.abs(Math.PI - angle[v]) >= seam.CREASE_DEG * Math.PI / 180) return 'corner';
    return beside(before) !== beside(e) ? 'neighbour' : met.has(v) ? 'meets' : null;
  });
  if (stops.filter((x) => x === 'corner').length > 1) stops.forEach((x, i) => { if (x !== 'corner') stops[i] = null; });
  return { out, loop, verts: loop.map(from), place, stops };
}
// why a wall's end stopped, in words (beside seam.js's REASONS)
export const WALL_REASONS = {
  corner: 'a corner of the border',
  neighbour: 'the face beside it changes',
  meets: 'a crease meets the border',
  smooth: 'its last base edge (this border has no two ends to run between)',
};
// A curve along the patch's border `B` (readBorder's), line `l` whose base edges lie on it, as seam.solve gives a line
// (and `wall`: true): from its first base edge the way the border turns to its last, and on past each end to where the
// border stops a wall (readBorder's `stops`), or not at all past a base edge flagged as
// a stop, nor where fewer than two such places cut the border (it would run all round). A corner between two base
// edges: not joined (`broken`: no wall goes round one)
export function wallLine(M, B, l) {
  const n = B.loop.length, p0 = B.place[l.bases[0].e], off = l.bases.map((p) => (B.place[p.e] - p0 + n) % n);
  const broken = [], crossing = [], idle = [];
  let last = 0;
  off.forEach((d, k) => {
    if (k === 0) return;
    if (d <= last) { crossing.push(k - 1); return; }
    for (let i = last + 1; i <= d; i++) if (B.stops[(p0 + i) % n] === 'corner') { broken.push(k - 1); break; }
    last = d;
  });
  l.bases.forEach((p, k) => { if (p.stop && k > 0 && k < l.bases.length - 1) idle.push(k); });
  const cut = B.stops.filter(Boolean).length >= 2;
  let back = 0, on = last, from = l.bases[0].stop ? 'stop' : 'smooth', to = l.bases[l.bases.length - 1].stop ? 'stop' : 'smooth';
  if (cut && from !== 'stop') { while (!B.stops[(p0 + back + n) % n] && on - back + 1 < n) back--; from = B.stops[(p0 + back + n) % n] ?? 'closed'; }
  if (cut && to !== 'stop') { while (!B.stops[(p0 + on + 1) % n] && on - back + 1 < n) on++; to = B.stops[(p0 + on + 1) % n] ?? 'closed'; }
  const edges = [], verts = [];
  for (let i = back; i <= on; i++) { const j = (p0 + i + n) % n; edges.push(B.loop[j]); verts.push(B.verts[j]); }
  verts.push(B.verts[(p0 + on + 1) % n]);
  let length = 0;
  for (const e of edges) length += Math.hypot(...[0, 1, 2].map((k) => M.vx[3 * M.ea[e] + k] - M.vx[3 * M.eb[e] + k]));
  return { id: l.id, wall: true, verts, edges, bases: off.map((d) => d - back), ends: [{ reason: from, at: verts[0] }, { reason: to, at: verts[verts.length - 1] }], length, idle, broken, crossing };
}
// a patch's curves as they run: those whose base edges all lie on its outer border along it (wallLine), the others as
// seam.solve tracks them
// whether curve `l` is one along the border `B`: its base edges all on it (a fitted one has none)
export const onBorder = (B, l) => l.bases.length > 0 && l.bases.every((p) => B.place[p.e] >= 0);
export function solveCurves(M, B, seam, model) {
  const wall = (l) => !!B && onBorder(B, l);
  const inner = seam.solve(M, { lines: model.lines.filter((l) => !wall(l)) });
  return model.lines.map((l) => (wall(l) ? wallLine(M, B, l) : inner.find((r) => r.id === l.id)));
}
// why edge e of `M` may be no base edge of curve `l` (null: of a new curve); null: it may
export function curveRefuses(M, B, l, e) {
  const outer = B.place[e] >= 0;
  if (!outer && M.ecount[e] === 1) return 'That edge is on a hole\'s border: a wall is a stretch of the patch\'s outer border.';
  if (!outer && M.crease[e]) return 'That edge is on a crease: a curve runs over the smooth face, or along its border.';
  if (!l) return null;
  const wall = onBorder(B, l);
  if (wall && !outer) return 'The active curve is a wall: it runs along the border only. End it first (a right click and Apply, or Escape); then the next begins.';
  if (!wall && outer) return 'The active curve runs inside the patch and stops at its border. To mark the wall there, end this curve first (a right click and Apply, or Escape).';
  return null;
}
// an edge of `M` (the region's facets read, `of` their numbers in the painting) as the two facets it lies between, in
// the painting's numbers (the smaller first); for an edge of one facet (the patch's border `B`, readBorder's) that
// facet and the one beside it out of the region, or OPEN + its side where there is none; null with no border given
export function edgePair(M, of, seam, e, B = null) {
  const f = seam.edgeFacets(M, e).facets;
  if (f.length === 1 && B && B.out[e] < 0) return [of[f[0]], OPEN + M.es[2 * e]];
  if (f.length !== 2 && !(f.length === 1 && B)) return null;
  const [a, b] = [of[f[0]], f.length === 2 ? of[f[1]] : B.out[e]];
  return a < b ? [a, b] : [b, a];
}
// a number as the module reads it in a word: single precision's bits
const bits = (x) => new Uint32Array(Float32Array.of(x).buffer)[0];
// vertex v as a facet about it and its corner there
function cornerAt(M, v) {
  const f = M.ef[2 * M.vedge[M.vstart[v]]];
  return [f, [0, 1, 2].find((k) => M.corner[3 * f + k] === v)];
}
// whether fitted curve `l`, running as `r`, is one the patch can follow: two points or more, and on the mesh
export const curveTaken = (l, r) => l.points.length > 1 && !!r?.curve && !r.why;
// the lines `model` (each { id, way: 'u' or 'v', jump, bases }) as they run (`res`, seam.solve's) on `M`, as the
// module reads them: the curves' count, then each one's way (0 U, 1 V; plus 2 for one marked a curvature break,
// `jump`), its base edges' count and its edges' count, its base edges (each its two facets and its stop flag) and its
// edges in order (each its two facets, as edgePair gives them on the border `B`). A fitted curve (`curve`: curve.js):
// its way plus 4, its points' count and its crossings', its tolerance, its points (each a facet and its corner) and its
// crossings (each a facet, its side, the share of the way along it and the curve's place there); one that is none yet
// (curveTaken) left out
export function curveWords(M, of, seam, model, res, B = null, curve = null) {
  const w = [0];
  for (const l of model.lines) {
    const r = res.find((x) => x.id === l.id);
    if (!r) continue;
    if (l.points) {
      const on = curve && curveTaken(l, r) ? curve.crossings(M, r.curve) : null;
      if (!on) continue;
      w[0]++;
      w.push((l.way === 'v' ? 1 : 0) + (l.jump ? 2 : 0) + 4, l.points.length, on.length, bits(l.tol));
      for (const v of l.points) { const [f, k] = cornerAt(M, v); w.push(of[f], k); }
      for (const x of on) w.push(of[x.f], x.k, ...[x.t, ...x.p].map(bits));
      continue;
    }
    const bases = l.bases.map((p) => [edgePair(M, of, seam, p.e, B), p.stop]).filter(([q]) => q);
    const edges = r.edges.filter((e) => e >= 0).map((e) => edgePair(M, of, seam, e, B)).filter(Boolean);
    if (!bases.length) continue;
    w[0]++;
    w.push((l.way === 'v' ? 1 : 0) + (l.jump ? 2 : 0), bases.length, edges.length);
    for (const [[a, b], stop] of bases) w.push(a, b, stop ? 1 : 0);
    for (const [a, b] of edges) w.push(a, b);
  }
  return Uint32Array.from(w);
}
// the lines again from the module's `guides` (each { way, jump, bases: [[a, b, stop]], use, why }, a region's info),
// on `M` (`of` the facets' numbers in the painting): { lines: [{ id, way, jump, bases, use, why }], next } (`use`,
// `why`: what the fit made of it); a base edge no more the region's (inside it, or on its border `B`) left out, a curve
// with none left too; a fitted one (`points`, `tol`) again by its vertices, those of facets no more the region's left out
export function curvesModel(M, of, seam, guides, B = null) {
  const at = new Map();
  of.forEach((f, i) => at.set(f, i));
  const edgeOf = (a, b) => {
    const fa = at.get(a), fb = at.get(b);
    if (fa === undefined || fb === undefined) {
      const f = fa ?? fb, beside = fa === undefined ? a : b;
      if (f === undefined || !B) return -1;
      for (let k = 0; k < 3; k++) {
        const e = M.fedge[3 * f + k];
        if (e >= 0 && M.ecount[e] === 1 && (beside >= OPEN ? B.out[e] < 0 && beside - OPEN === k : B.out[e] === beside)) return e;
      }
      return -1;
    }
    for (let k = 0; k < 3; k++) {
      const e = M.fedge[3 * fa + k];
      if (e >= 0 && seam.edgeFacets(M, e).facets.includes(fb)) return e;
    }
    return -1;
  };
  const lines = [];
  for (const g of guides ?? []) {
    if (g.points) {
      const points = [...new Set(g.points.filter(([f]) => at.has(f)).map(([f, k]) => M.corner[3 * at.get(f) + k]))];
      if (points.length > 1) lines.push({ id: lines.length + 1, way: g.way === 'v' ? 'v' : 'u', jump: !!g.jump, bases: [], points, closed: false, tol: Math.fround(g.tol), use: g.use ?? null, why: g.why ?? null });
      continue;
    }
    const bases = g.bases.map(([a, b, stop]) => ({ e: edgeOf(a, b), stop: !!stop })).filter((p) => p.e >= 0);
    if (bases.length) lines.push({ id: lines.length + 1, way: g.way === 'v' ? 'v' : 'u', jump: !!g.jump, bases, use: g.use ?? null, why: g.why ?? null });
  }
  return { lines, next: lines.length + 1 };
}
