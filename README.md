# untessellator-rs

Untessellator's geometry in Rust, as a command-line tool and a library. It loads an STL (or an OpenCTM file) and paints it into face
groups by the surfaces its facets vote for, each group on an analytic surface: plane, cylinder, cone, sphere or
torus. A group that no surface holds has no surface. It can also write the painted part as a STEP solid.

It is a port of the geometry in the [Untessellator studio](https://github.com/h0witzer/Untessellator)'s JavaScript,
without its learned models. Its one dependency is rayon, for threads; without it (`untessellator-core` with
`default-features = false`) the core runs on one thread and needs only the standard library.

## Crates

A Cargo workspace of four crates:

| Crate | What it holds |
|---|---|
| `untessellator-core` (`crates/untessellator-core`) | The math only, no files, processes, clocks or environment: the sketch, the votes, fitting, joining, deviation, the validator, and the solid as a B-rep model (`brep::Brep`: vertices, edges on lines, circles and B-splines, faces on placed surfaces). It never panics on purpose: every failure is an error returned to the caller. Every loop can be stopped, and its memory is counted (`watch.rs`). Its features: `parallel` (default: rayon's threads) and `trace` (the construction geometry and the competition recorded for a viewer; off unless asked for). Builds for WebAssembly. It is mirrored as a module of another crate, so its modules reach each other with `super::`, never `crate::`. |
| `untessellator-export` (`crates/untessellator-export`) | The file formats: STL and OpenCTM in (`stl`, `ctm`: MG1, the lossless method, through the `openctm` crate); out the JSON report, GLB and HTML viewer (`report`, with the construction geometry drawn by `scaffold_viewer`) and the solid as STEP AP214 (`step`). Builds for WebAssembly. |
| `untessellator-solidcraft` (`crates/untessellator-solidcraft`) | `solidcraft-cli`: builds a STEP solid in SolidCraft and reads back its measure. |
| `untessellator` (the root) | The command-line tools `untessellator` and `untessellator-validate` (its default feature `trace` turns on the core's, for the viewer), and a library re-exporting the other three (`untessellator::paint`, `untessellator::step`, ...; `untessellator::export` is `untessellator_export::report`). |

A program that only paints and fits depends on `untessellator-core` alone:

```rust
let mesh = untessellator_core::mesh::Mesh::new(positions)?; // 9 numbers per triangle
let watch = untessellator_core::watch::Watch::none();       // or Watch::new(cancelled, progress)
let votes = untessellator_core::vote::surfaces(&mesh, &watch)?;
let painted = untessellator_core::vote::painted(&mesh, &votes, &watch)?;
let solid = untessellator_core::brep::build(&mesh, &painted)?; // and untessellator_export::step::write(&solid, name)
```

`untessellator_core::reconstruct(positions, triangles, tolerance)` does all of it for a mesh given as points and
triangles (`reconstruct_watched` with a watch).

## Use

```sh
cargo build --release
./target/release/untessellator testdata/SampleBracket.stl -o out
```

The input may also be an OpenCTM file (`.ctm`, the MG1 method: the same facets, compressed about tenfold;
`ctmconv part.stl part.ctm --method MG1 --level 9` makes one). It is told by its header.

This writes three files to `out/`:

| File | What it holds |
|---|---|
| `SampleBracket.glb` | The part as glTF binary, one coloured node per face group, named by type and number from 1 (`Cylinder 3`). Its `extras` hold the group id (from 0, as in the JSON) and type, and each corner carries `_LEVEL`, its deviation level. Any glTF viewer opens it. |
| `SampleBracket.json` | Every group's type, triangle count, area, surface, fit residual (`rms`) and deviation; the part's deviation summary (`deviation`: area shares `on`, `maybe`, `off`, `none`), outline (`outline`), memory (`memory`: the ledger's peak, the quota and the share of it used, the peak per triangle) and the fillet guide's spines (`spines`). |
| `SampleBracket.html` | A self-contained viewer embedding both. Orbit the part, colour it by group, type, fit verdict, deviation heat map or surface (open with `#type`, `#fit`, `#deviation` or `#surface` to start there), and click a face or a list row to see the group's surface (the Surface view draws it whole). Under **Construction geometry** (all of it off until turned on): the votes with the evidence each gathered, and every surface and curve each stage built on the way to them, stage by stage, each taken, child, held or missed (the sketch's scaffold face planes and scaffold loop planes, axes, profiles, fillet strips, then seeding, widening, the competition, joints shortened, pieces refitted, simplest kinds, joining), and the fillet guide. A scaffold face plane has facets lying on it; a scaffold loop plane only a closed loop of the mesh's edges. They form trees read from the profiles: each section (round an axis, or beside a straight piece of an outline) runs from plane to plane through the rings where it turns; those rings joined into closed loops on one plane are scaffold loop planes, and a path's end on a scaffold face plane reaches that plane. Along each path its planes are neighbours, and from a root (the largest scaffold face plane in no tree yet) each one's neighbours in no tree are its children (teal, not green, with an arrow to the parent; a scaffold loop plane lime and thicker, a paler lime as a child, under the same checkbox). The **Competition** view colours each facet by the votes that claimed it, how narrowly it was won, whether it lost a claim on its surface exactly, or its owner after each round; click a facet for its claims and why the winner won. It loads three.js from jsDelivr. |

Options: `-o <dir>` (default: next to the input), `--tol <mm>`, `--memory <MB>`, `--solid`, `--threads <n>`,
`--no-html`, `-q`. Exit codes: 0 done, 1 failed, 2 bad arguments, 3 over the memory quota, 130 cancelled (the
first Ctrl-C stops the painting, a second ends the program).

`--tol` is how far a vertex may be from its surface for its group to be exact, *on its surface*: by default 1e-5 ×
the part's diagonal, at most 1e-2 ×; a smaller value is taken as the default (below it the fitters' own precision
decides). Raise it only for a part whose mesh you know is that coarse: groups within it join and count as on their
surface. A group is likely wrong past 1e-3 × the diagonal, or past twice the tolerance when that is more (from
5e-4 ×, for a scan or a very coarse mesh), so a doubtful band stays above it. A mesher leaves vertices a little off
a face along its seams, so each vote widens its own tolerance, up to 2.5 times this one, where its face goes on just
past it, and its group is judged against that.

`--memory` stops the painting, with exit code 3, once the structures it counts hold more than that much (default
64 MB + 16 KB a triangle).

`--solid` also writes `<name>.step`, the part as a closed solid, and builds it in SolidCraft when it is installed;
see [Solid output](#solid-output). It checks the mesh first (`brep::check`) and refuses one that is no solid before
painting it, writing nothing.

## The votes

The painter, in `crates/untessellator-core/src/`:

1. **The sketch** (`sketch.rs`), a first pass:
   - **Planes.** From the largest facet down, a plane grows over the facets it holds. Small planes are kept too,
     where their outline has an arc.
   - **Outlines.** Each plane's outline is followed into loops, and each loop is read as lines, arcs (short tangent
     arcs first) and circles.
   - **Axes.** The axes those circles and arcs turn round: two curves round one line, or a whole circle.
   - **Profiles.** For each axis, the profile of the surfaces round it, read from the mesh's rings as lines and
     arcs. An end of the profile is tangent to the plane beyond it. An arc may run through the vertices between two
     rings: a misplaced vertex is left out, and a single vertex is accepted where the arc is tangent at both ends.
   - **Fillet strips.** Narrow planes between two others are read as a fillet meshed in one chord where the mesh
     shows the curve, else as a chamfer.
2. **The seeding** (`vote.rs`). The fillets and the profiles' surfaces are votes. Then, from the largest facet
   down, each facet no vote holds yet seeds a patch round it. Each kind is fitted to it, also about the axes near
   it, and grown, and the fit with the most evidence becomes a vote. Evidence is corners held against the
   parameters a fit costs; a surface on a known axis does not pay for what the axis describes.
3. **Widening.** Each vote widens its own tolerance, up to 2.5 times the mesh's, where its face goes on just past
   it.
4. **The competition.** The votes compete for the facets, rounds of evidence, then fewer degrees of freedom:
   - a facet held on a surface exactly is not lost to a vote that holds it only widened;
   - a facet inside a sketched plane's outline goes to that plane, unless a vote holds the whole face.
5. **The passes:**
   - pieces whose surface the evidence cannot fix go to the vote beside them;
   - joints are shortened;
   - small votes are refitted with their curved neighbours;
   - islands inside one vote join it;
   - each curved vote takes the simplest kind that holds it.

`vote::painted` then makes each vote's connected pieces groups (`paint.rs`: the painting's types). It joins
neighbours that one surface holds (`join.rs`) and smooths the outlines (`smooth.rs`).

No freeform surface is fitted: `freeform.rs` is kept as a library of fitters, used by nothing yet. `vote::surfaces_traced`
and `painted_traced` record the construction geometry the viewer draws (`scaffold.rs`), with the core's `trace` feature;
off, or without it, they record nothing and the painting is the same. Progress, stopping and the memory quota go
through the watch, with or without it.

`ci/vote-check.sh` (not in the gate) scores the votes themselves against every gallery part's STEP faces
(`tests/gallery/votes.rs`): faces recalled, area partitioned right, noise and parameter errors, against
`ci/vote/gallery-baseline.tsv`.

## Solid output

`untessellator --solid part.stl` writes `part.step` (AP214) beside the report: the painted part as a B-rep solid
(`untessellator-core`'s `brep.rs` builds the model, `untessellator-export`'s `step.rs` writes it), its uncertainty
the painting's tolerance.

The mesh is checked before it is painted (`brep::check`, which `reconstruct` and the command line run first): it
must be closed, every edge's facets must pair (bodies may touch along an edge or face to face), and each body must
enclose a volume. One that is not is refused, and the error counts what is wrong in it as given: open edges, edges
of more than two facets, edges two facets run the same way, and facets lying on another (a surface sheet stacked
on a solid's faces, say).

- **Faces.** Every group on an analytic surface (plane, cylinder, cone, sphere, torus), doubtful or exact, becomes
  one face on that surface per connected piece. Facets with no trusted surface (unpainted, likely wrong) stay
  planar facets.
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
- **Topology.**
  - The mesh's vertices are welded (to 1e-6 of the diagonal).
  - A sliver, a facet whose middle vertex lies on its long edge (an STL's way of filling a T-junction), is dropped,
    and the single facet across that edge is split at the vertex.
  - Each body is turned outward. A mesh with holes or unfilled T-junctions, facets wound inconsistently or
    overlapping along an edge, no facets with area, or a body enclosing no volume is refused.
  - Bodies that touch, along an edge or face to face, are paired apart round each edge they share: each facet goes
    with the next one running the other way through its material, and two facets within the tolerance of one angle
    lie on each other. So each body is its own solid, and each face is one body's (bodies touching at a vertex
    share it).

When `solidcraft-cli`, the command line of the SolidCraft CAD application, is on the PATH (or `$SOLIDCRAFT_CLI`),
the STEP is built into a design, `part.sc`, and the solid reported, with any warning SolidCraft gives about it
(seam edges it added, edges off their faces, a kernel check the solid fails). SolidCraft is optional: without it
only the STEP is written.

```
solid: 2 bodies, 12 faces on surfaces and 0 facets, 24 edges (16 lines, 8 circles, 0 B-splines)
solidcraft: 2 bodies, closed, 12 faces (2 cone, 2 cylinder, 8 plane), volume 59472.409 mm3
```

Of the gallery parts painted wholly on their surfaces, all but five become closed solids with as many bodies as
their STEP (December 2026). The five are refused as not manifold:
- in four, the STEP's own bodies overlap, touch face to face, or include an open sheet body;
- in the fifth, the mesh of a single body is itself defective.

The gears of the extended set, whose involute flanks no primitive holds, keep those flanks as facets. *Closed* is
SolidCraft's: SMLib, its kernel, may still find fault with a solid (on cone-sweep, with the B-spline curves
SolidCraft makes for its seams).

`ci/compare-solids.py [id...]` checks the solids against the gallery's original STEP in SolidCraft:
- Each part is painted with its hints, and the original is opened with the rebuilt STEP inserted beside it.
- Each original body is paired with the rebuilt body nearest it (centre of mass and volume).
- Each pair is compared with `inspect.compare`: each surface's distance from the other both ways, material only in
  one, and the volume difference.

A part passes when its STEP is written with as many bodies as the original, all closed, within the tolerance both
ways (default the larger of 1 µm and 1e-4 × the diagonal) and with no material only in one. The script writes
`out/solid-compare.tsv` (`--tsv FILE`) and exits 1 on any failure. Options: `-j N` parts at once (default half the
cores), `--tol MM`, and `--keep DIR` to keep each part's files. It is a report, not part of the gate.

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

`deviation.rs` ports the studio's deviation views (`studio.js` `measureTriangle`, `deviationBand`). Every corner's
distance from its group's surface is divided by the part's diagonal, so parts of any size compare.

- **Per corner:** log10 of that distance, the heat map's level (one colour stop per decade from 1e-7).
- **Per group:** max, RMS, 95th percentile and mean over its distinct vertices, and a verdict from its farthest one
  against its tolerance (the mesh's, or its vote's widened one):
  - *on its surface* (`on` in the JSON) up to that tolerance;
  - *doubtful* (`maybe`) up to 1e-3 of the diagonal, or twice the tolerance when that is more;
  - *likely wrong* (`off`) past that (the export check's bars);
  - *no surface* (`none`) for a group with no surface.
- **Per part:** the area share in each verdict, the worst corner, and the area-weighted RMS.

## What is ported

In `crates/untessellator-core/src/` unless said:

| Rust | From (Untessellator `js/`) |
|---|---|
| `stl.rs` (untessellator-export): binary and ASCII STL loading | |
| `geom.rs`: vectors, small linear solves, a direction square to another | `meshCore.js`, `gaussMap.js` |
| `mesh.rs`: welding, edge pairing, dihedral adjacency, facet curvature, the tolerance | `meshCore.js`, `bodies.js` (`pairEdges`), `curvature.js` |
| `surface.rs`: the analytic surfaces: distance, normal, type | `regionGrow.js` (`surfaceEval`) |
| `fit.rs`: the five fitters, Levenberg–Marquardt refinement with Cauchy weights, start selection, the simplest-first classifier, a cache of fits by facet set | `gaussMap.js` |
| `grow.rs`: crease barriers, low-poly tolerances | `regionGrow.js` (`paintFrom`) |
| `deviation.rs`: corner levels, group verdicts | `studio/studio.js` |
| `sketch.rs`: the first pass: scaffold face planes and their outlines, axes, the sections (profiles and the rings where they turn), scaffold loop planes, fillet strips, scaffold plane trees | (not in the studio) |
| `vote.rs`: the votes, the painter; `paint.rs`: the painting's types | (not in the studio) |
| `scaffold.rs`: the facet tests, and the construction geometry and votes the viewer draws; `scaffold_viewer.rs` (untessellator-export) draws them | (not in the studio) |
| `join.rs`: neighbours on one surface joined; `on_surface.rs`: whether a surface holds facets | (not in the studio) |
| `freeform.rs`: B-spline forms (extrusion, ruled, patch) as a library, used by nothing yet | (not in the studio) |
| `smooth.rs`: the outline's length and turning, and the pass that smooths it | (not in the studio) |
| `guide.rs`: the fillet guide, each round's spine | (not in the studio) |
| `watch.rs`: stopping, progress and the memory ledger | (not in the studio) |
| `report.rs` (untessellator-export): the GLB, the JSON report and the viewer | `studio/` (the viewer) |
| `par.rs`: work spread over the cores, gathered in order | (not in the studio) |
| `validate.rs`: bugs and warnings besides deviation (`untessellator-validate`) | (not in the studio) |
| `brep.rs`: the painted part as a B-rep solid (`--solid`) | (not in the studio) |
| `step.rs` (untessellator-export): the solid as STEP AP214 | (not in the studio) |
| `lib.rs` (untessellator-solidcraft): `solidcraft-cli` run and read | (not in the studio) |
| `src/main.rs`, `src/bin/validate.rs` (untessellator, the root): the two command-line tools | |

## Differences from the studio

- **No learned models, no seed fills.** The studio's auto-paint loop and its models are not ported: the facets vote
  for surfaces instead (see [The votes](#the-votes)).
- **Joining.** After painting, neighbouring groups that one surface holds, with one verdict on it and no sharper
  edge between them than the type allows, are one face split in painting: they are joined into one group carrying
  it (`join.rs`).
  - A group lies on a surface when every vertex is as close to it as to the group's own fit (4× its own deviation,
    at least the tolerance, never past its own verdict's bar) and every facet faces along it.
  - The surfaces tried are each group's fit, the joint fit of groups that repeat round one of the part's axes, and a
    sliver's with its neighbour.
  - Groups apart on one surface stay apart, each with its own surface.
- **Short, smooth outlines.** Groups should have outlines as short and smooth as their tolerance allows, and that
  outranks deviation under a micrometre.
  - `smooth.rs` measures both: the *perimeter* (the length of the boundary between groups, each edge once) and the
    *turns* (its total turning, in turns: a circular edge is 1; corners where three groups meet don't count).
  - The report has them as `outline`, the CLI prints them, and every baseline has them as `perimeter` and `turns`
    (lower is better), with the true faces' `*_truth` as the target.
  - A last pass smooths the outlines: a boundary facet moves to the neighbouring group across one of its edges when
    that group's surface holds it, and the outline there gets shorter or smoother and neither longer nor rougher.
- **Stopping and memory.** A caller can stop the core at any moment through its `watch::Watch`.
  - No loop runs more than 1000 iterations without asking the watch, so `Error::Cancelled` comes back within
    milliseconds.
  - Every array that grows with the input is counted in a ledger as it fills, from lengths, so the count is the same
    on every machine. Past the quota the run stops with `Error::OverQuota`.
  - The watch is told each stage's progress.
- **Threads.** `par.rs` spreads the independent work over rayon's threads: the fits of each vote's kinds, the six
  axis searches of a cylinder or cone fit, the refits after the competition.
  - Results are gathered in serial order, so the output is the same on any number of threads.
  - The core builds no pool and reads no setting. It runs on the pool it is called in, which the application
    chooses (`pool.install(|| vote::surfaces(..))`), else on rayon's global one (`RAYON_NUM_THREADS`, or every
    core). The CLI's `--threads <n>` paints on a pool of n.
  - A pool of one thread, or a platform that can start none (WebAssembly without threads), runs it all on the
    calling thread. Built without its `parallel` feature (`default-features = false`), the core always does, and
    depends on nothing.
  - In the browser, a web app that sets rayon up on Web Workers (`wasm-bindgen-rayon`) paints in parallel with no
    change to the core.

## To do

- **Separate plane and curve tolerances.** One tolerance (1e-5 × the diagonal, or `--tol`) serves every kind, but
  a mesher puts a plane's vertices on it exactly (residuals of 0 to a few µm), while a curved face's lie on it only
  as well as its source allows.
  - Estimate a plane tolerance and a curve tolerance from the mesh: the sketch's big planes' residuals, and its
    confident curved votes'. Keep each between a float floor and today's tolerance as a ceiling.
  - Use each for its kind everywhere a tolerance is used: growing, holding, widening, the competition, joining,
    smoothing, and each group's verdict. Report both, and keep `--tol` and the `tol=` hints as the ceiling.
  - A widened plane would then no longer reach a seam facet that lies on the cylinder beside it, which only the
    competition's `EXACT_SHARE` rule keeps off now.
- **Set the memory quota from measurements.** `watch::default_quota` (and the CLI's `--memory` default) is still a
  placeholder, 64 MB + 16 KB a triangle.
  - Measure the ledger's peak per triangle (`memory.perTriangle` in each report) on every test, extended and
    gallery part with no quota, leaving out the hint-skipped parts.
  - Set the base and per-triangle constants with a margin above the largest, and update the usage text with them.
- **Bound the votes' work on large gears.** Seven gears of the extended set are skipped as too slow for the votes
  (`ci/hints.tsv`).

## CI

`ci/check.sh` is the gate. The parts are in three groups by size (`tests/common/groups.rs`): small up to 20,000
triangles, medium up to 100,000, large above. It runs the groups asked for, small first, and stops at the first
failing step:

```sh
ci/check.sh                         # the small parts: while working, and what a CI runner runs
ci/check.sh --group small,medium    # before every commit
ci/check.sh --group all             # before every push and release
ci/check.sh --group medium          # one group alone (any list of small, medium, large; all)
ci/check.sh --quick                 # without the CLI end to end (while iterating)
ci/check.sh --freeform              # also the gallery and private parts with freeform STEP faces (left out by default)
ci/check.sh --group all --update    # regenerate the baselines of the groups run (intended changes only)
GALLERY_ONLY=00005663,p-00000378 ci/check.sh   # some gallery and private parts, after a build, nothing else
```

Before the groups, once, it checks:
1. The test data against its checksums.
2. Formatting.
3. A build with warnings as errors.
4. The library built for WebAssembly (`wasm32-unknown-unknown`, `wasm32-wasip1`: `rustup target add` them), with
   SampleBracket painted under Node's WASI exactly as natively (`examples/paint_summary.rs`).
5. No panics in `untessellator-core` (its lints and an `assert` scan), and clippy with every warning an error.
6. The unit tests.

Then, for each group, every set's parts of that group:
1. The labelled test parts against their truth (`tests/truth.rs`).
2. The test parts against `ci/baseline.tsv` (`tests/regression.rs`): every part's group counts, deviation, outline
   and truth scores; anything worse or any changed count fails.
3. The CLI on the test parts, with what it writes checked.
4. The extended set, the gallery and the private set, below.

On your own machine every part's painting time is checked too (`tests/common/timing.rs`):
- The time is CPU time: each part paints on a thread of its own and is charged that thread's CPU clock, so other
  work on the machine does not count.
- A part more than twice as slow, or a set more than a quarter slower, fails, and a watchdog stops a part that
  hangs.
- The times are each machine's own and not in git. Record them once before testing
  (`UPDATE_TIMING=1 ci/check.sh --group all`) into `ci/timing.tsv`, `ci/extended-timing.tsv`,
  `ci/gallery-timing.tsv` and `ci/private-timing.tsv`. With none recorded, none is checked.

`.github/workflows/ci.yml` runs the same script (the small parts) with timing off (`UNTESSELLATOR_TIMING=off`; any runner with `CI`
set skips it too), the watchdog only stopping a part that hangs for half an hour.

Outside the gate:
- `ci/vote-check.sh`: the votes against the gallery's STEP faces.
- `ci/equivalence.sh <commit>`: a change meant to change no output, checked. It paints every part as built from
  that commit and from the working tree, and compares the files and the CPU each took.

`AGENTS.md` has the rules, including when a baseline may be regenerated.

## Per-part hints

`ci/hints.tsv` gives a test part, gear or gallery part hints (`tests/common/hints.rs`): `skip`, or `tol=<mm>` to
paint it with that tolerance, as `--tol` does. Each line says why.
- **Two gallery parts carry a tolerance:**
  - 00005511_003, at 1.6e-5 of its diagonal: 30 facets on no face of its STEP, 0.46 µm off its r = 0.5 cylinder.
  - 00008046_007: its STEP is itself a triangle mesh.
- **Skipped:**
  - gallery parts whose STEP has freeform faces, or whose mesh is too coarse to paint automatically;
  - the Galaxy watch stand, whose ruled and other freeform faces are no longer fitted;
  - eight gears: seven too slow for the votes for now, and the worm gear, whose helical flanks are patches.

## The gallery, the private set and the extended set

`gallery/` is the [Untessellator Gallery](https://github.com/h0witzer/Untessellator-Gallery) as a git submodule:
313 CAD parts (ABC dataset parts meshed by Onshape, plus hand-painted ones), each with its input STL and original
STEP. They are the 185 the studio matched (172 one-shot, 13 painted by hand) and the 128 one-shot parts it missed
("not matched yet": their STL beside the zip, not in it). 26 are skipped by their hints.

Of the 287 painted, 265 are painted face for face: all 185 matched ones, and 80 of the 102 misses, finding 99.7% of
their faces whole.

`ci/check.sh` fetches the gallery if needed, extracts the parts to `target/gallery/`, and runs `tests/gallery/`
on each group's parts whose STEP faces are all analytic (a part with a B-spline or other freeform face runs only
with `--freeform`), every part on its own core (and at most 4 million triangles at once, `GALLERY_TRIANGLES`).
The same test scores the private collection's annotated parts (`stls_collection_private/annotated/`, 236 CAD parts
from public Onshape documents, each `input.ctm` and `original.step.zst`) where it is checked out, against
`ci/private-baseline.tsv`:

- **The truth** comes from the original STEP (`tests/gallery/step.rs` reads its faces' analytic surfaces).
  - A triangle belongs to the face whose surface holds all three of its corners, within 1e-5 of the diagonal.
  - Faces on one surface are told apart by connectivity; any the mesh joins are scored as one (`merged`).
  - A part whose STEP is itself a triangle mesh, or has no faces, has no design faces to score against: it is not
    annotated, and is reviewed on its deviation alone.
- **The scores** are those of `tests/truth.rs`: the clean and typed area shares, and the faces found whole. `counts`
  is 1 when the groups are the original's faces exactly, by number and type: the gallery's own second criterion.
- **Deviation** is in the baseline too, as for the test parts: worst and RMS (× the diagonal; worse past twice
  the baseline's, above 1e-7) and the area shares on the surface, doubtful, likely wrong and with no surface. Any
  doubtful, likely-wrong or surfaceless area where the baseline had none fails.
- **The gate** compares every part with its set's baseline (`ci/gallery-baseline.tsv`, `ci/private-baseline.tsv`)
  and fails on anything worse. Each run's table is written to `target/gallery-report.tsv` and
  `target/private-report.tsv`.
- **Pages**: `GALLERY_PAGES=<dir>` writes each part's viewer to `<dir>/<id>.html`, with two extra views:
  - **CAD**: every facet coloured against the original's faces (found whole, missing, wrong type, a stray bit, an
    extra group, on no face), with the missing faces, wrong types and extra groups listed;
  - **Original CAD**: the STEP's own faces.

  For example, `GALLERY_PAGES=out/review GALLERY_ONLY=00002906_002 ci/check.sh`.
- **To review**: each run ends with the parts worth looking at, worst first: those not painted face for face, or
  with any area doubtful, likely wrong or with no surface. A part painted face for face and on its surfaces is
  never listed, however coarse its mesh and however near the tolerance its vertices. Parts the user has accepted
  as painted (`ci/reviewed.tsv`) are left off the list, and their baseline rows are still checked.
- **Order and time**: in each group the extended set runs first, then the gallery, then the private set; parts run
  shortest first and each part's regressions are printed when it is done. Times are checked against this machine's
  `ci/extended-timing.tsv`, `ci/gallery-timing.tsv` and `ci/private-timing.tsv` like the test parts'.
- **The extended set** is meshes with no CAD to compare with. The ignored test `extended_against_the_baseline` in
  `tests/regression.rs` measures them like SampleBracket (counts, deviation, area on the surfaces, outline) against
  `ci/extended-baseline.tsv`, with the regression test's rules. Its parts:
  - `stls_collection/unannotated/`: 17 gears from Thingiverse, up to 151k triangles, many with involute flanks (no
    surface: no freeform is fitted). 9 of them are measured; the hints skip the others. They are in the
    [untessellator-rs_stls_collection](https://github.com/romanjumper/untessellator-rs_stls_collection) repository,
    a git submodule that `ci/check.sh` fetches like the gallery (see its README for sources and licenses).
  - `stls_collection_private/`, optional and private: meshes shared without a license to publish them, named
    `private/<set>/<stem>` in the baseline. `ci/check.sh` fetches it when it can and otherwise skips its parts,
    as does a clone without access to it (`git clone --recursive` leaves it out: `update = none`).

## Tests

```sh
cargo test --release -- --nocapture
```

- `tests/fits.rs`: each fitter on an exact tessellation of its own primitive, posed off the axes. It checks the
  parameters come back and that the classifier names the type.
- `tests/freeform.rs`: the freeform fitters (a library, not used in painting) on made-up surfaces:
  - an extruded involute is an extrusion;
  - a twisted strip is ruled;
  - a smooth bump is a patch;
  - a helical flank in three strips is none of them.
- `tests/join.rs`: what joins and what does not:
  - touching strips of one cone, each flat enough to be a plane alone, join into one cone;
  - a plane painted as two halves joins into one plane;
  - a hub's end cap does not join its cylinder.
- `tests/validate.rs`: a clean part has no bugs, and a facet in two groups is one.
- `tests/brep.rs`: the solids.
  - The exact test parts (tangent-fillet, ball-seat, cone-sweep, countersunk-plate, SampleBracket) become solids of
    one face per group on its surface, every edge a line or a circle.
  - Bodies touching along an edge come apart whichever way their facets face.
  - A sliver filling a T-junction is absorbed.
  - An open mesh (strip-fillet-A), a mesh with no area and one with no volume are refused.
  - Where SolidCraft is installed, it builds each part and finds it closed, every face kept, no edge off its faces
    or its vertices, its volume the mesh's within 0.5%.
- `tests/watch.rs`: a watched run is the unwatched one exactly; told to stop at any ask, it returns `Cancelled`
  without panicking, within 250 ms; its progress never goes backwards.
- `tests/memory.rs`: the memory ledger is the same on any pool, stops the painting under any quota below its peak,
  and follows what a counting allocator sees.
- `tests/truth.rs`: the painting on the labelled meshes in `testdata/` (`*.truth.json` gives every triangle's true face
  and each face's type). Every face must be found whole, with the right type.
- `tests/regression.rs`: every test part's numbers and painting time against `ci/baseline.tsv` and
  `ci/timing.tsv`, and the report, GLB and viewer well formed (the gate's last group).

In the tables below, deviation is × the diagonal, and *on* is the share of the area whose group is on its surface.
Seconds are CPU painting times on one machine; yours are in your `ci/timing.tsv`.

| Part | Faces | Groups | Clean | Worst dev. | RMS dev. | On | Seconds |
|---|---|---|---|---|---|---|---|
| tangent-fillet | 4 | 4 | 100% | 2.5e-8 | 6.0e-9 | 100% | 0.21 |
| ball-seat | 3 | 3 | 100% | 2.0e-8 | 7.8e-9 | 100% | 0.19 |
| cone-sweep | 10 | 10 | 100% | 1.6e-8 | 4.3e-9 | 100% | 0.18 |
| countersunk-plate | 5 | 5 | 100% | 1.5e-8 | 4.2e-9 | 100% | 0.09 |
| strip-fillet-A (synthetic) | 3 | 3 | 100% | 1.3e-8 | 3.7e-9 | 100% | 0.05 |
| strip-fillet-C (synthetic) | 3 | 3 | 100% | 1.2e-8 | 3.1e-9 | 100% | 0.05 |

`testdata/` also holds two parts without labels. The Galaxy watch stand, with ruled and other freeform faces that
are no longer fitted, is skipped (`ci/hints.tsv`). SampleBracket:

| Part | Triangles | Groups | Worst dev. | RMS dev. | On | Doubtful | No surface | Seconds |
|---|---|---|---|---|---|---|---|---|
| SampleBracket | 1,500 | 24 | 5.7e-8 | 5.0e-9 | 100% | 0% | 0% | 0.16 |

## Test data and license

- `testdata/`: SampleBracket comes from the Untessellator studio's samples; ball-seat, cone-sweep, countersunk-plate,
  tangent-fillet (with their truth labels) and the Galaxy watch stand from its test fixtures, under its MIT license.
  strip-fillet-A and strip-fillet-C are synthetic open strips.
- `stls_collection/` (submodule, [untessellator-rs_stls_collection](https://github.com/romanjumper/untessellator-rs_stls_collection)):
  `unannotated/` holds gears from Thingiverse under CC BY-SA, each set with its license and source in
  `unannotated/README.md`.
- `stls_collection_private/` (optional private submodule): meshes whose license to publish is unknown, such as the
  one from a studio conversion report (Untessellator issue #4). They stay private until their authors agree.
- `gallery/`: the [Untessellator Gallery](https://github.com/h0witzer/Untessellator-Gallery), a submodule with its own
  terms (ABC dataset parts).

The code is under either of the MIT license (`LICENSE-MIT`) or the Apache License 2.0 (`LICENSE-APACHE`), at your
option. Contributions are taken under the same terms. It ports the Untessellator studio, MIT-licensed, whose
copyright notice (Derek Van Allen and the Untessellator contributors; CNCKitchen, Stefan Elitz) `LICENSE-MIT` keeps.
