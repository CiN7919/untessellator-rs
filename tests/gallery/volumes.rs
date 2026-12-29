//! The originals' volumes as untessellator measures them from their STEP text alone (step::read, step::measure),
//! against their meshes' (input.stl): they must agree within the mesh's own chord error. That error is bounded by
//! Σ over the facets of area × the facet's distance from its true face's surface (the gallery's labels) at its centre
//! plus at its corners: a facet whose corners lie on a smooth surface strays from it by a quadratic vanishing at the
//! corners, whose mean over the facet is ¾ of its value at the centre, and the corners add what the mesh's own
//! rounding moved them. To it go the mesh's own precision (its corners are known to `rounding`, so area × rounding)
//! and the rounding of the sum itself (ε × Σ|terms| × √n). Facets on no analytic surface (a B-spline face) have no
//! surface to measure against: for them an estimate, not a bound, from how the mesh bends: a chord across a bend of θ
//! (radians) on a surface of radius r is rθ long and strays rθ²/8, so a facet of extent h whose smooth edges (bends
//! under 30°) bend at most θ strays about hθ/8.
//!
//! Run: cargo test --release --test gallery volumes -- --ignored --nocapture (ANNOTATED_PARTS=<folder> adds the
//! annotated set). Writes target/step-volumes.tsv.

use super::*;
use std::sync::atomic::AtomicUsize;

struct Got {
    part: String,
    /// The measured volume, or why not.
    step: Result<f64, String>,
    mesh: f64,
    /// The chord error's bound, with the estimate for facets on no analytic surface, and their area share.
    bound: f64,
    unlabelled: f64,
    /// The most panels one face's integrals took.
    panels: usize,
}

fn one(dir: &Path) -> Result<Got, String> {
    let part = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let text = step::read_original(dir)?;
    let model = untessellator::step::read(&text)?;
    let clock = std::time::Instant::now();
    let ms = untessellator::step::measure(&model);
    if std::env::var_os("VOLUMES_TRACE").is_some() {
        println!("  measured: {} in {:.1} s", dir.display(), clock.elapsed().as_secs_f64());
    }
    let step = if ms.bodies.is_empty() {
        Err("no body".to_string())
    } else if let Some(b) = ms.bodies.iter().find(|b| b.sheet) {
        Err(format!("a sheet body #{}", b.record))
    } else {
        ms.bodies.iter().map(|b| b.volume.clone()).sum::<Result<f64, String>>()
    };
    let mesh = Mesh::new(stl::load(&step::mesh_path(dir).ok_or("no input.stl")?)?)?;
    let p = &mesh.positions;
    let corner = |t: usize, k: usize| [p[9 * t + 3 * k], p[9 * t + 3 * k + 1], p[9 * t + 3 * k + 2]];
    let terms: Vec<f64> = (0..mesh.count).map(|t| dot(corner(t, 0), cross(corner(t, 1), corner(t, 2))) / 6.0).collect();
    let volume: f64 = terms.iter().sum();
    let summed = f64::EPSILON * terms.iter().map(|x| x.abs()).sum::<f64>() * (mesh.count as f64).sqrt();
    let truth = label(&mesh, &step::parse(&text)?)?;
    let (mut bound, mut unlabelled, mut total) = (summed, 0.0, 0.0);
    for t in 0..mesh.count {
        let a = mesh.areas[t];
        total += a;
        bound += a * mesh.rounding;
        match truth.label.get(t).and_then(|&l| truth.surface.get(l)) {
            Some(s) => {
                let corners: f64 = (0..3).map(|k| s.distance(corner(t, k)).abs()).sum::<f64>() / 3.0;
                bound += a * (s.distance(mesh.centroids[t]).abs() + corners);
            }
            None => {
                unlabelled += a;
                let h = (0..3).map(|k| norm(sub(corner(t, k), corner(t, (k + 1) % 3)))).fold(0.0, f64::max);
                let bend = mesh.adjacency[t].iter().map(|e| e.angle).filter(|&g| g < 30.0).fold(0.0, f64::max);
                bound += a * h * bend.to_radians() / 8.0;
            }
        }
    }
    // the mesh in millimetres, as the measure gives the STEP (the labels' surfaces are in millimetres, `unit` mesh
    // units to one)
    let s = 1.0 / truth.unit.ok_or("no unit puts the mesh on the STEP's faces")?;
    let s3 = s * s * s;
    let panels = ms.bodies.iter().map(|b| b.face_panels).max().unwrap_or(0);
    Ok(Got { part, step, mesh: s3 * volume, bound: s3 * bound, unlabelled: if total > 0.0 { unlabelled / total } else { 0.0 }, panels })
}

#[test]
#[ignore]
fn originals_against_their_meshes() {
    let mut dirs: Vec<PathBuf> = Vec::new();
    for root in [cache(), PathBuf::from(std::env::var("ANNOTATED_PARTS").unwrap_or_default())] {
        if let Ok(rd) = std::fs::read_dir(&root) {
            dirs.extend(rd.flatten().map(|e| e.path()).filter(|d| step::mesh_path(d).is_some() && step::read_original(d).is_ok()));
        }
    }
    if let Ok(only) = std::env::var("GALLERY_ONLY") {
        dirs.retain(|d| only.split(',').any(|o| d.to_string_lossy().contains(o)));
    }
    dirs.sort();
    assert!(!dirs.is_empty(), "no gallery extracted (ci/gallery-extract.sh)");
    let next = AtomicUsize::new(0);
    let out = Mutex::new(Vec::new());
    let threads = std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).max(1));
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(d) = dirs.get(i) else { break };
                    if std::env::var_os("VOLUMES_TRACE").is_some() {
                        println!("  start: {}", d.display());
                    }
                    let started = std::time::Instant::now();
                    let got = one(d).map_err(|e| format!("{}: {e}", d.display()));
                    let took = started.elapsed().as_secs_f64();
                    if took > 10.0 {
                        println!("  slow: {} in {took:.0} s", d.display());
                    }
                    out.lock().unwrap_or_else(|e| e.into_inner()).push(got);
                }
            });
        }
    });
    let mut got = out.into_inner().unwrap_or_else(|e| e.into_inner());
    got.sort_by(|a, b| match (a, b) {
        (Ok(a), Ok(b)) => a.part.cmp(&b.part),
        _ => std::cmp::Ordering::Equal,
    });
    let mut tsv = String::from("part\tstep_mm3\tmesh_mm3\tdiff_pct\tbound_mm3\tratio\tunlabelled\twhy\n");
    let (mut measured, mut why): (Vec<&Got>, BTreeMap<String, usize>) = (Vec::new(), BTreeMap::new());
    for g in &got {
        match g {
            Ok(g) => match &g.step {
                Ok(v) => {
                    let ratio = (v - g.mesh).abs() / g.bound.max(1e-12);
                    let _ = writeln!(
                        tsv,
                        "{}\t{v:.9e}\t{:.9e}\t{:.3e}\t{:.3e}\t{ratio:.3}\t{:.3}\t",
                        g.part,
                        g.mesh,
                        100.0 * (v - g.mesh) / g.mesh,
                        g.bound,
                        g.unlabelled
                    );
                    measured.push(g);
                }
                Err(e) => {
                    let _ = writeln!(tsv, "{}\t\t{:.9e}\t\t\t\t\t{e}", g.part, g.mesh);
                    let key = e.split(": ").last().unwrap_or(e).to_string();
                    *why.entry(key).or_default() += 1;
                }
            },
            Err(e) => {
                let _ = writeln!(tsv, "?\t\t\t\t\t\t\t{e}");
                *why.entry(format!("not run: {e}")).or_default() += 1;
            }
        }
    }
    let _ = std::fs::write(root().join("target/step-volumes.tsv"), &tsv);
    let ratio = |g: &Got| (g.step.as_ref().map_or(0.0, |v| (v - g.mesh).abs())) / g.bound.max(1e-12);
    measured.sort_by(|a, b| ratio(b).total_cmp(&ratio(a)));
    println!("{} parts: {} measured, {} not", got.len(), measured.len(), got.len() - measured.len());
    for (k, n) in &why {
        println!("  {n:>4} not measured: {k}");
    }
    if let Some(g) = measured.iter().max_by_key(|g| g.panels) {
        println!("the most panels one face's integrals took: {} ({})", g.panels, g.part);
    }
    println!("worst ten, |V_step − V_mesh| / the mesh's chord error:");
    for g in measured.iter().take(10) {
        let v = g.step.as_ref().map_or(0.0, |v| *v);
        println!(
            "  {:<16} {:>8.3} ({:+.2e} %, bound {:.2e} mm³, {:.1}% on no analytic surface)",
            g.part,
            ratio(g),
            100.0 * (v - g.mesh) / g.mesh,
            g.bound,
            100.0 * g.unlabelled
        );
    }
    // a bound holds only where every facet has its surface; elsewhere part of it is an estimate
    let (over, guessed): (Vec<&Got>, Vec<&Got>) = measured.iter().filter(|g| ratio(g) > 1.0).partition(|g| g.unlabelled == 0.0);
    let names = |v: &[&Got]| v.iter().map(|g| format!("{} ({:.2})", g.part, ratio(g))).collect::<Vec<_>>();
    println!("past their estimate (part of the mesh on no analytic surface): {:?}", names(&guessed));
    assert!(over.is_empty(), "past their mesh's chord error: {:?}", names(&over));
}
