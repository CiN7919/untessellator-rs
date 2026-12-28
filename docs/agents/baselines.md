# Baselines, hints and test sets in detail

Read before changing baselines, hints or test data, or adding parts. The rules that always apply are in `AGENTS.md`.

## No regressions: the baseline

`ci/baseline.tsv` holds, per test part:
- group and type counts
- worst and RMS deviation (× the diagonal)
- the area share on its surface, doubtful, likely wrong and with no surface
- clean and typed shares and faces found whole, for labelled parts
- the outline's length (`perimeter`) and turning (`turns`), and the true faces' (`*_truth`) for labelled parts
- the borders' faults (`brep::conflicts`, as the CLI and the web page warn of them; lower is better): border vertices
  off the intersection of their surfaces (`border_off`), those where the two surfaces do not meet (`border_open`),
  corners whose surfaces do not meet (`corners_open`), and neighbouring pairs the painter's merge test holds as one
  (`split_pairs`)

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

## Regressions with no baseline: `ci/regress.sh`

It paints the gallery and the private set by the merge base and by the working tree, in the NG pipeline (what a user
gets), and compares the two with the gate's `compare`. The gate and its baselines are of the classic pipeline, so a
change to NG alone moves nothing there: this is what sees it. A pull request must pass both; GitHub runs the gallery's
small parts. `--flow classic` measures what the gate does: where those two disagree on the same change, say so to the
user, as one of them is wrong.

- What needs approval is the same. `--accept "<why>"` records on this machine that the user approved what is worse
  between these two contents. For GitHub, the commit that is worse carries the trailer `Regress-accepted: <why>`. Either
  only after the user approved, with the parts and the reason in the pull request too.
- `--against <the last release>` shows many small losses that each passed alone.
- The test parts and the extended set are not in it: `ci/baseline.tsv` and `ci/extended-baseline.tsv` hold them, and
  the tolerances they are painted at.

## The status file

`status/gallery.tsv` is what a user gets of each gallery part from `untessellator --solid`, in the default (NG)
pipeline; the baselines above are of the classic one. It has no measures, only words and whole numbers, so a line
that moves is a change a user sees.

- Never edit it by hand: `ci/status.sh --group all --update`, committed with the change that moved it.
- A part that goes to a worse `step` (clean, warning, invalid, error: best first) or loses `faces` is a regression.
  Fix it; as a trade-off it needs the user's approval, like a baseline's.
- A new kind in `diag` with the same `step` is to be explained in the pull request.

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

- Every set's baseline has the border fault columns too, and a rise in any of them is a regression (a fall a note in
  the gallery and the private set). A baseline written before a column was added (new columns go last) reads it as
  NaN, compared with nothing, until it is regenerated.
- Every baseline follows the same rules as `ci/baseline.tsv`: never edit it by hand, regenerate it
  (`ci/check.sh --group all --update`) only for an intended change, commit it with that change, and get the user's
  approval for a trade-off. An update of some groups rewrites those parts' rows and keeps the others'.
- No freeform part runs in CI: of the gallery and the private set, only the parts whose STEP faces are all analytic
  (plane, cylinder, cone, sphere, torus) run, as no freeform surface is fitted. A part with a B-spline or other
  freeform face (a surface of revolution, an extrusion, an offset) is left out, its baseline row kept unchecked.
  `--freeform` takes them too, for a run that looks at them on purpose; the gate does not by default.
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
