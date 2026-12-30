//! Output: a glTF binary (one node per face group, coloured) and a JSON report of every group's surface, for the
//! web page (web/) to draw.

use std::fmt::{self, Display, Write as _};
use untessellator_core::geom::*;
use untessellator_core::hashing::HashMap;
use untessellator_core::measurements::{Deviation, face_angle, face_distances, patch_face_angle, patch_face_distances};
use untessellator_core::mesh::{Mesh, exact_key};
use untessellator_core::nurbs::Nurbs;
use untessellator_core::painting::{Group, Painted, extrusion_count, patch_count, patch_kind};
use untessellator_core::pipeline::BodyPainted;
use untessellator_core::surface::{Kind, Surface};

/// Colour of a group: hues spread by the golden angle, so neighbours differ.
pub fn group_rgb(id: usize) -> [f64; 3] {
    let h = (id as f64 * 137.508).rem_euclid(360.0);
    hsl(h, 0.62, 0.58)
}

/// Colour of a type (the studio's filament palette, roughly).
pub fn type_rgb(kind: Option<Kind>) -> [f64; 3] {
    match kind {
        Some(Kind::Plane) => [0.25, 0.50, 0.93],
        Some(Kind::Cylinder) => [0.11, 0.67, 0.58],
        Some(Kind::Cone) => [0.62, 0.35, 0.85],
        Some(Kind::Sphere) => [0.98, 0.76, 0.20],
        Some(Kind::Torus) => [0.95, 0.35, 0.48],
        None => [0.55, 0.38, 0.27],
    }
}

/// Colour of a patch's type: apart from the analytic kinds' and freeform's.
pub const PATCH_RGB: [f64; 3] = [0.55, 0.80, 0.25];

/// Colour of a linear extrusion's type: beside a patch's.
pub const EXTRUSION_RGB: [f64; 3] = [0.20, 0.75, 0.85];

/// Colour of a group's type: its kind's, or a patch's or an extrusion's.
pub fn group_type_rgb(g: &Group) -> [f64; 3] {
    match &g.patch {
        Some(n) if n.extrusion().is_some() => EXTRUSION_RGB,
        Some(_) => PATCH_RGB,
        None => type_rgb(g.kind()),
    }
}

fn hsl(h: f64, s: f64, l: f64) -> [f64; 3] {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (h / 60.0) as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [r + m, g + m, b + m]
}

pub use untessellator_core::painting::group_name;

// ── JSON ────────────────────────────────────────────────────────────────────

/// A number as JSON: 10 significant digits, written as briefly as they allow; null when not finite.
pub(crate) struct Num(pub f64);

impl Display for Num {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let x = self.0;
        if !x.is_finite() {
            return f.write_str("null");
        }
        match format!("{:.9e}", x).parse::<f64>() {
            Ok(v) => write!(f, "{v}"),
            Err(_) => write!(f, "{x}"),
        }
    }
}

/// A point or direction as JSON: its three numbers ([`Num`]) in brackets.
pub(crate) struct Num3(pub V3);

impl Display for Num3 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let a = self.0;
        write!(f, "[{},{},{}]", Num(a[0]), Num(a[1]), Num(a[2]))
    }
}

pub(crate) fn num(x: f64) -> String {
    Num(x).to_string()
}
pub(crate) fn v3(a: V3) -> String {
    Num3(a).to_string()
}

/// `items` written into `out` one after another, `sep` between them.
pub(crate) fn join_into<T: Display>(out: &mut String, items: impl IntoIterator<Item = T>, sep: &str) {
    for (i, x) in items.into_iter().enumerate() {
        if i > 0 {
            out.push_str(sep);
        }
        let _ = write!(out, "{x}");
    }
}

/// `items` written one after another, `sep` between them.
pub(crate) fn joined<T: Display>(items: impl IntoIterator<Item = T>, sep: &str) -> String {
    let mut out = String::new();
    join_into(&mut out, items, sep);
    out
}

/// A surface type as JSON: its name quoted, or null.
pub(crate) fn kind_json(kind: Option<Kind>) -> String {
    kind.map_or("null".to_string(), |k| format!("\"{}\"", k.name()))
}

/// A group's type (JSON): its kind's name, "patch", "extrusion", or null.
fn group_type_json(g: &Group) -> String {
    g.patch.as_ref().map_or_else(|| kind_json(g.kind()), |n| format!("\"{}\"", patch_kind(n)))
}

/// A patch (JSON): its degrees, its net's size and both ways' knots; a linear extrusion's direction too.
pub(crate) fn patch_json(n: &Nurbs) -> String {
    let knots = |k: &[f64]| k.iter().map(|&x| num(x)).collect::<Vec<_>>().join(",");
    let [du, dv] = n.degree();
    let [nu, nv] = n.count();
    let [ku, kv] = n.knots();
    let direction = n.extrusion().map_or(String::new(), |d| {
        let d = untessellator_core::geom::normalize(d);
        format!("\"direction\":[{},{},{}],", num(d[0]), num(d[1]), num(d[2]))
    });
    let (kind, ku, kv) = (patch_kind(n), knots(ku), knots(kv));
    format!("{{\"type\":\"{kind}\",{direction}\"degree\":[{du},{dv}],\"control\":[{nu},{nv}],\"knots\":[[{ku}],[{kv}]]}}")
}

/// The types' counts (JSON), the patches' and the extrusions' only when there are some.
fn types_json(groups: &[Group]) -> String {
    let c = untessellator_core::painting::type_counts(groups);
    let (patches, extrusions) = (patch_count(groups), extrusion_count(groups));
    format!(
        "{{\"plane\":{},\"cylinder\":{},\"cone\":{},\"sphere\":{},\"torus\":{},\"freeform\":{}{}{}}}",
        c[0],
        c[1],
        c[2],
        c[3],
        c[4],
        c[5],
        if patches > 0 { format!(",\"patch\":{patches}") } else { String::new() },
        if extrusions > 0 { format!(",\"extrusion\":{extrusions}") } else { String::new() }
    )
}

/// The facets in no group, in order: the GLB's last node.
pub(crate) fn unpainted(mesh: &Mesh, painted: &Painted) -> Vec<usize> {
    (0..mesh.count).filter(|&t| painted.owner.get(t).is_some_and(|&o| o < 0)).collect()
}

pub(crate) fn esc(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

pub(crate) fn surface_json(s: &Surface) -> String {
    match *s {
        Surface::Plane { origin, normal } => {
            format!("{{\"origin\":{},\"normal\":{}}}", v3(origin), v3(normal))
        }
        Surface::Cylinder { axis, point, radius } => format!("{{\"axis\":{},\"point\":{},\"radius\":{}}}", v3(axis), v3(point), num(radius)),
        Surface::Cone { axis, apex, half_angle } => {
            format!("{{\"axis\":{},\"apex\":{},\"halfAngleDeg\":{}}}", v3(axis), v3(apex), num(half_angle.to_degrees()))
        }
        Surface::Sphere { center, radius } => {
            format!("{{\"center\":{},\"radius\":{}}}", v3(center), num(radius))
        }
        Surface::Torus { axis, center, major, minor } => {
            format!("{{\"axis\":{},\"center\":{},\"majorRadius\":{},\"minorRadius\":{}}}", v3(axis), v3(center), num(major), num(minor))
        }
    }
}

/// A region of the flow as the report tells a group (JSON): its kind, its facets' count and area, its surface and tolerance.
pub fn region_json(v: &untessellator_core::painting::Region, mesh: &Mesh) -> String {
    let area: f64 = v.support.iter().filter_map(|&t| mesh.areas.get(t)).sum();
    format!(
        "{{\"type\":{},\"triangles\":{},\"area\":{},\"surface\":{},\"tol\":{}}}",
        kind_json(Some(v.surface.kind())),
        v.support.len(),
        num(area),
        surface_json(&v.surface),
        num(v.tol)
    )
}

/// The report: `secs` the time it took, `memory` the most memory its work held at once (bytes; the watch's ledger,
/// Watch::peak; 0: not measured), and `quota` the most it was allowed (Watch::quota; none: no quota, and `quota` and
/// `used`, the peak's share of it, are null); `borders` the borders judged against the surfaces (brep::conflicts;
/// none: not judged, null).
///
/// `bodies`: the bodies painted apart (pipeline::Untessellated::bodies; none for a mesh painted whole, whose report
/// has no word of bodies). With them the report lists each body ("bodies": its facets, its own diagonal, the
/// tolerance it was painted at as a length and x its diagonal with the bar past which a group is likely wrong, its
/// groups' place in "groups", their kinds, and its own deviation), and each group names its body ("body", the
/// index in "bodies"). Every deviation "x the diagonal" is then x its own body's diagonal, the part's too (the
/// worst of the bodies'), and its bars are the widest body's.
#[allow(clippy::too_many_arguments, reason = "the report's parts, each from another step of the flow")]
pub fn report_json(
    name: &str,
    mesh: &Mesh,
    painted: &Painted,
    dev: &Deviation,
    secs: f64,
    memory: usize,
    quota: Option<usize>,
    borders: Option<&untessellator_core::brep::Conflicts>,
    bodies: &[BodyPainted],
) -> String {
    let mut s = String::new();
    let _ = write!(
        s,
        "{{\n  \"input\": \"{}\",\n  \"triangles\": {},\n  \"diagonal\": {},\n  \"seconds\": {},\n  \"memory\": {{\"peak\":{},\"quota\":{},\"used\":{},\"perTriangle\":{}}},\n  \"fills\": {},\n  \"unpainted\": {},\n",
        esc(name),
        mesh.count,
        num(mesh.diagonal),
        num((secs * 1000.0).round() / 1000.0),
        memory,
        quota.map_or("null".to_string(), |q| q.to_string()),
        quota.filter(|&q| q > 0).map_or("null".to_string(), |q| num((memory as f64 / q as f64 * 1e4).round() / 1e4)),
        num((memory as f64 / mesh.count.max(1) as f64).round()),
        painted.fills,
        painted.unpainted
    );
    let _ = writeln!(s, "  \"types\": {},", types_json(&painted.groups));
    // how smooth the groups' outlines are: total turning, in turns, and their length (the perimeter)
    let o = untessellator_core::measurements::outline(mesh, &painted.owner, &untessellator_core::watch::Watch::none());
    let _ = writeln!(s, "  \"outline\": {{\"turns\":{},\"perimeter\":{}}},", num(o.turns), num(o.length));
    // the borders against the surfaces: vertices where two groups meet by how they lie, corners where their surfaces
    // do not meet, neighbouring pairs one surface holds whole (by reach, tolerance, facing too); misplacedByRel x the
    // diagonal
    let _ = writeln!(
        s,
        "  \"borders\": {},",
        borders.map_or("null".to_string(), |c| format!(
            "{{\"faults\":[{}],\"vertices\":{},\"on\":{},\"tangent\":{},\"misplaced\":{},\"misplacedByRel\":{},\"unclosed\":{},\"corners\":{},\"cornersUnclosed\":{},\"pairs\":{},\"heldReach\":{},\"heldReachSameKind\":{},\"heldTolerance\":{},\"heldFacing\":{}}}",
            c.faults().iter().map(|f| format!("\"{}\"", esc(f))).collect::<Vec<_>>().join(","),
            c.border,
            c.on,
            c.tangent,
            c.misplaced,
            num(c.misplaced_by / mesh.diagonal),
            c.unclosed,
            c.corners,
            c.corners_unclosed,
            c.pairs,
            c.mergeable,
            c.mergeable_same_kind,
            c.mergeable_exact,
            c.mergeable_faces
        ))
    );
    // the part's deviation: area shares by verdict, its farthest corner and RMS, x the diagonal, and the bars
    let _ = writeln!(
        s,
        "  \"deviation\": {{\"on\":{},\"maybe\":{},\"off\":{},\"none\":{},\"worstRel\":{},\"rmsRel\":{},\"onBar\":{},\"offBar\":{}}},",
        num(dev.share[0]),
        num(dev.share[1]),
        num(dev.share[2]),
        num(dev.share[3]),
        num(dev.worst_rel),
        num(dev.rms_rel),
        mesh.on_rel,
        untessellator_core::measurements::doubt_rel(mesh.on_rel)
    );
    // the bodies painted apart, and each group's body
    let mut body_of: Vec<Option<usize>> = vec![None; painted.groups.len()];
    if !bodies.is_empty() {
        s.push_str("  \"bodies\": [\n");
        for (k, b) in bodies.iter().enumerate() {
            for of in body_of.get_mut(b.groups.clone()).into_iter().flatten() {
                *of = Some(k);
            }
            let kinds = types_json(painted.groups.get(b.groups.clone()).unwrap_or(&[]));
            let _ = writeln!(
                s,
                "    {{\"id\":{},\"name\":\"Body {}\",\"triangles\":{},\"diagonal\":{},\"tolerance\":{},\"onBar\":{},\"offBar\":{},\"groups\":{{\"first\":{},\"count\":{}}},\"types\":{},\"deviation\":{{\"on\":{},\"maybe\":{},\"off\":{},\"none\":{},\"worstRel\":{},\"rmsRel\":{}}}}}{}",
                k,
                k + 1,
                b.facets.len(),
                num(b.diagonal),
                num(b.tol),
                b.on_rel,
                untessellator_core::measurements::doubt_rel(b.on_rel),
                b.groups.start,
                b.groups.len(),
                kinds,
                num(b.share[0]),
                num(b.share[1]),
                num(b.share[2]),
                num(b.share[3]),
                num(b.worst_rel),
                num(b.rms_rel),
                if k + 1 < bodies.len() { "," } else { "" }
            );
        }
        s.push_str("  ],\n");
    }
    s.push_str("  \"groups\": [\n");
    for (i, g) in painted.groups.iter().enumerate() {
        let area: f64 = g.tris.iter().map(|&t| mesh.areas[t]).sum();
        let _ = writeln!(
            s,
            "    {{\"id\":{}{},\"name\":\"{}\",\"type\":{},\"typedBy\":\"{}\",\"triangles\":{},\"area\":{},\"surface\":{},\"rms\":{},\"deviation\":{}}}{}",
            g.id,
            body_of[i].map_or(String::new(), |k| format!(",\"body\":{k}")),
            esc(&group_name(g)),
            group_type_json(g),
            if g.surface.is_some() || g.patch.is_some() { "painted" } else { "painted: none" },
            g.tris.len(),
            num(area),
            match (&g.surface, &g.patch) {
                (Some(s), _) => surface_json(s),
                (None, Some(n)) => patch_json(n),
                (None, None) => "null".to_string(),
            },
            if g.surface.is_some() || g.patch.is_some() { num(g.max_deviation) } else { "null".to_string() },
            group_deviation_json(&dev.groups[i], g.tol),
            if i + 1 < painted.groups.len() { "," } else { "" }
        );
    }
    s.push_str("  ]\n}\n");
    s
}

/// `tol`: the group's own tolerance (a region's), written as "tol" only when it has one.
fn group_deviation_json(d: &untessellator_core::measurements::GroupDeviation, tol: Option<f64>) -> String {
    format!(
        "{{\"verdict\":\"{}\",\"max\":{},\"rms\":{},\"p95\":{},\"mean\":{},\"maxRel\":{}{}}}",
        d.verdict.name(),
        num(d.max),
        num(d.rms),
        num(d.p95),
        num(d.mean),
        num(d.max_rel),
        tol.map_or(String::new(), |t| format!(",\"tol\":{}", num(t)))
    )
}

// ── glTF binary ─────────────────────────────────────────────────────────────

/// One node per group (named, with its type and id in `extras`), flat-shaded, coloured by group; unpainted facets
/// in a grey node of their own. Each corner carries `_LEVEL`: log10 of its distance from its group's surface, x the
/// diagonal (measurements::measure; -100 off any surface), for a deviation heat map, and `_ANGLE`: the angle (degrees)
/// between its facet's normal and its group's surface normal at the facet's centre (-1 off any surface), the same on
/// the facet's three corners, for a face-angle heat map, and `_FACE` (2 values): the corner's distance from its group's
/// surface and that of the midpoint of the edge from it to the next corner (model units, mm; -1 off any surface): a
/// facet's six points, for a face-distance heat map drawn on the facet split in four through its edges' midpoints.
pub fn glb(mesh: &Mesh, painted: &Painted, dev: &Deviation) -> Vec<u8> {
    let left = unpainted(mesh, painted);
    // each facet's angle to its group's surface, and its interior's distance from it
    let mut angle = vec![-1.0f32; mesh.count];
    let mut face = vec![[-1.0f32; 6]; mesh.count];
    for g in &painted.groups {
        if g.surface.is_none() && g.patch.is_none() {
            continue;
        }
        // a patch's distances from the points asked: slow to find, and the facets round a point share it
        let mut seen: HashMap<[u64; 3], f64> = HashMap::default();
        for &t in &g.tris {
            if mesh.degenerate[t] {
                continue;
            }
            let (a, f) = match (&g.surface, &g.patch) {
                (Some(s), _) => (face_angle(t, mesh, s), face_distances(t, mesh, s)),
                (None, Some(n)) => {
                    (patch_face_angle(t, mesh, n), patch_face_distances(t, mesh, |q| *seen.entry(exact_key(q)).or_insert_with(|| n.distance(q))))
                }
                (None, None) => continue,
            };
            if let Some(x) = angle.get_mut(t) {
                *x = a as f32;
            }
            if let Some(x) = face.get_mut(t) {
                *x = f.map(|d| d as f32);
            }
        }
    }
    let mut parts: Vec<(String, String, [f64; 3], &[usize])> = painted
        .groups
        .iter()
        .map(|g| {
            let extras = format!("{{\"group\":{},\"type\":{},\"triangles\":{}}}", g.id, group_type_json(g), g.tris.len());
            (group_name(g), extras, group_rgb(g.id), &g.tris[..])
        })
        .collect();
    if !left.is_empty() {
        parts.push(("Unpainted".into(), "{\"group\":null,\"type\":\"unpainted\"}".into(), [0.6, 0.6, 0.62], &left[..]));
    }

    // each corner's position, normal (3 f32 each), level, angle (an f32 each) and face distances (2 f32)
    let facets: usize = parts.iter().map(|p| p.3.len()).sum();
    let mut bin: Vec<u8> = Vec::with_capacity(facets * 3 * 10 * size_of::<f32>() + 3);
    let n = parts.len();
    let (mut views, mut accessors) = (Vec::with_capacity(5 * n), Vec::with_capacity(5 * n));
    let (mut meshes, mut nodes, mut materials) = (Vec::with_capacity(n), Vec::with_capacity(n), Vec::with_capacity(n));
    for (i, (name, extras, rgb, tris)) in parts.iter().enumerate() {
        let tris: &[usize] = tris;
        let name = esc(name);
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        let pos_offset = bin.len();
        for &t in tris {
            for k in 0..3 {
                let p = mesh.corner(t, k);
                for a in 0..3 {
                    let v = p[a] as f32;
                    lo[a] = lo[a].min(v as f64);
                    hi[a] = hi[a].max(v as f64);
                    bin.extend_from_slice(&v.to_le_bytes());
                }
            }
        }
        let pos_len = bin.len() - pos_offset;
        let nrm_offset = bin.len();
        for &t in tris {
            let n = if mesh.degenerate[t] { [0.0, 0.0, 1.0] } else { mesh.normals[t] };
            for _ in 0..3 {
                for c in n {
                    bin.extend_from_slice(&(c as f32).to_le_bytes());
                }
            }
        }
        let nrm_len = bin.len() - nrm_offset;
        let lvl_offset = bin.len();
        for &t in tris {
            for k in 0..3 {
                bin.extend_from_slice(&dev.levels[t * 3 + k].to_le_bytes());
            }
        }
        let lvl_len = bin.len() - lvl_offset;
        let ang_offset = bin.len();
        for &t in tris {
            let a = angle.get(t).copied().unwrap_or(-1.0);
            for _ in 0..3 {
                bin.extend_from_slice(&a.to_le_bytes());
            }
        }
        let ang_len = bin.len() - ang_offset;
        let face_offset = bin.len();
        for &t in tris {
            let f = face.get(t).copied().unwrap_or([-1.0; 6]);
            for v in f {
                bin.extend_from_slice(&v.to_le_bytes());
            }
        }
        let face_len = bin.len() - face_offset;
        let count = tris.len() * 3;
        views.push(format!("{{\"buffer\":0,\"byteOffset\":{pos_offset},\"byteLength\":{pos_len},\"target\":34962}}"));
        views.push(format!("{{\"buffer\":0,\"byteOffset\":{nrm_offset},\"byteLength\":{nrm_len},\"target\":34962}}"));
        views.push(format!("{{\"buffer\":0,\"byteOffset\":{lvl_offset},\"byteLength\":{lvl_len},\"target\":34962}}"));
        views.push(format!("{{\"buffer\":0,\"byteOffset\":{ang_offset},\"byteLength\":{ang_len},\"target\":34962}}"));
        views.push(format!("{{\"buffer\":0,\"byteOffset\":{face_offset},\"byteLength\":{face_len},\"target\":34962}}"));
        accessors.push(format!(
            "{{\"bufferView\":{},\"componentType\":5126,\"count\":{count},\"type\":\"VEC3\",\"min\":[{},{},{}],\"max\":[{},{},{}]}}",
            5 * i,
            lo[0] as f32,
            lo[1] as f32,
            lo[2] as f32,
            hi[0] as f32,
            hi[1] as f32,
            hi[2] as f32
        ));
        accessors.push(format!("{{\"bufferView\":{},\"componentType\":5126,\"count\":{count},\"type\":\"VEC3\"}}", 5 * i + 1));
        for k in 2..4 {
            accessors.push(format!("{{\"bufferView\":{},\"componentType\":5126,\"count\":{count},\"type\":\"SCALAR\"}}", 5 * i + k));
        }
        accessors.push(format!("{{\"bufferView\":{},\"componentType\":5126,\"count\":{count},\"type\":\"VEC2\"}}", 5 * i + 4));
        materials.push(format!(
            "{{\"name\":\"{}\",\"pbrMetallicRoughness\":{{\"baseColorFactor\":[{},{},{},1],\"metallicFactor\":0.0,\"roughnessFactor\":0.7}},\"doubleSided\":true}}",
            name,
            srgb_to_linear(rgb[0]),
            srgb_to_linear(rgb[1]),
            srgb_to_linear(rgb[2])
        ));
        meshes.push(format!(
            "{{\"name\":\"{}\",\"primitives\":[{{\"attributes\":{{\"POSITION\":{},\"NORMAL\":{},\"_LEVEL\":{},\"_ANGLE\":{},\"_FACE\":{}}},\"material\":{i},\"mode\":4}}]}}",
            name,
            5 * i,
            5 * i + 1,
            5 * i + 2,
            5 * i + 3,
            5 * i + 4
        ));
        nodes.push(format!("{{\"name\":\"{name}\",\"mesh\":{i},\"extras\":{extras}}}"));
    }
    let json = format!(
        "{{\"asset\":{{\"version\":\"2.0\",\"generator\":\"untessellator-rs\"}},\"scene\":0,\"scenes\":[{{\"nodes\":[{}]}}],\"nodes\":[{}],\"meshes\":[{}],\"materials\":[{}],\"accessors\":[{}],\"bufferViews\":[{}],\"buffers\":[{{\"byteLength\":{}}}]}}",
        joined(0..nodes.len(), ","),
        nodes.join(","),
        meshes.join(","),
        materials.join(","),
        accessors.join(","),
        views.join(","),
        bin.len()
    );
    let mut json = json.into_bytes();
    while json.len() % 4 != 0 {
        json.push(b' ');
    }
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let total = 12 + 8 + json.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&bin);
    out
}

fn srgb_to_linear(c: f64) -> String {
    let v = if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
    format!("{:.4}", v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use untessellator_core::pipeline::{Options, untessellate};
    use untessellator_core::watch::Watch;

    /// A cube's 12 facets, of side `s` at `o`.
    fn cube(o: V3, s: f64) -> Vec<f64> {
        let p = |i: usize| [o[0] + s * (i & 1) as f64, o[1] + s * ((i >> 1) & 1) as f64, o[2] + s * ((i >> 2) & 1) as f64];
        let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
        quads.iter().flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]).flatten().flat_map(p).collect()
    }

    /// The report of bodies painted apart lists each body (its facets, its own diagonal and tolerance, its groups'
    /// place and kinds, its deviation) and names each group's body; the report of the same mesh painted whole has
    /// no word of bodies, and is what it was.
    #[test]
    fn the_report_lists_the_bodies_painted_apart_and_each_groups_body() {
        let mut two = cube([0.0; 3], 100.0);
        two.extend(cube([200.0, 0.0, 0.0], 1.0));
        let paint = |bodies: bool| untessellate(Mesh::new(two.clone()).unwrap(), &Options { bodies, ..Options::default() }, &Watch::none()).unwrap();
        let report =
            |u: &untessellator_core::pipeline::Untessellated| report_json("two", &u.mesh, &u.painted, &u.deviation, 0.0, 0, None, None, &u.bodies);
        let (apart, whole) = (paint(true), paint(false));
        let (r, plain) = (report(&apart), report(&whole));
        for text in [&r, &plain] {
            assert_eq!(text.matches(['{', '[']).count(), text.matches(['}', ']']).count(), "{text}");
            assert!(!text.contains("NaN") && !text.contains("inf"), "{text}");
        }
        assert!(!plain.contains("bodies") && !plain.contains("\"body\""), "{plain}");
        assert_eq!((r.matches("\"name\":\"Body ").count(), r.matches("\"body\":0,").count(), r.matches("\"body\":1,").count()), (2, 6, 6), "{r}");
        let small = apart.bodies[1].diagonal;
        for want in [
            "  \"bodies\": [\n    {\"id\":0,\"name\":\"Body 1\",\"triangles\":12,",
            "\"groups\":{\"first\":0,\"count\":6},\"types\":{\"plane\":6,\"cylinder\":0,\"cone\":0,\"sphere\":0,\"torus\":0,\"freeform\":0},",
            &format!("{{\"id\":1,\"name\":\"Body 2\",\"triangles\":12,\"diagonal\":{},\"tolerance\":{},", num(small), num(apart.bodies[1].tol)),
            "\"groups\":{\"first\":6,\"count\":6},",
            "  ],\n  \"groups\": [\n    {\"id\":0,\"body\":0,\"name\":\"Plane 1\",",
            "    {\"id\":11,\"body\":1,\"name\":\"Plane 12\",",
        ] {
            assert!(r.contains(want), "no {want} in\n{r}");
        }
        // a group's tolerance is its own body's
        assert!(apart.painted.groups[6].tol.is_some_and(|t| t < 0.05 * apart.painted.groups[0].tol.unwrap_or(0.0)));
    }

    /// A patch's group is reported as a patch: its type, its name, its surface's degrees, net and knots, its
    /// deviation measured against it, the patches counted among the types; in the GLB, its type and face measures.
    /// A painting with no patch says nothing of patches.
    #[test]
    fn a_patchs_group_is_reported_as_a_patch() {
        let w = Watch::none();
        let u = untessellate(Mesh::new(cube([0.0; 3], 10.0)).unwrap(), &Options::default(), &w).unwrap();
        let face = u.regions[0].support.clone();
        let tol = u.mesh.exact();
        let fitted = untessellator_core::patch::fit(&u.mesh, &face, tol, &w).unwrap_or_else(|e| panic!("{}", e.why()));
        let given = untessellator_core::painting::Patched { surface: fitted.surface.clone(), facets: face.clone(), tol };
        let painted = untessellator_core::painting::painted_with(&u.mesh, &u.regions, std::slice::from_ref(&given), &w).unwrap();
        let dev = untessellator_core::measurements::measure(&u.mesh, &painted, &w);
        let r = report_json("cube", &u.mesh, &painted, &dev, 0.0, 0, None, None, &[]);
        let plain = report_json("cube", &u.mesh, &u.painted, &u.deviation, 0.0, 0, None, None, &[]);
        assert!(!plain.contains("patch") && !plain.contains("Patch"), "{plain}");
        assert_eq!(r.matches(['{', '[']).count(), r.matches(['}', ']']).count(), "{r}");
        assert!(!r.contains("NaN") && !r.contains("inf"), "{r}");
        let g = painted.groups.iter().find(|g| g.patch.is_some()).expect("a patch's group");
        let [nu, nv] = fitted.surface.count();
        let [ku, kv] = fitted.surface.knots();
        let knots = |k: &[f64]| k.iter().map(|&x| num(x)).collect::<Vec<_>>().join(",");
        for want in [
            "\"types\": {\"plane\":5,\"cylinder\":0,\"cone\":0,\"sphere\":0,\"torus\":0,\"freeform\":0,\"patch\":1},".to_string(),
            format!("{{\"id\":{},\"name\":\"Patch {}\",\"type\":\"patch\",\"typedBy\":\"painted\",\"triangles\":2,", g.id, g.id + 1),
            format!(
                "\"surface\":{{\"type\":\"patch\",\"degree\":[3,3],\"control\":[{nu},{nv}],\"knots\":[[{}],[{}]]}},\"rms\":{},\"deviation\":{{\"verdict\":\"on\",",
                knots(ku),
                knots(kv),
                num(g.max_deviation)
            ),
        ] {
            assert!(r.contains(&want), "no {want} in\n{r}");
        }
        let glb = String::from_utf8_lossy(&glb(&u.mesh, &painted, &dev)).to_string();
        assert!(glb.contains(&format!("{{\"group\":{},\"type\":\"patch\",\"triangles\":2}}", g.id)), "{glb:.2000}");
        assert_eq!(group_type_rgb(g), PATCH_RGB);
    }
}
