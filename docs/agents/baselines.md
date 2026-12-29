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

The gallery, the extended set, the annotated set and the regions have no baseline in git. `ci/regress.sh` paints them by
the merge base with `origin/master` and by the working tree, and says which parts are worse, by each set's own `compare`
(`tests/gallery/main.rs`, `tests/regression.rs`, `tests/gallery/regions.rs`). Never loosen those limits to pass.

- By itself it paints in the NG pipeline (what a user gets). `ci/check.sh` runs it on what the gate painted by the
  classic one, and `ci/region-check.sh` on the regions. A pull request must pass both pipelines.
- What needs approval is what the baseline's rules say (above): a trade-off, a longer `perimeter`, more `turns`. Once the
  user approved, the commit that is worse carries the trailer `Regress-accepted: <why>` (GitHub reads it too), with the
  parts and the reason in the pull request. `--accept "<why>"` records it on this machine alone, while iterating.
- In the NG pipeline it compares the work too (`work.md`), with an approval of its own: `Work-accepted: <why>`, or
  `--accept-work "<why>"` on this machine.
- `--against <the last release>` shows many small losses that each passed alone: run it before a release.
- A run is over the parts checked out, on both sides: after a submodule moved there is nothing new parts are compared
  with, and they are told as new.

## The status files

`status/gallery.tsv` and `status/annotated.tsv` are what a user gets of each gallery and annotated part from
`untessellator --solid`, in the default (NG) pipeline. They have no measures, only words, counts and one rounded share of the area, so a line
that moves is a change a user sees.

- Never edit them by hand: `ci/status.sh --group all --update`, committed with the change that moved them.
- A part that goes to a worse `step` (clean, warning, invalid, error: best first) or loses `faces` is a regression.
  Fix it; as a trade-off it needs the user's approval, like a baseline's.
- More faces `given up` with the same `step` and `faces` is a loss too: say why in the pull request.
- A new kind of defect in `comment` with the same `step` is to be explained in the pull request.

## Per-part hints

`ci/hints.tsv` gives a part of any test set hints: `skip` leaves it out, `tol=<mm>` paints it with that tolerance
(as `untessellator --tol`), for a part whose mesh is known to be that coarse. Every hint says why on its line.

- A hint moves a part's numbers like a code change: regenerate `ci/baseline.tsv` with it where the part is a test part, and say so in the commit.
- A `tol=` hint is the last resort, for a part whose mesh the regions' own tolerances cannot read (its STEP itself a mesh).
- Adding, changing or removing a hint needs the user's approval, like a trade-off. Never add one to hide a
  regression: a `skip` or a raised `tol` that makes a failing part pass is weakening the gate.

## The sets: test parts, extended, gallery, annotated

Each group runs four sets, the first against its baseline, the others against the merge base (`ci/regress.sh`):
- the test parts (`testdata/`, `ci/baseline.tsv`, above);
- the extended set (`stls_collection/unannotated/`, meshes without CAD, and the optional private
  `stls_collection_private/unannotated/` as `private/...`): measured like SampleBracket;
- the Untessellator Gallery (the `gallery` git submodule, 313 CAD parts: the 185 the studio matched and the 128 it
  missed, extracted to `target/gallery/` by `ci/gallery-extract.sh`): each scored face by face against its original
  STEP, and its deviation;
- the annotated set (`stls_collection/annotated/`: parts of the ABC dataset and SolidCraft's test shapes, each
  `input.ctm` and `original.step.zst`): scored like the gallery.

The gallery and the annotated set end with the parts to review (not face for face, or with area off their surfaces).

- Every set has the border fault columns too, and a rise in any of them is a regression.
- No freeform part runs in CI: of the gallery and the annotated set, only the parts whose STEP faces are all analytic
  (plane, cylinder, cone, sphere, torus) run, as no freeform surface is fitted. A part with a B-spline or other
  freeform face (a surface of revolution, an extrusion, an offset) is left out.
  `--freeform` takes them too, for a run that looks at them on purpose (compared with nothing).
- A part whose original STEP is itself a triangle mesh (90% or more of its faces a plane with three straight edges),
  or has no faces at all (`tests/gallery/step.rs`), has no design faces to score against: it is not annotated. Its
  face scores are 0 and left out of the summary, and it is reviewed on its deviation alone; the rest of its row is
  checked as usual.
- `ci/reviewed.tsv` lists gallery and annotated parts the user has looked at and accepted: they are left out of the
  "to review" list, and still compared. Add a part only when the user says it is reviewed,
  with the date and what was accepted.
- `GALLERY_ONLY=<id>,<id> ci/check.sh` runs some gallery and annotated parts (every group, unless `--group` says), and
  the extended parts whose names hold it, while iterating (it records nothing).
- A large part holds hundreds of bytes a triangle: the gallery and annotated parts paint at most 4 million triangles
  at once (`GALLERY_TRIANGLES`), a larger part alone.
- Don't modify `gallery/`. Moving the submodule to a newer gallery commit is a change of its own: bump it, run
  `ci/check.sh --group all`, and say which parts were added or removed.

## Test data

- Don't modify files in `testdata/`, `stls_collection/` or `stls_collection_private/`.
- The extended set lives in its own repository, `untessellator-rs_stls_collection`, a git submodule at
  `stls_collection/` (`git submodule update --init stls_collection`; `ci/check.sh` fetches it). To add to it:
  commit the meshes to that repository's `unannotated/<set>/` with their license and source in its
  `unannotated/README.md`, as `.stl` or as OpenCTM `.ctm` (`ctmconv in.stl out.ctm --method MG1 --level 9`: lossless,
  about a tenth of the size; never both for one part), move the submodule here to that commit, regenerate
  `sha256sum` of its `unannotated/*/*.stl` and `*.ctm` into `ci/extended.sha256`,
  and commit both together. Only add meshes whose license allows it.
- Its `annotated/<id>/` parts (the annotated set) hold `input.ctm` (MG1, level 9) and `original.step.zst`
  (`zstd -19 --long=27`; the tests read it with the `zstd` crate). `tools/fetch_abc.py` there gets more of the ABC
  dataset, checks them and packs them so; then move the submodule here.
- A mesh with no license to publish it goes to the private repository, `stls_collection_private`, an optional
  submodule at `stls_collection_private/` (`update = none`, so a clone without access skips it; fetch it with
  `git -c submodule.stls_collection_private.update=checkout submodule update --init stls_collection_private`), the
  same way, with `ci/extended-private.sha256`. Never copy its meshes into a public repository. Without it, the
  extended set skips its parts (`private/...`).
- To add a part: add the `.stl` (and a `.truth.json` if it's labelled), add it to `PARTS` in
  `tests/regression.rs`, regenerate the checksums with `sha256sum testdata/* > ci/testdata.sha256` and the
  baseline, and commit all of it together.
