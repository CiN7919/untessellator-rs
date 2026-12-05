#!/usr/bin/env bash
# The CI gate for untessellator-rs. Run it before every push; it must end with "CI passed".
#
#   ci/check.sh            everything
#   ci/check.sh --quick    skip the CLI end-to-end run
#
# Steps: test data checksums, formatting, build without warnings, WebAssembly (the library built for the browser and
# WASI, and a painting under Node's WASI the same as native), clippy (every warning an error), unit and integration tests
# (fitters, truth, regression against ci/baseline.tsv), and the CLI on every part with its outputs checked.
set -euo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."

quick=0
[[ "${1:-}" == "--quick" ]] && quick=1
step() { printf '\n\033[1m== %s\033[0m\n' "$*"; }
fail() { printf '\n\033[31mCI FAILED: %s\033[0m\n' "$*" >&2; exit 1; }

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

# The tests run shortest first and the gate stops at the first failing group, so a problem shows up in seconds.
# The regression test checks each part's painting time as CPU time (tests/common/timing.rs), so other work on the
# machine does not count, and `timeout` stops a group that hangs.
tests() {
  local name=$1 limit=$2; shift 2
  step "tests: $name"
  local log; log=$(mktemp)
  { RUSTFLAGS="-D warnings" timeout "$limit" cargo test --release "$@" -- --nocapture 2>&1; echo "exit $?" >"$log.status"; } \
    | tee "$log" | grep -vE "^\s*(Compiling|Running|Finished|Doc-tests)" || true
  grep -q "^TIMEOUT" "$log" && fail "tests: $name: a part ran past its time limit (see the TIMEOUT line above)"
  grep -q "^exit 124" "$log.status" && fail "tests: $name took more than $limit s"
  rm -f "$log.status"
  grep -qE "^test result: FAILED|panicked at|^TIMEOUT|error(\[E[0-9]+\])?:" "$log" && fail "tests: $name (see above)"
  grep -q "^test result: ok" "$log" || fail "tests: $name gave no results"
  rm -f "$log"
}
tests "unit (every crate), fitters, freeform forms, joining, validator, solids, memory, zstd STEP" 120 --workspace --lib --test fits --test freeform --test join --test validate --test brep --test memory --test gallery
tests "truth (labelled parts)" 180 --test truth
tests "regression against ci/baseline.tsv, and time against ci/timing.tsv" 600 --test regression

if [[ $quick == 0 ]]; then
  out=$(mktemp -d)
  trap 'rm -rf "$out"' EXIT
  step "CLI end to end"
  # every test part but those ci/hints.tsv skips
  skipped=$(awk -F'\t' '!/^#/ && $2 ~ /(^| )skip( |$)/ {print $1}' ci/hints.tsv)
  for f in testdata/*.stl; do
    grep -qxF "$(basename "$f" .stl)" <<<"$skipped" || printf '%s\0' "$f"
  done | OUT="$out" timeout 600 xargs -0 -n1 -P "$(nproc)" bash -c \
    './target/release/untessellator "$1" -o "$OUT" -q || { echo "CLI failed on $1"; exit 1; }' _ \
    || fail "CLI (see above)"
fi

if [[ $quick == 0 ]]; then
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
fi

printf '\n\033[32mCI passed\033[0m\n'
