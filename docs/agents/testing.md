# Tests and the gate in detail

Read before running or changing tests or the gate. The rules that always apply are in `AGENTS.md`.

## Test tiers: shortest first

Run the cheapest checks first and the long ones only when a change is ready:

1. While iterating: `cargo test --release --lib --test fits` (seconds), then
   `ci/check.sh --quick` (the small parts), and for painting changes `GALLERY_ONLY=<id>,<id> ci/check.sh` on the
   parts concerned.
2. Before a pull request: the checks that cover the change, by the table in `.claude/skills/pr/SKILL.md`
   (`ci/check.sh --group small,medium` for the painting).
3. Before a release, or with a regenerated baseline: `ci/check.sh --group all`.

When fixing a regression, check the part that regressed first, on its own (`GALLERY_ONLY=<id> ci/check.sh`
for a gallery or annotated part, or that part alone in a probe for a test part or a gear), then its group
(`--group <its group>`), and only once it is fixed run everything else.

Within each tier the tests run fewest instructions first (by their reference) and stop at the first failing group,
and every part's regressions are printed as soon as it is painted, so a problem shows up early: stop a run as soon
as one does, and fix it.

## What the gate checks

1. `testdata/` matches `ci/testdata.sha256`: the test meshes and their truth labels are unchanged.
2. `cargo fmt --check`.
3. A release build of the whole workspace (edition 2024, Rust 1.95 or later) with warnings as errors.
   - `untessellator-core`, `untessellator-export` and `untessellator-shapes` built for WebAssembly (`wasm32-unknown-unknown`, `wasm32-wasip1`; `rustup target add` them), and
     `examples/paint_summary.rs` run under Node's WASI (`ci/wasi-run.mjs`): it must print what it
     prints natively. Keep those crates free of anything WebAssembly lacks (threads, files, clocks, environment)
     outside `stl::load`.
4. No panics in `untessellator-core` (see "No panics in the core" in `safety.md`), then clippy over everything with every warning an error
   (`-D warnings`; SolidCraft's settings in `[workspace.lints]`). A loop that indexes parallel arrays or a
   matrix's rows and columns may take `#[allow(clippy::needless_range_loop)]` on its function, with the reason on
   the line; any other allow needs the same and a good reason. The library crates `#![forbid(unsafe_code)]`.
5. The unit tests: every crate's, `tests/fits.rs` (each fitter recovers an exact primitive), `tests/explore/`
   (exploring on meshes made by `crates/untessellator-shapes`; known faults as ignored tests),
   `tests/validate.rs`, `tests/brep.rs` (the exact parts as exact solids, each STEP read back and measured by
   `step::read` and `step::measure`; the B-rep check with a made judge, and a made solid it repairs; each solid's model in
   memory the one its file reads back as),
   `tests/memory.rs`, `tests/patch/` (patches), `tests/step_gate.rs` (the CLI's STEP gate: an invalid file not written unless
   `--allow-invalid`, the B-rep check told and `--no-brep-check` building once, a valid solid the same either
   way), and the gallery's own: every
   original STEP read, the reader of compressed STEP files, and damaged solids failing the comparison.
6. The web page (`web/`): its crate `web/wasm` (a workspace of its own, so the steps above miss it) formatted
   (`cargo fmt --check --manifest-path web/wasm/Cargo.toml`), clippy with every warning an error natively
   (`--all-targets`) and for `wasm32-unknown-unknown` (`--lib`: a check, not the slow LTO build), each without
   and with `--features steps` (the debug module), and its tests with it (every test of the other build, and the
   debug module's own); and its scripts parsed by Node, `worker.js` as a classic
   script, `app.js` and `debugger.js` as ES modules (`node --input-type=module --check < file`).
   The tests that make the page's own calls (`paint`, `paint_body`, `solid`, `manual_open`, `steps`) share the
   module's state, so each takes `alone()` first.
7. Then, for each group run (small, medium, large, in that order), every set's parts of that group:
   - `tests/truth.rs`: every labelled face is found whole with the right type.
   - `tests/regression.rs`: every test part's numbers against `ci/baseline.tsv` and its work against its reference,
     and the report and GLB well formed, and no validator bug on any part.
   - The CLI on the test parts (`testdata/*.stl`), with its JSON, GLB and HTML checked.
   - The extended set, the gallery and the annotated set (see "The sets" in `baselines.md`), and then what they came to
     against the merge base (`ci/regress.sh --flow classic --painted`): it paints the merge base's side, once.

8. After the groups, the plane check (`tests/gallery/planes.rs`): the plane detection (**PD**,
   `crates/untessellator-core/src/plane_detection.rs`) alone, no painting, against each part's STEP planes. A STEP plane
   is found when one detected plane holds 90% of its facets. `simple` (the default) runs the ten
   parts of `ci/planes/simple-parts.txt` (4 small, 4 medium, 2 large, gallery and annotated); `full` (with `--group all`,
   or `--planes full`) every gallery and annotated part; `--planes none` skips it. Its report,
   `target/planes/<simple|full>.txt`, has the STEP planes found of all (in all, by group, by set), the planes
   detected and of those the wrong ones (under 90% of their facets on the STEP's plane faces), the parts with fewer
   planes found than their STEP has, and those with wrong planes (the time spent is printed, not kept). It fails only when a part cannot be read. As the gallery test, it takes a part with freeform
   STEP faces only with `--freeform`, and lists apart, uncounted, a part not annotated or whose mesh is not of its STEP.

A solid of several bodies painted body by body (`pipeline::Options::bodies`, the CLI's `--bodies`, the page always) is
no part of the baselines, which paint whole: it is held by tests alone. `pipeline.rs`'s own (two and three cubes: the
joined painting, a tolerance given, one body painted anew or given a painting, stopping), `tests/brep.rs` (bodies
built apart and put together, a body refused alone), `tests/memory.rs` and `tests/watch.rs` (two test parts side by
side: the ledger against the heap and every ask, painting, one body anew and the solid), the export crate's report
test and `bodies_cross`, and the web crate's (the page's calls, an edit applied). After a change to that path, compare
the gallery's multi-body solids before and after by hand: nothing else does.

Linear extrusions (RFC 0007) are made by hand, or read from the facets when asked for (`--extrusions`, off by default, so no
baseline has one): `tests/extrusions.rs` has the reading, on prisms made there whose every facet's face is known, and
`extrusions_read_…` in `tests/watch.rs` and `tests/memory.rs`. The rest is tested as patches are: `patch/extruded.rs`'s own tests (the
direction and the profile found, what is no extrusion refused), `tests/brep.rs`'s `a_box_with_an_extruded_top_is_a_solid`,
`an_extrusion_…` in `tests/watch.rs` and `tests/memory.rs`, and the web crate's `an_extrusion_…`.

Patches (B-spline faces made by hand, or read from the facets when asked for, RFC 0005) are no part of the baselines
either: by default no flow makes one, so every set paints none and its outputs are those from before them. The reading has
`tests/freeform.rs`, on parts made there whose every facet's face is known, and `patches_read_…` in `tests/watch.rs` and
`tests/memory.rs`. The rest is held by tests on meshes made in the tests:
`nurbs.rs`'s own (the basis, known surfaces, `nearest`), `tests/patch/` (the space at barriers and creases, fits
within the tolerance, guides, extrusions, on the freeform faces of `untessellator_shapes::faces` too) and, for what only
the core reaches (the net's cap, refusals, the map laid by hand), its `patch/tests.rs`, the painting's and the export's report test (a patch's group reported and
measured), `tests/brep.rs` on a box with a waved top (`tests/common/patched.rs`: the top one patch, two patches across
a seam, a patch tangent to a plane, a patch beside unpainted facets, a malformed patch left out; each solid's STEP
written, read back, checked and measured), `tests/watch.rs` and `tests/memory.rs` (`a_patch_…`,
`a_solid_with_patches_…`), and the web crate's (`edit.rs`: the space, a patch made and undone exactly, taking other
regions' facets, refused, applied and built, opened again, to a patch and back, brushed larger, one body of two, a
patch given up named in the solid's info; `patches.rs`'s buffers; `gaps()` on a patch's face). `patch_demo` in
`tests/brep.rs` is no test but an ignored writer: `cargo test --release --test brep patch_demo -- --ignored` writes
the waved box's mesh and solid to `target/patch-demo/` (`PATCH_DEMO_DIR`) to open in the page or a modeller.

Steps 1-5 run once, however many groups; `GALLERY_ONLY` skips them (a build instead) and every set but the gallery
and the annotated set.
