#!/usr/bin/env bash
# The CI gate for untessellator-rs. It must end with "CI passed".
#
#   ci/check.sh                         the small parts: run it while working, and it is what a CI runner runs
#   ci/check.sh --group small,medium    a change to the painting
#   ci/check.sh --group all             a release, or regenerated baselines (which checks a change needs:
#                                       .claude/skills/pr/SKILL.md)
#   ci/check.sh --group medium          the medium parts alone (any list of small, medium, large; all)
#   ci/check.sh --quick                 without the CLI end-to-end step (while iterating)
#   ci/check.sh --freeform              also the parts whose original STEP has freeform faces (B-spline, revolution,
#                                       extrusion, offset): left out by default, as no freeform surface is fitted
#   ci/check.sh --group all --update    regenerate ci/baseline.tsv for the groups run (intended changes only: AGENTS.md);
#                                       writes no work over a limit (the work in an update: docs/agents/work.md)
#   ci/check.sh --update-work           record the work even over its limits, marked accepted: only for a slowdown
#                                       the user approved (AGENTS.md); with --update, the baseline too
#   ci/check.sh --planes full           the plane check over every gallery and annotated part (default: simple, the ten
#                                       parts of ci/planes/simple-parts.txt; full with --group all; none to skip it)
#   GALLERY_ONLY=00005663,00000378 ci/check.sh  only the gallery and annotated parts whose id contains one of these
#                                               (every group unless --group says), after a build: no other step
#   GALLERY_JOBS=4 ci/check.sh          gallery and annotated parts painted at once (default: every core);
#   GALLERY_TRIANGLES=2000000           and at most these triangles at once (default 4 million: a large part alone)
#
# A part's group is its size: small up to 20,000 triangles, medium up to 100,000, large above (tests/common/groups.rs).
# Each group runs every set: the test parts (truth, regression against ci/baseline.tsv, the CLI end to end), the
# extended set (stls_collection/unannotated/, and the optional private stls_collection_private/unannotated/), the gallery (the
# `gallery` submodule, scored face by face against each part's STEP) and the annotated set
# (stls_collection/annotated/, scored the same). These have no baseline: ci/regress.sh compares what was
# painted with the commit the tree comes from (its merge base with origin/master). Of the gallery and the annotated set, only
# the parts whose STEP faces are all analytic run (tests/common/groups.rs; --freeform takes the others too, compared with
# nothing). The groups run in order, small first, and the gate stops at the first
# failing step, so a problem in the small parts stops it before the larger ones run.
#
# After the groups, the plane check (tests/gallery/planes.rs): the plane detection (PD) alone against each part's STEP
# planes, its report written to target/planes/<simple|full>.txt. It fails only when a part cannot be read.
#
# Before the groups: test data checksums, formatting, build without warnings, WebAssembly (the library built for the
# browser and WASI, and a painting under Node's WASI the same as native), clippy (every warning an error), the unit
# tests, the web page (web/: its crate formatted, linted natively and for the browser, tested; its scripts parsed).
#
# Work, not time: each painting part's work is its thread's user-space instructions (tests/common/work.rs), compared
# with the reference in the work cache outside the clone (${UNTESSELLATOR_CACHE:-~/.cache/untessellator}/work, keyed
# by the content that decides the work: ci/work.sh). A set fails above 1.02 x its reference's total, a part above
# 2 x its own; a passing run records itself there. Nothing here depends on the time: no step is stopped for taking
# long, only for hanging (ci/guard.sh, and the tests' watchdog). Where no counter opens (a CI runner: CI set; another
# OS; UNTESSELLATOR_WORK=off) no work is checked, and the run says so.
set -euo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."

quick=0 update=0 update_work=0 freeform=0 groups="" planes=""
while [[ $# -gt 0 ]]; do
  case $1 in
    --quick) quick=1 ;;
    --update) update=1 ;;
    --update-work) update_work=1 ;;
    --freeform) freeform=1 ;;
    --group) groups=${2:?--group needs small, medium, large or all}; shift ;;
    --group=*) groups=${1#--group=} ;;
    --planes) planes=${2:?--planes needs simple, full or none}; shift ;;
    --planes=*) planes=${1#--planes=} ;;
    *) echo "unknown argument: $1 (see the top of $0)" >&2; exit 2 ;;
  esac
  shift
done
only=${GALLERY_ONLY:-}
[[ -n $groups ]] || { [[ -n $only ]] && groups=all || groups=small; }
# the groups to run, in order
run_groups=()
for g in small medium large; do
  [[ ",$groups," == *",$g,"* || ",$groups," == *",all,"* ]] && run_groups+=("$g")
done
# the plane check: simple unless said, full with every group, none with GALLERY_ONLY
if [[ -z $planes ]]; then
  if [[ -n $only ]]; then planes=none; elif [[ ",$groups," == *",all,"* ]]; then planes=full; else planes=simple; fi
fi
[[ $planes =~ ^(simple|full|none)$ ]] || { echo "--planes: $planes is not simple, full or none" >&2; exit 2; }
for g in ${groups//,/ }; do
  [[ $g =~ ^(small|medium|large|all)$ ]] || { echo "--group: $g is not small, medium, large or all" >&2; exit 2; }
done
step() { printf '\n\033[1m== %s\033[0m\n' "$*"; }
fail() { printf '\n\033[31mCI FAILED: %s\033[0m\n' "$*" >&2; exit 1; }
# shellcheck source=ci/work.sh
source ci/work.sh
work_env
echo "groups: ${run_groups[*]}$([[ $freeform == 1 ]] && echo ', with the freeform parts')$([[ $update == 1 ]] && echo ', updating ci/baseline.tsv')$([[ $update_work == 1 ]] && echo ', accepting their work (a slowdown the user approved)')$([[ -n $only ]] && echo ", GALLERY_ONLY=$only")"

# Each test step: ci/guard.sh stops one that hangs (no CPU for 5 minutes, or more CPU than <seconds> on every core),
# and the tests' watchdog stops the run when a part's thread hangs (a TIMEOUT line; tests/common/work.rs). Neither
# fires from load: <seconds> is no time limit.
#   tests <name> <seconds> [VAR=value...] <cargo test arguments> -- <test arguments>
tests() {
  local name=$1 limit=$2; shift 2
  local envs=()
  while [[ $# -gt 0 && $1 == *=* && $1 != -* ]]; do envs+=("$1"); shift; done
  step "tests: $name"
  local log; log=$(mktemp)
  { env "${envs[@]}" RUSTFLAGS="-D warnings" ci/guard.sh "$limit" cargo test --release "$@" --nocapture 2>&1; echo "exit $?" >"$log.status"; } \
    | tee "$log" | grep -vE "^\s*(Compiling|Running|Finished|Doc-tests)" || true
  grep -q "^TIMEOUT" "$log" && fail "tests: $name: a part hung (see the TIMEOUT line above)"
  grep -q "^exit 124" "$log.status" && fail "tests: $name hung (see the STALLED or RUNAWAY line above)"
  rm -f "$log.status"
  grep -qE "^test result: FAILED|panicked at|^TIMEOUT|^error(\[E[0-9]+\])?:" "$log" && fail "tests: $name (see above)"
  grep -q "^test result: ok" "$log" || fail "tests: $name gave no results"
  rm -f "$log"
}

if [[ -z $only ]]; then
  step "test data unchanged (ci/testdata.sha256)"
  sha256sum --quiet -c ci/testdata.sha256 || fail "testdata differs from ci/testdata.sha256 (if intended: sha256sum testdata/* > ci/testdata.sha256)"
  untracked=$(comm -13 <(awk '{print $2}' ci/testdata.sha256 | sort) <(ls testdata/* | sort))
  [[ -z "$untracked" ]] || fail "testdata files missing from ci/testdata.sha256: $untracked"

  step "formatting"
  cargo fmt --check || fail "run cargo fmt"

  step "build (warnings are errors)"
  RUSTFLAGS="-D warnings" cargo build --release --workspace --all-targets || fail "build"

  step "WebAssembly: build, and paint the same as native under WASI"
  # WebAssembly (the browser's wasm32-unknown-unknown, WASI): the painting must give the same answers. The math
  # (untessellator-core), the formats (untessellator-export) and the shapes made (untessellator-shapes) are built for each. Needs the targets (rustup target add wasm32-unknown-unknown
  # wasm32-wasip1) and Node (node:wasi).
  for t in wasm32-unknown-unknown wasm32-wasip1; do
    rustup target list --installed 2>/dev/null | grep -qx "$t" || fail "the $t target is missing: rustup target add $t"
  done
  # both at once: the core is one unit of code, so one target's build leaves the other cores idle
  RUSTFLAGS="-D warnings" cargo build --release -p untessellator-core -p untessellator-export -p untessellator-shapes \
    --target wasm32-unknown-unknown --target wasm32-wasip1 || fail "build for WebAssembly"
  command -v node >/dev/null || fail "node is missing (it runs the WASI build)"
  RUSTFLAGS="-D warnings" cargo build --release --example paint_summary --target wasm32-wasip1 || fail "build the WASI example"
  # (the flags the build above had: with others the core is built again)
  native=$(RUSTFLAGS="-D warnings" ci/guard.sh 120 cargo run --release -q --example paint_summary) || fail "the example, natively"
  echo "native: $native"
  wasi=$(ci/guard.sh 300 node --no-warnings ci/wasi-run.mjs target/wasm32-wasip1/release/examples/paint_summary.wasm) \
    || fail "the example under WASI"
  echo "WASI:   $wasi"
  [[ "$native" == "$wasi" ]] || fail "WASI paints otherwise than native"

  step "no panics in untessellator-core (unwrap, expect, panic, assert: its lints in lib.rs)"
  # with the steps feature too: what records the painting's decisions is compiled only with it
  for features in "" steps; do
    cargo clippy --release -p untessellator-core --lib --features "$features" -- -D clippy::unwrap_used -D clippy::expect_used \
      -D clippy::panic -D clippy::todo -D clippy::unimplemented -D clippy::unreachable -D clippy::manual_assert \
      -D clippy::unwrap_in_result -D clippy::get_unwrap -A clippy::all \
      || fail "untessellator-core may panic (features: ${features:-none})"
  done
  # every file of the crate, its modules' folders too; a file of tests is one named tests.rs or *_tests.rs, and what
  # follows a module's #[cfg(test)]
  find crates/untessellator-core/src -name '*.rs' -print0 | sort -z | xargs -0 awk '
    FNR == 1 { tests = FILENAME ~ /(\/|_)tests\.rs$/ } /^#\[cfg\(test\)\]/ { tests = 1 }
    !tests && /(^|[^_a-z])(debug_)?assert(_eq|_ne)?!/ { print FILENAME ":" FNR ": " $0; bad = 1 } END { exit bad }' \
    || fail "an assert in untessellator-core outside its tests: return an error to the caller instead"

  step "clippy, every warning an error (SolidCraft's lints: [workspace.lints] in Cargo.toml)"
  cargo clippy --release --workspace --all-targets -- -D warnings
  # the core as an embedder takes it, without its default features, and with each alone: nothing outside a feature's
  # modules may need them, or be there only for them
  for features in "" classic seams validate; do
    cargo clippy --release -p untessellator-core --all-targets --no-default-features --features "$features" -- -D warnings \
      || fail "untessellator-core without its default features (features: ${features:-none})"
  done

  tests "unit (every crate), fitters, validator, solids, memory, patches, freeform faces, zstd STEP, the CLI's STEP gate" 120 \
    --workspace --lib --test fits --test explore --test validate --test brep --test memory --test patch --test freeform --test gallery \
    --test step_gate --
  tests "steps: the painting's decisions played back, exploring's order (the steps feature)" 120 --features steps --test steps --test explore --

  step "the core as a module of another crate, no feature left (ci/mirror.py)"
  python3 ci/mirror_test.py || fail "ci/mirror_test.py: what the copy leaves of each form of gate"
  ci/mirror.py --check || fail "the core's copy for another crate does not pass (see above; its files are the core's, without its features)"

  step "web page: its crate (web/wasm) formatted, linted natively and for the browser, both builds; its scripts parse; the seam tracker's tests"
  # web/wasm is a workspace of its own (web/build.sh), so the steps above do not reach it; the page's module and its
  # debug module (the steps feature) each linted (clippy: a check, no codegen) natively with the tests and for
  # wasm32-unknown-unknown, every warning an error; the tests run once, on the debug build (it has every test of the
  # other and its own: built once, not twice)
  web=web/wasm/Cargo.toml
  cargo fmt --check --manifest-path "$web" || fail "run cargo fmt --manifest-path $web"
  for features in "" steps; do
    cargo clippy --release --manifest-path "$web" --features "$features" --all-targets -- -D warnings \
      || fail "web/wasm: clippy (features: ${features:-none})"
    cargo clippy --release --manifest-path "$web" --features "$features" --lib --target wasm32-unknown-unknown -- -D warnings \
      || fail "web/wasm: clippy for wasm32-unknown-unknown (features: ${features:-none})"
  done
  # the page's scripts: worker.js a classic worker script, app.js, brep.js, edit.js, navcube.js, pan.js, barriers.js, lines.js, seam.js, track.js, curve.js, store.js, hints.js, steps.js, shapes.js and debugger.js ES modules (stdin, so that
  # Node takes each as said rather than by its file name)
  node --input-type=commonjs --check <web/worker.js || fail "web/worker.js does not parse as a script"
  for f in web/app.js web/brep.js web/edit.js web/navcube.js web/pan.js web/barriers.js web/lines.js web/seam.js web/track.js web/curve.js web/store.js web/hints.js web/steps.js web/shapes.js web/debugger.js; do
    node --input-type=module --check <"$f" || fail "$f does not parse as an ES module"
  done
  # the seam tracker's tests (synthetic curves and meshes: its harmonics, its tracking)
  node --test --test-reporter=dot web/seam.test.mjs || fail "web/seam.test.mjs: the seam tracker's tests"
  # the seam lines found by themselves, and a seam drawn over one (track.js)
  node --test --test-reporter=dot web/track.test.mjs || fail "web/track.test.mjs: the seam lines found"
  # the pan: the point grabbed stays under the cursor (pan.js)
  node --test --test-reporter=dot web/pan.test.mjs || fail "web/pan.test.mjs: the pan's tests"
  # the curves fitted through vertices, and the facets they part (curve.js)
  node --test --test-reporter=dot web/curve.test.mjs || fail "web/curve.test.mjs: the fitted curves' tests"
  # a patch's curves as the Edit state's Patch mode hands them to the module (lines.js)
  node --test --test-reporter=dot web/lines.test.mjs || fail "web/lines.test.mjs: a patch's curves' tests"
  # the model kept on the user's computer, across versions (store.js)
  node --test --test-reporter=dot web/store.test.mjs || fail "web/store.test.mjs: the model kept's tests"
  # the hints of the page's buttons: each button has one (hints.js)
  node --test --test-reporter=dot web/hints.test.mjs || fail "web/hints.test.mjs: the buttons' hints"
  # the workflow's steps: what each says, and which is next (steps.js)
  node --test --test-reporter=dot web/steps.test.mjs || fail "web/steps.test.mjs: the workflow's steps"
  # the shapes made from numbers: what the page keeps, asks and names (shapes.js)
  node --test --test-reporter=dot web/shapes.test.mjs || fail "web/shapes.test.mjs: Generate's tests"
  # the release picker of the site on GitHub Pages: its script, and the site of every release as it is laid out
  node --input-type=commonjs --check <web/versions/versions.js || fail "web/versions/versions.js does not parse as a script"
  node --input-type=commonjs --check <web/versions/offline.js || fail "web/versions/offline.js does not parse as a script"
  node --test --test-reporter=dot web/versions/offline.test.mjs || fail "web/versions/offline.test.mjs: the site without a network"
  python3 web/versions/assemble_test.py || fail "web/versions/assemble_test.py: the site of every release"
  # built without the link-time optimisation of the module the page loads (web/build.sh): most of the time was that
  tests "web page: its crate (the debug build: the steps feature)" 120 \
    CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 --manifest-path "$web" --features steps --
else
  step "build"
  RUSTFLAGS="-D warnings" cargo build --release --workspace --tests || fail "build"
fi

# --- the sets the groups run over ---------------------------------------------------------------------------------

ci/gallery-extract.sh || fail "the gallery parts (see above)"

# a collection's meshes: each set's STL and OpenCTM files (stl::load reads both)
meshes() { compgen -G "$1/unannotated/*/*.stl"; compgen -G "$1/unannotated/*/*.ctm"; true; }

step "stls_collection submodule"
if [[ ! -d stls_collection/unannotated || ! -d stls_collection/annotated ]]; then
  git submodule update --init stls_collection || fail "could not fetch the stls_collection submodule"
fi
git -C stls_collection log -1 --format='stls_collection at %h: %s'
[[ -z "$(git -C stls_collection status --porcelain -- unannotated annotated)" ]] \
  || fail "stls_collection/ has local changes (unannotated/, annotated/)"
sha256sum --quiet -c ci/extended.sha256 || fail "stls_collection/unannotated/ differs from ci/extended.sha256 (if intended: sha256sum stls_collection/unannotated/*/*.stl stls_collection/unannotated/*/*.ctm > ci/extended.sha256, leaving out a pattern with no match)"
untracked=$(comm -13 <(awk '{print $2}' ci/extended.sha256 | sort) <(meshes stls_collection | tr ' ' '\n' | sort))
[[ -z "$untracked" ]] || fail "extended files missing from ci/extended.sha256: $untracked"

step "stls_collection_private submodule (optional)"
# private meshes (no license to publish them): fetched when this checkout may clone it, else their parts are skipped
if [[ ! -d stls_collection_private/unannotated ]]; then
  GIT_TERMINAL_PROMPT=0 git -c submodule.stls_collection_private.update=checkout \
    submodule update --init stls_collection_private 2>/dev/null \
    || { git submodule deinit -q -f stls_collection_private 2>/dev/null || true; }
fi
if [[ -d stls_collection_private/unannotated ]]; then
  git -C stls_collection_private log -1 --format='stls_collection_private at %h: %s'
  [[ -z "$(git -C stls_collection_private status --porcelain -- unannotated)" ]] \
    || fail "stls_collection_private/unannotated/ has local changes"
  sha256sum --quiet -c ci/extended-private.sha256 \
    || fail "stls_collection_private/unannotated/ differs from ci/extended-private.sha256 (if intended: sha256sum stls_collection_private/unannotated/*/*.stl stls_collection_private/unannotated/*/*.ctm > ci/extended-private.sha256, leaving out a pattern with no match)"
  untracked=$(comm -13 <(awk '{print $2}' ci/extended-private.sha256 | sort) <(meshes stls_collection_private | tr ' ' '\n' | sort))
  [[ -z "$untracked" ]] || fail "private files missing from ci/extended-private.sha256: $untracked"
else
  echo "not available (no access, or no network): its parts are skipped"
fi

# A test part's group, as tests/common/groups.rs sorts it (small up to 20,000 triangles, medium up to 100,000): the
# test parts are binary STLs, their triangle count in the header.
group_of() {
  python3 -c 'import struct,sys
n = struct.unpack_from("<I", open(sys.argv[1], "rb").read(84), 80)[0]
print("small" if n <= 20000 else "medium" if n <= 100000 else "large")' "$1"
}

# The CLI on the group's test parts (but those ci/hints.tsv skips), and its outputs checked.
cli() {
  local group=$1 out; out=$(mktemp -d)
  step "CLI end to end ($group)"
  local skipped; skipped=$(awk -F'\t' '!/^#/ && $2 ~ /(^| )skip( |$)/ {print $1}' ci/hints.tsv)
  local files=()
  for f in testdata/*.stl; do
    grep -qxF "$(basename "$f" .stl)" <<<"$skipped" && continue
    [[ $(group_of "$f") == "$group" ]] && files+=("$f")
  done
  if [[ ${#files[@]} == 0 ]]; then echo "no test part in this group"; rm -rf "$out"; return; fi
  # [done/total] as each part finishes (they run at once): a count under a lock, beside the outputs
  echo 0 >"$out.count"
  printf '%s\0' "${files[@]}" | OUT="$out" COUNT="$out.count" TOTAL="${#files[@]}" ci/guard.sh 600 xargs -0 -n1 -P "$(nproc)" bash -c \
    'started=$SECONDS
     ./target/release/untessellator "$1" -o "$OUT" -q --classic || { echo "CLI failed on $1"; exit 1; }
     n=$(flock "$COUNT" bash -c "read k <\"\$0\"; echo \$((k + 1)) >\"\$0\"; echo \$((k + 1))" "$COUNT")
     printf "[%3d/%d] %s  %d s\n" "$n" "$TOTAL" "$(basename "$1")" $((SECONDS - started))' _ \
    || { rm -f "$out.count"; fail "CLI (see above)"; }
  rm -f "$out.count"
  python3 - "$out" <<'EOF' || fail "CLI outputs"
import json, os, struct, sys
out = sys.argv[1]
bad = []
for f in sorted(os.listdir(out)):
    p = os.path.join(out, f)
    stem, ext = os.path.splitext(f)
    if ext == '.json':
        r = json.load(open(p))
        n = sum(g['triangles'] for g in r['groups']) + r['unpainted']
        if n != r['triangles']: bad.append(f'{f}: {n} triangles in groups of {r["triangles"]}')
        for g in r['groups']:
            if (g['type'] is None) != (g['surface'] is None): bad.append(f'{f}: {g["name"]} type and surface disagree')
            if g['type'] and g['deviation']['verdict'] == 'none': bad.append(f'{f}: {g["name"]} typed but not measured')
        if abs(sum(r['deviation'][k] for k in ('on', 'maybe', 'off', 'none')) - 1) > 1e-9: bad.append(f'{f}: shares do not sum to 1')
        for x in ('glb',):
            if not os.path.exists(os.path.join(out, f'{stem}.{x}')): bad.append(f'{stem}.{x} missing')
    elif ext == '.glb':
        b = open(p, 'rb').read()
        magic, ver, length = struct.unpack_from('<4sII', b)
        if magic != b'glTF' or ver != 2 or length != len(b): bad.append(f'{f}: bad GLB header')
        jl = struct.unpack_from('<I', b, 12)[0]
        json.loads(b[20:20 + jl])
print(f'{len(os.listdir(out))} files checked')
if bad:
    print('\n'.join(bad)); sys.exit(1)
EOF
  rm -rf "$out"
}

# --- the groups, small first --------------------------------------------------------------------------------------

upd=(); [[ $update_work == 1 ]] && upd=(UPDATE_WORK=1)
upd_base=(); [[ $update == 1 ]] && upd_base=(UPDATE_BASELINE=1)
for g in "${run_groups[@]}"; do
  step "group: $g"
  sel=(UNTESSELLATOR_GROUPS="$g" UNTESSELLATOR_FREEFORM="$freeform")
  # a large part takes minutes
  long=1800; [[ $g == large ]] && long=14400
  if [[ -z $only ]]; then
    tests "truth: the labelled parts ($g)" 180 "${sel[@]}" --test truth --
    tests "regression against ci/baseline.tsv ($g)" 600 "${sel[@]}" "${upd[@]}" "${upd_base[@]}" \
      --test regression -- --exact no_regression_against_the_baseline
    [[ $quick == 1 ]] || cli "$g"
  fi
  # painted here, and compared with the merge base's below
  tests "the extended set ($g)" 900 "${sel[@]}" "${upd[@]}" --test regression -- --ignored --exact extended_painted
  tests "the gallery ($g)" "$long" "${sel[@]}" "${upd[@]}" --test gallery -- --ignored --exact gallery_painted
  tests "the annotated set ($g)" "$long" "${sel[@]}" "${upd[@]}" --test gallery -- --ignored --exact annotated_painted
  step "against the merge base ($g): ci/regress.sh"
  if [[ $freeform == 1 ]]; then
    echo "not compared with --freeform: ci/regress.sh takes the analytic parts"
  else
    ci/regress.sh --flow classic --group "$g" --painted || fail "worse than the merge base ($g; see above)"
  fi
done

# --- the plane check: the plane detection (PD) against the STEP's planes, its report in target/planes/<run>.txt --------
if [[ $planes != none ]]; then
  limit=900; [[ $planes == full ]] && limit=14400
  tests "planes: the plane detection against the STEP's planes ($planes, target/planes/$planes.txt)" "$limit" \
    UNTESSELLATOR_FREEFORM="$freeform" --test gallery -- --ignored --exact "planes::planes_$planes"
fi

printf '\n\033[32mCI passed\033[0m\n'
