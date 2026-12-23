//! The solids `untessellator --solid` writes, against the gallery's original STEP, without a CAD kernel: what
//! ci/compare-solids.py asked of SolidCraft, made from the two STEP texts and the mesh. For each part (its folder in
//! the gallery cache: input.stl, original.step):
//! - paint it as the CLI does with `--classic --solid` (its `tol=` hint as `--tol`; `skip` leaves it out), build the
//!   solid, write it and read it back (step::write, step::read, step::measure); read and measure the original;
//! - bodies: each original body paired with the nearest of ours by its box and volume;
//! - faces: counts by kind, ours against the original's;
//! - volume: the difference of each pair, the sum as a percentage of the original's;
//! - surface distance, both ways: each mesh facet's true face is the original's (the gallery's labels) and its face
//!   in ours is its group's surface where the solid has a face on it, else its own plane (a facet left as a facet).
//!   Over each facet's corners and centre, moved onto our face's surface, the distance to the original face's
//!   surface; and moved onto the original's, the distance to ours. The largest, the area-weighted mean, and the area
//!   of facets with a point beyond the tolerance. Facets whose original face is on a surface not projected to (a
//!   B-spline, revolved or extruded surface) are left out, and their faces and area counted.
//!
//! There is no "material only in one": that needs a boolean of the two solids, which this has not; the column is
//! left out. A distance measured only at the mesh's points sees neither a face trimmed differently between them
//! nor a fault of the solid in space (faces crossing): those a kernel caught.
//!
//! A part passes when it builds, has as many bodies as the original, every body closed, within the tolerance
//! (--tol; default the larger of 1 µm and 1e-4 × the original's diagonal) both ways, and each pair's volumes within
//! the tolerance times the original body's area.
//!
//! Run by ci/compare-solids.sh, its arguments passed as SOLID_COMPARE_{PARTS,TOL,TSV,J,KEEP} (and OURS: see
//! read_ours; BUILDER: see builder). Writes
//! out/solid-compare-local.tsv (SOLID_COMPARE_TSV) and fails when any part fails.

use super::*;
use untessellator::step::{BodyMeasure, Measure};
use untessellator::{brep, painting, pipeline};

const COLS: [&str; 20] = [
    "part",
    "result",
    "bodies",
    "faces",
    "closed",
    "max_mm",
    "max_rel",
    "mean_mm",
    "beyond_mm2",
    "dvol_pct",
    "tol",
    "why",
    "kinds",
    "vol_mm3",
    "orig_mm3",
    "to_orig_mm",
    "to_ours_mm",
    "unmeasured",
    "edge_mm",
    "orig_edge_mm",
];

#[derive(Default)]
struct Row {
    cells: BTreeMap<&'static str, String>,
    result: String,
    why: Vec<String>,
    /// The largest distance × the diagonal, where measured.
    rel: Option<f64>,
    /// Facets not measured: their area's share, and their original faces.
    unmeasured: Option<(f64, usize)>,
    /// The original's volume could not be measured.
    no_volume: bool,
}

impl Row {
    fn set(&mut self, k: &'static str, v: String) {
        self.cells.insert(k, v);
    }
}

fn g3(x: f64) -> String {
    if x == 0.0 {
        "0".into()
    } else if x.abs() >= 1e-4 && x.abs() < 1e6 {
        let digits = (2 - x.abs().log10().floor() as i32).max(0) as usize;
        let s = format!("{x:.digits$}");
        if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
    } else {
        format!("{x:.2e}")
    }
}

fn hints_of(name: &str, all: &BTreeMap<String, hints::Hint>) -> hints::Hint {
    all.get(name).copied().unwrap_or_default()
}

/// Our solid as the CLI makes it with `--classic --solid` (and `--tol` from the hint): the mesh it painted, each
/// facet's surface in the solid (its group's where the solid has a face on it, else the facet's own plane: a facet
/// left as a facet), and the STEP text.
fn ours(dir: &Path, tol: Option<f64>) -> Result<(Mesh, Vec<Surface>, String), String> {
    let (mesh, painted, b) = solid_of(dir, tol)?;
    let (on, text) = written(&mesh, &painted, &b);
    Ok((mesh, on, text))
}

/// The builder the comparison runs: the mesh build, or with SOLID_COMPARE_BUILDER=surfaces the build from the surfaces
/// (`--from-surfaces`, RFC 0006).
fn builder() -> pipeline::Solid {
    match std::env::var("SOLID_COMPARE_BUILDER").as_deref().map(str::trim) {
        Ok("surfaces") => pipeline::Solid::Surfaces,
        _ => pipeline::Solid::Mesh,
    }
}

/// The mesh painted as the CLI paints it, and its solid (by [`builder`]).
fn solid_of(dir: &Path, tol: Option<f64>) -> Result<(Mesh, painting::Painted, brep::Brep), String> {
    let (mesh, painted, watch) = painted_of(dir, tol)?;
    let b = match builder() {
        pipeline::Solid::Mesh => brep::build_watched(&mesh, &painted, &watch).map_err(|e| format!("no solid: {e}"))?,
        pipeline::Solid::Surfaces => match brep::build_from_surfaces(&mesh, &painted, &watch) {
            Ok(Ok((b, _))) => b,
            Ok(Err(r)) => return Err(format!("no solid from the surfaces: {r}")),
            Err(e) => return Err(format!("no solid: {e}")),
        },
    };
    Ok((mesh, painted, b))
}

/// The mesh painted as the CLI paints it, and the watch it ran under.
fn painted_of(dir: &Path, tol: Option<f64>) -> Result<(Mesh, painting::Painted, untessellator::watch::Watch<'_>), String> {
    let positions = stl::load(&step::mesh_path(dir).ok_or("no input.stl")?)?;
    let watch = untessellator::watch::Watch::none().with_quota(untessellator::watch::default_quota(positions.len() / 9));
    let mesh = Mesh::new_watched(positions, &watch).map_err(|e| e.to_string())?;
    let options = pipeline::Options {
        tol,
        settings: Default::default(),
        solid: true,
        flow: pipeline::Flow::Classic,
        barriers: None,
        bodies: false,
        builder: builder(),
    };
    let done = pipeline::untessellate(mesh, &options, &watch).map_err(|e| e.to_string())?;
    Ok((done.mesh, done.painted, watch))
}

/// The solid's STEP text and each facet's surface in it.
fn written(mesh: &Mesh, painted: &painting::Painted, b: &brep::Brep) -> (Vec<Surface>, String) {
    // named as the CLI names it, after the mesh's file: input.step's text is the CLI's
    let text = untessellator::step::write(b, "input");
    let faces_on: Vec<Surface> = b.faces.iter().filter_map(|f| f.fit).collect();
    let group_of: HashMap<i64, usize> = painted.groups.iter().enumerate().map(|(i, g)| (g.id as i64, i)).collect();
    let on: Vec<Surface> = (0..mesh.count)
        .map(|t| {
            let s = painted.owner.get(t).and_then(|o| group_of.get(o)).and_then(|&g| painted.groups[g].surface);
            match s {
                Some(s) if faces_on.contains(&s) => s,
                _ => Surface::Plane { origin: mesh.centroids[t], normal: mesh.normals[t] },
            }
        })
        .collect();
    (on, text)
}

/// A solid written elsewhere (`<from>/<id>/input.step`; a diagnosis, SOLID_COMPARE_OURS): with no painting to tell
/// which of its faces holds a facet, each facet takes the surface of the solid's faces nearest its corners (they lie
/// on its face; its centre sags off a curved one by the chord's error, enough on a coarse mesh to pick a coaxial
/// neighbour), which may be another face's lying as near (so the distances are at most what a painting would give).
fn read_ours(dir: &Path, from: &Path, name: &str) -> Result<(Mesh, Vec<Surface>, String), String> {
    let text = std::fs::read_to_string(from.join(name).join("input.step")).map_err(|e| format!("{}: {e}", from.display()))?;
    let m = untessellator::step::read(&text)?;
    let mut surfaces: Vec<Surface> = Vec::new();
    for f in &m.faces {
        if let Some(s) = f.surface.analytic()
            && !surfaces.contains(&s)
        {
            surfaces.push(s);
        }
    }
    let mesh = Mesh::new(stl::load(&step::mesh_path(dir).ok_or("no input.stl")?)?)?;
    let on: Vec<Surface> = (0..mesh.count)
        .map(|t| {
            let pts = [mesh.corner(t, 0), mesh.corner(t, 1), mesh.corner(t, 2)];
            let far = |s: &Surface| pts.iter().map(|&p| s.distance(p).abs()).fold(0.0, f64::max);
            surfaces
                .iter()
                .min_by(|a, b| far(a).total_cmp(&far(b)))
                .copied()
                .unwrap_or(Surface::Plane { origin: mesh.centroids[t], normal: mesh.normals[t] })
        })
        .collect();
    Ok((mesh, on, text))
}

/// The box's centre and diagonal.
fn boxed(b: &BodyMeasure) -> Option<(V3, f64)> {
    b.bbox.map(|(lo, hi)| (scale(add(lo, hi), 0.5), norm(sub(hi, lo))))
}

/// Each original body with the nearest of ours: by box centre and size against the diagonal, and by volume.
fn pairs(orig: &Measure, ours: &Measure, diag: f64) -> Vec<(usize, usize)> {
    let key = |a: &BodyMeasure, b: &BodyMeasure| {
        let boxes = match (boxed(a), boxed(b)) {
            (Some((ca, da)), Some((cb, db))) => (norm(sub(ca, cb)) + (da - db).abs()) / diag,
            _ => 1.0,
        };
        let vols = match (&a.volume, &b.volume) {
            (Ok(va), Ok(vb)) => (va - vb).abs() / va.abs().max(1e-9),
            _ => 0.0,
        };
        boxes + vols
    };
    let mut free: Vec<usize> = (0..ours.bodies.len()).collect();
    let mut out = Vec::new();
    for (i, o) in orig.bodies.iter().enumerate() {
        let Some((k, _)) = free.iter().enumerate().min_by(|x, y| key(o, &ours.bodies[*x.1]).total_cmp(&key(o, &ours.bodies[*y.1]))) else { break };
        out.push((i, free.remove(k)));
    }
    out
}

/// Distances one way: (largest, Σ area × mean, area beyond tol).
#[derive(Default, Clone, Copy)]
struct Way {
    max: f64,
    weighted: f64,
    beyond: f64,
}

fn compare(dir: &Path, name: &str, hint: hints::Hint, tol_arg: Option<f64>, keep: Option<&Path>, from: Option<&Path>) -> Row {
    let mut row = Row::default();
    row.set("part", name.to_string());
    let fail = |mut row: Row, why: String| {
        row.result = "FAIL".into();
        row.why.push(why);
        row
    };
    let orig_text = match step::read_original(dir) {
        Ok(t) => t,
        Err(e) => return fail(row, e),
    };
    let built = match from {
        Some(f) => read_ours(dir, f, name),
        None => ours(dir, hint.tol),
    };
    if let Some(k) = keep {
        let d = k.join(name);
        let _ = std::fs::create_dir_all(&d);
        let _ = std::fs::write(d.join("original.step"), &orig_text);
        if let Ok((_, _, text)) = &built {
            let _ = std::fs::write(d.join("input.step"), text);
        }
    }
    let (mesh, on, text) = match built {
        Ok(x) => x,
        Err(e) => return fail(row, e),
    };
    judge(row, &mesh, &on, &text, &orig_text, tol_arg)
}

/// The original's diagonal, as SolidCraft's boxes gave it (the mesh's where it has no box), and the tolerance from it.
fn tolerance(orig: &Measure, mesh: &Mesh, tol_arg: Option<f64>) -> (f64, f64) {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for (l, h) in orig.bodies.iter().filter_map(|b| b.bbox) {
        for k in 0..3 {
            lo[k] = lo[k].min(l[k]);
            hi[k] = hi[k].max(h[k]);
        }
    }
    let diag = if lo[0] <= hi[0] { norm(sub(hi, lo)) } else { mesh.diagonal };
    (diag, tol_arg.unwrap_or(f64::max(1e-3, 1e-4 * diag)))
}

/// Our solid (its text, and each mesh facet's surface in it) against the original's text: the row's cells and verdict.
fn judge(mut row: Row, mesh: &Mesh, on: &[Surface], text: &str, orig_text: &str, tol_arg: Option<f64>) -> Row {
    let fail = |mut row: Row, why: String| {
        row.result = "FAIL".into();
        row.why.push(why);
        row
    };
    let (ours_m, orig_m) = match (untessellator::step::read(text), untessellator::step::read(orig_text)) {
        (Ok(a), Ok(o)) => (a, o),
        (Err(e), _) => return fail(row, format!("ours does not read back: {e}")),
        (_, Err(e)) => return fail(row, format!("the original does not read: {e}")),
    };
    let (ours, orig) = (untessellator::step::measure(&ours_m), untessellator::step::measure(&orig_m));
    let (diag, tol) = tolerance(&orig, mesh, tol_arg);
    row.set("tol", g3(tol));
    row.set("bodies", format!("{}/{}", ours.bodies.len(), orig.bodies.len()));
    let closed = !ours.bodies.is_empty() && ours.bodies.iter().all(|b| b.closed);
    row.set("closed", if closed { "True" } else { "False" }.into());
    // faces by kind
    let kinds = |m: &Measure| {
        let mut k: BTreeMap<String, usize> = BTreeMap::new();
        for b in &m.bodies {
            for (n, c) in &b.faces {
                *k.entry(n.clone()).or_default() += c;
            }
        }
        k
    };
    let (ko, kk) = (kinds(&ours), kinds(&orig));
    let names: std::collections::BTreeSet<&String> = ko.keys().chain(kk.keys()).collect();
    row.set("faces", format!("{}/{}", ko.values().sum::<usize>(), kk.values().sum::<usize>()));
    row.set("kinds", names.iter().map(|n| format!("{} {}/{}", n, ko.get(*n).unwrap_or(&0), kk.get(*n).unwrap_or(&0))).collect::<Vec<_>>().join(", "));
    // volumes, pair by pair
    let pairs = pairs(&orig, &ours, diag);
    let (mut sum_o, mut sum_d, mut vol_ours, mut vol_orig) = (0.0, 0.0, 0.0, 0.0);
    let mut volume_fails = Vec::new();
    for &(i, j) in &pairs {
        let (o, u) = (&orig.bodies[i], &ours.bodies[j]);
        match (&o.volume, &u.volume) {
            (Ok(vo), Ok(vu)) => {
                sum_o += vo;
                sum_d += vu - vo;
                vol_ours += vu;
                vol_orig += vo;
                let allowed = tol * o.area.as_ref().copied().unwrap_or(f64::INFINITY);
                if (vu - vo).abs() > allowed {
                    volume_fails.push(format!("body #{}: volume {:+.3} mm3 off, past {:.3} (tol × area)", o.record, vu - vo, allowed));
                }
            }
            (Err(e), _) => {
                row.no_volume = true;
                row.why.push(format!("original volume not measured: {e}"));
            }
            (_, Err(e)) => volume_fails.push(format!("our volume not measured: {e}")),
        }
    }
    if sum_o != 0.0 && !row.no_volume {
        row.set("dvol_pct", g3(100.0 * sum_d / sum_o));
        row.set("vol_mm3", g3(vol_ours));
        row.set("orig_mm3", g3(vol_orig));
    }
    // surface distance: each facet's face in ours (its group's surface where the solid has a face on it) and in the
    // original (the labels)
    let parsed = match step::parse(orig_text) {
        Ok(p) => p,
        Err(e) => return fail(row, format!("labels: {e}")),
    };
    let truth = match label(mesh, &parsed) {
        Ok(t) => t,
        Err(e) => return fail(row, format!("labels: {e}")),
    };
    let onto = |s: &Surface, p: V3| sub(p, scale(s.normal(p), s.distance(p)));
    let (mut there, mut back) = (Way::default(), Way::default());
    let (mut area, mut left, mut total) = (0.0, 0.0, 0.0);
    for t in 0..mesh.count {
        let a = mesh.areas[t];
        total += a;
        let Some(so) = truth.label.get(t).and_then(|&l| truth.surface.get(l)) else {
            left += a;
            continue;
        };
        let su = on[t];
        let pts = [mesh.corner(t, 0), mesh.corner(t, 1), mesh.corner(t, 2), mesh.centroids[t]];
        for (way, from, to) in [(&mut there, &su, so), (&mut back, so, &su)] {
            let ds: Vec<f64> = pts.iter().map(|&p| to.distance(onto(from, p)).abs()).collect();
            let worst = ds.iter().copied().fold(0.0, f64::max);
            way.max = way.max.max(worst);
            way.weighted += a * ds.iter().sum::<f64>() / 4.0;
            if worst > tol {
                way.beyond += a;
            }
        }
        area += a;
    }
    let unlabelled_faces = truth.step_types.get(&None).copied().unwrap_or(0);
    row.unmeasured = Some((if total > 0.0 { left / total } else { 0.0 }, unlabelled_faces));
    // the original's faces on surfaces not projected to, and the share of the mesh's area no face of the original's
    // holds (those faces' facets, and any the labels place on no surface)
    row.set("unmeasured", if left > 0.0 { format!("{unlabelled_faces} faces, {:.3}% of the area", 100.0 * left / total) } else { String::new() });
    let dev = there.max.max(back.max);
    if area > 0.0 {
        row.set("max_mm", g3(dev));
        row.set("max_rel", g3(dev / diag));
        row.set("mean_mm", g3((there.weighted / area).max(back.weighted / area)));
        row.set("beyond_mm2", g3(there.beyond + back.beyond));
        row.set("to_orig_mm", g3(there.max));
        row.set("to_ours_mm", g3(back.max));
        row.rel = Some(dev / diag);
    } else {
        // nothing to hold the solid against (the original a triangle mesh, or on no surface measured): no verdict
        row.result = "skip".into();
        row.why.push(if parsed.is_mesh() {
            "skipped: the original is a triangle mesh, no face of it to measure against".into()
        } else {
            "skipped: no facet on a surface of the original's to measure".into()
        });
        return row;
    }
    edges_against(&mut row, mesh, &truth, on, &ours_m, &orig_m);
    let mut fails = Vec::new();
    if ours.bodies.len() != orig.bodies.len() {
        fails.push("body count".to_string());
    }
    if !closed {
        fails.push("open".into());
    }
    if area > 0.0 && dev > tol {
        fails.push(format!("{dev:.2e} mm off"));
    }
    fails.extend(volume_fails);
    row.result = if fails.is_empty() { "ok" } else { "FAIL" }.into();
    fails.append(&mut row.why);
    row.why = fails;
    row
}

#[test]
#[ignore]
fn compare_solids() {
    let env = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
    let all_hints = hints::read(&root().join("ci/hints.tsv"));
    let mut parts: Vec<String> =
        env("SOLID_COMPARE_PARTS").map(|p| p.split([' ', ',']).filter(|s| !s.is_empty()).map(String::from).collect()).unwrap_or_default();
    if parts.is_empty() {
        parts = std::fs::read_dir(cache()).map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
        parts.retain(|p| step::mesh_path(&cache().join(p)).is_some());
    }
    parts.sort();
    assert!(!parts.is_empty(), "no gallery extracted (ci/gallery-extract.sh)");
    let tol: Option<f64> = env("SOLID_COMPARE_TOL").map(|t| t.parse().unwrap_or_else(|_| panic!("--tol {t}: not a number")));
    let tsv = env("SOLID_COMPARE_TSV").map(PathBuf::from).unwrap_or_else(|| root().join("out/solid-compare-local.tsv"));
    let keep = env("SOLID_COMPARE_KEEP").map(PathBuf::from);
    let from = env("SOLID_COMPARE_OURS").map(PathBuf::from);
    let threads: usize = env("SOLID_COMPARE_J")
        .and_then(|j| j.parse().ok())
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).max(1)))
        .max(1);
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let rows = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(name) = parts.get(i) else { break };
                    let hint = hints_of(name, &all_hints);
                    let row = if hint.skip {
                        let mut r = Row::default();
                        r.set("part", name.clone());
                        r.result = "skip".into();
                        r.why.push("skipped: its hint skips it (ci/hints.tsv gives the reason)".into());
                        r
                    } else {
                        compare(&cache().join(name), name, hint, tol, keep.as_deref(), from.as_deref())
                    };
                    let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                    let cell = |k: &str| row.cells.get(k).cloned().unwrap_or_default();
                    println!(
                        "[{n}/{}] {name}: {}{}{}",
                        parts.len(),
                        row.result,
                        if row.cells.contains_key("max_mm") {
                            format!(
                                "  max {} mm ({} x diag), mean {}, volume {}%",
                                cell("max_mm"),
                                cell("max_rel"),
                                cell("mean_mm"),
                                cell("dvol_pct")
                            )
                        } else {
                            String::new()
                        },
                        if row.why.is_empty() { String::new() } else { format!("  [{}]", row.why.join(", ")) }
                    );
                    rows.lock().unwrap_or_else(|e| e.into_inner()).push(row);
                }
            });
        }
    });
    let mut rows = rows.into_inner().unwrap_or_else(|e| e.into_inner());
    rows.sort_by(|a, b| a.cells.get("part").cmp(&b.cells.get("part")));
    let mut out = String::from(
        "# untessellator's solids against the originals, measured from the STEP texts (tests/gallery/solids.rs); no only_mm3: material only in one needs a boolean of the solids\n",
    );
    out.push_str(&COLS.join("\t"));
    out.push('\n');
    for r in &rows {
        let line: Vec<String> = COLS
            .iter()
            .map(|&c| match c {
                "result" => r.result.clone(),
                "why" => r.why.join(", "),
                _ => r.cells.get(c).cloned().unwrap_or_default(),
            })
            .collect();
        out.push_str(&line.join("\t"));
        out.push('\n');
    }
    if let Some(d) = tsv.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    std::fs::write(&tsv, out).unwrap_or_else(|e| panic!("{}: {e}", tsv.display()));
    let bad: Vec<&Row> = rows.iter().filter(|r| r.result == "FAIL").collect();
    let mut devs: Vec<f64> = rows.iter().filter_map(|r| r.rel).collect();
    devs.sort_by(f64::total_cmp);
    let unmeasured = rows.iter().filter(|r| r.unmeasured.is_some_and(|u| u.0 > 0.0)).count();
    let no_volume = rows.iter().filter(|r| r.no_volume).count();
    println!(
        "\n{} parts: {} pass, {} fail, {} skipped; deviation x diagonal: median {}, worst {}; {unmeasured} with facets on faces not \
         measured, {no_volume} with the original's volume not measured; wrote {}",
        rows.len(),
        rows.iter().filter(|r| r.result == "ok").count(),
        bad.len(),
        rows.iter().filter(|r| r.result == "skip").count(),
        devs.get(devs.len() / 2).map_or("-".into(), |d| format!("{d:.2e}")),
        devs.last().map_or("-".into(), |d| format!("{d:.2e}")),
        tsv.display()
    );
    for r in &bad {
        println!("  FAIL {}: {}", r.cells.get("part").cloned().unwrap_or_default(), r.why.join(", "));
    }
    assert!(bad.is_empty(), "{} parts fail", bad.len());
}

/// Edges against the other solid's faces, where the mesh tells which those are, both ways: each point sampled along an
/// edge whose facets about it (within twice the mesh's typical facet size) lie on two faces of the other solid (by
/// the labels for the original's, by `on` for ours) is measured against both those faces' surfaces. Points among one
/// face (an edge inside a face of the other's) or three (a corner) are left out. The largest each way goes into
/// `edge_mm` (ours against the original's faces) and `orig_edge_mm`. Faces nearly tangent move an edge far for a
/// small difference of their surfaces: where the facet distances agree and these do not, an edge of one lies away
/// from where the other's faces meet.
fn edges_against(row: &mut Row, mesh: &Mesh, truth: &Truth, on: &[Surface], ours: &untessellator::step::Model, orig: &untessellator::step::Model) {
    let typical = {
        let mut a: Vec<f64> = mesh.areas.clone();
        a.sort_by(f64::total_cmp);
        a.get(a.len() / 2).map_or(0.0, |x| x.sqrt() * 1.6)
    };
    if typical <= 0.0 {
        return;
    }
    let h = 2.0 * typical;
    let cell = |p: V3| p.map(|c| (c / h).floor() as i64);
    let mut grid: HashMap<[i64; 3], Vec<usize>> = HashMap::default();
    for (t, &c) in mesh.centroids.iter().enumerate() {
        grid.entry(cell(c)).or_default().push(t);
    }
    // the surfaces about a point: of the facets with a corner within h
    let about = |p: V3, of: &dyn Fn(usize) -> Option<Surface>| -> Vec<Surface> {
        let c = cell(p);
        let mut out: Vec<Surface> = Vec::new();
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    for &t in grid.get(&[c[0] + dx, c[1] + dy, c[2] + dz]).map(Vec::as_slice).unwrap_or_default() {
                        if (0..3).map(|k| norm(sub(mesh.corner(t, k), p))).fold(f64::INFINITY, f64::min) > h {
                            continue;
                        }
                        if let Some(s) = of(t)
                            && !out.contains(&s)
                        {
                            out.push(s);
                        }
                    }
                }
            }
        }
        out
    };
    let worst = |model: &untessellator::step::Model, of: &dyn Fn(usize) -> Option<Surface>| -> Option<f64> {
        let mut w: Option<f64> = None;
        for pts in untessellator::step::edge_points(model) {
            for p in pts {
                if let [a, b] = about(p, of)[..] {
                    let d = a.distance(p).abs().max(b.distance(p).abs());
                    w = Some(w.map_or(d, |w| w.max(d)));
                }
            }
        }
        w
    };
    let originals = |t: usize| truth.label.get(t).and_then(|&l| truth.surface.get(l)).copied();
    let ours_on = |t: usize| on.get(t).copied();
    if let Some(w) = worst(ours, &originals) {
        row.set("edge_mm", g3(w));
    }
    if let Some(w) = worst(orig, &ours_on) {
        row.set("orig_edge_mm", g3(w));
    }
}

/// What a damaged solid of ours has done to it, and the reason the comparison must fail it for.
#[derive(Clone, Copy, Debug)]
enum Damage {
    /// One plane face's surface moved along its normal by twice the tolerance: off by it.
    PlaneMoved,
    /// One cylinder's radius larger by twice the tolerance: off by it.
    RadiusChanged,
    /// One face left out: open.
    FaceLeftOut,
    /// A hole's cylinder faces left out and the loops they bounded in its neighbours dropped: closed, but its volume
    /// the hole's more.
    HoleFilled,
    /// One body left out: a body fewer.
    BodyLeftOut,
    /// A cone made the cylinder of its face's mean radius: off by half the radius it spans.
    ConeToCylinder,
}

impl Damage {
    fn expected(self) -> &'static str {
        match self {
            Damage::PlaneMoved | Damage::RadiusChanged | Damage::ConeToCylinder => "mm off",
            Damage::FaceLeftOut => "open",
            Damage::HoleFilled => "mm3 off",
            Damage::BodyLeftOut => "body count",
        }
    }
}

/// Every group of the painting on `old` put on `new`, as the solid's face is.
fn moved_groups(painted: &mut painting::Painted, old: Surface, new: Surface) {
    for g in &mut painted.groups {
        if g.surface == Some(old) {
            g.surface = Some(new);
        }
    }
}

/// The face's loop vertices.
fn face_points(b: &brep::Brep, f: usize) -> Vec<V3> {
    b.faces[f].loops.iter().flatten().filter_map(|&(e, _)| b.edges.get(e)).flat_map(|e| [b.vertices[e.start], b.vertices[e.end]]).collect()
}

/// The damage done to the solid (and to the painting, so that the facets on a changed face take its new surface);
/// an error where the solid has nothing to do it to.
fn damage(b: &mut brep::Brep, painted: &mut painting::Painted, d: Damage, tol: f64) -> Result<String, String> {
    use brep::FaceSurface as F;
    let faces = b.faces.len();
    match d {
        Damage::PlaneMoved | Damage::FaceLeftOut => {
            // the plane face of the most loop vertices
            let f = (0..faces)
                .filter(|&f| matches!(b.faces[f].fit, Some(Surface::Plane { .. })))
                .max_by_key(|&f| face_points(b, f).len())
                .ok_or("no plane face")?;
            if let Damage::FaceLeftOut = d {
                b.faces.remove(f);
                return Ok(format!("face {f} left out"));
            }
            let (Some(old @ Surface::Plane { origin, normal }), F::Plane { frame }) = (b.faces[f].fit, &mut b.faces[f].surface) else {
                return Err("not a plane".into());
            };
            let by = scale(normal, 2.0 * tol);
            frame.origin = add(frame.origin, by);
            let new = Surface::Plane { origin: add(origin, by), normal };
            b.faces[f].fit = Some(new);
            moved_groups(painted, old, new);
            Ok(format!("plane face {f} moved {:.3e} along its normal", 2.0 * tol))
        }
        Damage::RadiusChanged => {
            let f = (0..faces).find(|&f| matches!(b.faces[f].fit, Some(Surface::Cylinder { .. }))).ok_or("no cylinder face")?;
            let (Some(old @ Surface::Cylinder { axis, point, radius }), F::Cylinder { radius: r, .. }) = (b.faces[f].fit, &mut b.faces[f].surface)
            else {
                return Err("not a cylinder".into());
            };
            *r += 2.0 * tol;
            let new = Surface::Cylinder { axis, point, radius: radius + 2.0 * tol };
            for g in b.faces.iter_mut().filter(|g| g.fit == Some(old)) {
                g.fit = Some(new);
                if let F::Cylinder { radius: r, .. } = &mut g.surface {
                    *r = radius + 2.0 * tol;
                }
            }
            moved_groups(painted, old, new);
            Ok(format!("cylinder of radius {radius:.4} made {:.4}", radius + 2.0 * tol))
        }
        Damage::HoleFilled => {
            // a cylinder whose faces face its axis (material round it), whose edges bound whole loops of other faces
            let holes: Vec<Surface> = (0..faces)
                .filter(|&f| !b.faces[f].same_sense && matches!(b.faces[f].surface, F::Cylinder { .. }))
                .filter_map(|f| b.faces[f].fit)
                .collect();
            for hole in holes {
                let on: Vec<usize> = (0..faces).filter(|&f| b.faces[f].fit == Some(hole)).collect();
                let edges: std::collections::HashSet<usize> = on.iter().flat_map(|&f| b.faces[f].loops.iter().flatten().map(|x| x.0)).collect();
                let rim = |lp: &Vec<(usize, bool)>| lp.iter().all(|x| edges.contains(&x.0));
                let others: Vec<usize> = (0..faces).filter(|f| !on.contains(f)).collect();
                // every edge of the hole's either the hole's own (a seam) or in a whole rim loop of another face, and
                // no face left without a loop
                let in_rims: std::collections::HashSet<usize> =
                    others.iter().flat_map(|&f| b.faces[f].loops.iter().filter(|lp| rim(lp)).flatten().map(|x| x.0)).collect();
                let seams = |e: usize| on.iter().map(|&f| b.faces[f].loops.iter().flatten().filter(|x| x.0 == e).count()).sum::<usize>() == 2;
                let whole = edges.iter().all(|&e| in_rims.contains(&e) || seams(e));
                let emptied = others.iter().any(|&f| !b.faces[f].loops.is_empty() && b.faces[f].loops.iter().all(rim));
                if !whole || emptied || in_rims.is_empty() {
                    continue;
                }
                for &f in &others {
                    b.faces[f].loops.retain(|lp| !rim(lp));
                }
                let mut k = 0;
                b.faces.retain(|_| {
                    k += 1;
                    !on.contains(&(k - 1))
                });
                return Ok(format!("hole of {} faces filled ({hole:?})", on.len()));
            }
            Err("no through hole".into())
        }
        Damage::BodyLeftOut => {
            if b.bodies < 2 {
                return Err("one body".into());
            }
            let last = b.bodies - 1;
            let keep: Vec<usize> = (0..b.shells.len()).filter(|&s| b.shells[s].body != last).collect();
            let new_of: HashMap<usize, usize> = keep.iter().enumerate().map(|(i, &s)| (s, i)).collect();
            b.faces.retain(|f| f.body != last);
            for f in &mut b.faces {
                f.shell = new_of.get(&f.shell).copied().ok_or("a face of no shell kept")?;
            }
            b.shells = keep.iter().map(|&s| b.shells[s]).collect();
            b.bodies -= 1;
            Ok(format!("body {last} left out"))
        }
        Damage::ConeToCylinder => {
            for f in 0..faces {
                let (Some(old @ Surface::Cone { axis, .. }), F::Cone { frame, .. }) = (b.faces[f].fit, &b.faces[f].surface) else { continue };
                let frame = *frame;
                let radial = |p: V3| {
                    let d = sub(p, frame.origin);
                    norm(sub(d, scale(axis, dot(d, axis))))
                };
                let rs: Vec<f64> = face_points(b, f).iter().map(|&p| radial(p)).collect();
                let (lo, hi) = (rs.iter().copied().fold(f64::INFINITY, f64::min), rs.iter().copied().fold(0.0, f64::max));
                if hi - lo < 8.0 * tol {
                    continue;
                }
                let mean = 0.5 * (lo + hi);
                let new = Surface::Cylinder { axis, point: frame.origin, radius: mean };
                b.faces[f].surface = F::Cylinder { frame, radius: mean };
                b.faces[f].fit = Some(new);
                moved_groups(painted, old, new);
                return Ok(format!("cone face {f} (radius {lo:.4} to {hi:.4}) made a cylinder of radius {mean:.4}"));
            }
            Err("no cone face spanning 8 x the tolerance".into())
        }
    }
}

/// A copy of the painting (its groups' fields are all open to it).
fn copied(p: &painting::Painted) -> painting::Painted {
    let groups = p
        .groups
        .iter()
        .map(|g| painting::Group {
            id: g.id,
            tris: g.tris.clone(),
            surface: g.surface,
            patch: g.patch.clone(),
            max_deviation: g.max_deviation,
            tol: g.tol,
        })
        .collect();
    painting::Painted { groups, owner: p.owner.clone(), fills: p.fills, unpainted: p.unpainted }
}

/// Solids that pass, damaged: each damaged one fails, for the reason the damage gives.
#[test]
fn damaged_solids_fail() {
    let parts = ["00004399_000", "00008681_002", "00008339_009", "00005229_053", "00004843_089", "00008736_002"];
    if !cache().join(parts[0]).is_dir() {
        println!("no gallery extracted: not checked");
        return;
    }
    let all_hints = hints::read(&root().join("ci/hints.tsv"));
    let damages = [Damage::PlaneMoved, Damage::RadiusChanged, Damage::FaceLeftOut, Damage::HoleFilled, Damage::BodyLeftOut, Damage::ConeToCylinder];
    let mut done = vec![false; damages.len()];
    let mut table = Vec::new();
    for name in parts {
        let dir = cache().join(name);
        let hint = hints_of(name, &all_hints);
        let orig_text = step::read_original(&dir).unwrap();
        let row = || {
            let mut r = Row::default();
            r.set("part", name.to_string());
            r
        };
        let (mesh, painted, watch) = painted_of(&dir, hint.tol).unwrap();
        let b = brep::build_watched(&mesh, &painted, &watch).unwrap();
        let (on, text) = written(&mesh, &painted, &b);
        let as_built = judge(row(), &mesh, &on, &text, &orig_text, None);
        assert_eq!(as_built.result, "ok", "{name} as built: {:?}", as_built.why);
        let orig = untessellator::step::measure(&untessellator::step::read(&orig_text).unwrap());
        let tol = tolerance(&orig, &mesh, None).1;
        for (k, &d) in damages.iter().enumerate() {
            if done[k] {
                continue;
            }
            let mut painted = copied(&painted);
            let mut b = brep::build_watched(&mesh, &painted, &watch).unwrap();
            let what = match damage(&mut b, &mut painted, d, tol) {
                Ok(w) => w,
                Err(_) => continue,
            };
            let (on, text) = written(&mesh, &painted, &b);
            let r = judge(row(), &mesh, &on, &text, &orig_text, None);
            table.push(format!("{d:?}\t{name}\t{what}\t{}\t{}", r.result, r.why.join(", ")));
            assert_eq!(r.result, "FAIL", "{d:?} on {name} ({what}) passes: {:?}", r.why);
            assert!(r.why.iter().any(|w| w.contains(d.expected())), "{d:?} on {name} ({what}) fails, but not for \"{}\": {:?}", d.expected(), r.why);
            done[k] = true;
        }
    }
    println!("{}", table.join("\n"));
    let missed: Vec<String> = damages.iter().zip(&done).filter(|(_, d)| !**d).map(|(d, _)| format!("{d:?}")).collect();
    assert!(missed.is_empty(), "no part of {parts:?} to do these to: {missed:?}");
}

/// The CPU the read-back costs against the solid's making: for each gallery part (SOLID_COMPARE_PARTS, else all), the
/// calling thread's CPU time for brep::build + step::write, and for step::read + step::measure of the text written.
/// Prints the ten largest meshes' and the worst ratios; writes target/solid-cost.tsv.
#[test]
#[ignore]
fn read_back_cost() {
    let env = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
    let all_hints = hints::read(&root().join("ci/hints.tsv"));
    let mut parts: Vec<String> =
        env("SOLID_COMPARE_PARTS").map(|p| p.split([' ', ',']).filter(|s| !s.is_empty()).map(String::from).collect()).unwrap_or_default();
    if parts.is_empty() {
        parts = std::fs::read_dir(cache()).map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
        parts.retain(|p| step::mesh_path(&cache().join(p)).is_some());
    }
    parts.sort();
    let threads: usize = env("SOLID_COMPARE_J").and_then(|j| j.parse().ok()).unwrap_or(1usize).max(1);
    let next = AtomicUsize::new(0);
    let rows = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(name) = parts.get(i) else { break };
                    let hint = hints_of(name, &all_hints);
                    if hint.skip {
                        continue;
                    }
                    let dir = cache().join(name);
                    let Ok((mesh, painted, watch)) = painted_of(&dir, hint.tol) else { continue };
                    let (text, make) =
                        work::on_one_thread(|| brep::build_watched(&mesh, &painted, &watch).ok().map(|b| untessellator::step::write(&b, "input")));
                    let make = make.seconds;
                    let Some(text) = text else { continue };
                    let (faces, check) = work::on_one_thread(|| {
                        untessellator::step::read(&text)
                            .map(|m| untessellator::step::measure(&m).bodies.iter().map(|b| b.faces.values().sum::<usize>()).sum::<usize>())
                    });
                    let row = (name.clone(), mesh.count, faces.unwrap_or(0), make, check.seconds);
                    println!("{}\t{}\t{}\t{:.4}\t{:.4}", row.0, row.1, row.2, row.3, row.4);
                    rows.lock().unwrap_or_else(|e| e.into_inner()).push(row);
                }
            });
        }
    });
    let mut rows = rows.into_inner().unwrap_or_else(|e| e.into_inner());
    let mut out = String::from("part\tfacets\tfaces\tbuild_write_s\tread_measure_s\n");
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    for r in &rows {
        out.push_str(&format!("{}\t{}\t{}\t{:.4}\t{:.4}\n", r.0, r.1, r.2, r.3, r.4));
    }
    let _ = std::fs::write(root().join("target/solid-cost.tsv"), out);
    rows.sort_by_key(|r| std::cmp::Reverse(r.1));
    println!("ten largest meshes: part, facets, faces, build + write s, read + measure s, ratio");
    for r in rows.iter().take(10) {
        println!("  {} {} {} {:.3} {:.3} {:.3}", r.0, r.1, r.2, r.3, r.4, r.4 / r.3.max(1e-9));
    }
    let (make, check): (f64, f64) = rows.iter().fold((0.0, 0.0), |s, r| (s.0 + r.3, s.1 + r.4));
    rows.sort_by(|a, b| (b.4 / b.3.max(1e-3)).total_cmp(&(a.4 / a.3.max(1e-3))));
    println!("worst ratios (build + write at least 1 ms):");
    for r in rows.iter().take(5) {
        println!("  {} {} {} {:.4} {:.4} {:.3}", r.0, r.1, r.2, r.3, r.4, r.4 / r.3.max(1e-3));
    }
    println!("{} parts: build + write {make:.2} s, read + measure {check:.2} s in all ({:.3})", rows.len(), check / make);
}
