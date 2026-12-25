#!/usr/bin/env python3
"""The site of every release as assemble.py lays it out, on small made-up pages: python3 web/versions/assemble_test.py
(the gate's web step runs it)."""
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
                         '<body>v1.1.0<script src="versions.js" data-version="v1.1.0"></script>\n</body>\n</html>\n')
        for v in listed['versions']:
            page = (self.out / v['path'] / 'index.html').read_text()
            self.assertIn(f'<script src="../versions.js" data-version="{v["tag"]}"></script>', page)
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
