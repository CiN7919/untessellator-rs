//! Writes the freeform faces of the guided fit's tests (`untessellator_shapes::faces`) as solids
//! for the page: each face the top of a plate, its bottom the face moved inward along its vertex normals by THICK, its
//! sides joining the two along the face's border (and round a hole), so the border is a crease all round and Edit's
//! Add patch takes exactly the face. Binary STL, into `target/patch-shapes/` of the clone, with `shapes.txt` saying
//! which guides to draw on each and `<face>.guides.json` their points (for a scripted walk through the page).
//! Run: `cargo run --release --example patch_shapes`.

use std::fmt::Write as _;
use std::path::Path;
use untessellator_shapes::faces;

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
    let mut said = String::from("Freeform faces for Edit's Patch mode (untessellator_shapes::faces). Each file: the face is the top of a plate;\n");
    said.push_str("Edit, Add patch on the face, then Edit patch and draw the guides named (a U curve is a line of one v).\n\n");
    // the faces with their walls marked: new ones, and more sets of the others'
    let mut all = faces::all();
    for w in faces::walled() {
        match all.iter_mut().find(|s| s.file == w.file) {
            Some(s) => s.sets.extend(w.sets),
            None => all.push(w),
        }
    }
    all.extend(faces::strips());
    all.extend(faces::strips_cut());
    all.extend(faces::strips_bitten());
    all.push(faces::meshed());
    for s in all {
        // (a strip cut through: its bottom on the cylinder about the same axis, THICK under it)
        let solid = if s.file.ends_with("-cut.stl") {
            faces::cut_out(&s.tris, |p| [p[0], p[1], ((20.0 - THICK).powi(2) - p[0] * p[0]).sqrt()])
        } else {
            faces::plate(&s.tris, THICK).expect("a plate thin enough for the face")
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
