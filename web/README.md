# Untessellator in the browser

A page of its own that paints a mesh with the core crate built for WebAssembly: open an STL (or OpenCTM) file (or the
sample bracket from the start screen) and it is painted at once, with the tolerances in the fields (empty: read from the
mesh, as the command line does); then look at the result coloured by group, type, deviation or face distance, and at
the fitted surfaces of the groups chosen.

    web/build.sh                          # builds web/wasm into web/pkg/untessellator_web.wasm
    python3 -m http.server -d web 8080    # then open http://localhost:8080

While working on the page, `web/dev.sh [port]` (default 8080) serves it and reloads the open page by itself on every
change: at once for the page's own files, after a quick rebuild of the module (`build.sh --dev`: no wasm-opt) for the
Rust (`crates/`, `web/wasm/`). A build that fails is shown in the terminal and the page is left as it was.

It must be served over HTTP: a worker and its module do not load from `file://`. build.sh fetches three.js (0.160)
once into `web/vendor/`, so the page loads nothing from elsewhere.

- `wasm/`: the `untessellator-web` crate (a workspace of its own), the core and export crates' painting behind a few
  functions exported by name with plain numbers, so the page needs no glue: `input(len)` (where to write the file),
  `paint(tol, face, flow)` (mm; 0: auto; `flow` the pipeline, below), and each output's pointer and length (`glb_*`,
  `report_*`, `info_*`). The steps
  are the command line's: the tolerances from the mesh's bends, the tolerance game, the painting, the measurements,
  the report (JSON) and the painted mesh (glTF binary, with each corner's deviation and face distances). A painting
  that succeeded is kept (its mesh and groups) for `solid()`: the solid built from it as the command line's `--solid`
  builds it, its STEP text in `step_*` and the info (the solid's counts, the read-back summary); the STEP's name goes in
  through `input(len)`. Nothing is painted again for it.
- `worker.js`: runs the module off the page's thread, a fresh instance each painting; Cancel ends the worker. The
  worker that painted is kept, idle, while its painting is shown, for the painting's solid (on the page's own thread
  when no worker could start). So the module's memory of the last painting (the mesh and its groups) stays allocated
  until the next painting or file: the price of not painting again for the solid.
  While it paints, the module tells the page what it is doing (`env.tell`: each step as it begins and ends, how far
  a counted stage is), and the page shows the running step and the steps done, each with its time.
- `index.html`, `app.js`, `style.css`: the page: a bar on top (the name, the build its tooltip; Open, the tolerances,
  the pipeline (NG by default, or Classic), one button that reads Paint, Repaint when the fields differ from the painting
  shown, Paint + debug in debug mode, or Cancel while it runs; STEP, the painting shown as a STEP solid, AP214, built on the
  first click and downloaded, again at once on the next, its summary in the status and in Details; the theme), the status on a strip of its own under it, the
  side panel docked on the left (the view's name, its colour key, the group picked, the result, then Details: the
  tolerances used, outline, borders, neighbours, the steps) and the preview in the rest, with a bar over it. Before any
  file, a start card (Open, or the sample bracket, `pkg/SampleBracket.stl`: copied from `testdata/` by `build.sh`,
  inside the one-file page). A repaint keeps the camera and the group picked (picked again along the ray it was clicked
  on). A light and a dark theme (the system's, until one is chosen).
  - **Colour by** (the bar): Plain, Group, Type, Deviation, Face distance: one choice, kept across repaints and shared by
    the painting, Manual and the debugger; greyed in the experiments that have colours of their own.
  - **View** (the bar): Edges; Points, each region's sparse cloud (`cloud.rs`, from `clouds_ptr`/`clouds_len`),
    coloured by region.
  - **Surfaces** (the bar, the painting's view only): a selection state of its own with a dashboard on the right of the
    preview. While it is on, a click adds a group to those chosen or takes it out (the group picked for its details
    is apart); each one's whole fitted surface is drawn half transparent over any colouring, and for each two the curve
    their surfaces meet in, as the core makes a solid's edge (`brep::meeting`): along the border the two share, or
    along points picked on the part. The module's `meet(tol, reach)` (`meet.rs`), in a worker of its own. Leaving it
    hides them and keeps the choice; a new painting or Clear empties it.
- `debugger.js`: the step-by-step debugger (debug mode, below), loaded only when it is used; the one-file page has none.
- Experimental features: a bar of their own under the top bar, shown with the flask button (remembered). Each shows
  its result in a view of its own (the painting hidden, not lost) and the side panel, named on the bar over the preview;
  its button again, or ← Back beside the name, goes back. Their messages go to the status strip.
  - **Planes (PD)**: the plane detection alone (`plane_detection.rs`), no painting, as the CI's plane check runs it:
    at the point tolerance given, else the bends'. Each plane found its own colour, the facets on none grey; the
    panel lists the planes, largest first, with their normals and facets, and the time. The module's `planes(tol)`
    (each facet's plane in `planes_ptr`/`planes_len`, a u32 each). An STL only for now.
  - **Likeness**: how alike each two facets side by side are (`similarity.rs`, 0 unlike to 1 the same, as the walks read
    it), over the whole part, no painting: each facet split in three from its centre, each third coloured by the
    likeness across its side. The module's `likeness()` (three f32 a facet in `likeness_ptr`/`likeness_len`).
  - **Likeness borders**: the NG pipeline's first stage alone (`painting::likeness`, the same call): the facets
    joined where more than 0.5 alike, each group filled by the average likeness of its facets side by side x their number / the roughness of its longest closed perimeter
    (the turning beyond one full turn, degrees a corner, at least 1): green the part's highest, red 0, on a logarithmic scale.
  - **Borders**: the mesh as read before any painting (`borders.rs`): the
    chains of edges each continuing the one before, cut where the bend crosses 30° (past it a crease), drawn over the mesh in the colour of their class (crease red, tangent
    join blue, undecided orange, inside a face grey, all opaque); switches to hide the chains inside faces and to show only the
    chains of three edges or more; a click picks the nearest chain shown, and the panel gives its class, edges, length,
    whether it closes, and its three bends (across, left, right, each side with how far it may differ and agree); a key with
    each class's chains and length. Painting is neither run nor changed. The module's `borders()` (`border_lines_ptr`/
    `border_lines_len`: six f32 an edge, the chains' edges one chain's after the other; `border_chains_ptr`/
    `border_chains_len`: nine f32 a chain).
  - **Manual**: painting by hand (`manual.rs`): the mesh opened once (`manual_open(tol, face)`: its tolerances found as
    the flow finds them), then each facet clicked explored from (`manual_explore(facet, explorer, record)`: one walk,
    Classic or NG as chosen on the top bar), its facets a region of their own, left to the walks after it.
    `manual_reset()` starts again. With debug mode each walk is recorded, listed, and can be played back in the debugger.
  - **Debug mode** (a switch, served pages only): Paint (reading Paint + debug; opening a file then paints nothing)
    records the painting decision by decision and plays it back
    in `debugger.js`, on the mesh with a timeline. It runs the debug module, `pkg/untessellator_web_debug.wasm` (the
    crate's `steps` feature, `debug.rs`, built by `build.sh` beside the other): `steps(tol, face, flow, from, to, sample,
    most)`, the events in `steps_ptr`/`steps_len` (40 bytes each), their facet lists and the clock's readings, and the
    info with the names the events are read by (codes, kinds, refusals, the hypotheses' changes).
  - **regions overlap**, **weak regions fence** (switches, NG only, painting and manual): the NG walks may take the
    facets other regions hold (`ExplorerNg::overlap`); the weak regions fence the walks after them (on by default,
    `ExplorerNg::weak_fences`). They go to the module in `flow`: 0 Classic, 1 NG, 2 NG overlapping, plus 4 when weak
    regions do not fence.

The painting runs on one thread, as the CLI's does; WebAssembly makes it somewhat slower.

## GitHub Pages

`.github/workflows/pages.yml` builds the site (`web/site.sh`: the page, its module, three.js and the one-file page
`untessellator.html`) and deploys it from the latest release, not master: on each release published, or by hand
(Actions > Pages > Run workflow), which deploys the latest release again. A release from before `web/` has no page. Once, in the repository's Settings > Pages, set Source to "GitHub Actions".
The site is then at `https://<owner>.github.io/untessellator-rs/`. `web/site.sh [folder]` builds the same site
locally (default `web/site/`).

The page shows what it was built from under its title: the release tag (or the version, unreleased), the commit
(`+changes` when the tree had uncommitted changes) and its date, linked to GitHub; the tooltip adds the build time.
`web/build.sh` writes it to `pkg/build.json` (the one-file page carries it inside); the tag is `UNTESSELLATOR_TAG`
when set (the Pages workflow sets the release's), else the tag on the commit.
