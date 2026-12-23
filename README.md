# untessellator-rs

Untessellator's geometry in Rust, as a command-line tool and a library. It loads an STL (or an OpenCTM file) and paints it into face
groups by the surfaces its facets lie on, each group on an analytic surface: plane, cylinder, cone, sphere or
torus. A group that no surface holds has no surface. It can also write the painted part as a STEP solid.

It is a port of the geometry in the [Untessellator studio](https://github.com/h0witzer/Untessellator)'s JavaScript,
without its learned models. The core needs only the standard library, and paints on the thread it is called on.

## Crates

A Cargo workspace of four crates:

| Crate | What it holds |
|---|---|
| `untessellator-core` (`crates/untessellator-core`) | The math only, no files, processes, clocks or environment: the regions, fitting, deviation, the validator, and the solid as a B-rep model (`brep::Brep`: vertices, edges on lines, circles and B-splines, faces on placed surfaces). It never panics on purpose: every failure is an error returned to the caller. Every loop can be stopped, and its memory is counted (`watch.rs`). Its feature: `steps` (the painting's decisions recorded for the web page's debugger). Builds for WebAssembly. It is mirrored as a module of another crate, so its modules reach each other with `super::`, never `crate::`. |
| `untessellator-export` (`crates/untessellator-export`) | The file formats: STL and OpenCTM in (`stl`, `ctm`: MG1, the lossless method, through the `openctm` crate); out the JSON report and GLB (`report`) and the solid as STEP AP214 (`step`); a STEP read back and measured (`step::read`, `step::measure`). Builds for WebAssembly. |
| `untessellator` (the root) | The command-line tools `untessellator` and `untessellator-validate`, and a library re-exporting the other two (`untessellator::paint`, `untessellator::step`, ...; `untessellator::export` is `untessellator_export::report`). |

A program that only paints and fits depends on `untessellator-core` alone:

```rust
let mesh = untessellator_core::mesh::Mesh::new(positions)?; // 9 numbers per triangle
let watch = untessellator_core::watch::Watch::none();       // or Watch::new(cancelled, progress)
let regions = untessellator_core::painting::surfaces(&mesh, &watch)?;
let painted = untessellator_core::painting::painted(&mesh, &regions, &watch)?;
let solid = untessellator_core::brep::build(&mesh, &painted)?; // and untessellator_export::step::write(&solid, name)
```

`untessellator_core::reconstruct(positions, triangles, tolerance)` does all of it for a mesh given as points and
triangles (`reconstruct_watched` with a watch).

## Use

```sh
cargo build --release
./target/release/untessellator testdata/SampleBracket.stl -o out
```

The input may also be an OpenCTM file (`.ctm`, the MG1 method: the same facets, compressed about tenfold;
`ctmconv part.stl part.ctm --method MG1 --level 9` makes one). It is told by its header.

This writes two files to `out/` (the web page, `web/`, shows a part painted):

| File | What it holds |
|---|---|
| `SampleBracket.glb` | The part as glTF binary, one coloured node per face group, named by type and number from 1 (`Cylinder 3`). Its `extras` hold the group id (from 0, as in the JSON) and type, and each corner carries `_LEVEL`, its deviation level. Any glTF viewer opens it. |
| `SampleBracket.json` | Every group's type, triangle count, area, surface, fit residual (`rms`) and deviation; the part's deviation summary (`deviation`: area shares `on`, `maybe`, `off`, `none`), outline (`outline`) and memory (`memory`: the ledger's peak, the quota and the share of it used, the peak per triangle). Of bodies painted apart (`--bodies`): each body (`bodies`: its triangles, its own `diagonal`, its `tolerance`, its bars, its groups' place and kinds, its own `deviation`) and each group's body (`body`). |

Options: `-o <dir>` (default: next to the input), `--tol <mm>`, `--memory <MB>`, `--solid`, `--allow-invalid`,
`--no-brep-check`, `--brep-check-budget <percent>`, `--from-surfaces`, `--bodies`, `--classic`, `-q`. Exit codes: 0
done, 1 failed, 2 bad arguments, 3 over the memory quota, 4 the STEP file no valid solid and not written (`--solid`
without `--allow-invalid`), 130 cancelled (the first Ctrl-C stops the painting, a second ends the program).

`--bodies` paints a solid of several bodies body by body (`pipeline::Options::bodies`; by default the mesh is
painted whole). The mesh's bodies are the ones the solid has (`brep::bodies`); each body's facets are painted as a
mesh of their own, so with tolerances read from its own size and bends, where the whole mesh has one tolerance, a
fraction of the whole part's diagonal, for a small body beside a large one too. The paintings are joined into one of
the whole mesh, the groups numbered body after body; every deviation is the body's own, × its own body's diagonal
and judged by its own body's tolerance (the report's and the summary's too: the part's worst is the worst of its
bodies'), and a line a body says what it was painted at and how it came out. A `--tol` given holds for every body,
up to the most a small one can take. With `--solid` each body's solid is built on its own as well
(`pipeline::solid`, `brep::build_apart`): of its own mesh, its vertices paired by its own size and its faces and
edges meeting within its own tolerance, as that body loaded alone is built; the solids are put together into the one
the file holds, whose stated tolerance is the widest of the bodies'. Where a body alone is refused (its facets no
solid by its own size's measure), the solid is built of the whole mesh as before, and a line says why. The report
names each group's body and lists the bodies, and the summary has a line a body for the painting and one for the
solid. The browser page (`web/`) paints this way always, and can paint one body anew at tolerances of its own, the
others kept. A mesh in one piece, of one body (a cavity is its body's), or no solid is painted whole.

`--tol` is how far a vertex may be from its surface for its group to be exact, *on its surface*: by default 1e-5 ×
the part's diagonal, at most 1e-2 ×; a smaller value is taken as the default (below it the fitters' own precision
decides). Raise it only for a part whose mesh you know is that coarse: groups within it join and count as on their
surface. A group is likely wrong past 1e-3 × the diagonal, or past twice the tolerance when that is more (from
5e-4 ×, for a scan or a very coarse mesh), so a doubtful band stays above it. A mesher leaves vertices a little off
a face along its seams, so each region has a tolerance of its own, set a little past the farthest corner of the
facets it was read on, up to 2.5 times this one, and its group is judged against that.

`--memory` stops the painting, with exit code 3, once the structures it counts hold more than that much (default
64 MB + 16 KB a triangle).

`--solid` also writes `<name>.step`, the part as a closed solid, and reports it as read back from that file; see
[Solid output](#solid-output). It checks the mesh first (`brep::check`) and refuses one that is no solid before
painting it, writing nothing. A STEP file that is no valid solid (see [Solid output](#solid-output): its verdict) is
not written: the report and the GLB are, the summary says why, and the run ends with an `error:` line naming the
reasons and exit code 4. `--allow-invalid` (with `--solid` only) writes it anyway, the reasons said as a `warning:`
line; with `-q` and `--no-brep-check` too its checks are not run at all, as before the gate (nothing is told). The
solid is checked as it is built (step 8, the B-rep check; see [Solid output](#solid-output)): faces the checks blame
are given up to facets and it is built again. `--no-brep-check` (with `--solid` only) builds it once, as before.
`--brep-check-budget <percent>` (with `--solid`, not with `--no-brep-check`; 0 to 100, default 15) is the share of the
mesh's area the check may give up; 0 judges the solid and gives nothing up.
`--from-surfaces` (with `--solid`; experimental, RFC 0006) builds the solid from the groups' surfaces alone
(`brep::build_from_surfaces`), with no B-rep check: the mesh is not checked as a solid first, so damage inside and
along faces (holes, facets given twice or turned over, T-junctions) need not stop it, and a refusal says where; it
adds the volumes (the facets' as given where the mesh is no solid) and the edges and corners away from the mesh past
their tolerance (`brep::away`).

The CLI and the web page paint by the NG pipeline (experimental): see [The NG pipeline](#the-ng-pipeline). `--classic`
(on the web page, the list beside Paint) paints by the classic one, which the CI gate and the tests run; `--passes`,
`--tol-rounds` and `--no-planes` are its alone, refused without it.

## The painting

The painter, in `crates/untessellator-core/src/`:

1. **The planes** (`plane_detection.rs`, PD): the planes among the facets, each a region.
2. **The seeding** (`painting.rs`). From the largest facet down, each facet no region holds yet seeds a patch round
   it, explored along the curve its facets show. Exploring is behind a trait (`painting::Explorer`), picked by
   `Settings::explorer`, so a walk can be swapped or called alone; the classic walk is `painting/explore_classic.rs`
   (`painting::Classic`); `painting::ExplorerNg` (`painting/explore_ng.rs`, RFC 0001) is the
   NG pipeline's, below. Each kind is fitted to it and grown as it doubles, and the simplest kind that still holds all of it at the last size any did becomes
   a region, its tolerance a little past the farthest corner of that patch, up to 2.5 times the mesh's.
3. **The passes.** The regions fill until none can go on; then each region overfills, its neighbours no larger than it
   are merged whole where one fit holds both (the simplest kind that does, unless a more complex one is 1.2 times
   closer), and facets are claimed past it where they fit it better or make the two more compact. The regions go to
   the painting as these passes leave them.

`painting::painted` then makes each region's connected pieces groups (`Group`, `Painted`); nothing is
joined or smoothed after the regions.

### The NG pipeline

`pipeline::Flow::Ng`, experimental: the same steps, but no tolerance game, and the regions read by one loop
(`painting::surfaces_ng`, `painting/loop_ng.rs`). First the facets are grouped by likeness
(`painting::likeness`, `painting/likeness_ng.rs`): those side by side more than 0.5 alike (`similarity.rs`) are of one
group, its value the average likeness of its facets side by side x their number / the roughness of its outline. Then
the facets are taken from the best group down, each group's in the classic seeding order, the most curved first; from
each no region has yet the NG walk explores, and what it wins is a region as it stands. No plane
detection, no passes: nothing is merged, claimed or fitted again after a walk, and no border is settled. The solid and the
measurement are the classic flow's. The same loop may start from facets painted already (`painting::surfaces_ng_over`,
the web page's Edit, Paint the rest): no seed is taken on them and no region it makes holds one.

A caller may give the NG flow barriers (`painting::Barriers`, `painting/barrier_ng.rs`; `pipeline::Options::barriers`,
`painting::ExplorerNg::barriers`): edges of the mesh, each as the two facets it lies between, that no walk steps
across, for borders it knows of where two surfaces meet smoothly and the facets show none. A barrier shuts its edges,
not the facets beside them: a walk goes round the end of one that stops short. The web page gives the seams drawn in
its Barriers state; the command line gives none, and the classic flow reads none.

No freeform surface is fitted. Progress,
stopping and the memory quota go through the watch.

`ci/region-check.sh` (not in the gate) scores the regions themselves against every gallery part's STEP faces
(`tests/gallery/regions.rs`): faces recalled, area partitioned right, noise and parameter errors, against
`ci/region/gallery-baseline.tsv`.

## Solid output

`untessellator --solid part.stl` writes `part.step` (AP214) beside the report: the painted part as a B-rep solid
(`untessellator-core`'s `brep.rs` builds the model, `untessellator-export`'s `step.rs` writes it), its uncertainty
the painting's tolerance.

The mesh is checked before it is painted (`brep::check`, which `reconstruct` and the command line run first): it
must be closed, every edge's facets must pair (bodies may touch along an edge or face to face), and each body must
enclose a volume. One that is not is refused, and the error counts what is wrong in it as given: open edges, edges
of more than two facets, edges two facets run the same way, and facets lying on another (a surface sheet stacked
on a solid's faces, say).

`brep::bodies` tells the mesh's separate bodies before any painting, each facet its own: for a solid, the bodies the
solid is built with, numbered alike (bodies touching along an edge or face to face apart, a cavity's facets with
their body's); for a mesh that is none, its pieces joined across edges, with the reason it is no solid.

- **Faces.** Every group on an analytic surface (plane, cylinder, cone, sphere, torus), doubtful or exact, becomes
  one face on that surface per connected piece. Facets with no trusted surface (unpainted, likely wrong) stay
  planar facets.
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
- **Facet vertices merged.** Each vertex of a facet face is a vertex of the solid, and a fine mesh has edges shorter
  than the solid's tolerance, which a reader takes as one vertex. Once laid out, two vertices of facet faces within
  the tolerance (by the numbers the file writes) are merged. The vertices that stay (centres) are chosen first: those
  that may not go (faces on more than one surface round them, or a centre of a round before), then the borders'
  vertices, then the free ones, each a centre unless one lies within the tolerance of it among what it reaches
  through vertices within the tolerance (along its border, for a border's vertex); every other vertex goes into its
  nearest centre so reached and nothing else, nearest first, in passes until one merges none, when the two are the
  ends of one edge or the apexes of the two facets either side of one. So no centre moves, every vertex ends within
  the tolerance of where it was, and no two centres free to go lie within the tolerance. The one that goes has only
  facet faces round it, in one fan; the centre stays where it is (on its curves, if it is a corner of a face on a
  surface); the two facets between them go. A merge that would fold facets onto each other (the link condition),
  turn one over or leave it flat is not made, and its vertex stays where it is. The faces are laid out again after each round of merges
  (which may demote a face, and so on). A mesh facet merged away lies in the face of one beside it, its own
  demoted face's where it has one. A vertex on the border of one face on a surface, facet faces round it otherwise,
  goes along that border into its centre the same way, the face keeping its surface and at least a facet, and
  not pinched or split there (it meets other faces round the vertex that stays across as many edges as before).
  Should the merged facets give a solid that is refused, the solid is built from the facets as they were.
- **Topology.**
  - The mesh's vertices are welded (to 1e-6 of the diagonal).
  - A sliver, a facet whose middle vertex lies on its long edge (an STL's way of filling a T-junction), is dropped,
    and the single facet across that edge is split at the vertex.
  - Each body is turned outward. A mesh with holes or unfilled T-junctions, facets wound inconsistently or
    overlapping along an edge, no facets with area, or a body enclosing no volume is refused.
  - Bodies that touch, along an edge or face to face, are paired apart round each edge they share: each facet goes
    with the next one running the other way through its material, and two facets within the tolerance of one angle
    lie on each other. So each body is its own solid, and each face is one body's (bodies touching at a vertex
    share it).
- **Seams.** A face that winds round its closed surface (a band round a cylinder, cone, sphere or torus between two
  loops that each go once round its axis or its tube, a cap round a sphere's pole or a cone's apex) is written with a
  seam, as STEP's writers give one and its readers expect: one edge along the surface's closing direction (a ruling, an
  arc of a meridian or of a parallel) used once each way in the face's one loop, between vertices of its loops on the
  same closing line (a vertex a hair off it seated on it), else from one to where that line crosses the other (that
  loop's single circle started there, or its edge split there), or to a new vertex at the pole; never along (or a hair
  beside) an edge of a loop that runs along the closing direction. A sphere's face whose circles go round another line
  through its centre than its frame's axis is written on its sphere turned to that line, seamed about it. The seams are
  the file's: the model has none. A face whose loops wind otherwise (a cap round a spindle torus's apex among them:
  readers follow a seam to it only from some vertices), or where no closing line is clear of its other loops, is written
  with its loops alone and counted.

The STEP written is then read back from its text (`step::read`) and measured (`step::measure`), and the solid
reported as the file holds it: its bodies and voids, whether each is closed (every edge used once each way in its
shell), its faces by kind, its volume, and, a line each, any vertex off its edge's ends or edge off its faces'
surfaces past the file's tolerance, or a volume that could not be measured.

```
$ untessellator testdata/countersunk-plate.stl --solid
solid: 1 body, 5 faces on surfaces and 0 facets, 5 edges (0 lines, 5 circles, 0 B-splines); in the file 3 seams, on faces winding round their surface
read back: 1 body, closed, 5 faces (1 cone, 2 cylinder, 2 plane), volume 11795.633 mm3
checks: valid (tolerance 5.7e-4 mm)
  the vertex farthest from a surface that meets at it: #31 at (19.9572, 1.3081, 10.0000), 2.217e-7 mm off face #104
```

A closed body may still be no solid, so the model read back is then checked (`step::check`) for what a solid
modeller refuses a file for or has to mend, by the file's own tolerance and as the file is written. `checks:` gives
the verdict, valid or how many defects of how many kinds, then a line a kind with its count and its largest: the
record's number, its surface, a point and a size in millimetres. The kinds (`step::DefectKind`):

| Kind | What it is |
|---|---|
| `edge-use` | an edge not used once each way in its shell |
| `edge-doubled` | two edge records on one curve between the same vertices, whose faces do not pair off round it |
| `loop-direction` | a loop running against its face (the face on its right), on any surface |
| `loop-open` | a loop winding round its surface with no partner winding back |
| `loop-on-pole` | a loop passing a cone's apex or a sphere's pole within the tolerance, not through it, and turning there |
| `corner-off`, `corner-open` | a vertex off a surface that meets at it; surfaces at a vertex with no common point |
| `edge-off` | an edge off the surface of a face it bounds |
| `gap-past-edge` | a gap at an edge's end or along it too large for the edge's length |
| `vertices-coincide` | two vertices within the tolerance of each other |
| `cone-apex` | a cone's face on both sides of its apex, or on the side its placement does not name |
| `edge-turns-back` | an edge whose curve turns back on itself |
| `faces-cross` | two faces that share no edge pass through each other by more than the tolerance |

Noted, and no reason to call the file invalid: `faces-touch` (such faces meeting within the tolerance), `unseamed`
(a face winding round its surface without a seam), `loop-thin` (a loop narrower than the tolerance), `tangent-edge`
(an edge along which its two faces stay tangent) and `bodies-cross` (in a file of several bodies, a face of one
passing through a face of another by more than the tolerance, clear of that face's outline: the two solids, each
sound, hold some of the same space; bodies that touch, or one filling a hole of another, do not). Two lines more
where they apply: the bodies and voids read back against those built, where they differ, and at how many of the
places where faces pass through each other the mesh passes through itself (`step::mesh_crosses`). `step::check_at`
judges by another tolerance (1e-7 mm: what a modeller that holds the file to its own exactness finds before it mends
anything).

The verdict (`step::judge`, the command line's and the web page's both) holds the file back when it is no valid
solid: it does not read back, or reads back with no body; a body is not closed; a vertex or an edge lies off its
curve or face past the file's tolerance; the writer had to leave part of the solid out (`step::Omitted`); or the
checks find a defect that fails a solid. Each is a line: the command line's `error:` (exit code 4, the file not
written) or, with `--allow-invalid`, its `warning:`; the page asks before downloading. Faces demoted to facets, the
kinds only noted, a volume not measured and loops not judged are said as before and hold nothing back:

```
$ untessellator testdata/obj_1_Galaxy_Watch_Stand.step.stl --solid -q -o out
error: out/obj_1_Galaxy_Watch_Stand.step.step not written: the checks find 34 defects of 5 kinds; --allow-invalid writes it anyway
```

What a file's failing defects are laid at (`step::blame`): the writer maps each face, edge and vertex record of the
file to the solid's faces (`step::write_mapped`, `step::Records`: a face's record its face, an edge's the faces
either side, a vertex's the faces round it, seams' records too), and each failing defect is blamed on the faces on
surfaces it names as faces, else on those at the edges and vertices it names (`brep::Blame::at`); where it names
facet faces alone, on the faces on surfaces beside them (`near`). The other reasons a file is held back name no
record and are blamed on nothing.

The B-rep check (`pipeline::solid_checked`, step 8; the command line's default with `--solid`, `--no-brep-check`
leaves it out; the web page's solid is checked too) builds the solid, judges it as its STEP file reads back, and gives up
the faces the failing defects are blamed on, round by round (8.1, 8.2, ...), inside the builder
(`brep::build_checked`: the welded facets, the candidates and the merges are the build's own). The judge is the
caller's (`brep::Check`: a `&Brep` to its blames and a line; `step::StepJudge` writes, reads back, checks and
blames, and keeps the first and the last round's file and verdict, so the solid returned is not written or checked
again). Each round gives up, for each blame, the weakest face left on a surface among those at the defect (doubtful
first, then the least mesh area: facets count the tessellation, not the face), else among those near it, passing
over a blame at a face the round gives up already; a demotion's reason is the defect's kind
(`brep::Reason::Check`), its place the defect's. It ends when the file is valid, when nothing is left to give up (nothing
blamed, as for a file not read back or not closed, or no blamed face left on a surface), when a round is refused, when the watch stops it, or at the budget: the mesh area the check gives
up stays within `brep::CHECK_BUDGET` (15%; `--brep-check-budget <percent>`) of the mesh's (each body's, built apart), and a give-up that would pass
it is not made. All or nothing: unless it ends with the file valid, the solid is the one first built, none of the
check's give-ups kept (`brep::Checked::kept`), byte for byte what `--no-brep-check` gives; bodies built apart are
all repaired or all built again unchecked. The solid's line names the faces given up by the check apart from the
builder's own, with their share of the area, or what the check gave up and went back on ("nothing kept"):

```
step 8.1 round (0.54 s): the checks find 34 defects of 5 kinds; 34 defects blamed; 13 faces given up
step 8.2 round (0.54 s): the checks find 13 defects of 3 kinds; 13 defects blamed; 6 faces given up
step 8.3 round (0.55 s): the checks find 6 defects of 2 kinds; 6 defects blamed; 4 faces given up
step 8.4 round (0.58 s): the checks find 2 defects of 1 kind; 2 defects blamed; 1 faces given up
step 8.5 round (0.59 s): the checks find 2 defects of 1 kind; 2 defects blamed; 1 faces given up
step 8.6 round (0.60 s): the checks find 2 defects of 1 kind; 2 defects blamed; no face blamed is left to give up; nothing kept
step 8 B-rep check (3.42 s): 6 rounds, 25 faces given up by the check (12.64% of the area): no face blamed is left to give up; nothing kept, the solid as first built
```

The volume and areas come without tessellating: each face's share of the volume is a third of ∬ p·n dA, taken
with its area round its loops by its surface's own formula (the vector area ½∮ p × dp for any surface; distance
times area for a plane; the apex, the axis or the centre for a cone, cylinder or sphere; the torus's own; B-spline,
revolved and extruded surfaces integrated in their parameters, their loops placed there to the tolerance). A face
that cannot be measured leaves its body's volume unknown, with the reason, never a guess. The reader takes the
whole boundary of AP203/AP214/AP242 solids (manifold solids and solids with voids, sheet bodies said to be so,
assembly placements, length and angle units); records it does not use are counted by type.

Of the gallery parts painted wholly on their surfaces, all but five become closed solids with as many bodies as
their STEP (December 2026). The five are refused as not manifold:
- in four, the STEP's own bodies overlap, touch face to face, or include an open sheet body;
- in the fifth, the mesh of a single body is itself defective.

The gears of the extended set, whose involute flanks no primitive holds, keep those flanks as facets. *Closed* is
read from the file's topology: no kernel checks that faces do not cross one another or that the solid is
manifold in space.

`ci/compare-solids.sh [id...]` checks the solids against the gallery's original STEP, from the two STEP texts and
the mesh alone (`tests/gallery/solids.rs`, no CAD kernel):
- Each part is painted as `untessellator --classic --solid` paints it, with its hints; its solid is written, read
  back and measured, and the original read and measured beside it.
- Each original body is paired with the rebuilt body nearest it (box and volume); faces are counted by kind.
- Each mesh facet has its original face (the gallery's labels) and its face in ours (its group's surface, or its
  own plane where it stayed a facet). Its corners and centre, moved onto one surface, are measured against the
  other, both ways: the largest distance, the mean, and the area of facets beyond the tolerance. Facets whose
  original face is on a B-spline, revolved or extruded surface are left out and counted.
- Each edge's sampled points, where the facets about them lie on two faces of the other solid, are measured
  against those two faces' surfaces, both ways (`edge_mm`, `orig_edge_mm`; reported, not judged).

A part passes when its STEP is written with as many bodies as the original, all closed, within the tolerance both
ways (default the larger of 1 µm and 1e-4 × the diagonal), and each body's volume the original's within the
tolerance times its area. A part with nothing to measure against (its original a triangle mesh, or no facet on a
surface of the original's) is skipped with the reason. There is no "material only in one": that needs a boolean
of the two solids. Nor does a distance taken at the mesh's points see a face trimmed differently or faces crossing
in space; `damaged_solids_fail` checks that a moved face, a changed radius, a face or body left out, a hole filled
and a cone made a cylinder each fail. The script writes
`out/solid-compare-local.tsv` (`--tsv FILE`) and exits 1 on any failure. Options: `-j N` parts at once (default
half the cores), `--tol MM`, and `--keep DIR` to keep each part's STEP files. It is a report, not part of the gate.

## Validator

`untessellator-validate [-q] [--tol <mm>] <input.stl>...` paints each part and lists what is
wrong besides deviation (`validate.rs`). It exits 1 when any part has a bug or a file cannot be read (it stops
there), and 2 on a usage error.

- **Bugs**, where the painting contradicts itself: a facet's owner and its group disagree, or a facet is in two
  groups.
- **Warnings**, probably not what a CAD model has:
  - unpainted facets;
  - a group in pieces;
  - a group of 8 facets or fewer;
  - a single facet on a curved surface or none;
  - two touching groups one surface holds exactly;
  - a group likely wrong (past 1e-3 of the diagonal, or twice the tolerance when that is more).

The tests fail on any bug: `tests/validate.rs`, `tests/regression.rs` on every test part and gear, and the gallery.

## Deviation

`measurements.rs` ports the studio's deviation views (`studio.js` `measureTriangle`, `deviationBand`). Every corner's
distance from its group's surface is divided by the part's diagonal, so parts of any size compare.

- **Per corner:** log10 of that distance, the heat map's level (one colour stop per decade from 1e-7).
- **Per group:** max, RMS, 95th percentile and mean over its distinct vertices, and a verdict from its farthest one
  against its tolerance (the mesh's, or its region's widened one):
  - *on its surface* (`on` in the JSON) up to that tolerance;
  - *doubtful* (`maybe`) up to 1e-3 of the diagonal, or twice the tolerance when that is more;
  - *likely wrong* (`off`) past that (the export check's bars);
  - *no surface* (`none`) for a group with no surface.
- **Per part:** the area share in each verdict, the worst corner, and the area-weighted RMS.

## What is ported

In `crates/untessellator-core/src/` unless said:

A file may have a shortcut name, in bold after it, to refer to it by (in issues, commits, conversation):
**PD** is `plane_detection.rs`, the plane detection.

| Rust | From (Untessellator `js/`) |
|---|---|
| `stl.rs` (untessellator-export): binary and ASCII STL loading | |
| `geom.rs`: vectors, small linear solves, a direction square to another | `meshCore.js`, `gaussMap.js` |
| `mesh.rs`: welding (`welded`), edge pairing, dihedral adjacency, facet curvature, the tolerance | `meshCore.js`, `bodies.js` (`pairEdges`), `curvature.js` |
| `surface.rs`: the analytic surfaces: distance, normal, type | `regionGrow.js` (`surfaceEval`) |
| `fit.rs`: the five fitters, Levenberg–Marquardt refinement with Cauchy weights, start selection, the simplest-first classifier, a cache of fits by facet set | `gaussMap.js` |
| `measurements.rs`: corner levels, group verdicts, facet angles and distances, outlines (perimeter, turning) | `studio/studio.js` |
| `pipeline.rs`: the flow from a mesh to its measured painting, every step in order (`untessellate`): the tolerances, the tolerance game, the solid check, the regions (the painter's stages, numbered on in `painting.rs`), the painting, the measurement; each step told to the watch with what it did, timed by the caller's clock (`Watch::with_clock`) | (not in the studio) |
| `borders.rs` (experimental, no flow uses it): the borders a mesh shows, read from the mesh alone before any painting: chains of edges each the other's straightest continuation (turning `TURN_MOST` at most), cut into runs where the bend crosses the walk's crease limit (`painting::BEND_MAX`); a run bending past it is a crease, one under it inside a face, tangent join or undecided by its bend across and the bend each side shows beyond it, agreeing within the mesh's rounding and the run's own scatter | (not in the studio) |
| `plane_detection.rs` (**PD**): the planes among a region's facets, found by the facets alone (the regions' stage 4.1), reading the likeness of two facets side by side (`similarity.rs`); `plane_examples.rs` their test patches | (not in the studio) |
| `similarity.rs`: how alike two facets side by side are (`score`), how far they bend apart and how near parallel their sides are | (not in the studio; the viewer's Similar game) |
| `painting.rs`: the painter: the regions, and the painting made of them (`Group`, `Painted`) | (not in the studio) |
| `watch.rs`: stopping, progress and the memory ledger | (not in the studio) |
| `hashing.rs`: the hash maps and sets on a fixed hasher made for the core's keys (std's default one is barred by `clippy.toml`) | (not in the studio) |
| `report.rs` (untessellator-export): the GLB and the JSON report | `studio/` (the viewer) |
| `validate.rs`: bugs and warnings besides deviation (`untessellator-validate`) | (not in the studio) |
| `nurbs.rs`: a B-spline surface (`Nurbs`: clamped, non-rational): its points and derivatives, the nearest point (hence distance and normal), its lines and grid to draw; the B-spline basis | (not in the studio; see RFC 0005) |
| `patch.rs`: a patch painted by hand: the space a seam or crease closes (`space`), and one B-spline surface fitted to its facets within the tolerance (`fit`: mean-value parameters, least squares, spans halved) | (not in the studio; see RFC 0005) |
| `brep.rs`: the painted part as a B-rep solid (`--solid`) | (not in the studio) |
| `brep/surfaces.rs`, `brep/contacts.rs`: the solid from the groups' surfaces alone, the mesh read as each face's border points (`--from-surfaces`); `brep/away.rs`: how far a solid's edges and corners run from the mesh | (not in the studio; see RFC 0006) |
| `step.rs` (untessellator-export): the solid as STEP AP214 | (not in the studio) |
| `step/read.rs`, `step/measure.rs` (untessellator-export): a STEP read, and measured from its faces | (not in the studio) |
| `src/main.rs`, `src/bin/validate.rs` (untessellator, the root): the two command-line tools | |

## Differences from the studio

- **No learned models, no seed fills.** The studio's auto-paint loop and its models are not ported: the facets are
  painted by the surfaces they lie on instead (see [The painting](#the-painting)).
- **Short, smooth outlines.** Groups should have outlines as short and smooth as their tolerance allows, and that
  outranks deviation under a micrometre.
  - `measurements.rs` measures both: the *perimeter* (the length of the boundary between groups, each edge once) and the
    *turns* (its total turning, in turns: a circular edge is 1; corners where three groups meet don't count).
  - The report has them as `outline`, the CLI prints them, and every baseline has them as `perimeter` and `turns`
    (lower is better), with the true faces' `*_truth` as the target.
  - The regions' passes keep them short: merges and claims while the outlines get shorter (no separate smoothing
    pass).
- **Stopping and memory.** A caller can stop the core at any moment through its `watch::Watch`.
  - No loop runs more than 1000 iterations without asking the watch, so `Error::Cancelled` comes back within
    milliseconds.
  - Every array that grows with the input is counted in a ledger as it fills, from lengths, so the count is the same
    on every machine. Past the quota the run stops with `Error::OverQuota`.
  - The watch is told each stage's progress.
- **Threads.** The core starts none and builds no pool: it paints on the thread it is called on, so its answers
  never depend on a machine's cores, and it runs as is where no thread can start (WebAssembly). A program may paint
  several parts at once, each on a thread of its own, as the tests do.

## To do

- **Separate plane and curve tolerances.** One tolerance (1e-5 × the diagonal, or `--tol`) serves every kind, but
  a mesher puts a plane's vertices on it exactly (residuals of 0 to a few µm), while a curved face's lie on it only
  as well as its source allows.
  - Estimate a plane tolerance and a curve tolerance from the mesh: the big planes' residuals, and the
    confident curved regions'. Keep each between a float floor and today's tolerance as a ceiling.
  - Use each for its kind everywhere a tolerance is used: growing, holding, the passes' merges and
    claims, and each group's verdict. Report both, and keep `--tol` and the `tol=` hints as the ceiling.
  - A plane with a wider tolerance of its own would then no longer reach a seam facet that lies on the cylinder beside it.
- **Set the memory quota from measurements.** `watch::default_quota` (and the CLI's `--memory` default) is still a
  placeholder, 64 MB + 16 KB a triangle.
  - Measure the ledger's peak per triangle (`memory.perTriangle` in each report) on every test, extended and
    gallery part with no quota, leaving out the hint-skipped parts.
  - Set the base and per-triangle constants with a margin above the largest, and update the usage text with them.
- **Bound the regions' work on large gears.** Seven gears of the extended set are skipped as too slow for the painting
  (`ci/hints.tsv`).

## CI

`ci/check.sh` is the gate. The parts are in three groups by size (`tests/common/groups.rs`): small up to 20,000
triangles, medium up to 100,000, large above. It runs the groups asked for, small first, and stops at the first
failing step:

```sh
ci/check.sh                         # the small parts: while working, and what a CI runner runs
ci/check.sh --group small,medium    # before every commit
ci/check.sh --group all             # before every push and release
ci/check.sh --group medium          # one group alone (any list of small, medium, large; all)
ci/check.sh --quick                 # without the CLI end to end (while iterating)
ci/check.sh --freeform              # also the gallery and private parts with freeform STEP faces (left out by default)
ci/check.sh --group all --update    # regenerate the baselines of the groups run (intended changes only)
GALLERY_ONLY=00005663,p-00000378 ci/check.sh   # some gallery and private parts, after a build, nothing else
```

Before the groups, once, it checks:
1. The test data against its checksums.
2. Formatting.
3. A build with warnings as errors.
4. The library built for WebAssembly (`wasm32-unknown-unknown`, `wasm32-wasip1`: `rustup target add` them), with
   SampleBracket painted under Node's WASI exactly as natively (`examples/paint_summary.rs`).
5. No panics in `untessellator-core` (its lints and an `assert` scan), and clippy with every warning an error.
6. The unit tests.

Then, for each group, every set's parts of that group:
1. The labelled test parts against their truth (`tests/truth.rs`).
2. The test parts against `ci/baseline.tsv` (`tests/regression.rs`): every part's group counts, deviation, outline
   and truth scores; anything worse or any changed count fails.
3. The CLI on the test parts, with what it writes checked.
4. The extended set, the gallery and the private set, below.

On your own machine every part's work is checked too (`tests/common/work.rs`), never its time:
- The work is the user-space instructions of the thread a part paints on (a hardware counter on that thread), so
  other work on the machine, other gates included, does not count.
- A set more than 1.02 times its reference's total, or a part more than twice its own, fails. The reference is the
  record of the nearest ancestor commit, cached outside the clone (`~/.cache/untessellator/work`, `ci/work.sh`) and
  shared by every clone with the same content; a passing run records itself. A watchdog stops a part that hangs, and
  `ci/guard.sh` a step that does: neither fires from load.

`.github/workflows/ci.yml` runs the same script (the small parts) with no work check (`UNTESSELLATOR_WORK=off`; any
runner with `CI` set skips it too): there the budgets are CPU seconds and the watchdog watches the CPU clock.

Outside the gate:
- `ci/region-check.sh`: the regions against the gallery's STEP faces.
- `ci/equivalence.sh <commit>`: a change meant to change no output, checked. It paints every part as built from
  that commit and from the working tree, and compares the files and the CPU each took (with `--solid` in
  `EQUIV_FLAGS`, `--allow-invalid` to a build that knows it, so that both write every STEP file).
- `ci/step-import.py [part...] [--gallery]`: the STEP of `untessellator --solid --allow-invalid` imported into SolidCraft
  (`solidcraft-cli`, needs it installed): each part's import warnings (by kind), bodies, volume and import time
  (wall and CPU seconds, each import with a cache of its own), in `import.tsv`; `--against <import.tsv>` lists the
  parts that moved since an earlier run, and those whose import took over twice the CPU and over 10 s more.
- `ci/perf.sh <commit> [<commit>]`: two builds compared by the work they do, since CPU time does not reproduce on a
  shared machine. The same parts, each run once per build under `perf stat` (classic and NG flow); user-space
  instructions are the measure, against a noise floor from the base run twice, cycles and CPU time secondary signals.
  Runs are kept per binary in the shared cache (`~/.cache/untessellator/perf`: counts only, the newest 8 binaries),
  so a base measured before is reused, from any clone. On request: the gate checks work by itself. `--record <parts>` gives a per-function split. Instructions are not time, counts compare only on one
  toolchain and CPU, and nothing is split by stage. Needs hardware counters (`perf`); without them it says so and
  exits 0.

`AGENTS.md` has the rules, including when a baseline may be regenerated.

## Per-part hints

`ci/hints.tsv` gives a test part, gear or gallery part hints (`tests/common/hints.rs`): `skip`, or `tol=<mm>` to
paint it with that tolerance, as `--tol` does. Each line says why.
- **Two gallery parts carry a tolerance:**
  - 00005511_003, at 1.6e-5 of its diagonal: 30 facets on no face of its STEP, 0.46 µm off its r = 0.5 cylinder.
  - 00008046_007: its STEP is itself a triangle mesh.
- **Skipped:**
  - gallery parts whose STEP has freeform faces, or whose mesh is too coarse to paint automatically;
  - the Galaxy watch stand, whose ruled and other freeform faces are no longer fitted;
  - eight gears: seven too slow for the painting for now, and the worm gear, whose helical flanks are patches.

## The gallery, the private set and the extended set

`gallery/` is the [Untessellator Gallery](https://github.com/h0witzer/Untessellator-Gallery) as a git submodule:
313 CAD parts (ABC dataset parts meshed by Onshape, plus hand-painted ones), each with its input STL and original
STEP. They are the 185 the studio matched (172 one-shot, 13 painted by hand) and the 128 one-shot parts it missed
("not matched yet": their STL beside the zip, not in it). 26 are skipped by their hints.

Of the 287 painted, 265 are painted face for face: all 185 matched ones, and 80 of the 102 misses, finding 99.7% of
their faces whole.

`ci/check.sh` fetches the gallery if needed, extracts the parts to `target/gallery/`, and runs `tests/gallery/`
on each group's parts whose STEP faces are all analytic (a part with a B-spline or other freeform face runs only
with `--freeform`), every part on its own core (and at most 4 million triangles at once, `GALLERY_TRIANGLES`).
The same test scores the private collection's annotated parts (`stls_collection_private/annotated/`, 236 CAD parts
from public Onshape documents, each `input.ctm` and `original.step.zst`) where it is checked out, against
`ci/private-baseline.tsv`:

- **The truth** comes from the original STEP (`tests/gallery/step.rs` reads its faces' analytic surfaces).
  - A triangle belongs to the face whose surface holds all three of its corners, within 1e-5 of the diagonal.
  - Faces on one surface are told apart by connectivity; any the mesh joins are scored as one (`merged`).
  - A part whose STEP is itself a triangle mesh, or has no faces, has no design faces to score against: it is not
    annotated, and is reviewed on its deviation alone.
- **The scores** are those of `tests/truth.rs`: the clean and typed area shares, and the faces found whole. `counts`
  is 1 when the groups are the original's faces exactly, by number and type: the gallery's own second criterion.
- **Deviation** is in the baseline too, as for the test parts: worst and RMS (× the diagonal; worse past twice
  the baseline's, above 1e-7) and the area shares on the surface, doubtful, likely wrong and with no surface. Any
  doubtful, likely-wrong or surfaceless area where the baseline had none fails.
- **The gate** compares every part with its set's baseline (`ci/gallery-baseline.tsv`, `ci/private-baseline.tsv`)
  and fails on anything worse. Each run's table is written to `target/gallery-report.tsv` and
  `target/private-report.tsv`.
- **To review**: each run ends with the parts worth looking at, worst first: those not painted face for face, or
  with any area doubtful, likely wrong or with no surface. A part painted face for face and on its surfaces is
  never listed, however coarse its mesh and however near the tolerance its vertices. Parts the user has accepted
  as painted (`ci/reviewed.tsv`) are left off the list, and their baseline rows are still checked.
- **Order and time**: in each group the extended set runs first, then the gallery, then the private set; parts run
  fewest instructions first and each part's regressions are printed when it is done. Their work is checked like the
  test parts'.
- **The extended set** is meshes with no CAD to compare with. The ignored test `extended_against_the_baseline` in
  `tests/regression.rs` measures them like SampleBracket (counts, deviation, area on the surfaces, outline) against
  `ci/extended-baseline.tsv`, with the regression test's rules. Its parts:
  - `stls_collection/unannotated/`: 17 gears from Thingiverse, up to 151k triangles, many with involute flanks (no
    surface: no freeform is fitted). 9 of them are measured; the hints skip the others. They are in the
    [untessellator-rs_stls_collection](https://github.com/romanjumper/untessellator-rs_stls_collection) repository,
    a git submodule that `ci/check.sh` fetches like the gallery (see its README for sources and licenses).
  - `stls_collection_private/`, optional and private: meshes shared without a license to publish them, named
    `private/<set>/<stem>` in the baseline. `ci/check.sh` fetches it when it can and otherwise skips its parts,
    as does a clone without access to it (`git clone --recursive` leaves it out: `update = none`).

## Tests

```sh
cargo test --release -- --nocapture
```

- `tests/fits.rs`: each fitter on an exact tessellation of its own primitive, posed off the axes. It checks the
  parameters come back and that the classifier names the type.
- `tests/explore/`: exploring (`painting::Explorer`) on meshes made, not stored, by `tests/explore/shapes.rs`:
  primitives, profiles of lines and arcs revolved or extruded into faces labelled per facet, and the same with noise,
  split edges, flipped diagonals or shuffled facets. A fault found stays as an ignored test naming it.
- `tests/validate.rs`: a clean part has no bugs, and a facet in two groups is one.
- `tests/brep.rs`: the solids.
  - The exact test parts (tangent-fillet, ball-seat, cone-sweep, countersunk-plate, SampleBracket) become solids of
    one face per group on its surface, every edge a line or a circle.
  - Bodies touching along an edge come apart whichever way their facets face.
  - A sliver filling a T-junction is absorbed.
  - An open mesh (strip-fillet-A), a mesh with no area and one with no volume are refused.
  - Each STEP written reads back (`step::read`, `step::measure`) to the same vertices, edges, faces, loops and
    shells, closed, every face kept, no edge off its faces or its vertices, its volume the mesh's within 0.5% (the
    hollow cube one body with a void and volume 26, the whole sphere and torus their exact volumes).
- `tests/watch.rs`: a watched run is the unwatched one exactly; told to stop at any ask, it returns `Cancelled`
  without panicking, within 250 ms; its progress never goes backwards.
- `tests/memory.rs`: the memory ledger stops the painting under any quota below its peak,
  and follows what a counting allocator sees.
- `tests/truth.rs`: the painting on the labelled meshes in `testdata/` (`*.truth.json` gives every triangle's true face
  and each face's type). Every face must be found whole, with the right type.
- `tests/regression.rs`: every test part's numbers against `ci/baseline.tsv` and its work against its reference,
  and the report and GLB well formed (the gate's last group).

In the tables below, deviation is × the diagonal, and *on* is the share of the area whose group is on its surface.

| Part | Faces | Groups | Clean | Worst dev. | RMS dev. | On |
|---|---|---|---|---|---|---|
| tangent-fillet | 4 | 4 | 100% | 2.5e-8 | 6.0e-9 | 100% |
| ball-seat | 3 | 3 | 100% | 2.0e-8 | 7.8e-9 | 100% |
| cone-sweep | 10 | 10 | 100% | 1.6e-8 | 4.3e-9 | 100% |
| countersunk-plate | 5 | 5 | 100% | 1.5e-8 | 4.2e-9 | 100% |
| strip-fillet-A (synthetic) | 3 | 3 | 100% | 1.3e-8 | 3.7e-9 | 100% |
| strip-fillet-C (synthetic) | 3 | 3 | 100% | 1.2e-8 | 3.1e-9 | 100% |

`testdata/` also holds two parts without labels. The Galaxy watch stand, with ruled and other freeform faces that
are no longer fitted, is skipped (`ci/hints.tsv`). SampleBracket:

| Part | Triangles | Groups | Worst dev. | RMS dev. | On | Doubtful | No surface |
|---|---|---|---|---|---|---|---|
| SampleBracket | 1,500 | 24 | 5.7e-8 | 5.0e-9 | 100% | 0% | 0% |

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
