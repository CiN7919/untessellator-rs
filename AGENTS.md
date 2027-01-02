# Working on untessellator-rs

Rules for coding agents (and people). The details are in `docs/agents/`: read what the task needs before starting, and
whole (where a tool cuts a file short, read it by `offset` and `limit`).

| Before | Read |
|---|---|
| changing `crates/` | `core.md` (what each crate holds), `safety.md` (no panics, the watch, the tolerance) |
| changing patches or extrusions | `patches.md` too |
| changing `web/` | `web.md` |
| running or changing tests or the gate | `testing.md` |
| changing baselines, hints or test data, adding parts | `baselines.md` |
| acting on a failed work check, changing a budget | `work.md` |
| `ci/perf.sh`, `ci/seam-check.sh` (on request only) | `on-request.md` |

## Changes go to `master` by pull request, with the checks that cover them

Every change goes by a pull request, never a direct push: follow the `pr` skill (`.claude/skills/pr/SKILL.md`; read it
where skills are not loaded by themselves). It holds the table of which checks cover which change.

```sh
ci/check.sh --quick                 # while iterating (no CLI step)
ci/check.sh                         # the small parts: what GitHub runs on a pull request
ci/check.sh --group small,medium    # a change to the painting
ci/check.sh --group all             # a release, a regenerated baseline, or when asked: slow
```

- Run the least that covers the change, not the whole gate by habit. Documents alone: no checks.
- Code always gets the checks that cover it. Say in the pull request which ran, and what was not run and why.
- On failure fix the cause; never weaken the gate. When reporting, name the checks passed and paste the last lines;
  if one that covers the change could not run, say so and don't push.
- Iterate cheapest first: `cargo test --release --lib --test fits`, then `ci/check.sh --quick`,
  `GALLERY_ONLY=<id>,<id> ci/check.sh` for painting changes. For a regression, check that part alone first, then its
  group, then everything. Stop a run as soon as a regression prints.

## Crates (keep each to its part)

- `untessellator-core`: math only, embeddable. No files, processes, clocks, output, env vars or threads of its own.
  Modules use `super::`, never `crate::` (mirrored into SolidCraft's `mesh-fit`).
- `untessellator-export`: file formats (STEP written, read and measured); reads files only through `stl::load`; no
  processes.
- `untessellator-shapes`: meshes made, not stored, for the tests and the page's Generate; no other crate uses it.
- root `untessellator`: CLI, tests, CI scripts.
- `web/`: the browser page (`web/README.md`); its crate `web/wasm` (`untessellator-web`, feature `steps` for the
  debug module) is a workspace of its own, outside the root one. The gate checks it (fmt; clippy native and wasm32,
  both feature sets; tests with `steps`) and the page's scripts (Node parses them).
- Core, export and shapes must build for WebAssembly: nothing that needs threads, files, clocks or env (outside `stl::load`).
- A refactor changes no output: check with `ci/equivalence.sh <commit>` (also `--solid` for solid changes).
- After any change to `painting.rs` or `painting/classic*`, run `ci/region-check.sh`.
- After a change to the painting, the solids or their checks, run `ci/status.sh --group all`; where `status/gallery.tsv` or
  `status/annotated.tsv` moves as intended, `--update` it and commit it with the change.

## Core: no panics, always stoppable

- No `unwrap`, `expect`, `panic!`, `assert*!`, `unreachable!`, `todo!`, `unimplemented!` outside `#[cfg(test)]`.
  Errors go back to the caller; untrusted input gets an error or empty answer. Floats compare with `geom::cmp_f64`
  / `total_cmp`; poisoned locks are recovered. Never allow the lints away.
- No loop or recursion over 1000 iterations without asking the watch (`spans`, `watched`, `indices`, `map`,
  `ticks`). Every input-sized array or map is counted (`hold`, `charge`). Once stopped, discard the result: check
  `watch.stopped()` before indexing. Cost ≤ 1-2% CPU. New stage arrays go into `tests/watch.rs` and `tests/memory.rs`.
- Clippy `-D warnings`; an `allow` needs a reason on the line (`needless_range_loop` for parallel-array loops).
  Library crates forbid `unsafe`.

## Design rule: short, smooth outlines within tolerance

Outline (`perimeter`, `turns`) outranks a fraction of a micrometre of deviation. Handle tolerance generically through
the regions' own tolerances, not `tol=` hints. Core comments explain geometry, never cite parts; no tuning to the set.

## Baselines, work, hints: what needs approval

- The test parts have a baseline, `ci/baseline.tsv`. The other sets have none: `ci/regress.sh` compares them with the
  merge base (in the gate by the classic pipeline, by itself by NG). What is worse there is approved as below, and the
  commit says so with the trailer `Regress-accepted: <why>`; never write it without the user's approval.
- The NG pipeline's work is compared by `ci/regress.sh` too, by the limits below; the trailer for a slowdown the user
  approved is `Work-accepted: <why>`, never covered by the other.
- Never edit the baseline by hand; never regenerate it to make a failure go away. Regenerate
  only for an intended improvement (`ci/check.sh --group all --update`), commit it with the change, and say which
  numbers moved and why.
- A trade-off (some parts better, some worse) needs the user's approval, except worst/RMS deviation rising by less
  than 0.001 mm absolute. A longer `perimeter` or more `turns` always needs approval.
- Never loosen tolerances in `tests/regression.rs` or `tests/truth.rs`.
- Speed is judged by work, never time: the gate counts each painting part's user-space instructions and compares
  them with a reference cached outside the clone (the nearest ancestor's record). A set above 1.02x its reference
  fails, a part above 2x; a set above 1.02x needs the user's approval or another solution, never a new record to get
  a slower change through. `--update` writes the baseline, not work; `--update-work` records work over a limit, and is
  only for a slowdown the user approved. Changing a work budget (5.8e10 / 1.2e11 / 3.5e11 instructions by group)
  needs approval. `ci/perf.sh` compares two arbitrary builds, or records functions (`--record`), on request only.
- Adding, changing or removing a hint in `ci/hints.tsv` needs approval; never one that hides a regression.
- Add a part to `ci/reviewed.tsv` only when the user says it is reviewed.

## Test data

Don't modify `testdata/`, `stls_collection/`, `stls_collection_private/` or `gallery/`. Never copy private meshes
into a public repository. Adding parts or moving a submodule: see
`docs/agents/baselines.md`.

## Context

A Rust port of the Untessellator studio's geometry (`../Untessellator/js/`); `README.md` maps modules to sources.
The studio is the reference: compare results on the same parts when porting.
