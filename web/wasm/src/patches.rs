//! A patch of the painting kept, for the page's Surfaces view: `patch(group)`, the group's patch (painting::Group's
//! `patch`) as numbers (the info) and as buffers to draw, little-endian records:
//! - `patch_control_ptr`/`_len`: the control net, 12 bytes a control point (three f32), point (i, j) the i-th along u
//!   and the j-th along v at place i * net[1] + j;
//! - `patch_grid_ptr`/`_len`: the surface's points over its domain, 24 bytes a point (the point, three f32; the unit
//!   normal there, three f32, turned the way the group's facets face), grid[0] values of u by grid[1] of v evenly
//!   spaced from the domain's start to its end, point (i, j) at place i * grid[1] + j;
//! - `patch_lines_ptr`/`_len`: the knot lines (every distinct knot's iso-parameter line, the domain's edges
//!   included), each as segments, 28 bytes a segment: its two ends (six f32) and its direction (u32: 0 a line of one
//!   u, running along v; 1 a line of one v, running along u).
//!
//! The info (JSON): `group`, `degree` [u, v], `net` [u, v] (the control points each way), `knots` [[u...], [v...]]
//! in full and `breaks` their distinct values, `domain` [[u0, u1], [v0, v1]], `grid` [u, v], `lines` (segments),
//! `facets` (the group's), `vertices` (its facets' corners welded: those at the same point one), `worst` and `rms`
//! (the vertices' distances from the patch, mm), `tol` (the group's tolerance, mm; null: the mesh's), `between` (how far
//! it moves between its vertices fitted again with almost no fairing, mm: `patch::between`; null: an extrusion, or not
//! known) and `unsure` (it holds its vertices within the tolerance, and they do not tell it between them).
//!
//! The Edit state's `edit_patch_drawn(region)` (edit.rs) gives a patch region's the same way ([`drawn_on`]), its info
//! headed by `region` in place of `group`.

use super::manual::num;
use super::{esc, put_f32, put_u32, state};
use untessellator_core::mesh::Mesh;
use untessellator_core::nurbs::Nurbs;
use untessellator_core::painting::Group;
use untessellator_core::patch::{UNSURE, between};
use untessellator_core::watch::Watch;

/// Grid points a span each way, enough for a cubic span to look smooth drawn as flat pieces.
const PER_SPAN: usize = 8;
/// The most grid steps each way: 129 x 129 points, 400 kB, which the page draws at once; past it the spans share them.
const MOST_STEPS: usize = 128;

/// What `patch(group)` leaves: the info and the three buffers.
pub struct Drawn {
    pub info: String,
    pub control: Vec<u8>,
    pub grid: Vec<u8>,
    pub lines: Vec<u8>,
}

/// The patch of group `group` of the painting kept ([`drawn`]): 0 when given (the info and the buffers set), 1 on an
/// error (info: {"error": ...}; no painting kept, no such group, or no patch on it), the buffers emptied.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn patch(group: f64) -> u32 {
    let mut st = state();
    let out = match st.kept.as_ref() {
        None => Err("no painting kept: paint first".to_string()),
        Some(k) => drawn(&k.mesh, &k.painted.groups, group),
    };
    match out {
        Ok(d) => {
            st.info = d.info.into_bytes();
            st.patch_control = d.control;
            st.patch_grid = d.grid;
            st.patch_lines = d.lines;
            0
        }
        Err(e) => {
            st.patch_control = Vec::new();
            st.patch_grid = Vec::new();
            st.patch_lines = Vec::new();
            st.info = format!("{{\"error\":\"{}\"}}", esc(&e)).into_bytes();
            1
        }
    }
}

/// The grid's steps along way `k`: PER_SPAN a span, at least that many, at most MOST_STEPS.
fn steps(n: &Nurbs, k: usize, watch: &Watch) -> usize {
    let spans = n.breaks(k, watch).len().saturating_sub(1).max(1);
    spans.saturating_mul(PER_SPAN).clamp(PER_SPAN, MOST_STEPS)
}

/// The corners of `tris` welded (those at the same point one), and their distances from `n`: how many, the farthest
/// and the root mean square.
fn vertices_off(mesh: &Mesh, tris: &[usize], n: &Nurbs) -> (usize, f64, f64) {
    let mut corners: Vec<[f64; 3]> = tris.iter().filter(|&&t| t < mesh.count).flat_map(|&t| [0, 1, 2].map(|k| mesh.corner(t, k))).collect();
    corners.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])).then(a[2].total_cmp(&b[2])));
    corners.dedup();
    let (mut worst, mut sum) = (0.0f64, 0.0);
    for &c in &corners {
        let d = n.distance(c);
        worst = worst.max(d.abs());
        sum += d * d;
    }
    let rms = if corners.is_empty() { 0.0 } else { (sum / corners.len() as f64).sqrt() };
    (corners.len(), worst, rms)
}

/// Group `group` (its id, as the report numbers it) of `groups`, on `mesh`, as `patch(group)` gives it (see the module).
///
/// # Errors
/// No such group, or no patch on it.
pub fn drawn(mesh: &Mesh, groups: &[Group], group: f64) -> Result<Drawn, String> {
    let at = if group.is_finite() && group >= 0.0 { group as usize } else { usize::MAX };
    let Some(g) = groups.iter().find(|g| g.id == at) else { return Err(format!("no group {group}")) };
    let Some(n) = g.patch.as_ref() else { return Err(format!("group {group} is on no patch")) };
    Ok(drawn_on(mesh, &g.tris, n, g.tol, &format!("\"group\":{at}")))
}

/// The patch `n` over the facets `tris` of `mesh` at the tolerance `tol` (none: the mesh's), as `patch(group)` gives a
/// group's (see the module), its info headed by `head` (`"group":N`, or the Edit state's `"region":N`).
pub fn drawn_on(mesh: &Mesh, tris: &[usize], n: &Nurbs, tol: Option<f64>, head: &str) -> Drawn {
    let watch = Watch::none();
    let (degree, net, knots, dom) = (n.degree(), n.count(), n.knots(), n.domain());
    let mut control = Vec::with_capacity(12 * n.control().len());
    for p in n.control() {
        put_f32(&mut control, p);
    }
    let grid_steps = [steps(n, 0, &watch), steps(n, 1, &watch)];
    let g2 = n.grid(grid_steps, &watch);
    let mut grid = Vec::with_capacity(24 * g2.points.len());
    for (p, q) in g2.points.iter().zip(&g2.normals) {
        put_f32(&mut grid, p);
        put_f32(&mut grid, q);
    }
    // each distinct knot's line: a u knot's runs along v (as many steps as the grid has along v), and the other way
    let breaks = [n.breaks(0, &watch), n.breaks(1, &watch)];
    let mut lines = Vec::new();
    let mut segments = 0usize;
    for (k, way) in breaks.iter().enumerate() {
        // a line of one u runs along v (way 1)
        let along = 1 - k;
        for &at in way {
            let path = n.iso(along, at, grid_steps[along], &watch);
            for w in path.windows(2) {
                put_f32(&mut lines, &[w[0], w[1]].concat());
                put_u32(&mut lines, k);
                segments += 1;
            }
        }
    }
    let (vertices, worst, rms) = vertices_off(mesh, tris, n);
    let within = tol.unwrap_or(mesh.exact());
    // (nothing stops this watch: an error is none)
    let moves = between(mesh, tris, n, &watch).ok().flatten();
    let unsure = worst <= within && moves.is_some_and(|m| m > UNSURE * within);
    let list = |v: &[f64]| v.iter().map(|&x| num(x)).collect::<Vec<_>>().join(",");
    let info = format!(
        "{{{head},\"degree\":[{},{}],\"net\":[{},{}],\"knots\":[[{}],[{}]],\"breaks\":[[{}],[{}]],\"domain\":[[{},{}],[{},{}]],\"grid\":[{},{}],\"lines\":{segments},\"facets\":{},\"vertices\":{vertices},\"worst\":{},\"rms\":{},\"tol\":{},\"between\":{},\"unsure\":{unsure}}}",
        degree[0],
        degree[1],
        net[0],
        net[1],
        list(&knots[0]),
        list(&knots[1]),
        list(&breaks[0]),
        list(&breaks[1]),
        num(dom[0][0]),
        num(dom[0][1]),
        num(dom[1][0]),
        num(dom[1][1]),
        g2.size[0],
        g2.size[1],
        tris.len(),
        num(worst),
        num(rms),
        tol.map_or("null".to_string(), num),
        moves.filter(|m| m.is_finite()).map_or("null".to_string(), num)
    );
    Drawn { info, control, grid, lines }
}

#[cfg(test)]
mod tests {
    use super::*;
    use untessellator_core::patch::fit_found;
    use untessellator_shapes::catalogue::{CHANGES, SHAPES, made};

    /// The info says whether the vertices tell the patch between them: not at the mesh's own tolerance on a mesh too
    /// coarse for it, and yes at a looser one; a draft past its tolerance is not said to be unsure too.
    #[test]
    fn the_info_says_a_patch_is_unsure_between_its_vertices() {
        let place = SHAPES.iter().position(|s| s.id == "ellipsoid-hole").unwrap();
        let own = |id: &str, default: f64| match id {
            "dy" => 6.0,
            "thick" => 0.0,
            _ => default,
        };
        let values: Vec<f64> = SHAPES[place].params.iter().chain(CHANGES).map(|p| own(p.id, p.default)).collect();
        let mesh = Mesh::new(made(place, &values).unwrap().0).unwrap();
        let every: Vec<usize> = (0..mesh.count).collect();
        let info = |fitted: f64, asked: Option<f64>| {
            let patch = fit_found(&mesh, &every, fitted, 0, &Watch::none()).unwrap().1.patch;
            drawn_on(&mesh, &every, &patch.surface, asked, "\"group\":1").info
        };
        let loose = 1e-4 * mesh.diagonal;
        assert!(info(mesh.exact(), None).ends_with("\"unsure\":true}"));
        assert!(info(loose, Some(loose)).ends_with("\"unsure\":false}"));
        assert!(info(loose, Some(0.1 * mesh.exact())).ends_with("\"unsure\":false}"));
        assert!(!info(loose, Some(loose)).contains("\"between\":null"));
    }
}
