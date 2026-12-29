# The work checks in detail

Read when a work check fails, or before changing the checks, a budget or `--update-work`. The rules that always apply are in `AGENTS.md`.

## Work is gated, not time

A part's work is the user-space instructions its painting thread runs, counted in the gate's own runs (no extra
run of any part): `tests/common/work.rs` opens a hardware counter on each painting thread (`perf_event_open`, the
calling thread alone, kernel excluded) where the CPU clock was read before. The core paints on the calling thread
only, so the count is the part's painting, whatever else the machine runs: two gates at once under a full CPU load
count what one does alone. The count is the part's whole closure (loading, painting, measuring, scoring). Its painting
repeats to about 1e-6, and with the tests' maps on the core's fixed hasher as well (`untessellator::hashing`) so did
the closure, over five runs of the test parts in a row. Between the gate's runs a part still moves by about 1e-4
(median), up to about 1% on the smallest parts, and a set's total by under 1e-3: what remains is not pinned down (it
moves with what the process did before and beside the part, likely the allocator's state). That is far within the
limits, so no slack is added.
- **The reference** is a record of each part's count, cached outside every clone, never in git:
  `${UNTESSELLATOR_CACHE:-~/.cache/untessellator}/work/<key>/<set>.tsv` (`testdata`, `extended-game`, `gallery`,
  `annotated`, `regions`). The key (`ci/work.sh`) is the content that decides the work: the files the tests are built
  from (`Cargo.*`, `src/`, `tests/`, each crate's `Cargo.toml` and `src/`), `ci/hints.tsv`, `ci/baseline.tsv` (the
  tolerances it records), the test data's checksums, the submodules' commits, `ci/gallery-extract.sh`; then the
  toolchain (`rustc -vV`) and the CPU. Clones with the same content share a record; a doc edit keeps it.
  The reference is the "before": a part's count in the record of the nearest first-parent ancestor commit (of other
  content) that has it; `ci/check.sh` passes them nearest first. This content's own record is used for a part only
  when it was accepted (`--update-work`) or no ancestor has the part, so a rerun is compared with what came before,
  never with itself. With no record at all the run records itself, compares nothing and says so.
- **The checks**, ratios of counts: a set fails when its total (over the parts both have) is above 1.02 x its
  reference's; a part fails above 2 x its own and is noted above 1.25 x. The gate prints, per set, the ratio, the
  commit the reference is from and the parts that moved most. A `GALLERY_ONLY` run checks the parts, not the total.
- **Recording**: a run of a whole set that fails nothing records its parts under its own key, keeping the parts it did
  not run (another group's). `--update` writes the test parts' baseline, not work: they paint without their recorded
  tolerances in an update (the tolerance game, `hints::paint`), so their work there is not a run's: neither compared
  nor recorded, the run after the update checks it. The other sets are checked as in any run. Only
  `--update-work` (`UPDATE_WORK=1`, also in `ci/region-check.sh`) records work over a limit, its parts marked
  accepted (later passing runs keep the mark): it is for a slowdown the user approved, and for nothing else; for the
  test parts, use it in a run without `--update`. Gates recording at once merge under a lock
  and write whole files, renamed into place.
- **The NG pipeline**: the gate's records are of the classic one. `ci/regress.sh` compares NG's counts with the merge
  base's, by the same limits (a set above 1.02 x, by group; a part above 2 x), and keeps them beside its results in the
  cache, by the CPU. Only parts that painted count: one past its budget has no count. A slowdown the user approved is
  said by the commit's trailer `Work-accepted: <why>` (`--accept-work` records it on this machine alone); `UPDATE_WORK`
  is not for it. Without a counter (GitHub) it says the work is not checked, so run it here.
- **Budgets**: every part has a fixed work budget, by its group: 5.8e10 instructions small, 1.2e11 medium, 3.5e11 large
  (`tests/common/work.rs`: the old 10, 20 and 60 CPU-seconds at the rate of the machine they were set on, the sets'
  instructions over their CPU-seconds, rounded up to two significant figures). They count the painting (`hints::paint`),
  not the part's loading and scoring, which its record counts too. Past it the part's watch cancels the painting and
  that part fails ("over its work budget"), the rest of the run going on. Where no counter opens the budgets are 10, 20
  and 60 CPU-seconds of the part's thread. `UNTESSELLATOR_CPU_BUDGET=off` lifts them for a run that looks at a slow part
  on purpose. A part over its budget is a processing problem to solve; changing a budget needs the user's approval, like
  a hint.
- A part stopped by a limit (its work budget or its memory quota) of the test parts does not stop an update: its baseline row is
  written empty (its triangles, every other column 0: 0%, no group). Against an empty row, a part still over its
  limit is a note, not a regression, and one that paints again is a note ("paints now"), not compared: regenerate
  to record it. A part with real numbers that runs into a limit is a regression. Any other error of a part (a
  validator bug, a mesh not of its STEP) still stops an update. In the other sets such a part is told, and
  `ci/regress.sh` fails it when it painted before.
- **Hangs**, never load: the tests' watchdog stops the run (a `TIMEOUT:` line, exit code 124) when a part's thread
  has done no work for 120 s of the wall clock (asleep, deadlocked: load slows a thread, never stops it) or has done
  more than its ceiling (a loop that never asks its watch): 3 x its budget; for the regions, which paint with no
  budget, 3 x its reference's work or the large budget, whichever is more, and with no reference (a first run on an
  empty cache) 10 x the large budget. `ci/guard.sh` wraps every step of the scripts: it stops a step whose processes
  used no CPU for 5 minutes, or more CPU-seconds than its limit x the cores (what it could use on an idle machine).
  No step has a time limit.
- When the counter had to share the hardware (perf scales its count by its enabled over running times), the part's
  line says `(scaled)` and the set's notes count such parts.
- **Without a counter** (a CI runner: `CI` set; another OS; no permission, `perf_event_paranoid` above 2; or
  `UNTESSELLATOR_WORK=off`) no work is checked or recorded, the run says so, the budgets are CPU seconds and the
  watchdog watches the thread's CPU clock.
- **On GitHub's runners** (`GITHUB_ACTIONS` set) the two long patch tests (`walls_anywhere_on_the_border` in
  the core's `patch/tests.rs`, `guides_found_on_freeform_faces` in `tests/patch/`) skip themselves and say so: they alone take most of the CPU
  the guard gives the unit tests there. They run wherever else the gate runs, so run
  the unit tests locally before sending a change to patches.

A set total above 1.02 x its reference needs the user's approval or another solution: never record again, nor use
`--update-work`, to get a slower change through without it. Nothing here is in git: the reports (`target/coverage/`,
`target/planes/`) keep no time and no count, so a run that changes no result leaves the tree clean; the times are printed
only.
