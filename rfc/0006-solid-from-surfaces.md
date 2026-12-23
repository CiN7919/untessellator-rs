# RFC 0006: The solid from the surfaces: edges, corners and loops read from the faces' surfaces, the mesh a cloud

- Status: built 2026-12-23, experimental; section 14 is the outcome, measured. An experimental exporter, on the
  page's experimental bar with a dashboard of its own (section 7); the solid as built today, the STEP button's, stays
  as it is. Section 4 is a measurement made before anything was built; the rest is the design, changed where the
  build proved it wrong (each change marked "Changed in stage n" or "Changed in the build", with why).
- Depends on: the painting (`painting::Painted`: each group's surface or patch, its facets, its tolerance), the solid
  (`brep.rs`: `Brep`, `meeting`, `snap`, `Curve`, `Section`, `canonical`, `facing`, `coincide`) and its STEP
  (`untessellator-export`: `step::write`, `step::read`, `step::measure`, `step::judge`, `step/seams.rs`); the page's
  B-rep state (`web/brep.js`) and the module's `solid()` and `gaps()` (`web/wasm/src/lib.rs`, `gap.rs`).
- Touches: new `brep/surfaces.rs` (the build), `brep/contacts.rs` (neighbours and contacts) and `brep/away.rs` (how
  far the solid's edges and corners run from the mesh) in the core; `brep.rs` (`On`, `snap` and the curve helpers
  shared, not copied); `pipeline.rs` (step 3 skipped for this build, `solid` given the builder); `watch.rs` (stage
  names); the module's `lib.rs` and `gap.rs` (6.3); the page's new `surfsolid.js`, `brep.js` (its drawing shared),
  `app.js`, `worker.js`, `index.html`, `style.css`; `src/main.rs` (a flag, for the measurements); `tests/brep.rs`,
  `tests/watch.rs`, `tests/memory.rs`, `tests/gallery/solids.rs`; `README.md`, `web/README.md`,
  `docs/agents/core.md`.
- Not ported from the studio: the studio builds no solid.

## 1. Motivation

The solid is built from the mesh. `brep::build` welds the facets, pairs every edge with its twin and turns the
facets outward (`weld`, `twins`, `orient`); the layout then reads every edge, corner and loop of the solid from the
half-edges between groups and the fans of facets round each vertex (`lay_out`). A face whose neighbours' surfaces do
not meet it near the mesh becomes planar facets. The solid is therefore exactly as sound as the mesh: an open edge,
an edge of more than two facets, two facets running an edge the same way or two facets lying on each other, and
nothing is built (`topology` refuses before the painting).

The painting does not need any of that. It reads surfaces from facets and their neighbours, and paints a broken
mesh as it paints a sound one. A face of the solid needs only its surface and where on it the face lies; an edge
only the two surfaces it runs along and where it starts and ends. The facets inside a face are thrown away by the
solid anyway: a hole among them, a facet twice, a facet turned over or a fold far below the tolerance changes
nothing about the face, yet today each refuses the whole part.

A mesh's defects are also many problems, not one: holes, T-junctions, bodies touching or overlapping with shared or
stacked facets, sub-tolerance folds. Repairing each is a fix of its own, and each fix changes the facets the
painting reads. Building from the surfaces sidesteps all of them where it can.

## 2. Idea

**Build the solid from the faces' surfaces, and read the mesh only as a cloud: each face's facet corners and
normals, in no order, never their connectivity.**

| What the solid needs | Today, from the mesh | Here |
|---|---|---|
| which faces are neighbours | the half-edges between two groups | faces whose points come within reach of each other, where their surfaces meet there (5.2) |
| an edge's curve | the boundary vertices moved onto both surfaces | the closed-form line or circle of the two surfaces, else `meeting` through the contact points (5.3) |
| a corner | a vertex where three faces' half-edges meet, moved onto their surfaces | the point on its faces' surfaces nearest where their points meet (5.4) |
| a face's loops | the boundary half-edges in order round the face | the face's edges joined at its corners, on the side its points lie (5.5) |
| which way a face faces | the facets turned outward | its facets' normals against its surface's, by vote (5.6) |
| bodies and voids | the shells of facets | the shells of faces, each void by its volume's sign (5.6) |
| a face with no surface | planar facets | none: the build is refused there, its place told (5.7) |

The points are only a witness: they say where a face is, never how it is joined. They are also the measure: the
solid built this way is judged by how far its edges, corners and faces run from the mesh it was read from, and by
its volume against the mesh's. On the page that is the dashboard of an experiment of its own, **Solid from
surfaces**: its edges drawn, the ones too far from the mesh marked, the volumes compared, and the most the solid adds
to the mesh and takes from it, against the tolerance (section 7).

## 3. Glossary

| Term | Meaning | In the code |
|---|---|---|
| cloud | a face's facet corners and normals, unordered | new |
| reach | how far two faces' points may lie apart and still touch: the mesh's median facet size | `Mesh::median_size` |
| contact | a face's point within reach of another face's point | new, `contacts.rs` |
| neighbours | two faces with contacts spread past a few reaches, whose surfaces meet there | new |
| triple contact | a point within reach of three faces | new |
| conditioning | how far a corner moves per unit of error of its surfaces: the inverse of the least singular value of the matrix of their normals there | new (measurement) |
| tangent edge | an edge whose two surfaces cross at under 1 degree | as in the report's "edges between faces tangent along them" |
| away | how far an edge or corner of the solid runs from the mesh: the largest distance of its points from the nearest facet of its faces | new, `brep/away.rs` |
| added, removed | the volume between a face and its facets where the face lies outside the material's facets (the solid adds it) or inside (it takes it); the largest gap each way | `gap.rs`'s `added`, `removed`, `worst` |

## 4. Measurement (2026-12-23)

Before any design: can the solid's topology be read from the surfaces and the clouds at all? A scratch program
(not committed; its measures become stage 1's test, section 9) painted each part with the NG flow, built the solid
the mesh way as the reference, and then, from each face's surface and its facets' corners alone, read the
neighbours and the corners and compared them with the reference's. The set: the gallery and testdata parts the mesh
build accepts, 309 of them (the 7 it refuses or cannot paint left out).

| Question | Result |
|---|---|
| Neighbours by proximity (points within one median facet size) | 36950 of 36950 of the solid's pairs found, none missed |
| Pairs by proximity that share no edge | 2637 with contacts spread along a length (a slot, a thin wall, faces near across a corner); 20857 touching at a point only (dropped by the spread) |
| Corners where three surfaced faces meet | 17877 |
| of them well conditioned (moved less than 10x their surfaces' error) | 13657 (76%) |
| moved 10 to 1000x | 810 (5%) |
| moved over 1000x: near-tangent, three normals nearly dependent | 3410 (19%) |
| whose surfaces' error so moved exceeds the point tolerance | 3792 (21%): their place along the tangency is the points' to say |
| reached by Newton on the three surfaces from the triple contacts, to within the point tolerance | 15141 (85%); plain Newton, refusing near-singular steps |
| Corners where more than three surfaced faces meet | 2905 |
| Edges between surfaced faces | 37274 |
| of them tangent (under 1 degree) | 2342 (6%), 80 of them B-splines: the rest known lines and circles |
| Parts entirely on surfaces (no face left as facets) | 234 of 309; 37 have over 1% of their area as facets |
| Parts passing every test above (all on surfaces, neighbours exact, no corner past the tolerance, none of more than three faces) | 117 of 309 |

What it says:

- **Neighbours are easy.** Proximity finds every pair; the false ones are pairs near each other where their
  surfaces do not meet, which the test of 5.2 removes.
- **Most corners are the surfaces' alone.** A fifth sit where a fillet meets its neighbours almost tangentially:
  there three surfaces do not fix a point, and the points must. That is what the mesh build does today with mesh
  vertices; here it is a point of the cloud, not of a facet fan.
- **The order round a corner is new work.** 14% of the corners are of more than three faces; the mesh gave their
  order, here it is read from the edges' tangents.
- **A part off its surfaces has no fallback.** A quarter of the parts keep some facets; this build has nothing to
  put there.

### 4.1 Stage 0: the meshes the mesh build refuses (2026-12-23)

The same question on the meshes the mesh build refuses (the private set's refusals, two testdata parts, one
mesh of the main clone's own): 58 meshes, 57 measured (one ran past 15 minutes in the scratch program and was
stopped), 2.2 million facets, 52087 faces. Most are refused as crowded or stacked (bodies given twice, or lying in
each other), a few as open (holes) or with facets joined three to a side. Every one paints whole: no facet is
left on no surface. There is no solid to compare with, so two references stand in for it:

- **A**: the pairs of faces the mesh itself joins (a facet of one beside a facet of the other) along more than three
  reaches; it misses pairs across a hole, and counts nothing across a stack.
- **B**: on the 54 meshes with their original STEP, the pairs of the original's faces that share an edge, each face
  of the painting given the original face its facets lie on (most of them); a corner of the original is one
  reached by the painting when its faces are each some face's, and found when a corner of the build lies within
  twice the tolerance of it.

Two readings of the contacts were measured. The first, as 5.2 stood (the faces' facet corners as their points, a
pair's contacts spread over three reaches, then the meeting test), missed 11155 of A's 40788 pairs (27%) and 6682 of
B's 20089 (33%): a face meshed in long facets has its corners far apart along its border, so its contacts with a
neighbour are few and do not spread, and the rim of a small hole spreads over less than three reaches whatever its
facets. The second, which 5.2 now describes, is what the build uses:

| Question (the second reading) | Result |
|---|---|
| A's pairs found | 37845 of 38137 (99.2%); the 292 missed all touch, but their surfaces miss each other at the contacts by more than a reach (`snap` fails); 34 of them are joined in the original, 239 have a face the original cannot name (no STEP, or a face across several original faces) |
| B's pairs found | 19444 of 19533 (99.5%) |
| Pairs found that A does not hold | 639427: 406751 of faces on one original surface (a body given twice, or a face painted in several groups: one face, 5.1), 215888 joined in the original (across stacked copies), 11612 joined nowhere (8 meshes hold 78% of them) |
| Original corners reached by the painting, found | 17078 of 17754 within twice the tolerance (96%), 17694 within a reach (99.7%) |
| Clusters of triple contacts whose three surfaces `snap` reaches | 546835 of 653284 (84%); plain Newton on the three, refusing near-singular steps: 302555 (46%) |

What it says:

- **Neighbours hold on broken meshes.** Read from each face's own border, the pairs are found across holes, stacks
  and folds as on sound meshes; the build can go on (section 10 says to stop otherwise).
- **The spread rule goes.** It lost a quarter of the pairs; the nearest-face rule of 5.2 removes what it was for (a
  touch across a corner gives a pair with no curve between its corners: no edge, 5.3).
- **`snap` in place of Newton.** At tangencies Newton stops; `snap`'s least-norm steps keep the point the cloud
  gives along the direction the surfaces leave open.
- **Stacked bodies are most of the refused set.** Their duplicated faces touch everywhere; 5.8 leaves them refused,
  and this build will refuse them too (an edge of more than two faces). What it can take are the holes, folds,
  turned facets and T-junctions inside and along sound bodies.

## 5. Design

### 5.1 Faces

One face per group on a fitted surface (`canonical`, turned to its nappe by `facing`) or a patch, as
`build_stepped` makes its candidates. A group judged `Verdict::Off` is no face, as today. (Changed in stage 1: a
group is not split in pieces by proximity; a group in two pieces gives a face of two loops, or is refused where its
pieces belong to different shells, which the solid's own checks find.) Each face keeps its group's tolerance (`Group::tol`, never below the
mesh's): the tolerance of its edges and corners is the wider of its faces' (AGENTS.md: the regions' own
tolerances).

Two faces on one surface (`same_on`: `coincide`, or one patch) whose points touch are one face: they meet
everywhere, in no curve, and with no mesh there is no polyline to put between them (today's edge for them). Its
tolerance is the widest of theirs.

### 5.2 Neighbours and contacts (`brep/contacts.rs`)

Each face's points are its border as its own facets give it: the sides of its facets that no other facet of the
face shares, sampled at most half a reach apart (changed in stage 0: a face's facet corners alone lie too far apart
along a border of long facets). Where the mesh is broken inside a face (a hole, a stacked facet), the break is
border too, and its points touch nothing. They go into one grid of cells a reach wide.

A point **touches** the other faces nearest it: those with points within a reach, and within half a reach of the
nearest of them. Where three faces meet a point touches the other two; along a face narrower than a reach the points
of each side touch the narrow face, not the face beyond it (open question 2). A pair's **contacts** are the points of
either that touch the other.

A pair is neighbours when its two surfaces meet near its contacts: `snap` from a contact onto both surfaces, within
the wider of the two faces' tolerances, moves it less than a reach. The contacts so moved are the pair's points on
both surfaces. (Changed in stage 0: the rule that the contacts spread over three reaches is gone. It lost a quarter
of the pairs on the refused meshes, the rims of small holes among them; a touch across a corner now gives a pair
whose curve has no two corners round any of its contacts, and so no edge, 5.3.)

A triple contact is a point touching two other faces or more. The grid, the contacts and the pairs are input-sized:
charged in the ledger, and every loop over them asks the watch.

### 5.3 Edges

For each pair of neighbours, its contacts on both surfaces (5.2) in pieces (each within a reach of another of its
piece), and each piece's curve:

- **Known curves**: `meeting_curve` gives the line or circle in closed form where the two are one direction's or
  one axis's (coaxial surfaces of revolution, planes, a cylinder along a plane). That is nearly every edge,
  tangent ones included (2262 of 2342 in section 4). Pieces on one known curve are one branch.
- **Several branches**: a cylinder through a plane meets it in two lines; a torus a plane in up to four circles.
  Each piece finds its own branch, so each branch holds the contacts along it.
- **Cut at the corners**: the corners (5.4) of both faces within a reach of a branch, in order along it. Each stretch
  between two consecutive ones is an edge when the contacts cover at least half of it (points along it a reach
  apart, each within a reach of a contact); covered less than whole, it is **bridged** (a hole in the mesh across
  the border). The edge is the closed form through its two corners (`Curve::through`); where a corner lies off the
  curve past the tolerance (a corner placed by the points at a tangency), the curve through points of the branch
  moved onto both surfaces (`refine`, `curve_through`). (Changed in stage 2: this replaces "pieces one edge when no
  third face's contacts lie between them", which needs the order the corners give anyway; a touch across a corner
  gives a branch with no two corners round its contacts, and so no edge.)
- **A circle no corner cuts** is one closed edge from a vertex of its own, as today, when the contacts cover half of
  it. A line with no corner, or contacts running on more than three reaches past the last corner of a line, is a
  corner not found: refused there.
- **Others** (no closed form): each piece's contacts walked in order (from its far end, to the nearest point ahead
  within two reaches); walks whose ends are at no corner joined end to end, nearest first (bridged); cut at the
  corners on them as above; each piece between two corners a B-spline through its points on both surfaces
  (`refine`, `curve_through`), as an edge is made today from a border's vertices. A walk whose ends meet with no
  corner on it is a closed edge; one ending at no corner is refused there.

### 5.4 Corners

For each three faces a triple contact touches (its first six faces, every three of them), its triple contacts in
clusters (each within a reach of another of its cluster): the point on the three surfaces nearest the cluster's
mean, by `snap` from it within three reaches, to the widest of their tolerances. `snap`'s steps are the least-norm
ones: where the surfaces fix the point it goes there, and along a direction they leave open (a tangency) it stays
where the points are. So one rule serves both kinds of corner of section 4. Each corner keeps its conditioning: the
inverse of the least singular value of its surfaces' normals there (past 1000, the points placed it).

The corners found of several triples within two reaches of each other are one corner of all their faces (four or
more), when all their surfaces meet there (`snap` again); else those within twice the tolerance of each other are
one, the rest apart (a short edge between two corners). (Changed in stage 2: a corner is no longer refused when its
surfaces do not meet near it: its triple is then no corner, and the edges that needed it are refused instead, at
their place, which says more of where the mesh is.)

### 5.5 Loops

Each face's edges joined at their vertices: at each vertex of a face exactly two of its edges' ends, and the loop
goes on along the other one. (Changed in stage 3: no order round a corner in the face's parameters. Two ends a face
and a vertex is every corner of a manifold solid, a corner of more than three faces too: each face has two edges
there. A face meeting itself at a vertex, four ends, is refused for now.) Each loop is turned so the face lies on its
left seen from where the face faces out, as `Face::loops` wants: at each of its edges' middles, the face's border
point nearest it says which way into the face (its facet's side, in its facet's plane), and the edges vote.

Seams are not the build's: the export already adds them (`step/seams.rs`). No loop is marked outer: the writer and
the checks read them as `Face::loops` holds them today.

### 5.6 Sense, shells and bodies

- **Sense** (`Face::same_sense`): the face's facet normals against its surface's normal at their corners, by area,
  so a few facets turned over change nothing. Then every edge must be run once each way by its two faces; one that
  is not refuses the build there.
- **Shells**: the faces joined through their edges. A shell's volume from its faces' facets, each turned as its face
  faces out: negative is a void, given to the smallest positive shell whose facets wind round it; held by none, a
  body given inside out, turned (its faces' senses and loops); positive an outer shell, a body of its own.
- `Brep::mesh_volume`: the welded mesh's volume when the mesh is a solid (`topology` accepts it), as today; NaN when
  it is none. The volume
  is then compared by the gaps instead: the solid's volume less what its faces add to the facets and take from them
  (`gap.rs`, which needs no sound mesh: each facet against its own face) is the facets' volume, whatever their
  holes. The facets' own signed volume as given is shown beside it, marked as approximate.
- `Brep::facet_face`: each facet the face of its group.

### 5.7 What it refuses, and where

No face is left as facets: without connectivity there is nothing to stitch them to. The build refuses, with the
place (the point, as `Demotion::at` gives one today), when:

- some of the part's area is on no face (a group off its surface, unpainted facets): the first such facet;
- a pair's curve leaves a face open (a line or curve ending at no corner, contacts past the last corner): where;
- an edge's two surfaces do not meet along it: its middle;
- a face's loop does not close, or a face meets itself at a vertex, or no border point tells a loop's side;
- an edge is run twice the same way, or by more than two faces (overlapping bodies, 5.8): its middle;
- the solid built fails its own checks (`Brep::faults`): the place of the fault's vertex, edge or face.

The refusal names the first fault found and counts the others, as `defects` does for the mesh. (Changed in stage 4:
it is a value, `Refusal { why, at, more }`, not `Error::Refused`, whose string holds no place; the errors are left
for the watch: cancelled, over the quota.)

### 5.8 Not in this round

- **Overlapping bodies** (bodies whose facets cross or lie on each other): their inner faces are faces here too. The
  points' winding number against the other faces would tell an inner face from an outer one. Refused first.
- **A face of the mesh build where the mesh is sound**: facets kept where a face has no surface, stitched where the
  mesh is sound round them. It needs both builds first.
- **The STEP button.** It keeps the mesh build. This build is downloaded from its own dashboard (7.3) until it has
  earned more.

## 6. The build, its measures, the module

### 6.1 The core and the pipeline

- `brep::build_from_surfaces(mesh, painted, watch) -> Result<Result<(Brep, Made), Refusal>, Error>`, beside
  `build_watched` (the outer error the watch's, the inner the input's refusal with its place, 5.7): the
  same `Brep`, which the STEP writer, its read-back and its checks (`brep/faults.rs`, `step::measure`,
  `step::judge`) take as they take any, and `Made`, how it was made, for the dashboard: each edge's way its curve
  was found (closed form, `meeting` through its contacts, or across a gap bridged) and each corner's conditioning
  (5.4). Its stages under `Stage::Building`: contacts, corners, edges, loops, shells.
- `pipeline::Options` gets the builder (`Solid::Mesh`, the default, or `Solid::Surfaces`). With `Surfaces`, step 3
  (the mesh checked as a solid) does not refuse: the painting runs on the mesh as it is, and the solid is refused
  later, with its place, if it is refused at all. *Changed in the build:* `pipeline::solid` stays the mesh build's
  (body by body); the callers (the CLI, the gallery test, the module) call `build_from_surfaces` on the whole
  painting where the builder says so. The body-by-body split reads the mesh's connectivity (`brep::bodies`), which a
  broken mesh does not give; from the surfaces, bodies come out of the shells (5.6) instead.
- **The invariant**: with `Solid::Mesh` the output is byte for byte what it was (`ci/equivalence.sh`, and `--solid`).

### 6.2 How far the solid runs from the mesh (`brep/away.rs`)

`brep::away(mesh, painted, brep, watch) -> Result<Away, Error>`: for every edge and corner of a solid, its **away**
and where, and its **tolerance**. It reads any `Brep` with its `facet_face`: the mesh build's too, for comparison;
`painted` gives each face's tolerance (each group's own over the face's facets, never below the mesh's).

*Changed in the build* (the first design measured an edge's drawn points against the nearest facet of its faces: a
facet's plane runs on past its border, so an edge between two planes was near their facets wherever the planes
met, and a hole in the mesh along an edge read as no fault):

- The mesh's border between two faces is its vertices along the sides the two faces' facets share. Each such vertex
  is given to the nearest edge between the same two faces within two reaches (none there: it says nothing; given to
  the nearest edge of either face, a vertex by a corner was measured against an edge it does not lie on, and an
  exact solid read edges far from the mesh); an edge's away is the farthest of its vertices from
  its curve (a circle's from the circle itself, so no drawn chord's sag counts; past the edge's ends, across the
  curve only: how far along is its corner's away). Where an edge's drawn points run farther than two reaches from
  every border point of one of its faces (its border sides sampled every half reach), no mesh is there: that
  distance counts too (a gap bridged, two faces that are no neighbours).
- A corner's away is its distance from the nearest border point of each of its faces, the farthest; a vertex of two
  faces (a closed edge's) has none of its own.
- An edge's tolerance is its faces' widest `t` opened by the angle `a` their surfaces cross at its middle:
  `t / min(sin a/2, cos a/2)`, the farthest a point within `t` of both surfaces lies from their meeting (`t` times
  the square root of two where square); as much as a reach where they are near tangent (no facet places their
  meeting better across it). A corner's is its edges' widest.
- The border points are looked up in cells a reach wide (5.2's), so a broken mesh is measured as a sound one is.

An edge past its tolerance is one the surfaces put where the mesh is not: the wrong branch, a corner slid along a
tangency, a pair of faces that are no neighbours, a hole in the mesh along it. The faces' own gaps (`gap.rs`) say
the same of the faces.

### 6.3 The module (`web/wasm`)

On the painting kept, as `solid()` is, nothing painted again:

- `surfaces_solid()`: the build (`build_from_surfaces` on the whole painting kept, 6.1), its STEP read back and judged as the STEP
  button's is. The STEP text in `surf_step_*`. The info: the counts (bodies, faces by kind, edges by kind,
  vertices), the read-back summary, `blockers` and `checks` as `solid()` gives them; `volume` (the solid's, read
  back), `meshVolume` (null when the mesh is no solid), `facetsVolume` (the facets' signed volume as given);
  `tolerance`; when refused, why and `at`, where. Buffers, let go with the painting kept:
  - `surf_edges_*`: each edge drawn as segments, the records of `solid_edges_*` (32 bytes);
  - `surf_edge_info_*`: 40 bytes an edge (u32 kind; two u32 groups; f32 away; three f32 where; f32 tolerance; f32
    the angle of its surfaces there; u32 how its curve was found: 0 closed form, 1 through its contacts, 2 bridged);
  - `surf_vertices_*`: 28 bytes a vertex (three f32; f32 away; f32 tolerance; f32 conditioning; u32 its faces'
    count). *Changed in the build:* the vertex's tolerance added (6.2: its edges' widest), which the page would
    otherwise have to find from the edges ending there.
- `surfaces_gaps()`: `gaps()` (`gap.rs`) on this solid, into `surf_gap_*`, the same records and info as `gaps()`.
- The solid is built once a painting: asked again, the one built is given; a new painting or an edit applied lets it
  go. The worker that painted answers, as for `solid()` (`worker.js`: `surfacesSolid`, `surfacesGaps`).

### 6.4 The CLI

`--solid --from-surfaces` writes `<name>.step` from this build, reports it as `--solid` does, and adds the volumes
of 5.6 and one line: the edges and corners away from the mesh past their tolerance, the worst and where. It is
what the tests and the gallery comparison run (section 9); the page is where it is looked at.

## 7. The page: **Solid from surfaces** (experimental bar)

### 7.1 Entering

A button on the experimental bar, **Solid from surfaces**, enabled once a painting is kept (as B-rep is: the STEP
button's painting), whether or not the mesh is a solid, which is what it is for. Like the bar's other experiments it
shows its result in a view of its own, named on the bar over the preview, ← Back or its button again returning to
the painting. Entering asks the worker that painted for `surfaces_solid()`; while shown, a new painting kept fills
it again. It is hidden in the debugger, and leaves Surfaces, B-rep and Edit. *Changed in the build:* it leaves
Surfaces, B-rep and Barriers; Edit is a view of the painting of its own, which the experiment's view replaces as any
other experiment's does. Its dashboard is on the right, B-rep's panel (`surfPanel`, B-rep's look); the side panel
says what the view is (a narrow side panel cut the dashboard's rows short).

### 7.2 What is drawn

- The part's facets in the painting's colours, faded, so the edges read over them.
- The solid's edges by kind, in B-rep's colours (lines white, circles orange, B-splines green), bright in front of
  the part, faint behind; its corners.
- **Away from the mesh**: each edge past its tolerance thick, in the highlight colour, its farthest point dotted;
  each corner past it a ring. *Changed in the build:* no line from the edge to the mesh: the farthest point is the
  mesh's border vertex the edge runs farthest from (6.2), so the dot on the mesh and the thick edge say it. A slider sets the limit as a multiple of the tolerance
  (x1 at first; down to x0.1 to see what is near the limit, up to x10 to see only the worst).
- **Placed by the points**: the corners whose surfaces do not fix them (conditioning past 1000, 5.4), small and grey:
  observed, not faults.
- **Refused**: where, marked, with the reason in the panel.

The markers of the highlighted ones show through the part. A click on an edge or a corner says what it is (7.4).

### 7.3 The dashboard

From the top:

1. **The solid**: built or refused (why, and ‹ frame › on where); bodies, closed or not as read back, faces by kind,
   edges by kind (and how many by closed form, through contacts, bridged), corners; the read-back checks. **Download
   STEP** (`<name>-surfaces.step`), with the STEP button's dialog when the file is no valid solid (its blockers).
2. **Volume**: the mesh's (or, for a mesh that is no solid, the facets' as given, marked approximate), the solid's,
   the solid's less the mesh's (mm³ and %); and the mesh build's solid's where that build exists, so the two
   exporters are compared on the same painting.
3. **Tolerance**: the solid's tolerance; **max added**, the largest gap where the solid lies outside the mesh, and
   **max removed**, where inside, each in mm with its face and ‹ frame ›, red past the tolerance; the volume added
   and removed in all, and what is left of the difference (along the faces' borders). Two rows to step through
   (‹ k of n ›, the worst first): the faces past the tolerance outward and inward. These come from
   `surfaces_gaps()`, asked on entering (a solid's faces are few; the facets' gaps are measured once).
4. **Intersections**: a row a class, each with a checkbox, its colour, its count and ‹ k of n › (the worst first
   where measured): lines, circles, B-splines; **edges away from the mesh**; **corners away from the mesh**; tangent
   edges; corners placed by the points; and the vertices, off at first. Under them the largest away of all, against
   the tolerance.
5. **Where the volume differs**: B-rep's checkbox and view (the part drawn by its facets, each moved toward its
   face by its gap times a factor and coloured orange where the solid adds, blue where it takes), on this solid.

### 7.4 A click

On an edge: its two faces (their groups and kinds), its curve's kind and length, how it was found, its away and
where, its tolerance, the angle of its surfaces there; a button that chooses its two groups in Surfaces, as B-rep's
does. On a corner: its faces, its away, its conditioning. On a face (nothing nearer): its group, its largest gaps
each way.

### 7.5 Shared with B-rep

The edge lines, the corners, the rows to step through and the volume view are B-rep's (`brep.js`), made functions
both states import, so the two dashboards read alike. Moving them changes nothing B-rep draws. The new state is
`web/surfsolid.js` (`surfSolidState(deps)`, as `brepState`), imported by `app.js` as `brep.js` is and bundled
into the one-file page beside it (`bundle.py`).

## 8. Constraints (AGENTS.md)

- Core: math only; modules use `super::`; builds for WebAssembly (no threads, files, clocks or env).
- No panics outside tests: a fault of the input is a refusal with its place, never an `unwrap`.
- Watched: the grid, the contact lists, the curves' points and the loops are input-sized: charged; every loop past
  1000 iterations asks the watch; stopped, the result is discarded. The new stage arrays go into `tests/watch.rs`
  and `tests/memory.rs`.
- No tuning to the set: the reach is the mesh's facet size and the tolerances the regions' own; comments explain the
  geometry, never a part.
- Work: the new code runs only when asked (the CLI flag, the page's experiment), so the gate's counted work does not
  move. Its own work is measured with `ci/perf.sh` on request, not gated, while it is experimental.
- The module and the page: the gate's checks of `web/wasm` (fmt; clippy native and wasm32, both feature sets; tests
  with `steps`) and of the page's scripts (Node parses them) cover the new code; the module's buffers are let go
  with the painting kept, as `solid()`'s are.

## 9. Testing

1. **The same solid from a sound mesh**: on the exact test parts (`tests/brep.rs`), both builders give the same
   faces, edges and vertices, each vertex and edge within the tolerance of the other's.
2. **The same solid from a damaged mesh**: each exact test part damaged in one way and built from its surfaces gives
   the solid of the sound mesh. The damages: a hole inside a face; a facet given twice; facets turned over; a
   T-junction (a vertex split off an edge); a fold below the tolerance across a border (an edge of four facets);
   a gap across a border narrower than a facet. The mesh build refuses every one.
3. **The gallery** (`tests/gallery/solids.rs`, with the builder chosen by its environment): the solids from the
   surfaces against the original STEP, as the mesh build's are today, and the two builds' solids against each
   other; plus the parts the mesh build refuses, which only this build can try.
4. **Section 4's measures** as a test outside the gate (`tests/gallery/`): neighbours found and missed, corners by
   conditioning, against the mesh build's solid.
5. `tests/watch.rs` (stopped at every stage, the result discarded) and `tests/memory.rs` (the new arrays charged).
6. **Away** (`brep/away.rs`): on an exact part every edge and corner of the mesh build is away by less than a
   hundredth of a facet, and of the build from the surfaces by no more than its tolerance (6.2) but where its
   surfaces are tangent; with one plane's surface moved by a fifth of a facet, its edges are away by about that
   distance, and the edges of other faces only (not ending on it) are not. *Changed in the build:* "the mesh's
   rounding" was too tight a bound: an edge between two surfaces lies from the mesh's border vertices by up to the
   surfaces' own tolerance (6.2), and a corner at a tangency slides along it by more.
7. **The module** (`web/wasm`, the gate's tests with `steps`): a test part's `surfaces_solid()` records and info
   (counts, sizes, a damaged mesh built where `solid()` refuses, the refusal's place where it refuses);
   `surfaces_gaps()` on an exact part adds and removes nothing past the rounding.
8. **The page**: the new script parsed by Node as the gate parses the others; B-rep's drawing unchanged by the move
   (7.5), seen on a part before and after.

## 10. Plan

0. **Measure on broken meshes.** Section 4's program on the meshes the mesh build refuses, against the original
   STEP's faces where there is one: are neighbours still found across holes, folds and stacked facets? And `snap`
   at the corners in place of plain Newton. If neighbours fail there, stop: the build would refuse exactly what it
   was meant to accept.
1. `brep/contacts.rs`: the grid, contacts, neighbours with 5.2's test; section 4's measures as a test.
2. Edges (5.3) and corners (5.4), checked against the mesh build's on the gallery: each of its edges and vertices
   found, within the tolerance.
3. Loops, sense and shells (5.5, 5.6): a `Brep`; test 1.
4. Refusals with their places (5.7); the damaged meshes, test 2.
5. The pipeline, away and the CLI flag (6.1, 6.2, 6.4); the gallery, test 3; tests 5 and 6.
6. The module (6.3): `surfaces_solid()`, `surfaces_gaps()`; test 7.
7. The page (7): B-rep's drawing made shared functions first, changing nothing it draws; then the experiment, its
   view and its dashboard; test 8. `web/README.md` describes it with the other experiments.
8. Report the numbers: parts built by each builder, and by this one alone, with their away and their volumes. A
   decision then on 5.8.

## 11. Constants (starting values)

| Constant | Value | Why |
|---|---|---|
| reach | the mesh's median facet size | the facets' own scale; it found every neighbour in section 4 |
| the points of a face's border | its border sides sampled every half reach | no gap along a border of long facets (stage 0) |
| a point touches a face | its points within a reach, and within half a reach of the nearest face's | a narrow face hides the face beyond it (stage 0) |
| a pair's surfaces meet near a contact | `snap` moves it less than a reach | the same scale as the contacts |
| a triple contacts' cluster | contacts within 3 reaches | as the spread |
| an edge or corner away from the mesh | away past its tolerance (the page's slider x1) | the tolerance its faces were painted to |
| a corner placed by the points | conditioning past 1000 | where a surface's error moves it more than a thousandfold (section 4) |
| an edge's points for away | the mesh's border vertices two faces share, each given to the nearest edge between those faces within 2 reaches; the edge drawn (`EdgeCurve::drawn`) in pieces at most a reach long, no mesh border of a face within 2 reaches of it counted too (6.2) | the border vertices lie on the faces' meeting within the tolerance; a reach is a facet |

## 12. Alternatives considered

- **Repair the mesh** (weld at the tolerance, fill holes, drop stacked facets, turn facets consistently). One fix
  per kind of defect, each changing the facets the painting reads; the defects are many and new ones keep coming.
  The solid needs none of the facets inside a face.
- **The mesh build tolerating defects inside faces.** Cheap, and right for a hole or a stacked facet inside one
  group: the layout reads only the borders. It does nothing for a defect on a border (an edge of four facets where
  two faces meet), and it keeps the connectivity this RFC drops.
- **The arrangement of every surface, its cells judged by the points' winding number** (a CSG reading). Robust to
  any mesh, but every pair of surfaces is intersected, not only neighbours, and the cells grow as the cube of the
  faces; it needs a general intersection for every pair of kinds. The neighbours here keep it local.
- **A segmented point cloud's reconstruction** (Point2CAD, CVPR 2024: fit each segment, intersect neighbouring
  surfaces, find edges and corners). The same first steps; as published, its result is surfaces, curves and corners,
  not a closed solid. The loops, senses and shells here are what it leaves.

## 13. Open questions

1. **Reach on a mesh with holes wider than a facet**: is the gap rule of 5.3 enough, or must the reach grow with the
   faces' own facets (a face meshed coarser than the median)?
2. **Narrow faces**: a face narrower than a reach has contacts with faces beyond it. 5.2's meeting test removes the
   ones whose surfaces miss; does any remain?
3. **Corners of more than three faces at a tangency** (a fillet ending on two planes at once): is the order by the
   edges' tangents defined there, or does it need the points' side as well?
4. **What a refusal is worth**: should a part refused here fall back to the mesh build, where the mesh is a solid?
   Experimental first: no, so that the two can be compared.

## 14. Outcome (2026-12-23)

Built in the order of section 10 (stages 1 to 4 landed as one commit: the contacts, corners, edges and loops are one
build and were tested together). Measured on the 313 gallery parts and the 59 meshes the mesh build refuses (50 of
the private set, 6 of the gallery, 3 others), each painted once by NG as the CLI paints and built by both builders
(a probe under the clone's ignored `target/`, not tracked); and on the gallery against its original STEP files
(`ci/compare-solids.sh`, Classic painting as there, `SOLID_COMPARE_BUILDER=surfaces`).

**Where both build** (175 gallery parts): the two solids agree. Every one valid as read back; the volumes equal
within 1e-6 of each other on 172, within 1e-4 on the other 3; the same number of faces on 174. Of their 7065 edges
6959 come in closed form, 87 through their contacts, 19 bridged across a gap in the contacts (17 parts); of 3907
corners 1064 are placed by the points (conditioning past 1000: their surfaces near tangent). Edges or corners away
from the mesh past their tolerance: on 5 parts, the same 5 for both builders (at most 1.7 times the tolerance from
the surfaces, 1.4 from the mesh). Against the original STEP (Classic painting): the surfaces build passes 191 parts,
every one of which the mesh build passes too (it passes 239, fails 68); of the 117 the surfaces build fails, 110 it
refuses, and the 7 it builds that fail (2.9e-3 to 9.7e-2 mm off) fail for the mesh build by as much: the painting's
error, not the build's.

**Where only the mesh build builds** (73 gallery parts that it builds valid, 58 that it builds with checks failing):
the surfaces build refuses, with a place. On the 73, the first fault named: a face's loop that does not close (23),
a corner not found past which the contacts run on (11), an edge whose surfaces do not meet along it (7), the rest a
line or a curve with no corner at an end. Median faults a refusal: 16 (29 on the 58).

**On the meshes the mesh build refuses** (59; most of them stacked or touching bodies, facets along an edge
overlapping or used twice the same way, section 4.1): **none is built.** 58 are refused (median 104 faults; 4 with
at most 3), one passes the memory quota (four times the default). The first fault named: two faces meet along a
curve or a line that ends at no corner (41), a corner not found past which the contacts run on (7), an edge whose
surfaces do not meet along it (5). Two of the 59 are open sheets (`strip-fillet-*`), no solid at all: refusing them
is right.

**What the damaged meshes of section 9 show** (`tests/brep.rs`, three test parts): a hole inside a face and one
across a border, facets turned over, facets given twice, a T-junction on a border, a border facet given twice (a
fold) are built as the sound mesh is (the same faces, edges and corners, the volume within 5e-3), where the mesh
build refuses each. So the build does what section 2 says for damage inside and along faces; what it cannot do yet
is find the corners where the meshes that are refused in practice crowd their bodies.

**Tried and left out**: two touching faces on surfaces of one kind that agree within the wider tolerance (one
surface painted as two) merged as one face, as exactly equal ones are (5.1). It built no part more and lost one: not
kept.

**Next**, from the faults named (hypotheses, not yet measured): (1) corners where more than three faces meet or
where the contacts of stacked bodies cross (5.4 clusters by face triple; a corner of four faces, or two bodies'
faces on one surface, gives several clusters that none is cut at); (2) a loop that does not close at a corner placed
by the points (its edges cut at two places along a tangency, 5.3); (3) bodies that touch: where one group spans two
bodies' faces on one surface, the build sees one face with a loop that cannot close, which a solid of several bodies
needs apart. Until then the experiment answers the question it was built for: on sound meshes the surfaces alone
give the mesh build's solid; on the broken meshes in the sets, the corners are where it stops, and the page shows
where.
