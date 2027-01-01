# RFC 0007: Linear extrusions: a profile swept straight, painted by hand and written to STEP

- Status: implemented 2026-12-25, manual editing only. Section 7 (edited as a patch is) implemented the same day. Section 8
  (read from the facets, asked for) added 2026-12-30.
- Depends on: patches (RFC 0005), the Edit state (`web/wasm/src/edit.rs`, `web/edit.js`), the solid (`brep.rs`) and
  its STEP (`untessellator-export`).
- Not ported from the studio: there is no JavaScript source for it.

## 1. Motivation

A face swept straight along one direction from a profile that is no line or arc (an ogee moulding, a cam's flank, an
extruded logo) is none of the five kinds. As a patch it is a bicubic net that is only nearly straight along the
direction, needs more control points than the profile does, and reaches a modeller as a sculpted surface.

## 2. What the user does

In Edit, **Extrusion** is a kind beside Patch: in New region (the brush) and in a region's Change type. The direction is
found, not asked. The region is "Extrusion N"; it is fitted again as an extrusion when a stroke changes its facets, and
is one still when undone, applied, saved or opened again. Where no extrusion holds the facets within the tolerance the
nearest is made, a draft, as a patch's is; facets on one plane are refused, nothing changed. **Edit extrusion** in its
menu opens it as a patch is opened (section 7).

Auto never chooses it, and by default no pipeline makes one. The NG pipeline does when asked to (`--extrusions`, section 8).

## 3. How it is carried: a patch that is straight one way

An extrusion is a `Nurbs` of degree 3 x 1 with two rows of control points a constant step apart. Nothing beside it says
so: `Nurbs::extrusion()` gives the step when the numbers are such (`extrusion_of` for a solid's face), None otherwise. A
fitted patch is always 3 x 3, so the two are never confused. So `Surface`, `Kind`, `Group`, `FaceSurface` and the saved
painting's format do not change, and whatever takes a patch takes an extrusion. `painting::patch_kind` names which it
is; `patch_count` leaves extrusions out and `extrusion_count` counts them. A painting without one gives the output it
gave.

## 4. The fit (`patch/extruded.rs`, `patch::fit_extruded`)

- **The direction** starts as the one the facets' normals, weighted by area, are most nearly square to. Facets within
  the tolerance of one plane are refused (`Refused::Flat`): every direction in it would do.
- **The place along the profile** of each vertex is walked over the facets, every edge its length square to the
  direction, signed by direction x normal. A developable face unrolls so without a map to solve.
- **The profile and the direction together** are one linear least squares, `q = C(u) + h D`: the control points of C and
  the vector D the unknowns, h the vertex's height along the last direction; D is eliminated from the banded system.
  The patch's small fairing is on C. Then each vertex's parameter is its foot, and it is solved again while the worst
  distance falls.
- **The net**: from one span, the spans holding a vertex past the tolerance halved, while there are fewer control points
  than rows of facets across the profile (RFC 0005, 5.3) and no more than half the vertices or 512. Past that it is
  refused as loose: a net as fine as the facets runs through any vertices, a cone's too.
- **The facets' normals** are held against the surface's at each facet's middle (30 degrees, the core's crease), those
  too low to tell left out.

The shapes a patch refuses are refused: several pieces, closed, all round, tangled. `fit_extruded` refuses as loose what
no profile holds; `fit_extruded_near`, which the page uses, gives the nearest then (7.1).

## 5. The solid and its STEP

- `brep.rs`, `sectioned`: where an extrusion meets a plane across its direction (at a cosine of 0.1 or more), the edge is
  the profile's own stretch, each control point carried along the direction onto the plane: exact, with no more pieces
  than the profile. Edges along the direction are found as lines already. Every other edge is made as a patch's.
- `step.rs` writes the face as a `SURFACE_OF_LINEAR_EXTRUSION` of its profile, a `B_SPLINE_CURVE_WITH_KNOTS`. The reader,
  the measurer and the checks knew that surface before; as for any swept surface, its loops are counted as not judged.
- The report's group has `"type":"extrusion"` and its `surface` a `direction`; `types` has `"extrusion":N` when there are
  some.

## 6. Not in this round

- A profile closed all round (a tube): cut it with two seams.
- The direction taken from a neighbour's axis or normal.
- A sharp corner within one profile: a crease ends the region, as for a patch.
- Curvature breaks found by the fit itself: a line marks them (7.2).
- Reading an extrusion automatically (since then: section 8).

## 7. Edited as a patch is

The Patch mode serves an extrusion too, less what it has no use for. Of a patch's two ways of curve only V is one for it
(a line of one u, running along v: the direction). A U curve, a line of one v, is a section square to the direction, which
the direction already sets, and a slanted end of the face is no line of one v at all. So U is dropped and V kept, called
a **sweep line** (U came back later, for an end of the face: 7.3). The automatic layout is dropped too: there is no map to lay.

### 7.1 The mode, its resolution and drafts (done)

- A region's menu has **Edit extrusion**: its surface, control net and knot lines drawn over the part, its numbers,
  **Resolution** (coarser, finer), **Reset** to the painting's tolerance, undo and redo. `edit_patch_step`,
  `edit_patch_tol` and `edit_patch_drawn` take an extrusion as a patch and fit it again as an extrusion.
- `patch::fit_extruded_near`: where no profile holds every vertex within the tolerance, the nearest of those tried, the
  one with the fewest control points that no finer one brings nearer by more than 2 %: a face that is no extrusion is
  brought no nearer by a finer profile, only waved. Its normals are still held against the facets', and one that runs
  another way is refused; so are flat facets. The solid judges a draft as it judges a patch's.
- Coarser stops where the next profile would no more run as the facets do.

### 7.2 Sweep lines (done)

- **Add sweep line**: tracked, listed, undone, kept and applied as a patch's V curve is; a wall along the sweep may be
  one. The fit gets them (`patch::fit_extruded_along`, and its `_near`: `Way::V`).
- A line drawn **fixes the direction**: the straight direction that fits it best (several: that fits them all best),
  exactly, D no more an unknown of the least squares. The vertices may then lie a little farther out, which the numbers
  show.
- **Curvature breaks here** on a line: a double knot of the profile at its place along it, from the first fit on, the
  line's vertices kept there. Where a flat runs into an arc this takes the profile from 15 control points to 6 (a box's
  top, 32 x 32 cells) and from 22 to 6 (`extruded.rs`'s test).
- A line not straight along the direction within the tolerance is not followed, and its row says why. Lines count in the
  order drawn: one that disagrees with those before it is the one not followed.
- A line needs mesh edges along the sweep to run on. A face whose mesh has none (cells skew to the sweep) takes no line,
  and keeps the direction found.

### 7.3 The border as a guide (done)

- A right click on the border of a patch or an extrusion, or just beside it, has **Set border as U guide** and **Set
  border as V guide**: that side of it, from corner to corner. On one set already: the other way. A patch takes it as a
  wall (RFC 0006); an extrusion's V side is a sweep line.
- **An extrusion's U side is an end cut square to the sweep**, which says of the direction what the facets of a short or
  shallow face hardly do. The direction is the one along the V lines and square to the U lines, least squares over all
  their vertices. An end all but straight (no wider than 8 tolerances) has no plane of its own: the facets' direction is
  turned square to it, no more.
- An end not square to the sweep within the tolerance, with the lines before it, is not followed and says why. Alone it
  is held against the facets: their normals may be no farther from square to its direction than to their own by more
  than 3 degrees (root mean square), so that a slanted end does not turn the sweep. One slanted by less than that may
  still be taken for square, and the deviation shows it.
- A U curve kept from when the region was a patch is taken the same way.

### 7.4 The direction from the vertices (done)

- The facets' normals tell the direction to half a degree or so where long facets lean across the sweep, and the least
  squares of section 4 hold each vertex to its place along the profile, so they hardly mend it: strips were refused that
  fit once a line fixed the direction. Now after each net's fit the direction is leaned a little each way, the
  profile fitted again, and the lean taken that brings the vertices nearest the surface, whatever their places
  (`straightened`), while it brings them nearer.
- On 50 bent strips with staggered rows, no line drawn: 0.006 degrees off at the most for 0.29, none refused at 0.001 mm
  for 18; with holes cut through 0.015 degrees for 0.32.
- Lines across the sweep alone (7.3) start from that direction too, since a line all but straight only squares it.
- It is about 2.3 times the work of a fit before it; a direction fixed by lines along the sweep takes none of it.

### 7.5 A face flat within its tolerance (done)

- Facets within the tolerance of a plane were refused as flat. At a loose tolerance that took in faces that plainly bend
  (a strip 2.8 mm long turning 18 degrees, at 0.17 mm). Now they are refused only where their normals tell no direction
  either: root mean square, no more than 1 degree of turning about it, or less than three times their lean along it.

### 7.6 A strip that bends little: its direction, its lines, its ends (done)

A strip a mesher left, 18 degrees of bend over 2.8 mm, half a millimetre wide, its two ends 3.4 degrees apart:

- **The direction.** The vertices tell it poorly there: leaned 7 degrees away from both ends it holds them to a micrometre,
  and that was the answer whatever the tolerance. Now, with no line followed, where the border has two sides or more along
  the sweep (each straight that way within 5 degrees of their mean, the facets' normals no farther than 3 degrees more
  from square to it) and the extrusion along them holds the vertices within the tolerance with no more control points,
  it is that one. Under a tolerance that does not allow it (here some 0.007 mm) it is the vertices' own still.
- **No curling.** With a line drawn that the face does not quite follow, each finer profile came a micrometre nearer by
  curling at an end (by 90 to 350 degrees). A profile now holds a face only if it turns with the facets all along, its
  ends included (within BEND_MAX of their mean normal), and a draft takes a finer profile only for half the distance.
- **A line along the bend is no sweep line.** At a loose tolerance a side of the strip is straight enough. A V line along
  which the facets turn more than across it is left out (`Bent`).

## 8. Read from the facets (`painting::extrusions`, `--extrusions`)

A part's flanks, cams and mouldings were painted in the strips a plane or a cylinder holds: 343 faces for a gear of 111.
Asked for (`pipeline::Options::extrusions`; the command line's `--extrusions`; off by default, and the classic pipeline has
none), the NG pipeline reads such faces before it paints anything (step `4.0`), holds their facets, and paints the others.

- **No surface is tried.** A mesher puts its vertices on the face, so they lie on it but for the rounding of the file's
  numbers (`Mesh::rounding`). The step reads the facets to that precision, some hundred times finer than the tolerance: what
  is one plane, which creases run one way, which points of the profile are on one circle. That is what tells an extrusion
  from a face that only looks like one within the tolerance (a wall drawn half a degree in, a wide torus).
- **The steps** (the module's header has them): panels of one plane; the creases between them; the walls whose creases run
  one way; the wall's profile as a chain of points; the stretches of it on no line and no arc, parted at corners; a stretch
  that is one column of a face bent both ways left out (its ends go on smoothly into one other wall, or on nearly all of
  both sides into facets about as high as its own); the facets round holes; the surface (section 4's fit).
- **Arcs and lines stay the painter's** (but for section 9's). A stretch is an arc where its points are on one circle to the file's precision and
  the profile leaves it at once: any finely parted curve has three or more points in a row on a circle, but leaves it slowly.
  Where a finely parted curve bends neither way, many of its chords are one plane to the file's precision: it is no line where
  the curvature beside it falls evenly towards it, and by so much that the profile turns less within it than the file can tell.
- **All round** (an elliptical bore) it is two halves, as no surface here closes on itself. A closed profile is read all
  round: an arc or a line may go on past the point it begins at. That point, the way a profile runs and which of two equal
  creases comes first are told by where they lie, so the facets' order changes nothing.
- **What it does not read:** a profile of so few chords that no net the facets allow holds it (12 chords of an S; 20 are
  enough); a mesh whose vertices are not on the face (a scan, a mesh simplified or repaired); a face bent both ways, whose
  strips stay as they were.
- **Checked** on the 1050 parts of the gallery and the annotated set, against their STEP files: see `tests/extrusions.rs` for
  the cases made here, and the pull request for the numbers.

## 9. The planes and cylinders of the same walls (`painting::standing`)

Engraved letters, small pockets and ribs have walls one facet high. Within the tolerance such a wall is held by many a cone,
sphere or torus, over several of its faces, and of two arcs going on into each other either may hold chords of the other: no walk
can tell which is right. The file can: its vertices lie on the face but for a rounding. So the NG pipeline reads the walls as
section 8 does, always (step `4.0`), holds the facets of the faces the profile tells, and paints the others.

- **An arc is its equal chords.** A mesher parts an arc into chords as long as each other. A stretch of three or more equal
  segments on one circle is one cylinder, and where the length of the next one or the turn into it changes, the arc ends.
  Two such stretches on one circle are one. Two segments may as well be two planes of one size: they are an arc where they turn no more than
  the file's longer arcs do and the profile goes on otherwise on both sides. Equal chords that turn over three times as far as a
  smaller arc's of the file are a polygon's sides and no arc: a mesher cuts the larger circle as finely as the smaller, or finer.
- **Flats cut into a round** have their corners on its circle: one reaching over three times as far round as the arc's own chords is a
  plane. An arc that goes on beside its wall, where a mesher's odd facet ends the profile, is read where it then ends at
  edges or flats all round.
- **A plane is a segment alone** whose two ends are ends of a face: the profile's own, one at an arc, or a bend wider than the file's
  arcs turn from one chord to the next where their chords are as long. Short chords turn by more: a mesher cuts none shorter than
  its least length, so the smallest arcs are the coarsest.
- **Its corners are on it** to a few times the file's rounding: narrow strips are joined into one panel as far as each one's
  direction is known, and a wall a little bowed is such a panel too, and no plane.
- **A chord of a curve is no plane:** the profile turns the same way at both its ends, by less than ten degrees, and neither side is an arc (the
  flank of a gear, in a few chords unlike each other).
- **Two arcs bending against each other** may meet within one segment, the last chord of the one and the first of the other in one
  line: it is as long as the two, and the vertices between them lie on both circles.
- **An open profile ends:** what its other end is says nothing of the faces at this one.
- **Only whole faces:** the mesh bends by more than `BEND_MAX` all along the rims, or goes on in the same wall. What is left is
  painted as before: an arc in chords of every length, a curve that is no arc, a wall with a fillet along it.
