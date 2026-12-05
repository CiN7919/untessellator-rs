//! The votes' quality (crates/untessellator-core/src/vote.rs; experimental): the surfaces the facets vote for,
//! nothing painted, scored against each gallery part's original STEP faces (labelled as in main.rs). Run it with
//! `ci/vote-check.sh`, against ci/vote/gallery-baseline.tsv; not part of ci/check.sh or ci/deep-check.sh.
//!
//! Per part:
//! - `faces`, `<kind>_faces`: the true faces, all and by kind (the STEP's; a change means the labelling changed).
//! - `recalled`, `<kind>_recalled`: the faces a vote recalls: a vote of the face's kind holding RECALL_SHARE of its
//!   triangles (all three corners within the tolerance); `recalled_area`: their share of the labelled area.
//! - `partition`: the share of the labelled area whose facet the competition gave to a vote recalling its true face:
//!   what a solid built straight from the votes would get right.
//! - `noise`: votes at least scaffold::THRESHOLD certain that recall no face; `votes`, `certain`: all votes and those.
//! - `radius_err`: the largest radius error (cylinder, sphere, torus tube and ring) of a recalled face against its
//!   STEP surface, in tolerances; `axis_err`: the largest axis error (cylinder, cone, torus), in degrees; `angle_err`:
//!   the largest cone half-angle error, in degrees.
//!
//! Anything worse than the baseline fails: fewer faces recalled (in all or of a kind), less area recalled or
//! partitioned, more noise, a parameter error more than ERR_FACTOR times its baseline and above its floor, a changed
//! face count; and a part slower than its recorded time (tests/common/timing.rs; ci/vote/gallery-timing.tsv).
//! Regenerate only for an intended change: `ci/vote-check.sh --update`.

use super::*;
use untessellator::vote::{Vote, surfaces};

use untessellator::watch::Watch;

/// A vote recalls a true face when it holds this share of the face's triangles.
const RECALL_SHARE: f64 = 0.9;
/// A parameter error is worse when it grows past this factor of its baseline and its floor.
const ERR_FACTOR: f64 = 2.0;
const RADIUS_FLOOR: f64 = 0.1;
const DEGREE_FLOOR: f64 = 0.01;

const KINDS: [(Kind, &str); 5] =
    [(Kind::Plane, "plane"), (Kind::Cylinder, "cylinder"), (Kind::Cone, "cone"), (Kind::Sphere, "sphere"), (Kind::Torus, "torus")];

const COLUMNS: [&str; 24] = [
    "triangles",
    "faces",
    "recalled",
    "recalled_area",
    "partition",
    "votes",
    "certain",
    "noise",
    "plane_faces",
    "plane_recalled",
    "cylinder_faces",
    "cylinder_recalled",
    "cone_faces",
    "cone_recalled",
    "sphere_faces",
    "sphere_recalled",
    "torus_faces",
    "torus_recalled",
    "radius_err",
    "axis_err",
    "angle_err",
    "tol_rel",
    "labelled",
    "seconds",
];

/// The columns that are not compared: the time (checked against the timing file) and what only describes the part.
const NOT_COMPARED: [&str; 3] = ["seconds", "triangles", "tol_rel"];

fn vote_baseline_path() -> PathBuf {
    root().join("ci/vote/gallery-baseline.tsv")
}

fn vote_timing_path() -> PathBuf {
    root().join("ci/vote/gallery-timing.tsv")
}

/// The axis of a rotational surface (None for a plane or a sphere).
fn axis(s: &Surface) -> Option<V3> {
    match *s {
        Surface::Cylinder { axis, .. } | Surface::Cone { axis, .. } | Surface::Torus { axis, .. } => Some(axis),
        _ => None,
    }
}

/// The radius errors (cylinder, sphere: radius; torus: tube and ring) between two surfaces of one kind.
fn radius_errors(a: &Surface, b: &Surface) -> Vec<f64> {
    match (*a, *b) {
        (Surface::Cylinder { radius: r, .. }, Surface::Cylinder { radius: q, .. }) => vec![(r - q).abs()],
        (Surface::Sphere { radius: r, .. }, Surface::Sphere { radius: q, .. }) => vec![(r - q).abs()],
        (Surface::Torus { major: m, minor: n, .. }, Surface::Torus { major: p, minor: q, .. }) => vec![(m - p).abs(), (n - q).abs()],
        _ => Vec::new(),
    }
}

/// How a set of surfaces (each with the facets it holds and its certainty) recalls a part's true faces: per face,
/// the surfaces that recall it; per surface, whether it recalls one. `own`: each surface's own tolerance (model units,
/// a vote's `tol`), when it has one; a face's triangles are held within it, or within the part's when larger.
struct Matched {
    by_face: Vec<Vec<usize>>,
    real: Vec<bool>,
}

fn matched(mesh: &Mesh, truth: &Truth, tris_of: &[Vec<usize>], helpers: &[(Surface, Vec<usize>, f64)], own: &[f64]) -> Matched {
    let part = (ON_FACE * mesh.diagonal).max(mesh.exact());
    let mut by_face = vec![Vec::new(); truth.kind.len()];
    let mut real = vec![false; helpers.len()];
    for (h, (s, support, _)) in helpers.iter().enumerate() {
        let tol = own.get(h).map_or(part, |&o| o.max(part));
        let holds = |s: &Surface, t: usize| (0..3).all(|c| s.distance(mesh.corner(t, c)).abs() <= tol);
        let mut faces: Vec<usize> = support.iter().map(|&t| truth.label[t]).filter(|&f| f != usize::MAX).collect();
        faces.sort_unstable();
        faces.dedup();
        for f in faces {
            let n = tris_of[f].iter().filter(|&&t| holds(s, t)).count();
            if s.kind() == truth.kind[f] && n as f64 >= RECALL_SHARE * tris_of[f].len() as f64 {
                by_face[f].push(h);
                real[h] = true;
            }
        }
    }
    Matched { by_face, real }
}

/// Each true face's triangles.
fn face_tris(truth: &Truth) -> Vec<Vec<usize>> {
    let mut tris_of: Vec<Vec<usize>> = vec![Vec::new(); truth.kind.len()];
    for (t, &f) in truth.label.iter().enumerate() {
        if let Some(f) = tris_of.get_mut(f) {
            f.push(t);
        }
    }
    tris_of
}

/// One part's row.
fn score_votes(mesh: &Mesh, truth: &Truth, votes: &[Vote]) -> Row {
    let threshold = untessellator::scaffold::THRESHOLD;
    let tol = mesh.exact();
    let helpers: Vec<(Surface, Vec<usize>, f64)> = votes.iter().map(|v| (v.surface, v.support.clone(), v.certainty())).collect();
    let tris_of = face_tris(truth);
    let own: Vec<f64> = votes.iter().map(|v| v.tol).collect();
    let m = matched(mesh, truth, &tris_of, &helpers, &own);
    let area = |tris: &[usize]| tris.iter().map(|&t| mesh.areas[t]).sum::<f64>();
    let labelled: f64 = tris_of.iter().map(|t| area(t)).sum();
    let mut row = Row::new();
    row.insert("triangles", mesh.count as f64);
    row.insert("faces", truth.kind.len() as f64);
    row.insert("labelled", if truth.kind.is_empty() { 0.0 } else { 1.0 });
    row.insert("tol_rel", mesh.on_rel);
    let recalled: Vec<bool> = m.by_face.iter().map(|v| !v.is_empty()).collect();
    row.insert("recalled", recalled.iter().filter(|&&r| r).count() as f64);
    let recalled_area: f64 = tris_of.iter().zip(&recalled).filter(|(_, r)| **r).map(|(t, _)| area(t)).sum();
    row.insert("recalled_area", if labelled > 0.0 { recalled_area / labelled } else { 0.0 });
    for (kind, name) in KINDS {
        let of_kind: Vec<usize> = (0..truth.kind.len()).filter(|&f| truth.kind[f] == kind).collect();
        row.insert(*COLUMNS.iter().find(|c| **c == format!("{name}_faces")).unwrap(), of_kind.len() as f64);
        row.insert(*COLUMNS.iter().find(|c| **c == format!("{name}_recalled")).unwrap(), of_kind.iter().filter(|&&f| recalled[f]).count() as f64);
    }
    // the partition: each facet's vote after the competition (their supports are apart)
    let mut owner = vec![usize::MAX; mesh.count];
    for (h, (_, support, _)) in helpers.iter().enumerate() {
        for &t in support {
            owner[t] = h;
        }
    }
    let right: f64 = (0..mesh.count)
        .filter(|&t| truth.label[t] != usize::MAX && owner[t] != usize::MAX && m.by_face[truth.label[t]].contains(&owner[t]))
        .map(|t| mesh.areas[t])
        .sum();
    row.insert("partition", if labelled > 0.0 { right / labelled } else { 0.0 });
    let certain: Vec<usize> = (0..helpers.len()).filter(|&h| helpers[h].2 >= threshold).collect();
    row.insert("votes", helpers.len() as f64);
    row.insert("certain", certain.len() as f64);
    row.insert("noise", certain.iter().filter(|&&h| !m.real[h]).count() as f64);
    // parameter errors of the recalled faces against their STEP surfaces
    let (mut radius_err, mut axis_err, mut angle_err) = (0.0f64, 0.0f64, 0.0f64);
    for (f, hs) in m.by_face.iter().enumerate() {
        let t = truth.surface[f];
        for &h in hs {
            let s = helpers[h].0;
            for e in radius_errors(&s, &t) {
                radius_err = radius_err.max(e / tol);
            }
            if let (Some(a), Some(b)) = (axis(&s), axis(&t)) {
                axis_err = axis_err.max(dot(a, b).abs().min(1.0).acos().to_degrees());
            }
            if let (Surface::Cone { half_angle: x, .. }, Surface::Cone { half_angle: y, .. }) = (s, t) {
                angle_err = angle_err.max((x - y).abs().to_degrees());
            }
        }
    }
    row.insert("radius_err", radius_err);
    row.insert("axis_err", axis_err);
    row.insert("angle_err", angle_err);
    row
}

/// The part's votes and their scores, at the default tolerance (or the part's tol= hint): each vote widens its own.
fn vote_part(dir: &Path, hints: &BTreeMap<String, hints::Hint>) -> Result<(Row, f64), String> {
    let mut mesh = Mesh::new(stl::load(&step::mesh_path(dir).ok_or("no input.stl or input.ctm")?)?)?;
    let name = dir.file_name().unwrap().to_string_lossy();
    hints::apply(hints, &name, &mut mesh);
    let text = step::read_original(dir)?;
    let truth = label(&mesh, &step::parse(&text)?)?;
    let (votes, seconds) = timing::on_one_thread(|| surfaces(&mesh, &Watch::none()));
    let votes = votes.map_err(|e| e.to_string())?;
    // VOTE_PAGES=<dir>: each part's page, the votes' painting with the votes as helpers, each saying which true face
    // it recalls, beside the CAD view
    if let Some(pages) = std::env::var_os("VOTE_PAGES") {
        let painted = untessellator::vote::painted(&mesh, &votes, &Watch::none()).unwrap();
        let dev = untessellator::deviation::measure(&mesh, &painted, &untessellator::watch::Watch::none());
        let helpers: Vec<(Surface, Vec<usize>, f64)> = votes.iter().map(|v| (v.surface, v.support.clone(), v.certainty())).collect();
        let tris_of = face_tris(&truth);
        let own: Vec<f64> = votes.iter().map(|v| v.tol).collect();
        let m = matched(&mesh, &truth, &tris_of, &helpers, &own);
        let mut notes: Vec<Vec<String>> = vec![Vec::new(); votes.len()];
        for (f, hs) in m.by_face.iter().enumerate() {
            for &h in hs {
                notes[h].push(format!("recalls true face {f} ({:?}, {} facets)", truth.kind[f], tris_of[f].len()));
            }
        }
        for (h, n) in notes.iter_mut().enumerate() {
            if n.is_empty() {
                n.push(
                    if helpers[h].2 >= untessellator::scaffold::THRESHOLD {
                        "NOISE: recalls no true face"
                    } else {
                        "recalls no true face (uncertain)"
                    }
                    .into(),
                );
            }
        }
        let scaffold = untessellator::scaffold_viewer::votes_scaffold(&mesh, &painted, &votes, &notes);
        write_page(Path::new(&pages), &name, &mesh, &painted, Some(&scaffold), &dev, &truth, &text)?;
    }
    let mut row = score_votes(&mesh, &truth, &votes);
    row.insert("seconds", seconds);
    Ok((row, seconds))
}

fn vote_table(rows: &BTreeMap<String, Result<Row, String>>) -> String {
    let mut s = String::from(
        "# The votes' quality per gallery part (tests/gallery/votes.rs: what the columns are). Regenerate only for an\n\
         # intended change: ci/vote-check.sh --update\n",
    );
    s.push_str("part");
    for c in COLUMNS.iter().filter(|c| **c != "seconds") {
        write!(s, "\t{c}").unwrap();
    }
    s.push('\n');
    for (name, r) in rows {
        let Ok(row) = r else { continue };
        s.push_str(name);
        for c in COLUMNS.iter().filter(|c| **c != "seconds") {
            write!(s, "\t{:e}", row.get(c).copied().unwrap_or(f64::NAN)).unwrap();
        }
        s.push('\n');
    }
    s
}

fn read_vote_baseline() -> BTreeMap<String, Row> {
    let Ok(text) = std::fs::read_to_string(vote_baseline_path()) else {
        return BTreeMap::new();
    };
    let mut lines = text.lines().filter(|l| !l.starts_with('#'));
    let Some(header) = lines.next() else { return BTreeMap::new() };
    let cols: Vec<&str> = header.split('\t').skip(1).collect();
    lines
        .filter_map(|l| {
            let mut f = l.split('\t');
            let name = f.next()?.to_string();
            let row: Row = cols.iter().zip(f).filter_map(|(c, v)| Some((*COLUMNS.iter().find(|k| *k == c)?, v.parse().ok()?))).collect();
            Some((name, row))
        })
        .collect()
}

fn compare_votes(name: &str, base: &Row, cur: &Row, worse: &mut Vec<String>, notes: &mut Vec<String>) {
    for c in COLUMNS.iter().filter(|c| !NOT_COMPARED.contains(c)) {
        let (Some(&b), Some(&v)) = (base.get(c), cur.get(c)) else { continue };
        if b == v || (b.is_nan() && v.is_nan()) {
            continue;
        }
        let line = format!("{name}: {c} {b} -> {v}");
        let bad = match *c {
            "faces" | "labelled" => true,
            c if c.ends_with("_faces") => true,
            c if c == "recalled" || c.ends_with("_recalled") => v < b,
            "recalled_area" | "partition" => v < b - SHARE_SLACK,
            "noise" => v > b,
            "radius_err" => v > ERR_FACTOR * b && v > RADIUS_FLOOR,
            "axis_err" | "angle_err" => v > ERR_FACTOR * b && v > DEGREE_FLOOR,
            _ => false,
        };
        if bad { worse.push(line) } else { notes.push(line) }
    }
}

fn gallery_parts(only: Option<&str>, hints: &BTreeMap<String, hints::Hint>) -> Vec<String> {
    let dir = cache();
    let mut parts: Vec<String> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e} (run ci/gallery-extract.sh)", dir.display()))
        .filter_map(|d| d.ok())
        .filter(|d| step::mesh_path(&d.path()).is_some())
        .map(|d| d.file_name().to_string_lossy().into_owned())
        .filter(|n| only.is_none_or(|o| o.split(',').any(|o| n.contains(o))))
        .filter(|n| !hints::skipped(hints, n))
        .collect();
    parts.sort();
    parts
}

/// Runs `work` on every part, on every core, each part on a thread of its own (its CPU time its own).
fn each_part<T: Send>(parts: &[String], work: impl Fn(&str) -> T + Sync) -> BTreeMap<String, T> {
    let next = AtomicUsize::new(0);
    let results = Mutex::new(BTreeMap::new());
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, parts.len().max(1));
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(name) = parts.get(i) else { break };
                    let r = work(name);
                    results.lock().unwrap().insert(name.clone(), r);
                }
            });
        }
    });
    results.into_inner().unwrap()
}

#[test]
#[ignore = "the votes' check: run ci/vote-check.sh"]
fn votes_against_the_baseline() {
    let only = std::env::var("GALLERY_ONLY").ok();
    let hints = hints::read(&root().join("ci/hints.tsv"));
    let parts = gallery_parts(only.as_deref(), &hints);
    assert!(!parts.is_empty(), "no parts in {} (run ci/gallery-extract.sh)", cache().display());
    let recorded = timing::read(&vote_timing_path());
    let updating = std::env::var_os("UPDATE_BASELINE").is_some();
    let dir = cache();
    let started = std::time::Instant::now();
    let results = each_part(&parts, |name| {
        let watchdog = timing::Watchdog::start(name, recorded.get(name).copied());
        let r = vote_part(&dir.join(name), &hints);
        drop(watchdog);
        r
    });
    let times: BTreeMap<String, f64> = results.iter().filter_map(|(n, r)| r.as_ref().ok().map(|(_, t)| (n.clone(), *t))).collect();
    let results: BTreeMap<String, Result<Row, String>> = results.into_iter().map(|(n, r)| (n, r.map(|(row, _)| row))).collect();

    let ok: Vec<&Row> = results.values().filter_map(|r| r.as_ref().ok()).filter(|r| r["labelled"] > 0.0).collect();
    let sum = |k: &str| ok.iter().map(|r| r[k]).sum::<f64>();
    let mean = |k: &str| 100.0 * sum(k) / ok.len().max(1) as f64;
    println!(
        "\n{} parts in {:.0} s, {} annotated: {} of {} faces recalled ({:.1}%), area recalled {:.1}%, partitioned {:.1}% \
         (means over parts), noise {}, {:.1} s CPU",
        results.len(),
        started.elapsed().as_secs_f64(),
        ok.len(),
        sum("recalled"),
        sum("faces"),
        100.0 * sum("recalled") / sum("faces").max(1.0),
        mean("recalled_area"),
        mean("partition"),
        sum("noise"),
        times.values().sum::<f64>()
    );
    for (_, name) in KINDS {
        let (f, r) = (sum(&format!("{name}_faces")), sum(&format!("{name}_recalled")));
        println!("  {name:<9} {r:>6} of {f:>6} recalled ({:.1}%)", 100.0 * r / f.max(1.0));
    }
    let report = root().join("target/vote-report.tsv");
    let _ = std::fs::write(&report, vote_table(&results));
    println!("this run: {}", report.display());

    let errors: Vec<String> = results.iter().filter_map(|(n, r)| r.as_ref().err().map(|e| format!("{n}: {e}"))).collect();
    let (slow, time_notes) = if only.is_none() && !timing::updating() {
        timing::compare("votes", &recorded, &times)
    } else {
        let (w, n) = timing::compare("votes subset", &recorded, &times);
        (w.into_iter().filter(|x| !x.starts_with("votes subset")).collect(), n)
    };
    if timing::updating() && only.is_none() {
        timing::write(&vote_timing_path(), &times);
        println!("wrote {}", vote_timing_path().display());
    }
    if updating {
        assert!(only.is_none(), "not writing a baseline from a GALLERY_ONLY run");
        assert!(errors.is_empty(), "parts failed, not writing a baseline:\n{}", errors.join("\n"));
        std::fs::write(vote_baseline_path(), vote_table(&results)).unwrap();
        println!("wrote {}", vote_baseline_path().display());
        return;
    }
    let base = read_vote_baseline();
    let (mut worse, mut notes) = (errors, time_notes);
    worse.extend(slow);
    for (name, r) in &results {
        let Ok(row) = r else { continue };
        match base.get(name) {
            Some(b) => compare_votes(name, b, row, &mut worse, &mut notes),
            None => worse.push(format!("{name}: not in the baseline")),
        }
    }
    if only.is_none() {
        for name in base.keys().filter(|n| !results.contains_key(*n) && !hints::skipped(&hints, n)) {
            worse.push(format!("{name}: in the baseline but not in the gallery"));
        }
    }
    if !notes.is_empty() {
        println!("\n{} change(s), not worse:\n  {}", notes.len(), notes.join("\n  "));
    }
    assert!(
        worse.is_empty(),
        "\n{} regression(s) against ci/vote/gallery-baseline.tsv:\n  {}\nIf the change is intended, regenerate with \
         ci/vote-check.sh --update and commit the baseline diff.\n",
        worse.len(),
        worse.join("\n  ")
    );
}

/// The tolerances (x the diagonal) the sweep votes each part at, beside the recorded one and the truth's.
const SWEEP: [f64; 8] = [1e-5, 1.5e-5, 2e-5, 3e-5, 5e-5, 1e-4, 2e-4, 5e-4];

/// Whether the votes' tolerance is right, against the STEP: each annotated part's real precision (each facet's
/// distance to the nearest of its STEP's surfaces, the 99.9th percentile over the facets within 1e-3 x the diagonal
/// of one: farther ones lie on freeform faces), and its votes' painting scored at each tolerance of SWEEP, at the one
/// recorded in the vote baseline, and just above the real precision. Writes
/// target/vote-tolerance.tsv: `cargo test --release --test gallery -- --ignored --nocapture
/// votes::votes_tolerance_sweep` (GALLERY_ONLY as above).
#[test]
#[ignore = "a measure: the votes' tolerance against the STEP"]
fn votes_tolerance_sweep() {
    let only = std::env::var("GALLERY_ONLY").ok();
    let hints = hints::read(&root().join("ci/hints.tsv"));
    let parts = gallery_parts(only.as_deref(), &hints);
    let recorded = hints::recorded_tolerances(&vote_baseline_path());
    let dir = cache();
    // per part: real precision (rel), recorded tol, truth tol, then (tol, whole, counts) at each
    type Sweep = (f64, f64, f64, Vec<(f64, f64, f64)>);
    let results = each_part(&parts, |name| -> Option<Sweep> {
        let part = dir.join(name);
        let mut mesh = stl::load(&step::mesh_path(&part)?).and_then(Mesh::new).ok()?;
        hints::apply(&hints, name, &mut mesh);
        let text = step::read_original(&part).ok()?;
        let truth = step::parse(&text).and_then(|s| label(&mesh, &s)).ok()?;
        if truth.kind.is_empty() {
            return None;
        }
        let d = mesh.diagonal;
        let mut off: Vec<f64> = (0..mesh.count)
            .filter(|&t| !mesh.degenerate[t])
            .filter_map(|t| {
                let far = truth
                    .all
                    .iter()
                    .map(|s| (0..3).map(|c| s.distance(mesh.corner(t, c)).abs()).fold(0.0f64, f64::max))
                    .fold(f64::INFINITY, f64::min);
                (far <= 1e-3 * d).then_some(far / d)
            })
            .collect();
        off.sort_by(f64::total_cmp);
        let precision = off.get((off.len() as f64 * 0.999) as usize).or(off.last()).copied().unwrap_or(0.0);
        let chosen = recorded.get(name).copied().unwrap_or(mesh.on_rel);
        let truth_tol = (1.05 * precision).max(1e-5);
        let mut at = Vec::new();
        for r in SWEEP.iter().copied().chain([chosen, truth_tol]) {
            mesh.on_rel = r;
            let votes = surfaces(&mesh, &Watch::none()).ok()?;
            let painted = untessellator::vote::painted(&mesh, &votes, &Watch::none()).unwrap();
            let row = score(&mesh, &painted, &truth);
            at.push((r, row["whole"], row["counts"]));
        }
        Some((precision, chosen, truth_tol, at))
    });
    let mut tsv = String::from("part\tprecision\tchosen\tbest_whole\tchosen_whole\ttruth_tol_whole");
    for r in SWEEP {
        write!(tsv, "\t{r:.1e}").unwrap();
    }
    tsv.push('\n');
    let n = SWEEP.len();
    let (mut parts_n, mut sum_chosen, mut sum_truth, mut sum_best, mut sum_default) = (0, 0.0, 0.0, 0.0, 0.0);
    let (mut ff_chosen, mut ff_truth, mut ff_best) = (0.0, 0.0, 0.0);
    let (mut tight, mut loose, mut beaten) = (Vec::new(), Vec::new(), Vec::new());
    for (name, (precision, chosen, _truth_tol, at)) in results.iter().filter_map(|(n, r)| r.as_ref().map(|r| (n, r))) {
        parts_n += 1;
        let best = at.iter().map(|a| a.1).fold(0.0f64, f64::max);
        let best_ff = at.iter().map(|a| a.2).fold(0.0f64, f64::max);
        let (c, t) = (at[n], at[n + 1]);
        sum_chosen += c.1;
        sum_truth += t.1;
        sum_best += best;
        sum_default += at[0].1;
        ff_chosen += c.2;
        ff_truth += t.2;
        ff_best += best_ff;
        if *chosen < 0.95 * precision {
            tight.push(format!("{name} ({chosen:.1e} < {precision:.1e})"));
        }
        if *chosen > 3.0 * precision.max(1e-5) {
            loose.push(format!("{name} ({chosen:.1e} > 3 x {precision:.1e})"));
        }
        if best > c.1 {
            let at_best: Vec<String> = at[..n].iter().filter(|a| a.1 == best).map(|a| format!("{:.1e}", a.0)).collect();
            beaten.push(format!("{name}: {} -> {best} at {}", c.1, at_best.join(", ")));
        }
        write!(tsv, "{name}\t{precision:.3e}\t{chosen:.3e}\t{best}\t{}\t{}", c.1, t.1).unwrap();
        for a in &at[..n] {
            write!(tsv, "\t{}", a.1).unwrap();
        }
        tsv.push('\n');
    }
    std::fs::write(root().join("target/vote-tolerance.tsv"), tsv).unwrap();
    println!("\n{parts_n} annotated parts; faces whole (parts face for face):");
    println!("  default 1e-5:          {sum_default}");
    println!("  recorded in the baseline: {sum_chosen} ({ff_chosen})");
    println!("  just above the truth:  {sum_truth} ({ff_truth})");
    println!("  best of all per part:  {sum_best} ({ff_best})");
    println!("recorded under the real precision: {}", tight.len());
    for l in &tight {
        println!("  {l}");
    }
    println!("recorded over 3x the real precision: {}", loose.len());
    for l in &loose {
        println!("  {l}");
    }
    println!("another tolerance gives more faces whole: {}", beaten.len());
    for l in &beaten {
        println!("  {l}");
    }
}
