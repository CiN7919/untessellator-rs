# RFC 0005: Patches: a freeform face painted by hand as a NURBS surface, and written to STEP

- Status: approved 2026-12-22; implemented 2026-12-22 in the six stages of section 9. Section 11 says what it
  leaves: no flow or flag makes a patch, no closed or periodic patch, no meeting curve for a patch in Surfaces, a
  fixed fairing weight, and a parametric fit where a geometric one would need smaller nets. Section 13 (read from the
  facets, asked for) added 2026-12-30.
- Depends on: the barriers drawn by hand (`painting::Barriers`, the page's Barriers state), the Edit state
  (`web/wasm/src/edit.rs`, `web/edit.js`), the solid (`brep.rs`) and its STEP (`untessellator-export`).
- Touches: new `nurbs.rs` and `patch.rs` in the core; `painting.rs` (`Group`, `painted`), `measurements.rs`,
  `pipeline.rs` (bodies), `brep.rs`, `brep/faults.rs`; the export's `step.rs`, `step/seams.rs`, `report.rs`; the
  module's `edit.rs`, `lib.rs`, `gap.rs`; the page's `edit.js`, `app.js`, `worker.js`, `index.html`, `style.css`;
  `tests/brep.rs`, `tests/watch.rs`, `tests/memory.rs`, the export's `tests/step.rs`; the READMEs and `docs/agents/`.
- Not ported from the studio: there is no JavaScript source for it.

## 1. Motivation

The painters read five analytic kinds. A face that is none of them (a blend of changing radius, a sculpted grip, a
blade) is painted as slivers of cylinders and cones, or not at all, and the solid keeps it as facets. A person can
see where such a face ends. With the seams they draw as barriers, the face is a space the barriers and the creases
close: one click should make it one face on one surface.

Manual only in this round: no pipeline and no command-line flag makes a patch (since then: section 13).

## 2. What the user does

1. **Barriers**: draws the seams round the freeform face, as today.
2. **Edit**, the new tool **Add patch**: the space under the pointer is lit (every facet reached from the facet
   under it without crossing a seam or a crease). A click fits one surface to it and makes it a region, "Patch N":
   one step to undo. It takes the facets other regions hold in that space, as the brush does. A fit refused changes
   nothing and says why.
3. **Surfaces** (which applies the edits): a patch chosen is drawn whole, with its control net and its knot lines;
   the dashboard gives its degrees, its net's size, both knot vectors, its worst and RMS deviation.
4. **STEP**: the patch is a face on a `B_SPLINE_SURFACE_WITH_KNOTS`.

## 3. How a patch is carried: beside `Surface`, not in it

`surface::Surface` is `Copy`, and every painter, fitter and walk matches on it. A variant holding control points
would end `Copy` and add an arm to each of those matches, for code that never meets a patch.

So `Surface` and `Kind` do not change. A patch is a `nurbs::Nurbs`, and:

- `painting::Group` gets `patch: Option<Nurbs>`. A group with a patch has `surface: None`, so everything that
  knows only the analytic kinds reads it as it reads a freeform group today. `Group::kind()` stays `None` for it;
  `group_name` says "Patch N".
- `painting::painted` keeps its signature and makes no patch: it calls `painted_with` with none. A new
  `painting::painted_with(mesh, regions, patches: &[Patched], watch)` takes the patches too, each a
  `Patched { surface, facets, tol }`; each connected part a group, as a region's are, after the regions' groups and
  before those with no surface. A facet a patch names is the patch's, whatever region holds it; one two patches
  name, the first one's. The group's `max_deviation` is its farthest corner from its foot on the patch.
- `type_counts` counts no patch (not among the freeform groups); `patch_count` counts them. `Nurbs::bytes()` is
  counted with a group's facets in the ledger.
- `painting::Region` does not change: the painters' regions never hold a patch.

**The invariant:** a painting with no patch gives the same output as before this RFC, byte for byte: the report,
the GLB, the STEP. `ci/equivalence.sh` proves it (section 10).

## 4. `nurbs.rs`: the surface

A tensor-product B-spline surface, clamped, non-rational (every weight 1: a least-squares fit gains nothing from
weights), of degree 3 x 3 as fitted; the type holds any degree up to `MAX_DEGREE`.

    pub struct Nurbs {
        degree: [usize; 2],
        count: [usize; 2],            // control points along u, along v
        control: Vec<V3>,             // count[0] x count[1], u outer: control[i * count[1] + j]
        knots: [Vec<f64>; 2],         // in full, each repeated as many times as it counts
        seeds: Vec<([f64; 2], V3)>,   // where `nearest` starts from, made with the surface
    }

- Whether numbers make one (`formed`): the degrees, the counts, the knots' number, order, clamped ends and inner
  multiplicities, finite numbers. `Nurbs::new(degree, count, control, knots, watch)` makes one only from numbers
  `formed` accepts (None otherwise), so every `Nurbs` is well formed. Its fields are private, read through
  `degree()`, `count()`, `control()`, `knots()`: the seeds `nearest` starts from are made with it and must stay its
  own. (A malformed surface for the export's tests is a malformed `FaceSurface::BSpline`, which carries plain
  numbers.) Its answers never panic; a point that is not finite has no foot.
- Its point and first and second derivatives at (u, v); its normal there (`Su x Sv`, unit).
- The nearest point to a point of space (`nearest`): Newton on (u, v) from a start given, or from the nearest of a
  grid of its points (the seeds: each span divided alike, at most 31 values each way, so at most 961 points, made
  once with the surface); halved steps, a bounded number of them. Bounded whatever the net's size, it needs no watch,
  so the signed `distance(q)` and `normal(q)` are shaped exactly as `Surface`'s, which is all the solid's builder
  asks of a surface.
- Past its domain's edge the surface goes on as the end span's polynomial does, up to a twentieth of the domain's
  width (about the margin of section 5.3); a point whose foot lies farther out is measured to the edge of that reach.
  So a border vertex a hair outside still has a distance and a normal that change smoothly.
- Its lines to draw: an iso-parameter line as points; the grid of points and normals over the domain; the knots'
  distinct values each way (`breaks`, where the knot lines run). `flipped`: the same surface, its normal the other
  way (v run backwards), for section 5.3's last step.
- The B-spline basis (`basis`, `eval`, `span_steps`, `MAX_DEGREE`) moves here from `brep.rs`, which uses it from
  here: one basis in the core. That move changes no output.

## 5. `patch.rs`: from facets to a surface

### 5.1 The space

    pub fn space(mesh, seed, barriers: Option<&Barriers>, owner: Option<&[usize]>, watch) -> Result<Vec<usize>, Error>

The facets reached from `seed` across the mesh's edges, never across one the barriers shut (`Barriers::shut`), one
folded by the crease angle or more, or one that does not lie between exactly two facets; with `owner` (each
facet's region), never across an edge between two owners either, so painted regions bound the space. The crease angle is the
core's own (the one `borders.rs` cuts its chains at, 30 degrees): one constant, not a second copy. Sorted.

### 5.2 The parameters

The region's corners welded into vertices (by the mesh's rule, 1e-6 of the diagonal, over the region's facets
alone), its border loops found. Refused: no facet (`Empty`), not in one piece (`Apart`), no border (`Closed`), an edge
of the region with more than two of its facets, two facets turned against each other, a border touching itself at a
vertex, or a handle (V - E + F is not 2 less the loops) (`Tangled`), and a region that goes all round as a tube does
(`Round`): a hole whose loop turns by less than half a turn within the surface (pi less the angle sum, summed over
its vertices: -2 pi round a hole in a plane, 0 round a tube's end).

Floater's mean-value parameterisation (M. S. Floater, "Mean value coordinates", 2003): each inner vertex the
weighted mean of its neighbours, the weight of neighbour j of vertex i
`(tan(a/2) + tan(b/2)) / |vi - vj|`, a and b the angles at i either side of the edge. The weights are positive, so
with the border on a convex polygon the map folds nowhere, however the region bends in space.

- The outer border is the longest loop; the others are holes, and their vertices are unknowns like the inner ones.
- A hole is closed for the map, so its border's vertices have neighbours all round: by a vertex at its middle where all
  of the outline is seen from there, else (a chevron, an L) by triangles between its own vertices (`patch/fill.rs`).
  Facets from the middle of such a hole lie over one another, and the map was drawn aside about it: on bent strips with
  a chevron cut through, the fit lay 0.004 mm off on a finer net, 0.0005 mm on the uncut strip's net since.
- The outer border's corners: its vertices where it turns by the crease angle or more within the surface (pi less
  the sum of the region's facets' angles at the vertex), convex ones only. With three or more, the border goes onto
  the convex polygon inscribed in the unit circle whose vertices are those corners, each placed by the border's
  length up to it, and the vertices between two corners along the side by chord length. With fewer, onto the circle
  itself by length.
- Solved by BiCGSTAB (the system is not symmetric), asking the watch; not converged in its bounded steps
  (20 000): refused (`Unsolved`).
- The polygon is turned so its longest side lies along u.

### 5.3 The fit

- The domain: the parameters' box, a margin wider on each side (a twentieth of the box), so the face lies inside
  its surface and no border vertex sits on the surface's edge.
- Least squares on the region's vertices (each once), with a thin-plate fairing term just large enough to decide
  what the data leaves free: the margin, a hole, a span with too few vertices. The system is symmetric and positive
  definite; a pivot that says otherwise: refused.
- It starts as one span each way (4 x 4 control points). While some vertex lies farther than the tolerance, the
  spans holding such vertices are halved and it is fitted again: along the way the surface bends most at the vertex
  (its second derivative that way times the span's width squared), along both where the two are within a factor of
  two. (Changed in stage 2 from halving both ways always: a surface bending one way only, a cylinder's, got four times
  the net it needs.) The first net that holds every
  vertex is the answer: the coarsest. Past the cap (no more unknowns than half the vertices, at least 16, and a
  bounded number of halvings): refused, with the worst distance and where.
- After each fit, up to three rounds of parameter correction: each vertex's parameters moved to its foot on the
  surface, and the surface fitted again, while the worst distance falls and is past the tolerance.
- What the data can set along each way (stage 3): the rows of vertices across it, one more than the facets crossing
  it (the parameters' extent along it over the median facet's). A cubic along a way needs a row of data for each
  control point (Schoenberg and Whitney); with no more rows than control points the surface along that way is the
  fit's choice, not the data's. So a span is halved along a way only while the net keeps fewer control points along
  it than there are rows (the spans whose vertices lie farthest out first); where the net has as many control points
  as rows, the corrections keep each vertex's parameter along that way (its foot's move along it is the surface's
  error, not where the vertex belongs); and with one way of fewer rows than a cubic's four control points, the
  fairing keeps the bend along that way and the twist and leaves out the bend along the other, so between the rows
  the surface runs straight, as the facets do, and the curve the rows draw is the data's (the thin plate would
  flatten it, the rows being far apart). Without this a strip of
  facets one or two wide, or a face of long slivers, came out folded or bulging between its vertices while holding
  every vertex: its two rows' parameters, corrected from a coarse surface, spread over the domain, the net was
  halved across past its rows, and the surface lay up to hundreds of tolerances off the facets between them.
- Its normal is turned the way the region's facets face.

      pub fn fit(mesh, facets, tol, watch) -> Result<Patch, Refused>
      pub struct Patch { pub surface: Nurbs, pub worst: f64, pub at: V3, pub rms: f64, pub vertices: usize }
      pub enum Refused { Empty, Apart, Closed, Round, Tangled, Unsolved, Loose { worst, at, net }, NoTolerance,
                         Stopped(watch::Error) }

  `Refused::why()` gives the sentence the page says. A hand's patch holds its vertices within the mesh's tolerance
  (`Mesh::exact`), as a hand's region of any kind does.

No constant is tuned to a part; each has its reason on its line.

**The net evened** (`patch/even.rs`). The fit asks where the surface lies, not where on it a parameter falls, so a turn or
a stretch the map gave the vertices (uneven facets, a hole) stayed in the net though every vertex was held: on a strip
bent one way, the lines across the bend up to 0.5 degrees off its axis, 9 with holes cut through. So once tight, the
vertices are let slide: ten rounds of a fit under a fairing as heavy as the data, each vertex moved to its foot, the
parameters' box kept; then the fit as ever from there. It is kept where no vertex ends farther off than the farthest
did and the surface bends no more than 1% more (waves between the vertices would cost far more). The knots are the
same. On those strips: within 0.15 degrees both ways, with holes 0.2 across the bend and 0.7 along it, and the
vertices nearer (0.7 to 0.8 of the distance, with holes 0.2). On a face bent both ways it mostly ends farther off, and
the fit stays as it was.

Along a way with fewer rows of facets than the net has control points (three rows and a cubic's four) the points leave a
zigzag of the net free, and the last fit takes it for a fraction of a micrometre: on a strip a mesher left (three rows,
the middle one staggered) the lines across it lay 29 degrees apart. There the last fit is under the heaviest fairing that
leaves the farthest vertex within the tolerance and three times as far off as it was, on that way alone. On that strip
the lines are within 3.7 degrees, its ends being 3.4 apart themselves, and the farthest vertex 0.0009 mm off for 0.0007.

### 5.4 The rules that always apply

`AGENTS.md`'s: no panic outside tests, floats compared with `geom::cmp_f64` / `total_cmp`, every loop past 1000
turns asks the watch, every array sized by the input is counted (`hold`, `charge`), a stopped result is discarded.
Modules reach each other with `super::`. The new stage arrays go into `tests/watch.rs` and `tests/memory.rs`.

## 6. The solid and its STEP

### 6.1 `brep.rs`

The builder asks a surface for its distance and its normal at a point, and for nothing else where two surfaces
have no line or circle in common. So:

- A private `On<'a> { Fitted(Surface), Patch(&'a Nurbs) }`, `Copy`, with `distance`, `normal` and `foot` (both
  from one `nearest` on a patch: `snap` asks it once per step). `snap`, `refine`, `curve_through`, `bspline`, the
  layout's arrays and `conflicts_located`'s judging take it where they took `Surface` (the judging asks a patch's
  borders only for their distances, `holds_all_faces` staying analytic). `Curve::meeting`, `coincide`, `canonical`
  and `facing` stay analytic: a patch has no known curve with anything, and coincides with nothing but itself.
- A group with a patch is a candidate face like one on a surface: its verdict from its deviation against its own
  tolerance (or the mesh's, the larger), demoted like any face where its neighbours' surfaces do not meet it near
  the mesh.
- Its edges are the B-splines through points on both surfaces, as a cylinder against a cylinder gives today, with
  two differences where a patch is one of the two, the analytic path unchanged:
  - `snap`: a patch all but tangent to the other surface (two patches across a smooth seam, a patch rising from a
    plane) makes their meeting ill-conditioned; a step more than ten times longer than the point is off is not
    taken. On both within the tolerance the point stays; else it moves by the mean of each surface's own step.
  - `bspline` keeps the sparsest cubic through every 2^k-th point that holds both surfaces at each point's
    parameter and the quarters between (`thinned`): the points `refine` places are far denser than a cubic needs,
    and a reader integrates a face over every span of its edges (the measurer's 65536 panels a face).
- A facet's plane holds a mesh edge's chord, which a curved patch passes the mesh's sag off at its middle: where the
  sag exceeds the tolerance the two do not meet near the mesh and the patch's face is given up, as a fitted
  surface's would be without a known curve.
- `FaceSurface::BSpline { degree, count, control, knots }` (the patch's own numbers). `Face::fit` stays the
  analytic surface and is `None` for a patch's face: **every reading of `fit` as "this face is a facet" is found
  and corrected** (`Brep::surface_faces`, `facet_faces`, the module's `solid()` buffers and `gap.rs`, the tests'
  helpers); a helper on `Face` says which it is.
- `brep::meeting` keeps its signature.

### 6.2 The export

- `step.rs`: `surface_writable` for the new variant (finite, the net its counts' product, each knot vector formed as
  a B-spline curve's must be: `knots_formed`, shared with the curves), and
  `B_SPLINE_SURFACE_WITH_KNOTS('',ud,vd,((..),(..)),.UNSPECIFIED.,.F.,.F.,.F.,(u mult),(v mult),(u knots),(v knots),.UNSPECIFIED.)`,
  the control points' rows along u. A patch's face is never the whole of its surface.
- `step/seams.rs`: a B-spline surface closes nowhere, so its faces need no seam.
- `step/read.rs`, `measure.rs` and `checks.rs` read, measure and check B-spline surfaces already; the tests of
  section 10 prove it on our own files. `checks.rs` judges a B-spline face's loops by no chart: they are counted
  `unjudged`, noted, not a fault.
- `Brep::faults` checks a patch's surface with `Nurbs::formed` (`Fault::Surface`).
- `report.rs`: a patch's group has `"type":"patch"` and
  `"surface":{"type":"patch","degree":[..],"control":[nu,nv],"knots":[[..],[..]]}`, its `rms` and `deviation` as
  measured; `"types"` (the whole's and each body's) gains `"patch":N` only when there are some; a colour of its
  own for Type (`PATCH_RGB`, `group_type_rgb`). The GLB's node extras say `"type":"patch"`, and its face angle and
  face distances are measured against the patch, from the feet. Nothing new is written for a painting with no
  patch.

**An edge bends as its face does.** Under a loose tolerance (0.17 mm) a strip's sides, 3.6 mm long and bowing some 0.12,
were lines: all their points lay within the tolerance of one. An edge with a patch on either side now keeps to both faces
within 0.4% of its length (an arc turning some 2 degrees), and no nearer than a twentieth of the tolerance or twice what its
own vertices are off, below which a bow is the fit's unevenness and no shape. Points are added between its vertices to that
measure, and a line, an arc or a thinned B-spline is taken only within it. Where the surfaces do not meet so nearly, the
tolerance alone holds, as it does between fitted surfaces.

### 6.3 `measurements.rs`

A patch's group is measured against its surface, each corner's distance to its foot, and judged by its tolerance
as any group (its corners' levels too). `measure` asks the watch as it does. `patch_face_angle` and
`patch_face_distances` mirror `face_angle` and `face_distances` from the feet.

## 7. The module (`web/wasm`)

- The editor's region holds a surface or a patch (`Region::patch`, shared by the steps to undo). Patch is the sixth
  kind in the calls (`edit_retype`, `edit_stroke_end`: 6; Auto never chooses it): a region changed to a patch and
  back; a patch that gained or lost facets by the brush or the eraser is fitted again as a patch at its tolerance
  (refused: its patch kept, and said). A hand's patch holds its vertices within the mesh's tolerance; one opened
  from the painting keeps its own.
- `edit_patch_space(facet)`: the space of section 5.1 round the facet, with the seams the page gave (`seams`).
  It changes nothing and is no step; the answer is the facets (`edit_ptr`/`edit_len`, each with its region now),
  their count the info's `space`.
- `edit_patch(facet)`: that space fitted (section 5) at the mesh's tolerance, a new region holding its facets, those
  other regions held taken (each region that lost facets fitted again, one left with none gone): one step to undo.
  The info's `patch`: region, degrees, net, worst, RMS, vertices, facets. Refused: why (`refused`), nothing changed.
- The regions' info: `kind` "patch", `p` empty, `surface` its degrees, net and domain. What the page needs to colour
  a patch's facets by Deviation and Face distance comes from the module: `edit_dist_*`, for every facet of each
  patch region an answer lists, the signed distances of its corners and its sides' middles (the points the page
  measures the other kinds at).
- `edit_apply()` gives the painting its patches (`painted_with`), also body by body (`applied_to`).
- `patch(group)` (`patches.rs`), of the painting kept: the info (degrees, the net's size, both knot vectors and
  their distinct values, the domain, the grid's size, the vertices, worst and RMS, the facets, the tolerance) and
  buffers: `patch_control_*` the control points, `patch_grid_*` the surface's points and normals over its domain
  (eight steps a span, at most 128 each way), `patch_lines_*` its knot lines as segments, each with its direction.
- `faults()` judges a patch's borders already (stage 4, `conflicts_located`); `gaps()` measures a patch's face from
  its B-spline's nearest points. The solid's info counts `patchFaces`, and names each face demoted (`demotions`:
  its group and kind), so a patch given up is told as one.

## 8. The page

- `worker.js`: `editPatchSpace` and `editPatch` (the seams drawn sent as the bucket's are), every edit answer with
  its `dist` (`edit_dist_*`); `patch` (`patch(group)`: its info and its three buffers). On the page's own thread
  likewise (`untessellatorPatch`, `untessellatorEditing`).
- `edit.js`: the tool **Add patch**, its hint. The pointer lights the space under it (`editPatchSpace`, asked again
  only once the pointer is on a facet outside the space lit, one request at a time, the latest facet reached asked
  once the one under way answers; nothing lit off the part or while a click's patch is fitted), drawn as a light
  wash over the facets' own colours. A click makes the patch (`editPatch`); a refusal is said as one (`refused`).
  Patch is in the New region chooser (kind 6) and the menu's Change type; regions are named "Patch N". A patch's
  facets are coloured by Deviation and Face distance from `dist` (its corners; the twelve Face distance points from
  the six distances), by Type in the report's `PATCH_RGB`, by Group as any region; a facet that changes region loses
  its distances until an answer gives them. Undo and redo are the module's, the facets and distances redrawn.
- `app.js`, the painting's view: Type's colour and key for a patch (the key only when there is one); the group
  picked says its degrees, its net and its distinct knots. The summaries count patches as the report's `types` do.
- `app.js`, Surfaces: a patch chosen is drawn from the module's grid, half transparent like the others, with
  **Control net** and **Knot lines** (two boxes, on at first; the knot lines red along v, blue along u, over the
  part); a dashboard block with the numbers of section 2 (knots as distinct values with multiplicities, folded past
  eight). Asked once per patch per painting of the instance that keeps the painting, dropped with the painting. A
  pair with a patch in it draws no meeting curve, and says so.
- `brep.js`: the solid's summary counts the faces on patches and names a patch given up; the demoted faces' items
  name their group ("Patch 3 became 576 facets: a neighbour's facets are curved, ..."), and their button chooses it
  in Surfaces. (Its clusters of facets with no surface are now "pieces", not "patches".)
- The module: a brush's call gives no distances (it changes no surface; the stroke's end does), so a stroke across a
  large patch does not measure it again at every call.
- `web/README.md`, `README.md` (the modules), `docs/agents/core.md`, `docs/agents/testing.md`.

## 9. Stages

| # | Commit | Holds |
|---|---|---|
| 1 | Core: `nurbs.rs`; the basis moved out of `brep.rs` | 4 |
| 2 | Core: `patch.rs` | 5 |
| 3 | Core and export: a painting carries patches; measured; reported | 3, 6.2 (report), 6.3 |
| 4 | Core and export: the solid and its STEP | 6.1, 6.2 |
| 5 | Web: the module | 7 |
| 6 | Page and docs | 8 |

Before each commit `ci/check.sh --group small,medium`; before the delivery `ci/check.sh --group all` on a clean
tree. No baseline, hint, work record or work budget moves: one that would is a fault to find, not to record.

## 10. Tests

All on meshes made in the tests; `testdata/` and the collections are not touched.

- `nurbs.rs`: the basis sums to one; a bilinear and a bicubic surface with known points and derivatives; the
  nearest point from near and far, at a corner, past the edge; a malformed surface answers nothing; a long one asks
  the watch.
- `patch.rs`: the space stops at barriers and creases, and round a barrier's end it does not. Fits within the
  tolerance, each vertex checked: a saddle over a square; a face that turns through 180 degrees (which no plane
  holds); a region with a hole; an L-shaped region; a three-sided one. The same input twice gives the same
  surface. Refusals: no facets, two pieces, closed all round, a cap too small, stopped.
- `tests/brep.rs`: a box with a waved top, the top a patch and the sides planes: no face demoted, the edges round
  the top B-splines within the tolerance of both surfaces. The top as two patches across a seam. A patch tangent
  to a plane. A patch beside unpainted facets. Each solid written, read back, `step::check` clean, its faces by
  kind, the volume read back the mesh's within each patch face's area times the tolerance and the facets' sag off
  the patch; a malformed patch is left out and named (`Omitted`). (In `tests/brep.rs`, not the export's
  `tests/step.rs`: the meshes and paintings are made by the root's test helpers, `tests/common/patched.rs`.)
- `tests/watch.rs`, `tests/memory.rs`: the new stages stop and are counted.
- The module (`edit.rs`): the space, the patch and its undo, exactly; applied, the painting has the patch's group
  and its solid builds; to a patch and back; a patch on one body of two.
- `ci/equivalence.sh ecaa9ee` with `EQUIV_FLAGS="--ng --solid"` and without: no file differs (stages 1, 3, 4).
  `ci/region-check.sh` after the change to `painting.rs`: nothing moves.

## 11. Not in this round

- No pipeline and no command-line flag makes a patch (since then, asked for: section 13).
- Two patches across a seam meet within the tolerance, not tangent to each other by construction.
- No closed or periodic patch: a face all round a tube is refused, to be cut with a seam.
- Surfaces draws no meeting curve for a pair with a patch; B-rep shows the solid's edges.
- The fairing weight is small and fixed. Raising it to the most that still holds the tolerance (the smoothest
  surface within it) is a later step.
- **The fit is parametric, not geometric: the next step once the whole feature works end to end.** Least squares on
  point distances at fixed parameters, with three rounds of parameter correction, needs nets limited by the
  parameters rather than by the surface. At 1e-5 of the diagonal:
  - A saddle (exactly a quadratic, one bicubic span) needs 11 x 11. Its 4 x 4 fit misses by 345 tolerances, because
    the mean-value map of a surface that does not unroll is not affine. Thirty corrections instead of three take it
    to 7 x 7, so the tangential convergence is slow.
  - A half cylinder's map is affine to 1e-10, yet a cubic at arc-length parameters needs 16 spans along the half
    turn (4 x 19), where a geometric fit would need about 3.

  At the meshes' own chord sag the nets are 7 x 7, 4 x 11, 13 x 13, 10 x 11 and 5 x 7 for the five test surfaces.
  The remedy is a geometric fit: tangent-distance (or squared-distance) minimisation in place of point distance plus
  corrections.

## 12. Risks

- **Smooth seams.** Where a patch runs tangent into its neighbour the two lie within the tolerance of each other
  over a band, and the edge is only as well placed as `snap` places it there. The test of two patches across a
  seam, and of a patch tangent to a plane, are the check.
- **SolidCraft's copy of the core** (`mesh-fit`): `Group`'s new field and `FaceSurface`'s new variant break its
  exhaustive matches at the next copy.
- **Other readers of STEP.** Our checker passes the file; a real import is tried only where a modeller is at hand.

## 13. Read from the facets (`painting::patches`, `--patches`)

A mould, a pot, a grip or a blade is mostly freeform. Painted with the five kinds alone, each such face comes out in the
hundreds of small pieces of tori and cones that hold it within the tolerance. Asked for (`pipeline::Options::patches`; the
command line's `--patches`; off by default, and the classic pipeline has none), the NG pipeline reads these faces from the
facets before it paints anything (step `4.0`), holds their facets, and paints the others.

- **A face ends where the surface stops going on smoothly.** Over each edge one cubic is laid through the vertices round it.
  How far they lie off it, beside how far the mesh bends there, is next to nothing inside a face. It jumps where one face goes
  over into another, also where the two are tangent, as a round is to the walls beside it, and no edge shows.
- **The steps** (the module's header has them): the reading of each edge; the flat pieces left out; the facets joined into a
  tree, the smoothest border first; from its tops down, the largest parts one patch holds; the strips and slivers between
  them given to a piece beside them whose surface holds them; each patch fitted once more, closer.
- **What elementary surfaces hold stays the painter's.** A part of the tree they hold to the mesh's own precision is left to
  it, whole; so is a piece one of them holds. So is a part where a hundredth of the area lies on elementary faces as exactly
  as the file can say (each of 50 facets or more, or of 6 with a border round it): a freeform face comes that near to a
  torus or a cone only over a few facets.
- **A patch says something of its face** only where its net has no more control points than the face has facets. A piece of
  fewer is left to the painter.
- **What it does not read:** a face closed on itself in one piece (it comes in two or more, as no patch closes); a face of a
  few facets; a coarse mesh, whose bends between facets look like borders.
- **How closely.** The corners are held as any fitted region's are: within 2.5 times what the mesh's own precision asks, however
  wide the face tolerance. The face tolerance says only how far the surface may wave between them; one set by hand holds the
  middles of the edges as well.
- **Still open: between far corners.** A patch is held to the facets' corners alone. On a few long facets (a strip 1.6 mm wide
  with walls of 300 mm and a round between them, read at a loose tolerance) one surface can pass through every corner and
  still leave the facets far off between them. Such a patch is not told from a good one yet. Only this is seen to: a facet
  with a corner that is not found again on the patch, its nearest point there farther than the tolerance, goes back to the
  painter, and the whole patch where a tenth of its area would.
