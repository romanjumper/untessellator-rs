# The core crate in detail

Read before changing `crates/`. The summary and the rules that always apply are in `AGENTS.md`.

## The crates

A workspace (see README, Crates); keep each to its part:
- `crates/untessellator-core`: math only, a library any program can embed. No files, processes, clocks, output or
  environment variables, and no threads: it runs on the thread it is called on, with no dependencies.
  Settings come from the caller as arguments. The solid is a model here (`brep::Brep`), never text.
  It never panics on purpose: see "No panics in the core" below.
  It is mirrored as a module of another crate (SolidCraft's `mesh-fit`, its `src/` copied as is), so its modules
  reach each other with `super::`, never `crate::`.
  Its hash maps and sets are `super::hashing`'s, on a fixed hasher made for its keys: std's default one (keys drawn
  per run) is barred by `crates/untessellator-core/clippy.toml`. No result may depend on a map's order.
- `crates/untessellator-export`: the file formats, on top of the core: STL and OpenCTM in (`stl::load` reads both, a
  CTM by its header), report JSON, GLB and STEP out, and a STEP read back, measured and checked (`step::read`,
  `step::measure`, `step::check`: the defects a modeller refuses a solid for, by kind). It reads and writes no file
  but through `stl::load`; it runs no process.
- The flow is `pipeline.rs` in the core (`pipeline::untessellate`): from a mesh to its measured painting, one call
  per step, numbered as the step log numbers it (the tolerances, the tolerance game, the solid check, the regions,
  the painting, the measurement; the painter's stages go on as `4.1`.. in `painting.rs`, each game pass `4.2.<pass>`).
  The CLI and the web page call it. Each step is told to the watch as it begins and ends (`watch.begin(..)`:
  `Progress::Begun`; `done(|| ..)`: `Progress::Step`), timed only by a clock the caller gives (`Watch::with_clock`): the core reads none. A new stage
  of the flow gets a step of its own.
- `pipeline::Flow` picks how the regions are read: `Classic` (the core's default, the gate's and the tests'; the CLI's `--classic`) or `Ng`
  (experimental; the CLI's and the web page's default):
  `painting::surfaces_ng` (`painting/loop_ng.rs`), the facets grouped by likeness (`painting/likeness_ng.rs`), then one NG walk from each facet no
  region has, the best group's first; no game, planes or passes. Its walks step across no edge the caller shut
  (`painting::Barriers`, `painting/barrier_ng.rs`, given by `pipeline::Options::barriers`; the classic flow reads none).
- `pipeline::Options::bodies` (off by default; the CLI's `--bodies`): a solid of several bodies (`brep::bodies`,
  asked only of a mesh not in one piece, `brep::in_one_piece`) is painted body by body, each body's facets a mesh of
  their own through steps 1 to 6 (step 0 and its `0.1`.. round them), then the paintings joined into one of the
  whole mesh (step 7): its tolerance the widest of the bodies', its `Deviation` the bodies' own put together (× each
  body's own diagonal), not measured again. `Untessellated::bodies` says where each body lies in it and what it was
  painted at. One body is painted anew by `pipeline::repaint` (`anew`, which leaves the painting as it is, then
  `with`), or given a painting made elsewhere by `pipeline::put` (a `Piece`, of the body's own mesh): its regions,
  groups and measurement laid in place of those it had, the later bodies' moved, and the whole's numbers put
  together again from the bodies' own (`BodyPainted`'s `share`, `area`, `surfaced`, `fills`). The baselines' tests
  paint whole (`tests/common/hints.rs`). The solid of bodies painted apart is `pipeline::solid`: each body built on
  its own (`brep::build_apart`, of the body's own mesh kept in `BodyPainted::mesh`), the solids put together; a body
  refused alone, the whole mesh is built (`brep::build_watched`) and the refusal returned with it.
- The painter is `painting.rs` in the core, the only one: it reads surfaces straight from the facets (a patch
  round each facet no region holds yet, each kind fitted and grown, each region with a tolerance of its own up to 2.5x the
  mesh's, then the passes: filled, neighbours merged, facets claimed), and `painting::painted`
  makes them a painting (`Painted`): each region's connected parts a group (`Group`). No freeform surface is fitted.
  Besides the painting's checks, `ci/region-check.sh` (not in the gate) scores the regions themselves against every
  gallery part's STEP faces (`tests/gallery/regions.rs`: faces recalled, area partitioned right, noise, parameter
  errors) against `ci/region/gallery-baseline.tsv`; that baseline follows the same rules as the others. Run it after
  any change to `painting.rs`.
- the root `untessellator`: the command-line tools (argument parsing, files, progress, summaries) and the
  re-exporting library; the tests, the example and the CI scripts live here.

A refactor across them changes no output: run every part through the CLI before and after and compare the files;
only the report's `seconds` may differ. `ci/equivalence.sh <commit>` does it (the working tree against that commit,
every test, extended and gallery part, and the CPU each build took), and so checks a speed-up meant to change
nothing. For a change to the NG pipeline give it `EQUIV_FLAGS=--ng` (without it only the classic flow runs: it gives `--classic`), for one
to the solid `EQUIV_FLAGS=--solid` as well.

## No panics in the core

`untessellator-core` is a library other programs embed, so it must not bring them down:
- no `unwrap`, `expect`, `panic!`, `assert!` (`_eq`, `_ne`, `debug_`), `unreachable!`, `todo!` or
  `unimplemented!` outside `#[cfg(test)]`;
- every way to fail returns its error to the caller (`Result`, or `Option` where "no answer" is normal), up to a
  public function: `Mesh::new` (coordinates that are not whole facets), `Mesh::set_tolerance`, `brep::build`. Input
  is not trusted: an empty, degenerate, non-finite or malformed mesh gets an error or an empty answer, not a panic;
- where the code holds by construction (a list it just filled is not empty), say so with `let ... else` that skips
  the case, `unwrap_or` or `filter_map`, not an `unwrap`;
- floats are compared with `geom::cmp_f64` or `total_cmp`, never `partial_cmp(..).unwrap()`; a poisoned lock is
  recovered (`unwrap_or_else(PoisonError::into_inner)`).

The lints in `crates/untessellator-core/src/lib.rs` deny these, and `ci/check.sh` enforces them (its "no panics"
step: clippy, and an `assert` scan). Don't allow them away. Indexing out of range is not linted: keep indices
within what was checked. The other crates and the tests may `unwrap` where a failure is a bug in them.

## Every loop can be stopped, every large array is counted

A caller must be able to stop the core at any moment (`watch::Watch`: `cancelled`, or the memory quota), and get
`Error::Cancelled` or `Error::OverQuota` back within milliseconds. So in `untessellator-core`:
- **No loop or recursion runs more than 1000 iterations (`watch::ASK_EVERY`) without asking the watch.** Any loop
  whose length grows with the input (facets, vertices, edges, groups, regions, points, residuals, recursion depth or
  calls) goes through it: `watch.spans(n)` (spans of at most 1000, each a plain inner loop: the fast form for hot
  loops), `watch.watched(iter)` / `watch.indices(n)`, `watch.map` / `watch.map_indices` for a collect, or
  `watch.ticks(k)` before `k` more iterations (a `while`, a recursion, a `retain`). Nested loops share one count per
  thread, so an inner loop of a constant length needs nothing. A loop bounded by a constant under 1000 (a facet's
  corners, a surface's parameters, the kinds) is exempt.
- **Every array or map that grows with the input is counted** in the ledger as it fills: a structure kept across
  stages with `watch.hold(Holder, bytes)`, an array a stage fills with `watch.charge(what)` set at its spans
  (`Charge::at`, `vec_bytes`, `map_bytes`). Counted from lengths, the numbers are the same on every machine.
- **Once stopped, a result is discarded.** A loop that stops leaves its arrays short: check `watch.stopped()` before
  indexing them or using what was computed, and return (an empty answer, `None`, or the stage's `watch.check()?`).
  Never index an array a watched loop filled by a length computed before it.
- The cost is held to 1-2% CPU: in a hot loop, prefer `spans` with a plain loop inside to a per-item adapter, and
  check with `ci/equivalence.sh` (outputs the same, CPU within 2%).
- `tests/watch.rs` stops a run at every ask in turn and requires it to return, without panicking, within 250 ms;
  `tests/memory.rs` checks the ledger against an allocator's count. Add a stage's arrays to both when adding one.

## The tolerance: each region's own

A mesh may be a few micrometres less precise than the default tolerance (1e-5 x the diagonal, or `--tol`) assumes:
its mesher leaves slivers along seams, a little off the faces they belong to. Each region has a tolerance of its own,
set when it is taken: a little past the farthest corner of the facets it was read on, up to 2.5 times the mesh's
(`painting.rs`, `WIDEN_MARGIN`, `SHORT_REACH`), and its group is judged against that
(`Group::tol`). Every baseline has a `tol_rel` column, the tolerance (x the diagonal) a part was painted at: the
default, or its `tol=` hint.

Deal with tolerance generically: improve the regions' own tolerances rather than giving a part a `tol=` hint.
