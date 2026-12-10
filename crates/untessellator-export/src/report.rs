//! Output: a glTF binary (one node per face group, coloured), a JSON report of every group's surface, and a
//! self-contained HTML viewer embedding both (three.js from a CDN).

use std::collections::BTreeMap;
use std::fmt::{self, Display, Write as _};
use untessellator_core::geom::*;
use untessellator_core::measurements::{Deviation, face_angle, face_distances};
use untessellator_core::mesh::Mesh;
use untessellator_core::paint::Painted;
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

pub use untessellator_core::paint::group_name;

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

/// The facets in no group, in order: the GLB's last node, and the last list of a [`by_group_json`].
pub(crate) fn unpainted(mesh: &Mesh, painted: &Painted) -> Vec<usize> {
    (0..mesh.count).filter(|&t| painted.owner.get(t).is_some_and(|&o| o < 0)).collect()
}

/// A JSON object's members in the GLB's facet order: each group's (keyed by its id), then the unpainted facets'
/// ("unpainted", when there are any); `row` writes a member's value from its facets.
pub(crate) fn by_group_json(mesh: &Mesh, painted: &Painted, mut row: impl FnMut(&mut String, &[usize])) -> String {
    let mut out = String::new();
    for (i, g) in painted.groups.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(out, "\"{}\":", g.id);
        row(&mut out, &g.tris);
    }
    let left = unpainted(mesh, painted);
    if !left.is_empty() {
        if !painted.groups.is_empty() {
            out.push(',');
        }
        out.push_str("\"unpainted\":");
        row(&mut out, &left);
    }
    out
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

/// The report: `secs` the time it took, `memory` the most memory its work held at once (bytes; the watch's ledger,
/// Watch::peak; 0: not measured), and `quota` the most it was allowed (Watch::quota; none: no quota, and `quota` and
/// `used`, the peak's share of it, are null).
pub fn report_json(name: &str, mesh: &Mesh, painted: &Painted, dev: &Deviation, secs: f64, memory: usize, quota: Option<usize>) -> String {
    let counts = untessellator_core::paint::type_counts(&painted.groups);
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
    let _ = writeln!(
        s,
        "  \"types\": {{\"plane\":{},\"cylinder\":{},\"cone\":{},\"sphere\":{},\"torus\":{},\"freeform\":{}}},",
        counts[0], counts[1], counts[2], counts[3], counts[4], counts[5]
    );
    // how smooth the groups' outlines are: total turning, in turns, and their length (the perimeter)
    let o = untessellator_core::measurements::outline(mesh, &painted.owner, &untessellator_core::watch::Watch::none());
    let _ = writeln!(s, "  \"outline\": {{\"turns\":{},\"perimeter\":{}}},", num(o.turns), num(o.length));
    // the part's deviation: area shares by verdict, its farthest corner and RMS, x the diagonal, and the bars
    let _ = write!(
        s,
        "  \"deviation\": {{\"on\":{},\"maybe\":{},\"off\":{},\"none\":{},\"worstRel\":{},\"rmsRel\":{},\"onBar\":{},\"offBar\":{}}},\n  \"groups\": [\n",
        num(dev.share[0]),
        num(dev.share[1]),
        num(dev.share[2]),
        num(dev.share[3]),
        num(dev.worst_rel),
        num(dev.rms_rel),
        mesh.on_rel,
        untessellator_core::measurements::doubt_rel(mesh.on_rel)
    );
    for (i, g) in painted.groups.iter().enumerate() {
        let area: f64 = g.tris.iter().map(|&t| mesh.areas[t]).sum();
        let _ = writeln!(
            s,
            "    {{\"id\":{},\"name\":\"{}\",\"type\":{},\"typedBy\":\"{}\",\"triangles\":{},\"area\":{},\"surface\":{},\"rms\":{},\"deviation\":{}}}{}",
            g.id,
            esc(&group_name(g)),
            kind_json(g.kind),
            g.typed_by,
            g.tris.len(),
            num(area),
            g.fit.map_or("null".to_string(), |f| surface_json(&f.surface)),
            g.fit.map_or("null".to_string(), |f| num(f.residual)),
            group_deviation_json(&dev.groups[i], g.tol),
            if i + 1 < painted.groups.len() { "," } else { "" }
        );
    }
    // the fillet guide: each run of rounds as its spine (guide.rs)
    s.push_str("  ],\n  \"spines\": [\n");
    let spines = untessellator_core::guide::fillet_spines(mesh, &painted.groups, &painted.owner, &untessellator_core::watch::Watch::none());
    let line = |pts: &[[f64; 3]]| joined(pts.iter().map(|&p| Num3(p)), ",");
    for (i, sp) in spines.iter().enumerate() {
        let members = joined(sp.groups.iter().map(|&g| painted.groups[g].id), ",");
        let raw = joined(sp.raw.iter().map(|r| format!("[{}]", line(r))), ",");
        let _ = writeln!(
            s,
            "    {{\"turned\":{},\"radius\":{},\"closed\":{},\"groups\":[{}],\"radiusSpread\":{},\"maxGap\":{},\"maxKinkDeg\":{},\"maxMove\":{},\"tolerance\":{},\"points\":[{}],\"raw\":[{}]}}{}",
            sp.turned,
            num(sp.radius),
            sp.closed,
            members,
            num(sp.radius_spread),
            num(sp.max_gap),
            num(sp.max_kink.to_degrees()),
            num(sp.max_move),
            num(mesh.exact()),
            line(&sp.points),
            raw,
            if i + 1 < spines.len() { "," } else { "" }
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
        let Some(fit) = g.fit else { continue };
        for &t in &g.tris {
            if mesh.degenerate[t] {
                continue;
            }
            if let Some(a) = angle.get_mut(t) {
                *a = face_angle(t, mesh, &fit.surface) as f32;
            }
            if let Some(f) = face.get_mut(t) {
                *f = face_distances(t, mesh, &fit.surface).map(|d| d as f32);
            }
        }
    }
    let mut parts: Vec<(String, String, [f64; 3], &[usize])> = painted
        .groups
        .iter()
        .map(|g| {
            let extras = format!("{{\"group\":{},\"type\":{},\"triangles\":{}}}", g.id, kind_json(g.kind), g.tris.len());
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

// ── HTML viewer ─────────────────────────────────────────────────────────────

pub fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let b = [c[0], *c.get(1).unwrap_or(&0), *c.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        s.push(T[(n >> 18) as usize & 63] as char);
        s.push(T[(n >> 12) as usize & 63] as char);
        s.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        s.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    s
}

/// A page that shows the part, its groups coloured by group, type, fit or deviation, and the group list with each
/// surface.
/// The original CAD's faces, to compare a painting with: each face's surface, each facet's face (usize::MAX on
/// none), how many faces of each surface type the original has (a B-spline's included), and the original STEP
/// itself, for the viewer's original CAD view to draw and take apart.
pub struct Reference {
    pub surfaces: Vec<Surface>,
    pub label: Vec<usize>,
    pub step_types: Vec<(String, usize)>,
    pub step_text: Option<String>,
}

/// `s` as a JSON string.
fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A face counts as found whole when one group covers this share of it (tests/truth.rs).
const WHOLE: f64 = 0.9;

/// The reference against the painting, for the viewer's CAD view: every face (type, area share, the group that covers
/// most of it and how much, whole or missing), the groups that are no face's best ("extra"), and each facet's status
/// per group, in the GLB's facet order, one letter each: `m` its face's best group (the face found whole), `x` its
/// face not found whole (missing), `t` its face found whole by a group of another type, `s` its face found whole by
/// another group (strayed), `e` in an extra group, `n` on no CAD face and off its group's surface (on it within the
/// part's tolerance, `m`: part of its group's face).
/// The facets on no CAD face are also listed in pieces sharing edges (`loose`), to step through and zoom to.
/// For the viewer's original CAD view: each face's surface, the original's surface types (`step`) and its text
/// (`stepText`).
pub fn reference_json(mesh: &Mesh, painted: &Painted, r: &Reference) -> String {
    let faces = r.surfaces.len();
    let kind = |f: usize| r.surfaces[f].kind();
    let mut area = vec![0.0; faces];
    let total: f64 = mesh.areas.iter().sum();
    let mut cover: Vec<BTreeMap<i64, f64>> = vec![BTreeMap::new(); faces];
    for t in 0..mesh.count {
        if r.label[t] != usize::MAX {
            area[r.label[t]] += mesh.areas[t];
            *cover[r.label[t]].entry(painted.owner[t]).or_default() += mesh.areas[t];
        }
    }
    // each face's best group (-1: unpainted), how much of the face it covers, and whether that makes it whole
    let best: Vec<(i64, f64)> = (0..faces)
        .map(|f| cover[f].iter().max_by(|a, b| a.1.total_cmp(b.1).then(b.0.cmp(a.0))).map_or((-1, 0.0), |(&g, &a)| (g, a / area[f])))
        .collect();
    let whole = |f: usize| best[f].0 >= 0 && best[f].1 >= WHOLE;
    // whether each group (by its index, which is its id and its facets' owner) is some face's best
    let mut is_best = vec![false; painted.groups.len()];
    for &(g, _) in &best {
        if let Some(b) = usize::try_from(g).ok().and_then(|g| is_best.get_mut(g)) {
            *b = true;
        }
    }
    let best_group = |g: i64| usize::try_from(g).ok().and_then(|g| is_best.get(g).copied()).unwrap_or(false);
    let extra: Vec<usize> = painted.groups.iter().filter(|g| !is_best.get(g.id).copied().unwrap_or(false)).map(|g| g.id).collect();
    // a facet on no CAD face is only worth a look when it is off its own group's surface too: one the CAD's face
    // misses by a hair but its group's surface holds within the part's tolerance (seam facets a fraction of a
    // micrometre off a cylinder, on a part painted at a tolerance above that) is part of that face
    let tol = mesh.exact();
    let loose: Vec<bool> = (0..mesh.count)
        .map(|t| {
            r.label[t] == usize::MAX
                && !(painted.owner[t] >= 0
                    && painted.groups[painted.owner[t] as usize]
                        .fit
                        .is_some_and(|f| (0..3).all(|k| f.surface.distance(mesh.corner(t, k)).abs() <= tol)))
        })
        .collect();
    let status = |t: usize| -> char {
        let f = r.label[t];
        let g = painted.owner[t];
        if g >= 0 && !best_group(g) {
            'e'
        } else if f == usize::MAX && loose[t] {
            'n'
        } else if f == usize::MAX {
            'm'
        } else if !whole(f) {
            'x'
        } else if best[f].0 == g && painted.groups[g as usize].kind != Some(kind(f)) {
            't'
        } else if best[f].0 == g {
            'm'
        } else {
            's'
        }
    };
    let groups = by_group_json(mesh, painted, |out, tris| {
        out.push('"');
        out.extend(tris.iter().map(|&t| status(t)));
        out.push('"');
    });
    let face_rows: Vec<String> = (0..faces)
        .map(|f| {
            let mut by: Vec<(i64, f64)> = cover[f].iter().map(|(&g, &a)| (g, a / area[f])).collect();
            by.sort_by(|a, b| b.1.total_cmp(&a.1));
            format!(
                "{{\"id\":{f},\"type\":\"{}\",\"surface\":{},\"area\":{},\"whole\":{},\"typed\":{},\"groups\":[{}]}}",
                kind(f).name(),
                surface_json(&r.surfaces[f]),
                num(area[f] / total),
                whole(f),
                best[f].0 >= 0 && painted.groups[best[f].0 as usize].kind == Some(kind(f)),
                joined(by.iter().take(4).map(|(g, c)| format!("[{g},{}]", Num(*c))), ",")
            )
        })
        .collect();
    // where each face and each group is, to zoom to: their facets' bounding boxes
    let mut face_box = vec![[[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]]; faces];
    let mut group_box = vec![[[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]]; painted.groups.len()];
    let grow = |b: &mut [[f64; 3]; 2], t: usize| {
        for k in 0..3 {
            let p = mesh.corner(t, k);
            for a in 0..3 {
                b[0][a] = b[0][a].min(p[a]);
                b[1][a] = b[1][a].max(p[a]);
            }
        }
    };
    for t in 0..mesh.count {
        if r.label[t] != usize::MAX {
            grow(&mut face_box[r.label[t]], t);
        }
        if painted.owner[t] >= 0 {
            grow(&mut group_box[painted.owner[t] as usize], t);
        }
    }
    let boxes = |b: &[[[f64; 3]; 2]]| -> String { joined(b.iter().map(|b| format!("[{},{}]", Num3(b[0]), Num3(b[1]))), ",") };
    // the facets on no CAD face, in pieces sharing edges: each piece's size, groups and box
    let mut seen = vec![false; mesh.count];
    let mut pieces = Vec::new();
    for s in 0..mesh.count {
        if !loose[s] || seen[s] {
            continue;
        }
        seen[s] = true;
        let (mut stack, mut piece) = (vec![s], Vec::new());
        while let Some(t) = stack.pop() {
            piece.push(t);
            for e in &mesh.adjacency[t] {
                let u = e.neighbor;
                if loose[u] && !seen[u] {
                    seen[u] = true;
                    stack.push(u);
                }
            }
        }
        let mut b = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
        let mut owners: Vec<i64> = Vec::new();
        for &t in &piece {
            grow(&mut b, t);
            owners.push(painted.owner[t]);
        }
        owners.sort_unstable();
        owners.dedup();
        let area: f64 = piece.iter().map(|&t| mesh.areas[t]).sum();
        pieces.push(format!(
            "{{\"facets\":{},\"area\":{},\"groups\":[{}],\"box\":[{},{}]}}",
            piece.len(),
            num(area / total),
            joined(&owners, ","),
            v3(b[0]),
            v3(b[1])
        ));
    }
    let unlabelled: f64 = (0..mesh.count).filter(|&t| r.label[t] == usize::MAX).map(|t| mesh.areas[t]).sum();
    format!(
        "{{\"faces\":[{}],\"faceBox\":[{}],\"groupBox\":[{}],\"extra\":[{}],\"loose\":[{}],\"unlabelled\":{},\"status\":{{{}}},\"step\":[{}],\"stepText\":{}}}",
        face_rows.join(","),
        boxes(&face_box),
        boxes(&group_box),
        joined(&extra, ","),
        pieces.join(","),
        num(unlabelled / total),
        groups,
        joined(r.step_types.iter().map(|(n, c)| format!("[\"{}\",{c}]", esc(n))), ","),
        r.step_text.as_deref().map_or("null".to_string(), json_string)
    )
}

pub fn viewer_html(title: &str, glb: &[u8], report: &str) -> String {
    viewer_html_with(title, glb, report, None)
}

/// The viewer, with the CAD view when a reference (reference_json) is given.
pub fn viewer_html_with(title: &str, glb: &[u8], report: &str, reference: Option<&str>) -> String {
    viewer_html_extra(title, glb, report, reference, &ViewerExtra::default())
}

/// What another viewer adds to this one (scaffold_viewer.rs): HTML for the view buttons and the panel, and JavaScript
/// run inside the viewer's module: `vertex_views`, a condition (starting `||`) for views coloured per corner; `attr`,
/// an expression (ending `: `) choosing their colour attribute; `legend`, statements at the top of drawLegend; and
/// `script`, before the viewer opens.
#[derive(Default)]
pub struct ViewerExtra<'a> {
    pub buttons: &'a str,
    pub panel: &'a str,
    pub vertex_views: &'a str,
    pub attr: &'a str,
    pub legend: &'a str,
    pub script: &'a str,
}

/// The viewer with `extra` added.
pub fn viewer_html_extra(title: &str, glb: &[u8], report: &str, reference: Option<&str>, extra: &ViewerExtra) -> String {
    let type_colors: Vec<String> = Kind::ALL
        .iter()
        .map(|&k| Some(k))
        .chain([None])
        .map(|k| (k.map_or("freeform", |k| k.name()), type_rgb(k)))
        .map(|(n, c)| format!("\"{n}\":[{:.3},{:.3},{:.3}]", c[0], c[1], c[2]))
        .collect();
    let (title, glb) = (esc_html(title), base64(glb));
    let (report, reference) = (report.replace("</", "<\\/"), reference.unwrap_or("null").replace("</", "<\\/"));
    let type_colors = format!("{{{}}}", type_colors.join(","));
    fill(
        VIEWER,
        &[
            ("__X_BUTTONS__", extra.buttons),
            ("__X_PANEL__", extra.panel),
            ("__X_VC__", extra.vertex_views),
            ("__X_ATTR__", extra.attr),
            ("__X_LEGEND__", extra.legend),
            ("__X_SCRIPT__", extra.script),
            ("__TITLE__", &title),
            ("__GLB__", &glb),
            ("__REPORT__", &report),
            ("__TYPECOLORS__", &type_colors),
            ("__REFERENCE__", &reference),
        ],
    )
}

/// `template` with each placeholder of `subs` (a name between double underscores) replaced by its text, in one pass:
/// what is put in is not searched again.
pub(crate) fn fill(template: &str, subs: &[(&str, &str)]) -> String {
    let mut pieces: Vec<&str> = Vec::with_capacity(2 * subs.len() + 1);
    let (mut from, mut at) = (0, 0);
    while let Some(i) = template.get(at..).and_then(|rest| rest.find("__")).map(|i| at + i) {
        let rest = &template[i..];
        match subs.iter().find(|(name, _)| rest.starts_with(name)) {
            Some(&(name, text)) => {
                pieces.push(&template[from..i]);
                pieces.push(text);
                from = i + name.len();
                at = from;
            }
            // "_" is one byte: the next search starts within the text
            None => at = i + 1,
        }
    }
    pieces.push(&template[from..]);
    let mut out = String::with_capacity(pieces.iter().map(|p| p.len()).sum());
    for p in pieces {
        out.push_str(p);
    }
    out
}

fn esc_html(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

const VIEWER: &str = r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>__TITLE__ · face groups</title>
<style>
  :root { --bg: #1c1626; --panel: #261e33; --line: #3a3048; --text: #ece6f5; --dim: #a79cb8; --hi: #ffc685; }
  @media (prefers-color-scheme: light) { :root { --bg: #f4f1f8; --panel: #ffffff; --line: #ddd5e8; --text: #241b31; --dim: #6c6080; --hi: #c2410c; } }
  * { box-sizing: border-box; }
  html, body { margin: 0; height: 100%; background: var(--bg); color: var(--text); font: 13px/1.4 system-ui, sans-serif; }
  .app { display: grid; grid-template-columns: 1fr 360px; height: 100%; }
  #view { position: relative; min-height: 0; }
  canvas { display: block; width: 100%; height: 100%; }
  aside { min-width: 0; background: var(--panel); border-left: 1px solid var(--line); display: flex; flex-direction: column; min-height: 0; }
  header { padding: 14px 16px 10px; border-bottom: 1px solid var(--line); }
  h1 { font-size: 16px; margin: 0 0 4px; }
  .meta { color: var(--dim); }
  .seg { display: inline-flex; flex-wrap: wrap; max-width: 100%; margin-top: 10px; border: 1px solid var(--line); border-radius: 6px; overflow: hidden; }
  .seg button { background: none; border: 0; color: var(--text); padding: 5px 9px; cursor: pointer; font: inherit; }
  .seg button[aria-pressed="true"] { background: var(--line); }
  ul { list-style: none; margin: 0; padding: 0; overflow: auto; flex: 1; }
  li { padding: 7px 16px; border-bottom: 1px solid var(--line); cursor: pointer; display: grid; grid-template-columns: 14px 1fr auto; gap: 8px; align-items: center; }
  li:hover, li.on { background: color-mix(in srgb, var(--hi) 14%, transparent); }
  .sw { width: 12px; height: 12px; border-radius: 3px; }
  .num { color: var(--dim); font-variant-numeric: tabular-nums; }
  .detail { grid-column: 2 / 4; color: var(--dim); font-size: 12px; display: none; white-space: pre-wrap; }
  li.on .detail { display: block; }
  .legend { margin-top: 10px; color: var(--dim); font-size: 12px; }
  .ramp { height: 10px; border-radius: 3px; margin: 4px 0 2px; }
  .ticks { display: flex; justify-content: space-between; font-variant-numeric: tabular-nums; }
  .key { display: grid; grid-template-columns: 12px 1fr auto; gap: 6px 8px; align-items: center; margin-top: 4px; }
  .v { font-weight: 600; }
  .pick { cursor: pointer; text-decoration: underline dotted; padding: 1px 0; }
  .pick.cur { color: var(--hi); font-weight: 600; text-decoration: none; }
  .ent summary { cursor: pointer; overflow-wrap: anywhere; }
  .ent .kids { margin-left: 12px; }
  .nav { display: flex; flex-wrap: wrap; gap: 6px; align-items: center; margin-top: 10px; }
  .nav button { background: var(--line); color: var(--text); border: 0; border-radius: 5px; padding: 4px 8px; cursor: pointer; font: inherit; }
  .nav button:disabled { opacity: 0.4; cursor: default; }
  .now { margin-top: 6px; color: var(--text); min-height: 1em; }
  .legend { max-height: 45vh; overflow: auto; }
  .guide { display: flex; gap: 6px; align-items: center; margin-top: 6px; cursor: pointer; }
  .guidebox { margin-top: 8px; }
  .runs { margin-top: 6px; color: var(--dim); font-size: 12px; }
  .runs summary { cursor: pointer; }
  #guideRuns { max-height: 30vh; overflow: auto; }
  .construction > summary { cursor: pointer; margin-top: 6px; }
  .run { padding: 3px 4px; border-radius: 4px; cursor: pointer; font-variant-numeric: tabular-nums; }
  .run:hover, .run.on { background: color-mix(in srgb, var(--hi) 14%, transparent); color: var(--text); }
  .run .flag { color: #e0453a; font-weight: 600; }
  .hint { position: absolute; left: 12px; bottom: 10px; color: var(--dim); font-size: 12px; }
  @media (max-width: 760px) { .app { grid-template-columns: 1fr; grid-template-rows: 60vh auto; } aside { border-left: 0; border-top: 1px solid var(--line); } }
</style>
<script type="importmap">{ "imports": { "three": "https://cdn.jsdelivr.net/npm/three@0.160.0/build/three.module.js", "three/addons/": "https://cdn.jsdelivr.net/npm/three@0.160.0/examples/jsm/" } }</script>
</head>
<body>
<div class="app">
  <div id="view"><div class="hint">Drag: orbit about the point under the cursor · Right-drag: pan · Wheel: zoom to the point under the cursor, twice as big a notch · Click a face: select its group</div></div>
  <aside>
    <header>
      <h1>__TITLE__</h1>
      <div class="meta" id="meta"></div>
      <div class="seg"><button data-by="group" aria-pressed="true">Groups</button><button data-by="type" aria-pressed="false">Type</button><button data-by="fit" aria-pressed="false">Fit</button><button data-by="deviation" aria-pressed="false">Deviation</button><button data-by="angle" aria-pressed="false" title="Each facet's normal against its group's surface normal">Face angle</button><button data-by="face" aria-pressed="false" title="Each facet's interior (its centre and edge midpoints) against its group's surface, in mm">Face distance</button><button data-by="surface" aria-pressed="false">Surface</button><button data-by="cad" aria-pressed="false" hidden>CAD</button><button data-by="original" aria-pressed="false" hidden>Original CAD</button><button data-by="similar" aria-pressed="false" title="A game: click a facet, and the facets beside it alike in size and shape fill from it">Similar</button>__X_BUTTONS__</div>
      <label class="guide"><input type="checkbox" id="showMesh"> Show mesh, every facet's edges</label>
      <details class="guidebox construction" id="construction" hidden><summary>Construction geometry <span class="num" id="cgCount"></span></summary>
      <div class="guidebox" id="guide" hidden>
        <label class="guide"><input type="checkbox" id="guideAligned"> Fillet guide, aligned <span class="num" id="guideCount"></span></label>
        <label class="guide"><input type="checkbox" id="guideRaw"> Raw spines, as fitted</label>
        <details class="runs"><summary>Runs <span class="num" id="guideFlagged"></span></summary><div id="guideRuns"></div></details>
      </div>
__X_PANEL__      </details>
      <div class="legend" id="legend" hidden></div>
    </header>
    <ul id="list"></ul>
  </aside>
</div>
<script type="application/json" id="report">__REPORT__</script>
<script type="application/json" id="reference">__REFERENCE__</script>
<script type="module">
import * as THREE from 'three';
import { OrbitControls } from 'three/addons/controls/OrbitControls.js';
import { GLTFLoader } from 'three/addons/loaders/GLTFLoader.js';
import { LineSegments2 as SimLineSegments2 } from 'three/addons/lines/LineSegments2.js';
import { LineSegmentsGeometry as SimLineSegmentsGeometry } from 'three/addons/lines/LineSegmentsGeometry.js';
import { LineMaterial as SimLineMaterial } from 'three/addons/lines/LineMaterial.js';

const report = JSON.parse(document.getElementById('report').textContent);
// the original CAD's faces, when the page was made with them (the gallery): the CAD view
const reference = JSON.parse(document.getElementById('reference').textContent);
if (reference) document.querySelector('.seg button[data-by="cad"]').hidden = false;
if (reference?.stepText) document.querySelector('.seg button[data-by="original"]').hidden = false;
const CAD = { m: ['#c9c3d1', 'Face found whole, in its group'], x: ['#ff6a1a', 'Face not found whole (missing)'],
  t: ['#3b8bd6', 'Face found whole, its group of another type'], s: ['#f2d43a', 'Face found whole, this bit in another group'], e: ['#d23bd6', 'Extra group: no face\'s best'],
  n: ['#19d3e0', 'On no CAD face'] };
const CAD_RGB = Object.fromEntries(Object.entries(CAD).map(([k, v]) => [k, new THREE.Color(v[0])]));
const TYPE_COLORS = __TYPECOLORS__;
const glb = Uint8Array.from(atob('__GLB__'), (c) => c.charCodeAt(0)).buffer;

const view = document.getElementById('view');
const renderer = new THREE.WebGLRenderer({ antialias: true });
renderer.setPixelRatio(window.devicePixelRatio);
view.prepend(renderer.domElement);
const scene = new THREE.Scene();
scene.background = new THREE.Color(getComputedStyle(document.documentElement).getPropertyValue('--bg').trim());
const camera = new THREE.PerspectiveCamera(40, 1, 0.01, 1e7);
const controls = new OrbitControls(camera, renderer.domElement);
scene.add(new THREE.HemisphereLight(0xffffff, 0x404050, 1.6));
const sun = new THREE.DirectionalLight(0xffffff, 1.6);
camera.add(sun); sun.position.set(1, 1, 2); scene.add(camera);

// The studio's deviation views: a corner's level is log10(distance / diagonal); the heat ramp puts one stop per
// decade from 1e-7 (js/studio/renderer.js HEAT); a group's verdict is its farthest corner's against the export bars.
const HEAT = { from: -7, stops: ['#2c5fd6', '#22a6c9', '#3fbf5a', '#f2d43a', '#f0612e', '#b3141b'] };
const HEAT_RGB = HEAT.stops.map((h) => new THREE.Color(h));
const NO_SURFACE = new THREE.Color('#6b6b6b');
const VERDICTS = { on: ['#0ca30c', 'On its surface'], maybe: ['#fab219', 'Doubtful'], off: ['#d03b3b', 'Likely wrong'], none: ['#6b6b6b', 'No surface'] };
const heat = (level, out) => {
  if (level <= -99) return out.copy(NO_SURFACE);
  const x = Math.min(HEAT_RGB.length - 1, Math.max(0, level - HEAT.from));
  const i = Math.min(HEAT_RGB.length - 2, Math.floor(x));
  return out.copy(HEAT_RGB[i]).lerp(HEAT_RGB[i + 1], x - i);
};
const verdictOf = new Map(report.groups.map((g) => [g.id, g.deviation.verdict]));
// the facet views, each facet coloured by one value on the heat ramp, one stop per decade from 10^from: the angle
// (degrees) between its normal and its group's surface normal at its centre, and the distance (mm) of its interior
// (its centre and edge midpoints, the farthest) from its group's surface. Each keeps its worst facet and mean.
const FACET_VIEWS = {
  angle: { attr: '_angle', from: -3, unit: '°', what: "Angle between each facet's normal and its group's surface normal at the facet's centre, in degrees" },
  face: { attr: '_face', from: -6, fit: true, unit: ' mm', what: "Distance from its group's surface at every point of each facet, split in four through its edges' midpoints (the corners' and midpoints' distances, shaded between), in mm; a facet's worst: the farthest of its six points" },
};
for (const v of Object.values(FACET_VIEWS)) Object.assign(v, { worst: -1, sum: 0, n: 0, at: null, group: null, mark: null });
const facetHeat = (v, a, out) => {
  if (a < 0) return out.copy(NO_SURFACE);
  const x = Math.min(HEAT_RGB.length - 1, Math.max(0, Math.log10(Math.max(a, 1e-30)) - v.from));
  const i = Math.min(HEAT_RGB.length - 2, Math.floor(x));
  return out.copy(HEAT_RGB[i]).lerp(HEAT_RGB[i + 1], x - i);
};
const PLURAL = { plane: 'planes', cylinder: 'cylinders', cone: 'cones', sphere: 'spheres', torus: 'tori' };

const byGroup = new Map();
// the selection: a group
let selected = null, colorBy = 'group';
const highlighted = () => colorBy === 'cad' && cadHi ? cadHi : selected === null ? new Set() : new Set([selected]);
const gltf = await new GLTFLoader().parseAsync(glb, '');
const root = gltf.scene;
root.traverse((o) => {
  if (!o.isMesh) return;
  const node = o.userData.group !== undefined ? o : o.parent;
  o.userData = { ...node.userData };
  o.userData.groupColor = o.material.color.clone();
  o.material = o.material.clone();
  o.material.flatShading = true;
  // each corner's heat color, from its level
  const lv = o.geometry.getAttribute('_level');
  if (lv) {
    const col = new Float32Array(lv.count * 3), c = new THREE.Color();
    for (let i = 0; i < lv.count; i++) { heat(lv.getX(i), c); col[i * 3] = c.r; col[i * 3 + 1] = c.g; col[i * 3 + 2] = c.b; }
    o.userData.heat = new THREE.BufferAttribute(col, 3);
    o.geometry.setAttribute('color', o.userData.heat);
  }
  // each facet view's colours, its worst facet and its mean. A one-value view: a facet's three corners carry its value.
  // A two-value view (the face distance): each corner carries its own and the next edge's midpoint's, and the view
  // draws each facet split in four through its edges' midpoints, each point in its own colour
  o.userData.baseGeom = o.geometry;
  for (const [by, v] of Object.entries(FACET_VIEWS)) {
    const an = o.geometry.getAttribute(v.attr);
    if (!an) continue;
    const pos = o.geometry.getAttribute('position'), nrm = o.geometry.getAttribute('normal');
    const c = new THREE.Color();
    const facets = an.count / 3;
    const split = an.itemSize === 2;
    // the points drawn, three per (sub-)triangle: positions, normals and values
    const P = new Float32Array(facets * (split ? 36 : 9)), N = new Float32Array(P.length), V = new Float32Array(P.length / 3);
    let w = 0;
    const put = (p, n, val) => { P.set(p, w * 3); N.set(n, w * 3); V[w++] = val; };
    for (let f = 0; f < facets; f++) {
      const q = [0, 1, 2].map((k) => [pos.getX(3 * f + k), pos.getY(3 * f + k), pos.getZ(3 * f + k)]);
      const n = [nrm.getX(3 * f), nrm.getY(3 * f), nrm.getZ(3 * f)];
      let far = -1;
      if (split) {
        const d = [0, 1, 2].map((k) => an.getX(3 * f + k)), dm = [0, 1, 2].map((k) => an.getY(3 * f + k));
        const m = [0, 1, 2].map((k) => q[k].map((x, a) => (x + q[(k + 1) % 3][a]) / 2));
        // the corner triangles, then the middle one
        for (const [a, b, cc] of [[[q[0], d[0]], [m[0], dm[0]], [m[2], dm[2]]], [[m[0], dm[0]], [q[1], d[1]], [m[1], dm[1]]], [[m[2], dm[2]], [m[1], dm[1]], [q[2], d[2]]], [[m[0], dm[0]], [m[1], dm[1]], [m[2], dm[2]]]]) {
          put(a[0], n, a[1]); put(b[0], n, b[1]); put(cc[0], n, cc[1]);
        }
        far = Math.max(...d, ...dm);
      } else {
        far = an.getX(3 * f);
        for (let k = 0; k < 3; k++) put(q[k], n, far);
      }
      if (far >= 0) {
        v.sum += far; v.n++;
        if (far > v.worst) {
          v.worst = far; v.group = o.userData.group;
          v.at = new THREE.Vector3((q[0][0] + q[1][0] + q[2][0]) / 3, (q[0][1] + q[1][1] + q[2][1]) / 3, (q[0][2] + q[1][2] + q[2][2]) / 3);
        }
      }
    }
    o.userData['heat_' + by] = new THREE.BufferAttribute(new Float32Array(P.length), 3);
    o.userData['values_' + by] = V;
    if (split) {
      const g = new THREE.BufferGeometry();
      g.setAttribute('position', new THREE.BufferAttribute(P, 3));
      g.setAttribute('normal', new THREE.BufferAttribute(N, 3));
      g.setAttribute('color', o.userData['heat_' + by]);
      g.computeBoundingSphere();
      o.userData['geom_' + by] = g;
    }
  }
  // each facet's colour against the CAD (the GLB's facets are in the reference's order, three corners each)
  const st = reference?.status[o.userData.group ?? 'unpainted'];
  if (st) {
    const col = new Float32Array(st.length * 9);
    for (let t = 0; t < st.length; t++) {
      const c = CAD_RGB[st[t]];
      for (let k = 0; k < 3; k++) { col[t * 9 + k * 3] = c.r; col[t * 9 + k * 3 + 1] = c.g; col[t * 9 + k * 3 + 2] = c.b; }
    }
    o.userData.cad = new THREE.BufferAttribute(col, 3);
  }
  if (o.userData.group !== null && o.userData.group !== undefined) byGroup.set(o.userData.group, o);
  // creases and the group's own boundary only: every tessellation line would stripe the curved faces
  const edges = new THREE.LineSegments(new THREE.EdgesGeometry(o.geometry, 25), new THREE.LineBasicMaterial({ color: 0x000000, transparent: true, opacity: 0.6 }));
  o.add(edges);
});
// each facet view's colours, once every group's values are read: a view that follows the part puts its ramp's top at
// the decade above its worst, its stops a decade apart down from there
for (const [by, v] of Object.entries(FACET_VIEWS)) {
  if (v.fit && v.worst > 0) v.from = Math.ceil(Math.log10(v.worst)) - (HEAT.stops.length - 1);
  const c = new THREE.Color();
  root.traverse((o) => {
    const V = o.isMesh && o.userData['values_' + by], col = V && o.userData['heat_' + by];
    if (!col) return;
    for (let i = 0; i < V.length; i++) { facetHeat(v, V[i], c); col.setXYZ(i, c.r, c.g, c.b); }
    col.needsUpdate = true;
  });
}
scene.add(root);
// the mesh itself: every facet's edges, drawn on demand (a large part has many)
let meshLines = null;
document.getElementById('showMesh').addEventListener('change', (e) => {
  if (!meshLines) {
    meshLines = [];
    const mat = new THREE.LineBasicMaterial({ color: 0x000000, transparent: true, opacity: 0.45 });
    root.traverse((o) => {
      if (!o.isMesh) return;
      const wire = new THREE.LineSegments(new THREE.WireframeGeometry(o.geometry), mat);
      wire.raycast = () => {};
      meshLines.push(wire);
    });
    let k = 0;
    root.traverse((o) => { if (o.isMesh) o.add(meshLines[k++]); });
  }
  for (const w of meshLines) w.visible = e.target.checked;
});

const box = new THREE.Box3().setFromObject(root);
const size = box.getSize(new THREE.Vector3()).length() || 1;
// the corner farthest from its group's surface (the deviation view's worst), and a marker drawn there on demand
const worst = { level: -Infinity, at: null };
root.updateMatrixWorld(true);
root.traverse((o) => {
  const lv = o.isMesh && o.geometry.getAttribute('_level');
  if (!lv) return;
  const pos = o.geometry.getAttribute('position');
  for (let i = 0; i < lv.count; i++) {
    const x = lv.getX(i);
    if (x > -99 && x > worst.level) { worst.level = x; worst.at = o.localToWorld(new THREE.Vector3().fromBufferAttribute(pos, i)); }
  }
});
const worstMark = new THREE.Mesh(new THREE.SphereGeometry(size * 0.004, 16, 12), new THREE.MeshBasicMaterial({ color: 0xff00ff, depthTest: false, transparent: true, opacity: 0.8 }));
worstMark.renderOrder = 10;
worstMark.visible = false;
if (worst.at) { worstMark.position.copy(worst.at); scene.add(worstMark); }
// each facet view's worst facet, marked the same way
for (const v of Object.values(FACET_VIEWS)) {
  v.mark = worstMark.clone();
  v.mark.visible = false;
  if (v.at) { v.mark.position.copy(v.at); scene.add(v.mark); }
}
const zoomFacetWorst = (v) => {
  if (!v.at) return;
  const p = v.at.toArray();
  v.mark.visible = true;
  zoomTo([p, p]);
};
const zoomWorst = () => {
  if (!worst.at) return;
  const p = worst.at.toArray();
  worstMark.visible = true;
  zoomTo([p, p]);
};
const centre = box.getCenter(new THREE.Vector3());
controls.target.copy(centre);
camera.position.copy(centre).add(new THREE.Vector3(0.6, -0.9, 0.7).multiplyScalar(size));
camera.up.set(0, 0, 1);
camera.near = size / 1000; camera.far = size * 100; camera.updateProjectionMatrix();

// the fillet guide: each run of rounds as its spine, the rolling ball's centre path, seen through the part. Aligned:
// one radius per run, the rounds' spines met at the midpoints of the gaps between them (guide.rs); raw: each round's
// spine as fitted. A run that aligning moved by more than the tolerance is drawn in the flag colour.
// Construction geometry, hidden until asked for.
const guide = new THREE.Group(), rawGuide = new THREE.Group();
guide.visible = false;
rawGuide.visible = false;
const spines = report.spines ?? [];
const guideColor = new THREE.Color(getComputedStyle(document.documentElement).getPropertyValue('--hi').trim());
const turnedColor = new THREE.Color('#b07cff'), flagColor = new THREE.Color('#e0453a'), rawColor = new THREE.Color('#19d3e0'), pickColor = new THREE.Color('#ffffff');
const flagged = (sp) => sp.maxMove > sp.tolerance || sp.radiusSpread > sp.tolerance;
const overlay = (o) => { o.renderOrder = 10; return o; };
const runObjects = spines.map((sp) => {
  const own = flagged(sp) ? flagColor : sp.turned ? turnedColor : guideColor;
  const pts = sp.points.map((p) => new THREE.Vector3(...p));
  const mat = new THREE.LineBasicMaterial({ color: own, depthTest: false, transparent: true, opacity: 0.95 });
  const line = overlay(new (sp.closed ? THREE.LineLoop : THREE.Line)(new THREE.BufferGeometry().setFromPoints(pts), mat));
  guide.add(line);
  if (!sp.closed) guide.add(overlay(new THREE.Points(new THREE.BufferGeometry().setFromPoints([pts[0], pts[pts.length - 1]]), new THREE.PointsMaterial({ color: own, size: 6, sizeAttenuation: false, depthTest: false }))));
  const rawMat = new THREE.LineBasicMaterial({ color: rawColor, depthTest: false, transparent: true, opacity: 0.9 });
  for (const r of sp.raw) {
    const rp = r.map((p) => new THREE.Vector3(...p));
    rawGuide.add(overlay(new THREE.Line(new THREE.BufferGeometry().setFromPoints(rp), rawMat)));
    rawGuide.add(overlay(new THREE.Points(new THREE.BufferGeometry().setFromPoints([rp[0], rp[rp.length - 1]]), new THREE.PointsMaterial({ color: rawColor, size: 4, sizeAttenuation: false, depthTest: false }))));
  }
  return { sp, mat, rawMat, own };
});
scene.add(guide, rawGuide);
if (spines.length) {
  const box = document.getElementById('guide');
  box.hidden = false;
  document.getElementById('construction').hidden = false;
  const nFlag = spines.filter(flagged).length;
  const nTurned = spines.filter((s) => s.turned).length;
  document.getElementById('guideCount').textContent = `${spines.length} run${spines.length === 1 ? '' : 's'}, ${spines.reduce((n, s) => n + s.groups.length, 0)} rounds` + (nTurned ? ` (${nTurned} turned, in violet)` : '');
  document.getElementById('guideFlagged').textContent = nFlag ? `· ${nFlag} moved past the tolerance` : '· all within the tolerance';
  document.getElementById('guideAligned').addEventListener('change', (e) => { guide.visible = e.target.checked; });
  document.getElementById('guideRaw').addEventListener('change', (e) => { rawGuide.visible = e.target.checked; });
  // the runs, the flagged first: click one to pick it out (and select its first round's group)
  const fmt = (x) => x === 0 ? '0' : x < 1e-3 ? x.toExponential(1) : x.toPrecision(3);
  const order = runObjects.map((o, i) => i).sort((a, b) => (flagged(spines[b]) - flagged(spines[a])) || (spines[b].maxMove - spines[a].maxMove));
  const rows = document.getElementById('guideRuns');
  let picked = null;
  for (const i of order) {
    const { sp } = runObjects[i];
    const div = document.createElement('div');
    div.className = 'run';
    div.innerHTML = `${flagged(sp) ? '<span class="flag">!</span> ' : ''}${sp.turned ? 'turned ' : ''}r ${fmt(sp.radius)} · ${sp.groups.length} round${sp.groups.length === 1 ? '' : 's'}${sp.closed ? ', closed' : ''} · gap ${fmt(sp.maxGap)} · moved ${fmt(sp.maxMove)} · radii ±${fmt(sp.radiusSpread)} · kink ${sp.maxKinkDeg.toFixed(1)}°`;
    div.title = `groups ${sp.groups.join(', ')}; tolerance ${fmt(sp.tolerance)}`;
    div.addEventListener('click', () => {
      picked = picked === i ? null : i;
      rows.querySelectorAll('.run').forEach((r) => r.classList.toggle('on', r === div && picked === i));
      runObjects.forEach((o, k) => {
        const on = picked === null || picked === k;
        o.mat.color.copy(picked === k ? pickColor : o.own); o.mat.opacity = on ? 0.95 : 0.2;
        o.rawMat.opacity = on ? 0.9 : 0.15;
      });
      if (picked !== null) select(sp.groups[0]);
    });
    rows.append(div);
  }
}

// a group's colour in the current view (by type: one colour per type, the same in the list as on the part)
const typeColor = (t) => new THREE.Color().setRGB(...(TYPE_COLORS[t ?? 'freeform']), THREE.SRGBColorSpace);
function colorOf(o) {
  const t = o.userData.type;
  const g = o.userData.group;
  return colorBy === 'type' && t !== 'unpainted' ? typeColor(t)
    : colorBy === 'fit' ? new THREE.Color(VERDICTS[g === null || g === undefined ? 'none' : verdictOf.get(g)][0])
    : colorBy === 'deviation' || colorBy in FACET_VIEWS || colorBy === 'cad'__X_VC__ ? new THREE.Color(0xffffff)
    : colorBy === 'similar' ? new THREE.Color(0xc9c3d1)
    : o.userData.groupColor;
}
// the surface view: the selected group's whole surface, half transparent
const surfaceShow = new THREE.Group();
scene.add(surfaceShow);
const SURFACE_MAT = new THREE.MeshStandardMaterial({ color: 0xffc685, transparent: true, opacity: 0.5, side: THREE.DoubleSide, depthWrite: false, roughness: 0.6 });
// a grid of nu x nv quads over (u, v) in [0, 1]^2, its points f(u, v)
function gridGeometry(nu, nv, f) {
  const pos = [], idx = [];
  for (let i = 0; i <= nu; i++) for (let j = 0; j <= nv; j++) pos.push(...f(i / nu, j / nv).toArray());
  for (let i = 0; i < nu; i++) for (let j = 0; j < nv; j++) {
    const a = i * (nv + 1) + j, b = a + nv + 1;
    idx.push(a, b, a + 1, b, b + 1, a + 1);
  }
  const geo = new THREE.BufferGeometry();
  geo.setAttribute('position', new THREE.Float32BufferAttribute(pos, 3));
  geo.setIndex(idx);
  geo.computeVertexNormals();
  return geo;
}
// two unit vectors across `a`
function across(a) {
  const u = new THREE.Vector3().crossVectors(a, Math.abs(a.x) < 0.9 ? new THREE.Vector3(1, 0, 0) : new THREE.Vector3(0, 1, 0)).normalize();
  return [u, new THREE.Vector3().crossVectors(a, u)];
}
// the part's extent along `a` from `o`: [min, max], a little more
function spanAlong(o, a) {
  let lo = Infinity, hi = -Infinity;
  for (let k = 0; k < 8; k++) {
    const c = new THREE.Vector3(k & 1 ? box.max.x : box.min.x, k & 2 ? box.max.y : box.min.y, k & 4 ? box.max.z : box.min.z);
    const t = c.sub(o).dot(a);
    lo = Math.min(lo, t); hi = Math.max(hi, t);
  }
  const pad = 0.05 * (hi - lo);
  return [lo - pad, hi + pad];
}
function surfaceGeometryOf(g) {
  const s = g.surface;
  if (!s || !g.type) return null;
  const V = (x) => new THREE.Vector3(...x);
  const at = (o, a, u, v, x, y, z) => o.clone().addScaledVector(u, x).addScaledVector(v, y).addScaledVector(a, z);
  const TAU = 2 * Math.PI;
  const mid = new THREE.Box3().setFromObject(byGroup.get(g.id) ?? root).getCenter(new THREE.Vector3());
  if (g.type === 'plane') {
    const n = V(s.normal).normalize(), [u, v] = across(n);
    const c = mid.clone().addScaledVector(n, -mid.clone().sub(V(s.origin)).dot(n));
    return gridGeometry(1, 1, (x, y) => at(c, n, u, v, (x - 0.5) * size, (y - 0.5) * size, 0));
  }
  if (g.type === 'cylinder') {
    const a = V(s.axis).normalize(), [u, v] = across(a), o = V(s.point), [lo, hi] = spanAlong(o, a);
    return gridGeometry(96, 1, (x, y) => at(o, a, u, v, s.radius * Math.cos(TAU * x), s.radius * Math.sin(TAU * x), lo + (hi - lo) * y));
  }
  if (g.type === 'cone') {
    const a = V(s.axis).normalize(), [u, v] = across(a), o = V(s.apex), tan = Math.tan(THREE.MathUtils.degToRad(s.halfAngleDeg));
    const [lo, hi] = spanAlong(o, a);
    // the nappe the group is on, from the apex
    const side = mid.clone().sub(o).dot(a) >= 0;
    const t0 = side ? Math.max(0, lo) : Math.min(0, hi), t1 = side ? Math.max(0, hi) : Math.min(0, lo);
    return gridGeometry(96, 24, (x, y) => { const t = t0 + (t1 - t0) * y, r = Math.abs(t) * tan; return at(o, a, u, v, r * Math.cos(TAU * x), r * Math.sin(TAU * x), t); });
  }
  if (g.type === 'sphere') {
    const o = V(s.center), a = new THREE.Vector3(0, 0, 1), [u, v] = across(a);
    return gridGeometry(96, 48, (x, y) => { const p = Math.PI * y; return at(o, a, u, v, s.radius * Math.sin(p) * Math.cos(TAU * x), s.radius * Math.sin(p) * Math.sin(TAU * x), s.radius * Math.cos(p)); });
  }
  if (g.type === 'torus') {
    const a = V(s.axis).normalize(), [u, v] = across(a), o = V(s.center), R = s.majorRadius, r = s.minorRadius;
    return gridGeometry(128, 48, (x, y) => { const w = R + r * Math.cos(TAU * y); return at(o, a, u, v, w * Math.cos(TAU * x), w * Math.sin(TAU * x), r * Math.sin(TAU * y)); });
  }
  return null;
}
let surfaceOf = null;
function showSurface() {
  const want = colorBy === 'surface' && selected !== null ? selected : null;
  if (want === surfaceOf) return;
  surfaceOf = want;
  for (const c of surfaceShow.children) c.geometry.dispose();
  surfaceShow.clear();
  const geo = want === null ? null : surfaceGeometryOf(groupById.get(want));
  if (geo) surfaceShow.add(Object.assign(new THREE.Mesh(geo, SURFACE_MAT), { renderOrder: 5, raycast: () => {} }));
}
function paint() {
  showSurface();
  const hi = highlighted();
  // the original CAD view shows the original STEP instead of the painting; the similar view its own facets (the
  // part's hidden: still hit by a click's ray)
  root.visible = colorBy !== 'original' && colorBy !== 'similar';
  stepRoot.visible = colorBy === 'original';
  root.traverse((o) => {
    if (!o.isMesh) return;
    const base = colorOf(o);
    // a view drawn on the facets split (the face distance) swaps their geometry in
    const geom = o.userData['geom_' + colorBy] ?? o.userData.baseGeom;
    if (geom && o.geometry !== geom) o.geometry = geom;
    const vc = colorBy === 'deviation' || colorBy in FACET_VIEWS || colorBy === 'cad'__X_VC__;
    const attr = colorBy === 'cad' ? o.userData.cad : colorBy in FACET_VIEWS ? o.userData['heat_' + colorBy] : __X_ATTR__o.userData.heat;
    if (vc && attr && o.geometry.getAttribute('color') !== attr) o.geometry.setAttribute('color', attr);
    if (o.material.vertexColors !== vc) { o.material.vertexColors = vc; o.material.needsUpdate = true; }
    o.material.color.copy(base);
    o.material.emissive.setHex(hi.has(o.userData.group) ? 0x553311 : 0x000000);
    // a CAD object looked at shows through the rest of the part, which fades to a ghost
    const ghost = colorBy === 'cad' && cadHi !== null && !hi.has(o.userData.group);
    if (o.material.transparent !== ghost) { o.material.transparent = ghost; o.material.needsUpdate = true; }
    o.material.opacity = ghost ? 0.12 : 1;
    o.material.depthWrite = !ghost;
    for (const c of o.children) if (c.isLineSegments) c.material.opacity = ghost ? 0.08 : colorBy === 'similar' ? 0.15 : 0.6;
  });
  // the list's swatches follow the view (in the deviation view, the group's own colour)
  for (const li of list.children) {
    if (li.dataset.group === undefined) continue;
    const o = byGroup.get(Number(li.dataset.group));
    const c = o && colorBy !== 'deviation' && !(colorBy in FACET_VIEWS) && colorBy !== 'cad' && colorBy !== 'original' ? colorOf(o) : o?.userData.groupColor;
    li.querySelector('.sw').style.background = '#' + (c ? c.getHexString(THREE.SRGBColorSpace) : '888');
  }
}

const legend = document.getElementById('legend');
// the CAD view's objects to look at, in order: missing faces, faces of the wrong type, extra groups; each with the
// groups to highlight and the box to zoom to
const cadName = (g) => (g < 0 ? 'unpainted' : groupById.get(g)?.name ?? `group ${g}`);
let cadItems = [];
const buildCadItems = () => { cadItems = !reference ? [] : [
  ...reference.faces.filter((f) => !f.whole).map((f) => ({ kind: 'missing', box: reference.faceBox[f.id],
    groups: f.groups.map(([g]) => g).filter((g) => g >= 0),
    label: `face ${f.id}, ${f.type}, ${pct(f.area)} of the area: ` + f.groups.map(([g, c]) => `${cadName(g)} ${pct(c)}`).join(', ') })),
  ...reference.faces.filter((f) => f.whole && !f.typed).map((f) => ({ kind: 'type', box: reference.faceBox[f.id],
    groups: [f.groups[0][0]],
    label: `face ${f.id}, a ${f.type}: ${cadName(f.groups[0][0])}, a ${groupById.get(f.groups[0][0]).type ?? 'freeform'}` })),
  ...reference.extra.map((g) => ({ kind: 'extra', box: reference.groupBox[g], groups: [g],
    label: `${cadName(g)}: ${groupById.get(g).triangles} facets, ${groupById.get(g).type ?? 'freeform'}` })),
  ...(reference.loose ?? []).map((l) => ({ kind: 'loose', box: l.box, groups: l.groups.filter((g) => g >= 0),
    label: `${l.facets} facet${l.facets === 1 ? '' : 's'}, ${pct(l.area)} of the area, in ${l.groups.map(cadName).join(', ')}` })),
]; };
const CAD_KIND = { missing: 'Missing face', type: 'Wrong type', extra: 'Extra group', loose: 'On no CAD face' };
let cadIndex = -1, cadHi = null;
function cadMark() {
  const pos = document.getElementById('cadPos'), now = document.getElementById('cadNow');
  if (!pos) return;
  pos.textContent = cadItems.length ? `${cadIndex >= 0 ? cadIndex + 1 : '–'} / ${cadItems.length}` : 'nothing to look at';
  now.textContent = cadIndex >= 0 ? `${CAD_KIND[cadItems[cadIndex].kind]}: ${cadItems[cadIndex].label}` : '';
  for (const d of legend.querySelectorAll('.pick')) d.classList.toggle('cur', Number(d.dataset.item) === cadIndex);
  for (const id of ['cadPrev', 'cadNext', 'cadZoom']) document.getElementById(id).disabled = !cadItems.length || (id === 'cadZoom' && cadIndex < 0);
}
// go to an object: highlight its groups (the rest of the part a ghost) and zoom to it
function cadGo(i) {
  select(null);
  cadIndex = i;
  cadHi = new Set(cadItems[i].groups);
  zoomTo(cadItems[i].box);
  cadMark();
  paint();
}
const cadStep = (d) => cadItems.length && cadGo(cadIndex < 0 ? (d > 0 ? 0 : cadItems.length - 1) : (cadIndex + d + cadItems.length) % cadItems.length);
// frame a box ([min, max]; null: the whole part), looking from where the camera is now
function zoomTo(b) {
  const lo = b ? new THREE.Vector3(...b[0]) : box.min, hi = b ? new THREE.Vector3(...b[1]) : box.max;
  const c = lo.clone().add(hi).multiplyScalar(0.5);
  const r = Math.max(lo.distanceTo(hi), size * 0.02) / 2;
  const dir = camera.position.clone().sub(controls.target).normalize();
  const dist = (b ? 1.6 : 1.2) * r / Math.sin(THREE.MathUtils.degToRad(camera.fov / 2));
  controls.target.copy(c);
  camera.position.copy(c).addScaledVector(dir, dist);
  // the near plane back where the view starts (the wheel draws it in close up)
  camera.near = size / 1000; camera.updateProjectionMatrix();
  controls.update();
}
addEventListener('keydown', (e) => {
  if (colorBy === 'original' && e.key === 'Escape' && stepHi !== null) { stepPick(null, true); e.preventDefault(); return; }
  if (colorBy in FACET_VIEWS && !e.target.closest?.('input, textarea')) {
    const v = FACET_VIEWS[colorBy];
    if (e.key === 'w' || e.key === 'W') zoomFacetWorst(v);
    else if (e.key === 'Escape') { v.mark.visible = false; zoomTo(null); }
    return;
  }
  if (colorBy === 'deviation' && !e.target.closest?.('input, textarea')) {
    if (e.key === 'w' || e.key === 'W') zoomWorst();
    else if (e.key === 'Escape') { worstMark.visible = false; zoomTo(null); }
    return;
  }
  if (colorBy !== 'cad' || e.target.closest?.('input, textarea')) return;
  if (e.key === 'ArrowRight' || e.key === 'n') cadStep(1);
  else if (e.key === 'ArrowLeft' || e.key === 'p') cadStep(-1);
  else if ((e.key === 'z' || e.key === 'Z') && cadIndex >= 0) zoomTo(cadItems[cadIndex].box);
  else if (e.key === 'Escape') document.getElementById('cadAll')?.click();
  else return;
  e.preventDefault();
});
const pct = (x) => (x > 0 && x < 0.001 ? '<0.1' : (100 * x).toFixed(1)) + '%';
// ── the original CAD view: the original STEP itself, drawn by OpenCascade (occt-import-js, fetched on first use),
// each B-rep face selectable, with its entities. OpenCascade lists a solid's faces in its shells' order, which maps
// each drawn face to its ADVANCED_FACE; the planes, cylinders and spheres are checked against their entities.
const OCCT = 'https://cdn.jsdelivr.net/npm/occt-import-js@0.0.23/dist/';
const ANALYTIC = { PLANE: 'plane', CYLINDRICAL_SURFACE: 'cylinder', CONICAL_SURFACE: 'cone', SPHERICAL_SURFACE: 'sphere', TOROIDAL_SURFACE: 'torus' };
let step = null, stepState = 'idle', stepError = '', stepHi = null, stepColorBy = 'face';
const stepRoot = new THREE.Group();
stepRoot.visible = false;
scene.add(stepRoot);
// the DATA section's records by id: '#12 = PLANE(...)' -> 12 -> 'PLANE(...)', whitespace folded
function stepEntities(text) {
  const ents = new Map();
  const at = text.indexOf('DATA;');
  let start = at < 0 ? 0 : at + 5, quoted = false;
  for (let i = start; i < text.length; i++) {
    const c = text[i];
    if (c === "'") quoted = !quoted;
    else if (c === ';' && !quoted) {
      const m = /^\s*#(\d+)\s*=\s*([\s\S]*)$/.exec(text.slice(start, i));
      if (m) ents.set(Number(m[1]), m[2].replace(/\s+/g, ' ').trim());
      start = i + 1;
    }
  }
  return ents;
}
// an entity's type: its name, or a complex entity's parts joined by '+'
const entType = (rec) => {
  if (!rec) return '?';
  if (!rec.startsWith('(')) return (/^([A-Z0-9_]+)/.exec(rec) ?? [, '?'])[1];
  return [...rec.matchAll(/([A-Z][A-Z0-9_]*)\s*\(/g)].map((m) => m[1]).join('+');
};
const entRefs = (rec) => [...(rec ?? '').replace(/'[^']*'/g, '').matchAll(/#(\d+)/g)].map((m) => Number(m[1]));
const surfaceKind = (t) => ANALYTIC[t] ?? (t.includes('RATIONAL_B_SPLINE_SURFACE') ? 'rational B-spline surface'
  : t.includes('B_SPLINE_SURFACE') ? 'B-spline surface' : t.toLowerCase().replaceAll('_', ' '));
const curveKind = (t) => t.includes('B_SPLINE_CURVE') ? 'B-spline curve' : t.toLowerCase().replaceAll('_', ' ');
const STEP_TYPE_COLOR = { plane: 'plane', cylinder: 'cylinder', cone: 'cone', sphere: 'sphere', torus: 'torus' };
const stepFaceColor = (f) => stepColorBy === 'type'
  ? (STEP_TYPE_COLOR[f.kind] ? typeColor(STEP_TYPE_COLOR[f.kind]) : f.kind.includes('B-spline') ? new THREE.Color('#d23bd6') : new THREE.Color('#8a8a8a'))
  : new THREE.Color().setHSL((f.index * 0.618034 + 0.13) % 1, 0.62, 0.55, THREE.SRGBColorSpace);
// the numbers in a record, its strings left out
const recNums = (rec) => [...rec.replace(/'[^']*'/g, '').replace(/#\d+/g, '').matchAll(/[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?/g)].map((m) => Number(m[0]));
// a point's or direction's coordinates
const coords = (ents, id) => recNums(ents.get(id) ?? '').slice(0, 3);
// a face's surface in plain words, and its numbers
function surfaceSummary(ents, sid) {
  const rec = ents.get(sid) ?? '', t = entType(rec), kind = surfaceKind(t);
  const r = entRefs(rec), n = recNums(rec);
  const place = () => { const a = entRefs(ents.get(r[0])); return a.length >= 2 ? { o: coords(ents, a[0]), z: coords(ents, a[1]) } : null; };
  const v = (p) => `(${p.map((x) => fmt(x)).join(', ')})`;
  const p = ANALYTIC[t] ? place() : null;
  if (t === 'PLANE' && p) return `plane through ${v(p.o)}, normal ${v(p.z)}`;
  if (t === 'CYLINDRICAL_SURFACE' && p) return `cylinder, radius ${fmt(n[0])}, axis ${v(p.z)} through ${v(p.o)}`;
  if (t === 'CONICAL_SURFACE' && p) return `cone, radius ${fmt(n[0])} at ${v(p.o)}, half angle ${fmt(n[1])}, axis ${v(p.z)}`;
  if (t === 'SPHERICAL_SURFACE' && p) return `sphere, radius ${fmt(n[0])}, centre ${v(p.o)}`;
  if (t === 'TOROIDAL_SURFACE' && p) return `torus, radii ${fmt(n[0])} and ${fmt(n[1])}, centre ${v(p.o)}, axis ${v(p.z)}`;
  const bs = /B_SPLINE_SURFACE(?:_WITH_KNOTS)?\s*\(\s*(?:'[^']*'\s*,\s*)?(\d+)\s*,\s*(\d+)\s*,\s*\(((?:\s*\([^()]*\)\s*,?)+)\)/.exec(rec);
  if (bs) {
    const rows = [...bs[3].matchAll(/\(([^()]*)\)/g)];
    return `${kind}, degree ${bs[1]} × ${bs[2]}, ${rows.length} × ${entRefs(rows[0]?.[1]).length} control points` +
      (t.includes('RATIONAL') ? ', weighted' : '') + (/\.T\.\s*,\s*\.T\./.test(rec) ? ', closed both ways' : '');
  }
  return kind;
}
// the face's loops and their edges' curve types
function faceBounds(ents, fid) {
  const bounds = entRefs(ents.get(fid)).filter((r) => /^FACE_(OUTER_)?BOUND/.test(entType(ents.get(r))));
  const curves = {};
  let edges = 0;
  for (const b of bounds) {
    const loop = entRefs(ents.get(b))[0];
    for (const oe of entRefs(ents.get(loop))) {
      if (entType(ents.get(oe)) !== 'ORIENTED_EDGE') continue;
      edges++;
      const ec = entRefs(ents.get(oe)).find((r) => entType(ents.get(r)) === 'EDGE_CURVE');
      const cid = entRefs(ents.get(ec)).find((r) => entType(ents.get(r)) !== 'VERTEX_POINT');
      const c = entType(ents.get(cid));
      // a curve on a surface (or a seam) is its 3D curve, said so
      const k = c === 'SURFACE_CURVE' || c === 'SEAM_CURVE'
        ? `${curveKind(entType(ents.get(entRefs(ents.get(cid))[0])))} (${c === 'SEAM_CURVE' ? 'seam' : 'on the surface'})` : curveKind(c);
      curves[k] = (curves[k] ?? 0) + 1;
    }
  }
  return { loops: bounds.length, edges, curves };
}
// is every corner of the drawn face `f` on its entity's plane, cylinder or sphere (null: not one of those)?
function onEntity(ents, f, P, I, unit) {
  const rec = ents.get(f.surface) ?? '', t = entType(rec);
  if (t !== 'PLANE' && t !== 'CYLINDRICAL_SURFACE' && t !== 'SPHERICAL_SURFACE') return null;
  const a = entRefs(ents.get(entRefs(rec)[0]));
  const o = coords(ents, a[0]), z0 = coords(ents, a[1]), r = recNums(rec)[0] ?? 0;
  const zl = Math.hypot(...z0) || 1, z = z0.map((x) => x / zl);
  let worst = 0;
  for (let tri = f.first; tri <= f.last; tri++) for (let c = 0; c < 3; c++) {
    const v = I[tri * 3 + c], q = [0, 1, 2].map((k) => P[v * 3 + k] / unit - o[k]);
    const along = q[0] * z[0] + q[1] * z[1] + q[2] * z[2];
    const d = t === 'PLANE' ? Math.abs(along) : t === 'SPHERICAL_SURFACE' ? Math.abs(Math.hypot(...q) - r)
      : Math.abs(Math.hypot(q[0] - along * z[0], q[1] - along * z[1], q[2] - along * z[2]) - r);
    worst = Math.max(worst, d);
  }
  return worst;
}
async function loadStep() {
  if (stepState !== 'idle') return;
  stepState = 'loading';
  drawLegend();
  try {
    if (!window.occtimportjs) await new Promise((ok, fail) => {
      const s = document.createElement('script');
      s.src = OCCT + 'occt-import-js.js'; s.onload = ok; s.onerror = () => fail(new Error('could not fetch OpenCascade (occt-import-js) from jsdelivr'));
      document.head.append(s);
    });
    const occt = await window.occtimportjs({ locateFile: (f) => OCCT + f });
    const text = reference.stepText;
    const r = occt.ReadStepFile(new TextEncoder().encode(text), { linearUnit: 'millimeter' });
    if (!r.success) throw new Error('OpenCascade could not read the STEP');
    const ents = stepEntities(text);
    // the B-rep faces in the shells' order, as OpenCascade lists them
    const shellFaces = [];
    for (const [, rec] of ents) if (/^(CLOSED_SHELL|OPEN_SHELL)\s*\(/.test(rec)) shellFaces.push(...entRefs(rec));
    const faces = [];
    for (const m of r.meshes) {
      const P = new Float32Array(m.attributes.position.array), I = new Uint32Array(m.index.array);
      const g = new THREE.BufferGeometry();
      g.setAttribute('position', new THREE.BufferAttribute(P, 3));
      if (m.attributes.normal) g.setAttribute('normal', new THREE.BufferAttribute(new Float32Array(m.attributes.normal.array), 3));
      g.setIndex(new THREE.BufferAttribute(I, 1));
      if (!m.attributes.normal) g.computeVertexNormals();
      g.setAttribute('color', new THREE.BufferAttribute(new Float32Array(P.length), 3));
      const mesh = new THREE.Mesh(g, new THREE.MeshStandardMaterial({ vertexColors: true, side: THREE.DoubleSide, roughness: 0.75, metalness: 0.05 }));
      mesh.userData.faces = [];
      for (const bf of m.brep_faces) {
        const index = faces.length, id = shellFaces[index];
        const rec = ents.get(id) ?? '';
        const surface = entRefs(rec).filter((x) => !/^FACE_(OUTER_)?BOUND/.test(entType(ents.get(x)))).pop();
        const f = { index, id, surface, kind: surfaceKind(entType(ents.get(surface))), first: bf.first, last: bf.last, mesh, P, I };
        // its box and area, in OpenCascade's millimetres
        const lo = [Infinity, Infinity, Infinity], hi = [-Infinity, -Infinity, -Infinity];
        let area = 0;
        for (let t = bf.first; t <= bf.last; t++) {
          const p = [0, 1, 2].map((c) => [0, 1, 2].map((k) => P[I[t * 3 + c] * 3 + k]));
          for (const q of p) for (let k = 0; k < 3; k++) { lo[k] = Math.min(lo[k], q[k]); hi[k] = Math.max(hi[k], q[k]); }
          const u = p[1].map((x, k) => x - p[0][k]), w = p[2].map((x, k) => x - p[0][k]);
          area += Math.hypot(u[1] * w[2] - u[2] * w[1], u[2] * w[0] - u[0] * w[2], u[0] * w[1] - u[1] * w[0]) / 2;
        }
        f.box = [lo, hi]; f.area = area;
        faces.push(f); mesh.userData.faces.push(f);
      }
      // the B-rep's edges: where two faces meet, and the open borders (vertices are per face: matched by position)
      const key = (v) => `${P[v * 3].toFixed(5)},${P[v * 3 + 1].toFixed(5)},${P[v * 3 + 2].toFixed(5)}`;
      const seen = new Map();
      for (const f of mesh.userData.faces) for (let t = f.first; t <= f.last; t++) for (let c = 0; c < 3; c++) {
        const a = I[t * 3 + c], b = I[t * 3 + (c + 1) % 3], ka = key(a), kb = key(b);
        const k = ka < kb ? ka + '|' + kb : kb + '|' + ka;
        const e = seen.get(k);
        if (!e) seen.set(k, { a, b, faces: [f.index] }); else e.faces.push(f.index);
      }
      const lines = [];
      for (const e of seen.values()) if (e.faces.length !== 2 || e.faces[0] !== e.faces[1]) for (const v of [e.a, e.b]) lines.push(P[v * 3], P[v * 3 + 1], P[v * 3 + 2]);
      const lg = new THREE.BufferGeometry();
      lg.setAttribute('position', new THREE.BufferAttribute(new Float32Array(lines), 3));
      mesh.add(new THREE.LineSegments(lg, new THREE.LineBasicMaterial({ color: 0x000000, transparent: true, opacity: 0.7 })));
      stepRoot.add(mesh);
    }
    // the file's unit against OpenCascade's millimetres: the one that puts the checked faces on their entities
    const sample = faces.filter((f) => /^(PLANE|CYLINDRICAL_SURFACE|SPHERICAL_SURFACE)/.test(entType(ents.get(f.surface)))).slice(0, 40);
    const stepBox = new THREE.Box3().setFromObject(stepRoot), stepSize = stepBox.getSize(new THREE.Vector3()).length() || 1;
    let unit = 1, best = -1;
    for (const u of [1, 1000, 25.4, 10, 304.8]) {
      const n = sample.filter((f) => onEntity(ents, f, f.P, f.I, u) <= 1e-4 * stepSize / u).length;
      if (n > best) { best = n; unit = u; }
    }
    let checked = 0, on = 0;
    for (const f of faces) {
      const d = onEntity(ents, f, f.P, f.I, unit);
      if (d === null) continue;
      checked++;
      if (d <= 1e-4 * stepSize / unit) on++;
    }
    // the drawing in the painted mesh's units: OpenCascade's millimetres scaled to the mesh's size, by a whole unit
    const ratio = size / stepSize;
    const k = [1, 1000, 0.001, 25.4, 1 / 25.4, 10, 0.1].reduce((b, x) => (Math.abs(Math.log(x / ratio)) < Math.abs(Math.log(b / ratio)) ? x : b), 1);
    stepRoot.scale.setScalar(k);
    step = { ents, faces, checked, on, count: shellFaces.length, scale: k };
    stepState = 'ready';
    stepColors();
    // opened as viewer.html#original/face=N: that face picked
    const asked = Number((/face=(\d+)/.exec(location.hash) ?? [])[1]);
    if (asked >= 1 && asked <= faces.length) { stepHi = asked - 1; stepColors(); zoomTo(faces[stepHi].box.map((p) => p.map((x) => x * k))); }
  } catch (e) {
    stepState = 'failed'; stepError = String(e.message ?? e);
  }
  drawLegend();
  paint();
}
// every drawn face's colour; with one picked, the rest fade
function stepColors() {
  if (!step) return;
  const bg = new THREE.Color(getComputedStyle(document.documentElement).getPropertyValue('--bg').trim() || '#202024');
  for (const mesh of stepRoot.children) {
    const col = mesh.geometry.getAttribute('color'), I = mesh.geometry.index.array, c = new THREE.Color();
    for (const f of mesh.userData.faces) {
      c.copy(stepFaceColor(f));
      if (stepHi !== null && f.index !== stepHi) c.lerp(bg, 0.82);
      for (let t = f.first; t <= f.last; t++) for (let k = 0; k < 3; k++) col.setXYZ(I[t * 3 + k], c.r, c.g, c.b);
    }
    col.needsUpdate = true;
  }
}
function stepPick(i, zoom) {
  stepHi = i;
  stepColors();
  drawLegend();
  if (zoom) zoomTo(i === null ? null : step.faces[i].box.map((p) => p.map((x) => x * step.scale)));
  legend.querySelector('.spick.cur')?.scrollIntoView({ block: 'nearest' });
}
// an entity and what it refers to, opened one level at a time
function entityTree(id, depth = 0) {
  const rec = step.ents.get(id);
  const refs = [...new Set(entRefs(rec))];
  const text = rec === undefined ? '(not in the file)' : rec.length > 400 ? rec.slice(0, 400) + ' …' : rec;
  return `<details class="ent" data-id="${id}"${depth === 0 ? ' open' : ''}><summary><b>#${id}</b> ${esc(text)}</summary>` +
    (refs.length ? `<div class="kids" data-refs="${refs.join(',')}"></div>` : '') + `</details>`;
}
function wireTree(el) {
  for (const d of el.querySelectorAll('details.ent')) {
    if (d.dataset.wired) continue;
    d.dataset.wired = '1';
    const fill = () => {
      const kids = d.querySelector(':scope > .kids');
      if (!kids || kids.dataset.done) return;
      kids.dataset.done = '1';
      kids.innerHTML = kids.dataset.refs.split(',').map((r) => entityTree(Number(r), 1)).join('');
      wireTree(kids);
    };
    if (d.open) fill();
    d.addEventListener('toggle', () => d.open && fill());
  }
}
function stepLegend() {
  if (stepState !== 'ready') {
    legend.innerHTML = stepState === 'failed' ? `The original STEP could not be drawn: ${esc(stepError)}`
      : `Drawing the original STEP with OpenCascade (occt-import-js, about 8 MB from jsdelivr on first use)…`;
    return;
  }
  const { faces, ents } = step;
  const kinds = {};
  for (const f of faces) kinds[f.kind] = (kinds[f.kind] ?? 0) + 1;
  const total = faces.reduce((a, f) => a + f.area, 0) || 1;
  const sw = (c) => `<span class="sw" style="background:#${c.getHexString(THREE.SRGBColorSpace)}"></span>`;
  const mapped = step.count === faces.length && step.on === step.checked;
  let html = `The original STEP, as OpenCascade draws it: ${faces.length} faces, ` +
    Object.entries(kinds).sort((a, b) => b[1] - a[1]).map(([k, n]) => `${n} ${esc(k)}`).join(', ') + '. ' +
    (mapped ? `Each face is its ADVANCED_FACE (${step.on} of ${step.checked} planes, cylinders and spheres checked on their entities).`
      : `<b>The faces may not be their entities:</b> ${faces.length} drawn, ${step.count} in the shells, ${step.on} of ${step.checked} checked on their entities.`) +
    ` Click a face on the part or below.` +
    `<div class="nav">Colour by <button id="stepByFace" aria-pressed="${stepColorBy === 'face'}">Face</button><button id="stepByType" aria-pressed="${stepColorBy === 'type'}">Type</button>` +
    `<button id="stepAll" title="The whole part (Esc)">Whole part</button></div>`;
  if (stepHi !== null) {
    const f = faces[stepHi], rec = ents.get(f.id) ?? '';
    const b = faceBounds(ents, f.id);
    const name = (/^ADVANCED_FACE\s*\(\s*'([^']*)'/.exec(rec) ?? [])[1];
    html += `<div class="now" style="margin-top:8px">${sw(stepFaceColor(f))}<b>Face ${f.index + 1} · #${f.id} ${esc(entType(rec))}</b>${name ? ` '${esc(name)}'` : ''}` +
      `<div>Surface #${f.surface}: ${esc(surfaceSummary(ents, f.surface))}</div>` +
      `<div>Same sense as its surface: ${/\.T\.\s*\)\s*$/.test(rec) ? 'yes' : /\.F\.\s*\)\s*$/.test(rec) ? 'no (reversed)' : '?'}</div>` +
      `<div>${b.loops} loop${b.loops === 1 ? '' : 's'}, ${b.edges} edges: ${Object.entries(b.curves).map(([k, n]) => `${n} ${esc(k)}`).join(', ') || 'none'}</div>` +
      `<div>Area ${pct(f.area / total)} of the part</div>` +
      `<div style="margin-top:4px"><b>Its entities</b> (open one to follow it)</div>${entityTree(f.id)}</div>`;
  }
  html += `<div style="margin-top:8px"><b>Faces</b> (${faces.length}), in the file's order</div>` +
    faces.map((f) => `<div class="pick spick${f.index === stepHi ? ' cur' : ''}" data-face="${f.index}">${sw(stepFaceColor(f))}` +
      `${f.index + 1}. #${f.id} ${esc(f.kind)} <span class="num">${pct(f.area / total)}</span></div>`).join('');
  legend.innerHTML = html;
  for (const d of legend.querySelectorAll('.spick')) d.addEventListener('click', () => stepPick(Number(d.dataset.face) === stepHi ? null : Number(d.dataset.face), true));
  document.getElementById('stepAll').addEventListener('click', () => stepPick(null, true));
  for (const [id, by] of [['stepByFace', 'face'], ['stepByType', 'type']]) document.getElementById(id).addEventListener('click', () => { stepColorBy = by; stepColors(); drawLegend(); });
  wireTree(legend);
}
function drawLegend() {
  const d = report.deviation;
  legend.hidden = colorBy === 'group';
  if (colorBy !== 'deviation') worstMark.visible = false;
  for (const [by, v] of Object.entries(FACET_VIEWS)) if (colorBy !== by && v.mark) v.mark.visible = false;
__X_LEGEND__  if (colorBy === 'type') {
    const row = (k) => `<span class="sw" style="background:#${typeColor(k).getHexString(THREE.SRGBColorSpace)}"></span><span>${k}</span><span class="num">${report.types[k]}</span>`;
    legend.innerHTML = `Each group in its type's colour; number of groups` +
      `<div class="key">${['plane', 'cylinder', 'cone', 'sphere', 'torus'].map(row).join('')}</div>`;
  } else if (colorBy === 'surface') {
    legend.innerHTML = 'Select a group, on the part or in the list: its whole fitted surface is drawn at 50%, a plane ' +
      'as a square the size of the part, a cylinder or cone across the part along its axis (a cone from its apex), a ' +
      'sphere or torus whole. A group with no surface has none drawn.';
  } else if (colorBy in FACET_VIEWS) {
    const v = FACET_VIEWS[colorBy];
    const stops = HEAT.stops.map((h, i) => `${h} ${(100 * i / (HEAT.stops.length - 1)).toFixed(0)}%`).join(', ');
    const ticks = HEAT.stops.map((_, i) => `<span>1e${v.from + i}</span>`).join('');
    const val = (x) => (x !== 0 && Math.abs(x) < 1e-3 ? x.toExponential(2) : x.toPrecision(3)) + v.unit;
    const worstGroup = v.group === null || v.group === undefined ? '' : ` (group ${v.group})`;
    legend.innerHTML = v.what +
      `<div class="ramp" style="background:linear-gradient(90deg, ${stops})"></div><div class="ticks">${ticks}</div>` +
      `<div style="margin-top:6px">Worst <span class="v">${v.worst < 0 ? '–' : val(v.worst)}</span>${worstGroup} · mean <span class="v">${v.n ? val(v.sum / v.n) : '–'}</span> over the facets on a surface · grey: no surface</div>` +
      `<div class="nav"><button id="facetWorst" title="Zoom to the worst facet, marked in magenta (W)"${v.at ? '' : ' disabled'}>Zoom to worst</button>` +
      `<button id="facetAll" title="The whole part (Esc)">Whole part</button></div>`;
    document.getElementById('facetWorst').addEventListener('click', () => zoomFacetWorst(v));
    document.getElementById('facetAll').addEventListener('click', () => { v.mark.visible = false; zoomTo(null); });
  } else if (colorBy === 'deviation') {
    const stops = HEAT.stops.map((h, i) => `${h} ${(100 * i / (HEAT.stops.length - 1)).toFixed(0)}%`).join(', ');
    const ticks = HEAT.stops.map((_, i) => `<span>1e${HEAT.from + i}</span>`).join('');
    legend.innerHTML = `Distance of each corner from its group's surface, × the diagonal (${fmt(report.diagonal)})` +
      `<div class="ramp" style="background:linear-gradient(90deg, ${stops})"></div><div class="ticks">${ticks}</div>` +
      `<div style="margin-top:6px">Worst <span class="v">${d.worstRel.toExponential(1)}</span> · RMS <span class="v">${d.rmsRel === null ? '–' : d.rmsRel.toExponential(1)}</span> × diagonal · grey: no surface</div>` +
      `<div class="nav"><button id="devWorst" title="Zoom to the corner farthest from its surface, marked in magenta (W)"${worst.at ? '' : ' disabled'}>Zoom to worst</button>` +
      `<button id="devAll" title="The whole part (Esc)">Whole part</button></div>`;
    document.getElementById('devWorst').addEventListener('click', zoomWorst);
    document.getElementById('devAll').addEventListener('click', () => { worstMark.visible = false; zoomTo(null); });
  } else if (colorBy === 'original') {
    if (stepState === 'idle') loadStep();
    else stepLegend();
  } else if (colorBy === 'cad') {
    const share = (k) => { let n = 0, all = 0; for (const s of Object.values(reference.status)) for (const c of s) { all++; if (c === k) n++; } return all ? n / all : 0; };
    const row = (k) => `<span class="sw" style="background:${CAD[k][0]}"></span><span>${CAD[k][1]}</span><span class="num">${pct(share(k))}</span>`;
    const faces = reference.faces, missing = faces.filter((f) => !f.whole), mistyped = faces.filter((f) => f.whole && !f.typed);
    const item = (i) => `<div class="pick" data-item="${i}">${esc(cadItems[i].label)}</div>`;
    const section = (title, kind) => {
      const ids = cadItems.map((_, i) => i).filter((i) => cadItems[i].kind === kind);
      return `<div style="margin-top:8px"><b>${title}</b> (${ids.length})${ids.length ? '' : ': none'}</div>` + ids.map(item).join('');
    };
    legend.innerHTML = `Against the original CAD's ${faces.length} faces: ${faces.length - missing.length} found whole (one group covers 90%+), ` +
      `${report.groups.length} groups. Share of the facets` +
      `<div class="key">${['m', 'x', 't', 's', 'e', 'n'].map(row).join('')}</div>` +
      `<div class="nav"><button id="cadPrev" title="Previous (←)">◀ Prev</button><span id="cadPos" class="num"></span>` +
      `<button id="cadNext" title="Next (→)">Next ▶</button><button id="cadZoom" title="Zoom to it (Z)">Zoom to</button><button id="cadAll" title="The whole part (Esc)">Whole part</button></div>` +
      `<div id="cadNow" class="now"></div>` +
      section('Missing faces', 'missing') + (mistyped.length ? section('Wrong type', 'type') : '') + section('Extra groups', 'extra') +
      (cadItems.some((x) => x.kind === 'loose') ? section('On no CAD face', 'loose') : '');
    for (const d of legend.querySelectorAll('.pick')) d.addEventListener('click', () => cadGo(Number(d.dataset.item)));
    document.getElementById('cadPrev').addEventListener('click', () => cadStep(-1));
    document.getElementById('cadNext').addEventListener('click', () => cadStep(1));
    document.getElementById('cadZoom').addEventListener('click', () => cadIndex >= 0 && zoomTo(cadItems[cadIndex].box));
    document.getElementById('cadAll').addEventListener('click', () => { cadIndex = -1; cadHi = null; zoomTo(null); cadMark(); paint(); });
    cadMark();
  } else if (colorBy === 'similar') {
    simBuild();
    legend.replaceChildren(simPanel());
    simStatus();
  } else if (colorBy === 'fit') {
    const row = (k) => `<span class="sw" style="background:${VERDICTS[k][0]}"></span><span>${VERDICTS[k][1]}</span><span class="num">${pct(d[k])}</span>`;
    legend.innerHTML = `Each group by its farthest corner: on its surface up to ${d.onBar.toExponential(0)} × the diagonal, likely wrong past ${d.offBar.toExponential(0)}; share of the area` +
      `<div class="key">${['on', 'maybe', 'off', 'none'].map(row).join('')}</div>`;
  }
}

const esc = (s) => String(s).replace(/[&<>]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;' })[c]);
const fmt = (v) => (Math.abs(v) >= 100 ? v.toFixed(2) : Number(v.toPrecision(4)).toString());
// a surface's parameters as shown: lengths to 0.001 mm, angles to 0.001 degree, directions to 1e-6 (no trailing
// zeros, no -0); the report keeps them in full
const round = (x, step) => { const r = Math.round(x / step) * step; return Object.is(r, -0) || Math.abs(r) < step / 2 ? '0' : Number(r.toFixed(Math.max(0, -Math.floor(Math.log10(step))))).toString(); };
const mm = (x) => round(x, 0.001);
const describe = (g) => {
  const v = (a) => '(' + a.map(mm).join(', ') + ')';
  const dir = (a) => '(' + a.map((x) => round(x, 1e-6)).join(', ') + ')';
  if (!g.surface) return 'no surface';
  const s = g.surface;
  const lines = { plane: () => `normal ${dir(s.normal)}\norigin ${v(s.origin)}`,
    cylinder: () => `radius ${mm(s.radius)}\naxis ${dir(s.axis)} through ${v(s.point)}`,
    cone: () => `half-angle ${round(s.halfAngleDeg, 0.001)}°\napex ${v(s.apex)}, axis ${dir(s.axis)}`,
    sphere: () => `radius ${mm(s.radius)}\ncentre ${v(s.center)}`,
    torus: () => `radii ${mm(s.majorRadius)} / ${mm(s.minorRadius)}\ncentre ${v(s.center)}, axis ${dir(s.axis)}` };
  const d = g.deviation;
  if (!d) return lines[g.type]();
  return lines[g.type]() + `\n${VERDICTS[d.verdict][1]}: worst ${d.max.toExponential(1)} (${d.maxRel.toExponential(1)} × diagonal)` +
    `\nRMS ${d.rms.toExponential(1)} · p95 ${d.p95.toExponential(1)} · mean ${d.mean.toExponential(1)} · typed by ${g.typedBy}`;
};
const groupById = new Map(report.groups.map((g) => [g.id, g]));

const list = document.getElementById('list');
const t = report.types;
document.getElementById('meta').textContent =
  `${report.triangles.toLocaleString()} triangles · ${report.groups.length} groups · ${t.plane} planes, ${t.cylinder} cylinders, ${t.cone} cones, ${t.sphere} spheres, ${t.torus} tori, ${t.freeform} freeform` +
  (report.unpainted ? ` · ${report.unpainted} unpainted` : '');
function groupRows() {
  for (const g of report.groups) {
    const li = document.createElement('li');
    li.dataset.group = g.id;
    const c = byGroup.get(g.id)?.userData.groupColor;
    li.innerHTML = `<span class="sw" style="background:#${c ? c.getHexString() : '888'}"></span><span>${g.name}</span><span class="num">${g.triangles}</span><span class="detail"></span>`;
    li.querySelector('.detail').textContent = describe(g);
    li.addEventListener('click', () => select(selected === g.id ? null : g.id));
    list.append(li);
  }
}
groupRows();
buildCadItems();
function select(id) {
  selected = id;
  // a group picked on the part or in the list leaves the CAD object being looked at
  if (id !== null) { cadHi = null; cadIndex = -1; cadMark(); }
  for (const li of list.children) {
    li.classList.toggle('on', li.dataset.group !== undefined && Number(li.dataset.group) === id);
  }
  list.querySelector('li.on')?.scrollIntoView({ block: 'nearest' });
  paint();
}
for (const b of document.querySelectorAll('.seg button')) {
  b.addEventListener('click', () => {
    colorBy = b.dataset.by;
    for (const o of document.querySelectorAll('.seg button')) o.setAttribute('aria-pressed', String(o === b));
    drawLegend();
    paint();
  });
}
const ray = new THREE.Raycaster(), ptr = new THREE.Vector2();
let down = null;
renderer.domElement.addEventListener('pointerdown', (e) => { down = [e.clientX, e.clientY]; });

// Orbit about the point of the part under the cursor (the nearest one the ray meets; a ghosted group only when
// nothing solid is there), or about the view's centre over empty space. OrbitControls keeps pan and zoom; its own
// rotation, always about its target, is off. Camera and target turn together about the pivot, so the target stays
// in front of the camera and the view does not jump.
controls.enableRotate = false;
const pivotMark = new THREE.Mesh(new THREE.SphereGeometry(1, 16, 12),
  new THREE.MeshBasicMaterial({ color: 0xffc685, depthTest: false, transparent: true, opacity: 0.85 }));
pivotMark.renderOrder = 999;
pivotMark.visible = false;
scene.add(pivotMark);
const UP = new THREE.Vector3(0, 0, 1);
let orbit = null;
function pickPoint(e) {
  const r = renderer.domElement.getBoundingClientRect();
  ptr.set(((e.clientX - r.left) / r.width) * 2 - 1, -((e.clientY - r.top) / r.height) * 2 + 1);
  ray.setFromCamera(ptr, camera);
  const hits = ray.intersectObject(root, true).filter((h) => h.object.isMesh);
  return (hits.find((h) => !h.object.material.transparent) ?? hits[0])?.point;
}
renderer.domElement.addEventListener('pointerdown', (e) => {
  if (e.button !== 0 || e.ctrlKey || e.metaKey || e.shiftKey) return;
  const pivot = pickPoint(e) ?? controls.target.clone();
  orbit = { x: e.clientX, y: e.clientY, pivot };
  pivotMark.position.copy(pivot);
  pivotMark.scale.setScalar(camera.position.distanceTo(pivot) * 0.006);
  renderer.domElement.setPointerCapture(e.pointerId);
});
renderer.domElement.addEventListener('pointermove', (e) => {
  if (!orbit) return;
  const h = renderer.domElement.clientHeight || 1;
  const yaw = -2 * Math.PI * (e.clientX - orbit.x) / h, pitch = -2 * Math.PI * (e.clientY - orbit.y) / h;
  orbit.x = e.clientX; orbit.y = e.clientY;
  if (Math.abs(e.clientX - down[0]) + Math.abs(e.clientY - down[1]) > 4) pivotMark.visible = true;
  const right = new THREE.Vector3().setFromMatrixColumn(camera.matrixWorld, 0);
  const q = new THREE.Quaternion().setFromAxisAngle(UP, yaw);
  // no pitch past straight up or down: lookAt would flip the view there
  const pitched = new THREE.Quaternion().setFromAxisAngle(right, pitch);
  const fwd = controls.target.clone().sub(camera.position).applyQuaternion(pitched).normalize();
  if (Math.abs(fwd.dot(UP)) < 0.995) q.multiply(pitched);
  for (const p of [camera.position, controls.target]) p.sub(orbit.pivot).applyQuaternion(q).add(orbit.pivot);
  camera.lookAt(controls.target);
});
// Zoom about the point of the part under the cursor (over empty space, the point the cursor is on in the target's
// distance): camera and target move toward it together, a wheel notch to half their distance (what is there looks
// twice as big) or back out to twice it, so the point stays under the cursor. OrbitControls' own zoom, about its
// target, is off. It never goes through a body: in, it stops ZOOM_CLOSEST x the part's size short of the point, the
// near plane drawn in with it (ZOOM_NEAR of the distance) so the surface is not cut open; out, it backs off no
// further than the first body behind the camera.
controls.enableZoom = false;
const ZOOM_NOTCH = 100, ZOOM_CLOSEST = 1e-6, ZOOM_NEAR = 0.05;
const behind = new THREE.Raycaster();
renderer.domElement.addEventListener('wheel', (e) => {
  e.preventDefault();
  // a notch: 100 pixels, or 3 lines; a trackpad's smaller steps zoom as much less
  const delta = e.deltaY * (e.deltaMode === 1 ? ZOOM_NOTCH / 3 : e.deltaMode === 2 ? ZOOM_NOTCH * 10 : 1);
  if (!delta) return;
  const f = Math.min(2, Math.max(0.5, Math.pow(2, delta / ZOOM_NOTCH)));
  let at = pickPoint(e);
  if (!at) {
    const d = camera.position.distanceTo(controls.target);
    at = ray.ray.origin.clone().addScaledVector(ray.ray.direction, d);
  }
  const dist = camera.position.distanceTo(at);
  let to = dist * f;
  if (f < 1) to = Math.max(to, size * ZOOM_CLOSEST);
  else {
    // the first body behind the camera, on the line from the point through it
    behind.set(camera.position, camera.position.clone().sub(at).normalize());
    behind.near = 0; behind.far = to - dist;
    const hit = behind.intersectObject(root, true).find((h) => h.object.isMesh && !h.object.material.transparent);
    if (hit) to = dist + hit.distance * 0.9;
  }
  if (!(dist > 0) || Math.abs(to - dist) <= 1e-12 * size) return;
  const g = to / dist;
  for (const p of [camera.position, controls.target]) p.sub(at).multiplyScalar(g).add(at);
  camera.near = Math.min(size / 1000, Math.max(size * 1e-8, to * ZOOM_NEAR));
  camera.updateProjectionMatrix();
  camera.lookAt(controls.target);
  controls.update();
}, { passive: false });
const endOrbit = () => { orbit = null; pivotMark.visible = false; };
renderer.domElement.addEventListener('pointerup', endOrbit);
renderer.domElement.addEventListener('pointercancel', endOrbit);
renderer.domElement.addEventListener('pointerup', (e) => {
  if (!down || Math.hypot(e.clientX - down[0], e.clientY - down[1]) > 4) return;
  const r = renderer.domElement.getBoundingClientRect();
  ptr.set(((e.clientX - r.left) / r.width) * 2 - 1, -((e.clientY - r.top) / r.height) * 2 + 1);
  ray.setFromCamera(ptr, camera);
  const hit = ray.intersectObject(root, true).find((h) => h.object.isMesh);
  const id = hit?.object.userData.group;
  if (colorBy === 'similar') { if (e.button === 0) simClick(hit); return; }
  if (colorBy === 'original') {
    const sh = ray.intersectObject(stepRoot, true).find((h) => h.object.isMesh);
    const f = sh?.object.userData.faces.find((x) => sh.faceIndex >= x.first && sh.faceIndex <= x.last);
    if (step) stepPick(!f || f.index === stepHi ? null : f.index, false);
    return;
  }
  select(id === undefined || id === null || id === selected ? null : id);
});
function resize() {
  const w = view.clientWidth, h = view.clientHeight;
  renderer.setSize(w, h, false);
  camera.aspect = w / Math.max(1, h);
  camera.updateProjectionMatrix();
}
// The Similar view, a game on the mesh's facets. A click on a facet starts a fill there: a facet beside the filled ones
// is taken when it is like the facet it is reached from, in size and shape (its sides' lengths sorted, so a facet
// mirrored or turned over the shared edge, the other half of a quad, is alike), and only across an edge whose two
// facets bend apart by less than the wall angle (30 degrees); a facet less alike than the stop score is not taken, and
// the fill goes no further that way. The most alike facet on the border is taken first, one a step, with the pause
// set between steps. Each facet is painted by its score (how alike it is, 1 the same), each fill's outline drawn.
const sim = { built: false, running: false, token: 0, fills: [], owner: null, score: null, panel: null };
const SIM_WALL = 30;
const simGroup = new THREE.Group();
simGroup.visible = false;
scene.add(simGroup);
const simEdgeMat = new SimLineMaterial({ vertexColors: true, linewidth: 3, depthTest: true });
simEdgeMat.polygonOffset = true; simEdgeMat.polygonOffsetFactor = -4; simEdgeMat.polygonOffsetUnits = -4;
const simEdges = new SimLineSegments2(new SimLineSegmentsGeometry(), simEdgeMat);
simEdges.renderOrder = 3;
function simRes() { for (const m of [simEdgeMat]) m.resolution.set(view.clientWidth, view.clientHeight); }
new ResizeObserver(simRes).observe(view);
simRes();
for (const b of document.querySelectorAll('.seg button')) b.addEventListener('click', () => {
  simGroup.visible = b.dataset.by === 'similar';
  if (b.dataset.by !== 'similar') { sim.token++; sim.running = false; }
});

// the mesh, welded: its facets (world positions), each facet's neighbour across each side, its sides sorted by length,
// its normal; and a mesh of its own, every facet three corners of its own, coloured by its score
function simBuild() {
  if (sim.built) return;
  root.updateMatrixWorld(true);
  const ids = new Map(), P = [], T = [], v = new THREE.Vector3();
  root.traverse((o) => {
    if (!o.isMesh) return;
    const g = o.userData.baseGeom ?? o.geometry, pos = g.getAttribute('position'), idx = g.index;
    const map = new Int32Array(pos.count);
    for (let i = 0; i < pos.count; i++) {
      v.fromBufferAttribute(pos, i).applyMatrix4(o.matrixWorld);
      const k = `${v.x},${v.y},${v.z}`;
      let id = ids.get(k);
      if (id === undefined) { id = P.length / 3; ids.set(k, id); P.push(v.x, v.y, v.z); }
      map[i] = id;
    }
    const n = idx ? idx.count : pos.count, at = (i) => map[idx ? idx.getX(i) : i];
    for (let i = 0; i + 2 < n; i += 3) {
      const a = at(i), b = at(i + 1), c = at(i + 2);
      if (a !== b && b !== c && c !== a) T.push(a, b, c);
    }
  });
  const nv = P.length / 3, nf = T.length / 3;
  const N = new Float64Array(3 * nf), L = new Float64Array(3 * nf), area = new Float64Array(nf);
  const nbr = new Int32Array(3 * nf).fill(-1), sideOf = new Map();
  const len = (a, b) => Math.hypot(P[3 * a] - P[3 * b], P[3 * a + 1] - P[3 * b + 1], P[3 * a + 2] - P[3 * b + 2]);
  for (let f = 0; f < nf; f++) {
    const a = T[3 * f], b = T[3 * f + 1], c = T[3 * f + 2];
    const u = [0, 1, 2].map((k) => P[3 * b + k] - P[3 * a + k]), w = [0, 1, 2].map((k) => P[3 * c + k] - P[3 * a + k]);
    const n = [u[1] * w[2] - u[2] * w[1], u[2] * w[0] - u[0] * w[2], u[0] * w[1] - u[1] * w[0]];
    const l = Math.hypot(...n);
    area[f] = l / 2;
    for (let k = 0; k < 3; k++) N[3 * f + k] = n[k] / (l || 1);
    const s = [len(a, b), len(b, c), len(c, a)].sort((x, y) => x - y);
    L.set(s, 3 * f);
    [[a, b], [b, c], [c, a]].forEach(([x, y], k) => {
      const key = Math.min(x, y) * nv + Math.max(x, y);
      const o = sideOf.get(key);
      if (o === undefined) sideOf.set(key, 3 * f + k);
      else if (o >= 0) { nbr[3 * f + k] = Math.floor(o / 3); nbr[o] = f; sideOf.set(key, -1); }
    });
  }
  // the facets' own mesh, a little off the surface towards the eye, painted by score
  const pos = new Float32Array(9 * nf), col = new Float32Array(9 * nf);
  for (let f = 0; f < nf; f++) for (let k = 0; k < 3; k++) for (let d = 0; d < 3; d++) pos[9 * f + 3 * k + d] = P[3 * T[3 * f + k] + d];
  const geo = new THREE.BufferGeometry();
  geo.setAttribute('position', new THREE.BufferAttribute(pos, 3));
  geo.setAttribute('color', new THREE.BufferAttribute(col, 3));
  geo.computeVertexNormals();
  const mat = new THREE.MeshStandardMaterial({ vertexColors: true, side: THREE.DoubleSide, polygonOffset: true, polygonOffsetFactor: 1, polygonOffsetUnits: 1, roughness: 0.8 });
  const mesh = new THREE.Mesh(geo, mat);
  mesh.renderOrder = 2;
  // the mesh's edges ("Show mesh"), the view's own: each facet's sides where they are (the facets drawn a little
  // behind them by their depth offset, the part's own hidden in this view)
  const wire = new Float32Array(18 * nf);
  for (let f = 0; f < nf; f++) for (let k = 0; k < 3; k++) for (const [j, c] of [[0, k], [1, (k + 1) % 3]]) {
    for (let d = 0; d < 3; d++) wire[18 * f + 6 * k + 3 * j + d] = P[3 * T[3 * f + c] + d];
  }
  const wireGeo = new THREE.BufferGeometry();
  wireGeo.setAttribute('position', new THREE.BufferAttribute(wire, 3));
  const simWire = new THREE.LineSegments(wireGeo, new THREE.LineBasicMaterial({ color: 0x000000, transparent: true, opacity: 0.45 }));
  simWire.raycast = () => {};
  simWire.renderOrder = 3;
  const show = document.getElementById('showMesh');
  simWire.visible = show.checked;
  show.addEventListener('change', () => { simWire.visible = show.checked; });
  simGroup.add(mesh, simEdges, simWire);
  Object.assign(sim, { built: true, P, T, N, L, area, nbr, nf, mesh, col, owner: new Int32Array(nf).fill(-1), proxy: new Int32Array(nf).fill(-1), score: new Float32Array(nf), mark: new Int8Array(nf).fill(-1), marked: [], markKind: 0, share: false });
  simClear();
}

// how alike facets f and g are, 0 to 1: their sides sorted, the worst difference of a side, and of their areas, against
// the "unlike" difference (a quarter: a facet whose sides differ by a quarter scores 0); each measured against the
// facets' size (a side's against the longest side of the two, the area's against the equilateral triangle on it), so
// long thin facets compare by their length, near equilateral ones as by their own sides and areas. Two facets side by
// side with a pair of parallel sides (besides the one they share, within SIM_PARALLEL) are one band of a strip (a
// quad's halves, a row along a curve, a trapezoid's): their sizes count SIM_PARALLEL_EASE times less.
const SIM_PARALLEL = 4;
const SIM_PARALLEL_EASE = 4;
function simAlike(f, g) {
  const { L, area } = sim;
  const longest = Math.max(L[3 * f + 2], L[3 * g + 2]), full = (Math.sqrt(3) / 4) * longest * longest;
  if (!(longest > 0) || !(full > 0)) return 0;
  let worst = Math.abs(area[f] - area[g]) / full;
  for (let k = 0; k < 3; k++) worst = Math.max(worst, Math.abs(L[3 * f + k] - L[3 * g + k]) / longest);
  if (simParallel(f, g) <= SIM_PARALLEL) worst /= SIM_PARALLEL_EASE;
  return Math.max(0, 1 - worst / 0.25);
}
// the least angle (degrees) between a side of facet f and a side of facet g, as lines (either way along), the side they
// share left out; 90 for facets not side by side
function simParallel(f, g) {
  const { P, T, nbr } = sim;
  const shared = (a, b) => [0, 1, 2].find((k) => nbr[3 * a + k] === b);
  const kf = shared(f, g), kg = shared(g, f);
  if (kf === undefined || kg === undefined) return 90;
  const dir = (t, k) => {
    const a = T[3 * t + k], b = T[3 * t + (k + 1) % 3];
    const d = [P[3 * b] - P[3 * a], P[3 * b + 1] - P[3 * a + 1], P[3 * b + 2] - P[3 * a + 2]];
    const l = Math.hypot(...d) || 1;
    return d.map((x) => x / l);
  };
  let best = 0;
  for (const i of [1, 2]) for (const j of [1, 2]) {
    const u = dir(f, (kf + i) % 3), w = dir(g, (kg + j) % 3);
    best = Math.max(best, Math.abs(u[0] * w[0] + u[1] * w[1] + u[2] * w[2]));
  }
  return Math.acos(Math.min(1, best)) / WALK_DEG_SIM;
}
// the bend between facets f and g, degrees
function simBend(f, g) {
  const { N } = sim;
  const c = N[3 * f] * N[3 * g] + N[3 * f + 1] * N[3 * g + 1] + N[3 * f + 2] * N[3 * g + 2];
  return Math.acos(Math.max(-1, Math.min(1, c))) / WALK_DEG_SIM;
}
const WALK_DEG_SIM = Math.PI / 180;
// a score's colour: red (unlike) through amber to green (the same)
const simColor = (s) => new THREE.Color().setHSL(0.33 * Math.max(0, Math.min(1, s)) ** 2, 0.75, 0.5);
const SIM_BASE = new THREE.Color(0xc9c3d1);
// SHARE MODE: facets marked by hand, each in one of the kinds below, painted in its colour over the game's, and
// written out (their corners, sides, neighbours and the game's numbers on them) to copy into a conversation or a test
const SIM_MARKS = [['valid', 'Valid', 0x2fa84f], ['invalid', 'Invalid', 0xe0453a], ['processing', 'Processing', 0x2f6fe0], ['context', 'Context', 0x8b5a2b]];
function simPaint(f) {
  const m = sim.mark?.[f] ?? -1, own = sim.owner[f];
  const prim = own >= 0 && m < 0 ? sim.fills[own]?.prim : null;
  if (prim) {
    const reach = simReach();
    for (let k = 0; k < 3; k++) simDevColor(Math.abs(simPrimDist(prim, sim.T[3 * f + k])) / reach).toArray(sim.col, 9 * f + 3 * k);
    return;
  }
  const c = m >= 0 ? new THREE.Color(SIM_MARKS[m][2]) : sim.owner[f] < 0 ? SIM_BASE : simColor(sim.score[f]);
  for (let k = 0; k < 3; k++) c.toArray(sim.col, 9 * f + 3 * k);
}
function simClear() {
  sim.halted = true; sim.token++; sim.running = false; sim.fills = [];
  sim.owner.fill(-1); sim.proxy.fill(-1); sim.score.fill(0);
  for (let f = 0; f < sim.nf; f++) simPaint(f);
  sim.mesh.geometry.attributes.color.needsUpdate = true;
  simOutline();
  simStatus();
}
// every fill's outline: each side of its facets whose neighbour is in no fill or another, in the fill's colour
const SIM_FILL_COLORS = [0x1f6fe0, 0xd62bd6, 0x111111, 0x0fa3a3, 0xff7a00, 0x6a3fd9];
function simOutline() {
  const { owner, nbr, T, P, fills } = sim, seg = [], col = [];
  fills.forEach((fl, i) => {
    if (fl.deleted) return;
    const c = new THREE.Color(SIM_FILL_COLORS[i % SIM_FILL_COLORS.length]);
    for (const f of fl.facets) for (let k = 0; k < 3; k++) {
      const g = nbr[3 * f + k];
      if (g >= 0 && owner[g] === i) continue;
      const a = T[3 * f + k], b = T[3 * f + (k + 1) % 3];
      seg.push(P[3 * a], P[3 * a + 1], P[3 * a + 2], P[3 * b], P[3 * b + 1], P[3 * b + 2]);
      col.push(c.r, c.g, c.b, c.r, c.g, c.b);
    }
  });
  const g = new SimLineSegmentsGeometry();
  if (seg.length) { g.setPositions(seg); g.setColors(col); }
  simEdges.geometry.dispose();
  simEdges.geometry = g;
  simEdges.visible = seg.length > 0;
}
function simStatus(now) {
  if (!sim.panel) return;
  const painted = sim.fills.reduce((s, f) => s + f.facets.length, 0);
  const live = sim.fills.filter((f) => !f.deleted).length;
  const shown = sim.fills.filter((f) => f.fromPlanes && !f.deleted);
  const planes = shown.length ? ` · ${shown.length} from planes, ${shown.reduce((s, p) => s + p.facets.length, 0)} facets` : '';
  sim.panel.querySelector('#simStat').textContent = `${live} fills, ${painted} of ${sim.nf} facets${planes}` + (now ? ` · ${now}` : '');
}
// THE PLANES, found by the facets alone (no likeness), on the facets in no fill (the planes found before freed first):
// from each facet no plane has, the largest first, a plane grown
// over every facet beside it that lies on it, its normal within SIM_PLANE_ANGLE of the plane's and each corner within
// the reach (the painting's tolerance x SHORT_REACH, 2.5) of it; the plane each facet's area-weighted mean of its
// facets' normals and centroids, so a plane follows its facets, never bends. A plane of fewer facets than the
// slider sets (sim.planeMin, 10 at first) is none (a flat band of a curve's facets, or the two halves of a quad),
// unless it stands apart (simApart): walled all round by bends of SIM_WALL or more, or no facet beside it alike. Each
// plane becomes a fill like any other, on a plane primitive fitted to it, that the game goes on with: grown, claiming
// or claimed from, refitted or deleted.
const SIM_PLANE_ANGLE = 1;
// the most of a plane's outline (its sides) that may bend into its neighbours gently
const SIM_GENTLE_MOST = 0.4;
// a sliver: a facet narrower than the reach (twice its area over its longest side), a seam of no width where a quad
// was split unevenly; fills step over it
const simSliver = (f, reach) => sim.L[3 * f + 2] > reach && (2 * sim.area[f]) / sim.L[3 * f + 2] < reach;
// how far a corner may lie off a plane: the painting's tolerance x SHORT_REACH (2.5), by the mesh's diagonal
function simReach() {
  if (sim.reach) return sim.reach;
  sim.reach = simBaseReach() * 10 ** (sim.reachExp ?? 0);
  return sim.reach;
}
// the painting's reach, before the Tolerance slider scales it
function simBaseReach() {
  if (sim.baseReach) return sim.baseReach;
  const { P } = sim;
  let lo = [Infinity, Infinity, Infinity], hi = [-Infinity, -Infinity, -Infinity];
  for (let i = 0; i < P.length; i += 3) for (let k = 0; k < 3; k++) { lo[k] = Math.min(lo[k], P[i + k]); hi[k] = Math.max(hi[k], P[i + k]); }
  sim.baseReach = 2.5 * (report.deviation?.onBar ?? 1e-5) * Math.hypot(hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]);
  return sim.baseReach;
}
function simPlanes() {
  const { P, T, N, area, nbr, nf } = sim;
  const reach = simReach();
  const cosMax = Math.cos(SIM_PLANE_ANGLE * WALK_DEG_SIM);
  // the planes detected before (as they are now) go: their facets free again
  if (sim.running) { sim.token++; sim.running = false; }
  sim.fills.forEach((fl, i) => { if (fl.fromPlanes && !fl.deleted) simDropFill(i); });
  // a facet in a fill is on no plane: -2, as one on a plane rejected
  const plane = new Int32Array(nf).fill(-1);
  for (let f = 0; f < nf; f++) if (sim.owner[f] >= 0) plane[f] = -2;
  const order = Array.from({ length: nf }, (_, i) => i).sort((a, b) => area[b] - area[a]);
  const cen = (f, k) => (P[3 * T[3 * f] + k] + P[3 * T[3 * f + 1] + k] + P[3 * T[3 * f + 2] + k]) / 3;
  const planes = [];
  // each facet in one growth at most: one on a plane, or on one rejected (-2), seeds none and joins no other (so the
  // detection is linear in the facets, after their sort)
  for (const seed of order) {
    if (plane[seed] !== -1 || !(area[seed] > 0)) continue;
    const id = planes.length, facets = [seed];
    plane[seed] = id;
    // the plane: area-weighted sums of its facets' normals and centroids
    const sn = [0, 1, 2].map((k) => N[3 * seed + k] * area[seed]), sc = [0, 1, 2].map((k) => cen(seed, k) * area[seed]);
    let sa = area[seed];
    for (let i = 0; i < facets.length; i++) {
      const f = facets[i];
      for (let e = 0; e < 3; e++) {
        const g = nbr[3 * f + e];
        if (g < 0 || plane[g] !== -1 || !(area[g] > 0)) continue;
        const nl = Math.hypot(...sn) || 1, n = sn.map((x) => x / nl), c = sc.map((x) => x / sa);
        if (n[0] * N[3 * g] + n[1] * N[3 * g + 1] + n[2] * N[3 * g + 2] < cosMax) continue;
        let on = true;
        for (let k = 0; k < 3 && on; k++) {
          const v = T[3 * g + k];
          on = Math.abs((P[3 * v] - c[0]) * n[0] + (P[3 * v + 1] - c[1]) * n[1] + (P[3 * v + 2] - c[2]) * n[2]) <= reach;
        }
        if (!on) continue;
        plane[g] = id; facets.push(g);
        for (let k = 0; k < 3; k++) { sn[k] += N[3 * g + k] * area[g]; sc[k] += cen(g, k) * area[g]; }
        sa += area[g];
      }
    }
    // a small plane (a strip, a quad) is one only when it stands apart (simApart) and is a whole polygon (simPolygon);
    // a single facet is none
    const small = facets.length < sim.planeMin;
    // nor a small one with a facet beside it (across a side that is no wall) alike the facet it borders (a band of a
    // faceted curve has: its next band); a larger one may (an evenly meshed face meets a gentle curve's facets of its
    // own shape here and there)
    const alikeBeside = facets.some((f) => [0, 1, 2].some((k) => {
      const g = nbr[3 * f + k];
      return g >= 0 && plane[g] !== id && simBend(f, g) < SIM_WALL && simAlike(f, g) >= sim.stop;
    }));
    // nor is it an open strip: each facet on its outline, beside a facet across no wall (a row of a faceted curve,
    // whatever walls end it; a flat face holds facets away from its outline, a narrow one, a chamfer, meets its
    // neighbours at creases)
    const openStrip = facets.every((f) => [0, 1, 2].some((k) => {
      const g = nbr[3 * f + k];
      return g >= 0 && plane[g] !== id && simBend(f, g) < SIM_WALL;
    }));
    // nor does it meet its neighbours gently over SIM_GENTLE_MOST of its outline or more (sides across no wall; a side
    // with no neighbour is a wall): a flat panel of a faceted curve, the next panels a chord's angle round
    let outline = 0, gentle = 0;
    for (const f of facets) for (let k = 0; k < 3; k++) {
      const g = nbr[3 * f + k];
      if (g >= 0 && plane[g] === id) continue;
      outline++;
      if (g >= 0 && simBend(f, g) < SIM_WALL) gentle++;
    }
    const gentleOutline = outline > 0 && gentle >= SIM_GENTLE_MOST * outline;
    if (openStrip || gentleOutline || (small && (facets.length < 2 || alikeBeside || !simApart(facets, plane, id) || !simPolygon(facets)))) { for (const f of facets) plane[f] = -2; continue; }
    planes.push(facets);
  }
  // each plane a fill like any other, on a plane primitive fitted to it: grown, claimed from or deleted as any
  let made = 0;
  for (const facets of planes) {
    const id = sim.fills.length, fill = { facets: facets.slice(), stopped: 0, walls: 0, fromPlanes: true };
    sim.fills.push(fill);
    for (const f of facets) { sim.owner[f] = id; sim.proxy[f] = f; sim.score[f] = 1; }
    const fit = primFitKind('plane', primData(facets));
    if (fit) fill.prim = { ...fit, choice: 'plane' };
    for (const f of facets) simPaint(f);
    made++;
  }
  sim.mesh.geometry.attributes.color.needsUpdate = true;
  simOutline();
  simStatus(`${made} planes found within ${reach.toPrecision(2)} mm and ${SIM_PLANE_ANGLE}°, each a fill on a plane`);
}
// whether `facets` (a few, of one plane) make a whole polygon: their outline one loop of as many corners as facets and
// two (no corner inside), each corner's angle within SIM_POLYGON degrees of 180 x k / (k + 2) for k facets (two: a
// rectangle, 90; three: a pentagon, 108; four: a hexagon, 120)
const SIM_POLYGON = 5, SIM_POLYGON_MOST = 30;
function simPolygon(facets) {
  const { P, T } = sim;
  if (facets.length > SIM_POLYGON_MOST) return false;
  const own = new Set();
  for (const f of facets) for (let k = 0; k < 3; k++) own.add(`${T[3 * f + k]},${T[3 * f + (k + 1) % 3]}`);
  const next = new Map();
  for (const f of facets) for (let k = 0; k < 3; k++) {
    const a = T[3 * f + k], b = T[3 * f + (k + 1) % 3];
    if (!own.has(`${b},${a}`)) next.set(a, b);
  }
  const n = facets.length + 2;
  if (next.size !== n) return false;
  const want = (180 * facets.length) / n;
  const [start] = next.keys();
  let prev = null, at = start;
  for (let i = 0; i <= n; i++) {
    const to = next.get(at);
    if (to === undefined) return false;
    if (prev !== null) {
      const u = [0, 1, 2].map((d) => P[3 * prev + d] - P[3 * at + d]), w = [0, 1, 2].map((d) => P[3 * to + d] - P[3 * at + d]);
      const c = (u[0] * w[0] + u[1] * w[1] + u[2] * w[2]) / (Math.hypot(...u) * Math.hypot(...w) || 1);
      if (Math.abs(Math.acos(Math.max(-1, Math.min(1, c))) * 180 / Math.PI - want) > SIM_POLYGON) return false;
    }
    if (i > 0 && at === start) return i === n;
    prev = at; at = to;
  }
  return false;
}
// whether plane `id` (its `facets`, `plane` each facet's) stands apart: every side of its outline a wall (a bend of
// SIM_WALL or more, or no neighbour), or no facet beside it alike (its likeness to the facet it borders below
// sim.apart, the "Small plane if alike below" slider)
function simApart(facets, plane, id) {
  const { nbr } = sim;
  let walled = true, unlike = true;
  for (const f of facets) for (let k = 0; k < 3; k++) {
    const g = nbr[3 * f + k];
    if (g < 0 || plane[g] === id) continue;
    if (simBend(f, g) < SIM_WALL) walled = false;
    if (simAlike(f, g) >= sim.apart) unlike = false;
    if (!walled && !unlike) return false;
  }
  return true;
}
const simSleep = (ms) => new Promise((r) => setTimeout(r, ms));
// Paint all: round after round, a fill from the largest facet left (in no fill), until none is left (or
// Stop). Each fill, once grown, gets the auto primitive when it fits (every corner within the reach: all green), and
// grows on with it (Stop below on primitive); then is fitted again and grows on, until it takes no more facet or the
// refit no longer fits (the last that did kept). A fill no primitive fits keeps none. Last, the claim pass
// (simClaim): each fill with a primitive, the largest by facets first, takes from the fills beside it the facets on it.
async function simPaintAll() {
  sim.halted = false;
  const left = (f) => sim.owner[f] < 0 && sim.area[f] > 0;
  const order = Array.from({ length: sim.nf }, (_, f) => f).filter(left).sort((a, b) => sim.area[b] - sim.area[a]);
  let rounds = 0, fitted = 0;
  const kinds = {};
  for (const seed of order) {
    if (sim.halted) return;
    if (!left(seed)) continue;
    await simFill(seed);
    rounds++;
    const id = sim.owner[seed], fill = sim.fills[id];
    if (!fill || sim.halted) continue;
    for (let round = 0; round < SIM_REFITS && !sim.halted; round++) {
      const fit = primAuto(primData(fill.facets), simReach());
      if (!fit || fit.worst > simReach()) break;
      fill.prim = { ...fit, choice: 'auto' };
      for (const f of fill.facets) simPaint(f);
      const before = fill.facets.length;
      await simGrow(id);
      if (fill.facets.length === before) break;
    }
    if (fill.prim) { fitted++; kinds[fill.prim.kind] = (kinds[fill.prim.kind] ?? 0) + 1; }
  }
  if (sim.halted) return;
  // the claim pass, last: each fill with a primitive, the largest by facets first (as they are when it starts), claims
  // from the fills beside it
  let claimed = 0, gained = 0, straightened = 0, swallowed = 0;
  const big = sim.fills.map((fl, i) => [fl.facets.length, i]).filter(([, i]) => !sim.fills[i].deleted && sim.fills[i].prim).sort((a, b) => b[0] - a[0] || a[1] - b[1]);
  for (const [, i] of big) {
    if (sim.halted) return;
    const c = simClaim(i);
    claimed += c.taken; gained += c.gain; straightened += c.straighter; swallowed += c.merged;
  }
  fitted = sim.fills.filter((fl) => !fl.deleted && fl.prim).length;
  for (const k of Object.keys(kinds)) delete kinds[k];
  for (const fl of sim.fills) if (!fl.deleted && fl.prim) kinds[fl.prim.kind] = (kinds[fl.prim.kind] ?? 0) + 1;
  sim.mesh.geometry.attributes.color.needsUpdate = true;
  const still = order.filter(left).length, by = Object.entries(kinds).map(([k, n]) => `${n} ${k}`).join(', ');
  simStatus(`painted: ${rounds} rounds, ${sim.fills.filter((f) => !f.deleted).length} fills (${fitted} on a primitive${by ? `: ${by}` : ''}), ${still} facets left, ${swallowed} fills swallowed whole, ${claimed} facets claimed (deviation ${+gained.toPrecision(4)} lower, bending Σκ² ${+straightened.toPrecision(4)} lower)`);
}
// a fill from facet `seed`; a facet in a fill already goes on with that fill
async function simFill(seed) {
  const own = sim.owner[seed];
  // a fill with a primitive first swallows the fills beside it that lie on it whole (simMerge)
  const swallowed = own >= 0 && sim.fills[own]?.prim ? simMerge(own) : null;
  if (swallowed?.fills) simStatus(`fill ${own + 1} swallowed ${swallowed.fills} fills whole (${swallowed.facets} facets)`);
  // then, once every facet is painted, claims from its neighbours instead of growing
  if (own >= 0 && sim.fills[own]?.prim && simAllPainted()) {
    const { taken, gain, straighter, merged } = simClaim(own), fill = sim.fills[own];
    simStatus(`fill ${own + 1} swallowed ${merged + (swallowed?.fills ?? 0)} fills whole, claimed ${taken} facets on its ${fill.prim.kind} from the fills beside it (deviation ${+gain.toPrecision(4)} lower, bending Σκ² ${+straighter.toPrecision(4)} lower): ${fill.facets.length} facets`);
    return;
  }
  if (own >= 0) return simGrow(own);
  const id = sim.fills.length;
  sim.fills.push({ facets: [seed], stopped: 0, walls: 0 });
  sim.owner[seed] = id; sim.score[seed] = 1; simPaint(seed);
  return simGrow(id);
}
// fill `id` grown on from all its facets (at the stop score set now): the border kept as a heap by score, the most
// alike first
async function simGrow(id) {
  const token = ++sim.token, fill = sim.fills[id];
  if (!fill || fill.deleted) return;
  fill.stopped = 0; fill.walls = 0; fill.off = 0;
  const heap = [];
  const pushH = (s, f, from) => { heap.push([s, f, from]); let i = heap.length - 1; while (i > 0) { const p = (i - 1) >> 1; if (heap[p][0] >= heap[i][0]) break; [heap[p], heap[i]] = [heap[i], heap[p]]; i = p; } };
  const popH = () => { const top = heap[0], last = heap.pop(); if (heap.length) { heap[0] = last; let i = 0; for (;;) { const l = 2 * i + 1, r = l + 1; let m = i; if (l < heap.length && heap[l][0] > heap[m][0]) m = l; if (r < heap.length && heap[r][0] > heap[m][0]) m = r; if (m === i) break; [heap[m], heap[i]] = [heap[i], heap[m]]; i = m; } } return top; };
  // a facet taken stands for itself, a sliver for the facet the fill reached it from (as that one stands): a sliver
  // is scored by how alike the best facet beyond it is to that facet, and the facets beyond against that facet
  // the slivers by the painting's own reach, not the Tolerance slider's: the likeness walk is the same at any tolerance
  // (the slider moves only what lies on a primitive)
  const reach = simBaseReach(), stands = (f) => (sim.proxy[f] >= 0 ? sim.proxy[f] : f);
  const offer = (f) => {
    const p = stands(f);
    for (let k = 0; k < 3; k++) {
      const g = sim.nbr[3 * f + k];
      // each facet offered from every facet of the fill beside it: its best offer is taken first
      if (g < 0 || sim.owner[g] >= 0) continue;
      if (simBend(f, g) >= SIM_WALL) { fill.walls++; continue; }
      let s = 0;
      if (simSliver(g, reach)) {
        for (let j = 0; j < 3; j++) {
          const v = sim.nbr[3 * g + j];
          if (v < 0 || v === f || sim.owner[v] >= 0 || simSliver(v, reach) || simBend(g, v) >= SIM_WALL) continue;
          s = Math.max(s, simAlike(p, v));
        }
      } else s = simAlike(p, g);
      pushH(s, g, p);
    }
  };
  for (const f of fill.facets) offer(f);
  sim.running = true;
  // a pause of 0: the whole fill at once, shown when done (no sleep, no drawing between steps)
  const live = sim.pause > 0;
  let step = 0;
  while (heap.length && token === sim.token) {
    const [s, f, p] = popH();
    if (sim.owner[f] >= 0) continue;
    // a fill with a primitive: a facet with a corner off it (beyond the reach) is never taken, one on it down to its
    // own stop score
    if (!simOnPrim(fill.prim, f)) { fill.off = (fill.off ?? 0) + 1; continue; }
    if (s < (fill.prim ? sim.stopPrim : sim.stop)) { fill.stopped++; continue; }
    sim.owner[f] = id; sim.score[f] = s; sim.proxy[f] = simSliver(f, reach) ? p : f; fill.facets.push(f); simPaint(f);
    offer(f);
    if (!live) continue;
    sim.mesh.geometry.attributes.color.needsUpdate = true;
    if (++step % Math.max(1, Math.round(fill.facets.length / 50)) === 0) simOutline();
    simStatus(`fill ${id + 1}: ${fill.facets.length} facets, score ${s.toFixed(2)}`);
    await simSleep(sim.pause);
  }
  if (token !== sim.token) return;
  sim.running = false;
  sim.mesh.geometry.attributes.color.needsUpdate = true;
  simOutline();
  simStatus(`fill ${id + 1} done: ${fill.facets.length} facets, ${fill.stopped} unlike, ${fill.walls} walls${fill.prim ? `, ${fill.off} off its ${fill.prim.kind}` : ''}`);
}
// THE CLAIM: fill `id`, with a primitive, takes from the fills with a primitive beside it facets that lie on its
// primitive (every corner within the reach), across no wall, up to sim.claimAhead at once (a facet beside it and facets
// joined to it, simAhead: the look ahead a jagged outline needs, where one facet alone straightens nothing), outward from its
// border, in sweeps until one takes none. The outline's bending: at each corner of a fill's outline, its turn on the
// surface (geodesic curvature) κ = π less the fill's facets' angles there, so a straight run turns 0 on any surface;
// the cost Σ κ² over the corners a move touches, of the fills it moves facets between. Around a whole outline Σ κ is
// fixed (Gauss-Bonnet): no move takes away the corners a fill needs, only turns back and forth, which Σ κ² counts. The
// deviation: the sum over the facets moved of each one's farthest corner's distance from its fill's primitive. A move
// is scored w x its change of bending (rad²) + (1 - w) x its change of deviation (by the reach), w the slider's weight
// of the bending (sim.claimBend), and taken when that falls below -(w x SIM_CLAIM_BEND + (1 - w) x SIM_CLAIM_GAIN / the
// reach); of a facet's moves, the one scored lowest. A fill left with no facet is gone. Returns the facets
// taken, the deviation they lost and the bending lost.
const SIM_CLAIM_GAIN = 1e-5;
const SIM_CLAIM_BEND = 1e-3;
const SIM_CLAIM_SWEEPS = 5;
const simFacetDev = (prim, f) => Math.max(...[0, 1, 2].map((k) => Math.abs(simPrimDist(prim, sim.T[3 * f + k]))));
// each vertex's facets (vfStart/vf), each facet's corner angles (ang), each vertex on the mesh's edge (vEdge); once
function simCorners() {
  if (sim.vf) return;
  const { P, T, nbr, nf } = sim, nv = P.length / 3, count = new Int32Array(nv + 1);
  for (let i = 0; i < 3 * nf; i++) count[T[i] + 1]++;
  for (let v = 0; v < nv; v++) count[v + 1] += count[v];
  const vf = new Int32Array(3 * nf), at = count.slice(0, nv), ang = new Float64Array(3 * nf), vEdge = new Uint8Array(nv);
  for (let f = 0; f < nf; f++) for (let k = 0; k < 3; k++) {
    const v = T[3 * f + k], a = T[3 * f + (k + 1) % 3], b = T[3 * f + (k + 2) % 3];
    vf[at[v]++] = f;
    const u = [0, 1, 2].map((d) => P[3 * a + d] - P[3 * v + d]), w = [0, 1, 2].map((d) => P[3 * b + d] - P[3 * v + d]);
    const c = (u[0] * w[0] + u[1] * w[1] + u[2] * w[2]) / ((Math.hypot(...u) * Math.hypot(...w)) || 1);
    ang[3 * f + k] = Math.acos(Math.max(-1, Math.min(1, c)));
    if (nbr[3 * f + k] < 0) { vEdge[v] = 1; vEdge[a] = 1; }
  }
  Object.assign(sim, { vfStart: count, vf, ang, vEdge });
}
// fill r's bending at vertex v, κ², the owners given by own(facet): 0 where v is inside r (all its facets r's, off the
// mesh's edge) or not on r at all
function simBendAt(v, r, own) {
  const { vfStart, vf, ang, T } = sim;
  let alpha = 0, mine = 0, all = 0;
  for (let i = vfStart[v]; i < vfStart[v + 1]; i++) {
    const f = vf[i];
    all++;
    if (own(f) !== r) continue;
    mine++;
    alpha += ang[3 * f + (T[3 * f] === v ? 0 : T[3 * f + 1] === v ? 1 : 2)];
  }
  if (!mine || (mine === all && !sim.vEdge[v])) return 0;
  return (Math.PI - alpha) ** 2;
}
// moving facets `set` to fill `id`: how much the bending rises (Σ κ² over the corners of the facets moved, of `id`
// and the fills they leave, after less before) and the deviation
function simMoveCost(set, id) {
  const inSet = new Set(set), after = (x) => (inSet.has(x) ? id : sim.owner[x]), before = (x) => sim.owner[x];
  const fills = new Set([id, ...set.map((f) => sim.owner[f])]), verts = new Set();
  for (const f of set) for (let k = 0; k < 3; k++) verts.add(sim.T[3 * f + k]);
  let bend = 0, dev = 0;
  for (const v of verts) for (const r of fills) bend += simBendAt(v, r, after) - simBendAt(v, r, before);
  for (const f of set) dev += simFacetDev(sim.fills[id].prim, f) - simFacetDev(sim.fills[sim.owner[f]].prim, f);
  return { bend, dev };
}
// the sets of facets a claim tries at once from facet u: u, and each set of up to `most` facets joined to it across
// sides that are no wall, every one takable (each set once, whatever order it was reached in)
function simAhead(u, takable, most) {
  const sets = [[u]], seen = new Set([String(u)]);
  for (let i = 0; i < sets.length; i++) {
    const set = sets[i];
    if (set.length >= most) continue;
    for (const f of set) for (let j = 0; j < 3; j++) {
      const v = sim.nbr[3 * f + j];
      if (set.includes(v) || !takable(v) || simBend(f, v) >= SIM_WALL) continue;
      const next = [...set, v], key = next.slice().sort((a, b) => a - b).join(',');
      if (seen.has(key)) continue;
      seen.add(key); sets.push(next);
    }
  }
  return sets;
}
// THE MERGE, before the claim: fill `id` swallows each fill beside it (across a side that is no wall, a bend under
// SIM_WALL: the wall stops a merge as it stops the walk) whose every facet lies on its
// primitive (every corner within the reach), with or without a primitive of its own; then its primitive is fitted
// again, of its kind, on all it has, and kept when it still holds every corner within the reach (else the one it had);
// round after round, as a fill swallowed brings new ones beside it, until none is. Returns the fills swallowed and
// their facets.
function simMerge(id) {
  const fill = sim.fills[id];
  if (!fill || fill.deleted || !fill.prim) return { fills: 0, facets: 0 };
  const reach = simReach();
  let fills = 0, facets = 0;
  for (let grew = true; grew; ) {
    grew = false;
    const beside = new Set();
    for (const f of fill.facets) for (let k = 0; k < 3; k++) {
      const g = sim.nbr[3 * f + k], o = g >= 0 ? sim.owner[g] : -1;
      // beside it across a side that is no wall: never across a bend of SIM_WALL or more
      if (o >= 0 && o !== id && !sim.fills[o].deleted && simBend(f, g) < SIM_WALL) beside.add(o);
    }
    for (const j of beside) {
      const other = sim.fills[j];
      if (!other.facets.every((g) => simOnPrim(fill.prim, g))) continue;
      for (const g of other.facets) { sim.owner[g] = id; sim.proxy[g] = g; fill.facets.push(g); }
      fills++; facets += other.facets.length;
      other.facets = []; other.deleted = true;
      grew = true;
    }
    if (!grew) break;
    const fit = primFitKind(fill.prim.kind, primData(fill.facets));
    if (fit && fit.worst <= reach) fill.prim = { ...fit, choice: fill.prim.choice };
  }
  if (fills) {
    for (const f of fill.facets) simPaint(f);
    sim.mesh.geometry.attributes.color.needsUpdate = true;
    simOutline();
  }
  return { fills, facets };
}
function simClaim(id) {
  const fill = sim.fills[id];
  if (!fill || fill.deleted || !fill.prim) return { taken: 0, gain: 0, straighter: 0, merged: 0 };
  const merged = simMerge(id).fills;
  simCorners();
  const reach = simReach(), losers = new Set();
  // a facet `id` may take: in another fill with a primitive, on its own
  const takable = (u) => u >= 0 && sim.owner[u] >= 0 && sim.owner[u] !== id && sim.fills[sim.owner[u]].prim && simOnPrim(fill.prim, u);
  const w = sim.claimBend ?? 0.05, least = w * SIM_CLAIM_BEND + ((1 - w) * SIM_CLAIM_GAIN) / reach;
  const score = (c) => w * c.bend + ((1 - w) * c.dev) / reach;
  let taken = 0, gain = 0, straighter = 0;
  for (let sweep = 0, moved = 1; sweep < SIM_CLAIM_SWEEPS && moved; sweep++) {
    moved = 0;
    for (let i = 0; i < fill.facets.length; i++) {
      const f = fill.facets[i];
      for (let k = 0; k < 3; k++) {
        const u = sim.nbr[3 * f + k];
        if (!takable(u) || simBend(f, u) >= SIM_WALL) continue;
        const sets = simAhead(u, takable, sim.claimAhead ?? 5);
        let best = null;
        for (const set of sets) {
          const c = simMoveCost(set, id);
          c.score = score(c);
          if (!(c.score <= -least)) continue;
          if (!best || c.score < best.c.score) best = { set, c };
        }
        if (!best) continue;
        for (const g of best.set) {
          gain += simFacetDev(sim.fills[sim.owner[g]].prim, g) - simFacetDev(fill.prim, g);
          losers.add(sim.owner[g]);
          sim.owner[g] = id; sim.proxy[g] = g; fill.facets.push(g); taken++; moved++;
          simPaint(g);
        }
        straighter -= best.c.bend;
      }
    }
  }
  for (const j of losers) {
    const lost = sim.fills[j];
    lost.facets = lost.facets.filter((g) => sim.owner[g] === j);
    if (!lost.facets.length) lost.deleted = true;
  }
  sim.mesh.geometry.attributes.color.needsUpdate = true;
  simOutline();
  return { taken, gain, straighter, merged };
}
// every facet painted: each in a fill or on a plane (a facet of no area aside)
const simAllPainted = () => { for (let f = 0; f < sim.nf; f++) if (sim.owner[f] < 0 && sim.area[f] > 0) return false; return true; };
function simPanel() {
  if (sim.panel) return sim.panel;
  const p = document.createElement('div');
  p.innerHTML = `Click a facet: the fill takes the facets beside it that are alike in size and shape (the other half of a quad
    too), the most alike first, never across a bend of ${SIM_WALL}° or more; each facet coloured by how alike it is,
    each fill outlined; a sliver (narrower than the reach) is stepped over. Click a fill again to go on with it (at the stop score set now; once every facet is painted, a fill with a primitive
    first swallows each fill beside it whose every corner lies on it (a click on a fill with a primitive always does,
    before it grows on), then claims facets of the fills with a primitive beside it that lie on it, as many at once as Claim looks ahead sets, when that
    lowers their score: the outlines' bending (Σ κ², their turns on the surface) and the deviation, weighed as Claim
    sets); right-click a fill
    to delete it, or to fit a primitive to it (none, auto: the simplest kind that holds every corner within the reach, or
    a kind): every facet of the fill, and each it takes later, is painted at its corners by their distance from it,
    green on it to yellow at the reach, then to red at twice the reach; the fill then takes no facet with a corner
    off it (beyond the reach), and one on it down to the score Stop below on primitive sets. A plane Detect planes finds is a fill on a plane primitive, as any.
    <div style="display:grid;grid-template-columns:auto 1fr auto;gap:4px 8px;align-items:center;margin-top:6px">
      <span title="How far a corner may lie off a plane or a primitive (the reach): the painting's tolerance x 2.5, scaled from a tenth to a hundred times">Tolerance</span><input type="range" id="simReach" min="-1" max="2" step="0.05" value="0"><span class="num" id="simReachV"></span>
      <span>Pause</span><input type="range" id="simPause" min="0" max="50" value="0"><span class="num" id="simPauseV"></span>
      <span>Stop below</span><input type="range" id="simStop" min="0" max="0.99" step="0.01" value="0.7"><span class="num" id="simStopV"></span>
      <span title="For a fill with a primitive: a facet whose corners all lie on it (within the reach) is taken down to this score; one with a corner off it never">Stop below on primitive</span><input type="range" id="simStopPrim" min="0" max="0.99" step="0.01" value="0"><span class="num" id="simStopPrimV"></span>
      <span title="How a claim weighs a move: 0 by the deviation alone, 1 by the outline's bending (Σκ²) alone">Claim: fit &harr; straight</span><input type="range" id="simClaimBend" min="0" max="1" step="0.01" value="0.05"><span class="num" id="simClaimBendV"></span>
      <span title="The most facets a claim moves at once (a facet beside the fill and those joined to it): more straightens outlines one facet alone cannot, slower">Claim looks ahead</span><input type="range" id="simClaimAhead" min="1" max="5" step="1" value="5"><span class="num" id="simClaimAheadV"></span>
      <span>Planes from</span><input type="range" id="simPlaneMin" min="3" max="100" value="10"><span class="num" id="simPlaneMinV"></span>
      <span title="A plane of fewer facets is kept when walled all round, or when no facet beside it is this alike or more">Small plane if alike below</span><input type="range" id="simApart" min="0" max="1" step="0.01" value="0.05"><span class="num" id="simApartV"></span>
    </div>
    <div style="margin-top:6px;display:flex;gap:6px"><button id="simHalt">Stop</button><button id="simClear">Clear</button><button id="simPlanes" title="Every plane of as many facets as set below or more, by its facets alone, among the facets in no fill: each a fill on a plane primitive, altered by what follows as any fill">Detect planes</button><button id="simPaintAll" title="Fill after fill, each from the largest facet left, until every facet on no plane is in one; each fill given the auto primitive when it fits (all green), grown on with it and fitted again until it takes no more; last, each fill with a primitive, the largest first, claims from the fills beside it the facets on it">Paint all</button></div>
    <div style="margin-top:6px;display:flex;align-items:center;gap:6px"><span>unlike</span><span style="flex:1;height:10px;border-radius:3px;background:linear-gradient(90deg,${[0, 0.25, 0.5, 0.75, 1].map((s) => '#' + simColor(s).getHexString()).join(',')})"></span><span>the same</span></div>
    <div style="margin-top:4px;display:flex;align-items:center;gap:6px"><span>on the primitive</span><span style="flex:1;height:10px;border-radius:3px;background:linear-gradient(90deg,${[0, 0.5, 1, 1.5, 2].map((t) => '#' + simDevColor(t).getHexString()).join(',')})"></span><span>2&times; the reach</span></div>
    <div class="num" id="simStat" style="margin-top:6px"></div>
    <details id="simShare" style="margin-top:8px"><summary>Share mode</summary>
      <label style="display:block;margin:4px 0"><input type="checkbox" id="simShareOn"> On: a click marks a facet (again: unmarks it); the game waits</label>
      <div class="seg" id="simMarkKinds" style="margin:4px 0">${SIM_MARKS.map(([key, label, c], m) =>
        `<button data-mark="${m}" aria-pressed="${m === 0}"><span class="sw" style="display:inline-block;width:9px;height:9px;border-radius:2px;margin-right:4px;background:#${c.toString(16).padStart(6, '0')}"></span>${label}</button>`).join('')}</div>
      <textarea id="simShareText" rows="10" spellcheck="false" style="width:100%;box-sizing:border-box;font:11px/1.35 ui-monospace,monospace;white-space:pre" placeholder="the marked facets, to copy"></textarea>
      <div style="display:flex;gap:6px;margin-top:4px"><button id="simShareCopy">Copy</button><button id="simShareClear">Clear marks</button></div>
    </details>`;
  const pause = p.querySelector('#simPause'), stop = p.querySelector('#simStop'), stopPrim = p.querySelector('#simStopPrim'), claimBend = p.querySelector('#simClaimBend'), claimAhead = p.querySelector('#simClaimAhead'), planeMin = p.querySelector('#simPlaneMin');
  const apart = p.querySelector('#simApart'), reachIn = p.querySelector('#simReach');
  // the tolerance: the reach scaled; the fills with a primitive painted again by their distance against it
  const syncReach = () => {
    sim.reachExp = +reachIn.value; sim.reach = 0;
    if (sim.built) {
      const r = simReach();
      p.querySelector('#simReachV').textContent = `${r.toPrecision(3)} mm (x${(10 ** sim.reachExp).toPrecision(2)})`;
      for (const fl of sim.fills) if (fl.prim && !fl.deleted) for (const f of fl.facets) simPaint(f);
      sim.mesh.geometry.attributes.color.needsUpdate = true;
    }
  };
  reachIn.addEventListener('input', syncReach);
  syncReach();
  const sync = () => {
    sim.pause = +pause.value; sim.stop = +stop.value; sim.stopPrim = +stopPrim.value; sim.claimBend = +claimBend.value; sim.claimAhead = +claimAhead.value; sim.planeMin = +planeMin.value; sim.apart = +apart.value;
    p.querySelector('#simApartV').textContent = sim.apart.toFixed(2);
    p.querySelector('#simPlaneMinV').textContent = `${sim.planeMin} facets`;
    p.querySelector('#simPauseV').textContent = sim.pause ? `${sim.pause} ms` : 'none';
    p.querySelector('#simStopV').textContent = sim.stop.toFixed(2);
    p.querySelector('#simStopPrimV').textContent = sim.stopPrim.toFixed(2);
    p.querySelector('#simClaimAheadV').textContent = `${sim.claimAhead} facet${sim.claimAhead > 1 ? 's' : ''}`;
    p.querySelector('#simClaimBendV').textContent = `${Math.round(100 * (1 - sim.claimBend))}% fit, ${Math.round(100 * sim.claimBend)}% straight`;
  };
  for (const r of [pause, stop, stopPrim, claimBend, claimAhead]) r.addEventListener('input', sync);
  sync();
  for (const r of [planeMin, apart]) r.addEventListener('input', () => { sync(); if (sim.fills.some((f) => f.fromPlanes && !f.deleted)) simPlanes(); });
  p.querySelector('#simHalt').addEventListener('click', () => { sim.halted = true; sim.token++; sim.running = false; simOutline(); simStatus('stopped'); });
  p.querySelector('#simPaintAll').addEventListener('click', simPaintAll);
  p.querySelector('#simClear').addEventListener('click', simClear);
  p.querySelector('#simPlanes').addEventListener('click', simPlanes);
  p.querySelector('#simShareOn').addEventListener('change', (e) => {
    sim.share = e.target.checked;
    if (sim.share) { sim.halted = true; sim.token++; sim.running = false; }
    simStatus(sim.share ? 'share mode: click facets to mark them' : '');
  });
  for (const b of p.querySelectorAll('#simMarkKinds button')) b.addEventListener('click', () => {
    sim.markKind = +b.dataset.mark;
    for (const o of p.querySelectorAll('#simMarkKinds button')) o.setAttribute('aria-pressed', String(o === b));
  });
  p.querySelector('#simShareCopy').addEventListener('click', async () => {
    const box = p.querySelector('#simShareText');
    box.select();
    try { await navigator.clipboard.writeText(box.value); simStatus('copied'); } catch { document.execCommand('copy'); simStatus('copied'); }
  });
  p.querySelector('#simShareClear').addEventListener('click', simMarksClear);
  sim.panel = p;
  return p;
}
// the right button's menu on a fill: delete it (its facets free again), or give it a primitive
const simMenu = document.createElement('div');
simMenu.style.cssText = 'position:fixed;z-index:50;background:var(--panel,#fff);color:var(--text,#222);border:1px solid var(--line,#ccc);border-radius:6px;box-shadow:0 4px 14px rgba(0,0,0,.18);padding:4px 0;font:inherit;display:none;min-width:160px';
document.body.appendChild(simMenu);
const simMenuHide = () => { simMenu.style.display = 'none'; };
addEventListener('pointerdown', (e) => { if (!simMenu.contains(e.target)) simMenuHide(); });
addEventListener('keydown', (e) => { if (e.key === 'Escape') simMenuHide(); });
// fill `id` gone, its facets free again
function simDropFill(id) {
  const fill = sim.fills[id];
  if (!fill || fill.deleted) return;
  for (const f of fill.facets) { sim.owner[f] = -1; sim.proxy[f] = -1; sim.score[f] = 0; simPaint(f); }
  fill.facets = []; fill.deleted = true;
}
function simDeleteFill(id) {
  const fill = sim.fills[id];
  if (!fill || fill.deleted) return;
  if (sim.running) { sim.token++; sim.running = false; }
  simDropFill(id);
  sim.mesh.geometry.attributes.color.needsUpdate = true;
  simOutline();
  simStatus(`fill ${id + 1} deleted`);
}
renderer.domElement.addEventListener('contextmenu', (e) => {
  if (colorBy !== 'similar' || !sim.built) return;
  e.preventDefault();
  // a right-drag pans: no menu after it
  if (down && Math.hypot(e.clientX - down[0], e.clientY - down[1]) > 4) return;
  const r = renderer.domElement.getBoundingClientRect();
  ptr.set(((e.clientX - r.left) / r.width) * 2 - 1, -((e.clientY - r.top) / r.height) * 2 + 1);
  ray.setFromCamera(ptr, camera);
  const f = ray.intersectObject(sim.mesh, false)[0]?.faceIndex ?? -1;
  if (f < 0) return simMenuHide();
  const items = [[`Facet ${f}`, null]];
  const fill = sim.owner[f];
  if (fill >= 0) {
    items.push([`Delete region ${fill + 1} (${sim.fills[fill].facets.length} facets)`, () => simDeleteFill(fill)]);
    const now = sim.fills[fill].prim?.choice ?? 'none', tick = (c) => (c === now ? '\u2713 ' : '\u2003 ');
    items.push([`Region ${fill + 1}: primitive`, null]);
    for (const [c, label] of [['none', 'No primitive'], ['auto', 'Auto primitive'], ...SIM_KINDS.map((k) => [k, k[0].toUpperCase() + k.slice(1)])]) {
      items.push([tick(c) + label, () => simPrimitive(fill, c)]);
    }
  }
  simMenu.replaceChildren(...items.map(([label, act]) => {
    const b = document.createElement('div');
    b.textContent = label;
    if (!act) {
      b.style.cssText = 'padding:5px 12px;white-space:nowrap;opacity:.65;border-bottom:1px solid var(--line,#ddd)';
      return b;
    }
    b.style.cssText = 'padding:5px 12px;cursor:pointer;white-space:nowrap';
    b.addEventListener('pointerenter', () => { b.style.background = 'var(--line,#eee)'; });
    b.addEventListener('pointerleave', () => { b.style.background = ''; });
    b.addEventListener('click', () => { simMenuHide(); act(); });
    return b;
  }));
  simMenu.style.left = `${e.clientX}px`; simMenu.style.top = `${e.clientY}px`; simMenu.style.display = 'block';
});
// facet f marked as kind m (SIM_MARKS), or unmarked when it is marked so already
function simMarkToggle(f, m) {
  const was = sim.mark[f];
  sim.marked = sim.marked.filter((x) => x !== f);
  sim.mark[f] = was === m ? -1 : m;
  if (sim.mark[f] >= 0) sim.marked.push(f);
  simPaint(f);
  sim.mesh.geometry.attributes.color.needsUpdate = true;
  simShareText();
}
function simMarksClear() {
  for (const f of sim.marked) { sim.mark[f] = -1; simPaint(f); }
  sim.marked = [];
  sim.mesh.geometry.attributes.color.needsUpdate = true;
  simShareText();
}
// the marked facets in words: the part, the game's settings, then each kind's facets: their corners (each a welded
// vertex's number and position), sides sorted, area, normal, plane and fill, and each neighbour across each side
function simShareText() {
  const box = sim.panel?.querySelector('#simShareText');
  if (!box) return;
  if (!sim.marked.length) { box.value = ''; return; }
  const { P, T, N, L, area, nbr } = sim, g6 = (x) => +x.toPrecision(6), v3 = (i) => `v${i}(${g6(P[3 * i])}, ${g6(P[3 * i + 1])}, ${g6(P[3 * i + 2])})`;
  const where = (f) => `fill ${sim.owner[f] >= 0 ? `${sim.owner[f] + 1} score ${g6(sim.score[f])}` : '-'}`;
  const lines = [
    `# untessellator share: ${document.querySelector('h1')?.textContent ?? ''} (${sim.nf} facets, diagonal ${g6(report.diagonal ?? 0)})`,
    `# game: reach ${g6(simReach())} mm, wall ${SIM_WALL}°, plane angle ${SIM_PLANE_ANGLE}°, parallel ${SIM_PARALLEL}° (sizes / ${SIM_PARALLEL_EASE}), stop ${sim.stop}, planes from ${sim.planeMin}, small plane if alike below ${sim.apart}`,
    '# facet numbers are the viewer\'s (welded, in its groups\' order); positions are the mesh\'s',
  ];
  SIM_MARKS.forEach(([key], m) => {
    const fs = sim.marked.filter((f) => sim.mark[f] === m);
    if (!fs.length) return;
    lines.push('', `[${key}] ${fs.length} facets`);
    for (const f of fs) {
      lines.push(`facet ${f}: ${[0, 1, 2].map((k) => v3(T[3 * f + k])).join(' ')}`);
      lines.push(`  sides ${[0, 1, 2].map((k) => g6(L[3 * f + k])).join(' ')}, area ${g6(area[f])}, normal (${[0, 1, 2].map((k) => g6(N[3 * f + k])).join(', ')}), ${where(f)}`);
      for (let k = 0; k < 3; k++) {
        const g = nbr[3 * f + k], a = T[3 * f + k], b = T[3 * f + (k + 1) % 3];
        if (g < 0) { lines.push(`  side v${a}-v${b}: no neighbour`); continue; }
        const mk = sim.mark[g] >= 0 ? ` [${SIM_MARKS[sim.mark[g]][0]}]` : '';
        lines.push(`  side v${a}-v${b}: facet ${g}${mk}, bend ${g6(simBend(f, g))}°, parallel ${g6(simParallel(f, g))}°, alike ${g6(simAlike(f, g))}, ${where(g)}`);
      }
    }
  });
  box.value = lines.join('\n');
}
// PRIMITIVES: a fill's surface, chosen on the right button's menu (every facet of the fill then painted at its corners
// by their distance from it, those it takes later too), fitted to the fill's facets as they are then (their
// corners, at most SIM_FIT_POINTS spread evenly over them, and their facets' normals): a plane by least squares, a
// sphere by its algebraic equation, a cylinder by its axis square to the normals and a circle round it, a cone by its
// axis (the normals' least spread along it) and its apex on every facet's plane, a torus by its tube's radius (the
// facets' centres moved that far in along their normals lie on one circle, its core); each but the plane then
// refined on its corners' distances (Nelder-Mead). Auto: the simplest kind that holds every corner within the reach,
// else the closest by RMS.
const SIM_KINDS = ['plane', 'cylinder', 'cone', 'sphere', 'torus'];
const SIM_FIT_POINTS = 3000;
// the most times Paint all fits a fill again and grows it on
const SIM_REFITS = 10;
// the most corners the refinement measures (evenly through the fit's)
const SIM_REFINE_POINTS = 600;
// a distance's colour, against the reach: green on the primitive to yellow at the reach (it fits), then yellow to red at
// twice the reach or beyond (it does not)
const simDevColor = (t) => {
  const x = Math.max(0, Math.min(2, t));
  return new THREE.Color().setHSL(x <= 1 ? 0.33 - 0.165 * x : 0.165 * (2 - x), 0.75, 0.5);
};
const pv = {
  sub: (a, b) => [a[0] - b[0], a[1] - b[1], a[2] - b[2]],
  dot: (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2],
  unit: (a) => { const l = Math.hypot(a[0], a[1], a[2]) || 1; return [a[0] / l, a[1] / l, a[2] / l]; },
  cross: (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]],
  // two unit vectors square to unit a and to each other
  basis: (a) => { const u = pv.unit(pv.cross(a, Math.abs(a[0]) < 0.9 ? [1, 0, 0] : [0, 1, 0])); return [u, pv.cross(a, u)]; },
};
// a symmetric 3x3 matrix's eigenvectors, the least eigenvalue first (Jacobi rotations)
function primEigen(m) {
  const a = m.map((r) => r.slice()), v = [[1, 0, 0], [0, 1, 0], [0, 0, 1]];
  for (let sweep = 0; sweep < 60; sweep++) {
    if (Math.abs(a[0][1]) + Math.abs(a[0][2]) + Math.abs(a[1][2]) <= 1e-300) break;
    for (const [p, q] of [[0, 1], [0, 2], [1, 2]]) {
      if (Math.abs(a[p][q]) <= 1e-300) continue;
      const th = (a[q][q] - a[p][p]) / (2 * a[p][q]);
      const t = (th >= 0 ? 1 : -1) / (Math.abs(th) + Math.sqrt(th * th + 1)), c = 1 / Math.sqrt(t * t + 1), s = t * c;
      for (let k = 0; k < 3; k++) { const x = a[k][p], y = a[k][q]; a[k][p] = c * x - s * y; a[k][q] = s * x + c * y; }
      for (let k = 0; k < 3; k++) { const x = a[p][k], y = a[q][k]; a[p][k] = c * x - s * y; a[q][k] = s * x + c * y; }
      for (let k = 0; k < 3; k++) { const x = v[k][p], y = v[k][q]; v[k][p] = c * x - s * y; v[k][q] = s * x + c * y; }
    }
  }
  return [0, 1, 2].sort((i, j) => a[i][i] - a[j][j]).map((i) => [v[0][i], v[1][i], v[2][i]]);
}
// A x = b (Gaussian elimination, the largest pivot first); null when A is singular
function primSolve(A, b) {
  const n = b.length, M = A.map((r, i) => [...r, b[i]]);
  const big = Math.max(...A.flat().map(Math.abs)) || 1;
  for (let c = 0; c < n; c++) {
    let p = c;
    for (let r = c + 1; r < n; r++) if (Math.abs(M[r][c]) > Math.abs(M[p][c])) p = r;
    if (!(Math.abs(M[p][c]) > 1e-13 * big)) return null;
    [M[c], M[p]] = [M[p], M[c]];
    for (let r = c + 1; r < n; r++) { const k = M[r][c] / M[c][c]; for (let j = c; j <= n; j++) M[r][j] -= k * M[c][j]; }
  }
  const x = new Array(n).fill(0);
  for (let r = n - 1; r >= 0; r--) { let s = M[r][n]; for (let j = r + 1; j < n; j++) s -= M[r][j] * x[j]; x[r] = s / M[r][r]; }
  return x.every(Number.isFinite) ? x : null;
}
// Σ w (point - mean)(point - mean)ᵀ, and the mean
function primScatter(pts, w) {
  let sw = 0; const m = [0, 0, 0];
  pts.forEach((p, i) => { const wi = w ? w[i] : 1; sw += wi; for (let k = 0; k < 3; k++) m[k] += wi * p[k]; });
  for (let k = 0; k < 3; k++) m[k] /= sw || 1;
  const C = [[0, 0, 0], [0, 0, 0], [0, 0, 0]];
  pts.forEach((p, i) => { const wi = w ? w[i] : 1, d = pv.sub(p, m); for (let r = 0; r < 3; r++) for (let c = 0; c < 3; c++) C[r][c] += wi * d[r] * d[c]; });
  return { C, m };
}
// a circle through points of a plane ([x, y, weight]), by x² + y² + D x + E y + F = 0; null when there is none
function primCircle(q) {
  const A = [[0, 0, 0], [0, 0, 0], [0, 0, 0]], b = [0, 0, 0];
  for (const [x, y, w] of q) {
    const row = [x, y, 1], z = -(x * x + y * y);
    for (let i = 0; i < 3; i++) { b[i] += w * row[i] * z; for (let j = 0; j < 3; j++) A[i][j] += w * row[i] * row[j]; }
  }
  const s = primSolve(A, b);
  if (!s) return null;
  const cx = -s[0] / 2, cy = -s[1] / 2, r2 = cx * cx + cy * cy - s[2];
  return r2 > 0 ? { cx, cy, r: Math.sqrt(r2) } : null;
}
// a cost's least near x (Nelder-Mead from steps along each parameter, then again from there with steps ten times less)
function primMinimize(x, steps, cost) {
  for (const shrink of [1, 0.1]) {
    const n = x.length;
    let S = [x.slice()];
    for (let i = 0; i < n; i++) { const y = x.slice(); y[i] += steps[i] * shrink; S.push(y); }
    let F = S.map(cost);
    for (let it = 0; it < 300 * n; it++) {
      const ord = [...F.keys()].sort((i, j) => F[i] - F[j]);
      S = ord.map((i) => S[i]); F = ord.map((i) => F[i]);
      // settled: the costs alike, or the simplex shrunk to a ten-billionth of its steps along every parameter
      if (F[n] - F[0] <= 1e-14 * F[0] + 1e-300) break;
      if (S.every((y) => y.every((v, k) => Math.abs(v - S[0][k]) <= 1e-10 * (Math.abs(steps[k]) || 1)))) break;
      const c = new Array(n).fill(0);
      for (let i = 0; i < n; i++) for (let k = 0; k < n; k++) c[k] += S[i][k] / n;
      const at = (t) => c.map((ck, k) => ck + t * (S[n][k] - ck));
      const xr = at(-1), fr = cost(xr);
      if (fr < F[0]) { const xe = at(-2), fe = cost(xe); if (fe < fr) { S[n] = xe; F[n] = fe; } else { S[n] = xr; F[n] = fr; } }
      else if (fr < F[n - 1]) { S[n] = xr; F[n] = fr; }
      else {
        const xc = fr < F[n] ? at(-0.5) : at(0.5), fc = cost(xc);
        if (fc < Math.min(fr, F[n])) { S[n] = xc; F[n] = fc; }
        else for (let i = 1; i <= n; i++) { S[i] = S[i].map((v, k) => S[0][k] + 0.5 * (v - S[0][k])); F[i] = cost(S[i]); }
      }
    }
    x = S[F.indexOf(Math.min(...F))];
  }
  return x;
}
// each kind: its distance (signed) from point p (about the fill's centroid) at parameters x, and its first guess from
// the fill's points (corners), facet centres, normals and areas
const SIM_PRIM = {
  plane: {
    least: 3,
    dist: (x, p) => pv.dot(pv.sub(p, x.slice(0, 3)), pv.unit(x.slice(3, 6))),
    guess: (d) => [0, 0, 0, ...primEigen(primScatter(d.pts).C)[0]],
    exact: true,
  },
  sphere: {
    least: 4,
    dist: (x, p) => Math.hypot(p[0] - x[0], p[1] - x[1], p[2] - x[2]) - x[3],
    guess: (d) => {
      const A = Array.from({ length: 4 }, () => [0, 0, 0, 0]), b = [0, 0, 0, 0];
      for (const p of d.pts) { const row = [p[0], p[1], p[2], 1], z = -pv.dot(p, p); for (let i = 0; i < 4; i++) { b[i] += row[i] * z; for (let j = 0; j < 4; j++) A[i][j] += row[i] * row[j]; } }
      const s = primSolve(A, b);
      if (!s) return null;
      const c = [-s[0] / 2, -s[1] / 2, -s[2] / 2], r2 = pv.dot(c, c) - s[3];
      return r2 > 0 ? [...c, Math.sqrt(r2)] : null;
    },
    steps: (d, x) => [d.size / 10, d.size / 10, d.size / 10, x[3] / 10],
  },
  cylinder: {
    least: 5,
    dist: (x, p) => { const q = pv.sub(p, x.slice(0, 3)), a = pv.unit(x.slice(3, 6)), z = pv.dot(q, a); return Math.sqrt(Math.max(0, pv.dot(q, q) - z * z)) - x[6]; },
    guess: (d) => {
      const M = [[0, 0, 0], [0, 0, 0], [0, 0, 0]];
      d.n.forEach((n, i) => { for (let r = 0; r < 3; r++) for (let c = 0; c < 3; c++) M[r][c] += d.w[i] * n[r] * n[c]; });
      const a = primEigen(M)[0], [u, v] = pv.basis(a);
      const circle = primCircle(d.pts.map((p) => [pv.dot(p, u), pv.dot(p, v), 1]));
      if (!circle) return null;
      return [circle.cx * u[0] + circle.cy * v[0], circle.cx * u[1] + circle.cy * v[1], circle.cx * u[2] + circle.cy * v[2], ...a, circle.r];
    },
    steps: (d, x) => [d.size / 10, d.size / 10, d.size / 10, 0.1, 0.1, 0.1, x[6] / 10],
  },
  cone: {
    least: 6,
    dist: (x, p) => {
      const q = pv.sub(p, x.slice(0, 3)), a = pv.unit(x.slice(3, 6)), z = pv.dot(q, a);
      return Math.sqrt(Math.max(0, pv.dot(q, q) - z * z)) * Math.cos(x[6]) - z * Math.sin(x[6]);
    },
    guess: (d) => {
      // the axis: the normals spread least along it (each makes the half angle's complement with it)
      const a0 = primEigen(primScatter(d.n, d.w).C)[0];
      // the apex: on every facet's plane, n·apex = n·centre, by least squares (a little pull to the centroid)
      const M = [[0, 0, 0], [0, 0, 0], [0, 0, 0]], b = [0, 0, 0];
      d.n.forEach((n, i) => { const t = pv.dot(n, d.c[i]); for (let r = 0; r < 3; r++) { b[r] += d.w[i] * n[r] * t; for (let c = 0; c < 3; c++) M[r][c] += d.w[i] * n[r] * n[c]; } });
      const tr = M[0][0] + M[1][1] + M[2][2];
      for (let r = 0; r < 3; r++) M[r][r] += 1e-9 * tr;
      const apex = primSolve(M, b);
      if (!apex) return null;
      // the axis from the apex into the points
      const mean = d.pts.reduce((s, p) => s + pv.dot(pv.sub(p, apex), a0), 0);
      const a = mean < 0 ? a0.map((x) => -x) : a0;
      const sw = d.w.reduce((s, w) => s + w, 0) || 1;
      const half = Math.asin(Math.min(1, Math.abs(d.n.reduce((s, n, i) => s + d.w[i] * pv.dot(n, a), 0)) / sw));
      return [...apex, ...a, Math.max(1e-3, half)];
    },
    steps: (d) => [d.size / 10, d.size / 10, d.size / 10, 0.1, 0.1, 0.1, 0.05],
  },
  torus: {
    least: 7,
    dist: (x, p) => {
      const q = pv.sub(p, x.slice(0, 3)), a = pv.unit(x.slice(3, 6)), z = pv.dot(q, a);
      return Math.hypot(Math.sqrt(Math.max(0, pv.dot(q, q) - z * z)) - x[6], z) - x[7];
    },
    guess: (d) => {
      // the facets' centres moved r in (or out) along their normals: on the core circle when r is the tube's radius
      const core = (r) => {
        const q = d.c.map((c, i) => [c[0] - r * d.n[i][0], c[1] - r * d.n[i][1], c[2] - r * d.n[i][2]]);
        const { C, m } = primScatter(q, d.w), a = primEigen(C)[0], [u, v] = pv.basis(a);
        const circle = primCircle(q.map((p, i) => { const e = pv.sub(p, m); return [pv.dot(e, u), pv.dot(e, v), d.w[i]]; }));
        if (!circle) return null;
        const c = [0, 1, 2].map((k) => m[k] + circle.cx * u[k] + circle.cy * v[k]);
        let cost = 0;
        q.forEach((p, i) => { const e = pv.sub(p, c), z = pv.dot(e, a); cost += d.w[i] * (z * z + (Math.sqrt(Math.max(0, pv.dot(e, e) - z * z)) - circle.r) ** 2); });
        return { cost, x: [...c, ...a, circle.r, Math.abs(r)] };
      };
      let best = null, at = 0;
      const rs = [];
      for (let i = 0; i <= 60; i++) { const r = d.size * 1e-3 * Math.pow(3000, i / 60); rs.push(r, -r); }
      rs.forEach((r, i) => { const t = core(r); if (t && (!best || t.cost < best.cost)) { best = t; at = i; } });
      if (!best) return null;
      // the radius refined between its neighbours on the scan (golden section)
      const r0 = rs[at], lo = Math.abs(r0) / Math.pow(3000, 1 / 60), hi = Math.abs(r0) * Math.pow(3000, 1 / 60), sg = Math.sign(r0);
      let [l, h] = [lo, hi];
      for (let i = 0; i < 40; i++) {
        const m1 = h - 0.618 * (h - l), m2 = l + 0.618 * (h - l);
        const c1 = core(sg * m1)?.cost ?? Infinity, c2 = core(sg * m2)?.cost ?? Infinity;
        if (c1 < c2) h = m2; else l = m1;
      }
      const t = core(sg * (l + h) / 2);
      return (t && t.cost <= best.cost ? t : best).x;
    },
    steps: (d, x) => [d.size / 10, d.size / 10, d.size / 10, 0.1, 0.1, 0.1, x[6] / 10, x[7] / 10],
  },
};
// fill `id`'s points to fit: its corners (at most SIM_FIT_POINTS, evenly through them) and its facets' centres,
// normals and areas (as many), about the corners' centroid
function primData(facets) {
  const { P, T, N, area } = sim, seen = new Set();
  for (const f of facets) for (let k = 0; k < 3; k++) seen.add(T[3 * f + k]);
  const all = [...seen], o = [0, 0, 0];
  for (const i of all) for (let k = 0; k < 3; k++) o[k] += P[3 * i + k] / all.length;
  const pick = (xs) => { const step = Math.max(1, xs.length / SIM_FIT_POINTS), out = []; for (let i = 0; i < xs.length; i += step) out.push(xs[Math.floor(i)]); return out; };
  const at = (i) => [P[3 * i] - o[0], P[3 * i + 1] - o[1], P[3 * i + 2] - o[2]];
  const pts = pick(all).map(at), fs = pick(facets);
  const c = fs.map((f) => { const a = at(T[3 * f]), b = at(T[3 * f + 1]), e = at(T[3 * f + 2]); return [0, 1, 2].map((k) => (a[k] + b[k] + e[k]) / 3); });
  const size = Math.max(1e-300, ...pts.map((p) => Math.hypot(...p)));
  return { o, all, pts, c, n: fs.map((f) => [N[3 * f], N[3 * f + 1], N[3 * f + 2]]), w: fs.map((f) => area[f]), size };
}
// a kind fitted to the data, with its worst and RMS distance over all the fill's corners; null when it cannot be
function primFitKind(kind, d) {
  const K = SIM_PRIM[kind];
  if (d.all.length < K.least) return null;
  let x = K.guess(d);
  if (!x || !x.every(Number.isFinite)) return null;
  if (!K.exact) {
    const step = Math.max(1, d.pts.length / SIM_REFINE_POINTS), few = [];
    for (let i = 0; i < d.pts.length; i += step) few.push(d.pts[Math.floor(i)]);
    x = primMinimize(x, K.steps(d, x), (y) => few.reduce((s, p) => { const e = K.dist(y, p); return s + e * e; }, 0));
  }
  const prim = { kind, x, o: d.o };
  let worst = 0, ss = 0;
  for (const i of d.all) { const e = Math.abs(simPrimDist(prim, i)); worst = Math.max(worst, e); ss += e * e; }
  if (!Number.isFinite(worst)) return null;
  return { ...prim, worst, rms: Math.sqrt(ss / d.all.length) };
}
// welded vertex i's distance (signed) from primitive prim
function simPrimDist(prim, i) {
  const { P } = sim;
  return SIM_PRIM[prim.kind].dist(prim.x, [P[3 * i] - prim.o[0], P[3 * i + 1] - prim.o[1], P[3 * i + 2] - prim.o[2]]);
}
// facet f lies on primitive prim: every corner within the reach (no primitive: any facet does)
function simOnPrim(prim, f) {
  if (!prim) return true;
  const reach = simReach();
  return [0, 1, 2].every((k) => Math.abs(simPrimDist(prim, sim.T[3 * f + k])) <= reach);
}
// a primitive in words
function primWords(p) {
  const g = (v) => +v.toPrecision(5), x = p.x;
  const what = { plane: () => '', sphere: () => ` r ${g(x[3])}`, cylinder: () => ` r ${g(x[6])}`, cone: () => ` half angle ${g((x[6] * 180) / Math.PI)}°`, torus: () => ` R ${g(x[6])}, r ${g(x[7])}` }[p.kind]();
  return `${p.kind}${what}, worst ${g(p.worst)} (${g(p.worst / simReach())} of the reach), rms ${g(p.rms)}`;
}
// fill `id` given primitive `choice` (none, auto or a kind): fitted to its facets now, its facets painted again
// the simplest kind that holds every corner within the reach (tried simplest first), else the closest by RMS; null
// when none can be fitted
function primAuto(d, reach) {
  const tried = [];
  for (const k of SIM_KINDS) {
    const t = primFitKind(k, d);
    if (t && t.worst <= reach) return t;
    if (t) tried.push(t);
  }
  return tried.sort((a, b) => a.rms - b.rms)[0] ?? null;
}
function simPrimitive(id, choice) {
  const fill = sim.fills[id];
  if (!fill || fill.deleted) return;
  let said;
  if (choice === 'none') { delete fill.prim; said = `fill ${id + 1}: no primitive`; }
  else {
    const d = primData(fill.facets), reach = simReach();
    let fit = null;
    if (choice === 'auto') fit = primAuto(d, reach);
    else fit = primFitKind(choice, d);
    if (!fit) { simStatus(`fill ${id + 1}: no ${choice === 'auto' ? 'primitive' : choice} fits its ${fill.facets.length} facets`); return; }
    fill.prim = { ...fit, choice };
    said = `fill ${id + 1}: ${choice === 'auto' ? 'auto, ' : ''}${primWords(fill.prim)}; its facets painted by their distance from it`;
  }
  for (const f of fill.facets) simPaint(f);
  sim.mesh.geometry.attributes.color.needsUpdate = true;
  simStatus(said);
}
function simClick(hit) {
  if (!hit) return;
  // the facet hit, on the view's own mesh (one facet a face, in the welded facets' order), along the click's ray
  const f = ray.intersectObject(sim.mesh, false)[0]?.faceIndex ?? -1;
  if (f < 0) return;
  // share mode: a click marks the facet (the game does nothing)
  if (sim.share) { simMarkToggle(f, sim.markKind); return; }
  simFill(f);
}
__X_SCRIPT__// open in a mode by URL: viewer.html#deviation, #angle, #face, #fit, #type, #surface, #cad, #original (#original/face=N: face N picked)
document.querySelector(`.seg button[data-by="${location.hash.slice(1).split('/')[0]}"]`)?.click();
new ResizeObserver(resize).observe(view);
resize();
paint();
renderer.setAnimationLoop(() => { controls.update(); renderer.render(scene, camera); });
</script>
</body>
</html>
"##;
