#!/usr/bin/env bash
# Every release's page as web/site.sh built it, for web/versions/assemble.py: into <work>/sites/<tag>/, with the
# list of releases in <work>/releases.json. A release keeps its built page as an asset, site-<tag>.tar.gz, so it is
# built once, by the toolchain of its day; one without the asset is built here from its tag, and with --attach the
# result is attached to it. A release from before web/site.sh has no page and is passed over.
# Master's page (origin/master) goes into <work>/sites/master/, built every time and never attached.
#
#   web/versions/sites.sh [--attach] <work>      # needs gh (GH_TOKEN), the tags fetched; <work>: a new folder
#
# To have a release's page built again: delete its site-<tag>.tar.gz and run the Pages workflow by hand.
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
attach=0
[[ "${1:-}" == "--attach" ]] && { attach=1; shift; }
[[ $# == 1 ]] || { echo "usage: web/versions/sites.sh [--attach] <work>" >&2; exit 2; }
mkdir -p "$1/sites" "$1/assets" "$1/trees"
work="$(cd "$1" && pwd)"
cd "$root"
gh release list --limit 1000 --json tagName,publishedAt,isLatest,isPrerelease,isDraft > "$work/releases.json"
mapfile -t tags < <(python3 -c 'import json, sys; print("\n".join(r["tagName"] for r in json.load(open(sys.argv[1])) if not r["isDraft"]))' "$work/releases.json")
for tag in "${tags[@]}"; do
  asset="site-$tag.tar.gz"
  # asked for by name first, so that a download that fails is an error, not a release without the asset
  assets="$(gh release view "$tag" --json assets -q '.assets[].name')"
  if grep -qxF "$asset" <<< "$assets"; then
    echo "$tag: its page, as attached"
    gh release download "$tag" --pattern "$asset" --dir "$work/assets"
    mkdir "$work/sites/$tag"
    tar xzf "$work/assets/$asset" -C "$work/sites/$tag"
  elif git cat-file -e "refs/tags/$tag:web/site.sh" 2> /dev/null; then
    echo "$tag: building its page"
    git worktree add --detach "$work/trees/$tag" "refs/tags/$tag"
    UNTESSELLATOR_KIND=release UNTESSELLATOR_TAG="$tag" "$work/trees/$tag/web/site.sh" "$work/sites/$tag"
    tar czf "$work/assets/$asset" -C "$work/sites/$tag" .
    if [[ $attach == 1 ]]; then
      # not attached (a release locked against changes), the page is still served, and built again next time
      gh release upload "$tag" "$work/assets/$asset" || echo "::warning::$asset could not be attached to $tag"
    fi
  else
    echo "$tag: from before the page"
  fi
done
echo "master: building its page"
git worktree add --detach "$work/trees/master" refs/remotes/origin/master
UNTESSELLATOR_KIND=master "$work/trees/master/web/site.sh" "$work/sites/master"
