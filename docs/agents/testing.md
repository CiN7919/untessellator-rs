# Tests, gate, baselines and test sets in detail

Read before running or changing tests, baselines, timings, hints or test data. The rules that always apply are in `AGENTS.md`.

## Test tiers: shortest first

Run the cheapest checks first and the long ones only when a change is ready:

1. While iterating: `cargo test --release --lib --test fits --test freeform` (seconds), then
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
   `tests/validate.rs`, `tests/brep.rs` (the exact parts as exact solids, checked in SolidCraft
   where it is installed), `tests/memory.rs`, and the gallery's reader of compressed STEP files.
6. Then, for each group run (small, medium, large, in that order), every set's parts of that group:
   - `tests/truth.rs`: every labelled face is found whole with the right type.
   - `tests/regression.rs`: every test part's numbers against `ci/baseline.tsv` and its time against
     `ci/timing.tsv`, and the report, GLB and viewer well formed, and no validator bug on any part.
   - The CLI on the test parts (`testdata/*.stl`), with its JSON, GLB and HTML checked.
   - The extended set, the gallery and the private set (see "The sets" below).

Steps 1-5 run once, however many groups; `GALLERY_ONLY` skips them (a build instead) and every set but the gallery
and the private set.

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

## Per-part hints

`ci/hints.tsv` gives a part of any test set hints: `skip` leaves it out, `tol=<mm>` paints it with that tolerance
(as `untessellator --tol`), for a part whose mesh is known to be that coarse. Every hint says why on its line.

- A hint moves a part's numbers like a code change: regenerate the baselines with it and say so in the commit.
- A `tol=` hint is the last resort, for a part whose mesh the regions' own tolerances cannot read (its STEP itself a mesh).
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
