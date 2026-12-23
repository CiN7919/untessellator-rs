//! untessellator: paint an STL (or OpenCTM) mesh into face groups by the surfaces its facets lie on, each on an analytic surface.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;
use untessellator::watch::{Error, Progress, Stage, Watch, default_quota};
use untessellator::{export, mesh::Mesh, painting, pipeline, stl};

/// SIGINT, SIGTERM and SIGHUP received: the first cancels the painting (it stops at its next check and the run ends
/// with CANCELLED), a second ends the process at once.
static SIGNALS: AtomicUsize = AtomicUsize::new(0);
const CANCELLED: u8 = 130;
/// The painting held more memory than its quota: try again with a larger --memory, or a mesh of fewer triangles.
const OVER_QUOTA: u8 = 3;
/// With --solid, the STEP file is no valid solid (its read-back, measure or checks say so) and was not written: try
/// --allow-invalid to write it anyway.
const INVALID_SOLID: u8 = 4;

const USAGE: &str = "\
Usage: untessellator <input.stl|.ctm> [-o <dir>] [--tol <mm>] [--memory <MB>] [--solid [--allow-invalid] [--no-brep-check | --brep-check-budget <percent>] [--from-surfaces]] [--passes <n>] [--face-tol <mm>] [--tol-rounds <n>] [--no-planes] [--classic | --ng [--overlap]] [-q]

Paints the mesh into face groups by the surfaces its facets lie on (planes, cylinders, cones, spheres, tori;
the rest no surface), each region holding its facets within a tolerance of its own, up to 2.5x --tol, by the NG
pipeline (--classic: the classic one), and writes:
  <dir>/<name>.glb    the part, one coloured node per face group (any glTF viewer)
  <dir>/<name>.json   every group's type, surface parameters and fit quality
A facet the file repeats (the same corners, the same way round) is left out, and how many is said as a warning.

Exit codes: 0 done, 1 failed, 2 bad arguments, 3 over the memory quota, 4 the STEP file no valid solid (not
written), 130 cancelled.

Options:
  -o, --out <dir>   where to write (default: the input's directory)
  --tol <mm>        how far a vertex may be from its surface for the group to be exact (on its surface); default
                    1e-5 x the part's diagonal. Raise it for a part whose mesh is known to be that coarse: groups
                    within it join, and are counted on their surface. At most 1e-2 x the diagonal; past 1e-3
                    (a scan, a very coarse mesh) a group is likely wrong only past twice the tolerance.
  --memory <MB>     stop, with exit code 3, once the painting holds more than this much memory (as it counts its
                    own structures: the mesh, the regions, the painting); default 64 MB + 16 KB a
                    triangle. The memory grows with the triangles, not the tolerance: try again with a
                    larger --memory, or a mesh of fewer triangles
  --solid           also write <dir>/<name>.step, the part as a solid: each group on its surface a face, its edges
                    where the surfaces meet (facets with no trusted surface stay planar facets), then read it back
                    and report the solid as the file holds it: bodies, closed, faces by kind, volume, and any gap
                    past the file's tolerance, and what its checks find. A file that is no valid solid (not read
                    back, a body not closed, a gap past its tolerance, part of the solid left out, a defect its
                    checks fail) is not written: the rest is, the reasons are said, and the exit code is 4. A mesh
                    that is no solid (open, not manifold, a body enclosing no volume) is refused first, before
                    painting, its defects counted, and nothing is written. The solid is checked as it is built
                    (the B-rep check), as its file would read back. Refused with edges shorter than its
                    tolerance, it states a finer one where that makes it valid. Otherwise the faces on surfaces at
                    its defects are given up (left as facets) and it is built again, round by round, while the
                    checks blame faces
                    and those given up take at most 15% of the mesh's area (--brep-check-budget); unless
                    it ends valid, the solid is the one first built
  --allow-invalid   with --solid: write the STEP file even when it is no valid solid, the reasons said as a
                    warning (exit code 0); with -q and --no-brep-check too, its checks are not run (nothing is told)
  --no-brep-check   with --solid: build the solid once, as painted, with no B-rep check
  --brep-check-budget <percent>
                    with --solid: the share of the mesh's area the B-rep check may give up, 0 to 100
                    (default 15; 0: it judges the solid but gives nothing up)
  --from-surfaces   with --solid (experimental): build the solid from the groups' surfaces alone, the mesh read
                    only as each face's points, so a mesh that is no solid (holes, facets given twice or turned
                    over, T-junctions) is painted and built all the same; refused, with the place, where the
                    surfaces do not close. Also said: how its edges and corners were found, the volumes (the
                    solid's, the mesh's where it is a solid, the facets' as given), and its edges and corners away
                    from the mesh past their tolerance; the B-rep check is not run (it gives faces up to facets,
                    which this build has none of)
  --bodies          a solid of several bodies is painted body by body: each body's facets with tolerances of its
                    own, read from its own size and bends (by default the mesh is painted whole, at one
                    tolerance); the paintings are joined into one, and a line a body says what it was painted at.
                    With --solid each body's solid is built on its own too, at its own tolerance, and the file
                    holds them all, its tolerance the widest of theirs. A mesh in one piece, of one body, or no
                    solid is painted whole
  --classic         the classic pipeline: the tolerance game, plane detection, then the regions passes (the one the
                    CI gate and the tests run). --passes, --tol-rounds and --no-planes are its alone
  --passes <n>      with --classic: at most n regions passes: the first fill, then passes reclaiming neighbours while one makes
                    the outlines shorter or the deviation lower (default 8; 1: the fill alone)
  --tol-rounds <n>  with --classic: at most n rounds of the tolerance game, before the painting: trial regions seeded at the
                    tolerances and at 1.5x both, both kept 1.5x wider while that lets most of them hold 10% more
                    area (default 20; 0: no game, the tolerances as given; none with --tol)
  --no-planes       with --classic: no planes among the facets first (by default: the planes plane detection finds, each a
                    region, before the first pass explores and fills the rest); every region explored and filled
  --face-tol <mm>   the face tolerance: how far a facet's edges' midpoints may lie from the surface holding it
                    (default: each edge by its own sag as a chord of the surface, 1.5x, past the region's tolerance;
                    never under a region's own tolerance); a chord of a curved surface sags
                    off it at its midpoints. A region with a facet past it is taken apart and repainted
  --ng              the NG pipeline, the default (experimental): no tolerance game, no planes first, no passes; the
                    facets grouped by likeness, then a walk following several surfaces at once from each facet not
                    painted yet, the best group's first
  --overlap         not with --classic: a walk takes the facets painted already too, so regions may overlap (a walk still
                    begins only at a facet not painted); a facet of several regions is painted as the largest
                    one's. By default a walk stops at them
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
    let (mut input, mut out_dir, mut quiet, mut solid) = (None::<PathBuf>, None::<PathBuf>, false, false);
    let mut allow_invalid = false;
    let mut brep_check = true;
    let mut budget: Option<f64> = None;
    let mut builder = pipeline::Solid::Mesh;
    let mut bodies = false;
    let mut tol: Option<f64> = None;
    let mut memory: Option<usize> = None;
    let mut settings = painting::Settings::default();
    // the NG pipeline unless --classic is given
    let mut flow = pipeline::Flow::Ng;
    // the last option given that only the classic pipeline has, and that only the NG one has
    let mut classic_only: Option<String> = None;
    let mut ng_only: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        if matches!(args[i].as_str(), "--passes" | "--tol-rounds" | "--no-planes") {
            classic_only = Some(args[i].clone());
        }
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
            "--solid" => solid = true,
            "--allow-invalid" => allow_invalid = true,
            "--no-brep-check" => brep_check = false,
            "--brep-check-budget" => {
                i += 1;
                match args.get(i).and_then(|v| v.parse::<f64>().ok()) {
                    Some(v) if v.is_finite() && (0.0..=100.0).contains(&v) => budget = Some(v / 100.0),
                    _ => {
                        eprint!("--brep-check-budget needs a share of the area in percent, 0 to 100\n\n{USAGE}");
                        return ExitCode::from(2);
                    }
                }
            }
            "--from-surfaces" => builder = pipeline::Solid::Surfaces,
            "--bodies" => bodies = true,
            "--no-planes" => settings.planes = false,
            "--ng" => flow = pipeline::Flow::Ng,
            "--classic" => flow = pipeline::Flow::Classic,
            "--overlap" => {
                settings.overlap = true;
                ng_only = Some(args[i].clone());
            }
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
    if let (pipeline::Flow::Ng, Some(option)) = (flow, &classic_only) {
        eprint!("{option} needs --classic: the NG pipeline has no use for it\n\n{USAGE}");
        return ExitCode::from(2);
    }
    if let (pipeline::Flow::Classic, Some(option)) = (flow, &ng_only) {
        eprint!("{option} does nothing with --classic\n\n{USAGE}");
        return ExitCode::from(2);
    }
    if allow_invalid && !solid {
        eprint!("--allow-invalid needs --solid: no STEP file is written without it\n\n{USAGE}");
        return ExitCode::from(2);
    }
    if !brep_check && !solid {
        eprint!("--no-brep-check needs --solid: there is no solid to check without it\n\n{USAGE}");
        return ExitCode::from(2);
    }
    if budget.is_some() && !solid {
        eprint!("--brep-check-budget needs --solid: there is no solid to check without it\n\n{USAGE}");
        return ExitCode::from(2);
    }
    if budget.is_some() && !brep_check {
        eprint!("--brep-check-budget does nothing with --no-brep-check: the solid is not checked\n\n{USAGE}");
        return ExitCode::from(2);
    }
    if builder == pipeline::Solid::Surfaces && !solid {
        eprint!("--from-surfaces needs --solid: it says how the solid is built\n\n{USAGE}");
        return ExitCode::from(2);
    }
    if budget.is_some() && builder == pipeline::Solid::Surfaces {
        eprint!("--brep-check-budget does nothing with --from-surfaces: that solid is not checked\n\n{USAGE}");
        return ExitCode::from(2);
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
    let options = pipeline::Options { tol, settings, solid, flow, barriers: None, bodies, builder };
    let result = run(
        &input,
        out_dir.as_deref(),
        memory,
        &options,
        quiet,
        (allow_invalid, (brep_check && builder == pipeline::Solid::Mesh).then(|| budget.unwrap_or(untessellator::brep::CHECK_BUDGET))),
    );
    match result {
        Ok(Outcome::Done) => ExitCode::SUCCESS,
        Ok(Outcome::Invalid(why)) => {
            eprintln!("error: {why}; --allow-invalid writes it anyway");
            ExitCode::from(INVALID_SOLID)
        }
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

/// How a run that did not fail ended: everything written, or the STEP file left unwritten, no valid solid (why: the
/// file and its verdict's reasons).
enum Outcome {
    Done,
    Invalid(String),
}

fn run(
    input: &Path,
    out_dir: Option<&Path>,
    memory: Option<usize>,
    options: &pipeline::Options,
    quiet: bool,
    (allow_invalid, brep_check): (bool, Option<f64>),
) -> Result<Outcome, Error> {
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
            // a step begun: told when it ends
            Progress::Begun { .. } => return,
            // each step of the flow as it ends (pipeline.rs), with the time it took by the clock below
            Progress::Step(s) => {
                if !quiet {
                    let took = s.seconds.map_or(String::new(), |t| format!(" ({t:.2} s)"));
                    eprintln!("{}step {} {}{took}: {}", if tty { "\r\x1b[K" } else { "" }, s.number, s.name, s.said);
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
    // the steps' clock: the seconds since the run started (the core reads no clock of its own)
    let clock = || started.elapsed().as_secs_f64();
    let watch = Watch::new(&cancelled, &progress).with_clock(&clock).with_quota(memory.unwrap_or_else(|| default_quota(positions.len() / 9)));
    let mesh = Mesh::new_watched(positions, &watch).map_err(|e| match e {
        untessellator::watch::Error::Refused(why) => format!("{}: {why}", input.display()).into(),
        e => e,
    })?;
    // THE FLOW, step by step (pipeline.rs): the tolerances, the tolerance game, the solid check, the regions, the
    // painting, the measurement; each step told to `progress` above as it ends
    let solid = options.solid;
    let done = pipeline::untessellate(mesh, options, &watch).map_err(|e| match e {
        // a solid asked of a mesh that is none (step 3), said of the file
        Error::Refused(why) if why.starts_with("no solid: ") => Error::Refused(format!("{}: {why}", input.display())),
        e => e,
    })?;
    let pipeline::Untessellated { mesh, settings, bends, no_chords, regions, painted, deviation: dev, bodies } = done;
    let settings = &settings;
    if !quiet {
        if let Some(b) = &bends {
            say_bends(b);
            if no_chords {
                eprintln!("bends: too few chords of curves to read the tolerances from");
            }
        }
        eprintln!("{}: {} triangles, tolerances {}", input.display(), mesh.count, pipeline::tolerances(&mesh, settings));
        // the bodies painted apart: what each was painted at, and how it came out measured alone
        for (k, b) in bodies.iter().enumerate() {
            eprintln!(
                "  body {}: {} triangles, {} groups, tolerances {}; deviation (x its diagonal) worst {:.1e}, RMS {:.1e}; area on its surface {:.1}%",
                k + 1,
                b.facets.len(),
                b.groups.len(),
                b.tolerances(),
                b.worst_rel,
                b.rms_rel,
                100.0 * b.share[0]
            );
        }
    }
    let secs = started.elapsed().as_secs_f64();
    if !quiet && tty {
        eprint!("\r\x1b[K");
    }

    let stem = input.file_stem().and_then(|s| s.to_str()).unwrap_or("part");
    let name = input.file_name().and_then(|s| s.to_str()).unwrap_or("part");
    let dir = out_dir.map(Path::to_path_buf).unwrap_or_else(|| input.parent().map(Path::to_path_buf).unwrap_or_default());
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    // the borders against the surfaces (brep::conflicts): where they lie off the intersections, edges and corners the
    // surfaces do not close, and neighbours one surface holds whole; in the report and the summary
    let borders = match untessellator::brep::conflicts(&mesh, &painted, settings.face_tol(), &watch) {
        Err(Error::Cancelled) => return Err(Error::Cancelled),
        Err(e) => {
            if !quiet {
                eprintln!("borders: not judged ({e})");
            }
            None
        }
        Ok(c) => Some(c),
    };
    let report = export::report_json(name, &mesh, &painted, &dev, secs, watch.peak(), watch.quota(), borders.as_ref(), &bodies);
    let glb = export::glb(&mesh, &painted, &dev);
    let write = |ext: &str, data: &[u8]| {
        let p = dir.join(format!("{stem}.{ext}"));
        std::fs::write(&p, data).map_err(|e| format!("{}: {e}", p.display()))?;
        Ok::<PathBuf, String>(p)
    };
    let mut written = vec![write("glb", &glb)?, write("json", report.as_bytes())?];
    // the solid: an error (an open mesh) is reported after the rest is written, and fails the run
    let mut built = None;
    let mut failed = None;
    // the STEP file's reasons to be no valid solid, where it has any: not written (unless allowed)
    let mut blockers: Vec<String> = Vec::new();
    // built from the surfaces: how its edges and corners were made, and how far they run from the mesh
    let mut from_surfaces = None;
    if solid {
        // bodies painted apart are built apart, each at its own tolerance, unless one alone is refused; checked
        // (step 8) in memory, round by round; from the surfaces, of the whole painting, and not checked
        let solid_built = if options.builder == pipeline::Solid::Surfaces {
            match untessellator::brep::build_from_surfaces(&mesh, &painted, &watch) {
                Ok(Ok((b, made))) => untessellator::brep::away(&mesh, &painted, &b, &watch).map(|away| {
                    from_surfaces = Some((made, away));
                    (b, None, None)
                }),
                Ok(Err(refusal)) => Err(Error::Refused(format!("from the surfaces: {refusal}"))),
                Err(e) => Err(e),
            }
        } else if let Some(budget) = brep_check {
            pipeline::solid_checked(&mesh, &painted, &bodies, budget, &watch).map(|(b, whole, done)| (b, whole, Some(done)))
        } else {
            pipeline::solid(&mesh, &painted, &bodies, &watch).map(|(b, whole)| (b, whole, None))
        };
        match solid_built {
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            Ok((b, whole, done)) => {
                let (text, seams, omitted) = untessellator::step::write_reported(&b, stem);
                // the solid as the file holds it, read back from the text, measured and checked before it is
                // written, whatever the check found of it in memory; not asked to check it, allowed whatever it is
                // and told nothing, it is read back and measured alone
                let (model, measured, checks) = if allow_invalid && quiet && done.is_none() {
                    let model = untessellator::step::read(&text);
                    let measured = model.as_ref().map(untessellator::step::measure).map_err(Clone::clone);
                    (model, measured, None)
                } else {
                    let v = untessellator::step::judge(&text, &omitted);
                    blockers = v.blockers;
                    let measured = match (&v.model, v.measure) {
                        (Err(e), _) => Err(e.clone()),
                        (Ok(_), Some(m)) => Ok(m),
                        (Ok(_), None) => Err("not measured".to_string()),
                    };
                    (v.model, measured, v.checks)
                };
                if blockers.is_empty() || allow_invalid {
                    written.push(write("step", text.as_bytes())?);
                }
                // the solid's volume read back: its bodies' (none where one could not be measured)
                let volume = measured
                    .as_ref()
                    .ok()
                    .filter(|m| !m.bodies.is_empty())
                    .and_then(|m| m.bodies.iter().map(|b| b.volume.as_ref().ok().copied()).sum::<Option<f64>>());
                let measured = measured.map(|m| m.summary());
                // what would stop a modeller taking it as a solid, with the bodies and voids it reads as
                let checked = model.as_ref().ok().zip(checks).map(|(m, c)| {
                    let voids: usize = m.bodies.iter().map(|b| b.shells.iter().filter(|s| s.void).count()).sum();
                    (c, m.bodies.len(), voids)
                });
                built = Some((b, seams, omitted, measured, checked, whole, done, volume));
            }
            Err(e) => failed = Some(format!("no solid: {e}")),
        }
    }
    if solid && !quiet && tty {
        eprint!("\r\x1b[K");
    }

    if !quiet {
        let counts = untessellator::painting::type_counts(&painted.groups);
        eprintln!(
            "{} groups in {:.2} s from {} regions: {} planes, {} cylinders, {} cones, {} spheres, {} tori, {} with no surface{}{}{}",
            painted.groups.len(),
            secs,
            regions.len(),
            counts[0],
            counts[1],
            counts[2],
            counts[3],
            counts[4],
            counts[5],
            match untessellator::painting::patch_count(&painted.groups) {
                0 => String::new(),
                n => format!(", {n} patches"),
            },
            match untessellator::painting::extrusion_count(&painted.groups) {
                0 => String::new(),
                n => format!(", {n} extrusions"),
            },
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
        if let Some(c) = &borders {
            eprintln!(
                "borders: {} of {} vertices on both surfaces, {} tangent, {} off the intersection{}, {} where the surfaces do not meet; corners: {} of {} not closing",
                c.on,
                c.border,
                c.tangent,
                c.misplaced,
                if c.misplaced > 0 { format!(" (by up to {:.1e} x diagonal)", c.misplaced_by / mesh.diagonal) } else { String::new() },
                c.unclosed,
                c.corners_unclosed,
                c.corners
            );
            eprintln!(
                "neighbours: of {} pairs, one's surface holds the other's corners within the reach in {} ({} of one kind), within the tolerance in {}, facing too in {}",
                c.pairs, c.mergeable, c.mergeable_same_kind, c.mergeable_exact, c.mergeable_faces
            );
            let faults = c.faults();
            if !faults.is_empty() {
                eprintln!("warning: borders: {}", faults.join("; "));
            }
        }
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
        if let Some((b, seams, omitted, measured, checked, whole, check, volume)) = built {
            if let Some(why) = &whole {
                eprintln!("solid: built of the whole mesh, not body by body ({why})");
            }
            let curves = b.curve_counts();
            eprintln!(
                "solid: {}, {} faces on surfaces and {} facets{}, {} edges ({} lines, {} circles, {} B-splines){}",
                if b.bodies == 1 { "1 body".to_string() } else { format!("{} bodies", b.bodies) },
                b.surface_faces(),
                b.facet_faces(),
                untessellator::step::as_facets(&b.demotions, check),
                b.edges.len(),
                curves[0],
                curves[1],
                curves[2],
                match seams {
                    untessellator::step::Seams { added: 0, left: 0 } => String::new(),
                    untessellator::step::Seams { added, left: 0 } => format!("; in the file {added} seams, on faces winding round their surface"),
                    untessellator::step::Seams { added, left } => {
                        format!("; in the file {added} seams, on faces winding round their surface, and {left} such faces without one")
                    }
                }
            );
            // bodies built apart: each one's faces (its facets' faces' bodies in the solid are its own)
            for (k, body) in bodies.iter().enumerate().filter(|_| whole.is_none()) {
                let own: std::collections::BTreeSet<usize> =
                    body.facets.iter().filter_map(|&t| b.facet_face.get(t).and_then(|&f| b.faces.get(f))).map(|f| f.body).collect();
                let faces = || b.faces.iter().filter(|f| own.contains(&f.body));
                let on = faces().filter(|f| f.on_surface()).count();
                let given_up =
                    b.demotions.iter().filter(|d| d.faces.first().and_then(|&f| b.faces.get(f)).is_some_and(|f| own.contains(&f.body))).count();
                eprintln!(
                    "  body {}: {} faces on surfaces and {} facets{}, within {:.1e} mm",
                    k + 1,
                    on,
                    faces().count() - on,
                    if given_up > 0 { format!(" ({given_up} faces as facets)") } else { String::new() },
                    body.tol.max(1e-9 * body.diagonal)
                );
            }
            if let Some((made, away)) = &from_surfaces {
                say_from_surfaces(&mesh, &b, made, away, volume);
            }
            // what the file had to leave out of the solid to be valid STEP (nothing, for a solid the builder made)
            if !omitted.is_empty() {
                eprintln!("warning: the STEP file leaves out {omitted}");
            }
            match measured {
                Ok(summary) => eprintln!("read back: {summary}"),
                Err(e) => eprintln!("read back: {e}"),
            }
            if let Some((checks, bodies, voids)) = checked {
                eprintln!("checks: {}", checks.summary());
                let built = (b.bodies, b.shells.iter().filter(|s| s.void).count());
                if built != (bodies, voids) {
                    eprintln!("  the solid built has {} bodies and {} voids, the file read back {bodies} and {voids}", built.0, built.1);
                }
                // where faces pass through each other: whether the mesh does so there itself
                let through: Vec<_> = checks.defects.iter().filter(|d| d.kind == untessellator::step::DefectKind::FacesCross).collect();
                if !through.is_empty() {
                    let own = through.iter().filter(|d| untessellator::step::mesh_crosses(&mesh, d.at, 2.0 * (checks.tolerance + d.size))).count();
                    eprintln!("  at {own} of the {} places where faces pass through each other the mesh passes through itself", through.len());
                }
            }
            // a valid solid may still not be the part: its corners and edges off the mesh
            match b.off_mesh(&mesh, &watch) {
                Ok(off) => {
                    for (name, what) in untessellator::brep::Stray::NAMES.into_iter().zip(["corner", "edge"]) {
                        let of = || off.iter().filter(|o| o.what.name() == name);
                        if let Some(far) = of().max_by(|x, y| x.gap.total_cmp(&y.gap)) {
                            let n = of().count();
                            eprintln!(
                                "warning: {name}: {n} {what}{} of the solid off the mesh; the farthest {}",
                                if n == 1 { "" } else { "s" },
                                far.says()
                            );
                        }
                    }
                }
                Err(e) => eprintln!("off the mesh: not measured ({e})"),
            }
        }
        if allow_invalid && !blockers.is_empty() {
            eprintln!("warning: {stem}.step is no valid solid: {}; written as --allow-invalid asks", blockers.join("; "));
        }
        for p in written {
            eprintln!("wrote {}", p.display());
        }
    }
    if let Some(e) = failed {
        return Err(Error::Refused(e));
    }
    if !blockers.is_empty() && !allow_invalid {
        return Ok(Outcome::Invalid(format!("{} not written: {}", dir.join(format!("{stem}.step")).display(), blockers.join("; "))));
    }
    Ok(Outcome::Done)
}

/// The solid built from the surfaces (--from-surfaces), said: how its edges and corners were found, the volumes to
/// compare, and its edges and corners away from the mesh past their tolerance.
fn say_from_surfaces(
    mesh: &Mesh,
    b: &untessellator::brep::Brep,
    made: &untessellator::brep::Made,
    away: &untessellator::brep::Away,
    volume: Option<f64>,
) {
    use untessellator::brep::{How, PLACED_BY_POINTS};
    use untessellator::geom::{cross, dot};
    let how = |h: How| made.edges.iter().filter(|e| e.how == h).count();
    let corners = made.vertices.iter().filter(|v| v.faces.len() >= 3).count();
    let placed = made.vertices.iter().filter(|v| v.faces.len() >= 3 && v.conditioning > PLACED_BY_POINTS).count();
    eprintln!(
        "from the surfaces: {} edges in closed form, {} through their contacts, {} bridged across gaps in the mesh; {corners} corners, {placed} of them placed by the points (their surfaces near tangent)",
        how(How::Closed),
        how(How::Contacts),
        how(How::Bridged)
    );
    // the facets' own signed volume, as given: whatever their holes
    let facets: f64 = (0..mesh.count).map(|t| dot(mesh.corner(t, 0), cross(mesh.corner(t, 1), mesh.corner(t, 2))) / 6.0).sum();
    let mm3 = |v: f64| format!("{v:.3} mm3");
    eprintln!(
        "volume: the solid's {}, the mesh's {}, the facets' as given {}",
        volume.map_or("not measured".to_string(), mm3),
        if b.mesh_volume.is_finite() { mm3(b.mesh_volume) } else { "none (the mesh is no solid)".to_string() },
        mm3(facets)
    );
    let (edges, vertices) = away.past(1.0);
    let worst = away.worst().map_or(String::new(), |(edge, i, f)| {
        format!(
            "; the farthest {} {}, {:.2e} mm from the mesh ({:.3}x its tolerance {:.1e} mm) at ({:.4}, {:.4}, {:.4})",
            if edge { "edge" } else { "vertex" },
            i + 1,
            f.away,
            if f.tol > 0.0 { f.away / f.tol } else { f64::INFINITY },
            f.tol,
            f.at[0],
            f.at[1],
            f.at[2]
        )
    });
    eprintln!("away from the mesh past their tolerance: {edges} of {} edges, {vertices} of {} vertices{worst}", b.edges.len(), b.vertices.len());
}
