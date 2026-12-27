# Checks run only on request

Read when the user asks for one of them. The rules that always apply are in `AGENTS.md`.

## Comparing two builds' work: `ci/perf.sh` (on request)

The gate compares a change with its reference by itself. `ci/perf.sh <base> [<work>]` is for comparing two arbitrary
builds, and for `--record`, when asked: it builds both alike (only the files the build reads, `Cargo.toml`,
`Cargo.lock`, `src/` and each crate's `Cargo.toml` and `src/`, copied and built in the shared cache,
`${UNTESSELLATOR_CACHE:-~/.cache/untessellator}/perf`, so no path moves the layout, a doc edit or a stray file
neither rebuilds nor enters `.git`, and clones share builds and runs), runs the CLI once per part under `perf stat`
(`ci/equivalence.sh`'s parts and hints, the classic and the NG flow, `PERF_ONLY` to filter; with `--solid` in
`PERF_FLAGS` SolidCraft is never started, and a build that knows `--allow-invalid` is given it, so that both write
every STEP file; a build with the B-rep check runs it, writing and checking the STEP file each round, so its solids'
work on refused parts is not a like-for-like comparison with a build from before) and compares user-space instructions, branches and cycles, part by part
and in total. Its reports go to `target/perf`.
- **Noise floor**: the base runs twice, the work once. A part changed only beyond 3x the larger of its own two base
  runs' difference and the set's root mean square of them; the total by the same rule. Some parts' counts switch
  between paths from run to run, so two base runs that agree prove little: a part beyond its floor but within 3x the
  largest base difference in the set is run twice more on each build (`PERF_CONFIRM`) and changed only when every
  work run lies beyond every base run. Only parts fully on their surfaces in the base's own report for that flow
  count (`deviation.on` shown as 100.0%); the others are named. The floors are of the order of 1e-6 per part and
  1e-5 for a total; the report prints its own.
- **Cycles** (in the same group when the machine counts them correctly beside instructions): the total against the
  base's own floor, time-like and secondary; `CYCLES` flags instructions within their floor with cycles beyond
  theirs. Its floor moves with the machine's load (percents, where instructions' is thousandths of one); the report
  calls it informational when its floor is above 2%.
- **Also reported**: user CPU time (secondary), the CLI's own peak resident memory (`/usr/bin/time` inside
  `perf stat`), page faults, context switches, migrations, and the context (commits, binary hashes, rustc, the release
  profile, CPU, kernel, perf, the load at start and end).
- **Runs belong to a binary**: `<cache>/perf/runs/<binary hash>/<machine>/<flow>/run1`, `run2`, ... The base takes
  runs 1 and 2, the work run 1, each reused when it exists with every counter counted now (`PERF_FRESH=1` measures
  both again); when both sides are the same binary the work takes a run the base does not use. Of each part only its
  counts and `deviation.on` are kept, not the painted output; the newest 8 binaries' builds and runs are kept, older
  ones removed (`PERF_KEEP`). One invocation at a time on the machine: a second waits for the first (a lock in the
  cache).
- **Cost**: three runs of the set and their confirmations, tens of CPU-minutes a flow; against a base measured
  before, one run of the set; nothing new to measure, only the probe and the report.
- **`--record <names>`**: instructions and cycles per function (`perf record`). The period follows the kernel's
  sample-rate limit, so each build is recorded `PERF_RECORD_RUNS` times (default 20) and the samples summed;
  functions are ordered by how far their move lies beyond its sampling error (the square root of their samples), and
  marked beyond 5 of it. Exact counts per function, with no sampling error, would take valgrind's callgrind.
- Each counter is probed alone at the start, then in the groups it will run in: one that is not supported, reads 0,
  or reads otherwise in company is left out and named, never shown as 0 (some VMs read several hardware events at
  once wrong while saying they ran all the time). With no counters at all (a hosted runner) it says so and exits 0.
- **Limits**: instructions are not time (a layout or cache effect changes time at equal instructions); counts compare
  only within one toolchain and one CPU; only CLI runs are measured; no split by stage (`--record` gives functions).
  What varies from run to run is the counter and the memory layout (which changes the count, never the output).

## The page's seam tracker against the truth: `ci/seam-check.sh` (on request)

Not part of the gate. It measures how well `web/seam.js` tracks the smooth borders between CAD faces, from one base
edge, on the gallery, the private set and the testdata parts with a truth file.
- `ci/seam-check.sh --name <name>` dumps the truth once (`tests/gallery/seams.rs`, an ignored test: each part's
  facets as the page hands them to `readMesh`, float32 in the file's order, and each facet's face from `label`; to
  `target/seam-truth/<set>/`, kept between runs, `SEAM_FRESH=1` dumps again), then runs `ci/seam-check.mjs` over it.
  The private set is read in place, from `stls_collection_private/annotated/` or the folder `SEAM_PRIVATE` names;
  its dump never leaves `target/`.
- A border is a chain of non-crease mesh edges between the same two faces, four edges or more; borders touching a
  facet of no face (freeform) and staircases (labels stepping across slivers) are left out and counted. Each is
  tracked from its two end edges and its middle edge, and each side of the base edge is classed: exact, ran on (along
  another border, or into a face), early (with the stop reason) or wrong; by the border's curve (line, circle, other)
  and surface pair, with the fit and the candidates `choose` weighed where it failed. The head of `ci/seam-check.mjs`
  defines it all.
- Output: `target/seam-check/<name>.tsv`, one row a side in a fixed order, nothing timed, and a printed summary.
  `--fixes` also measures a stop at the border's end for sides that ran on and one more base edge for the others
  (minutes more). `--options '<json>'` hands an options object to `solve` (and to `choose` where a failing step is
  replayed: `'{"harmonic":false}'` measures the tracker without its harmonics), `--tracker <file>` measures another
  `seam.js`, and `--compare a.tsv b.tsv` prints the class transitions between two runs and every side that changed:
  run it before and after a tracker change. A tracker that exports `stats` has its harmonic counts per choice
  printed (the work its harmonics add).
