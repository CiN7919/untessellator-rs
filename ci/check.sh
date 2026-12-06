#!/usr/bin/env bash
# The CI gate for untessellator-rs. It must end with "CI passed".
#
#   ci/check.sh                         the small parts: run it while working, and it is what a CI runner runs
#   ci/check.sh --group small,medium    before every commit
#   ci/check.sh --group all             before every push and release
#   ci/check.sh --group medium          the medium parts alone (any list of small, medium, large; all)
#   ci/check.sh --quick                 without the CLI end-to-end step (while iterating, never before a commit)
#   ci/check.sh --freeform              also the parts whose original STEP has freeform faces (B-spline, revolution,
#                                       extrusion, offset): left out by default, as no freeform surface is fitted
#   ci/check.sh --group all --update    regenerate the baselines of the groups run (intended changes only: AGENTS.md)
#   GALLERY_ONLY=00005663,p-0000 ci/check.sh    only the gallery and private parts whose id contains one of these
#                                               (every group unless --group says), after a build: no other step
#   GALLERY_JOBS=4 ci/check.sh          gallery and private parts painted at once (default: every core);
#   GALLERY_TRIANGLES=2000000           and at most these triangles at once (default 4 million: a large part alone)
#
# A part's group is its size: small up to 20,000 triangles, medium up to 100,000, large above (tests/common/groups.rs).
# Each group runs every set: the test parts (truth, regression against ci/baseline.tsv, the CLI end to end), the
# extended set (stls_collection/, and the optional private stls_collection_private/unannotated/, against
# ci/extended-baseline.tsv), the gallery (the `gallery` submodule, scored face by face against each part's STEP,
# against ci/gallery-baseline.tsv) and the private annotated set (stls_collection_private/annotated/, where it is
# checked out, against ci/private-baseline.tsv). Of the gallery and the private set, only the parts whose STEP faces
# are all analytic run (tests/common/groups.rs; --freeform takes the others too). The groups run in order, small first, and the gate stops at the first
# failing step, so a problem in the small parts stops it before the larger ones run.
#
# Before the groups: test data checksums, formatting, build without warnings, WebAssembly (the library built for the
# browser and WASI, and a painting under Node's WASI the same as native), clippy (every warning an error), the unit
# tests.
set -euo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."

quick=0 update=0 freeform=0 groups=""
while [[ $# -gt 0 ]]; do
  case $1 in
    --quick) quick=1 ;;
    --update) update=1 ;;
    --freeform) freeform=1 ;;
    --group) groups=${2:?--group needs small, medium, large or all}; shift ;;
    --group=*) groups=${1#--group=} ;;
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
for g in ${groups//,/ }; do
  [[ $g =~ ^(small|medium|large|all)$ ]] || { echo "--group: $g is not small, medium, large or all" >&2; exit 2; }
done
step() { printf '\n\033[1m== %s\033[0m\n' "$*"; }
fail() { printf '\n\033[31mCI FAILED: %s\033[0m\n' "$*" >&2; exit 1; }
echo "groups: ${run_groups[*]}$([[ $freeform == 1 ]] && echo ', with the freeform parts')$([[ $update == 1 ]] && echo ', updating their baselines')$([[ -n $only ]] && echo ", GALLERY_ONLY=$only")"

# Each test step: `timeout` stops one that hangs, and a part that runs past its own limit stops the run (a TIMEOUT
# line; tests/common/timing.rs: painting time is CPU time, so other work on the machine does not count).
#   tests <name> <seconds> [VAR=value...] <cargo test arguments> -- <test arguments>
tests() {
  local name=$1 limit=$2; shift 2
  local envs=()
  while [[ $# -gt 0 && $1 == *=* && $1 != -* ]]; do envs+=("$1"); shift; done
  step "tests: $name"
  local log; log=$(mktemp)
  { env "${envs[@]}" RUSTFLAGS="-D warnings" timeout "$limit" cargo test --release "$@" --nocapture 2>&1; echo "exit $?" >"$log.status"; } \
    | tee "$log" | grep -vE "^\s*(Compiling|Running|Finished|Doc-tests)" || true
  grep -q "^TIMEOUT" "$log" && fail "tests: $name: a part ran past its time limit (see the TIMEOUT line above)"
  grep -q "^exit 124" "$log.status" && fail "tests: $name took more than $limit s"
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
  # WebAssembly may start no threads (the browser's wasm32-unknown-unknown, WASI): the painting must still give the
  # same answers. The math (untessellator-core, also without its `parallel` feature) and the formats
  # (untessellator-export) are built for both. Needs the targets (rustup target add wasm32-unknown-unknown
  # wasm32-wasip1) and Node (node:wasi).
  for t in wasm32-unknown-unknown wasm32-wasip1; do
    rustup target list --installed 2>/dev/null | grep -qx "$t" || fail "the $t target is missing: rustup target add $t"
    RUSTFLAGS="-D warnings" cargo build --release -p untessellator-core -p untessellator-export --target "$t" \
      || fail "build for $t"
    RUSTFLAGS="-D warnings" cargo build --release -p untessellator-core --no-default-features --target "$t" \
      || fail "build for $t without the parallel feature"
  done
  command -v node >/dev/null || fail "node is missing (it runs the WASI build)"
  RUSTFLAGS="-D warnings" cargo build --release --example paint_summary --target wasm32-wasip1 || fail "build the WASI example"
  native=$(timeout 120 cargo run --release -q --example paint_summary) || fail "the example, natively"
  echo "native: $native"
  # rayon's global pool as it is, and of 4 threads: WASI can start none, so it runs on the calling thread
  for threads in "" RAYON_NUM_THREADS=4; do
    label=${threads:-"the global pool as it is"}
    wasi=$(timeout 300 node --no-warnings ci/wasi-run.mjs target/wasm32-wasip1/release/examples/paint_summary.wasm \
      $threads) || fail "the example under WASI, $label"
    echo "WASI:   $wasi  ($label)"
    [[ "$native" == "$wasi" ]] || fail "WASI paints otherwise than native, $label"
  done

  step "no panics in untessellator-core (unwrap, expect, panic, assert: its lints in lib.rs)"
  cargo clippy --release -p untessellator-core --lib -- -D clippy::unwrap_used -D clippy::expect_used -D clippy::panic \
    -D clippy::todo -D clippy::unimplemented -D clippy::unreachable -D clippy::manual_assert -D clippy::unwrap_in_result \
    -D clippy::get_unwrap -A clippy::all
  awk 'FNR == 1 { tests = FILENAME ~ /\/tests\.rs$/ } /^#\[cfg\(test\)\]/ { tests = 1 }
    !tests && /(^|[^_a-z])(debug_)?assert(_eq|_ne)?!/ { print FILENAME ":" FNR ": " $0; bad = 1 } END { exit bad }' \
    crates/untessellator-core/src/*.rs \
    || fail "an assert in untessellator-core outside its tests: return an error to the caller instead"

  step "clippy, every warning an error (SolidCraft's lints: [workspace.lints] in Cargo.toml)"
  cargo clippy --release --workspace --all-targets -- -D warnings

  tests "unit (every crate), fitters, freeform forms, joining, validator, solids, memory, zstd STEP" 120 \
    --workspace --lib --test fits --test freeform --test join --test validate --test brep --test memory --test gallery --
else
  step "build"
  RUSTFLAGS="-D warnings" cargo build --release --workspace --tests || fail "build"
fi

# --- the sets the groups run over ---------------------------------------------------------------------------------

ci/gallery-extract.sh || fail "the gallery parts (see above)"

# a collection's meshes: each set's STL and OpenCTM files (stl::load reads both)
meshes() { compgen -G "$1/unannotated/*/*.stl"; compgen -G "$1/unannotated/*/*.ctm"; true; }

step "stls_collection submodule"
if [[ ! -d stls_collection/unannotated ]]; then
  git submodule update --init stls_collection || fail "could not fetch the stls_collection submodule"
fi
git -C stls_collection log -1 --format='stls_collection at %h: %s'
[[ -z "$(git -C stls_collection status --porcelain -- unannotated)" ]] \
  || fail "stls_collection/unannotated/ has local changes"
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
  [[ -z "$(git -C stls_collection_private status --porcelain -- unannotated annotated)" ]] \
    || fail "stls_collection_private/ has local changes (unannotated/, annotated/)"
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
  printf '%s\0' "${files[@]}" | OUT="$out" COUNT="$out.count" TOTAL="${#files[@]}" timeout 600 xargs -0 -n1 -P "$(nproc)" bash -c \
    'started=$SECONDS
     ./target/release/untessellator "$1" -o "$OUT" -q || { echo "CLI failed on $1"; exit 1; }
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
        for x in ('glb', 'html'):
            if not os.path.exists(os.path.join(out, f'{stem}.{x}')): bad.append(f'{stem}.{x} missing')
    elif ext == '.glb':
        b = open(p, 'rb').read()
        magic, ver, length = struct.unpack_from('<4sII', b)
        if magic != b'glTF' or ver != 2 or length != len(b): bad.append(f'{f}: bad GLB header')
        jl = struct.unpack_from('<I', b, 12)[0]
        json.loads(b[20:20 + jl])
    elif ext == '.html':
        h = open(p).read()
        if '__GLB__' in h or '__REPORT__' in h or 'three@0.160.0' not in h: bad.append(f'{f}: viewer incomplete')
print(f'{len(os.listdir(out))} files checked')
if bad:
    print('\n'.join(bad)); sys.exit(1)
EOF
  rm -rf "$out"
}

# --- the groups, small first --------------------------------------------------------------------------------------

upd=(); [[ $update == 1 ]] && upd=(UPDATE_BASELINE=1)
for g in "${run_groups[@]}"; do
  step "group: $g"
  sel=(UNTESSELLATOR_GROUPS="$g" UNTESSELLATOR_FREEFORM="$freeform")
  # a large part takes minutes
  long=1800; [[ $g == large ]] && long=14400
  if [[ -z $only ]]; then
    tests "truth: the labelled parts ($g)" 180 "${sel[@]}" --test truth --
    tests "regression against ci/baseline.tsv, time against ci/timing.tsv ($g)" 600 "${sel[@]}" "${upd[@]}" \
      --test regression -- --exact no_regression_against_the_baseline
    [[ $quick == 1 ]] || cli "$g"
    # the parts run one per core; each paints on its own thread (same result, no oversubscription)
    tests "the extended set against ci/extended-baseline.tsv ($g)" 900 "${sel[@]}" "${upd[@]}" RAYON_NUM_THREADS=1 \
      --test regression -- --ignored --exact extended_against_the_baseline
  fi
  tests "the gallery against ci/gallery-baseline.tsv ($g)" "$long" "${sel[@]}" "${upd[@]}" RAYON_NUM_THREADS=1 \
    --test gallery -- --ignored --exact gallery_against_the_baseline
  tests "the private set against ci/private-baseline.tsv ($g)" "$long" "${sel[@]}" "${upd[@]}" RAYON_NUM_THREADS=1 \
    --test gallery -- --ignored --exact private_against_the_baseline
done

printf '\n\033[32mCI passed\033[0m\n'
