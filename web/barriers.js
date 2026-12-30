// The Barriers state: border lines drawn by hand on the mesh, with a dashboard of its own beside the Surfaces, B-rep
// and Edit ones. The mesh's creases (its edges folding 30° or more, or of one facet) are found on entering and drawn,
// fixed; the user draws seam lines where two surfaces meet smoothly, which the painter cannot see (the lines' tools
// are lines.js's, which the Edit state's Patch mode draws a patch's curves with too). Add seam, then a
// click on an edge of the mesh (the side of the facet under the pointer nearest it): that edge is the seam's first
// base edge, and the line is tracked from it both ways along the curve its edges follow, each end until it reaches a
// crease, its own line, or no edge (or two alike) continues it; another seam stops nothing, lines cross (seam.js: the
// reading and the tracking, no page in it). Add seam stays pressed: the menu's Apply ends the seam being drawn and the
// next click begins another; its Cancel drops that seam, or with none begun lets Add seam go. One seam is active at a time (the one being drawn,
// a row, or a click on a line with none active; Done or Escape: none): a click on the part adds the edge there to its
// base edges, and the line then runs along that very edge (routed between its base edges in order, tracked on past
// the outer ones); a click on one of its base edges again takes it away (the only one: the seam goes). A right click
// (no drag) changes nothing by itself: it opens a menu (lines.js), Apply and Cancel for the seam tracked and what can
// be done with what the pointer is on: a base edge or another edge of the active seam's line (a stop flag on its first
// or last base edge, that end stops with it; a base edge added or removed; the line removed), another seam (made
// active, removed), an edge on no seam (a base edge of the active seam, a new seam from it). The other seams are drawn
// quieter, without their base edges, and take no left clicks. The lines are kept while the file stays open (leaving the state, a repaint), and
// are barriers to the NG pipeline's walks: `pairs()` gives their edges, each as the two facets it lies between, and
// Paint, the debugger's recording and the Edit state's bucket send them along (app.js, seamPairs; the walks cross none:
// painting::Barriers in the core). The Edit state shows them over its part (`shown()`). `edges()` gives them and the creases with their facets' sides. Taken
// from app.js as brep.js is: `barrierState(deps)` gives the state (`touched()` is told of each change; `save` and `load`: the seams as store.js keeps them), app.js calls it where the page changes.
import * as THREE from 'three';

// the help line: Add seam pressed (no seam begun, one being drawn), a line chosen, none
const HELP = {
  first: 'Click an edge of the seam: the line is tracked from it both ways. Escape, or a right click and Cancel, ends Add seam.',
  drawing: 'Click more edges the seam must run along; a click on one of them again takes it away. A right click for the menu: Apply (this seam done, the next click begins another), Cancel (this seam dropped), and what can be done with the edge under the pointer.',
  chosen: 'A click on an edge adds it to the active seam, which then runs along it (on one of its base edges again: takes it away). A right click for the menu: Apply (done), Cancel (what was done to the seam since it became active undone), and what can be done with the edge or the seam under the pointer. Done or Escape: no seam active.',
  firstFit: 'Click the vertices the seam passes by, one after the other: a smooth curve is fitted through them. Begin and end on the borders it is to part. A right click for the menu.',
  curve: 'A click on a vertex adds a point where it lies along the curve; on a point again: takes it away. The curve ends at its first and last points: end them on borders, or walks go round. A right click for the menu: Apply, Cancel, Close the loop.',
  hint: 'Suggested seams (green and violet, listed below; none is a barrier yet): a click on one, on the part or its ✓, takes it as a seam of yours; ✕ drops it.',
  none: 'Add seam, then click an edge on a smooth border. Where no edges run along it, right-click and choose Fit curve through vertices. A seam\'s row, or a click on its line, makes it active; a right click on an edge or a seam for its menu.',
};
// the end's reason in short, for the list
const SHORT = { crease: 'crease', stop: 'stop edge', closed: 'loop', self: 'met itself', none: 'no way on', ambiguous: 'two ways on', leap: 'edge length changes', guard: 'guard' };
// the drawing: creases thin and light, seams pink, the line chosen yellow and wider, each on a dark halo so that it
// reads over any colouring and in both themes (the active seam's base edges and the edge a click would take: lines.js)
const LOOK = {
  crease: { halo: 3.4, core: 1.6, color: '#f2f2f2' },
  seam: { halo: 6, core: 3.4, color: '#ff3dbb' },
  chosen: { halo: 8, core: 5, color: '#ffe14d' },
  // the seams only suggested: those sure, and those whose ends were joined to a border near by
  sure: { halo: 5, core: 2.8, color: '#3ddc84' },
  joined: { halo: 5, core: 2.8, color: '#b58cff' },
  // the seams not active: thinner, on a fainter halo
  quiet: { halo: 4, core: 2.2, color: '#ff8fd6' },
};

export function barrierState(d) {
  const { $, S, scene, camera, renderer, status, escHtml, lab, facetsGeometry, wideSegments, wideLines, DISC, seam, curve, lines, track, fronts, meetLeave, brep, editOf, partSize, paintTol = () => 0, touched = () => {}, cornersHash } = d;
  const group = new THREE.Group();
  group.visible = false;
  scene.add(group);
  // `on`: the state entered; `M`: the mesh read (seam.readMesh) for `file`; `model`: the lines (each its id and its base
  // edges: a mesh edge `e`, a stop flag `stop`), `next` the next line's id; `res`: the lines as they run
  // (seam.solve); `chosen`: the line chosen (its id, or null); `arm`: Add seam pressed (with `chosen`: that seam is
  // being drawn; without: the next click on an edge begins one); `undo`/`redo`: the models before and after; `said`: the last thing said; `menu`: the right click's menu
  // open (what it is on); `since`: the active seam as it was when it became active (lines.js, for the menu's Cancel)
  // `fit`: the next seam is a curve through vertices (lines.js); `tol`: the curves' tolerance typed (null: curveTol's own)
  // `hint`: the seams suggested (suggest): `lines` (each { id, edges, verts, length, joined }), `gone` those dropped, `busy`: being
  // looked for (what is said of it), `turn`: which asking it is
  const NO_HINT = { M: null, lines: [], gone: new Set(), busy: null };
  const B = { hint: { ...NO_HINT, turn: 0 }, on: false, file: null, M: null, reading: false, readSecs: 0, pick: null, model: { lines: [], next: 1 }, res: [], chosen: null, arm: false, fit: false, tol: null,
    creases: true, undo: [], redo: [], said: '', error: false, hover: null, menu: null, since: null, drawn: { creases: [], lines: [], hover: [], hints: [] } };
  window.untessellatorBarriers = B;
  const panel = $('barriersPanel'), menuEl = $('barriersMenu'), icon = lines.icon;
  const name = (id) => `Seam ${id}`;
  const canvas = renderer.domElement;
  // a curve's tolerance (mm): the one typed, else the painting's, else (nothing painted yet) a five-thousandth of the part
  const ownTol = () => paintTol() || 2e-4 * partSize();
  const curveTol = () => B.tol ?? ownTol();
  // the lines' tools (lines.js), their seams pink, the active one yellow and wider, the others quieter while one is
  const T = lines.lineTools(B, { THREE, group, camera, renderer, wideSegments, wideLines, DISC, seam, curve, curveTol, partSize, menuEl, name, word: 'seam', add: () => 'Add seam',
    on: () => B.on, busy: () => B.reading, say, changed: touched, render: () => render(), first: () => (B.fit ? HELP.firstFit : HELP.first),
    hints, take: (id) => take([id]),
    look: (r, active) => (active ? LOOK.chosen : B.chosen === null ? LOOK.seam : LOOK.quiet),
    crease: 'That edge is a crease: the painter sees it already. Click an edge that is not drawn as one.' });
  const { solve, commit, step, lineText, drop3, segs, wide, draw, drawHover, hitAt, screen, closeMenu, removeLine, choose, done } = T;
  const modelOf = T.modelOf;
  const arm = (on) => T.arm(on);
  function clearAll() {
    if (!B.model.lines.length) return;
    if (!confirm(`Clear all? ${B.model.lines.length} seam line${B.model.lines.length === 1 ? '' : 's'} and their base edges go (Undo brings them back).`)) return;
    B.chosen = null;
    commit({ lines: [], next: B.model.next }, () => 'Cleared.');
  }
  function say(text, error) { B.said = text; B.error = error; render(); }

  // ── the seams suggested (experimental) ───────────────────────────────────
  // Where fronts from every facet are stopped (untessellator_core::waves), the tracker runs on from there, and the lines a border
  // shows along are kept (track.js): offered, never taken by themselves, and no barriers until they are.
  // those still to choose of: not dropped, nor run along by a seam there is over half of their edges
  function hints() {
    const H = B.hint;
    if (H.M !== B.M || !H.lines.length) return [];
    const on = new Set(B.res.flatMap((r) => r.edges));
    return H.lines.filter((l) => !H.gone.has(l.id) && 2 * l.edges.filter((e) => on.has(e)).length <= l.edges.length);
  }
  let drawnHints = '';
  function drawHints(list) {
    const key = B.M ? `${B.hint.turn}|${list.map((l) => l.id)}` : '';
    if (key === drawnHints) return;
    drawnHints = key;
    drop3(B.drawn.hints);
    for (const k of [false, true]) wide(B.drawn.hints, segs(list.filter((l) => l.joined === k).flatMap((l) => l.edges)), k ? LOOK.joined : LOOK.sure, 11);
  }
  function forget() { B.hint = { ...NO_HINT, gone: new Set(), turn: B.hint.turn + 1 }; }
  async function suggest() {
    if (B.hint.busy) { forget(); say('Suggest seams cancelled.', false); return; }
    forget();
    const H = B.hint, M = B.M, still = () => B.hint === H && B.M === M && B.on;
    H.busy = 'reading where surfaces part…';
    say('Suggest seams: reading where surfaces part…', false);
    let out;
    try { out = await fronts(); } catch (err) { out = { error: err.message ?? String(err) }; }
    if (!still()) return;
    const fail = (why) => { H.busy = null; say(`No seams suggested: ${why}.`, true); };
    if (out.error) { fail(out.error); return; }
    const N = 8, rows = new Float32Array(out.edges), of = track.matched(M, rows, N);
    if (of.every((i) => i < 0)) { fail('the fronts were read on other facets than those shown'); return; }
    const row = (e) => {
      const i = of[e], o = N * i;
      return i < 0 ? null : { i, crease: rows[o + 6] === 1, front: rows[o + 6] === 2, score: rows[o + 7], length: Math.hypot(rows[o] - rows[o + 3], rows[o + 1] - rows[o + 4], rows[o + 2] - rows[o + 5]) };
    };
    // a slice at a time, so that the page answers meanwhile
    let found;
    try {
      const all = track.tracking(M, row);
      for (let since = performance.now(); !found;) {
        const step = all.next();
        if (step.done) found = step.value;
        else if (performance.now() - since > 40) {
          H.busy = `following lines, ${Math.round((100 * step.value.done) / step.value.of)}%…`;
          say(`Suggest seams: ${H.busy}`, false);
          await new Promise((r) => setTimeout(r, 0));
          if (!still()) return;
          since = performance.now();
        }
      }
    } catch (err) { fail(err.message ?? String(err)); return; }
    const kept = found.filter((l) => l.kept || l.joined).map((l) => ({ l, edges: l.whole.filter((e) => e >= 0 && !M.crease[e]) })).filter((x) => x.edges.length);
    // the longest first; one over the edges of others before it, over half of its own, says nothing more
    const on = new Set();
    H.busy = null;
    H.M = M;
    H.lines = kept.sort((a, b) => a.l.joined - b.l.joined || b.l.length - a.l.length).filter(({ edges }) => { const again = edges.filter((e) => on.has(e)).length; edges.forEach((e) => on.add(e)); return 2 * again <= edges.length; })
      .sort((a, b) => b.l.length - a.l.length).map(({ l, edges }, i) => ({ id: i + 1, edges, verts: track.verts(M, edges), length: l.length, joined: !l.kept }));
    const n = hints().length;
    say(n ? `${n} seam${n === 1 ? '' : 's'} suggested. Look them over: some may be no border.` : H.lines.length ? 'Nothing new to suggest: your seams run along all that was found.' : 'No seams found to suggest: add them by hand.', false);
  }
  // suggestions `ids` made seams as if drawn by hand, all one change
  function take(ids) {
    const m = T.copy(B.model), on = new Set(B.res.flatMap((r) => r.edges)), were = m.lines.length;
    let other = 0;
    for (const l of hints().filter((x) => ids.includes(x.id))) {
      if (2 * l.edges.filter((e) => on.has(e)).length > l.edges.length) continue;
      const { bases, same } = track.basesOf(B.M, l.edges);
      if (!same) other++;
      l.edges.forEach((e) => on.add(e));
      m.lines.push({ id: m.next++, bases });
    }
    const n = m.lines.length - were;
    if (!n) return;
    B.hover = null; drawHover();
    commit(m, () => `${n === 1 ? `${name(m.next - 1)} taken` : `${n} seams taken`} from those suggested.${other ? ` ${other === 1 && n === 1 ? 'It runs' : `${other} of them run`} a little otherwise than suggested: look at ${other === 1 ? 'it' : 'them'}.` : ''}`);
  }
  function dropHints(ids) {
    ids.forEach((id) => B.hint.gone.add(id));
    B.hover = null; drawHover();
    say(ids.length === 1 ? 'Suggestion dropped.' : `${ids.length} suggestions dropped.`, false);
  }
  const HINT_ROWS = 60;
  function hintRows(list) {
    if (!list.length) return '';
    const sure = list.filter((l) => !l.joined).length;
    const rows = list.slice(0, HINT_ROWS).map((l) => `<div class="barp-line" data-hint="${l.id}" title="Suggested${l.joined ? ': an end of it was joined to a border near by' : ''}. A click takes it"><span class="chip" style="background:${(l.joined ? LOOK.joined : LOOK.sure).color}">?</span>
        <span class="txt"><span class="n">${l.length.toFixed(1)} mm, ${l.edges.length} edge${l.edges.length === 1 ? '' : 's'}</span><br><span class="ends">${l.joined ? 'an end joined' : 'sure'}</span></span>
        <button data-take="${l.id}" title="Take it as a seam">✓</button><button class="danger" data-nohint="${l.id}" title="Drop this suggestion">✕</button></div>`).join('');
    return `<div class="dash-row"><b>Suggested</b><span class="n">${list.length}, longest first</span></div>
      <div class="barp-lines">${rows}${list.length > HINT_ROWS ? `<div class="edit-hint">${list.length - HINT_ROWS} shorter ones more, on the part.</div>` : ''}</div>
      <div class="edit-actions"><button data-takesure title="Take every sure one (green) as a seam: one step for Undo"${sure ? '' : ' disabled'}>${icon('done')}<span>Take ${sure} sure</span></button><button class="danger" data-nohints title="Drop every suggestion">${icon('clear')}<span>Drop all</span></button></div>`;
  }

  function drawCreases() {
    drop3(B.drawn.creases);
    if (!B.M || !B.creases) return;
    const es = [];
    for (let e = 0; e < B.M.E; e++) if (B.M.crease[e]) es.push(e);
    wide(B.drawn.creases, segs(es), LOOK.crease, 10);
  }
  // the pointer (lines.js): a click acts as lines.js says, a right click opens the menu (Apply, Cancel, what is under it)
  T.listen(() => HELP.none);
  addEventListener('keydown', (e) => {
    if (!B.on || e.target.closest?.('input, textarea, select')) return;
    const key = e.key.toLowerCase();
    if ((e.ctrlKey || e.metaKey) && (key === 'z' || key === 'y')) {
      e.preventDefault();
      if (key === 'y' || e.shiftKey) step(B.redo, B.undo); else step(B.undo, B.redo);
    } else if ((e.key === 'Delete' || e.key === 'Backspace') && B.chosen !== null) {
      e.preventDefault();
      removeLine(B.chosen);
    }
  });

  // ── the dashboard ────────────────────────────────────────────────────────
  function render() {
    if (!B.on) { panel.hidden = true; return; }
    panel.hidden = false;
    const offered = hints();
    drawHints(offered);
    const M = B.M, c = M?.counts;
    const more = c ? [c.open ? `${c.open} open` : '', c.over ? `${c.over} of more than two facets` : ''].filter(Boolean).join(', ') : '';
    const rows = B.res.map((r) => {
      const l = modelOf(r.id), edges = r.edges.filter((e) => e >= 0).length, n = l?.bases.length ?? 0;
      if (T.isCurve(l)) {
        return `<div class="barp-line${r.id === B.chosen ? ' chosen' : ''}" data-line="${r.id}" title="${escHtml(lineText(r))}"><span class="chip">${r.id}</span>
        <span class="txt"><span class="n">${r.length.toFixed(1)} mm, a curve (${l.points.length} point${l.points.length === 1 ? '' : 's'})</span><br><span class="ends">${l.closed ? 'loop' : 'ends at its points'}</span>${r.why && l.points.length > 1 ? `<br><span class="note">not taken, no barrier: ${escHtml(r.why)}</span>` : ''}</span>
        <button class="danger" data-remove="${r.id}" title="Remove ${name(r.id)}">${icon('clear')}</button></div>`;
      }
      const note = [r.idle.length ? `a stop between two base edges does nothing (base edge ${r.idle.map((k) => k + 1).join(', ')})` : '', r.broken.length ? 'a gap: no way between two base edges' : '', r.crossing.length ? 'a base edge would make it cross itself: not joined' : ''].filter(Boolean).join('; ');
      const why = r.ends.map((e) => seam.REASONS[e.reason] ?? e.reason);
      return `<div class="barp-line${r.id === B.chosen ? ' chosen' : ''}" data-line="${r.id}" title="${escHtml(lineText(r))}"><span class="chip">${r.id}</span>
        <span class="txt"><span class="n">${r.length.toFixed(1)} mm, ${edges} edges (${n} base)</span><br><span class="ends">${r.ends.map((e, i) => `<span title="${escHtml(why[i])}">${escHtml(SHORT[e.reason] ?? why[i])}</span>`).join(' · ')}</span>${note ? `<br><span class="note">${escHtml(note)}</span>` : ''}</span>
        <button class="danger" data-remove="${r.id}" title="Remove ${name(r.id)}">${icon('clear')}</button></div>`;
    }).join('');
    const lines = B.model.lines.length;
    const fitting = T.isCurve(modelOf(B.chosen)), tol = fitting ? modelOf(B.chosen).tol : curveTol();
    const help = fitting ? HELP.curve : B.arm && B.chosen === null && B.fit ? HELP.firstFit : B.arm ? (B.chosen === null ? HELP.first : HELP.drawing) : B.chosen !== null ? HELP.chosen : offered.length ? HELP.hint : HELP.none;
    panel.innerHTML = `<div class="dash-title"><b>Barriers</b><span class="count">${B.reading ? '' : `${lines} seam${lines === 1 ? '' : 's'}`}</span><button class="close" data-close title="Leave Barriers (the lines are kept while the file is open)">×</button></div>
      <div class="dash-row"><label title="The mesh's edges folding ${seam.CREASE_DEG}° or more, or with not two facets: the painter sees them; seam lines stop at them"><input type="checkbox" data-creases${B.creases ? ' checked' : ''}> Creases</label><span class="n">${c ? `${c.creases} edges, ${seam.CREASE_DEG}° or more${more ? ` (${more})` : ''}` : B.reading ? 'reading…' : ''}</span></div>
      <div class="edit-actions edit-tools"><button data-arm aria-pressed="${!!B.arm}" title="Add seam: click an edge of the seam; the line is tracked both ways from it. More clicks add the edges it must run along, a click on one of them again takes it away. A right click opens the menu: Apply (the seam done, the next click begins another) and Cancel (the seam dropped; with no seam begun, Add seam ended, as Escape or the button again do)"${B.M ? '' : ' disabled'}>${icon('seam')}<span>Add seam</span></button><button data-done title="Done: no seam active (Escape too)"${B.chosen === null ? ' disabled' : ''}>${icon('done')}<span>Done</span></button><button data-suggest aria-pressed="${!!B.hint.busy}" title="${B.hint.busy ? 'Cancel' : 'Suggest seams (experimental): borders where surfaces meet smoothly, looked for on the mesh, for you to take or drop. It misses some, and some it gives are none'}"${B.M ? '' : ' disabled'}>${icon('suggest')}<span>${B.hint.busy ? 'Cancel' : 'Suggest seams'}</span></button></div>
      <div class="edit-hint">${help}</div>
      ${B.fit || fitting ? `<div class="dash-row"><label title="How far (mm) a fitted curve may pass from the vertices between its ends, and from the mesh. Empty: the painting's tolerance">Curve tolerance <input type="number" min="0" step="any" data-curvetol value="${Number(tol.toPrecision(3))}"> mm</label></div>` : ''}
      <div class="barp-lines">${rows || '<div class="edit-hint">No seam lines yet.</div>'}</div>
      ${hintRows(offered)}
      <div class="edit-hint" data-use>${lines ? 'The NG pipeline\'s walks cross no seam: Paint again, or fill with the Edit state\'s bucket, to use them.' : 'Seams are barriers to the NG pipeline: Paint and the Edit state\'s bucket stop at them.'}</div>
      <div class="edit-actions"><button data-undo title="Undo (Ctrl+Z)"${B.undo.length ? '' : ' disabled'}>${icon('undo')}<span>Undo</span></button><button data-redo title="Redo (Ctrl+Shift+Z)"${B.redo.length ? '' : ' disabled'}>${icon('redo')}<span>Redo</span></button><button class="danger" data-clear title="Remove every seam line (undoable)"${lines ? '' : ' disabled'}>${icon('clear')}<span>Clear all</span></button></div>
      <div class="edit-said${B.error ? ' error' : ''}">${escHtml(B.reading ? 'Reading the mesh\'s edges…' : B.said || 'Nothing drawn yet.')}</div>`;
  }
  panel.addEventListener('click', (e) => {
    const b = e.target.closest('button');
    const row = e.target.closest('[data-line]'), hint = e.target.closest('[data-hint]');
    if (b?.disabled) return;
    const v = b?.dataset ?? {};
    if (v.close !== undefined) { leave(); return; }
    if (v.arm !== undefined) { arm(!B.arm); return; }
    if (v.done !== undefined) { done(); return; }
    if (v.undo !== undefined) { step(B.undo, B.redo); return; }
    if (v.redo !== undefined) { step(B.redo, B.undo); return; }
    if (v.clear !== undefined) { clearAll(); return; }
    if (v.remove !== undefined) { removeLine(+v.remove); return; }
    if (v.suggest !== undefined) { suggest(); return; }
    if (v.takesure !== undefined) { take(hints().filter((l) => !l.joined).map((l) => l.id)); return; }
    if (v.nohints !== undefined) { dropHints(hints().map((l) => l.id)); return; }
    if (v.nohint !== undefined) { dropHints([+v.nohint]); return; }
    if (hint) { take([+hint.dataset.hint]); return; }
    if (row) choose(+row.dataset.line);
  });
  // the suggestion under the pointer in the list, lit on the part
  panel.addEventListener('pointerover', (e) => {
    const id = +(e.target.closest('[data-hint]')?.dataset.hint ?? 0), l = id ? hints().find((x) => x.id === id) : null;
    if (!l && B.hover?.kind !== 'hint') return;
    B.hover = l ? { kind: 'hint', id, edges: l.edges } : null;
    drawHover();
  });
  panel.addEventListener('pointerleave', () => { if (B.hover?.kind === 'hint') { B.hover = null; drawHover(); } });
  panel.addEventListener('change', (e) => {
    if (e.target.dataset.curvetol === undefined) return;
    const text = e.target.value.trim(), given = Number(text), l = modelOf(B.chosen);
    if (e.target.validity?.badInput || (text && !(given > 0 && Number.isFinite(given)))) { say('A curve\'s tolerance is a positive number of millimetres (empty: the painting\'s).', true); return; }
    B.tol = text ? given : null;
    if (T.isCurve(l)) T.change(l.id, { tol: curveTol() }, () => lineText(T.lineOf(l.id)));
    else say(`The next curves are fitted within ${Number(curveTol().toPrecision(3))} mm.`, false);
  });
  panel.addEventListener('change', (e) => { if (e.target.dataset.creases !== undefined) { B.creases = e.target.checked; drawCreases(); } });

  // ── reading the mesh, once a file ────────────────────────────────────────
  async function read() {
    B.reading = true;
    render();
    // the status strip kept at its height while it says what it does
    const el = $('status');
    el.style.minHeight = `${el.offsetHeight}px`;
    status('Barriers: reading the mesh\'s edges and creases…', 'busy');
    // the strip drawn before the reading holds the page
    await new Promise((r) => requestAnimationFrame(() => setTimeout(r, 0)));
    const file = S.file;
    let geo, M, err = null;
    try {
      geo = facetsGeometry();
      M = seam.readMesh(geo.getAttribute('position').array);
    } catch (e) { err = e; }
    el.style.minHeight = '';
    B.reading = false;
    if (S.file !== file) return false;
    if (err) { status(`Barriers: the mesh could not be read (${err.message ?? err}).`, 'error'); return false; }
    B.M = M; B.file = file; B.readSecs = M.secs;
    B.pick?.geometry.dispose();
    B.pick = new THREE.Mesh(geo);
    const c = M.counts;
    status(`Barriers: ${c.edges} edges, ${c.creases} creases (${seam.CREASE_DEG}° or more), read in ${M.secs.toFixed(2)} s.`);
    return true;
  }

  // ── entering and leaving ─────────────────────────────────────────────────
  function why() {
    return !S.bytes ? 'once a file is open'
      : lab.view ? 'in the painting only (← Back to it)'
      : !(S.preview || S.meshes.length) ? (S.previewError ? 'the file has no preview' : 'once the part is shown')
      : null;
  }
  function button() {
    const b = $('barriers'), w = why();
    b.disabled = w !== null;
    b.title = w === null ? `Barriers: draw seam lines by hand where surfaces meet smoothly; the mesh's creases (${seam.CREASE_DEG}° or more) shown. The NG pipeline's walks (Paint, the Edit state's bucket) cross no seam` : `Barriers: ${w}`;
    if (B.on && w !== null) leave();
  }
  async function enter() {
    if (B.on || why() !== null) return;
    const edit = editOf();
    if (edit?.on && !(await edit.leave())) return;
    meetLeave();
    if (brep.on) brep.leave();
    B.on = true;
    $('barriers').setAttribute('aria-pressed', 'true');
    group.visible = true;
    canvas.style.cursor = 'crosshair';
    if (B.file !== S.file || !B.M) {
      drop3(B.drawn.creases); drop3(B.drawn.lines);
      if (!(await read())) { if (B.on) leave(); return; }
      if (!B.on) return;
      solve();
    }
    drawCreases();
    draw();
    if (!B.said) say(B.model.lines.length ? 'The lines kept from before.' : HELP.none, false);
    render();
  }
  function leave() {
    if (!B.on) return;
    if (B.hint.busy) forget();
    B.on = false;
    B.arm = false;
    closeMenu();
    B.hover = null; drawHover();
    group.visible = false;
    canvas.style.cursor = '';
    $('barriers').setAttribute('aria-pressed', 'false');
    panel.hidden = true;
  }
  // a new file: the lines, the mesh read and the history go
  function drop() {
    leave();
    forget();
    drawnHints = '';
    drop3(B.drawn.creases); drop3(B.drawn.lines); drop3(B.drawn.hints);
    B.pick?.geometry.dispose();
    Object.assign(B, { M: null, file: null, pick: null, model: { lines: [], next: 1 }, res: [], chosen: null, fit: false, tol: null, since: null, undo: [], redo: [], said: '', error: false });
  }
  // vertex v as a facet and its corner, and back
  const cornerOf = (v) => { const M = B.M, f = M.ef[2 * M.vedge[M.vstart[v]]]; return [f, [0, 1, 2].find((k) => M.corner[3 * f + k] === v)]; };
  // (format 2: those fitted through vertices among them, each { id, points: [[facet, corner]], closed, tol, edges })
  // the seams as store.js keeps them (format 1, read by every later version: a base edge is a facet and its side, by the
  // painting's facet numbers, never an edge's number here, which is this version's own; `edges`: how many edges the line
  // ran over then); null while this file's mesh was never read here
  function save() {
    if (!B.M || B.file !== S.file) return null;
    const kept = B.model.lines.filter((l) => !T.isCurve(l) || l.points.length > 1);
    return { format: kept.some(T.isCurve) ? 2 : 1, facets: B.M.n, hash: cornersHash(B.pick.geometry.getAttribute('position').array), next: B.model.next,
      lines: kept.map((l) => ({ id: l.id, ...(T.isCurve(l) ? { points: l.points.map(cornerOf), closed: !!l.closed, tol: l.tol } : { bases: l.bases.map((p) => [B.M.ef[2 * p.e], B.M.es[2 * p.e], p.stop ? 1 : 0]) }), edges: B.res.find((x) => x.id === l.id)?.edges.length ?? 0 })) };
  }
  // seams so kept drawn again, tracked anew from their base edges: { n (how many), lost (those with a base edge this mesh
  // has not), moved (those over another number of edges than then) } or { error }, nothing drawn
  async function load(kept) {
    if (!kept.lines.length) return { n: 0, lost: 0, moved: 0 };
    if (!(await read())) return { error: 'the mesh could not be read' };
    if (kept.facets !== B.M.n || kept.hash !== cornersHash(B.pick.geometry.getAttribute('position').array)) return { error: 'they are of other facets than this version reads in the file' };
    const lines = kept.lines.map((l) => (l.points ? { id: l.id, bases: [], points: l.points.map(([f, k]) => B.M.corner[3 * f + k] ?? -1), closed: !!l.closed, tol: l.tol } : { id: l.id, bases: l.bases.map(([f, k, stop]) => ({ e: B.M.fedge[3 * f + k] ?? -1, stop: !!stop })) }));
    const there = lines.filter((l) => (l.points ? l.points.length > 1 && l.points.every((v) => v >= 0) : l.bases.length && l.bases.every((p) => p.e >= 0)));
    B.model = { lines: there, next: Math.max(kept.next, ...there.map((l) => l.id + 1)) };
    solve();
    const moved = B.res.filter((x) => x.edges.length !== kept.lines.find((l) => l.id === x.id).edges).length;
    return { n: there.length, lost: lines.length - there.length, moved };
  }
  // Escape: the menu closed, else Add seam let go (its seam kept), else no seam active (true); with none, the page's
  // own (false)
  function escape() {
    if (!B.on) return false;
    if (B.menu) { closeMenu(); return true; }
    if (B.arm) { arm(false); return true; }
    if (B.chosen === null) return false;
    done();
    return true;
  }
  // the barriers as mesh edges, each its facets (the painting's order) and which side of each it is (side k from corner
  // k to corner k + 1): { creases: [...], seams: [{ line, edge, facets, sides }] } (the painter takes the seams as `pairs` gives them)
  function edges() {
    if (!B.M) return { creases: [], seams: [] };
    const creases = [];
    for (let e = 0; e < B.M.E; e++) if (B.M.crease[e]) creases.push(seam.edgeFacets(B.M, e));
    const seams = [];
    for (const r of B.res) for (const e of new Set(r.edges)) if (e >= 0) seams.push({ line: r.id, ...seam.edgeFacets(B.M, e) });
    return { creases, seams };
  }
  B.edges = edges;
  // the seams' edges as the painter takes them (web/wasm/src/lib.rs, seams): each edge once, as the two facets it lies
  // between (the painting's facet numbers), pair after pair. An edge of one facet (the mesh's border) parts nothing
  // and is left out; one of more than two gives each two of them
  function pairs() {
    if (!B.M || B.file !== S.file) return new Uint32Array(0);
    const out = [], seen = new Set();
    for (const r of B.res) for (const e of r.edges) {
      if (e < 0 || seen.has(e)) continue;
      seen.add(e);
      const f = seam.edgeFacets(B.M, e).facets;
      for (let i = 0; i < f.length; i++) for (let j = i + 1; j < f.length; j++) out.push(f[i], f[j]);
    }
    return Uint32Array.from(out);
  }
  B.pairs = pairs;
  // the seams of the file open as the Edit state shows them: how many, their edges as segments (each edge once, six
  // numbers), and the look they have here with none active
  function shown() {
    if (!B.M || B.file !== S.file) return { count: 0, pos: new Float32Array(0), look: LOOK.seam };
    const es = new Set();
    for (const r of B.res) if (!r.curve) for (const e of r.edges) if (e >= 0) es.add(e);
    const pos = [segs([...es]), ...B.res.filter((r) => r.curve).map(T.runs)], all = new Float32Array(pos.reduce((n, p) => n + p.length, 0));
    let at = 0;
    for (const p of pos) { all.set(p, at); at += p.length; }
    return { count: B.model.lines.length, pos: all, look: LOOK.seam };
  }
  // for the page's walk-throughs: a vertex, an edge's middle or a point on the screen and the facet seen there; the
  // model and the lines as a hash; what a click would do
  B.screenOf = (v) => { const s = screen(v); if (!s) return null; const h = hitAt(s[0], s[1]); return [s[0], s[1], h?.facet ?? -1]; };
  B.screenOfEdge = (e) => B.project([0, 1, 2].map((k) => (B.M.vx[3 * B.M.ea[e] + k] + B.M.vx[3 * B.M.eb[e] + k]) / 2));
  B.project = (p) => { const q = new THREE.Vector3(...p).project(camera), r = canvas.getBoundingClientRect(); const x = (q.x + 1) / 2 * r.width + r.left, y = (1 - q.y) / 2 * r.height + r.top; return [x, y, q.z <= 1 ? hitAt(x, y)?.facet ?? -1 : -1]; };
  B.hash = () => { const s = JSON.stringify({ m: B.model, l: B.res.map((r) => [r.curve ? r.edges : r.verts, r.ends.map((e) => e.reason)]) }); let h = 7; for (let i = 0; i < s.length; i++) h = (Math.imul(h, 31) + s.charCodeAt(i)) | 0; return `${h >>> 0}:${s.length}`; };
  B.intent = T.intent;
  B.menuTarget = T.menuTarget;
  // the other states entered from here: this one left first
  for (const id of ['brep', 'edit']) $(id).addEventListener('click', () => { if (B.on) leave(); }, true);
  $('barriers').addEventListener('click', () => (B.on ? leave() : enter()));
  return { button, enter, leave, drop, escape, edges, pairs, shown, save, load, count: () => (B.file === S.file ? B.model.lines.length : 0), get on() { return B.on; } };
}
