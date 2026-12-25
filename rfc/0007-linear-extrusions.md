# RFC 0007: Linear extrusions: a profile swept straight, painted by hand and written to STEP

- Status: implemented 2026-12-25, manual editing only.
- Depends on: patches (RFC 0005), the Edit state (`web/wasm/src/edit.rs`, `web/edit.js`), the solid (`brep.rs`) and
  its STEP (`untessellator-export`).
- Not ported from the studio: there is no JavaScript source for it.

## 1. Motivation

A face swept straight along one direction from a profile that is no line or arc (an ogee moulding, a cam's flank, an
extruded logo) is none of the five kinds. As a patch it is a bicubic net that is only nearly straight along the
direction, needs more control points than the profile does, and reaches a modeller as a sculpted surface.

## 2. What the user does

In Edit, **Extrusion** is a kind beside Patch: in New region (the brush) and in a region's Change type. The direction is
found, not asked. The region is "Extrusion N"; it is fitted again as an extrusion when a stroke changes its facets, and
is one still when undone, applied, saved or opened again. What is no extrusion within the tolerance is refused with its
reason, nothing changed. The Patch mode (curves, layout, net steps) is not for it.

Auto never chooses it, and no pipeline and no command-line flag makes one.

## 3. How it is carried: a patch that is straight one way

An extrusion is a `Nurbs` of degree 3 x 1 with two rows of control points a constant step apart. Nothing beside it says
so: `Nurbs::extrusion()` gives the step when the numbers are such (`extrusion_of` for a solid's face), None otherwise. A
fitted patch is always 3 x 3, so the two are never confused. So `Surface`, `Kind`, `Group`, `FaceSurface` and the saved
painting's format do not change, and whatever takes a patch takes an extrusion. `painting::patch_kind` names which it
is; `patch_count` leaves extrusions out and `extrusion_count` counts them. A painting without one gives the output it
gave.

## 4. The fit (`patch/extruded.rs`, `patch::fit_extruded`)

- **The direction** starts as the one the facets' normals, weighted by area, are most nearly square to. Facets within
  the tolerance of one plane are refused (`Refused::Flat`): every direction in it would do.
- **The place along the profile** of each vertex is walked over the facets, every edge its length square to the
  direction, signed by direction x normal. A developable face unrolls so without a map to solve.
- **The profile and the direction together** are one linear least squares, `q = C(u) + h D`: the control points of C and
  the vector D the unknowns, h the vertex's height along the last direction; D is eliminated from the banded system.
  The patch's small fairing is on C. Then each vertex's parameter is its foot, and it is solved again while the worst
  distance falls.
- **The net**: from one span, the spans holding a vertex past the tolerance halved, while there are fewer control points
  than rows of facets across the profile (RFC 0005, 5.3) and no more than half the vertices or 512. Past that it is
  refused as loose: a net as fine as the facets runs through any vertices, a cone's too.
- **The facets' normals** are held against the surface's at each facet's middle (30 degrees, the core's crease), those
  too low to tell left out.

The shapes a patch refuses are refused: several pieces, closed, all round, tangled. No draft past the tolerance is
kept, as a patch's is: there are no curves to mend it with.

## 5. The solid and its STEP

- `brep.rs`, `sectioned`: where an extrusion meets a plane across its direction (at a cosine of 0.1 or more), the edge is
  the profile's own stretch, each control point carried along the direction onto the plane: exact, with no more pieces
  than the profile. Edges along the direction are found as lines already. Every other edge is made as a patch's.
- `step.rs` writes the face as a `SURFACE_OF_LINEAR_EXTRUSION` of its profile, a `B_SPLINE_CURVE_WITH_KNOTS`. The reader,
  the measurer and the checks knew that surface before; as for any swept surface, its loops are counted as not judged.
- The report's group has `"type":"extrusion"` and its `surface` a `direction`; `types` has `"extrusion":N` when there are
  some.

## 6. Not in this round

- A profile closed all round (a tube): cut it with two seams.
- The direction given by hand, or taken from a neighbour's axis or normal.
- A sharp corner within one profile: a crease ends the region, as for a patch.
- A profile's curvature break (a line running into an arc) as a double knot: such a profile needs more knots there.
- An extrusion's own tolerance on the page: it takes the painting's, or keeps the region's.
- Reading an extrusion automatically.
