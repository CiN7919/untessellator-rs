//! The border finders (experimental: borders.rs, merged.rs, waves.rs of the core) against the faces of each part's
//! original STEP, the gallery's and the annotated set's, nothing painted. An edge between facets of two STEP faces is a
//! true border: `smooth` where the two faces' surfaces meet within SMOOTH degrees there, else `shallow` where the facets
//! bend no more than BEND_MAX, else `steep`. Lengths are shares of each part's diagonal, so no part weighs by its size.
//!
//! Not part of the gate. `cargo test --release --test gallery borders_census -- --ignored --nocapture`, with
//! GALLERY_CACHE the extracted gallery; CENSUS_ONLY=<part>,<part> those parts alone; CENSUS_HALF=tune or held (the parts
//! split in two by their names; both when not set); CENSUS_LEAST and CENSUS_MOST the triangles a part may have (0 to
//! 20,000); CENSUS_SKIP=1 leaves merged.rs out; CENSUS_WAVES settings to try, a ';' between them, each `first,reach,uneven,loose,half,told,stays,starts,join,steady,rounds`.

use super::*;
use untessellator::watch::Watch;
use untessellator::{borders, merged, painting, painting::BEND_MAX, waves};

/// Two surfaces meeting within this (degrees) meet smoothly.
const SMOOTH: f64 = 1.0;
const CLASSES: [&str; 4] = ["none", "smooth", "shallow", "steep"];

/// A finder's lengths on edges of each class: all there is, and of it what the finder calls a border.
#[derive(Clone, Copy, Default)]
struct Found {
    all: [f64; 4],
    said: [f64; 4],
    seconds: f64,
}

/// How far two surfaces turn from each other at `p` (degrees, either way round).
fn turn(a: &Surface, b: &Surface, p: V3, h: f64) -> f64 {
    let normal = |s: &Surface| {
        let g: V3 = std::array::from_fn(|k| {
            let (mut u, mut v) = (p, p);
            u[k] += h;
            v[k] -= h;
            s.distance(u) - s.distance(v)
        });
        normalize(g)
    };
    let (u, v) = (normal(a), normal(b));
    norm(cross(u, v)).atan2(dot(u, v).abs()).to_degrees()
}

fn number(name: &str, or: f64) -> f64 {
    std::env::var(name).ok().and_then(|x| x.parse().ok()).unwrap_or(or)
}

fn settings() -> Vec<(String, waves::Settings)> {
    let Ok(text) = std::env::var("CENSUS_WAVES") else { return vec![("waves".into(), waves::Settings::default())] };
    text.split(';')
        .map(|s| {
            let x: Vec<f64> = s.split(',').map(|x| x.trim().parse().expect("CENSUS_WAVES")).collect();
            let [first, reach, uneven, loose, half, told, stays, starts, join, steady, rounds] = x[..] else {
                panic!("CENSUS_WAVES: {s}: eleven numbers")
            };
            let set = waves::Settings {
                first: first as usize,
                reach: reach as usize,
                uneven,
                loose,
                half,
                told,
                stays,
                starts,
                join: join > 0.0,
                steady: steady > 0.0,
                rounds: rounds as usize,
                ..Default::default()
            };
            (format!("waves {s}"), set)
        })
        .collect()
}

fn part(dir: &Path, most: f64, sets: &[(String, waves::Settings)]) -> Result<Vec<Found>, String> {
    let path = step::mesh_path(dir).ok_or("no mesh")?;
    if std::fs::metadata(&path).map_err(|e| e.to_string())?.len() as f64 > 84.0 + 50.0 * most {
        return Err("too large".into());
    }
    let mesh = Mesh::new(stl::load(&path)?)?;
    if mesh.count as f64 > most {
        return Err("too large".into());
    }
    if (mesh.count as f64) <= number("CENSUS_LEAST", 0.0) {
        return Err("too small".into());
    }
    let step = step::parse(&step::read_original(dir)?)?;
    if !groups::all_analytic(&step.face_types) {
        return Err("freeform faces".into());
    }
    let truth = label(&mesh, &step)?;
    if truth.kind.is_empty() {
        return Err("not annotated".into());
    }
    let none = Watch::none();
    let timed = |f: &dyn Fn() -> Vec<bool>| {
        let (r, spent) = work::on_one_thread(f);
        (r, spent.seconds)
    };
    let edges = borders::find(&mesh, &none).map_err(|e| e.to_string())?.edges;
    let mut runs = vec![timed(&|| {
        let b = borders::find(&mesh, &none).unwrap();
        b.edges.iter().map(|e| b.chains[e.chain].class.border()).collect()
    })];
    let m = timed(&|| {
        if std::env::var("CENSUS_SKIP").is_ok() {
            return vec![false; edges.len()];
        }
        let r = merged::regions(&mesh, &none).unwrap();
        r.edges.iter().map(|e| e.crease_inside || r.region[e.facets[0]] != r.region[e.facets[1]]).collect()
    });
    // its borders between facets that bend, those the pattern alone tells left out
    let bending = m.0.iter().zip(&edges).map(|(&x, e)| x && e.bend.abs() > e.rounding).collect();
    runs.extend([(bending, m.1), m]);
    for (_, set) in sets {
        runs.push(timed(&|| waves::find_with(&mesh, set, &none).unwrap().edges.iter().map(|e| e.class.border()).collect()));
    }
    let class: Vec<Option<usize>> = edges
        .iter()
        .map(|e| {
            let [a, b] = e.facets.map(|f| truth.label[f]);
            if a == usize::MAX || b == usize::MAX {
                return None;
            }
            let middle = scale(add(e.ends[0], e.ends[1]), 0.5);
            Some(if a == b {
                0
            } else if turn(&truth.surface[a], &truth.surface[b], middle, 1e-6 * mesh.diagonal) <= SMOOTH {
                1
            } else if e.bend.abs() <= BEND_MAX {
                2
            } else {
                3
            })
        })
        .collect();
    if let Ok(to) = std::env::var("CENSUS_DUMP") {
        dump(&Path::new(&to).join(dir.file_name().unwrap()), &mesh, &class, &sets[0].1);
    }
    if std::env::var("CENSUS_NEAR").is_ok() {
        near(&mesh, &truth, &class, &sets[0].1);
    }
    if std::env::var("CENSUS_WHY").is_ok() {
        for (name, set) in sets {
            why(name, &mesh, &truth, &class, set);
        }
    }
    if std::env::var("CENSUS_SHOW").is_ok_and(|x| dir.ends_with(&x)) {
        show(&mesh, &truth, &class, &sets[0].1);
    }
    Ok(runs
        .into_iter()
        .map(|(said, seconds)| {
            assert_eq!(said.len(), edges.len());
            let mut f = Found { seconds, ..Default::default() };
            for ((e, c), said) in edges.iter().zip(&class).zip(said) {
                let Some(c) = *c else { continue };
                // the finders' own ground: edges past BEND_MAX are creases to all of them
                if e.bend.abs() > BEND_MAX && c != 3 {
                    continue;
                }
                f.all[c] += e.length / mesh.diagonal;
                f.said[c] += if said { e.length / mesh.diagonal } else { 0.0 };
            }
            f
        })
        .collect())
}

/// One part's edges at and between its smooth borders, told alike counted together: the class, the faces' kinds, the
/// facets, the bend and its votes (CENSUS_SHOW=<part>).
fn show(mesh: &Mesh, truth: &Truth, class: &[Option<usize>], set: &waves::Settings) {
    let mut lines: BTreeMap<String, (usize, f64)> = BTreeMap::new();
    for (e, c) in waves::find_with(mesh, set, &Watch::none()).unwrap().edges.iter().zip(class) {
        let Some(c) = *c else { continue };
        if c == 3 || (c == 0 && e.bend.abs() < 0.01 && e.class != waves::Class::Stopped) {
            continue;
        }
        let kinds = e.facets.map(|f| format!("{:?}", truth.kind[truth.label[f]]));
        let score = |k: usize| if e.arrived[k] > 0.0 { format!("{:.1} of {:.1}", e.stopped[k], e.arrived[k]) } else { "-".into() };
        let angle = e.angle.map_or("angle ?".into(), |[a, off]| format!("angle {a:.2} +-{off:.2}"));
        let wide = e.facets.map(|f| 2.0 * mesh.areas[f] / e.length);
        let line = format!(
            "{:8} {:9} {:9} wide {:.3} {angle} bend {:8.4}  {:14} {:14} {:?}",
            CLASSES[c],
            kinds[0],
            kinds[1],
            wide[0] / wide[1],
            e.bend,
            score(0),
            score(1),
            e.class
        );
        let l = lines.entry(line).or_default();
        l.0 += 1;
        l.1 += e.length / mesh.diagonal;
    }
    let mut lines: Vec<_> = lines.into_iter().collect();
    lines.sort_by(|a, b| b.1.1.total_cmp(&a.1.1));
    for (l, (n, long)) in lines.iter().take(4000) {
        println!("{l}  x{n}, {long:.2}");
    }
}

/// The longest edges told wrong, each with its faces, its facets and their other edges (CENSUS_NEAR=1).
fn near(mesh: &Mesh, truth: &Truth, class: &[Option<usize>], set: &waves::Settings) {
    let edges = waves::find_with(mesh, set, &Watch::none()).unwrap().edges;
    let mut of: Vec<Vec<usize>> = vec![Vec::new(); mesh.count];
    for (i, e) in edges.iter().enumerate() {
        e.facets.iter().for_each(|&f| of[f].push(i));
    }
    let wrong = |i: &usize| match class[*i] {
        Some(0) => edges[*i].class == waves::Class::Stopped,
        Some(1 | 2) => !edges[*i].class.border(),
        _ => false,
    };
    let mut list: Vec<usize> = (0..edges.len()).filter(wrong).collect();
    list.sort_by(|&a, &b| edges[b].length.total_cmp(&edges[a].length));
    let say = |i: usize| {
        let e = &edges[i];
        let votes = [0, 1].map(|k| format!("{:.1}/{:.1}", e.stopped[k], e.arrived[k]));
        let angle = e.angle.map_or("?".into(), |[a, off]| format!("{a:.2}+-{off:.2}"));
        let what = class[i].map_or("-", |c| CLASSES[c]);
        format!("{what} long {:.4} bend {:.3} votes {} {} angle {angle} {:?}", e.length / mesh.diagonal, e.bend, votes[0], votes[1], e.class)
    };
    let mut seen = std::collections::BTreeSet::new();
    for i in list {
        let faces = edges[i].facets.map(|f| truth.label[f]);
        if seen.len() >= 6 || !seen.insert((faces[0].min(faces[1]), faces[0].max(faces[1]))) {
            continue;
        }
        println!("WRONG {}", say(i));
        for f in edges[i].facets {
            let l = truth.label[f];
            let n = truth.label.iter().filter(|&&x| x == l).count();
            println!(
                "   facet {f} high {:.5} of face {l} ({n} facets) {:?}",
                2.0 * mesh.areas[f] / edges[i].length / mesh.diagonal,
                truth.surface[l]
            );
            of[f].iter().filter(|&&j| j != i).for_each(|&j| println!("      {}", say(j)));
        }
    }
}

/// What each finder says of every edge up to BEND_MAX that is a border or bends, for a study of their votes
/// (CENSUS_DUMP=<folder>, a file a part): DUMPED little-endian f32 an edge.
fn dump(to: &Path, mesh: &Mesh, class: &[Option<usize>], set: &waves::Settings) {
    const DUMPED: usize = 16;
    let none = Watch::none();
    let found = borders::find(mesh, &none).unwrap();
    let front = waves::find_with(mesh, set, &none).unwrap().edges;
    let regions = merged::regions(mesh, &none).unwrap();
    let like = painting::likeness(mesh, &none).unwrap();
    let mut junction = vec![None; found.edges.len()];
    for j in &regions.junctions {
        for &e in &j.edges {
            junction[e as usize] = Some(j);
        }
    }
    let mut out: Vec<u8> = Vec::new();
    for (i, e) in found.edges.iter().enumerate() {
        let (Some(c), w, m) = (class[i], &front[i], &regions.edges[i]) else { continue };
        assert!(e.facets == w.facets && e.facets == m.facets);
        // waves.rs scores a flat piece's inside edges 0
        let flat = w.score == Some(0.0);
        if e.bend.abs() > BEND_MAX || (c == 0 && flat) {
            continue;
        }
        let [f, g] = e.facets;
        let best = usize::from(w.arrived[1] > w.arrived[0]);
        let or = |x: Option<f64>| x.unwrap_or(f64::NAN);
        let row: [f64; DUMPED] = [
            c as f64,
            e.chain as f64,
            e.length / mesh.diagonal,
            e.bend,
            f64::from(u8::from(flat)),
            f64::from(u8::from(w.class.border())),
            or(w.score),
            w.arrived[best],
            w.stopped[best] / w.arrived[best],
            or(w.angle.map(|[a, off]| (a / off).abs())),
            f64::from(u8::from(m.crease_inside || regions.region[f] != regions.region[g])),
            or(junction[i].map(|j| merged::Decided::ALL.iter().position(|&d| d == j.decided).unwrap() as f64)),
            or(junction[i].and_then(|j| j.turning)),
            or(junction[i].and_then(|j| j.pattern)),
            f64::from(u8::from(like.owner[f] != like.owner[g])),
            untessellator::similarity::score(mesh, f, g),
        ];
        out.extend(row.iter().flat_map(|&x| (x as f32).to_le_bytes()));
    }
    std::fs::write(to, out).unwrap();
}

/// By setting, mistake and its cause: the length (diagonals) and the parts it is in.
static WHY: Mutex<BTreeMap<(String, String), (f64, usize)>> = Mutex::new(BTreeMap::new());

/// Why each smooth border missed was missed, and what each false one is (CENSUS_WHY=1).
fn why(name: &str, mesh: &Mesh, truth: &Truth, class: &[Option<usize>], set: &waves::Settings) {
    let mut facets = vec![0usize; truth.kind.len()];
    for &l in truth.label.iter().filter(|&&l| l != usize::MAX) {
        facets[l] += 1;
    }
    let mut here: BTreeMap<String, f64> = BTreeMap::new();
    for (e, c) in waves::find_with(mesh, set, &Watch::none()).unwrap().edges.iter().zip(class) {
        let (Some(c), said) = (*c, e.class == waves::Class::Stopped) else { continue };
        if !(c == 1 && !e.class.border() || c == 0 && said) {
            continue;
        }
        let known = (0..2).filter(|&k| e.arrived[k] >= set.told).count();
        let k = usize::from(e.arrived[1] > e.arrived[0]);
        let share = if known > 0 { e.stopped[k] / e.arrived[k] } else { 0.0 };
        let cause = match (known, share) {
            (0, _) => "no side knows",
            (_, x) if x < set.stays => "the fronts pass",
            _ if e.angle.is_some_and(|[a, off]| a.abs() > set.half * off) => "the sides do not explain it",
            (1, _) => "stopped, one side knows",
            _ => "stopped, both know",
        };
        let few = if e.facets.iter().any(|&f| facets[truth.label[f]] <= 6) { ", a face of 6 facets or fewer" } else { "" };
        let mut kinds = e.facets.map(|f| format!("{:?}", truth.kind[truth.label[f]]));
        kinds.sort();
        let what = if c == 1 { "missed" } else { "false " };
        for key in [format!("{what} by cause  {cause}{few}"), format!("{what} by faces  {}", kinds.join(" / "))] {
            *here.entry(key).or_default() += e.length / mesh.diagonal;
        }
    }
    let mut all = WHY.lock().unwrap();
    for (key, long) in here {
        let x = all.entry((name.to_string(), key)).or_default();
        x.0 += long;
        x.1 += 1;
    }
}

#[test]
#[ignore = "a study: run by hand"]
fn borders_census() {
    let (most, sets) = (number("CENSUS_MOST", 20_000.0), settings());
    let half = std::env::var("CENSUS_HALF").unwrap_or_default();
    let mut dirs: Vec<PathBuf> = [GALLERY.dir(), ANNOTATED.dir()]
        .iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flat_map(|d| d.filter_map(|e| e.ok()).map(|e| e.path()))
        .filter(|d| step::mesh_path(d).is_some())
        .filter(|d| {
            let name = d.file_name().unwrap().to_string_lossy();
            let held = name.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b))) >> 3 & 1 == 1;
            let named = std::env::var("CENSUS_ONLY").is_ok_and(|x| !x.split(',').any(|x| x == name));
            !named && (half.is_empty() || held == (half == "held"))
        })
        .collect();
    dirs.sort();
    let next = AtomicUsize::new(0);
    let rows: Mutex<BTreeMap<String, Result<Vec<Found>, String>>> = Mutex::default();
    let threads = number("CENSUS_THREADS", 6.0) as usize;
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                while let Some(d) = dirs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let r = part(d, most, &sets);
                    rows.lock().unwrap().insert(d.file_name().unwrap().to_string_lossy().into_owned(), r);
                }
            });
        }
    });
    let rows = rows.into_inner().unwrap();
    let mut left: BTreeMap<&str, usize> = BTreeMap::new();
    for e in rows.values().filter_map(|r| r.as_ref().err()) {
        *left.entry(if e.contains("not of this STEP") || e.contains("no unit") { "mesh not of its STEP" } else { e }).or_default() += 1;
    }
    let good: Vec<(&String, &Vec<Found>)> = rows.iter().filter_map(|(n, r)| r.as_ref().ok().map(|r| (n, r))).collect();
    println!("{} parts scored; left out: {left:?}", good.len());
    let names: Vec<String> = ["borders", "merged, bending", "merged"].map(String::from).into_iter().chain(sets.into_iter().map(|s| s.0)).collect();
    println!("found of the border length, and right of what is said (%), edges up to BEND_MAX; smooth: the others left out");
    let mut table = String::new();
    for (k, name) in names.iter().enumerate() {
        let mut t = Found::default();
        for (part, r) in &good {
            let f = r[k];
            t.seconds += f.seconds;
            write!(table, "{part}\t{name}\t{:.4}", f.seconds).unwrap();
            for c in 0..4 {
                t.all[c] += f.all[c];
                t.said[c] += f.said[c];
                write!(table, "\t{:.5}\t{:.5}", f.all[c], f.said[c]).unwrap();
            }
            table.push('\n');
        }
        let share = |a: f64, b: f64| 100.0 * a / b;
        // each part alike, whatever its borders' length: those with smooth borders, and those with any said
        let mean = |f: &dyn Fn(&Found) -> f64| {
            let v: Vec<f64> = good.iter().map(|(_, r)| f(&r[k])).filter(|x| x.is_finite()).collect();
            100.0 * v.iter().sum::<f64>() / v.len() as f64
        };
        let by_part = (mean(&|f| f.said[1] / f.all[1]), mean(&|f| (f.said[1] + f.said[2]) / (f.said[0] + f.said[1] + f.said[2])));
        let (a, s) = (t.all, t.said);
        println!(
            "{name:36} smooth {:5.1} / {:5.1}   shallow found {:5.1}   both {:5.1} / {:5.1}   false {:8.2}   {:.1} s   by part {:.1} / {:.1}",
            share(s[1], a[1]),
            share(s[1], s[0] + s[1]),
            share(s[2], a[2]),
            share(s[1] + s[2], a[1] + a[2]),
            share(s[1] + s[2], s[0] + s[1] + s[2]),
            s[0],
            t.seconds,
            by_part.0,
            by_part.1
        );
        if k == 0 {
            println!("  lengths: {}", CLASSES.iter().zip(a).map(|(c, x)| format!("{c} {x:.1}")).collect::<Vec<_>>().join(", "));
        }
    }
    let to = root().join(format!("target/borders-census{half}-{most}.tsv"));
    std::fs::write(&to, table).unwrap();
    for ((name, key), (long, parts)) in WHY.lock().unwrap().iter() {
        println!("why {name}  {key:64} {long:8.2} in {parts} parts");
    }
    println!("by part: {}", to.display());
}
