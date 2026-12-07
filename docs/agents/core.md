# The core crate in detail

Read before changing `crates/`. The summary and the rules that always apply are in `AGENTS.md`.

## The crates

A workspace (see README, Crates); keep each to its part:
- `crates/untessellator-core`: math only, a library any program can embed. No files, processes, clocks, output or
  environment variables, and no pool: it runs on the rayon pool it is called in (`par.rs`, the `parallel` feature;
  without it, on the calling thread with no dependencies), and its results never depend on the pool or its size.
  Settings come from the caller as arguments. The solid is a model here (`brep::Brep`), never text.
  It never panics on purpose: see "No panics in the core" below.
  It is mirrored as a module of another crate (SolidCraft's `mesh-fit`, its `src/` copied as is), so its modules
  reach each other with `super::`, never `crate::`.
- `crates/untessellator-export`: the file formats, on top of the core: STL and OpenCTM in (`stl::load` reads both,
  a CTM by its header), report JSON, GLB, viewer HTML and STEP out. It reads and writes no file but through
  `stl::load`; it runs no process.
- `crates/untessellator-solidcraft`: running `solidcraft-cli` and reading what it prints. It depends on neither.
- The painter is `painting.rs` in the core, the only one: it reads surfaces straight from the facets (a patch
  round each facet no region holds yet, each kind fitted and grown, each region with a tolerance of its own up to 2.5x the
  mesh's, then the passes: filled, neighbours merged, facets claimed), and `painting::painted`
  makes them a painting (`paint.rs`: its types): each region's connected parts a group. `scaffold.rs` holds
  the facet tests and the helper types the viewer draws the regions with (`scaffold_viewer.rs` in the export crate), and
  the construction geometry every stage fits (`Trace`, recorded by `painting::surfaces_traced` and `painted_traced` when
  a viewer is written; off, it records nothing and the painting is the same). The recording is built only with the
  core's `trace` feature (the root crate's default turns it on): without it `Trace::on` records nothing and the code
  is compiled out, so keep every record behind `trace.record(|| ..)` or `trace.is_on()`. `sketch.rs` is the first pass: the planes,
  their outlines followed into loops, each loop read as lines, arcs and circles, and the axes those circles and arcs
  turn round (two curves round one, or a whole circle). The seeding fits each seed about the axes near it too.
  No freeform surface is fitted: `freeform.rs` is kept as a library of fitters, used by nothing yet.
  Besides the painting's checks, `ci/region-check.sh` (not in the gate) scores the regions themselves against every
  gallery part's STEP faces (`tests/gallery/regions.rs`: faces recalled, area partitioned right, noise, parameter
  errors) against `ci/region/gallery-baseline.tsv`; that baseline follows the same rules as the others. Run it after
  any change to `painting.rs`.
- the root `untessellator`: the command-line tools (argument parsing, files, progress, summaries, the thread pool:
  `--threads`) and the re-exporting library; the tests, the example and the CI scripts live here.

A refactor across them changes no output: run every part through the CLI before and after and compare the files;
only the report's `seconds` may differ. `ci/equivalence.sh <commit>` does it (the working tree against that commit,
every test, extended and gallery part, and the CPU each build took), and so checks a speed-up meant to change
nothing; for a change to the solid, also compare the parts with `--solid`.

## No panics in the core

`untessellator-core` is a library other programs embed, so it must not bring them down:
- no `unwrap`, `expect`, `panic!`, `assert!` (`_eq`, `_ne`, `debug_`), `unreachable!`, `todo!` or
  `unimplemented!` outside `#[cfg(test)]`;
- every way to fail returns its error to the caller (`Result`, or `Option` where "no answer" is normal), up to a
  public function: `Mesh::new` (coordinates that are not whole facets), `Mesh::set_tolerance`, `brep::build`. Input
  is not trusted: an empty, degenerate, non-finite or malformed mesh gets an error or an empty answer, not a panic;
- where the code holds by construction (a list it just filled is not empty), say so with `let ... else` that skips
  the case, `unwrap_or` or `filter_map`, not an `unwrap`;
- floats are compared with `geom::cmp_f64` or `total_cmp`, never `partial_cmp(..).unwrap()`; a poisoned lock is
  recovered (`unwrap_or_else(PoisonError::into_inner)`).

The lints in `crates/untessellator-core/src/lib.rs` deny these, and `ci/check.sh` enforces them (its "no panics"
step: clippy, and an `assert` scan). Don't allow them away. Indexing out of range is not linted: keep indices
within what was checked. The other crates and the tests may `unwrap` where a failure is a bug in them.

## Every loop can be stopped, every large array is counted

A caller must be able to stop the core at any moment (`watch::Watch`: `cancelled`, or the memory quota), and get
`Error::Cancelled` or `Error::OverQuota` back within milliseconds. So in `untessellator-core`:
- **No loop or recursion runs more than 1000 iterations (`watch::ASK_EVERY`) without asking the watch.** Any loop
  whose length grows with the input (facets, vertices, edges, groups, regions, points, residuals, recursion depth or
  calls) goes through it: `watch.spans(n)` (spans of at most 1000, each a plain inner loop: the fast form for hot
  loops), `watch.watched(iter)` / `watch.indices(n)`, `watch.map` / `watch.map_indices` for a collect, or
  `watch.ticks(k)` before `k` more iterations (a `while`, a recursion, a `retain`). Nested loops share one count per
  thread, so an inner loop of a constant length needs nothing. A loop bounded by a constant under 1000 (a facet's
  corners, a surface's parameters, the kinds) is exempt.
- **Every array or map that grows with the input is counted** in the ledger as it fills: a structure kept across
  stages with `watch.hold(Holder, bytes)`, an array a stage fills with `watch.charge(what)` set at its spans
  (`Charge::at`, `vec_bytes`, `map_bytes`). Counted from lengths, the numbers are the same on every machine.
- **Once stopped, a result is discarded.** A loop that stops leaves its arrays short: check `watch.stopped()` before
  indexing them or using what was computed, and return (an empty answer, `None`, or the stage's `watch.check()?`).
  Never index an array a watched loop filled by a length computed before it.
- The cost is held to 1-2% CPU: in a hot loop, prefer `spans` with a plain loop inside to a per-item adapter, and
  check with `ci/equivalence.sh` (outputs the same, CPU within 2%).
- `tests/watch.rs` stops a run at every ask in turn and requires it to return, without panicking, within 250 ms;
  `tests/memory.rs` checks the ledger against an allocator's count. Add a stage's arrays to both when adding one.

## The tolerance: each region's own

A mesh may be a few micrometres less precise than the default tolerance (1e-5 x the diagonal, or `--tol`) assumes:
its mesher leaves slivers along seams, a little off the faces they belong to. Each region has a tolerance of its own,
set when it is taken: a little past the farthest corner of the facets it was read on, up to 2.5 times the mesh's
(`painting.rs`, `WIDEN_MARGIN`, `SHORT_REACH`), and its group is judged against that
(`Group::tol`). Every baseline has a `tol_rel` column, the tolerance (x the diagonal) a part was painted at: the
default, or its `tol=` hint.

Deal with tolerance generically: improve the regions' own tolerances rather than giving a part a `tol=` hint.
