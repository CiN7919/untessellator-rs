#!/usr/bin/env bash
# The status files of the gallery and the annotated set, status/gallery.tsv and status/annotated.tsv: whether each part comes out of `untessellator --solid` (the default
# pipeline) as a valid STEP file, and what its checks say (the columns: tests/gallery/status.rs). Fails when a file
# is not what the code gives.
#
#   ci/status.sh                         the small parts: what a CI runner checks
#   ci/status.sh --group small,medium    these groups (small, medium, large, all: tests/common/groups.rs)
#   ci/status.sh --group all --update    write the lines of the groups run
#   GALLERY_ONLY=00005663 ci/status.sh   the parts whose id contains one of these (every group unless --group says)
#   GALLERY_JOBS=4 ci/status.sh          parts at once (default: every core)
set -euo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."

groups="" update=()
while [[ $# -gt 0 ]]; do
  case $1 in
    --group) groups=${2:?--group needs small, medium, large or all}; shift ;;
    --group=*) groups=${1#--group=} ;;
    --update) update=(UPDATE_STATUS=1) ;;
    *) echo "unknown argument: $1 (see the top of $0)" >&2; exit 2 ;;
  esac
  shift
done
if [[ -z $groups ]]; then
  if [[ -n ${GALLERY_ONLY:-} ]]; then groups=all; else groups=small; fi
fi

ci/gallery-extract.sh
[[ -d stls_collection/annotated ]] || git submodule update --init stls_collection
# both, whatever the first says; one after the other, as each takes every core
failed=0
for set in gallery annotated; do
  env UNTESSELLATOR_GROUPS="$groups" UNTESSELLATOR_FREEFORM=0 "${update[@]}" RUSTFLAGS="-D warnings" \
    ci/guard.sh 14400 cargo test --release --test gallery -- --ignored --exact "status::${set}_status" --nocapture || failed=1
done
exit $failed
