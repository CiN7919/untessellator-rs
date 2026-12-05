#!/usr/bin/env bash
# The votes' check (experimental; crates/untessellator-core/src/vote.rs): the surfaces the facets vote for, nothing
# painted, scored against every gallery part's original STEP faces (tests/gallery/votes.rs: faces recalled, by kind
# and area, the area the competition partitions right, noise, parameter errors), against ci/vote/gallery-baseline.tsv
# and the times in ci/vote/gallery-timing.tsv (not in git). Not part of ci/check.sh.
#
#   ci/vote-check.sh               its unit tests, then every gallery part; fails on anything worse than the baseline
#   ci/vote-check.sh --update      regenerate the baseline and the times (an intended change only, see AGENTS.md)
#   GALLERY_ONLY=<id>,<id> ci/vote-check.sh    some parts (never writes a baseline)
#   GALLERY_ONLY=<id> VOTE_PAGES=$PWD/out/votes ci/vote-check.sh    and their pages: the votes' painting, the votes
#                                    listed with the true face each recalls (or NOISE), beside the CAD view
set -euo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
step() { printf '\n\033[1m== %s\033[0m\n' "$*"; }
fail() { printf '\n\033[31mVOTE CHECK FAILED: %s\033[0m\n' "$*" >&2; exit 1; }

update=0
for a in "$@"; do
  case $a in
    --update) update=1 ;;
    *) sed -n '2,12p' "$0"; exit 2 ;;
  esac
done
extra=(); [[ $update == 1 ]] && extra=(UPDATE_BASELINE=1)

step "the votes' unit tests"
timeout 300 cargo test -q --release -p untessellator-core --lib vote || fail "unit tests"

ci/gallery-extract.sh || fail "the gallery parts (see above)"

step "the gallery's votes against ci/vote/gallery-baseline.tsv"
env "${extra[@]}" timeout 1800 cargo test -q --release --test gallery -- --ignored --nocapture --exact \
  votes::votes_against_the_baseline || fail "the votes (see above)"

printf '\n\033[32mVote check passed\033[0m\n'
