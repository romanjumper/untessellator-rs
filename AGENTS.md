# Working on untessellator-rs

Instructions for coding agents (and people) changing this repository.

## The rule: run CI before every push

**Before any `git push`, run `ci/check.sh` on the exact commit being pushed, and push only if it ends with
`CI passed`.** No exceptions for "small" or "docs-only" changes that touch `src/`, `tests/`, `ci/` or `testdata/`.

```sh
ci/check.sh            # full gate, about a minute
ci/check.sh --quick    # skips the CLI end-to-end step; fine while iterating, never as the pre-push run
```

- Commit first, then run the gate on a clean tree (`git status` shows nothing), then push. If you change anything
  after the run, run it again.
- If it fails, fix the cause. Do not push and do not weaken the gate to get it through.
- When reporting a push, say that `ci/check.sh` passed and paste its last lines; if you could not run it, say so
  and do not push.

## What the gate checks

1. `testdata/` matches `ci/testdata.sha256`: the test meshes and their truth labels are unchanged.
2. `cargo fmt --check`.
3. A release build of everything with warnings as errors.
4. Clippy, report only.
5. The tests:
   - `tests/fits.rs`: each fitter recovers an exact primitive.
   - `tests/truth.rs`: every labelled face is found whole with the right type.
   - `tests/regression.rs`: every part's numbers against `ci/baseline.tsv`, and the report, GLB and viewer
     well formed.
6. The CLI on every `testdata/*.stl`, with its JSON, GLB and HTML checked.

## The design rule: short, smooth outlines within tolerance

Group finding must keep the groups' outlines as short and as smooth as it can while every group stays within its
surface tolerance. The outline outranks precision: a shorter or smoother outline is worth more than a fraction of a
micrometre less deviation, because a long or jagged outline is a worse face for an export. When a change trades
the two, prefer the outline.

`smooth::outline` (`src/smooth.rs`) measures it, and every baseline has both numbers (lower is better; a rise
fails), with the true faces' as the target for labelled parts (`*_truth`):
- `perimeter`: the length of the boundary between groups (each edge between two groups once: half the sum of the
  groups' perimeters).
- `turns`: its total turning, in turns (a circular edge is 1), corners where three or more groups meet not counted.

## No regressions: the baseline

`ci/baseline.tsv` holds, per test part:
- group and type counts, and supergroups
- worst and RMS deviation (× the diagonal)
- the area share on its surface, doubtful, likely wrong and with no surface
- clean and typed shares and faces found whole, for labelled parts
- the outline's length (`perimeter`) and turning (`turns`), and the true faces' (`*_truth`) for labelled parts

The regression test fails when any of these gets worse, and when any count changes at all. Auto-paint is
deterministic, so a changed count always means changed behaviour. The one count that may move one way is
`supergroups` (groups recognised as one surface): more is better, fewer fails. `perimeter` and `turns` must not rise.

- **Never edit `ci/baseline.tsv` by hand, and never regenerate it to make a failure go away.**
- Regenerate it only when the change is intended and is an improvement or a deliberate trade-off:
  `UPDATE_BASELINE=1 cargo test --release --test regression`. Then commit the baseline diff in the same commit
  as the change, and say in the commit message which numbers moved and why.
- A trade-off, where one part gets better and another worse, needs the user's explicit approval before the
  baseline is regenerated, with one exception: deviation (worst or RMS) that gets worse but stays under one
  micrometre (0.001 mm absolute: `*_rel` x the part's diagonal) needs no approval; say in the commit message which
  numbers moved. A longer `perimeter` or more `turns` always needs approval.
- Never loosen the tolerances in `tests/regression.rs` (`SHARE_SLACK`, `DEV_FACTOR`, `DEV_FLOOR`) or
  `tests/truth.rs` to pass.

## Deep CI: the gallery and the extended set

`ci/deep-check.sh` paints every part of the Untessellator Gallery (the `gallery` git submodule, 185 CAD parts) and
scores each face by face against its original STEP, against `ci/gallery-baseline.tsv`. Then it measures the
extended set (`extended/`, meshes without CAD) like SampleBracket, against `ci/extended-baseline.tsv`. It takes
about 7 minutes, so it is not part of `ci/check.sh`.

- Run it before pushing any change to the painting or fitting (`src/paint.rs`, `src/grow.rs`, `src/fit.rs`,
  `src/surface.rs`, `src/mesh.rs`), as well as `ci/check.sh`. It must end with `Deep CI passed`.
- Both baselines follow the same rules as `ci/baseline.tsv`: never edit it by hand, regenerate it
  (`ci/deep-check.sh --update`) only for an intended change, commit it with that change, and get the user's
  approval for a trade-off.
- `GALLERY_ONLY=<id>,<id> ci/deep-check.sh` runs some gallery parts, and not the extended set, while iterating (it
  never writes a baseline).
- Don't modify `gallery/`. Moving the submodule to a newer gallery commit is a change of its own: bump it, run
  `ci/deep-check.sh --update`, and commit both together, saying which parts were added or removed.

## Test data

- Don't modify files in `testdata/` or `extended/`.
- To add to the extended set: put the `.stl` files in `extended/<set>/` with their license and source in
  `extended/README.md`, regenerate `sha256sum extended/*/*.stl > ci/extended.sha256` and the baselines
  (`ci/deep-check.sh --update`), and commit all of it together. Only add meshes whose license allows it.
- To add a part: add the `.stl` (and a `.truth.json` if it's labelled), add it to `PARTS` in
  `tests/regression.rs`, regenerate the checksums with `sha256sum testdata/* > ci/testdata.sha256` and the
  baseline, and commit all of it together.

## Context

This is a Rust port of the Untessellator studio's geometry (`../Untessellator/js/`); `README.md` maps each module
to its source and lists where the port differs. The studio is the reference: when porting more of it, check the
same parts in both and compare results.
