# RFC 0006: Patch guides: U and V curves drawn on a patch, which its surface follows as iso-parameter lines

- Status: implemented 2026-12-23 on branch `patch-guides`, in three stages (core, module, page), then revised the
  same day after measuring how guides are held (section 8.2) and adding curvature breaks (a curve marked so is a
  double knot). Section 9 says what it leaves, and section 8 where guides make a patch's net larger rather than
  smaller. Walls (a stretch of the patch's border as a guide) and the automatic layout's switch were added after
  that (sections 2.1, 3.1 and 8.4). Section 8.5 tries guides the patch finds itself (2026-12-24, the core only).
- Depends on: patches (RFC 0005: `patch.rs`, `nurbs.rs`, the Edit state's Add patch) and the seam tracker of the
  Barriers state (`web/seam.js`, `web/barriers.js`).
- Touches: new `patch/guides.rs` and `patch/walls.rs` in the core, `nurbs.rs` (the nearest point, section 3.1), `patch.rs` (the map split from its turn, the fit's halvings shared);
  `tests/watch.rs`, `tests/memory.rs`; the module's `edit.rs`, `patches.rs`, `lib.rs`; the page's new `lines.js`
  (the line tools Barriers and the Patch mode share) and `lines.test.mjs`, `barriers.js`, `edit.js`, `app.js`,
  `worker.js`, `index.html`, `style.css`, `bundle.py`; `ci/check.sh` (the new script parsed, its tests run).

## 1. Motivation

A patch's fit is parametric (RFC 0005, 5.3): the mean-value map fixes each vertex's parameters, and the coarsest
net that holds the vertices at those parameters (corrected three times) is the answer. Its net is only as small as
the map's axes suit the surface. Where the region's border gives the map no axes of its own (a smooth border, as a
disc's: the border goes onto the unit circle, u through whichever vertex its loop starts at), the axes can lie at any
angle to the way the surface bends, and a surface that bends one way (a cylinder) or waves one way needs a fine net
both ways. A person sees the surface's own lines. Drawn as guides, they lay the axes and the knot lines along them.

## 2. What the user does

1. **Edit**: a patch region's right-click menu has **Edit patch**: the Patch mode, its dashboard in Edit's place,
   named "Patch N".
2. **Add U curve** or **Add V curve**, then a click on an edge inside the patch: the curve is tracked from it both
   ways exactly as a seam is (same tracker, same clicks, same menu: base edges, stop flags, a right click for the
   menu whose Apply ends one), up to the patch's border. A U curve is to be a line of one v of the surface (running along u), a V curve a
   line of one u. U curves are drawn blue and V curves red, the colours of the knot lines of their family; a curve
   the fit did not follow is grey, and its row says why.
3. Each change sends the curves to the module, which fits the patch again: one step of Edit's to undo (Ctrl+Z,
   Ctrl+Shift+Z, the dashboard's Undo and Redo; the curves are drawn again from what the module keeps).
4. The dashboard shows the patch's numbers (degrees, net, inner knots, facets, vertices, worst and RMS distance,
   tolerance), and the boxes **Surface**, **Control net** and **Knot lines** draw it over the part as Surfaces draws
   a patch. **Done** or Escape goes back to Edit (Escape first lets go of Add, then of the curve chosen).
5. A curve's right-click menu has **Curvature breaks here** (and back, **Smooth here**): the surface's curvature may
   jump across that curve, as where a flat runs tangent into a fillet. The fit then gives its level a double knot (the
   patch C1 there, its curvature free to jump). Such a curve is edged white, its row says "a curvature break".
6. The curves stay with the patch: through its refits (a stroke's end, a retype back to a patch), through Apply and
   Edit opened again from that painting.
7. **A patch's own tolerance.** Edit's dashboard has **Patch tolerance** (mm; empty: the painting's, shown in the
   field; **Painting's** empties it): the tolerance a new patch is fitted at, Add patch's or a region brushed as a
   Patch. So a patch refused at the painting's tolerance ("No surface holds every vertex within the tolerance ...") is
   asked for again at a larger one with nothing else changing: no repainting, the hand edits kept. The Patch mode has
   **Tolerance** (mm), the patch's own: changed, the patch is fitted again at it with its curves, one step of Edit's
   to undo; refused, nothing changes and why is said. The patch keeps it as it keeps its curves: its refits, undo and
   redo, Apply (its group's tolerance) and Edit opened again from that painting. Zero, less or not a number is
   refused and said (the painting's is taken for a new patch; an existing one keeps its own).

### 2.1 Walls, and the automatic layout off

- **A wall is a curve.** With Add U curve or Add V curve pressed, a click on an edge of the patch's outer border makes
  that wall the curve, listed ("a wall"), coloured, followed or refused with why, undone, kept and removed as any
  other. It runs from corner to corner: a corner is where the border turns by 30 degrees (a crease's angle) or more,
  either way. What the faces beside it are does not matter (tried first: ending it where the region beside changes; a
  freeform side is painted as many small regions, so a click marked a fraction of the side). On a border with fewer
  than two corners it ends where the face beside it changes or a crease between the faces beside it meets the border;
  with fewer than two of those either, it is its base edges alone and what lies between them. A stop flag shortens a
  wall, more base edges carry it on, but never round a corner.
- One curve is a wall or runs inside, not both; an edge of a hole's border is refused with why.
- **Curvature breaks here** is not offered on a wall: the patch ends there, so there is nothing for its curvature to
  jump to.
- **Automatic layout** (a box in the Patch mode, on as every patch begins): off, the patch finds nothing itself. The
  border's corners are not looked for and nothing is turned to its longest side: the curves alone lay the map, the rest
  of the border lying on a circle by its length. With no curve the panel says that is what is fitted. One step to undo;
  a patch no surface holds so keeps its layout, and why is said.

## 3. The core: `patch::fit_guided`

      pub enum Way { U, V }
      pub struct Guide { pub way: Way, pub points: Vec<V3>, pub jump: bool }   // jump: a curvature break
      pub enum Use { Used, Outside, Hole, Edge, Corner, Sides, SameWay, Overlaps, Unordered, Folds, Unsolved, Loose }   // Use::why(): a sentence
      pub struct Guided { pub patch: Patch, pub uses: Vec<Use>, pub levels: Vec<Option<f64>> }
      pub fn fit_guided(mesh, facets, tol, guides: &[Guide], watch) -> Result<Guided, Refused>
      pub fn fit_drawn(mesh, facets, tol, guides: &[Guide], watch) -> Result<Guided, Refused>   // the automatic layout off

No guides: exactly `fit` (a test holds the two equal), and so when none is used. Everything not said here is the
fit of RFC 0005.

With a wall among the guides the border is laid three ways: on the convex curve of section 3.1, and about the walls
half way to its own shape and in it (section 8.5's steps). A side with a round notch in it is squeezed flat on a
convex curve: guides were let go and the net twisted, off the facets between the vertices by up to twelve tolerances.
Kept is the fit that follows the most guides, then the smallest net, then (by a thousandth at least) the surface
flattest in its parameters. Two walls of one way are on one side, a notch between them, where the border runs the same
way along both, and across from each other where it has turned back. Where no net holds the vertices the draft is laid
the same three ways, the nearest kept of those that follow the most guides. (The tables of section 8 were measured
before this, on the convex curve alone.)

1. **The guides on the region.** Each guide's points are matched to the region's welded vertices; its longest run of
   consecutive vertices joined by inner edges (edges of two of the region's facets) is the guide. None: `Outside`. A
   guide meeting an earlier one of its own way at a vertex: `SameWay` (two lines of one parameter never meet). One
   meeting an earlier one of the other way at more than one vertex: `Overlaps` (such lines cross once).
2. **The natural map** as `fit` makes it, before its turn.
3. **The turn.** Each guide's chord in the map has a misalignment from its axis (0 for U, pi/2 for V, modulo pi); the
   map is turned by their length-weighted circular mean, angles doubled (a chord has no sign), in place of laying
   the polygon's longest side along u.
4. **The border laid again** for each guide whose run ends on the outer border at both ends: its ends are to be at
   one level (a U guide's at one v, a V guide's at one u). Each end is moved round by the same δ (half the wrapped
   residual), and every other border vertex by δ interpolated by length along the border between the anchors either
   side. A gap between two anchors that would shrink below GAP_FLOOR (a quarter) of its natural gap, or reverse:
   that guide is not used (`Unordered`). The anchors become corners of the convex polygon.
   *Departure from the plan:* the plan put the anchors on the circle; that bulged the polygon's sides between them.
   The natural border positions are turned about the origin by their δ instead: exact at the anchors, and the same
   as the plan where there are no corners.
5. **Ties.** Each coordinate is its own mean-value system: in the system of the coordinate a guide holds, its
   vertices are one unknown (their rows summed, its own members' terms left out, normalised again), or known where
   the guide holds a border vertex; the other coordinate is solved as before. BiCGSTAB as for the natural map; not
   converged: the last guide is let go (`Unsolved`).
6. **The fold check.** A facet whose signed area, against the turn most facets have, is no more than FLAT (1e-12) of
   its longest side squared folds, except one whose three corners follow each other along one guide (its zero area
   is the guide's). A fold: the last guide used is let go (`Folds`) and steps 3 to 6 are made again.
7. **Guides held through the fit.** *Departure from the plan*, which had each guide's level fixed at the map's value
   and the fit's first knots at the levels. Measured, that made nets larger (a saddle with one U guide 19 x 22 where
   the plain fit takes 15 x 13) and refused grids of guides (a vertex where two cross pinned at both levels while the
   corrections move its neighbours); with free corrections the guides drifted far off their lines (up to a thousand
   tolerances). As built (section 8.2 measures the choices):
   - each guide is a line: after each fit its level is the mean of its vertices' feet along the parameter it holds,
     and each of its vertices is measured from, and corrected to, its foot on the iso-parameter line at that level
     (Newton along the free parameter, `on_line`; at a crossing, the point at both levels). So the distances the fit
     holds within the tolerance are the guide vertices' distances from their lines;
   - the corrections run while the worst distance falls, up to GUIDED_CORRECTIONS (30) rounds where the fit without
     guides takes CORRECTIONS (3): a guide holds its vertices' parameters on its line, and the vertices about it settle
     more slowly (RFC 0005 measured the corrections' slow tangential convergence);
   - the spans are halved at their middles, as without guides. *Revised:* the first build cut a span at a guide's
     level where one lay well inside it, freezing that level as a knot; measured, it saved nothing and pinned knot
     lines where the fit's own halvings would not put them, so it is gone, and a guide's level is no knot (but a
     break's);
   - a curvature break (`jump`): its level is the map's (step 5: one value for its vertices, or the border's where it
     reaches the border), fixed, and a knot twice from the first fit on (`halved`: breaks at one level make one double
     knot, so no knot is more than twice). A cubic's double knot is C1: the curvature free to jump there, the spans
     either side need not be fine to follow the jump;
   - the levels are given back (`levels`), v mirrored where the surface was turned over to face the facets' way.
8. **Loose.** A fit with guides that no net under the cap holds within the tolerance: the last guide used is let go
   (`Loose`) and the fit made again, at most once a guide; none left, the fit is `fit`'s.

The watch: every loop over the guides' vertices asks it; the stage arrays are counted ("a patch's guides",
"a patch's guided classes", "a patch's border laid", "a patch's guided parameterisation", "a patch's fold check",
"a patch's guides held"); `tests/watch.rs` stops a
guided fit at any ask, `tests/memory.rs` holds its ledger to its heap.

### 3.1 Walls (`patch/walls.rs`) and `fit_drawn`

- **Read from the geometry.** `Guide` has no mark for a wall: a guide whose longest run lies on the outer border's
  edges is one (as long a run inside: the inner one).
- **The border laid by walls** in place of steps 3 and 4, if any guide used is one. Each wall is a straight side of a
  box along its axis: a U wall below or above, a V wall to the right or left, in the border's own order. The box's
  width and height are the means of what lies across from each other. Between walls the border lies on arcs that turn
  by their share of its length, kept convex; with the corners found, straight between those. One wall alone is a chord
  of the unit circle. With the corners found, a wall's side goes on to the corners either side of it. The ends of an
  inner guide that crosses are slid along that curve to one level (`Unordered` where one would pass another's end or a
  corner). The ties, the fold check, and the holding of a guide to its line are those of steps 5 to 8.
- **Refused:** `Hole` (on a hole's border), `Edge` (a wall marked a break), `Corner` (a wall round a corner: a line of
  one parameter is smooth, and could only stand still there), `Sides` (a third wall of one way, or one out of turn:
  next to a wall of its own way with none of the other between, or on the side one of the other way has), `SameWay`
  (two walls of one way meeting at a corner). So **a three-sided face has two walls at most**: the third meets both.
- **`fit_drawn`** is `fit_guided` with no corners found and no turn of its own. Where no surface holds the guides, and
  none without them, the refusal is that of the attempt with the most guides.
- **A wall is not the surface's edge.** The domain keeps its margin of 5 % round the facets (RFC 0005), so a wall is a
  line of one parameter just inside the domain's side, and the surface runs on past it a little, as every patch's does.
- **The nearest point** (`Nurbs::nearest` with no start). In its margin a surface may come back past itself, more often
  where the layout is by hand; the nearest seed could then lie on the farther sheet, and a patch within its tolerance
  read as several times off (seen in the Patch mode's numbers: 2.9 tolerances where the fit held 0.96). It is now
  looked for from each seed no farther than those round it. Fits are the same: they always give a start.

## 4. The module (`web/wasm`)

- A region (`edit.rs`'s `Region`) keeps its guides, `Curve { way, bases: [(facet, facet, stop)], edges: [(facet,
  facet)], jump }` (each edge as the two facets it lies between: the painting's numbers, which do not change; `jump`:
  marked a curvature break), and what its last fit made of each (`uses`). Its info lists them (`guides`: way, jump,
  bases, edge count, `use`, `why`). A curve's
  points are its edges' shared corners, in order.
- `edit_guides(words)` gives a buffer; `edit_patch_guides(region)` reads it (u32 words: the curves' count, then each
  curve's way (0 U, 1 V, plus 2 for a curvature break), base edge count b, edge count e, its b base edges as facet, facet, stop, its e edges as facet, facet),
  replaces the region's guides and fits it again with `fit_guided` at its tolerance: one step to undo. A malformed
  buffer is an error; a region that is no patch, or a fit refused, changes nothing and says why.
- A stroke's end and a retype to a patch fit a patch region again with its guides.
- Applied, each group on a patch keeps its region's guides and uses (lib.rs's `patch_guides`, by group, let go with
  the painting kept); `edit_from_painting` gives them back to the regions opened from those groups.
- `edit_patch_drawn(region)` gives a patch region's info and buffers as `patch(group)` gives a group's, from the same
  code (`patches::drawn_on`), its info headed `region`.
- An edge of a wall is its facet of the patch and the one beside it; where the mesh ends there, the facet and
  u32::MAX - 2 + its side.
- The switch: a region's `by_hand` (its info's `auto`), set by `edit_patch_auto(region, auto)`: one step, refused
  changing nothing. Every refit of the region (a stroke's end, its curves, its tolerance, a retype) goes by it, and it
  is kept beside the guides when applied.
- `worker.js`: `editPatchGuides` (`region`, `words`), `editPatchAuto` (`region`, `auto`) and `editPatchDrawn` (`region`).
- A patch's own tolerance (section 2, item 7): `edit_patch(facet, tol)` and `edit_stroke_end(kind, tol)` fit a new
  patch at `tol` (0, less or not a number: the mesh's, as before); `edit_patch_tol(region, tol)` fits a patch region
  again at `tol` with its guides, one step, refused changing nothing. The region's `tol`, which every refit of it
  already used, is then that tolerance; Apply carries it as the group's (`painting::Patched`'s `tol`, so
  `Group::tol`), and `edit_from_painting` reads it back. A group's tolerance is what the deviation's verdict
  (`measurements`) and the solid (`brep`: a patch face judged by its own, never below the mesh's) judge a patch by,
  and `patch(group)` prints, so they follow the patch's own with no change of theirs. The core is unchanged.

## 5. The page

- `lines.js`: the line tools taken out of `barriers.js` (the model and its solving, base edges, stop flags, the menu,
  the pointer, the drawing) over a state of the caller's, with its words, its looks and its commit. Barriers uses
  them as before; the Patch mode with its own commit (the module's fit) and looks (the knot-line colours). It also
  reads a region's facets alone (`regionFacets`: the patch's border is then the mesh's border, so a curve stops
  there as at a crease) and turns the curves into the module's words and back (`curveWords`, `curvesModel`).
- Walls, `lines.js`: `readBorder` (the outer border in order, the facet beside each edge, where a wall stops),
  `solveCurves` (a curve whose base edges are on the border run along it, the others by the seam tracker),
  `curveRefuses` (which edges a click may not take, and why).
- `edit.js`: the Patch mode (section 2). It sends one change at a time; after every answer (a fit, an undo, a redo)
  it draws the curves again from the region's info, its facets read again if they changed; the region no longer a
  patch, the mode is left.
- `app.js`: `drawPatch` takes what to draw and where, so the Patch mode draws its patch as Surfaces does.
- The break: `lines.js`'s tools take more menu items from their caller (`menu`, `menuAct`) and a line's own fields
  changed (`change`), and a look's halo colour (`edge`); the Patch mode adds **Curvature breaks here** / **Smooth
  here**, edges a break white and names it in its row; `curveWords` and `curvesModel` carry `jump`.

## 6. Tests

- Core (`tests/patch/`, and `patch/tests.rs` for what only the core reaches): no guides is `fit`, and so is a guide off the mesh (`Outside`); guides as iso-parameter
  lines on a saddle (a U across, a U and a V crossing, a U with free ends, a V from the border): at the sag each used,
  each vertex of it within the tolerance of its line; at the mesh's own tolerance the U across too,
  a guide no net under the cap follows let go as `Loose` and the patch then the one fitted with the rest; guides
  that cannot be followed, each with its reason (`Outside`, `SameWay`, `Overlaps`, a hairpin `Folds`); a guided fit
  stopped; the evidence of section 8 (the discs asserted smaller but the wave at the coarser tolerance, asserted
  larger as seen); the freeform faces of section 8.1 (`guided_fits_of_freeform_faces`, about 30 s in release), each
  fitted without and with each guide set, asserted as seen: which fits are refused, whether the guided net is
  smaller, the same or larger, each guide's use, every vertex held, each guide used on its line and each break's
  level a double knot.
- Core (`nurbs.rs`): a surface with an inner double knot is formed (four times, past the degree, is not), its basis
  sums to one at the knot and either side, it and its first derivatives are continuous across it and its second
  jumps, its breaks are the distinct values, and flipped it is the same surface with its knot mirrored.
- `tests/brep.rs` (`a_patch_with_a_curvature_break_is_a_solid`): a box whose top is flat on one half and rises from
  it tangent on the other (the curvature jumping at the seam), its top one patch: unguided, and guided by the seam
  unmarked, no patch holds it at the mesh's tolerance; the seam marked a break, the patch fits (15 x 11, the seam's
  level a double knot), the solid is built and valid and its STEP read back passes the checks with one B-spline
  surface. Its volume is not measured yet (section 9), as asserted.
- `untessellator_shapes::faces` (`crates/untessellator-shapes/src/faces.rs`): those faces and their guide sets, and on their own (`staggered`) bent
  strips whose middle row and bottom arc are staggered against the top arc, plain and with a + and a < cut through (`strips_cut`),
  and with a round hole over the middle of the top arc (`strips_bitten`), for patches and extrusions both; `examples/patch_shapes.rs`
  writes each face as the top of a plate (its border a crease all round) into `target/patch-shapes/`,
  with `shapes.txt` (the guides to draw on each) and `<face>.guides.json` (their points).
- `tests/watch.rs`, `tests/memory.rs`: a guided fit with a U and a V guide on the saddle of 7200 facets.
- Module (`edit.rs`): a curve marked a break read from the buffer marked, the info saying so, the patch's knots
  doubled at its level, a way word past 3 refused; guides set and undone exactly, none again giving the patch back; refusals change nothing (a
  malformed buffer, a region that is no patch, a tolerance no surface holds); a brushed patch and a retype keep the
  guides; applied and opened again, the guides and their uses kept; `edit_patch_drawn`'s buffers and numbers are
  `patch(group)`'s of the group applied. A patch's own tolerance (`a_patch_keeps_its_own_tolerance`): asked for when
  made (Add patch and a brushed patch), changed after as one step undone and done again exactly, the same again or
  a tolerance no surface holds changing nothing, zero, less or not a number the mesh's; kept through its curves set,
  a brush's refit and a retype back to a patch; applied, its group's tolerance, and the region opened from that
  painting has it again.
- Walls, core: `walls_on_freeform_faces` (section 8.4, asserted as seen), `walls_that_cannot_be_laid_say_why`,
  `a_map_laid_by_hand_finds_nothing_itself`, `walls_anywhere_on_the_border` (random stretches on six surfaces, both
  ways of laying: every fit within the tolerance at the vertices and 5 of it between them); `nurbs.rs`: the nearest
  point on a sheet folded back; `tests/watch.rs` and `tests/memory.rs`: a fit laid by hand with three walls. Compared
  once by hand against the build before: 108 fits of `fit_guided` with no wall, the same to the bit.
- Walls, module: `walls_and_the_switch_are_kept` (a tolerance, a brush's refit, a retype, undo and redo, applied and
  opened again), `walls_refused_say_why` (with edges past the mesh). Page (`lines.test.mjs`): a wall corner to corner,
  its words and back, stop flags, a border without corners, the edges a click may not take.
- Page (`web/lines.test.mjs`): a tolerance typed is a positive number, empty (the painting's), or refused with why.
- Page (`lines.test.mjs`, run by the gate): a region read alone stops a curve at its border; curves to the module's
  words and back give the same lines, solved the same, a break's flag kept; a curve whose base edges left the region
  is dropped.

## 7. Verified in a browser

Headless Chrome, driven over the DevTools protocol (a scratch script, not in the gate), on a waved box of 24 x 24
cells: painted, Edit, Add patch on the top (a 7 x 7 net), Edit patch, a U curve (followed: 11 x 11), a V curve
(the edge the script clicked tracked it along u beside the U curve: not followed, `Unordered`, its row saying so),
Ctrl+Z and Ctrl+Shift+Z (the curves drawn again from the module), the control net box, Escape out of the mode,
Apply, Edit again (the curves and their uses kept); then Barriers: a seam from a click and its undo, as before.
Screenshots were looked at; no person has used the mode with a mouse. Then six of the faces of section 8.1 (a scratch
script over the page served from the clone): each opened and painted, its face made a patch with Add patch, the
guides of its last set drawn as a person would (Add, a click on the guide's middle edge; the view turned with the
navigation cube where the guide was hidden), the numbers before and after (section 8.1, the page's rows). After the
revision, the same script on seven faces, and on the blends and the bump each guide marked a break as a person
would: Add let go, the curve chosen from its row, a right click on its line, **Curvature breaks here** in its menu
(screenshots looked at: the menu, the white-edged lines, the rows saying "a curvature break").

Walls and the switch, the same way (a scratch script): on the skew quad four walls marked by one click each, the switch
off, the last wall removed, two undos and a redo, Apply, Edit again (walls, switch and net as left); the switch off
with nothing drawn and with one inner curve; three walls on the three-sided face; a click on the hole and four walls
round it; four walls with one curved. The screenshots show the knot lines running along the marked walls.

## 8. What guides do to the net

The tolerances are the mesh's own and a coarser one; nets as control points u x v. As built after the revision
(section 3, step 7).

| surface | tolerance | unguided | guided |
|---|---|---|---|
| a disc of a cylinder, axis at 45° to the natural u | 2.032e-4 | 23 x 23 (529) | 25 x 9 (225) |
| | 2.032e-3 | 11 x 11 (121) | 9 x 4 (36) |
| a disc of a straight wave, crests at 45° | 2.266e-4 | 27 x 27 (729) | 17 x 39 (663) |
| | 2.266e-3 | 11 x 11 (121) | 11 x 21 (231) |
| a diagonal wave over a square | 1.419e-4 | 19 x 19 (361) | 23 x 32 (736) |
| | 1.171e-3 | 11 x 11 (121) | 15 x 19 (285) |
| a sheared half cylinder over a square | 1.740e-4 | 13 x 13 (169) | 27 x 9 (243) |
| | 1.227e-3 | 7 x 7 (49) | 18 x 7 (126) |
| a saddle with one U guide across | 1.508e-4 | 15 x 13 | 14 x 13 |
| | 2.148e-3 | 9 x 9 | 7 x 7 |
| a saddle, a U guide with free ends | 1.508e-4 | 15 x 13 | 23 x 16 |
| a saddle, a V guide from the border | 1.508e-4 | 15 x 13 | 20 x 22 |

Guides pay where the region fills its parameter box whichever way it is turned (a disc) and the natural axes lie
skew to the way the surface bends: the cylinder's disc four times smaller at both tolerances, the wave's at its own;
the wave at the coarser one comes out larger (11 x 21 against 11 x 11; more corrections bring it down, to 77 control
points at a thousand, so its vertices have not settled: section 8.2). Where the region is a square whose sides the natural map
lays along the axes, the guides turn it by 45° or so in the box, the box's corners hold no vertex, the fairing decides
the surface there, and the net comes out two or more times larger; the test of those cases asserts only that the
patch holds and the guides lie on their lines. A guide across a square, parallel to its sides, now costs nothing (it
did: 33 x 20 for the saddle's before the revision); one that ends inside (free ends, or from the border to inside)
still does.

### 8.1 Freeform faces

The faces of `untessellator_shapes::faces`, each a mesh that is no regular grid aligned to the guides: a structured mesh's inner
nodes jittered by up to 0.3 of a cell and each cell split along a random diagonal, but along the lines the guides
follow (a CAD tessellation has its feature lines as chains of edges; here the guides' lines are the only straight
chains), or fans of subdivided triangles (six-sided, three-sided), or rings round a hole out to a square. Nets as
control points (u x v), worst and RMS deviation in tolerances; "refused: w at n" the farthest vertex at the largest
net under the cap (no more unknowns than half the vertices). The first tolerance is the mesh's own, the second 1e-4
of its diagonal.

| face (file) | guides | tolerance | unguided | guided | uses |
|---|---|---|---|---|---|
| a blend: a flat, a quarter fillet of radius 4, a flat (`blend`, 1200 facets) | the two jump lines | 1.855e-4 | refused: 7.16 at 27x10 | refused (the same) | |
| | | 1.855e-3 | 27x7 (189), w 0.72, r 0.12 | 25x5 (125), w 0.18, r 0.05 | Used, Used |
| | the jump lines and one across | 1.855e-4 | refused | refused | |
| | | 1.855e-3 | 27x7 (189) | 25x5 (125) | all Used |
| | the jump lines as breaks | 1.855e-4 | refused | **14x4 (56)**, w 0.86, r 0.29 | Used, Used |
| | | 1.855e-3 | 27x7 (189) | **8x4 (32)**, w 0.98, r 0.42 | Used, Used |
| the blend cut skew, a parallelogram (`blend-skew`, 1200) | the two jump lines | 2.544e-4 | refused: 4.88 at 27x11 | refused (the same) | |
| | | 2.544e-3 | 27x11 (297), w 0.49, r 0.07 | 25x7 (175), w 0.15, r 0.05 | Used, Used |
| | the jump lines and one across | 2.544e-4 | refused | 27x11 (297), w 0.99, r 0.21 | all Used |
| | | 2.544e-3 | 27x11 (297) | 25x11 (275), w 0.14, r 0.03 | all Used |
| | the jump lines as breaks | 2.544e-4 | refused | **13x4 (52)**, w 0.77, r 0.24 | Used, Used |
| | | 2.544e-3 | 27x11 (297) | **8x4 (32)**, w 0.98, r 0.44 | Used, Used |
| an L of a torus, radii 20 and 8 (`torus-l`, 1512) | a meridian and a parallel | 3.392e-4 | refused: 1.29 at 20x19 | refused (the same) | |
| | | 3.392e-3 | 11x11 (121), w 0.57, r 0.12 | 11x11 (121), w 0.97, r 0.15 | Used, Used |
| a six-sided piece of an ellipsoid (`ellipsoid-six`, 864) | its two lines of curvature through the top | 2.078e-4 | 13x13 (169), w 0.50, r 0.11 | 16x14 (224), w 0.57, r 0.11 | Used, Used |
| | | 2.078e-3 | 7x7 (49), w 0.39, r 0.08 | 7x7 (49), w 0.67, r 0.14 | Used, Used |
| an ellipsoid's piece with a round hole (`ellipsoid-hole`, 960) | the lines through the hole both ways, two pieces each | 1.725e-4 | refused: 10.16 at 11x11 | refused (the same) | |
| | | 1.725e-3 | 12x11 (132), w 0.82, r 0.26 | 11x11 (121), w 0.81, r 0.29 | all four Used |
| a helicoid's piece (`helicoid`, 1440) | a ruling and a rail | 1.334e-4 | 19x12 (228), w 0.65, r 0.10 | 19x12 (228), w 0.68, r 0.08 | Used, Used |
| | | 1.334e-3 | 11x6 (66), w 0.32, r 0.07 | 9x7 (63), w 0.92, r 0.10 | Used, Used |
| a loft between two differently curved rails (`loft`, 960) | a ruling and the curve midway | 1.621e-4 | refused: 2.78 at 11x9 | 19x11 (209), w 0.99, r 0.16 | Used, Used |
| | | 1.621e-3 | 11x9 (99), w 0.35, r 0.13 | 10x7 (70), w 0.90, r 0.17 | Used, Used |
| an S-shaped sweep of a cap profile (`s-sweep`, 1152) | the path | 4.542e-4 | refused: 2.05 at 19x11 | refused (the same) | |
| | | 4.542e-3 | 19x11 (209), w 0.21, r 0.06 | 11x10 (110), w 1.00, r 0.23 | Used |
| | the path and two across at its bends | 4.542e-3 | 19x11 (209) | 11x10 (110) | Used, Unordered, Unordered |
| a Gaussian bump on a flat (`bump`, 1800) | both ways through its top | 1.701e-4 | refused: 13.03 at 19x19 | refused (the same) | |
| | | 1.701e-3 | 20x21 (420), w 0.30, r 0.07 | 21x18 (378), w 0.32, r 0.06 | Used, Used |
| | the same, wrongly marked as breaks | 1.701e-3 | 20x21 (420) | 20x19 (380), w 0.45, r 0.08 | Used, Used |
| a strip of aspect 11 along an arc (`strip`, 1440) | its centre line | 5.535e-4 | 19x7 (133), w 0.99, r 0.30 | 19x7 (133), w 0.99, r 0.30 | Loose |
| | | 5.535e-3 | 13x7 (91), w 0.97, r 0.34 | 17x7 (119), w 0.53, r 0.15 | Used |
| | its centre line and one across | 5.535e-4 | 19x7 (133) | 19x7 (133) | Loose, Loose |
| | | 5.535e-3 | 13x7 (91) | 17x7 (119) | Used, Used |
| a three-sided face on a sphere's cap (`three-sided`, 576) | a line parallel to each of two sides | 1.576e-4 | 11x11 (121), w 0.79, r 0.17 | 11x11 (121), w 0.78, r 0.19 | Used, Loose |
| | | 1.576e-3 | 5x5 (25), w 0.81, r 0.23 | 8x8 (64), w 0.98, r 0.18 | Used, Used |

Rows moved by RFC 0005's stage 3 (no net finer along a way than the facets' rows across it): the blend's guided fits
at the mesh's tolerance (37 x 7 on its rows along, 6.3 tolerances off the true surface between them) are refused
now, the unguided blends are 27 for 29 and 28 control points along, the skew blend with its lines across is fitted at
the mesh's tolerance, the sweep's refusal there is 2.05 tolerances for 20.83, and the strip's guided nets keep its
seven across (17 x 7 for 17 x 8; at the mesh's tolerance its line is let go, 19 x 7 for 20 x 11, which was 11
control points across nine rows). Every fit of the table that is made lies within five tolerances of the true
surface between the vertices (the test's FACETS_BETWEEN; the most, 4.4, the guided loft at the mesh's tolerance).

The same faces in the page (the files of `target/patch-shapes/`, the page's own tolerance: the Point field's,
found from the mesh; the torus with Point 0.0034, at its own the unguided Add patch is refused, 4.375e-4 at 20x19).
Each guide was tracked from one click on its middle edge, exactly along its chain (none of its edges missed, none
off it, one base edge each): the meshes keep the guides' lines the only straight chains, so this says the tracker
follows a feature line drawn as a CAD tessellation draws it, not that it would on any mesh. The guides drawn are each
face's last set; the breaks marked through the menu, one after the other (the net with the first marked in brackets).

| face | tolerance | Add patch | the guides drawn | after | marked breaks |
|---|---|---|---|---|---|
| `blend` | 7.834e-3 | 19x7 (133), w 0.22, r 0.04 | the jump lines | 17x5 (85), w 0.69, r 0.23 | (18x5) **8x4 (32)**, w 0.90, r 0.40 |
| `blend-skew` | 8.088e-3 | 19x10 (190), w 0.23, r 0.04 | the jump lines | 17x7 (119), w 0.69, r 0.23 | (18x5) **8x4 (32)**, w 1.00, r 0.45 |
| `bump` | 4.657e-3 | 17x17 (289), w 0.46, r 0.05 | both ways through its top | 18x15 (270), w 0.59, r 0.10 | (18x20) 16x17 (272), w 0.33, r 0.07: a wrong mark |
| `s-sweep` | 1.033e-2 | 11x10 (110), w 0.95, r 0.33 | the path and two across | 11x9 (99), w 0.87, r 0.18 | |
| `helicoid` | 3.506e-3 | 7x5 (35), w 0.76, r 0.15 | a ruling and a rail | 9x6 (54), w 0.28, r 0.05 | |
| `ellipsoid-six` | 7.233e-3 | 5x5 (25), w 1.00, r 0.12 | its two lines of curvature | 5x5 (25), w 0.98, r 0.15 | |
| `torus-l` | 3.4e-3 | 11x11 (121), w 0.57, r 0.12 | a meridian and a parallel | 11x11 (121), w 0.62, r 0.12 | |

What these say:
- **Guides along the features now make the net smaller or leave it alone on most of these faces.** Of the 20 rows of
  the test where both fits are made (the sets of breaks apart), the guided net is smaller in 10 (the blends, the loft,
  the sweep, the ellipsoid with a hole, the helicoid at the coarser tolerance, the bump), the same in 6 and larger in
  4: the strip at the coarser tolerance (its centre line: 91 to 119), the ellipsoid's lines of curvature at its own
  tolerance (169 to 224) and the three-sided face at the coarser one (25 to 64). Before the revision 2 were smaller and 15 larger,
  up to three times. In the page: smaller in four of seven, the same in two, larger once (the helicoid, 35 to 54).
- **Fitted where the unguided fit is refused.** The loft at the mesh's own tolerance (209 control points) and the
  skew blend with its jump lines and one across (297), and with the jump lines marked as breaks both blends.
- **A curvature break is what a jump in curvature wants.** The blends' jump lines marked as breaks: 8 x 4 at the
  coarser tolerance (against 27 x 7 and 27 x 11 unguided, a sixth and a ninth), 14 x 4 and 13 x 4 at the mesh's own
  where the unguided fit is refused, and the same 8 x 4 in the page. A wrong mark costs little where the surface is
  smooth (the bump: 380 against 378 unmarked, 272 against 270 in the page); at four times the bump's own tolerance
  (not in the table) it refused the fit where the unmarked guides gave 24 x 19, one let go.
- **Where guides still cost**: a guide that is no line of the face's own axes on a face the natural map already
  suits (the strip's centre line runs along its length, as the map's u does: the guided fit pins it, the unguided
  places the vertices more freely), a guide ending inside the face (section 8's saddles), and turned squares.
- **The mesh's own tolerance is past the parametric fit** for six of the eleven faces without guides, five with them
  (the cap: no more unknowns than half the vertices), as RFC 0005's section 11 says of the parametric fit.
- **Across curves on a long face are not followed** (`Unordered`: the S-sweep's two across its bends): laying their
  ends at one level crowds the border past the path's ends.

### 8.2 How guides are held: the experiments behind the revision

The first build held guides as section 3 says, but with three corrections and with spans cut at the guides' levels,
and its nets came out up to three times larger (the helicoid at the coarser tolerance 66 to 198, the torus 121 to
380). Variants were run on the whole table (the first-round surfaces of section 8 and the freeform faces of 8.1,
both tolerances: 36 rows where every variant fits), each against the unguided fit:

- A: the guided map only (turn, border, ties), the fit then free (no guide held);
- B: feet held on the line, the distance judged the free one (the vertex's own nearest point);
- C: feet held on the line, the distance to the line (the first build);
- D after B or C: spans halved at their middles, no cut at a guide's level; a number after: the corrections' cap.

| variant | geometric mean of net / unguided | smaller | 2x or more | worst | drift median | drift max |
|---|---|---|---|---|---|---|
| A | 1.07 | 9 | 3 | 2.67 | 72 tol | 1526 tol |
| B | 1.30 | 9 | 9 | 3.98 | 3.4 tol | 40 tol |
| BD | 1.32 | 7 | 9 | 4.40 | 2.5 tol | 43 tol |
| C (the first build) | 1.56 | 6 | 14 | 4.49 | 0.7 tol | 1 tol |
| CD | 1.60 | | 16 | 4.90 | 0.7 tol | 1 tol |
| B, 10 corrections | 1.14 | 11 | 6 | 3.30 | 1.3 tol | 40 tol |
| C, 10 | 1.33 | 10 | 9 | 4.40 | 1 tol | 1 tol |
| B, 30 | 1.05 | 15 | 5 | 3.46 | 0.8 tol | 30 tol |
| C, 30 | 1.16 | 13 | 7 | 3.24 | 0.8 tol | 1 tol |
| **CD, 30 (kept)** | **1.04** | **17** | **5** | **2.57** | **0.7 tol** | **1 tol** |
| CD, 100 | 0.98 | 18 | 5 | 2.67 | | 1 tol |
| CD, 1000 | 0.85 | 22 | 4 | 2.67 | | 1 tol |

(Drift: the farthest guide vertex from its iso-parameter line, in tolerances.) What they say:
- **The map is not the cost.** A, the guided map with a free fit, is within 7% of the unguided fit on the whole, its
  2x rows the turned squares (the diagonal wave 2.67x, as the map's turn alone gives: turning without the border or the
  ties gave the same); but its guides drift up to 1500 tolerances off their lines: no person would call that the line
  following the curve.
- **Holding the guides is the cost, through the corrections.** A held guide pins its vertices' parameters, and the
  vertices about it settle slowly (RFC 0005's slow tangential convergence): with three corrections the fit stops
  before they settle and halves spans instead. Thirty corrections take C from 1.56 to 1.16; dropping the cut then to
  1.04, its drift still within the tolerance. More corrections go on helping (0.85 at a thousand) but cost time: a
  guided fit with thirty takes a few times as long as one with three (the freeform test from 5 s to 26 s), with a
  thousand up to a hundred times (2 to 50 s a fit on these faces). Thirty was kept: the fit stops as soon as the worst distance stops
  falling, so it costs only where it helps.
- **B's free distance** shrinks nets a little more at three corrections but lets the guides drift tens of tolerances
  (40 at most); with thirty, C does as well (1.04 against 1.05) with the guides on their lines.
- **The cut** saved nothing (C 1.56, CD 1.60 at three corrections) and cost once the corrections settle the vertices
  (C30 1.16, CD30 1.04).
- The turn: A without its turn on squares would save the turned squares' cost, but the turn is what lays the axes
  along the guides (the discs' gain); no rule to skip it was found that the geometry justifies, so it stays.

Per row (net as control points; in brackets the drift in tolerances; "refused": no patch). Kept: the last column.

| face, guides | tol | none | none, 30 | A | B | BD | C (was) | CD | B30 | C30 | CD30 (kept) |
|---|---|---|---|---|---|---|---|---|---|---|---|
| disc of a cylinder | 2.03e-4 | 529 | 529 | 243 (1.5) | 243 (0.6) | 243 (0.6) | 243 (0.6) | 243 (0.6) | 225 (0.8) | 225 (0.8) | 225 (0.8) |
| disc of a cylinder | 2.03e-3 | 121 | 121 | 55 (0.5) | 55 (0.5) | 55 (0.5) | 55 (0.5) | 55 (0.5) | 36 (0.7) | 36 (0.7) | 36 (0.7) |
| disc of a wave | 2.27e-4 | 729 | 529 | 527 (6.6) | 527 (0.7) | 527 (0.7) | 455 (0.5) | 455 (0.5) | 663 (0.4) | 663 (0.4) | 663 (0.4) |
| disc of a wave | 2.27e-3 | 121 | 121 | 119 (1.0) | 119 (0.9) | 119 (0.9) | 119 (0.9) | 119 (0.9) | 231 (0.6) | 231 (0.6) | 231 (0.6) |
| diagonal wave | 1.42e-4 | 361 | 361 | 544 (408.7) | 361 | 361 | 361 | 828 (0.8) | 361 | 782 (0.9) | 736 (1.0) |
| diagonal wave | 1.17e-3 | 121 | 121 | 323 (49.5) | 323 (16.5) | 323 (19.7) | 425 (1.0) | 475 (1.0) | 323 (22.3) | 323 (0.9) | 285 (0.9) |
| sheared half cylinder | 1.74e-4 | 169 | 195 | 403 (546.5) | 672 (3.0) | 559 (0.9) | 546 (0.8) | 418 (0.8) | 585 (6.0) | 403 (0.6) | 243 (0.5) |
| sheared half cylinder | 1.23e-3 | 49 | 49 | 105 (77.3) | 133 (26.9) | 133 (28.0) | 192 (0.9) | 240 (0.8) | 105 (7.2) | 119 (1.0) | 126 (0.9) |
| saddle, U across | 1.51e-4 | 195 | 169 | 182 (124.3) | 440 (13.4) | 225 (27.7) | 660 (0.7) | 680 (0.9) | 204 (0.5) | 204 (0.5) | 182 (0.5) |
| saddle, U across | 2.15e-3 | 81 | 42 | 81 (8.7) | 100 (4.1) | 81 (3.0) | 176 (1.0) | 187 (0.9) | 42 (0.9) | 42 (0.9) | 49 (0.7) |
| saddle, U and V crossing | 1.51e-4 | 195 | 169 | 195 (162.2) | 600 (18.9) | 648 (20.2) | 660 (0.7) | 680 (0.9) | 238 (0.6) | 342 (0.7) | 182 (0.6) |
| saddle, U and V crossing | 2.15e-3 | 81 | 42 | 81 (11.4) | 121 (5.8) | 121 (4.9) | 256 (1.0) | 270 (0.8) | 36 (2.1) | 49 (0.8) | 42 (0.8) |
| saddle, U free ends | 1.51e-4 | 195 | 169 | 169 (340.0) | 754 (39.7) | 837 (4.4) | 195 | 195 | 594 (9.7) | 391 (1.0) | 368 (0.9) |
| saddle, U free ends | 2.15e-3 | 81 | 42 | 81 (23.9) | 100 (16.1) | 99 (18.2) | 280 (0.4) | 299 (0.6) | 42 (9.5) | 130 (1.0) | 99 (1.0) |
| saddle, V from the border | 1.51e-4 | 195 | 169 | 208 (374.6) | 195 | 195 | 195 | 837 (0.1) | 440 (29.7) | 456 (0.8) | 440 (1.0) |
| saddle, V from the border | 2.15e-3 | 81 | 42 | 99 (26.3) | 110 (16.1) | 110 (19.1) | 364 (0.4) | 315 (0.2) | 49 (9.2) | 120 (1.0) | 99 (1.0) |
| blend / the jump lines | 1.85e-4 | refused | 296 | refused | refused | 322 (0.0) | refused | 322 (0.0) | refused | refused | 259 (0.0) |
| blend / the jump lines | 1.85e-3 | 203 | 175 | 203 (6.1) | 264 (0.4) | 203 (0.1) | 264 (0.4) | 203 (0.1) | 203 (0.3) | 203 (0.3) | 125 (0.1) |
| blend / the jump lines and one across | 1.85e-4 | refused | 296 | refused | refused | 322 (0.2) | refused | 322 (0.2) | refused | refused | 259 (0.2) |
| blend / the jump lines and one across | 1.85e-3 | 203 | 175 | 203 (6.1) | 264 (0.4) | 203 (0.6) | 264 (0.4) | 203 (0.6) | 203 (0.3) | 203 (0.3) | 125 (0.2) |
| blend-skew / the jump lines | 2.54e-4 | refused | refused | refused | refused | refused | refused | refused | refused | refused | refused |
| blend-skew / the jump lines | 2.54e-3 | 308 | 275 | 308 (23.5) | 260 (0.9) | 252 (0.1) | 286 (0.3) | 252 (0.1) | 300 (0.1) | 300 (0.1) | 175 (0.1) |
| blend-skew / the jump lines and one across | 2.54e-4 | refused | refused | refused | refused | refused | refused | refused | refused | refused | refused |
| blend-skew / the jump lines and one across | 2.54e-3 | 308 | 275 | 308 (109.8) | 260 (0.9) | 308 (17.0) | 286 (0.3) | 252 (0.1) | 300 (0.1) | 300 (0.1) | 275 (0.1) |
| torus-l / a meridian and a parallel | 3.39e-4 | refused | 400 | refused | refused | refused | refused | refused | 306 (0.5) | 361 (1.0) | refused |
| torus-l / a meridian and a parallel | 3.39e-3 | 121 | 81 | 121 (147.1) | 336 (8.0) | 399 (8.0) | 380 (0.9) | 399 (1.0) | 121 (0.9) | 121 (1.0) | 121 (1.0) |
| ellipsoid-six / its two lines of curvature through the top | 2.08e-4 | 169 | 156 | 225 (152.7) | 210 (4.4) | 225 (2.5) | 169 | 169 | 224 (0.3) | 224 (0.3) | 224 (0.4) |
| ellipsoid-six / its two lines of curvature through the top | 2.08e-3 | 49 | 49 | 49 (15.3) | 49 (2.1) | 49 (1.6) | 72 (1.0) | 49 (1.0) | 49 (0.5) | 49 (0.5) | 49 (0.5) |
| ellipsoid-hole / the lines through the hole, in two pieces each | 1.73e-4 | refused | refused | refused | refused | refused | refused | refused | refused | refused | refused |
| ellipsoid-hole / the lines through the hole, in two pieces each | 1.73e-3 | 132 | 121 | 132 (20.4) | 132 (0.9) | 132 (0.9) | 144 (0.9) | 144 (0.9) | 121 (0.8) | 121 (0.8) | 121 (0.8) |
| helicoid / a ruling and a rail | 1.33e-4 | 228 | 180 | 204 (722.2) | 209 (31.2) | 209 (43.1) | 364 (0.9) | 240 (0.7) | 165 (12.9) | 228 (0.9) | 228 (0.7) |
| helicoid / a ruling and a rail | 1.33e-3 | 66 | 35 | 66 (72.1) | 66 (21.5) | 66 (24.7) | 198 (0.8) | 189 (0.7) | 35 (3.8) | 63 (1.0) | 63 (0.9) |
| loft / a ruling and the curve midway between the rails | 1.62e-4 | refused | 260 | 247 (351.9) | refused | refused | refused | 260 (1.0) | 209 (1.7) | 198 (1.0) | 209 (0.6) |
| loft / a ruling and the curve midway between the rails | 1.62e-3 | 99 | 63 | 99 (35.2) | 99 (3.4) | 99 (3.8) | 108 (0.9) | 108 (1.0) | 77 (1.1) | 70 (0.9) | 70 (0.9) |
| s-sweep / the path | 4.54e-4 | refused | refused | refused | refused | refused | refused | refused | refused | refused | refused |
| s-sweep / the path | 4.54e-3 | 209 | 204 | 228 (106.8) | 304 (0.3) | 304 (1.6) | 260 (0.6) | 266 (0.7) | 231 (0.9) | 110 (1.0) | 110 (1.0) |
| s-sweep / the path and two across at its bends | 4.54e-4 | refused | refused | refused | refused | refused | refused | refused | refused | refused | refused |
| s-sweep / the path and two across at its bends | 4.54e-3 | 209 | 204 | 228 (106.8) | 304 (0.3) | 304 (1.6) | 260 (0.6) | 266 (0.7) | 231 (0.9) | 110 (1.0) | 110 (1.0) |
| bump / both ways through the bump's top | 1.70e-4 | refused | refused | refused | refused | refused | refused | refused | refused | refused | refused |
| bump / both ways through the bump's top | 1.70e-3 | 420 | 437 | 420 (23.2) | 400 (1.3) | 440 (0.6) | 420 (0.5) | 440 (0.3) | 391 (0.2) | 400 (0.4) | 378 (0.3) |
| strip / its centre line | 5.54e-4 | 133 | 220 | 133 (123.8) | 270 (1.0) | 270 (0.8) | 280 (0.5) | 290 (0.5) | 220 (0.5) | 220 (0.5) | 220 (0.5) |
| strip / its centre line | 5.54e-3 | 91 | 153 | 84 (12.4) | 105 (0.6) | 105 (0.6) | 112 (0.6) | 112 (0.6) | 136 (0.3) | 136 (0.3) | 136 (0.3) |
| strip / its centre line and one across | 5.54e-4 | 133 | 220 | 133 (124.9) | 270 (5.2) | 270 (3.0) | 308 (0.9) | 319 (0.9) | 220 (0.8) | 220 (0.8) | 220 (0.6) |
| strip / its centre line and one across | 5.54e-3 | 91 | 153 | 84 (12.5) | 105 (0.7) | 105 (0.6) | 112 (0.9) | 112 (0.6) | 136 (0.3) | 136 (0.3) | 136 (0.3) |
| three-sided / a line parallel to each of two sides | 1.58e-4 | 121 | 110 | 156 (1526.3) | 110 (29.1) | 110 (29.1) | 121 | 121 | 110 (10.2) | 121 (0.8) | 121 (0.8) |
| three-sided / a line parallel to each of two sides | 1.58e-3 | 25 | 25 | 49 (152.6) | 25 (5.8) | 110 (38.6) | 72 (0.9) | 63 (0.9) | 25 (2.0) | 81 (1.0) | 64 (1.0) |

### 8.3 Unguided with thirty corrections

The fit without guides with thirty corrections: nets a tenth smaller on the whole (geometric mean 0.90, from 0.52 to
1.68), and it fits four refused rows (the blend's two sets, the torus and the loft at their own tolerances). That is RFC 0005's own finding, not taken here: the fit without guides keeps
three (`fit` unchanged, and so the painting and the gate's work); against it, the guided fit's 1.04 above is 1.13.

### 8.4 Walls

Each row: the net (its control points) and its farthest vertex in tolerances, without guides, with the walls and the
corners found, and with the walls laid by hand alone (`fit_drawn`). The faces `quad` (four-sided, freeform), `quad-skew`
(the same surface, its border a skew quadrilateral) and `quad-curved` (one wall curved) are in `untessellator_shapes::faces` with the rest. Each at
the mesh's own tolerance and at 1e-4 of the diagonal. The last column: the guides not used, by their place.

| face / guides | tolerance | none | walls | walls, by hand | not used |
|---|---|---|---|---|---|
| quad / all four walls | 1.595e-4 | 11x8 (88), 0.93 | 11x7 (77), 0.98 | 11x7 (77), 0.98 | all |
| quad / all four walls | 1.595e-3 | 8x6 (48), 0.89 | 7x5 (35), 0.58 | 7x5 (35), 0.58 | all |
| quad / all four walls and the middle lines | 1.595e-4 | 11x8 (88), 0.93 | 11x9 (99), 0.89 | 11x9 (99), 0.89 | all |
| quad / all four walls and the middle lines | 1.595e-3 | 8x6 (48), 0.89 | 7x5 (35), 0.83 | 7x5 (35), 0.83 | all |
| quad-skew / all four walls | 1.675e-4 | 11x11 (121), 0.99 | 11x10 (110), 0.96 | 11x10 (110), 0.96 | all |
| quad-skew / all four walls | 1.675e-3 | 9x6 (54), 0.35 | 7x7 (49), 0.57 | 7x7 (49), 0.57 | all |
| quad-skew / all four walls and the middle lines | 1.675e-4 | 11x11 (121), 0.99 | 11x10 (110), 0.93 | 11x10 (110), 0.93 | all |
| quad-skew / all four walls and the middle lines | 1.675e-3 | 9x6 (54), 0.35 | 7x7 (49), 0.83 | 7x7 (49), 0.83 | all |
| quad-skew / one wall | 1.675e-4 | 11x11 (121), 0.99 | 16x11 (176), 0.92 | 18x13 (234), 0.29 | all |
| quad-skew / one wall | 1.675e-3 | 9x6 (54), 0.35 | 7x7 (49), 0.57 | 8x8 (64), 0.69 | all |
| quad-skew / two adjacent walls | 1.675e-4 | 11x11 (121), 0.99 | 12x11 (132), 0.84 | 12x10 (120), 0.88 | all |
| quad-skew / two adjacent walls | 1.675e-3 | 9x6 (54), 0.35 | 7x7 (49), 0.48 | 7x7 (49), 0.69 | all |
| quad-skew / two opposite walls | 1.675e-4 | 11x11 (121), 0.99 | 14x11 (154), 0.78 | 16x14 (224), 0.81 | all |
| quad-skew / two opposite walls | 1.675e-3 | 9x6 (54), 0.35 | 7x7 (49), 0.57 | 9x8 (72), 0.44 | all |
| quad-skew / three walls | 1.675e-4 | 11x11 (121), 0.99 | 12x10 (120), 0.88 | 11x11 (121), 0.99 | all |
| quad-skew / three walls | 1.675e-3 | 9x6 (54), 0.35 | 7x7 (49), 0.47 | 8x7 (56), 0.60 | all |
| quad-skew / one wall and the middle line across it | 1.675e-4 | 11x11 (121), 0.99 | 18x12 (216), 0.99 | 17x13 (221), 0.48 | all |
| quad-skew / one wall and the middle line across it | 1.675e-3 | 9x6 (54), 0.35 | 8x7 (56), 0.71 | 11x9 (99), 0.49 | all |
| quad-curved / all four walls | 1.784e-4 | 14x12 (168), 0.94 | 17x12 (204), 0.66 | 17x12 (204), 0.66 | all |
| quad-curved / all four walls | 1.784e-3 | 9x9 (81), 0.51 | 7x7 (49), 0.96 | 7x7 (49), 0.96 | all |
| quad-curved / all four walls and the middle lines | 1.784e-4 | 14x12 (168), 0.94 | 19x13 (247), 0.38 | 19x13 (247), 0.38 | all |
| quad-curved / all four walls and the middle lines | 1.784e-3 | 9x9 (81), 0.51 | 11x8 (88), 0.54 | 11x8 (88), 0.54 | all |
| quad-curved / its curved wall | 1.784e-4 | 14x12 (168), 0.94 | 17x13 (221), 0.63 | refused: 2.72 at 11x11 | all |
| quad-curved / its curved wall | 1.784e-3 | 9x9 (81), 0.51 | 7x7 (49), 0.96 | 11x9 (99), 0.43 | all |
| blend-skew / all four walls | 2.544e-4 | refused: 4.88 at 27x11 | refused: 4.88 at 27x11 | refused: 1.70 at 27x11 | - |
| blend-skew / all four walls | 2.544e-3 | 27x11 (297), 0.49 | 25x11 (275), 0.27 | 25x11 (275), 0.27 | all |
| ellipsoid-hole / all four walls | 1.725e-4 | refused: 10.16 at 11x11 | refused: 10.16 at 11x11 | refused: 7.23 at 11x11 | - |
| ellipsoid-hole / all four walls | 1.725e-3 | 12x11 (132), 0.82 | 11x11 (121), 0.73 | 11x11 (121), 0.73 | all |
| ellipsoid-hole / all four walls and the lines through the hole | 1.725e-4 | refused: 10.16 at 11x11 | refused: 10.16 at 11x11 | refused: 7.22 at 11x11 | - |
| ellipsoid-hole / all four walls and the lines through the hole | 1.725e-3 | 12x11 (132), 0.82 | 11x11 (121), 0.73 | 11x11 (121), 0.73 | all |
| helicoid / all four walls | 1.334e-4 | 19x12 (228), 0.65 | 7x13 (91), 0.62 | 7x13 (91), 0.62 | all |
| helicoid / all four walls | 1.334e-3 | 11x6 (66), 0.32 | 5x7 (35), 0.68 | 5x7 (35), 0.68 | all |
| loft / all four walls | 1.621e-4 | refused: 2.78 at 11x9 | 19x12 (228), 0.61 | 19x12 (228), 0.61 | all |
| loft / all four walls | 1.621e-3 | 11x9 (99), 0.35 | 9x7 (63), 0.88 | 9x7 (63), 0.88 | all |
| strip / all four walls | 5.535e-4 | 19x7 (133), 0.99 | 19x7 (133), 0.54 | 19x7 (133), 0.54 | all |
| strip / all four walls | 5.535e-3 | 13x7 (91), 0.97 | 11x5 (55), 0.92 | 11x5 (55), 0.92 | all |
| three-sided / two of its walls | 1.576e-4 | 11x11 (121), 0.79 | 11x11 (121), 0.94 | 7x7 (49), 0.98 | all |
| three-sided / two of its walls | 1.576e-3 | 5x5 (25), 0.81 | 7x7 (49), 0.38 | 5x5 (25), 0.52 | all |
| three-sided / all three walls | 1.576e-4 | 11x11 (121), 0.79 | 11x11 (121), 0.94 | 7x7 (49), 0.98 | 3: `SameWay` |
| three-sided / all three walls | 1.576e-3 | 5x5 (25), 0.81 | 7x7 (49), 0.38 | 5x5 (25), 0.52 | 3: `SameWay` |

- **All four walls** make the net smaller or leave it on the quads, the helicoid, the loft (refused without them at its
  own tolerance) and the strip, and there the switch changes nothing: the walls lay the whole border. On the face with
  a curved wall they save at the coarser tolerance and cost at the finer (204 against 168); the blend and the face with
  a hole are refused at their own tolerance as they are without.
- **Some of the walls** are mixed, and often worse at the finer tolerance: one wall of the skew quad costs half as much
  again with the corners found (176 against 121), and twice as much by hand (234).
- **By hand alone** is no way to a smaller net by itself: it is for borders whose corners mislead. The three-sided face
  is one: two walls by hand take 49 where the corners take 121.

### 8.5 Guides found (`patch::guides_found`, `patch::fit_found`)

A try: the patch finds its own guides (`patch/found.rs`). The core only: the module, the page, `fit` and the fits with
guides given are as they were.

- **The border's shape, the major guides.** A border may be shaped badly (notches, a corner cut in steps, no corner at
  all), so the walls are the four biggest curves of it that lie about at right angles in turn. An edge's direction is
  how far the border has turned by it within the surface, as a share of its whole turn. A curve has no corner inside
  (a turn of 30 degrees or more either way) and runs within 30 degrees of one of four directions a quarter turn apart;
  a stretch from corner to corner that turns by no more than a quarter turn is one curve by its mean direction, however
  it bends, and one that turns farther is cut where its edges leave a direction. Of each direction the longest curve is
  the wall (none under a fiftieth of the border), U and V in turn; the four directions are turned to where the walls
  together are longest. Fewer than four such curves: as many as there are.
- **The rest of the border, made up.** Two layouts, neither good everywhere:
  - *on arcs*, with the border's corners found: `fit_guided`'s, section 3.1. Good on clean sides; on a notched side the
    wall is only the longest piece of it and the rest of that side goes onto an arc (the notched square: 702 control
    points for 506 without guides, the L 320 for 110);
  - *by its own shape* (`walls.rs`, `square`): each wall straight along its axis, every other edge at the angle it runs
    at with its length kept, the turn from one wall to the next spread so the next comes out along its own side; the
    outline is closed by scaling what runs one way to match what runs back. A notch stays a notch inside the domain,
    steps stay steps. The domain is then not convex and the map may fold (the fold check lets the guides go). Good on
    the notched square (323 for 506, 100 for 121) and the L at its own tolerance (260 for 342); worse on long curved
    sides and where a wall is missing (the helicoid 182 for 117 on arcs, the strip 91 for 55), and it folds on the
    torus's L.
  - *tried first and dropped*: every leftover edge straight on the rectangle's side it runs along. The facets in a
    notch's or a step's corner then have their three vertices on one line: the map folds on every bad border.
- **From a rectangle towards the region.** Neither end is good everywhere, and the net is often smallest between
  them, so the border is laid between the two by a share (`square`'s `share`): at 0 a rectangle, each wall on its side
  and every other edge straight along the side it runs along (nothing turns back, so the map cannot twist, but a
  notch's or a step's corner lies flat and its facet folds); at 1 its own shape; between, each edge's step the mean of
  the two by the share.
- **`fit_found`** keeps the smallest net (of equal nets the first) of: the fit without guides; the walls on arcs; and
  the walls at each quarter of the way from the rectangle to the border's own shape. A step where the map folds (its
  walls let go) is passed over, at either end; a step that changes nothing (the walls are the whole border) ends the
  walk. So its net is never larger than `fit`'s, at up to seven fits' work, two where the walls are the whole border.
  Stopping at the first fold, or once the net grows, was tried and loses faces: the notched square folds at the
  rectangle and a quarter on and is smallest at three quarters (285), the cap's nets go 240, 169, 143, 234.
- **Edge lines beside the walls, the minor guides** (`minor` of each way). In the map the walls lay, a chain of edges is
  followed from every vertex of a wall into the face, at each vertex on along the edge that turns least within the
  surface. It is a line where it nowhere turns by more than 15 degrees, comes to the border again off its wall and off
  the walls of its way, and keeps within a tenth of the map's extent of one level. Of each way the lines nearest the
  levels that split the face evenly are taken.

Each row: the net (its control points) and its farthest vertex in tolerances: without guides; with the walls found, on
arcs; `fit_found`; `fit_found` with a line each way; and the walls `fit_found` kept, the longest first, with those the
fit let go. The faces are those of 8.1 and 8.4, RFC 0005's five (a saddle, a half turn, a plate with a hole, an L, a
three-sided cap), and three with bad borders: a square with a notch, a bite and a corner cut in steps (`notched`), a
half disc with its arc in steps (`half-disc`) and a disc. The test is `guides_found_on_freeform_faces`.

| face | tolerance | none | walls, on arcs | `fit_found` | and a line a way | walls kept |
|---|---|---|---|---|---|---|
| quad | 1.595e-4 | 11x8 (88), 0.93 | 11x7 (77), 0.98 | 11x7 (77), 0.98 | 11x8 (88), 0.93 | UUVV |
| quad | 1.595e-3 | 8x6 (48), 0.89 | 7x5 (35), 0.58 | 7x5 (35), 0.58 | 7x5 (35), 0.83 | UUVV |
| quad-skew | 1.675e-4 | 11x11 (121), 0.99 | 11x10 (110), 0.96 | 11x10 (110), 0.96 | 11x10 (110), 0.93 | UVUV |
| quad-skew | 1.675e-3 | 9x6 (54), 0.35 | 7x7 (49), 0.57 | 7x7 (49), 0.57 | 7x7 (49), 0.83 | UVUV |
| quad-curved | 1.784e-4 | 14x12 (168), 0.94 | 17x12 (204), 0.66 | 14x12 (168), 0.94 | 14x12 (168), 0.94 | none kept |
| quad-curved | 1.784e-3 | 9x9 (81), 0.51 | 7x7 (49), 0.96 | 7x7 (49), 0.96 | 9x9 (81), 0.51 | UUVV |
| blend | 1.855e-4 | refused: 7.16 at 27x10 | refused: 7.16 at 27x10 | refused: 7.16 at 27x10 | refused: 7.16 at 27x10 | UUVV |
| blend | 1.855e-3 | 27x7 (189), 0.72 | 25x7 (175), 0.22 | 25x7 (175), 0.22 | 25x7 (175), 0.17 | UUVV |
| blend-skew | 2.544e-4 | refused: 4.88 at 27x11 | refused: 4.88 at 27x11 | refused: 4.88 at 27x11 | refused: 4.88 at 27x11 | UUVV |
| blend-skew | 2.544e-3 | 27x11 (297), 0.49 | 25x11 (275), 0.27 | 25x11 (275), 0.27 | 25x7 (175), 0.22 | UUVV |
| torus-l | 3.392e-4 | refused: 1.29 at 20x19 | 18x21 (378), 0.51 | 16x15 (240), 0.74 | 16x15 (240), 0.74 | UUVV |
| torus-l | 3.392e-3 | 11x11 (121), 0.57 | 9x10 (90), 0.59 | 8x8 (64), 0.93 | 8x8 (64), 0.93 | UUVV |
| ellipsoid-six | 2.078e-4 | 13x13 (169), 0.50 | 13x13 (169), 0.86 | 10x11 (110), 0.55 | 10x11 (110), 0.55 | UVVU (`Loose`, `Loose`) |
| ellipsoid-six | 2.078e-3 | 7x7 (49), 0.39 | 7x7 (49), 0.99 | 7x7 (49), 0.39 | 7x7 (49), 0.39 | none kept |
| ellipsoid-hole | 1.725e-4 | refused: 10.16 at 11x11 | refused: 10.16 at 11x11 | refused: 10.16 at 11x11 | refused: 10.16 at 11x11 | UUVV |
| ellipsoid-hole | 1.725e-3 | 12x11 (132), 0.82 | 11x11 (121), 0.73 | 11x11 (121), 0.73 | 11x11 (121), 0.73 | UUVV |
| helicoid | 1.334e-4 | 19x12 (228), 0.65 | 9x13 (117), 0.62 | 9x13 (117), 0.62 | 7x15 (105), 0.89 | VVU |
| helicoid | 1.334e-3 | 11x6 (66), 0.32 | 5x7 (35), 0.66 | 5x7 (35), 0.66 | 5x8 (40), 0.75 | VVU |
| loft | 1.621e-4 | refused: 2.78 at 11x9 | 19x12 (228), 0.61 | 19x12 (228), 0.61 | 17x10 (170), 0.86 | UUVV |
| loft | 1.621e-3 | 11x9 (99), 0.35 | 9x7 (63), 0.88 | 9x7 (63), 0.88 | 10x7 (70), 0.86 | UUVV |
| s-sweep | 4.542e-4 | refused: 2.05 at 19x11 | refused: 2.05 at 19x11 | refused: 2.05 at 19x11 | refused: 2.05 at 19x11 | UUVV |
| s-sweep | 4.542e-3 | 19x11 (209), 0.21 | 19x11 (209), 0.23 | 19x11 (209), 0.21 | 19x11 (209), 0.21 | none kept |
| bump | 1.701e-4 | refused: 13.03 at 19x19 | refused: 13.03 at 19x19 | refused: 13.03 at 19x19 | refused: 13.03 at 19x19 | VUUV |
| bump | 1.701e-3 | 20x21 (420), 0.30 | 19x18 (342), 1.00 | 19x18 (342), 1.00 | 19x18 (342), 1.00 | VUUV |
| strip | 5.535e-4 | 19x7 (133), 0.99 | 7x19 (133), 0.54 | 19x7 (133), 0.99 | 19x7 (133), 0.99 | none kept |
| strip | 5.535e-3 | 13x7 (91), 0.97 | 5x11 (55), 0.93 | 5x11 (55), 0.93 | 5x11 (55), 0.98 | VVU |
| three-sided | 1.576e-4 | 11x11 (121), 0.79 | 11x11 (121), 0.89 | 10x12 (120), 0.77 | 10x12 (120), 0.77 | VVU (`SameWay`, `Loose`) |
| three-sided | 1.576e-3 | 5x5 (25), 0.81 | 6x6 (36), 0.50 | 5x5 (25), 0.81 | 5x5 (25), 0.81 | none kept |
| saddle | 1.500e-4 | 11x11 (121), 0.66 | 11x11 (121), 0.72 | 11x11 (121), 0.66 | 11x11 (121), 0.66 | none kept |
| saddle | 1.500e-3 | 7x7 (49), 0.83 | 7x7 (49), 0.46 | 7x7 (49), 0.83 | 7x7 (49), 0.83 | none kept |
| half-turn | 2.291e-4 | 4x19 (76), 0.34 | 19x4 (76), 0.42 | 4x19 (76), 0.34 | 18x4 (72), 0.44 | none kept |
| half-turn | 2.291e-3 | 4x9 (36), 0.78 | 9x4 (36), 0.64 | 4x9 (36), 0.78 | 4x9 (36), 0.78 | none kept |
| plate-hole | 1.494e-4 | 24x23 (552), 0.61 | 19x20 (380), 0.84 | 19x20 (380), 0.84 | 19x20 (380), 0.84 | VUUV |
| plate-hole | 1.494e-3 | 11x11 (121), 0.94 | 11x11 (121), 0.95 | 11x11 (121), 0.94 | 11x11 (121), 0.94 | none kept |
| L | 1.441e-4 | 19x18 (342), 0.70 | 20x19 (380), 1.00 | 13x20 (260), 0.88 | 13x20 (260), 0.96 | UVVU |
| L | 1.441e-3 | 10x11 (110), 0.72 | 16x20 (320), 0.79 | 10x11 (110), 0.72 | 9x12 (108), 1.00 | none kept |
| cap | 1.172e-4 | 15x10 (150), 0.62 | 13x18 (234), 0.69 | 11x13 (143), 0.84 | 15x10 (150), 0.62 | VUV (`SameWay`) |
| cap | 1.172e-3 | 7x5 (35), 0.58 | 6x7 (42), 1.00 | 5x5 (25), 1.00 | 7x5 (35), 0.58 | VUV (`SameWay`) |
| notched | 1.461e-4 | 22x23 (506), 0.78 | 26x27 (702), 0.74 | 19x15 (285), 0.46 | 22x16 (352), 0.86 | VUUV |
| notched | 1.461e-3 | 11x11 (121), 0.60 | 14x16 (224), 0.95 | 11x9 (99), 0.99 | 10x10 (100), 0.70 | VUUV |
| half-disc | 1.141e-4 | 12x12 (144), 0.50 | 18x16 (288), 0.37 | 12x12 (144), 0.50 | 12x12 (144), 0.50 | none kept |
| half-disc | 1.141e-3 | 7x7 (49), 0.58 | 12x10 (120), 0.46 | 7x7 (49), 0.58 | 7x7 (49), 0.58 | none kept |
| disc | 1.457e-4 | 14x15 (210), 0.75 | 16x17 (272), 0.43 | 12x15 (180), 0.55 | 12x15 (180), 0.55 | VUUV (`Loose`, `Loose`, `Loose`) |
| disc | 1.457e-3 | 7x7 (49), 0.68 | 7x7 (49), 0.89 | 7x7 (49), 0.68 | 7x7 (49), 0.68 | none kept |

- **`fit_found` against no guides**: of the 37 rows fitted both ways the net is smaller in 23, the same in 14 and larger
  in none; two faces refused without guides are fitted (the torus's L, the loft). Over the rows all four fit, 4508
  control points for 5580 (4678 with the two ends alone, before the steps between). None of its fits lies more than
  five tolerances from the true surface between the vertices.
- **What the steps between found**: the torus's L (240 for 378 on arcs at its own tolerance, 64 for 90), the six-sided
  piece (110 for 169), the notched square (285 for 323 in its own shape, 506 without guides), the cap (143 for 150, 25
  for 35) and a disc (180 for 210).
- **The walls on arcs alone** (no choosing): smaller in 15, the same in 11, larger in 11, the bad borders and the
  three-sided faces among the larger.
- **Edge lines add nothing on the whole** (4530 control points for 4508 without them): they pay on the skew blend and
  the loft, and cost on the four-sided faces, where a fit without them is then no longer made. Kept out of the default
  (`minor` 0).
- **Time**: the test's 44 rows take about four minutes, a fit with the guides found several times one without.

## 9. Not in this round

- The domain stays the parameters' box. A guided map turned skew in its box (section 8) would want the domain fitted
  to the region (a trimmed or a turned box); that is the next step if guides are to help on squares.
- A guide's level is no knot (but a break's): a guide lies on its iso-parameter line within the tolerance, between
  knot lines.
- No guide crossing itself or closing into a loop; no guide on a hole's border (a click there says so).
- A wall is within the domain's margin, not on its side (3.1); trimming the domain to the walls is not done.
- A wall round a corner, and a third wall of a three-sided face, are refused (3.1).
- Where two sheets of a surface's margin lie nearer each other than its seeds, the distance shown can still be to the
  farther one (2 of 180 random fits, both by hand): the fit is within its tolerance, the number shown too large.
- The pipeline and the command line take no guides.
- **A solid with a curvature break is not measured from its STEP.** Its edges where the patch meets other faces cross
  the jump; the cubic edge fit (brep.rs, `thinned`) cannot follow it, and they become polylines of 40 to 80 points,
  more pieces than the reader's integrals take (step/measure.rs, FACE_PANELS_MAX): its volume reads "not measured"
  though the solid is valid and its STEP passes the checks (`a_patch_with_a_curvature_break_is_a_solid`). An edge fit
  with a knot where it crosses a break would end it.
- A break whose curvature does not jump costs little in the table but can refuse a fit at a tight tolerance (the
  bump at four times its own); the page says so only through the refusal.

## 10. Risks

- **The cost on squares and of guides ending inside** (section 8): a user drawing curves may see the net grow. The
  rows say each curve's fate, and Undo takes a curve back.
- **Time**: a guided fit corrects up to thirty times (section 8.2), a few times as long as one without guides.
- **SolidCraft's copy of the core** (`mesh-fit`): `patch.rs` gains a module (`patch/guides.rs`) at the next copy.
