# untessellator-rs

Untessellator's geometry in Rust, as a command-line tool and a library. It loads an STL (or an OpenCTM file) and paints it into face
groups by the surfaces its facets lie on, each group on an analytic surface: plane, cylinder, cone, sphere or
torus. A group that no surface holds has no surface. It can also write the painted part as a STEP solid.

It is a port of the geometry in the [Untessellator studio](https://github.com/h0witzer/Untessellator)'s JavaScript,
without its learned models. The core needs only the standard library, and paints on the thread it is called on.

## Crates

A Cargo workspace of the following crates:

| Crate | What it holds |
|---|---|
| `untessellator-core` (`crates/untessellator-core`) | The math only, no files, processes, clocks or environment: the regions, fitting, deviation, the validator, and the solid as a B-rep model (`brep::Brep`: vertices, edges on lines, circles and B-splines, faces on placed surfaces) and the checks of a solid (`solid`: `solid::check` finds the defects a solid modeller refuses it for). It never panics on purpose: every failure is an error returned to the caller. Every loop can be stopped, and its memory is counted (`watch.rs`). Its feature: `steps` (the painting's decisions recorded for the web page's debugger). Builds for WebAssembly. It is mirrored as a module of another crate, so its modules reach each other with `super::`, never `crate::`. |
| `untessellator-export` (`crates/untessellator-export`) | The file formats: STL and OpenCTM in (`stl`, `ctm`: MG1, the lossless method, through the `openctm` crate); out the JSON report and GLB (`report`) and the solid as STEP AP214 (`step`); a STEP read back, measured and checked (`step::read`, `step::measure`, `step::check`: the core's checks, told by the file's records). Builds for WebAssembly. |
| `untessellator-shapes` (`crates/untessellator-shapes`) | Meshes made, not stored: primitives, faces joined, boxes gridded, and the same made harder by noise, splits and flips. The tests are made of them, and the web page makes them from numbers (`catalogue`). Not published. |
| `untessellator` (the root) | The command-line tools `untessellator` and `untessellator-validate`, and a library re-exporting the others (`untessellator::paint`, `untessellator::step`, ...; `untessellator::export` is `untessellator_export::report`). |

A program that only paints and fits depends on `untessellator-core` alone:

```rust
let mesh = untessellator_core::mesh::Mesh::new(positions)?; // 9 numbers per triangle
let watch = untessellator_core::watch::Watch::none();       // or Watch::new(cancelled, progress)
let options = untessellator_core::pipeline::Options { solid: true, ..Default::default() };
let done = untessellator_core::pipeline::untessellate(mesh, &options, &watch)?; // done.painted: the face groups
let solid = untessellator_core::brep::build(&done.mesh, &done.painted)?; // and untessellator_export::step::write(&solid, name)
```

A program that only rebuilds solids (`untessellator_core::reconstruct`) can leave out what that does not use, with
`default-features = false`: the features `classic` (the classic pipeline: `painting/classic.rs`, `plane_detection.rs`),
`seams` (`borders.rs`, `merged.rs`, `waves.rs`) and `validate` (`validate.rs`) are on by default.

A facet given twice (the same corners, the same way round) is left out of the mesh: `mesh.repeated` counts them, the watch
is told a note, and `mesh.given(t)` is facet `t`'s number in `positions`.

`untessellator_core::reconstruct(positions, triangles, tolerance)` does all of it for a mesh given as points and
triangles (`reconstruct_watched` with a watch), as the command line does with `--tol`, `--bodies` and `--solid`: the NG
flow, then the solid checked as it is built. It gives a solid a body, each with its own tolerance, its triangles and
what the check found (`brep::Checked`: whether it is `valid`, and on its mesh too, where it ended `Clean`), and after them
each open sheet beside them, which is no solid (`brep.sheets()` is 1).

## Use

```sh
cargo build --release
./target/release/untessellator testdata/SampleBracket.stl -o out
```

The input may also be an OpenCTM file (`.ctm`, the MG1 method: the same facets, compressed about tenfold;
`ctmconv part.stl part.ctm --method MG1 --level 9` makes one). It is told by its header.

This writes the following files to `out/` (the web page, `web/`, shows a part painted):

| File | What it holds |
|---|---|
| `SampleBracket.glb` | The part as glTF binary, one coloured node per face group, named by type and number from 1 (`Cylinder 3`). Its `extras` hold the group id (from 0, as in the JSON) and type, and each corner carries `_LEVEL`, its deviation level. Any glTF viewer opens it. |
| `SampleBracket.json` | Every group's type, triangle count, area, surface, fit residual (`rms`) and deviation; the part's deviation summary (`deviation`: area shares `on`, `maybe`, `off`, `none`), outline (`outline`) and memory (`memory`: the ledger's peak, the quota and the share of it used, the peak per triangle). Of bodies painted apart (`--bodies`): each body (`bodies`: its triangles, its own `diagonal`, its `tolerance`, its bars, its groups' place and kinds, its own `deviation`) and each group's body (`body`). |

Options (`--help` says each in full):

| Option | What it does |
|---|---|
| `-o`, `--out <dir>` | where to write (default: next to the input) |
| `--tol <mm>` | the point tolerance, below |
| `--face-tol <mm>` | the face tolerance: how far a facet's edges' midpoints may lie from the surface holding it (default: each edge by its own sag as a chord of the surface) |
| `--memory <MB>` | the memory quota, below |
| `--bodies` | a solid of several bodies painted body by body, below |
| `--solid` | also write the STEP solid, below; with it `--allow-invalid`, `--no-brep-check`, `--brep-check-budget <percent>` |
| `--ng` | the NG pipeline (experimental), the default |
| `--overlap` | NG only: a walk takes facets already painted too, so regions may overlap; a facet of several is painted as the largest one's |
| `--classic` | the classic pipeline, which the CI gate and the tests run |
| `--passes <n>` | classic only: at most n regions passes (default 8; 1: the fill alone) |
| `--tol-rounds <n>` | classic only: at most n rounds of the tolerance game (default 20; 0: none; none with `--tol`) |
| `--no-planes` | classic only: no plane detection first |
| `-q`, `--quiet` | no progress or summary on stderr |

Exit codes: 0 done, 1 failed, 2 bad arguments, 3 over the memory quota, 4 the STEP
file no valid solid and not written (`--solid` without `--allow-invalid`), 130 cancelled (the first Ctrl-C stops the
painting, a second ends the program).

`--bodies` paints a solid of several bodies body by body (`pipeline::Options::bodies`; by default the mesh is
painted whole). The mesh's bodies are the ones the solid has (`brep::bodies`); each body's facets are painted as a
mesh of their own, so with tolerances read from its own size and bends, where the whole mesh has one tolerance, a
fraction of the whole part's diagonal, for a small body beside a large one too. The paintings are joined into one of
the whole mesh, the groups numbered body after body; every deviation is the body's own, × its own body's diagonal
and judged by its own body's tolerance (the report's and the summary's too: the part's worst is the worst of its
bodies'), and a line a body says what it was painted at and how it came out. A `--tol` given holds for every body,
up to the most a small one can take. With `--solid` each body's solid is built on its own as well
(`pipeline::solid`, `brep::build_apart`): of its own mesh, its vertices paired by its own size and its faces and
edges meeting within its own tolerance, as that body loaded alone is built; the solids are put together into the one
the file holds, whose stated tolerance is the widest of the bodies'. Where a body alone is refused (its facets no
solid by its own size's measure), the solid is built of the whole mesh as before, and a line says why. The report
names each group's body and lists the bodies, and the summary has a line a body for the painting and one for the
solid. The browser page (`web/`) paints this way always, and can paint one body anew at tolerances of its own, the
others kept. A mesh in one piece, of one body (a cavity is its body's), or no solid is painted whole.

`--tol` is how far a vertex may be from its surface for its group to be exact, *on its surface*: by default 1e-5 ×
the part's diagonal, at most 1e-2 ×; a smaller value is taken as the default (below it the fitters' own precision
decides). Raise it only for a part whose mesh you know is that coarse: groups within it join and count as on their
surface. A group is likely wrong past 1e-3 × the diagonal, or past twice the tolerance when that is more (from
5e-4 ×, for a scan or a very coarse mesh), so a doubtful band stays above it. A mesher leaves vertices a little off
a face along its seams, so each region has a tolerance of its own, set a little past the farthest corner of the
facets it was read on, up to 2.5 times this one, and its group is judged against that.

`--memory` stops the painting, with exit code 3, once the structures it counts hold more than that much (default
64 MB + 16 KB a triangle).

`--solid` also writes `<name>.step`, the part as a closed solid, and reports it as read back from that file; see
[Solid output](#solid-output). It checks the mesh first (`brep::check`) and refuses one that is no solid before
painting it, writing nothing. A STEP file that is no valid solid (see [Solid output](#solid-output): its verdict) is
not written: the report and the GLB are, the summary says why, and the run ends with an `error:` line naming the
reasons and exit code 4. `--allow-invalid` (with `--solid` only) writes it anyway, the reasons said as a `warning:`
line; with `-q` and `--no-brep-check` too its checks are not run at all, as before the gate (nothing is told). The
solid is checked as it is built (step 8, the B-rep check; see [Solid output](#solid-output)): faces the checks blame
are given up to facets and it is built again. `--no-brep-check` (with `--solid` only) builds it once, as before.
`--brep-check-budget <percent>` (with `--solid`, not with `--no-brep-check`; 0 to 100, default 15) is the share of the
mesh's area the check may give up; 0 judges the solid and gives nothing up.

The CLI and the web page paint by the NG pipeline (experimental): see [The NG pipeline](#the-ng-pipeline); on the web
page, the list beside Paint picks the classic one.

## The painting

`pipeline::untessellate` (`crates/untessellator-core/src/pipeline.rs`) takes a mesh to its measured painting, its steps
numbered as the CLI's log numbers them:

| Step | What it does |
|---|---|
| 0 | With `--bodies`: the bodies told apart, then steps 1 to 6 on each (`0.1`, `0.2`, ...) |
| 1 | The tolerances not given, read from the mesh's bends (`bends.rs`) |
| 2 | The tolerance game (classic only, and not with `--tol`): both tolerances widened while trial regions hold enough more area for it (`painting::calibrate`) |
| 3 | With `--solid`: the mesh checked as a solid, and refused when it is none |
| 4 | The regions, each a surface and the facets it holds: by the classic pipeline or the NG one, below |
| 5 | The painting: each facet given to one group (`painting::painted`) |
| 6 | The measurement: each group's deviation from its surface (`measurements.rs`) |
| 7 | With `--bodies`: the paintings joined into one |
| 8 | With `--solid`: the B-rep check, as the solid is built (see [Solid output](#solid-output)) |

### The classic pipeline

`pipeline::Flow::Classic` (`painting/classic.rs`) reads the regions in the following stages:

1. **The planes** (4.1; `plane_detection.rs`, PD): the planes among the facets, each a region.
2. **The game** (4.2). In its first pass the planes fill, then each facet no region holds yet, the most curved first,
   seeds a patch round it, explored along the curve its facets show. Exploring is behind a trait
   (`painting::Explorer`), picked by `ClassicSettings::explorer`, so a walk can be swapped or called alone; the classic walk is
   `painting/classic/explore.rs` (`painting::Classic`). Each kind is fitted to the patch and grown as it doubles, and
   the simplest kind that still holds all of it at the last size any did becomes a region, its tolerance a little past
   the farthest corner of that patch, up to 2.5 times the mesh's. The passes after it reclaim, the largest region
   first: each overfills, its neighbours no larger than it are merged whole where one fit holds both (the simplest kind
   that does, unless a more complex one is 1.2 times closer), and facets are claimed past it where they fit it better
   or make the two more compact. They go on while one makes the outlines shorter or the deviation lower, at most
   `--passes`.
3. **The borders** (4.3): a facet on a border that its own surface does not hold within the mesh's tolerance, and the
   one beside it does, may move there, so that borders lie where the surfaces meet. Nothing is fitted again.

`painting::painted` then makes each region's connected pieces groups (`Group`, `Painted`), in both pipelines.

### The NG pipeline

`pipeline::Flow::Ng`, experimental: the same steps, but no tolerance game, and the regions read by one loop
(`painting::surfaces_ng`, `painting/loop_ng.rs`; RFC 0001):

1. **The likeness** (4.1; `painting::likeness`, `painting/likeness_ng.rs`). Facets side by side more than 0.5 alike
   (`similarity.rs`) are of one group, its value the average likeness of its facets side by side x their number / the
   roughness of its outline.
2. **The seeds** (4.2): the facets from the best group down, in each the most curved first.
3. **The walks** (4.3). From each facet no region has yet the NG walk (`painting::ExplorerNg`,
   `painting/explore_ng.rs`) grows a candidate surface of each kind at once, and the best is a region. A region
   that fits its surface many times closer than one beside it takes back the facets of its own that one has, and what
   is left of a region that lost half its facets or more is walked again (`painting/retake_ng.rs`). Then facets on
   its border go to the region beside them whose surface curves more, where they are clearly that one's
   (`painting/claim_ng.rs`). Neither with `--overlap`.
4. **The cleanup** (4.4; `painting/cover_ng.rs`): a region whose every facet another holds is dropped.

There is no plane detection and there are no passes: no regions are merged, and none is fitted again after its walk. The
solid and the measurement are the classic pipeline's. The same loop may start from facets painted already
(`painting::surfaces_ng_over`, the web page's Edit, Paint the rest): no seed is taken on them and no region it makes
holds one.

A caller may give the NG flow barriers (`painting::Barriers`, `painting/barrier_ng.rs`; `pipeline::Options::barriers`,
`painting::ExplorerNg::barriers`): edges of the mesh, each as the two facets it lies between, that no walk steps
across, for borders it knows of where two surfaces meet smoothly and the facets show none. A barrier shuts its edges,
not the facets beside them: a walk goes round the end of one that stops short. The web page gives the seams drawn in
its Barriers state; the command line gives none, and the classic flow reads none.

`ci/region-check.sh` (not in the gate) scores the regions themselves against every gallery part's STEP faces
(`tests/gallery/regions.rs`): faces recalled, area partitioned right, noise and parameter errors, against
the merge base (`ci/regress.sh --regions`).

### Freeform faces

Neither pipeline fits a freeform surface by itself, unless asked to: with `--patches` the NG pipeline first reads the
faces that bend both ways as no elementary surface does from the facets, each one group on a B-spline patch
(`painting/patches_ng.rs`), in place of the many pieces of tori and cones that hold it within the tolerance; with
`--extrusions` the faces swept straight from a profile that is no line or arc (a gear's flank, a cam, a moulding), each one
group on a linear extrusion (`painting/extruded_ng.rs`; RFC 0007, section 8), in place of the strips a plane or a cylinder
holds. On the web page's Edit a person can make one by hand: a B-spline
patch (`patch.rs`, `nurbs.rs`; RFC 0005), with guides drawn on it (RFC 0006), or a linear extrusion (RFC 0007). The
solid takes such a group as a face on its surface.

## Solid output

`untessellator --solid part.stl` writes `part.step` (AP214) beside the report: the painted part as a B-rep solid
(`untessellator-core`'s `brep.rs` builds the model, `untessellator-export`'s `step.rs` writes it), its uncertainty
the painting's tolerance.

The mesh is checked before it is painted (`brep::check`, which `reconstruct` and the command line run first): it
must be closed, every edge's facets must pair (bodies may touch along an edge or face to face), no facet of a body may
lie on another the same way round, and each body must enclose a volume; open sheets may lie beside its bodies, or on
them. One that is not is refused, and the error counts what is wrong in it as given: open edges, edges of more than two
facets, edges two facets run the same way, and facets lying on another (a body given twice, a rounding apart, say).

- **Open sheets** (`brep/sheet.rs`). A mesh of closed bodies and facets that are none of theirs (a surface modelled
  beside the solids, or on their faces) is parted into the two: the facets left out are those of the least area that
  leave every edge closed. Each connected piece of them is a shell of its own in the same STEP file, open, in a surface
  model as CAD programs write a surface body, with a warning that names it, its area and its border. It is never closed
  and never counted as a solid, so it has no volume. A body with a hole beside a closed one is such a sheet too, told
  the same way; a mesh with nothing closed in it is refused as before, and so is one with a cracked body, whose border
  runs out and back beside itself all along (the two ends of a slit sleeve run opposite ways too, but apart), one with an edge that just two facets meet at and run the same way (a facet wound
  wrong, no border), or one where a facet left out as a repeat leaves the hole. A sheet's border has no second face to
  take its edges from, so they are read from its points: lines, arcs and circles within the tolerance, else a B-spline
  through them.

`brep::bodies` tells the mesh's separate bodies before any painting, each facet its own: for a solid, the bodies the
solid is built with, numbered alike (bodies touching along an edge or face to face apart, a cavity's facets with
their body's), then its open sheets; for a mesh that is none, its pieces joined across edges, with the reason it is no
solid.

- **Faces.** Every group on an analytic surface (plane, cylinder, cone, sphere, torus), doubtful or exact, or on a
  patch made by hand, becomes one face on that surface per connected piece. Facets with no trusted surface (unpainted,
  likely wrong) stay planar facets.
- **Corners** are where three or more faces of a body meet, where a body's boundary forks, and every facet's
  vertices. Every boundary vertex is moved onto all its faces' surfaces at once (Gauss-Newton, the least-norm step,
  damped past three surfaces and halved until the worst miss shrinks) and kept when it lands within the tolerance
  of each and at most 100 times the tolerance from the mesh.
- **Edges** run along the faces' intersection; a facet's face is its plane through its moved corners, so an edge
  between a facet and a curved face follows where they meet, not the chord. Coaxial surfaces of revolution meet in
  circles and surfaces along one direction (planes, cylinders) in lines, both solved in closed form; near-tangent
  ones are taken as tangent, so a fillet's edge is its exact circle, moved through its corners. A line or an arc is
  written through both its end vertices exactly. Other edges are points refined onto both surfaces, written as a
  line or a circle when every point is within the tolerance of one, else a cubic B-spline through them, checked
  between its points, or a polyline where the cubic strays.
- **Demotion.** Where the surfaces do not meet near the mesh (a corner or an edge that will not land), the doubtful
  face, else the one with fewer facets, becomes planar facets and the faces are laid out again. The solid is
  therefore closed whenever the mesh is.
- **Facet vertices merged** (`brep/merge.rs`). A fine mesh has edges shorter than the solid's tolerance, and a reader
  takes two vertices that close as one. So facet faces' vertices within the tolerance of each other are merged where
  that folds no facet over and keeps the topology, none moving by more than the tolerance; a vertex on the border of a
  face on a surface goes along that border. Should the merged facets give a solid that is refused, the solid is built
  from the facets as they were.
- **Topology.**
  - The mesh's vertices are welded (to 1e-6 of the diagonal).
  - A sliver, a facet whose middle vertex lies on its long edge (an STL's way of filling a T-junction), is dropped,
    and the single facet across that edge is split at the vertex.
  - Each body is turned outward, a mesh given inside out too, and an open sheet left the way round it is given. A mesh
    with no closed body, unfilled T-junctions, facets wound inconsistently, no facets with area, or a body enclosing no
    volume is refused.
  - Bodies that touch, along an edge or face to face, are paired apart round each edge they share: each facet goes
    with the next one running the other way through its material, and two facets within the tolerance of one angle
    lie on each other. Where bodies pass through each other, or lie closer than that, the facets go by the shells that
    the other edges join, then by the order round the edge; where that tells nothing (one body in another, or the two
    through each other), the mesh is refused. Two such shells are joined round an edge only as a body and a cavity of
    it. So each body is its own solid, and each face is one body's (bodies touching at a vertex share it).
  - The border between two faces is one edge from corner to corner. Where it turns back by more than a right angle, by
    more than the tolerance, and the two surfaces meet in no line or circle that runs past the step, it has a vertex
    there and an edge on either side. A way out and back from another turn or an end, over ground the border then
    passes anyway, has none.
- **Seams** (the core's `brep/seams.rs`). A face that winds round its closed surface (a band round a cylinder, cone, sphere or
  torus, a cap round a sphere's pole or a cone's apex) is written with a seam, as STEP's readers expect: one edge along
  the surface's closing direction, used once each way in the face's one loop. The seams are the file's, and
  those of the model the checks see: the solid built has none. A face with no clear place for one is written with its loops alone and counted.

The STEP written is then read back from its text (`step::read`) and measured (`step::measure`), and the solid
reported as the file holds it: its bodies and voids, whether each is closed (every edge used once each way in its
shell), its faces by kind, its volume, and, a line each, any vertex off its edge's ends or edge off its faces'
surfaces past the file's tolerance, or a volume that could not be measured.

```
$ untessellator testdata/countersunk-plate.stl --solid
solid: 1 body, 5 faces on surfaces and 0 facets, 5 edges (0 lines, 5 circles, 0 B-splines); in the file 3 seams, on faces winding round their surface
read back: 1 body, closed, 5 faces (1 cone, 2 cylinder, 2 plane), volume 11795.633 mm3
checks: valid (tolerance 5.7e-4 mm)
  the vertex farthest from a surface that meets at it: #31 at (19.9572, 1.3081, 10.0000), 2.217e-7 mm off face #104
```

A closed body may still be no solid, so the model read back is then checked (`step::check`, by the core's `solid::check`) for what a solid
modeller refuses a file for or has to mend, by the file's own tolerance and as the file is written. `checks:` gives
the verdict, valid or how many defects of how many kinds, then a line a kind with its count and its largest: the
record's number, its surface, a point and a size in millimetres. The kinds (`step::DefectKind`):

| Kind | What it is |
|---|---|
| `edge-use` | an edge not used once each way in its shell |
| `edge-doubled` | two edge records on one curve between the same vertices, whose faces do not pair off round it |
| `loop-direction` | a loop running against its face (the face on its right), on any surface |
| `loop-open` | a loop winding round its surface with no partner winding back |
| `loop-on-pole` | a loop passing a cone's apex or a sphere's pole within the tolerance, not through it, and turning there |
| `corner-off`, `corner-open` | a vertex off a surface that meets at it; surfaces at a vertex with no common point |
| `edge-off` | an edge off the surface of a face it bounds |
| `gap-past-edge` | a gap at an edge's end or along it too large for the edge's length |
| `vertices-coincide` | two vertices within the tolerance of each other |
| `cone-apex` | a cone's face on both sides of its apex, or on the side its placement does not name |
| `edge-turns-back` | an edge whose curve turns back on itself |
| `faces-cross` | two faces that share no edge pass through each other by more than the tolerance |

Noted, and no reason to call the file invalid: `faces-touch` (such faces meeting within the tolerance), `unseamed`
(a face winding round its surface without a seam), `loop-thin` (a loop narrower than the tolerance), `edges-overlap`
(two edges of one face running along each other within the tolerance: a splinter of a face, which a modeller may refuse
for its coincident edges), `edge-jumps` (an edge that cannot be followed on the B-spline or swept surface of its face:
the surface folds back on itself there, and the point nearest the edge jumps between its sheets; a modeller may refuse
the face, telling of an edge far off its surface), these last three told as warnings, `tangent-edge`
(an edge along which its two faces stay tangent) and `bodies-cross` (in a file of several bodies, a face of one
passing through a face of another by more than the tolerance, clear of that face's outline: the two solids, each
sound, hold some of the same space; bodies that touch, or one filling a hole of another, do not). Two lines more
where they apply: the bodies and voids read back against those built, where they differ, and at how many of the
places where faces pass through each other the mesh passes through itself (`step::mesh_crosses`). `step::check_at`
judges by another tolerance (1e-7 mm: what a modeller that holds the file to its own exactness finds before it mends
anything).

A valid solid may still not be the part: surfaces that hardly slope from each other meet far from the boundary the mesh
has. So the solid is also measured against its mesh (`Brep::off_mesh`), its corners and points along its edges' curves,
and what is off is a warning, the file written all the same: `corner-off-mesh` (a corner more than 2.5 tolerances from
the nearest facet) and `edge-off-mesh` (an edge farther than that and what its faces' surfaces stand off the facets
there, as a coarse mesh's edges are chords of a curved face; a surface that itself bulges off its facets is not told).

The verdict (`step::judge`, the command line's and the web page's both) holds the file back when it is no valid
solid: it does not read back, or reads back with no body; a body is not closed (an open sheet is no body); a vertex or an edge lies off its
curve or face past the file's tolerance; the writer had to leave part of the solid out (`step::Omitted`); or the
checks find a defect that fails a solid. Each is a line: the command line's `error:` (exit code 4, the file not
written) or, with `--allow-invalid`, its `warning:`; the page asks before downloading. Faces demoted to facets, the
kinds only noted, a volume not measured and loops not judged are said as before and hold nothing back.

The B-rep check (`pipeline::solid_checked`, `brep::build_checked`, step 8; the command line's default with `--solid`,
the web page's too) builds the solid and judges it in memory, as its STEP file would read back
(`solid::judge`: the same seams, and each number rounded as the file writes it). One refused that has edges shorter than
its tolerance (which is the mesh's: a coarse mesh of a large part gives a wide one), or a face with two loops nearer each
other than it (a low round wall's rims), is judged once more stating a tolerance just under that, and is kept so if valid.
Otherwise the check gives up to facets the faces the failing defects are blamed on (`solid::judge::blame`: the faces a defect
names, else those at its edges and vertices), and builds it again, round by round (8.1, 8.2, ...). Each round gives up, for
each blame, the weakest face there: doubtful first,
then the least mesh area. It ends when the solid is valid, when nothing blamed is left to give up, or when the next face
would take the area given up past the budget (`brep::CHECK_BUDGET`, 15%; `--brep-check-budget <percent>`). The
corners and edges off the mesh (`Brep::off_mesh`) are blamed too, though the solid be valid with them: first, and alone in
their round, as faces carried off the mesh cross others and turn their edges back. Where giving up more does not bring
a valid solid onto the mesh, the first valid one is kept, with a warning of what is off. Otherwise all or
nothing: unless it ends valid, the solid is the one first built, as `--no-brep-check` gives it. A solid and the open
sheets beside it are checked each on its own, as bodies painted apart are: each with the budget of its own facets' area,
and what was given up is kept where all of them are valid. The
finished solid's file is still written, read back and checked, once, for the verdict above.

The volume and areas come without tessellating: each face's share of the volume is a third of ∬ p·n dA, taken
with its area round its loops by its surface's own formula (the vector area ½∮ p × dp for any surface; distance
times area for a plane; the apex, the axis or the centre for a cone, cylinder or sphere; the torus's own; B-spline,
revolved and extruded surfaces integrated in their parameters, their loops placed there to the tolerance). A face
that cannot be measured leaves its body's volume unknown, with the reason, never a guess. The reader takes the
whole boundary of AP203/AP214/AP242 solids (manifold solids and solids with voids, sheet bodies said to be so,
assembly placements, length and angle units); records it does not use are counted by type.

*Closed* is read from the file's topology, and the checks above are untessellator's own: no CAD kernel confirms that
the solid is manifold in space.

`ci/compare-solids.sh [id...]` checks the solids against the gallery's original STEP, from the two STEP texts and
the mesh alone (`tests/gallery/solids.rs`, no CAD kernel):
- Each part is painted as `untessellator --classic --solid` paints it, with its hints; its solid is written, read
  back and measured, and the original read and measured beside it.
- Each original body is paired with the rebuilt body nearest it (box and volume); faces are counted by kind.
- Each mesh facet has its original face (the gallery's labels) and its face in ours (its group's surface, or its
  own plane where it stayed a facet). Its corners and centre, moved onto one surface, are measured against the
  other, both ways: the largest distance, the mean, and the area of facets beyond the tolerance. Facets whose
  original face is on a B-spline, revolved or extruded surface are left out and counted.
- Each edge's sampled points, where the facets about them lie on two faces of the other solid, are measured
  against those two faces' surfaces, both ways (`edge_mm`, `orig_edge_mm`; reported, not judged).

A part passes when its STEP is written with as many bodies as the original, all closed, within the tolerance both
ways (default the larger of 1 µm and 1e-4 × the diagonal), and each body's volume the original's within the
tolerance times its area. A part with nothing to measure against (its original a triangle mesh, or no facet on a
surface of the original's) is skipped with the reason. There is no "material only in one": that needs a boolean
of the two solids. Nor does a distance taken at the mesh's points see a face trimmed differently or faces crossing
in space; `damaged_solids_fail` checks that a moved face, a changed radius, a face or body left out, a hole filled
and a cone made a cylinder each fail. The script writes
`out/solid-compare-local.tsv` (`--tsv FILE`) and exits 1 on any failure. Options: `-j N` parts at once (default
half the cores), `--tol MM`, and `--keep DIR` to keep each part's STEP files. It is a report, not part of the gate.

## Validator

`untessellator-validate [-q] [--tol <mm>] <input.stl>...` paints each part and lists what is
wrong besides deviation (`validate.rs`). It exits 1 when any part has a bug or a file cannot be read (it stops
there), and 2 on a usage error.

- **Bugs**, where the painting contradicts itself: a facet's owner and its group disagree, or a facet is in two
  groups.
- **Warnings**, probably not what a CAD model has:
  - unpainted facets;
  - a group in pieces;
  - a group of 8 facets or fewer;
  - a single facet on a curved surface or none;
  - two touching groups one surface holds exactly;
  - a group likely wrong (past 1e-3 of the diagonal, or twice the tolerance when that is more).

The tests fail on any bug: `tests/validate.rs`, `tests/regression.rs` on every test part and gear, and the gallery.

## Deviation

`measurements.rs` ports the studio's deviation views (`studio.js` `measureTriangle`, `deviationBand`). Every corner's
distance from its group's surface is divided by the part's diagonal, so parts of any size compare.

- **Per corner:** log10 of that distance, the heat map's level (one colour stop per decade from 1e-7).
- **Per group:** max, RMS, 95th percentile and mean over its distinct vertices, and a verdict from its farthest one
  against its tolerance (the mesh's, or its region's widened one):
  - *on its surface* (`on` in the JSON) up to that tolerance;
  - *doubtful* (`maybe`) up to 1e-3 of the diagonal, or twice the tolerance when that is more;
  - *likely wrong* (`off`) past that (the export check's bars);
  - *no surface* (`none`) for a group with no surface.
- **Per part:** the area share in each verdict, the worst corner, and the area-weighted RMS.

## What is ported

In `crates/untessellator-core/src/` unless said:

A file may have a shortcut name, in bold after it, to refer to it by (in issues, commits, conversation):
**PD** is `plane_detection.rs`, the plane detection.

| Rust | From (Untessellator `js/`) |
|---|---|
| `geom.rs`: vectors, small linear solves, a direction square to another | `meshCore.js`, `gaussMap.js` |
| `mesh.rs`: welding (`welded`), edge pairing, dihedral adjacency, facet curvature, the tolerance | `meshCore.js`, `bodies.js` (`pairEdges`), `curvature.js` |
| `surface.rs`: the analytic surfaces: distance, normal, type | `regionGrow.js` (`surfaceEval`) |
| `fit.rs`: the fitters, Levenberg–Marquardt refinement with Cauchy weights, start selection, the simplest-first classifier, a cache of fits by facet set | `gaussMap.js` |
| `fit_ng.rs`: the NG walk's own copy of `fit.rs` | `gaussMap.js` |
| `measurements.rs`: corner levels, group verdicts, facet angles and distances, outlines (perimeter, turning) | `studio/studio.js` |
| `report.rs` (untessellator-export): the GLB and the JSON report | `studio/` (the viewer) |

Not in the studio, in the core:

| Rust | What it holds |
|---|---|
| `pipeline.rs` | the flow from a mesh to its measured painting, every step in order (`untessellate`), each told to the watch with what it did, timed by the caller's clock (`Watch::with_clock`) |
| `bends.rs` | the mesh's bends, and the tolerances read from them |
| `plane_detection.rs` (**PD**) | the planes among a region's facets, found by the facets alone; `plane_examples.rs` its test patches |
| `similarity.rs` | how alike two facets side by side are (`score`), how far they bend apart and how near parallel their sides are |
| `painting.rs` | the painter: what its two flows share, and the painting made of any regions (`Group`, `Painted`); `painting/classic.rs` the classic regions (the `classic` feature), `painting/classic/explore.rs` their walk, `painting/*_ng.rs` the NG pipeline |
| `cloud.rs` | a region's sparse cloud: a few facets spread evenly over it, for fitting it cheaply |
| `certainty.rs` | how likely a surface is what its facets are of, a level by kind (RFC 0003) |
| `nurbs.rs` | a B-spline surface (`Nurbs`: clamped, non-rational): its points and derivatives, the nearest point, its lines and grid to draw; the B-spline basis |
| `patch.rs`, `patch/` | faces made by hand: the space a seam or crease closes (`space`) and a B-spline surface fitted to it (`fit`), with guides (`fit_guided`; `guides.rs`, `cut.rs`, `walls.rs`, `found.rs`), or a linear extrusion (`fit_extruded`; `extruded.rs`); `fill.rs`, `pinch.rs` and `even.rs` deal with holes, pinched borders and uneven nets |
| `brep.rs`, `brep/` | the painted part as a B-rep solid: the builder, which shells are inside which (`inside.rs`), facet vertices merged (`merge.rs`), its seams (`seams.rs`), the model checked (`faults.rs`), and measured against its mesh (`off_mesh.rs`); what is nearest a point, by a tree of boxes (`nearest.rs`) |
| `solid.rs`, `solid/` | a solid as its checks see it, whatever it was made from, all by index (`solid::Model`); made from a solid in memory as its file would read back (`of_brep.rs`), its gaps (`gaps.rs`), and the verdict on it with the faces to blame (`judge.rs`); the checks (`checks.rs`: `solid::check`), a face's loops in its surface's parameters (`chart.rs`), its edges' curves and its surfaces followed (`curves.rs`, `params.rs`, `surfaces.rs`) |
| `validate.rs` | bugs and warnings besides deviation (`untessellator-validate`; the `validate` feature) |
| `watch.rs` | stopping, progress and the memory ledger |
| `steps.rs` | the painting's decisions recorded for the web page's debugger (the `steps` feature) |
| `hashing.rs` | the hash maps and sets on a fixed hasher made for the core's keys (std's default one is barred by `clippy.toml`) |
| `union_find.rs` | sets joined two at a time |
| `borders.rs`, `merged.rs`, `waves.rs` | experimental, no flow uses them (the `seams` feature): the borders a mesh shows, read before any painting; the regions between them, read by merging groups of facets; and the borders again, read by fronts spreading over the mesh with the curvature they have met |

Not in the studio, in untessellator-export (`crates/untessellator-export/src/`) and the root:

| Rust | What it holds |
|---|---|
| `stl.rs`, `ctm.rs` | binary and ASCII STL, and OpenCTM (MG1), loaded |
| `step.rs` | the solid written as STEP AP214, with its seams |
| `step/read.rs`, `step/measure.rs` | a STEP read, and measured from its faces |
| `step/checks.rs`, `step/judge.rs`, `step/blame.rs` | the read model's defects (found by the core's `solid::check`) named by the file's records, the verdict on the file, and the faces left as facets in words |
| `src/main.rs`, `src/bin/validate.rs` | the command-line tools |

## Differences from the studio

- **No learned models, no seed fills.** The studio's auto-paint loop and its models are not ported: the facets are
  painted by the surfaces they lie on instead (see [The painting](#the-painting)).
- **Short, smooth outlines.** Groups should have outlines as short and smooth as their tolerance allows, and that
  outranks deviation under a micrometre.
  - `measurements.rs` measures both: the *perimeter* (the length of the boundary between groups, each edge once) and the
    *turns* (its total turning, in turns: a circular edge is 1; corners where three groups meet don't count).
  - The report has them as `outline`, the CLI prints them, and every baseline has them as `perimeter` and `turns`
    (lower is better), with the true faces' `*_truth` as the target.
  - The regions' passes keep them short: merges and claims while the outlines get shorter (no separate smoothing
    pass).
- **Stopping and memory.** A caller can stop the core at any moment through its `watch::Watch`.
  - No loop runs more than 1000 iterations without asking the watch, so `Error::Cancelled` comes back within
    milliseconds.
  - Every array that grows with the input is counted in a ledger as it fills, from lengths, so the count is the same
    on every machine. Past the quota the run stops with `Error::OverQuota`.
  - The watch is told each stage's progress.
- **Threads.** The core starts none and builds no pool: it paints on the thread it is called on, so its answers
  never depend on a machine's cores, and it runs as is where no thread can start (WebAssembly). A program may paint
  several parts at once, each on a thread of its own, as the tests do.

## To do

- **Separate plane and curve tolerances.** One tolerance (1e-5 × the diagonal, or `--tol`) serves every kind, but
  a mesher puts a plane's vertices on it exactly (residuals of 0 to a few µm), while a curved face's lie on it only
  as well as its source allows.
  - Estimate a plane tolerance and a curve tolerance from the mesh: the big planes' residuals, and the
    confident curved regions'. Keep each between a float floor and today's tolerance as a ceiling.
  - Use each for its kind everywhere a tolerance is used: growing, holding, the passes' merges and
    claims, and each group's verdict. Report both, and keep `--tol` and the `tol=` hints as the ceiling.
  - A plane with a wider tolerance of its own would then no longer reach a seam facet that lies on the cylinder beside it.
- **Set the memory quota from measurements.** `watch::default_quota` (and the CLI's `--memory` default) is still a
  placeholder, 64 MB + 16 KB a triangle.
  - Measure the ledger's peak per triangle (`memory.perTriangle` in each report) on every test, extended and
    gallery part with no quota, leaving out the hint-skipped parts.
  - Set the base and per-triangle constants with a margin above the largest, and update the usage text with them.
- **Bound the regions' work on large gears.** Some gears of the extended set are skipped as too slow for the painting
  (`ci/hints.tsv`).

## CI

`ci/check.sh` is the gate. The parts are in groups by size (`tests/common/groups.rs`): small up to 20,000
triangles, medium up to 100,000, large above. It runs the groups asked for, small first, and stops at the first
failing step:

```sh
ci/check.sh                         # the small parts: while working, and what a CI runner runs
ci/check.sh --group small,medium    # a change to the painting
ci/check.sh --group all             # a release, or a regenerated baseline
ci/check.sh --group medium          # one group alone (any list of small, medium, large; all)
ci/check.sh --quick                 # without the CLI end to end (while iterating)
ci/check.sh --freeform              # also the gallery and annotated parts with freeform STEP faces (left out by default)
ci/check.sh --group all --update    # regenerate ci/baseline.tsv for the groups run (intended changes only)
ci/check.sh --update-work           # record work over its limits (only for a slowdown approved)
ci/check.sh --planes full           # the plane check over every part (simple: a few parts, the default; full with --group all; none)
GALLERY_ONLY=00005663,00000378 ci/check.sh   # some gallery and annotated parts, after a build, nothing else
```

[`status/gallery.tsv`](status/gallery.tsv) and [`status/annotated.tsv`](status/annotated.tsv) say, for each part of the
gallery and of the annotated set whose original faces are all analytic, whether
`untessellator --solid` makes a valid STEP file of it in the default pipeline, how many of the original's faces that
solid has whole, how many faces the B-rep check gave up, and what its checks warn of (`tests/gallery/status.rs`: the columns). `ci/status.sh`, a step of its
own beside the gate, fails when a file is not what the code gives:

```sh
ci/status.sh                        # the small parts: what a CI runner checks
ci/status.sh --group all            # every part
ci/status.sh --group all --update   # rewrite the files
```

`ci/regress.sh` compares the working tree with the commit it comes from, with no baseline kept in git: the gallery, the
extended set and the annotated set painted by both, and the parts that are worse listed worst first
(`tests/common/regress.rs`). Results are kept outside the clone, by the content that decides them, so only what changed
is painted. The gate runs it on what it painted by the classic pipeline; by itself it paints in the NG pipeline, the
command line's default, and compares the work too, by the gate's limits (below), where there is a counter:

```sh
ci/regress.sh                       # the small parts, against the merge base with origin/master
ci/regress.sh --group all           # every part
ci/regress.sh --against v0.6.4      # against another commit
ci/regress.sh --flow classic        # the classic pipeline, as the gate
GALLERY_ONLY=00005663 ci/regress.sh # some parts
```

Before the groups, once, the gate checks:
1. The test data against its checksums.
2. Formatting.
3. A build with warnings as errors.
4. The library built for WebAssembly (`wasm32-unknown-unknown`, `wasm32-wasip1`: `rustup target add` them), with
   SampleBracket painted under Node's WASI exactly as natively (`examples/paint_summary.rs`).
5. No panics in `untessellator-core` (its lints and an `assert` scan), and clippy with every warning an error, the core
   without its default features too.
6. The unit tests, and those of the fitters, exploring, the validator, the solids, the memory ledger, the CLI's STEP
   gate and the `steps` feature.
7. The web page: its crate `web/wasm` formatted, linted (natively and for the browser) and tested; its scripts parsed;
   its scripts' own tests.

Then, for each group, every set's parts of that group:
1. The labelled test parts against their truth (`tests/truth.rs`).
2. The test parts against `ci/baseline.tsv` (`tests/regression.rs`): every part's group counts, deviation, outline
   and truth scores; anything worse or any changed count fails.
3. The CLI on the test parts, with what it writes checked.
4. The extended set, the gallery and the annotated set, below.

Last, the plane check (`tests/gallery/planes.rs`): the plane detection alone against each part's STEP planes, its report
written to `target/planes/simple.txt` or `full.txt`. It fails only when a part cannot be read.

On your own machine every part's work is checked too (`tests/common/work.rs`), never its time:
- The work is the user-space instructions of the thread a part paints on (a hardware counter on that thread), so
  other work on the machine, other gates included, does not count.
- A set more than 1.02 times its reference's total, or a part more than twice its own, fails. The reference is the
  record of the nearest ancestor commit, cached outside the clone (`~/.cache/untessellator/work`, `ci/work.sh`) and
  shared by every clone with the same content; a passing run records itself. A watchdog stops a part that hangs, and
  `ci/guard.sh` a step that does: neither fires from load.

`.github/workflows/ci.yml` runs the same script (the small parts) with no work check (`UNTESSELLATOR_WORK=off`; any
runner with `CI` set skips it too): there the budgets are CPU seconds and the watchdog watches the CPU clock.

Outside the gate:
- `ci/region-check.sh`: the regions against the gallery's STEP faces.
- `ci/seam-check.sh`: how well the web page's seam tracker (`web/seam.js`) follows the smooth borders between CAD faces.
- `ci/equivalence.sh <commit>`: a change meant to change no output, checked. It paints every part as built from
  that commit and from the working tree, and compares the files and the CPU each took (with `--solid` in
  `EQUIV_FLAGS`, `--allow-invalid` to a build that knows it, so that both write every STEP file).
- `ci/step-import.py [part...] [--gallery]`: the STEP of `untessellator --solid --allow-invalid` imported into SolidCraft
  (`solidcraft-cli`, needs it installed): each part's import warnings (by kind), bodies, volume and import time
  (wall and CPU seconds, each import with a cache of its own), in `import.tsv`; `--against <import.tsv>` lists the
  parts that moved since an earlier run, and those whose import took over twice the CPU and over 10 s more.
- `ci/perf.sh <commit> [<commit>]`: two builds compared by the work they do, since CPU time does not reproduce on a
  shared machine. The same parts, each run once per build under `perf stat` (classic and NG flow); user-space
  instructions are the measure, against a noise floor from the base run twice, cycles and CPU time secondary signals.
  Runs are kept per binary in the shared cache (`~/.cache/untessellator/perf`: counts only, the newest 8 binaries),
  so a base measured before is reused, from any clone. On request: the gate checks work by itself. `--record <parts>` gives a per-function split. Instructions are not time, counts compare only on one
  toolchain and CPU, and nothing is split by stage. Needs hardware counters (`perf`); without them it says so and
  exits 0.

`AGENTS.md` has the rules, including when a baseline may be regenerated.

## Per-part hints

`ci/hints.tsv` gives a test part, gear or gallery part hints (`tests/common/hints.rs`): `skip`, or `tol=<mm>` to
paint it with that tolerance, as `--tol` does. Each line says why.
- **Gallery parts that carry a tolerance:**
  - 00005511_003, at 1.6e-5 of its diagonal: 30 facets on no face of its STEP, 0.46 µm off its r = 0.5 cylinder.
  - 00008046_007: its STEP is itself a triangle mesh.
- **Skipped:**
  - parts whose mesh is too coarse or too broken to paint automatically, or too costly;
  - the Galaxy watch stand, whose ruled and other freeform faces are not fitted;
  - some gears: those too slow for the painting for now, and the worm gear, whose helical flanks are patches.

Parts whose STEP has freeform faces need no hint: they are left out unless `--freeform`.

## The gallery, the annotated set and the extended set

`gallery/` is the [Untessellator Gallery](https://github.com/h0witzer/Untessellator-Gallery) as a git submodule:
CAD parts (ABC dataset parts meshed by Onshape, plus hand-painted ones), each with its input STL and original STEP:
those the studio matched, and the one-shot parts it missed ("not matched yet": their STL beside the zip, not in it).

`ci/check.sh` fetches the gallery if needed, extracts the parts to `target/gallery/`, and runs `tests/gallery/`
on each group's parts whose STEP faces are all analytic (a part with a B-spline or other freeform face runs only
with `--freeform`), every part on its own core (and at most 4 million triangles at once, `GALLERY_TRIANGLES`).
The same test scores the annotated set (`stls_collection/annotated/`, each part `input.ctm` and `original.step.zst`):
CAD parts of the ABC dataset, from public Onshape documents, and SolidCraft's test shapes. What is scored:

- **The truth** comes from the original STEP (`tests/gallery/step.rs` reads its faces' analytic surfaces).
  - A triangle belongs to the face whose surface holds all three of its corners, within 1e-5 of the diagonal.
  - Faces on one surface are told apart by connectivity; any the mesh joins are scored as one (`merged`).
  - A part whose STEP is itself a triangle mesh, or has no faces, has no design faces to score against: it is not
    annotated, and is reviewed on its deviation alone.
- **The scores** are those of `tests/truth.rs`: the clean and typed area shares, and the faces found whole. `counts`
  is 1 when the groups are the original's faces exactly, by number and type: the gallery's own second criterion.
- **Deviation** is compared too, as for the test parts: worst and RMS (× the diagonal; worse past twice
  what it was, above 1e-7) and the area shares on the surface, doubtful, likely wrong and with no surface. Any
  doubtful, likely-wrong or surfaceless area where there was none fails.
- **The gate** compares every part with the same part painted by the merge base (`ci/regress.sh`)
  and fails on anything worse. Each run's table is written to `target/gallery-report.tsv` and
  `target/annotated-report.tsv`.
- **To review**: each run ends with the parts worth looking at, worst first: those not painted face for face, or
  with any area doubtful, likely wrong or with no surface. A part painted face for face and on its surfaces is
  never listed, however coarse its mesh and however near the tolerance its vertices. Parts the user has accepted
  as painted (`ci/reviewed.tsv`) are left off the list, and still compared.
- **Order and time**: in each group the extended set runs first, then the gallery, then the annotated set; parts run
  fewest instructions first and what is worse is said when the group is done. Their work is checked like the
  test parts'.
- **The extended set** is meshes with no CAD to compare with. The ignored test `extended_painted` in
  `tests/regression.rs` measures them like SampleBracket (counts, deviation, area on the surfaces, outline),
  compared with the merge base by the regression test's rules. Its parts:
  - `stls_collection/unannotated/`: gears from Thingiverse, many with involute flanks (no surface of theirs is
    fitted); the hints skip some. They are in the
    [untessellator-rs_stls_collection](https://github.com/romanjumper/untessellator-rs_stls_collection) repository,
    a git submodule that `ci/check.sh` fetches like the gallery (see its README for sources and licenses).
  - `stls_collection_private/`, optional and private: meshes shared without a license to publish them, named
    `private/<set>/<stem>`. `ci/check.sh` fetches it when it can and otherwise skips its parts,
    as does a clone without access to it (`git clone --recursive` leaves it out: `update = none`).

## Tests

```sh
cargo test --release -- --nocapture
```

- `tests/fits.rs`: each fitter on an exact tessellation of its own primitive, posed off the axes. It checks the
  parameters come back and that the classifier names the type.
- `tests/explore/`: exploring (`painting::Explorer`) on meshes made, not stored, by `crates/untessellator-shapes`:
  primitives, profiles of lines and arcs revolved or extruded into faces labelled per facet, and the same with noise,
  split edges, flipped diagonals or shuffled facets. A fault found stays as an ignored test naming it.
- `tests/patch/`: patches and extrusions fitted to freeform faces, with and without guides: every vertex within the
  tolerance, each guide used on its line, and how near the true surface the fit stays between the vertices.
- `tests/freeform.rs`: patches read from the facets, on parts made there whose every facet's face is known: each freeform
  face in one piece, and none where elementary surfaces hold the part.
- `tests/extrusions.rs`: linear extrusions read from the facets, on prisms made there whose every facet's face is known:
  each such face whole and in one piece, and none where a face only looks like one.
- `tests/validate.rs`: a clean part has no bugs, and a facet in two groups is one.
- `tests/brep.rs`: the solids.
  - The exact test parts (tangent-fillet, ball-seat, cone-sweep, countersunk-plate, SampleBracket) become solids of
    one face per group on its surface, every edge a line or a circle.
  - Bodies touching along an edge come apart whichever way their facets face, one reaching out of another through its
    far side too, or are refused where nothing tells which facets are whose; so is a body given twice, a rounding apart.
  - A sliver filling a T-junction is absorbed.
  - An open mesh (strip-fillet-A), a mesh with no area and one with no volume are refused.
  - Each STEP written reads back (`step::read`, `step::measure`) to the same vertices, edges, faces, loops and
    shells, closed, every face kept, no edge off its faces or its vertices, its volume the mesh's within 0.5% (the
    hollow cube one body with a void and volume 26, the whole sphere and torus their exact volumes).
- `tests/watch.rs`: a watched run is the unwatched one exactly; told to stop at any ask, it returns `Cancelled`
  without panicking, within 250 ms; its progress never goes backwards.
- `tests/memory.rs`: the memory ledger stops the painting under any quota below its peak,
  and follows what a counting allocator sees.
- `tests/truth.rs`: the painting on the labelled meshes in `testdata/` (`*.truth.json` gives every triangle's true face
  and each face's type). Every face must be found whole, with the right type.
- `tests/regression.rs`: every test part's numbers against `ci/baseline.tsv` and its work against its reference,
  and the report and GLB well formed.
- `tests/step_gate.rs`: the CLI's `--solid`: an invalid file is not written (exit code 4) unless `--allow-invalid`.
- `tests/steps.rs` (feature `steps`): the decisions recorded, played back, give the painting's regions exactly.
- `tests/gallery/`: the gallery, the annotated set and the plane check, above.

The test parts' results are in `ci/baseline.tsv`. `testdata/` also holds parts without labels: SampleBracket and
the Galaxy watch stand (skipped: `ci/hints.tsv`).

## Test data and license

- `testdata/`: SampleBracket comes from the Untessellator studio's samples; ball-seat, cone-sweep, countersunk-plate,
  tangent-fillet (with their truth labels) and the Galaxy watch stand from its test fixtures, under its MIT license.
  strip-fillet-A and strip-fillet-C are synthetic open strips.
- `stls_collection/` (submodule, [untessellator-rs_stls_collection](https://github.com/romanjumper/untessellator-rs_stls_collection)):
  `unannotated/` holds gears from Thingiverse under CC BY-SA, each set with its license and source in
  `unannotated/README.md`. `annotated/` holds parts of the ABC dataset, their creators' (its `README.md` has the terms),
  and shapes from SolidCraft's tests. The script that gets and packs the ABC parts is its `tools/fetch_abc.py`.
- `stls_collection_private/` (optional private submodule): meshes whose license to publish is unknown, such as the
  one from a studio conversion report (Untessellator issue #4). They stay private until their authors agree.
- `gallery/`: the [Untessellator Gallery](https://github.com/h0witzer/Untessellator-Gallery), a submodule with its own
  terms (ABC dataset parts).

The code is under either of the MIT license (`LICENSE-MIT`) or the Apache License 2.0 (`LICENSE-APACHE`), at your
option. Contributions are taken under the same terms. It ports the Untessellator studio, MIT-licensed, whose
copyright notice (Derek Van Allen and the Untessellator contributors; CNCKitchen, Stefan Elitz) `LICENSE-MIT` keeps.
