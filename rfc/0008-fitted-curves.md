# RFC 0008: Fitted curves: a barrier or a guide drawn through vertices, where the mesh has no line of edges

- Status: agreed 2026-12-25. Stage 1 (the curve and the facets it parts, `web/curve.js`) and stage 2 (Barriers: the
  switch, the drawing, what is kept) and stage 3 (sweep lines, U and V curves) implemented. Stage 4 (walls) is to do.
- Depends on: the Barriers state and its tracker (`web/barriers.js`, `web/seam.js`), the line tools (`web/lines.js`),
  patch guides and walls (RFC 0006), sweep lines (RFC 0007, 7.2).

## 1. Motivation

Every line drawn by hand (a seam, a patch's U or V curve, a wall, a sweep line) is a chain of mesh edges tracked from an
edge clicked. That works where the tessellation follows the border meant. Where it does not, no chain of edges runs
along it: the tracker finds no way on, or a zigzag. There the person can still say which vertices the line passes by.

## 2. What the user does

1. A right click's menu has **Fit curve through vertices** and, back, **Track edges**: what the next line begun is. Each
   line keeps its own kind; a line begun is not turned into the other kind. Both kinds may be drawn side by side.
2. Fitting, the vertex nearest the pointer is lit, not an edge. The first click begins a curve, later ones add points
   where they lie along it (before its first, between two, after its last); a click on a point takes it away.
3. The curve ends at its first and last points: it does not run on, as extrapolating a fitted curve is not to be relied
   on. So a barrier parts two surfaces where it is clicked right up to their borders. The menu closes a loop.
4. The tolerance is the painting's (in the Patch mode the patch's own), with a field for another.
5. Apply, Cancel, undo and redo, **Curvature breaks here**, the list and what is kept are as for a tracked line. Stops
   are not offered: a curve's ends are its points.

## 3. The curve (`web/curve.js`, done)

- **Smooth, within the tolerance.** The smoothing cubic spline by chord length with the most smoothing that passes within
  the tolerance of each point; exactly through the first and last. Meeting every vertex exactly would make it wave where
  the vertices scatter. Closed: periodic, within the tolerance of all.
- **On the mesh.** The curve's foot is walked over the facets from its first point, over smooth edges alone, so it
  neither crosses a crease nor jumps to a face nearby. A first point on a crease lies on several smooth faces: each is
  tried, the best followed is kept. Where the curve is farther from its foot than the tolerance, the foot becomes a
  point (held within half the tolerance) and it is fitted again, up to 16 rounds or 240 points.
- **The facets' sag is allowed for**: a smooth curve through the vertices of a coarse mesh rightly leaves its facets by
  their sag (a facet's width across a side times the side's fold, over eight), added to the tolerance there.
- A curve that cannot be brought onto the mesh is given with how far it strays, where, and what to do.

## 4. As a barrier (the facets' part done)

The mesh is not cut. A facet by the curve belongs to the side its centroid lies on, and the edges shut are those between
two facets of unlike sides: pairs of facets, as `painting::Barriers` takes a tracked seam's, so the core does not change
and the walks, the bucket and Add patch's space stop there alike.

- Past an end inside a face the facets have no side, so a walk goes round the end, as with a tracked seam.
- About an end on a crease the curve goes on straight for the facets there, so no gap is left beside the crease.
- A facet may by its centroid be cut off from both sides (every smooth neighbour on the other): it goes to that other.

Measured on 544 random meshes (a flat face and a roll of 22 x 18 cells, vertices moved by up to 0.38 of a cell, the cells
cut either way; six points from border to border): none leaks and no facet is left on neither side (5 meshes had one
before the last rule). Between two points on parts of `testdata/`, a curve takes up to 6 ms.

**Kept** (stage 2): fitted seams need a new format of what the browser keeps, which older versions do not read (they say
so and leave it). A model without fitted seams is written in format 1 as now. Each curve keeps its own tolerance, so a
painting made again at another does not move it.

**Drawing** (`lines.js`, with `curve` given by its caller): a click that misses the part by
up to 12 pixels takes the outline's vertex there, as a seam is to end on it. A curve refused is drawn orange and shuts
nothing, its row saying why; a curve of one point is dropped when it is let go. Before anything is painted the tolerance
is a five-thousandth of the part's size.

**Seen in a browser** (headless Chrome, a scratch script): a block whose flat top runs into a roll, its mesh jittered and
cut at random. Painted without a seam the roll ran on over the flat (worst deviation 3.1e-3 of the diagonal); with a
fitted seam of five points the two part along it (8.0e-4), the solid is valid, one sliver face given up (0.00 % of the
area; not looked into), and the seam reopened from the browser's storage shuts the same edges.

## 5. As a guide (stage 3, done)

A tracked curve is a chain of the region's vertices, tied to one level (RFC 0006, section 3, step 5); a fitted one has
none. So the page gives where the curve crosses the mesh's edges (`curve.js`'s `crossings`: an edge, the share of the way
along it, the smooth curve's own place there), and the core (`patch::Guide`'s `on`, `patch/cut.rs`) splits the facets
along it in a copy of the region. The chain is then there as any other, and two curves crossing within a facet share a
vertex.

- **The copy is for the map alone.** Its added vertices lie on the facets, off the surface by their sag, so they are not
  fitted as points nor measured. In the fit each is the nearest point of the surface so far, held on its curve's line:
  it says where along the surface the line runs, nothing of where the surface lies.
- A crossing within a quarter of the tolerance of a vertex takes the vertex, so that no sliver is made.
- **The fold check judges the region's own facets**, not the pieces: a sliver of one turned over by a tie says nothing
  of the facet. Where ties alone fold the map (irregular facets are thin enough for that), the fit starts from the map
  with nothing tied, and holds each curve on its line from there. A curve that turns back on itself is refused still.
- **Sweep lines**: the curve's own places give the direction. A break's hold the profile at its level in the solve as a
  break's vertices do, though they are none.
- With no fitted curve nothing of this is entered, and results are the same.

**The module and what is kept.** A fitted curve is 4 more in its way word, then its vertices, tolerance and crossings
(`web/wasm/src/edit.rs`). A painting with one is written in format 2; without, in format 1 as before.

**The page.** A curve of one point, or one off the mesh, is not sent: it waits in the page, its row saying why, and is
gone when the Patch mode is left. The menu offers no loop there. Fitted along the border it is no wall (stage 4).

**Seen in a browser** (as in section 4): the roll made a patch, a U curve of three vertices and a V curve of four across
it, both followed, a net of 4 x 4 as without them; the V curve marked a break, 6 x 4; undone, kept, reopened the same;
made an extrusion, a sweep line of two vertices followed.

## 6. As a wall (stage 4)

A border painted by centroids is a zigzag. A wall fitted along it says how that side of the domain lies, but the border's
vertices are not held on it: held, a line of one parameter would have to follow the zigzag.

## 7. Risks

- **The solid's edge.** Where the surfaces either side meet clearly the solid's edge is their intersection. Between two
  patches nearly tangent the zigzag border may show in the STEP file. To be looked at after stage 2; were it so, giving
  the solid the curve for its edge is work of its own.
- A facet across the curve has vertices on both surfaces, so a fit holds some of the other's. They are near the border,
  where the two surfaces nearly agree; a mesh of long facets across it may refuse a fit.
- A fitted curve depends on the tolerance: another one may shut other edges.

## 8. Tests

`web/curve.test.mjs`, in the gate: scatter does not make it wave, ends exact, loops smooth where they close, brought onto a
cylinder, parting a face border to border on 52 random meshes, the same edges as a tracked line's where there is a line of
edges, a way left round an inner end, loops, no crease crossed, where a point goes in, refusals with why. `web/lines.test.mjs`: the menu's switch, a curve drawn beside a tracked line, undone, looped, cancelled.
`web/store.test.mjs`: format 2 left alone by an older version.
As guides: `patch/cut.rs`'s tests (a region cut is the same surface, the curves' chains whole, on 40 random meshes; curves
followed over facets no edges of which run along them; a net made smaller by one laid along a cylinder's axis; one turning
back refused; a sweep line, and a break), `tests/watch.rs` and `tests/memory.rs`, the module's words, refusals, undo and
format 2 (`testdata/saved-2.bin`), `curve.test.mjs`'s crossings and `lines.test.mjs`'s words and back.
