//! untessellator-validate: paints each part and checks it for what is wrong besides deviation (validate.rs).

use std::path::Path;
use std::process::ExitCode;
use untessellator::validate::{Severity, counts, validate};
use untessellator::watch::Watch;
use untessellator::{measurements, mesh::Mesh, painting, stl};

const USAGE: &str = "\
Usage: untessellator-validate [-q] [--tol <mm>] <input.stl>...

Paints each part with the regions and lists what is wrong besides deviation: bugs (the painting contradicts itself: a facet in two
groups, or its owner and its group disagreeing) and warnings (slivers, groups in pieces, likely-wrong groups, ...).
Exits 1 when any part has a bug.

  -q, --quiet   one line per part: its bug and warning counts
  --tol <mm>    the painting tolerance, as untessellator --tol (default 1e-5 x each part's diagonal)
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|a| a == "-h" || a == "--help") {
        print!("{USAGE}");
        return if args.is_empty() { ExitCode::from(2) } else { ExitCode::SUCCESS };
    }
    let quiet = args.iter().any(|a| a == "-q" || a == "--quiet");
    let tol_at = args.iter().position(|a| a == "--tol");
    let tol = match tol_at.map(|i| args.get(i + 1).and_then(|v| v.parse::<f64>().ok())) {
        None => None,
        Some(Some(v)) if v > 0.0 => Some(v),
        Some(_) => {
            eprint!("--tol needs a positive length in model units\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let mut any_bug = false;
    let value_of = |i: usize| tol_at.is_some_and(|o| i == o + 1);
    let files = args.iter().enumerate().filter(|&(i, a)| !a.starts_with('-') && !value_of(i)).map(|(_, a)| a);
    for a in files {
        let positions = match stl::load(Path::new(a)) {
            Ok(p) if !p.is_empty() => p,
            Ok(_) => {
                eprintln!("{a}: no triangles");
                return ExitCode::FAILURE;
            }
            Err(e) => {
                eprintln!("{a}: {e}");
                return ExitCode::FAILURE;
            }
        };
        let mut mesh = match Mesh::new(positions) {
            Ok(m) => m,
            Err(e) => {
                eprintln!("{a}: {e}");
                return ExitCode::FAILURE;
            }
        };
        if mesh.repeated > 0 {
            eprintln!("{a}: warning: {} facets repeat another: left out", mesh.repeated);
        }
        if let Some(t) = tol
            && let Err(e) = mesh.set_tolerance(t)
        {
            eprintln!("{a}: {e}");
            return ExitCode::FAILURE;
        }
        let painted = match painting::surfaces(&mesh, &Watch::none()).and_then(|v| painting::painted(&mesh, &v, &Watch::none())) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("{a}: {e}");
                return ExitCode::FAILURE;
            }
        };
        let dev = measurements::measure(&mesh, &painted, &Watch::none());
        let issues = validate(&mesh, &painted, &dev, &Watch::none());
        let (bugs, warnings) = counts(&issues);
        any_bug |= bugs > 0;
        println!("{a}: {} groups, {bugs} bugs, {warnings} warnings", painted.groups.len());
        if !quiet {
            for i in &issues {
                let tag = if i.severity == Severity::Bug { "BUG " } else { "warn" };
                println!("  {tag} {:<24} {}", i.check, i.message);
            }
        }
    }
    if any_bug { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}
