# shellcheck shell=bash
# The work cache's keys, sourced by ci/check.sh (and ci/region-check.sh): the content that decides the painting tests'
# work, the toolchain and the CPU, so that clones with the same content share a record and a doc edit keeps it.
# The records themselves are written by the tests (tests/common/work.rs). Run from the repository's root.
#
#   work_key <commit>|--tree     the key of a commit, or of the working tree as it is
#   work_env                     exports UNTESSELLATOR_WORK_RECORD (this content's record, written by a passing
#                                run), UNTESSELLATOR_WORK_FROM (what it is) and UNTESSELLATOR_WORK_BEFORE (the
#                                records of its first-parent ancestors of other content, nearest first: the "before").
#                                The tests take a part's reference from the nearest ancestor that has it; this
#                                content's own record only where it was accepted (UPDATE_WORK) or no ancestor has
#                                the part (tests/common/work.rs).
#
# The cache: ${UNTESSELLATOR_CACHE:-$HOME/.cache/untessellator}/work/<key>/<set>.tsv (part, instructions), outside
# every clone. commits/<machine>/<sha> remembers each commit's key on this toolchain and CPU (a commit never changes;
# its key changes with them).

work_cache="${UNTESSELLATOR_CACHE:-$HOME/.cache/untessellator}/work"

# what decides the work: the sources the tests are built from, the hints, the baseline (it holds the recorded
# tolerances the test parts are painted at), the test data's checksums and the gallery's extraction
work_paths='^(Cargo\.(toml|lock)|build\.rs|rust-toolchain(\.toml)?|\.cargo/.+|src/.+|tests/.+|crates/[^/]+/(Cargo\.toml|build\.rs|src/.+)|ci/hints\.tsv|ci/baseline\.tsv|ci/(testdata|extended)\.sha256|ci/gallery-extract\.sh)$'
work_subs='^(gallery|stls_collection|stls_collection_private)$' # their commits (gitlinks) stand for their files

work_machine() { # the toolchain and the CPU, worked out once per shell
  if [[ -z "${work_machine_id:-}" ]]; then
    work_machine_id=$({ rustc -vV; grep -m1 'model name' /proc/cpuinfo 2>/dev/null || uname -m; } | sha256sum | cut -c1-12)
  fi
  echo "$work_machine_id"
}

work_list() { # <commit>|--tree: "<object> <path>" of every file and submodule that decides the work, sorted
  if [[ "$1" == --tree ]]; then
    git ls-files -s | awk '$1 == "160000" { print $2 " " $4 }' | grep -E " ${work_subs:1}" || true
    git ls-files -co --exclude-standard | grep -E "$work_paths" | while IFS= read -r f; do if [[ -f "$f" ]]; then echo "$f"; fi; done |
      { mapfile -t fs; (( ${#fs[@]} )) && paste -d' ' <(printf '%s\n' "${fs[@]}" | git hash-object --stdin-paths) <(printf '%s\n' "${fs[@]}"); }
  else
    git ls-tree -r --format='%(objectmode) %(objectname) %(path)' "$1" |
      awk '{ m = $1; o = $2; sub(/^[^ ]+ [^ ]+ /, ""); print m " " o " " $0 }' |
      while read -r m o p; do
        if [[ "$m" == 160000 ]]; then if [[ "$p" =~ $work_subs ]]; then echo "$o $p"; fi
        elif [[ "$p" =~ $work_paths ]]; then echo "$o $p"; fi
      done
  fi | LC_ALL=C sort -k2
}

work_key() { # <commit>|--tree
  local memo
  if [[ "$1" != --tree ]]; then
    memo="$work_cache/commits/$(work_machine)/$(git rev-parse "$1^{commit}")"
    if [[ -f "$memo" ]]; then cat "$memo"; return; fi
  fi
  local k; k=$( { work_list "$1"; work_machine; } | sha256sum | cut -c1-24)
  if [[ -n "${memo:-}" ]]; then mkdir -p "${memo%/*}"; echo "$k" > "$memo.$$" && mv "$memo.$$" "$memo"; fi
  echo "$k"
}

work_env() { # the records this run compares with and writes (see the top); WORK_DEPTH: the ancestors looked at
  local own c k before="" seen=" "
  work_machine_id=$(work_machine) # once, here: the keys below are worked out in subshells
  own=$(work_key --tree)
  export UNTESSELLATOR_WORK_RECORD="$work_cache/$own"
  UNTESSELLATOR_WORK_FROM=$(git rev-parse --short HEAD)
  [[ "$own" == "$(work_key HEAD)" ]] || UNTESSELLATOR_WORK_FROM+=" and changes"
  export UNTESSELLATOR_WORK_FROM
  seen+="$own " # the ancestors of the same content (a doc edit) have this content's record, not a "before"
  while read -r c; do
    k=$(work_key "$c")
    [[ "$seen" == *" $k "* ]] && continue
    seen+="$k "
    if [[ -d "$work_cache/$k" ]]; then before+="$work_cache/$k|$(git rev-parse --short "$c");"; fi
  done < <(git rev-list --first-parent -n "${WORK_DEPTH:-100}" HEAD)
  export UNTESSELLATOR_WORK_BEFORE="$before"
  local have; have=$(tr ';' '\n' <<<"$before" | while IFS='|' read -r d f; do if [[ -n "$d" ]]; then echo "$f"; fi; done | paste -sd, -)
  local mine="none yet"; [[ -d "$UNTESSELLATOR_WORK_RECORD" ]] && mine="recorded (used only where accepted or no ancestor has a part)"
  echo "work cache: this content's key $own, its own record $mine; the before: ${have:-none (this run records itself)}"
}
