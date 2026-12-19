# Tests, gate, baselines and test sets in detail

Read before running or changing tests, baselines, timings, hints or test data. The rules that always apply are in `AGENTS.md`.

## Test tiers: shortest first

Run the cheapest checks first and the long ones only when a change is ready:

1. While iterating: `cargo test --release --lib --test fits` (seconds), then
   `ci/check.sh --quick` (the small parts), and for painting changes `GALLERY_ONLY=<id>,<id> ci/check.sh` on the
   parts concerned.
2. Before every commit: `ci/check.sh --group small,medium`.
3. Before every push and release: `ci/check.sh --group all`.

When fixing a regression, check the part that regressed first, on its own (`GALLERY_ONLY=<id> ci/check.sh`
for a gallery or private part, or that part alone in a probe for a test part or a gear), then its group
(`--group <its group>`), and only once it is fixed run everything else.

Within each tier the tests run shortest first and stop at the first failing group, and every part's regressions
are printed as soon as it is painted, so a problem shows up early: stop a run as soon as one does, and fix it.

## Processing time is gated

Every part's painting time is checked against the time recorded for it on this machine (`ci/timing.tsv`,
`ci/extended-timing.tsv`, `ci/gallery-timing.tsv`, `ci/private-timing.tsv`; `tests/common/timing.rs`). The time is CPU time: each part paints
on a thread of its own and is charged that thread's CPU clock, so other work on the machine does not count:
- a part fails when it takes more than 2x its recorded time + 2 s, and a set when its total takes more than 1.25x
  its recorded total + 5 s;
- a watchdog stops the whole run (a `TIMEOUT:` line, exit code 124) when a part runs past 5x its time + 30 s (30
  minutes with no time), and the CI scripts put a `timeout` on every test step and the CLI step;
- every part has a fixed CPU budget for its painting, by its group: 10 s small, 20 s medium, 60 s large
  (`tests/common/timing.rs`, `budget`). Past it the part's watch cancels the painting and that part fails ("over
  its CPU budget"), the rest of the run going on. It holds on every machine, CI runners included, recorded times
  or none; `UNTESSELLATOR_CPU_BUDGET=off` lifts it for a run that looks at a slow part on purpose. A part over its
  budget is a processing problem to solve; changing a budget needs the user's approval, like a hint.
- a part stopped by a limit (its CPU budget or its memory quota) does not stop an update: its baseline row is
  written empty (its triangles, every other column 0: 0%, no group). Against an empty row, a part still over its
  limit is a note, not a regression, and one that paints again is a note ("paints now"), not compared: regenerate
  to record it. A part with real numbers that runs into a limit is a regression. Any other error of a part (a
  validator bug, a mesh not of its STEP) still stops an update.

The times are each machine's own, so they are not in git (`.gitignore`). Before testing on a machine, record them
from the code as committed: `UPDATE_TIMING=1 ci/check.sh --group all` (or a group at a time: a run records its
parts' times and keeps the others'). With none recorded nothing is failed for time. CI runners check no time
(`CI` set, or `UNTESSELLATOR_TIMING=off`, as `.github/workflows/ci.yml` sets).

A change that makes processing significantly slower needs another solution, not new times: don't record the times
again to get a slower change through. They are rewritten with the baselines (`UPDATE_BASELINE=1`,
`ci/check.sh --group all --update`) when a change is accepted.

### Comparing two builds' work: `ci/perf.sh`

CPU time does not reproduce on a shared machine (one binary's equivalence runs took 435 s and 481 s), so a few
percent slower cannot be told from noise by time. `ci/perf.sh <base> [<work>]` (outside the gate) measures the work
instead: it builds both alike (only the files the build reads, `Cargo.toml`, `Cargo.lock`, `src/` and each crate's
`Cargo.toml` and `src/`, copied to `target/perf/src` and built into `target/perf/build`, so no path moves the layout
and a doc edit or a stray file neither rebuilds nor enters `.git`), runs the CLI once per part under `perf stat`
(`ci/equivalence.sh`'s parts and hints, the classic and the NG flow, `PERF_ONLY` to filter; with `--solid` in
`PERF_FLAGS` SolidCraft is never started) and compares user-space instructions, branches and cycles, part by part
and in total.
- **Noise floor**: the base runs twice, the work once. A part changed only beyond 3x the larger of its own two base
  runs' difference and the set's root mean square of them; the total by the same rule. Some parts' counts switch
  between paths from run to run (up to 0.4% on one binary), so two base runs that agree prove little: a part beyond
  its floor but within 3x the largest base difference in the set is run twice more on each build (`PERF_CONFIRM`)
  and changed only when every work run lies beyond every base run. Only parts fully on their surfaces in the base's
  own report for that flow count (`deviation.on` shown as 100.0%); the others are named. Measured here twice (same
  binary on both sides, the usual load), classic and NG: per part median 0.006-0.007% in both, the set's rms
  0.039-0.041% and 0.013-0.018% (so a part changes beyond at least 0.12% and 0.04-0.05%), the largest base
  difference 0.29-0.40% and 0.07-0.16%; the total's floor 0.016-0.020% and 0.003-0.004%.
- **Cycles** (in the same group when the machine counts them correctly beside instructions): the total against the
  base's own floor, time-like and secondary; `CYCLES` flags instructions within their floor with cycles beyond
  theirs. With the parts run side by side its floor moves with the machine's load: 0.8-1.7% (classic) and
  1.0-2.8% (NG) here, per part a median 0.9-1.5%; the report calls it informational when its floor is above 2%.
- **Also reported**: user CPU time (secondary), the CLI's own peak resident memory (`/usr/bin/time` inside
  `perf stat`), page faults, context switches, migrations, and the context (commits, binary hashes, rustc, the release
  profile, CPU, kernel, perf, the load at start and end).
- **Runs belong to a binary**: `target/perf/runs/<binary hash>/<machine>/<flow>/run1`, `run2`, ... The base takes
  runs 1 and 2, the work run 1, each reused when it exists with every counter counted now (`PERF_FRESH=1` measures
  both again); when both sides are the same binary the work takes a run the base does not use. Of each part only its
  counts and `deviation.on` are kept, not the painted output (1.3-1.5 MB a run of the set); the newest 8 binaries'
  builds and runs are kept, older ones removed (`PERF_KEEP`). One invocation at a time: a second waits for the first
  (a lock in `target/perf`).
- **Cost** (CPU time of the whole script, the builds already made): a first comparison, three runs of the set, 18-19
  CPU-minutes classic and 27-28 NG; against a base measured before, one run of the set (about a third of that) plus
  the confirmations: with 94 and 108 parts to confirm (a change of about 1% on most large parts) 14 and 28 measured.
  Nothing new to measure (the same command again): only the probe and the report, under a minute.
- **Tier 2** (`--tier2 <names|all>`, opt-in and unproven): branch misses and cache misses, with cycles, one part at a
  time pinned to a core, the base 3 times and the work twice in turns (`PERF_T2_RUNS`). Far noisier (5-15% here under
  load). A part whose instructions are flat while cycles and cache misses rise beyond their floor is flagged
  `LAYOUT`: the code moved, not more work. No real commit has shown one here: the case it was built for, bcd96da
  against its parent, measured instructions flat, cycles inside the base's range and L1i misses down on all six
  parts; the flag was only seen to fire on doctored counts. Its events are probed only when it is asked for.
- **`--record <names>`**: instructions and cycles per function (`perf record`). The period follows the kernel's
  sample-rate limit (2000 a second in this VM, so a part painted in a second gets about a thousand samples), so each
  build is recorded `PERF_RECORD_RUNS` times (default 20) and the samples summed; functions are ordered by how far
  their move lies beyond its sampling error (the square root of their samples), and marked beyond 5 of it.
  Checked on a part painted in about a second (00000022_002) with a loop added that costs it 1.3%: the loop is the
  first line, at 13 sigma; the same binary against itself marks nothing (the largest move 4.1 sigma). About 30
  CPU-seconds per part and build. Exact counts per function, with no sampling error, would take valgrind's
  callgrind (not installed): instructions per function and per source line, deterministic but for the seeds, at
  some 50 times the run time; its cache simulation (cachegrind) models a cache rather than measuring this CPU's.
- Each counter is probed alone at the start, then in the groups it will run in: one that is not supported, reads 0,
  or reads otherwise in company is left out and named, never shown as 0. (In this VM six hardware events at once read
  wrong, instructions 4% low, while perf says they ran 100% of the time; so every tier-2 pass counts instructions
  too, checked against the same build's own count within the part's floor.) With no counters at all (a hosted
  runner) it says so and exits 0.
- **Limits**: instructions are not time (a layout or cache effect changes time at equal instructions); counts compare
  only within one toolchain and one CPU; only CLI runs are measured, not the regression tests' in-process painting;
  no split by stage (`--record` gives functions). A part's count varies from run to run, 0.005% typically, up to 0.4%
  on a few parts. The cause is mostly the hash maps' random seeds: with `getrandom` fixed (a preloaded shim, seen
  called) five runs of four of the most variable parts agreed to within 0.7-7.6 thousand instructions, from
  140 thousand to 2.1 million, and to within 100-600 with address randomization off as well; a fixed loop of 1.6e9
  instructions varies by 26-69 on its own, so what remains is the counter and the memory layout (which changes the
  count, never the output). The clock the CLI gives the watch only times steps: faking it changed nothing. With the
  core's maps on a fixed-seed hasher (a scratch build, not in the tree) two runs of one binary differ by a median
  of 1e-7 to 5e-7 and at most 1e-4, and every output stays the same.

## What the gate checks

1. `testdata/` matches `ci/testdata.sha256`: the test meshes and their truth labels are unchanged.
2. `cargo fmt --check`.
3. A release build of the whole workspace (edition 2024, Rust 1.95 or later) with warnings as errors.
   - `untessellator-core` and `untessellator-export` built for WebAssembly (`wasm32-unknown-unknown`, `wasm32-wasip1`; `rustup target add` them), and
     `examples/paint_summary.rs` run under Node's WASI (`ci/wasi-run.mjs`): it must print what it
     prints natively. Keep those two crates free of anything WebAssembly lacks (threads, files, clocks, environment)
     outside `stl::load`.
4. No panics in `untessellator-core` (see "No panics in the core"), then clippy over everything with every warning an error
   (`-D warnings`; SolidCraft's settings in `[workspace.lints]`). A loop that indexes parallel arrays or a
   matrix's rows and columns may take `#[allow(clippy::needless_range_loop)]` on its function, with the reason on
   the line; any other allow needs the same and a good reason. The library crates `#![forbid(unsafe_code)]`.
5. The unit tests: every crate's, `tests/fits.rs` (each fitter recovers an exact primitive), `tests/explore/`
   (exploring on meshes made by `tests/explore/shapes.rs`; known faults as ignored tests),
   `tests/validate.rs`, `tests/brep.rs` (the exact parts as exact solids, checked in SolidCraft
   where it is installed), `tests/memory.rs`, and the gallery's reader of compressed STEP files.
6. Then, for each group run (small, medium, large, in that order), every set's parts of that group:
   - `tests/truth.rs`: every labelled face is found whole with the right type.
   - `tests/regression.rs`: every test part's numbers against `ci/baseline.tsv` and its time against
     `ci/timing.tsv`, and the report and GLB well formed, and no validator bug on any part.
   - The CLI on the test parts (`testdata/*.stl`), with its JSON, GLB and HTML checked.
   - The extended set, the gallery and the private set (see "The sets" below).

7. After the groups, the plane check (`tests/gallery/planes.rs`): the plane detection (**PD**,
   `crates/untessellator-core/src/plane_detection.rs`) alone, no painting, against each part's STEP planes. A STEP
   plane is found when one detected plane holds 90% of its facets. `simple` (the default, before every commit) runs
   the ten parts of `ci/planes/simple-parts.txt` (4 small, 4 medium, 2 large, gallery and private); `full` (with
   `--group all`, or `--planes full`) every gallery and private part; `--planes none` skips it. Its report,
   `ci/planes/<simple|full>.txt`, is tracked in git: the STEP planes found of all (in all, by group, by set), the
   planes detected and of those the wrong ones (under 90% of their facets on the STEP's plane faces), the time spent (the stage's in-process time, and the CPU of the detection and of loading and
   labelling), the parts with fewer planes found than their STEP has, and those with wrong planes. Commit it with a change that moves it. It
   fails only when a part cannot be read. As the gallery test, it takes a part with freeform STEP faces only with
   `--freeform`, and lists apart, uncounted, a part not annotated or whose mesh is not of its STEP. Its times differ
   from run to run.

Steps 1-5 run once, however many groups; `GALLERY_ONLY` skips them (a build instead) and every set but the gallery
and the private set.

## No regressions: the baseline

`ci/baseline.tsv` holds, per test part:
- group and type counts
- worst and RMS deviation (× the diagonal)
- the area share on its surface, doubtful, likely wrong and with no surface
- clean and typed shares and faces found whole, for labelled parts
- the outline's length (`perimeter`) and turning (`turns`), and the true faces' (`*_truth`) for labelled parts
- the borders' faults (`brep::conflicts`, as the CLI and the web page warn of them; lower is better): border vertices
  off the intersection of their surfaces (`border_off`), those where the two surfaces do not meet (`border_open`),
  corners whose surfaces do not meet (`corners_open`), and neighbouring pairs the painter's merge test holds as one
  (`split_pairs`)

The regression test fails when any of these gets worse, and when any count changes at all. The painting is
deterministic, so a changed count always means changed behaviour. `perimeter` and `turns` must not rise.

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

## Per-part hints

`ci/hints.tsv` gives a part of any test set hints: `skip` leaves it out, `tol=<mm>` paints it with that tolerance
(as `untessellator --tol`), for a part whose mesh is known to be that coarse. Every hint says why on its line.

- A hint moves a part's numbers like a code change: regenerate the baselines with it and say so in the commit.
- A `tol=` hint is the last resort, for a part whose mesh the regions' own tolerances cannot read (its STEP itself a mesh).
- Adding, changing or removing a hint needs the user's approval, like a trade-off. Never add one to hide a
  regression: a `skip` or a raised `tol` that makes a failing part pass is weakening the gate.

## The sets: test parts, extended, gallery, private

Each group runs four sets, each against its own baseline:
- the test parts (`testdata/`, `ci/baseline.tsv`, above);
- the extended set (`stls_collection/unannotated/`, meshes without CAD, and the optional private
  `stls_collection_private/unannotated/` as `private/...`): measured like SampleBracket, against
  `ci/extended-baseline.tsv`;
- the Untessellator Gallery (the `gallery` git submodule, 313 CAD parts: the 185 the studio matched and the 128 it
  missed, extracted to `target/gallery/` by `ci/gallery-extract.sh`): each scored face by face against its original
  STEP, and its deviation, against `ci/gallery-baseline.tsv`;
- the private annotated set (`stls_collection_private/annotated/`, 236 CAD parts, each `input.ctm` and
  `original.step.zst`; where it is checked out): scored like the gallery, against `ci/private-baseline.tsv`.

The gallery and the private set end with the parts to review (not face for face, or with area off their surfaces).

- Every set's baseline has the border fault columns too, and a rise in any of them is a regression (a fall a note in
  the gallery and the private set). A baseline written before a column was added (new columns go last) reads it as
  NaN, compared with nothing, until it is regenerated.
- Every baseline follows the same rules as `ci/baseline.tsv`: never edit it by hand, regenerate it
  (`ci/check.sh --group all --update`) only for an intended change, commit it with that change, and get the user's
  approval for a trade-off. An update of some groups rewrites those parts' rows and keeps the others'.
- No freeform part runs in CI: of the gallery and the private set, only the parts whose STEP faces are all analytic
  (plane, cylinder, cone, sphere, torus) run, as no freeform surface is fitted. A part with a B-spline or other
  freeform face (a surface of revolution, an extrusion, an offset) is left out, its baseline row kept unchecked.
  `--freeform` takes them too, for a run that looks at them on purpose; the gate before a commit or push does not.
- A part whose original STEP is itself a triangle mesh (90% or more of its faces a plane with three straight edges),
  or has no faces at all (`tests/gallery/step.rs`), has no design faces to score against: it is not annotated. Its
  face scores are 0 and left out of the summary, and it is reviewed on its deviation alone; the rest of its row is
  checked as usual.
- `ci/reviewed.tsv` lists gallery and private parts the user has looked at and accepted: they are left out of the
  "to review" list, and their baseline rows are still checked. Add a part only when the user says it is reviewed,
  with the date and what was accepted.
- `GALLERY_ONLY=<id>,<id> ci/check.sh` runs some gallery and private parts (every group, unless `--group` says), and
  no other set, while iterating (it never writes a baseline).
- A large part holds hundreds of bytes a triangle: the gallery and private parts paint at most 4 million triangles
  at once (`GALLERY_TRIANGLES`), a larger part alone.
- Don't modify `gallery/`. Moving the submodule to a newer gallery commit is a change of its own: bump it, run
  `ci/check.sh --group all --update`, and commit both together, saying which parts were added or removed.

## Test data

- Don't modify files in `testdata/`, `stls_collection/` or `stls_collection_private/`.
- The extended set lives in its own repository, `untessellator-rs_stls_collection`, a git submodule at
  `stls_collection/` (`git submodule update --init stls_collection`; `ci/check.sh` fetches it). To add to it:
  commit the meshes to that repository's `unannotated/<set>/` with their license and source in its
  `unannotated/README.md`, as `.stl` or as OpenCTM `.ctm` (`ctmconv in.stl out.ctm --method MG1 --level 9`: lossless,
  about a tenth of the size; never both for one part), move the submodule here to that commit, regenerate
  `sha256sum` of its `unannotated/*/*.stl` and `*.ctm` into `ci/extended.sha256` and the baselines
  (`ci/check.sh --group all --update`), and commit all of it together. Only add meshes whose license allows it.
- A mesh with no license to publish it goes to the private repository, `stls_collection_private`, an optional
  submodule at `stls_collection_private/` (`update = none`, so a clone without access skips it; fetch it with
  `git -c submodule.stls_collection_private.update=checkout submodule update --init stls_collection_private`), the
  same way, with `ci/extended-private.sha256`. Never copy its meshes into a public repository. Without it, the
  extended set skips its parts (`private/...` in `ci/extended-baseline.tsv`) and a baseline update keeps their
  rows. Its `annotated/<id>/` parts (the private set) hold `input.ctm` (MG1, level 9) and `original.step.zst`
  (`zstd -19 --long=27`; the tests read it with the `zstd` crate): add one the same way, then
  `ci/check.sh --group all --update`.
- To add a part: add the `.stl` (and a `.truth.json` if it's labelled), add it to `PARTS` in
  `tests/regression.rs`, regenerate the checksums with `sha256sum testdata/* > ci/testdata.sha256` and the
  baseline, and commit all of it together.
