#!/usr/bin/env bash
# The Untessellator Gallery's parts (the `gallery` submodule) extracted to target/gallery/<id>/ (input.stl,
# original.step), for the tests that read them: ci/check.sh and ci/region-check.sh. Fetches the submodule when it
# is missing; extracts only parts whose zip changed; removes parts no longer in the gallery.
set -euo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
step() { printf '\n\033[1m== %s\033[0m\n' "$*"; }
fail() { printf '\n\033[31mGALLERY EXTRACT FAILED: %s\033[0m\n' "$*" >&2; exit 1; }

step "gallery submodule"
if [[ ! -f gallery/data/gallery.json ]]; then
  git submodule update --init gallery || fail "could not fetch the gallery submodule"
fi
git -C gallery log -1 --format='gallery at %h: %s'
# only what the tests read: the parts (anything else there is not ours to check)
[[ -z "$(git -C gallery status --porcelain -- parts)" ]] || fail "gallery/parts/ has local changes"

step "extract the parts (target/gallery)"
python3 - <<'PY' || fail "extracting the parts"
import os, zipfile, glob
out = 'target/gallery'
n = fresh = 0
want = ('input.stl', 'original.step', 'match.json')
ids = set()
for z in sorted(glob.glob('gallery/parts/*/*.zip')):
    pid = os.path.basename(os.path.dirname(z))
    ids.add(pid)
    d = os.path.join(out, pid)
    # a matched part's zip holds its STL; a miss's ("not matched yet") STL is beside its zip, <id>.stl
    beside = os.path.join(os.path.dirname(z), pid + '.stl')
    stamp = os.path.join(d, '.zip-mtime')
    mt = ' '.join(str(os.path.getmtime(p)) + ' ' + str(os.path.getsize(p)) for p in (z, beside) if os.path.exists(p))
    if os.path.exists(stamp) and open(stamp).read() == mt:
        fresh += 1
        continue
    os.makedirs(d, exist_ok=True)
    with zipfile.ZipFile(z) as f:
        names = set(f.namelist())
        for m in want:
            if m in names:
                with f.open(m) as src, open(os.path.join(d, m), 'wb') as dst:
                    dst.write(src.read())
            elif m == 'input.stl' and os.path.exists(beside):
                with open(beside, 'rb') as src, open(os.path.join(d, m), 'wb') as dst:
                    dst.write(src.read())
            elif m != 'match.json':  # the gallery's own verdict, not read by the tests; two misses have none
                raise SystemExit(f'{z}: no {m}')
    open(stamp, 'w').write(mt)
    n += 1
# parts no longer in the gallery
for d in glob.glob(os.path.join(out, '*')):
    if os.path.basename(d) not in ids:
        import shutil; shutil.rmtree(d)
print(f'{len(ids)} parts: {n} extracted, {fresh} already there')
PY
