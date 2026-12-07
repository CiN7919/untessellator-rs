//! The scaffold painter's viewer (untessellator-core's scaffold.rs): the viewer of report.rs with the quick coarse
//! paint as a view of its own ("Coarse"), and the helper geometry drawn over the part, coloured by certainty (red
//! uncertain, green certain; faint below the clean pass's threshold), with a list of the helpers and the evidence each
//! gathered.

use super::report::{Num3, ViewerExtra, by_group_json, esc, fill, join_into, joined, kind_json, num, surface_json, v3, viewer_html_extra};
use std::fmt::Write as _;
use untessellator_core::geom::*;
use untessellator_core::mesh::Mesh;
use untessellator_core::paint::Painted;
use untessellator_core::scaffold::{Built, Figure, Helper, Scaffold, Shape};
use untessellator_core::surface::Surface;
use untessellator_core::vote::Vote;

/// Points round a circle.
const CIRCLE_STEPS: usize = 48;
/// The most a drawn arc's or circle's chords may sag off it, x the part's diagonal: a large radius gets more steps.
const DRAWN_SAG: f64 = 1e-4;
/// The most steps one arc or circle is drawn with.
const MAX_STEPS: usize = 4096;

/// How many steps draw `sweep` radians of a circle of `radius`: CIRCLE_STEPS a turn at least, and enough that no chord
/// sags more than DRAWN_SAG of `diagonal` off it.
fn steps_for(sweep: f64, radius: f64, diagonal: f64) -> usize {
    let sag = DRAWN_SAG * diagonal;
    let per_turn = if radius > sag { std::f64::consts::TAU / (2.0 * (1.0 - sag / radius).acos()) } else { 0.0 };
    let per_turn = per_turn.max(CIRCLE_STEPS as f64);
    ((sweep.abs() / std::f64::consts::TAU * per_turn).ceil() as usize).clamp(2, MAX_STEPS)
}

/// Two unit directions square to `n` and to each other: perp's, and `n` cross it.
fn frame(n: V3) -> (V3, V3) {
    let u = perp(n);
    (u, normalize(cross(n, u)))
}

/// A circle as points.
fn circle(center: V3, normal: V3, radius: f64) -> Vec<V3> {
    let (u, w) = frame(normal);
    (0..CIRCLE_STEPS)
        .map(|i| {
            let a = i as f64 / CIRCLE_STEPS as f64 * std::f64::consts::TAU;
            add(center, add(scale(u, radius * a.cos()), scale(w, radius * a.sin())))
        })
        .collect()
}

/// The range of `f` over the corners of `tris`.
fn extent(mesh: &Mesh, tris: &[usize], f: impl Fn(V3) -> f64) -> (f64, f64) {
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for &t in tris {
        for k in 0..3 {
            let x = f(mesh.corner(t, k));
            lo = lo.min(x);
            hi = hi.max(x);
        }
    }
    (lo, hi)
}

/// The rectangle on a plane round the corners of `tris` (along [`frame`]'s directions), when there are any.
fn plane_rect(mesh: &Mesh, tris: &[usize], origin: V3, normal: V3) -> Option<[V3; 4]> {
    let (u, w) = frame(normal);
    let (u0, u1) = extent(mesh, tris, |q| dot(sub(q, origin), u));
    let (w0, w1) = extent(mesh, tris, |q| dot(sub(q, origin), w));
    if !(u0.is_finite() && w0.is_finite()) {
        return None;
    }
    let at = |a: f64, b: f64| add(origin, add(scale(u, a), scale(w, b)));
    Some([at(u0, w0), at(u1, w0), at(u1, w1), at(u0, w1)])
}

/// The range of the corners of `tris` along `axis` from `origin`, when there are any.
fn axial(mesh: &Mesh, tris: &[usize], origin: V3, axis: V3) -> Option<(f64, f64)> {
    let (a, b) = extent(mesh, tris, |q| dot(sub(q, origin), axis));
    a.is_finite().then_some((a, b))
}

/// A helper drawn as lines (each with whether it closes) and a disk (centre, normal, radius), over its facets.
fn drawing(mesh: &Mesh, h: &Helper) -> (Vec<(Vec<V3>, bool)>, Option<(V3, V3, f64)>) {
    let mut lines = Vec::new();
    let mut disk = None;
    match &h.shape {
        Shape::Surface(s) => match *s {
            Surface::Plane { origin, normal } => {
                if let Some(rect) = plane_rect(mesh, &h.support, origin, normal) {
                    lines.push((rect.to_vec(), true));
                }
            }
            Surface::Cylinder { axis, point, radius } => {
                if let Some((a, b)) = axial(mesh, &h.support, point, axis) {
                    let ends = [add(point, scale(axis, a)), add(point, scale(axis, b))];
                    for c in ends {
                        lines.push((circle(c, axis, radius), true));
                    }
                    let (u, w) = frame(axis);
                    for d in [u, w, neg(u), neg(w)] {
                        lines.push((ends.map(|c| add(c, scale(d, radius))).to_vec(), false));
                    }
                }
            }
            Surface::Cone { axis, apex, half_angle } => {
                if let Some((a, b)) = axial(mesh, &h.support, apex, axis) {
                    let ends = [a, b].map(|x| (add(apex, scale(axis, x)), (x * half_angle.tan()).abs()));
                    for (c, r) in ends {
                        lines.push((circle(c, axis, r), true));
                    }
                    let (u, w) = frame(axis);
                    for d in [u, w, neg(u), neg(w)] {
                        lines.push((ends.map(|(c, r)| add(c, scale(d, r))).to_vec(), false));
                    }
                }
            }
            Surface::Sphere { center, radius } => {
                for n in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]] {
                    lines.push((circle(center, n, radius), true));
                }
            }
            Surface::Torus { axis, center, major, minor } => {
                lines.push((circle(center, axis, major), true));
                let (u, w) = frame(axis);
                for d in [u, w, neg(u), neg(w)] {
                    lines.push((circle(add(center, scale(d, major)), normalize(cross(axis, d)), minor), true));
                }
            }
        },
        Shape::Axis { point, direction, from, to } => {
            let pad = 0.1 * (to - from).abs().max(1e-3 * mesh.diagonal);
            lines.push((vec![add(*point, scale(*direction, from - pad)), add(*point, scale(*direction, to + pad))], false));
        }
        Shape::Circle { center, normal, radius } => lines.push((circle(*center, *normal, *radius), true)),
        Shape::Joint { center, normal, radius } => {
            lines.push((circle(*center, *normal, *radius), true));
            disk = Some((*center, *normal, *radius));
        }
        Shape::Spine { points, closed, .. } => lines.push((points.clone(), *closed)),
    }
    (lines, disk)
}

/// The scaffold as the viewer reads it: the coarse paint (each final group's facets' coarse groups, in the GLB's
/// order) and the helpers with what to draw.
pub fn scaffold_json(mesh: &Mesh, painted: &Painted, scaffold: &Scaffold) -> String {
    let coarse = &scaffold.coarse;
    let owner = |t: usize| coarse.owner.get(t).copied().unwrap_or(-1);
    let by_group = by_group_json(mesh, painted, |out, tris| {
        out.push('[');
        join_into(out, tris.iter().map(|&t| owner(t)), ",");
        out.push(']');
    });
    let fitted = joined(coarse.groups.iter().map(|g| kind_json(g.fit.map(|f| f.kind()))), ",");
    let mut helpers = Vec::with_capacity(scaffold.helpers.len());
    for h in &scaffold.helpers {
        let (lines, disk) = drawing(mesh, h);
        let mut s = String::new();
        let _ = write!(
            s,
            "{{\"id\":{},\"kind\":\"{}\",\"type\":{},\"certainty\":{},\"evidence\":{},\"area\":{},\"support\":{},",
            h.id,
            h.shape.name(),
            kind_json(h.surface().map(|s| s.kind())),
            num(h.certainty),
            num(h.evidence),
            num(h.area),
            h.support.len()
        );
        let ids = |v: &[usize]| joined(v, ",");
        let _ = write!(s, "\"groups\":[{}],\"links\":[{}],\"painted\":[{}],", ids(&h.groups), ids(&h.links), ids(&h.painted));
        let _ = write!(s, "\"log\":[{}],", joined(h.log.iter().map(|(why, e)| format!("[\"{}\",{}]", esc(why), num(*e))), ","));
        let geometry = match &h.shape {
            Shape::Surface(surface) => surface_json(surface),
            Shape::Axis { point, direction, .. } => format!("{{\"point\":{},\"axis\":{}}}", v3(*point), v3(*direction)),
            Shape::Circle { center, normal, radius } | Shape::Joint { center, normal, radius } => {
                format!("{{\"center\":{},\"normal\":{},\"radius\":{}}}", v3(*center), v3(*normal), num(*radius))
            }
            Shape::Spine { points, closed, radius } => format!("{{\"points\":{},\"closed\":{closed},\"radius\":{}}}", points.len(), num(*radius)),
        };
        let _ = write!(s, "\"geometry\":{geometry},");
        let line_json = joined(
            lines.iter().map(|(pts, closed)| format!("{{\"closed\":{closed},\"points\":[{}]}}", joined(pts.iter().map(|&p| Num3(p)), ","))),
            ",",
        );
        let _ = write!(s, "\"lines\":[{line_json}],");
        let _ = write!(s, "\"disk\":{}}}", disk.map_or("null".into(), |(c, n, r)| format!("[{},{},{}]", v3(c), v3(n), num(r))));
        helpers.push(s);
    }
    format!(
        "{{\"threshold\":{},\"coarse\":{{\"groups\":{},\"fitted\":[{}],\"byGroup\":{{{}}}}},\"helpers\":[{}],\"construction\":[{}]}}",
        num(scaffold.threshold),
        coarse.groups.len(),
        fitted,
        by_group,
        helpers.join(","),
        construction_json(mesh, painted, &scaffold.construction)
    )
}

/// A number to the viewer's precision (an f32's shortest form): construction geometry is drawn, not measured.
fn short(x: f64) -> String {
    let f = x as f32;
    if f.is_finite() { f.to_string() } else { "0".into() }
}

fn short3(p: V3) -> String {
    format!("[{},{},{}]", short(p[0]), short(p[1]), short(p[2]))
}

/// Each piece of construction geometry (scaffold::Built) as the viewer draws it (figure_draw). With its stage, what it
/// was for, its outcome, how many facets, and the painted group holding most of them (to select).
fn construction_json(mesh: &Mesh, painted: &Painted, built: &[Built]) -> String {
    built.iter().filter_map(|b| figure_draw(mesh, &b.tris, &b.figure).map(|draw| piece(b, painted, &draw))).collect::<Vec<_>>().join(",")
}

/// How the viewer draws `figure`, over the extent of facets `tris`: a path through a curve's points, a plane as the
/// rectangle round them, a cylinder or cone between its ends, a sphere or torus whole, and an arrow. None: a surface
/// with nothing to draw over.
fn figure_draw(mesh: &Mesh, tris: &[usize], figure: &Figure) -> Option<String> {
    let path = |pts: &[V3], closed: bool| format!("{{\"line\":[{}],\"closed\":{closed}}}", joined(pts.iter().map(|&p| short3(p)), ","));
    // points round `center` from `from`, `sweep` radians round `normal`
    let swept = |center: V3, normal: V3, radius: f64, from: V3, sweep: f64, steps: usize| -> Vec<V3> {
        let d = sub(from, center);
        let u = if norm(d) > 0.0 { normalize(d) } else { perp(normal) };
        let w = normalize(cross(normal, u));
        (0..=steps)
            .map(|i| sweep * i as f64 / steps as f64)
            .map(|a| add(center, add(scale(u, radius * a.cos()), scale(w, radius * a.sin()))))
            .collect()
    };
    let surface = match figure {
        Figure::Surface(s) => *s,
        Figure::Polyline { points, closed } => return Some(path(points, *closed)),
        Figure::Line { from, to } => return Some(path(&[*from, *to], false)),
        Figure::Arrow { from, to } => return Some(format!("{{\"arrow\":[{},{}]}}", short3(*from), short3(*to))),
        Figure::Axis { point, direction, from, to } => return Some(path(&[*from, *to].map(|h| add(*point, scale(*direction, h))), false)),
        Figure::Arc { center, normal, radius, from, sweep } => {
            let steps = steps_for(*sweep, *radius, mesh.diagonal);
            return Some(path(&swept(*center, *normal, *radius, *from, *sweep, steps), false));
        }
        Figure::Circle { center, normal, radius } => {
            let steps = steps_for(std::f64::consts::TAU, *radius, mesh.diagonal);
            let mut pts = swept(*center, *normal, *radius, add(*center, scale(perp(*normal), *radius)), std::f64::consts::TAU, steps);
            pts.pop();
            return Some(path(&pts, true));
        }
    };
    Some(match surface {
        Surface::Plane { origin, normal } => {
            let [p, q, r, s] = plane_rect(mesh, tris, origin, normal)?.map(short3);
            format!("{{\"rect\":[{p},{q},{r},{s}]}}")
        }
        Surface::Cylinder { axis, point, radius } => {
            let (a, c) = axial(mesh, tris, point, axis)?;
            let ends = [a, c].map(|x| short3(add(point, scale(axis, x))));
            format!("{{\"axis\":{},\"ends\":[{},{}],\"radii\":[{r},{r}]}}", short3(axis), ends[0], ends[1], r = short(radius))
        }
        Surface::Cone { axis, apex, half_angle } => {
            let (a, c) = axial(mesh, tris, apex, axis)?;
            let [e0, e1] = [a, c].map(|x| short3(add(apex, scale(axis, x))));
            let [r0, r1] = [a, c].map(|x| short((x * half_angle.tan()).abs()));
            format!("{{\"axis\":{},\"ends\":[{e0},{e1}],\"radii\":[{r0},{r1}]}}", short3(axis))
        }
        Surface::Sphere { center, radius } => format!("{{\"center\":{},\"radius\":{}}}", short3(center), short(radius)),
        Surface::Torus { axis, center, major, minor } => {
            format!("{{\"center\":{},\"axis\":{},\"major\":{},\"minor\":{}}}", short3(center), short3(axis), short(major), short(minor))
        }
    })
}

/// A piece of construction geometry's row: its stage, type, outcome, what it was for, its facets' count, the painted
/// group holding most of them (to select), and `draw`.
fn piece(b: &Built, painted: &Painted, draw: &str) -> String {
    let mut count: std::collections::BTreeMap<i64, usize> = Default::default();
    for &t in &b.tris {
        *count.entry(painted.owner.get(t).copied().unwrap_or(-1)).or_default() += 1;
    }
    let group = count.iter().filter(|(g, _)| **g >= 0).max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0))).map_or(-1, |(g, _)| *g);
    format!(
        "{{\"step\":\"{}\",\"type\":\"{}\",\"outcome\":\"{}\",\"what\":\"{}\",\"facets\":{},\"group\":{},\"draw\":{}}}",
        b.step.name(),
        b.figure.name(),
        b.outcome.name(),
        esc(&b.what),
        b.tris.len(),
        group,
        draw
    )
}

/// The votes (untessellator-core's vote.rs) as a scaffold, to show in this viewer: each vote a surface helper, its
/// evidence and `notes` (one list per vote, say which true face it recalls) its log, the groups of `painted` (the
/// votes' painting, vote::painted) it painted; no coarse paint.
pub fn votes_scaffold(mesh: &Mesh, painted: &Painted, votes: &[Vote], notes: &[Vec<String>]) -> Scaffold {
    let helpers = votes
        .iter()
        .enumerate()
        .map(|(id, v)| {
            let mut log = vec![
                (format!("{} facets: corners beyond its degrees of freedom", v.support.len()), v.evidence),
                (format!("holds them within {:.3e} (its own tolerance)", v.tol), 0.0),
            ];
            log.extend(notes.get(id).into_iter().flatten().map(|n| (n.clone(), 0.0)));
            let groups: Vec<usize> = v
                .support
                .iter()
                .filter_map(|&t| usize::try_from(painted.owner.get(t).copied().unwrap_or(-1)).ok())
                .collect::<std::collections::BTreeSet<usize>>()
                .into_iter()
                .collect();
            Helper {
                id,
                shape: Shape::Surface(v.surface),
                evidence: v.evidence,
                certainty: v.certainty(),
                log,
                groups: Vec::new(),
                support: v.support.clone(),
                area: v.support.iter().map(|&t| mesh.areas[t]).sum(),
                links: Vec::new(),
                painted: groups,
            }
        })
        .collect();
    Scaffold { coarse: Default::default(), helpers, threshold: untessellator_core::scaffold::THRESHOLD, construction: Vec::new() }
}

/// The scaffold viewer: report.rs's viewer (with the CAD view when a reference is given) and the scaffold
/// (scaffold_json).
pub fn scaffold_html(title: &str, glb: &[u8], report: &str, reference: Option<&str>, scaffold: &str) -> String {
    let panel = fill(PANEL, &[("__SCAFFOLD__", &scaffold.replace("</", "<\\/"))]);
    let extra = ViewerExtra {
        buttons: r#"<button data-by="coarse" aria-pressed="false">Coarse</button>"#,
        panel: &panel,
        vertex_views: " || colorBy === 'coarse'",
        attr: "colorBy === 'coarse' ? o.userData.coarse : ",
        legend: LEGEND,
        script: SCRIPT,
    };
    viewer_html_extra(title, glb, report, reference, &extra)
}

const PANEL: &str = r##"      <script type="application/json" id="scaffold">__SCAFFOLD__</script>
      <style>#scList, #cgList { max-height: 30vh; overflow: auto; } #cgList summary { margin-top: 3px; }</style>
      <div class="guidebox" id="axBox">
        <label class="guide"><input type="checkbox" id="axShow"> Axes, from the outlines' circles and arcs <span class="num" id="axN"></span></label>
        <details class="runs"><summary>Axes</summary><div id="axList"></div></details>
        <div class="now" id="axNow"></div>
      </div>
      <div class="guidebox" id="scaffoldBox">
        <label class="guide"><input type="checkbox" id="scShow"> The votes <span class="num" id="scCount"></span></label>
        <div class="nav" id="scKinds"></div>
        <label class="guide">Certainty at least <input type="range" id="scMin" min="0" max="1" step="0.05" value="0"> <span class="num" id="scMinV">0</span></label>
        <details class="runs"><summary>Votes, most certain first</summary><div id="scList"></div></details>
        <div class="now" id="scNow"></div>
      </div>
      <div class="guidebox" id="cgBox">
        <label class="guide"><input type="checkbox" id="cgShow"> Every stage's fits <span class="num" id="cgN"></span></label>
        <div class="nav" id="cgSteps"></div>
        <div class="nav" id="cgOutcomes"></div>
        <details class="runs"><summary>Fits, stage by stage, in the order fitted</summary><div id="cgList"></div></details>
        <div class="now" id="cgNow"></div>
      </div>
"##;

const LEGEND: &str = r##"  if (colorBy === 'coarse') {
    const n = scaffold.coarse.groups, fitted = scaffold.coarse.fitted.filter((k) => k !== null).length;
    const kinds = {};
    for (const k of scaffold.coarse.fitted) if (k !== null) kinds[k] = (kinds[k] ?? 0) + 1;
    legend.innerHTML = `The quick coarse paint, before the clean pass: ${n} groups, each in its own colour; ${fitted} fitted (` +
      Object.entries(kinds).map(([k, c]) => `${c} ${c === 1 ? k : PLURAL[k] ?? k}`).join(', ') + `), grey: none.`;
    return;
  }
"##;

const SCRIPT: &str = r##"// ── the scaffold (scaffold.rs): the coarse paint as a view, the helpers drawn over the part ──
const scaffold = JSON.parse(document.getElementById('scaffold').textContent);
const coarseColor = (id) => new THREE.Color().setHSL((id * 0.618034 + 0.31) % 1, 0.62, 0.55, THREE.SRGBColorSpace);
root.traverse((o) => {
  if (!o.isMesh) return;
  const ids = scaffold.coarse.byGroup[o.userData.group ?? 'unpainted'];
  if (!ids) return;
  const col = new Float32Array(ids.length * 9);
  for (let t = 0; t < ids.length; t++) {
    const c = ids[t] < 0 || scaffold.coarse.fitted[ids[t]] === null ? NO_SURFACE : coarseColor(ids[t]);
    for (let k = 0; k < 3; k++) { col[t * 9 + k * 3] = c.r; col[t * 9 + k * 3 + 1] = c.g; col[t * 9 + k * 3 + 2] = c.b; }
  }
  o.userData.coarse = new THREE.BufferAttribute(col, 3);
});
// certainty from red (0) to green (1)
const certColor = (c) => new THREE.Color().setHSL(0.33 * Math.max(0, Math.min(1, c)), 0.85, 0.5, THREE.SRGBColorSpace);
const scRoot = new THREE.Group();
scRoot.visible = false;
scene.add(scRoot);
document.getElementById('construction').hidden = false;
const noPick = (o) => { o.raycast = () => {}; o.renderOrder = 10; return o; };
const scObjects = scaffold.helpers.map((h) => {
  const g = new THREE.Group();
  const own = certColor(h.certainty);
  const sure = h.certainty >= scaffold.threshold;
  const mat = new THREE.LineBasicMaterial({ color: own, depthTest: false, transparent: true, opacity: sure ? 0.95 : 0.4 });
  for (const l of h.lines) {
    const pts = l.points.map((p) => new THREE.Vector3(...p));
    g.add(noPick(new (l.closed ? THREE.LineLoop : THREE.Line)(new THREE.BufferGeometry().setFromPoints(pts), mat)));
  }
  let diskMat = null;
  if (h.disk) {
    const [c, n, r] = h.disk;
    diskMat = new THREE.MeshBasicMaterial({ color: own, transparent: true, opacity: 0.22, side: THREE.DoubleSide, depthWrite: false, depthTest: false });
    const m = noPick(new THREE.Mesh(new THREE.CircleGeometry(r, 48), diskMat));
    m.position.set(...c);
    m.lookAt(new THREE.Vector3(...c).add(new THREE.Vector3(...n)));
    g.add(m);
  }
  scRoot.add(g);
  return { h, g, mat, diskMat, own, sure };
});
const KINDS = ['surface', 'axis', 'circle', 'joint', 'spine'];
const KIND_NAME = { surface: 'surfaces', axis: 'axes', circle: 'rims', joint: 'joints', spine: 'spines' };
const shownKinds = new Set(['axis', 'circle', 'joint', 'spine']);
// only surfaces (the votes): those shown, and no coarse paint to view
if (!scaffold.helpers.some((h) => h.kind !== 'surface')) shownKinds.add('surface');
if (scaffold.coarse.groups === 0) document.querySelector('button[data-by="coarse"]')?.remove();
let scMin = 0, scPicked = null;
const scFmt = (x) => x === 0 ? '0' : Math.abs(x) < 1e-3 ? x.toExponential(1) : x.toPrecision(3);
const scName = (h) => `${h.type ?? h.kind} ${h.id}`;
function scVisible() {
  for (const o of scObjects) {
    o.g.visible = shownKinds.has(o.h.kind) && o.h.certainty >= scMin && (scPicked === null || scPicked === o.h.id || o.h.links.includes(scPicked) || scObjects[scPicked].h.links.includes(o.h.id));
    const pick = scPicked === o.h.id;
    o.mat.color.copy(pick ? pickColor : o.own);
    o.mat.opacity = pick ? 1 : o.sure ? 0.95 : 0.4;
  }
}
{
  const counts = {};
  for (const h of scaffold.helpers) counts[h.kind] = (counts[h.kind] ?? 0) + 1;
  const sure = scaffold.helpers.filter((h) => h.kind === 'surface' && h.certainty >= scaffold.threshold).length;
  document.getElementById('scCount').textContent = `· ${scaffold.helpers.length}, ${sure} at least ${scaffold.threshold} certain`;
  const kinds = document.getElementById('scKinds');
  kinds.innerHTML = KINDS.map((k) => `<label><input type="checkbox" data-kind="${k}"${shownKinds.has(k) ? ' checked' : ''}> ${KIND_NAME[k]} ${counts[k] ?? 0}</label>`).join(' ');
  for (const c of kinds.querySelectorAll('input')) c.addEventListener('change', () => { c.checked ? shownKinds.add(c.dataset.kind) : shownKinds.delete(c.dataset.kind); scVisible(); });
  const scShow = document.getElementById('scShow');
  scShow.addEventListener('change', () => { scRoot.visible = scShow.checked; });
  const min = document.getElementById('scMin');
  min.addEventListener('input', () => { scMin = Number(min.value); document.getElementById('scMinV').textContent = min.value; scVisible(); });
  const rows = document.getElementById('scList'), now = document.getElementById('scNow');
  const order = scaffold.helpers.map((h) => h.id).sort((a, b) => scaffold.helpers[b].certainty - scaffold.helpers[a].certainty || a - b);
  for (const id of order) {
    const h = scaffold.helpers[id];
    const div = document.createElement('div');
    div.className = 'run';
    div.innerHTML = `<span style="color:#${certColor(h.certainty).getHexString(THREE.SRGBColorSpace)}">●</span> ${esc(scName(h))} · ${h.certainty.toFixed(2)}` +
      (h.kind === 'surface' ? ` · ${h.support} facets` + (h.painted.length ? ` · painted ${h.painted.length} group${h.painted.length === 1 ? '' : 's'}` : ' · painted nothing') : '');
    div.title = h.log.map(([why, e]) => `+${scFmt(e)} ${why}`).join('\n');
    div.addEventListener('click', () => {
      scPicked = scPicked === id ? null : id;
      rows.querySelectorAll('.run').forEach((r) => r.classList.toggle('on', r === div && scPicked === id));
      if (scPicked !== null && !scShow.checked) { scShow.checked = true; scRoot.visible = true; }
      if (scPicked !== null && !shownKinds.has(h.kind)) { shownKinds.add(h.kind); kinds.querySelector(`input[data-kind="${h.kind}"]`).checked = true; }
      scVisible();
      now.textContent = scPicked === null ? '' : `${scName(h)}: certainty ${h.certainty.toFixed(3)}, evidence ${scFmt(h.evidence)}` +
        (h.links.length ? `; with ${h.links.map((l) => scName(scaffold.helpers[l])).join(', ')}` : '') +
        (h.groups.length ? `; coarse groups ${h.groups.join(', ')}` : '') + '\n' + h.log.map(([why, e]) => `+${scFmt(e)} ${why}`).join('\n');
      now.style.whiteSpace = 'pre-line';
      if (scPicked !== null && h.painted.length) select(h.painted[0]);
    });
    rows.append(div);
  }
  scVisible();
}

// ── the construction geometry: every surface each stage fitted on the way to the votes (scaffold::Built), drawn over
// the facets it was fitted or tried on; hidden until asked for, and built when first shown ──
// the axes apart (their own block), the rest the stages' fits
const axesBuilt = (scaffold.construction ?? []).filter((b) => b.step === 'axes');
// the scaffold planes of both kinds under one checkbox: a loop plane's records (a loop of the mesh's edges, no facet
// on it) marked to draw in their own colour
const construction = (scaffold.construction ?? []).filter((b) => b.step !== 'axes').map((b) =>
  b.step === 'scaffold loop planes' ? { ...b, step: 'scaffold planes', loop: true } : b.step === 'scaffold face planes' ? { ...b, step: 'scaffold planes' } : b);
const CG_STEPS = ['scaffold planes', 'profiles', 'strips', 'seeding', 'widening', 'fill', 'joining'];
// a child scaffold plane (reached along a profile from its parent) and its arrow: a teal beside the taken green
const CG_OUTCOMES = { taken: '#3cb44b', child: '#1fa59a', held: '#f2a900', missed: '#e0453a' };
const cgRoot = new THREE.Group();
cgRoot.visible = false;
scene.add(cgRoot);
const cgSteps = new Set(), cgOutcomes = new Set(Object.keys(CG_OUTCOMES));
const cgMats = Object.fromEntries(Object.entries(CG_OUTCOMES).map(([k, c]) =>
  [k, new THREE.LineBasicMaterial({ color: new THREE.Color(c), depthTest: false, transparent: true, opacity: k === 'missed' ? 0.35 : 0.8 })]));
const cgPickMat = new THREE.LineBasicMaterial({ color: pickColor, depthTest: false });
// an outline's curves in their type's colour, not their outcome's
const CG_CURVES = { outline: '#9a9a9a', line: '#2f7dff', arc: '#d62bd6', circle: '#ff8c1a', arrow: CG_OUTCOMES.child };
const cgCurveMats = Object.fromEntries(Object.entries(CG_CURVES).map(([k, c]) =>
  [k, new THREE.LineBasicMaterial({ color: new THREE.Color(c), depthTest: false, transparent: true, opacity: k === 'outline' ? 0.6 : 1 })]));
// the curves drawn thick (WebGL draws plain lines one pixel wide): three.js's fat lines, sized in pixels
const { LineSegments2 } = await import('three/addons/lines/LineSegments2.js');
const { LineSegmentsGeometry } = await import('three/addons/lines/LineSegmentsGeometry.js');
const { LineMaterial } = await import('three/addons/lines/LineMaterial.js');
const CG_WIDTH = { outline: 2, line: 3.5, arc: 3.5, circle: 3.5, arrow: 2.5 };
const fat = (color, width) => new LineMaterial({ color: new THREE.Color(color), linewidth: width, depthTest: false, transparent: true });
const cgFatMats = Object.fromEntries(Object.entries(CG_CURVES).map(([k, c]) => [k, fat(c, CG_WIDTH[k])]));
const cgFatPick = fat(pickColor, 4.5);
// a scaffold loop plane: lime, a paler lime as a child, drawn thick (a face plane: green, teal as a child); it often
// runs close to a face plane's outline, so it must stand out from it and from the part's own colours
const CG_LOOP = { taken: '#a8e000', child: '#e2ff4d' };
const cgLoopFat = Object.fromEntries(Object.entries(CG_LOOP).map(([k, c]) => [k, fat(c, 4.5)]));
const cgFatAll = [...Object.values(cgFatMats), cgFatPick, ...Object.values(cgLoopFat)];
function cgResolution() {
  const v = renderer.getSize(new THREE.Vector2());
  for (const m of cgFatAll) m.resolution.set(v.x, v.y);
}
cgResolution();
new ResizeObserver(cgResolution).observe(view);
// a loop plane's plane, its bounds drawn as a face plane's are: thin lines in its lime
const cgLoopMats = Object.fromEntries(Object.entries(CG_LOOP).map(([k, c]) =>
  [k, new THREE.LineBasicMaterial({ color: new THREE.Color(c), depthTest: false, transparent: true, opacity: 0.9 })]));
const cgMat = (b, picked) => picked ? (CG_CURVES[b.type] ? cgFatPick : cgPickMat)
  : b.loop && !CG_CURVES[b.type] ? cgLoopMats[b.outcome] ?? cgLoopMats.taken
  : b.loop ? cgLoopFat[b.outcome] ?? cgLoopFat.taken
  : CG_CURVES[b.type] ? cgFatMats[b.type] : cgMats[b.outcome];
const cgDot = (b) => b.loop ? CG_LOOP[b.outcome] ?? CG_LOOP.taken : b.outcome === 'child' ? CG_OUTCOMES.child : CG_CURVES[b.type] ?? CG_OUTCOMES[b.outcome];
const cgV = (p) => new THREE.Vector3(...p);
// a circle's points round centre c, square to n
function cgRing(c, n, r, steps = 40) {
  const a = cgV(n).normalize();
  const u = Math.abs(a.x) < 0.9 ? new THREE.Vector3(1, 0, 0) : new THREE.Vector3(0, 1, 0);
  u.sub(a.clone().multiplyScalar(u.dot(a))).normalize();
  const w = a.clone().cross(u);
  const pts = [];
  for (let i = 0; i < steps; i++) {
    const t = i / steps * Math.PI * 2;
    pts.push(c.clone().addScaledVector(u, r * Math.cos(t)).addScaledVector(w, r * Math.sin(t)));
  }
  return pts;
}
// a piece's line segments: a plane's rectangle, a cylinder's or cone's end circles and four lines between, a torus's
// ring and four of its tube's circles, a sphere's three great circles
function cgSegments(d) {
  const seg = [];
  const loop = (pts) => { for (let i = 0; i < pts.length; i++) seg.push(pts[i], pts[(i + 1) % pts.length]); };
  if (d.arrow) {
    // the shaft, and a head of four strokes back from the tip, a sixth of it long
    const [a, b] = d.arrow.map(cgV);
    seg.push(a, b);
    const v = b.clone().sub(a), len = v.length();
    if (len > 0) {
      v.divideScalar(len);
      const head = len / 6;
      const u = Math.abs(v.x) < 0.9 ? new THREE.Vector3(1, 0, 0) : new THREE.Vector3(0, 1, 0);
      u.sub(v.clone().multiplyScalar(u.dot(v))).normalize();
      const w = v.clone().cross(u);
      const back = b.clone().addScaledVector(v, -head);
      for (const s of [u, w, u.clone().negate(), w.clone().negate()]) seg.push(b, back.clone().addScaledVector(s, head * 0.4));
    }
  } else if (d.line) {
    const pts = d.line.map(cgV);
    for (let i = 0; i + 1 < pts.length; i++) seg.push(pts[i], pts[i + 1]);
    if (d.closed && pts.length > 2) seg.push(pts[pts.length - 1], pts[0]);
  } else if (d.rect) loop(d.rect.map(cgV));
  else if (d.ends) {
    const a = cgRing(cgV(d.ends[0]), d.axis, d.radii[0]), b = cgRing(cgV(d.ends[1]), d.axis, d.radii[1]);
    loop(a); loop(b);
    for (const k of [0, 10, 20, 30]) seg.push(a[k], b[k]);
  } else if (d.major !== undefined) {
    const c = cgV(d.center), ax = cgV(d.axis).normalize();
    const ring = cgRing(c, d.axis, d.major);
    loop(ring);
    for (const k of [0, 10, 20, 30]) loop(cgRing(ring[k], ax.clone().cross(ring[k].clone().sub(c).normalize()).toArray(), d.minor, 24));
  } else {
    for (const n of [[1, 0, 0], [0, 1, 0], [0, 0, 1]]) loop(cgRing(cgV(d.center), n, d.radius));
  }
  return seg;
}
let cgObjects = null, cgPicked = null;
function cgVisible() {
  if (!cgRoot.visible) return;
  cgObjects ??= construction.map((b) => {
    const seg = cgSegments(b.draw);
    const o = CG_CURVES[b.type]
      ? noPick(new LineSegments2(new LineSegmentsGeometry().setPositions(seg.flatMap((p) => [p.x, p.y, p.z])), cgMat(b, false)))
      : noPick(new THREE.LineSegments(new THREE.BufferGeometry().setFromPoints(seg), cgMat(b, false)));
    cgRoot.add(o);
    return o;
  });
  construction.forEach((b, i) => {
    const o = cgObjects[i];
    o.visible = cgPicked === null ? cgSteps.has(b.step) && cgOutcomes.has(b.outcome) : cgPicked === i;
    o.material = cgMat(b, cgPicked === i);
  });
}
{
  document.getElementById('cgBox').hidden = !construction.length;
  document.getElementById('cgCount').textContent = `· ${axesBuilt.length} axes, ${scaffold.helpers.length} votes` + (construction.length ? `, ${construction.length} fits` : '');
  const byStep = {}, byOutcome = {};
  construction.forEach((b, i) => { (byStep[b.step] ??= []).push(i); byOutcome[b.outcome] = (byOutcome[b.outcome] ?? 0) + 1; });
  document.getElementById('cgN').textContent = `· ${construction.length}`;
  const stepsBox = document.getElementById('cgSteps');
  stepsBox.innerHTML = CG_STEPS.filter((k) => byStep[k]).map((k) => `<label><input type="checkbox" data-step="${k}"> ${k} ${byStep[k].length}</label>`).join(' ');
  for (const c of stepsBox.querySelectorAll('input')) c.addEventListener('change', () => { c.checked ? cgSteps.add(c.dataset.step) : cgSteps.delete(c.dataset.step); cgVisible(); });
  const outBox = document.getElementById('cgOutcomes');
  outBox.innerHTML = Object.keys(CG_OUTCOMES).map((k) => `<label><input type="checkbox" data-outcome="${k}" checked> <span style="color:${CG_OUTCOMES[k]}">●</span> ${k} ${byOutcome[k] ?? 0}</label>`).join(' ');
  if (construction.some((b) => CG_CURVES[b.type])) {
    outBox.insertAdjacentHTML('afterend', `<div class="nav">curves: ${Object.entries(CG_CURVES).map(([k, c]) => `<span><span style="color:${c}">●</span> ${k}</span>`).join(' ')}</div>`);
  }
  if (construction.some((b) => b.loop)) {
    outBox.insertAdjacentHTML('afterend', `<div class="nav">scaffold planes: <span><span style="color:${CG_OUTCOMES.taken}">●</span> face</span> <span><span style="color:${CG_OUTCOMES.child}">●</span> face child</span> <span><span style="color:${CG_LOOP.taken}">●</span> loop</span> <span><span style="color:${CG_LOOP.child}">●</span> loop child</span></div>`);
  }
  for (const c of outBox.querySelectorAll('input')) c.addEventListener('change', () => { c.checked ? cgOutcomes.add(c.dataset.outcome) : cgOutcomes.delete(c.dataset.outcome); cgVisible(); });
  const show = document.getElementById('cgShow');
  show.addEventListener('change', () => { cgRoot.visible = show.checked; cgVisible(); });
  // each stage's fits, its rows made when it is opened: click one to show it alone (and select its group)
  const list = document.getElementById('cgList'), now = document.getElementById('cgNow');
  let rowOn = null;
  for (const k of CG_STEPS.filter((k) => byStep[k])) {
    const det = document.createElement('details');
    det.innerHTML = `<summary>${k} · ${byStep[k].length}</summary>`;
    const body = document.createElement('div');
    det.append(body);
    det.addEventListener('toggle', () => {
      if (!det.open || body.childElementCount) return;
      for (const i of byStep[k]) {
        const b = construction[i];
        const div = document.createElement('div');
        div.className = 'run';
        div.innerHTML = `<span style="color:${cgDot(b)}">●</span> ${esc(b.what)}`;
        div.title = `${b.outcome}; over ${b.facets} facets`;
        div.addEventListener('click', () => {
          cgPicked = cgPicked === i ? null : i;
          rowOn?.classList.remove('on');
          rowOn = cgPicked === null ? null : div;
          rowOn?.classList.add('on');
          if (cgPicked !== null && !show.checked) { show.checked = true; cgRoot.visible = true; }
          cgVisible();
          now.textContent = cgPicked === null ? '' : `${k}: ${b.what}; ${b.outcome}, over ${b.facets} facets`;
          if (cgPicked !== null && b.group >= 0) select(b.group);
        });
        body.append(div);
      }
    });
    list.append(det);
  }
}

// ── the axes (sketch.rs): each circle's and arc's line through its centre along its plane's normal, the curves round
// one line sharing it; the votes fit the surfaces of revolution about them too ──
const axRoot = new THREE.Group();
axRoot.visible = false;
scene.add(axRoot);
const axMat = fat('#00a6a6', 2.5), axPick = fat(pickColor, 4);
cgFatAll.push(axMat, axPick);
cgResolution();
const axObjects = axesBuilt.map((b) => {
  const p = b.draw.line;
  const o = noPick(new LineSegments2(new LineSegmentsGeometry().setPositions([...p[0], ...p[1]]), axMat));
  axRoot.add(o);
  return o;
});
{
  document.getElementById('axBox').hidden = !axesBuilt.length;
  document.getElementById('axN').textContent = `· ${axesBuilt.length}`;
  const show = document.getElementById('axShow');
  show.addEventListener('change', () => { axRoot.visible = show.checked; });
  const list = document.getElementById('axList'), now = document.getElementById('axNow');
  let picked = null, rowOn = null;
  axesBuilt.forEach((b, i) => {
    const div = document.createElement('div');
    div.className = 'run';
    div.innerHTML = `<span style="color:#00a6a6">●</span> ${esc(b.what)}`;
    div.addEventListener('click', () => {
      picked = picked === i ? null : i;
      rowOn?.classList.remove('on');
      rowOn = picked === null ? null : div;
      rowOn?.classList.add('on');
      if (picked !== null && !show.checked) { show.checked = true; axRoot.visible = true; }
      axObjects.forEach((o, k) => { o.material = picked === k ? axPick : axMat; o.visible = picked === null || picked === k; });
      now.textContent = picked === null ? '' : `${b.what}; along ${b.facets} facets`;
      if (picked !== null && b.group >= 0) select(b.group);
    });
    list.append(div);
  });
}

"##;
