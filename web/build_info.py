#!/usr/bin/env python3
"""What a page is built from, for the label beside its title: web/build_info.py <out.json> (web/build.sh writes
pkg/build.json with it; web/dev.py answers with it as it is at the moment). `kind` says whose build it is:
`release` or `master` as GitHub Pages serves them (UNTESSELLATOR_KIND, set by web/versions/sites.sh), else `local`."""
import datetime
import json
import os
import pathlib
import re
import subprocess
import sys

root = pathlib.Path(__file__).resolve().parent.parent


def git(*args):
    return subprocess.run(['git', '-C', str(root), *args], capture_output=True, text=True).stdout.strip()


def info():
    version = re.search(r'^version\s*=\s*"([^"]+)"', (root / 'Cargo.toml').read_text(encoding='utf-8'), re.M)
    repo = os.environ.get('UNTESSELLATOR_REPO') or os.environ.get('GITHUB_REPOSITORY') or ''
    if not repo:
        m = re.search(r'github\.com[:/]([^/]+/[^/]+?)(\.git)?$', git('remote', 'get-url', 'origin'))
        repo = m.group(1) if m else ''
    kind = os.environ.get('UNTESSELLATOR_KIND') or 'local'
    if kind not in ('release', 'master', 'local'):
        sys.exit(f'UNTESSELLATOR_KIND={kind}: release, master or local')
    return {
        'kind': kind,
        'version': version.group(1) if version else '',
        # the release's tag, or the tag on the commit
        'tag': os.environ.get('UNTESSELLATOR_TAG') or git('describe', '--tags', '--exact-match'),
        'commit': git('rev-parse', 'HEAD'),
        'date': git('log', '-1', '--format=%cI'),
        # changes to tracked files
        'dirty': bool(git('status', '--porcelain', '--untracked-files=no')),
        'built': datetime.datetime.now(datetime.timezone.utc).strftime('%Y-%m-%dT%H:%M:%SZ'),
        'repo': repo,
    }


if __name__ == '__main__':
    text = json.dumps(info())
    pathlib.Path(sys.argv[1]).write_text(text, encoding='utf-8')
    print('build', text)
