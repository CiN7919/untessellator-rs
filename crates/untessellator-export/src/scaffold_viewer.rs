//! The scaffold painter's viewer (untessellator-core's scaffold.rs): the viewer of report.rs with the quick coarse
//! paint as a view of its own ("Coarse"), and the helper geometry drawn over the part, coloured by certainty (red
//! uncertain, green certain; faint below the clean pass's threshold), with a list of the helpers and the evidence each
//! gathered.

use super::report::{Num3, ViewerExtra, by_group_json, esc, fill, join_into, joined, kind_json, num, surface_json, v3, viewer_html_extra};
use std::fmt::Write as _;
use untessellator_core::geom::*;
use untessellator_core::mesh::Mesh;
use untessellator_core::paint::Painted;
use untessellator_core::scaffold::{Built, Contest, Figure, Helper, Scaffold, Shape};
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
        "{{\"threshold\":{},\"coarse\":{{\"groups\":{},\"fitted\":[{}],\"byGroup\":{{{}}}}},\"helpers\":[{}],\"construction\":[{}],\"contest\":{}}}",
        num(scaffold.threshold),
        coarse.groups.len(),
        fitted,
        by_group,
        helpers.join(","),
        construction_json(mesh, painted, &scaffold.construction),
        scaffold.contest.as_ref().map_or_else(|| "null".to_string(), |c| contest_json(mesh, painted, c))
    )
}

/// The competition for the facets (scaffold::Contest) as the viewer reads it: the mesh's tolerance and the
/// precision a corner is exact to; each vote (its kind and degrees of freedom, the facets it claimed and kept, its
/// evidence before and after, its own tolerance); each round's owner of every facet (-1: none); each facet two votes
/// or more claimed as [facet, winner (-1: none), the round it settled in, its claims: [vote, distance, hold,
/// evidence]]; and each painted group's facets in the GLB's order (its triangles), the unpainted ones last.
fn contest_json(mesh: &Mesh, painted: &Painted, c: &Contest) -> String {
    let votes: Vec<String> = c
        .votes
        .iter()
        .map(|v| {
            format!(
                "{{\"kind\":\"{}\",\"dof\":{},\"claimed\":{},\"kept\":{},\"evidence\":{},\"keptEvidence\":{},\"tol\":{}}}",
                v.surface.kind().name(),
                v.surface.kind().dof(),
                v.claimed.len(),
                v.kept,
                short(v.evidence),
                short(v.kept_evidence),
                short(v.tol)
            )
        })
        .collect();
    let id = |o: u32| if o == u32::MAX { "-1".to_string() } else { o.to_string() };
    let rounds = joined(c.rounds.iter().map(|r| format!("[{}]", joined(r.iter().map(|&o| id(o)), ","))), ",");
    let facets: Vec<String> = c
        .facets
        .iter()
        .map(|f| {
            let claims: Vec<String> =
                f.claims.iter().map(|k| format!("[{},{},\"{}\",{}]", k.vote, short(k.distance), k.hold.name(), short(k.evidence))).collect();
            let winner = f.winner.map_or("-1".to_string(), |w| w.to_string());
            format!("[{},{winner},{},[{}]]", f.facet, f.settled, claims.join(","))
        })
        .collect();
    let by_group = by_group_json(mesh, painted, |out, tris| {
        out.push('[');
        join_into(out, tris, ",");
        out.push(']');
    });
    format!(
        "{{\"tol\":{},\"exact\":{},\"votes\":[{}],\"rounds\":[{}],\"facets\":[{}],\"byGroup\":{{{}}}}}",
        short(mesh.exact()),
        short(untessellator_core::vote::EXACT_SHARE * mesh.exact()),
        votes.join(","),
        rounds,
        facets.join(","),
        by_group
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
    Scaffold { coarse: Default::default(), helpers, threshold: untessellator_core::scaffold::THRESHOLD, construction: Vec::new(), contest: None }
}

/// The scaffold viewer: report.rs's viewer (with the CAD view when a reference is given) and the scaffold
/// (scaffold_json).
pub fn scaffold_html(title: &str, glb: &[u8], report: &str, reference: Option<&str>, scaffold: &str) -> String {
    let panel = fill(PANEL, &[("__SCAFFOLD__", &scaffold.replace("</", "<\\/"))]);
    let extra = ViewerExtra {
        buttons: r#"<button data-by="coarse" aria-pressed="false">Coarse</button><button data-by="contest" aria-pressed="false">Competition</button>"#,
        panel: &panel,
        vertex_views: " || colorBy === 'coarse' || colorBy === 'contest'",
        attr: "colorBy === 'coarse' ? o.userData.coarse : colorBy === 'contest' ? o.userData.contest : ",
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

const LEGEND: &str = r##"  if (colorBy === 'contest') { ctLegend(); return; }
  if (colorBy === 'coarse') {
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
const CG_STEPS = ['scaffold planes', 'profiles', 'strips', 'seeding', 'widening', 'fill', 'overfill', 'competition', 'joints shortened', 'pieces refitted', 'simplest kinds', 'joining'];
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

// ── the competition for the facets (vote.rs, compete): a view colouring each facet by how many votes claimed it, by
// how narrowly it was won, by whether it lost a claim on its surface exactly, or by its owner after each round; click
// a facet to list its claims and why the winner won ──
const contest = scaffold.contest;
if (!contest) document.querySelector('button[data-by="contest"]')?.remove();
const ctFacets = new Map((contest?.facets ?? []).map(([t, winner, settled, claims]) =>
  [t, { winner, settled, claims: claims.map(([vote, distance, hold, evidence]) => ({ vote, distance, hold, evidence })) }]));
const ctRounds = contest?.rounds ?? [];
const ctFinal = ctRounds[ctRounds.length - 1] ?? [];
let ctMode = 'claims', ctRound = Math.max(0, ctRounds.length - 1);
const ctVoteName = (i) => `vote ${i} (${contest.votes[i]?.kind ?? '?'})`;
const ctHex = (h) => new THREE.Color(h);
const CT_COLORS = { none: ctHex('#2a2a2a'), one: ctHex('#bdbdbd'), two: ctHex('#f2d200'), three: ctHex('#f28c00'), more: ctHex('#d7191c'),
  lost: ctHex('#d7191c'), exact: ctHex('#2ca25f'), other: ctHex('#f2d200') };
const ctVoteColor = (i) => i < 0 ? CT_COLORS.none : new THREE.Color().setHSL((i * 0.618034 + 0.13) % 1, 0.65, 0.55, THREE.SRGBColorSpace);
// the claims that count (a barred one has no claim), the strongest first: evidence, then fewer degrees of freedom,
// then the vote read first (the competition's own order)
const ctBarred = (c) => c.hold === 'barred' || c.hold === 'outlined';
const ctRanked = (f) => f.claims.filter((c) => !ctBarred(c))
  .sort((a, b) => b.evidence - a.evidence || contest.votes[a.vote].dof - contest.votes[b.vote].dof || a.vote - b.vote);
// lost an exact claim: a vote has it on its surface exactly, and the winner only within a tolerance
const ctLostExact = (f) => f.winner >= 0 && f.claims.some((c) => c.vote !== f.winner && c.hold === 'exact')
  && f.claims.find((c) => c.vote === f.winner)?.hold !== 'exact';
// the winner's evidence over the strongest other claim's (Infinity: no other counts)
function ctMargin(f) {
  const r = ctRanked(f);
  const w = r.find((c) => c.vote === f.winner), o = r.find((c) => c.vote !== f.winner);
  if (!w) return 0;
  return o ? w.evidence / Math.max(o.evidence, 1e-12) : Infinity;
}
function ctColor(t) {
  const f = ctFacets.get(t);
  if (ctMode === 'round') return ctVoteColor(ctRounds[ctRound]?.[t] ?? -1);
  if (!f) return (ctFinal[t] ?? -1) < 0 ? CT_COLORS.none : CT_COLORS.one;
  if (ctMode === 'claims') { const n = f.claims.length; return n === 2 ? CT_COLORS.two : n === 3 ? CT_COLORS.three : CT_COLORS.more; }
  if (ctMode === 'exact') return ctLostExact(f) ? CT_COLORS.lost : f.claims.some((c) => c.hold === 'exact') ? CT_COLORS.exact : CT_COLORS.other;
  // margin: red when won by a hair (x1), green from x3 up, blue when no other claim counted
  const m = ctMargin(f);
  if (m === Infinity) return ctHex('#3a7bd5');
  const k = Math.max(0, Math.min(1, Math.log(Math.max(m, 1)) / Math.log(3)));
  return new THREE.Color().setHSL(0.33 * k, 0.85, 0.5, THREE.SRGBColorSpace);
}
function ctColors() {
  if (!contest) return;
  root.traverse((o) => {
    if (!o.isMesh) return;
    const ids = contest.byGroup[o.userData.group ?? 'unpainted'];
    if (!ids) return;
    let attr = o.userData.contest;
    if (!attr) attr = o.userData.contest = new THREE.BufferAttribute(new Float32Array(ids.length * 9), 3);
    const col = attr.array;
    for (let i = 0; i < ids.length; i++) {
      const c = ctColor(ids[i]);
      for (let k = 0; k < 3; k++) { col[i * 9 + k * 3] = c.r; col[i * 9 + k * 3 + 1] = c.g; col[i * 9 + k * 3 + 2] = c.b; }
    }
    attr.needsUpdate = true;
  });
}
ctColors();
const ctFmt = (x) => x === 0 ? '0' : Math.abs(x) < 1e-3 || Math.abs(x) >= 1e4 ? x.toExponential(2) : x.toPrecision(3);
let ctPicked = null;
// a facet's claims and why the winner won
function ctExplain(t) {
  const f = ctFacets.get(t);
  const owner = ctFinal[t] ?? -1;
  if (!f) return `facet ${t}: ` + (owner < 0 ? 'no vote claimed it.' : `only ${ctVoteName(owner)} claimed it.`);
  const r = ctRanked(f);
  const lines = [`facet ${t}: ${f.claims.length} claims; ` + (f.winner < 0 ? 'no winner.' : `won by ${ctVoteName(f.winner)}, settled after round ${f.settled + 1} of ${ctRounds.length}.`)];
  const rows = [...f.claims].sort((a, b) => ctBarred(a) - ctBarred(b) || b.evidence - a.evidence);
  for (const c of rows) {
    const v = contest.votes[c.vote];
    lines.push(`${c.vote === f.winner ? '★' : '·'} ${ctVoteName(c.vote)}: ${c.hold}, farthest corner ${ctFmt(c.distance)} mm (${ctFmt(c.distance / contest.tol)} x tol, its own ${ctFmt(v.tol / contest.tol)} x); ` +
      `evidence ${ctFmt(c.evidence)} (came with ${ctFmt(v.evidence)}); claimed ${v.claimed}, kept ${v.kept}`);
  }
  const w = r.find((c) => c.vote === f.winner), o = r.find((c) => c.vote !== f.winner);
  let why;
  if (f.winner < 0) why = 'every claim barred.';
  else if (!o) why = f.claims.length === 1 ? 'no other claim.'
    : f.claims.some((c) => c.hold === 'outlined') ? 'it is inside the outline of a plane the sketch took as a face, and the winner is that plane: the other claims do not count.'
    : 'the other claims are barred: they hold it only with their widened tolerance while a vote of more than a seed\'s patch has it exactly.';
  else if (w.evidence > o.evidence) why = `the most evidence: ${ctFmt(w.evidence)} over ${ctFmt(o.evidence)} (x${ctFmt(w.evidence / Math.max(o.evidence, 1e-12))}).`;
  else if (contest.votes[w.vote].dof < contest.votes[o.vote].dof) why = `evidence tied (${ctFmt(w.evidence)}): fewer degrees of freedom (${contest.votes[w.vote].dof} against ${contest.votes[o.vote].dof}).`;
  else why = `evidence and degrees of freedom tied: read first.`;
  lines.push('why: ' + why);
  if (ctLostExact(f)) lines.push(`lost an exact claim: ${f.claims.filter((c) => c.hold === 'exact' && c.vote !== f.winner).map((c) => ctVoteName(c.vote)).join(', ')} has it exactly, the winner only ${f.claims.find((c) => c.vote === f.winner)?.hold}.`);
  return lines.join('\n');
}
// the picked facet outlined
const ctMark = new THREE.LineLoop(new THREE.BufferGeometry(), new THREE.LineBasicMaterial({ color: 0xff00ff, depthTest: false }));
ctMark.renderOrder = 20; ctMark.visible = false; ctMark.raycast = () => {};
scene.add(ctMark);
function ctLegend() {
  if (!contest) return;
  let lost = 0, contested = ctFacets.size;
  for (const f of ctFacets.values()) if (ctLostExact(f)) lost++;
  const sw = (c) => `<span class="sw" style="background:#${c.getHexString(THREE.SRGBColorSpace)}"></span>`;
  const KEYS = {
    claims: `${sw(CT_COLORS.one)} one vote ${sw(CT_COLORS.two)} two ${sw(CT_COLORS.three)} three ${sw(CT_COLORS.more)} four or more ${sw(CT_COLORS.none)} none`,
    margin: `won on evidence by ${sw(new THREE.Color().setHSL(0, 0.85, 0.5, THREE.SRGBColorSpace))} a hair … ${sw(new THREE.Color().setHSL(0.33, 0.85, 0.5, THREE.SRGBColorSpace))} x3 or more, ${sw(ctHex('#3a7bd5'))} the others barred; ${sw(CT_COLORS.one)} uncontested`,
    exact: `${sw(CT_COLORS.lost)} lost an exact claim (${lost}) ${sw(CT_COLORS.exact)} an exact claim won ${sw(CT_COLORS.other)} no exact claim; ${sw(CT_COLORS.one)} uncontested`,
    round: `each vote its own colour, ${sw(CT_COLORS.none)} none`,
  };
  const mode = (k, name) => `<button class="ctMode" data-mode="${k}"${ctMode === k ? ' style="font-weight:bold"' : ''}>${name}</button>`;
  legend.innerHTML = `<div>The competition for the facets: ${contest.votes.length} votes, ${contested} facets claimed by two or more, ${lost} of them lost an exact claim; ${ctRounds.length} rounds.</div>` +
    `<div class="nav">${mode('claims', 'Claims')} ${mode('margin', 'Margin')} ${mode('exact', 'Lost exact')} ${mode('round', 'Owner by round')}</div>` +
    (ctMode === 'round' ? `<label class="guide">after round <input type="range" id="ctRound" min="0" max="${Math.max(0, ctRounds.length - 1)}" step="1" value="${ctRound}"> <span class="num" id="ctRoundV">${ctRound + 1}</span></label>` : '') +
    `<div>${KEYS[ctMode]}</div><div>Click a facet for its claims.</div><div class="now" id="ctNow" style="white-space:pre-line"></div>`;
  for (const b of legend.querySelectorAll('.ctMode')) b.addEventListener('click', () => { ctMode = b.dataset.mode; ctColors(); ctLegend(); });
  const rs = legend.querySelector('#ctRound');
  rs?.addEventListener('input', () => { ctRound = Number(rs.value); legend.querySelector('#ctRoundV').textContent = ctRound + 1; ctColors(); });
  if (ctPicked !== null) legend.querySelector('#ctNow').textContent = ctExplain(ctPicked);
}
renderer.domElement.addEventListener('pointerup', (e) => {
  if (colorBy !== 'contest' || !contest || !down || Math.hypot(e.clientX - down[0], e.clientY - down[1]) > 4) return;
  const r = renderer.domElement.getBoundingClientRect();
  ptr.set(((e.clientX - r.left) / r.width) * 2 - 1, -((e.clientY - r.top) / r.height) * 2 + 1);
  ray.setFromCamera(ptr, camera);
  const hit = ray.intersectObject(root, true).find((h) => h.object.isMesh);
  const ids = hit && contest.byGroup[hit.object.userData.group ?? 'unpainted'];
  const t = ids?.[hit.faceIndex];
  ctPicked = t ?? null;
  ctMark.visible = t !== undefined;
  if (t !== undefined) {
    const pos = hit.object.geometry.getAttribute('position');
    const pts = [0, 1, 2].map((k) => new THREE.Vector3().fromBufferAttribute(pos, hit.faceIndex * 3 + k).applyMatrix4(hit.object.matrixWorld));
    ctMark.geometry.setFromPoints(pts);
  }
  const now = legend.querySelector('#ctNow');
  if (now) now.textContent = t === undefined ? '' : ctExplain(t);
});
"##;
