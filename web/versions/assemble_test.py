#!/usr/bin/env python3
"""The site of every release as assemble.py lays it out, on small made-up pages: python3 web/versions/assemble_test.py
(the gate's web step runs it)."""
import hashlib
import json
import pathlib
import sys
import tempfile
import unittest

sys.dont_write_bytecode = True
from assemble import assemble  # noqa: E402


def release(tag, date, latest=False, pre=False, draft=False):
    return {'tagName': tag, 'publishedAt': f'{date}T10:00:00Z', 'isLatest': latest, 'isPrerelease': pre, 'isDraft': draft}


class Assemble(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.sites, self.out = pathlib.Path(folder.name) / 'sites', pathlib.Path(folder.name) / 'out'
        self.sites.mkdir()

    def site(self, tag, html='<body>{}</body>\n</html>\n'):
        (self.sites / tag / 'pkg').mkdir(parents=True)
        (self.sites / tag / 'index.html').write_text(html.format(tag))
        (self.sites / tag / 'pkg' / 'build.json').write_text(json.dumps({'tag': tag, 'commit': 'abc1234def', 'date': '2026-04-02T10:00:00Z'}))

    def pages(self):
        return json.loads((self.out / 'offline.json').read_text())['pages']

    def test_kept_without_a_network(self):
        for tag in ('v1.0.0', 'v1.1.0', 'master'):
            self.site(tag)
            (self.sites / tag / 'untessellator.html').write_text('all in one')
            (self.sites / tag / '.nojekyll').touch()
        releases = [release('v1.0.0', '2026-02-01'), release('v1.1.0', '2026-03-01', latest=True)]
        assemble(self.sites, releases, self.out)
        self.assertTrue((self.out / 'offline.js').is_file())
        pages = self.pages()
        self.assertEqual(set(pages), {'', 'v1.0.0/', 'v1.1.0/', 'master/'})
        for folder, page in pages.items():
            # every file the page loads, as the site serves it, from where it loads it, and no other page's
            own = {'': 'v1.1.0/', 'master/': f'master/{page["build"]}/'}.get(folder, folder)
            self.assertEqual(set(page['files']), {f'{folder}index.html', f'{own}pkg/build.json', 'versions.js', 'versions.json'})
            for path, sha in page['files'].items():
                self.assertEqual(hashlib.sha256((self.out / path).read_bytes()).hexdigest(), sha, path)
        # a build is told by what its files hold: the latest's the same at the root, another's another
        self.assertEqual(pages['']['build'], pages['v1.1.0/']['build'])
        self.assertEqual(len({p['build'] for p in pages.values()}), 3)
        (self.sites / 'v1.0.0' / 'pkg' / 'build.json').write_text('{}')
        again = self.out.with_name('again')
        assemble(self.sites, releases, again)
        now = json.loads((again / 'offline.json').read_text())['pages']
        self.assertNotEqual(now['v1.0.0/']['build'], pages['v1.0.0/']['build'])
        self.assertEqual(now['']['build'], pages['']['build'])

    def test_layout(self):
        for tag in ('v1.0.0', 'v1.1.0', 'v2.0.0-rc1'):
            self.site(tag)
        listed = assemble(self.sites, [
            release('v0.9.0', '2026-01-01'),  # from before the page
            release('v1.0.0', '2026-02-01'),
            release('v1.1.0', '2026-03-01', latest=True),
            release('v2.0.0-rc1', '2026-04-01', pre=True),
        ], self.out)
        self.assertEqual(json.loads((self.out / 'versions.json').read_text()), listed)
        self.assertEqual(listed['latest'], 'v1.1.0')
        self.assertEqual([v['tag'] for v in listed['versions']], ['v2.0.0-rc1', 'v1.1.0', 'v1.0.0'])
        self.assertEqual(listed['versions'][2], {'kind': 'release', 'tag': 'v1.0.0', 'date': '2026-02-01', 'path': 'v1.0.0/', 'prerelease': False})
        self.assertTrue((self.out / 'versions.js').is_file())
        # the latest at the root, each release under its tag, every page with the site's one picker
        self.assertEqual((self.out / 'index.html').read_text(),
                         f'<body>v1.1.0<script src="versions.js" data-version="v1.1.0" data-build="{self.pages()[""]["build"]}"></script>\n</body>\n</html>\n')
        for v in listed['versions']:
            page = (self.out / v['path'] / 'index.html').read_text()
            self.assertIn(f'<script src="../versions.js" data-version="{v["tag"]}" data-build="{self.pages()[v["path"]]["build"]}"></script>', page)
            self.assertEqual(page.count('versions.js'), 1)
            self.assertEqual(json.loads((self.out / v['path'] / 'pkg' / 'build.json').read_text())['tag'], v['tag'])

    def test_master(self):
        self.site('v1.0.0')
        self.site('master')
        listed = assemble(self.sites, [release('v1.0.0', '2026-02-01', latest=True)], self.out)
        self.assertEqual(listed['latest'], 'v1.0.0')
        self.assertEqual(listed['versions'][1], {'kind': 'master', 'tag': 'master', 'commit': 'abc1234def',
                                                 'date': '2026-04-02', 'path': 'master/', 'prerelease': False})
        self.assertIn('data-version="v1.0.0"', (self.out / 'index.html').read_text())
        self.assertIn('data-version="master"', (self.out / 'master' / 'index.html').read_text())

    def test_files_of_two_builds_never_mixed(self):
        # what a page names: its own files, and what is none of them
        html = ('<link rel="stylesheet" href="style.css"><script type="importmap">{{ "imports": {{ "three": "./vendor/three.js", '
                '"three/addons/": "./vendor/addons/" }} }}</script><a href="https://example.com/app.js">{}</a><a href="other.html"></a>'
                '<script type="module" src="app.js"></script></body>')
        for tag in ('v1.0.0', 'master'):
            self.site(tag, html)
            for n in ('style.css', 'app.js', 'vendor/three.js', 'vendor/addons/a.js'):
                (self.sites / tag / n).parent.mkdir(parents=True, exist_ok=True)
                (self.sites / tag / n).write_text(f'{tag} {n}')
        assemble(self.sites, [release('v1.0.0', '2026-02-01', latest=True)], self.out)
        build = self.pages()['master/']['build']
        for page, own in (('', 'v1.0.0'), ('master/', build)):
            text = (self.out / page / 'index.html').read_text()
            for there in (f'href="./{own}/style.css"', f'"three": "./{own}/vendor/three.js"', f'"three/addons/": "./{own}/vendor/addons/"',
                          f'src="./{own}/app.js"', 'href="https://example.com/app.js"', 'href="other.html"'):
                self.assertIn(there, text)
            for n in ('style.css', 'app.js', 'vendor/three.js', 'vendor/addons/a.js'):
                self.assertTrue((self.out / page / own / n).is_file())
                self.assertIn(f'{page}{own}/{n}', self.pages()[page]['files'])
        # a release's own page, at an address that never changes what it shows, loads what is beside it
        self.assertIn('src="app.js"', (self.out / 'v1.0.0' / 'index.html').read_text())

    def test_latest_without_a_page(self):
        self.site('v1.0.0')
        self.site('v1.1.0-rc1')
        listed = assemble(self.sites, [
            release('v0.9.1', '2026-05-01', latest=True), release('v1.1.0-rc1', '2026-04-01', pre=True), release('v1.0.0', '2026-02-01'),
        ], self.out)
        self.assertEqual(listed['latest'], 'v1.0.0')

    def test_refused(self):
        with self.assertRaisesRegex(ValueError, 'no release has a page'):
            assemble(self.sites, [release('v1.0.0', '2026-01-01', latest=True)], self.out)
        self.site('v1.0.0', '<p>{}')
        with self.assertRaisesRegex(ValueError, 'no </body>'):
            assemble(self.sites, [release('v1.0.0', '2026-01-01', latest=True)], self.out)

    def test_a_tag_named_as_a_folder_of_the_page(self):
        self.site('pkg')
        with self.assertRaises(FileExistsError):
            assemble(self.sites, [release('pkg', '2026-01-01', latest=True)], self.out)


if __name__ == '__main__':
    unittest.main()
