# Untessellator in the browser

A page of its own that paints a mesh with the core crate built for WebAssembly: open an STL (or OpenCTM) file (or the
sample bracket from the start screen) and it is painted at once, with the tolerances in the fields (empty: read from the
mesh, as the command line does); then look at the result coloured by group, type, deviation or face distance, and at
the fitted surfaces of the groups chosen.

    web/build.sh                          # builds web/wasm into web/pkg/untessellator_web.wasm
    python3 -m http.server -d web 8080    # then open http://localhost:8080

Models stay in the browser: nothing the page opens is sent anywhere. `index.html` carries a Content-Security-Policy
that lets the page's scripts connect to its own site only; `bundle.py` gives the one-file page a stricter one, with no
connection at all. A policy in a `<meta>` does not reach a worker loaded from a URL (that takes a response header, which
GitHub Pages cannot send), so the page fetches `worker.js` and starts it from a Blob, which inherits the policy; the
worker asks the page for its modules. The policy does not stop a script from taking the page to another address.

While working on the page, `web/dev.sh [port]` (default 8080) serves it and reloads the open page by itself on every
change: at once for the page's own files, after a quick rebuild of the module (`build.sh --dev`: no wasm-opt) for the
Rust (`crates/`, `web/wasm/`). A build that fails is shown in the terminal and the page is left as it was.

It must be served over HTTP: a worker and its module do not load from `file://`. build.sh fetches three.js (0.160)
once into `web/vendor/`, so the page loads nothing from elsewhere.

- `wasm/`: the `untessellator-web` crate (a workspace of its own), the core and export crates' painting behind a few
  functions exported by name with plain numbers, so the page needs no glue: `input(len)` (where to write the file),
  `paint(tol, face, flow)` (mm; 0: auto; `flow` the pipeline, below), and each output's pointer and length (`glb_*`,
  `report_*`, `info_*`). The steps are the command line's: the tolerances from the mesh's bends, the tolerance game,
  the painting, the measurements, the report (JSON) and the painted mesh (glTF binary, with each corner's deviation
  and face distances). A painting that succeeded is kept (its mesh and groups) for `solid(percent)`: the solid built
  from it as the command line's `--solid` builds it, the B-rep check giving up at most `percent` of the mesh's area (0
  to 100, as `--brep-check-budget`; another value, not a finite number in that range, is refused with an error, not
  clamped; `check_budget()` gives the default, `brep::CHECK_BUDGET` in percent, which the worker passes where the page
  sets none), its STEP text in `step_*` and the info (the solid's counts, the read-back
  summary, `blockers`: what makes the file no valid solid by the command line's verdict, `step::judge`, a line each,
  empty for a file to download, and `checks`: the checks' summary, null where not read back; the text is there with
  blockers too), and `found`: what the checks found, located (a kind each: `name`, `fails`, `warns`, `all` its count, `says`, and
  `at`, the largest 200, each with its `text`, point `p` and the solid's `faces` there; tangent edges and faces with no
  seam left out), with `foundFaces`: each of those faces' `group`, whether on a `surface`, and `edges` (as
  `solid_edges_*` numbers them); the STEP's name goes in through `input(len)`. Nothing is painted again for it. A solid of several bodies
  is painted body by body (`pipeline::Options::bodies`: each body at its own tolerances, by its own size; the report's
  `bodies` and each group's `body`, the info's `bodies` count, `bodies_*` each facet's body as a u32), and
  `paint_body(body, tol, face, flow)` paints one body of the painting kept anew, at tolerances of its own, the others
  kept as they are (refused, the painting kept stays). Its solid is each body's built on its own, at its own
  tolerance, in one STEP file (`pipeline::solid`; the solid's info: `apart`, and `whole`: why not), and a hand edit
  applied keeps the bodies (each body's regions painted of its own mesh). For the B-rep state, `solid()` also leaves
  what the solid is made of, and `faults()` judges the painting's borders against its surfaces; each buffer of
  little-endian records, let go with the painting kept:
  - `faults()` (`brep::conflicts_located`, no shell built, so an open mesh too; the info: the counts by the report's
    `borders` names, `misplacedBy` in mm): `fault_vertices_*` the border vertices not on both surfaces, 40 bytes each
    (u32 class: 0 near tangent, 1 off the intersection, 2 the surfaces do not meet; two u32 groups; where, three f32;
    where the two surfaces meet and how far, four f32, NaN but for class 1); `fault_corners_*` the corners not closing,
    32 bytes (where, three f32; u32 its groups' count; its first four groups, u32 each, u32::MAX past the count);
    `fault_pairs_*` the neighbours one surface holds whole, 12 bytes (two u32 groups; u32 flags: 1 of one kind, 2 held
    within the mesh's tolerance, 4 facing along too).
  - `solid()` built: `solid_edges_*` each edge drawn as segments, 32 bytes (its ends, six f32; u32 kind: 0 line, 1
    circle, 2 B-spline; u32 its edge); `solid_vertices_*` three f32 a vertex; `solid_facets_*` the faces left as
    facets, 44 bytes a triangle (nine f32; u32 0 a face on a surface demoted, 1 a facet with no trusted surface; u32 its
    demotion, or its face); `solid_demotions_*` 16 bytes a face demoted (where its neighbours' surfaces missed, three
    f32, NaN when not known; u32 its facet faces). The info adds `patchFaces` (faces on patches, among the faces on
    surfaces), `demotedFacets`, `demotions` (each face demoted, in the records' order: `group`, the painting's group
    it was, `kind`, its surface's, "patch" for a patch, "extrusion" for a linear extrusion, `facets`, and `reason`: "missed", its neighbours' surfaces
    missed it, or the kind of the defect for which the B-rep check gave it up), `vertices`, the
    volumes to compare: `meshVolume` (the mesh's, as the builder closed it) and `volume` (the solid's, read back; null
    where not measured), and `check`, what the B-rep check did (the solid is built as `--solid` builds it, checked:
    `pipeline::solid_checked`): `rounds`, `givenUp` the faces it gave up, `area` their share of the mesh's area,
    `ended` ("clean": the solid valid; "budget": the next face would pass the share it may give up; "nothing": no face
    blamed left to give up; "refused": a round refused), `kept` (what it did is in the solid: the faces given up, or the finer tolerance it states; false, the solid
    is the one first built, as unchecked) and `kinds` (the kinds of defects the faces kept given up were blamed for);
    `budget`, the share of the area it could give up, and `budgetDefault` (`brep::CHECK_BUDGET`), both in percent. The rounds are
    judged in memory, of bodies painted apart each body on its own; the finished solid's file is written, read back and
    judged once.
  - `solid()` refused: `defects_*` where the mesh is no solid (`brep::defects_located`), 40 bytes (u32 class: 0 an
    open edge, 1 an edge of more than two facets, 2 an edge two facets run the same way, 3 a facet lying on another, 4
    one lying on another the same way round; nine f32: an edge's ends and NaN, or a facet's corners); empty when the
    refusal is of another kind.
  - `gaps()` (`gap.rs`), after `solid()` built: where the solid's volume differs from the mesh's. `gap_facets_*` each
    facet's face of the solid on a surface (u32, an index into the info's `faces`; u32::MAX: the solid keeps it as a
    facet); `gap_vectors_*` for each facet with such a face, in the facets' order, the vectors from points of it to
    the nearest of the face's surface, four f32 a point (the vector, and its length signed: positive where the
    surface lies outside the material's facet): a plane's facet its three corners, a curved face's fifteen points
    (its sides each in four, row by row from the first corner); a patch's face as a curved one. The info: `faces`,
    each with its `group`, `kind` ("patch" for a patch),
    `curved`, `facets`, `area`, the volume it `added` to the mesh's and `removed` from it (negative; the surface's
    height over each facet along the facet's normal, integrated), its `worst` gap (signed) and `at` where, its `box`;
    `added` and `removed` in all. What the faces' borders add or take where they leave the mesh's edges is not in it.
  - The Edit state's editor (`edit.rs`; the page's `edit.js`, below): `edit_from_painting()` opens the painting kept
    (each group on a surface or a patch a region: its surface or patch, its tolerance, its facets; the rest unpainted),
    `edit_open(tol, face)` the input with nothing painted (the mesh at the flow's tolerances, as `manual_open`). Then
    each operation is one step to undo: `edit_bucket(facet)` (one NG walk over the unpainted facets, a new region, then the claims between it and the regions
    beside it as in a painting, patches excepted),
    `edit_brush(facet, x, y, z, radius, target)` while a stroke lasts (the facets whose centroids lie within the radius,
    reached across shared edges from the facet hit, painted into a region, a new one, or unpainted) and
    `edit_stroke_end(kind)` (each region changed fitted again as its kind from its surface, `fit_ng::refit_region_why`
    then the search `fit_region_why`, a refusal keeping the old surface; a new region fitted as the kind chosen,
    refused: the stroke undone; Auto: the kind the NG walk reads on the stroke's facets alone), `edit_remove(region)`,
    `edit_list(words)` (a buffer of u32 for the regions of an operation on several: `edit_merge(seed)`, those regions made one, fitted by Auto; `edit_remove_listed()`; `edit_retype_listed(kind, tol)`, each fitted as `kind`, the ones refused kept; each one step),
    `edit_retype(region, kind, seed, tol)` (a region made a patch fitted at `tol` mm, 0: its own; refused: why, nothing changed; the kinds 0 Auto, 1 plane to 5 torus, 6 a patch,
    7 a linear extrusion (RFC 0007), both of which Auto never chooses; a patch that gains or loses facets is fitted again as a patch, refused: its patch kept,
    and said), `edit_patch_space(facet)` (the space a patch would take round the facet, `patch::space`: reached across
    the mesh's edges, never a crease, a seam drawn or an edge of more than two facets, whoever holds its facets; nothing
    changed and no step: the answer's facets are the space's, `space` their count), `edit_patch(facet, tol)` (that space
    fitted as a patch at `tol` mm, 0, less or not a number the mesh's, a new region holding its facets with that
    tolerance its own, taken from the regions that held them, each fitted again as its kind, one left with none gone;
    the info's `patch`: `region`, `degree`, `net`, `worst` and `rms` in mm, `vertices`, `facets`, `tol`; refused: why,
    `refused` and `tol`, nothing changed. No patch is refused for its tolerance alone: where no net holds every vertex
    within it, the nearest fit is the region's patch, `worst` past `tol` and said so, a draft to mend with curves,
    seams, a finer net or a larger tolerance; and where the facets' border touches itself, or they are in more than
    one piece, the patch is fitted without the facets that make it so, which are unpainted in the same step (of
    `edit_patch`'s space: left as they were). Still refused: facets closed all round or round as a tube, a handle, an
    edge of three facets, a fit not solved), `edit_extrusion(facet, tol)` (the same, the space fitted as one linear
    extrusion, its direction found; a flat space refused), `edit_patch_step(region, finer)` (a patch region's net one step finer or coarser: fitted again at tolerances a
    step apart until the net has more or fewer control points, its own tolerance from then on what that net holds;
    one step to undo; no such net: why, nothing changed), `edit_patch_tol(region, tol)` (a patch region fitted again at `tol`, read as
    `edit_patch` reads it, with its guides, `tol` its own from then on, one step to undo; refused, at it already or no
    patch region: why, nothing changed; a patch region's own tolerance is what its refits use, a stroke's end, its
    guides set and a retype back to a patch, through undo and redo; applied, it is its group's tolerance, which the
    deviation's verdict, B-rep and the solid judge the patch by, and Edit opened again from that painting has it),
    `edit_guides(words)` and
    `edit_patch_guides(region)` (a patch region's U and V guides, RFC 0006: the buffer `edit_guides` gives, u32
    little-endian words: the curves' count, then for each its way (0 U, 1 V, plus 2 for a curve marked a curvature
    break: its level a double knot of the patch), its base edges' count b, its edges' count
    e, its b base edges as facet, facet, stop (1 a stop), its e edges as facet, facet, each edge the two facets it lies
    between; they replace the region's guides and it is fitted again with `patch::fit_guided` at its tolerance, one step
    to undo; the info's `patch` as `edit_patch`'s with `guides`; a malformed buffer an error; a region that is no patch:
    why, nothing changed; no patch fitted with them: why (the info's `unfitted`), and the curves are the region's all
    the same, none followed yet, its patch the one it had, one step. A region's info lists its `guides`: `way`, `jump`, `bases`, `edges` (their count),
    `use` and `why`, what its fit made of each. A stroke's end and a retype to a patch fit it again with them; applied,
    each group on a patch keeps them, for Edit opened again from that painting), `edit_patch_drawn(region)` (a patch
    region drawn as `patch(group)` draws a group's: the same info, `region` in place of `group`, and the same
    `patch_control_*`, `patch_grid_*`, `patch_lines_*`), `edit_clear()`, `edit_discard()`,
    `edit_undo()`, `edit_redo()`, `edit_remove_demoted()` (the faces the solid built last of the painting opened demoted
    to facets, `brep::Brep::demotions`, unpainted as the eraser unpaints them: each region that lost facets fitted
    again, one left with none gone; a face whose facets left the region that held them on opening, or whose region's
    surface changed since, is left and counted; refused with no solid built of that painting, or opened from the input;
    `solid()` keeps each demoted face's mesh facets from `Brep::facet_face`, until the next painting kept),
    `edit_paint_rest()` (the facets no region holds painted as a whole painting paints them, by the NG loop whatever the
    Pipeline select says, `painting::surfaces_ng_over`: its walks the bucket's, stopped at the seams drawn, and no
    region there refitted or a facet of it taken; each region the loop makes a new one at the loop's own tolerance for
    it; nothing unpainted: said, nothing changed; run to its end with no progress told and no cancel). Each answers
    the facets it changed (`edit_ptr`/`edit_len`: two u32 a facet, its number and its region now) and the info (the
    regions changed: kind, surface numbers, tolerance, facets, worst deviation; the counts; what it did). A patch
    region's `kind` is "patch" ("extrusion" for a linear extrusion, its `surface` with a `direction` too; it takes no
    layout; `edit_patch_step`, `edit_patch_tol`, `edit_patch_drawn` and `edit_patch_guides` take it as they do a patch, its V guides
    lines along the sweep that fix its direction, a U guide not followed), its `p` empty and its `surface` its `degree`, `net` and `domain`: the page cannot
    measure from it, so `edit_dist_*` gives, for every facet of each patch region the info lists (none for a brush's
    call: it changes no surface), 28 bytes: its number (u32) and the signed distances from the patch (mm) of its corners
    0, 1, 2 and the middles of its sides 0-1, 1-2, 2-0 (six f32, NaN where not found): Deviation colours by the
    corners', Face distance by all six (its twelve points: a, ab, ca, ab, b, bc, ca, bc, c, ab, bc, ca). `edit_apply()`
    makes the regions a painting (`painting::painted_with`, each patch region's facets a group on its patch; measured
    and judged as a painting is; its info's `edited` says how many regions changed and how many facets are unpainted),
    which replaces the painting kept, as `paint` leaves its outputs; `edit_close()` applies nothing. A manual region
    holds its facets within the mesh's tolerance, a patch within its own (the mesh's unless asked otherwise:
    `edit_patch`'s and `edit_stroke_end(kind, tol)`'s `tol`, a new patch's); one taken from the painting keeps its own.
    `edit_from_painting` and `edit_open` say the mesh's tolerance (`tol`).
  - `patch(group)` (`patches.rs`): a patch of the painting kept (`group` its id; refused: no such group, or no patch on
    it), its info (`degree`, `net`, `knots` in full and `breaks` their distinct values, `domain`, `grid`, `lines`,
    `facets`, `vertices`, `worst` and `rms` in mm, `tol`; `between`, how far it moves between its vertices fitted again
    with almost no smoothing, mm, and `unsure`, that by more than `patch::UNSURE` tolerances while its vertices are held:
    the page says so beside its numbers and in Edit's badge) and, little-endian: `patch_control_*` its control points
    (12 bytes, three f32; point (i, j), the i-th along u, at i x net[1] + j); `patch_grid_*` its points and unit
    normals over its domain (24 bytes, six f32; grid[0] values of u by grid[1] of v, evenly spaced, point (i, j) at i
    x grid[1] + j; eight steps a span each way, at most 128: 129 x 129 points); `patch_lines_*` its knot lines as
    segments (28 bytes: the ends, six f32; u32 0 a line of one u, running along v, 1 a line of one v).
- `worker.js`: runs the module off the page's thread (started from a Blob, its modules asked of the page), a fresh instance each painting; Cancel ends the worker, and the page is as before Paint (the painting shown
  before still kept: it is let go only once the next is painted). The
  worker that painted is kept, idle, while its painting is shown, for the painting's solid and its editing by hand (on
  the page's own thread when no worker could start); Edit from nothing starts one of its own, kept as the painter's
  once its edits are applied. It also paints one body of the painting anew on the instance kept (`kind: 'body'`, with
  `body`, `tol`, `face`, `flow`, `seams`; the answer a painting's, or `{ error, kept }`). So the module's memory of
  the last painting (the mesh and its groups) stays allocated until the next painting or file: the price of not
  painting again for the solid.
  While it paints, the module tells the page what it is doing (`env.tell`: each step as it begins and ends, how far
  a counted stage is), and the page shows the running step and the steps done, each with its time.
- `index.html`, `app.js`, `style.css`: the page: a bar on top (the name, the build its tooltip; Open, Save, Storage), under it the workflow's
  bar (**Steps**, below: Barriers, Paint, Edit, Check, Export STEP), whose Paint opens a panel with the tolerances, the
  pipeline (NG by default, or Classic) and one button that reads Paint, Repaint when the fields or the seams differ from the painting shown, Paint + debug in debug mode, or Cancel while it runs; STEP, the painting shown as a STEP solid, AP214, built on the
  first click and downloaded, again at once on the next, its summary in the status and in Details (the Solid row: the
  command line's `solid:` line, with what the B-rep check did: "the B-rep check gave up N faces, X% of the area" where
  it repaired the file, "the check gave up N faces, X% of the area, and did not repair the file: nothing kept" where
  it went back, with why: "the next face would pass the X% of the area it may give up" (the budget) or "no face blamed
  is left to give up"; nothing for a solid valid at once); a file that is no valid solid (the info's `blockers`), or
  one the B-rep check made valid by giving faces up (`check.kept`, `givenUp` > 0), is not downloaded at once: on every
  click a dialog (`stepAsk`) asks. No valid solid, it says why (and, where the check tried and kept nothing, that it
  did and why) and offers Download anyway (red, the errors' colour `--error`, a download warned against) or Cancel
  (the primary one); made valid, it says the file is a valid solid and what the check gave up to make it so (faces,
  share of the area, the kinds of defects found at them) and offers Download (the primary one) or Cancel. Both show
  the read-back summary and the checks folded, and a row "The B-rep check may give up at most [n] % of the area" with
  Build again (Enter in the field too): the solid built again with that budget (the page's one build, the cached solid
  replaced; the box busy meanwhile, its buttons and Esc doing nothing, the status counting the seconds). Valid with
  nothing given up, the file is saved at once and the box closes; else the box asks again of the new solid, in the
  form that fits it. A value that is not a number from 0 to 100 builds nothing: the field is marked and the box says
  why. The value set is the budget of every solid built after it (STEP, the B-rep state, Edit's Remove demoted faces),
  for other files too, remembered as the theme is (`localStorage`); the box shows the one the solid was built with.
  Esc, Cancel or a click beside it saves nothing; the status says the file is built and not saved, with the check's
  line; the theme), the status on a strip of its own under it, the
  side panel docked on the left (the view's name, its colour key, the group picked, the result, then Details: the
  tolerances used, outline, borders, neighbours, the steps) and the preview in the rest, with a bar over it. Before any
  file, a start card (Open, or the sample bracket, `pkg/SampleBracket.stl`: copied from `testdata/` by `build.sh`,
  inside the one-file page). A repaint keeps the camera and the group picked (picked again along the ray it was clicked
  on). A light and a dark theme (the system's, until one is chosen).
  - **Steps** (the bar under the top one; `steps.js`): the workflow, a step after the other, each a button with its state
    under it: **Barriers** (how many seams), **Paint** (how many groups; "seams changed" or "settings changed" when the
    painting shown was made before that, Paint then reading Repaint), **Edit** (edited, or edits not applied yet),
    **Check** (the B-rep state: not checked, valid solid, not valid, no solid; "out of date" when the painting
    changed since a solid was built), **Export STEP** (ready, not valid). The one to do next is underlined: Paint, then
    Check, then Edit where problems were found or Export where none were. One step is on at a
    time: another's button leaves it (Edit left applies its edits), and a painting that starts opens Paint's panel, its
    Cancel there. None is forced: a file opened is painted at
    once, and Export builds the solid itself where Check has not. The seams compared are those the painting was made
    with (`seamKey`; the classic pipeline reads none); an operation of Edit that reads the seams (the bucket, Paint the
    rest, Add patch) brings the painting up to them. A model restored counts its seams as used.
  - **Bodies** (the side panel, for a solid of several bodies, each painted on its own): a list, all the bodies or one
    of them. The body chosen is framed, the others dimmed, or hidden (Hide the other bodies), clicks pick its groups
    alone, and its own numbers are shown: its triangles, its size (its box's diagonal), its groups, its area on its
    surfaces, its deviation as lengths, its point tolerance. Paint this body paints it alone again at the point
    tolerance typed beside it (empty: read from the body; the face tolerance and the pipeline as in the Paint panel), the
    other bodies kept as they are (`paint_body`, on the instance that keeps the painting); Cancel meanwhile lets the
    painting kept go (it stays shown; the status says so). The summary under it is of all the bodies, each number of a body's own diagonal; the STEP and
    the B-rep state are always of all of them. Escape or Home frames the body chosen.
  - **Colour by** (the bar): Plain, Group, Type, Deviation, Face distance: one choice, kept across repaints and shared by
    the painting, Manual and the debugger; greyed in the experiments that have colours of their own.
  - **View** (the bar): Edges, the mesh's edges over the part, a button of three states, one press to the next: off,
    dark lines (for a light painting), light lines (for a dark one), its icon the lines as drawn; Points, each region's sparse cloud (`cloud.rs`, from `clouds_ptr`/`clouds_len`),
    coloured by region.
  - **Navigation** (the preview): a right drag orbits always, and a left drag wherever no tool takes it (the Edit
    state's Brush and erasers on the part; with Space held, the pointer over the view, no tool does), freely about the point of the part under the cursor (only what is
    drawn is picked: no body hidden, nothing the near plane cuts away; over empty space about the middle of what is
    shown, or zoomed in past that, about the point at the view's centre), the wheel zooms about that point, the middle button pans (the left too, with Shift or Ctrl, where no tool takes it; on a touch screen two fingers), the point grabbed staying under the cursor (over empty space, the one at the part's middle depth); Escape or Home frames
    the whole part again from where the camera is. The navigation cube (`navcube.js`), at the bottom left, turns with
    the camera and shows how the part lies (Z up: Front looks from -Y, Right from +X, Top from +Z; the axes X, Y, Z
    from its corner). Each face is a 3 x 3 grid: the middle is the face, the sides are edges, the corners are corners,
    26 views in all, each lit as a whole under the cursor and named in its tooltip ("Front and right"). A click turns
    the camera, in a short turn, to look along that view at the point it looks at, from as far; up is +Z, or for Top and
    Bottom the side axis nearest the camera's up. A drag on the cube orbits about that point; any press or wheel on
    the view ends a turn under way. The button beside it frames the part as a file opened. Drawn with CSS 3D over the
    canvas; hidden with no file open, in the debugger's view, and on a preview too narrow for it beside the others.
  - **Surfaces** (the bar, the painting's view only): a selection state of its own with a dashboard on the right of the
    preview. While it is on, a click adds a group to those chosen or takes it out (the group picked for its details is
    apart); each one's whole fitted surface is drawn half transparent over any colouring, and for each two the curve
    their surfaces meet in, as the core makes a solid's edge (`brep::meeting_on`): along the border the two share, or along
    points picked on the part. The module's `meet(tol, reach)` (`meet.rs`), in a worker of its own; for a
    pair with a patch or a linear extrusion in it, on the instance that keeps the painting. A patch chosen (a
    B-spline surface made with Edit's Add patch) is drawn whole from its grid over its domain (the module's
    `patch(group)`, asked of the instance that keeps the painting once a patch a painting), half transparent like the
    others, with two boxes, both on at first: **Control net** (its control points, joined along both ways) and **Knot
    lines** (where one polynomial piece meets the next: red those of one u, blue those of one v). For each patch chosen
    a block under them: its degrees, its net, each way's knots (the distinct values with their multiplicities, folded
    away past eight), its domain, its facets and vertices, their worst and RMS distance from it beside its tolerance.
    Leaving it hides them and keeps the choice; a
    new painting or Clear empties it.
  - **B-rep** (the steps' bar, **Check**; `brep.js`): what the solid is made of and where its making goes wrong, drawn
    over the part with a dashboard of its own under Surfaces' (both may be on). Enabled when the STEP button's painting
    is there; it stays on across paintings and fills itself again for each. Entering asks the worker that painted for
    the borders against the surfaces (`faults()`), then for the solid through the same build the STEP button uses (one
    build for both: a STEP click after it downloads at once, and the other way round). The dashboard: the
    verdict (valid solid, not a valid solid or no solid, with the read-back summary or why), then **Defects** apart from
    **Information**. The defects are errors (✕: the file is no valid solid with them, or the mesh is no solid) and
    warnings (⚠: borders off their surfaces, faces painted as two, faces left as facets, what a modeller may refuse),
    only those found, the kinds not found on one line. The information is what the solid is made of: its borders, edges
    and vertices, the volumes (the mesh's, the solid's, the solid's less the mesh's), what the checks only note. A row a
    class (a checkbox, its colour, its count, and ‹ k of n › to frame the camera on each, the worst first where
    measured): the border vertices off the intersection (a line to where the surfaces meet), those where the surfaces do
    not meet, the corners not closing, one face painted as two (the pair's border thick), the near-tangent vertices not
    judged; the solid's edges as lines, circles and B-splines (bright in front of the part, faint behind), its vertices,
    the faces demoted to facets (each named by its group, from the solid's `demotions`: a patch given up says so, "Patch
    3 became 576 facets"; one the B-rep check gave up names the defect, "given up by the B-rep check, left as 4
    facets: the STEP file's checks find vertices-coincide at it"; the solid's summary counts the faces on patches,
    names a patch given up, counts those the check gave up and says when it tried and kept nothing) and the facets
    with no surface; what the STEP file's checks find, a row a kind (orange what makes the file no valid solid, yellow
    a warning, grey what is only noted), the faces concerned outlined and named by their groups and the file's records; for a mesh that
    is no solid, its open edges, edges of more than two facets, edges two facets run
    the same way and facets lying on another. The faults' markers show through the part. A click on one says what it is
    under its row, with a button that chooses its groups in Surfaces and, for a defect, **Fix in Edit**: Edit entered
    with the regions of those groups selected and in view, what is wrong there said in its dashboard.
    Hidden in the experiments' views and the debugger. In one group with the volumes (**Volume**), **Show where it differs** (a checkbox, off at first): asked, `gaps()` measures the gap between each
    facet and the face of the solid it lies in, and the part is drawn by its facets alone (the painting is not drawn
    under it), a curved face's each in sixteen, every point moved toward its face's surface by its gap times a factor (a
    slider, ×1 on the solid's faces themselves; at first the factor that draws the gaps a fiftieth of the part's size)
    and coloured by the gap: orange where the face lies outside the facet (the solid adds volume there), blue where
    inside (it takes), by the gap's square root, pale where on it or where the solid keeps the facet. The dashboard says
    the volume between the facets and the faces (what lies outside the facets, what inside) and what is left of the
    delta (along the faces' borders), the colours' scale (all but the largest fiftieth of the gaps), the largest gap,
    and two rows to step through: the faces adding volume and those taking it, the most first, each framed with a ring
    at its largest gap. A click on the part says the face under the pointer (not while Surfaces is on: the click chooses
    a group there).
  - **Edit** (the steps' bar; `edit.js`): painting by hand, with a dashboard of its own under the others. Enabled
    once a file is open (not while a painting runs, in debug mode or in an experiment's view). With a painting shown it
    starts from it (each group on a surface or a patch a region, the facets of the groups with none unpainted), in the
    instance that keeps the painting; with only a file open it starts from nothing: the file opened in a new instance as
    Manual opens it (the Point and Face fields, else found as the flow finds them), which keeps the painting once
    applied. Entering leaves Surfaces and B-rep. The page draws one mesh of the input, each facet coloured as the bar's
    colouring asks (Plain, Group, Type, Deviation, Face distance, by each region's surface; a patch's by the distances
    the module gives, `edit_dist_*`, and in Type the report's colour for a patch), the facets an operation changed
    coloured again. Tools: **Select** (the mouse paints nothing: a drag orbits, a click on a region selects it and says what it is;
    with Shift or Ctrl the click adds the region to the selection or takes it out; a click off the regions, Escape or
    another tool selects none; the regions selected are shown over the part whatever the colouring: a light tint, and each one's outline in
    yellow edged black. A right click on a region not selected
    selects it alone, and its menu is the region's, as with any tool; on one of several selected the menu is theirs:
    their count, facets and worst deviation, **Merge into one region** (all their facets the region under the pointer,
    the others gone, fitted by Auto: the kind the NG walk reads on them from the facet under the pointer, held within
    the loosest of their tolerances; where no such surface holds them all it is said, the merge kept, to change its
    type or undo; `edit_merge`), **Change type of all** (each fitted as the kind chosen, as Change type fits one; the
    ones refused stay as they are, and are said; `edit_retype_listed`) and **Remove N regions** (Delete too;
    `edit_remove_listed`), each one step to undo; the region a merge leaves stays selected), **Bucket** (a click on an unpainted facet: one NG walk over the unpainted
    facets, its facets a new region; on a painted facet it says whose), **Brush** (a left drag on the part paints the
    facets under a ring drawn on the part, its radius set in pixels and the same on the screen at any zoom (zoom in to
    paint finer): those whose centroids lie within its radius of the point hit, reached from it
    across shared edges, so never the far side of a thin wall; pressed on a region it grows it, on unpainted facets or
    with Shift it starts a new one, of the kind chosen in the dashboard, or Auto: the kind the NG walk reads on the
    stroke's facets alone; it takes the facets other regions hold), **Eraser** (a left drag unpaints them), **Region
    eraser** (the eraser's red ring, but the region under its centre goes whole, as the menu's Remove region: on a
    click, and for each region the pointer crosses while dragged, one step to undo each; the ring's size does not
    count), **Add patch** (the pointer lights the space a patch would take: every facet reached from the one under it
    without crossing a crease, a seam drawn in Barriers or a painted region's border (from an unpainted facet over
    unpainted ones alone, from a painted one within its region), asked of the module (`edit_patch_space`) only once the
    pointer is on a facet outside the space lit, one request at a time; nothing lit off the part or while a click's
    patch is fitted. A click fits one B-spline surface to that space within the patch tolerance (`edit_patch`): a new
    region, "Patch N"; on a painted region it takes that region's facets, the region fitted again on those left, or
    gone with none; one step to undo. Refused (a space all round a tube, closed, with a handle, ...): why, nothing changed). Where no
    surface holds the space within the tolerance the patch is made all the same, as near as its net comes: a draft,
    coloured past the tolerance and said so, to mend in its Patch mode (curves, a finer net, a larger tolerance) or
    with seams; where the space's border touches itself the few facets that make it so are left out.
    The arrow in the button's corner opens a list, **Patch** or **Extrusion**: what the tool adds from then on (the button
    says **Add extrusion**; `edit_extrusion`, a linear extrusion fitted to the same space, a flat one refused).
    A new patch is fitted at the painting's tolerance; its resolution is steered in its Patch mode.
    Patch is a
    kind like the others: in the New region chooser (a brushed region fitted as a patch) and the menu's Change type; a
    patch that gains or loses facets is fitted again as a patch (a region whose border touches itself, or in more than
    one piece, as a patch of what is left without the facets that make it so, those unpainted). Once a stroke ends, each region that gained or lost
    facets is fitted again as its kind from its surface (refused: its surface kept, and said); a region left with none
    goes; a new region whose kind is refused undoes the stroke. A right click (no drag) on a region opens its menu: its
    name, facets and worst deviation; Change type (Plane to Torus, Patch, or Auto; refused: why, nothing changed) and
    Remove region. The ring's size: a logarithmic slider, `[` and `]` (greyed with a tool that has no ring).
    The seams drawn in Barriers are shown over the part, pink on a dark halo as there, in the Patch mode too: the lines
    the Bucket, Paint the rest and Add patch stop at. The box **Barriers** (on; there once a seam is drawn) hides them.
    Every tool and action button carries an icon (`ICONS` in `lines.js`; Barriers' and the menus' too), the tools three
    to a row. **Remove demoted faces** (over Clear all; with
    the painting's solid known, its count in brackets) unpaints the faces the solid demoted to facets, B-rep's row
    "faces demoted to facets", to be painted again with Bucket or Brush: each region that loses facets is fitted again,
    one left with none goes; a face whose region was changed since entering Edit is left, and said. Not built yet, the
    click builds the solid first (the one build STEP and B-rep share; the Edit state busy meanwhile); disabled, the
    reason in its tooltip, when painting from nothing, when the mesh is no solid, or when the solid demoted no face.
    **Paint the rest** (beside it) paints the facets no region holds as the bar's Paint paints a part, the regions
    there kept as they are (none fitted again, no facet of theirs taken): the NG loop over the unpainted facets, its
    walks the Bucket's, stopped at the seams drawn, whatever the Pipeline select says (`edit_paint_rest`); the Edit
    state busy meanwhile, as long as a painting of those facets takes, with no progress and no cancel; disabled with
    nothing unpainted. Undo and redo (Ctrl+Z, Ctrl+Shift+Z, the buttons): a stroke, a fill, a patch, a removal, a
    retype, a merge, a removal or a retype of several, Clear all, Discard edits, Remove demoted faces and Paint the rest are a step each. **Edit patch** (a patch
    region's menu): the Patch mode, its dashboard in Edit's place, "Patch N": **Add U curve** and **Add V curve**, each
    a click on an edge inside the patch (or on its border: a wall, below), tracked both ways as Barriers tracks a seam (the same clicks, base edges, stop
    flags and menu, `lines.js`) on the patch's facets alone, so it stops at the patch's border; a U curve is to be a
    line of one v of the surface, a V curve one of one u (RFC 0006), drawn blue and red as those knot lines are, grey
    one the fit did not follow, its row saying why. The right-click menu is Barriers' (Apply and Cancel for the curve
    tracked, then what is under the pointer; **New U curve from this edge** and **New V curve from this edge** on an
    edge on no curve, **Add U curve** and **Add V curve** with nothing tracked; a Cancel that puts a curve back fits
    the patch again, one step). **Fit curve through vertices** (and back, **Track edges**), as in Barriers: the next curve
    is a smooth one through the vertices clicked, over the facets, where no edges run along it (`curve.js`, RFC 0008);
    its tolerance the patch's own unless one is typed. A curve's menu also has **Curvature breaks here** (and
    back, **Smooth here**): the surface's curvature may jump across that curve, as where a flat runs tangent into a
    fillet, and the fit gives its level a double knot (the patch C1 there); such a curve is edged white, its row says
    "a curvature break". A click on an edge of the patch's outer border makes that **wall** the curve, and a right click on it (or just beside
    it) has **Set border as U guide** and **Set border as V guide**, whatever the next curve is to be (on a wall: the
    other way): from corner to
    corner (where the border turns 30 degrees or more), or, on a border with fewer than two corners, to where the face
    beside it changes; not on a hole's border, not round a corner, and with no curvature break. **Automatic layout**
    (on): off, the border's corners are not found and nothing turns the patch but its curves (`edit_patch_auto`), one
    step to undo; kept with the patch as its curves are. Each change sends the curves to the module (`edit_patch_guides`,
    one at a time), which fits the patch again: one step of Edit's to undo, the curves drawn again from what the module
    keeps after an undo or a redo. **Resolution**: **−** and **+** fit the patch again with the next net that has fewer or more control
    points (`edit_patch_step`: its tolerance is found, not asked, what that net holds the vertices within), one step
    of Edit's to undo; no such net (the coarsest a cubic has, or none the facets hold), nothing changes and why is said.
    The badge beside them says how far the vertices lie from the patch against the painting's tolerance (`lines.js`,
    `fitShade`): green within it, blue more than twice finer than it asks, yellow through orange to red past it (red
    at four times it and beyond). **Reset** fits it again at the painting's tolerance (`edit_patch_tol`). The boxes **Surface**, **Control net** and **Knot lines** draw the patch over the part as Surfaces draws
    one (`edit_patch_drawn`), with its numbers (its tolerance the patch's own); **Done** or Escape (after letting go
    of Add, then of the curve chosen) goes back to Edit. **Edit extrusion** (a linear extrusion's menu) is
    the same mode without U curves and the automatic layout, its V curves called sweep lines: **Add sweep line** tracks one
    from an edge along the sweep, and the extrusion's direction is then the line's; its border set as a V guide is such a line, as a U guide an end cut
    square to the sweep, to which the direction is then square (a slanted one is not followed, its row saying why); **Curvature breaks here** as a curve's. Navigation while editing: a right drag orbits, the middle button pans and the
    wheel zooms as ever; a left drag orbits too, but pressed on the part with the Brush or an eraser it paints (unless
    Space or Alt is held: then it orbits, the ring hidden, and no click changes anything). Leaving (its ×, ← Back, Surfaces, B-rep or STEP) applies the
    edits: the painting edited becomes the painting shown and kept, as a painting does (its summary says how many
    regions changed and how many facets are unpainted), and Surfaces, B-rep and STEP take it, the solid built before
    dropped; left with no change, nothing is replaced. Paint on a painting edited by hand asks first.
  - **Barriers** (the steps' bar; `barriers.js`): border lines drawn by hand, with a dashboard of its own.
    Enabled once a file is open and its part shown (before the painting too); entering leaves Surfaces, B-rep and Edit.
    Entering reads the mesh once a file (the status strip says so, then its edges, its creases and the time): its
    facets' corners welded into vertices, its edges and their folds. A crease is an edge folding 30° or more, or one
    without exactly two facets: the painter sees those, and they are drawn, fixed (the Creases box hides them). A seam
    line is a border the painter cannot see, where two surfaces meet smoothly: a chain of mesh edges. **Add seam**,
    then a click on an edge of the mesh (the pointer lights the edge a click takes: the side of the facet under it
    nearest it; a crease is refused). Add seam stays pressed, to draw seams one after the other: the right-click
    menu's **Apply** (below) ends the seam being drawn and the next click begins another, its **Cancel** drops that
    seam, or with no seam begun lets Add seam go, as Escape, Done or the button again do at any time (the seam drawn
    is kept). That edge is the seam's first base edge, and
    the line is tracked from it both ways, a vertex at a time: a curve (a straight line or a circle) fitted to
    the line's last vertices and extended, the edge ending nearest it taken, near ties to the edge folding most like
    the line (but a line or circle its vertices have shown, with just one edge on it, goes on along that edge, however it folds). A base edge alone says nothing of the curve: the two edges either side of it that lie with it on one
    line or circle are taken at once when just one pair does, and of the two ends the one with the straighter way on
    is tracked first, the other then fitted to its vertices. Otherwise a first step knows no curve: of the edges within
    its wider limit, each is followed a few edges ahead and the one whose way makes with the base edge a curve of
    fewest harmonics (a straight line none, a circle, an ellipse or a helix one, a curve two surfaces meet in two or
    three) is taken when one clearly does, or the one whose harmonics are clearly the lowest (a slow curve, however large,
    over a small quick wiggle); else the nearest, as before. The curve may change at a vertex with its tangent kept (a line into an arc, an arc into a line or into
    another arc), whatever the lengths of the edges either side: an edge anywhere between the curve's tangent and its
    own chord continues it, and one vertex past the change the new arc is the circle with the old piece's tangent
    through it. Each end stops where the edges, alike until
    there, are suddenly several times longer or shorter (another border's, most often: its row says "edge length changes", and a click past
    it goes on; seen just past a base edge too, by the edges on its other side; a short edge or two in between, or left over at a
    crease, are the same border's), at a crease, at a vertex of its own line (met itself; its other end: a loop), where no
    edge continues the curve, or where two do alike; its row and the dashboard say which. Another seam stops nothing:
    lines cross and may share edges. One seam is active at a time (yellow, its base edges white over it), the others
    drawn quieter without theirs: the seam Add seam is drawing, a row, or a click on a line when none is active makes
    it so; **Done**, Escape or (Add seam not pressed) a click beside the part, none. A click on one of the active
    seam's base edges again takes that one away; its only one: the seam goes (Add seam stays pressed). A click on the part adds the edge there to the active seam's
    base edges, placed where it lies along the line (past an end: the new first or last one; beside the middle:
    between the two it lies between); the line runs along each of its base edges, that very edge and not one beside
    it, in order, from one to the next as the line tracked from either alone runs (so a click on the line or past its end leaves
    what was drawn as it was), or where that does not come to the other, routed over the edges from the end of one to the start of
    the next (shortest, turning least, folding like the line, never across a crease or itself), and is tracked on past the outer ones only. A click never
    makes another seam active while one is. A right click (no drag; a right drag orbits) changes nothing by itself: it
    opens a menu at the pointer, and the edge it is on stays lit while it is open. First, side by side, for the seam
    being tracked: **Apply** (the seam is done and kept: while Add seam is pressed the next click begins another,
    else no seam is active) and **Cancel** (a seam being drawn goes whole; one made active from its row, its line or
    the menu is put back as it was then, its base edges and stops, one step to undo; with nothing of it changed it is
    only let go; with Add seam pressed and no seam begun, Add seam is let go). Then what can be done with what is
    under the pointer: on a base edge of the active seam, **Stop here** (its first or last one only: that end stops
    with it, untracked; a stop between two others does nothing, and the row says so if one is left there) or **Remove
    stop**, **Remove base edge** (a line left with none goes), **Remove seam**; on another edge of its line, **Add
    stop here** (on a tracked end), **Add base edge here**, Remove seam; on a seam that is not active, **Make active**
    (the active one, if any, done and kept) and Remove seam; on an edge of the mesh on no seam (the side of the facet
    under the pointer nearest it), **Add base edge to** the active seam (as a click there) and **New seam from this
    edge** (a crease: said on the button, which does nothing); with nothing tracked, **Add seam** too. A button that
    cannot act is grey and says why. A press anywhere else closes the menu and takes no edge; a step of the history
    closes it too. Escape closes the menu, cancels
    Add seam, lets the active seam go, and with nothing left frames the part as ever. Undo and redo (Ctrl+Z,
    Ctrl+Shift+Z, the buttons) step through every change; Delete removes the active seam; Clear all asks first. The
    lines are kept while the file stays open (leaving the state, a repaint) and dropped with another file.
    **Suggest seams** (experimental) looks for borders where surfaces meet smoothly and offers them: green the sure ones,
    violet those with an end joined to a border near by, on the part and in a list, the longest first. A suggestion is no
    barrier and is not kept with the file. A click on one (on the part with no seam active, its row or its ✓) takes it: it is then a
    seam like one drawn, over the same edges, one step for Undo; **Take … sure** takes all the green ones, ✕ drops one,
    **Drop all** the rest. One your seams run along is offered no more. It misses borders, those most where the surface
    bends alike on both sides, and some it offers are none: look them over. The button cancels while it looks. The
    worker says where fronts spreading from every facet were stopped (the module's `fronts()`; the Waves view shows such fronts), and
    `track.js` follows the lines from there, a slice at a time on the page's own thread.
    The seams are barriers to the NG pipeline: no walk of it steps across a seam's edge (the core's
    `painting::Barriers`), so a region ends at a seam that runs from one border of its face to another, or closes on
    itself; round the end of a seam that stops short a walk still goes. **Paint** sends the seams drawn with the file
    (the status says how many edges were kept as barriers, the steps' 4.3 too), the debugger's recording likewise, and
    the Edit state's **bucket** stops at them; a brush stroke is one region whatever seams cross it, the Manual
    pipeline's walks read none, and the classic pipeline reads none (the status says so). Seams drawn or changed after
    a painting take effect with the next Paint or bucket fill. The module takes them as pairs of facets, one pair an
    edge (`seams(count)`, a buffer of two u32 each; `window.untessellatorBarriers.pairs()` gives them). A facet's number
    is its place in the preview, which leaves out the facets a file repeats (`once` in `seam.js`) as the core does, and
    the status says how many;
    `window.untessellatorBarriers.edges()` gives the creases and the seams as mesh edges, each its facets and their
    sides.
- `brep.js`: the B-rep state (above), a module app.js imports (in the one-file page, through its import map);
  `brepdraw.js`, the drawing it shares with the solid from the surfaces (below): the module's records read, the
  markers, the camera framed on an item, the volume view.
- `surfsolid.js`: the solid from the surfaces (below), imported alike.
- `edit.js`: the Edit state (above), imported alike; it also holds the per-facet colouring Manual uses.
- `navcube.js`: the navigation cube (above), imported alike.
- `barriers.js`: the Barriers state (above), imported alike; `seam.js`, the mesh read into vertices, edges and folds
  and the seam lines tracked and routed on it: no page and no three.js, so Node imports it too (app.js hands it to
  barriers.js). `track.js`: the seam lines found, not drawn (those Barriers suggests), on seam.js, no page in it
  either (`track.test.mjs`). `lines.js`: the line tools Barriers and Edit's Patch mode share (the lines' model, their base edges
  and stops, the right click's menu (`menuPlan`: what it holds; its Apply and Cancel), the pointer, the drawing, over the caller's state, words and looks), and a patch's facets read
  alone and its curves to the module's words and back; no imports (three.js and seam.js handed to it), so Node tests
  it (`lines.test.mjs`, in the gate).
- `curve.js`: curves fitted through vertices of the mesh where no line of edges runs along a border, and the facets each
  parts, or the edges it crosses, as a patch's guide (RFC 0008); no imports, tested in the gate (`curve.test.mjs`). Barriers and the Patch mode draw them: a right click, **Fit curve
  through vertices**, then clicks on vertices; **Track edges** switches back.
- `steps.js`: what the workflow's steps say and which is next (above), from the page's state; no imports, tested in the
  gate (`steps.test.mjs`).
- `hints.js`: the pointer held on a button for two seconds opens a card: what the button does, when to use it and,
  where it is disabled, why (a finger held on it does too, and lifting it then does not press it). The browser's own
  tooltip of that button is held back meanwhile. The texts are the table `HINTS`; `hints.test.mjs` (in the gate) fails
  for a button without one.
- `shapes.js`: Generate's dialog (below). No imports; what it keeps, asks and names is tested by Node
  (`shapes.test.mjs`, in the gate).
- `store.js`: the models edited, kept on the user's computer; nothing is sent anywhere. No imports, no page, so Node
  tests it (`store.test.mjs`, in the gate).
  - **In the browser** (IndexedDB): every model edited, each its mesh file, its painting and its seams, saved a
    second after each change (Edit's operations as they are made, not only once applied; "kept" beside the file's
    name). A part only opened and painted is not kept. The **Storage** button's panel lists the models kept (what
    each holds, its size, when and by which version it was saved), each to **Restore** or **Delete**; the page opens it
    by itself as it starts when there are any. The model open, once deleted there, is kept anew with its next edit. A file opened anew, or a `.untess` one, is a model of its own once edited, beside
    the others. Undo's steps, the solid and the camera are not kept. Two tabs with the same model: the
    one whose save is no more the last stops, and says so.
  - **In a file**: **Save** makes a `.untess` file of the same records, opened as an STL is (Open…, or dropped).
  - **Across versions**: every release on GitHub Pages shares the storage (one origin; the one-file page and a local
    server have their own). The painting is kept as what it is (each region's surface and tolerance, each facet's
    region), so it is made again as it was, nothing fitted anew. Each record has a format of its own; one a version
    does not know is not read, never removed by editing the same model, and said in the status with the version that
    wrote it. The rules are at the head of `store.js`, the painting's bytes at the head of `web/wasm/src/edit/save.rs`:
    **a format that was released never changes**. A new one gets the next number, its reader beside the old ones, a
    file of it in `web/wasm/testdata/` (the ignored test `writes_the_saved_painting`) and a test that opens it; it is
    written only for a painting the older formats cannot hold. The module's calls: `save()`, `saved(len)`, `restore()`.
- `debugger.js`: the step-by-step debugger (debug mode, below), loaded only when it is used; the one-file page has none.
- Experimental features: a bar of their own under the top bar, shown with the flask button (remembered). Each shows
  its result in a view of its own (the painting hidden, not lost) and the side panel, named on the bar over the preview;
  its button again, or ← Back beside the name, goes back. Their messages go to the status strip.
  - **Generate**: a mesh made from numbers and opened as a file is, so that everything the page does with a file works on
    it. No file need be open. The shapes are the tests' own (`crates/untessellator-shapes`): primitives, a gridded box,
    faces joined tangent or at a crease, and the freeform faces patches are tested on (`faces.rs`): blends, pieces of a
    torus and an ellipsoid, ruled and swept faces, a bump, strips. A freeform face has a thickness: over 0 it is the top of
    a closed plate, its border a crease all round, so Edit's Add patch takes exactly the face; at 0 it is the face
    alone. The hole in the piece of an ellipsoid may be moved off its middle, over its border too, where it is a bite of
    a side or a corner; one that would cut the piece apart is refused. Any may then have its edges split (on the chord), its diagonals flipped, its
    corners moved by noise, its facets shuffled (each drawn from the seed), and be scaled, turned, rotated about x, y and z in turn (through the origin) and moved. Most are open
    surfaces, for the painting rather than a solid; the boxes, the plates, the whole torus and the whole sphere are closed. The file is named
    by the shape and the numbers that are not its defaults; the numbers last used are remembered (`localStorage`). The
    dialog lists the shapes (basic primitives, primitives joined, curved faces, each under its heading), the parameters of the one chosen and a preview side by side; the preview is made anew by the
    module at each change (the newest only, where they come faster), and is the very file Open opens. Numbers that make
    no shape are said, the last preview dimmed. Copy parameters puts the shape and all its numbers, by their ids in the
    catalogue, in the clipboard as a line of JSON (`{"shape", "params", "changes"}`). It is built from the module's catalogue: `shapes()` (the info, JSON), then `generate(shape)`, the shape's place in
    it, its numbers in the input as little-endian f64 (its parameters', then the changes'): `stl_ptr`/`stl_len`, a binary
    STL (float32, so it may differ from a test's mesh by a rounding), or an error the dialog shows.
  - **Planes (PD)**: the plane detection alone (`plane_detection.rs`), no painting, as the CI's plane check runs it:
    at the point tolerance given, else the bends'. Each plane found its own colour, the facets on none grey; the
    panel lists the planes, largest first, with their normals and facets, and the time. The module's `planes(tol)`
    (each facet's plane in `planes_ptr`/`planes_len`, a u32 each). An STL only for now.
  - **Likeness**: how alike each two facets side by side are (`similarity.rs`, 0 unlike to 1 the same, as the walks read
    it), over the whole part, no painting: each facet split in three from its centre, each third coloured by the
    likeness across its side. The module's `likeness()` (three f32 a facet in `likeness_ptr`/`likeness_len`).
  - **Likeness borders**: the NG pipeline's first stage alone (`painting::likeness`, the same call): the facets
    joined where more than 0.5 alike, each group filled by the average likeness of its facets side by side x their number / the roughness of its longest closed perimeter
    (the turning beyond one full turn, degrees a corner, at least 1): green the part's highest, red 0, on a logarithmic scale.
  - **Borders**: the mesh as read before any painting (`borders.rs`): the
    chains of edges each continuing the one before, cut where the bend crosses 30° (past it a crease), drawn over the mesh in the colour of their class (crease red, tangent
    join blue, undecided orange, inside a face grey, all opaque); switches to hide the chains inside faces and to show only the
    chains of three edges or more; a click picks the nearest chain shown, and the panel gives its class, edges, length,
    whether it closes, and its three bends (across, left, right, each side with how far it may differ and agree); a key with
    each class's chains and length. Painting is neither run nor changed. The module's `borders()` (`border_lines_ptr`/
    `border_lines_len`: six f32 an edge, the chains' edges one chain's after the other; `border_chains_ptr`/
    `border_chains_len`: nine f32 a chain).
  - **Waves**: the mesh's borders read by fronts (`waves.rs`, experimental; no flow uses it): a short front spreads from
    every facet, carrying the curvature it has met, and stops where the surface no longer bends as it did. Each edge in
    the colour of its class (crease past 30° red, fronts stopped blue, untold orange, fronts pass grey, hidden unless
    asked for); a click picks the nearest edge shown, and the panel gives its bend, how many of the fronts from either
    side were stopped, the angle the two sides' curvatures leave unexplained and its score; a key with each class's edges
    and length. Painting is neither run nor changed. The module's `waves()` (`wave_edges_ptr`/`wave_edges_len`: fifteen
    f32 an edge).
  - **Regions**: the regions between the mesh's borders, read before any painting by merging groups of facets
    (`merged.rs`, experimental; no flow uses it): each region in its own colour, its borders over it (creases past 30°
    black, borders at or under it magenta, creases ending inside a region yellow); a click picks the region under the
    point, and the panel gives its facets and area and, for each neighbour, the junction's length, bend, turning,
    pattern and likeness and which part of the rule decided it; a key with the regions and the length of each kind.
    The module's `regions()` (`region_owner_ptr`/`region_owner_len`: a u32 a facet; `region_stats_ptr`/
    `region_stats_len`: two f32 a region, its facets and area; `region_lines_ptr`/`region_lines_len`: seven f32 an
    edge drawn, its ends and its kind).
  - **Manual**: painting by hand (`manual.rs`): the mesh opened once (`manual_open(tol, face)`: its tolerances found as
    the flow finds them), then each facet clicked explored from (`manual_explore(facet, explorer, record)`: one walk,
    Classic or NG as chosen in the Paint panel), its facets a region of their own, left to the walks after it.
    After an NG walk facets on its border go to the region beside them they are clearly cut from, as in the painting
    (`painting::claims`; the info's `claimed`), those beside it not painted yet among them where a walk from them gives
    too few facets to tell a surface; but not once a walk that may overlap was made.
    `manual_reset()` starts again. With debug mode each walk is recorded, listed, and can be played back in the debugger.
  - **Solid from surfaces** (experimental, RFC 0006; `surfsolid.js`): the painting kept built into a solid from its
    groups' surfaces alone (`brep::build_from_surfaces`), the mesh read only as each face's points, so a mesh that is
    no solid (holes, facets given twice or turned over, T-junctions) is built all the same. Enabled once a painting is
    kept, as B-rep is; entering leaves Surfaces, B-rep and Barriers. Its view: the part's facets in the painting's
    colours, faded; the solid's edges by kind in B-rep's colours; those away from the mesh past their tolerance
    (times the slider's factor, x0.1 to x10) thick, their farthest point dotted; the corners away ringed; tangent
    edges and the corners placed by the points (their surfaces near tangent) grey; refused, where. The dashboard, on
    the right as B-rep's (`surfPanel`): the solid (read back, faces, edges by kind and by how their curve was found,
    corners, the checks, **Download STEP** as `<name>-surfaces.step`, asking first when it is no valid solid), the
    volumes (the mesh's, or the facets' as given when the mesh is no solid; the solid's; the delta; the mesh build's
    where the STEP button built it), the tolerance against the gaps between the facets and the faces (max added, max
    removed, the faces past it each way), the intersections by class with ‹ k of n ›, and B-rep's volume view on this
    solid. A click on a marker says what it is, with a button choosing its groups in Surfaces. The module's
    `surfaces_solid()` (the STEP text in `surf_step_*`; `surf_edges_*`, 32 bytes a segment as `solid_edges_*`;
    `surf_edge_info_*`, 40 bytes an edge: its kind, its two faces' groups, its away and where, its tolerance, the
    angle of its surfaces, how its curve was found; `surf_vertices_*`, 28 bytes a vertex: where, its away, its
    tolerance, its conditioning, its faces' count) and `surfaces_gaps()`
    (`surf_gap_*`, as `gaps()`), built once a painting kept; the worker's `surfacesSolid` and `surfacesGaps`.
  - **Debug mode** (a switch, served pages only): Paint (reading Paint + debug; opening a file then paints nothing)
    records the painting decision by decision and plays it back
    in `debugger.js`, on the mesh with a timeline. It runs the debug module, `pkg/untessellator_web_debug.wasm` (the
    crate's `steps` feature, `debug.rs`, built by `build.sh` beside the other): `steps(tol, face, flow, from, to, sample,
    most)`, the events in `steps_ptr`/`steps_len` (40 bytes each), their facet lists and the clock's readings, and the
    info with the names the events are read by (codes, kinds, refusals, the hypotheses' changes).
  - **regions overlap** (a switch, NG only, painting and manual): the NG walks may take the facets other regions hold
    (`ExplorerNg::overlap`). It goes to the module in `flow`: 0 Classic, 1 NG, 2 NG overlapping.

The painting runs on one thread, as the CLI's does; WebAssembly makes it somewhat slower.

## GitHub Pages

`.github/workflows/pages.yml` serves the page of every release that has one, and master's: the latest release's at
`https://<owner>.github.io/untessellator-rs/`, each release's under its tag (`/v0.6.0/`),
master's under `/master/`. It runs on each push to master that changes what the page is
built from, on each release published (which starts it by hand, as below: a deploy by the release's own run is reported
done but not served when master deployed the same commit before, actions/deploy-pages#383), or by hand (Actions > Pages >
Run workflow). It ends once the site serves what it built, and fails when it does not. Once, in the repository's Settings > Pages, set Source to
"GitHub Actions". A picker beside the title goes from one release's page to another's; the part open is not carried
over (it asks first), but a model edited is kept in the browser, and any release that has the storage opens it (above). In `web/versions/`:

- `sites.sh` gathers the releases' pages. A release's page (`web/site.sh`: the page, its module, three.js and the
  one-file page `untessellator.html`) is built once, from its tag, and kept as the release's asset
  `site-<tag>.tar.gz`; to have it built again, delete the asset and run the workflow by hand. A release from before
  `web/` has no page and is passed over.
- `assemble.py` lays them out as one site (a deploy replaces it whole), with `versions.json`, the list of releases,
  and the picker's script tag in every page, so that a page released before the picker has it too. A browser keeps each
  file for some minutes by itself, so after a deploy it could run a new page on an old script: the root's page loads its
  files from the latest release's folder, and master's from one named by its build, whose files never change.
- `versions.js` is the picker, one copy at the site's root.
- `offline.js` is the site's service worker, beside it: a page opened online once is kept whole in the browser and
  opens without a network (the picker then lists the releases kept). `offline.json`, written by `assemble.py`, says the
  files of each page and their hashes: a page is kept complete and checked or not at all, and never runs on files of
  two builds. `offline.test.mjs` tests it (in the gate). To take it off the site, serve no `offline.json`: each browser
  then removes it. Only the site has it, not `web/dev.sh` nor a local server.

`web/site.sh [folder]` builds one page's site locally (default `web/site/`), without the picker.

The page says beside its title whose build it is; the title's tooltip adds the version, the commit, the dates:

- **a release's**, on GitHub Pages: its tag, `v0.6.0`;
- **master's**, on GitHub Pages: `master · 9d05028`;
- **a local one** (`web/build.sh`, `web/dev.sh`, `web/site.sh`): `local · 9d05028`, with `+changes` when tracked files
  had uncommitted changes (under `web/dev.sh` as it is at each load).

On GitHub Pages the picker stands there instead, naming the same. `web/build_info.py` writes it to `pkg/build.json`
(the one-file page carries it inside): `UNTESSELLATOR_KIND` and `UNTESSELLATOR_TAG`, set by `sites.sh`, else a local
build and the tag on the commit.
