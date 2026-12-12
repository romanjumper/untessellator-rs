# Untessellator in the browser

A page of its own that paints a mesh with the core crate built for WebAssembly: open an STL (or OpenCTM) file, see it,
set the tolerances (or leave them empty: read from the mesh, as the command line does), paint, and look at the result
by group, type, fit verdict, deviation and face distance, as the command line's report viewer shows them.

    web/build.sh                          # builds web/wasm into web/pkg/untessellator_web.wasm
    python3 -m http.server -d web 8080    # then open http://localhost:8080

While working on the page, `web/dev.sh [port]` (default 8080) serves it and reloads the open page by itself on every
change: at once for the page's own files, after a quick rebuild of the module (`build.sh --dev`: no wasm-opt) for the
Rust (`crates/`, `web/wasm/`). A build that fails is shown in the terminal and the page is left as it was.

It must be served over HTTP: a worker and its module do not load from `file://`. build.sh fetches three.js (0.160)
once into `web/vendor/`, so the page loads nothing from elsewhere.

- `wasm/`: the `untessellator-web` crate (a workspace of its own), the core and export crates' painting behind a few
  functions exported by name with plain numbers, so the page needs no glue: `input(len)` (where to write the file),
  `paint(tol, face)` (mm; 0: auto), and each output's pointer and length (`glb_*`, `report_*`, `info_*`). The steps
  are the command line's: the tolerances from the mesh's bends, the tolerance game, the painting, the measurements,
  the report (JSON) and the painted mesh (glTF binary, with each corner's deviation and face distances).
- `worker.js`: runs the module off the page's thread, a fresh instance each painting; Cancel ends the worker.
  While it paints, the module tells the page what it is doing (`env.tell`: each step as it begins and ends, how far
  a counted stage is), and the page shows the running step and the steps done, each with its time.
- `index.html`, `app.js`, `style.css`: the page: a bar on top (the name and build, Open, the tolerances, Paint, the
  status, the theme), the preview below it filling the window, the view modes on a bar over it and the chosen mode's
  panel (its key, the summary, the steps) on its left; a light and a dark theme (the system's, until one is chosen).
- Experimental features: a bar of their own under the top bar, shown with the flask button (remembered). Each shows
  its result in a view of its own (the painting hidden, not lost) and the side panel; Clear, or any mode, goes back.
  - **Planes (PD)**: the plane detection alone (`plane_detection.rs`), no painting, as the CI's plane check runs it:
    at the point tolerance given, else the bends'. Each plane found its own colour, the facets on none grey; the
    panel lists the planes, largest first, with their normals and facets, and the time. The module's `planes(tol)`
    (each facet's plane in `planes_ptr`/`planes_len`, a u32 each). An STL only for now.
  - **Edges (ED)**: the edge detection (`edge_detection.rs`): every edge whose facets turn apart by the angle given
    (30° by default) or more, every open edge, and, with "with planes (PD)" ticked, the planes found first and every
    edge of their outlines. The edges drawn bold over the mesh (each over a dark halo; three.js's wide lines, vendored
    with the rest) by what they are (a crease, a plane's outline, both, open),
    the facets coloured by their plane. The module's `edges(tol, with_planes, min_angle)` (28 bytes an edge in
    `edges_ptr`/`edges_len`: its ends as six f32, then a u32, 1 crease, 2 outline, 4 open). An STL only for now.
  - **Fields (PF)**: the potential fields (`potential_field.rs`) from the edges ED finds (with its options) as walls:
    each facet's jumps to the nearest wall, or its shortest distance along the surface to one (the panel switches),
    on the heat ramp from the walls to the farthest, the walls drawn over it (the panel's "walls" hides them). The
    With "with planes (PD)" the planes' facets are left out of the fields (near white) and their outlines are walls. The
    module's `fields(tol, with_planes, min_angle)` (8 bytes a facet in `fields_ptr`/`fields_len`: the jumps, a u32,
    u32::MAX none; the distance, an f32, infinite none; and the edges and planes as `edges` gives them).

The painting runs on one thread (WebAssembly here has none of the CLI's pool), so it takes longer than the CLI's.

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
