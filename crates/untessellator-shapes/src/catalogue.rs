//! The shapes by number, for a caller that cannot name a function (the web page): each with its parameters, every one a
//! number with its default and its range, and the changes any of them may take after ([`CHANGES`]). [`made`] checks the
//! numbers, so nothing given makes it panic or fill the memory; [`json`] is the catalogue as the page reads it.
//!
//! The shapes are made as the tests make them, then as an STL would hold them: rounded to float32, a corner that a full
//! turn or an apex brings back a rounding off laid on the one it meets, and the facets this leaves without an area
//! dropped. So a full turn closes, and the changes, drawn by a corner's exact position, keep it closed.

use super::{Profile, Soup, cone, cylinder, cylinder_fan_capped, exact_key, gridded_box, plane, sphere, steps, torus, uneven_cylinder};

/// The most facets a shape is made of: an STL of 25 MB.
pub const MOST_FACETS: f64 = 500_000.0;

/// A parameter: a number from `min` to `max`, a whole one where `whole` (from 0 to 1: a switch).
#[derive(Clone, Copy, Debug)]
pub struct Param {
    /// Short, lower case, no spaces: the file's name is made of it.
    pub id: &'static str,
    pub name: &'static str,
    /// "mm", "°" or none.
    pub unit: &'static str,
    pub default: f64,
    pub min: f64,
    pub max: f64,
    pub whole: bool,
}

/// A shape: its parameters, and how it is made from their values, in order.
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    pub id: &'static str,
    pub name: &'static str,
    /// What it is, in a line.
    pub what: &'static str,
    pub params: &'static [Param],
    /// How many facets it will have, at most.
    facets: fn(&[f64]) -> f64,
    make: fn(&[f64]) -> Result<Soup, String>,
}

/// A length, mm.
const fn mm(id: &'static str, name: &'static str, default: f64) -> Param {
    Param { id, name, unit: "mm", default, min: 0.001, max: 10_000.0, whole: false }
}

/// A length that may be 0, mm.
const fn mm0(id: &'static str, name: &'static str, default: f64) -> Param {
    Param { min: 0.0, ..mm(id, name, default) }
}

/// An angle, degrees.
const fn deg(id: &'static str, name: &'static str, default: f64, min: f64, max: f64) -> Param {
    Param { id, name, unit: "°", default, min, max, whole: false }
}

/// How many: steps along something.
const fn count(id: &'static str, name: &'static str, default: f64) -> Param {
    Param { id, name, unit: "", default, min: 1.0, max: 5000.0, whole: true }
}

const fn turn(default: f64) -> Param {
    deg("turn", "Turn about the axis", default, 1.0, 360.0)
}

const fn columns(default: f64) -> Param {
    count("columns", "Columns round it", default)
}

/// The changes any shape may take, in the order they are made; as they are by default, none.
pub const CHANGES: &[Param] = &[
    Param { id: "split", name: "Edges split (share)", unit: "", default: 0.0, min: 0.0, max: 1.0, whole: false },
    Param { id: "from", name: "Split no nearer the start than", unit: "", default: 0.3, min: 0.001, max: 0.999, whole: false },
    Param { id: "to", name: "Split no farther than", unit: "", default: 0.7, min: 0.001, max: 0.999, whole: false },
    Param { id: "flip", name: "Diagonals flipped (share)", unit: "", default: 0.0, min: 0.0, max: 1.0, whole: false },
    mm0("noise", "Noise", 0.0),
    Param { id: "shuffle", name: "Facets shuffled", unit: "", default: 0.0, min: 0.0, max: 1.0, whole: true },
    Param { id: "seed", name: "Seed", unit: "", default: 1.0, min: 0.0, max: 1_000_000.0, whole: true },
    Param { id: "scale", name: "Scale", unit: "", default: 1.0, min: 0.0001, max: 1000.0, whole: false },
    deg("tilt", "Turned about x, then z", 0.0, -360.0, 360.0),
    Param { min: -10_000.0, ..mm("x", "Moved along x", 0.0) },
    Param { min: -10_000.0, ..mm("y", "Moved along y", 0.0) },
    Param { min: -10_000.0, ..mm("z", "Moved along z", 0.0) },
];

/// A count, checked whole and within its range by [`checked`].
fn n(v: f64) -> usize {
    v as usize
}

/// The parameters are not those of the shape: a bug of the table's.
fn odd() -> String {
    "the shape's parameters are not the ones it is made from".into()
}

fn need(holds: bool, what: &str) -> Result<(), String> {
    if holds { Ok(()) } else { Err(what.into()) }
}

/// `p` turned about z, no point of it across the axis.
fn revolved(p: &Profile, turn: f64, columns: f64) -> Result<Soup, String> {
    need(p.points.iter().all(|q| q.0 > -1e-9), "the profile crosses the axis: make it wider, or its last part shorter")?;
    Ok(p.revolve(&steps(0.0, turn, n(columns))).soup)
}

/// The shapes: the page tells one by its place here.
pub const SHAPES: &[Shape] = &[
    Shape {
        id: "plane",
        name: "Plane",
        what: "A flat rectangle of quads, each split in two.",
        params: &[mm("width", "Width", 4.0), mm("depth", "Depth", 3.0), count("nx", "Columns", 4.0), count("ny", "Rows", 3.0)],
        facets: |v| 2.0 * v[2] * v[3],
        make: |v| {
            let [w, h, nx, ny] = *v else { return Err(odd()) };
            Ok(plane(w, h, n(nx), n(ny)))
        },
    },
    Shape {
        id: "cylinder",
        name: "Cylinder",
        what: "A cylinder's wall, open at both ends.",
        params: &[mm("radius", "Radius", 5.0), mm("height", "Height", 4.0), turn(360.0), count("rows", "Rows", 1.0), columns(48.0)],
        facets: |v| 2.0 * v[3] * v[4],
        make: |v| {
            let [r, h, turn, rows, cols] = *v else { return Err(odd()) };
            Ok(cylinder(r, h, n(rows), 0.0, turn, n(cols)))
        },
    },
    Shape {
        id: "capped",
        name: "Cylinder with a fan cap",
        what: "A whole cylinder closed at its top by a flat cap cut as a fan from one corner; open below.",
        params: &[mm("radius", "Radius", 3.0), mm("height", "Height", 2.0), count("rows", "Rows", 2.0), Param { min: 3.0, ..columns(48.0) }],
        facets: |v| (2.0 * v[2] + 1.0) * v[3],
        make: |v| {
            let [r, h, rows, cols] = *v else { return Err(odd()) };
            Ok(cylinder_fan_capped(r, h, n(rows), n(cols)))
        },
    },
    Shape {
        id: "uneven",
        name: "Cylinder, unevenly cut",
        what: "Even chords, but facets that slant over two of them, a row one way and a row the other.",
        params: &[
            mm("radius", "Radius", 1.0),
            deg("chord", "Chord", 30.0, 0.1, 90.0),
            Param { min: 2.0, ..columns(6.0) },
            mm("rise", "Row height", 1.0),
            count("rows", "Rows", 6.0),
        ],
        facets: |v| 2.0 * v[2] * v[4],
        make: |v| {
            let [r, chord, cols, rise, rows] = *v else { return Err(odd()) };
            need(chord * cols <= 360.0 + 1e-9, "the chords go more than once round: fewer columns, or a smaller chord")?;
            let skews: Vec<i32> = [1, 0, -1, 0].into_iter().cycle().take(n(rows)).collect();
            Ok(uneven_cylinder(r, chord, n(cols), rise, &skews))
        },
    },
    Shape {
        id: "cone",
        name: "Cone",
        what: "A cone's wall, open at both ends; a radius of 0 makes an apex.",
        params: &[
            mm0("radius", "Radius below", 5.0),
            mm0("top", "Radius above", 2.0),
            mm("height", "Height", 4.0),
            turn(360.0),
            count("rows", "Rows", 3.0),
            columns(48.0),
        ],
        facets: |v| 2.0 * v[4] * v[5],
        make: |v| {
            let [r0, r1, h, turn, rows, cols] = *v else { return Err(odd()) };
            need(r0 > 0.0 || r1 > 0.0, "one of the cone's radii must be more than 0")?;
            Ok(cone(r0, r1, h, n(rows), 0.0, turn, n(cols)))
        },
    },
    Shape {
        id: "sphere",
        name: "Sphere",
        what: "A sphere's band between two latitudes; from -90 to 90 the whole of it.",
        params: &[
            mm("radius", "Radius", 5.0),
            deg("south", "From latitude", -40.0, -90.0, 90.0),
            deg("north", "To latitude", 40.0, -90.0, 90.0),
            turn(360.0),
            count("rows", "Rows", 6.0),
            columns(48.0),
        ],
        facets: |v| 2.0 * v[4] * v[5],
        make: |v| {
            let [r, south, north, turn, rows, cols] = *v else { return Err(odd()) };
            need(north > south, "the sphere's second latitude must be above its first")?;
            Ok(sphere(r, south, north, n(rows), 0.0, turn, n(cols)))
        },
    },
    Shape {
        id: "torus",
        name: "Torus",
        what: "A torus, or a part of its tube: 0° is its outer equator, 90° its top.",
        params: &[
            mm("major", "Radius to the tube's middle", 10.0),
            mm("minor", "Tube radius", 2.0),
            deg("tube0", "Tube from", 0.0, -360.0, 360.0),
            deg("tube1", "Tube to", 360.0, -360.0, 360.0),
            turn(360.0),
            count("rows", "Rows round the tube", 16.0),
            columns(48.0),
        ],
        facets: |v| 2.0 * v[5] * v[6],
        make: |v| {
            let [major, minor, t0, t1, turn, rows, cols] = *v else { return Err(odd()) };
            need(minor < major, "the torus's tube must be thinner than its radius")?;
            need(t1 > t0 && t1 - t0 <= 360.0, "the tube must go from a lower angle to a higher one, once round at most")?;
            Ok(torus(major, minor, t0, t1, n(rows), 0.0, turn, n(cols)))
        },
    },
    Shape {
        id: "box",
        name: "Gridded box",
        what: "A closed box, each side a grid; with a strip width, a thin strip of cells after each inner line.",
        params: &[
            mm("width", "Width", 4.0),
            mm("depth", "Depth", 4.0),
            mm("height", "Height", 4.0),
            count("nx", "Cells along x", 4.0),
            count("ny", "Cells along y", 4.0),
            count("nz", "Cells along z", 4.0),
            mm0("strip", "Strip width (0: none)", 0.0),
        ],
        facets: |v| {
            let [x, y, z] = [v[3], v[4], v[5]].map(|c| if v[6] > 0.0 { 2.0 * c - 1.0 } else { c });
            4.0 * (x * y + y * z + z * x)
        },
        make: |v| {
            let [w, d, h, nx, ny, nz, strip] = *v else { return Err(odd()) };
            need([w / nx, d / ny, h / nz].iter().all(|&c| strip < c), "the strips must be narrower than the cells")?;
            let along = |size: f64, cells: f64| {
                let even = steps(0.0, size, n(cells));
                let mut out = Vec::with_capacity(2 * even.len());
                for (i, &x) in even.iter().enumerate() {
                    out.push(x);
                    if strip > 0.0 && i > 0 && i + 1 < even.len() {
                        out.push(x + strip);
                    }
                }
                out
            };
            Ok(Soup(gridded_box([&along(w, nx), &along(d, ny), &along(h, nz)])))
        },
    },
    Shape {
        id: "fillet",
        name: "Strip into a fillet",
        what: "A flat strip, a fillet tangent to it and a flat wall tangent to that, swept straight.",
        params: &[
            mm("width", "Strip width", 6.0),
            mm("radius", "Fillet radius", 5.0),
            deg("angle", "Fillet angle", 90.0, 1.0, 180.0),
            mm("wall", "Wall length", 10.0),
            mm("height", "Swept by", 5.0),
            count("spans", "Strip steps", 3.0),
            count("chords", "Fillet steps", 6.0),
            count("walls", "Wall steps", 2.0),
            count("rows", "Rows", 2.0),
        ],
        facets: |v| 2.0 * (v[5] + v[6] + v[7]) * v[8],
        make: |v| {
            let [w, r, angle, wall, h, spans, chords, walls, rows] = *v else { return Err(odd()) };
            let p = Profile::start((0.0, 0.0)).line((w, 0.0), n(spans)).arc((w, r), angle, n(chords)).tangent_line(wall, n(walls));
            Ok(p.extrude(h, n(rows)).soup)
        },
    },
    Shape {
        id: "cones",
        name: "Two cones at a crease",
        what: "Two cones about one axis, one on the other's rim.",
        params: &[
            mm0("radius0", "Radius below", 5.0),
            mm("radius1", "Radius at the crease", 6.0),
            mm0("radius2", "Radius above", 8.0),
            mm("height0", "Height of the lower", 3.0),
            mm("height1", "Height of the upper", 2.0),
            count("rows0", "Rows of the lower", 3.0),
            count("rows1", "Rows of the upper", 3.0),
            turn(90.0),
            columns(12.0),
        ],
        facets: |v| 2.0 * (v[5] + v[6]) * v[8],
        make: |v| {
            let [r0, r1, r2, h0, h1, n0, n1, turn, cols] = *v else { return Err(odd()) };
            revolved(&Profile::start((r0, 0.0)).line((r1, h0), n(n0)).line((r2, h0 + h1), n(n1)), turn, cols)
        },
    },
    Shape {
        id: "cup",
        name: "Cup",
        what: "A flat floor, a fillet, a straight wall and a cone flaring out.",
        params: &[
            mm("radius", "Wall radius", 10.0),
            mm0("hole", "Floor from radius", 2.0),
            mm("fillet", "Fillet radius", 2.0),
            mm("height", "Height of the wall's top", 8.0),
            mm0("flare", "Flare outward", 1.0),
            mm("rise", "Flare height", 2.0),
            count("floors", "Floor steps", 3.0),
            count("chords", "Fillet steps", 4.0),
            count("walls", "Wall steps", 3.0),
            count("flares", "Flare steps", 2.0),
            turn(90.0),
            columns(12.0),
        ],
        facets: |v| 2.0 * (v[6] + v[7] + v[8] + v[9]) * v[11],
        make: |v| {
            let [r, hole, f, h, flare, rise, floors, chords, walls, flares, turn, cols] = *v else { return Err(odd()) };
            need(hole < r - f, "the floor must end before the fillet begins: a smaller hole or fillet, or a wider wall")?;
            need(h > f, "the wall must be higher than its fillet")?;
            let p = Profile::start((hole, 0.0)).line((r - f, 0.0), n(floors)).arc((r - f, f), 90.0, n(chords));
            revolved(&p.line((r, h), n(walls)).line((r + flare, h + rise), n(flares)), turn, cols)
        },
    },
    Shape {
        id: "dome",
        name: "Cylinder into a dome",
        what: "A cylinder and a sphere tangent to it; at 90° the dome is whole.",
        params: &[
            mm("radius", "Radius", 5.0),
            mm("height", "Wall height", 6.0),
            deg("angle", "Dome angle", 60.0, 1.0, 90.0),
            count("walls", "Wall steps", 3.0),
            count("chords", "Dome steps", 4.0),
            turn(90.0),
            columns(12.0),
        ],
        facets: |v| 2.0 * (v[3] + v[4]) * v[6],
        make: |v| {
            let [r, h, angle, walls, chords, turn, cols] = *v else { return Err(odd()) };
            revolved(&Profile::start((r, 0.0)).line((r, h), n(walls)).arc((0.0, h), angle, n(chords)), turn, cols)
        },
    },
    Shape {
        id: "neck",
        name: "Cylinder into a cone through a fillet",
        what: "A cylinder, a fillet leaning inward and a cone, each tangent to the next.",
        params: &[
            mm("radius", "Radius", 5.0),
            mm("height", "Wall height", 4.0),
            mm("fillet", "Fillet radius", 2.0),
            deg("angle", "Fillet angle", 45.0, 1.0, 90.0),
            mm("cone", "Cone length", 4.0),
            count("walls", "Wall steps", 2.0),
            count("chords", "Fillet steps", 3.0),
            count("cones", "Cone steps", 3.0),
            turn(90.0),
            columns(12.0),
        ],
        facets: |v| 2.0 * (v[5] + v[6] + v[7]) * v[9],
        make: |v| {
            let [r, h, f, angle, cone, walls, chords, cones, turn, cols] = *v else { return Err(odd()) };
            need(f < r, "the fillet must be smaller than the cylinder's radius")?;
            let p = Profile::start((r, 0.0)).line((r, h), n(walls)).arc((r - f, h), angle, n(chords));
            revolved(&p.tangent_line(cone, n(cones)), turn, cols)
        },
    },
    Shape {
        id: "tube",
        name: "Torus into a cone",
        what: "A part of a torus's tube and a cone tangent to it.",
        params: &[
            mm("major", "Radius to the tube's middle", 10.0),
            mm("minor", "Tube radius", 2.0),
            deg("angle", "Tube angle", 60.0, 1.0, 180.0),
            mm("cone", "Cone length", 3.0),
            count("chords", "Tube steps", 4.0),
            count("cones", "Cone steps", 3.0),
            turn(90.0),
            columns(12.0),
        ],
        facets: |v| 2.0 * (v[4] + v[5]) * v[7],
        make: |v| {
            let [major, minor, angle, cone, chords, cones, turn, cols] = *v else { return Err(odd()) };
            need(minor < major, "the torus's tube must be thinner than its radius")?;
            let p = Profile::start((major + minor, 0.0)).arc((major, 0.0), angle, n(chords));
            revolved(&p.tangent_line(cone, n(cones)), turn, cols)
        },
    },
];

/// `values` those `params` take: as many, each a number within its range, a whole one where it must be.
fn checked(params: &[Param], values: &[f64]) -> Result<(), String> {
    for (p, &v) in params.iter().zip(values) {
        if !(v >= p.min && v <= p.max) {
            return Err(format!("{}: {v} is not from {} to {}", p.name, p.min, p.max));
        }
        if p.whole && v.fract() != 0.0 {
            return Err(format!("{}: {v} is not a whole number", p.name));
        }
    }
    Ok(())
}

/// As an STL would hold it: float32, a coordinate that is only a rounding off 0 laid on it (a full turn's last column
/// on its first, an apex on the axis), and the facets with two corners in one place dropped.
fn settled(s: Soup) -> Soup {
    let far = s.0.iter().fold(0.0f64, |m, x| m.max(x.abs()));
    let s = s.map(|p| p.map(|x| if x.abs() <= 1e-12 * far { 0.0 } else { x as f32 as f64 }));
    let whole = |t: &[f64; 9]| {
        let [a, b, c] = [0, 3, 6].map(|i| exact_key([t[i], t[i + 1], t[i + 2]]));
        a != b && b != c && c != a
    };
    Soup(s.0.as_chunks::<9>().0.iter().filter(|t| whole(t)).flatten().copied().collect())
}

/// Shape `shape` of [`SHAPES`] from `values`: its parameters', then those of [`CHANGES`].
pub fn made(shape: usize, values: &[f64]) -> Result<Soup, String> {
    let shape = SHAPES.get(shape).ok_or("no such shape")?;
    if values.len() != shape.params.len() + CHANGES.len() {
        return Err(format!("{} takes {} numbers, not {}", shape.name, shape.params.len() + CHANGES.len(), values.len()));
    }
    let (own, changes) = values.split_at(shape.params.len());
    checked(shape.params, own)?;
    checked(CHANGES, changes)?;
    let [split, from, to, flip, noise, shuffle, seed, scale, tilt, x, y, z] = *changes else { return Err(odd()) };
    need(from <= to, "the edges' splits must begin before they end")?;
    // each edge split adds a facet to each of its two, three edges a facet
    let facets = (shape.facets)(own) * (1.0 + 3.0 * split);
    if facets > MOST_FACETS {
        return Err(format!("about {facets:.0} facets, more than the {MOST_FACETS} a shape may have: fewer steps, or fewer splits"));
    }
    let mut s = settled((shape.make)(own)?);
    // a seed of its own for each change
    let seed = seed as u64 * 4;
    if split > 0.0 {
        s = s.split(seed, split, (from, to), |p| p);
    }
    if flip > 0.0 {
        s = s.flipped(seed + 1, flip);
    }
    if noise > 0.0 {
        s = s.noisy(seed + 2, noise);
    }
    if shuffle > 0.0 {
        s = s.shuffled(seed + 3);
    }
    if scale != 1.0 {
        s = s.scaled(scale);
    }
    if tilt != 0.0 {
        s = s.turned(tilt);
    }
    if [x, y, z] != [0.0; 3] {
        s = s.moved([x, y, z]);
    }
    let s = settled(s);
    if s.count() == 0 { Err("nothing is left of it in an STL's float32: it is too small for where it lies".into()) } else { Ok(s) }
}

/// The catalogue as JSON: {"shapes": [{id, name, what, params: [{id, name, unit, default, min, max, whole}]}],
/// "changes": [the same as params]}.
pub fn json() -> String {
    let list = |params: &[Param]| {
        let each = params.iter().map(|p| {
            format!(
                "{{\"id\":{:?},\"name\":{:?},\"unit\":{:?},\"default\":{},\"min\":{},\"max\":{},\"whole\":{}}}",
                p.id, p.name, p.unit, p.default, p.min, p.max, p.whole
            )
        });
        each.collect::<Vec<_>>().join(",")
    };
    let shapes = SHAPES.iter().map(|s| format!("{{\"id\":{:?},\"name\":{:?},\"what\":{:?},\"params\":[{}]}}", s.id, s.name, s.what, list(s.params)));
    format!("{{\"shapes\":[{}],\"changes\":[{}]}}", shapes.collect::<Vec<_>>().join(","), list(CHANGES))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(id: &str) -> usize {
        SHAPES.iter().position(|s| s.id == id).unwrap()
    }

    /// The shape's defaults and the changes', those named in `set` set.
    fn values(shape: usize, set: &[(&str, f64)]) -> Vec<f64> {
        let params = || SHAPES[shape].params.iter().chain(CHANGES);
        assert!(set.iter().all(|(id, _)| params().any(|p| p.id == *id)), "{set:?}");
        params().map(|p| set.iter().find(|(id, _)| *id == p.id).map_or(p.default, |s| s.1)).collect()
    }

    fn of(id: &str, set: &[(&str, f64)]) -> Result<Soup, String> {
        made(place(id), &values(place(id), set))
    }

    /// The edges of one facet only; every other of two.
    fn open(s: &Soup, name: &str) -> usize {
        let uses = s.edge_uses();
        assert!(uses.values().all(|&n| n == 1 || n == 2), "{name}: an edge of more than two facets");
        uses.values().filter(|&&n| n == 1).count()
    }

    const HARDER: [(&str, f64); 5] = [("split", 0.4), ("flip", 0.4), ("noise", 0.001), ("shuffle", 1.0), ("tilt", 30.0)];

    #[test]
    fn every_shape_is_made_at_its_defaults_and_changed_and_read_back_from_its_stl() {
        for (i, shape) in SHAPES.iter().enumerate() {
            for set in [&[][..], &HARDER] {
                let s = made(i, &values(i, set)).unwrap();
                open(&s, shape.id);
                let own: Vec<f64> = shape.params.iter().map(|p| p.default).collect();
                if set.is_empty() {
                    assert!(s.count() as f64 <= (shape.facets)(&own), "{}: {} facets", shape.id, s.count());
                }
                let stl = s.stl();
                assert_eq!(stl.len(), 84 + 50 * s.count());
                assert_eq!(u32::from_le_bytes([stl[80], stl[81], stl[82], stl[83]]) as usize, s.count());
                // the coordinates are float32 already: nothing lost in the file
                assert!(s.0.iter().all(|&x| x as f32 as f64 == x), "{}", shape.id);
            }
            let ids: std::collections::HashSet<_> = shape.params.iter().chain(CHANGES).map(|p| p.id).collect();
            assert_eq!(ids.len(), shape.params.len() + CHANGES.len(), "{}: two parameters of one id", shape.id);
        }
    }

    #[test]
    fn a_full_turn_closes_and_stays_closed_when_changed() {
        let whole = |more: &[(&'static str, f64)]| -> Vec<(&str, usize, Vec<(&'static str, f64)>)> {
            let with = |own: &[(&'static str, f64)]| [own, more].concat();
            vec![
                ("torus", 0, with(&[])),
                ("torus", 0, with(&[("tube0", -330.0), ("tube1", 30.0)])),
                ("torus", 0, with(&[("tube0", -180.0), ("tube1", 180.0)])),
                ("sphere", 0, with(&[("south", -90.0), ("north", 90.0)])),
                ("box", 0, with(&[("strip", 0.01)])),
                ("cylinder", 2 * 48, with(&[])),
                ("cone", 48, with(&[("top", 0.0)])),
                ("dome", 12, with(&[("turn", 360.0), ("angle", 90.0)])),
                ("uneven", 24, with(&[("columns", 12.0)])),
                ("capped", 48, with(&[])),
            ]
        };
        for (id, rim, set) in whole(&[]) {
            assert_eq!(open(&of(id, &set).unwrap(), id), rim, "{id} {set:?}");
        }
        for (id, rim, set) in whole(&HARDER) {
            let left = open(&of(id, &set).unwrap(), id);
            assert!(if rim == 0 { left == 0 } else { left >= rim && left <= 2 * rim }, "{id} {set:?}: {left} open edges");
        }
    }

    #[test]
    fn what_cannot_be_made_is_refused() {
        for (id, set, says) in [
            ("cylinder", &[("radius", 0.0)][..], "Radius"),
            ("cylinder", &[("radius", f64::NAN)], "Radius"),
            ("cylinder", &[("columns", 12.5)], "whole"),
            ("cylinder", &[("columns", 5000.0), ("rows", 5000.0)], "facets"),
            ("cylinder", &[("columns", 5000.0), ("rows", 40.0), ("split", 1.0)], "facets"),
            ("cylinder", &[("from", 0.8)], "splits"),
            ("cylinder", &[("scale", 0.0001), ("radius", 0.001), ("height", 0.001), ("x", 10_000.0), ("y", 10_000.0), ("z", 10_000.0)], "float32"),
            ("uneven", &[("columns", 13.0)], "once round"),
            ("cone", &[("radius", 0.0), ("top", 0.0)], "radii"),
            ("sphere", &[("south", 40.0)], "latitude"),
            ("torus", &[("minor", 10.0)], "thinner"),
            ("torus", &[("tube0", -10.0)], "once round"),
            ("box", &[("strip", 1.0)], "narrower"),
            ("cup", &[("hole", 8.0)], "floor"),
            ("neck", &[("cone", 20.0)], "axis"),
            ("tube", &[("angle", 180.0), ("cone", 3.0), ("minor", 9.0), ("major", 10.0), ("noise", 20_000.0)], "Noise"),
        ] {
            let said = of(id, set).expect_err(id);
            assert!(said.contains(says), "{id} {set:?}: {said}");
        }
        assert!(made(SHAPES.len(), &[]).is_err());
        assert!(made(0, &[1.0]).is_err());
    }

    /// Every parameter at its least and its most, one at a time: made or refused, never a panic.
    #[test]
    fn no_value_in_range_panics() {
        for (i, shape) in SHAPES.iter().enumerate() {
            for p in shape.params.iter().chain(CHANGES) {
                for v in [p.min, p.max] {
                    if let Ok(s) = made(i, &values(i, &[(p.id, v)])) {
                        assert!(s.count() > 0 && s.0.iter().all(|x| x.is_finite()), "{} {} {v}", shape.id, p.id);
                    }
                }
            }
        }
    }

    #[test]
    fn the_same_numbers_make_the_same_shape() {
        assert_eq!(of("cup", &HARDER).unwrap().0, of("cup", &HARDER).unwrap().0);
        assert_ne!(of("cup", &HARDER).unwrap().0, of("cup", &[&HARDER[..], &[("seed", 2.0)]].concat()).unwrap().0);
    }
}
