//! Writes the freeform faces of the guided fit's tests (the core's `patch/shapes.rs`, included here by path) as solids
//! for the page: each face the top of a plate, its bottom the face moved inward along its vertex normals by THICK, its
//! sides joining the two along the face's border (and round a hole), so the border is a crease all round and Edit's
//! Add patch takes exactly the face. Binary STL, into `target/patch-shapes/` of the clone, with `shapes.txt` saying
//! which guides to draw on each and `<face>.guides.json` their points (for a scripted walk through the page).
//! Run: `cargo run --release --example patch_shapes`.

#[path = "../crates/untessellator-core/src/patch/shapes.rs"]
#[allow(dead_code, reason = "the faces' true points between their vertices are for the tests, not the files")]
mod shapes;

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::Path;

/// The plate's thickness (mm): under the faces' least radius of curvature, so the bottom does not fold.
const THICK: f64 = 0.8;

type P3 = [f64; 3];

fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: P3, b: P3) -> P3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The face as a plate cut out straight down (along z), `below` giving the bottom's point under each of the top's: its
/// facets and the bottom's, turned over, and two facets a border edge for the sides, every one of them upright.
fn cut_out(tris: &[[P3; 3]], below: impl Fn(P3) -> P3) -> Vec<[P3; 3]> {
    let bits = |p: P3| p.map(f64::to_bits);
    let edges: HashMap<_, _> =
        tris.iter().flat_map(|t| [0, 1, 2].map(|k| (t[k], t[(k + 1) % 3]))).map(|(a, b)| ((bits(a), bits(b)), (a, b))).collect();
    let mut out: Vec<[P3; 3]> = tris.iter().flat_map(|t| [*t, [below(t[0]), below(t[2]), below(t[1])]]).collect();
    let mut border: Vec<_> = edges.iter().filter(|((a, b), _)| !edges.contains_key(&(*b, *a))).collect();
    border.sort_unstable_by_key(|e| *e.0);
    for (_, &(a, b)) in border {
        out.extend([[b, a, below(a)], [b, below(a), below(b)]]);
    }
    out
}

/// The face's facets made a closed plate: its vertices welded, each moved inward along its normal (the facets' normals
/// summed, weighted by area) for the bottom, the bottom's facets turned over, two facets a border edge for the sides;
/// all turned over if the plate's volume comes out negative (the face's facets turned inward).
fn plate(tris: &[[P3; 3]]) -> Vec<[P3; 3]> {
    let key = |p: P3| p.map(|x| (x * 1e9).round() as i64);
    let mut ids: HashMap<[i64; 3], usize> = HashMap::new();
    let mut points: Vec<P3> = Vec::new();
    let faces: Vec<[usize; 3]> = tris
        .iter()
        .map(|t| {
            t.map(|p| {
                *ids.entry(key(p)).or_insert_with(|| {
                    points.push(p);
                    points.len() - 1
                })
            })
        })
        .collect();
    let mut normal = vec![[0.0; 3]; points.len()];
    for f in &faces {
        let n = cross(sub(points[f[1]], points[f[0]]), sub(points[f[2]], points[f[0]]));
        for &v in f {
            normal[v] = [normal[v][0] + n[0], normal[v][1] + n[1], normal[v][2] + n[2]];
        }
    }
    let below: Vec<P3> = points
        .iter()
        .zip(&normal)
        .map(|(p, n)| {
            let l = dot(*n, *n).sqrt();
            [p[0] - THICK * n[0] / l, p[1] - THICK * n[1] / l, p[2] - THICK * n[2] / l]
        })
        .collect();
    let mut edges: HashMap<(usize, usize), usize> = HashMap::new();
    for f in &faces {
        for k in 0..3 {
            *edges.entry((f[k], f[(k + 1) % 3])).or_insert(0) += 1;
        }
    }
    let mut out = Vec::with_capacity(2 * faces.len() + 2 * edges.len());
    for f in &faces {
        out.push(f.map(|v| points[v]));
        out.push([below[f[0]], below[f[2]], below[f[1]]]);
    }
    let mut border: Vec<(usize, usize)> = edges.keys().filter(|&&(a, b)| !edges.contains_key(&(b, a))).copied().collect();
    border.sort_unstable();
    for (a, b) in border {
        out.push([points[b], points[a], below[a]]);
        out.push([points[b], below[a], below[b]]);
    }
    let volume: f64 = out.iter().map(|t| dot(t[0], cross(t[1], t[2]))).sum();
    if volume < 0.0 {
        for t in &mut out {
            t.swap(1, 2);
        }
    }
    out
}

fn stl(tris: &[[P3; 3]]) -> Vec<u8> {
    let mut b = vec![0u8; 80];
    b.extend((tris.len() as u32).to_le_bytes());
    for t in tris {
        let n = cross(sub(t[1], t[0]), sub(t[2], t[0]));
        let l = dot(n, n).sqrt().max(f64::MIN_POSITIVE);
        for x in n.map(|x| x / l).into_iter().chain(t.iter().flatten().copied()) {
            b.extend((x as f32).to_le_bytes());
        }
        b.extend([0, 0]);
    }
    b
}

fn main() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join("patch-shapes");
    std::fs::create_dir_all(&dir).expect("target/patch-shapes made");
    let mut said = String::from("Freeform faces for Edit's Patch mode (the core's patch/shapes.rs). Each file: the face is the top of a plate;\n");
    said.push_str("Edit, Add patch on the face, then Edit patch and draw the guides named (a U curve is a line of one v).\n\n");
    // the faces with their walls marked: new ones, and more sets of the others'
    let mut all = shapes::all();
    for w in shapes::walled() {
        match all.iter_mut().find(|s| s.file == w.file) {
            Some(s) => s.sets.extend(w.sets),
            None => all.push(w),
        }
    }
    all.extend(shapes::strips());
    all.extend(shapes::strips_cut());
    all.extend(shapes::strips_bitten());
    all.push(shapes::meshed());
    for s in all {
        // (a strip cut through: its bottom on the cylinder about the same axis, THICK under it)
        let solid = if s.file.ends_with("-cut.stl") {
            cut_out(&s.tris, |p| [p[0], p[1], ((20.0 - THICK).powi(2) - p[0] * p[0]).sqrt()])
        } else {
            plate(&s.tris)
        };
        std::fs::write(dir.join(s.file), stl(&solid)).expect("file written");
        let _ = writeln!(said, "{}: {} ({} facets on the face, {} in all)", s.file, s.name, s.tris.len(), solid.len());
        for (set, lines) in &s.sets {
            let _ = writeln!(said, "  {set}:");
            for l in lines {
                let at = |p: Option<&P3>| p.map_or(String::new(), |p| format!("({:.2}, {:.2}, {:.2})", p[0], p[1], p[2]));
                let way = if l.u { "U" } else { "V" };
                let jump = if l.jump { ", a curvature break" } else { "" };
                let _ = writeln!(
                    said,
                    "    a {way} curve{jump}, {} edges, from {} to {}",
                    l.points.len().saturating_sub(1),
                    at(l.points.first()),
                    at(l.points.last())
                );
            }
        }
        // the guide sets as JSON, beside the file: { sets: [{ name, guides: [{ way, jump, points: [[x, y, z]] }] }] }
        let sets: Vec<String> = s
            .sets
            .iter()
            .map(|(set, lines)| {
                let guides: Vec<String> = lines
                    .iter()
                    .map(|l| {
                        let points: Vec<String> = l.points.iter().map(|p| format!("[{},{},{}]", p[0], p[1], p[2])).collect();
                        format!("{{\"way\":\"{}\",\"jump\":{},\"points\":[{}]}}", if l.u { "u" } else { "v" }, l.jump, points.join(","))
                    })
                    .collect();
                format!("{{\"name\":\"{}\",\"guides\":[{}]}}", set.replace('"', "'"), guides.join(","))
            })
            .collect();
        let json = dir.join(s.file.replace(".stl", ".guides.json"));
        std::fs::write(&json, format!("{{\"sets\":[{}]}}\n", sets.join(","))).expect("guides written");
        println!("wrote {} and {}", dir.join(s.file).display(), json.display());
    }
    std::fs::write(dir.join("shapes.txt"), said).expect("shapes.txt written");
    println!("wrote {}", dir.join("shapes.txt").display());
}
