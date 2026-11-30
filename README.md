# untessellator-rs

Untessellator's geometry in Rust, as a command-line tool. It loads an STL, auto-paints it into face groups, and fits
each group an analytic surface: plane, cylinder, cone, sphere or torus. A group that no surface fits exactly is
labelled freeform.

It is a port of the studio's JavaScript, without its learned models. No dependencies beyond the Rust standard library.

## Use

```sh
cargo build --release
./target/release/untessellator testdata/SampleBracket.stl -o out
```

This writes three files to `out/`:

| File | What it holds |
|---|---|
| `SampleBracket.glb` | The part as glTF binary, one coloured node per face group, named like `Cylinder 3`. Its `extras` hold the group id and type, and each corner carries `_LEVEL`, its deviation level. Any glTF viewer opens it. |
| `SampleBracket.json` | Every group's type, triangle count, area, surface parameters and deviation, plus the part's deviation summary. |
| `SampleBracket.html` | A self-contained viewer embedding both. Orbit the part, colour it by group, type, fit verdict or deviation heat map (open with `#fit` or `#deviation` to start there), and click a face or a list row to see the group's surface. It loads three.js from jsDelivr. |

Options: `-o <dir>` (default: next to the input), `--tol <mm>`, `--freeform <kinds>`, `--solid`, `--no-html`, `-q`.

`--tol` is how far a vertex may be from its surface for its group to be exact, *on its surface*: by default 1e-5 ×
the part's diagonal, at most 1e-2 ×. Raise it for a part whose mesh you know is that coarse: groups within it join
and count as on their surface (gallery part 00006241_002 at `--tol 0.01`: its 20 faces exactly, where the default
leaves 16 slivers a mesher added at the fillets' seams, 7.6 µm off them). Past 1e-3 × the diagonal, for a scan or a
very coarse mesh, a group is likely wrong only past twice the tolerance, so a doubtful band stays above it.

`--freeform <kinds>` lets a face no primitive holds take those freeform forms, comma-separated: `extrusion`,
`revolution`, `ruled`, `patch`, or `all`. By default none is fitted: every face is a primitive or has no surface,
so a freeform surface never stands in for a primitive on a part that has none. Gears need them: their involute
flanks are extrusions, a bevel gear's flanks ruled, a helical gear's patches.

`--solid` also writes `<name>.step`, the part as a solid (`brep.rs`): every group on an analytic surface one face on
that surface, its corners where its surfaces meet and its edges along their intersections. Coaxial surfaces of
revolution meet in circles and surfaces along one direction in lines, both solved in closed form, so a fillet's
tangent edge is its exact circle; other edges are cubic B-splines through points on both surfaces. A face whose
neighbours' surfaces do not meet it near the mesh, and every facet with no trusted surface (freeform, unpainted,
likely wrong), stays planar facets, so the solid is closed whenever the mesh is (an open mesh is refused; bodies
that touch along an edge or a face come apart, each its own solid). When SolidCraft's `solidcraft-cli` is on the PATH (or `$SOLIDCRAFT_CLI`), it
builds the STEP into a design, `<name>.sc`, and reports the solid: bodies, closed, faces by type, volume.

On the gallery, all 185 parts become closed solids with as many bodies as the original, 184 of them with its faces
exactly. The gears are closed solids too, their freeform flanks as facets.

`ci/compare-solids.py [id...]` checks the solids against the gallery's original STEP in SolidCraft (`inspect.compare`
on each pair of bodies): each surface's distance from the other both ways, material only in one, the volume
difference; it writes `out/solid-compare.tsv`. 183 of 185 parts are within 1e-4 x the diagonal (median 2.4e-5); the
other two are a part not painted face for face and a 0.001 mm2 spike.

## Validator

`untessellator-validate [-q] [--tol <mm>] [--freeform <kinds>] <input.stl>...` paints each part and lists what is wrong besides deviation
(`validate.rs`); it exits 1 when any part has a bug.

- **Bugs**, where the painting contradicts itself: a facet's owner and its group disagree; two groups of one
  supergroup share an edge (on one surface and touching, they are one face).
- **Warnings**, probably not what a CAD model has: unpainted facets, a group in pieces, a group of 8 facets or
  fewer, two touching groups one surface holds exactly, a group likely wrong (past 1e-3 of the diagonal).

The tests fail on any bug: `tests/validate.rs`, `tests/regression.rs` on every test part and gear, and the gallery.

## Deviation

`deviation.rs` ports the studio's deviation views (`studio.js` `measureTriangle`, `deviationBand`). Every corner's
distance from its group's surface is divided by the part's diagonal, so parts of any size compare.

- **Per corner:** log10 of that distance, the heat map's level (one colour stop per decade from 1e-7).
- **Per group:** max, RMS, 95th percentile and mean over its distinct vertices, and a verdict from its farthest one:
  *on its surface* up to 1e-5 × the diagonal (`--tol`), *doubtful* up to 1e-3 (or twice the tolerance when more), *likely wrong* past that (the export
  check's bars), *no surface* for freeform without a fitted B-spline (a freeform extrusion is measured against
  its B-spline).
- **Per part:** the area share in each verdict, the worst corner, and the area-weighted RMS.

## What is ported

| Rust | From (Untessellator `js/`) |
|---|---|
| `mesh.rs`: welding, edge pairing, dihedral adjacency, facet curvature | `meshCore.js`, `bodies.js` (`pairEdges`), `curvature.js` |
| `fit.rs`: the five fitters, Levenberg–Marquardt refinement with Cauchy weights, start selection, the simplest-first classifier | `gaussMap.js` |
| `grow.rs`: crease barriers, low-poly tolerances, grow and refit | `regionGrow.js` (`paintFrom`) |
| `deviation.rs`: corner levels, group verdicts | `studio/studio.js` |
| `paint.rs`: seed coherence and order, the auto-paint loop, island absorption, final typing, the click's second opinion | `autoPaint.js`, `seedFeatures.js`, `paintCore.js` |
| `supergroup.rs`: neighbours on one surface joined, then groups apart on one surface as supergroups | (not in the studio) |
| `freeform.rs`: freeform groups as B-spline forms: extrusion, ruled and patch fitted; revolution a stub | (not in the studio) |
| `refine.rs`: boundary facets given back to the neighbour they lie on; the simplest exact type | (not in the studio) |
| `smooth.rs`: the outline's smoothness (total boundary turning) | (not in the studio) |
| `validate.rs`: bugs and warnings besides deviation (`untessellator-validate`) | (not in the studio) |
| `brep.rs`: the painted part as a STEP solid (`--solid`) | (not in the studio) |

## Differences from the studio

- **No learned models.** Each fill is typed by fitting the 24 triangles around its seed (12 if that is freeform),
  not by the seed-fill model. Growth has no learned face boundary and no refiner.
- **Exactness trim.** After each fill, on a CAD mesh whose vertices lie on their surfaces, triangles with a vertex
  well off the fitted surface are left for another fill. This stands in for the learned boundary. Without it, a
  flat strip running tangentially into a large fillet was taken by the fillet's cylinder, and the wall's plane took
  the fillet's first row.
- **Freeform faces.** On a part whose area is mostly in exact groups, a group further than 1e-4 of the diagonal from
  its surface is labelled freeform. On the watch stand this gives 11 such groups; its STEP has 13 B-spline faces.
  The studio's freeform merge (joining a B-spline face's pieces) and its learned group typer are not ported.
- **Joining and supergroups.** After painting, two passes find groups on one surface. A supergroup never mixes
  groups doubtful on its surface with groups on it exactly, and once the outlines are smoothed, members of one
  supergroup that touch are joined into one group: one surface and touching is one face. A group lies on a surface
  when every vertex is as close to it as to the group's own fit (4x its own deviation, at least 1e-5 of the
  diagonal, never past its own verdict's bar) and every facet faces along it; the surfaces tried are each group's
  fit and the joint fit of groups that repeat round one of the part's axes. First, neighbours that one surface
  holds, with one verdict on it, are one face split in painting: they are joined into one group carrying it. Then
  the groups still apart on one surface are a supergroup, whose surface an export can write once (in STEP, several
  faces referencing one surface entity); its members take that surface, and its type, as their own. On the bevel gear in `extended/`, 61 groups are joined into a neighbour,
  and four surfaces (three cones and a sphere) each hold one piece per tooth, 30 apiece, to 2.5e-6 of the diagonal
  or better. In the baselines, more supergroups is better.
- **Short, smooth outlines.** Groups should have outlines as short and smooth as their tolerance allows, and that
  outranks deviation under a micrometre. `smooth.rs` measures both: the *perimeter* (the length of the boundary
  between groups, each edge once) and the *turns* (its total turning, in turns: a circular edge is 1; corners where
  three groups meet don't count). The report has them as `outline`, the CLI prints them, and every baseline has
  them as `perimeter` and `turns` (lower is better), with the true faces' `*_truth` as the target. A last pass
  smooths the outlines: a boundary facet moves to the neighbouring group across one of its edges when that
  group's surface holds it and the outline there gets shorter or smoother and neither longer nor rougher; on the
  watch stand it takes the outline from 69.6 to 62.2 turns, and its perimeter from 3291 to 3228.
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
  facets (up to two deep) that a neighbour's surface holds as closely as its own, when what is left then fits one
  surface exactly; and every group takes the simplest type that holds it exactly (1e-5 of the diagonal), so the
  pieces of one surface agree and can join. On gear40mm this paints all 40 teeth alike.
  Groups of one type lying on one surface join, or make a supergroup, even when a coarse mesh of a small radius
  tilts their facets past growth's angle: a facet with its corners on the surface may tilt by about half the angle
  it spans, asin(edge / 2r), up to 45° (00008948_003: a 0.8 mm hole about 8 facets round, in three pieces before).
  Then a sliver (at most 8 facets) whose every vertex lies on a larger neighbour's exact surface joins it when its
  facets face within twice growth's angle tolerance: a coarse mesh's chord facet at a cylinder's end, its normal
  15.0° off the cylinder (00009988_002), is no longer a one-facet plane; a flat cap facet, 90° off, stays out.
  Once the freeform forms are fitted, a group that is one exact surface but for a few facets past the end of a
  neighbouring extrusion's profile gives them to it, when the extrusion refitted with them still holds every
  vertex exactly (gear50mm: a flank that took a strip of its root face).
- **Freeform forms.** With `--freeform`, a group no analytic surface fits takes the simplest of the allowed forms
  STEP writes a freeform face as (`FreeformKinds` on the mesh; none by default). An *extrusion* (`SURFACE_OF_LINEAR_EXTRUSION`) is fitted: every facet normal square to one direction, the
  vertices projected across it falling on one open profile, and a clamped cubic B-spline with as few control points
  as hold every vertex within 1e-5 of the diagonal. *Revolution* is a stub that never matches yet. A *ruled*
  surface (written as `B_SPLINE_SURFACE_WITH_KNOTS` of degree 1 across, form `RULED_SURF`) is a strip of facets
  between two rows of vertices (each facet's shortest edge on a row), each row held by a cubic B-spline curve on
  the same knots. A strip trimmed by its neighbours (pinion's flanks, cut by the cones at their ends) has vertices
  past its rows' ends: its rows are cut at their sharp turns and both rails fitted to every vertex at once. The rest is a *patch* (`B_SPLINE_SURFACE_WITH_KNOTS`): a bicubic B-spline of the height over
  the group's own plane, the facets all facing one side of it, 4 × 4 up to 12 control points along it and at most
  half as many as the group's vertices; or no surface when none holds it. The report gives each freeform group's form, and an extrusion's
  direction, length, knots and control points. On the gears, every involute flank of the spur gears (gear15mm,
  planetarygear, half of gear40mm's) is an extrusion of 8 to 13 control points; the helical and bevel flanks are
  not, and stay patches.
  When the facet normals' direction gives no extrusion, it is tried again along the direction of the group's edges
  that run nearly along it (skinny facets fanning to a seam tilt the normals' direction: internal's flanks by
  0.26°), its profile points ordered along their main direction when they make no single chain of edges, with at
  most 64 control points: internal's 113 flanks, doubtful as cones, are exact extrusions.
  Ruled surfaces take pinion's bevel flanks (on its surfaces 72% → 99%), bevelgear's (77% → 97%) and most of
  worm's (38% → 88%, likely wrong 48% → 2%). A group still without a surface, or only doubtful on its own, is then
  split (`refine::split_patches`) into exact analytic pieces and a rest whose parts join the neighbours holding
  them (a ruled flank refitted with them), into at most 3 groups: a tooth's flank painted with the cylinder at its
  root is a cylinder and the ruled flank, as on the other teeth. Pinion and bevelgear are then 100% on their
  surfaces.
- **Threads.** `par.rs` spreads the independent work over every core: seed scores, the classifier's five fits, the
  six axis searches of a cylinder or cone fit, and the final typing of each group. Results are gathered in serial
  order, so the output is the same as on one thread (`UNTESSELLATOR_THREADS=1`). The fills stay in seed order.

## CI

`ci/check.sh` is the gate to run before every push. It checks the test data checksums, formatting, a build with
warnings as errors, and the tests, including `tests/regression.rs`. That test compares every part's group counts,
deviation and truth scores against `ci/baseline.tsv`, and fails on anything worse or any changed count. The
tests run shortest first and the script stops at the first failing group. Every part's painting time is checked
too, against `ci/timing.tsv` (`tests/common/timing.rs`): a part more than twice as slow, or a set more than a
quarter slower, fails, and a watchdog stops a part that hangs. The script then runs the CLI on every part and
checks what it writes. `.github/workflows/ci.yml` runs the same script.
`AGENTS.md` has the rules, including when the baseline may be regenerated.

## Per-part hints

`ci/hints.tsv` gives a test part, gear or gallery part hints: `skip`, `tol=<mm>` to paint it with that tolerance,
as `--tol` does, `freeform=<kinds>` to let it fit those freeform forms, as `--freeform` does (`tests/common/hints.rs`).
No gallery part fits a freeform surface; the watch stand and 11 gears carry the kinds they use (extrusions on
every involute gear, ruled surfaces on pinion and bevelgear, patches on gear90, worm, wormgear and the watch
stand). Four gallery parts carry one, each at 1e-4 to 3e-4 of its diagonal, and
are then painted face for face: 00002138_008 (its fillets' slivers), 00004883_129 (a face 1.1 µm off its surface,
clean 78% at the default), 00006241_002 (the mesher's slivers at its fillets' seams), p-00002618_000. A fifth,
00005511_003, at 1.6e-5: 30 facets on no face of its STEP, 0.46 µm off its r = 0.5 cylinder, left it doubtful.

## Deep CI: the gallery and the extended set

`gallery/` is the [Untessellator Gallery](https://github.com/h0witzer/Untessellator-Gallery) as a git submodule:
185 CAD parts (ABC dataset parts meshed by Onshape, plus hand-painted ones), each a zip with the input STL and the
original STEP. `ci/deep-check.sh` fetches it if needed, extracts the parts to `target/gallery/`, and runs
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
  regressions are printed when it is done. Times are checked against `ci/extended-timing.tsv` and
  `ci/gallery-timing.tsv` like the test parts'.
- **The extended set** (`extended/`, see its README for sources and licenses) is meshes with no CAD to compare
  with: 17 gears from Thingiverse, up to 151k triangles, many with involute (freeform) flanks. The ignored test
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
- `tests/truth.rs`: auto-paint on the labelled meshes in `testdata/` (`*.truth.json` gives every triangle's true face
  and each face's type). Every face must be found whole, with the right type.

Deviation is × the diagonal; *on* is the area share whose group is on its surface.

| Part | Faces | Groups | Clean | Worst dev. | RMS dev. | On | Seconds |
|---|---|---|---|---|---|---|---|
| tangent-fillet | 4 | 4 | 100% | 1.9e-8 | 4.9e-9 | 100% | 0.5 |
| ball-seat | 3 | 3 | 100% | 1.3e-8 | 5.4e-9 | 100% | 0.4 |
| cone-sweep | 10 | 10 | 100% | 1.7e-8 | 4.3e-9 | 100% | 4.9 |
| countersunk-plate | 5 | 5 | 100% | 1.7e-8 | 4.2e-9 | 100% | 1.9 |
| strip-fillet-A (synthetic) | 3 | 3 | 100% | 1.3e-8 | 3.7e-9 | 100% | 0.3 |
| strip-fillet-C (synthetic) | 3 | 3 | 100% | 1.2e-8 | 3.1e-9 | 100% | 0.3 |

`testdata/` also holds two parts without labels:

| Part | Triangles | Groups | Worst dev. | RMS dev. | On | Doubtful | No surface | Seconds |
|---|---|---|---|---|---|---|---|---|
| SampleBracket | 1,500 | 24 | 6.0e-8 | 4.3e-9 | 100% | 0% | 0% | 0.7 |
| Galaxy watch stand | 13,700 | 98 | 7.2e-5 | 6.7e-7 | 65.3% | 0.6% | 34.1% | 9.9 |
