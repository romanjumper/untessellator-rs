//! Untessellator's painting for the browser: the core and export crates built for WebAssembly (wasm32-unknown-unknown),
//! called from web/worker.js. The mesh read (STL or OpenCTM), then the core's flow, the command line's
//! (untessellator_core::pipeline: the tolerances from the bends where none is given, the tolerance game, the regions,
//! the painting, the measurement), then the report (JSON) and the painted mesh (glTF binary) the page draws. Each step
//! of the flow is in the info, with the seconds it took by the page's clock (the import `env.now`, seconds: the core
//! reads none of its own). While it runs, the page is told what it is doing (the import `env.tell(ptr, len)`: a JSON
//! event in the module's memory): each step as it begins and ends, the notes, and how far the painting is.
//!
//! With the painting, `clouds_ptr`/`clouds_len`: the regions' sparse clouds (untessellator_core::cloud), 20 bytes a
//! point, little-endian: its facet's centroid (three f32), its region (u32, numbered as the flow's regions) and the
//! painted group its facet is in (u32; u32::MAX for none). And `overlaps_ptr`/`overlaps_len`: the perimeters of the
//! regions that share facets with another, 24 bytes an edge, little-endian: its two ends (six f32).
//! Those regions themselves, the largest first, are the info's `sharing`, and `sharing_ptr`/`sharing_len` their facets: each
//! region's one after the other (u32 each, ascending; as many as its `triangles`).
//!
//! The solid of the last painting, when asked: a painting that succeeded keeps its mesh and its groups (a failed one, or
//! any new `paint`, lets them go). `solid()` then builds the solid of the painting kept (untessellator_core::brep, as
//! the command line's `--solid`), writes it as STEP (AP214: each group on its surface a face) and reads the text back
//! for its summary: `step_ptr`/`step_len`, the STEP text (UTF-8), and the info (JSON: the solid's bodies, faces on
//! surfaces and as facets, those demoted, edges and curves by kind, the command line's `solid:` line, and the read-back
//! summary or its error). The STEP's product name is passed through the input buffer: `input(len)`, the name's UTF-8
//! bytes written there, then `solid()` (empty or not UTF-8: "part"). Nothing is painted again.
//!
//! `triangles()` reads the input alone (STL or OpenCTM) for the page's preview: `triangles_ptr`/`triangles_len`, each
//! facet's three corners as nine little-endian f32, in the order every other output counts the facets.
//!
//! Experimental (the page's experimental bar): `planes(tol)` runs the plane detection alone (PD: untessellator_core::plane_detection) on the
//! input, as the CI's plane check does: at the tolerance given, else the bends'. Its outputs: `planes_ptr`/
//! `planes_len` (each facet's plane, a little-endian u32; u32::MAX for none) and the info (JSON).
//!
//! Experimental: `likeness()` runs the NG flow's first stage alone, the facets grouped by likeness (painting::likeness):
//! `likeness_ptr`/`likeness_len`, how alike the facets side by side are (similarity::score), three little-endian f32 a facet,
//! one a side (from corner 0 to 1, 1 to 2, 2 to 0), each 0 (unlike) to 1 (the same), NaN where no facet is across;
//! `like_owner_ptr`/`like_owner_len`, each facet's group (u32), the best first; `like_outlines_ptr`/`like_outlines_len`, the
//! sides of the groups' perimeters (u32: 3 x the facet + which of its sides), one perimeter's after the other.
//!
//! Experimental: `borders()` reads the mesh's borders alone, before any painting (untessellator_core::borders): the
//! chains of edges each continuing the one before, each with its three bends and its class. `border_lines_ptr`/
//! `border_lines_len`: every chain's edges, one chain's after the other in order, six little-endian f32 an edge (its two
//! ends); `border_chains_ptr`/`border_chains_len`: nine little-endian f32 a chain: its class (0 inside, 1 crease, 2 tangent,
//! 3 undecided), its edges, its length, whether it closes (1) or not (0), the bend across it and on its left and right
//! (degrees; NaN for a side unknown), and how far the bend across may differ from each side's and agree. The info: the
//! count and length of each class, the edges left out, the seconds.
//!
//! Experimental: manual painting (manual.rs): `manual_open(tol, face)`, then `manual_explore(facet, explorer,
//! record)` for each facet clicked (`manual_ptr`/`manual_len`: its walk's facets), `manual_reset()`.
//! `meet(tol, reach)`: the curve two surfaces meet in (see meet.rs).
//!
//! The debug build (the `steps` feature: pkg/untessellator_web_debug.wasm) adds `steps(..)`: the painting recorded
//! decision by decision for the page's debugger (see debug.rs).
//!
//! Exported by name, with plain numbers only, so no glue is needed: the page asks for an input buffer
//! (`input(len)`: where to write the file's bytes in the module's memory), writes the file there, calls
//! `paint(tol, face, flow)`, then reads each output by its pointer and length (`glb_ptr`/`glb_len`, `report_ptr`/
//! `report_len`, `info_ptr`/`info_len`); for its solid, `solid()` and `step_ptr`/`step_len`. Every buffer stays where
//! it is until the next call that changes it.
#![deny(unsafe_code)]

#[cfg(feature = "steps")]
pub mod debug;
pub mod manual;
pub mod meet;

use std::sync::{Mutex, MutexGuard, PoisonError};
use untessellator_core::pipeline::{self, Flow, Options, Untessellated};
use untessellator_core::watch::{Progress, Watch};
use untessellator_core::{bends, borders, brep, mesh::Mesh, painting, plane_detection};
use untessellator_export::{ctm, report, step, stl};

/// What the solid of a painting needs, kept from the painting (brep::build_watched takes them).
pub struct Kept {
    mesh: Mesh,
    painted: painting::Painted,
}

/// The buffers the page reads and writes.
struct State {
    input: Vec<u8>,
    glb: Vec<u8>,
    report: Vec<u8>,
    info: Vec<u8>,
    planes: Vec<u8>,
    triangles: Vec<u8>,
    clouds: Vec<u8>,
    overlaps: Vec<u8>,
    sharing: Vec<u8>,
    likeness: Vec<u8>,
    like_owner: Vec<u8>,
    like_outlines: Vec<u8>,
    border_lines: Vec<u8>,
    border_chains: Vec<u8>,
    // the last manual walk's facets (manual.rs)
    manual: Vec<u8>,
    // the last painting, while it succeeded and no other was asked for, for its solid; the solid's STEP text
    kept: Option<Kept>,
    step: Vec<u8>,
    // the debug build's recording (debug.rs)
    #[cfg(feature = "steps")]
    steps: Vec<u8>,
    #[cfg(feature = "steps")]
    step_lists: Vec<u8>,
    #[cfg(feature = "steps")]
    step_times: Vec<u8>,
}

static STATE: Mutex<State> = Mutex::new(State {
    input: Vec::new(),
    glb: Vec::new(),
    report: Vec::new(),
    info: Vec::new(),
    planes: Vec::new(),
    triangles: Vec::new(),
    clouds: Vec::new(),
    overlaps: Vec::new(),
    sharing: Vec::new(),
    likeness: Vec::new(),
    like_owner: Vec::new(),
    like_outlines: Vec::new(),
    border_lines: Vec::new(),
    border_chains: Vec::new(),
    manual: Vec::new(),
    kept: None,
    step: Vec::new(),
    #[cfg(feature = "steps")]
    steps: Vec::new(),
    #[cfg(feature = "steps")]
    step_lists: Vec::new(),
    #[cfg(feature = "steps")]
    step_times: Vec::new(),
});

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A buffer of `len` bytes for the input file: its address in the module's memory (the page writes the file there).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn input(len: usize) -> usize {
    let mut st = state();
    st.input = vec![0; len];
    st.input.as_mut_ptr() as usize
}

/// What the page asks of the flow: the tolerances, each where given, and the flow by its number (1: the NG flow; 2: the same,
/// its regions free to overlap, painting::ExplorerNg::overlap; else the classic), plus 4 when the NG flow's weak regions
/// do not fence the walks after them (painting::ExplorerNg::weak_fences off).
fn asked(tol: Option<f64>, face: Option<f64>, flow: u32) -> Options {
    let settings = painting::Settings { face_tol: face, overlap: flow & 3 == 2, weak_fences: flow & 4 == 0, ..painting::Settings::default() };
    Options { tol, settings, solid: false, flow: if matches!(flow & 3, 1 | 2) { Flow::Ng } else { Flow::Classic } }
}

/// Paints the input: `tol` the point tolerance (mm; 0 or less: read from the mesh's bends, then the tolerance game),
/// `face` the face tolerance (mm; 0 or less: each chord's own sag, at least the floor read from the bends). 0 when
/// painted (glb, report and info set), 1 on an error (info: {"error": ...}). `flow`: 1 the NG flow, 2 the same with
/// regions that may overlap, else the classic; plus 4: the weak regions do not fence (asked). The last painting kept
/// for its solid is let go first; this one is kept when it succeeds.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn paint(tol: f64, face: f64, flow: u32) -> u32 {
    let given = |x: f64| (x.is_finite() && x > 0.0).then_some(x);
    let data = {
        let mut st = state();
        st.kept = None;
        st.step = Vec::new();
        std::mem::take(&mut st.input)
    };
    let out = run(&data, &asked(given(tol), given(face), flow), Some(&page_clock), &page_tell);
    let mut st = state();
    match out {
        Ok(Output { glb, report, info, clouds, overlaps, sharing, kept }) => {
            st.kept = Some(kept);
            st.glb = glb;
            st.clouds = clouds;
            st.overlaps = overlaps;
            st.sharing = sharing;
            st.report = report.into_bytes();
            st.info = info.into_bytes();
            0
        }
        Err(e) => {
            st.glb = Vec::new();
            st.clouds = Vec::new();
            st.overlaps = Vec::new();
            st.sharing = Vec::new();
            st.report = Vec::new();
            st.info = format!("{{\"error\":\"{}\"}}", esc(&e)).into_bytes();
            1
        }
    }
}

/// The solid of the painting kept ([`solid_of`]), its STEP product named by the input buffer's bytes (UTF-8; empty or
/// not UTF-8: "part"): 0 when built (step and info set), 1 on an error (info: {"error": ...}; no painting kept, or the
/// builder's reason the mesh is no solid).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn solid() -> u32 {
    let (name, kept) = {
        let mut st = state();
        (std::mem::take(&mut st.input), st.kept.take())
    };
    let out = solid_of(kept.as_ref(), &name, Some(&page_clock));
    let mut st = state();
    st.kept = kept;
    match out {
        Ok((text, info)) => {
            st.step = text.into_bytes();
            st.info = info.into_bytes();
            0
        }
        Err(e) => {
            st.step = Vec::new();
            st.info = format!("{{\"error\":\"{}\"}}", esc(&e)).into_bytes();
            1
        }
    }
}

/// The input's facets for the preview ([`triangles_of`]): 0 when read (triangles set; info {"facets": n}), 1 on an
/// error (info: {"error": ...}).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn triangles() -> u32 {
    let data = std::mem::take(&mut state().input);
    let out = triangles_of(&data);
    let mut st = state();
    match out {
        Ok(corners) => {
            st.info = format!("{{\"facets\":{}}}", corners.len() / 9).into_bytes();
            st.triangles = corners.iter().flat_map(|&x| (x as f32).to_le_bytes()).collect();
            0
        }
        Err(e) => {
            st.triangles = Vec::new();
            st.info = format!("{{\"error\":\"{}\"}}", esc(&e)).into_bytes();
            1
        }
    }
}

/// Experimental: the plane detection alone on the input (`tol` the point tolerance, mm; 0 or less: the bends'). 0 when
/// detected (planes and info set), 1 on an error (info: {"error": ...}).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn planes(tol: f64) -> u32 {
    let given = (tol.is_finite() && tol > 0.0).then_some(tol);
    let data = std::mem::take(&mut state().input);
    let out = detect_planes(&data, given, Some(&page_clock));
    let mut st = state();
    match out {
        Ok((owner, info)) => {
            st.planes = owner.iter().flat_map(|o| o.to_le_bytes()).collect();
            st.info = info.into_bytes();
            0
        }
        Err(e) => {
            st.planes = Vec::new();
            st.info = format!("{{\"error\":\"{}\"}}", esc(&e)).into_bytes();
            1
        }
    }
}

/// Experimental: the input's facets grouped by likeness ([`likeness_of`]): 0 when read (likeness, like_owner, like_outlines
/// and info set), 1 on an error (info: {"error": ...}).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn likeness() -> u32 {
    let data = std::mem::take(&mut state().input);
    let out = mesh_of(&data).and_then(|mesh| likeness_of(&mesh));
    let u32s = |v: &[usize]| v.iter().flat_map(|&x| u32::try_from(x).unwrap_or(u32::MAX).to_le_bytes()).collect();
    let mut st = state();
    match out {
        Ok((sides, like, info)) => {
            st.likeness = sides.iter().flatten().flat_map(|s| s.to_le_bytes()).collect();
            st.like_owner = u32s(&like.owner);
            st.like_outlines = u32s(&like.outlines);
            st.info = info.into_bytes();
            0
        }
        Err(e) => {
            st.likeness = Vec::new();
            st.like_owner = Vec::new();
            st.like_outlines = Vec::new();
            st.info = format!("{{\"error\":\"{}\"}}", esc(&e)).into_bytes();
            1
        }
    }
}

/// Experimental: the input's borders ([`borders_of`]): 0 when read (border_lines, border_chains and info set), 1 on an
/// error (info: {"error": ...}).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn borders() -> u32 {
    let data = std::mem::take(&mut state().input);
    let out = mesh_of(&data).and_then(|mesh| borders_of(&mesh, Some(&page_clock)));
    let bytes = |v: &[f32]| v.iter().flat_map(|x| x.to_le_bytes()).collect();
    let mut st = state();
    match out {
        Ok((lines, chains, info)) => {
            st.border_lines = bytes(&lines);
            st.border_chains = bytes(&chains);
            st.info = info.into_bytes();
            0
        }
        Err(e) => {
            st.border_lines = Vec::new();
            st.border_chains = Vec::new();
            st.info = format!("{{\"error\":\"{}\"}}", esc(&e)).into_bytes();
            1
        }
    }
}

macro_rules! getters {
    ($($ptr:ident, $len:ident, $field:ident;)*) => {$(
        #[doc = concat!("The address of the last painting's ", stringify!($field), ".")]
        #[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $ptr() -> usize {
            state().$field.as_ptr() as usize
        }
        #[doc = concat!("The length (bytes) of the last painting's ", stringify!($field), ".")]
        #[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $len() -> usize {
            state().$field.len()
        }
    )*};
}
getters! {
    glb_ptr, glb_len, glb;
    report_ptr, report_len, report;
    info_ptr, info_len, info;
    planes_ptr, planes_len, planes;
    triangles_ptr, triangles_len, triangles;
    clouds_ptr, clouds_len, clouds;
    overlaps_ptr, overlaps_len, overlaps;
    sharing_ptr, sharing_len, sharing;
    likeness_ptr, likeness_len, likeness;
    like_owner_ptr, like_owner_len, like_owner;
    like_outlines_ptr, like_outlines_len, like_outlines;
    border_lines_ptr, border_lines_len, border_lines;
    border_chains_ptr, border_chains_len, border_chains;
    manual_ptr, manual_len, manual;
    step_ptr, step_len, step;
}
// the debug build's recording (debug.rs)
#[cfg(feature = "steps")]
getters! {
    steps_ptr, steps_len, steps;
    step_lists_ptr, step_lists_len, step_lists;
    step_times_ptr, step_times_len, step_times;
}

/// The plane detection alone (PD) on the file's bytes, on every facet but the degenerate, at the tolerance given (mm),
/// else the one read from the mesh's bends (no tolerance game: it paints): each facet's plane (u32::MAX: none), and
/// the info (JSON: the tolerance, the planes found, the facets they hold, the seconds by `clock`, each plane's facets
/// and normal, the largest first).
pub fn detect_planes(data: &[u8], tol: Option<f64>, clock: Option<&(dyn Fn() -> f64 + Sync)>) -> Result<(Vec<u32>, String), String> {
    planes_on(mesh_of(data)?, tol, clock).map(|(_, _, owner, info)| (owner, info))
}

/// The facets of the file's bytes (STL or OpenCTM): each one's three corners, nine numbers, in the file's order.
pub fn triangles_of(data: &[u8]) -> Result<Vec<f64>, String> {
    let positions = if ctm::is_ctm(data) { ctm::parse(data)? } else { stl::parse(data)? };
    if positions.is_empty() {
        return Err("no facets in the file".into());
    }
    Ok(positions)
}

/// The mesh of the file's bytes (STL or OpenCTM).
fn mesh_of(data: &[u8]) -> Result<Mesh, String> {
    Mesh::new_watched(triangles_of(data)?, &Watch::none()).map_err(|e| e.to_string())
}

/// How alike each facet of `mesh` is to the one across each of its sides (NaN where none is), the facets grouped by it as the
/// NG flow groups them (painting::likeness), and the info (JSON: the facets, the pairs side by side, the least likeness and
/// roughness that count, each group's facets, likeness, roughness and value, each perimeter's group, sides and value).
fn likeness_of(mesh: &Mesh) -> Result<(Vec<[f32; 3]>, painting::Likeness, String), String> {
    let watch = Watch::none();
    let sides: Vec<[f32; 3]> = painting::across(mesh, &watch).iter().map(|s| s.map(|side| side.map_or(f32::NAN, |a| a.alike as f32))).collect();
    let like = painting::likeness(mesh, &watch).map_err(|e| e.to_string())?;
    // each pair is met from both its facets
    let met = sides.iter().flatten().filter(|s| !s.is_nan()).count();
    let groups: Vec<String> = like.groups.iter().map(|g| format!("[{},{:.4},{:.4},{:.6}]", g.facets, g.alike, g.rough, g.value())).collect();
    let perimeters: Vec<String> =
        like.perimeters.iter().map(|p| format!("[{},{},{:.6}]", p.group, p.sides, like.groups[p.group].value_at(p.rough))).collect();
    let info = format!(
        "{{\"facets\":{},\"pairs\":{},\"least\":{},\"roughLeast\":{},\"groups\":[{}],\"perimeters\":[{}]}}",
        mesh.count,
        met / 2,
        painting::LIKE_LEAST,
        painting::ROUGH_LEAST,
        groups.join(","),
        perimeters.join(",")
    );
    Ok((sides, like, info))
}

/// The borders of `mesh` (untessellator_core::borders::find), for the page: every chain's edges (six f32 each, its two ends,
/// one chain's after the other), each chain's nine numbers (see the module), and the info (JSON: the chains, edges and
/// length of each class, the edges left out, the seconds by `clock`).
pub fn borders_of(mesh: &Mesh, clock: Option<&(dyn Fn() -> f64 + Sync)>) -> Result<(Vec<f32>, Vec<f32>, String), String> {
    let started = clock.map(|c| c());
    let found = borders::find(mesh, &Watch::none()).map_err(|e| e.to_string())?;
    let seconds = clock.zip(started).map(|(c, t0)| c() - t0);
    let mut lines = Vec::with_capacity(6 * found.edges.len());
    let mut chains = Vec::with_capacity(9 * found.chains.len());
    let mut tally = [(0usize, 0usize, 0.0f64); 4];
    for c in &found.chains {
        let class = borders::Class::ALL.iter().position(|&k| k == c.class).unwrap_or(3);
        for &e in &c.edges {
            let Some(edge) = found.edges.get(e) else { continue };
            lines.extend(edge.ends.iter().flatten().map(|&x| x as f32));
        }
        let side = |s: Option<f64>| s.map_or(f32::NAN, |x| x as f32);
        chains.extend([
            class as f32,
            c.edges.len() as f32,
            c.length as f32,
            f32::from(u8::from(c.closed)),
            c.across as f32,
            side(c.sides[0]),
            side(c.sides[1]),
            c.allowance[0] as f32,
            c.allowance[1] as f32,
        ]);
        tally[class].0 += 1;
        tally[class].1 += c.edges.len();
        tally[class].2 += c.length;
    }
    let classes: Vec<String> = borders::Class::ALL
        .iter()
        .zip(&tally)
        .map(|(k, (n, edges, length))| format!("{{\"name\":\"{}\",\"chains\":{n},\"edges\":{edges},\"length\":{length:.6}}}", k.name()))
        .collect();
    let info = format!(
        "{{\"facets\":{},\"edges\":{},\"chains\":{},\"open\":{},\"shared\":{},\"degenerate\":{},\"turnMost\":{},\"creaseLimit\":{},\"seconds\":{},\"classes\":[{}]}}",
        mesh.count,
        found.edges.len(),
        found.chains.len(),
        found.open,
        found.shared,
        found.degenerate,
        borders::TURN_MOST,
        painting::BEND_MAX,
        seconds.map_or("null".into(), |s| format!("{s:.4}")),
        classes.join(",")
    );
    Ok((lines, chains, info))
}

/// [`detect_planes`] on `mesh`: the mesh at its tolerance, the planes (the largest first), each facet's plane, the info.
#[allow(clippy::type_complexity, reason = "the mesh, its planes, each facet's plane and the info, for the two callers")]
fn planes_on(
    mut mesh: Mesh,
    tol: Option<f64>,
    clock: Option<&(dyn Fn() -> f64 + Sync)>,
) -> Result<(Mesh, Vec<plane_detection::Plane>, Vec<u32>, String), String> {
    let watch = Watch::none();
    let started = clock.map(|c| c());
    let mut from_bends = false;
    match tol {
        Some(t) => mesh.set_tolerance(t)?,
        None => {
            if let (_, Some((point, _))) = bends::auto_tolerances(&mesh, &watch).map_err(|e| e.to_string())? {
                mesh.set_tolerance(point)?;
                from_bends = true;
            }
        }
    }
    let read = clock.zip(started).map(|(c, t0)| c() - t0);
    let free: Vec<usize> = (0..mesh.count).filter(|&t| !mesh.degenerate[t]).collect();
    let t1 = clock.map(|c| c());
    let mut found = plane_detection::planes(&mesh, &free, &plane_detection::Settings::default(), &watch).map_err(|e| e.to_string())?;
    let detection = clock.zip(t1).map(|(c, t0)| c() - t0);
    found.sort_by_key(|p| std::cmp::Reverse(p.facets.len()));
    let mut owner = vec![u32::MAX; mesh.count];
    for (i, p) in found.iter().enumerate() {
        for &f in &p.facets {
            if let Some(o) = owner.get_mut(f) {
                *o = u32::try_from(i).unwrap_or(u32::MAX);
            }
        }
    }
    let num = |x: Option<f64>| x.filter(|v| v.is_finite()).map_or("null".to_string(), |v| format!("{v:e}"));
    let held: usize = found.iter().map(|p| p.facets.len()).sum();
    let list: Vec<String> = found
        .iter()
        .map(|p| {
            format!("{{\"facets\":{},\"normal\":[{},{},{}]}}", p.facets.len(), num(Some(p.normal[0])), num(Some(p.normal[1])), num(Some(p.normal[2])))
        })
        .collect();
    let info = format!(
        "{{\"triangles\":{},\"tol\":{},\"tolRel\":{},\"tolGiven\":{},\"fromBends\":{from_bends},\"planes\":{},\"held\":{held},\"free\":{},\"tolSeconds\":{},\"seconds\":{},\"list\":[{}]}}",
        mesh.count,
        num(Some(mesh.exact())),
        num(Some(mesh.on_rel)),
        tol.is_some(),
        found.len(),
        free.len(),
        num(read),
        num(detection),
        list.join(",")
    );
    Ok((mesh, found, owner, info))
}

/// The page's clock: `env.now`, seconds from any start (the worker gives performance.now() / 1000).
#[cfg(target_arch = "wasm32")]
fn page_clock() -> f64 {
    #[allow(unsafe_code, reason = "the page's clock: an import declared, taking nothing and returning a number")]
    #[link(wasm_import_module = "env")]
    unsafe extern "C" {
        fn now() -> f64;
    }
    #[allow(unsafe_code, reason = "the page's clock, an import taking nothing and returning a number")]
    unsafe {
        now()
    }
}

/// Tells the page an event (JSON): `env.tell(ptr, len)`, the text where it is in the module's memory.
#[cfg(target_arch = "wasm32")]
fn page_tell(event: &str) {
    #[allow(unsafe_code, reason = "the page's progress: an import declared, taking an address and a length")]
    #[link(wasm_import_module = "env")]
    unsafe extern "C" {
        fn tell(ptr: *const u8, len: usize);
    }
    #[allow(unsafe_code, reason = "the page's progress: the text stays alive and unchanged for the call; the page only reads it")]
    unsafe {
        tell(event.as_ptr(), event.len())
    }
}

/// No page natively (the tests): told nothing.
#[cfg(not(target_arch = "wasm32"))]
fn page_tell(_event: &str) {}

/// No page natively (the tests): no time.
#[cfg(not(target_arch = "wasm32"))]
fn page_clock() -> f64 {
    0.0
}

/// The core's flow on the file's bytes: the glTF binary, the report, and the info (JSON: the tolerances used, and each
/// step with what it did and its seconds by `clock` when given). `tell` is given each event as it happens (JSON, with
/// `"t"` what it is): `begun` (a step: `n`, `name`), `step` (one ended: `n`, `name`, `said`, `s`), `note` (`said`),
/// `done` (`stage`, `done` of `total`: at most once per thousandth).
/// The file's bytes painted under `watch` (its recorder, its clock; the debug build), nothing kept but the facets'
/// count: what the recorder recorded is the output.
#[cfg_attr(not(feature = "steps"), allow(dead_code, reason = "the debug build's (the steps feature)"))]
fn run_with_watch(data: &[u8], options: &Options, watch: &Watch) -> Result<usize, String> {
    let positions = if ctm::is_ctm(data) { ctm::parse(data)? } else { stl::parse(data)? };
    if positions.is_empty() {
        return Err("no facets in the file".into());
    }
    let mesh = Mesh::new_watched(positions, watch).map_err(|e| e.to_string())?;
    let count = mesh.count;
    pipeline::untessellate(mesh, options, watch).map_err(|e| e.to_string())?;
    Ok(count)
}

/// What a painting gives the page.
pub struct Output {
    glb: Vec<u8>,
    report: String,
    info: String,
    clouds: Vec<u8>,
    overlaps: Vec<u8>,
    sharing: Vec<u8>,
    // what the solid needs, kept for it
    kept: Kept,
}

pub fn run(data: &[u8], options: &Options, clock: Option<&(dyn Fn() -> f64 + Sync)>, tell: &(dyn Fn(&str) + Sync)) -> Result<Output, String> {
    let positions = if ctm::is_ctm(data) { ctm::parse(data)? } else { stl::parse(data)? };
    if positions.is_empty() {
        return Err("no facets in the file".into());
    }
    // each step of the flow, as it ends: a JSON object for the info; and every event told to the page as it happens
    let steps = Mutex::new(Vec::<String>::new());
    let shown = Mutex::new(None::<(String, usize)>);
    let told = |p: Progress<'_>| match p {
        Progress::Begun { number, name } => tell(&format!("{{\"t\":\"begun\",\"n\":\"{}\",\"name\":\"{}\"}}", esc(number), esc(name))),
        Progress::Step(s) => {
            let secs = s.seconds.filter(|t| t.is_finite()).map_or("null".to_string(), |t| format!("{t:e}"));
            let step = format!("\"n\":\"{}\",\"name\":\"{}\",\"said\":\"{}\",\"s\":{secs}", esc(s.number), esc(s.name), esc(s.said));
            tell(&format!("{{\"t\":\"step\",{step}}}"));
            steps.lock().unwrap_or_else(PoisonError::into_inner).push(format!("{{{step}}}"));
        }
        Progress::Note(note) => tell(&format!("{{\"t\":\"note\",\"said\":\"{}\"}}", esc(note))),
        Progress::Done { stage, done, total } => {
            // at most once per thousandth of each stage
            let stage = format!("{stage:?}").to_lowercase();
            let mille = done.saturating_mul(1000) / total.max(1);
            let mut shown = shown.lock().unwrap_or_else(PoisonError::into_inner);
            if shown.as_ref() != Some(&(stage.clone(), mille)) {
                tell(&format!("{{\"t\":\"done\",\"stage\":\"{stage}\",\"done\":{done},\"total\":{total}}}"));
                *shown = Some((stage, mille));
            }
        }
    };
    let never = || false;
    let watch = Watch::new(&never, &told);
    let watch = match clock {
        Some(c) => watch.with_clock(c),
        None => watch,
    };
    let mesh = Mesh::new_watched(positions, &watch).map_err(|e| e.to_string())?;
    let Untessellated { mesh, settings, bends, no_chords, painted, deviation: dev, regions, .. } =
        pipeline::untessellate(mesh, options, &watch).map_err(|e| e.to_string())?;
    let from_bends = bends.is_some() && !no_chords;
    // no clock here: the page times the painting
    // the borders against the surfaces (brep::conflicts): in the report, for the summary
    let borders = untessellator_core::brep::conflicts(&mesh, &painted, settings.face_tol(), &watch).map_err(|e| e.to_string())?;
    let report = report::report_json("part", &mesh, &painted, &dev, 0.0, watch.peak(), watch.quota(), Some(&borders));
    let glb = report::glb(&mesh, &painted, &dev);
    let sharing = sharing_of(&mesh, &regions);
    let num = |x: Option<f64>| x.filter(|v| v.is_finite()).map_or("null".to_string(), |v| format!("{v:e}"));
    let info = format!(
        "{{\"triangles\":{},\"diagonal\":{},\"tol\":{},\"tolRel\":{},\"tolGiven\":{},\"faceTol\":{},\"faceFloor\":{},\"fromBends\":{},\"sharing\":[{}],\"steps\":[{}]}}",
        mesh.count,
        num(Some(mesh.diagonal)),
        num(Some(mesh.exact())),
        num(Some(mesh.on_rel)),
        options.tol.is_some(),
        num(settings.face_tol),
        num(settings.face_floor),
        from_bends,
        sharing.iter().map(|v| report::region_json(v, &mesh)).collect::<Vec<_>>().join(","),
        steps.into_inner().unwrap_or_else(PoisonError::into_inner).join(",")
    );
    let clouds = clouds_of(&mesh, &regions, &painted.owner);
    let facets = sharing.iter().flat_map(|v| &v.support).flat_map(|&t| u32::try_from(t).unwrap_or(u32::MAX).to_le_bytes()).collect();
    let overlaps = overlaps_of(&mesh, &sharing);
    Ok(Output { glb, report, info, clouds, overlaps, sharing: facets, kept: Kept { mesh, painted } })
}

/// The solid of the painting `kept` (none: an error), as the command line's `--solid` makes it: built
/// (brep::build_watched; an error with the builder's reason when the mesh is no solid), written as STEP, its product
/// named `name` (UTF-8; empty or not UTF-8: "part"), and read back from the text. The STEP text and the info (JSON: the
/// bodies, the faces on surfaces and as facets, those demoted, the edges and their curves by kind, `solid` the command
/// line's `solid:` line, `readBack` the read-back summary or `readBackError` why it could not be read, and `closed`:
/// read back as bodies all closed). The watch as a painting's: no quota, the page's clock.
pub fn solid_of(kept: Option<&Kept>, name: &[u8], clock: Option<&(dyn Fn() -> f64 + Sync)>) -> Result<(String, String), String> {
    let Some(Kept { mesh, painted }) = kept else { return Err("no painting kept: paint first".into()) };
    let name = std::str::from_utf8(name).ok().filter(|s| !s.is_empty()).unwrap_or("part");
    let never = || false;
    let quiet = |_: Progress<'_>| {};
    let watch = Watch::new(&never, &quiet);
    let watch = match clock {
        Some(c) => watch.with_clock(c),
        None => watch,
    };
    let b = brep::build_watched(mesh, painted, &watch).map_err(|e| e.to_string())?;
    let text = step::write(&b, name);
    // the solid as the file holds it, read back from the text written
    let measured = step::read(&text).map(|m| step::measure(&m));
    let curves = b.curve_counts();
    let line = format!(
        "{}, {} faces on surfaces and {} facets{}, {} edges ({} lines, {} circles, {} B-splines)",
        if b.bodies == 1 { "1 body".to_string() } else { format!("{} bodies", b.bodies) },
        b.surface_faces(),
        b.facet_faces(),
        if b.demoted > 0 {
            format!(" ({} faces as facets: their neighbours' surfaces miss their corners or edges)", b.demoted)
        } else {
            String::new()
        },
        b.edges.len(),
        curves[0],
        curves[1],
        curves[2]
    );
    let (closed, read_back) = match &measured {
        Ok(m) => {
            (!m.bodies.is_empty() && m.bodies.iter().all(|v| v.closed), format!("\"readBack\":\"{}\",\"readBackError\":null", esc(&m.summary())))
        }
        Err(e) => (false, format!("\"readBack\":null,\"readBackError\":\"{}\"", esc(e))),
    };
    let info = format!(
        "{{\"bodies\":{},\"surfaceFaces\":{},\"facetFaces\":{},\"demoted\":{},\"edges\":{},\"lines\":{},\"circles\":{},\"bsplines\":{},\"solid\":\"{}\",{read_back},\"closed\":{closed}}}",
        b.bodies,
        b.surface_faces(),
        b.facet_faces(),
        b.demoted,
        b.edges.len(),
        curves[0],
        curves[1],
        curves[2],
        esc(&line)
    );
    Ok((text, info))
}

/// The regions' sparse clouds as the page draws them: each point its facet's centroid (three f32), its region (u32) and
/// its facet's painted group (u32; u32::MAX for none), little-endian.
fn clouds_of(mesh: &Mesh, regions: &[painting::Region], owner: &[i64]) -> Vec<u8> {
    let mut out = Vec::new();
    for (r, v) in regions.iter().enumerate() {
        for &t in &v.cloud {
            let Some(c) = mesh.centroids.get(t) else { continue };
            for x in c {
                out.extend((*x as f32).to_le_bytes());
            }
            out.extend(u32::try_from(r).unwrap_or(u32::MAX).to_le_bytes());
            let group = owner.get(t).and_then(|&g| u32::try_from(g).ok()).unwrap_or(u32::MAX);
            out.extend(group.to_le_bytes());
        }
    }
    out
}

/// The regions that share facets with another, in their order.
fn sharing_of<'a>(mesh: &Mesh, regions: &'a [painting::Region]) -> Vec<&'a painting::Region> {
    let mut holders = vec![0u32; mesh.count];
    for &t in regions.iter().flat_map(|v| &v.support) {
        holders[t] += 1;
    }
    regions.iter().filter(|v| v.support.iter().any(|&t| holders[t] > 1)).collect()
}

/// The perimeters of `regions` as the page draws them: each edge of a region's facets
/// with none of its own across it, its two ends (six f32, little-endian).
fn overlaps_of(mesh: &Mesh, regions: &[&painting::Region]) -> Vec<u8> {
    let mut out = Vec::new();
    for v in regions {
        let mut own = vec![false; mesh.count];
        for &t in &v.support {
            own[t] = true;
        }
        for &t in &v.support {
            let corners = [0, 1, 2].map(|k| mesh.corner(t, k));
            let across: Vec<_> =
                mesh.adjacency[t].iter().filter(|e| own[e.neighbor]).map(|e| [0, 1, 2].map(|k| mesh.corner(e.neighbor, k))).collect();
            for k in 0..3 {
                let ends = [corners[k], corners[(k + 1) % 3]];
                if !across.iter().any(|c| ends.iter().all(|p| c.contains(p))) {
                    out.extend(ends.iter().flatten().flat_map(|&x| (x as f32).to_le_bytes()));
                }
            }
        }
    }
    out
}

/// `s` as a JSON string's contents.
fn esc(s: &str) -> String {
    s.chars()
        .flat_map(|c| match c {
            '"' => "\\\"".chars().collect::<Vec<_>>(),
            '\\' => "\\\\".chars().collect(),
            c if (c as u32) < 0x20 => format!("\\u{:04x}", c as u32).chars().collect(),
            c => vec![c],
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn paints_the_sample_bracket() {
        let data = include_bytes!("../../../testdata/SampleBracket.stl");
        let ticks = std::sync::atomic::AtomicUsize::new(0);
        let clock = || ticks.fetch_add(1, std::sync::atomic::Ordering::Relaxed) as f64;
        let events = std::sync::Mutex::new(Vec::new());
        let tell = |e: &str| events.lock().unwrap().push(e.to_string());
        let super::Output { glb, report, info, clouds, overlaps, sharing, .. } =
            super::run(data, &super::asked(None, None, 0), Some(&clock), &tell).expect("painted");
        // the regions' clouds: 20 bytes a point, some points, each at most 64 to a region
        assert!(!clouds.is_empty() && clouds.len().is_multiple_of(20));
        // no two of its regions share a facet
        assert!(overlaps.is_empty() && sharing.is_empty() && info.contains("\"sharing\":[]"));
        assert_eq!(&glb[..4], b"glTF");
        assert!(report.contains("\"groups\""));
        assert!(info.contains("\"tol\""));
        // every step of the flow, timed
        assert!(info.contains("\"n\":\"1\"") && info.contains("\"n\":\"6\"") && !info.contains("\"s\":null"));
        // told as it ran: the first step begun first, the last ended last
        let events = events.into_inner().unwrap();
        assert!(events.first().is_some_and(|e| e.starts_with("{\"t\":\"begun\",\"n\":\"1\"")));
        assert!(events.last().is_some_and(|e| e.starts_with("{\"t\":\"step\",\"n\":\"6\"")));
    }

    #[test]
    fn builds_the_solid_of_the_painting_kept() {
        let data = include_bytes!("../../../testdata/SampleBracket.stl");
        let out = super::run(data, &super::asked(None, None, 1), None, &|_: &str| {}).expect("painted");
        let (text, info) = super::solid_of(Some(&out.kept), b"SampleBracket", None).expect("a solid");
        assert!(text.starts_with("ISO-10303-21;") && text.contains("FILE_NAME('SampleBracket.step'"));
        // one closed body of 24 faces, read back from the text
        let read = super::step::measure(&super::step::read(&text).expect("read back"));
        assert_eq!(read.bodies.len(), 1);
        assert!(read.bodies[0].closed);
        assert_eq!(read.bodies[0].faces.values().sum::<usize>(), 24);
        assert!(info.contains("\"bodies\":1,") && info.contains("\"closed\":true") && info.contains("\"readBackError\":null"));
        assert!(info.contains("\"readBack\":\"1 body, closed, 24 faces"), "{info}");
        // the solid line as the command line prints it
        assert!(info.contains("\"solid\":\"1 body, "), "{info}");
    }

    #[test]
    fn no_solid_before_any_painting() {
        let e = super::solid_of(None, b"part", None).expect_err("nothing painted");
        assert!(e.contains("no painting"), "{e}");
    }

    #[test]
    fn refuses_the_solid_of_an_open_mesh_painted() {
        // the sample bracket with its first facet left out: a hole, no closed solid
        let positions = super::stl::parse(include_bytes!("../../../testdata/SampleBracket.stl")).expect("read");
        let kept = &positions[9..];
        let mut data = vec![0u8; 80];
        data.extend(u32::try_from(kept.len() / 9).expect("count").to_le_bytes());
        for facet in kept.chunks(9) {
            data.extend([0u8; 12]);
            data.extend(facet.iter().flat_map(|&x| (x as f32).to_le_bytes()));
            data.extend([0u8; 2]);
        }
        let out = super::run(&data, &super::asked(None, None, 1), None, &|_: &str| {}).expect("painted all the same");
        let e = super::solid_of(Some(&out.kept), b"open", None).expect_err("no solid");
        assert!(!e.is_empty() && !e.contains("no painting"), "{e}");
        println!("refused: {e}");
    }

    #[test]
    fn names_the_solid_with_any_letters() {
        let data = include_bytes!("../../../testdata/SampleBracket.stl");
        let out = super::run(data, &super::asked(None, None, 1), None, &|_: &str| {}).expect("painted");
        for name in ["O'Brien's bracket ä\\1", "äö", ""] {
            let (text, _) = super::solid_of(Some(&out.kept), name.as_bytes(), None).expect("a solid");
            let read = super::step::read(&text).expect("read back");
            assert_eq!(super::step::measure(&read).bodies.len(), 1, "{name}");
            println!("{name:?}: {}", text.lines().find(|l| l.starts_with("FILE_NAME")).unwrap_or(""));
        }
        // not UTF-8: "part"
        let (text, _) = super::solid_of(Some(&out.kept), &[0xff, 0xfe], None).expect("a solid");
        assert!(text.contains("FILE_NAME('part.step'"));
    }

    #[test]
    fn outlines_the_regions_that_share_facets() {
        // a strip of four squares along x, two facets each
        let square = |x: f64| [[x, 0.0, 0.0], [x + 1.0, 0.0, 0.0], [x + 1.0, 1.0, 0.0], [x, 0.0, 0.0], [x + 1.0, 1.0, 0.0], [x, 1.0, 0.0]];
        let mesh = super::Mesh::new((0..4).flat_map(|i| square(f64::from(i))).flatten().collect()).expect("a mesh");
        let region = |support: Vec<usize>| super::painting::Region {
            surface: untessellator_core::surface::Surface::Plane { origin: [0.0; 3], normal: [0.0, 0.0, 1.0] },
            support,
            tol: 0.01,
            kept: false,
            cloud: Vec::new(),
            weak: false,
        };
        // two squares each, the second shared: six edges round each region; the fourth square's region shares none
        let regions = [region(vec![0, 1, 2, 3]), region(vec![2, 3, 4, 5]), region(vec![6, 7])];
        let sharing = super::sharing_of(&mesh, &regions);
        assert_eq!(sharing.iter().map(|v| v.support[0]).collect::<Vec<_>>(), [0, 2]);
        let out = super::overlaps_of(&mesh, &sharing);
        assert_eq!(out.len(), 12 * 24);
        assert!(super::sharing_of(&mesh, &[region(vec![0, 1, 2, 3]), region(vec![4, 5, 6, 7])]).is_empty());
    }

    #[test]
    fn finds_the_sample_brackets_planes() {
        let data = include_bytes!("../../../testdata/SampleBracket.stl");
        let (owner, info) = super::detect_planes(data, None, None).expect("detected");
        let planes = owner.iter().filter(|&&o| o != u32::MAX).map(|&o| o as usize).max().map_or(0, |m| m + 1);
        assert!(planes > 0, "{info}");
        assert!(info.contains(&format!("\"planes\":{planes},")), "{info}");
    }

    #[test]
    fn reads_how_alike_facets_side_by_side_are() {
        // two squares along x, the second twice as long, two facets each
        let strip = [[0.0, 1.0], [1.0, 3.0]].iter().flat_map(|&[x, y]| [x, 0., 0., y, 0., 0., y, 1., 0., x, 0., 0., y, 1., 0., x, 1., 0.]).collect();
        let mesh = super::Mesh::new(strip).unwrap();
        let (sides, ..) = super::likeness_of(&mesh).unwrap();
        // a square's halves are the same; across the squares' shared side, the facets' own score; none at the border
        assert_eq!((sides[0][2], sides[1][0]), (1.0, 1.0));
        let across = untessellator_core::similarity::score(&mesh, 0, 3) as f32;
        assert!(across < 1.0);
        assert_eq!((sides[0][1], sides[3][2]), (across, across));
        assert!([sides[0][0], sides[1][1], sides[2][1]].iter().all(|s| s.is_nan()));
        // every neighbour of a real part is met across a side
        let bracket = super::mesh_of(include_bytes!("../../../testdata/SampleBracket.stl")).unwrap();
        let (sides, like, info) = super::likeness_of(&bracket).unwrap();
        for (s, beside) in sides.iter().zip(&bracket.adjacency) {
            assert_eq!(s.iter().filter(|s| (0.0..=1.0).contains(*s)).count(), beside.len());
        }
        // the groups the page draws: each facet in one, the best first, their perimeters' sides all given
        assert_eq!(like.groups.iter().map(|g| g.facets).sum::<usize>(), bracket.count);
        assert!(like.groups.windows(2).all(|g| g[0].value() >= g[1].value()));
        assert_eq!(like.perimeters.iter().map(|p| p.sides).sum::<usize>(), like.outlines.len());
        assert!(info.starts_with(&format!("{{\"facets\":{},", bracket.count)), "{info}");
    }

    #[test]
    fn a_broken_file_is_an_error() {
        assert!(super::run(b"solid nothing", &super::asked(None, None, 1), None, &|_| {}).is_err());
    }

    #[test]
    fn reads_the_triangles_of_an_stl_and_an_openctm_file() {
        // the preview's facets, nine numbers each, as many as the mesh the painting reads
        let data = include_bytes!("../../../testdata/SampleBracket.stl");
        let corners = super::triangles_of(data).unwrap();
        assert!(corners.len().is_multiple_of(9));
        assert_eq!(corners.len() / 9, super::mesh_of(data).unwrap().count);
        // an OpenCTM file (in the stls_collection submodule, when checked out)
        let ctm = concat!(env!("CARGO_MANIFEST_DIR"), "/../../stls_collection/unannotated/gears/stlhardwareparts_pawl.ctm");
        if let Ok(data) = std::fs::read(ctm) {
            let corners = super::triangles_of(&data).unwrap();
            assert!(!corners.is_empty() && corners.len().is_multiple_of(9));
            assert_eq!(corners.len() / 9, super::mesh_of(&data).unwrap().count);
        }
        assert!(super::triangles_of(b"OCTM").is_err());
    }
}
