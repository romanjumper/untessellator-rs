# Tests, gate, baselines and test sets in detail

Read before running or changing tests, baselines, the work checks, hints or test data. The rules that always apply are in `AGENTS.md`.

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

Within each tier the tests run fewest instructions first (by their reference) and stop at the first failing group,
and every part's regressions are printed as soon as it is painted, so a problem shows up early: stop a run as soon
as one does, and fix it.

## Work is gated, not time

A part's work is the user-space instructions its painting thread runs, counted in the gate's own runs (no extra
run of any part): `tests/common/work.rs` opens a hardware counter on each painting thread (`perf_event_open`, the
calling thread alone, kernel excluded) where the CPU clock was read before. The core paints on the calling thread
only, so the count is the part's painting, whatever else the machine runs: two gates at once under a full CPU load
count what one does alone. The count is the part's whole closure (loading, painting, measuring, scoring). Its painting
repeats to about 1e-6, and with the tests' maps on the core's fixed hasher as well (`untessellator::hashing`) so did
the closure, over five runs of the test parts in a row. Between the gate's runs a part still moves by about 1e-4
(median), up to about 1% on the smallest parts, and a set's total by under 1e-3: what remains is not pinned down (it
moves with what the process did before and beside the part, likely the allocator's state). That is far within the
limits, so no slack is added.
- **The reference** is a record of each part's count, cached outside every clone, never in git:
  `${UNTESSELLATOR_CACHE:-~/.cache/untessellator}/work/<key>/<set>.tsv` (`testdata`, `extended`, `gallery`,
  `private`, `regions`). The key (`ci/work.sh`) is the content that decides the work: the files the tests are built
  from (`Cargo.*`, `src/`, `tests/`, each crate's `Cargo.toml` and `src/`), `ci/hints.tsv`, the baselines (the
  tolerances they record), the test data's checksums, the submodules' commits, `ci/gallery-extract.sh`; then the
  toolchain (`rustc -vV`) and the CPU. Clones with the same content share a record; a doc edit keeps it.
  The reference is the "before": a part's count in the record of the nearest first-parent ancestor commit (of other
  content) that has it; `ci/check.sh` passes them nearest first. This content's own record is used for a part only
  when it was accepted (`--update-work`) or no ancestor has the part, so a rerun is compared with what came before,
  never with itself. With no record at all the run records itself, compares nothing and says so.
- **The checks**, ratios of counts: a set fails when its total (over the parts both have) is above 1.02 x its
  reference's; a part fails above 2 x its own and is noted above 1.25 x. The gate prints, per set, the ratio, the
  commit the reference is from and the parts that moved most. A `GALLERY_ONLY` run checks the parts, not the total.
- **Recording**: a run of a whole set that fails nothing records its parts under its own key, keeping the parts it did
  not run (another group's). `--update` writes baselines, not work: the gallery, the private set and the regions
  are checked as in any run, and over a limit the update fails with the ratio and writes nothing; the test parts and
  the extended set paint without their recorded tolerances in an update (the tolerance game, `hints::paint`), so
  their work there is not a run's: neither compared nor recorded, the run after the update checks it. Only
  `--update-work` (`UPDATE_WORK=1`, also in `ci/region-check.sh`) records work over a limit, its parts marked
  accepted (later passing runs keep the mark): it is for a slowdown the user approved, and for nothing else; for the
  test parts and the extended set, use it in a run without `--update`. Gates recording at once merge under a lock
  and write whole files, renamed into place.
- **Budgets**: every part has a fixed work budget, by its group: 5.8e10 instructions small, 1.2e11 medium, 3.5e11 large
  (`tests/common/work.rs`: the old 10, 20 and 60 CPU-seconds at the rate of the machine they were set on, the sets'
  instructions over their CPU-seconds, rounded up to two significant figures). They count the painting (`hints::paint`),
  not the part's loading and scoring, which its record counts too. Past it the part's watch cancels the painting and
  that part fails ("over its work budget"), the rest of the run going on. Where no counter opens the budgets are 10, 20
  and 60 CPU-seconds of the part's thread. `UNTESSELLATOR_CPU_BUDGET=off` lifts them for a run that looks at a slow part
  on purpose. A part over its budget is a processing problem to solve; changing a budget needs the user's approval, like
  a hint.
- A part stopped by a limit (its work budget or its memory quota) does not stop an update: its baseline row is
  written empty (its triangles, every other column 0: 0%, no group). Against an empty row, a part still over its
  limit is a note, not a regression, and one that paints again is a note ("paints now"), not compared: regenerate
  to record it. A part with real numbers that runs into a limit is a regression. Any other error of a part (a
  validator bug, a mesh not of its STEP) still stops an update.
- **Hangs**, never load: the tests' watchdog stops the run (a `TIMEOUT:` line, exit code 124) when a part's thread
  has done no work for 120 s of the wall clock (asleep, deadlocked: load slows a thread, never stops it) or has done
  more than its ceiling (a loop that never asks its watch): 3 x its budget; for the regions, which paint with no
  budget, 3 x its reference's work or the large budget, whichever is more, and with no reference (a first run on an
  empty cache) 10 x the large budget. `ci/guard.sh` wraps every step of the scripts: it stops a step whose processes
  used no CPU for 5 minutes, or more CPU-seconds than its limit x the cores (what it could use on an idle machine).
  No step has a time limit.
- When the counter had to share the hardware (perf scales its count by its enabled over running times), the part's
  line says `(scaled)` and the set's notes count such parts.
- **Without a counter** (a CI runner: `CI` set; another OS; no permission, `perf_event_paranoid` above 2; or
  `UNTESSELLATOR_WORK=off`) no work is checked or recorded, the run says so, the budgets are CPU seconds and the
  watchdog watches the thread's CPU clock.
- **On GitHub's runners** (`GITHUB_ACTIONS` set) the two long patch tests (`walls_anywhere_on_the_border`,
  `guides_found_on_freeform_faces` in `patch/tests.rs`) skip themselves and say so: they alone take most of the CPU
  the guard gives the unit tests there. They run wherever else the gate runs, so run the gate locally before a push.

A set total above 1.02 x its reference needs the user's approval or another solution: never record again, nor use
`--update-work`, to get a slower change through without it. Nothing here is in git: the reports (`ci/coverage/`,
`ci/planes/`) keep no time and no count, so a run that changes no result leaves the tree clean; the times are printed
only.

### Comparing two builds' work: `ci/perf.sh` (on request)

The gate compares a change with its reference by itself. `ci/perf.sh <base> [<work>]` is for comparing two arbitrary
builds, and for `--record`, when asked: it builds both alike (only the files the build reads, `Cargo.toml`,
`Cargo.lock`, `src/` and each crate's `Cargo.toml` and `src/`, copied and built in the shared cache,
`${UNTESSELLATOR_CACHE:-~/.cache/untessellator}/perf`, so no path moves the layout, a doc edit or a stray file
neither rebuilds nor enters `.git`, and clones share builds and runs), runs the CLI once per part under `perf stat`
(`ci/equivalence.sh`'s parts and hints, the classic and the NG flow, `PERF_ONLY` to filter; with `--solid` in
`PERF_FLAGS` SolidCraft is never started, and a build that knows `--allow-invalid` is given it, so that both write
every STEP file; a build with the B-rep check runs it, writing and checking the STEP file each round, so its solids'
work on refused parts is not a like-for-like comparison with a build from before) and compares user-space instructions, branches and cycles, part by part
and in total. Its reports go to `target/perf`.
- **Noise floor**: the base runs twice, the work once. A part changed only beyond 3x the larger of its own two base
  runs' difference and the set's root mean square of them; the total by the same rule. Some parts' counts switch
  between paths from run to run, so two base runs that agree prove little: a part beyond its floor but within 3x the
  largest base difference in the set is run twice more on each build (`PERF_CONFIRM`) and changed only when every
  work run lies beyond every base run. Only parts fully on their surfaces in the base's own report for that flow
  count (`deviation.on` shown as 100.0%); the others are named. The floors are of the order of 1e-6 per part and
  1e-5 for a total; the report prints its own.
- **Cycles** (in the same group when the machine counts them correctly beside instructions): the total against the
  base's own floor, time-like and secondary; `CYCLES` flags instructions within their floor with cycles beyond
  theirs. Its floor moves with the machine's load (percents, where instructions' is thousandths of one); the report
  calls it informational when its floor is above 2%.
- **Also reported**: user CPU time (secondary), the CLI's own peak resident memory (`/usr/bin/time` inside
  `perf stat`), page faults, context switches, migrations, and the context (commits, binary hashes, rustc, the release
  profile, CPU, kernel, perf, the load at start and end).
- **Runs belong to a binary**: `<cache>/perf/runs/<binary hash>/<machine>/<flow>/run1`, `run2`, ... The base takes
  runs 1 and 2, the work run 1, each reused when it exists with every counter counted now (`PERF_FRESH=1` measures
  both again); when both sides are the same binary the work takes a run the base does not use. Of each part only its
  counts and `deviation.on` are kept, not the painted output; the newest 8 binaries' builds and runs are kept, older
  ones removed (`PERF_KEEP`). One invocation at a time on the machine: a second waits for the first (a lock in the
  cache).
- **Cost**: three runs of the set and their confirmations, tens of CPU-minutes a flow; against a base measured
  before, one run of the set; nothing new to measure, only the probe and the report.
- **`--record <names>`**: instructions and cycles per function (`perf record`). The period follows the kernel's
  sample-rate limit, so each build is recorded `PERF_RECORD_RUNS` times (default 20) and the samples summed;
  functions are ordered by how far their move lies beyond its sampling error (the square root of their samples), and
  marked beyond 5 of it. Exact counts per function, with no sampling error, would take valgrind's callgrind.
- Each counter is probed alone at the start, then in the groups it will run in: one that is not supported, reads 0,
  or reads otherwise in company is left out and named, never shown as 0 (some VMs read several hardware events at
  once wrong while saying they ran all the time). With no counters at all (a hosted runner) it says so and exits 0.
- **Limits**: instructions are not time (a layout or cache effect changes time at equal instructions); counts compare
  only within one toolchain and one CPU; only CLI runs are measured; no split by stage (`--record` gives functions).
  What varies from run to run is the counter and the memory layout (which changes the count, never the output).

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
   `tests/validate.rs`, `tests/brep.rs` (the exact parts as exact solids, each STEP read back and measured by
   `step::read` and `step::measure`; the B-rep check with a made judge, and a made solid the STEP judge repairs),
   `tests/memory.rs`, `tests/step_gate.rs` (the CLI's STEP gate: an invalid file not written unless
   `--allow-invalid`, the B-rep check told and `--no-brep-check` building once, a valid solid the same either
   way), and the gallery's own: every
   original STEP read, the reader of compressed STEP files, and damaged solids failing the comparison.
6. The web page (`web/`): its crate `web/wasm` (a workspace of its own, so the steps above miss it) formatted
   (`cargo fmt --check --manifest-path web/wasm/Cargo.toml`), clippy with every warning an error natively
   (`--all-targets`) and for `wasm32-unknown-unknown` (`--lib`: a check, not the slow LTO build), each without
   and with `--features steps` (the debug module), and its tests with it (every test of the other build, and the
   debug module's own); and its scripts parsed by Node, `worker.js` as a classic
   script, `app.js` and `debugger.js` as ES modules (`node --input-type=module --check < file`).
   The tests that make the page's own calls (`paint`, `paint_body`, `solid`, `manual_open`, `steps`) share the
   module's state, so each takes `alone()` first.
7. Then, for each group run (small, medium, large, in that order), every set's parts of that group:
   - `tests/truth.rs`: every labelled face is found whole with the right type.
   - `tests/regression.rs`: every test part's numbers against `ci/baseline.tsv` and its work against its reference,
     and the report and GLB well formed, and no validator bug on any part.
   - The CLI on the test parts (`testdata/*.stl`), with its JSON, GLB and HTML checked.
   - The extended set, the gallery and the private set (see "The sets" below).

8. After the groups, the plane check (`tests/gallery/planes.rs`): the plane detection (**PD**,
   `crates/untessellator-core/src/plane_detection.rs`) alone, no painting, against each part's STEP planes. A STEP plane
   is found when one detected plane holds 90% of its facets. `simple` (the default, before every commit) runs the ten
   parts of `ci/planes/simple-parts.txt` (4 small, 4 medium, 2 large, gallery and private); `full` (with `--group all`,
   or `--planes full`) every gallery and private part; `--planes none` skips it. Its report,
   `ci/planes/<simple|full>.txt`, is tracked in git: the STEP planes found of all (in all, by group, by set), the planes
   detected and of those the wrong ones (under 90% of their facets on the STEP's plane faces), the parts with fewer
   planes found than their STEP has, and those with wrong planes (the time spent is printed, not kept). Commit it with a
   change that moves it. It fails only when a part cannot be read. As the gallery test, it takes a part with freeform
   STEP faces only with `--freeform`, and lists apart, uncounted, a part not annotated or whose mesh is not of its STEP.

A solid of several bodies painted body by body (`pipeline::Options::bodies`, the CLI's `--bodies`, the page always) is
no part of the baselines, which paint whole: it is held by tests alone. `pipeline.rs`'s own (two and three cubes: the
joined painting, a tolerance given, one body painted anew or given a painting, stopping), `tests/brep.rs` (bodies
built apart and put together, a body refused alone), `tests/memory.rs` and `tests/watch.rs` (two test parts side by
side: the ledger against the heap and every ask, painting, one body anew and the solid), the export crate's report
test and `bodies_cross`, and the web crate's (the page's calls, an edit applied). After a change to that path, compare
the gallery's multi-body solids before and after by hand: nothing else does.

Linear extrusions (RFC 0007) are made by hand alone too, and tested as patches are: `patch/extruded.rs`'s own tests (the
direction and the profile found, what is no extrusion refused), `tests/brep.rs`'s `a_box_with_an_extruded_top_is_a_solid`,
`an_extrusion_…` in `tests/watch.rs` and `tests/memory.rs`, and the web crate's `an_extrusion_…`.

Patches (B-spline faces made by hand, RFC 0005) are no part of the baselines either: no flow makes one, so every set
paints none and its outputs are those from before them. They are held by tests on meshes made in the tests:
`nurbs.rs`'s and `patch/tests.rs`'s own (the basis, known surfaces, `nearest`; the space at barriers and creases,
fits within the tolerance, refusals), the painting's and the export's report test (a patch's group reported and
measured), `tests/brep.rs` on a box with a waved top (`tests/common/patched.rs`: the top one patch, two patches across
a seam, a patch tangent to a plane, a patch beside unpainted facets, a malformed patch left out; each solid's STEP
written, read back, checked and measured), `tests/watch.rs` and `tests/memory.rs` (`a_patch_…`,
`a_solid_with_patches_…`), and the web crate's (`edit.rs`: the space, a patch made and undone exactly, taking other
regions' facets, refused, applied and built, opened again, to a patch and back, brushed larger, one body of two, a
patch given up named in the solid's info; `patches.rs`'s buffers; `gaps()` on a patch's face). `patch_demo` in
`tests/brep.rs` is no test but an ignored writer: `cargo test --release --test brep patch_demo -- --ignored` writes
the waved box's mesh and solid to `target/patch-demo/` (`PATCH_DEMO_DIR`) to open in the page or a modeller.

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

## The page's seam tracker against the truth: `ci/seam-check.sh` (on request)

Not part of the gate. It measures how well `web/seam.js` tracks the smooth borders between CAD faces, from one base
edge, on the gallery, the private set and the testdata parts with a truth file.
- `ci/seam-check.sh --name <name>` dumps the truth once (`tests/gallery/seams.rs`, an ignored test: each part's
  facets as the page hands them to `readMesh`, float32 in the file's order, and each facet's face from `label`; to
  `target/seam-truth/<set>/`, kept between runs, `SEAM_FRESH=1` dumps again), then runs `ci/seam-check.mjs` over it.
  The private set is read in place, from `stls_collection_private/annotated/` or the folder `SEAM_PRIVATE` names;
  its dump never leaves `target/`.
- A border is a chain of non-crease mesh edges between the same two faces, four edges or more; borders touching a
  facet of no face (freeform) and staircases (labels stepping across slivers) are left out and counted. Each is
  tracked from its two end edges and its middle edge, and each side of the base edge is classed: exact, ran on (along
  another border, or into a face), early (with the stop reason) or wrong; by the border's curve (line, circle, other)
  and surface pair, with the fit and the candidates `choose` weighed where it failed. The head of `ci/seam-check.mjs`
  defines it all.
- Output: `target/seam-check/<name>.tsv`, one row a side in a fixed order, nothing timed, and a printed summary.
  `--fixes` also measures a stop at the border's end for sides that ran on and one more base edge for the others
  (minutes more). `--options '<json>'` hands an options object to `solve` (and to `choose` where a failing step is
  replayed: `'{"harmonic":false}'` measures the tracker without its harmonics), `--tracker <file>` measures another
  `seam.js`, and `--compare a.tsv b.tsv` prints the class transitions between two runs and every side that changed:
  run it before and after a tracker change. A tracker that exports `stats` has its harmonic counts per choice
  printed (the work its harmonics add).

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
