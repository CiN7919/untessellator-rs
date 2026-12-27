#!/usr/bin/env python3
"""The GitHub Pages site of every release: the latest release's page at the root, each release's (the latest's too) in
a folder named by its tag, master's in master/, the release picker (versions.js) in all of them, and
versions.json, the list it shows; and offline.js, the service worker that keeps a page opened for use without a
network, with offline.json, the files of each page.

A browser keeps each file of the site for a while by itself, so after a deploy it may have some files of the page before
and some of the new one. So the page at an address that changes what it shows (the root, master/) loads its files from a
folder that never does: the latest release's own, and one named by its build for master's.

  web/versions/assemble.py <sites> <releases.json> <out>

<sites> has a folder per release, named by its tag, as web/site.sh built it (web/versions/sites.sh gathers them);
<releases.json> is `gh release list --json tagName,publishedAt,isLatest,isPrerelease,isDraft`. A release without a
folder (from before the page) is left out; master's page, when there, is the folder `master`. <out> must not
exist yet."""
import hashlib
import json
import pathlib
import re
import shutil
import sys

here = pathlib.Path(__file__).resolve().parent
# GitHub Pages' limit on a published site
LIMIT = 1_000_000_000


# in a page's folder but not kept for use without a network: the one-file page, a download of its own
NOT_KEPT = {'untessellator.html'}


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def files_of(site):
    """The files of the page in the folder `site`, by their path in it, each with its SHA-256."""
    names = sorted(p.relative_to(site).as_posix() for p in site.rglob('*') if p.is_file())
    return {n: sha(site / n) for n in names if n not in NOT_KEPT and not n.rpartition('/')[2].startswith('.')}


def loading_from(html, folder, files):
    """The page loading its own files (`files`: their paths beside it) from `folder` instead."""
    def there(m):
        path = m[2]
        own = path in files or path.endswith('/') and any(f.startswith(path) for f in files)
        return f'{m[1]}./{folder}{path}"' if own else m[0]
    # src and href, then the import map's addresses
    html = re.sub(r'(\b(?:src|href)=")(?:\./)?([^"]+)"', there, html)
    return re.sub(r'(:\s*")\./([^"]+)"', there, html)


def with_picker(html, src, tag, build):
    """The page with the picker's script as the last thing in its body."""
    at = html.rfind('</body>')
    if at < 0:
        raise ValueError(f'{tag}: index.html has no </body>')
    return f'{html[:at]}<script src="{src}" data-version="{tag}" data-build="{build}"></script>\n{html[at:]}'


def assemble(sites, releases, out):
    """Writes the site into `out`; the list written to versions.json is returned."""
    shown = []
    for r in sorted(releases, key=lambda r: r['publishedAt'] or '', reverse=True):
        tag = r['tagName']
        if r['isDraft'] or not (sites / tag / 'index.html').is_file():
            continue
        # a tag is a folder, an attribute and a URL here
        if not re.fullmatch(r'[A-Za-z0-9][A-Za-z0-9._-]*', tag):
            raise ValueError(f'{tag}: not a name for a folder of the site')
        shown.append(r)
    if not shown:
        raise ValueError('no release has a page')
    # GitHub's latest; when that one has no page, the newest that is not a pre-release
    latest = next((r for r in shown if r['isLatest']), None) or next((r for r in shown if not r['isPrerelease']), shown[0])
    latest = latest['tagName']
    shutil.copytree(sites / latest, out)
    # each page of the site: its folder there, its own files, and its build, told from what they hold
    pages = {}

    def build_of(files):
        return hashlib.sha256(json.dumps(files).encode()).hexdigest()[:16]

    def lay(tag, folder, src, own=''):
        """The page of `tag` in `folder`, its files but index.html loaded from `own`, a folder beside it."""
        files = files_of(sites / tag)
        build = build_of(files)
        page = out / folder / 'index.html'
        html = (sites / tag / 'index.html').read_text(encoding='utf-8')
        if own:
            html = loading_from(html, own, files)
        page.write_text(with_picker(html, src, tag, build), encoding='utf-8')
        paths = [folder + (n if n == 'index.html' else own + n) for n in files]
        pages[folder] = {'build': build, 'files': {p: sha(out / p) for p in paths}}

    for r in shown:
        tag = r['tagName']
        # (an error when the root has a file or folder of that name)
        shutil.copytree(sites / tag, out / tag)
        lay(tag, f'{tag}/', '../versions.js')
    # (the root keeps its own copy of the files too, for a page the browser kept from before they were loaded from there)
    lay(latest, '', 'versions.js', f'{latest}/')
    master = None
    if (sites / 'master' / 'index.html').is_file():
        own = build_of(files_of(sites / 'master'))
        shutil.copytree(sites / 'master', out / 'master' / own)
        lay('master', 'master/', '../versions.js', f'{own}/')
        master = json.loads((sites / 'master' / 'pkg' / 'build.json').read_text(encoding='utf-8'))
    for name in ('versions.js', 'offline.js'):
        shutil.copy(here / name, out / name)
    listed = {'latest': latest, 'versions': [
        {'kind': 'release', 'tag': r['tagName'], 'date': (r['publishedAt'] or '')[:10], 'path': f"{r['tagName']}/", 'prerelease': r['isPrerelease']}
        for r in shown
    ]}
    if master:
        listed['versions'].append({'kind': 'master', 'tag': 'master', 'commit': master['commit'], 'date': master['date'][:10],
                                   'path': 'master/', 'prerelease': False})
    (out / 'versions.json').write_text(json.dumps(listed, indent=2) + '\n', encoding='utf-8')
    # the picker and its list are part of every page
    shared = {n: sha(out / n) for n in ('versions.js', 'versions.json')}
    for page in pages.values():
        page['files'].update(shared)
    (out / 'offline.json').write_text(json.dumps({'pages': pages}, indent=1) + '\n', encoding='utf-8')
    return listed


if __name__ == '__main__':
    if len(sys.argv) != 4:
        sys.exit(__doc__)
    sites, releases, out = map(pathlib.Path, sys.argv[1:])
    listed = assemble(sites, json.loads(releases.read_text(encoding='utf-8')), out)
    size = sum(f.stat().st_size for f in out.rglob('*') if f.is_file())
    print(f"site in {out}: {', '.join(v['tag'] for v in listed['versions'])}; {listed['latest']} at the root; {size / 1e6:.1f} MB")
    if size > LIMIT:
        sys.exit(f'the site is over the {LIMIT / 1e9:.0f} GB GitHub Pages publishes: leave old releases out')
