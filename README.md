# untessellator-rs

Untessellator's geometry in Rust, as a command-line tool. It loads an STL, auto-paints it into face groups, and fits
each group an analytic surface: plane, cylinder, cone, sphere or torus. A group that no surface fits exactly is
labelled freeform.

It is a port of the geometry in the [Untessellator studio](https://github.com/h0witzer/Untessellator)'s JavaScript,
without its learned models, and adds a STEP solid output. Its one dependency is rayon, for threads; without it
(`untessellator-core` with `default-features = false`) the core runs on one thread and needs only the standard
library.

## Crates

A Cargo workspace of four crates:

| Crate | What it holds |
|---|---|
| `untessellator-core` (`crates/untessellator-core`) | The math only, no files or processes: painting, fitting, supergroups, freeform forms, deviation, the validator, and the solid as a B-rep model (`brep::Brep`: vertices, edges on lines, circles and B-splines, faces on placed surfaces). Builds for WebAssembly. It is mirrored as a module of another crate, so its modules reach each other with `super::`, never `crate::`. |
| `untessellator-export` (`crates/untessellator-export`) | The file formats: STL in (`stl`); out the JSON report, GLB and HTML viewer (`report`) and the solid as STEP AP214 (`step`). Builds for WebAssembly. |
| `untessellator-solidcraft` (`crates/untessellator-solidcraft`) | `solidcraft-cli`: builds a STEP solid in SolidCraft and reads back its measure. |
| `untessellator` (the root) | The command-line tools `untessellator` and `untessellator-validate`, and a library re-exporting the other three (`untessellator::paint`, `untessellator::step`, ...; `untessellator::export` is `untessellator_export::report`). |

A program that only paints and fits depends on `untessellator-core` alone:

```rust
let mesh = untessellator_core::mesh::Mesh::new(positions); // 9 numbers per triangle
let painted = untessellator_core::paint::auto_paint(&mesh, &mut |_, _| {});
let solid = untessellator_core::brep::build(&mesh, &painted)?; // and untessellator_export::step::write(&solid, name)
```

## Use

```sh
cargo build --release
./target/release/untessellator testdata/SampleBracket.stl -o out
```

This writes three files to `out/`:

| File | What it holds |
|---|---|
| `SampleBracket.glb` | The part as glTF binary, one coloured node per face group, named by type and number from 1 (`Cylinder 3`). Its `extras` hold the group id (from 0, as in the JSON) and type, and each corner carries `_LEVEL`, its deviation level. Any glTF viewer opens it. |
| `SampleBracket.json` | Every group's type, triangle count, area, surface, fit residual (`rms`), deviation, supergroup and freeform form; the part's deviation summary (`deviation`: area shares `on`, `maybe`, `off`, `none`), outline (`outline`), supergroups and allowed freeform kinds. |
| `SampleBracket.html` | A self-contained viewer embedding both. Orbit the part, colour it by group, type, fit verdict, deviation heat map or supergroup (open with `#type`, `#fit`, `#deviation` or `#super` to start there), and click a face or a list row to see the group's surface. It loads three.js from jsDelivr. |

Options: `-o <dir>` (default: next to the input), `--tol <mm>|auto`, `--freeform <kinds>`, `--solid`, `--threads <n>`,
`--no-html`, `-q`.

`--tol` is how far a vertex may be from its surface for its group to be exact, *on its surface*: by default 1e-5 ×
the part's diagonal, at most 1e-2 ×; a smaller value is taken as the default (below it the fitters' own precision
decides). Raise it for a part whose mesh you know is that coarse: groups within it join
and count as on their surface (gallery part 00006241_002 at `--tol 0.01`: its 20 faces exactly, where the default
leaves 16 slivers a mesher added at the fillets' seams, 7.6 µm off them). A group is likely wrong past 1e-3 × the
diagonal, or past twice the tolerance when that is more (from 5e-4 ×, for a scan or a very coarse mesh), so a
doubtful band stays above it. `--tol auto` finds that precision itself (`precision.rs`): small groups lying a little off a
larger neighbour's surface, facing along it, are the mesher's slivers; it paints again just past the farthest of them
(past 3× the tolerance only where at least two agree, and up to 20×) and keeps that paint only when its outline is
better (fewer groups, no longer, turning no more, no fewer supergroups). 00006241_002 gets 7.9 µm this way.

`--freeform <kinds>` lets a face no primitive holds take those freeform forms, comma-separated: `extrusion`,
`revolution`, `ruled`, `patch`, `all` or `none` (`revolution` is accepted but never fitted yet). By default none is
fitted: every face is a primitive or has no surface, so a freeform surface never stands in for a primitive on a
part that has none (the CLI still counts a freeform group with no surface under patches). Gears need them: their
involute flanks are extrusions, a bevel gear's flanks ruled, a helical gear's patches.

`--solid` also writes `<name>.step`, the part as a closed solid, and builds it in SolidCraft when it is installed;
see [Solid output](#solid-output).

## Solid output

`untessellator --solid part.stl` writes `part.step` (AP214) beside the report: the painted part as a B-rep solid
(`untessellator-core`'s `brep.rs` builds the model, `untessellator-export`'s `step.rs` writes it), its uncertainty
the painting's tolerance.

- **Faces.** Every group on an analytic surface (plane, cylinder, cone, sphere, torus), doubtful or exact, becomes
  one face on that surface per connected piece; members of a supergroup stay separate faces. Facets with no trusted
  surface (freeform, unpainted, likely wrong) stay planar facets.
- **Corners** are where three or more faces of a body meet, where a body's boundary forks, and every facet's
  vertices. Every boundary vertex is moved onto all its faces' surfaces at once (Gauss-Newton, the least-norm step,
  damped past three surfaces and halved until the worst miss shrinks) and kept when it lands within the tolerance
  of each and at most 100 times the tolerance from the mesh.
- **Edges** run along the faces' intersection; a facet's face is its plane through its moved corners, so an edge
  between a facet and a curved face follows where they meet, not the chord. Coaxial surfaces of revolution meet in
  circles and surfaces along one direction (planes, cylinders) in lines, both solved in closed form; near-tangent
  ones are taken as tangent, so a fillet's edge is its exact circle, moved through its corners. A line or an arc is
  written through both its end vertices exactly. Other edges are points refined onto both surfaces, written as a
  line or a circle when every point is within the tolerance of one, else a cubic B-spline through them, checked
  between its points, or a polyline where the cubic strays.
- **Demotion.** Where the surfaces do not meet near the mesh (a corner or an edge that will not land), the doubtful
  face, else the one with fewer facets, becomes planar facets and the faces are laid out again. The solid is
  therefore closed whenever the mesh is.
- **Topology.** The mesh's vertices are welded (to 1e-6 of the diagonal). A sliver, a facet whose middle vertex lies
  on its long edge (an STL's way of filling a T-junction), is dropped and the single facet across that edge split
  at the vertex. Each body is turned outward; a mesh with holes or unfilled T-junctions, facets wound inconsistently, no
  facets with area, or a body enclosing no volume is refused. Bodies that touch, sharing an edge where four facets
  meet (00004399_000: a disc resting on a block), are paired apart round that edge, each facet with the next one
  running the other way through its material, so each is its own solid (bodies touching at a vertex share it).

When `solidcraft-cli`, the command line of the SolidCraft CAD application, is on the PATH (or `$SOLIDCRAFT_CLI`),
the STEP is built into a design, `part.sc`, and the solid reported, with any warning SolidCraft gives about it
(seam edges it added, edges off their faces, a kernel check the solid fails). SolidCraft is optional: without it
only the STEP is written.

```
solid: 2 bodies, 12 faces on surfaces and 0 facets, 24 edges (16 lines, 8 circles, 0 B-splines)
solidcraft: 2 bodies, closed, 12 faces (2 cone, 2 cylinder, 8 plane), volume 59472.409 mm3
```

On the gallery's 185 matched parts (the misses added since are not measured here yet), all become closed solids with as many bodies as the original, 184 of them with its faces
exactly. Of the 17 gears in the extended set (with their hints), 15 become closed solids, their freeform flanks as
facets; gear90 and wormgear, with patches over most of their teeth, do not yet. *Closed* is
SolidCraft's: SMLib, its kernel, may still find fault with a solid (on cone-sweep, with the B-spline curves
SolidCraft makes for its seams).

`ci/compare-solids.py [id...]` checks the solids against the gallery's original STEP in SolidCraft. Each part is
painted with its hints, the original opened with the rebuilt STEP inserted beside it, each original body paired
with the rebuilt body nearest it (centre of mass and volume), and each pair compared with `inspect.compare`: each
surface's distance from the other both ways, material only in one, the volume difference. A part passes when its
STEP is written, with as many bodies as the original, all closed, within the tolerance (default the larger of 1 µm
and 1e-4 x the diagonal) both ways and no material only in one. It writes `out/solid-compare.tsv` (`--tsv FILE`) and
exits 1 on any failure; `-j N` parts at once (default half the cores), `--tol MM`, `--keep DIR` keeps each part's
files. It is a report, not part of the gate.

Of the gallery's 185 matched parts, 183 pass (median 2.4e-5 x the diagonal). The other two are p-00008688_009, 0.038 mm off where the
painting is not face for face, and p-00003357_004, a 0.0099 mm spike over 0.0017 mm2.

## Validator

`untessellator-validate [-q] [--tol <mm>] [--freeform <kinds>] <input.stl>...` paints each part and lists what is
wrong besides deviation (`validate.rs`). It exits 1 when any part has a bug or a file cannot be read (it stops
there), and 2 on a usage error.

- **Bugs**, where the painting contradicts itself: a facet's owner and its group disagree, or a facet is in two
  groups; two groups of one supergroup share an edge (on one surface and touching, they are one face).
- **Warnings**, probably not what a CAD model has: unpainted facets, a group in pieces, a group of 8 facets or
  fewer, two touching groups one surface holds exactly, a group likely wrong (past 1e-3 of the diagonal, or twice
  the tolerance when that is more).

The tests fail on any bug: `tests/validate.rs`, `tests/regression.rs` on every test part and gear, and the gallery.

## Deviation

`deviation.rs` ports the studio's deviation views (`studio.js` `measureTriangle`, `deviationBand`). Every corner's
distance from its group's surface is divided by the part's diagonal, so parts of any size compare.

- **Per corner:** log10 of that distance, the heat map's level (one colour stop per decade from 1e-7).
- **Per group:** max, RMS, 95th percentile and mean over its distinct vertices, and a verdict from its farthest one:
  *on its surface* (`on` in the JSON) up to 1e-5 × the diagonal (`--tol`), *doubtful* (`maybe`) up to 1e-3 (or
  twice the tolerance when more), *likely wrong* (`off`) past that (the export check's bars), *no surface*
  (`none`) for a group with neither a primitive nor a fitted freeform surface (extrusion, ruled and patch groups
  are measured against their B-spline).
- **Per part:** the area share in each verdict, the worst corner, and the area-weighted RMS.

## What is ported

In `crates/untessellator-core/src/` unless said:

| Rust | From (Untessellator `js/`) |
|---|---|
| `stl.rs` (untessellator-export): binary and ASCII STL loading | |
| `geom.rs`: vectors, small linear solves, a direction square to another | `meshCore.js`, `gaussMap.js` |
| `mesh.rs`: welding, edge pairing, dihedral adjacency, facet curvature, the tolerance | `meshCore.js`, `bodies.js` (`pairEdges`), `curvature.js` |
| `surface.rs`: the analytic surfaces: distance, normal, type | `regionGrow.js` (`surfaceEval`) |
| `fit.rs`: the five fitters, Levenberg–Marquardt refinement with Cauchy weights, start selection, the simplest-first classifier, a cache of fits by facet set | `gaussMap.js` |
| `grow.rs`: crease barriers, low-poly tolerances, grow and refit | `regionGrow.js` (`paintFrom`) |
| `deviation.rs`: corner levels, group verdicts | `studio/studio.js` |
| `paint.rs`: seed coherence and order, the auto-paint loop, island absorption, final typing, the click's second opinion | `autoPaint.js`, `seedFeatures.js`, `paintCore.js` |
| `supergroup.rs`: neighbours on one surface joined, then groups apart on one surface as supergroups | (not in the studio) |
| `freeform.rs`: freeform groups as B-spline forms: extrusion, ruled and patch fitted; revolution a stub | (not in the studio) |
| `refine.rs`: boundary facets (or a whole group) given back to the neighbours they lie on; the simplest exact type; freeform regions regrown; slivers adopted; doubtful and surfaceless groups split into exact pieces; facets given to an extrusion | (not in the studio) |
| `smooth.rs`: the outline's length and turning, and the pass that smooths it | (not in the studio) |
| `report.rs` (untessellator-export): the GLB, the JSON report and the viewer | `studio/` (the viewer) |
| `par.rs`: work spread over the cores, gathered in order | (not in the studio) |
| `validate.rs`: bugs and warnings besides deviation (`untessellator-validate`) | (not in the studio) |
| `brep.rs`: the painted part as a B-rep solid (`--solid`) | (not in the studio) |
| `step.rs` (untessellator-export): the solid as STEP AP214 | (not in the studio) |
| `lib.rs` (untessellator-solidcraft): `solidcraft-cli` run and read | (not in the studio) |
| `src/main.rs`, `src/bin/validate.rs` (untessellator, the root): the two command-line tools | |

## Differences from the studio

- **No learned models.** Each fill is typed by fitting the 24 triangles around its seed (12 if that is freeform),
  not by the seed-fill model. Growth has no learned face boundary and no refiner.
- **Exactness trim.** After each fill, on a CAD mesh whose vertices lie on their surfaces, triangles with a vertex
  well off the fitted surface are left for another fill. This stands in for the learned boundary. Without it, a
  flat strip running tangentially into a large fillet was taken by the fillet's cylinder, and the wall's plane took
  the fillet's first row.
- **Freeform faces.** On a part whose area is mostly in exact groups, a group further than 1e-4 of the diagonal from
  its surface is labelled freeform (the watch stand's STEP has 13 B-spline faces).
  The studio's freeform merge (joining a B-spline face's pieces) and its learned group typer are not ported.
- **Joining and supergroups.** After painting, two passes find groups on one surface. A supergroup never mixes
  groups doubtful on its surface with groups on it exactly, and once the outlines are smoothed, members of one
  supergroup that touch are joined into one group: one surface and touching is one face. A group lies on a surface
  when every vertex is as close to it as to the group's own fit (4x its own deviation, at least 1e-5 of the
  tolerance, never past its own verdict's bar) and every facet faces along it; the surfaces tried are each group's
  fit and the joint fit of groups that repeat round one of the part's axes. First, neighbours that one surface
  holds, with one verdict on it and no sharper edge between them than the type allows, are one face split in
painting: they are joined into one group carrying it. Then
  the groups still apart on one surface are a supergroup, whose surface an export can write once (in STEP, several
  faces referencing one surface entity); its members take that surface, and its type, as their own. On the bevel
  gear of the extended set (with its hint), 46 groups are joined into a neighbour, and four cones each hold one piece per
  tooth, 30 apiece, to 7e-6 of the diagonal or better. In the baselines, more supergroups is better.
- **Short, smooth outlines.** Groups should have outlines as short and smooth as their tolerance allows, and that
  outranks deviation under a micrometre. `smooth.rs` measures both: the *perimeter* (the length of the boundary
  between groups, each edge once) and the *turns* (its total turning, in turns: a circular edge is 1; corners where
  three groups meet don't count). The report has them as `outline`, the CLI prints them, and every baseline has
  them as `perimeter` and `turns` (lower is better), with the true faces' `*_truth` as the target. A last pass
  smooths the outlines: a boundary facet moves to the neighbouring group across one of its edges when that
  group's surface holds it and the outline there gets shorter or smoother and neither longer nor rougher; on the
  watch stand it took the outline from 69.6 to 62.2 turns, and its perimeter from 3291 to 3228, when it was added.
- **Freeform regions regrown.** A region no surface fits is often a few simple faces painted together: a hole's
  cylinder and its chamfers' cones, coarsely tessellated, where no two neighbouring facets fit a plane and growth
  found nothing. From its largest facet not yet placed, the simpler types are fitted to small patches grown
  smoothest edge first (a torus on the largest patch only), and a neighbouring face's surface is a candidate too;
  the fit holding the largest connected piece takes it, refitted and grown again. A cylinder, cone or torus piece
  must have vertices in at least 6 directions round its axis: a gear's flank a few facets wide has 3 to 5, and a
  circle through them fits whatever the flank's shape, where a coarse hole has one per facet strip. The region is replaced only
  when at most three pieces, each at least 8 facets and 3% of it, cover 95% of it; a failed seed passes to the
  next, at most twice, so a freeform face costs a few fits. On the gallery: 00003485_000 56 of 56 faces whole
  (was 32), 00002138_008 clean 78% to 99%, p-00002618_000 85% to 100%.
- **Boundaries and simplest types.** Before joining, a group without an exact surface gives back the boundary
  facets (up to two deep, at most a quarter of it) that a neighbour's surface holds as closely as its own, when
  what is left then fits one surface exactly, or the whole group when its exact neighbours hold all of it; and
  every group takes the simplest type that holds it exactly (within the tolerance), so the pieces of one surface
  agree and can join; this typing runs again after smoothing. On gear40mm this paints all 40 teeth alike.
  Groups of one type lying on one surface join, or make a supergroup, even when a coarse mesh of a small radius
  tilts their facets past growth's angle: a facet with its corners on the surface may tilt by about half the angle
  it spans, asin(edge / 2r), up to 45° (00008948_003: a 0.8 mm hole about 8 facets round, in three pieces before).
  Then a sliver (at most 8 facets) whose every vertex lies on a larger neighbour's exact surface joins it when its
  facets face within twice growth's angle tolerance: a coarse mesh's chord facet at a cylinder's end, its normal
  15.0° off the cylinder (00009988_002), is no longer a one-facet plane; a flat cap facet, 90° off, stays out.
  Once the freeform forms are fitted, a group that is one exact surface but for a few facets past the end of a
  neighbouring extrusion's profile gives them to it, when the extrusion refitted with them still holds every
  vertex exactly (gear50mm: a flank that took a strip of its root face).
- **Freeform forms.** With `--freeform`, a group no analytic surface fits, or one only doubtful on its fit and in no
  supergroup, takes the simplest of the allowed forms
  STEP writes a freeform face as (`FreeformKinds` on the mesh; none by default). An *extrusion* (`SURFACE_OF_LINEAR_EXTRUSION`) is fitted: every facet normal square to one direction, the
  vertices projected across it falling on one open profile, and a clamped cubic B-spline with as few control points
  as hold every vertex within the tolerance. *Revolution* is a stub that never matches yet. A *ruled*
  surface (written as `B_SPLINE_SURFACE_WITH_KNOTS` of degree 1 across, form `RULED_SURF`) is a strip of facets
  between two rows of vertices (each facet's shortest edge on a row), each row held by a cubic B-spline curve on
  the same knots. A strip trimmed by its neighbours (pinion's flanks, cut by the cones at their ends) has vertices
  past its rows' ends: its rows are cut at their sharp turns and both rails fitted to every vertex at once. The rest is a *patch* (`B_SPLINE_SURFACE_WITH_KNOTS`): a bicubic B-spline of the height over
  the group's own plane, the facets all facing one side of it, 4 × 4 up to 12 control points along it and at most
  half as many as the group's vertices; or no surface when none holds it. The report gives each freeform group's form, and an extrusion's
  direction, length, knots and control points. On the gears, every involute flank of the spur gears (gear15mm,
  planetarygear, half of gear40mm's) is an extrusion of 8 to 14 control points; the bevel flanks are ruled
  surfaces (below) and the helical flanks patches.
  When the facet normals' direction gives no extrusion, it is tried again along the direction of the group's edges
  that run nearly along it (skinny facets fanning to a seam tilt the normals' direction: internal's flanks by
  0.26°), its profile points ordered along their main direction when they make no single chain of edges, with at
  most 64 control points: internal's flanks, doubtful as cones, are exact extrusions (119 of its groups).
  Ruled surfaces take pinion's bevel flanks (on its surfaces 72% → 99%), bevelgear's (77% → 97%) and most of
  worm's (38% → 88%, likely wrong 48% → 2%). A group still without a surface, or only doubtful on its own (with
  `--freeform` or without, at least 16 facets), is then split (`refine::split_patches`) into exact analytic pieces and a rest whose parts join the neighbours holding
  them (a ruled flank refitted with them), into at most 3 groups: a tooth's flank painted with the cylinder at its
  root is a cylinder and the ruled flank, as on the other teeth. Pinion and bevelgear are then 100% on their
  surfaces.
- **Threads.** `par.rs` spreads the independent work over rayon's threads: seed scores, the classifier's four
  simpler fits (the torus after them, only where it can matter), the six axis searches of a cylinder or cone fit,
  and the final typing of each group. Results are gathered in serial order, so the output is the same on any number
  of threads. The fills stay in seed order. The core builds no pool and reads no setting: it runs on the pool it is
  called in, which the application chooses (`pool.install(|| auto_paint(..))`), else rayon's global one
  (`RAYON_NUM_THREADS`, or every core). The CLI's `--threads <n>` paints on a pool of n. A pool of one thread, or a
  platform that can start none (WebAssembly without threads), runs it all on the calling thread; built without its
  `parallel` feature (`default-features = false`), the core always does, and depends on nothing. In the browser, a
  web app that sets rayon up on Web Workers (`wasm-bindgen-rayon`) paints in parallel with no change to the core.

## CI

`ci/check.sh` is the gate to run before every push. It checks the test data checksums, formatting, a build with
warnings as errors, the library built for WebAssembly (`wasm32-unknown-unknown`, `wasm32-wasip1`: `rustup target add`
them) with SampleBracket painted under Node's WASI exactly as natively (`examples/paint_summary.rs`), and the tests, including `tests/regression.rs`. That test compares every part's group counts,
deviation and truth scores against `ci/baseline.tsv`, and fails on anything worse or any changed count. The
tests run shortest first and the script stops at the first failing group. On your own machine every part's painting
time is checked too (`tests/common/timing.rs`), as CPU time (each part paints on a thread of its own and is charged
that thread's CPU clock, so other work on the machine does not count): a part more than twice as slow, or a set more than a quarter
slower, fails, and a watchdog stops a part that hangs. The times are each machine's own and not in git: record
them once before testing (`UPDATE_TIMING=1 cargo test --release --test regression`, and
`UPDATE_TIMING=1 ci/deep-check.sh` for the deep sets) into `ci/timing.tsv`, `ci/extended-timing.tsv` and
`ci/gallery-timing.tsv`; with none recorded, none is checked. The script then runs the CLI on every part and
checks what it writes. The solids (`tests/brep.rs`) are in the first group; SolidCraft checks them where it is
installed. `.github/workflows/ci.yml` runs the same script with timing off (`UNTESSELLATOR_TIMING=off`;
any runner with `CI` set skips it too), the watchdog only stopping a part that hangs for half an hour.
`AGENTS.md` has the rules, including when the baseline may be regenerated.

## Per-part hints

`ci/hints.tsv` gives a test part, gear or gallery part hints: `skip`, `tol=<mm>` to paint it with that tolerance,
as `--tol` does, `freeform=<kinds>` to let it fit those freeform forms, as `--freeform` does (`tests/common/hints.rs`).
No gallery part fits a freeform surface; the watch stand and 11 gears carry the kinds they use (extrusions on
the gears whose flanks are involute extrusions, ruled surfaces on pinion and bevelgear, patches on gear90, worm and
wormgear, and all three on the watch stand). Four gallery parts carry one, each at 1e-4 to 3e-4 of its diagonal, and
are then painted face for face: 00002138_008 (its fillets' slivers), 00004883_129 (a face 1.1 µm off its surface,
clean 78% at the default), 00006241_002 (the mesher's slivers at its fillets' seams), p-00002618_000. A fifth,
00005511_003, at 1.6e-5: 30 facets on no face of its STEP, 0.46 µm off its r = 0.5 cylinder, left it doubtful.

## Deep CI: the gallery and the extended set

`gallery/` is the [Untessellator Gallery](https://github.com/h0witzer/Untessellator-Gallery) as a git submodule:
313 CAD parts (ABC dataset parts meshed by Onshape, plus hand-painted ones), each with its input STL and original
STEP: the 185 the studio matched (172 one-shot, 13 painted by hand) and the 128 one-shot parts it missed ("not
matched yet": their STL beside the zip, not in it). This port paints all of the matched ones face for face, and 40
of the misses, finding 89.4% of their faces whole. `ci/deep-check.sh` fetches it if needed, extracts the parts to `target/gallery/`, and runs
`tests/gallery/` on them, every part on its own core:

- **The truth** comes from the original STEP (`tests/gallery/step.rs` reads its faces' analytic surfaces). A
  triangle belongs to the face whose surface holds all three of its corners, within 1e-5 of the diagonal.
  Faces on one surface are told apart by connectivity; any the mesh joins are scored as one (`merged`).
- **The scores** are those of `tests/truth.rs`: the clean and typed area shares, and the faces found whole. `counts`
  is 1 when the groups are the original's faces exactly, by number and type: the gallery's own second criterion.
- **Deviation** is in the baseline too, as for the test parts: worst and RMS (x the diagonal; worse past twice
  the baseline's, above 1e-7) and the area shares on the surface, doubtful, likely wrong and with no surface. Any
  doubtful, likely-wrong or surfaceless area where the baseline had none fails.
- **The gate** compares every part with `ci/gallery-baseline.tsv` and fails on anything worse. Each run's table is
  written to `target/gallery-report.tsv`.
- **Pages**: `GALLERY_PAGES=<dir>` writes each part's viewer to `<dir>/<id>.html` with a **CAD** view: every facet
  coloured against the original's faces (found whole, missing, wrong type, a stray bit, an extra group, on no
  face), with the missing faces, wrong types and extra groups listed. For example
  `GALLERY_PAGES=out/review GALLERY_ONLY=00002906_002 ci/deep-check.sh`.
- **To review**: each run ends with the parts worth looking at, worst first: those not painted face for face, or
  with any area doubtful, likely wrong or with no surface. A part painted face for face and on its surfaces is
  never listed, however coarse its mesh and however near the tolerance its vertices.
- **Order and time**: the extended set runs first, then the gallery; parts run shortest first and each part's
  regressions are printed when it is done. Times are checked against this machine's
  `ci/extended-timing.tsv` and `ci/gallery-timing.tsv` like the test parts'.
- **The extended set** (`stls_collection/unannotated/`, see its README for sources and licenses) is meshes with no
  CAD to compare with, in the [untessellator-rs_stls_collection](https://github.com/romanjumper/untessellator-rs_stls_collection)
  repository, a git submodule that `ci/deep-check.sh` fetches like the gallery, and the optional private
  `stls_collection_private/` (meshes shared without a license to publish them, named `private/<set>/<stem>` in the
  baseline). `ci/deep-check.sh` fetches the private one when it can and otherwise skips its parts, as does a
  clone without access to it (`git clone --recursive` leaves it out: `update = none`): 17 gears from Thingiverse, up to 151k triangles, many with involute (freeform) flanks. The ignored test
  `extended_against_the_baseline` in `tests/regression.rs` measures them like SampleBracket (counts, deviation,
  area on the surfaces) against `ci/extended-baseline.tsv`, with the regression test's rules.

```sh
ci/deep-check.sh                          # all parts, about 7 minutes
GALLERY_ONLY=00005663,p-00000378 ci/deep-check.sh   # some parts
ci/deep-check.sh --update                 # regenerate the baseline (intended changes only)
```

## Tests

```sh
cargo test --release -- --nocapture
```

- `tests/fits.rs`: each fitter on an exact tessellation of its own primitive, posed off the axes. It checks the
  parameters come back and that the classifier names the type.
- `tests/freeform.rs`: freeform forms on made-up surfaces: an extruded involute is an extrusion, a twisted strip
  ruled, a smooth bump a patch, a helical flank in three strips none of them; and none is fitted by default.
- `tests/supergroups.rs`: strips of one cone, each flat enough to be a plane alone, come out as one cone, a plane in
  two pieces as one plane, and a hub's end cap does not join its cylinder.
- `tests/validate.rs`: a clean part has no bugs, and two touching groups of one supergroup are one.
- `tests/brep.rs`: the exact test parts (tangent-fillet, ball-seat, cone-sweep, countersunk-plate, SampleBracket)
  become solids of one face per group on its surface, every edge a line or a circle; bodies touching along an edge
  come apart whichever way their facets face; a sliver filling a T-junction is absorbed; an open mesh
  (strip-fillet-A), a mesh with no area and one with no volume are refused. Where SolidCraft is installed it builds
  each part and finds it closed, every face kept, no edge off its faces or its vertices, its volume the mesh's within
  0.5%.
- `tests/truth.rs`: auto-paint on the labelled meshes in `testdata/` (`*.truth.json` gives every triangle's true face
  and each face's type). Every face must be found whole, with the right type.
- `tests/regression.rs`: every test part's numbers and painting time against `ci/baseline.tsv` and
  `ci/timing.tsv`, and the report, GLB and viewer well formed (the gate's last group).

Deviation is × the diagonal; *on* is the area share whose group is on its surface. Seconds are painting times on one
8-core machine; yours are in your `ci/timing.tsv`.

| Part | Faces | Groups | Clean | Worst dev. | RMS dev. | On | Seconds |
|---|---|---|---|---|---|---|---|
| tangent-fillet | 4 | 4 | 100% | 1.9e-8 | 4.9e-9 | 100% | 0.32 |
| ball-seat | 3 | 3 | 100% | 1.3e-8 | 5.4e-9 | 100% | 0.30 |
| cone-sweep | 10 | 10 | 100% | 1.7e-8 | 4.3e-9 | 100% | 0.54 |
| countersunk-plate | 5 | 5 | 100% | 1.7e-8 | 4.2e-9 | 100% | 0.21 |
| strip-fillet-A (synthetic) | 3 | 3 | 100% | 1.3e-8 | 3.7e-9 | 100% | 0.03 |
| strip-fillet-C (synthetic) | 3 | 3 | 100% | 1.2e-8 | 3.1e-9 | 100% | 0.04 |

`testdata/` also holds two parts without labels:

| Part | Triangles | Groups | Worst dev. | RMS dev. | On | Doubtful | No surface | Seconds |
|---|---|---|---|---|---|---|---|---|
| SampleBracket | 1,500 | 24 | 6.0e-8 | 4.3e-9 | 100% | 0% | 0% | 0.26 |
| Galaxy watch stand (`freeform=extrusion,ruled,patch`) | 13,700 | 95 | 2.9e-5 | 1.1e-6 | 80.5% | 0.08% | 19.4% | 4.79 |

## Test data and license

- `testdata/`: SampleBracket comes from the Untessellator studio's samples; ball-seat, cone-sweep, countersunk-plate,
  tangent-fillet (with their truth labels) and the Galaxy watch stand from its test fixtures, under its MIT license.
  strip-fillet-A and strip-fillet-C are synthetic open strips.
- `stls_collection/` (submodule, [untessellator-rs_stls_collection](https://github.com/romanjumper/untessellator-rs_stls_collection)):
  `unannotated/` holds gears from Thingiverse under CC BY-SA, each set with its license and source in
  `unannotated/README.md`.
- `stls_collection_private/` (optional private submodule): meshes whose license to publish is unknown, such as the
  one from a studio conversion report (Untessellator issue #4). They stay private until their authors agree.
- `gallery/`: the [Untessellator Gallery](https://github.com/h0witzer/Untessellator-Gallery), a submodule with its own
  terms (ABC dataset parts).

The code is under either of the MIT license (`LICENSE-MIT`) or the Apache License 2.0 (`LICENSE-APACHE`), at your
option. Contributions are taken under the same terms. It ports the Untessellator studio, MIT-licensed, whose
copyright notice (Derek Van Allen and the Untessellator contributors; CNCKitchen, Stefan Elitz) `LICENSE-MIT` keeps.
