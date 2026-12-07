# Working on untessellator-rs

Instructions for coding agents (and people) changing this repository.

## The rule: run CI before every commit, push and release

**Before every commit, run `ci/check.sh --group small,medium` on the tree being committed. Before any `git push` or
release, run `ci/check.sh --group all` on the exact commit being pushed, and push only if it ends with `CI passed`.**
No exceptions for "small" or "docs-only" changes that touch `src/`, `crates/`, `tests/`, `ci/` or `testdata/`.

```sh
ci/check.sh                         # the small parts: while working (minutes); what a CI runner runs
ci/check.sh --group small,medium    # before every commit
ci/check.sh --group all             # before every push and release
ci/check.sh --quick                 # without the CLI end-to-end step; while iterating, never before a commit
```

The parts are in three groups by size: small up to 20,000 triangles, medium up to 100,000, large above
(`tests/common/groups.rs`). The groups run in order, small first, and the gate stops at the first failing step, so a
problem in the small parts stops it before the larger ones run. `--group medium` runs the medium parts alone.

- Before a push, commit first, then run the gate on a clean tree (`git status` shows nothing). If you change
  anything after the run, run it again.
- If it fails, fix the cause. Do not commit or push and do not weaken the gate to get it through.
- When reporting a commit or push, say which groups `ci/check.sh` passed and paste its last lines; if you could not
  run it, say so and do not push.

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
- The painter is the votes, the only one: `vote.rs` in the core reads surfaces straight from the facets (a patch
  round each facet no vote holds yet, each kind fitted and grown, each vote widening its own tolerance up to 2.5x where
  its face goes on just past it, then the passes: filled, neighbours merged, facets claimed), and `vote::painted`
  makes them a painting (`paint.rs`: its types): neighbours one surface holds joined (`join.rs`), outlines smoothed. `scaffold.rs` holds
  the facet tests and the helper types the viewer draws the votes with (`scaffold_viewer.rs` in the export crate), and
  the construction geometry every stage fits (`Trace`, recorded by `vote::surfaces_traced` and `painted_traced` when
  a viewer is written; off, it records nothing and the painting is the same). The recording is built only with the
  core's `trace` feature (the root crate's default turns it on): without it `Trace::on` records nothing and the code
  is compiled out, so keep every record behind `trace.record(|| ..)` or `trace.is_on()`. `sketch.rs` is the first pass: the planes,
  their outlines followed into loops, each loop read as lines, arcs and circles, and the axes those circles and arcs
  turn round (two curves round one, or a whole circle). The seeding fits each seed about the axes near it too, and a
  surface on a known axis does not pay in its evidence for what the axis describes.
  No freeform surface is fitted: `freeform.rs` is kept as a library of fitters, used by nothing yet.
  Besides the painting's checks, `ci/vote-check.sh` (not in the gate) scores the votes themselves against every
  gallery part's STEP faces (`tests/gallery/votes.rs`: faces recalled, area partitioned right, noise, parameter
  errors) against `ci/vote/gallery-baseline.tsv`; that baseline follows the same rules as the others. Run it after
  any change to `vote.rs`.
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
  whose length grows with the input (facets, vertices, edges, groups, votes, points, residuals, recursion depth or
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

## Test tiers: shortest first

Run the cheapest checks first and the long ones only when a change is ready:

1. While iterating: `cargo test --release --lib --test fits --test freeform --test join` (seconds), then
   `ci/check.sh --quick` (the small parts), and for painting changes `GALLERY_ONLY=<id>,<id> ci/check.sh` on the
   parts concerned.
2. Before every commit: `ci/check.sh --group small,medium`.
3. Before every push and release: `ci/check.sh --group all`.

When fixing a regression, check the part that regressed first, on its own (`GALLERY_ONLY=<id> ci/check.sh`
for a gallery or private part, or that part alone in a probe for a test part or a gear), then its group
(`--group <its group>`), and only once it is fixed run everything else.

Within each tier the tests run shortest first and stop at the first failing group, and every part's regressions
are printed as soon as it is painted, so a problem shows up early: stop a run as soon as one does, and fix it.

## Processing time is gated

Every part's painting time is checked against the time recorded for it on this machine (`ci/timing.tsv`,
`ci/extended-timing.tsv`, `ci/gallery-timing.tsv`, `ci/private-timing.tsv`; `tests/common/timing.rs`). The time is CPU time: each part paints
on a thread of its own and is charged that thread's CPU clock, so other work on the machine does not count:
- a part fails when it takes more than 2x its recorded time + 2 s, and a set when its total takes more than 1.25x
  its recorded total + 5 s;
- a watchdog stops the whole run (a `TIMEOUT:` line, exit code 124) when a part runs past 5x its time + 30 s (30
  minutes with no time), and the CI scripts put a `timeout` on every test step and the CLI step;
- every part has a fixed CPU budget for its painting, by its group: 10 s small, 20 s medium, 60 s large
  (`tests/common/timing.rs`, `budget`). Past it the part's watch cancels the painting and that part fails ("over
  its CPU budget"), the rest of the run going on. It holds on every machine, CI runners included, recorded times
  or none; `UNTESSELLATOR_CPU_BUDGET=off` lifts it for a run that looks at a slow part on purpose. A part over its
  budget is a processing problem to solve; changing a budget needs the user's approval, like a hint.
- a part stopped by a limit (its CPU budget or its memory quota) does not stop an update: its baseline row is
  written empty (its triangles, every other column 0: 0%, no group). Against an empty row, a part still over its
  limit is a note, not a regression, and one that paints again is a note ("paints now"), not compared: regenerate
  to record it. A part with real numbers that runs into a limit is a regression. Any other error of a part (a
  validator bug, a mesh not of its STEP) still stops an update.

The times are each machine's own, so they are not in git (`.gitignore`). Before testing on a machine, record them
from the code as committed: `UPDATE_TIMING=1 ci/check.sh --group all` (or a group at a time: a run records its
parts' times and keeps the others'). With none recorded nothing is failed for time. CI runners check no time
(`CI` set, or `UNTESSELLATOR_TIMING=off`, as `.github/workflows/ci.yml` sets).

A change that makes processing significantly slower needs another solution, not new times: don't record the times
again to get a slower change through. They are rewritten with the baselines (`UPDATE_BASELINE=1`,
`ci/check.sh --group all --update`) when a change is accepted.

## What the gate checks

1. `testdata/` matches `ci/testdata.sha256`: the test meshes and their truth labels are unchanged.
2. `cargo fmt --check`.
3. A release build of the whole workspace (edition 2024, Rust 1.95 or later) with warnings as errors.
   - `untessellator-core` and `untessellator-export` built for WebAssembly (`wasm32-unknown-unknown`, `wasm32-wasip1`; `rustup target add` them), and
     `examples/paint_summary.rs` run under Node's WASI (`ci/wasi-run.mjs`) with threads asked for that WASI cannot
     start: it must print what it prints natively. Keep those two crates free of anything WebAssembly lacks (threads
     that must start, files, clocks, environment) outside `stl::load`.
4. No panics in `untessellator-core` (see "No panics in the core"), then clippy over everything with every warning an error
   (`-D warnings`; SolidCraft's settings in `[workspace.lints]`). A loop that indexes parallel arrays or a
   matrix's rows and columns may take `#[allow(clippy::needless_range_loop)]` on its function, with the reason on
   the line; any other allow needs the same and a good reason. The library crates `#![forbid(unsafe_code)]`.
5. The unit tests: every crate's, `tests/fits.rs` (each fitter recovers an exact primitive), `tests/freeform.rs`,
   `tests/join.rs`, `tests/validate.rs`, `tests/brep.rs` (the exact parts as exact solids, checked in SolidCraft
   where it is installed), `tests/memory.rs`, and the gallery's reader of compressed STEP files.
6. Then, for each group run (small, medium, large, in that order), every set's parts of that group:
   - `tests/truth.rs`: every labelled face is found whole with the right type.
   - `tests/regression.rs`: every test part's numbers against `ci/baseline.tsv` and its time against
     `ci/timing.tsv`, and the report, GLB and viewer well formed, and no validator bug on any part.
   - The CLI on the test parts (`testdata/*.stl`), with its JSON, GLB and HTML checked.
   - The extended set, the gallery and the private set (see "The sets" below).

Steps 1-5 run once, however many groups; `GALLERY_ONLY` skips them (a build instead) and every set but the gallery
and the private set.

## The design rule: short, smooth outlines within tolerance

Group finding must keep the groups' outlines as short and as smooth as it can while every group stays within its
surface tolerance. The outline outranks precision: a shorter or smoother outline is worth more than a fraction of a
micrometre less deviation, because a long or jagged outline is a worse face for an export. When a change trades
the two, prefer the outline.

`smooth::outline` (`crates/untessellator-core/src/smooth.rs`) measures it, and every baseline has both numbers (lower is better; a rise
fails), with the true faces' as the target for labelled parts (`*_truth`):
- `perimeter`: the length of the boundary between groups (each edge between two groups once: half the sum of the
  groups' perimeters).
- `turns`: its total turning, in turns (a circular edge is 1), corners where three or more groups meet not counted.

## No regressions: the baseline

`ci/baseline.tsv` holds, per test part:
- group and type counts
- worst and RMS deviation (× the diagonal)
- the area share on its surface, doubtful, likely wrong and with no surface
- clean and typed shares and faces found whole, for labelled parts
- the outline's length (`perimeter`) and turning (`turns`), and the true faces' (`*_truth`) for labelled parts

The regression test fails when any of these gets worse, and when any count changes at all. The painting is
deterministic, so a changed count always means changed behaviour. `perimeter` and `turns` must not rise.

- **Never edit `ci/baseline.tsv` by hand, and never regenerate it to make a failure go away.**
- Regenerate it only when the change is intended and is an improvement or a deliberate trade-off:
  `UPDATE_BASELINE=1 cargo test --release --test regression`. Then commit the baseline diff in the same commit
  as the change, and say in the commit message which numbers moved and why.
- A trade-off, where one part gets better and another worse, needs the user's explicit approval before the
  baseline is regenerated, with one exception: deviation (worst or RMS) that gets worse but stays under one
  micrometre (0.001 mm absolute: `*_rel` x the part's diagonal) needs no approval; say in the commit message which
  numbers moved. A longer `perimeter` or more `turns` always needs approval.
- Never loosen the tolerances in `tests/regression.rs` (`SHARE_SLACK`, `DEV_FACTOR`, `DEV_FLOOR`) or
  `tests/truth.rs` to pass.

## The tolerance: each vote's own

A mesh may be a few micrometres less precise than the default tolerance (1e-5 x the diagonal, or `--tol`) assumes:
its mesher leaves slivers along seams, a little off the faces they belong to. Each vote widens its own tolerance, up
to 2.5 times the mesh's, where its face goes on just past it (`vote.rs`, `widen`), and its group is judged against that
(`Group::tol`). Every baseline has a `tol_rel` column, the tolerance (x the diagonal) a part was painted at: the
default, or its `tol=` hint.

Deal with tolerance generically: improve the votes' widening rather than giving a part a `tol=` hint.

## Per-part hints

`ci/hints.tsv` gives a part of any test set hints: `skip` leaves it out, `tol=<mm>` paints it with that tolerance
(as `untessellator --tol`), for a part whose mesh is known to be that coarse. Every hint says why on its line.

- A hint moves a part's numbers like a code change: regenerate the baselines with it and say so in the commit.
- A `tol=` hint is the last resort, for a part whose mesh the votes' widening cannot read (its STEP itself a mesh).
- Adding, changing or removing a hint needs the user's approval, like a trade-off. Never add one to hide a
  regression: a `skip` or a raised `tol` that makes a failing part pass is weakening the gate.

## The sets: test parts, extended, gallery, private

Each group runs four sets, each against its own baseline:
- the test parts (`testdata/`, `ci/baseline.tsv`, above);
- the extended set (`stls_collection/unannotated/`, meshes without CAD, and the optional private
  `stls_collection_private/unannotated/` as `private/...`): measured like SampleBracket, against
  `ci/extended-baseline.tsv`;
- the Untessellator Gallery (the `gallery` git submodule, 313 CAD parts: the 185 the studio matched and the 128 it
  missed, extracted to `target/gallery/` by `ci/gallery-extract.sh`): each scored face by face against its original
  STEP, and its deviation, against `ci/gallery-baseline.tsv`;
- the private annotated set (`stls_collection_private/annotated/`, 236 CAD parts, each `input.ctm` and
  `original.step.zst`; where it is checked out): scored like the gallery, against `ci/private-baseline.tsv`.

The gallery and the private set end with the parts to review (not face for face, or with area off their surfaces).

- Every baseline follows the same rules as `ci/baseline.tsv`: never edit it by hand, regenerate it
  (`ci/check.sh --group all --update`) only for an intended change, commit it with that change, and get the user's
  approval for a trade-off. An update of some groups rewrites those parts' rows and keeps the others'.
- No freeform part runs in CI: of the gallery and the private set, only the parts whose STEP faces are all analytic
  (plane, cylinder, cone, sphere, torus) run, as no freeform surface is fitted. A part with a B-spline or other
  freeform face (a surface of revolution, an extrusion, an offset) is left out, its baseline row kept unchecked.
  `--freeform` takes them too, for a run that looks at them on purpose; the gate before a commit or push does not.
- A part whose original STEP is itself a triangle mesh (90% or more of its faces a plane with three straight edges),
  or has no faces at all (`tests/gallery/step.rs`), has no design faces to score against: it is not annotated. Its
  face scores are 0 and left out of the summary, and it is reviewed on its deviation alone; the rest of its row is
  checked as usual.
- `ci/reviewed.tsv` lists gallery and private parts the user has looked at and accepted: they are left out of the
  "to review" list, and their baseline rows are still checked. Add a part only when the user says it is reviewed,
  with the date and what was accepted.
- `GALLERY_ONLY=<id>,<id> ci/check.sh` runs some gallery and private parts (every group, unless `--group` says), and
  no other set, while iterating (it never writes a baseline).
- A large part holds hundreds of bytes a triangle: the gallery and private parts paint at most 4 million triangles
  at once (`GALLERY_TRIANGLES`), a larger part alone.
- Don't modify `gallery/`. Moving the submodule to a newer gallery commit is a change of its own: bump it, run
  `ci/check.sh --group all --update`, and commit both together, saying which parts were added or removed.

## Test data

- Don't modify files in `testdata/`, `stls_collection/` or `stls_collection_private/`.
- The extended set lives in its own repository, `untessellator-rs_stls_collection`, a git submodule at
  `stls_collection/` (`git submodule update --init stls_collection`; `ci/check.sh` fetches it). To add to it:
  commit the meshes to that repository's `unannotated/<set>/` with their license and source in its
  `unannotated/README.md`, as `.stl` or as OpenCTM `.ctm` (`ctmconv in.stl out.ctm --method MG1 --level 9`: lossless,
  about a tenth of the size; never both for one part), move the submodule here to that commit, regenerate
  `sha256sum` of its `unannotated/*/*.stl` and `*.ctm` into `ci/extended.sha256` and the baselines
  (`ci/check.sh --group all --update`), and commit all of it together. Only add meshes whose license allows it.
- A mesh with no license to publish it goes to the private repository, `stls_collection_private`, an optional
  submodule at `stls_collection_private/` (`update = none`, so a clone without access skips it; fetch it with
  `git -c submodule.stls_collection_private.update=checkout submodule update --init stls_collection_private`), the
  same way, with `ci/extended-private.sha256`. Never copy its meshes into a public repository. Without it, the
  extended set skips its parts (`private/...` in `ci/extended-baseline.tsv`) and a baseline update keeps their
  rows. Its `annotated/<id>/` parts (the private set) hold `input.ctm` (MG1, level 9) and `original.step.zst`
  (`zstd -19 --long=27`; the tests read it with the `zstd` crate): add one the same way, then
  `ci/check.sh --group all --update`.
- To add a part: add the `.stl` (and a `.truth.json` if it's labelled), add it to `PARTS` in
  `tests/regression.rs`, regenerate the checksums with `sha256sum testdata/* > ci/testdata.sha256` and the
  baseline, and commit all of it together.

## Context

This is a Rust port of the [Untessellator studio](https://github.com/h0witzer/Untessellator)'s geometry (`js/`,
checked out beside this repository as `../Untessellator/js/`); `README.md` maps each module
to its source and lists where the port differs. The studio is the reference: when porting more of it, check the
same parts in both and compare results.
