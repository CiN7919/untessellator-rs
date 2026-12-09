//! untessellator: paint an STL (or OpenCTM) mesh into face groups by the surfaces its facets lie on, each on an analytic surface.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;
use untessellator::scaffold::Trace;
use untessellator::solidcraft::bodies;
use untessellator::watch::{Error, Progress, Stage, Watch, default_quota};
use untessellator::{export, measurements, mesh::Mesh, painting, scaffold_viewer, solidcraft, stl};

/// SIGINT, SIGTERM and SIGHUP received: the first cancels the painting (it stops at its next check and the run ends
/// with CANCELLED), a second ends the process at once.
static SIGNALS: AtomicUsize = AtomicUsize::new(0);
const CANCELLED: u8 = 130;
/// The painting held more memory than its quota: try again with a larger --memory, or a mesh of fewer triangles.
const OVER_QUOTA: u8 = 3;

const USAGE: &str = "\
Usage: untessellator <input.stl|.ctm> [-o <dir>] [--tol <mm>] [--memory <MB>] [--solid] [--threads <n>] [--scaffold] [--passes <n>] [--face-tol <mm>] [--tol-rounds <n>] [--no-similarity] [--no-html] [-q]

Paints the mesh into face groups by the surfaces its facets lie on (planes, cylinders, cones, spheres, tori;
the rest no surface), each region holding its facets within a tolerance of its own, up to 2.5x --tol,
and writes:
  <dir>/<name>.glb    the part, one coloured node per face group (any glTF viewer)
  <dir>/<name>.json   every group's type, surface parameters and fit quality
  <dir>/<name>.html   a self-contained viewer of both, with the construction geometry (open it in a browser)

Exit codes: 0 done, 1 failed, 2 bad arguments, 3 over the memory quota, 130 cancelled.

Options:
  -o, --out <dir>   where to write (default: the input's directory)
  --tol <mm>        how far a vertex may be from its surface for the group to be exact (on its surface); default
                    1e-5 x the part's diagonal. Raise it for a part whose mesh is known to be that coarse: groups
                    within it join, and are counted on their surface. At most 1e-2 x the diagonal; past 1e-3
                    (a scan, a very coarse mesh) a group is likely wrong only past twice the tolerance.
  --memory <MB>     stop, with exit code 3, once the painting holds more than this much memory (as it counts its
                    own structures: the mesh, the sketch, the regions, the painting); default 64 MB + 16 KB a
                    triangle. The memory grows with the triangles, not the tolerance: try again with a
                    larger --memory, or a mesh of fewer triangles
  --solid           also write <dir>/<name>.step, the part as a solid: each group on its surface a face, its edges
                    where the surfaces meet (facets with no trusted surface stay planar facets), and, when
                    solidcraft-cli is found (on the PATH, or $SOLIDCRAFT_CLI), build it there into <dir>/<name>.sc
                    and report the solid. A mesh that is no solid (open, not manifold, a body enclosing no
                    volume) is refused first, before painting, its defects counted, and nothing is written
  --threads <n>     paint on n threads (default: $RAYON_NUM_THREADS, else every core); the result is the same
  --scaffold        paint with the sketch: each scaffold face plane set aside as a region of its own, walls for
                    the fill, and its axes, profiles and fillet strips seeding regions (by default no sketch: every
                    region explored from the facets alone)
  --passes <n>      at most n regions passes: the first fill, then passes reclaiming neighbours while one makes
                    the outlines shorter or the deviation lower (default 8; 1: the fill alone)
  --tol-rounds <n>  at most n rounds of the tolerance game, before the painting: trial regions seeded at the
                    tolerances and at 1.5x both, both kept 1.5x wider while that lets most of them hold 10% more
                    area (default 20; 0: no game, the tolerances as given; none with --tol)
  --no-similarity   no first stage from the facets' likeness (by default: the planes among the facets and the
                    fills of alike facets, each on the simplest primitive holding it, straight to the reclaiming
                    passes, no tolerance game); instead the tolerance game, then the regions explored and filled
  --face-tol <mm>   the face tolerance: how far a facet's edges' midpoints may lie from the surface holding it
                    (default: each edge by its own sag as a chord of the surface, 1.5x, past the region's tolerance;
                    never under a region's own tolerance); a chord of a curved surface sags
                    off it at its midpoints. A region with a facet past it is taken apart and repainted
  --no-html         skip the HTML viewer
  -q, --quiet       no progress or summary on stderr
";

fn main() -> ExitCode {
    // --opt=value as --opt value
    let args: Vec<String> = std::env::args()
        .skip(1)
        .flat_map(|a| match a.strip_prefix("--").and_then(|r| r.split_once('=')) {
            Some((k, v)) => vec![format!("--{k}"), v.to_string()],
            None => vec![a],
        })
        .collect();
    let (mut input, mut out_dir, mut html, mut quiet, mut solid) = (None::<PathBuf>, None::<PathBuf>, true, false, false);
    let mut tol: Option<f64> = None;
    let mut threads: Option<usize> = None;
    let mut memory: Option<usize> = None;
    let mut settings = painting::Settings::default();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => {
                print!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            "-o" | "--out" => {
                i += 1;
                let Some(d) = args.get(i) else {
                    eprint!("-o needs a directory\n\n{USAGE}");
                    return ExitCode::from(2);
                };
                out_dir = Some(PathBuf::from(d));
            }
            "--tol" => {
                i += 1;
                match args.get(i).and_then(|v| v.parse::<f64>().ok()) {
                    Some(v) if v > 0.0 => tol = Some(v),
                    _ => {
                        eprint!("--tol needs a positive length in model units\n\n{USAGE}");
                        return ExitCode::from(2);
                    }
                }
            }
            "--memory" => {
                i += 1;
                match args.get(i).and_then(|v| v.parse::<f64>().ok()) {
                    Some(v) if v > 0.0 && v.is_finite() => memory = Some((v * 1e6) as usize),
                    _ => {
                        eprint!("--memory needs a positive size in MB\n\n{USAGE}");
                        return ExitCode::from(2);
                    }
                }
            }
            "--threads" => {
                i += 1;
                match args.get(i).and_then(|v| v.parse::<usize>().ok()) {
                    Some(n) if n > 0 => threads = Some(n),
                    _ => {
                        eprint!("--threads needs a positive whole number\n\n{USAGE}");
                        return ExitCode::from(2);
                    }
                }
            }
            "--no-html" => html = false,
            "--solid" => solid = true,
            "--scaffold" => settings.scaffold = true,
            "--no-similarity" => settings.similarity = false,
            "--passes" => {
                i += 1;
                match args.get(i).and_then(|v| v.parse::<usize>().ok()) {
                    Some(n) if n > 0 => settings.passes = n,
                    _ => {
                        eprint!("--passes needs a positive whole number\n\n{USAGE}");
                        return ExitCode::from(2);
                    }
                }
            }
            "--tol-rounds" => {
                i += 1;
                match args.get(i).and_then(|v| v.parse::<usize>().ok()) {
                    Some(n) => settings.tol_rounds = n,
                    None => {
                        eprint!("--tol-rounds needs a whole number (0: no tolerance game)\n\n{USAGE}");
                        return ExitCode::from(2);
                    }
                }
            }
            "--face-tol" => {
                i += 1;
                match args.get(i).and_then(|v| v.parse::<f64>().ok()) {
                    Some(a) if a > 0.0 && a.is_finite() => settings.face_tol = Some(a),
                    _ => {
                        eprint!("--face-tol needs a positive length in model units\n\n{USAGE}");
                        return ExitCode::from(2);
                    }
                }
            }
            "-q" | "--quiet" => quiet = true,
            a if a.starts_with('-') => {
                eprint!("unknown option {a}\n\n{USAGE}");
                return ExitCode::from(2);
            }
            a => {
                if input.is_some() {
                    eprint!("one input file only\n\n{USAGE}");
                    return ExitCode::from(2);
                }
                input = Some(PathBuf::from(a));
            }
        }
        i += 1;
    }
    let Some(input) = input else {
        eprint!("{USAGE}");
        return ExitCode::from(2);
    };
    // a signal cancels; a second one ends the process (a handler that cannot be set leaves the default: ending)
    #[cfg(not(target_family = "wasm"))]
    let _ = ctrlc::set_handler(|| {
        if SIGNALS.fetch_add(1, Ordering::SeqCst) == 0 {
            eprintln!("\ncancelling (signal again to end at once)");
        } else {
            eprintln!("\nended");
            std::process::exit(i32::from(CANCELLED));
        }
    });
    let work = || run(&input, out_dir.as_deref(), tol, memory, html, solid, &settings, quiet);
    // the painting runs on the pool it is called in: one of --threads threads, else rayon's global pool
    let result = match threads {
        Some(n) => match rayon::ThreadPoolBuilder::new().num_threads(n).build() {
            Ok(pool) => pool.install(work),
            Err(e) => Err(Error::Refused(format!("--threads {n}: {e}"))),
        },
        None => work(),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) if SIGNALS.load(Ordering::SeqCst) > 0 => {
            eprintln!("cancelled");
            ExitCode::from(CANCELLED)
        }
        Err(e @ Error::OverQuota { .. }) => {
            eprintln!("error: {e}; try a larger --memory, or a mesh of fewer triangles");
            ExitCode::from(OVER_QUOTA)
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// The bends' table on stderr: each bucket's pairs of edges, their lengths and the vertices' sags.
fn say_bends(b: &untessellator::bends::Bends) {
    eprintln!("bends: {} vertices; pairs of edges by the angle they meet at (180 straight on)", b.vertices);
    eprintln!(
        "{:>9} {:>8} {:>12} {:>9} {:>11} {:>10} {:>13} {:>10}",
        "angle", "pairs", "length sum", "mean len", "sag median", "sag p95", "chord median", "chord p95"
    );
    for k in &b.buckets {
        let mean = if k.pairs > 0 { k.length / 2.0 / k.pairs as f64 } else { 0.0 };
        eprintln!(
            "{:>4}-{:<4} {:>8} {:>12.3} {:>9.4} {:>11.3e} {:>10.3e} {:>13.3e} {:>10.3e}",
            k.from, k.to, k.pairs, k.length, mean, k.sag_median, k.sag_p95, k.chord_median, k.chord_p95
        );
    }
    eprintln!("bends: chord sag p95 from {} degrees on {:.3e}", untessellator::bends::CURVE_BEND, b.curve_chord_p95);
}

fn run(
    input: &Path,
    out_dir: Option<&Path>,
    tol: Option<f64>,
    memory: Option<usize>,
    html: bool,
    solid: bool,
    settings: &painting::Settings,
    quiet: bool,
) -> Result<(), Error> {
    let started = Instant::now();
    let positions = stl::load(input)?;
    if positions.is_empty() {
        return Err(format!("{}: no triangles", input.display()).into());
    }
    // the watch: cancelled by a signal; its progress, by stage, on a terminal at most twice a second
    let last = Mutex::new(Instant::now());
    let tty = std::io::IsTerminal::is_terminal(&std::io::stderr());
    let cancelled = || SIGNALS.load(Ordering::SeqCst) > 0;
    let progress = |p: Progress| {
        let (stage, done, of) = match p {
            Progress::Done { stage, done, total } => (stage, done, total),
            // the work's notes, each on a line of its own (over a progress line on a terminal)
            Progress::Note(note) => {
                if !quiet {
                    eprintln!("{}{note}", if tty { "\r\x1b[K" } else { "" });
                }
                return;
            }
        };
        let mut last = last.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !quiet && tty && (last.elapsed().as_millis() > 500 || done == of) {
            let what = match stage {
                Stage::Painting => "painting",
                Stage::Grouping => "grouping",
                Stage::Building => "building the solid",
            };
            eprint!("\r\x1b[Kpainting: {what} {:>5.1}% ({done} of {of})", 100.0 * done as f64 / of.max(1) as f64);
            *last = Instant::now();
        }
    };
    let watch = Watch::new(&cancelled, &progress).with_quota(memory.unwrap_or_else(|| default_quota(positions.len() / 9)));
    let mut mesh = Mesh::new_watched(positions, &watch).map_err(|e| match e {
        untessellator::watch::Error::Refused(why) => format!("{}: {why}", input.display()).into(),
        e => e,
    })?;
    if let Some(t) = tol {
        mesh.set_tolerance(t)?;
    }
    // the first pass, before any other: the mesh's bends, and from them both tolerances, each where the caller gave
    // none: the point tolerance and the least a facet's midpoints may stray
    let mut settings = *settings;
    if tol.is_none() || settings.face_tol.is_none() {
        let (bends, both) = untessellator::bends::auto_tolerances(&mesh, &watch)?;
        if !quiet {
            say_bends(&bends);
            if both.is_none() {
                eprintln!("bends: too few chords of curves to read the tolerances from");
            }
        }
        if let Some((point, floor)) = both {
            if tol.is_none() {
                mesh.set_tolerance(point)?;
            }
            if settings.face_tol.is_none() {
                settings.face_floor = Some(floor.max(mesh.exact()));
            }
        }
    }
    let tolerances = |what: &str, mesh: &Mesh, settings: &untessellator::painting::Settings| {
        let face = match (settings.face_tol, settings.face_floor) {
            (Some(f), _) => format!("{f:.3e}"),
            (None, Some(f)) => format!("each chord's own sag, at least {f:.3e}"),
            (None, None) => "each chord's own sag".to_string(),
        };
        eprintln!("tolerances {what}: point {:.3e} ({:.1e} x the diagonal), face {face}", mesh.exact(), mesh.on_rel);
    };
    if !quiet {
        tolerances("after the chords", &mesh, &settings);
    }
    // then the tolerance game (painting::calibrate): both tolerances widened while that lets trial regions hold more
    if tol.is_none() {
        untessellator::painting::calibrate(&mut mesh, true, &mut settings, &watch)?;
        if !quiet {
            tolerances("after the tolerance game", &mesh, &settings);
        }
    }
    let settings = &settings;
    if !quiet {
        eprintln!("{}: {} triangles, tolerance {:.3e} ({:.1e} x the diagonal)", input.display(), mesh.count, mesh.exact(), mesh.on_rel);
        match (settings.face_tol, settings.face_floor) {
            (Some(f), _) => eprintln!("face tolerance {f:.3e}"),
            (None, Some(f)) => eprintln!("face tolerance: each chord's own sag, at least {f:.3e}"),
            (None, None) => eprintln!("face tolerance: each chord's own sag"),
        }
    }
    // a solid asked for of a mesh that is no solid (open, not manifold): refused before it is painted
    if solid {
        match untessellator::brep::check_watched(&mesh, &watch) {
            Err(Error::Refused(why)) => return Err(Error::Refused(format!("{}: no solid: {why}", input.display()))),
            r => {
                r?;
            }
        }
    }
    // the viewer's construction geometry: every surface each stage fits, recorded only when there is a viewer
    let trace = if html { Trace::on() } else { Trace::off() };
    let regions = painting::surfaces_set(&mesh, &watch, settings, &trace)?;
    let painted = painting::painted_traced(&mesh, &regions, &watch, &trace)?;
    let secs = started.elapsed().as_secs_f64();
    if !quiet && tty {
        eprint!("\r\x1b[K");
    }

    let stem = input.file_stem().and_then(|s| s.to_str()).unwrap_or("part");
    let name = input.file_name().and_then(|s| s.to_str()).unwrap_or("part");
    let dir = out_dir.map(Path::to_path_buf).unwrap_or_else(|| input.parent().map(Path::to_path_buf).unwrap_or_default());
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let dev = measurements::measure(&mesh, &painted, &watch);
    watch.check()?;
    let report = export::report_json(name, &mesh, &painted, &dev, secs, watch.peak(), watch.quota());
    let glb = export::glb(&mesh, &painted, &dev);
    let write = |ext: &str, data: &[u8]| {
        let p = dir.join(format!("{stem}.{ext}"));
        std::fs::write(&p, data).map_err(|e| format!("{}: {e}", p.display()))?;
        Ok::<PathBuf, String>(p)
    };
    let mut written = vec![write("glb", &glb)?, write("json", report.as_bytes())?];
    if html {
        let mut helpers = scaffold_viewer::regions_scaffold(&mesh, &painted, &regions, &[]);
        helpers.construction = trace.into_built();
        let sc = scaffold_viewer::scaffold_json(&mesh, &painted, &helpers);
        written.push(write("html", scaffold_viewer::scaffold_html(name, &glb, &report, None, &sc).as_bytes())?);
    }
    // the solid: an error (an open mesh) is reported after the rest is written, and fails the run
    let mut built = None;
    let mut failed = None;
    if solid {
        match untessellator::brep::build_watched(&mesh, &painted, &watch) {
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            Ok(b) => {
                let step = write("step", untessellator::step::write(&b, stem).as_bytes())?;
                let sc = dir.join(format!("{stem}.sc"));
                built = Some((b, solidcraft::build(&step, &sc).map(|s| (sc, s))));
                written.push(step);
            }
            Err(e) => failed = Some(format!("no solid: {e}")),
        }
    }
    if solid && !quiet && tty {
        eprint!("\r\x1b[K");
    }

    if !quiet {
        let counts = untessellator::paint::type_counts(&painted.groups);
        eprintln!(
            "{} groups in {:.2} s from {} regions: {} planes, {} cylinders, {} cones, {} spheres, {} tori, {} with no surface{}",
            painted.groups.len(),
            secs,
            regions.len(),
            counts[0],
            counts[1],
            counts[2],
            counts[3],
            counts[4],
            counts[5],
            if painted.unpainted > 0 { format!("; {} triangles unpainted", painted.unpainted) } else { String::new() }
        );
        eprintln!(
            "deviation (x diagonal): worst {:.1e}, RMS {:.1e}; area on its surface {:.1}%, doubtful {:.1}%, likely wrong {:.1}%, no surface {:.1}%",
            dev.worst_rel,
            dev.rms_rel,
            100.0 * dev.share[0],
            100.0 * dev.share[1],
            100.0 * dev.share[2],
            100.0 * dev.share[3]
        );
        let o = untessellator::measurements::outline(&mesh, &painted.owner, &watch);
        eprintln!("outline: {:.2} turns, perimeter {:.1} (lower is better)", o.turns, o.length);
        eprintln!(
            "memory: {:.1} MB held at most ({:.0} bytes a triangle), of a quota of {:.1} MB",
            watch.peak() as f64 / 1e6,
            watch.peak() as f64 / mesh.count.max(1) as f64,
            watch.quota().unwrap_or(0) as f64 / 1e6
        );
        // a non-planar group of one facet: no face, a sign of a region gone astray (validate.rs, single-facet)
        for i in untessellator::validate::validate(&mesh, &painted, &dev, &watch).iter().filter(|i| i.check == "single-facet") {
            eprintln!("warning: {}", i.message);
        }
        if let Some((b, sc)) = built {
            let curves = b.curve_counts();
            eprintln!(
                "solid: {}, {} faces on surfaces and {} facets{}, {} edges ({} lines, {} circles, {} B-splines)",
                bodies(b.bodies),
                b.surface_faces(),
                b.facet_faces(),
                if b.demoted > 0 {
                    format!(" ({} faces as facets: their neighbours' surfaces miss their corners or edges)", b.demoted)
                } else {
                    String::new()
                },
                b.edges.len(),
                curves[0],
                curves[1],
                curves[2]
            );
            match sc {
                Ok((p, summary)) => {
                    eprintln!("solidcraft: {summary}");
                    written.push(p);
                }
                Err(e) => eprintln!("solidcraft: {e}"),
            }
        }
        for p in written {
            eprintln!("wrote {}", p.display());
        }
    }
    failed.map_or(Ok(()), |e| Err(Error::Refused(e)))
}
