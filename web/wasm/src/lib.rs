//! Untessellator's painting for the browser: the core and export crates built for WebAssembly (wasm32-unknown-unknown),
//! called from web/worker.js. The mesh read (STL or OpenCTM), then the core's flow, the command line's
//! (untessellator_core::pipeline: the tolerances from the bends where none is given, the tolerance game, the regions,
//! the painting, the measurement), then the report (JSON) and the painted mesh (glTF binary) the page draws. Each step
//! of the flow is in the info, with the seconds it took by the page's clock (the import `env.now`, seconds: the core
//! reads none of its own). While it runs, the page is told what it is doing (the import `env.tell(ptr, len)`: a JSON
//! event in the module's memory): each step as it begins and ends, the notes, and how far the painting is.
//!
//! With the painting, `clouds_ptr`/`clouds_len`: the regions' sparse clouds (untessellator_core::cloud), 20 bytes a
//! point, little-endian: its facet's centroid (three f32), its region (u32, numbered as the flow's regions) and the
//! painted group its facet is in (u32; u32::MAX for none). And `overlaps_ptr`/`overlaps_len`: the perimeters of the
//! regions that share facets with another, 24 bytes an edge, little-endian: its two ends (six f32).
//! Those regions themselves, the largest first, are the info's `sharing`, and `sharing_ptr`/`sharing_len` their facets: each
//! region's one after the other (u32 each, ascending; as many as its `triangles`).
//!
//! A solid of several bodies is painted body by body (pipeline::Options::bodies): each body at its own tolerances, by
//! its own size, the groups numbered body after body and every facet numbered as the file numbers it. The report then
//! lists the bodies (`bodies`) and names each group's (`body`), the info counts them (`bodies`; 0: painted whole), and
//! `bodies_ptr`/`bodies_len` say each facet's body (u32; empty when painted whole). `paint_body(body, tol, face, flow)`
//! paints one body of the painting kept anew, at the tolerances given, the others kept as they are: every output is
//! set as `paint` sets it. Refused (a tolerance the body cannot take, say), the painting kept and its outputs stay.
//!
//! The solid of the last painting, when asked: a painting that succeeded keeps its mesh and its groups (a failed one, or
//! any new `paint`, lets them go). `solid()` then builds the solid of the painting kept (untessellator_core::brep, as
//! the command line's `--solid`), writes it as STEP (AP214: each group on its surface a face) and reads the text back
//! for its summary: `step_ptr`/`step_len`, the STEP text (UTF-8), and the info (JSON: the solid's bodies, faces on
//! surfaces and as facets, those demoted, edges and curves by kind, the command line's `solid:` line, and the read-back
//! summary or its error, `blockers` what makes the file no valid solid as the command line judges it (step::judge, a
//! line each; the page asks before downloading such a file, the text given all the same) and `checks` the checks'
//! summary (null where not read back); of bodies painted apart each body's solid is built on its own, at its own tolerance, and the
//! solids put together, pipeline::solid: `apart` says so, and `whole` why not, where a body alone was refused and
//! the mesh was built whole). The STEP's product name is passed through the input buffer: `input(len)`, the name's UTF-8
//! bytes written there, then `solid(percent)` (empty or not UTF-8: "part"), `percent` the share of the mesh's area the
//! B-rep check may give up (0 to 100; another value is refused with an error), `check_budget()` its default
//! (`brep::CHECK_BUDGET` in percent). Nothing is painted again.
//! Built, `solid()` also leaves what the solid is made of for the page's B-rep view (little-endian records, see
//! [`Solid`]): `solid_edges_ptr`/`solid_edges_len` each edge drawn as segments (32 bytes: its two ends, six f32; its
//! curve's kind, u32: 0 line, 1 circle, 2 B-spline; its edge, u32), `solid_vertices_ptr`/`_len` (three f32 a vertex),
//! `solid_facets_ptr`/`_len` the faces left as facets (44 bytes a triangle: nine f32 corners; u32 0 a face on a surface
//! demoted, 1 a facet with no trusted surface; u32 its demotion, or for 1 its face), `solid_demotions_ptr`/`_len`
//! (16 bytes a face demoted: where its neighbours' surfaces missed, three f32, NaN when not known; its facet faces,
//! u32); the info adds `patchFaces` (faces on patches, among `surfaceFaces`), `demotedFacets`, `demotions` (each face
//! demoted, in the records' order: `group` the painting's group it was, `kind` its surface's ("patch" for a patch, "extrusion" for one that is a linear extrusion),
//! `facets` the mesh's it lies on, `reason` "missed" or the kind of a check's defect), `vertices`, and the volumes to compare: `meshVolume` (the mesh's, as the
//! builder closed it) and `volume` (the solid's, read back; null where not measured). Refused, `defects_ptr`/`defects_len` say where the mesh is no
//! solid (brep::defects_located; 40 bytes a defect: u32 0 an open edge, 1 an edge of more than two facets, 2 an edge
//! two facets run the same way, 3 a facet lying on another, 4 one lying on another the same way round; nine f32, an
//! edge's two ends and NaN, or a facet's corners); empty when the refusal is of another kind.
//!
//! `gaps()` measures where the solid built last differs from its mesh (gap.rs): `gap_facets_ptr`/`gap_facets_len`
//! each facet's face of the solid on a surface (u32, an index into the info's `faces`; u32::MAX: the solid keeps it
//! as a facet), `gap_vectors_ptr`/`gap_vectors_len` the vectors from points of each such facet to the surface (four
//! f32 a point; three points a plane's facet, fifteen a curved face's, a patch's among them), and the info (JSON):
//! each face's group, the volume its surface adds to the mesh's and takes from it, and its largest gap.
//!
//! `faults()` judges the painting kept's borders against its surfaces (brep::conflicts_located, as the report's
//! `borders` counts them; no shell built, so an open mesh too): the info (JSON) the counts by the report's names
//! (`misplacedBy` in mm), and the records (see [`Faults`]): `fault_vertices_ptr`/`_len` the border vertices not on
//! both surfaces (40 bytes: u32 0 near tangent, 1 off the intersection, 2 the surfaces do not meet; its two groups, u32
//! each; where it is, three f32; where the two surfaces meet and how far, four f32, NaN but for 1),
//! `fault_corners_ptr`/`_len` the corners not closing (32 bytes: three f32; its groups' count, u32; its first four
//! groups, u32 each, u32::MAX past the count), `fault_pairs_ptr`/`_len` the neighbours one surface holds whole (12
//! bytes: two groups, u32 each; u32 flags: 1 of one kind, 2 held within the mesh's tolerance, 4 facing along too).
//! Every one of these buffers is let go with the painting kept.
//!
//! `triangles()` reads the input alone (STL or OpenCTM) for the page's preview: `triangles_ptr`/`triangles_len`, each
//! facet's three corners as nine little-endian f32, in the order every other output counts the facets.
//!
//! Experimental (the page's experimental bar): `planes(tol)` runs the plane detection alone (PD: untessellator_core::plane_detection) on the
//! input, as the CI's plane check does: at the tolerance given, else the bends'. Its outputs: `planes_ptr`/
//! `planes_len` (each facet's plane, a little-endian u32; u32::MAX for none) and the info (JSON).
//!
//! Experimental: `shapes()` gives the shapes the page can make as the info (untessellator_shapes::catalogue: each with its
//! parameters, and the changes any may take); `generate(shape)` makes one, by its place there, from the numbers written
//! to the input (little-endian f64: its parameters', then the changes'): `stl_ptr`/`stl_len`, a binary STL.
//!
//! Experimental: `likeness()` runs the NG flow's first stage alone, the facets grouped by likeness (painting::likeness):
//! `likeness_ptr`/`likeness_len`, how alike the facets side by side are (similarity::score), three little-endian f32 a facet,
//! one a side (from corner 0 to 1, 1 to 2, 2 to 0), each 0 (unlike) to 1 (the same), NaN where no facet is across;
//! `like_owner_ptr`/`like_owner_len`, each facet's group (u32), the best first; `like_outlines_ptr`/`like_outlines_len`, the
//! sides of the groups' perimeters (u32: 3 x the facet + which of its sides), one perimeter's after the other.
//!
//! Experimental: `borders()` reads the mesh's borders alone, before any painting (untessellator_core::borders): the
//! chains of edges each continuing the one before, each with its three bends and its class. `border_lines_ptr`/
//! `border_lines_len`: every chain's edges, one chain's after the other in order, six little-endian f32 an edge (its two
//! ends); `border_chains_ptr`/`border_chains_len`: nine little-endian f32 a chain: its class (0 inside, 1 crease, 2 tangent,
//! 3 undecided), its edges, its length, whether it closes (1) or not (0), the bend across it and on its left and right
//! (degrees; NaN for a side unknown), and how far the bend across may differ from each side's and agree. The info: the
//! count and length of each class, the edges left out, the seconds.
//!
//! Experimental: `regions()` reads the regions between the mesh's borders by merging (untessellator_core::merged).
//! `region_owner_ptr`/`region_owner_len`: each facet's region (u32, the regions numbered from 0 in the order of their least
//! facets); `region_stats_ptr`/`region_stats_len`: two little-endian f32 a region, its facets and its area;
//! `region_lines_ptr`/`region_lines_len`: seven f32 an edge drawn, its two ends and its kind (0 a crease between two
//! regions, bending past BEND_MAX; 1 a border at or under it; 2 a crease left inside a region). The info: the regions,
//! the length of each kind, and each junction between two regions as an array: the two regions, its length, the length at
//! or under BEND_MAX and over it, its median bend, the turning and the pattern against their allowances (null where they
//! tell nothing), the likeness across, what decided it (into `decided`), each side's facets and whether it shows its
//! turning (1, 0).
//!
//! Experimental: manual painting (manual.rs): `manual_open(tol, face)`, then `manual_explore(facet, explorer,
//! record)` for each facet clicked (`manual_ptr`/`manual_len`: its walk's facets), `manual_reset()`.
//! `meet(tol, reach)`: the curve two surfaces meet in (see meet.rs).
//!
//! The Edit state (edit.rs): the painting kept edited by hand (`edit_from_painting`), or the input painted by hand
//! from nothing (`edit_open(tol, face)`), each operation one step to undo (`edit_bucket`, `edit_brush` and
//! `edit_stroke_end`, `edit_remove`, `edit_retype`, `edit_clear`, `edit_discard`, `edit_undo`, `edit_redo`, and
//! `edit_remove_demoted`: the faces the solid built last demoted to facets unpainted; `edit_paint_rest`, the facets
//! no region holds painted by the NG loop, the regions there kept; `edit_patch` (`edit_extrusion`), a patch (a linear extrusion) made on
//! the space round a facet, which `edit_patch_space` gives without changing anything; the facets each changed in
//! `edit_ptr`/`edit_len`, the distances a patch's facets are coloured by in `edit_dist_ptr`/`edit_dist_len`; and a
//! patch region's guides, its U and V curves, set by `edit_patch_guides` from `edit_guides`'s buffer, the patch fitted
//! again to follow them, laid by them alone or not as `edit_patch_auto` says, and drawn by `edit_patch_drawn` as
//! `patch(group)` draws a group's), then
//! `edit_apply()`: the regions made a painting, its outputs set as
//! `paint` sets them and kept for its solid in place of the painting kept (`edit_close()`: nothing applied).
//!
//! `patch(group)`: a patch of the painting kept, its numbers and its net, grid and knot lines to draw (patches.rs).
//!
//! The debug build (the `steps` feature: pkg/untessellator_web_debug.wasm) adds `steps(..)`: the painting recorded
//! decision by decision for the page's debugger (see debug.rs).
//!
//! Exported by name, with plain numbers only, so no glue is needed: the page asks for an input buffer
//! (`input(len)`: where to write the file's bytes in the module's memory), writes the file there, calls
//! `paint(tol, face, flow)`, then reads each output by its pointer and length (`glb_ptr`/`glb_len`, `report_ptr`/
//! `report_len`, `info_ptr`/`info_len`); for its solid, `solid()` and `step_ptr`/`step_len`. Every buffer stays where
//! it is until the next call that changes it.
#![deny(unsafe_code)]

#[cfg(feature = "steps")]
pub mod debug;
pub mod edit;
pub mod gap;
pub mod manual;
pub mod meet;
pub mod patches;

use std::sync::{Mutex, MutexGuard, PoisonError};
use untessellator_core::mesh::{self, Mesh, Once};
use untessellator_core::pipeline::{self, BodyPainted, Flow, Options, Untessellated};
use untessellator_core::watch::{Progress, Watch};
use untessellator_core::{bends, borders, brep, merged, painting, plane_detection, waves};
use untessellator_export::{ctm, report, step, stl};
use untessellator_shapes::catalogue;

/// What the solid of a painting needs, kept from the painting (brep::build_watched takes them), and its face tolerance
/// for the borders against the surfaces (brep::conflicts_located).
pub struct Kept {
    mesh: Mesh,
    painted: painting::Painted,
    face_tol: untessellator_core::measurements::FaceTol,
    basis: Basis,
    /// Of bodies painted apart, the rest of the painting; none of a mesh painted whole.
    apart: Option<Apart>,
}

/// What a painting of bodies apart is besides its mesh and its groups (pipeline::Untessellated's): the bodies, each
/// with its own mesh (its solid is built of it), and what painting one of them anew lays its painting into: the
/// regions, the measurement and the settings.
pub struct Apart {
    bodies: Vec<BodyPainted>,
    regions: Vec<painting::Region>,
    deviation: untessellator_core::measurements::Deviation,
    settings: painting::Settings,
}

impl Kept {
    /// The painting kept as the flow made it, of bodies apart (none: the painting given back), with its face
    /// tolerance and its basis.
    #[allow(clippy::result_large_err, reason = "the painting given back whole")]
    fn into_flow(self) -> Result<(Untessellated, untessellator_core::measurements::FaceTol, Basis), Kept> {
        let Kept { mesh, painted, face_tol, basis, apart } = self;
        match apart {
            Some(Apart { bodies, regions, deviation, settings }) => {
                let no_chords = bodies.iter().all(|b| b.no_chords);
                Ok((Untessellated { mesh, settings, bends: None, no_chords, regions, painted, deviation, bodies }, face_tol, basis))
            }
            None => Err(Kept { mesh, painted, face_tol, basis, apart: None }),
        }
    }

    /// The bodies painted apart (none of a mesh painted whole).
    fn bodies(&self) -> &[BodyPainted] {
        self.apart.as_ref().map_or(&[], |a| &a.bodies)
    }
}

/// A painting of bodies apart kept again as it was (after one of its bodies could not be painted anew).
fn kept_again(u: Untessellated, face_tol: untessellator_core::measurements::FaceTol, basis: Basis) -> Kept {
    let Untessellated { mesh, settings, regions, painted, deviation, bodies, .. } = u;
    Kept { mesh, painted, face_tol, basis, apart: Some(Apart { bodies, regions, deviation, settings }) }
}

/// What a painting's info and report say besides its groups, kept with it to say them again of the same mesh painted
/// anew by hand (edit.rs): the tolerances as asked and found, the flow's steps (their JSON objects), and the memory the
/// painting took (the report's peak and quota).
#[derive(Clone, Debug, Default)]
pub struct Basis {
    tol_given: bool,
    face_tol: Option<f64>,
    face_floor: Option<f64>,
    from_bends: bool,
    steps: String,
    memory: (usize, Option<usize>),
    // the edges the seams given shut to the NG flow's walks (none given, or the classic flow: none)
    barriers: Option<usize>,
}

/// The buffers the page reads and writes.
struct State {
    input: Vec<u8>,
    // the seams the page drew, each edge as the two facets it lies between (seams()): barriers to the NG walks
    seams: Vec<u32>,
    glb: Vec<u8>,
    report: Vec<u8>,
    info: Vec<u8>,
    planes: Vec<u8>,
    triangles: Vec<u8>,
    /// The shape made last (`generate()`), a binary STL.
    stl: Vec<u8>,
    clouds: Vec<u8>,
    overlaps: Vec<u8>,
    sharing: Vec<u8>,
    // each facet's body, of bodies painted apart (u32; empty of a mesh painted whole)
    bodies: Vec<u8>,
    likeness: Vec<u8>,
    like_owner: Vec<u8>,
    like_outlines: Vec<u8>,
    border_lines: Vec<u8>,
    border_chains: Vec<u8>,
    wave_edges: Vec<u8>,
    region_owner: Vec<u8>,
    region_stats: Vec<u8>,
    region_lines: Vec<u8>,
    // the last manual walk's facets (manual.rs)
    manual: Vec<u8>,
    // the last painting, while it succeeded and no other was asked for, for its solid; the solid's STEP text
    kept: Option<Kept>,
    step: Vec<u8>,
    // where the painting kept goes wrong (faults()), what its solid is made of (solid()), where its mesh is no solid
    faults: Faults,
    solid: Solid,
    defects: Vec<u8>,
    // the gaps between the mesh's facets and the faces of the solid built last (gaps())
    gap_facets: Vec<u8>,
    gap_vectors: Vec<u8>,
    // the solid built from the surfaces of the painting kept (surfaces_solid(), experimental), its STEP text, and the
    // gaps between the mesh's facets and its faces (surfaces_gaps())
    surf: SurfSolid,
    surf_step: Vec<u8>,
    surf_gap_facets: Vec<u8>,
    surf_gap_vectors: Vec<u8>,
    // the painting kept edited by hand (edit.rs), the facets its last operation changed, and the distances of the
    // facets of the patch regions it said
    edit: Option<edit::Editor>,
    edit_changes: Vec<u8>,
    edit_dist: Vec<u8>,
    // a patch of the painting kept, as `patch(group)` gave it last (patches.rs)
    patch_control: Vec<u8>,
    patch_grid: Vec<u8>,
    patch_lines: Vec<u8>,
    // which painting is kept: counted up each time one is, so what was drawn from one is never taken for another's
    kept_serial: u64,
    // the guides of the painting kept's patches, by group (edit.rs: kept when an edit is applied, the regions' again
    // when it is opened), and the buffer the page writes a patch region's guides in (`edit_guides`)
    patch_guides: Vec<(usize, edit::Guides)>,
    edit_guides: Vec<u32>,
    // the buffer the page writes the regions of an operation on several in (`edit_list`)
    edit_list: Vec<u32>,
    // a painting saved to be made again (edit/save.rs): written by `save`, or by the page in `saved`'s buffer
    saved: Vec<u8>,
    // the debug build's recording (debug.rs)
    #[cfg(feature = "steps")]
    steps: Vec<u8>,
    #[cfg(feature = "steps")]
    step_lists: Vec<u8>,
    #[cfg(feature = "steps")]
    step_times: Vec<u8>,
}

static STATE: Mutex<State> = Mutex::new(State {
    input: Vec::new(),
    seams: Vec::new(),
    glb: Vec::new(),
    report: Vec::new(),
    info: Vec::new(),
    planes: Vec::new(),
    triangles: Vec::new(),
    stl: Vec::new(),
    clouds: Vec::new(),
    overlaps: Vec::new(),
    sharing: Vec::new(),
    bodies: Vec::new(),
    likeness: Vec::new(),
    like_owner: Vec::new(),
    like_outlines: Vec::new(),
    border_lines: Vec::new(),
    border_chains: Vec::new(),
    wave_edges: Vec::new(),
    region_owner: Vec::new(),
    region_stats: Vec::new(),
    region_lines: Vec::new(),
    manual: Vec::new(),
    kept: None,
    step: Vec::new(),
    faults: Faults { vertices: Vec::new(), corners: Vec::new(), pairs: Vec::new() },
    solid: Solid {
        edges: Vec::new(),
        vertices: Vec::new(),
        facets: Vec::new(),
        demotions: Vec::new(),
        gaps: gap::Basis::empty(),
        demoted: edit::Demoted::empty(),
    },
    defects: Vec::new(),
    gap_facets: Vec::new(),
    gap_vectors: Vec::new(),
    surf: SurfSolid {
        edges: Vec::new(),
        edge_info: Vec::new(),
        vertices: Vec::new(),
        gaps: gap::Basis::empty(),
        info: String::new(),
        built: false,
        serial: None,
    },
    surf_step: Vec::new(),
    surf_gap_facets: Vec::new(),
    surf_gap_vectors: Vec::new(),
    edit: None,
    edit_changes: Vec::new(),
    edit_dist: Vec::new(),
    patch_control: Vec::new(),
    patch_grid: Vec::new(),
    patch_lines: Vec::new(),
    kept_serial: 0,
    patch_guides: Vec::new(),
    edit_guides: Vec::new(),
    edit_list: Vec::new(),
    saved: Vec::new(),
    #[cfg(feature = "steps")]
    steps: Vec::new(),
    #[cfg(feature = "steps")]
    step_lists: Vec::new(),
    #[cfg(feature = "steps")]
    step_times: Vec::new(),
});

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

impl State {
    /// The painting kept let go, and every buffer drawn from it.
    fn forget(&mut self) {
        self.kept = None;
        self.edit = None;
        self.edit_changes = Vec::new();
        self.edit_dist = Vec::new();
        self.patch_control = Vec::new();
        self.patch_grid = Vec::new();
        self.patch_lines = Vec::new();
        self.step = Vec::new();
        self.faults = Faults::default();
        self.solid = Solid::default();
        self.defects = Vec::new();
        self.gap_facets = Vec::new();
        self.gap_vectors = Vec::new();
        self.patch_guides = Vec::new();
        self.edit_guides = Vec::new();
        self.edit_list = Vec::new();
        self.surf = SurfSolid::default();
        self.surf_step = Vec::new();
        self.surf_gap_facets = Vec::new();
        self.surf_gap_vectors = Vec::new();
    }
}

/// A buffer of `len` bytes for the input file: its address in the module's memory (the page writes the file there).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn input(len: usize) -> usize {
    let mut st = state();
    st.input = vec![0; len];
    st.input.as_mut_ptr() as usize
}

/// A buffer for the seams the page drew, `count` edges of the mesh, each as the two facets it lies between (two u32, the
/// painting's facet numbers): its address in the module's memory (the page writes them there). From then on they are
/// barriers no NG walk steps across (painting::Barriers): the NG flow's (`paint`; the debug build's recording) and the
/// bucket's (edit.rs). The classic flow reads none. 0 edges: none.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn seams(count: usize) -> usize {
    let mut st = state();
    st.seams = vec![0; count.saturating_mul(2)];
    st.seams.as_mut_ptr() as usize
}

/// The seams given (`seams`): each edge's two facets.
fn seam_pairs(st: &State) -> Vec<(usize, usize)> {
    st.seams.as_chunks::<2>().0.iter().map(|&[a, b]| (a as usize, b as usize)).collect()
}

/// The barriers the seam edges `pairs` make on `mesh` (none given: none).
fn barriers_of(mesh: &Mesh, pairs: &[(usize, usize)], watch: &Watch) -> Result<Option<painting::Barriers>, String> {
    if pairs.is_empty() {
        return Ok(None);
    }
    painting::Barriers::new(mesh, pairs, watch).map(Some).map_err(|e| e.to_string())
}

/// What the page asks of the flow: the tolerances, each where given, and the flow by its number (1: the NG flow; 2: the same,
/// its regions free to overlap, painting::ExplorerNg::overlap; else the classic). A solid of several bodies is painted body
/// by body (pipeline::Options::bodies).
fn asked(tol: Option<f64>, face: Option<f64>, flow: u32) -> Options<'static> {
    let settings = painting::Settings { face_tol: face, overlap: flow == 2, ..painting::Settings::default() };
    Options {
        tol,
        settings,
        solid: false,
        flow: if matches!(flow, 1 | 2) { Flow::Ng } else { Flow::Classic },
        barriers: None,
        bodies: true,
        builder: pipeline::Solid::Mesh,
    }
}

/// Paints the input: `tol` the point tolerance (mm; 0 or less: read from the mesh's bends, then the tolerance game),
/// `face` the face tolerance (mm; 0 or less: each chord's own sag, at least the floor read from the bends). 0 when
/// painted (glb, report and info set), 1 on an error (info: {"error": ...}). `flow`: 1 the NG flow, 2 the same with
/// regions that may overlap, else the classic (asked). The seams given (`seams`)
/// are barriers to the NG flow's walks (info: `barriers`, the edges they shut). The last painting kept for its solid is
/// let go first; this one is kept when it succeeds.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn paint(tol: f64, face: f64, flow: u32) -> u32 {
    let given = |x: f64| (x.is_finite() && x > 0.0).then_some(x);
    let (data, seams) = {
        let mut st = state();
        st.forget();
        (std::mem::take(&mut st.input), seam_pairs(&st))
    };
    let out = run_with(&data, &asked(given(tol), given(face), flow), &seams, Some(&page_clock), &page_tell);
    shown(&mut state(), out)
}

/// Paints one body of the painting kept anew ([`body_anew`]): `body` its place among the bodies (the report's `bodies`),
/// `tol`, `face` and `flow` as `paint` reads them, the tolerances the body's own (0 or less: read from the body). The
/// other bodies' paintings are kept as they are. 0 when painted: every output set as `paint` sets it, the painting kept
/// for its solid in place of the one before, and whatever was drawn from that one let go. 1 on an error (info:
/// {"error": ...}): refused (no painting kept, one painted whole, no such body, a tolerance the body cannot take), the
/// painting kept and its outputs stay as they were.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn paint_body(body: u32, tol: f64, face: f64, flow: u32) -> u32 {
    let given = |x: f64| (x.is_finite() && x > 0.0).then_some(x);
    let (kept, seams) = {
        let mut st = state();
        (st.kept.take(), seam_pairs(&st))
    };
    let refused = |st: &mut State, why: &str| {
        st.info = format!("{{\"error\":\"{}\"}}", esc(why)).into_bytes();
        1
    };
    let Some(kept) = kept else { return refused(&mut state(), "no painting kept: paint first") };
    match body_anew(kept, body as usize, &asked(given(tol), given(face), flow), &seams, Some(&page_clock), &page_tell) {
        Ok(out) => {
            let mut st = state();
            st.forget();
            shown(&mut st, Ok(out))
        }
        Err((why, Some(kept))) => {
            let mut st = state();
            st.kept = Some(kept);
            refused(&mut st, &why)
        }
        Err((why, None)) => {
            let mut st = state();
            st.forget();
            shown(&mut st, Err(why))
        }
    }
}

/// A painting's outputs set (`out`: the painting, kept for its solid; or why there is none, every output emptied): 0
/// when painted, 1 on an error (info: {"error": ...}). For `paint` and an edit applied (edit.rs).
fn shown(st: &mut State, out: Result<Output, String>) -> u32 {
    match out {
        Ok(Output { glb, report, info, clouds, overlaps, sharing, bodies, kept }) => {
            st.kept = Some(kept);
            st.kept_serial = st.kept_serial.wrapping_add(1);
            // the solid built last was another painting's: its gaps and its faces demoted are not this one's
            st.solid.gaps = gap::Basis::empty();
            st.solid.demoted = edit::Demoted::empty();
            st.glb = glb;
            st.clouds = clouds;
            st.overlaps = overlaps;
            st.sharing = sharing;
            st.bodies = bodies;
            st.report = report.into_bytes();
            st.info = info.into_bytes();
            0
        }
        Err(e) => {
            st.glb = Vec::new();
            st.clouds = Vec::new();
            st.overlaps = Vec::new();
            st.sharing = Vec::new();
            st.bodies = Vec::new();
            st.report = Vec::new();
            st.info = format!("{{\"error\":\"{}\"}}", esc(&e)).into_bytes();
            1
        }
    }
}

/// The share of the mesh's area the B-rep check may give up by default, in percent (`brep::CHECK_BUDGET`): what
/// `solid()` takes when the page has set none.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn check_budget() -> f64 {
    100.0 * brep::CHECK_BUDGET
}

/// The share of the mesh's area a B-rep check may give up, from `percent` (0 to 100); a value that is not a finite
/// number in that range is refused, not clamped.
pub fn budget_of(percent: f64) -> Result<f64, String> {
    if percent.is_finite() && (0.0..=100.0).contains(&percent) {
        Ok(percent / 100.0)
    } else {
        Err(format!("the B-rep check's budget is a share of the area from 0 to 100%, not {percent}"))
    }
}

/// The solid of the painting kept ([`solid_with`]), its STEP product named by the input buffer's bytes (UTF-8; empty
/// or not UTF-8: "part"), the B-rep check giving up at most `percent` of the mesh's area (0 to 100, [`budget_of`]): 0
/// when built (step and info set), 1 on an error (info: {"error": ...}; no painting kept, a budget out of range, or
/// the builder's reason the mesh is no solid).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn solid(percent: f64) -> u32 {
    let (name, kept) = {
        let mut st = state();
        (std::mem::take(&mut st.input), st.kept.take())
    };
    let out = match budget_of(percent) {
        Ok(budget) => solid_with(kept.as_ref(), &name, Some(&page_clock), budget),
        Err(why) => Err(Refused { why, defects: Vec::new() }),
    };
    let mut st = state();
    st.kept = kept;
    match out {
        Ok(Built { text, info, solid }) => {
            st.step = text.into_bytes();
            st.info = info.into_bytes();
            st.solid = solid;
            // built from the painting kept now (the same one put back above)
            st.solid.demoted.serial = Some(st.kept_serial);
            st.defects = Vec::new();
            0
        }
        Err(Refused { why, defects }) => {
            st.step = Vec::new();
            st.solid = Solid::default();
            st.defects = defects;
            st.info = format!("{{\"error\":\"{}\"}}", esc(&why)).into_bytes();
            1
        }
    }
}

/// The gaps between the facets of the painting kept and the faces of its solid, as `solid()` built it last
/// ([`gap::gaps_of`]): 0 when measured (`gap_facets`, `gap_vectors` and info set), 1 on an error (info: {"error":
/// ...}; no painting kept, or no solid built of it).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn gaps() -> u32 {
    let (kept, basis) = {
        let mut st = state();
        (st.kept.take(), std::mem::take(&mut st.solid.gaps))
    };
    let out = match kept.as_ref() {
        Some(k) => gap::gaps_of(&k.mesh, &basis),
        None => Err("no painting kept: paint first".into()),
    };
    let mut st = state();
    st.kept = kept;
    st.solid.gaps = basis;
    match out {
        Ok((facets, vectors, info)) => {
            st.gap_facets = facets;
            st.gap_vectors = vectors;
            st.info = info.into_bytes();
            0
        }
        Err(e) => {
            st.gap_facets = Vec::new();
            st.gap_vectors = Vec::new();
            st.info = format!("{{\"error\":\"{}\"}}", esc(&e)).into_bytes();
            1
        }
    }
}

/// The solid of the painting kept built from its surfaces alone ([`surfaces_solid_of`], experimental), its STEP product
/// named by the input buffer's bytes: 0 when built (surf_step, surf_edges, surf_edge_info, surf_vertices and info
/// set), 1 when not (info: {"error": ..., "at": where, or null}; no painting kept, or the build's refusal and its
/// place). Built once a painting kept: asked again, the same answer.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn surfaces_solid() -> u32 {
    let (name, kept, serial) = {
        let mut st = state();
        if st.kept.is_some() && st.surf.serial == Some(st.kept_serial) {
            st.input = Vec::new();
            st.info = st.surf.info.clone().into_bytes();
            return u32::from(!st.surf.built);
        }
        (std::mem::take(&mut st.input), st.kept.take(), st.kept_serial)
    };
    let out = surfaces_solid_of(kept.as_ref(), &name, Some(&page_clock));
    let mut st = state();
    let held = kept.is_some();
    st.kept = kept;
    st.surf_gap_facets = Vec::new();
    st.surf_gap_vectors = Vec::new();
    let code = match out {
        Ok((text, solid)) => {
            st.surf_step = text.into_bytes();
            st.surf = solid;
            0
        }
        Err(info) => {
            st.surf_step = Vec::new();
            st.surf = SurfSolid { info, ..SurfSolid::default() };
            1
        }
    };
    // the answer kept for the painting it was asked of (none kept: asked again, asked anew)
    st.surf.serial = held.then_some(serial);
    st.info = st.surf.info.clone().into_bytes();
    code
}

/// The gaps between the facets of the painting kept and the faces of its solid built from the surfaces, as
/// `surfaces_solid()` built it ([`gap::gaps_of`]): 0 when measured (surf_gap_facets, surf_gap_vectors and info set, as
/// `gaps()` sets its own), 1 on an error (info: {"error": ...}; no painting kept, or no such solid built of it).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn surfaces_gaps() -> u32 {
    let (kept, basis, built) = {
        let mut st = state();
        let built = st.surf.built && st.surf.serial == Some(st.kept_serial);
        (st.kept.take(), std::mem::take(&mut st.surf.gaps), built)
    };
    let out = match kept.as_ref() {
        Some(_) if !built => Err("no solid built from the surfaces of this painting".into()),
        Some(k) => gap::gaps_of(&k.mesh, &basis),
        None => Err("no painting kept: paint first".into()),
    };
    let mut st = state();
    st.kept = kept;
    st.surf.gaps = basis;
    match out {
        Ok((facets, vectors, info)) => {
            st.surf_gap_facets = facets;
            st.surf_gap_vectors = vectors;
            st.info = info.into_bytes();
            0
        }
        Err(e) => {
            st.surf_gap_facets = Vec::new();
            st.surf_gap_vectors = Vec::new();
            st.info = format!("{{\"error\":\"{}\"}}", esc(&e)).into_bytes();
            1
        }
    }
}

/// Where the painting kept goes wrong ([`faults_of`]): 0 when judged (faults' buffers and info set), 1 on an error
/// (info: {"error": ...}; no painting kept).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn faults() -> u32 {
    let kept = state().kept.take();
    let out = faults_of(kept.as_ref());
    let mut st = state();
    st.kept = kept;
    match out {
        Ok((faults, info)) => {
            st.faults = faults;
            st.info = info.into_bytes();
            0
        }
        Err(e) => {
            st.faults = Faults::default();
            st.info = format!("{{\"error\":\"{}\"}}", esc(&e)).into_bytes();
            1
        }
    }
}

/// The input's facets for the preview ([`triangles_of`]): 0 when read (triangles set; info {"facets": n, "repeated": the
/// facets left out}), 1 on an error (info: {"error": ...}).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn triangles() -> u32 {
    let data = std::mem::take(&mut state().input);
    let out = triangles_of(&data);
    let mut st = state();
    match out {
        Ok(once) => {
            st.info = format!("{{\"facets\":{},\"repeated\":{}}}", once.positions.len() / 9, once.repeated).into_bytes();
            st.triangles = once.positions.iter().flat_map(|&x| (x as f32).to_le_bytes()).collect();
            0
        }
        Err(e) => {
            st.triangles = Vec::new();
            st.info = format!("{{\"error\":\"{}\"}}", esc(&e)).into_bytes();
            1
        }
    }
}

/// Experimental: the plane detection alone on the input (`tol` the point tolerance, mm; 0 or less: the bends'). 0 when
/// detected (planes and info set), 1 on an error (info: {"error": ...}).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn planes(tol: f64) -> u32 {
    let given = (tol.is_finite() && tol > 0.0).then_some(tol);
    let data = std::mem::take(&mut state().input);
    let out = detect_planes(&data, given, Some(&page_clock));
    let mut st = state();
    match out {
        Ok((owner, info)) => {
            st.planes = owner.iter().flat_map(|o| o.to_le_bytes()).collect();
            st.info = info.into_bytes();
            0
        }
        Err(e) => {
            st.planes = Vec::new();
            st.info = format!("{{\"error\":\"{}\"}}", esc(&e)).into_bytes();
            1
        }
    }
}

/// Experimental: the input's facets grouped by likeness ([`likeness_of`]): 0 when read (likeness, like_owner, like_outlines
/// and info set), 1 on an error (info: {"error": ...}).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn likeness() -> u32 {
    let data = std::mem::take(&mut state().input);
    let out = mesh_of(&data).and_then(|mesh| likeness_of(&mesh));
    let u32s = |v: &[usize]| v.iter().flat_map(|&x| u32::try_from(x).unwrap_or(u32::MAX).to_le_bytes()).collect();
    let mut st = state();
    match out {
        Ok((sides, like, info)) => {
            st.likeness = sides.iter().flatten().flat_map(|s| s.to_le_bytes()).collect();
            st.like_owner = u32s(&like.owner);
            st.like_outlines = u32s(&like.outlines);
            st.info = info.into_bytes();
            0
        }
        Err(e) => {
            st.likeness = Vec::new();
            st.like_owner = Vec::new();
            st.like_outlines = Vec::new();
            st.info = format!("{{\"error\":\"{}\"}}", esc(&e)).into_bytes();
            1
        }
    }
}

/// Experimental: the input's borders ([`borders_of`]): 0 when read (border_lines, border_chains and info set), 1 on an
/// error (info: {"error": ...}).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn borders() -> u32 {
    let data = std::mem::take(&mut state().input);
    let out = mesh_of(&data).and_then(|mesh| borders_of(&mesh, Some(&page_clock)));
    let bytes = |v: &[f32]| v.iter().flat_map(|x| x.to_le_bytes()).collect();
    let mut st = state();
    match out {
        Ok((lines, chains, info)) => {
            st.border_lines = bytes(&lines);
            st.border_chains = bytes(&chains);
            st.info = info.into_bytes();
            0
        }
        Err(e) => {
            st.border_lines = Vec::new();
            st.border_chains = Vec::new();
            st.info = format!("{{\"error\":\"{}\"}}", esc(&e)).into_bytes();
            1
        }
    }
}

/// Experimental: where fronts from every facet of the input were stopped ([`fronts_of`]): 0 when read (wave_edges and info set), 1 on
/// an error (info: {"error": ...}).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn fronts() -> u32 {
    let data = std::mem::take(&mut state().input);
    let out = mesh_of(&data).and_then(|mesh| fronts_of(&mesh));
    let mut st = state();
    let (edges, info, failed) = match out {
        Ok(edges) => {
            let n = edges.len() / 8;
            (edges, format!("{{\"edges\":{n}}}"), 0)
        }
        Err(e) => (Vec::new(), format!("{{\"error\":\"{}\"}}", esc(&e)), 1),
    };
    st.wave_edges = edges.iter().flat_map(|x| x.to_le_bytes()).collect();
    st.info = info.into_bytes();
    failed
}

/// Experimental: the input's borders read by fronts ([`waves_of`]): 0 when read (wave_edges and info set), 1 on an error
/// (info: {"error": ...}).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn waves() -> u32 {
    let data = std::mem::take(&mut state().input);
    let out = mesh_of(&data).and_then(|mesh| waves_of(&mesh));
    let mut st = state();
    match out {
        Ok((edges, info)) => {
            st.wave_edges = edges.iter().flat_map(|x| x.to_le_bytes()).collect();
            st.info = info.into_bytes();
            0
        }
        Err(e) => {
            st.wave_edges = Vec::new();
            st.info = format!("{{\"error\":\"{}\"}}", esc(&e)).into_bytes();
            1
        }
    }
}

/// Experimental: the regions between the input's borders ([`regions_of`]): 0 when read (region_owner, region_stats,
/// region_lines and info set), 1 on an error (info: {"error": ...}).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn regions() -> u32 {
    let data = std::mem::take(&mut state().input);
    let out = mesh_of(&data).and_then(|mesh| regions_of(&mesh, Some(&page_clock)));
    let floats = |v: &[f32]| v.iter().flat_map(|x| x.to_le_bytes()).collect();
    let mut st = state();
    match out {
        Ok((owner, stats, lines, info)) => {
            st.region_owner = owner.iter().flat_map(|x| x.to_le_bytes()).collect();
            st.region_stats = floats(&stats);
            st.region_lines = floats(&lines);
            st.info = info.into_bytes();
            0
        }
        Err(e) => {
            st.region_owner = Vec::new();
            st.region_stats = Vec::new();
            st.region_lines = Vec::new();
            st.info = format!("{{\"error\":\"{}\"}}", esc(&e)).into_bytes();
            1
        }
    }
}

/// Experimental: the catalogue of the shapes the page can make (untessellator_shapes::catalogue), as the info (JSON).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn shapes() {
    state().info = catalogue::json().into_bytes();
}

/// Experimental: shape `shape` of the catalogue made from the input, its numbers (little-endian f64: its parameters',
/// then the changes'): 0 when made (stl set; info {"facets": n}), 1 on an error (info: {"error": ...}).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn generate(shape: usize) -> u32 {
    let data = std::mem::take(&mut state().input);
    let values: Vec<f64> = data.as_chunks::<8>().0.iter().map(|b| f64::from_le_bytes(*b)).collect();
    let out = catalogue::made(shape, &values);
    let mut st = state();
    match out {
        Ok(soup) => {
            st.info = format!("{{\"facets\":{}}}", soup.count()).into_bytes();
            st.stl = soup.stl();
            0
        }
        Err(e) => {
            st.stl = Vec::new();
            st.info = format!("{{\"error\":\"{}\"}}", esc(&e)).into_bytes();
            1
        }
    }
}

macro_rules! getters {
    ($($ptr:ident, $len:ident, $($field:ident).+;)*) => {$(
        #[doc = concat!("The address of the last painting's ", stringify!($($field).+), ".")]
        #[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $ptr() -> usize {
            state().$($field).+.as_ptr() as usize
        }
        #[doc = concat!("The length (bytes) of the last painting's ", stringify!($($field).+), ".")]
        #[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $len() -> usize {
            state().$($field).+.len()
        }
    )*};
}
getters! {
    glb_ptr, glb_len, glb;
    report_ptr, report_len, report;
    info_ptr, info_len, info;
    planes_ptr, planes_len, planes;
    triangles_ptr, triangles_len, triangles;
    stl_ptr, stl_len, stl;
    clouds_ptr, clouds_len, clouds;
    overlaps_ptr, overlaps_len, overlaps;
    sharing_ptr, sharing_len, sharing;
    bodies_ptr, bodies_len, bodies;
    likeness_ptr, likeness_len, likeness;
    like_owner_ptr, like_owner_len, like_owner;
    like_outlines_ptr, like_outlines_len, like_outlines;
    border_lines_ptr, border_lines_len, border_lines;
    border_chains_ptr, border_chains_len, border_chains;
    wave_edges_ptr, wave_edges_len, wave_edges;
    region_owner_ptr, region_owner_len, region_owner;
    region_stats_ptr, region_stats_len, region_stats;
    region_lines_ptr, region_lines_len, region_lines;
    manual_ptr, manual_len, manual;
    edit_ptr, edit_len, edit_changes;
    edit_dist_ptr, edit_dist_len, edit_dist;
    patch_control_ptr, patch_control_len, patch_control;
    patch_grid_ptr, patch_grid_len, patch_grid;
    patch_lines_ptr, patch_lines_len, patch_lines;
    step_ptr, step_len, step;
    saved_ptr, saved_len, saved;
    defects_ptr, defects_len, defects;
    gap_facets_ptr, gap_facets_len, gap_facets;
    gap_vectors_ptr, gap_vectors_len, gap_vectors;
}
getters! {
    fault_vertices_ptr, fault_vertices_len, faults.vertices;
    fault_corners_ptr, fault_corners_len, faults.corners;
    fault_pairs_ptr, fault_pairs_len, faults.pairs;
    solid_edges_ptr, solid_edges_len, solid.edges;
    solid_vertices_ptr, solid_vertices_len, solid.vertices;
    solid_facets_ptr, solid_facets_len, solid.facets;
    solid_demotions_ptr, solid_demotions_len, solid.demotions;
    surf_step_ptr, surf_step_len, surf_step;
    surf_edges_ptr, surf_edges_len, surf.edges;
    surf_edge_info_ptr, surf_edge_info_len, surf.edge_info;
    surf_vertices_ptr, surf_vertices_len, surf.vertices;
    surf_gap_facets_ptr, surf_gap_facets_len, surf_gap_facets;
    surf_gap_vectors_ptr, surf_gap_vectors_len, surf_gap_vectors;
}
// the debug build's recording (debug.rs)
#[cfg(feature = "steps")]
getters! {
    steps_ptr, steps_len, steps;
    step_lists_ptr, step_lists_len, step_lists;
    step_times_ptr, step_times_len, step_times;
}

/// The plane detection alone (PD) on the file's bytes, on every facet but the degenerate, at the tolerance given (mm),
/// else the one read from the mesh's bends (no tolerance game: it paints): each facet's plane (u32::MAX: none), and
/// the info (JSON: the tolerance, the planes found, the facets they hold, the seconds by `clock`, each plane's facets
/// and normal, the largest first).
pub fn detect_planes(data: &[u8], tol: Option<f64>, clock: Option<&(dyn Fn() -> f64 + Sync)>) -> Result<(Vec<u32>, String), String> {
    planes_on(mesh_of(data)?, tol, clock).map(|(_, _, owner, info)| (owner, info))
}

/// The facets of the file's bytes (STL or OpenCTM) as the painting numbers them: each one's three corners, nine numbers,
/// in the file's order, those that repeat another left out ([`mesh::once`]).
pub fn triangles_of(data: &[u8]) -> Result<Once, String> {
    mesh::once(corners_of(data)?, &Watch::none()).map_err(|e| e.to_string())
}

/// Every facet of the file's bytes, its repeats too.
fn corners_of(data: &[u8]) -> Result<Vec<f64>, String> {
    let positions = if ctm::is_ctm(data) { ctm::parse(data)? } else { stl::parse(data)? };
    if positions.is_empty() {
        return Err("no facets in the file".into());
    }
    Ok(positions)
}

/// The mesh of the file's bytes (STL or OpenCTM).
fn mesh_of(data: &[u8]) -> Result<Mesh, String> {
    Mesh::new_watched(corners_of(data)?, &Watch::none()).map_err(|e| e.to_string())
}

/// How alike each facet of `mesh` is to the one across each of its sides (NaN where none is), the facets grouped by it as the
/// NG flow groups them (painting::likeness), and the info (JSON: the facets, the pairs side by side, the least likeness and
/// roughness that count, each group's facets, likeness, roughness and value, each perimeter's group, sides and value).
fn likeness_of(mesh: &Mesh) -> Result<(Vec<[f32; 3]>, painting::Likeness, String), String> {
    let watch = Watch::none();
    let sides: Vec<[f32; 3]> = painting::across(mesh, &watch).iter().map(|s| s.map(|side| side.map_or(f32::NAN, |a| a.alike as f32))).collect();
    let like = painting::likeness(mesh, &watch).map_err(|e| e.to_string())?;
    // each pair is met from both its facets
    let met = sides.iter().flatten().filter(|s| !s.is_nan()).count();
    let groups: Vec<String> = like.groups.iter().map(|g| format!("[{},{:.4},{:.4},{:.6}]", g.facets, g.alike, g.rough, g.value())).collect();
    let perimeters: Vec<String> =
        like.perimeters.iter().map(|p| format!("[{},{},{:.6}]", p.group, p.sides, like.groups[p.group].value_at(p.rough))).collect();
    let info = format!(
        "{{\"facets\":{},\"pairs\":{},\"least\":{},\"roughLeast\":{},\"groups\":[{}],\"perimeters\":[{}]}}",
        mesh.count,
        met / 2,
        painting::LIKE_LEAST,
        painting::ROUGH_LEAST,
        groups.join(","),
        perimeters.join(",")
    );
    Ok((sides, like, info))
}

/// The borders of `mesh` (untessellator_core::borders::find), for the page: every chain's edges (six f32 each, its two ends,
/// one chain's after the other), each chain's nine numbers (see the module), and the info (JSON: the chains, edges and
/// length of each class, the edges left out, the seconds by `clock`).
pub fn borders_of(mesh: &Mesh, clock: Option<&(dyn Fn() -> f64 + Sync)>) -> Result<(Vec<f32>, Vec<f32>, String), String> {
    let started = clock.map(|c| c());
    let found = borders::find(mesh, &Watch::none()).map_err(|e| e.to_string())?;
    let seconds = clock.zip(started).map(|(c, t0)| c() - t0);
    let mut lines = Vec::with_capacity(6 * found.edges.len());
    let mut chains = Vec::with_capacity(9 * found.chains.len());
    let mut tally = [(0usize, 0usize, 0.0f64); 4];
    for c in &found.chains {
        let class = borders::Class::ALL.iter().position(|&k| k == c.class).unwrap_or(3);
        for &e in &c.edges {
            let Some(edge) = found.edges.get(e) else { continue };
            lines.extend(edge.ends.iter().flatten().map(|&x| x as f32));
        }
        let side = |s: Option<f64>| s.map_or(f32::NAN, |x| x as f32);
        chains.extend([
            class as f32,
            c.edges.len() as f32,
            c.length as f32,
            f32::from(u8::from(c.closed)),
            c.across as f32,
            side(c.sides[0]),
            side(c.sides[1]),
            c.allowance[0] as f32,
            c.allowance[1] as f32,
        ]);
        tally[class].0 += 1;
        tally[class].1 += c.edges.len();
        tally[class].2 += c.length;
    }
    let classes: Vec<String> = borders::Class::ALL
        .iter()
        .zip(&tally)
        .map(|(k, (n, edges, length))| format!("{{\"name\":\"{}\",\"chains\":{n},\"edges\":{edges},\"length\":{length:.6}}}", k.name()))
        .collect();
    let info = format!(
        "{{\"facets\":{},\"edges\":{},\"chains\":{},\"open\":{},\"shared\":{},\"degenerate\":{},\"turnMost\":{},\"creaseLimit\":{},\"seconds\":{},\"classes\":[{}]}}",
        mesh.count,
        found.edges.len(),
        found.chains.len(),
        found.open,
        found.shared,
        found.degenerate,
        borders::TURN_MOST,
        painting::BEND_MAX,
        seconds.map_or("null".into(), |s| format!("{s:.4}")),
        classes.join(",")
    );
    Ok((lines, chains, info))
}

/// Where the fronts from every facet of `mesh` were stopped (untessellator_core::waves, a round more than
/// [`waves_of`]), for the seams the Barriers state suggests: eight f32 an edge (its two ends; its class, as [`waves_of`]'s; its score, 0 where nothing told).
pub fn fronts_of(mesh: &Mesh) -> Result<Vec<f32>, String> {
    let set = waves::Settings { rounds: 3, ..Default::default() };
    let found = waves::find_with(mesh, &set, &Watch::none()).map_err(|e| e.to_string())?;
    let class = |c: waves::Class| match c {
        waves::Class::Inside => 0.0,
        waves::Class::Crease => 1.0,
        waves::Class::Stopped => 2.0,
        waves::Class::Untold => 3.0,
    };
    Ok(found
        .edges
        .iter()
        .flat_map(|e| e.ends.iter().flatten().map(|&x| x as f32).chain([class(e.class), e.score.unwrap_or(0.0) as f32]).collect::<Vec<_>>())
        .collect())
}

/// The borders of `mesh` read by fronts (untessellator_core::waves::find), for the page: fifteen f32 an edge (its two
/// ends; its class: 0 inside, 1 a crease, 2 the fronts stopped, 3 untold; its bend; the fronts' weight arriving and
/// stopped on one side, then on the other; its score, NaN where nothing told; the angle neither side explains and how far
/// it may be off, NaN where not known) and the info (JSON: the facets, the fronts, the edges and length of each class).
pub fn waves_of(mesh: &Mesh) -> Result<(Vec<f32>, String), String> {
    let found = waves::find(mesh, &Watch::none()).map_err(|e| e.to_string())?;
    let mut out = Vec::with_capacity(15 * found.edges.len());
    let mut tally = [(0usize, 0.0f64); 4];
    for e in &found.edges {
        let class = match e.class {
            waves::Class::Inside => 0,
            waves::Class::Crease => 1,
            waves::Class::Stopped => 2,
            waves::Class::Untold => 3,
        };
        out.extend(e.ends.iter().flatten().map(|&x| x as f32));
        out.extend([class as f32, e.bend as f32]);
        out.extend([e.arrived[0], e.stopped[0], e.arrived[1], e.stopped[1], e.score.unwrap_or(f64::NAN)].map(|x| x as f32));
        out.extend(e.angle.unwrap_or([f64::NAN; 2]).map(|x| x as f32));
        tally[class].0 += 1;
        tally[class].1 += e.length;
    }
    let classes: Vec<String> = tally.iter().map(|(n, length)| format!("{{\"edges\":{n},\"length\":{length:.6}}}")).collect();
    Ok((out, format!("{{\"facets\":{},\"fronts\":{},\"classes\":[{}]}}", mesh.count, found.fronts, classes.join(","))))
}

/// The regions of `mesh` read by merging (untessellator_core::merged::regions), for the page: each facet's region (numbered
/// from 0 in the order of their least facets), each region's facets and area, the edges drawn (seven f32 each: the two
/// ends, the kind: 0 a crease between regions, 1 a border at or under BEND_MAX, 2 a crease inside a region) and the
/// info (JSON: see the module).
#[allow(clippy::type_complexity, reason = "the owners, the regions' numbers, the lines and the info")]
pub fn regions_of(mesh: &Mesh, clock: Option<&(dyn Fn() -> f64 + Sync)>) -> Result<(Vec<u32>, Vec<f32>, Vec<f32>, String), String> {
    let started = clock.map(|c| c());
    let found = merged::regions(mesh, &Watch::none()).map_err(|e| e.to_string())?;
    let seconds = clock.zip(started).map(|(c, t0)| c() - t0);
    // the regions numbered from 0 by their least facets (a region's own number)
    let mut ids: Vec<u32> = found.region.clone();
    ids.sort_unstable();
    ids.dedup();
    let index = |g: u32| ids.binary_search(&g).map_or(u32::MAX, |i| i as u32);
    let owner: Vec<u32> = found.region.iter().map(|&g| index(g)).collect();
    let mut stats = vec![0.0f32; 2 * ids.len()];
    for (f, &k) in owner.iter().enumerate() {
        if let Some(s) = stats.get_mut(2 * k as usize..2 * k as usize + 2) {
            s[0] += 1.0;
            s[1] += mesh.areas.get(f).copied().unwrap_or(0.0) as f32;
        }
    }
    let mut lines = Vec::new();
    let mut length = [0.0f64; 3];
    for e in &found.edges {
        let [f, g] = e.facets;
        let between = found.region.get(f) != found.region.get(g);
        let kind = match (between, e.bend.abs() > painting::BEND_MAX, e.crease_inside) {
            (true, true, _) => 0,
            (true, false, _) => 1,
            (false, _, true) => 2,
            _ => continue,
        };
        lines.extend(e.ends.iter().flatten().map(|&x| x as f32));
        lines.push(kind as f32);
        length[kind] += e.length;
    }
    let opt = |x: Option<f64>| x.filter(|v| v.is_finite()).map_or("null".to_string(), |v| format!("{v:.4}"));
    let junctions: Vec<String> = found
        .junctions
        .iter()
        .map(|j| {
            let decided = merged::Decided::ALL.iter().position(|&d| d == j.decided).unwrap_or(0);
            format!(
                "[{},{},{:.6},{:.6},{:.6},{:.4},{},{},{:.4},{decided},{},{},{},{}]",
                index(j.regions[0]),
                index(j.regions[1]),
                j.length,
                j.under,
                j.crease,
                if j.bend.is_finite() { j.bend } else { 0.0 },
                opt(j.turning),
                opt(j.pattern),
                if j.likeness.is_finite() { j.likeness } else { 0.0 },
                j.facets[0],
                j.facets[1],
                u8::from(j.shaped[0]),
                u8::from(j.shaped[1])
            )
        })
        .collect();
    let decided: Vec<String> = merged::Decided::ALL.iter().map(|d| format!("\"{}\"", d.name())).collect();
    let info = format!(
        "{{\"facets\":{},\"regions\":{},\"atoms\":{},\"rounds\":{},\"merges\":{},\"bendMax\":{},\"likeLeast\":{},\"length\":[{:.6},{:.6},{:.6}],\"seconds\":{},\"decided\":[{}],\"junctions\":[{}]}}",
        mesh.count,
        found.count,
        found.atoms,
        found.rounds,
        found.merges,
        painting::BEND_MAX,
        painting::LIKE_LEAST,
        length[0],
        length[1],
        length[2],
        seconds.map_or("null".into(), |s| format!("{s:.4}")),
        decided.join(","),
        junctions.join(",")
    );
    Ok((owner, stats, lines, info))
}

/// [`detect_planes`] on `mesh`: the mesh at its tolerance, the planes (the largest first), each facet's plane, the info.
#[allow(clippy::type_complexity, reason = "the mesh, its planes, each facet's plane and the info, for the two callers")]
fn planes_on(
    mut mesh: Mesh,
    tol: Option<f64>,
    clock: Option<&(dyn Fn() -> f64 + Sync)>,
) -> Result<(Mesh, Vec<plane_detection::Plane>, Vec<u32>, String), String> {
    let watch = Watch::none();
    let started = clock.map(|c| c());
    let mut from_bends = false;
    match tol {
        Some(t) => mesh.set_tolerance(t)?,
        None => {
            if let (_, Some((point, _))) = bends::auto_tolerances(&mesh, &watch).map_err(|e| e.to_string())? {
                mesh.set_tolerance(point)?;
                from_bends = true;
            }
        }
    }
    let read = clock.zip(started).map(|(c, t0)| c() - t0);
    let free: Vec<usize> = (0..mesh.count).filter(|&t| !mesh.degenerate[t]).collect();
    let t1 = clock.map(|c| c());
    let mut found = plane_detection::planes(&mesh, &free, &plane_detection::Settings::default(), &watch).map_err(|e| e.to_string())?;
    let detection = clock.zip(t1).map(|(c, t0)| c() - t0);
    found.sort_by_key(|p| std::cmp::Reverse(p.facets.len()));
    let mut owner = vec![u32::MAX; mesh.count];
    for (i, p) in found.iter().enumerate() {
        for &f in &p.facets {
            if let Some(o) = owner.get_mut(f) {
                *o = u32::try_from(i).unwrap_or(u32::MAX);
            }
        }
    }
    let num = |x: Option<f64>| x.filter(|v| v.is_finite()).map_or("null".to_string(), |v| format!("{v:e}"));
    let held: usize = found.iter().map(|p| p.facets.len()).sum();
    let list: Vec<String> = found
        .iter()
        .map(|p| {
            format!("{{\"facets\":{},\"normal\":[{},{},{}]}}", p.facets.len(), num(Some(p.normal[0])), num(Some(p.normal[1])), num(Some(p.normal[2])))
        })
        .collect();
    let info = format!(
        "{{\"triangles\":{},\"tol\":{},\"tolRel\":{},\"tolGiven\":{},\"fromBends\":{from_bends},\"planes\":{},\"held\":{held},\"free\":{},\"tolSeconds\":{},\"seconds\":{},\"list\":[{}]}}",
        mesh.count,
        num(Some(mesh.exact())),
        num(Some(mesh.on_rel)),
        tol.is_some(),
        found.len(),
        free.len(),
        num(read),
        num(detection),
        list.join(",")
    );
    Ok((mesh, found, owner, info))
}

/// The page's clock: `env.now`, seconds from any start (the worker gives performance.now() / 1000).
#[cfg(target_arch = "wasm32")]
fn page_clock() -> f64 {
    #[allow(unsafe_code, reason = "the page's clock: an import declared, taking nothing and returning a number")]
    #[link(wasm_import_module = "env")]
    unsafe extern "C" {
        fn now() -> f64;
    }
    #[allow(unsafe_code, reason = "the page's clock, an import taking nothing and returning a number")]
    unsafe {
        now()
    }
}

/// Tells the page an event (JSON): `env.tell(ptr, len)`, the text where it is in the module's memory.
#[cfg(target_arch = "wasm32")]
fn page_tell(event: &str) {
    #[allow(unsafe_code, reason = "the page's progress: an import declared, taking an address and a length")]
    #[link(wasm_import_module = "env")]
    unsafe extern "C" {
        fn tell(ptr: *const u8, len: usize);
    }
    #[allow(unsafe_code, reason = "the page's progress: the text stays alive and unchanged for the call; the page only reads it")]
    unsafe {
        tell(event.as_ptr(), event.len())
    }
}

/// No page natively (the tests): told nothing.
#[cfg(not(target_arch = "wasm32"))]
fn page_tell(_event: &str) {}

/// No page natively (the tests): no time.
#[cfg(not(target_arch = "wasm32"))]
fn page_clock() -> f64 {
    0.0
}

/// The core's flow on the file's bytes: the glTF binary, the report, and the info (JSON: the tolerances used, and each
/// step with what it did and its seconds by `clock` when given). `tell` is given each event as it happens (JSON, with
/// `"t"` what it is): `begun` (a step: `n`, `name`), `step` (one ended: `n`, `name`, `said`, `s`), `note` (`said`),
/// `done` (`stage`, `done` of `total`: at most once per thousandth).
/// The file's bytes painted under `watch` (its recorder, its clock; the debug build), the edges `seams` barriers to the
/// NG flow's walks, nothing kept but the facets' count: what the recorder recorded is the output.
#[cfg_attr(not(feature = "steps"), allow(dead_code, reason = "the debug build's (the steps feature)"))]
fn run_with_watch(data: &[u8], options: &Options, seams: &[(usize, usize)], watch: &Watch) -> Result<usize, String> {
    let positions = if ctm::is_ctm(data) { ctm::parse(data)? } else { stl::parse(data)? };
    if positions.is_empty() {
        return Err("no facets in the file".into());
    }
    let mesh = Mesh::new_watched(positions, watch).map_err(|e| e.to_string())?;
    let count = mesh.count;
    let barriers = barriers_of(&mesh, seams, watch)?;
    pipeline::untessellate(mesh, &Options { barriers: barriers.as_ref(), ..*options }, watch).map_err(|e| e.to_string())?;
    Ok(count)
}

/// What a painting gives the page.
pub struct Output {
    glb: Vec<u8>,
    report: String,
    info: String,
    clouds: Vec<u8>,
    overlaps: Vec<u8>,
    sharing: Vec<u8>,
    // each facet's body, of bodies painted apart (u32; empty of a mesh painted whole)
    bodies: Vec<u8>,
    // what the solid needs, kept for it
    kept: Kept,
}

/// What the flow tells while it runs, passed on to the page as it happens (JSON events, see [`run`]), and each step
/// ended kept for the info.
#[derive(Default)]
struct Telling {
    steps: Mutex<Vec<String>>,
    shown: Mutex<Option<(String, usize)>>,
}

impl Telling {
    fn heard(&self, p: Progress<'_>, tell: &(dyn Fn(&str) + Sync)) {
        match p {
            Progress::Begun { number, name } => tell(&format!("{{\"t\":\"begun\",\"n\":\"{}\",\"name\":\"{}\"}}", esc(number), esc(name))),
            Progress::Step(s) => {
                let secs = s.seconds.filter(|t| t.is_finite()).map_or("null".to_string(), |t| format!("{t:e}"));
                let step = format!("\"n\":\"{}\",\"name\":\"{}\",\"said\":\"{}\",\"s\":{secs}", esc(s.number), esc(s.name), esc(s.said));
                tell(&format!("{{\"t\":\"step\",{step}}}"));
                self.steps.lock().unwrap_or_else(PoisonError::into_inner).push(format!("{{{step}}}"));
            }
            Progress::Note(note) => tell(&format!("{{\"t\":\"note\",\"said\":\"{}\"}}", esc(note))),
            Progress::Done { stage, done, total } => {
                // at most once per thousandth of each stage
                let stage = format!("{stage:?}").to_lowercase();
                let mille = done.saturating_mul(1000) / total.max(1);
                let mut shown = self.shown.lock().unwrap_or_else(PoisonError::into_inner);
                if shown.as_ref() != Some(&(stage.clone(), mille)) {
                    tell(&format!("{{\"t\":\"done\",\"stage\":\"{stage}\",\"done\":{done},\"total\":{total}}}"));
                    *shown = Some((stage, mille));
                }
            }
        }
    }

    /// The steps ended, as the info lists them.
    fn steps(&self) -> String {
        self.steps.lock().unwrap_or_else(PoisonError::into_inner).join(",")
    }
}

pub fn run(data: &[u8], options: &Options, clock: Option<&(dyn Fn() -> f64 + Sync)>, tell: &(dyn Fn(&str) + Sync)) -> Result<Output, String> {
    run_with(data, options, &[], clock, tell)
}

/// [`run`], the edges `seams` (each the two facets it lies between, numbered as [`triangles_of`] gives them) barriers to
/// the NG flow's walks.
pub fn run_with(
    data: &[u8],
    options: &Options,
    seams: &[(usize, usize)],
    clock: Option<&(dyn Fn() -> f64 + Sync)>,
    tell: &(dyn Fn(&str) + Sync),
) -> Result<Output, String> {
    let positions = if ctm::is_ctm(data) { ctm::parse(data)? } else { stl::parse(data)? };
    if positions.is_empty() {
        return Err("no facets in the file".into());
    }
    // each step of the flow, as it ends: a JSON object for the info; and every event told to the page as it happens
    let telling = Telling::default();
    let told = |p: Progress<'_>| telling.heard(p, tell);
    let never = || false;
    let watch = Watch::new(&never, &told);
    let watch = match clock {
        Some(c) => watch.with_clock(c),
        None => watch,
    };
    let mesh = Mesh::new_watched(positions, &watch).map_err(|e| e.to_string())?;
    let barriers = barriers_of(&mesh, seams, &watch)?;
    // the classic flow reads none
    let shut = barriers.as_ref().filter(|_| options.flow == Flow::Ng).map(painting::Barriers::edges);
    let u = pipeline::untessellate(mesh, &Options { barriers: barriers.as_ref(), ..*options }, &watch).map_err(|e| e.to_string())?;
    // read from the bends: the mesh's, or of bodies painted apart every body's
    let from_bends = if u.bodies.is_empty() { u.bends.is_some() && !u.no_chords } else { u.bodies.iter().all(|b| b.bends.is_some() && !b.no_chords) };
    let basis = Basis {
        tol_given: options.tol.is_some(),
        face_tol: u.settings.face_tol,
        face_floor: u.settings.face_floor,
        from_bends,
        steps: telling.steps(),
        memory: (0, None),
        barriers: shut,
    };
    let face_tol = u.settings.face_tol();
    painting_output(u, face_tol, basis, None, &watch)
}

/// One body of the painting `kept` painted anew as `options` asks (pipeline::anew, then pipeline::with), the others
/// kept as they are, the edges `seams` barriers to the NG flow's walks: what the painting gives the page ([`Output`]),
/// the info's steps those of this painting (the body's, then the bodies joined). `clock` and `tell` as [`run`]'s.
///
/// # Errors
/// Why not, and the painting kept as it was: one painted whole, a body it has not, a tolerance the body cannot take.
/// With no painting given back, it is gone (the work was stopped while the body's painting was laid in).
#[allow(clippy::result_large_err, reason = "the painting given back whole")]
pub fn body_anew(
    kept: Kept,
    body: usize,
    options: &Options,
    seams: &[(usize, usize)],
    clock: Option<&(dyn Fn() -> f64 + Sync)>,
    tell: &(dyn Fn(&str) + Sync),
) -> Result<Output, (String, Option<Kept>)> {
    let (u, face_tol, basis) = match kept.into_flow() {
        Ok(flow) => flow,
        Err(kept) => return Err(("the painting kept is of the whole mesh: it has no bodies painted apart".into(), Some(kept))),
    };
    let telling = Telling::default();
    let told = |p: Progress<'_>| telling.heard(p, tell);
    let never = || false;
    let watch = Watch::new(&never, &told);
    let watch = match clock {
        Some(c) => watch.with_clock(c),
        None => watch,
    };
    let painted = barriers_of(&u.mesh, seams, &watch).and_then(|barriers| {
        // the classic flow reads none
        let shut = barriers.as_ref().filter(|_| options.flow == Flow::Ng).map(painting::Barriers::edges);
        let anew = pipeline::anew(&u, body, &Options { barriers: barriers.as_ref(), ..*options }, &watch).map_err(|e| e.to_string())?;
        Ok((anew, shut))
    });
    let (anew, shut) = match painted {
        Ok(painted) => painted,
        Err(why) => return Err((why, Some(kept_again(u, face_tol, basis)))),
    };
    let u = pipeline::with(u, anew, &watch).map_err(|e| (e.to_string(), None))?;
    let basis = Basis {
        face_tol: u.settings.face_tol,
        face_floor: u.settings.face_floor,
        steps: telling.steps(),
        memory: (0, None),
        barriers: shut,
        ..basis
    };
    painting_output(u, face_tol, basis, None, &watch).map_err(|e| (e, None))
}

/// What a painting gives the page ([`Output`]), its painting kept for its solid: the borders against the surfaces
/// (brep::conflicts, the report's `borders`), the report, the glTF binary, the info (JSON: the tolerances used, the
/// regions that share facets, the flow's steps, `barriers` where seams shut edges to the walks: how many, and `edited`
/// when given: what a hand edit changed, edit.rs), the
/// regions' clouds and those that share facets. The report's memory: the basis's where it has some (a painting edited
/// is the one painted's), else `watch`'s. Of bodies painted apart (`u.bodies`): the report lists them and names each
/// group's, the info counts them (`bodies`; 0 of a mesh painted whole), each facet's body is given, and the painting
/// kept holds them, for each one's solid and to paint one anew.
pub(crate) fn painting_output(
    u: Untessellated,
    face_tol: untessellator_core::measurements::FaceTol,
    mut basis: Basis,
    edited: Option<&str>,
    watch: &Watch,
) -> Result<Output, String> {
    let Untessellated { mesh, settings, regions: held, painted, deviation, bodies, .. } = u;
    let (dev, regions) = (&deviation, &held[..]);
    // no clock here: the page times the painting
    // the borders against the surfaces (brep::conflicts): in the report, for the summary
    let borders = untessellator_core::brep::conflicts(&mesh, &painted, face_tol, watch).map_err(|e| e.to_string())?;
    if basis.memory == (0, None) {
        basis.memory = (watch.peak(), watch.quota());
    }
    let report = report::report_json("part", &mesh, &painted, dev, 0.0, basis.memory.0, basis.memory.1, Some(&borders), &bodies);
    let glb = report::glb(&mesh, &painted, dev);
    let sharing = sharing_of(&mesh, regions);
    let num = |x: Option<f64>| x.filter(|v| v.is_finite()).map_or("null".to_string(), |v| format!("{v:e}"));
    let info = format!(
        "{{\"triangles\":{},\"bodies\":{},\"diagonal\":{},\"tol\":{},\"tolRel\":{},\"tolGiven\":{},\"faceTol\":{},\"faceFloor\":{},\"fromBends\":{},\"sharing\":[{}],\"steps\":[{}]{}{}}}",
        mesh.count,
        bodies.len(),
        num(Some(mesh.diagonal)),
        num(Some(mesh.exact())),
        num(Some(mesh.on_rel)),
        basis.tol_given,
        num(basis.face_tol),
        num(basis.face_floor),
        basis.from_bends,
        sharing.iter().map(|v| report::region_json(v, &mesh)).collect::<Vec<_>>().join(","),
        basis.steps,
        basis.barriers.map_or(String::new(), |n| format!(",\"barriers\":{n}")),
        edited.map_or(String::new(), |e| format!(",\"edited\":{e}"))
    );
    let clouds = clouds_of(&mesh, regions, &painted.owner);
    let facets = sharing.iter().flat_map(|v| &v.support).flat_map(|&t| u32::try_from(t).unwrap_or(u32::MAX).to_le_bytes()).collect();
    let overlaps = overlaps_of(&mesh, &sharing);
    // each facet's body
    let mut of = if bodies.is_empty() { Vec::new() } else { vec![u32::MAX; mesh.count] };
    for (k, b) in bodies.iter().enumerate() {
        for &t in &b.facets {
            if let Some(body) = of.get_mut(t) {
                *body = u32::try_from(k).unwrap_or(u32::MAX);
            }
        }
    }
    let of = of.into_iter().flat_map(u32::to_le_bytes).collect();
    let apart = if bodies.is_empty() { None } else { Some(Apart { bodies, regions: held, deviation, settings }) };
    Ok(Output { glb, report, info, clouds, overlaps, sharing: facets, bodies: of, kept: Kept { mesh, painted, face_tol, basis, apart } })
}

/// The solid of the painting `kept` (none: an error), as the command line's `--solid` makes it: built and checked
/// (pipeline::solid_checked, the B-rep check; an error with the builder's reason when the mesh is no solid), written
/// as STEP, its product
/// named `name` (UTF-8; empty or not UTF-8: "part"), and read back from the text. The STEP text and the info (JSON: the
/// bodies, the faces on surfaces (`patchFaces` those on patches) and as facets, those demoted (`demotions`: each one's
/// group, kind and facets, [`demotions_json`]), the edges and their curves by kind, `solid` the command
/// line's `solid:` line, `readBack` the read-back summary or `readBackError` why it could not be read, `blockers` what
/// makes the file no valid solid (a line each, as the command line refuses it: the page asks before downloading such
/// a file; the text is given all the same), `checks` the checks' summary (null where not read back), `found` and
/// `foundFaces` what they found, located ([`found_json`]), `closed`:
/// read back as bodies all closed, `apart`: each body built on its own, of bodies painted apart (pipeline::solid),
/// `whole`: why the mesh was built whole instead, where a body alone was refused (else null), `meshVolume` the volume the mesh encloses as the builder closed it (the bodies' less
/// their voids') and `volume` the solid's, read back from its faces (null where it could not be measured), both in the
/// mesh's units cubed), `check` what the B-rep check did (`rounds`, `givenUp` the faces it gave up, `area` their share
/// of the mesh's area, `ended`: "clean" valid, "budget" the next face would pass the area it may give up, "nothing"
/// no face blamed left to give up, "refused" a round refused; `kept`: what it gave up is in the solid, else the
/// solid is the one first built; `kinds`: the kinds of defects the faces it kept given up were blamed for), the
/// budget it had (`budget`) and the default (`budgetDefault`), both in percent of the area, and what the solid is
/// made of for the page to draw ([`Solid`]); refused, why, and where the mesh is no solid when the builder says it
/// ([`Refused`]). The B-rep check gives up at most `brep::CHECK_BUDGET` ([`solid_with`] takes another). The watch as
/// a painting's: no quota, the page's clock.
pub fn solid_of(kept: Option<&Kept>, name: &[u8], clock: Option<&(dyn Fn() -> f64 + Sync)>) -> Result<Built, Refused> {
    solid_with(kept, name, clock, brep::CHECK_BUDGET)
}

/// [`solid_of`], the B-rep check giving up at most `budget` of the mesh's area (a share, 0 to 1); the info says it
/// (`budget`, in percent) and the default (`budgetDefault`, `brep::CHECK_BUDGET` in percent).
pub fn solid_with(kept: Option<&Kept>, name: &[u8], clock: Option<&(dyn Fn() -> f64 + Sync)>, budget: f64) -> Result<Built, Refused> {
    let refused = |why: String| Refused { why, defects: Vec::new() };
    let Some(kept) = kept else { return Err(refused("no painting kept: paint first".into())) };
    let Kept { mesh, painted, .. } = kept;
    let name = std::str::from_utf8(name).ok().filter(|s| !s.is_empty()).unwrap_or("part");
    let never = || false;
    let quiet = |_: Progress<'_>| {};
    let watch = Watch::new(&never, &quiet);
    let watch = match clock {
        Some(c) => watch.with_clock(c),
        None => watch,
    };
    // of bodies painted apart, each body's solid of its own mesh at its own tolerance, the solids put together; the
    // whole mesh's where one of them alone is refused (`whole`: why). Checked as it is built (the B-rep check, as the
    // command line's --solid): each round judged in memory, the faces its defects are blamed on given up
    let (b, whole, c) = match pipeline::solid_checked(mesh, painted, kept.bodies(), budget, &watch) {
        Ok(built) => built,
        Err(e @ untessellator_core::watch::Error::Refused(_)) => {
            // where the mesh is no solid, as far as its defects say (none for a refusal of another kind)
            let defects = brep::defects_located(mesh, &watch).map(|d| defects_bytes(&d)).unwrap_or_default();
            return Err(Refused { why: e.to_string(), defects });
        }
        Err(e) => return Err(refused(e.to_string())),
    };
    // the solid as the file holds it, read back from the text written, measured and checked: what makes it no valid
    // solid, as the command line judges it (the page asks before downloading such a file)
    let step::Written { text, omitted, records, .. } = step::write_mapped(&b, name);
    let verdict = step::judge(&text, &omitted);
    // a valid solid may still not be the part: its corners and edges off the mesh (none told where stopped)
    let off = b.off_mesh(mesh, &watch).unwrap_or_default();
    let found = found_json((&verdict, &off), &records, &b, painted);
    let curves = b.curve_counts();
    let line = format!(
        "{}, {} faces on surfaces and {} facets{}, {} edges ({} lines, {} circles, {} B-splines)",
        if b.bodies == 1 { "1 body".to_string() } else { format!("{} bodies", b.bodies) },
        b.surface_faces(),
        b.facet_faces(),
        step::as_facets(&b.demotions, Some(c)),
        b.edges.len(),
        curves[0],
        curves[1],
        curves[2]
    );
    // what the file had to leave out of the solid to be valid STEP (nothing, for a solid the builder made)
    let line = if omitted.is_empty() { line } else { format!("{line}; the STEP file leaves out {omitted}") };
    let apart = !kept.bodies().is_empty() && whole.is_none();
    let whole = whole.map_or("null".to_string(), |why| format!("\"{}\"", esc(&why)));
    let (closed, read_back) = verdict_json(&verdict);
    let mut solid = solid_drawn(&b, &watch);
    solid.gaps = gap::basis(&b, painted);
    solid.demoted = edit::Demoted::of(&b);
    // the volumes to compare: the mesh's as the builder closed it, the solid's as read back from its faces (null where
    // it was not read back or a body's volume could not be measured)
    let num = |x: f64| if x.is_finite() { format!("{x:e}") } else { "null".to_string() };
    let volume = verdict
        .measure
        .as_ref()
        .filter(|m| !m.bodies.is_empty())
        .and_then(|m| m.bodies.iter().map(|v| v.volume.as_ref().ok().copied()).sum::<Option<f64>>());
    let patch_faces = b.faces.iter().filter(|f| matches!(f.surface, brep::FaceSurface::BSpline { .. })).count();
    // the kinds of defects the faces the check gave up (and kept) were blamed for, each once, in the order found
    let mut kinds: Vec<&str> = Vec::new();
    for d in &b.demotions {
        if let brep::Reason::Check(kind) = &d.reason
            && !kinds.contains(&kind.as_str())
        {
            kinds.push(kind);
        }
    }
    let kinds = kinds.iter().map(|k| format!("\"{}\"", esc(k))).collect::<Vec<_>>().join(",");
    let info = format!(
        "{{\"bodies\":{},\"surfaceFaces\":{},\"facetFaces\":{},\"patchFaces\":{patch_faces},\"demoted\":{},\"demotedFacets\":{},\"demotions\":[{}],\"vertices\":{},\"edges\":{},\"lines\":{},\"circles\":{},\"bsplines\":{},\"solid\":\"{}\",{read_back},{found},\"closed\":{closed},\"apart\":{apart},\"whole\":{whole},\"meshVolume\":{},\"volume\":{},\"check\":{{\"rounds\":{},\"givenUp\":{},\"area\":{},\"ended\":\"{}\",\"kept\":{},\"kinds\":[{}]}},\"budget\":{},\"budgetDefault\":{}}}",
        b.bodies,
        b.surface_faces(),
        b.facet_faces(),
        b.demoted,
        b.demotions.iter().map(|d| d.faces.len()).sum::<usize>(),
        demotions_json(&b, painted),
        b.vertices.len(),
        b.edges.len(),
        curves[0],
        curves[1],
        curves[2],
        esc(&line),
        num(b.mesh_volume),
        volume.map_or("null".to_string(), num),
        c.rounds,
        c.given_up,
        num(c.share()),
        match c.ended {
            brep::Ended::NotChecked => "none",
            brep::Ended::Clean => "clean",
            brep::Ended::NothingToGiveUp => "nothing",
            brep::Ended::Refused => "refused",
            brep::Ended::Budget => "budget",
        },
        c.kept,
        kinds,
        num(100.0 * budget),
        num(100.0 * brep::CHECK_BUDGET)
    );
    Ok(Built { text, info, solid })
}

/// The solid of the painting kept built from its surfaces alone (brep::build_from_surfaces, RFC 0006), the whole
/// painting at once (bodies painted apart too), its STEP product named `name` (as [`solid_of`] names it): its STEP
/// text, and what it is made of for the page ([`SurfSolid`], its info JSON: `bodies`; `surfaceFaces`, `patchFaces` and
/// `faces` by kind; `vertices`, `corners` (of three faces or more) and `placed` (of them, placed by the points: their
/// surfaces near tangent); `edges`, `lines`, `circles`, `bsplines`, and by how their curve was found `closedForm`,
/// `contacts`, `bridged`; `solid` the line the command line prints; the read-back fields of [`verdict_json`], `closed`;
/// `volume` the solid's read back, `meshVolume` the mesh's where it is a solid (else null), `facetsVolume` the
/// facets' own signed volume as given; `tolerance` the solid's; `pastEdges` and `pastVertices`, those away from the
/// mesh past their tolerance, and `worst`, the farthest past it (`edge`, `index`, `away`, `tol`, `at`; null for
/// none)). Not built: the info JSON, `error` why and `at` where (null: not known), `more` the faults besides.
pub fn surfaces_solid_of(kept: Option<&Kept>, name: &[u8], clock: Option<&(dyn Fn() -> f64 + Sync)>) -> Result<(String, SurfSolid), String> {
    let refused = |why: &str, at: Option<[f64; 3]>, more: usize| {
        let at = at.map_or("null".to_string(), |p| format!("[{:e},{:e},{:e}]", p[0], p[1], p[2]));
        format!("{{\"error\":\"{}\",\"at\":{at},\"more\":{more}}}", esc(why))
    };
    let Some(kept) = kept else { return Err(refused("no painting kept: paint first", None, 0)) };
    let Kept { mesh, painted, .. } = kept;
    let name = std::str::from_utf8(name).ok().filter(|s| !s.is_empty()).unwrap_or("part");
    let never = || false;
    let quiet = |_: Progress<'_>| {};
    let watch = Watch::new(&never, &quiet);
    let watch = match clock {
        Some(c) => watch.with_clock(c),
        None => watch,
    };
    let (b, made) = match brep::build_from_surfaces(mesh, painted, &watch) {
        Ok(Ok(built)) => built,
        Ok(Err(r)) => return Err(refused(&r.why, r.at, r.more)),
        Err(e) => return Err(refused(&e.to_string(), None, 0)),
    };
    let away = brep::away(mesh, painted, &b, &watch).map_err(|e| refused(&e.to_string(), None, 0))?;
    let (text, _, omitted) = step::write_reported(&b, name);
    let verdict = step::judge(&text, &omitted);
    let (closed, read_back) = verdict_json(&verdict);
    let curves = b.curve_counts();
    let line = format!(
        "{}, {} faces on surfaces, {} edges ({} lines, {} circles, {} B-splines)",
        if b.bodies == 1 { "1 body".to_string() } else { format!("{} bodies", b.bodies) },
        b.surface_faces(),
        b.edges.len(),
        curves[0],
        curves[1],
        curves[2]
    );
    let line = if omitted.is_empty() { line } else { format!("{line}; the STEP file leaves out {omitted}") };
    let num = |x: f64| if x.is_finite() { format!("{x:e}") } else { "null".to_string() };
    let volume = verdict
        .measure
        .as_ref()
        .filter(|m| !m.bodies.is_empty())
        .and_then(|m| m.bodies.iter().map(|v| v.volume.as_ref().ok().copied()).sum::<Option<f64>>());
    let facets: f64 = (0..mesh.count)
        .map(|t| untessellator_core::geom::dot(mesh.corner(t, 0), untessellator_core::geom::cross(mesh.corner(t, 1), mesh.corner(t, 2))) / 6.0)
        .sum();
    // the faces by kind
    let mut kinds = [0usize; 6];
    for f in &b.faces {
        let k = match f.surface {
            brep::FaceSurface::Plane { .. } => 0,
            brep::FaceSurface::Cylinder { .. } => 1,
            brep::FaceSurface::Cone { .. } => 2,
            brep::FaceSurface::Sphere { .. } => 3,
            brep::FaceSurface::Torus { .. } => 4,
            brep::FaceSurface::BSpline { .. } => 5,
        };
        kinds[k] += 1;
    }
    let how = |h: brep::How| made.edges.iter().filter(|e| e.how == h).count();
    let corners = made.vertices.iter().filter(|v| v.faces.len() >= 3).count();
    let placed = made.vertices.iter().filter(|v| v.faces.len() >= 3 && v.conditioning > brep::PLACED_BY_POINTS).count();
    let (past_edges, past_vertices) = away.past(1.0);
    let worst = away.worst().filter(|w| w.2.past(1.0)).map_or("null".to_string(), |(edge, i, f)| {
        format!(
            "{{\"edge\":{edge},\"index\":{i},\"away\":{},\"tol\":{},\"at\":[{:e},{:e},{:e}]}}",
            num(f.away),
            num(f.tol),
            f.at[0],
            f.at[1],
            f.at[2]
        )
    });
    let info = format!(
        "{{\"bodies\":{},\"surfaceFaces\":{},\"patchFaces\":{},\"faces\":{{\"plane\":{},\"cylinder\":{},\"cone\":{},\"sphere\":{},\"torus\":{},\"patch\":{}}},\"vertices\":{},\"corners\":{corners},\"placed\":{placed},\"edges\":{},\"lines\":{},\"circles\":{},\"bsplines\":{},\"closedForm\":{},\"contacts\":{},\"bridged\":{},\"solid\":\"{}\",{read_back},\"closed\":{closed},\"volume\":{},\"meshVolume\":{},\"facetsVolume\":{},\"tolerance\":{},\"pastEdges\":{past_edges},\"pastVertices\":{past_vertices},\"worst\":{worst}}}",
        b.bodies,
        b.surface_faces(),
        kinds[5],
        kinds[0],
        kinds[1],
        kinds[2],
        kinds[3],
        kinds[4],
        kinds[5],
        b.vertices.len(),
        b.edges.len(),
        curves[0],
        curves[1],
        curves[2],
        how(brep::How::Closed),
        how(brep::How::Contacts),
        how(brep::How::Bridged),
        esc(&line),
        volume.map_or("null".to_string(), num),
        num(b.mesh_volume),
        num(facets),
        num(b.tolerance)
    );
    // the records: each edge drawn as the B-rep's are, each edge's and vertex's making and away
    let drawn = solid_drawn(&b, &watch);
    let group_of = |f: usize| made.groups.get(f).and_then(|g| g.first()).and_then(|&g| painted.groups.get(g)).map_or(usize::MAX, |g| g.id);
    let mut edge_info = Vec::with_capacity(40 * b.edges.len());
    for (e, edge) in b.edges.iter().enumerate() {
        let kind = match edge.curve {
            brep::EdgeCurve::Line { .. } => 0,
            brep::EdgeCurve::Circle { .. } => 1,
            brep::EdgeCurve::BSpline { .. } => 2,
        };
        let m = made.edges.get(e);
        let far = away.edges.get(e).copied().unwrap_or(brep::Far { away: f64::NAN, at: [f64::NAN; 3], tol: f64::NAN });
        put_u32(&mut edge_info, kind);
        put_u32(&mut edge_info, m.map_or(usize::MAX, |m| group_of(m.faces[0])));
        put_u32(&mut edge_info, m.map_or(usize::MAX, |m| group_of(m.faces[1])));
        put_f32(&mut edge_info, &[far.away, far.at[0], far.at[1], far.at[2], far.tol, m.map_or(f64::NAN, |m| m.angle)]);
        put_u32(
            &mut edge_info,
            match m.map(|m| m.how) {
                Some(brep::How::Closed) => 0,
                Some(brep::How::Contacts) => 1,
                _ => 2,
            },
        );
    }
    let mut vertices = Vec::with_capacity(28 * b.vertices.len());
    for (v, p) in b.vertices.iter().enumerate() {
        let far = away.vertices.get(v).copied().unwrap_or(brep::Far { away: f64::NAN, at: *p, tol: f64::NAN });
        let m = made.vertices.get(v);
        put_f32(&mut vertices, &[p[0], p[1], p[2], far.away, far.tol, m.map_or(f64::NAN, |m| m.conditioning)]);
        put_u32(&mut vertices, m.map_or(0, |m| m.faces.len()));
    }
    let solid = SurfSolid { edges: drawn.edges, edge_info, vertices, gaps: gap::basis(&b, painted), info, built: true, serial: None };
    Ok((text, solid))
}

/// A solid built from the surfaces as the page draws it ([`surfaces_solid_of`]), little-endian records: `edges` each
/// edge's curve as segments (as [`Solid`]'s, 32 bytes a segment), `edge_info` each edge's making and away (40 bytes:
/// u32 its curve's kind, 0 a line, 1 a circle, 2 a B-spline; its two faces' groups, u32 each; f32 its away from the
/// mesh, three f32 where; f32 its tolerance; f32 the angle its surfaces cross at its middle, degrees; u32 how its curve
/// was found: 0 in closed form, 1 through its contacts, 2 bridged across a gap), `vertices` (28 bytes: three f32; f32
/// its away; f32 its tolerance; f32 its conditioning, how far it moves per unit of its surfaces' error; u32 its faces' count); the gaps'
/// basis, the info, whether it was built, and the painting kept it was asked of.
#[derive(Default, Debug)]
pub struct SurfSolid {
    edges: Vec<u8>,
    edge_info: Vec<u8>,
    vertices: Vec<u8>,
    gaps: gap::Basis,
    info: String,
    built: bool,
    serial: Option<u64>,
}

/// The verdict on a STEP file as the info says it: whether it read back as bodies all closed, and its fields:
/// `readBack` the read-back summary or `readBackError` why it could not be read (the other null), `blockers` what
/// makes it no valid solid, a line each (none: a file to download), and `checks` the checks' summary (null where it
/// was not read back).
fn verdict_json(v: &step::Verdict) -> (bool, String) {
    let quoted = |s: &str| format!("\"{}\"", esc(s));
    let (closed, read_back) = match (&v.model, &v.measure) {
        (Ok(_), Some(m)) => {
            (!m.bodies.is_empty() && m.bodies.iter().all(|b| b.closed), format!("\"readBack\":{},\"readBackError\":null", quoted(&m.summary())))
        }
        (Err(e), _) => (false, format!("\"readBack\":null,\"readBackError\":{}", quoted(e))),
        (Ok(_), None) => (false, "\"readBack\":null,\"readBackError\":\"not measured\"".to_string()),
    };
    let blockers = v.blockers.iter().map(|b| quoted(b)).collect::<Vec<_>>().join(",");
    let checks = v.checks.as_ref().map_or("null".to_string(), |c| quoted(&c.summary()));
    (closed, format!("{read_back},\"blockers\":[{blockers}],\"checks\":{checks}"))
}

/// The most defects of one kind the info locates (the largest; `found`'s `all` counts them all).
const FOUND: usize = 200;

/// What the verdict's checks found in the file of `b` (written with `records`), located, as the info's fields. `found`:
/// a kind each, in the checks' order, with its `name`, whether it `fails` the file or `warns` of it, `all` how many there are, `says`
/// that in words, and `at` the largest [`FOUND`] of them: each one's `text` (its records, place, size and note), its
/// point `p` and the solid's `faces` it concerns. Edges tangent along them and faces with no seam are left out: a sound
/// solid has them. An edge past the file's tolerance from a surface the checks do not measure is of the kind
/// "edge-gap", from the measure. The solid's corners and edges `off` its mesh are of the kinds "corner-off-mesh" and
/// "edge-off-mesh", warnings, last. `foundFaces`: by its index, each face named: its `group` of the painting (null for
/// none), whether it lies on a `surface`, and its `edges` (as `solid_edges` numbers them).
fn found_json((v, off): (&step::Verdict, &[brep::OffMesh]), records: &step::Records, b: &brep::Brep, painted: &painting::Painted) -> String {
    let mut named = std::collections::BTreeSet::new();
    let mut item = |text: &str, p: [f64; 3], faces: &[usize]| {
        named.extend(faces.iter().copied());
        let faces = faces.iter().map(usize::to_string).collect::<Vec<_>>().join(",");
        format!("{{\"text\":\"{}\",\"p\":[{:e},{:e},{:e}],\"faces\":[{faces}]}}", esc(text), p[0], p[1], p[2])
    };
    let kind = |name: &str, (fails, warns): (bool, bool), all: usize, says: &str, at: &[String]| {
        format!("{{\"name\":\"{name}\",\"fails\":{fails},\"warns\":{warns},\"all\":{all},\"says\":\"{}\",\"at\":[{}]}}", esc(says), at.join(","))
    };
    let mut kinds = Vec::new();
    if let Some(m) = &v.measure {
        let far = m.bodies.iter().filter(|x| x.edge_gap > m.tolerance);
        let at: Vec<String> = far
            .filter_map(|x| x.edge_gap_at.map(|(e, f, p)| (x.edge_gap, e, f, p)))
            .map(|(gap, e, f, p)| {
                let e = e.map_or(String::new(), |e| format!("edge #{e} of "));
                item(&format!("{e}face #{f}, {gap:.3e} mm from its surface (the file's tolerance {:.1e} mm)", m.tolerance), p, records.faces(f))
            })
            .collect();
        if !at.is_empty() {
            kinds.push(kind("edge-gap", (true, false), at.len(), "the edge farthest from its face's surface, past the tolerance", &at));
        }
    }
    let defects = v.checks.as_ref().map_or(&[][..], |c| &c.defects);
    for k in step::DefectKind::ALL {
        if matches!(k, step::DefectKind::TangentEdge | step::DefectKind::Unseamed) {
            continue;
        }
        let mut of: Vec<&step::Defect> = defects.iter().filter(|d| d.kind == k).collect();
        if of.is_empty() {
            continue;
        }
        of.sort_by(|x, y| y.size.total_cmp(&x.size));
        let at: Vec<String> = of
            .iter()
            .take(FOUND)
            .map(|d| {
                // the faces it names; where it names none, those at its edges and vertices
                let of = |face: bool| {
                    let named = std::iter::once((d.what, d.record)).chain(d.other).filter(|(w, _)| (*w == "face") == face);
                    named.flat_map(|(_, r)| records.faces(r).iter().copied()).collect::<std::collections::BTreeSet<usize>>()
                };
                let faces = Some(of(true)).filter(|x| !x.is_empty()).unwrap_or_else(|| of(false));
                item(&d.says(), d.at, &faces.into_iter().collect::<Vec<_>>())
            })
            .collect();
        kinds.push(kind(k.name(), (k.fails(), k.warns()), of.len(), &k.says(of.len()), &at));
    }
    for (name, says) in brep::Stray::NAMES.into_iter().zip(["corner", "edge"]) {
        let mut of: Vec<&brep::OffMesh> = off.iter().filter(|o| o.what.name() == name).collect();
        if of.is_empty() {
            continue;
        }
        of.sort_by(|x, y| y.gap.total_cmp(&x.gap));
        let at: Vec<String> =
            of.iter().take(FOUND).map(|o| item(&o.says(), o.at, &b.faces_at(o.what, &untessellator_core::watch::Watch::none()))).collect();
        kinds.push(kind(
            name,
            (false, true),
            of.len(),
            &format!("{} {says}{} of the solid off the mesh", of.len(), if of.len() == 1 { "" } else { "s" }),
            &at,
        ));
    }
    let mut group = std::collections::BTreeMap::new();
    for (t, f) in b.facet_face.iter().enumerate().filter(|(_, f)| named.contains(f)) {
        if let Some(g) = painted.owner.get(t).and_then(|&g| usize::try_from(g).ok()) {
            group.entry(*f).or_insert(g);
        }
    }
    let faces: Vec<String> = named
        .iter()
        .filter_map(|f| b.faces.get(*f).map(|x| (f, x)))
        .map(|(f, x)| {
            let edges = x.loops.iter().flatten().map(|(e, _)| e.to_string()).collect::<Vec<_>>().join(",");
            let g = group.get(f).map_or("null".to_string(), usize::to_string);
            format!("\"{f}\":{{\"group\":{g},\"surface\":{},\"edges\":[{edges}]}}", x.on_surface())
        })
        .collect();
    format!("\"found\":[{}],\"foundFaces\":{{{}}}", kinds.join(","), faces.join(","))
}

/// The faces the solid `b` demoted to facets, in the order of its demotions (`solid_demotions`), as the info says
/// them: each one's `group` (the painting's group whose face it was; null where not known), its `kind` ("plane" ..
/// "torus", "patch"; null), `facets`, the mesh's facets it lies on, and `reason`, why ("missed": its neighbours'
/// surfaces missed it; or the kind of the defect a check found at it).
fn demotions_json(b: &brep::Brep, painted: &painting::Painted) -> String {
    let mut of = vec![usize::MAX; b.faces.len()];
    for (k, d) in b.demotions.iter().enumerate() {
        for &f in &d.faces {
            if let Some(o) = of.get_mut(f) {
                *o = k;
            }
        }
    }
    let mut group = vec![None; b.demotions.len()];
    let mut facets = vec![0usize; b.demotions.len()];
    for (t, &f) in b.facet_face.iter().enumerate() {
        let Some(&k) = of.get(f).filter(|&&k| k < b.demotions.len()) else { continue };
        facets[k] += 1;
        if group[k].is_none() {
            group[k] = painted.owner.get(t).and_then(|&g| usize::try_from(g).ok());
        }
    }
    let kind = |g: usize| {
        painted.groups.iter().find(|x| x.id == g).and_then(|x| match (&x.patch, x.surface) {
            (Some(n), _) => Some(painting::patch_kind(n)),
            (None, Some(s)) => Some(s.kind().name()),
            (None, None) => None,
        })
    };
    group
        .iter()
        .zip(&facets)
        .zip(&b.demotions)
        .map(|((g, n), d)| {
            let k = g.and_then(kind).map_or("null".to_string(), |k| format!("\"{k}\""));
            // why: its neighbours' surfaces missed it ("missed"), or a check's defect kind
            let why = match &d.reason {
                brep::Reason::Missed => "missed",
                brep::Reason::Check(kind) => kind.as_str(),
            };
            format!("{{\"group\":{},\"kind\":{k},\"facets\":{n},\"reason\":\"{why}\"}}", g.map_or("null".to_string(), |g| g.to_string()))
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// A solid built ([`solid_of`]): its STEP text, the info (JSON), and what it is made of for the page.
#[derive(Debug)]
pub struct Built {
    pub text: String,
    pub info: String,
    pub solid: Solid,
}

/// No solid ([`solid_of`]): why, and where the mesh is no solid ([`defects_bytes`]; empty when that is not why).
#[derive(Debug)]
pub struct Refused {
    pub why: String,
    pub defects: Vec<u8>,
}

/// A solid as the page draws it, little-endian records: `edges` each edge's curve as segments (32 bytes a segment: its
/// two ends, six f32; its curve's kind, u32: 0 a line, 1 a circle, 2 a B-spline; its edge, u32), `vertices` (three
/// f32 each), `facets` the faces left as facets (44 bytes a face's triangle: its corners, nine f32; u32 0 a face on
/// a surface demoted, 1 a facet with no trusted surface; u32 its demotion, or for 1 its face), `demotions` (16 bytes
/// a demotion: where its neighbours' surfaces missed, three f32, NaN when not known; its facet faces, u32).
#[derive(Default, Debug)]
pub struct Solid {
    edges: Vec<u8>,
    vertices: Vec<u8>,
    facets: Vec<u8>,
    demotions: Vec<u8>,
    /// What the gaps between the mesh's facets and its faces are measured from ([`gap::gaps_of`]).
    gaps: gap::Basis,
    /// The mesh's facets of each face demoted, for the Edit state to unpaint ([`edit::Demoted`]).
    demoted: edit::Demoted,
}

/// Where the painting kept goes wrong, little-endian records (brep::conflicts_located): `vertices` the border
/// vertices not on both their surfaces (40 bytes: u32 0 near tangent, 1 off the intersection, 2 the surfaces do not
/// meet; its two groups, u32 each; where it is, three f32; where the two surfaces meet and how far, four f32, NaN but
/// for 1), `corners` those not closing (32 bytes: where, three f32; its groups' count, u32; the first four groups, u32
/// each, u32::MAX past the count), `pairs` the neighbours one surface holds whole (12 bytes: the two groups, u32 each;
/// u32 flags: 1 of one kind, 2 held within the mesh's tolerance, 4 facing along too).
#[derive(Default)]
pub struct Faults {
    vertices: Vec<u8>,
    corners: Vec<u8>,
    pairs: Vec<u8>,
}

fn put_f32(out: &mut Vec<u8>, xs: &[f64]) {
    for &x in xs {
        out.extend((x as f32).to_le_bytes());
    }
}

fn put_u32(out: &mut Vec<u8>, x: usize) {
    out.extend(u32::try_from(x).unwrap_or(u32::MAX).to_le_bytes());
}

/// A group's id as a record holds it (u32; u32::MAX for none).
fn group_u32(id: i64) -> usize {
    usize::try_from(id).unwrap_or(usize::MAX)
}

/// The solid's records for the page ([`Solid`]): each edge drawn (EdgeCurve::drawn), its vertices, its facet faces
/// each as a fan of triangles over its outer loop's vertices.
fn solid_drawn(b: &brep::Brep, watch: &Watch) -> Solid {
    let mut s = Solid::default();
    for (e, edge) in b.edges.iter().enumerate() {
        let kind = match edge.curve {
            brep::EdgeCurve::Line { .. } => 0,
            brep::EdgeCurve::Circle { .. } => 1,
            brep::EdgeCurve::BSpline { .. } => 2,
        };
        let path = edge.curve.drawn(b.vertices.get(edge.end).copied().unwrap_or([0.0; 3]), watch);
        for w in path.windows(2) {
            put_f32(&mut s.edges, &[w[0], w[1]].concat());
            put_u32(&mut s.edges, kind);
            put_u32(&mut s.edges, e);
        }
    }
    for v in &b.vertices {
        put_f32(&mut s.vertices, v);
    }
    // each facet face's demotion, where it was one
    let mut of = vec![None; b.faces.len()];
    for (k, d) in b.demotions.iter().enumerate() {
        for &f in &d.faces {
            if let Some(o) = of.get_mut(f) {
                *o = Some(k);
            }
        }
        put_f32(&mut s.demotions, &d.at.unwrap_or([f64::NAN; 3]));
        put_u32(&mut s.demotions, d.faces.len());
    }
    for (f, face) in b.faces.iter().enumerate().filter(|(_, face)| face.is_facet()) {
        let Some(lp) = face.loops.first() else { continue };
        let corner = |&(e, fw): &(usize, bool)| b.edges.get(e).and_then(|e| b.vertices.get(if fw { e.start } else { e.end }).copied());
        let ring: Vec<[f64; 3]> = lp.iter().filter_map(corner).collect();
        let (class, which) = of[f].map_or((1, f), |k| (0, k));
        for k in 1..ring.len().saturating_sub(1) {
            put_f32(&mut s.facets, &[ring[0], ring[k], ring[k + 1]].concat());
            put_u32(&mut s.facets, class);
            put_u32(&mut s.facets, which);
        }
    }
    s
}

/// Where a mesh is no solid as the page draws it: 40 bytes a defect, little-endian: u32 0 an open edge, 1 an edge of
/// more than two facets, 2 an edge two facets run the same way, 3 a facet lying on another, 4 one lying on another the
/// same way round; nine f32: an edge's two ends (the third point NaN), a facet's three corners.
fn defects_bytes(d: &brep::Defects) -> Vec<u8> {
    let mut out = Vec::new();
    let nan = [f64::NAN; 3];
    for (class, edges) in [(0, &d.open), (1, &d.crowded), (2, &d.same_way)] {
        for e in edges {
            put_u32(&mut out, class);
            put_f32(&mut out, &[e[0], e[1], nan].concat());
        }
    }
    for (c, same) in &d.stacked {
        put_u32(&mut out, if *same { 4 } else { 3 });
        put_f32(&mut out, &c.concat());
    }
    out
}

/// Where the painting `kept` goes wrong (none kept: an error): the borders against its surfaces located
/// (brep::conflicts_located, as the report counts them), the records ([`Faults`]) and the info (JSON: the counts as
/// the report's `borders` names them, `misplacedBy` in mm). No shell is built: an open mesh is judged too.
pub fn faults_of(kept: Option<&Kept>) -> Result<(Faults, String), String> {
    let Some(Kept { mesh, painted, face_tol, .. }) = kept else { return Err("no painting kept: paint first".into()) };
    let (c, l) = brep::conflicts_located(mesh, painted, *face_tol, &Watch::none()).map_err(|e| e.to_string())?;
    let mut f = Faults::default();
    for v in &l.vertices {
        let class = match v.fault {
            brep::VertexFault::Tangent => 0,
            brep::VertexFault::Misplaced => 1,
            brep::VertexFault::Unclosed => 2,
        };
        put_u32(&mut f.vertices, class);
        put_u32(&mut f.vertices, group_u32(v.groups[0]));
        put_u32(&mut f.vertices, group_u32(v.groups[1]));
        put_f32(&mut f.vertices, &v.at);
        let meet = v.meet.unwrap_or([f64::NAN; 3]);
        let by = v.meet.map_or(f64::NAN, |m| untessellator_core::geom::norm(untessellator_core::geom::sub(m, v.at)));
        put_f32(&mut f.vertices, &[meet[0], meet[1], meet[2], by]);
    }
    for k in &l.corners {
        put_f32(&mut f.corners, &k.at);
        put_u32(&mut f.corners, k.groups.len());
        for i in 0..4 {
            put_u32(&mut f.corners, k.groups.get(i).map_or(usize::MAX, |&g| group_u32(g)));
        }
    }
    for p in &l.pairs {
        put_u32(&mut f.pairs, group_u32(p.groups[0]));
        put_u32(&mut f.pairs, group_u32(p.groups[1]));
        put_u32(&mut f.pairs, usize::from(p.same_kind) | usize::from(p.within) << 1 | usize::from(p.facing) << 2);
    }
    let num = |x: f64| if x.is_finite() { format!("{x:e}") } else { "null".to_string() };
    let info = format!(
        "{{\"vertices\":{},\"on\":{},\"tangent\":{},\"misplaced\":{},\"misplacedBy\":{},\"unclosed\":{},\"corners\":{},\"cornersUnclosed\":{},\"pairs\":{},\"heldReach\":{},\"heldReachSameKind\":{},\"heldTolerance\":{},\"heldFacing\":{},\"faults\":[{}]}}",
        c.border,
        c.on,
        c.tangent,
        c.misplaced,
        num(c.misplaced_by),
        c.unclosed,
        c.corners,
        c.corners_unclosed,
        c.pairs,
        c.mergeable,
        c.mergeable_same_kind,
        c.mergeable_exact,
        c.mergeable_faces,
        c.faults().iter().map(|f| format!("\"{}\"", esc(f))).collect::<Vec<_>>().join(",")
    );
    Ok((f, info))
}

/// The regions' sparse clouds as the page draws them: each point its facet's centroid (three f32), its region (u32) and
/// its facet's painted group (u32; u32::MAX for none), little-endian.
fn clouds_of(mesh: &Mesh, regions: &[painting::Region], owner: &[i64]) -> Vec<u8> {
    let mut out = Vec::new();
    for (r, v) in regions.iter().enumerate() {
        for &t in &v.cloud {
            let Some(c) = mesh.centroids.get(t) else { continue };
            for x in c {
                out.extend((*x as f32).to_le_bytes());
            }
            out.extend(u32::try_from(r).unwrap_or(u32::MAX).to_le_bytes());
            let group = owner.get(t).and_then(|&g| u32::try_from(g).ok()).unwrap_or(u32::MAX);
            out.extend(group.to_le_bytes());
        }
    }
    out
}

/// The regions that share facets with another, in their order.
fn sharing_of<'a>(mesh: &Mesh, regions: &'a [painting::Region]) -> Vec<&'a painting::Region> {
    let mut holders = vec![0u32; mesh.count];
    for &t in regions.iter().flat_map(|v| &v.support) {
        holders[t] += 1;
    }
    regions.iter().filter(|v| v.support.iter().any(|&t| holders[t] > 1)).collect()
}

/// The perimeters of `regions` as the page draws them: each edge of a region's facets
/// with none of its own across it, its two ends (six f32, little-endian).
fn overlaps_of(mesh: &Mesh, regions: &[&painting::Region]) -> Vec<u8> {
    let mut out = Vec::new();
    for v in regions {
        let mut own = vec![false; mesh.count];
        for &t in &v.support {
            own[t] = true;
        }
        for &t in &v.support {
            let corners = [0, 1, 2].map(|k| mesh.corner(t, k));
            let across: Vec<_> =
                mesh.adjacency[t].iter().filter(|e| own[e.neighbor]).map(|e| [0, 1, 2].map(|k| mesh.corner(e.neighbor, k))).collect();
            for k in 0..3 {
                let ends = [corners[k], corners[(k + 1) % 3]];
                if !across.iter().any(|c| ends.iter().all(|p| c.contains(p))) {
                    out.extend(ends.iter().flatten().flat_map(|&x| (x as f32).to_le_bytes()));
                }
            }
        }
    }
    out
}

/// `s` as a JSON string's contents.
fn esc(s: &str) -> String {
    s.chars()
        .flat_map(|c| match c {
            '"' => "\\\"".chars().collect::<Vec<_>>(),
            '\\' => "\\\\".chars().collect(),
            c if (c as u32) < 0x20 => format!("\\u{:04x}", c as u32).chars().collect(),
            c => vec![c],
        })
        .collect()
}

/// For the tests: the edges of `mesh` that cut the facets `tris` in two across the middle of their longest extent, each
/// as its two facets (a seam drawn from one border of theirs to another), and whether a facet lies on the first side.
#[cfg(test)]
pub(crate) fn cut_of(mesh: &Mesh, tris: &[usize]) -> (Vec<(usize, usize)>, impl Fn(usize) -> bool) {
    let span = |k: usize| tris.iter().map(|&t| mesh.centroids[t][k]).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| (lo.min(x), hi.max(x)));
    let axis = (0..3).max_by(|&a, &b| (span(a).1 - span(a).0).total_cmp(&(span(b).1 - span(b).0))).unwrap();
    let middle = (span(axis).0 + span(axis).1) / 2.0;
    let centroids = mesh.centroids.clone();
    let first = move |t: usize| centroids[t][axis] < middle;
    let among: std::collections::HashSet<usize> = tris.iter().copied().collect();
    let pairs = tris
        .iter()
        .flat_map(|&g| mesh.adjacency[g].iter().map(move |e| (g, e.neighbor)))
        .filter(|&(g, u)| g < u && among.contains(&u) && first(g) != first(u))
        .collect();
    (pairs, first)
}

/// One test at a time, of those that make the page's own calls: they share the module's state (its buffers and the
/// painting kept), as the page's one thread does.
#[cfg(test)]
pub(crate) fn alone() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A binary STL of cubes, each of side `s` at `o`: twelve facets a cube, one cube's after the other.
#[cfg(test)]
pub(crate) fn cubes_stl(cubes: &[([f64; 3], f64)]) -> Vec<u8> {
    let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
    let mut out = vec![0u8; 80];
    out.extend(u32::try_from(12 * cubes.len()).unwrap_or(0).to_le_bytes());
    for &(o, s) in cubes {
        let p = |i: usize| [o[0] + s * (i & 1) as f64, o[1] + s * ((i >> 1) & 1) as f64, o[2] + s * ((i >> 2) & 1) as f64];
        for t in quads.iter().flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]) {
            out.extend([0u8; 12]);
            out.extend(t.into_iter().flat_map(p).flat_map(|x| (x as f32).to_le_bytes()));
            out.extend([0u8; 2]);
        }
    }
    out
}

/// For the tests: a binary STL of boxes over [0, 10] x [0, 10] each moved by its `o`, the top of each the wave
/// z = 5 + 0.6 sin(x / 2) cos(0.35 y) + 0.02 x y (x, y the box's own) and the rest planes: `n` x `n` cells of two
/// facets on the top and the bottom, `n` quads along each side, every facet facing out, one box's after the other.
#[cfg(test)]
pub(crate) fn waved_stl(boxes: &[[f64; 3]], n: usize) -> Vec<u8> {
    topped_stl(boxes, n, &untessellator_shapes::wave)
}

/// [`waved_stl`]'s boxes with the top z = wave(x, y).
#[cfg(test)]
pub(crate) fn topped_stl(boxes: &[[f64; 3]], n: usize, wave: &dyn Fn(f64, f64) -> f64) -> Vec<u8> {
    let (one, _) = untessellator_shapes::topped_box(10.0, n, wave);
    untessellator_shapes::Soup(boxes.iter().flat_map(|&o| one.clone().moved(o).0).collect()).stl()
}

#[cfg(test)]
mod tests {
    /// The fronts as the page's suggested seams take them: eight numbers an edge.
    #[test]
    fn the_fronts_of_a_file_are_given_an_edge_at_a_time() {
        use super::{alone, fronts, state};
        let _one = alone();
        state().input = std::fs::read("../../testdata/cone-sweep.stl").unwrap();
        assert_eq!(fronts(), 0);
        let rows: Vec<f32> = state().wave_edges.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
        let (rows, rest) = rows.as_chunks::<8>();
        assert!(rest.is_empty());
        assert!(rows.iter().all(|r| (0.0..=3.0).contains(&r[6]) && r[7].is_finite()));
        assert!(rows.iter().any(|r| r[6] == 2.0) && rows.iter().any(|r| r[6] == 1.0));
        state().input = b"no mesh".to_vec();
        assert_eq!((fronts(), state().wave_edges.len()), (1, 0));
    }

    /// The page's Generate: each shape made through the module's calls, read back as a file is, and painted.
    #[test]
    fn a_shape_is_made_from_numbers_and_opened_as_a_file() {
        use super::{alone, catalogue, generate, paint, shapes, state, triangles_of};
        let _one = alone();
        let ask = |shape: usize, values: &[f64]| {
            state().input = values.iter().flat_map(|v| v.to_le_bytes()).collect();
            let failed = generate(shape);
            let st = state();
            (failed, st.stl.clone(), String::from_utf8(st.info.clone()).unwrap())
        };
        shapes();
        assert_eq!(state().info, catalogue::json().into_bytes());
        for (i, s) in catalogue::SHAPES.iter().enumerate() {
            let mut values: Vec<f64> = s.params.iter().chain(catalogue::CHANGES).map(|p| p.default).collect();
            let (failed, file, info) = ask(i, &values);
            assert_eq!(failed, 0, "{}: {info}", s.id);
            assert_eq!(info, format!("{{\"facets\":{}}}", triangles_of(&file).unwrap().positions.len() / 9), "{}", s.id);
            state().input = file;
            assert_eq!(paint(0.0, 0.0, 1), 0, "{}", s.id);
            // refused, nothing of the last is left
            values[0] = -1.0;
            let (failed, file, info) = ask(i, &values);
            assert!(failed == 1 && file.is_empty() && info.contains("\"error\""), "{}: {info}", s.id);
        }
        assert_eq!(ask(catalogue::SHAPES.len(), &[]).0, 1);
    }

    /// Three cubes in one file, of sides 100, 1 and 10, are painted body by body, by each flow: the info counts the
    /// bodies, the report lists them, each facet's body is given, each body is at a tolerance of its own size, and the
    /// solid is each body's built on its own, the three in one STEP file. The middle body painted anew at a tolerance
    /// given takes that, the others keep theirs, and the steps told are that body's and the joining; a body the
    /// painting has not is refused and the painting kept stays. A mesh in one piece is painted whole: no bodies, and
    /// none to paint anew.
    #[test]
    fn bodies_are_painted_apart_and_one_of_them_anew() {
        let data = super::cubes_stl(&[([0.0; 3], 100.0), ([200.0, 0.0, 0.0], 1.0), ([300.0, 0.0, 0.0], 10.0)]);
        let quiet = |_: &str| {};
        for flow in [0, 1] {
            let out = super::run(&data, &super::asked(None, None, flow), None, &quiet).expect("painted");
            assert!(out.info.contains("\"triangles\":36,\"bodies\":3,"), "{}", out.info);
            let of: Vec<u32> = out.bodies.as_chunks::<4>().0.iter().map(|&c| u32::from_le_bytes(c)).collect();
            assert_eq!(of, (0..36).map(|t| t / 12).collect::<Vec<u32>>());
            assert!(out.report.contains("\"bodies\": [") && out.report.matches("\"name\":\"Body ").count() == 3, "{}", out.report);
            assert!(out.report.contains("{\"id\":17,\"body\":2,\"name\":\"Plane 18\","), "{}", out.report);
            let tols: Vec<f64> = out.kept.bodies().iter().map(|b| b.tol).collect();
            assert!((tols[0] / tols[1] - 100.0).abs() < 1e-6 && (tols[2] / tols[1] - 10.0).abs() < 1e-6, "{tols:?}");
            assert_eq!(out.kept.painted.groups.len(), 18);

            let built = super::solid_of(Some(&out.kept), b"cubes", None).expect("a solid");
            assert!(built.info.contains("\"bodies\":3,\"surfaceFaces\":18,\"facetFaces\":0,"), "{}", built.info);
            assert!(built.info.contains("\"closed\":true,\"apart\":true,\"whole\":null,"), "{}", built.info);
            let read = super::step::measure(&super::step::read(&built.text).expect("read back"));
            assert!(read.bodies.len() == 3 && read.bodies.iter().all(|b| b.closed && b.faces.values().sum::<usize>() == 6));

            let heard = std::sync::Mutex::new(Vec::<String>::new());
            let hear = |e: &str| heard.lock().unwrap().push(e.to_string());
            let (tol, bodies) = (3.0 * tols[1], out.bodies.clone());
            let again = super::body_anew(out.kept, 1, &super::asked(Some(tol), None, flow), &[], None, &hear).map_err(|e| e.0).expect("painted anew");
            let now: Vec<f64> = again.kept.bodies().iter().map(|b| b.tol).collect();
            assert!(now[0] == tols[0] && now[2] == tols[2] && (now[1] / tol - 1.0).abs() < 1e-9, "{now:?} of {tols:?}");
            assert!(again.info.contains("\"triangles\":36,\"bodies\":3,") && again.bodies == bodies, "{}", again.info);
            let steps = &again.info[again.info.find("\"steps\":[").expect("steps")..];
            assert!(steps.starts_with("\"steps\":[{\"n\":\"1\",") && steps.contains("{\"n\":\"0.2\",\"name\":\"body\","), "{steps}");
            assert!(
                steps.contains("{\"n\":\"7\",\"name\":\"bodies joined\",") && !steps.contains("\"n\":\"0.1\"") && !steps.contains("\"n\":\"0.3\""),
                "{steps}"
            );
            assert_eq!(heard.lock().unwrap().first().map(String::as_str), Some("{\"t\":\"begun\",\"n\":\"0.2\",\"name\":\"body\"}"));
            assert_eq!(again.kept.painted.groups.len(), 18);
            assert!(
                again.report.contains(&format!("\"tolerance\":{:e}", now[1])) || again.report.contains("\"name\":\"Body 2\""),
                "{}",
                again.report
            );
            let solid = super::solid_of(Some(&again.kept), b"cubes", None).expect("a solid").info;
            assert!(solid.contains("\"bodies\":3,\"surfaceFaces\":18,") && solid.contains("\"apart\":true,"), "{solid}");

            let Err((why, Some(kept))) = super::body_anew(again.kept, 5, &super::asked(None, None, flow), &[], None, &quiet) else {
                panic!("a body the painting has not, painted")
            };
            assert!(why == "no body 6 to paint: the painting is of 3" && kept.bodies().len() == 3 && kept.painted.groups.len() == 18, "{why}");
        }
        let one = super::run(include_bytes!("../../../testdata/SampleBracket.stl"), &super::asked(None, None, 1), None, &quiet).expect("painted");
        assert!(one.info.contains("\"bodies\":0,") && one.bodies.is_empty() && !one.report.contains("\"bodies\""), "{}", one.info);
        let Err((why, Some(kept))) = super::body_anew(one.kept, 0, &super::asked(None, None, 1), &[], None, &quiet) else {
            panic!("a body of a mesh painted whole, painted")
        };
        assert!(why.contains("of the whole mesh") && kept.bodies().is_empty(), "{why}");
        let solid = super::solid_of(Some(&kept), b"SampleBracket", None).expect("a solid").info;
        assert!(solid.contains("\"apart\":false,\"whole\":null,"), "{solid}");
    }

    /// The page's own calls on three cubes in one file: `paint_body` with no painting kept is refused; `paint` keeps
    /// the painting of the three bodies and gives each facet's body; a body the painting has not is refused, and
    /// the painting kept and every output stay as they were; a body painted anew at a tolerance given takes it, the
    /// report changes and the facets' bodies do not; `solid` builds each body's solid on its own; and a body painted
    /// anew after it lets the STEP built of the painting before go.
    #[test]
    fn the_pages_calls_paint_one_body_anew_and_keep_the_painting_through_a_refusal() {
        let _alone = super::alone();
        let info = || String::from_utf8_lossy(&super::state().info).to_string();
        super::state().forget();
        assert_eq!(super::paint_body(0, 0.0, 0.0, 1), 1);
        assert!(info().contains("no painting kept"), "{}", info());

        super::state().input = super::cubes_stl(&[([0.0; 3], 100.0), ([200.0, 0.0, 0.0], 1.0), ([300.0, 0.0, 0.0], 10.0)]);
        assert_eq!(super::paint(0.0, 0.0, 1), 0, "{}", info());
        assert!(info().contains("\"triangles\":36,\"bodies\":3,"), "{}", info());
        let (glb, report, bodies, tol) = {
            let st = super::state();
            (st.glb.clone(), st.report.clone(), st.bodies.clone(), st.kept.as_ref().expect("kept").bodies()[1].tol)
        };
        assert_eq!((bodies.len(), super::bodies_len()), (4 * 36, 4 * 36));

        assert_eq!(super::paint_body(7, 0.0, 0.0, 1), 1);
        assert!(info().contains("no body 8 to paint: the painting is of 3"), "{}", info());
        {
            let st = super::state();
            assert!(st.kept.as_ref().is_some_and(|k| k.bodies().len() == 3) && st.glb == glb && st.report == report && st.bodies == bodies);
        }

        assert_eq!(super::paint_body(1, 3.0 * tol, 0.0, 1), 0, "{}", info());
        assert!(info().contains("\"bodies\":3,") && info().contains("{\"n\":\"0.2\",\"name\":\"body\","), "{}", info());
        {
            let st = super::state();
            let now: Vec<f64> = st.kept.as_ref().expect("kept").bodies().iter().map(|b| b.tol).collect();
            assert!((now[1] / (3.0 * tol) - 1.0).abs() < 1e-9 && (now[0] / tol - 100.0).abs() < 1e-6, "{now:?} of {tol}");
            assert!(st.report != report && st.bodies == bodies && !st.glb.is_empty());
        }

        super::state().input = b"cubes".to_vec();
        assert_eq!(super::solid(super::check_budget()), 0, "{}", info());
        assert!(info().contains("\"bodies\":3,\"surfaceFaces\":18,") && info().contains("\"apart\":true,\"whole\":null,"), "{}", info());
        assert!(super::state().step.starts_with(b"ISO-10303-21;"));
        assert_eq!(super::paint_body(2, 0.0, 0.0, 1), 0, "{}", info());
        assert!(super::state().step.is_empty() && super::state().kept.is_some());
        super::state().forget();
    }

    /// Seams are barriers to the NG flow's walks: the bracket's largest face, cut across by a seam, is painted as groups
    /// each to one side of it, and the info says how many edges were shut; the classic flow reads none.
    #[test]
    fn seams_part_a_face_of_the_ng_flow_and_the_classic_reads_none() {
        let data = include_bytes!("../../../testdata/SampleBracket.stl");
        let quiet = |_: &str| {};
        let plain = super::run(data, &super::asked(None, None, 1), None, &quiet).expect("painted");
        assert!(!plain.info.contains("\"barriers\""), "{}", plain.info);
        let k = &plain.kept;
        let face = k.painted.groups.iter().max_by_key(|g| g.tris.len()).expect("a group").tris.clone();
        let (pairs, first) = super::cut_of(&k.mesh, &face);
        assert!(pairs.len() > 2, "{} edges cut", pairs.len());
        let cut = super::run_with(data, &super::asked(None, None, 1), &pairs, None, &quiet).expect("painted with seams");
        assert!(cut.info.contains(&format!("\"barriers\":{}", pairs.len())), "{}", cut.info);
        assert!(cut.info.contains(&format!("{} barrier edges shut to the walks", pairs.len())), "{}", cut.info);
        let of: std::collections::HashSet<usize> = face.iter().copied().collect();
        let mut sides = [0, 0];
        for g in &cut.kept.painted.groups {
            let mine: Vec<usize> = g.tris.iter().copied().filter(|t| of.contains(t)).collect();
            if mine.is_empty() {
                continue;
            }
            assert!(mine.iter().all(|&t| first(t) == first(mine[0])), "group {}: on both sides of the seam", g.id);
            sides[usize::from(first(mine[0]))] += mine.len();
        }
        assert!(sides[0] > 0 && sides[1] > 0 && sides[0] + sides[1] == face.len(), "{sides:?} of {}", face.len());
        assert!(cut.kept.painted.groups.len() > k.painted.groups.len());
        // pairs that are no edges of the mesh shut nothing, and the painting is the plain one
        let none = super::run_with(data, &super::asked(None, None, 1), &[(0, 0), (usize::MAX, 3)], None, &quiet).expect("painted");
        assert!(none.info.contains("\"barriers\":0") && none.kept.painted.owner == k.painted.owner, "{}", none.info);
        // the classic flow: the seams given are not read
        let classic = super::run(data, &super::asked(None, None, 0), None, &quiet).expect("painted");
        let given = super::run_with(data, &super::asked(None, None, 0), &pairs, None, &quiet).expect("painted");
        assert!(!given.info.contains("\"barriers\"") && given.kept.painted.owner == classic.kept.painted.owner);
    }

    /// A file that repeats its facets: the page draws the facets the painting counts (triangles_of), so the seams drawn on
    /// them and the groups painted are the plain file's; and the page is told what was left out.
    #[test]
    fn a_file_repeating_its_facets_is_drawn_and_painted_as_without() {
        let data = include_bytes!("../../../testdata/SampleBracket.stl");
        let (head, facets) = data.split_at(84);
        let count = facets.len() / 50;
        let twice: Vec<u8> = facets.chunks(50).flat_map(|f| [f, f].concat()).collect();
        let many = [&head[..80], &(2 * count as u32).to_le_bytes(), &twice].concat();
        let (plain, drawn) = (super::triangles_of(data).unwrap(), super::triangles_of(&many).unwrap());
        assert_eq!((plain.repeated, drawn.repeated), (0, count));
        assert_eq!(drawn.positions, plain.positions);
        let events = std::sync::Mutex::new(Vec::new());
        let tell = |e: &str| events.lock().unwrap().push(e.to_string());
        let options = super::asked(None, None, 1);
        let whole = super::run(data, &options, None, &|_| {}).expect("painted");
        let face = whole.kept.painted.groups.iter().max_by_key(|g| g.tris.len()).expect("a group").tris.clone();
        let (pairs, _) = super::cut_of(&whole.kept.mesh, &face);
        let cut = super::run_with(data, &options, &pairs, None, &|_| {}).expect("painted with seams");
        let same = super::run_with(&many, &options, &pairs, None, &tell).expect("painted with seams");
        assert!(cut.kept.painted.groups.len() > whole.kept.painted.groups.len());
        assert_eq!(same.kept.painted.owner, cut.kept.painted.owner);
        assert_eq!(same.glb, cut.glb);
        let told = events.into_inner().unwrap();
        assert!(told.iter().any(|e| e.contains("\"note\"") && e.contains(&format!("{count} of the {} facets repeat", 2 * count))));
    }

    #[test]
    fn paints_the_sample_bracket() {
        let data = include_bytes!("../../../testdata/SampleBracket.stl");
        let ticks = std::sync::atomic::AtomicUsize::new(0);
        let clock = || ticks.fetch_add(1, std::sync::atomic::Ordering::Relaxed) as f64;
        let events = std::sync::Mutex::new(Vec::new());
        let tell = |e: &str| events.lock().unwrap().push(e.to_string());
        let super::Output { glb, report, info, clouds, overlaps, sharing, .. } =
            super::run(data, &super::asked(None, None, 0), Some(&clock), &tell).expect("painted");
        // the regions' clouds: 20 bytes a point, some points, each at most 64 to a region
        assert!(!clouds.is_empty() && clouds.len().is_multiple_of(20));
        // no two of its regions share a facet
        assert!(overlaps.is_empty() && sharing.is_empty() && info.contains("\"sharing\":[]"));
        assert_eq!(&glb[..4], b"glTF");
        assert!(report.contains("\"groups\""));
        assert!(info.contains("\"tol\""));
        // every step of the flow, timed
        assert!(info.contains("\"n\":\"1\"") && info.contains("\"n\":\"6\"") && !info.contains("\"s\":null"));
        // told as it ran: the first step begun first, the last ended last
        let events = events.into_inner().unwrap();
        assert!(events.first().is_some_and(|e| e.starts_with("{\"t\":\"begun\",\"n\":\"1\"")));
        assert!(events.last().is_some_and(|e| e.starts_with("{\"t\":\"step\",\"n\":\"6\"")));
    }

    #[test]
    fn builds_the_solid_of_the_painting_kept() {
        let data = include_bytes!("../../../testdata/SampleBracket.stl");
        let out = super::run(data, &super::asked(None, None, 1), None, &|_: &str| {}).expect("painted");
        let super::Built { text, info, solid } = super::solid_of(Some(&out.kept), b"SampleBracket", None).expect("a solid");
        assert!(text.starts_with("ISO-10303-21;") && text.contains("FILE_NAME('SampleBracket.step'"));
        // one closed body of 24 faces, read back from the text
        let read = super::step::measure(&super::step::read(&text).expect("read back"));
        assert_eq!(read.bodies.len(), 1);
        assert!(read.bodies[0].closed);
        assert_eq!(read.bodies[0].faces.values().sum::<usize>(), 24);
        assert!(info.contains("\"bodies\":1,") && info.contains("\"closed\":true") && info.contains("\"readBackError\":null"));
        assert!(info.contains("\"readBack\":\"1 body, closed, 24 faces"), "{info}");
        // a valid solid: nothing against its download, its checks' summary given
        assert!(info.contains("\"blockers\":[],\"checks\":\"valid (tolerance "), "{info}");
        // the verdict as the info says it of a file that is no valid solid: part of the solid left out, and a text that
        // does not read back at all
        let (closed, said) = super::verdict_json(&super::step::judge(&text, &super::step::Omitted { faces: 1, ..Default::default() }));
        assert!(closed && said.contains("\"blockers\":[\"the file leaves out 1 face\"],\"checks\":\"valid"), "{said}");
        let (closed, said) = super::verdict_json(&super::step::judge("not a STEP file", &super::step::Omitted::default()));
        assert!(!closed && said.starts_with("\"readBack\":null,\"readBackError\":\""), "{said}");
        assert!(said.contains("\"blockers\":[\"not read back: ") && said.ends_with("],\"checks\":null"), "{said}");
        // the solid line as the command line prints it
        assert!(info.contains("\"solid\":\"1 body, "), "{info}");
        // what it is made of: every edge drawn (its segments' edges each one of them, every one there), every vertex
        let b = untessellator_core::brep::build(&out.kept.mesh, &out.kept.painted).expect("a solid");
        assert!(info.contains(&format!("\"vertices\":{},\"edges\":{},", b.vertices.len(), b.edges.len())), "{info}");
        assert_eq!(solid.vertices.len(), 12 * b.vertices.len());
        assert!(!solid.edges.is_empty() && solid.edges.len().is_multiple_of(32));
        let edge = |r: &[u8]| u32::from_le_bytes([r[28], r[29], r[30], r[31]]) as usize;
        let mut seen: Vec<usize> = solid.edges.chunks(32).map(edge).collect();
        seen.dedup();
        assert_eq!(seen, (0..b.edges.len()).collect::<Vec<_>>());
        // its faces as facets, as many triangles as the info says, none demoted
        assert_eq!(solid.facets.len(), 44 * b.facet_faces());
        assert!(info.contains("\"demoted\":0,\"demotedFacets\":0,") && solid.demotions.is_empty(), "{info}");
        // the volumes: the mesh's as the solid says it, the solid's as read back, a little apart (the mesh's facets cut
        // the round faces' corners)
        let volume = |key: &str| -> f64 {
            let at = info.find(&format!("\"{key}\":")).unwrap_or_else(|| panic!("{key} in {info}")) + key.len() + 3;
            info[at..].split([',', '}']).next().and_then(|n| n.parse().ok()).unwrap_or_else(|| panic!("{key} in {info}"))
        };
        assert_eq!(volume("meshVolume"), b.mesh_volume);
        assert_eq!(volume("volume"), read.bodies[0].volume.clone().expect("measured"));
        let apart = (volume("volume") - volume("meshVolume")).abs() / volume("meshVolume");
        assert!(apart > 0.0 && apart < 1e-3, "{info}");
    }

    /// A cube of two facets a face, painted by hand, its top on a plane far above its facets: that face demoted, its two
    /// facets drawn as a demotion's, where its surfaces missed on the top.
    #[test]
    fn draws_the_faces_demoted() {
        use untessellator_core::surface::Surface;
        let quads: [[[f64; 3]; 4]; 6] = [
            [[0., 0., 0.], [0., 1., 0.], [1., 1., 0.], [1., 0., 0.]],
            [[0., 0., 1.], [1., 0., 1.], [1., 1., 1.], [0., 1., 1.]],
            [[0., 0., 0.], [1., 0., 0.], [1., 0., 1.], [0., 0., 1.]],
            [[0., 1., 0.], [0., 1., 1.], [1., 1., 1.], [1., 1., 0.]],
            [[0., 0., 0.], [0., 0., 1.], [0., 1., 1.], [0., 1., 0.]],
            [[1., 0., 0.], [1., 1., 0.], [1., 1., 1.], [1., 0., 1.]],
        ];
        let normals = [[0., 0., -1.], [0., 0., 1.], [0., -1., 0.], [0., 1., 0.], [-1., 0., 0.], [1., 0., 0.]];
        let p: Vec<f64> = quads.iter().flat_map(|q| [q[0], q[1], q[2], q[0], q[2], q[3]]).flatten().collect();
        let mesh = super::Mesh::new(p).expect("a mesh");
        let groups = (0..6)
            .map(|k| super::painting::Group {
                id: k,
                tris: vec![2 * k, 2 * k + 1],
                surface: Some(Surface::Plane {
                    origin: if k == 1 { [0., 0., 1.0 + 1000.0 * mesh.exact()] } else { quads[k][0] },
                    normal: normals[k],
                }),
                patch: None,
                max_deviation: 0.0,
                tol: None,
            })
            .collect();
        let painted = super::painting::Painted { fills: 6, groups, owner: (0..12).map(|t| t / 2).collect(), unpainted: 0 };
        let kept =
            super::Kept { mesh, painted, face_tol: untessellator_core::measurements::FaceTol::Chord, basis: super::Basis::default(), apart: None };
        let super::Built { info, solid, .. } = super::solid_of(Some(&kept), b"cube", None).expect("a solid");
        assert!(info.contains("\"demoted\":1,\"demotedFacets\":2,"), "{info}");
        // two triangles, demotion 0's; the demotion where it was given up, on the top, of two facet faces
        assert_eq!(solid.facets.len(), 2 * 44);
        for r in solid.facets.chunks(44) {
            assert_eq!(&r[36..44], &[0, 0, 0, 0, 0, 0, 0, 0]);
        }
        let f = |i: usize| f32::from_le_bytes([solid.demotions[i], solid.demotions[i + 1], solid.demotions[i + 2], solid.demotions[i + 3]]);
        assert_eq!(solid.demotions.len(), 16);
        assert_eq!((f(8), solid.demotions[12]), (1.0, 2));
        // the borders against the surfaces, judged within a facet's reach: the top's corners close there
        let (faults, info) = super::faults_of(Some(&kept)).expect("judged");
        assert!(info.contains("\"corners\":8,\"cornersUnclosed\":0,"), "{info}");
        assert!(faults.corners.is_empty() && faults.vertices.is_empty());
    }

    #[test]
    fn no_solid_before_any_painting() {
        let e = super::solid_of(None, b"part", None).expect_err("nothing painted");
        assert!(e.why.contains("no painting") && e.defects.is_empty(), "{e:?}");
        let e = super::faults_of(None).err().expect("nothing painted");
        assert!(e.contains("no painting"), "{e}");
    }

    /// The borders against the surfaces of the sample painted: the counts the report gives, as many records as they
    /// count, each of them where its two groups (or more) are.
    #[test]
    fn locates_the_faults_of_the_painting_kept() {
        let data = include_bytes!("../../../testdata/SampleBracket.stl");
        let out = super::run(data, &super::asked(None, None, 1), None, &|_: &str| {}).expect("painted");
        let (faults, info) = super::faults_of(Some(&out.kept)).expect("judged");
        let borders = out.report.split("\"borders\": ").nth(1).and_then(|r| r.split("},").next()).expect("the report's borders");
        let count = |json: &str, key: &str| -> usize {
            let at = json.find(&format!("\"{key}\":")).unwrap_or_else(|| panic!("{key} in {json}")) + key.len() + 3;
            json[at..].split([',', '}']).next().and_then(|n| n.parse().ok()).unwrap_or_else(|| panic!("{key} in {json}"))
        };
        for key in ["vertices", "on", "tangent", "misplaced", "unclosed", "corners", "cornersUnclosed", "pairs", "heldReach", "heldFacing"] {
            assert_eq!(count(&info, key), count(borders, key), "{key}: {info} against {borders}");
        }
        let off = count(&info, "tangent") + count(&info, "misplaced") + count(&info, "unclosed");
        assert_eq!(faults.vertices.len(), 40 * off);
        assert_eq!(faults.corners.len(), 32 * count(&info, "cornersUnclosed"));
        assert_eq!(faults.pairs.len(), 12 * count(&info, "heldReach"));
        let groups = out.kept.painted.groups.len() as u32;
        for r in faults.vertices.chunks(40) {
            let u = |i: usize| u32::from_le_bytes([r[i], r[i + 1], r[i + 2], r[i + 3]]);
            assert!(u(0) <= 2 && u(4) < groups && u(8) < groups, "{r:?}");
        }
    }

    #[test]
    fn refuses_the_solid_of_an_open_mesh_painted() {
        // the sample bracket with its first facet left out: a hole, no closed solid
        let positions = super::stl::parse(include_bytes!("../../../testdata/SampleBracket.stl")).expect("read");
        let kept = &positions[9..];
        let mut data = vec![0u8; 80];
        data.extend(u32::try_from(kept.len() / 9).expect("count").to_le_bytes());
        for facet in kept.chunks(9) {
            data.extend([0u8; 12]);
            data.extend(facet.iter().flat_map(|&x| (x as f32).to_le_bytes()));
            data.extend([0u8; 2]);
        }
        let out = super::run(&data, &super::asked(None, None, 1), None, &|_: &str| {}).expect("painted all the same");
        let e = super::solid_of(Some(&out.kept), b"open", None).expect_err("no solid");
        // the builder's reason, and where: the three edges round the hole
        assert!(e.why.contains("not closed"), "{e:?}");
        assert_eq!(e.defects.len(), 3 * 40);
        assert!(e.defects.chunks(40).all(|r| r[..4] == [0, 0, 0, 0] && f32::from_le_bytes([r[28], r[29], r[30], r[31]]).is_nan()));
        // its borders judged all the same: no shell is built for them
        let (_, info) = super::faults_of(Some(&out.kept)).expect("judged");
        assert!(info.starts_with("{\"vertices\":"), "{info}");
    }

    /// The solid built from the surfaces of the sample painted (surfaces_solid_of): its records as many as its edges and
    /// vertices, each edge's groups the painting's, none away from the mesh past its tolerance; its gaps measured
    /// (gap.rs) add and take next to nothing. The sample with a facet left out, which the mesh build refuses, built all
    /// the same, with no volume of the mesh's own; nothing painted, nothing built, and why.
    #[test]
    fn builds_the_solid_of_the_painting_kept_from_its_surfaces() {
        let data = include_bytes!("../../../testdata/SampleBracket.stl");
        let out = super::run(data, &super::asked(None, None, 1), None, &|_: &str| {}).expect("painted");
        let (text, solid) = super::surfaces_solid_of(Some(&out.kept), b"SampleBracket", None).expect("a solid");
        assert!(text.starts_with("ISO-10303-21;") && text.contains("FILE_NAME('SampleBracket.step'"));
        let info = &solid.info;
        assert!(info.contains("\"bodies\":1,") && info.contains("\"closed\":true") && info.contains("\"blockers\":[],"), "{info}");
        assert!(info.contains("\"pastEdges\":0,\"pastVertices\":0,\"worst\":null"), "{info}");
        let count = |key: &str| -> usize {
            let at = info.find(&format!("\"{key}\":")).unwrap_or_else(|| panic!("{key} in {info}")) + key.len() + 3;
            info[at..].split([',', '}']).next().and_then(|n| n.parse().ok()).unwrap_or_else(|| panic!("{key} in {info}"))
        };
        assert_eq!(solid.edge_info.len(), 40 * count("edges"));
        assert_eq!(solid.vertices.len(), 28 * count("vertices"));
        assert_eq!(count("closedForm") + count("contacts") + count("bridged"), count("edges"));
        let ids: Vec<u32> = out.kept.painted.groups.iter().map(|g| g.id as u32).collect();
        for r in solid.edge_info.chunks(40) {
            let u = |i: usize| u32::from_le_bytes([r[i], r[i + 1], r[i + 2], r[i + 3]]);
            assert!(u(0) <= 2 && ids.contains(&u(4)) && ids.contains(&u(8)) && u(36) <= 2, "{r:?}");
        }
        let edge = |r: &[u8]| u32::from_le_bytes([r[28], r[29], r[30], r[31]]) as usize;
        let mut seen: Vec<usize> = solid.edges.chunks(32).map(edge).collect();
        seen.dedup();
        assert_eq!(seen, (0..count("edges")).collect::<Vec<_>>());
        // the gaps: what the faces add and take, next to nothing against the part's volume
        let (facets, _, gaps) = super::gap::gaps_of(&out.kept.mesh, &solid.gaps).expect("measured");
        assert_eq!(facets.len(), 4 * out.kept.mesh.count);
        let volume = |json: &str, key: &str| -> f64 {
            let at = json.find(&format!("\"{key}\":")).unwrap_or_else(|| panic!("{key} in {json}")) + key.len() + 3;
            json[at..].split([',', '}']).next().and_then(|n| n.parse().ok()).unwrap_or_else(|| panic!("{key} in {json}"))
        };
        let whole = volume(info, "meshVolume");
        // the totals: the info's last fields, after its faces'
        let total = |key: &str| -> f64 {
            let at = gaps.rfind(&format!("\"{key}\":")).unwrap_or_else(|| panic!("{key} in {gaps}")) + key.len() + 3;
            gaps[at..].split([',', '}']).next().and_then(|n| n.parse().ok()).unwrap_or_else(|| panic!("{key} in {gaps}"))
        };
        assert!(total("added").abs() < 1e-3 * whole && total("removed").abs() < 1e-3 * whole, "{gaps}");

        // the sample with its first facet left out: no solid for the mesh build, one from the surfaces
        let positions = super::stl::parse(data).expect("read");
        let kept = &positions[9..];
        let mut open = vec![0u8; 80];
        open.extend(u32::try_from(kept.len() / 9).expect("count").to_le_bytes());
        for facet in kept.chunks(9) {
            open.extend([0u8; 12]);
            open.extend(facet.iter().flat_map(|&x| (x as f32).to_le_bytes()));
            open.extend([0u8; 2]);
        }
        let out = super::run(&open, &super::asked(None, None, 1), None, &|_: &str| {}).expect("painted all the same");
        assert!(super::solid_of(Some(&out.kept), b"open", None).is_err(), "the mesh build refuses it");
        let (_, solid) = super::surfaces_solid_of(Some(&out.kept), b"open", None).unwrap_or_else(|e| panic!("refused: {e}"));
        assert!(
            solid.info.contains("\"bodies\":1,") && solid.info.contains("\"closed\":true") && solid.info.contains("\"meshVolume\":null,"),
            "{}",
            solid.info
        );

        let e = super::surfaces_solid_of(None, b"part", None).expect_err("nothing painted");
        assert!(e.contains("no painting") && e.contains("\"at\":null"), "{e}");
    }

    #[test]
    fn names_the_solid_with_any_letters() {
        let data = include_bytes!("../../../testdata/SampleBracket.stl");
        let out = super::run(data, &super::asked(None, None, 1), None, &|_: &str| {}).expect("painted");
        for name in ["O'Brien's bracket ä\\1", "äö", ""] {
            let text = super::solid_of(Some(&out.kept), name.as_bytes(), None).expect("a solid").text;
            let read = super::step::read(&text).expect("read back");
            assert_eq!(super::step::measure(&read).bodies.len(), 1, "{name}");
            println!("{name:?}: {}", text.lines().find(|l| l.starts_with("FILE_NAME")).unwrap_or(""));
        }
        // not UTF-8: "part"
        let text = super::solid_of(Some(&out.kept), &[0xff, 0xfe], None).expect("a solid").text;
        assert!(text.contains("FILE_NAME('part.step'"));
    }

    #[test]
    fn outlines_the_regions_that_share_facets() {
        // a strip of four squares along x, two facets each
        let square = |x: f64| [[x, 0.0, 0.0], [x + 1.0, 0.0, 0.0], [x + 1.0, 1.0, 0.0], [x, 0.0, 0.0], [x + 1.0, 1.0, 0.0], [x, 1.0, 0.0]];
        let mesh = super::Mesh::new((0..4).flat_map(|i| square(f64::from(i))).flatten().collect()).expect("a mesh");
        let region = |support: Vec<usize>| super::painting::Region {
            surface: untessellator_core::surface::Surface::Plane { origin: [0.0; 3], normal: [0.0, 0.0, 1.0] },
            support,
            tol: 0.01,
            kept: false,
            cloud: Vec::new(),
        };
        // two squares each, the second shared: six edges round each region; the fourth square's region shares none
        let regions = [region(vec![0, 1, 2, 3]), region(vec![2, 3, 4, 5]), region(vec![6, 7])];
        let sharing = super::sharing_of(&mesh, &regions);
        assert_eq!(sharing.iter().map(|v| v.support[0]).collect::<Vec<_>>(), [0, 2]);
        let out = super::overlaps_of(&mesh, &sharing);
        assert_eq!(out.len(), 12 * 24);
        assert!(super::sharing_of(&mesh, &[region(vec![0, 1, 2, 3]), region(vec![4, 5, 6, 7])]).is_empty());
    }

    #[test]
    fn finds_the_sample_brackets_planes() {
        let data = include_bytes!("../../../testdata/SampleBracket.stl");
        let (owner, info) = super::detect_planes(data, None, None).expect("detected");
        let planes = owner.iter().filter(|&&o| o != u32::MAX).map(|&o| o as usize).max().map_or(0, |m| m + 1);
        assert!(planes > 0, "{info}");
        assert!(info.contains(&format!("\"planes\":{planes},")), "{info}");
    }

    #[test]
    fn reads_how_alike_facets_side_by_side_are() {
        // two squares along x, the second twice as long, two facets each
        let strip = [[0.0, 1.0], [1.0, 3.0]].iter().flat_map(|&[x, y]| [x, 0., 0., y, 0., 0., y, 1., 0., x, 0., 0., y, 1., 0., x, 1., 0.]).collect();
        let mesh = super::Mesh::new(strip).unwrap();
        let (sides, ..) = super::likeness_of(&mesh).unwrap();
        // a square's halves are the same; across the squares' shared side, the facets' own score; none at the border
        assert_eq!((sides[0][2], sides[1][0]), (1.0, 1.0));
        let across = untessellator_core::similarity::score(&mesh, 0, 3) as f32;
        assert!(across < 1.0);
        assert_eq!((sides[0][1], sides[3][2]), (across, across));
        assert!([sides[0][0], sides[1][1], sides[2][1]].iter().all(|s| s.is_nan()));
        // every neighbour of a real part is met across a side
        let bracket = super::mesh_of(include_bytes!("../../../testdata/SampleBracket.stl")).unwrap();
        let (sides, like, info) = super::likeness_of(&bracket).unwrap();
        for (s, beside) in sides.iter().zip(&bracket.adjacency) {
            assert_eq!(s.iter().filter(|s| (0.0..=1.0).contains(*s)).count(), beside.len());
        }
        // the groups the page draws: each facet in one, the best first, their perimeters' sides all given
        assert_eq!(like.groups.iter().map(|g| g.facets).sum::<usize>(), bracket.count);
        assert!(like.groups.windows(2).all(|g| g[0].value() >= g[1].value()));
        assert_eq!(like.perimeters.iter().map(|p| p.sides).sum::<usize>(), like.outlines.len());
        assert!(info.starts_with(&format!("{{\"facets\":{},", bracket.count)), "{info}");
    }

    #[test]
    fn a_broken_file_is_an_error() {
        assert!(super::run(b"solid nothing", &super::asked(None, None, 1), None, &|_| {}).is_err());
    }

    #[test]
    fn reads_the_triangles_of_an_stl_and_an_openctm_file() {
        // the preview's facets, nine numbers each, as many as the mesh the painting reads
        let data = include_bytes!("../../../testdata/SampleBracket.stl");
        let corners = super::triangles_of(data).unwrap().positions;
        assert!(corners.len().is_multiple_of(9));
        assert_eq!(corners.len() / 9, super::mesh_of(data).unwrap().count);
        // an OpenCTM file (in the stls_collection submodule, when checked out)
        let ctm = concat!(env!("CARGO_MANIFEST_DIR"), "/../../stls_collection/unannotated/gears/stlhardwareparts_pawl.ctm");
        if let Ok(data) = std::fs::read(ctm) {
            let corners = super::triangles_of(&data).unwrap().positions;
            assert!(!corners.is_empty() && corners.len().is_multiple_of(9));
            assert_eq!(corners.len() / 9, super::mesh_of(&data).unwrap().count);
        }
        assert!(super::triangles_of(b"OCTM").is_err());
    }
}

/// The B-rep check as the page runs it ([`solid_of`]): its report in the info, and the file of a solid it does not
/// repair the unchecked build's.
#[cfg(test)]
mod check_tests {
    use super::{Basis, Built, Kept, painting, pipeline, solid_of, step};
    use untessellator_core::measurements::FaceTol;
    use untessellator_core::mesh::Mesh;
    use untessellator_core::surface::Surface;
    use untessellator_core::watch::Watch;
    use untessellator_shapes::gridded_box;

    /// A 4 x 4 x 4 box with a strip `share` x its tolerance wide across its top after x = 2, its six sides painted on
    /// their planes but the strip on a plane of its own, tilted by `tilt` radians about the strip's edge.
    fn strip_on_the_top(share: f64, tilt: f64) -> Kept {
        let plain: Vec<f64> = (0..=4).map(f64::from).collect();
        let width = share * Mesh::new(gridded_box([&plain, &plain, &plain])).unwrap().exact();
        let mut xs = plain.clone();
        xs.insert(3, 2.0 + width);
        let mesh = Mesh::new(gridded_box([&xs, &xs, &xs])).unwrap();
        let ends = |k: usize, f: fn(f64, f64) -> f64, from: f64| {
            (0..mesh.count).flat_map(|t| (0..3).map(move |c| (t, c))).map(|(t, c)| mesh.corner(t, c)[k]).fold(from, f)
        };
        let (lo, hi): (Vec<f64>, Vec<f64>) =
            ((0..3).map(|k| ends(k, f64::min, f64::INFINITY)).collect(), (0..3).map(|k| ends(k, f64::max, f64::NEG_INFINITY)).collect());
        let mut owner = vec![-1i64; mesh.count];
        let mut groups = Vec::new();
        let on_strip = |t: usize| (0..3).all(|c| (2.0..=2.0 + width).contains(&mesh.corner(t, c)[0]) && mesh.corner(t, c)[2] == hi[2]);
        for k in 0..3 {
            for high in [false, true] {
                let at = if high { hi[k] } else { lo[k] };
                let tris: Vec<usize> = (0..mesh.count).filter(|&t| (0..3).all(|c| mesh.corner(t, c)[k] == at) && !on_strip(t)).collect();
                let (mut normal, mut origin) = ([0.0; 3], [0.0; 3]);
                normal[k] = if high { 1.0 } else { -1.0 };
                origin[k] = at;
                for &t in &tris {
                    owner[t] = groups.len() as i64;
                }
                groups.push(painting::Group {
                    id: groups.len(),
                    tris,
                    surface: Some(Surface::Plane { origin, normal }),
                    patch: None,
                    max_deviation: 0.0,
                    tol: None,
                });
            }
        }
        let strip: Vec<usize> = (0..mesh.count).filter(|&t| on_strip(t)).collect();
        for &t in &strip {
            owner[t] = groups.len() as i64;
        }
        let surface = Some(Surface::Plane { origin: [2.0, 0.0, 4.0], normal: [-tilt.sin(), 0.0, tilt.cos()] });
        groups.push(painting::Group { id: groups.len(), tris: strip, surface, patch: None, max_deviation: 0.0, tol: None });
        let painted = painting::Painted { owner, groups, ..Default::default() };
        Kept { mesh, painted, face_tol: FaceTol::Chord, basis: Basis::default(), apart: None }
    }

    /// The same, painted as one body apart: its check states no finer tolerance, so a face is to be given up.
    fn strip_on_a_body_apart(share: f64, tilt: f64) -> Kept {
        let mut kept = strip_on_the_top(share, tilt);
        let whole = &kept.mesh;
        let positions: Vec<f64> = (0..whole.count).flat_map(|t| (0..3).flat_map(move |c| whole.corner(t, c))).collect();
        let area = whole.areas.iter().sum();
        let body = pipeline::BodyPainted {
            mesh: Mesh::new(positions).unwrap(),
            facets: (0..whole.count).collect(),
            diagonal: whole.diagonal,
            tol: whole.on_rel * whole.diagonal,
            on_rel: whole.on_rel,
            settings: Default::default(),
            bends: None,
            no_chords: false,
            regions: 0..0,
            groups: 0..kept.painted.groups.len(),
            worst_rel: 0.0,
            rms_rel: 0.0,
            share: [1.0, 0.0, 0.0, 0.0],
            area,
            surfaced: area,
            fills: 0,
        };
        let deviation = untessellator_core::measurements::measure(whole, &kept.painted, &Watch::none());
        kept.apart = Some(super::Apart { bodies: vec![body], regions: Vec::new(), deviation, settings: Default::default() });
        kept
    }

    /// The STEP text of the solid built unchecked.
    fn unchecked(kept: &Kept, name: &str) -> String {
        let (b, _) = pipeline::solid(&kept.mesh, &kept.painted, kept.bodies(), &Watch::none()).unwrap();
        step::write_reported(&b, name).0
    }

    #[test]
    fn a_valid_solid_is_checked_once_and_left_as_it_is() {
        let quiet = |_: &str| {};
        let out = super::run(include_bytes!("../../../testdata/SampleBracket.stl"), &super::asked(None, None, 1), None, &quiet).expect("painted");
        let Built { text, info, .. } = solid_of(Some(&out.kept), b"SampleBracket", None).expect("a solid");
        assert!(info.contains("\"check\":{\"rounds\":1,\"givenUp\":0,\"area\":0e0,\"ended\":\"clean\",\"kept\":false,\"kinds\":[]}"), "{info}");
        assert!(info.contains("\"blockers\":[]") && !info.contains("by the check"), "{info}");
        assert_eq!(text, unchecked(&out.kept, "SampleBracket"));
    }

    /// Edges shorter than the tolerance (the strip's ends): the solid states a finer one, valid with nothing given up.
    #[test]
    fn a_solid_repaired_by_a_finer_tolerance_gives_nothing_up() {
        for share in [1.5, 0.6] {
            let kept = strip_on_the_top(share, 1e-3);
            let Built { text, info, .. } = solid_of(Some(&kept), b"strip", None).expect("a solid");
            assert!(info.contains("\"check\":{\"rounds\":1,\"givenUp\":0,\"area\":0e0,\"ended\":\"clean\",\"kept\":true,\"kinds\":[]}"), "{info}");
            assert!(info.contains("\"blockers\":[]") && !info.contains("by the check") && !info.contains("\"fails\":true"), "{info}");
            assert_ne!(text, unchecked(&kept, "strip"));
        }
    }

    #[test]
    fn a_solid_the_check_repairs_says_so() {
        let kept = strip_on_a_body_apart(1.5, 1e-3);
        let Built { text, info, .. } = solid_of(Some(&kept), b"strip", None).expect("a solid");
        assert!(
            info.contains("\"check\":{\"rounds\":2,\"givenUp\":1,")
                && info.contains("\"ended\":\"clean\",\"kept\":true,\"kinds\":[\"vertices-coincide\"]}"),
            "{info}"
        );
        assert!(info.contains("\"budget\":1.5e1,\"budgetDefault\":1.5e1}"), "{info}");
        assert!(!info.contains("\"fails\":true"), "{info}");
        assert!(
            info.contains("\"blockers\":[]") && info.contains("1 given up by the check") && info.contains("\"reason\":\"vertices-coincide\""),
            "{info}"
        );
        assert_ne!(text, unchecked(&kept, "strip"));
    }

    #[test]
    fn a_solid_the_check_does_not_repair_is_the_one_first_built() {
        // at 5%: a whole side, a sixth of the area, would be next
        let kept = strip_on_a_body_apart(0.6, 1e-3);
        let Built { text, info, .. } = super::solid_with(Some(&kept), b"strip", None, 0.05).expect("a solid");
        assert!(info.contains("\"givenUp\":1,") && info.contains("\"ended\":\"budget\",\"kept\":false,\"kinds\":[]}"), "{info}");
        assert!(info.contains("and did not repair the file: nothing kept") && !info.contains("\"blockers\":[]"), "{info}");
        // what fails it, located: the kind, where, the faces there and their groups and edges
        assert!(info.contains("{\"name\":\"vertices-coincide\",\"fails\":true,\"warns\":false,\"all\":"), "{info}");
        assert!(info.contains("\"text\":\"vertex #") && !info.contains("\"faces\":[]"), "{info}");
        assert!(info.contains("\"foundFaces\":{\"") && info.contains("\"surface\":true,\"edges\":["), "{info}");
        assert_eq!(text, unchecked(&kept, "strip"));
    }

    #[test]
    fn the_budget_the_page_gives_decides_the_repair() {
        // repaired at the default; with no budget the strip may not go, the solid as first built and refused
        let kept = strip_on_a_body_apart(1.5, 1e-3);
        let none = super::solid_with(Some(&kept), b"strip", None, super::budget_of(0.0).expect("a budget")).expect("a solid");
        assert!(none.info.contains("\"givenUp\":0,") && none.info.contains("\"ended\":\"budget\",\"kept\":false,"), "{}", none.info);
        assert!(none.info.contains("\"budget\":0e0,\"budgetDefault\":1.5e1}") && !none.info.contains("\"blockers\":[]"), "{}", none.info);
        assert_eq!(none.text, unchecked(&kept, "strip"));
        let some = super::solid_with(Some(&kept), b"strip", None, super::budget_of(2.0).expect("a budget")).expect("a solid");
        assert!(some.info.contains("\"ended\":\"clean\",\"kept\":true,") && some.info.contains("\"budget\":2e0,"), "{}", some.info);
        assert_eq!(super::check_budget(), 15.0);
        for bad in [-1.0, 100.5, f64::NAN, f64::INFINITY] {
            let e = super::budget_of(bad).expect_err("out of range");
            assert!(e.starts_with("the B-rep check's budget is a share of the area from 0 to 100%"), "{e}");
        }
        assert_eq!(super::budget_of(100.0), Ok(1.0));
    }
}
