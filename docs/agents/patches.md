# Patches and extrusions in detail

Read before changing `patch/`, `nurbs.rs` or what uses them. The rules that always apply are in `AGENTS.md`.

## Patches: B-spline faces made by hand

A face that is none of the five kinds can be painted by hand as a patch (RFC 0005; the page's Edit, Add patch). By default
no pipeline makes one; asked to (`Options::patches`, `--patches`), the NG pipeline reads them from the facets before it
paints (`painting/patches_ng.rs`, RFC 0005, section 13), and fits each with `patch::held` and `patch::fit_within`.
- `nurbs.rs`: `Nurbs`, a clamped, non-rational tensor-product B-spline surface (degree 3 x 3 as fitted), made only
  from numbers `formed` accepts (`Nurbs::new`), its fields private. Its point, derivatives, normal; `nearest` (Newton
  from a start given or from its seeds, a grid made with it; bounded, so it needs no watch), hence `distance` and
  `normal` shaped as `Surface`'s; past its domain it goes on as its end spans do, a twentieth of the domain's width.
  Its iso-lines, grid and knot lines (`breaks`) to draw. The B-spline basis (`basis`, `eval`) lives here; `brep.rs`
  uses it.
- `patch.rs`: `space` (the facets reached from one without crossing a barrier, a crease of the core's crease angle or
  an edge of other than two facets) and `fit` (the region's vertices given parameters by Floater's mean-value map
  onto a convex polygon, then least squares with a small fairing term, spans halved where a vertex lies past the
  tolerance until every vertex is held: the coarsest net; three rounds of parameter correction; its net's lines
  straightened within the surface where that costs no accuracy, `patch/even.rs`; its normal turned the way the facets
  face). A hole is closed for the map by a vertex at its middle
  (one that does not see the whole outline: by triangles between the hole's vertices, `patch/fill.rs`), so its border's vertices have
  neighbours all round (a flat face with holes is a plane in its parameters). Refused with a reason (`Refused::why`):
  empty, apart, closed, round as a tube, tangled, unsolved, past the net's cap.
- The `_near` fits (`fit_found_near`, `fit_guided_near`, `fit_drawn_near`): where the fit is refused as loose, the
  nearest one instead (the finest net reached, every guide the map lays followed), its `worst` past the tolerance: a
  draft for a person to mend, which the page's Edit makes of every patch. `patch/pinch.rs`: `unpinched`, a region's
  facets without those that make its border touch itself (at a vertex whose facets are in several runs the largest
  run kept, then the largest piece), for a region painted by hand that `fit` refuses as tangled or apart.
- `patch/guides.rs`: `fit_guided`, the same fit with guides (RFC 0006): lines drawn on the facets, each to be a line of
  one v (U) or one u (V). The map turned to their chords, the border laid so a guide across has its ends at one
  level, its vertices one unknown in the coordinate it holds; through the fit each held on its iso-parameter line,
  a span cut at its level where one lies inside it. A guide that cannot be followed is let go with its reason
  (`Use`), as is one no net under the cap follows; no guide used is exactly `fit`. With a wall among them the border is laid about
  the walls in its own shape too (`SHAPES`), and the fit that follows the most guides, then of the smallest net, is kept.
  `fit_drawn`: the same with no corner found and no turn, the guides alone laying the map.
- `patch/cut.rs`: a guide drawn over the facets, where no edges run along it (`Guide::on`, its `Crossing`s of the mesh's
  edges; RFC 0008): a copy of the region with the facets split along it, for the map alone. The vertices added are held on
  their line, never fitted as points nor measured; with no such guide there is no copy.
- `patch/walls.rs`: the border laid by walls, guides along it: each a straight side of the domain along its axis; two in
  line, a notch between them, on one side (`Side::in_line`).
- `patch/found.rs`: guides a patch finds itself (`guides_found`: the four biggest curves of its border at right angles
  in turn as walls, and edge lines beside them) and the fit with them (`fit_found`: the smallest net of the layouts tried, from a rectangle to the border's own
  shape, the last two with no wall held as a line (`Layout::Own`: the walls straight, then in their own shape too,
  which lays a flat face as its own plane, square to its sides); of equal nets the surface flattest in its parameters,
  `Loose::bend`).
- `patch/seen.rs`: the map as the face is seen along its facets' mean normal, its long bend straightened
  (`Layout::Seen`), tried last by `fit_found` and `fit_guided` and kept there for a smaller net (or more guides) alone: a
  convex border lays a notch flat, and the surface beside it may double back over the face, each vertex held by one
  layer or the other. None where a facet is seen from behind. `fit` and `fit_drawn` do not try it.
- `patch/unsure.rs`: `between`, how far a patch made moves between its vertices when its net is fitted to them again with
  a hundredth of the fairing: where the net is about as fine as the vertices they do not tell the surface between them,
  though each is held. Past `UNSURE` tolerances the page says so. It changes no fit, refuses none and is not saved.
- `patch/extruded.rs`: `fit_extruded` (and `fit_extruded_near`, the nearest one as a draft where none is within the
  tolerance: the page's; `fit_extruded_along`, with lines drawn along the sweep (V) or square across it (U: an end of the face), which fix the
  direction, a break among the V ones a double knot of the profile), a linear extrusion (RFC 0007): the direction the facets' normals are most nearly
  square to, each vertex's place walked along the profile, then the profile and the direction one linear least squares.
  With no line, along the border's sides where they run along the sweep and the vertices stay within the tolerance; a
  profile that turns otherwise than the facets under it (curls at an end) is never taken for one that holds them.
  It is a `Nurbs` of degree 3 x 1 with two rows a constant step apart, and only those numbers say so
  (`Nurbs::extrusion`, `nurbs::extrusion_of`; `painting::patch_kind`, `extrusion_count`; `patch_count` leaves it out).
  Drawn by hand, or read from the facets when the NG pipeline is asked to (`painting/extruded_ng.rs`, which picks the facets
  and fits them with `fit_extruded`).
  A solid's edge on a patch keeps nearer its faces than a loose tolerance asks (`brep.rs`'s `nearness`): a line or an
  arc only where the face runs so, not wherever its bow is within the tolerance.
  Its edge with a plane across its direction is the profile's stretch carried onto the plane (`brep.rs`'s `sectioned`),
  and the STEP writes it as a `SURFACE_OF_LINEAR_EXTRUSION`; all else is a patch's.
- A painting carries a patch beside `Surface`, not in it: `Group::patch` (its `surface` None, so what knows only the
  analytic kinds reads it as a freeform group; `kind()` None, `group_name` "Patch N"). `painting::painted` makes
  none; `painting::painted_with(mesh, regions, patches: &[Patched], watch)` takes them (a facet a patch names is the
  patch's), each connected part a group after the regions' and before those with no surface. `type_counts` counts no
  patch, `patch_count` does. `measurements` measures a patch's group from its corners' feet on it
  (`patch_face_angle`, `patch_face_distances`). A painting with no patch is byte for byte what it was.
- The solid takes a patch's group as a candidate face like any (`brep.rs`'s private `On`: a fitted surface or a
  patch, with `distance`, `normal` and `foot`); its face is `FaceSurface::BSpline` with the patch's own numbers, and
  `Face::fit` is None for it: ask `Face::on_surface()` / `is_facet()`, never `fit`, whether a face is a facet. Its
  edges are B-splines through points on both surfaces, with two behaviours where a patch is one of the two, the
  analytic path unchanged (a checked solid's layout may take `snap_beside` there): `snap` takes no step ten times longer than
  the point is off (a patch all but tangent to its neighbour, as across a smooth seam, makes their meeting
  ill-conditioned): on both within the tolerance the
  point stays, else it moves by the mean of each surface's own step; and the edge's curve is `thinned`, the sparsest
  cubic through every 2^k-th of `refine`'s points that holds both surfaces, as a reader integrates a face over every
  span of its edges. `Curve::meeting`, `coincide`, `canonical` and `facing` stay analytic. A patch's face is demoted
  as any face where its neighbours' surfaces do not meet it near the mesh (a facet's plane beside it misses a curved
  patch by the chord's sag). The STEP writes it as `B_SPLINE_SURFACE_WITH_KNOTS`; the report as `"type":"patch"`.
