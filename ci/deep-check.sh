#!/usr/bin/env bash
# Deep CI for untessellator-rs, against two sets:
#   - the Untessellator Gallery (the `gallery` submodule; matched parts and the misses, "not matched yet"): every
#     part scored face by face against its original STEP,
#     against ci/gallery-baseline.tsv (tests/gallery);
#   - the extended set (stls_collection/unannotated/, a submodule, and the optional private
#     stls_collection_private/; no labels): measured like SampleBracket, against ci/extended-baseline.tsv
#     (tests/regression.rs, extended_against_the_baseline).
# Minutes, not seconds: run it once a change to the painting or fitting is ready to commit, after ci/check.sh
# passes (never while iterating: use GALLERY_ONLY then).
#
#   ci/deep-check.sh                  every part; fails on anything worse than the baselines
#   ci/deep-check.sh --update         regenerate both baselines (intended changes only, see AGENTS.md)
#   GALLERY_ONLY=00005663,p-0000 ci/deep-check.sh    only gallery parts whose id contains one of these (and no
#                                                    extended set)
#   GALLERY_JOBS=4 ci/deep-check.sh   parts painted at once (default: every core)
set -euo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."

update=0
[[ "${1:-}" == "--update" ]] && update=1
step() { printf '\n\033[1m== %s\033[0m\n' "$*"; }
fail() { printf '\n\033[31mDEEP CI FAILED: %s\033[0m\n' "$*" >&2; exit 1; }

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

step "extended set unchanged (ci/extended.sha256)"
sha256sum --quiet -c ci/extended.sha256 || fail "stls_collection/unannotated/ differs from ci/extended.sha256 (if intended: sha256sum stls_collection/unannotated/*/*.stl stls_collection/unannotated/*/*.ctm > ci/extended.sha256, leaving out a pattern with no match)"
untracked=$(comm -13 <(awk '{print $2}' ci/extended.sha256 | sort) <(meshes stls_collection | tr ' ' '\n' | sort))
[[ -z "$untracked" ]] || fail "extended files missing from ci/extended.sha256: $untracked"

step "build"
RUSTFLAGS="-D warnings" cargo build --release --workspace --tests || fail "build"

# Shortest first: the extended set (a couple of minutes), then the gallery; each part is checked against its time
# (ci/extended-timing.tsv, ci/gallery-timing.tsv; see tests/common/timing.rs) and its regressions are printed as
# soon as it is done. `timeout` stops a step that hangs.
log=target/gallery-test.log
extra=(); [[ $update == 1 ]] && extra=(UPDATE_BASELINE=1)
run() {
  local name=$1 limit=$2; shift 2
  step "$name"
  # the parts run one per core; each paints on its own thread (same result, no oversubscription)
  { env RAYON_NUM_THREADS=1 "${extra[@]}" RUSTFLAGS="-D warnings" timeout "$limit" \
      cargo test --release "$@" 2>&1; echo "exit $?" >"$log.status"; } | tee "$log" \
    | grep -vE "^\s*(Compiling|Running|Finished)" || true
  grep -q "^TIMEOUT" "$log" && fail "$name: a part ran past its time limit (see the TIMEOUT line above)"
  grep -q "^exit 124" "$log.status" && fail "$name took more than $limit s"
  grep -qE "^test result: FAILED|panicked at|^TIMEOUT" "$log" && fail "$name (see above; the gallery's table: target/gallery-report.tsv)"
  grep -q "^test result: ok. 1 passed" "$log" || fail "$name: missing test result"
}
if [[ -z "${GALLERY_ONLY:-}" ]]; then
  run "the extended set against ci/extended-baseline.tsv" 900 --test regression -- --ignored --nocapture --exact extended_against_the_baseline
fi
run "the gallery against ci/gallery-baseline.tsv" 1800 --test gallery -- --ignored --nocapture --exact gallery_against_the_baseline

printf '\n\033[32mDeep CI passed\033[0m\n'
