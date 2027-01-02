#!/usr/bin/env bash
# Is the working tree worse than the commit it comes from? The gallery, the extended set and the annotated set, painted by both in the NG pipeline (the command line's default; --flow classic: the classic one) and
# compared part by part (tests/common/regress.rs, each set's own limits): the parts worse, worst first, then the other
# changes. There is no baseline in git for these sets, and no tracked file is written. ci/check.sh runs it on what it
# painted by the classic pipeline, ci/region-check.sh on the regions.
#
#   ci/regress.sh                          the small parts, against the merge base with origin/master
#   ci/regress.sh --group small,medium     these groups (small, medium, large, all: tests/common/groups.rs)
#   ci/regress.sh --flow classic           the classic pipeline, as ci/check.sh
#   ci/regress.sh --regions                the regions' scores, not the paintings (ci/region-check.sh)
#   ci/regress.sh ... --painted            the working tree's results are those its tests just wrote (target/<set>-report.tsv):
#                                          for ci/check.sh and ci/region-check.sh
#   ci/regress.sh --record                 where nothing differs from the merge base (master itself): paint the working tree
#                                          and keep its results, for the changes that will be compared with it
#   ci/regress.sh --keys                   only print the two contents' keys (before=.., after=..), as the results are kept by
#   ci/regress.sh --against v0.6.4         against another commit: many small losses may each pass on their own
#   ci/regress.sh --accept "<why>"         record that the user accepts what is worse between these two contents: this
#                                          run and later ones of the same two tell it and pass (say it in the pull request)
#                                          A commit since the other one with a trailer `Regress-accepted: <why>`
#                                          does the same wherever it is checked out (a CI runner)
#   ci/regress.sh --accept-work "<why>"    the same for work over its limits (below); the trailer `Work-accepted: <why>`
#   GALLERY_ONLY=00005663,00000378 ci/regress.sh   the parts whose id contains one of these (every group unless --group)
#   GALLERY_JOBS=4 ci/regress.sh           parts at once (default: every core)
#
# Results are kept outside every clone, in ${UNTESSELLATOR_CACHE:-~/.cache/untessellator}/regress/results/<key>/
# <set>-<group>.tsv (NG: <set>-<group>-ng.tsv), by the content that decides them: the sources, the hints, the parts' commits and the toolchain. So
# commits of the same content, a rebase or a document edited, paint nothing again. Both sides paint the parts checked
# out here, whatever submodule commits the other one names: the code is compared, not the parts. Each side is
# scored by its own tests; a commit whose tests write no counts (work::write_counts), by the working tree's laid over its sources.
#
# In the NG pipeline the work is compared too: each part's instructions, by the gate's limits (tests/common/work.rs: a
# set above 1.02 x, a part above 2 x the other commit's). The counts are kept beside the results, by the CPU too. Where
# there is no counter (a CI runner) the work is not checked, and the run says so. The classic pipeline's is the gate's.
set -euo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
root=$PWD
fail() { printf '\n\033[31mREGRESS FAILED: %s\033[0m\n' "$*" >&2; exit 1; }

groups="" against="" accept="" accept_work="" flow=ng regions=0 painted=0 record=0 keys=0
while [[ $# -gt 0 ]]; do
  case $1 in
    --group) groups=${2:?--group needs small, medium, large or all}; shift ;;
    --group=*) groups=${1#--group=} ;;
    --flow) flow=${2:?--flow needs ng or classic}; shift ;;
    --flow=*) flow=${1#--flow=} ;;
    --regions) regions=1 ;;
    --painted) painted=1 ;;
    --record) record=1 ;;
    --keys) keys=1 ;;
    --against) against=${2:?--against needs a commit}; shift ;;
    --against=*) against=${1#--against=} ;;
    --accept-work) accept_work=${2:?--accept-work needs the reason}; shift ;;
    --accept-work=*) accept_work=${1#--accept-work=} ;;
    --accept) accept=${2:?--accept needs the reason}; shift ;;
    --accept=*) accept=${1#--accept=} ;;
    *) echo "unknown argument: $1 (see the top of $0)" >&2; exit 2 ;;
  esac
  shift
done
[[ $flow == ng || $flow == classic ]] || { echo "--flow: $flow is not ng or classic" >&2; exit 2; }
# --keys prints nothing else there
exec 3>&1; if [[ $keys == 1 ]]; then exec >&2; fi
if [[ $regions == 1 ]]; then flow=classic groups=all; fi # the regions are no flow's, and come in no groups
suffix=""; if [[ $flow == ng ]]; then suffix=-ng; fi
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
if [[ $regions == 1 ]]; then run_groups=(all); fi
[[ $painted == 0 || $flow == classic ]] || fail "--painted is for --flow classic or --regions"
[[ -z $accept$accept_work || -z $only ]] || fail "--accept and --accept-work are for whole groups, not a GALLERY_ONLY run"

if [[ -n $against ]]; then
  base=$(git rev-parse --verify --quiet "$against^{commit}") || fail "no commit $against"
else
  base=$(git merge-base HEAD origin/master) || fail "no merge base with origin/master (git fetch origin, or --against)"
fi

ci/gallery-extract.sh
[[ -d stls_collection/annotated ]] || git submodule update --init stls_collection
private=stls_collection_private
sets=(gallery extended annotated)
if [[ $regions == 1 ]]; then sets=(regions); fi
[[ -z "$(git -C stls_collection status --porcelain -- annotated unannotated)" ]] || fail "stls_collection/ has local changes"
if [[ -d $private/unannotated ]]; then
  [[ -z "$(git -C $private status --porcelain -- unannotated)" ]] || fail "$private has local changes"
fi

# --- the two contents' keys (work_list: ci/work.sh, over the paths that decide these results) ----------------------
# shellcheck source=ci/work.sh
source ci/work.sh
# shellcheck disable=SC2034 # read by work_list
work_paths='^(Cargo\.(toml|lock)|build\.rs|rust-toolchain(\.toml)?|\.cargo/.+|src/.+|tests/(gallery|common)/.+|tests/regression\.rs|crates/[^/]+/(Cargo\.toml|build\.rs|src/.+)|ci/hints\.tsv|ci/gallery-extract\.sh)$'
# shellcheck disable=SC2034 # none: the parts checked out are both sides'
work_subs='^$'
parts_at="gallery $(git -C gallery rev-parse HEAD) private $(if [[ -d $private/unannotated ]]; then git -C $private rev-parse HEAD; fi) extended $(git -C stls_collection rev-parse HEAD)"
# the other commit's tests write no results for this: the working tree's are laid over its sources
overlay=0
if ! git grep -q "fn write_counts" "$base" -- tests/common/work.rs; then overlay=1; fi
content() { # <commit>|--tree
  if [[ $overlay == 1 && $1 != --tree ]]; then
    { work_list "$1" | grep -v '^[^ ]* tests/'; work_list --tree | grep '^[^ ]* tests/'; } | sort -k2
  else
    work_list "$1"
  fi
}
# "4": the results' version
key() { { echo 4; content "$1"; echo "$parts_at"; rustc -vV; } | sha256sum | cut -c1-24; }
before=$(key "$base") after=$(key --tree)
if [[ $keys == 1 ]]; then printf 'before=%s\nafter=%s\n' "$before" "$after" >&3; exit 0; fi
echo "the $flow pipeline"
echo "before: $(git log -1 --format='%h %s' "$base") ($before)"
echo "after:  the working tree ($after)"
same=0
if [[ $before == "$after" ]]; then
  echo "nothing that decides the results differs: no part to compare"
  # what was painted anyway is kept for the changes to come
  if [[ $record == 0 && $painted == 0 ]]; then exit 0; fi
  same=1
fi

cache="${UNTESSELLATOR_CACHE:-$HOME/.cache/untessellator}/regress"
# the counts hold for a CPU, and there are none where the counter is not to be had (never on a CI runner, whose CPU is
# another each time: tests/common/work.rs)
if [[ -n ${CI:-} || ${UNTESSELLATOR_WORK:-} == off ]]; then
  counter=none
else
  counter=$({ grep -m1 'model name' /proc/cpuinfo || uname -m; echo " ${UNTESSELLATOR_WORK:-}"; cat /proc/sys/kernel/perf_event_paranoid; } 2>/dev/null | sha256sum | cut -c1-12)
fi
mkdir -p "$cache/results/$before" "$cache/results/$after" "$cache/src" target/regress
# one at a time on the machine: they share the build of the other commit
exec 9>"$cache/lock"
if ! flock -n 9; then echo "another ci/regress.sh is running (this clone or another): waiting for it"; flock 9; fi

# --- the results -----------------------------------------------------------------------------------------------------
run=$(mktemp -d "$root/target/regress/run-XXXXXX")
mkdir "$run/before" "$run/after"

# the sources of a commit, in a folder of their own, with this checkout's parts
sources() { # <commit> <key>
  local dir="$cache/src/$2"
  if [[ ! -f $dir/.complete ]]; then
    mkdir -p "$dir"
    git archive "$1" | tar -x -C "$dir"
    if [[ $overlay == 1 ]]; then
      cp -r tests/gallery tests/common tests/regression.rs "$dir/tests/"
      # the tests that score nothing here, which may use what the commit has not
      local m; for m in gallery/{planes,seams,solids,status,volumes} common/{gridded,patched}; do : >"$dir/tests/$m.rs"; done
    fi
    touch "$dir/.complete"
  fi
  local d
  for d in stls_collection/unannotated stls_collection/annotated $private/unannotated; do
    if [[ -d $d ]]; then
      mkdir -p "$dir/$(dirname "$d")"
      ln -sfn "$root/$d" "$dir/$d"
    fi
  done
  # where a commit from before the annotated set was public looks for it (old_annotated)
  mkdir -p "$dir/$private"
  ln -sfn "$root/stls_collection/annotated" "$dir/$private/annotated"
}

# The commits share a build folder, and cargo tells their packages apart by version alone and what is stale by the files'
# times: a commit's sources, older than another's build, would be taken as built. So those built next are made new.
built() { # <source folder>
  if [[ $(cat "$cache/build/.sources" 2>/dev/null) != "$1" ]]; then
    find "$1" -path "$1/target" -prune -o -type f -exec touch {} +
    mkdir -p "$cache/build"
    echo "$1" >"$cache/build/.sources"
  fi
}

# A commit from before the annotated set was public calls it the private set.
old_annotated() { grep -q "^fn private_painted" "$1/tests/gallery/main.rs"; } # <dir>

# A set's group painted in <dir>: its table to <out>. The test's own verdict (outputs, work) is not asked.
# GALLERY_ONLY is always set (empty: every part), as such a run writes no tracked file and no work record.
paint() { # <dir> <build> <set> <group> <out>
  local set=$3; if [[ $set == annotated ]] && old_annotated "$1"; then set=private; fi
  local log="$run/$(basename "$(dirname "$5")")-$3-$4.log" report="$1/target/$set-report.tsv" mark="$run/mark"
  local tests=gallery name="${set}_painted"
  case $3 in extended) tests=regression ;; regions) name=regions::regions_scored ;; esac
  mkdir -p "$1/target"
  touch "$mark"
  sleep 0.01
  (cd "$1" && env GALLERY_ONLY="$only" GALLERY_FLOW="$flow" GALLERY_CACHE="$root/target/gallery" CARGO_TARGET_DIR="$2" UNTESSELLATOR_GROUPS="$4" \
    UNTESSELLATOR_FREEFORM=0 "$root/ci/guard.sh" 14400 cargo test --release --test "$tests" -- --ignored --exact \
    "$name" --nocapture) >"$log" 2>&1 || true
  if [[ $report -nt $mark ]]; then
    cp "$report" "$5"
    if [[ $flow == ng ]]; then cp "$1/target/$set-work.tsv" "${5%.tsv}.work"; fi
  else
    tail -25 "$log" >&2
    fail "$3 ($4) gave no results in $1: $log"
  fi
}

results() { # <before|after> <key> <dir> <build>
  local set g kept counts
  for set in "${sets[@]}"; do
    for g in "${run_groups[@]}"; do
      kept="$cache/results/$2/$set-$g$suffix.tsv" counts="$cache/results/$2/$set-$g$suffix.$counter.work"
      if [[ $1 == after && $painted == 1 ]]; then
        echo "$1: $set ($g): as just painted"
        cp "target/$set-report.tsv" "$run/$1/$set-$g.tsv"
      elif [[ -f $kept && ( $flow != ng || -f $counts ) ]]; then
        echo "$1: $set ($g): kept from an earlier run"
        cp "$kept" "$run/$1/$set-$g.tsv"
        if [[ $flow == ng ]]; then cp "$counts" "$run/$1/$set-$g.work"; fi
        continue
      else
        if [[ $1 == before ]]; then sources "$base" "$src"; built "$3"; fi
        echo "$1: $set ($g): painting"
        paint "$3" "$4" "$set" "$g" "$run/$1/$set-$g.tsv"
      fi
      # whole groups only are kept, and only of what was painted: the tree may have been edited meanwhile
      if [[ -z $only && ( $1 == before || $(key --tree) == "$2" ) ]]; then
        if [[ $flow == ng ]]; then cp "$run/$1/$set-$g.work" "$counts.$$" && mv "$counts.$$" "$counts"; fi
        cp "$run/$1/$set-$g.tsv" "$kept.$$" && mv "$kept.$$" "$kept"
      fi
    done
  done
}
src=$before; if [[ $overlay == 1 ]]; then src+=-scored; fi
if [[ $same == 1 ]]; then
  results after "$after" "$root" "${CARGO_TARGET_DIR:-$root/target}"
  exit 0
fi
results before "$before" "$cache/src/$src" "$cache/build"
results after "$after" "$root" "${CARGO_TARGET_DIR:-$root/target}"

# --- compared --------------------------------------------------------------------------------------------------------
# why the user accepted something of these two contents: told now, recorded here before, or by a commit's trailer
accepted_why() { # <what> <told now> <trailer>
  local record="$cache/results/$after/$1-$before$suffix.txt"
  if [[ -n $2 ]]; then printf '%s\n' "$2" >"$record"; fi
  if [[ -f $record ]]; then
    cat "$record"
  else
    git log --format="%(trailers:key=$3,valueonly)" "$base..HEAD" | grep -v '^$' | paste -sd ';' || true
  fi
}
why=$(accepted_why accepted "$accept" Regress-accepted)
why_work=$(accepted_why work-accepted "$accept_work" Work-accepted)
with_work=(); if [[ $flow == ng ]]; then with_work=(REGRESS_WORK=1); fi
worse=0 parts=0 accepted=0
for tests in gallery regression; do
  [[ $tests == gallery || " ${sets[*]} " == *" extended "* ]] || continue
  log="$run/compare-$tests.log"
  ok=1
  env GALLERY_ONLY="$only" REGRESS_BEFORE="$run/before" REGRESS_AFTER="$run/after" REGRESS_ACCEPTED="$why" \
    REGRESS_WORK_ACCEPTED="$why_work" "${with_work[@]}" \
    cargo test --release --test "$tests" -- --ignored --exact the_results_are_no_worse --nocapture >"$log" 2>&1 || ok=0
  n=$(sed -n 's/^\([0-9]*\) parts compared.*/\1/p' "$log")
  [[ -n $n ]] || { tail -25 "$log" >&2; fail "the comparison did not run: $log"; }
  parts=$((parts + n))
  sed -n '/parts compared/,/^\(test .*\|thread .*\|\)$/p' "$log" | grep -vE '^(test|thread) |^$'
  if [[ $ok == 0 ]]; then worse=1; fi
  if grep -q '^accepted (' "$log"; then accepted=1; fi
done
[[ $parts -gt 0 ]] || fail "no part's id contains ${only:-anything}"
if [[ $worse == 1 ]]; then
  fail "worse or slower than $(git log -1 --format=%h "$base") (above); the results: $run"
elif [[ $accepted == 1 ]]; then
  echo "passed: what is worse or slower was accepted"
else
  echo "no regression"
fi
