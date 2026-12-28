---
name: pr
description: Send changes to master as a pull request, running only the checks that cover what changed. Use whenever work on this repository is to be pushed, sent upstream, submitted, shipped or deployed, or a pull request is to be opened or updated, and to decide which tests or CI a change needs before that.
---

# Send a change as a pull request

`master` takes changes only by pull request (GitHub refuses a direct push), merged by rebase: each commit lands on
`master` as it is written. Push and open the pull request only when the user asked for the change to be sent. Merge
only when they ask for that.

## 1. See what changed

```sh
git fetch origin
git status --short
git diff --stat origin/master      # and the untracked files that belong to the change
```

Take only the files of this change. Leave alone what was there before it: other edits, untracked files, a submodule
that moved. Ask if it is not clear whose an edit is.

## 2. Choose the checks

The full gate is slow. Run the least that would catch a mistake in this change, and say what you chose and why. Take
every row that applies:

| Changed | Run |
|---|---|
| Documents only: `*.md`, `docs/`, `rfc/` | nothing: go to step 3 |
| `.claude/`, `.gitignore` and the like, which no test reads | nothing but that the file parses |
| Any Rust | `cargo fmt --check`; `cargo clippy --release --workspace --all-targets -- -D warnings` |
| Fitters, geometry (`fit*.rs`, `surface.rs`, `geom.rs`) | `cargo test --release -p untessellator-core --lib`; `cargo test --release --test fits`; the painting row too |
| Patches, extrusions (`patch/`, `nurbs.rs`) | `cargo test --release -p untessellator-core --lib patch` (and `nurbs`); `cargo test --release --test patch`; `cargo test --release --test brep patch` |
| Solids (`brep.rs`, `brep/`) | `cargo test --release -p untessellator-core --lib brep`; `cargo test --release --test brep --test step_gate` |
| File formats (`untessellator-export`) | `cargo test --release -p untessellator-export`; `cargo test --release --test step_gate` |
| New loops, stages or large arrays | `cargo test --release --test watch --test memory` |
| Painting, or anything that can change how a part is painted | `GALLERY_ONLY=<id>,<id> ci/check.sh` on the parts concerned, then `ci/check.sh --group small,medium`; `ci/region-check.sh` after `painting.rs` |
| The NG pipeline (`*_ng.rs`, `pipeline.rs`, what both flows share) | `ci/regress.sh --group small,medium` |
| Painting, solids or the STEP writer and its checks: what `--solid` gives | `ci/status.sh --group all` (`--update` where a line moves as intended) |
| A refactor or a speed-up that must change no output | `ci/equivalence.sh origin/master` (`EQUIV_ONLY=` for some parts; also `--solid` for solids) |
| `web/*.js`, `*.html`, `*.css` | `node --test web/*.test.mjs`; a look at the page where it shows |
| `web/versions/` | `node --test web/versions/offline.test.mjs`; `python3 web/versions/assemble_test.py` |
| `web/wasm/` | `cargo fmt --check`, `cargo clippy` and `cargo test --features steps`, each with `--manifest-path web/wasm/Cargo.toml` |
| `tests/`, one file | that test |
| `ci/check.sh`, `tests/common/`, `Cargo.toml`, the toolchain | `ci/check.sh` |

A change to code that no row covers: find a test that reaches it (`grep` its name in `tests/` and the `tests` modules).
If there is none, add one, or say in the pull request that nothing covers it. That is not a reason to skip.

**Run everything (`ci/check.sh --group all`) only when**
- a baseline is regenerated, a hint, a tolerance or a work budget changes;
- the painting of large parts may change, and the small and medium ones do not show it;
- it is a release;
- or the user asks.

A regression in a chosen check is a reason to look wider: the part, then its group, then everything (`AGENTS.md`).
Do not repeat a check that passed on the same code: a rebase that brings nothing to the files concerned needs none.

GitHub runs `ci/check.sh` (the small parts) on a pull request by itself, about ten minutes, and skips it when only
documents changed (`paths-ignore` in `.github/workflows/ci.yml`). So do not run the small parts here only to have them
run. It counts no work and has no private parts: a painting change needs its run here.
Never put `[skip ci]` in a commit: merged by rebase, it would skip the workflows on `master` too, the page's among them.

What needs the user's approval still does, before the pull request (`AGENTS.md`: trade-offs, a longer outline, a set's
work above 1.02x, hints). No check is skipped to avoid a failure.

## 3. Commit on a branch

```sh
git switch -c <short-name> origin/master    # uncommitted edits come along; if git refuses, stop and look
git add <the files of this change>
git diff --cached --stat                    # only this change
git commit
```

One commit a change, in the style of `git log`: what it does, and which numbers moved and why. Already on a branch of
its own: commit there. Behind `master`: `git rebase origin/master`.

## 4. Push and open it

```sh
git push -u origin <short-name>
gh pr create --base master --title "<what changes>" --body-file <file>
```

The body: what changes for whoever uses it, then `## Checks`: each check run with its result, and what was not run and
why ("documents only: no checks"). Never list a check that was not run. Private parts go by their id, never their mesh.

To update it, commit and push to the same branch, run again only what the new edits touch, and correct `## Checks`.

## 5. Report

Give the link, the checks run and skipped, and what CI says (`gh pr checks <number>`). Wait for CI in the background,
not by polling. If it fails, read the failing step (`gh run view <id> --log-failed`), fix the cause and push again.

Merge, once asked: `gh pr merge <number> --rebase`, when the checks that ran have passed.
