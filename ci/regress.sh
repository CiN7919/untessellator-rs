#!/usr/bin/env bash
# Is the working tree worse than the commit it comes from? The gallery and, where it is checked out, the private set,
# painted by both (the classic pipeline, as ci/check.sh) and compared part by part with the gate's own limits
# (tests/gallery/regress.rs): the parts worse, worst first, then the other changes. No tracked file is read as a
# baseline or written. Runs beside the gate, which it does not replace yet.
#
#   ci/regress.sh                          the small parts, against the merge base with origin/master
#   ci/regress.sh --group small,medium     these groups (small, medium, large, all: tests/common/groups.rs)
#   ci/regress.sh --against v0.6.4         against another commit: many small losses may each pass on their own
#   ci/regress.sh --accept "<why>"         record that the user accepts what is worse between these two contents: this
#                                          run and later ones of the same two tell it and pass (say it in the pull request)
#   GALLERY_ONLY=00005663,p-0000 ci/regress.sh   the parts whose id contains one of these (every group unless --group)
#   GALLERY_JOBS=4 ci/regress.sh           parts at once (default: every core)
#
# Results are kept outside every clone, in ${UNTESSELLATOR_CACHE:-~/.cache/untessellator}/regress/results/<key>/
# <set>-<group>.tsv, by the content that decides them: the sources, the hints, the parts' commits and the toolchain. So
# commits of the same content, a rebase or a document edited, paint nothing again. Both sides paint the parts checked
# out here, whatever submodule commits the other one names: the code is compared, not the parts.
set -euo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
root=$PWD
fail() { printf '\n\033[31mREGRESS FAILED: %s\033[0m\n' "$*" >&2; exit 1; }

groups="" against="" accept=""
while [[ $# -gt 0 ]]; do
  case $1 in
    --group) groups=${2:?--group needs small, medium, large or all}; shift ;;
    --group=*) groups=${1#--group=} ;;
    --against) against=${2:?--against needs a commit}; shift ;;
    --against=*) against=${1#--against=} ;;
    --accept) accept=${2:?--accept needs the reason}; shift ;;
    --accept=*) accept=${1#--accept=} ;;
    *) echo "unknown argument: $1 (see the top of $0)" >&2; exit 2 ;;
  esac
  shift
done
only=${GALLERY_ONLY:-}
if [[ -z $groups ]]; then
  if [[ -n $only ]]; then groups=all; else groups=small; fi
fi
run_groups=()
for g in ${groups//,/ }; do
  case $g in
    all) run_groups=(small medium large); break ;;
    small|medium|large) run_groups+=("$g") ;;
    *) echo "--group: $g is not small, medium, large or all" >&2; exit 2 ;;
  esac
done
[[ -z $accept || -z $only ]] || fail "--accept is for whole groups, not a GALLERY_ONLY run"

if [[ -n $against ]]; then
  base=$(git rev-parse --verify --quiet "$against^{commit}") || fail "no commit $against"
else
  base=$(git merge-base HEAD origin/master) || fail "no merge base with origin/master (git fetch origin, or --against)"
fi

ci/gallery-extract.sh
private=stls_collection_private/annotated
sets=(gallery)
if [[ -d $private ]]; then
  [[ -z "$(git -C stls_collection_private status --porcelain -- annotated)" ]] || fail "$private has local changes"
  sets+=(private)
else
  echo "the private set is not checked out: its parts are skipped"
fi

# --- the two contents' keys (work_list: ci/work.sh, over the paths that decide these results) ----------------------
# shellcheck source=ci/work.sh
source ci/work.sh
# shellcheck disable=SC2034 # read by work_list
work_paths='^(Cargo\.(toml|lock)|build\.rs|rust-toolchain(\.toml)?|\.cargo/.+|src/.+|tests/(gallery|common)/.+|crates/[^/]+/(Cargo\.toml|build\.rs|src/.+)|ci/hints\.tsv|ci/gallery-extract\.sh)$'
# shellcheck disable=SC2034 # none: the parts checked out are both sides'
work_subs='^$'
parts_at="gallery $(git -C gallery rev-parse HEAD) private $([[ -d $private ]] && git -C stls_collection_private rev-parse HEAD)"
key() { { work_list "$1"; echo "$parts_at"; rustc -vV; } | sha256sum | cut -c1-24; }
before=$(key "$base") after=$(key --tree)
echo "before: $(git log -1 --format='%h %s' "$base") ($before)"
echo "after:  the working tree ($after)"
if [[ $before == "$after" ]]; then
  echo "nothing that decides the results differs: no part to compare"
  exit 0
fi

cache="${UNTESSELLATOR_CACHE:-$HOME/.cache/untessellator}/regress"
mkdir -p "$cache/results/$before" "$cache/results/$after" "$cache/src" target/regress
# one at a time on the machine: they share the build of the other commit
exec 9>"$cache/lock"
if ! flock -n 9; then echo "another ci/regress.sh is running (this clone or another): waiting for it"; flock 9; fi

# --- the results -----------------------------------------------------------------------------------------------------
run=$(mktemp -d "$root/target/regress/run-XXXXXX")
mkdir "$run/before" "$run/after"

# the sources of a commit, in a folder of their own, with this checkout's private parts
sources() { # <commit> <key>
  local dir="$cache/src/$2"
  if [[ ! -f $dir/.complete ]]; then
    mkdir -p "$dir"
    git archive "$1" | tar -x -C "$dir"
    touch "$dir/.complete"
  fi
  if [[ -d $private ]]; then
    mkdir -p "$dir/stls_collection_private"
    ln -sfn "$root/$private" "$dir/$private"
  fi
}

# A set's group painted in <dir>: its table to <out>. The test's own verdict (against its baseline) is not asked.
# GALLERY_ONLY is always set (empty: every part), as such a run writes no tracked file and no work record.
paint() { # <dir> <build> <set> <group> <out>
  local log="$run/$(basename "$(dirname "$5")")-$3-$4.log" report="$1/target/$3-report.tsv" mark="$run/mark"
  mkdir -p "$1/target"
  touch "$mark"
  sleep 0.01
  (cd "$1" && env GALLERY_ONLY="$only" GALLERY_CACHE="$root/target/gallery" CARGO_TARGET_DIR="$2" UNTESSELLATOR_GROUPS="$4" \
    UNTESSELLATOR_FREEFORM=0 "$root/ci/guard.sh" 14400 cargo test --release --test gallery -- --ignored --exact \
    "$3_against_the_baseline" --nocapture) >"$log" 2>&1 || true
  if [[ $report -nt $mark ]]; then
    cp "$report" "$5"
  elif grep -q "part in this run's groups" "$log"; then
    echo "# no parts in this group" >"$5"
  else
    tail -25 "$log" >&2
    fail "$3 ($4) gave no results in $1: $log"
  fi
}

results() { # <before|after> <key> <dir> <build>
  local set g kept
  for set in "${sets[@]}"; do
    for g in "${run_groups[@]}"; do
      kept="$cache/results/$2/$set-$g.tsv"
      if [[ -f $kept ]]; then
        echo "$1: $set ($g): kept from an earlier run"
        cp "$kept" "$run/$1/$set-$g.tsv"
        continue
      fi
      [[ $1 == before ]] && sources "$base" "$2"
      echo "$1: $set ($g): painting"
      paint "$3" "$4" "$set" "$g" "$run/$1/$set-$g.tsv"
      # whole groups only are kept, and only of what was painted: the tree may have been edited meanwhile
      if [[ -z $only && ( $1 == before || $(key --tree) == "$2" ) ]]; then
        cp "$run/$1/$set-$g.tsv" "$kept.$$" && mv "$kept.$$" "$kept"
      fi
    done
  done
}
results before "$before" "$cache/src/$before" "$cache/build"
results after "$after" "$root" "${CARGO_TARGET_DIR:-$root/target}"

# --- compared --------------------------------------------------------------------------------------------------------
accepted="$cache/results/$after/accepted-$before.txt"
if [[ -n $accept ]]; then printf '%s\n' "$accept" >"$accepted"; fi
why=""; if [[ -f $accepted ]]; then why=$(cat "$accepted"); fi
log="$run/compare.log"
if env GALLERY_ONLY="$only" REGRESS_BEFORE="$run/before" REGRESS_AFTER="$run/after" REGRESS_ACCEPTED="$why" \
  cargo test --release --test gallery -- --ignored --exact regress::the_results_are_no_worse --nocapture >"$log" 2>&1; then
  sed -n '/parts compared:/,/^test /p' "$log" | grep -v '^test '
  if grep -q '^accepted: ' "$log"; then echo "passed: what is worse was accepted"; else echo "no regression"; fi
else
  grep -q 'parts compared:' "$log" || { tail -25 "$log" >&2; fail "the comparison did not run: $log"; }
  sed -n '/parts compared:/,/^$/p' "$log"
  fail "worse than $(git log -1 --format=%h "$base") (above); the results: $run"
fi
