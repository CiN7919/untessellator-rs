#!/usr/bin/env bash
# The regions' check (experimental; crates/untessellator-core/src/painting.rs): the surfaces the facets lie on, nothing
# painted, scored against every gallery part's original STEP faces (tests/gallery/regions.rs: faces recalled, by kind
# and area, the area the competition partitions right, noise, parameter errors), against the commit
# the tree comes from (ci/regress.sh --regions), and the work against that recorded in the work cache (tests/common/work.rs, ci/work.sh: outside the clone). Not part of ci/check.sh.
#
#   ci/region-check.sh               its unit tests, then every gallery part; fails on anything worse
#   ci/region-check.sh --update-work record the work even over its limits, marked accepted: only for a slowdown the
#                                    user approved
#   GALLERY_ONLY=<id>,<id> ci/region-check.sh    some parts (records no work)
set -euo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
step() { printf '\n\033[1m== %s\033[0m\n' "$*"; }
fail() { printf '\n\033[31mREGION CHECK FAILED: %s\033[0m\n' "$*" >&2; exit 1; }

update_work=0
for a in "$@"; do
  case $a in
    --update-work) update_work=1 ;;
    *) sed -n '2,14p' "$0"; exit 2 ;;
  esac
done
extra=(); [[ $update_work == 1 ]] && extra=(UPDATE_WORK=1)
# shellcheck source=ci/work.sh
source ci/work.sh
work_env

step "the regions' unit tests"
ci/guard.sh 300 cargo test -q --release -p untessellator-core --lib region || fail "unit tests"

ci/gallery-extract.sh || fail "the gallery parts (see above)"

step "the gallery's regions"
env "${extra[@]}" ci/guard.sh 1800 cargo test -q --release --test gallery -- --ignored --nocapture --exact \
  regions::regions_scored || fail "the regions (see above)"

step "against the merge base: ci/regress.sh"
ci/regress.sh --regions --painted || fail "worse than the merge base (see above)"

printf '\n\033[32mRegion check passed\033[0m\n'
