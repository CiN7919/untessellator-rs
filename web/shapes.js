// Generate (the experimental bar): a mesh made from numbers, by the shapes the tests are made of (untessellator-shapes),
// previewed as they change and opened as a file is. The shapes, their parameters and their ranges are the module's catalogue: a shape added there is
// in the dialog with nothing changed here. No imports (three.js is given), and only generateState and its preview touch the page, so Node tests the rest.

const KEPT = 'untessellator-shapes';

// the values to begin with: the catalogue's defaults, or those kept (`kept`: { shape, values: { shape: { id: number } },
// changes: { id: number } }) where they are still in the catalogue and in range
export function begun(catalogue, kept) {
  const fits = (p, v) => typeof v === 'number' && v >= p.min && v <= p.max && (!p.whole || Number.isInteger(v));
  const of = (params, had) => Object.fromEntries(params.map((p) => [p.id, fits(p, had?.[p.id]) ? had[p.id] : p.default]));
  const shapes = catalogue.shapes;
  return {
    shape: shapes.some((s) => s.id === kept?.shape) ? kept.shape : shapes[0].id,
    values: Object.fromEntries(shapes.map((s) => [s.id, of(s.params, kept?.values?.[s.id])])),
    changes: of(catalogue.changes, kept?.changes),
  };
}

// what is asked of the module: the shape's place in the catalogue and its numbers, the changes' after its own
export function asked(catalogue, state) {
  const index = catalogue.shapes.findIndex((s) => s.id === state.shape), shape = catalogue.shapes[index];
  const own = state.values[shape.id];
  return { index, values: [...shape.params.map((p) => own[p.id]), ...catalogue.changes.map((p) => state.changes[p.id])] };
}

// the file's name: the shape, and each number that is not its default
export function nameOf(catalogue, state) {
  const shape = catalogue.shapes.find((s) => s.id === state.shape);
  const told = (params, values) => params.filter((p) => values[p.id] !== p.default).map((p) => `-${p.id}${values[p.id]}`);
  return `${[shape.id, ...told(shape.params, state.values[shape.id]), ...told(catalogue.changes, state.changes)].join('')}.stl`;
}

// the shape and every number of it, the defaults too, as JSON on one line: { shape, params: { id: number }, changes: { .. } }
export function told(catalogue, state) {
  const shape = catalogue.shapes.find((s) => s.id === state.shape);
  const of = (params, values) => Object.fromEntries(params.map((p) => [p.id, values[p.id]]));
  return JSON.stringify({ shape: shape.id, params: of(shape.params, state.values[shape.id]), changes: of(catalogue.changes, state.changes) });
}

// the shapes under their groups' names, both in the catalogue's order
export function grouped(shapes) {
  const groups = [];
  for (const s of shapes) {
    const at = groups.find((g) => g.name === s.group);
    if (at) at.shapes.push(s); else groups.push({ name: s.group, shapes: [s] });
  }
  return groups;
}

// `work(job)` for the last job given only: one at a time, those that came meanwhile but the newest passed over. The
// promise returned is done when nothing is left to do
export function latest(work) {
  let running = null, next = null;
  const go = async () => {
    try { while (next) { const job = next.job; next = null; await work(job); } } finally { running = null; }
  };
  return (job) => {
    next = { job };
    running ??= go();
    return running;
  };
}

// the shape as it will be opened, drawn in `el`: turned, moved and zoomed as the page's own view, its triangles' edges
// over it. A changed shape keeps the view, unless it is another (`fresh`) or no longer fits it
const EDGES_MOST = 100000;
function previewIn(el, { THREE, OrbitControls, STLLoader, color }) {
  const renderer = new THREE.WebGLRenderer({ antialias: true, alpha: true });
  renderer.setPixelRatio(window.devicePixelRatio);
  el.append(renderer.domElement);
  const scene = new THREE.Scene(), camera = new THREE.PerspectiveCamera(40, 1, 0.01, 1e7), sun = new THREE.DirectionalLight(0xffffff, 1.6);
  camera.up.set(0, 0, 1);
  camera.position.set(1, -1.6, 1);
  sun.position.set(-0.4, 0.6, 1);
  camera.add(sun, sun.target);
  sun.target.position.set(0, 0, -1);
  scene.add(camera, new THREE.HemisphereLight(0xffffff, 0xc8c8d4, 1.6));
  const controls = new OrbitControls(camera, renderer.domElement);
  const draw = () => renderer.render(scene, camera);
  controls.addEventListener('change', draw);
  let part = null, framed = null;
  const drop = () => { part?.traverse((o) => { o.geometry?.dispose(); o.material?.dispose(); }); part?.removeFromParent(); part = null; };
  new ResizeObserver(() => {
    const { clientWidth: w, clientHeight: h } = el;
    if (!w || !h) return;
    renderer.setSize(w, h);
    camera.aspect = w / h;
    camera.updateProjectionMatrix();
    draw();
  }).observe(el);
  return (stl, fresh) => {
    drop();
    const geo = new STLLoader().parse(stl);
    part = new THREE.Group();
    part.add(new THREE.Mesh(geo, new THREE.MeshStandardMaterial({ color, flatShading: true, side: THREE.DoubleSide, roughness: 0.7, polygonOffset: true, polygonOffsetFactor: 1, polygonOffsetUnits: 1 })));
    if (geo.getAttribute('position').count / 3 <= EDGES_MOST) {
      part.add(new THREE.LineSegments(new THREE.WireframeGeometry(geo), new THREE.LineBasicMaterial({ color: 0x000000, transparent: true, opacity: 0.35 })));
    }
    scene.add(part);
    geo.computeBoundingSphere();
    const { center, radius } = geo.boundingSphere;
    if (fresh || !framed || radius > 1.4 * framed.radius || radius < 0.4 * framed.radius || center.distanceTo(framed.center) > 0.7 * framed.radius) {
      framed = { center: center.clone(), radius };
      const from = camera.position.clone().sub(controls.target).normalize();
      controls.target.copy(center);
      const half = Math.min(camera.fov / 2, Math.atan(Math.tan(camera.fov * Math.PI / 360) * camera.aspect) * 180 / Math.PI) * Math.PI / 180;
      camera.position.copy(center).addScaledVector(from, 1.05 * radius / Math.sin(half));
      camera.near = radius / 1000;
      camera.far = radius * 1000;
      camera.updateProjectionMatrix();
      controls.update();
    }
    draw();
  };
}

// the button and its dialog: the shapes, the parameters of the one chosen, and a preview made anew at each change, by the
// module, so that it is the file Open opens. `run(kind, args)`: the module's answer, one asked at a time; `stop()`: no
// more is asked for now; `opening(file)`: the file opened as one chosen is; `view`: what the preview is drawn with
export function generateState({ $, run, stop, opening, status, escHtml, view }) {
  const box = $('shapesBox'), form = $('shapesForm');
  let catalogue = null, state = null, preview = null, drawn = null;
  // the file made last: { key (what it was asked by), stl }
  let made = null;
  const shape = () => catalogue.shapes.find((s) => s.id === state.shape);
  const key = () => JSON.stringify(asked(catalogue, state));
  const row = (p, value, group) => {
    const id = `shapes-${group}-${p.id}`, isSwitch = p.whole && p.min === 0 && p.max === 1;
    const input = isSwitch ? `<input id="${id}" type="checkbox" data-group="${group}" data-param="${p.id}"${value ? ' checked' : ''}>`
      : `<input id="${id}" type="number" data-group="${group}" data-param="${p.id}" required min="${p.min}" max="${p.max}" step="${p.whole ? 1 : 'any'}" value="${value}">`;
    return `<label for="${id}">${escHtml(p.name)}</label>${input}<span>${escHtml(p.unit)}</span>`;
  };
  function show() {
    const s = shape();
    for (const r of $('shapesKinds').querySelectorAll('input')) r.checked = r.value === s.id;
    $('shapesName').textContent = s.name;
    $('shapesWhat').textContent = s.what;
    $('shapesOwn').innerHTML = s.params.map((p) => row(p, state.values[s.id][p.id], 'own')).join('');
    $('shapesChanges').innerHTML = catalogue.changes.map((p) => row(p, state.changes[p.id], 'changes')).join('');
  }
  const keep = () => { try { localStorage.setItem(KEPT, JSON.stringify(state)); } catch { /* not remembered */ } };
  // why there is no shape for the numbers as they are: the last one drawn stays, dimmed
  const refuse = (why) => {
    $('shapesWhy').textContent = why;
    $('shapesView').classList.toggle('stale', !!why);
    $('shapesOpen').disabled = $('shapesCopy').disabled = !!why;
    if (why) $('shapesCount').textContent = '';
  };
  // the first field the browser finds wrong, said; none: null
  const wrong = () => {
    const bad = [...form.querySelectorAll('input[data-param]')].find((i) => !i.validity.valid);
    return bad ? `${form.querySelector(`label[for="${bad.id}"]`).textContent}: ${bad.step === '1' ? 'a whole number' : 'a number'} from ${bad.min} to ${bad.max}.` : null;
  };
  const make = latest(async () => {
    const bad = wrong();
    if (bad) { refuse(bad); return; }
    const asks = asked(catalogue, state), by = JSON.stringify(asks), kind = state.shape;
    if (made?.key !== by) {
      let out;
      try { out = await run('generate', asks); } catch (err) { out = { error: err.message ?? String(err) }; }
      // the numbers changed meanwhile: what they make now is asked next
      if (by !== key() || !box.open) return;
      if (out.error) { made = null; refuse(`Not made: ${out.error}.`); return; }
      made = { key: by, stl: out.stl, facets: out.info.facets };
    }
    refuse('');
    $('shapesCount').textContent = `${made.facets} triangles`;
    if (preview) preview(made.stl, drawn !== kind);
    drawn = kind;
  });
  $('labGenerate').addEventListener('click', async () => {
    if (!catalogue) {
      $('labGenerate').disabled = true;
      let out;
      try { out = await run('shapes', {}); } catch (err) { out = { error: err.message ?? String(err) }; }
      $('labGenerate').disabled = false;
      if (out.error) { status(`The shapes could not be read: ${out.error}`, 'error'); return; }
      let kept = null;
      try { kept = JSON.parse(localStorage.getItem(KEPT)); } catch { /* none kept */ }
      catalogue = out.catalogue;
      state = begun(catalogue, kept);
      $('shapesKinds').innerHTML = grouped(catalogue.shapes).map((g, i) => `<div role="group" aria-labelledby="shapesGroup${i}"><h4 id="shapesGroup${i}">${escHtml(g.name)}</h4>${g.shapes.map((s) => `<label title="${escHtml(s.what)}"><input type="radio" name="shapesKind" value="${s.id}"><span>${escHtml(s.name)}</span></label>`).join('')}</div>`).join('');
    }
    show();
    if (!box.open) box.showModal();
    $('shapesKinds').querySelector('input:checked')?.focus();
    // no WebGL: the shapes are made and opened without a preview
    if (!preview) try { preview = previewIn($('shapesView'), view); } catch (err) { $('shapesView').textContent = `No preview: ${err.message ?? err}`; }
    make();
  });
  form.addEventListener('input', (e) => {
    const { group, param } = e.target.dataset;
    if (e.target.name === 'shapesKind') { state.shape = e.target.value; show(); } else if (param) {
      const v = e.target.type === 'checkbox' ? Number(e.target.checked) : e.target.valueAsNumber;
      (group === 'own' ? state.values[state.shape] : state.changes)[param] = v;
    }
    make();
  });
  $('shapesReset').addEventListener('click', () => {
    const fresh = begun(catalogue, null);
    state.values[state.shape] = fresh.values[state.shape];
    state.changes = fresh.changes;
    show();
    make();
  });
  // Copy: said on the button itself for a moment, as the status strip is behind the dialog
  let copied = null;
  $('shapesCopy').addEventListener('click', async () => {
    const text = told(catalogue, state);
    let ok = true;
    try { await navigator.clipboard.writeText(text); } catch {
      // no clipboard API (a page not served securely): the old way, through a text area selected; within the dialog, as
      // nothing outside it can be
      const area = document.createElement('textarea');
      area.value = text;
      area.style.cssText = 'position:fixed;opacity:0';
      form.append(area);
      area.select();
      ok = document.execCommand('copy');
      area.remove();
      $('shapesCopy').focus();
    }
    $('shapesCopy').textContent = ok ? 'Copied' : 'Not copied';
    clearTimeout(copied);
    copied = setTimeout(() => { $('shapesCopy').textContent = 'Copy parameters'; }, 1500);
  });
  $('shapesCancel').addEventListener('click', () => box.close());
  // closed, however it was: the numbers remembered
  box.addEventListener('close', () => { keep(); stop(); });
  // Open, or Enter in a field: only with every field valid, as the browser checks a form
  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    await make();
    if (!box.open || made?.key !== key()) return;
    const file = new File([made.stl], nameOf(catalogue, state));
    box.close();
    await opening(file);
  });
}
