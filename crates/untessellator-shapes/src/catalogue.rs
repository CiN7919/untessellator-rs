//! The shapes by number, for a caller that cannot name a function (the web page): each with its parameters, every one a
//! number with its default and its range, and the changes any of them may take after ([`CHANGES`]). [`made`] checks the
//! numbers, so nothing given makes it panic or fill the memory; [`json`] is the catalogue as the page reads it.
//!
//! The shapes are made as the tests make them, then as an STL would hold them: rounded to float32, a corner that a full
//! turn or an apex brings back a rounding off laid on the one it meets, and the facets this leaves without an area
//! dropped. So a full turn closes, and the changes, drawn by a corner's exact position, keep it closed.

use super::faces::{self, Blend, Bump, EllipsoidHole, EllipsoidSix, Helicoid, Loft, LongStrip, P3, Quad, Strip, Sweep, ThreeSided, TorusL};
use super::{
    Profile, Soup, cone, cone_flat_ended, cylinder, cylinder_fan_capped, exact_key, field, flat_bend, gridded_box, plane, sphere, steps, topped_box,
    torus, uneven_cylinder,
};

use std::f64::consts::{PI, TAU};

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

/// What the shapes are listed under, those of one group side by side in [`SHAPES`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    /// One surface a CAD part is made of, or a box.
    Primitive,
    /// Such surfaces met tangent or at a crease.
    Joined,
    /// With a face that is none of them.
    Curved,
}

impl Group {
    pub fn name(self) -> &'static str {
        match self {
            Group::Primitive => "Basic primitives",
            Group::Joined => "Primitives joined",
            Group::Curved => "Curved faces",
        }
    }
}

/// A shape: its parameters, and how it is made from their values, in order.
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    pub id: &'static str,
    pub name: &'static str,
    pub group: Group,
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

/// An angle the tests give in radians, so that the default is theirs to the last bit.
const fn rad(id: &'static str, name: &'static str, default: f64, min: f64, max: f64) -> Param {
    Param { unit: "rad", ..deg(id, name, default, min, max) }
}

/// A length either way, mm.
const fn off(id: &'static str, name: &'static str, default: f64) -> Param {
    Param { min: -10_000.0, ..mm(id, name, default) }
}

/// A number of no unit.
const fn plain(id: &'static str, name: &'static str, default: f64, min: f64, max: f64) -> Param {
    Param { id, name, unit: "", default, min, max, whole: false }
}

/// A freeform face's thickness: a plate, closed, the face its top.
const THICK: Param = mm0("thick", "Thickness (0: the face alone)", 0.8);
/// How far a face's inner nodes are moved, and which draw of them and of the cells' diagonals it is.
const JITTER: Param = plain("jitter", "Nodes moved (share of a cell)", 0.3, 0.0, 0.45);
const DRAW: Param = Param { max: 1_000_000.0, ..count("draw", "Draw of its nodes and diagonals", 1.0) };

/// The most facets a plate of a face of `face` facets with `border` edges has.
fn plated(face: f64, border: f64) -> f64 {
    2.0 * face + 2.0 * border
}

/// The face as the page opens it: alone, or the top of a plate `thick` through.
fn solid(tris: Vec<[P3; 3]>, thick: f64) -> Result<Soup, String> {
    let tris = if thick > 0.0 { faces::plate(&tris, thick).ok_or("it bends too tightly for a plate this thick: make it thinner")? } else { tris };
    Ok(Soup(tris.into_iter().flatten().flatten().collect()))
}

/// The area of the facets seen from above, those facing down taken off.
fn seen(tris: &[[P3; 3]]) -> f64 {
    tris.iter().map(|[a, b, c]| 0.5 * ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]))).sum()
}

/// `corners` well within the outline of an ellipsoid of these half axes.
fn on_top(half: [f64; 3], corners: &[[f64; 2]]) -> Result<(), String> {
    let within = |c: &[f64; 2]| (c[0] / half[0]).powi(2) + (c[1] / half[1]).powi(2) < 0.95;
    need(corners.iter().all(within), "the piece reaches past the ellipsoid's side: make it smaller, or the half axes longer")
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
    deg("rx", "Rotated about x", 0.0, -360.0, 360.0),
    deg("ry", "then about y", 0.0, -360.0, 360.0),
    deg("rz", "then about z", 0.0, -360.0, 360.0),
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
        group: Group::Primitive,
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
        group: Group::Primitive,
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
        group: Group::Primitive,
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
        group: Group::Primitive,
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
        group: Group::Primitive,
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
        id: "flat-ended",
        name: "Cone with a flat end",
        group: Group::Primitive,
        what: "A chamfer's cone in one row, its narrow end closed by a flat face whose corners all lie on the rim.",
        params: &[
            mm("r0", "Wide radius", 5.0),
            mm("r1", "Narrow radius", 4.4),
            mm("height", "Height", 0.6),
            turn(90.0),
            Param { min: 3.0, ..columns(31.0) },
        ],
        facets: |v| 3.0 * v[4],
        make: |v| {
            let [r0, r1, h, turn, cols] = *v else { return Err(odd()) };
            need(r1 < r0, "the narrow end is as wide as the wide one: make it narrower")?;
            Ok(cone_flat_ended(r0, r1, h, turn, n(cols)))
        },
    },
    Shape {
        id: "sphere",
        name: "Sphere",
        group: Group::Primitive,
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
        group: Group::Primitive,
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
        group: Group::Primitive,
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
        group: Group::Joined,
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
        id: "bend",
        name: "Bend with a side face",
        group: Group::Joined,
        what: "Two flats and a round between, tangent to both, and one flat side face, cut unevenly as a mesher does.",
        params: &[
            mm("radius", "Round's radius", 5.0),
            deg("angle", "Turn of the round", 45.0, 1.0, 90.0),
            mm("slope", "Slope's length", 19.0),
            mm("wall", "Wall's length", 300.0),
            mm("width", "Width", 1.6),
        ],
        facets: |_| 55.0,
        make: |v| {
            let [radius, angle, slope, wall, width] = *v else { return Err(odd()) };
            Ok(flat_bend(radius, angle, slope, wall, width).soup)
        },
    },
    Shape {
        id: "cones",
        name: "Two cones at a crease",
        group: Group::Joined,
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
        group: Group::Joined,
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
        group: Group::Joined,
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
        group: Group::Joined,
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
        group: Group::Joined,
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
    Shape {
        id: "waved-box",
        name: "Box with a waved top",
        group: Group::Curved,
        what: "A closed box, its top a freeform surface, its other sides planes.",
        params: &[
            mm("side", "Side", 10.0),
            mm("height", "Height", 5.0),
            mm0("wave", "Wave", 0.6),
            plain("twist", "Twist (1/mm)", 0.02, -1.0, 1.0),
            count("cells", "Cells a side", 16.0),
        ],
        facets: |v| 4.0 * v[4] * v[4] + 8.0 * v[4],
        make: |v| {
            let [side, height, wave, twist, cells] = *v else { return Err(odd()) };
            let top = |x: f64, y: f64| height + wave * (0.5 * x).sin() * (0.35 * y).cos() + twist * x * y;
            let (s, _) = topped_box(side, n(cells), &top);
            // (every third number a height: 0 at the bottom's corners, never under it)
            need(
                field(0.0, side, n(cells), &top).0.iter().skip(2).step_by(3).all(|z| *z > 0.0),
                "the top dips to the bottom: make the box higher, or wave less",
            )?;
            Ok(s)
        },
    },
    Shape {
        id: "saddle",
        name: "Saddle",
        group: Group::Curved,
        what: "A freeform face bent one way along x and the other along y.",
        params: &[mm("size", "Side", 10.0), mm("radius", "Bend radius at the middle", 5.0), count("cells", "Cells a side", 20.0), THICK],
        facets: |v| plated(2.0 * v[2] * v[2], 4.0 * v[2]),
        make: |v| {
            let [size, radius, cells, thick] = *v else { return Err(odd()) };
            let s = field(-0.5 * size, size, n(cells), &|x, y| (x * x - y * y) / (2.0 * radius));
            solid(s.tris(), thick)
        },
    },
    Shape {
        id: "blend",
        name: "Blend",
        group: Group::Curved,
        what: "Two flats and the fillet between them as one face, its curvature jumping where they meet.",
        params: &[
            mm("flat", "Flat length", 6.0),
            mm("fillet", "Fillet radius", 4.0),
            mm("width", "Width", 12.0),
            plain("skew", "Skew", 0.0, -10.0, 10.0),
            count("flats", "Columns on a flat", 9.0),
            count("fillets", "Columns on the fillet", 12.0),
            count("rows", "Rows", 20.0),
            JITTER,
            DRAW,
            THICK,
        ],
        facets: |v| plated(2.0 * (2.0 * v[4] + v[5]) * v[6], 2.0 * (2.0 * v[4] + v[5] + v[6])),
        make: |v| {
            let [flat, fillet, width, skew, flats, fillets, rows, jitter, draw, thick] = *v else { return Err(odd()) };
            let d = Blend::default();
            let draw = d.draw.nth(draw as u64, jitter);
            solid(Blend { flat, fillet, width, skew, flats: n(flats), fillets: n(fillets), rows: n(rows), draw }.face().tris, thick)
        },
    },
    Shape {
        id: "torus-l",
        name: "L cut out of a torus",
        group: Group::Curved,
        what: "A doubly curved face with an L-shaped border.",
        params: &[
            mm("major", "Radius to the tube's middle", 20.0),
            mm("minor", "Tube radius", 8.0),
            rad("start", "Tube from", -0.5, -3.2, 3.2),
            rad("around", "Turn about the tube", 1.8, 0.01, 6.2),
            rad("along", "Turn about the axis", 1.2, 0.01, 6.2),
            count("cells", "Cells each way", 30.0),
            count("cut", "Cells of the L's bars", 18.0),
            JITTER,
            DRAW,
            THICK,
        ],
        facets: |v| plated(2.0 * v[5] * v[5], 4.0 * v[5]),
        make: |v| {
            let [major, minor, from, around, along, cells, cut, jitter, draw, thick] = *v else { return Err(odd()) };
            need(minor < major, "the torus's tube must be thinner than its radius")?;
            need(cut <= cells, "the L's bars have more cells than there are")?;
            let draw = TorusL::default().draw.nth(draw as u64, jitter);
            solid(TorusL { major, minor, from, along, around, cells: n(cells), cut: n(cut), draw }.face().tris, thick)
        },
    },
    Shape {
        id: "ellipsoid-six",
        name: "Six-sided piece of an ellipsoid",
        group: Group::Curved,
        what: "A doubly curved face with six sides, a fan of triangles from its top.",
        params: &[
            mm("a", "Half axis along x", 14.0),
            mm("b", "Half axis along y", 9.0),
            mm("c", "Half axis along z", 6.0),
            plain("size", "Size of the piece", 1.0, 0.001, 1000.0),
            count("cells", "Cells along a side", 12.0),
            THICK,
        ],
        facets: |v| plated(6.0 * v[4] * v[4], 6.0 * v[4]),
        make: |v| {
            let [a, b, c, size, cells, thick] = *v else { return Err(odd()) };
            let piece = EllipsoidSix { half: [a, b, c], size, cells: n(cells) };
            on_top(piece.half, &piece.corners())?;
            solid(piece.face().tris, thick)
        },
    },
    Shape {
        id: "ellipsoid-hole",
        name: "Piece of an ellipsoid with a hole",
        group: Group::Curved,
        what: "A doubly curved square face with a round hole, in rings about it; the hole moved far enough bites into its border.",
        params: &[
            mm("a", "Half axis along x", 14.0),
            mm("b", "Half axis along y", 9.0),
            mm("c", "Half axis along z", 6.0),
            off("cx", "Piece's middle, x", 1.0),
            off("cy", "Piece's middle, y", 0.5),
            mm("reach", "Half side of the square", 6.0),
            mm("hole", "Hole radius", 2.0),
            off("dx", "Hole off the piece's middle, x", 0.0),
            off("dy", "Hole off the piece's middle, y", 0.0),
            count("rings", "Rings", 10.0),
            count("spokes", "Spokes an eighth", 6.0),
            DRAW,
            THICK,
        ],
        // (a hole moved off the middle: up to 16 spokes more, at the corners, the crossings and along x and y)
        facets: |v| {
            let spokes = 8.0 * v[10] + if v[7] == 0.0 && v[8] == 0.0 { 0.0 } else { 16.0 };
            plated(2.0 * v[9] * spokes, 2.0 * spokes + 2.0 * v[9])
        },
        make: |v| {
            let [a, b, c, cx, cy, reach, hole, dx, dy, rings, spokes, draw, thick] = *v else { return Err(odd()) };
            let half = [a, b, c];
            on_top(half, &[[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]].map(|k: [f64; 2]| [cx + k[0] * reach, cy + k[1] * reach]))?;
            let draw = EllipsoidHole::default().draw.nth(draw as u64, 0.0);
            let piece = EllipsoidHole { half, at: [cx, cy], reach, hole, rings: n(rings), spokes: n(spokes), draw };
            if [dx, dy] != [0.0; 2] {
                return solid(piece.moved([dx, dy])?, thick);
            }
            need(hole < reach, "the hole is as wide as the piece: make it smaller")?;
            solid(piece.face().tris, thick)
        },
    },
    Shape {
        id: "helicoid",
        name: "Helicoid",
        group: Group::Curved,
        what: "A twisted ruled face: a straight line turned about an axis as it rises.",
        params: &[
            mm("inner", "Inner radius", 3.0),
            mm("width", "Width", 6.0),
            rad("angle", "Turn", 1.5, 0.01, 60.0),
            mm("rise", "Rise a radian", 3.0),
            count("columns", "Columns", 24.0),
            count("rows", "Rows", 30.0),
            JITTER,
            DRAW,
            THICK,
        ],
        facets: |v| plated(2.0 * v[4] * v[5], 2.0 * (v[4] + v[5])),
        make: |v| {
            let [inner, width, angle, rise, columns, rows, jitter, draw, thick] = *v else { return Err(odd()) };
            let draw = Helicoid::default().draw.nth(draw as u64, jitter);
            solid(Helicoid { inner, width, angle, rise, columns: n(columns), rows: n(rows), draw }.face().tris, thick)
        },
    },
    Shape {
        id: "loft",
        name: "Loft",
        group: Group::Curved,
        what: "A ruled face between two differently curved rails.",
        params: &[
            mm("length", "Length", 12.0),
            mm("width", "Width", 8.0),
            mm0("wave", "First rail's wave", 2.0),
            mm0("bow", "Second rail's bow, sideways", 1.2),
            plain("curl", "Second rail's curl (1/mm)", 0.12, -10.0, 10.0),
            count("columns", "Columns", 30.0),
            count("rows", "Rows", 16.0),
            JITTER,
            DRAW,
            THICK,
        ],
        facets: |v| plated(2.0 * v[5] * v[6], 2.0 * (v[5] + v[6])),
        make: |v| {
            let [length, width, wave, bow, curl, columns, rows, jitter, draw, thick] = *v else { return Err(odd()) };
            need(bow < width, "the second rail bows across the first: bow it less")?;
            let draw = Loft::default().draw.nth(draw as u64, jitter);
            solid(Loft { length, width, wave, bow, curl, columns: n(columns), rows: n(rows), draw }.face().tris, thick)
        },
    },
    Shape {
        id: "sweep",
        name: "S-shaped sweep",
        group: Group::Curved,
        what: "A cap-shaped profile swept along an S.",
        params: &[
            mm("length", "Length", 40.0),
            mm("width", "Width", 6.0),
            mm("sway", "Sway", 4.0),
            mm0("crown", "Crown", 1.2),
            count("columns", "Columns", 48.0),
            count("rows", "Rows", 12.0),
            JITTER,
            DRAW,
            THICK,
        ],
        facets: |v| plated(2.0 * v[4] * v[5], 2.0 * (v[4] + v[5])),
        make: |v| {
            let [length, width, sway, crown, columns, rows, jitter, draw, thick] = *v else { return Err(odd()) };
            let draw = Sweep::default().draw.nth(draw as u64, jitter);
            let sweep = Sweep { length, width, sway, crown, columns: n(columns), rows: n(rows), draw };
            need(0.5 * width < 0.95 * sweep.least_radius(), "it folds at its bends: make it narrower or longer, or sway less")?;
            solid(sweep.face().tris, thick)
        },
    },
    Shape {
        id: "bump",
        name: "Bump on a flat",
        group: Group::Curved,
        what: "A flat square with a smooth bump on it.",
        params: &[
            mm("size", "Side", 12.0),
            Param { min: -10_000.0, ..mm("height", "Bump height", 1.2) },
            mm("spread", "Bump radius", 2.0),
            off("cx", "Bump's middle, x", 1.2),
            off("cy", "Bump's middle, y", -0.4),
            count("cells", "Cells a side", 30.0),
            JITTER,
            DRAW,
            THICK,
        ],
        facets: |v| plated(2.0 * v[5] * v[5], 4.0 * v[5]),
        make: |v| {
            let [size, height, spread, cx, cy, cells, jitter, draw, thick] = *v else { return Err(odd()) };
            let draw = Bump::default().draw.nth(draw as u64, jitter);
            solid(Bump { size, height, spread, at: [cx, cy], cells: n(cells), draw }.face().tris, thick)
        },
    },
    Shape {
        id: "long-strip",
        name: "Long narrow strip",
        group: Group::Curved,
        what: "A narrow face along an arc, waving along its length.",
        params: &[
            mm("radius", "Arc radius", 40.0),
            rad("angle", "Turn", 1.4, 0.01, 6.2),
            mm("width", "Width", 5.0),
            mm0("wave", "Wave", 0.8),
            plain("crown", "Curve across (1/mm)", 0.1, -10.0, 10.0),
            count("columns", "Columns", 90.0),
            count("rows", "Rows", 8.0),
            JITTER,
            DRAW,
            THICK,
        ],
        facets: |v| plated(2.0 * v[5] * v[6], 2.0 * (v[5] + v[6])),
        make: |v| {
            let [radius, angle, width, wave, crown, columns, rows, jitter, draw, thick] = *v else { return Err(odd()) };
            need(width < 2.0 * radius, "it is wider than its arc: make it narrower")?;
            let draw = LongStrip::default().draw.nth(draw as u64, jitter);
            solid(LongStrip { radius, angle, width, wave, crown, columns: n(columns), rows: n(rows), draw }.face().tris, thick)
        },
    },
    Shape {
        id: "three-sided",
        name: "Three-sided face",
        group: Group::Curved,
        what: "A triangle on a sphere's cap, evenly subdivided.",
        params: &[
            mm("radius", "Sphere radius", 15.0),
            plain("size", "Size of the triangle", 1.0, 0.001, 1000.0),
            count("cells", "Cells along a side", 24.0),
            THICK,
        ],
        facets: |v| plated(v[2] * v[2], 3.0 * v[2]),
        make: |v| {
            let [radius, size, cells, thick] = *v else { return Err(odd()) };
            need(8.0 * size < radius, "the triangle reaches past the sphere's side: make it smaller, or the sphere larger")?;
            solid(ThreeSided { radius, size, cells: n(cells) }.face().tris, thick)
        },
    },
    Shape {
        id: "quad",
        name: "Four-sided face",
        group: Group::Curved,
        what: "A waved face over any four corners, its first side straight or in an arc.",
        params: &[
            off("x1", "Second corner, x", 13.0),
            off("y1", "Second corner, y", 1.0),
            off("x2", "Third corner, x", 12.0),
            off("y2", "Third corner, y", 9.0),
            off("x3", "Fourth corner, x", 1.0),
            off("y3", "Fourth corner, y", 8.0),
            off("bulge", "First side's bulge", 0.0),
            mm0("wave", "Wave", 1.5),
            count("columns", "Columns", 26.0),
            count("rows", "Rows", 18.0),
            JITTER,
            DRAW,
            THICK,
        ],
        facets: |v| plated(2.0 * v[8] * v[9], 2.0 * (v[8] + v[9])),
        make: |v| {
            let [x1, y1, x2, y2, x3, y3, bulge, wave, columns, rows, jitter, draw, thick] = *v else { return Err(odd()) };
            let corners = [[0.0, 0.0], [x1, y1], [x2, y2], [x3, y3]];
            let draw = Quad::default().draw.nth(draw as u64, jitter);
            let tris = Quad { corners, bulge, wave, columns: n(columns), rows: n(rows), draw }.tris();
            let up = tris.iter().all(|t| seen(std::slice::from_ref(t)) > 0.0);
            need(up, "it folds over itself: put the corners in order, counter-clockwise from (0, 0), none within the others, and bulge less")?;
            solid(tris, thick)
        },
    },
    Shape {
        id: "bent-strip",
        name: "Bent strip",
        group: Group::Curved,
        what: "A cylinder's strip whose edges lean, so they do not say how it bends; whole or cut through.",
        params: &[
            Param { max: 1000.0, ..mm("radius", "Radius", 20.0) },
            deg("angle", "Bend", 30.0, 1.0, 170.0),
            Param { max: 1000.0, ..mm("width", "Width", 8.0) },
            Param { min: 2.0, max: 200.0, ..count("steps", "Steps", 12.0) },
            plain("middle", "Middle row along by (steps)", 1.5, 0.01, 100.0),
            plain("bottom", "Bottom arc along by (steps)", 0.0, 0.0, 0.99),
            Param { min: 0.0, max: 2.0, ..count("cut", "Cut: 0 none, 1 a + and a <, 2 a round bite", 0.0) },
            mm("hole", "Bite radius", 2.0),
            THICK,
        ],
        facets: |v| plated(6.0 * v[3] + if v[6] > 0.0 { 100.0 * v[3] } else { 0.0 }, 2.0 * v[3] + 200.0),
        make: |v| {
            let [radius, angle, width, steps, middle, bottom, cut, hole, thick] = *v else { return Err(odd()) };
            need(middle <= 0.5 * steps, "the middle row is past the strip's middle: move it less, or make more steps")?;
            let tris = Strip { radius, angle, width, steps: n(steps), middle, bottom }.face();
            if cut == 0.0 {
                return solid(tris.tris, thick);
            }
            let half = radius * (0.5 * angle).to_radians().sin();
            let holes = if cut == 1.0 {
                need(half > 4.2 && width > 6.4, "the + and the < need a strip over 8.4 long and 6.4 wide")?;
                faces::plus_and_less().to_vec()
            } else {
                need(hole < 0.95 * half && hole < 0.95 * width, "the bite is as large as the strip: make it smaller")?;
                vec![faces::bite(hole, faces::BITE.1, width)]
            };
            // seen from above, a hole whole or, the bite, half within the strip
            let area =
                |h: &[[f64; 2]]| 0.5 * (0..h.len()).map(|k| (h[k], h[(k + 1) % h.len()])).map(|(p, q)| p[0] * q[1] - p[1] * q[0]).sum::<f64>().abs();
            let gone = holes.iter().map(|h| area(h)).sum::<f64>() * if cut == 1.0 { 1.0 } else { 0.5 };
            let whole = seen(&tris.tris).abs();
            let tris = faces::pierced(tris, radius, "", "", &holes).tris;
            need(
                (whole - gone - seen(&tris).abs()).abs() < 1e-6 * whole,
                "a corner of the cut lies on an edge: change the steps or their offsets a little",
            )?;
            if thick == 0.0 {
                return solid(tris, 0.0);
            }
            need(radius - thick > half, "it is too thick for its bend: make it thinner")?;
            let below = |p: P3| [p[0], p[1], ((radius - thick).powi(2) - p[0] * p[0]).max(0.0).sqrt()];
            solid(faces::cut_out(&tris, below), 0.0)
        },
    },
    Shape {
        id: "gear",
        name: "Spur gear",
        group: Group::Curved,
        what: "A bored gear with involute teeth: every flank is an extruded curve, neither a plane nor a cylinder.",
        params: &[
            Param { max: 1000.0, ..mm("module", "Module", 2.0) },
            Param { min: 5.0, max: 400.0, ..count("teeth", "Teeth", 18.0) },
            deg("press", "Pressure angle", 20.0, 10.0, 35.0),
            mm("height", "Height", 8.0),
            mm("bore", "Bore radius", 5.0),
            count("steps", "Steps up a flank", 10.0),
        ],
        facets: |v| v[1] * (8.0 * v[5] + 48.0),
        make: |v| {
            let [module, teeth, press, height, bore, flank] = *v else { return Err(odd()) };
            gear(module, teeth, press, height, bore, n(flank))
        },
    },
    Shape {
        id: "cam",
        name: "Cam plate",
        group: Group::Curved,
        what: "A bored plate cam: a rise, a dwell, a fall and the base circle, all tangent to each other.",
        params: &[
            mm("radius", "Base circle's radius", 20.0),
            mm("lift", "Lift", 9.0),
            deg("rise", "Rise", 80.0, 5.0, 300.0),
            deg("dwell", "Dwell", 50.0, 1.0, 300.0),
            deg("fall", "Fall", 100.0, 5.0, 300.0),
            mm("height", "Height", 12.0),
            mm("bore", "Bore radius", 7.0),
            Param { min: 4.0, ..count("steps", "Steps along the rise and the fall", 28.0) },
        ],
        facets: |v| 8.0 * (2.0 * v[7] + 150.0),
        make: |v| {
            let [radius, lift, rise, dwell, fall, height, bore, chords] = *v else { return Err(odd()) };
            need(rise + dwell + fall < 359.0, "the rise, the dwell and the fall take more than a turn: make one shorter")?;
            cam(radius, lift, [rise, dwell, fall], height, bore, n(chords))
        },
    },
    Shape {
        id: "vase",
        name: "Turned vase",
        group: Group::Curved,
        what: "A solid turned about its axis, its side a wave: no cylinder, cone, sphere or torus.",
        params: &[
            mm("radius", "Middle radius", 14.0),
            mm("height", "Height", 60.0),
            mm("wave", "Wave", 5.0),
            // (much less than a quarter of a wave is a cone)
            plain("waves", "Waves up its height", 1.25, 0.25, 100.0),
            Param { min: 3.0, ..columns(48.0) },
            Param { min: 4.0, ..count("rows", "Rows", 40.0) },
        ],
        facets: |v| 2.0 * v[4] * (v[5] + 2.0),
        make: |v| {
            let [radius, height, wave, waves, cols, rows] = *v else { return Err(odd()) };
            need(wave < radius, "the wave reaches the axis: wave less, or make it wider")?;
            // (fewer can all fall where the sine is 0, and the side is straight)
            need(rows >= 4.0 * waves, "too few rows for its waves: make it of four rows a wave or more")?;
            let side = steps(0.0, 1.0, n(rows)).into_iter().map(|t| (radius + wave * (TAU * waves * t).sin(), height * t));
            let profile: Vec<_> = std::iter::once((0.0, 0.0)).chain(side).chain([(0.0, height)]).collect();
            Ok(super::revolved(&profile, &steps(0.0, 360.0, n(cols))))
        },
    },
];

/// The wall over the outline's edge a-b, from z = 0 up to `height`; it faces right of a-b.
fn wall(s: &mut Soup, [a, b]: [[f64; 2]; 2], height: f64) {
    let at = |p: [f64; 2], z: f64| [p[0], p[1], z];
    s.quad(at(a, 0.0), at(b, 0.0), at(b, height), at(a, height));
}

/// The four-sided piece `q`, anticlockwise from above, of both ends: at `height`, and at z = 0 turned over.
fn ends(s: &mut Soup, q: [[f64; 2]; 4], height: f64) {
    let at = |p: [f64; 2], z: f64| [p[0], p[1], z];
    let [a, b, c, d] = q;
    s.quad(at(a, height), at(b, height), at(c, height), at(d, height));
    s.quad(at(d, 0.0), at(c, 0.0), at(b, 0.0), at(a, 0.0));
}

/// Both ends between `rim`, anticlockwise round the axis, and a bore about it, and the bore's wall.
fn bored(s: &mut Soup, rim: &[[f64; 2]], bore: f64, height: f64) -> Result<(), String> {
    let inner = |p: [f64; 2]| p.map(|x| x * bore / p[0].hypot(p[1]));
    for (&p, &q) in rim.iter().zip(rim.iter().cycle().skip(1)) {
        // the edge's own nearest point to the axis: where the edge is steep, the line it lies on passes much closer
        let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
        let along = (-(p[0] * dx + p[1] * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        let off_axis = (p[0] + along * dx).hypot(p[1] + along * dy);
        need(off_axis > 1.01 * bore, "the bore is as wide as the part: make it smaller")?;
        ends(s, [inner(p), p, q, inner(q)], height);
        wall(s, [inner(q), inner(p)], height);
    }
    Ok(())
}

/// A spur gear about z: involute flanks from the base circle (or the root circle, where that is the larger one) to the
/// tip, a radial wall below them, the tip and the root in three chords each.
fn gear(module: f64, teeth: f64, press: f64, height: f64, bore: f64, flank: usize) -> Result<Soup, String> {
    let pitch = 0.5 * module * teeth;
    let base = pitch * press.to_radians().cos();
    let (root, tip) = (pitch - 1.25 * module, pitch + module);
    // the involute by its roll angle's tangent t: at base * sqrt(1 + t^2) from the axis, turned by t - atan t
    let roll = |r: f64| ((r / base).powi(2) - 1.0).max(0.0).sqrt();
    let turned = |t: f64| t - t.atan();
    // half a tooth's angle at the base circle: at the pitch circle a tooth is as wide as a gap
    let half = 0.5 * PI / teeth + turned(press.to_radians().tan());
    let mut side: Vec<(f64, f64)> = steps(roll(root), roll(tip), flank).into_iter().map(|t| (base * t.hypot(1.0), half - turned(t))).collect();
    if root < base {
        side.insert(0, (root, half));
    }
    let (foot, point) = (half - turned(roll(root)), half - turned(roll(tip)));
    need(point > 1e-6, "the teeth come to a point below their tip: fewer degrees of pressure angle, or more teeth")?;
    need(foot < 0.999 * PI / teeth, "the teeth meet at their feet: fewer degrees of pressure angle")?;
    let at = |r: f64, a: f64| [r * a.cos(), r * a.sin()];
    let mut s = Soup::default();
    let mut rim = Vec::new();
    for k in 0..n(teeth) {
        let middle = TAU * k as f64 / teeth;
        let pair = |&(r, a): &(f64, f64)| (at(r, middle - a), at(r, middle + a));
        for w in side.windows(2) {
            let ((a, d), (b, c)) = (pair(&w[0]), pair(&w[1]));
            wall(&mut s, [a, b], height);
            wall(&mut s, [c, d], height);
            ends(&mut s, [a, b, c, d], height);
        }
        let (a, d) = pair(&side[side.len() - 1]);
        let top = [a, at(tip, middle - point / 3.0), at(tip, middle + point / 3.0), d];
        top.windows(2).for_each(|w| wall(&mut s, [w[0], w[1]], height));
        ends(&mut s, top, height);
        let (a, d) = pair(&side[0]);
        let gap = TAU / teeth - 2.0 * foot;
        rim.extend([a, d, at(root, middle + foot + gap / 3.0), at(root, middle + foot + 2.0 * gap / 3.0)]);
    }
    for (i, (&p, &q)) in rim.iter().zip(rim.iter().cycle().skip(1)).enumerate() {
        // (the first of each four is a tooth's foot, within the part)
        if i % 4 != 0 {
            wall(&mut s, [p, q], height);
        }
    }
    bored(&mut s, &rim, bore, height)?;
    Ok(s)
}

/// A plate cam about z, `turns` the degrees of its rise, dwell and fall: the rise and the fall cycloidal, so that they
/// leave and meet the circles without a jump of the curvature.
fn cam(radius: f64, lift: f64, turns: [f64; 3], height: f64, bore: f64, chords: usize) -> Result<Soup, String> {
    let share = |t: f64| t - (TAU * t).sin() / TAU;
    let round = |deg: f64| 1 + (deg / 5.0) as usize;
    let [rise, dwell, fall] = turns;
    let rest = 360.0 - rise - dwell - fall;
    let mut rim = Vec::new();
    let mut from = 0.0;
    let mut along = |turn: f64, chords: usize, up: &dyn Fn(f64) -> f64| {
        for i in 0..chords {
            let t = i as f64 / chords as f64;
            let (r, a) = (radius + lift * up(t), (from + turn * t).to_radians());
            rim.push([r * a.cos(), r * a.sin()]);
        }
        from += turn;
    };
    along(rise, chords, &share);
    along(dwell, round(dwell), &|_| 1.0);
    along(fall, chords, &|t| 1.0 - share(t));
    along(rest, round(rest), &|_| 0.0);
    let mut s = Soup::default();
    for (&p, &q) in rim.iter().zip(rim.iter().cycle().skip(1)) {
        wall(&mut s, [p, q], height);
    }
    bored(&mut s, &rim, bore, height)?;
    Ok(s)
}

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
    let [split, from, to, flip, noise, shuffle, seed, scale, tilt, rx, ry, rz, x, y, z] = *changes else { return Err(odd()) };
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
    if [rx, ry, rz] != [0.0; 3] {
        s = s.rotated([rx, ry, rz]);
    }
    if [x, y, z] != [0.0; 3] {
        s = s.moved([x, y, z]);
    }
    let s = settled(s);
    if s.count() == 0 { Err("nothing is left of it in an STL's float32: it is too small for where it lies".into()) } else { Ok(s) }
}

/// The catalogue as JSON: {"shapes": [{id, name, group, what, params: [{id, name, unit, default, min, max, whole}]}],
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
    let shapes = SHAPES.iter().map(|s| {
        format!("{{\"id\":{:?},\"name\":{:?},\"group\":{:?},\"what\":{:?},\"params\":[{}]}}", s.id, s.name, s.group.name(), s.what, list(s.params))
    });
    format!("{{\"shapes\":[{}],\"changes\":[{}]}}", shapes.collect::<Vec<_>>().join(","), list(CHANGES))
}

#[cfg(test)]
mod tests {
    use super::*;
    use untessellator_core::{mesh::Mesh, patch, watch::Watch};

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
            let listed = SHAPES[..i].iter().rposition(|s| s.group == shape.group);
            assert!(listed.is_none_or(|last| last + 1 == i), "{}: apart from its group", shape.id);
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
                ("flat-ended", 31, with(&[("turn", 360.0)])),
                ("waved-box", 0, with(&[])),
                ("gear", 0, with(&[])),
                // its root circle outside its base circle: no radial wall below the flanks
                ("gear", 0, with(&[("teeth", 60.0)])),
                ("cam", 0, with(&[])),
                // its rise and its fall steeper than the bore is wide: their edges' lines pass within the bore
                ("cam", 0, with(&[("rise", 5.0), ("fall", 5.0)])),
                ("vase", 0, with(&[])),
                // as few columns, and as few rows a wave, as it may have
                ("vase", 0, with(&[("columns", 3.0), ("waves", 10.0)])),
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

    /// Each face at its defaults is the tests' own ([`faces`]), as an STL holds it; and as a plate it is closed.
    #[test]
    fn the_faces_are_the_ones_the_tests_are_made_on() {
        let strips = [&[][..], &[("cut", 1.0)], &[("cut", 2.0)]];
        let bent = [faces::strips(), faces::strips_cut(), faces::strips_bitten()].map(|s| s.into_iter().next().unwrap());
        let mut given: Vec<(&str, &[(&str, f64)], Vec<[P3; 3]>)> = strips.into_iter().zip(bent).map(|(set, s)| ("bent-strip", set, s.tris)).collect();
        for s in faces::all().into_iter().chain(faces::walled().into_iter().take(1)) {
            let (id, set): (&str, &[(&str, f64)]) = match s.file {
                "blend.stl" => ("blend", &[]),
                "blend-skew.stl" => ("blend", &[("skew", 0.5)]),
                "torus-l.stl" => ("torus-l", &[]),
                "ellipsoid-six.stl" => ("ellipsoid-six", &[]),
                "ellipsoid-hole.stl" => ("ellipsoid-hole", &[]),
                "helicoid.stl" => ("helicoid", &[]),
                "loft.stl" => ("loft", &[]),
                "s-sweep.stl" => ("sweep", &[]),
                "bump.stl" => ("bump", &[]),
                "strip.stl" => ("long-strip", &[]),
                "three-sided.stl" => ("three-sided", &[]),
                "quad.stl" => ("quad", &[]),
                other => panic!("{other} is not in the catalogue"),
            };
            given.push((id, set, s.tris));
        }
        for (id, set, tris) in given {
            let alone = of(id, &[set, &[("thick", 0.0)]].concat()).unwrap();
            assert_eq!(alone.0, settled(Soup(tris.into_iter().flatten().flatten().collect())).0, "{id} {set:?}");
            let plate = of(id, set).unwrap();
            assert_eq!(open(&plate, id), 0, "{id} {set:?}");
            assert!(plate.count() > 2 * alone.count(), "{id} {set:?}");
            // a patch begun on the face takes the face, all of it and nothing else: every other facet, the bottom's between
            let mesh = Mesh::new(plate.0).unwrap();
            let mut taken = patch::space(&mesh, 0, None, None, &Watch::none()).unwrap();
            taken.sort_unstable();
            assert_eq!(taken, (0..alone.count()).map(|t| 2 * t).collect::<Vec<_>>(), "{id} {set:?}");
            if DRAWN.contains(&id) {
                assert_ne!(of(id, &[set, &[("draw", 2.0), ("thick", 0.0)]].concat()).unwrap().0, alone.0, "{id}: another draw");
            }
        }
    }
    const DRAWN: [&str; 9] = ["blend", "torus-l", "ellipsoid-hole", "helicoid", "loft", "sweep", "bump", "long-strip", "quad"];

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
            ("flat-ended", &[("r1", 5.0)], "narrower"),
            ("sphere", &[("south", 40.0)], "latitude"),
            ("torus", &[("minor", 10.0)], "thinner"),
            ("torus", &[("tube0", -10.0)], "once round"),
            ("box", &[("strip", 1.0)], "narrower"),
            ("cup", &[("hole", 8.0)], "floor"),
            ("neck", &[("cone", 20.0)], "axis"),
            ("waved-box", &[("height", 0.1)], "dips"),
            ("saddle", &[("thick", 6.0)], "thinner"),
            ("blend", &[("thick", 5.0), ("fillet", 4.0), ("skew", 11.0)], "Skew"),
            ("torus-l", &[("cut", 31.0)], "more cells"),
            ("torus-l", &[("thick", 9.0)], "thinner"),
            ("ellipsoid-six", &[("size", 1.6)], "ellipsoid"),
            ("ellipsoid-hole", &[("cx", 9.0)], "ellipsoid"),
            ("ellipsoid-hole", &[("hole", 6.0)], "hole"),
            ("ellipsoid-hole", &[("dx", 8.0)], "clear"),
            ("ellipsoid-hole", &[("dx", 4.0)], "touches"),
            ("ellipsoid-hole", &[("hole", 6.5), ("dx", 0.1)], "apart"),
            // (the square's corner left on its own)
            ("ellipsoid-hole", &[("dx", 4.5), ("dy", 4.5)], "apart"),
            ("ellipsoid-hole", &[("hole", 9.0), ("dx", 0.1)], "whole"),
            ("sweep", &[("width", 30.0)], "folds"),
            ("long-strip", &[("width", 80.0)], "arc"),
            ("three-sided", &[("size", 2.0)], "sphere"),
            ("quad", &[("x2", 1.0), ("y2", 1.0)], "folds"),
            ("quad", &[("bulge", -20.0)], "folds"),
            ("bent-strip", &[("middle", 7.0)], "middle"),
            ("bent-strip", &[("cut", 1.0), ("width", 5.0)], "wide"),
            ("bent-strip", &[("cut", 2.0), ("hole", 8.0)], "bite"),
            ("bent-strip", &[("cut", 3.0)], "Cut"),
            ("gear", &[("teeth", 8.0), ("press", 35.0)], "point"),
            ("gear", &[("bore", 16.0)], "bore"),
            ("cam", &[("fall", 250.0)], "a turn"),
            ("cam", &[("bore", 21.0)], "bore"),
            // (between its base circle and the chords of it)
            ("cam", &[("rise", 5.0), ("bore", 19.9)], "bore"),
            ("vase", &[("wave", 14.0)], "axis"),
            // (every row where the sine is 0: a cylinder)
            ("vase", &[("waves", 20.0)], "rows"),
            ("vase", &[("waves", 10.1)], "rows"),
            // (a cone, or so near one that no tolerance tells)
            ("vase", &[("waves", 0.5), ("rows", 1.0)], "Rows"),
            ("vase", &[("waves", 0.01)], "Waves"),
            ("vase", &[("columns", 2.0)], "Columns"),
            ("tube", &[("angle", 180.0), ("cone", 3.0), ("minor", 9.0), ("major", 10.0), ("noise", 20_000.0)], "Noise"),
        ] {
            let said = of(id, set).expect_err(id);
            assert!(said.contains(says), "{id} {set:?}: {said}");
        }
        assert!(made(SHAPES.len(), &[]).is_err());
        assert!(made(0, &[1.0]).is_err());
    }

    /// What the parts' own definitions say of them, not the formulas they are made from.
    #[test]
    fn a_gear_a_cam_and_a_vase_are_what_they_are_called() {
        // six times the volume between a facet and the origin, summed: positive where the facets face outward
        let volume = |s: &Soup| {
            let six =
                |[a, b, c]: &[P3; 3]| a[0] * (b[1] * c[2] - b[2] * c[1]) + a[1] * (b[2] * c[0] - b[0] * c[2]) + a[2] * (b[0] * c[1] - b[1] * c[0]);
            s.tris().iter().map(six).sum::<f64>() / 6.0
        };
        // each wall's lower edge outside the bore, in the order the outline runs
        let edges = |s: &Soup, bore: f64| -> Vec<[[f64; 2]; 2]> {
            let flat = |p: P3| [p[0], p[1]];
            let low = |t: &[P3; 3]| t[0][2] == 0.0 && t[1][2] == 0.0 && t[2][2] > 0.0 && t[0][0].hypot(t[0][1]) > 1.01 * bore;
            s.tris().iter().filter(|t| low(t)).map(|t| [flat(t[0]), flat(t[1])]).collect()
        };

        // 18 teeth of module 2: the pitch circle's radius is 18, the base circle's 18 cos 20
        let gear = of("gear", &[("steps", 300.0)]).unwrap();
        assert!(volume(&gear) > 0.0);
        let base = 18.0 * 20.0f64.to_radians().cos();
        let (mut flanks, mut crossed) = (0, 0);
        for [p, q] in edges(&gear, 5.0) {
            let (l, middle) = ((q[0] - p[0]).hypot(q[1] - p[1]), [0.5 * (p[0] + q[0]), 0.5 * (p[1] + q[1])]);
            let (r0, r1) = (p[0].hypot(p[1]), q[0].hypot(q[1]));
            if r0.min(r1) < base + 0.05 || (r0 - r1).abs() < 0.5 * l {
                continue; // the root, the radial wall, the tip
            }
            // an involute's normal touches its base circle
            let off_axis = ((q[0] - p[0]) * middle[0] + (q[1] - p[1]) * middle[1]).abs() / l;
            assert!((off_axis - base).abs() < 2e-3, "{off_axis} of {base} at {middle:?}");
            flanks += 1;
            // at the pitch circle a tooth is as wide as a gap: a quarter of a tooth's turn off its middle
            if (r0 - 18.0) * (r1 - 18.0) <= 0.0 {
                let turn = middle[1].atan2(middle[0]).to_degrees().rem_euclid(20.0);
                assert!((turn - 5.0).abs().min((turn - 15.0).abs()) < 0.05, "{turn}");
                crossed += 1;
            }
        }
        assert!(flanks > 36 * 250 && (36..=72).contains(&crossed), "{flanks} {crossed}");

        // a base circle of 20 and a lift of 9: up over 80 degrees, 50 at the top, down over 100
        let cam = of("cam", &[("steps", 80.0)]).unwrap();
        assert!(volume(&cam) > 0.0);
        let outline = edges(&cam, 7.0);
        let (mut lows, mut tops) = (0, 0);
        for &[p, q] in &outline {
            let (a, r, next) = (p[1].atan2(p[0]).to_degrees().rem_euclid(360.0), p[0].hypot(p[1]), q[0].hypot(q[1]));
            let near = |x: f64| (r - x).abs() < 1e-5;
            match a {
                a if (80.0..=130.0).contains(&a) => assert!(near(29.0), "{a} {r}"),
                a if a >= 230.0 => assert!(near(20.0), "{a} {r}"),
                a if a < 80.0 => assert!(next > r - 1e-5, "{a}"),
                a => assert!(next < r + 1e-5, "{a}"),
            }
            // half the lift at the middle of the rise and of the fall
            if (a - 40.0).abs() < 1e-4 || (a - 180.0).abs() < 1e-4 {
                assert!(near(24.5), "{a} {r}");
            }
            lows += usize::from(near(20.0));
            tops += usize::from(near(29.0));
        }
        assert!(lows > 10 && tops > 5, "{lows} {tops}");

        // however steep the rise and the fall: half the integral of r^2 over the turn, less the bore, times the height
        for (rise, fall) in [(80.0, 100.0), (10.0, 100.0), (80.0, 5.0), (5.0, 5.0)] {
            let cam = volume(&of("cam", &[("rise", rise), ("fall", fall)]).unwrap());
            let (low, high) = (20.0f64.powi(2), 29.0f64.powi(2));
            let slope = low + 20.0 * 9.0 + 9.0f64.powi(2) * (1.0 / 3.0 + 5.0 / (8.0 * PI * PI));
            let turns = (rise + fall) * slope + 50.0 * high + (310.0 - rise - fall) * low;
            let whole = 12.0 * (0.5 * turns.to_radians() - PI * 7.0f64.powi(2));
            // (chords of 5 degrees at most: 1 - 0.0873^2 / 6 of a circle's area)
            assert!((0.998..1.0002).contains(&(cam / whole)), "{rise} {fall}: {cam} of {whole}");
        }

        // whole waves: the volume is pi h (r^2 + w^2 / 2)
        let vase = volume(&of("vase", &[("waves", 2.0), ("columns", 400.0), ("rows", 400.0)]).unwrap());
        let whole = PI * 60.0 * (14.0f64.powi(2) + 0.5 * 5.0f64.powi(2));
        assert!((vase / whole - 1.0).abs() < 2e-4, "{vase} of {whole}");
        // with as few rows as it may have, the side still reaches the wave's crests, and bends within a quarter of a wave
        let radii = |set: &[(&str, f64)]| -> Vec<f64> {
            let vase = of("vase", set).unwrap();
            let mut at: Vec<(f64, f64)> = vase.tris().iter().flatten().map(|p| (p[2], p[0].hypot(p[1]))).filter(|p| p.1 > 1.0).collect();
            at.sort_by(|a, b| a.partial_cmp(b).unwrap());
            at.dedup_by(|a, b| a.0 == b.0);
            at.into_iter().map(|p| p.1).collect()
        };
        for (set, first) in
            [([("waves", 10.0), ("rows", 40.0)], [14.0, 19.0, 14.0, 9.0]), ([("waves", 0.25), ("rows", 4.0)], [14.0, 15.9134, 17.5355, 18.6194])]
        {
            let r = radii(&set);
            assert!(r.len() == set[1].1 as usize + 1 && r.iter().zip(first).all(|(a, b)| (a - b).abs() < 1e-3), "{set:?}: {r:?}");
        }
    }

    /// The hole moved off the middle, whole or a bite of a side, a corner or a whole side: the face covers the square but
    /// the hole, has the one border or the two, and makes a closed plate.
    #[test]
    fn an_ellipsoids_hole_is_moved_and_cut_through_its_border() {
        // the area of the circle's part within the square, by strips along y
        let gone = |r: f64, dx: f64, dy: f64| {
            let n = 200_000;
            let strip = |k: usize| {
                let x = -r + 2.0 * r * (k as f64 + 0.5) / n as f64;
                let half = (r * r - x * x).sqrt();
                if (dx + x).abs() > 6.0 { 0.0 } else { ((dy + half).min(6.0) - (dy - half).max(-6.0)).max(0.0) }
            };
            (0..n).map(strip).sum::<f64>() * 2.0 * r / n as f64
        };
        for (hole, dx, dy, borders) in [
            (2.0, 0.01, 0.0, 2),
            (2.0, 1.5, -2.0, 2),
            (2.0, 3.99, 3.9, 2),
            (2.0, 5.0, 0.0, 1),
            (2.0, 5.0, 5.0, 1),
            (2.0, 6.0, 0.0, 1),
            (2.0, 0.0, -6.0, 1),
            (2.0, 6.0, 6.0, 1),
            (2.0, 5.999, 1.0, 1),
            (2.0, -7.0, 1.0, 1),
            (2.0, 7.0, -7.0, 1),
            (7.0, 11.0, 0.5, 1),
            (8.0, 6.0, 6.0, 1),
            (8.0, 4.0, 0.0, 1),
        ] {
            let set = [("hole", hole), ("dx", dx), ("dy", dy), ("spokes", 40.0)];
            let face = of("ellipsoid-hole", &[&set[..], &[("thick", 0.0)]].concat()).unwrap();
            let tris = face.tris();
            assert!(tris.iter().all(|t| seen(std::slice::from_ref(t)) > 0.0), "{set:?}: a facet turned over");
            let (area, left) = (seen(&tris), 144.0 - gone(hole, dx, dy));
            assert!((area - left).abs() < 2e-3 * 144.0, "{set:?}: {area} of {left}");
            // V - E + F: 1 for a disc, 0 for a ring
            let uses = face.edge_uses();
            open(&face, "ellipsoid-hole");
            let corners: std::collections::HashSet<_> = tris.iter().flatten().map(|&p| exact_key(p)).collect();
            assert_eq!(corners.len() + tris.len() + borders, uses.len() + 2, "{set:?}");
            let plate = of("ellipsoid-hole", &set).unwrap();
            assert_eq!(open(&plate, "ellipsoid-hole"), 0, "{set:?}");
        }
        // over all of the square and past it, at a few sizes: made whole or refused, never too many facets
        for hole in [0.5, 2.0, 5.9, 7.0] {
            for k in 0..29 * 29 {
                let [dx, dy] = [k % 29, k / 29].map(|i| 0.5 * i as f64 - 7.0);
                let v = values(place("ellipsoid-hole"), &[("hole", hole), ("dx", dx), ("dy", dy)]);
                if let Ok(s) = made(place("ellipsoid-hole"), &v) {
                    assert_eq!(open(&s, "ellipsoid-hole"), 0, "{hole} {dx} {dy}");
                    assert!(s.count() as f64 <= (SHAPES[place("ellipsoid-hole")].facets)(&v), "{hole} {dx} {dy}");
                }
            }
        }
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

    /// About x, then y, then z, each counter-clockwise from its end, before the shape is moved; a quarter turn is exact,
    /// and a closed shape stays closed at any angle.
    #[test]
    fn a_shape_is_rotated_about_each_axis_in_turn() {
        let plain = of("box", &[]).unwrap();
        let as_told = |set: &[(&str, f64)], f: &dyn Fn(P3) -> P3| {
            assert!(of("box", set).unwrap().0 == plain.clone().map(f).0, "{set:?}");
        };
        as_told(&[("rx", 90.0)], &|[x, y, z]| [x, -z, y]);
        as_told(&[("ry", 90.0)], &|[x, y, z]| [z, y, -x]);
        as_told(&[("rz", 90.0)], &|[x, y, z]| [-y, x, z]);
        as_told(&[("rx", 90.0), ("ry", 90.0)], &|[x, y, z]| [y, -z, -x]);
        as_told(&[("rx", 90.0), ("rz", 90.0), ("x", 5.0)], &|[x, y, z]| [z + 5.0, x, y]);
        assert_eq!(of("cup", &[("rx", 30.0), ("rz", 30.0)]).unwrap().0, of("cup", &[("tilt", 30.0)]).unwrap().0);
        for id in ["box", "torus", "ellipsoid-hole"] {
            assert_eq!(open(&of(id, &[("rx", 17.0), ("ry", -48.0), ("rz", 200.0)]).unwrap(), id), 0, "{id}");
        }
    }

    #[test]
    fn the_same_numbers_make_the_same_shape() {
        assert_eq!(of("cup", &HARDER).unwrap().0, of("cup", &HARDER).unwrap().0);
        assert_ne!(of("cup", &HARDER).unwrap().0, of("cup", &[&HARDER[..], &[("seed", 2.0)]].concat()).unwrap().0);
    }
}
