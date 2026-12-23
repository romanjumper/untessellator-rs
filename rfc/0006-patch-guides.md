# RFC 0006: Patch guides: U and V curves drawn on a patch, which its surface follows as iso-parameter lines

- Status: implemented 2026-12-23 on branch `patch-guides`, in three stages (core, module, page). Section 9 says what
  it leaves, and section 8 where guides make a patch's net larger rather than smaller.
- Depends on: patches (RFC 0005: `patch.rs`, `nurbs.rs`, the Edit state's Add patch) and the seam tracker of the
  Barriers state (`web/seam.js`, `web/barriers.js`).
- Touches: new `patch/guides.rs` in the core, `patch.rs` (the map split from its turn, the fit's halvings shared);
  `tests/watch.rs`, `tests/memory.rs`; the module's `edit.rs`, `patches.rs`, `lib.rs`; the page's new `lines.js`
  (the line tools Barriers and the Patch mode share) and `lines.test.mjs`, `barriers.js`, `edit.js`, `app.js`,
  `worker.js`, `index.html`, `style.css`, `bundle.py`; `ci/check.sh` (the new script parsed, its tests run).

## 1. Motivation

A patch's fit is parametric (RFC 0005, 5.3): the mean-value map fixes each vertex's parameters, and the coarsest
net that holds the vertices at those parameters (corrected three times) is the answer. Its net is only as small as
the map's axes suit the surface. Where the region's border gives the map no axes of its own (a smooth border, as a
disc's: the border goes onto the unit circle, u through whichever vertex its loop starts at), the axes can lie at any
angle to the way the surface bends, and a surface that bends one way (a cylinder) or waves one way needs a fine net
both ways. A person sees the surface's own lines. Drawn as guides, they lay the axes and the knot lines along them.

## 2. What the user does

1. **Edit**: a patch region's right-click menu has **Edit patch**: the Patch mode, its dashboard in Edit's place,
   named "Patch N".
2. **Add U curve** or **Add V curve**, then a click on an edge inside the patch: the curve is tracked from it both
   ways exactly as a seam is (same tracker, same clicks, same menu: base edges, stop flags, a right click to end
   one), up to the patch's border. A U curve is to be a line of one v of the surface (running along u), a V curve a
   line of one u. U curves are drawn blue and V curves red, the colours of the knot lines of their family; a curve
   the fit did not follow is grey, and its row says why.
3. Each change sends the curves to the module, which fits the patch again: one step of Edit's to undo (Ctrl+Z,
   Ctrl+Shift+Z, the dashboard's Undo and Redo; the curves are drawn again from what the module keeps).
4. The dashboard shows the patch's numbers (degrees, net, inner knots, facets, vertices, worst and RMS distance,
   tolerance), and the boxes **Surface**, **Control net** and **Knot lines** draw it over the part as Surfaces draws
   a patch. **Done** or Escape goes back to Edit (Escape first lets go of Add, then of the curve chosen).
5. The curves stay with the patch: through its refits (a stroke's end, a retype back to a patch), through Apply and
   Edit opened again from that painting.

## 3. The core: `patch::fit_guided`

      pub enum Way { U, V }
      pub struct Guide { pub way: Way, pub points: Vec<V3> }
      pub enum Use { Used, Outside, SameWay, Overlaps, Unordered, Folds, Unsolved, Loose }   // Use::why(): a sentence
      pub struct Guided { pub patch: Patch, pub uses: Vec<Use>, pub levels: Vec<Option<f64>> }
      pub fn fit_guided(mesh, facets, tol, guides: &[Guide], watch) -> Result<Guided, Refused>

No guides: exactly `fit` (a test holds the two equal), and so when none is used. Everything not said here is the
fit of RFC 0005.

1. **The guides on the region.** Each guide's points are matched to the region's welded vertices; its longest run of
   consecutive vertices joined by inner edges (edges of two of the region's facets) is the guide. None: `Outside`. A
   guide meeting an earlier one of its own way at a vertex: `SameWay` (two lines of one parameter never meet). One
   meeting an earlier one of the other way at more than one vertex: `Overlaps` (such lines cross once).
2. **The natural map** as `fit` makes it, before its turn.
3. **The turn.** Each guide's chord in the map has a misalignment from its axis (0 for U, pi/2 for V, modulo pi); the
   map is turned by their length-weighted circular mean, angles doubled (a chord has no sign), in place of laying
   the polygon's longest side along u.
4. **The border laid again** for each guide whose run ends on the outer border at both ends: its ends are to be at
   one level (a U guide's at one v, a V guide's at one u). Each end is moved round by the same δ (half the wrapped
   residual), and every other border vertex by δ interpolated by length along the border between the anchors either
   side. A gap between two anchors that would shrink below GAP_FLOOR (a quarter) of its natural gap, or reverse:
   that guide is not used (`Unordered`). The anchors become corners of the convex polygon.
   *Departure from the plan:* the plan put the anchors on the circle; that bulged the polygon's sides between them.
   The natural border positions are turned about the origin by their δ instead: exact at the anchors, and the same
   as the plan where there are no corners.
5. **Ties.** Each coordinate is its own mean-value system: in the system of the coordinate a guide holds, its
   vertices are one unknown (their rows summed, its own members' terms left out, normalised again), or known where
   the guide holds a border vertex; the other coordinate is solved as before. BiCGSTAB as for the natural map; not
   converged: the last guide is let go (`Unsolved`).
6. **The fold check.** A facet whose signed area, against the turn most facets have, is no more than FLAT (1e-12) of
   its longest side squared folds, except one whose three corners follow each other along one guide (its zero area
   is the guide's). A fold: the last guide used is let go (`Folds`) and steps 3 to 6 are made again.
7. **Guides held through the fit.** *Departure from the plan*, which had each guide's level fixed at the map's value
   and the fit's first knots at the levels. Measured, that made nets larger (a saddle with one U guide 19 x 22 where
   the plain fit takes 15 x 13) and refused grids of guides (a vertex where two cross pinned at both levels while the
   corrections move its neighbours); with free corrections the guides drifted far off their lines (up to a thousand
   tolerances). As built:
   - each guide is a line: after each fit its level is the mean of its vertices' feet along the parameter it holds,
     and each of its vertices is measured from, and corrected to, its foot on the iso-parameter line at that level
     (Newton along the free parameter, `on_line`; at a crossing, the point at both levels). So the distances the fit
     holds within the tolerance are the guide vertices' distances from their lines;
   - a span the halvings cut is cut at a guide's level where one lies at least CUT_INSIDE (a quarter) of its width
     inside it (the nearest the middle), and that guide's level is from then on that knot: a guide lies along a knot
     line wherever the net was made finer across it. No guide's level there: the middle, as ever;
   - the levels are given back (`levels`), v mirrored where the surface was turned over to face the facets' way.
8. **Loose.** A fit with guides that no net under the cap holds within the tolerance: the last guide used is let go
   (`Loose`) and the fit made again, at most once a guide; none left, the fit is `fit`'s.

The watch: every loop over the guides' vertices asks it; the stage arrays are counted ("a patch's guides",
"a patch's guided classes", "a patch's border laid", "a patch's guided parameterisation", "a patch's fold check",
"a patch's guides held"); `tests/watch.rs` stops a
guided fit at any ask, `tests/memory.rs` holds its ledger to its heap.

## 4. The module (`web/wasm`)

- A region (`edit.rs`'s `Region`) keeps its guides, `Curve { way, bases: [(facet, facet, stop)], edges: [(facet,
  facet)] }` (each edge as the two facets it lies between: the painting's numbers, which do not change), and what its
  last fit made of each (`uses`). Its info lists them (`guides`: way, bases, edge count, `use`, `why`). A curve's
  points are its edges' shared corners, in order.
- `edit_guides(words)` gives a buffer; `edit_patch_guides(region)` reads it (u32 words: the curves' count, then each
  curve's way, base edge count b, edge count e, its b base edges as facet, facet, stop, its e edges as facet, facet),
  replaces the region's guides and fits it again with `fit_guided` at its tolerance: one step to undo. A malformed
  buffer is an error; a region that is no patch, or a fit refused, changes nothing and says why.
- A stroke's end and a retype to a patch fit a patch region again with its guides.
- Applied, each group on a patch keeps its region's guides and uses (lib.rs's `patch_guides`, by group, let go with
  the painting kept); `edit_from_painting` gives them back to the regions opened from those groups.
- `edit_patch_drawn(region)` gives a patch region's info and buffers as `patch(group)` gives a group's, from the same
  code (`patches::drawn_on`), its info headed `region`.
- `worker.js`: `editPatchGuides` (`region`, `words`) and `editPatchDrawn` (`region`).

## 5. The page

- `lines.js`: the line tools taken out of `barriers.js` (the model and its solving, base edges, stop flags, the menu,
  the pointer, the drawing) over a state of the caller's, with its words, its looks and its commit. Barriers uses
  them as before; the Patch mode with its own commit (the module's fit) and looks (the knot-line colours). It also
  reads a region's facets alone (`regionFacets`: the patch's border is then the mesh's border, so a curve stops
  there as at a crease) and turns the curves into the module's words and back (`curveWords`, `curvesModel`).
- `edit.js`: the Patch mode (section 2). It sends one change at a time; after every answer (a fit, an undo, a redo)
  it draws the curves again from the region's info, its facets read again if they changed; the region no longer a
  patch, the mode is left.
- `app.js`: `drawPatch` takes what to draw and where, so the Patch mode draws its patch as Surfaces does.

## 6. Tests

- Core (`patch/tests.rs`): no guides is `fit`, and so is a guide off the mesh (`Outside`); guides as iso-parameter
  lines on a saddle (a U across, a U and a V crossing, a U with free ends, a V from the border): at the sag each used,
  each vertex of it within the tolerance of its line, its level a knot; at the mesh's own tolerance the U across too,
  a guide no net under the cap follows let go as `Loose` and the patch then the one fitted with the rest; guides
  that cannot be followed, each with its reason (`Outside`, `SameWay`, `Overlaps`, a hairpin `Folds`); a guided fit
  stopped; the evidence of section 8; the freeform faces of section 8.1 (`guided_fits_of_freeform_faces`, about 5 s
  in release), each fitted without and with each guide set, asserted as seen: which fits are refused, whether the
  guided net is smaller, the same or larger, each guide's use, every vertex held and each guide used on its line.
- `patch/shapes.rs` (test-only, `std` alone): those faces and their guide sets; `examples/patch_shapes.rs` includes
  it by path and writes each face as the top of a plate (its border a crease all round) into `target/patch-shapes/`,
  with `shapes.txt` (the guides to draw on each) and `<face>.guides.json` (their points).
- `tests/watch.rs`, `tests/memory.rs`: a guided fit with a U and a V guide on the saddle of 7200 facets.
- Module (`edit.rs`): guides set and undone exactly, none again giving the patch back; refusals change nothing (a
  malformed buffer, a region that is no patch, a tolerance no surface holds); a brushed patch and a retype keep the
  guides; applied and opened again, the guides and their uses kept; `edit_patch_drawn`'s buffers and numbers are
  `patch(group)`'s of the group applied.
- Page (`lines.test.mjs`, run by the gate): a region read alone stops a curve at its border; curves to the module's
  words and back give the same lines, solved the same; a curve whose base edges left the region is dropped.

## 7. Verified in a browser

Headless Chrome, driven over the DevTools protocol (a scratch script, not in the gate), on a waved box of 24 x 24
cells: painted, Edit, Add patch on the top (a 7 x 7 net), Edit patch, a U curve (followed: 11 x 11), a V curve
(the edge the script clicked tracked it along u beside the U curve: not followed, `Unordered`, its row saying so),
Ctrl+Z and Ctrl+Shift+Z (the curves drawn again from the module), the control net box, Escape out of the mode,
Apply, Edit again (the curves and their uses kept); then Barriers: a seam from a click and its undo, as before.
Screenshots were looked at; no person has used the mode with a mouse. Then six of the faces of section 8.1 (a scratch
script over the page served from the clone): each opened and painted, its face made a patch with Add patch, the
guides of its last set drawn as a person would (Add, a click on the guide's middle edge; the view turned with the
navigation cube where the guide was hidden), the numbers before and after (section 8.1, the page's rows).

## 8. What guides do to the net

The tolerances are the mesh's own and a coarser one; nets as control points u x v.

| surface | tolerance | unguided | guided |
|---|---|---|---|
| a disc of a cylinder, axis at 45° to the natural u | 2.032e-4 | 23 x 23 (529) | 27 x 9 (243) |
| | 2.032e-3 | 11 x 11 (121) | 11 x 5 (55) |
| a disc of a straight wave, crests at 45° | 2.266e-4 | 27 x 27 (729) | 13 x 35 (455) |
| | 2.266e-3 | 11 x 11 (121) | 7 x 17 (119) |
| a diagonal wave over a square | 1.419e-4 | 19 x 19 (361) | 19 x 19 (361): all three `Loose` |
| | 1.171e-3 | 11 x 11 (121) | 17 x 25 (425) |
| a sheared half cylinder over a square | 1.740e-4 | 13 x 13 (169) | 42 x 13 (546) |
| | 1.227e-3 | 7 x 7 (49) | 24 x 8 (192) |
| a saddle with one U guide | 1.508e-4 | 15 x 13 | 33 x 20 |
| the top of a waved box (the page, section 7), one U curve across | 4.825e-3 | 7 x 7 (49) | 11 x 11 (121) |

Guides pay where the region fills its parameter box whichever way it is turned (a disc) and the natural axes lie
skew to the way the surface bends: the test asserts the guided net smaller there. Where the region is a square whose
sides the natural map lays along the axes, the guides turn it by 45° or so in the box, the box's corners hold no
vertex, the fairing decides the surface there, and the net comes out larger; the test of those cases asserts only
that the patch holds and the guides lie on their lines, and says the cost. On a square, guides drawn parallel to its
sides (the natural axes already) also cost a larger net (the saddle row): the levels pin knot lines where the fit's
own halvings would not put them.

### 8.1 Freeform faces

The faces of `patch/shapes.rs`, each a mesh that is no regular grid aligned to the guides: a structured mesh's inner
nodes jittered by up to 0.3 of a cell and each cell split along a random diagonal, but along the lines the guides
follow (a CAD tessellation has its feature lines as chains of edges; here the guides' lines are the only straight
chains), or fans of subdivided triangles (six-sided, three-sided), or rings round a hole out to a square. Nets as
control points (u x v), worst and RMS deviation in tolerances; "refused: w at n" the farthest vertex at the largest
net under the cap (no more unknowns than half the vertices). The first tolerance is the mesh's own, the second 1e-4
of its diagonal.

| face (file) | guides | tolerance | unguided | guided | uses |
|---|---|---|---|---|---|
| a blend: a flat, a quarter fillet of radius 4, a flat (`blend`, 1200 facets) | the two jump lines | 1.855e-4 | refused: 7.15 at 33x7 | refused (the same) | |
| | | 1.855e-3 | 29x7 (203), w 0.72, r 0.12 | 33x8 (264), w 0.95, r 0.11 | Used, Used |
| | the jump lines and one across | 1.855e-3 | 29x7 (203) | 33x8 (264), w 0.95, r 0.11 | all Used |
| the blend cut skew, a parallelogram (`blend-skew`, 1200) | the two jump lines | 2.544e-4 | refused: 33.98 at 19x7 | refused (the same) | |
| | | 2.544e-3 | 28x11 (308), w 0.49, r 0.07 | 26x11 (286), w 0.90, r 0.21 | Used, Loose |
| | the jump lines and one across | 2.544e-3 | 28x11 (308) | 26x11 (286) | Used, Loose, Loose |
| an L of a torus, radii 20 and 8 (`torus-l`, 1512) | a meridian and a parallel | 3.392e-4 | refused: 1.29 at 20x19 | refused (the same) | |
| | | 3.392e-3 | 11x11 (121), w 0.57, r 0.12 | 20x19 (380), w 0.91, r 0.11 | Used, Used |
| a six-sided piece of an ellipsoid (`ellipsoid-six`, 864) | its two lines of curvature through the top | 2.078e-4 | 13x13 (169), w 0.50, r 0.11 | 13x13 (169), the same | Loose, Loose |
| | | 2.078e-3 | 7x7 (49), w 0.39, r 0.08 | 9x8 (72), w 0.96, r 0.16 | Used, Used |
| an ellipsoid's piece with a round hole (`ellipsoid-hole`, 960) | the lines through the hole both ways, two pieces each | 1.725e-4 | refused: 10.16 at 11x11 | refused (the same) | |
| | | 1.725e-3 | 12x11 (132), w 0.82, r 0.26 | 12x12 (144), w 0.91, r 0.27 | all four Used |
| a helicoid's piece (`helicoid`, 1440) | a ruling and a rail | 1.334e-4 | 19x12 (228), w 0.65, r 0.10 | 28x13 (364), w 0.92, r 0.08 | Used, Used |
| | | 1.334e-3 | 11x6 (66), w 0.32, r 0.07 | 22x9 (198), w 0.78, r 0.08 | Used, Used |
| a loft between two differently curved rails (`loft`, 960) | a ruling and the curve midway | 1.621e-4 | refused: 2.78 at 11x9 | refused (the same) | |
| | | 1.621e-3 | 11x9 (99), w 0.35, r 0.13 | 12x9 (108), w 0.87, r 0.12 | Used, Used |
| an S-shaped sweep of a cap profile (`s-sweep`, 1152) | the path | 4.542e-4 | refused: 20.83 at 11x11 | refused (the same) | |
| | | 4.542e-3 | 19x11 (209), w 0.21, r 0.06 | 20x13 (260), w 0.99, r 0.19 | Used |
| | the path and two across at its bends | 4.542e-3 | 19x11 (209) | 20x13 (260) | Used, Unordered, Unordered |
| a Gaussian bump on a flat (`bump`, 1800) | both ways through its top | 1.701e-4 | refused: 13.03 at 19x19 | refused (the same) | |
| | | 1.701e-3 | 20x21 (420), w 0.30, r 0.07 | 21x20 (420), w 0.46, r 0.08 | Used, Used |
| a strip of aspect 11 along an arc (`strip`, 1440) | its centre line | 5.535e-4 | 19x7 (133), w 0.99, r 0.30 | 28x10 (280), w 0.53, r 0.17 | Used |
| | | 5.535e-3 | 13x7 (91), w 0.97, r 0.34 | 16x7 (112), w 0.99, r 0.23 | Used |
| | its centre line and one across | 5.535e-4 | 19x7 (133) | 28x11 (308), w 0.92, r 0.16 | Used, Used |
| | | 5.535e-3 | 13x7 (91) | 16x7 (112) | Used, Used |
| a three-sided face on a sphere's cap (`three-sided`, 576) | a line parallel to each of two sides | 1.576e-4 | 11x11 (121), w 0.79, r 0.17 | 11x11 (121), the same | Loose, Loose |
| | | 1.576e-3 | 5x5 (25), w 0.81, r 0.23 | 9x8 (72), w 0.85, r 0.09 | Used, Loose |

The same faces in the page (the files of `target/patch-shapes/`, the page's own tolerance: the Point field's,
found from the mesh; the torus with Point 0.0034, at its own the unguided Add patch is refused, 4.375e-4 at 20x19).
Each guide was tracked from one click on its middle edge, exactly along its chain (none of its edges missed, none
off it, one base edge each): the meshes keep the guides' lines the only straight chains, so this says the tracker
follows a feature line drawn as a CAD tessellation draws it, not that it would on any mesh.

| face | tolerance | Add patch | the guides drawn | after | uses |
|---|---|---|---|---|---|
| `blend` | 7.834e-3 | 19x7 (133), w 0.22, r 0.04 | the jump lines and one across | 21x6 (126), w 0.81, r 0.24 | all Used |
| `s-sweep` | 1.033e-2 | 11x10 (110), w 0.95, r 0.33 | the path and two across | 17x11 (187), w 0.93, r 0.26 | Used, Unordered, Unordered |
| `torus-l` | 3.4e-3 | 11x11 (121), w 0.57, r 0.12 | a meridian and a parallel | 20x19 (380), w 0.57, r 0.10 | Used, Used |
| `ellipsoid-six` | 7.233e-3 | 5x5 (25), w 1.00, r 0.12 | its two lines of curvature | 6x7 (42), w 0.97, r 0.12 | Used, Used |
| `bump` | 4.657e-3 | 17x17 (289), w 0.46, r 0.05 | both ways through its top | 18x19 (342), w 0.46, r 0.05 | Used, Used |
| `helicoid` | 3.506e-3 | 7x5 (35), w 0.76, r 0.15 | a ruling and a rail | 16x8 (128), w 0.33, r 0.04 | Used, Used |

What these say:
- **Guides do not make these nets smaller.** Of the 20 rows of the test where both fits are made, the guided net is
  smaller in 2 (the blend cut skew, both sets: 308 to 286, one jump line let go), the same in 3 (twice every guide
  let go, and the bump: 420 both) and larger in 15, up to three times (the helicoid at the coarse tolerance, 66 to
  198; the torus, 121 to 380). In the page: smaller once (the blend, 133 to 126), larger in the other five.
- **Why.** Each of these faces has four sides or corners the natural map already lays along its features (the
  blends, the sweep, the strip, the ruled faces, the bump), or no axis a guide improves on (the ellipsoid's top, the
  three-sided face): the guides then turn nothing worth turning, and their levels pin knot lines where the fit's own
  halvings would not put them, so the net grows. The disc cases of section 8 remain the only ones where guides pay.
- **A jump in curvature is not what a knot line buys.** The blend's jump lines are followed and their levels are
  knots, but a cubic's simple knot keeps the curvature continuous, so the fit still needs fine spans either side of
  each jump. A double knot at a jump line (the curvature free to jump there) would; that is not built.
- **The mesh's own tolerance is past the parametric fit** for six of the eleven faces, with or without guides (the
  cap: no more unknowns than half the vertices), as RFC 0005's section 11 says of the parametric fit.
- **Across curves on a long face are not followed** (`Unordered`: the S-sweep's two across its bends): laying their
  ends at one level crowds the border past the path's ends.

## 9. Not in this round

- The domain stays the parameters' box. A guided map turned skew in its box (section 8) would want the domain fitted
  to the region (a trimmed or a turned box); that is the next step if guides are to help on squares.
- A guide's level is a knot only where the net was cut across it; a guide on a coarse net lies on its iso-parameter
  line within the tolerance but between knot lines.
- No guide crossing itself or closing into a loop; no guide on a hole's border.
- The pipeline and the command line take no guides.
- No knot of more than one multiplicity at a guide (section 8.1: a blend's curvature jump would want one).

## 10. Risks

- **The cost on squares** (section 8): a user drawing curves on a four-sided patch may see the net grow. The rows
  say each curve's fate, and Undo takes a curve back.
- **SolidCraft's copy of the core** (`mesh-fit`): `patch.rs` gains a module (`patch/guides.rs`) at the next copy.
