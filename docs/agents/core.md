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
  together again from the bodies' own (`BodyPainted`'s `share`, `area`, `surfaced`, `fills`). `pipeline::unpainted`
  makes such a painting with nothing painted, of bodies and tolerances told (`Told`: a painting the page kept). The baselines' tests
  paint whole (`tests/common/hints.rs`). The solid of bodies painted apart is `pipeline::solid`: each body built on
  its own (`brep::build_apart`, of the body's own mesh kept in `BodyPainted::mesh`), the solids put together; a body
  refused alone, the whole mesh is built (`brep::build_watched`) and the refusal returned with it.
- The B-rep check, step 8 (`pipeline::solid_checked`, the CLI's default with `--solid` and the web page's solid;
  `--no-brep-check` calls `pipeline::solid`): the builder (`brep::build_checked`, `build_apart_checked`) judges each round's solid
  through the caller's `brep::Check` (a judge, `&Brep` to `brep::Judged`: blames of tiers of face indices, kind,
  place, and a line; the budget; `step::StepJudge` is the STEP one), gives up the weakest candidate at each blame
  (`at`, else `near`; doubtful first, then least mesh area; a blame at a face the round gives up already passed
  over) with `Reason::Check(kind)`, and lays out again, its welded facets, candidates and `snapped` kept. Sub-steps
  `8.1`.. are its rounds. It ends clean, with nothing to give up, refused, stopped, or at the budget
  (`CHECK_BUDGET`, the given-up mesh area over the mesh's, per body built apart; the give-up that would pass it not
  made). All or nothing: unless clean, the solid returned is the first round's (`Checked::kept` false), byte for
  byte the unchecked build's; bodies built apart are built again unchecked unless all are clean. `brep::Checked`
  says rounds, faces given up, area share, why it ended (`Ended`) and whether they are kept. Its arrays are counted
  as "the solid's check" (the first round's solid kept beside the rounds after).
- The solid's builder (`brep.rs`, `build_stepped`) reshapes only its own welded copy of the facets (`tv`, with `src`
  back to the mesh's facets): slivers split (`split_slivers`), and, round by round with the layout, vertices of facet
  faces within the solid's tolerance merged (`brep/merge.rs`: an edge collapsed or the two facets across one edge
  removed, under the link condition, no facet turned over, each vertex into the centre chosen for it first, `merge_close`'s doc, a centre never going itself). Each round
  merges, renumbers the facets and lays out again; the input mesh and painting are untouched, `mesh_volume` is the
  mesh's, and a mesh facet merged away takes the face of one beside it in `facet_face`; a vertex on one surface
  face's border may go into its neighbour along it. If the merged facets give a solid it refuses, it builds from the
  facets as welded.
- The painter is `painting.rs` in the core, the only one: it reads surfaces straight from the facets (a patch
  round each facet no region holds yet, each kind fitted and grown, each region with a tolerance of its own up to 2.5x the
  mesh's, then the passes: filled, neighbours merged, facets claimed), and `painting::painted`
  makes them a painting (`Painted`): each region's connected parts a group (`Group`). The painter fits no freeform
  surface: a patch (below) is made by hand only.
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
to the solid `EQUIV_FLAGS=--solid` as well (a build that knows `--allow-invalid` is given it: both write every STEP
file). A build with the B-rep check (step 8) checks the solid with `--solid` and a build from before does not: their
refused parts' files differ by the faces the check gives up, the valid parts' do not.

## Patches: B-spline faces made by hand

A face that is none of the five kinds can be painted by hand as a patch (RFC 0005; the page's Edit, Add patch). No
pipeline and no command-line flag makes one.
- `nurbs.rs`: `Nurbs`, a clamped, non-rational tensor-product B-spline surface (degree 3 x 3 as fitted), made only
  from numbers `formed` accepts (`Nurbs::new`), its fields private. Its point, derivatives, normal; `nearest` (Newton
  from a start given or from its seeds, a grid made with it; bounded, so it needs no watch), hence `distance` and
  `normal` shaped as `Surface`'s; past its domain it goes on as its end spans do, a twentieth of the domain's width.
  Its iso-lines, grid and knot lines (`breaks`) to draw. The B-spline basis (`basis`, `eval`) lives here; `brep.rs`
  uses it.
- `patch.rs`: `space` (the facets reached from one without crossing a barrier, a crease of the core's crease angle or
  an edge of other than two facets) and `fit` (the region's vertices given parameters by Floater's mean-value map
  onto a convex polygon, then least squares with a small fairing term, spans halved where a vertex lies past the
  tolerance until every vertex is held: the coarsest net; three rounds of parameter correction; its net's lines
  straightened within the surface where that costs no accuracy, `patch/even.rs`; its normal turned the way the facets
  face). A hole is closed for the map by a vertex at its middle
  (one that does not see the whole outline: by triangles between the hole's vertices, `patch/fill.rs`), so its border's vertices have
  neighbours all round (a flat face with holes is a plane in its parameters). Refused with a reason (`Refused::why`):
  empty, apart, closed, round as a tube, tangled, unsolved, past the net's cap.
- The `_near` fits (`fit_found_near`, `fit_guided_near`, `fit_drawn_near`): where the fit is refused as loose, the
  nearest one instead (the finest net reached, every guide the map lays followed), its `worst` past the tolerance: a
  draft for a person to mend, which the page's Edit makes of every patch. `patch/pinch.rs`: `unpinched`, a region's
  facets without those that make its border touch itself (at a vertex whose facets are in several runs the largest
  run kept, then the largest piece), for a region painted by hand that `fit` refuses as tangled or apart.
- `patch/guides.rs`: `fit_guided`, the same fit with guides (RFC 0006): lines drawn on the facets, each to be a line of
  one v (U) or one u (V). The map turned to their chords, the border laid so a guide across has its ends at one
  level, its vertices one unknown in the coordinate it holds; through the fit each held on its iso-parameter line,
  a span cut at its level where one lies inside it. A guide that cannot be followed is let go with its reason
  (`Use`), as is one no net under the cap follows; no guide used is exactly `fit`.
  `fit_drawn`: the same with no corner found and no turn, the guides alone laying the map.
- `patch/cut.rs`: a guide drawn over the facets, where no edges run along it (`Guide::on`, its `Crossing`s of the mesh's
  edges; RFC 0008): a copy of the region with the facets split along it, for the map alone. The vertices added are held on
  their line, never fitted as points nor measured; with no such guide there is no copy.
- `patch/walls.rs`: the border laid by walls, guides along it: each a straight side of the domain along its axis.
- `patch/found.rs`: guides a patch finds itself (`guides_found`: the four biggest curves of its border at right angles
  in turn as walls, and edge lines beside them) and the fit with them (`fit_found`: the smallest net of the layouts tried, from a rectangle to the border's own
  shape, the last two with no wall held as a line (`Layout::Own`: the walls straight, then in their own shape too,
  which lays a flat face as its own plane, square to its sides); of equal nets the surface flattest in its parameters,
  `Loose::bend`).
- `patch/extruded.rs`: `fit_extruded` (and `fit_extruded_near`, the nearest one as a draft where none is within the
  tolerance: the page's; `fit_extruded_along`, with lines drawn along the sweep (V) or square across it (U: an end of the face), which fix the
  direction, a break among the V ones a double knot of the profile), a linear extrusion (RFC 0007): the direction the facets' normals are most nearly
  square to, each vertex's place walked along the profile, then the profile and the direction one linear least squares.
  With no line, along the border's sides where they run along the sweep and the vertices stay within the tolerance; a
  profile that turns otherwise than the facets under it (curls at an end) is never taken for one that holds them.
  It is a `Nurbs` of degree 3 x 1 with two rows a constant step apart, and only those numbers say so
  (`Nurbs::extrusion`, `nurbs::extrusion_of`; `painting::patch_kind`, `extrusion_count`; `patch_count` leaves it out).
  A solid's edge on a patch keeps nearer its faces than a loose tolerance asks (`brep.rs`'s `nearness`): a line or an
  arc only where the face runs so, not wherever its bow is within the tolerance.
  Its edge with a plane across its direction is the profile's stretch carried onto the plane (`brep.rs`'s `sectioned`),
  and the STEP writes it as a `SURFACE_OF_LINEAR_EXTRUSION`; all else is a patch's.
- A painting carries a patch beside `Surface`, not in it: `Group::patch` (its `surface` None, so what knows only the
  analytic kinds reads it as a freeform group; `kind()` None, `group_name` "Patch N"). `painting::painted` makes
  none; `painting::painted_with(mesh, regions, patches: &[Patched], watch)` takes them (a facet a patch names is the
  patch's), each connected part a group after the regions' and before those with no surface. `type_counts` counts no
  patch, `patch_count` does. `measurements` measures a patch's group from its corners' feet on it
  (`patch_face_angle`, `patch_face_distances`). A painting with no patch is byte for byte what it was.
- The solid takes a patch's group as a candidate face like any (`brep.rs`'s private `On`: a fitted surface or a
  patch, with `distance`, `normal` and `foot`); its face is `FaceSurface::BSpline` with the patch's own numbers, and
  `Face::fit` is None for it: ask `Face::on_surface()` / `is_facet()`, never `fit`, whether a face is a facet. Its
  edges are B-splines through points on both surfaces, with two behaviours where a patch is one of the two, the
  analytic path unchanged: `snap` takes no step ten times longer than the point is off (a patch all but tangent to
  its neighbour, as across a smooth seam, makes their meeting ill-conditioned): on both within the tolerance the
  point stays, else it moves by the mean of each surface's own step; and the edge's curve is `thinned`, the sparsest
  cubic through every 2^k-th of `refine`'s points that holds both surfaces, as a reader integrates a face over every
  span of its edges. `Curve::meeting`, `coincide`, `canonical` and `facing` stay analytic. A patch's face is demoted
  as any face where its neighbours' surfaces do not meet it near the mesh (a facet's plane beside it misses a curved
  patch by the chord's sag). The STEP writes it as `B_SPLINE_SURFACE_WITH_KNOTS`; the report as `"type":"patch"`.

## No panics in the core

`untessellator-core` is a library other programs embed, so it must not bring them down:
- no `unwrap`, `expect`, `panic!`, `assert!` (`_eq`, `_ne`, `debug_`), `unreachable!`, `todo!` or
  `unimplemented!` outside `#[cfg(test)]`;
- every way to fail returns its error to the caller (`Result`, or `Option` where "no answer" is normal), up to a
  public function: `Mesh::new` (coordinates that are not whole facets), `Mesh::set_tolerance`, `brep::build`. Input
  is not trusted: an empty, degenerate, non-finite or malformed mesh gets an error or an empty answer, not a panic;
- a facet number a caller gives may be one the mesh has none of, and a painting, regions or events may be of
  another mesh: a public function reads them through `Mesh::corner` (no point: NaN), `Mesh::edges` (no neighbours)
  or `.get`, never `mesh.adjacency[t]` or `mesh.areas[t]`, and gives an empty answer (a fit of such a region is
  none, `measure` leaves the facet out, `validate` reports it). A tolerance comes from the mesh's own public
  fields, so bounds made of it are held with `geom::clamped`, not `f64::clamp` (which panics when they are no
  range), and a loop that widens by it ends when it is no length;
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
