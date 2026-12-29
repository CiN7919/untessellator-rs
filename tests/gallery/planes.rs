//! The plane detection (PD: crates/untessellator-core/src/plane_detection.rs) against the planes of each part's
//! original STEP, the gallery's and the annotated set's: each part's facets labelled with their STEP faces (as in
//! main.rs), its planes detected alone (no painting) as the painting's first stage detects them (every facet but the
//! degenerate, the detection's default settings, at the tolerance its bends show, before the tolerance game), and its STEP planes found
//! counted. A STEP plane is found when one detected plane holds FOUND_SHARE of its facets.
//!
//! Two runs, each writing its report into a file:
//! - `planes_simple`: the ten parts of ci/planes/simple-parts.txt (4 small, 4 medium, 2 large), into
//!   target/planes/simple.txt; ci/check.sh runs it every time (before every commit).
//! - `planes_full`: every gallery and annotated part, into target/planes/full.txt; ci/check.sh runs it with `--group all`
//!   (or `--planes full`).
//!
//! The report: the STEP planes found of all (in all, by group and by set), the planes detected and of those the
//! wrong ones (under RIGHT_SHARE of their facets on the STEP's plane faces), the parts with fewer planes found
//! than their STEP has, and the parts with wrong planes. As in the gallery test, a part with freeform STEP faces runs
//! only with --freeform, and one not annotated (its STEP a mesh) or whose mesh is not of its STEP is listed apart,
//! uncounted; a run fails only when a part cannot be read or labelled otherwise. The time spent (the stage's, and the
//! CPU of each part's detection and of its loading and labelling) is printed, not written: it is the machine's, and a
//! run that changes no plane leaves the report as it is.

use super::*;
use untessellator::plane_detection::Settings as Likeness;
use untessellator::plane_detection::planes;
use untessellator::watch::Watch;

/// A STEP plane is found when one detected plane holds this share of its facets.
const FOUND_SHARE: f64 = 0.9;
/// A detected plane is right when this share of its facets lies on the STEP's plane faces; else it is wrong (mostly
/// on a curved face, a flat band of its facets, or on facets no STEP face holds).
const RIGHT_SHARE: f64 = 0.9;
/// Why a part is left out of the numbers (as the gallery test leaves it out): its STEP has freeform faces (no
/// freeform part runs unless --freeform, UNTESSELLATOR_FREEFORM=1), or none to label (a mesh itself: not annotated),
/// or the mesh is not of its STEP (main.rs's label says so).
const LEFT_FREEFORM: &str = "freeform STEP faces (only with --freeform)";
const LEFT_UNANNOTATED: &str = "not annotated (its STEP a mesh itself, or without faces)";
const NOT_OF_STEP: &str = "the mesh is not of this STEP";

/// A part's group by its triangles (tests/common/groups.rs: small up to 20,000, medium up to 100,000, large above).
const SMALL: u64 = 20_000;
const MEDIUM: u64 = 100_000;

fn group_of(triangles: u64) -> &'static str {
    if triangles <= SMALL {
        "small"
    } else if triangles <= MEDIUM {
        "medium"
    } else {
        "large"
    }
}

/// A part to check: its set ("gallery", "annotated"), id and folder.
struct Part {
    set: &'static str,
    id: String,
    dir: PathBuf,
}

/// One part's planes.
struct Planes {
    group: &'static str,
    /// The STEP's plane faces with facets on them (faces on one plane joined in the mesh count once, as main.rs labels).
    step: usize,
    /// Of those, found by a detected plane.
    found: usize,
    /// Planes detected, and of those wrong (RIGHT_SHARE).
    detected: usize,
    wrong: usize,
    /// CPU seconds: the detection alone, and the part in all (loading, labelling and the detection).
    detection: f64,
    total: f64,
}

/// The sets' folders.
fn sets() -> [(&'static str, PathBuf); 2] {
    [("gallery", GALLERY.dir()), ("annotated", ANNOTATED.dir())]
}

/// One part, on the calling thread.
fn plane_part(dir: &Path, hints: &BTreeMap<String, hints::Hint>) -> Result<Planes, String> {
    let mesh_path = step::mesh_path(dir).ok_or("no input.stl or input.ctm")?;
    let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let (result, total) = work::on_one_thread(|| -> Result<(Planes, work::Spent), String> {
        let mut mesh = Mesh::new(stl::load(&mesh_path)?)?;
        hints::apply(hints, &name, &mut mesh);
        let step = step::parse(&step::read_original(dir)?)?;
        // as the gallery test: a part with freeform STEP faces only with --freeform, an unannotated one never
        if groups::analytic_only() && !groups::all_analytic(&step.face_types) {
            return Err(LEFT_FREEFORM.into());
        }
        let truth = label(&mesh, &step)?;
        if truth.kind.is_empty() {
            return Err(LEFT_UNANNOTATED.into());
        }
        // the bends' tolerance, where no hint set one (without the tolerance game, which paints)
        if mesh.on_rel <= untessellator::measurements::PREFLIGHT_DEV {
            let (_, both) = untessellator::bends::auto_tolerances(&mesh, &Watch::none()).map_err(|e| e.to_string())?;
            if let Some((point, _)) = both {
                mesh.set_tolerance(point)?;
            }
        }
        // the facets the first stage reads: all but the degenerate (no region holds any before it)
        let free: Vec<usize> = (0..mesh.count).filter(|&t| !mesh.degenerate[t]).collect();
        let (detected, detection) = work::on_one_thread(|| planes(&mesh, &free, &Likeness::default(), &Watch::none()));
        let detected = detected.map_err(|e| e.to_string())?;
        // each facet's detected plane
        let mut owner = vec![usize::MAX; mesh.count];
        for (p, plane) in detected.iter().enumerate() {
            for &t in &plane.facets {
                if let Some(o) = owner.get_mut(t) {
                    *o = p;
                }
            }
        }
        let tris_of = regions::face_tris(&truth);
        let (mut step_planes, mut found) = (0, 0);
        for (f, tris) in tris_of.iter().enumerate() {
            if truth.kind[f] != Kind::Plane || tris.is_empty() {
                continue;
            }
            step_planes += 1;
            let mut held: HashMap<usize, usize> = HashMap::default();
            for &t in tris {
                if owner[t] != usize::MAX {
                    *held.entry(owner[t]).or_default() += 1;
                }
            }
            if held.values().any(|&n| n as f64 >= FOUND_SHARE * tris.len() as f64) {
                found += 1;
            }
        }
        // the wrong planes: under RIGHT_SHARE of their facets on a STEP plane face
        let on_plane = |t: usize| truth.label.get(t).and_then(|&f| truth.kind.get(f)) == Some(&Kind::Plane);
        let wrong =
            detected.iter().filter(|p| (p.facets.iter().filter(|&&t| on_plane(t)).count() as f64) < RIGHT_SHARE * p.facets.len() as f64).count();
        let group = group_of(mesh.count as u64);
        Ok((Planes { group, step: step_planes, found, detected: detected.len(), wrong, detection: 0.0, total: 0.0 }, detection))
    });
    let (mut planes, detection) = result?;
    planes.detection = detection.seconds;
    // the detection runs on this thread: its CPU is in the part's
    planes.total = total.seconds;
    Ok(planes)
}

/// Every part of both sets (but those ci/hints.tsv skips), sorted.
fn every_part(hints: &BTreeMap<String, hints::Hint>) -> Vec<Part> {
    let mut parts = Vec::new();
    for (set, dir) in sets() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for e in entries.filter_map(|e| e.ok()) {
            let id = e.file_name().to_string_lossy().into_owned();
            if step::mesh_path(&e.path()).is_some() && !hints::skipped(hints, &id) {
                parts.push(Part { set, id, dir: e.path() });
            }
        }
    }
    parts.sort_by(|a, b| (a.set, &a.id).cmp(&(b.set, &b.id)));
    parts
}

/// The parts ci/planes/simple-parts.txt lists, and those of them not available (no such folder: the annotated set not
/// checked out, the gallery not extracted).
fn simple_parts() -> (Vec<Part>, Vec<String>) {
    let list = std::fs::read_to_string(root().join("ci/planes/simple-parts.txt")).expect("ci/planes/simple-parts.txt");
    let (mut parts, mut missing) = (Vec::new(), Vec::new());
    for line in list.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let mut f = line.split_whitespace();
        let (Some(set), Some(id)) = (f.next(), f.next()) else { panic!("ci/planes/simple-parts.txt: {line}: not <set> <part>") };
        let Some((set, dir)) = sets().into_iter().find(|(s, _)| *s == set) else {
            panic!("ci/planes/simple-parts.txt: {line}: no set {set} (gallery or annotated)")
        };
        let dir = dir.join(id);
        if step::mesh_path(&dir).is_some() {
            parts.push(Part { set, id: id.to_string(), dir });
        } else {
            missing.push(format!("{set} {id}"));
        }
    }
    (parts, missing)
}

/// Checks `parts`, writes the report to target/planes/<name>.txt, and fails when a part could not be read.
fn run_planes(name: &str, about: &str, parts: Vec<Part>, missing: Vec<String>) {
    let started = std::time::Instant::now();
    let hints = hints::read(&root().join("ci/hints.tsv"));
    let key = |p: &Part| format!("{} {}", p.set, p.id);
    let run = |p: &Part| {
        let r = plane_part(&p.dir, &hints);
        eprintln!(
            "  {}: {}",
            key(p),
            match &r {
                Ok(x) => format!("{}/{} STEP planes found, {} detected ({} wrong), {:.2} s", x.found, x.step, x.detected, x.wrong, x.detection),
                Err(e) => format!("failed: {e}"),
            }
        );
        r
    };
    // the small and medium parts on every core, each on a thread of its own; a large part alone (its labelling holds
    // much memory)
    let (large, rest): (Vec<&Part>, Vec<&Part>) =
        parts.iter().partition(|p| step::mesh_path(&p.dir).and_then(|m| groups::triangles(&m)).is_some_and(|t| t > MEDIUM));
    let by_key: BTreeMap<String, &Part> = rest.iter().map(|p| (key(p), *p)).collect();
    let keys: Vec<String> = by_key.keys().cloned().collect();
    let mut results: BTreeMap<String, Result<Planes, String>> = regions::each_part(&keys, |k| run(by_key[k]));
    for p in large {
        results.insert(key(p), run(p));
    }
    let wall = started.elapsed().as_secs_f64();

    // the totals: in all, by group, by set
    #[derive(Default)]
    struct Sum {
        parts: usize,
        step: usize,
        found: usize,
        detected: usize,
        wrong: usize,
        detection: f64,
        total: f64,
    }
    impl Sum {
        fn add(&mut self, p: &Planes) {
            self.parts += 1;
            self.step += p.step;
            self.found += p.found;
            self.detected += p.detected;
            self.wrong += p.wrong;
            self.detection += p.detection;
            self.total += p.total;
        }
        fn line(&self) -> String {
            let share = |a: usize, b: usize| if b > 0 { 100.0 * a as f64 / b as f64 } else { 0.0 };
            format!(
                "{}/{} STEP planes found ({:.1}%), {} planes detected, {} wrong ({:.1}%), {} parts",
                self.found,
                self.step,
                share(self.found, self.step),
                self.detected,
                self.wrong,
                share(self.wrong, self.detected),
                self.parts,
            )
        }
    }
    let mut all = Sum::default();
    let mut by_group: BTreeMap<usize, (&str, Sum)> = BTreeMap::new();
    let mut by_set: BTreeMap<&str, Sum> = BTreeMap::new();
    let mut fewer = Vec::new();
    let mut wrong = Vec::new();
    let mut failed = Vec::new();
    let mut left: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for (k, r) in &results {
        match r {
            Ok(p) => {
                all.add(p);
                let order = ["small", "medium", "large"].iter().position(|g| *g == p.group).unwrap_or(3);
                by_group.entry(order).or_insert_with(|| (p.group, Sum::default())).1.add(p);
                by_set.entry(if k.starts_with("gallery") { "gallery" } else { "annotated" }).or_default().add(p);
                if p.found < p.step {
                    fewer.push(format!("{k}\t{}\t{}/{}\t{}\t{}", p.group, p.found, p.step, p.detected, p.wrong));
                }
                if p.wrong > 0 {
                    wrong.push(format!("{k}\t{}\t{}/{}\t{}/{}", p.group, p.wrong, p.detected, p.found, p.step));
                }
            }
            // left out, as the gallery test leaves it out: freeform, not annotated, or a mesh not of its STEP
            Err(e) if e == LEFT_FREEFORM || e == LEFT_UNANNOTATED => left.entry(e.as_str()).or_default().push(k.clone()),
            Err(e) if e.ends_with(NOT_OF_STEP) => left.entry(NOT_OF_STEP).or_default().push(k.clone()),
            Err(e) => failed.push(format!("{k}: {e}")),
        }
    }
    let mut s = format!(
        "# The plane detection (PD, crates/untessellator-core/src/plane_detection.rs) against the STEP's planes: {about}.\n\
         # Written by tests/gallery/planes.rs ({name}; what the numbers are), run by ci/check.sh. A STEP plane is found when\n\
         # one detected plane holds {:.0}% of its facets; a detected plane is wrong when under {:.0}% of its facets lie on the\n\
         # STEP's plane faces. The times are printed by the run, not kept here.\n",
        FOUND_SHARE * 100.0,
        RIGHT_SHARE * 100.0
    );
    writeln!(s, "all\t{}", all.line()).unwrap();
    for (g, sum) in by_group.values() {
        writeln!(s, "{g}\t{}", sum.line()).unwrap();
    }
    for (set, sum) in &by_set {
        writeln!(s, "{set}\t{}", sum.line()).unwrap();
    }
    println!(
        "time: this stage {wall:.1} s in process (wall, the parts at once), detection {:.2} s CPU, loading and labelling {:.2} s CPU",
        all.detection,
        all.total - all.detection
    );
    writeln!(s, "\n# parts with fewer STEP planes found than the STEP has ({} of {}):", fewer.len(), all.parts).unwrap();
    writeln!(s, "part\tgroup\tfound/STEP planes\tdetected\twrong").unwrap();
    for l in &fewer {
        writeln!(s, "{l}").unwrap();
    }
    writeln!(s, "\n# parts with wrongly detected planes ({} of {}):", wrong.len(), all.parts).unwrap();
    writeln!(s, "part\tgroup\twrong/detected\tfound/STEP planes").unwrap();
    for l in &wrong {
        writeln!(s, "{l}").unwrap();
    }
    if !missing.is_empty() {
        writeln!(s, "\n# not available here (not in the report's numbers):").unwrap();
        for m in &missing {
            writeln!(s, "{m}").unwrap();
        }
    }
    for (why, parts) in &left {
        writeln!(s, "\n# left out, {why} ({} parts, not in the report's numbers):", parts.len()).unwrap();
        for p in parts {
            writeln!(s, "{p}").unwrap();
        }
    }
    if !failed.is_empty() {
        writeln!(s, "\n# failed:").unwrap();
        for f in &failed {
            writeln!(s, "{f}").unwrap();
        }
    }
    let out = root().join(format!("target/planes/{name}.txt"));
    std::fs::create_dir_all(root().join("target/planes")).unwrap();
    std::fs::write(&out, &s).unwrap_or_else(|e| panic!("{}: {e}", out.display()));
    println!("{s}wrote {}", out.display());
    assert!(failed.is_empty(), "{} part(s) could not be read or labelled:\n{}", failed.len(), failed.join("\n"));
}

#[test]
#[ignore = "the plane check: run ci/check.sh"]
fn planes_simple() {
    let (parts, missing) = simple_parts();
    run_planes("simple", "the ten parts of ci/planes/simple-parts.txt", parts, missing);
}

#[test]
#[ignore = "the plane check over every part: run ci/check.sh --group all (or --planes full)"]
fn planes_full() {
    let hints = hints::read(&root().join("ci/hints.tsv"));
    run_planes("full", "every gallery and annotated part", every_part(&hints), Vec::new());
}
