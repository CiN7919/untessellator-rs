#!/usr/bin/env bash
# The regions' check (experimental; crates/untessellator-core/src/painting.rs): the surfaces the facets lie on, nothing
# painted, scored against every gallery part's original STEP faces (tests/gallery/regions.rs: faces recalled, by kind
# and area, the area the competition partitions right, noise, parameter errors), against ci/region/gallery-baseline.tsv
# and the times in ci/region/gallery-timing.tsv (not in git). Not part of ci/check.sh.
#
#   ci/region-check.sh               its unit tests, then every gallery part; fails on anything worse than the baseline
#   ci/region-check.sh --update      regenerate the baseline and the times (an intended change only, see AGENTS.md)
#   GALLERY_ONLY=<id>,<id> ci/region-check.sh    some parts (never writes a baseline)
#   GALLERY_ONLY=<id> REGION_PAGES=$PWD/out/regions ci/region-check.sh    and their pages: the regions' painting, the regions
#                                    listed with the true face each recalls (or NOISE), beside the CAD view
set -euo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
step() { printf '\n\033[1m== %s\033[0m\n' "$*"; }
fail() { printf '\n\033[31mREGION CHECK FAILED: %s\033[0m\n' "$*" >&2; exit 1; }

update=0
for a in "$@"; do
  case $a in
    --update) update=1 ;;
    *) sed -n '2,12p' "$0"; exit 2 ;;
  esac
done
extra=(); [[ $update == 1 ]] && extra=(UPDATE_BASELINE=1)

step "the regions' unit tests"
timeout 300 cargo test -q --release -p untessellator-core --lib region || fail "unit tests"

ci/gallery-extract.sh || fail "the gallery parts (see above)"

step "the gallery's regions against ci/region/gallery-baseline.tsv"
env "${extra[@]}" timeout 1800 cargo test -q --release --test gallery -- --ignored --nocapture --exact \
  regions::regions_against_the_baseline || fail "the regions (see above)"

printf '\n\033[32mRegion check passed\033[0m\n'
