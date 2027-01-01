# The core crate in detail

Read before changing `crates/`, with `safety.md` (panics, the watch, the tolerance). The rules that always apply are in `AGENTS.md`.

## The crates

A workspace (see README, Crates); keep each to its part:
- `crates/untessellator-core`: math only, a library any program can embed. No files, processes, clocks, output or
  environment variables, and no threads: it runs on the thread it is called on, with no dependencies.
  Settings come from the caller as arguments. The solid is a model here (`brep::Brep`), never text.
  The checks of a solid (`solid::check`: the defects a modeller refuses it for, by kind) are here too, on a neutral model
  (`solid::Model`) that names everything by index: whoever fills it keeps its own numbers beside it, and
  puts them where a defect (`Part`) or its note (`Said::Part`) names a part. Two fill it: the STEP reader (export), and
  `solid::of_brep` from a `Brep`, which must give the very model its file reads back as: the same seams
  (`brep::seams`), order and rounding of each number (`filed`), so the two verdicts are one. A change to the writer or
  the reader goes into `of_brep` too; `tests/common/filed.rs` holds them together. `solid::gaps` finds the bodies not
  closed and what lies off its curve or face, `solid::judge` gives the verdict and the faces to blame. What following a curve or a surface needs is
  `solid::curves`, `solid::params` and `solid::surfaces`, which the export crate's measure uses as well.
  It never panics on purpose: see "No panics in the core" in `safety.md`.
  It is mirrored as a module of another crate (SolidCraft's `mesh-fit`), so its modules reach each other with `super::`,
  never `crate::`, its tests' too: see "A copy in another crate" below.
  What `reconstruct` does not need is behind features, on by default: `classic` (`painting::classic`,
  `plane_detection`, `Flow::Classic`, `Settings::classic`), `seams` (`borders`, `merged`, `waves`; not the solid's own
  `brep::seams`) and `validate`. Nothing else in the core may use them.
  Its hash maps and sets are `super::hashing`'s, on a fixed hasher made for its keys: std's default one (keys drawn
  per run) is barred by `crates/untessellator-core/clippy.toml`. No result may depend on a map's order.
- `crates/untessellator-export`: the file formats, on top of the core: STL and OpenCTM in (`stl::load` reads both, a
  CTM by its header), report JSON, GLB and STEP out, and a STEP read back, measured and checked (`step::read`,
  `step::measure`, `step::check`: the core's checks, their defects told by the file's record numbers). Its `step::Model` is the
  core's `solid::Model` (`solid`, read as its own fields) with the records beside it (`face_records`, `edge_records`, ..). It reads and writes no file
  but through `stl::load`; it runs no process.
- `crates/untessellator-shapes`: the meshes the tests make, and `catalogue`: those the page's Generate offers, each with
  its parameters, their defaults and ranges. `catalogue::made` checks the numbers: a value out of range or a shape that
  cannot be is an error, never a panic. A shape added to `SHAPES` is in the page with nothing changed there; a function
  the tests call keeps its output, as they count on its coordinates. `faces`: the freeform faces patches are tested on,
  with the guides a person would draw. The core's own tests take nothing from here: its `src/` is mirrored alone.
- The flow is `pipeline.rs` in the core (`pipeline::untessellate`): from a mesh to its measured painting, one call
  per step, numbered as the step log numbers it (the tolerances, the tolerance game, the solid check, the regions,
  the painting, the measurement; the painter's stages go on as `4.1`.. in `painting/`, each game pass `4.2.<pass>`).
  The CLI and the web page call it, and so does `reconstruct` (`lib.rs`), the one call a program that embeds the core
  makes: it checks its input, runs the NG flow with the caller's tolerance and `Options::bodies`, and hands back
  `pipeline::solids_checked`, a `Reconstruction` a body. It has no flow of its own. Each step is told to the watch as it begins and ends (`watch.begin(..)`:
  `Progress::Begun`; `done(|| ..)`: `Progress::Step`), timed only by a clock the caller gives (`Watch::with_clock`): the core reads none. A new stage
  of the flow gets a step of its own.
- `pipeline::Flow` picks how the regions are read: `Classic` (the core's default, the gate's and the tests'; the CLI's `--classic`) or `Ng`
  (experimental; the CLI's and the web page's default):
  `painting::surfaces_ng` (`painting/loop_ng.rs`), the facets grouped by likeness (`painting/likeness_ng.rs`), then one NG walk from each facet no
  region has, the best group's first, each region taking back facets of its own from a looser one (`painting/retake_ng.rs`)
  and claiming some on its border (`painting/claim_ng.rs`); no game, planes or passes. Its walks step across no edge the caller shut
  (`painting::Barriers`, `painting/barrier_ng.rs`, given by `pipeline::Options::barriers`; the classic flow reads none).
  With `pipeline::Options::patches` (off by default) the freeform faces are read before it (`painting::patches`,
  `painting/patches_ng.rs`, step `4.0`) and their facets held; the module's header has its steps.
  With `pipeline::Options::extrusions` (off by default) the faces that are linear extrusions are read before it
  (`painting::extrusions`, `painting/extruded_ng.rs`, step `4.0`; RFC 0007, section 8) and their facets held.
- `pipeline::Options::bodies` (off by default; the CLI's `--bodies`): a solid of several bodies (`brep::bodies`,
  asked only of a mesh not in one piece, `brep::in_one_piece`: a walk over its facets, and no edge of more than two) is painted body by body, each body's facets a mesh of
  their own through steps 1 to 6 (step 0 and its `0.1`.. round them), then the paintings joined into one of the
  whole mesh (step 7): its tolerance the widest of the bodies', its `Deviation` the bodies' own put together (× each
  body's own diagonal), not measured again. `Untessellated::bodies` says where each body lies in it and what it was
  painted at. One body is painted anew by `pipeline::repaint` (`anew`, which leaves the painting as it is, then
  `with`), or given a painting made elsewhere by `pipeline::put` (a `Piece`, of the body's own mesh): its regions,
  groups and measurement laid in place of those it had, the later bodies' moved, and the whole's numbers put
  together again from the bodies' own (`BodyPainted`'s `share`, `area`, `surfaced`, `fills`). `pipeline::unpainted`
  makes such a painting with nothing painted, of bodies and tolerances told (`Told`: a painting the page kept). The baselines' tests
  paint whole (`tests/common/hints.rs`). The solid of bodies painted apart is `pipeline::solid`: each body built on
  its own (`brep::build_apart`, of the body's own mesh kept in `BodyPainted::mesh`), the solids put together; a body
  refused alone, the whole mesh is built (`brep::build_watched`) and the refusal returned with it. For a caller that
  takes one body at a time `pipeline::solids_checked` leaves them apart (`brep::build_each_checked`): each checked and
  repaired whatever comes of the others, at its own tolerance; a body refused alone, the whole's solid is taken apart
  (`Brep::into_bodies`, `brep/split.rs`).
- Open sheets (`brep/sheet.rs`): where the whole mesh is no solid, `topology` asks `sheet::sheets` which facets to leave
  out so that every edge of the rest is closed (the least area; patches joined across the edges of two facets, each
  independent group of uneven edges searched on its own, `PARTING_LOOKS` the most it looks at, past which the mesh is
  refused), then lays out the bodies and the sheets apart and puts them together, the sheets last (`Shell::open`,
  `Brep::sheets`, `Bodies::sheets`, `Solidity::bodies` without them). A sheet is laid out as a closed shell is, its back
  sewn on along the border: the back's facets make no face (`On::Nothing`). Its border's corners are where its points
  turn or go from one line or arc to another (`sheet::bends`). Nothing closed, an edge that just two facets meet at and
  run the same way, or a sheet that is a cracked body (`Sheets::cracked`: the two ways its border runs lie beside each
  other, told by the area it runs round, and where that is none by how far each side is from the nearest that runs the
  other way, `between`, as a slit sleeve's ends run round nothing too) or has its border where a facet left out as a
  repeat leaves it (`Sheets::torn`): refused as before. Built apart, a sheet whose own, finer weld does not join it as
  the whole mesh's did (`Sheets::apart`) is refused, so the mesh is built whole, as with a body that comes open so. The
  checks ask of a sheet what they ask of a body but for being closed; the bodies and the sheets each have the budget of
  their own facets' area, and what was given up is kept of both, where both are valid, or of neither (`all_or_nothing`).
- The B-rep check, step 8 (`pipeline::solid_checked`, the CLI's default with `--solid` and the web page's solid;
  `--no-brep-check` calls `pipeline::solid`): the builder (`brep::build_checked`, `build_apart_checked`) judges each round's solid
  in memory by `brep::Check::new` (`solid::judge`, `&Brep` to `brep::Judged`: blames of tiers of face indices, kind,
  place, and a line; the budget; `Check::by` takes another judge, for the tests), gives up the weakest candidate at each blame
  (`at`, else `near`; doubtful first, then least mesh area; a blame at a face the round gives up already passed
  over) with `Reason::Check(kind)`, and lays out again, its welded facets, candidates and `snapped` kept. Sub-steps
  `8.1`.. are its rounds. Before any give-up, a refused solid with edges shorter than its tolerance is judged again
  stating a finer one, under the shortest (`finer`, which asks the vertices of each of a face's loops against those of its
  others too; its edges are followed at many more points, so only where the quota leaves the memory, `Watch::if_it_fits`), and kept if valid (`Checked::kept`, nothing given up); not of
  bodies built apart, put together at the widest of theirs. What is off the mesh (`brep/off_mesh.rs`, by a tree of its
  facets' boxes, `brep/nearest.rs`) is blamed by the
  builder itself, whatever the judge says: first and alone in its round; a solid the judge finds valid that cannot be
  brought onto the mesh is kept (the first such). The caller writes the finished solid's file, reads it back
  and checks it once (`step::judge`), whatever the rounds found. It ends clean, with nothing to give up, refused, stopped, or at the budget
  (`CHECK_BUDGET`, the given-up mesh area over the mesh's, per body built apart; the give-up that would pass it not
  made). All or nothing: unless valid, the solid returned is the first round's (`Checked::kept` false), byte for
  byte the unchecked build's; bodies built apart are built again unchecked where one is repaired and another not valid.
  `brep::Checked` says rounds, faces given up, area share, why it ended (`Ended`), whether the solid is valid (it may be and
  not end clean: still off its mesh) and whether what was done is kept. Its arrays are counted
  as "the solid's check" (the first round's solid kept beside the rounds after).
- The solid's builder (`brep.rs`, `build_stepped`) reshapes only its own welded copy of the facets (`tv`, with `src`
  back to the mesh's facets): slivers split (`split_slivers`), and, round by round with the layout, vertices of facet
  faces within the solid's tolerance merged (`brep/merge.rs`: an edge collapsed or the two facets across one edge
  removed, under the link condition, no facet turned over, each vertex into the centre chosen for it first, `merge_close`'s doc, a centre never going itself). Each round
  merges, renumbers the facets and lays out again; the input mesh and painting are untouched, `mesh_volume` is the
  mesh's, and a mesh facet merged away takes the face of one beside it in `facet_face`; a vertex on one surface
  face's border may go into its neighbour along it. If the merged facets give a solid it refuses, it builds from the
  facets as welded.
- The painter is `painting.rs` in the core: what the flows share, and `painting::painted`. The classic flow is
  `painting/classic.rs`, the NG one `painting/*_ng.rs`. The classic one reads surfaces straight from the facets (a patch
  round each facet no region holds yet, each kind fitted and grown, each region with a tolerance of its own up to 2.5x the
  mesh's, then the passes: filled, neighbours merged, facets claimed), and `painting::painted`
  makes them a painting (`Painted`): each region's connected parts a group (`Group`). The painter fits no freeform
  surface: a patch (`patches.md`) is made by hand only.
  Besides the painting's checks, `ci/region-check.sh` (not in the gate) scores the regions themselves against every
  gallery part's STEP faces (`tests/gallery/regions.rs`: faces recalled, area partitioned right, noise, parameter
  errors) against the merge base (`ci/regress.sh --regions`), by the same rules as the other sets. Run it after
  any change to `painting.rs` or `painting/classic*`.
- the root `untessellator`: the command-line tools (argument parsing, files, progress, summaries) and the
  re-exporting library; the tests, the example and the CI scripts live here.

A refactor across them changes no output: run every part through the CLI before and after and compare the files;
only the report's `seconds` may differ. `ci/equivalence.sh <commit>` does it (the working tree against that commit,
every test, extended and gallery part, and the CPU each build took), and so checks a speed-up meant to change
nothing. For a change to the NG pipeline give it `EQUIV_FLAGS=--ng` (without it only the classic flow runs: it gives `--classic`), for one
to the solid `EQUIV_FLAGS=--solid` as well (a build that knows `--allow-invalid` is given it: both write every STEP
file). A build with the B-rep check (step 8) checks the solid with `--solid` and a build from before does not: their
refused parts' files differ by the faces the check gives up, the valid parts' do not.

## A copy in another crate

SolidCraft's `mesh-fit` holds the core as a module, for `reconstruct` alone. A feature there would be the host crate's, not
the core's, so the copy is made without any: `ci/mirror.py` takes each as off, leaves out the code and the modules behind
it, names `lib.rs` `mod.rs` and formats the result.

```sh
ci/mirror.py <new folder>     # written there, never over a folder that is there; says of which commit
ci/mirror.py --check          # written into a crate made for it and linted, the tests too: the gate runs it
```

To bring a copy up to date, at the tag it is to be of:

1. See what the host changed in its copy since it was made (`git log -- <the module>`): a fix made there and not here is
   lost with the next copy. Bring it here first, by a pull request.
2. `ci/mirror.py <new folder>`, then put its files in place of every `.rs` file of the module (those no longer there go);
   the module's licences and its README are the host's.
3. Make the host's own changes again. SolidCraft's lints bar the platform's maths (`f64::sin`, `atan2`, `powi`, ..: their
   last bits differ by platform), and its copy calls `cad_geom::det`'s in their place (`.det_sin()`, ..): the script does
   not do that.
4. Name the tag and the commit in the module's README, and run the host's lints and tests.

To check a copy, make one of the same commit and compare: `diff -r <new folder> <the module>` tells only the host's own
files and changes. The copy is not the core's `src/` byte for byte, so a fix made in it comes back as a patch, never as a whole file:
that would take the features away.

The script knows a gate on a module, an item, a field, a match arm, an element or a statement, as
`cfg(feature = "..")`, `cfg(not(feature = ".."))` or `cfg_attr` of either. Another form (`any`, `all`, `cfg!`), and a
gate inside an item's header or on a statement with a block in its condition, ends it with an error: write the gate in one it knows, or teach it the form with a test in `ci/mirror_test.py`.
