#!/usr/bin/env bash
# Deep CI for untessellator-rs, against two sets:
#   - the Untessellator Gallery (the `gallery` submodule): every part scored face by face against its original STEP,
#     against ci/gallery-baseline.tsv (tests/gallery);
#   - the extended set (extended/, no labels): measured like SampleBracket, against ci/extended-baseline.tsv
#     (tests/regression.rs, extended_against_the_baseline).
# Minutes, not seconds: run it for changes to the painting or fitting, alongside (not instead of) ci/check.sh.
#
#   ci/deep-check.sh                  every part; fails on anything worse than the baselines
#   ci/deep-check.sh --update         regenerate both baselines (intended changes only, see AGENTS.md)
#   GALLERY_ONLY=00005663,p-0000 ci/deep-check.sh    only gallery parts whose id contains one of these (and no
#                                                    extended set)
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

step "extended set unchanged (ci/extended.sha256)"
sha256sum --quiet -c ci/extended.sha256 || fail "extended/ differs from ci/extended.sha256 (if intended: sha256sum extended/*/*.stl > ci/extended.sha256)"
untracked=$(comm -13 <(awk '{print $2}' ci/extended.sha256 | sort) <(ls extended/*/*.stl | sort))
[[ -z "$untracked" ]] || fail "extended files missing from ci/extended.sha256: $untracked"

step "build"
RUSTFLAGS="-D warnings" cargo build --release --tests || fail "build"

step "paint and score every part: gallery, then the extended set"
log=target/gallery-test.log
# the parts run one per core; each paints on its own thread (same result, no oversubscription)
extra=(); [[ $update == 1 ]] && extra=(UPDATE_BASELINE=1)
env UNTESSELLATOR_THREADS=1 "${extra[@]}" \
  RUSTFLAGS="-D warnings" cargo test --release --test gallery --test regression -- --ignored --nocapture \
    ${GALLERY_ONLY:+--exact gallery_against_the_baseline} 2>&1 | tee "$log" \
  | grep -vE "^\s*(Compiling|Running|Finished)" || true
grep -qE "^test result: FAILED|panicked" "$log" && fail "gallery (see above; this run's table: target/gallery-report.tsv)"
want=2; [[ -n "${GALLERY_ONLY:-}" ]] && want=1
[[ $(grep -c "^test result: ok. 1 passed" "$log") == "$want" ]] || fail "missing test results"

printf '\n\033[32mDeep CI passed\033[0m\n'
