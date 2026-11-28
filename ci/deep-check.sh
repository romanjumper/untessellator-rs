#!/usr/bin/env bash
# Deep CI for untessellator-rs: auto-paint every part of the Untessellator Gallery (the `gallery` submodule) and score
# it face by face against the part's original STEP, against ci/gallery-baseline.tsv. Minutes, not seconds: run it
# for changes to the painting or fitting, alongside (not instead of) ci/check.sh.
#
#   ci/deep-check.sh                  every part; fails on anything worse than the baseline
#   ci/deep-check.sh --update         regenerate ci/gallery-baseline.tsv (intended changes only, see AGENTS.md)
#   GALLERY_ONLY=00005663,p-0000 ci/deep-check.sh    only parts whose id contains one of these
#   GALLERY_JOBS=4 ci/deep-check.sh   parts painted at once (default: every core)
set -euo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."

update=0
[[ "${1:-}" == "--update" ]] && update=1
step() { printf '\n\033[1m== %s\033[0m\n' "$*"; }
fail() { printf '\n\033[31mDEEP CI FAILED: %s\033[0m\n' "$*" >&2; exit 1; }

step "gallery submodule"
if [[ ! -f gallery/data/gallery.json ]]; then
  git submodule update --init gallery || fail "could not fetch the gallery submodule"
fi
git -C gallery log -1 --format='gallery at %h: %s'
[[ -z "$(git -C gallery status --porcelain)" ]] || fail "gallery/ has local changes"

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
    stamp = os.path.join(d, '.zip-mtime')
    mt = str(os.path.getmtime(z)) + ' ' + str(os.path.getsize(z))
    if os.path.exists(stamp) and open(stamp).read() == mt:
        fresh += 1
        continue
    os.makedirs(d, exist_ok=True)
    with zipfile.ZipFile(z) as f:
        for m in want:
            with f.open(m) as src, open(os.path.join(d, m), 'wb') as dst:
                dst.write(src.read())
    open(stamp, 'w').write(mt)
    n += 1
# parts no longer in the gallery
for d in glob.glob(os.path.join(out, '*')):
    if os.path.basename(d) not in ids:
        import shutil; shutil.rmtree(d)
print(f'{len(ids)} parts: {n} extracted, {fresh} already there')
PY

step "build"
RUSTFLAGS="-D warnings" cargo build --release --tests || fail "build"

step "paint and score every part"
log=target/gallery-test.log
# the parts run one per core; each paints on its own thread (same result, no oversubscription)
extra=(); [[ $update == 1 ]] && extra=(UPDATE_BASELINE=1)
env UNTESSELLATOR_THREADS=1 "${extra[@]}" \
  RUSTFLAGS="-D warnings" cargo test --release --test gallery -- --ignored --nocapture 2>&1 | tee "$log" \
  | grep -vE "^\s*(Compiling|Running|Finished)" || true
grep -qE "^test result: FAILED|panicked" "$log" && fail "gallery (see above; this run's table: target/gallery-report.tsv)"
grep -q "^test result: ok. 1 passed" "$log" || fail "no test result"

printf '\n\033[32mDeep CI passed\033[0m\n'
