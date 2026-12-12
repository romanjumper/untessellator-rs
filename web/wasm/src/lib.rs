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
//! painted group its facet is in (u32; u32::MAX for none).
//!
//! `triangles()` reads the input alone (STL or OpenCTM) for the page's preview: `triangles_ptr`/`triangles_len`, each
//! facet's three corners as nine little-endian f32, in the order every other output counts the facets.
//!
//! Experimental (the page's experimental bar): `planes`, `edges` and `fields` run the plane detection (PD), the edge
//! detection (ED) and the potential fields (PF) alone; see each. `planes(tol)` runs the plane detection alone (PD: untessellator_core::plane_detection) on the
//! input, as the CI's plane check does: at the tolerance given, else the bends'. Its outputs: `planes_ptr`/
//! `planes_len` (each facet's plane, a little-endian u32; u32::MAX for none) and the info (JSON).
//!
//! The debug build (the `steps` feature: pkg/untessellator_web_debug.wasm) adds `steps(..)`: the painting recorded
//! decision by decision for the page's debugger (see debug.rs).
//!
//! Exported by name, with plain numbers only, so no glue is needed: the page asks for an input buffer
//! (`input(len)`: where to write the file's bytes in the module's memory), writes the file there, calls
//! `paint(tol, face)`, then reads each output by its pointer and length (`glb_ptr`/`glb_len`, `report_ptr`/
//! `report_len`, `info_ptr`/`info_len`). Every buffer stays where it is until the next call that changes it.
#![deny(unsafe_code)]

#[cfg(feature = "steps")]
pub mod debug;

use std::sync::{Mutex, MutexGuard, PoisonError};
use untessellator_core::pipeline::{self, Options, Untessellated};
use untessellator_core::watch::{Progress, Watch};
use untessellator_core::{bends, edge_detection, mesh::Mesh, painting, plane_detection, potential_field, scaffold::Trace, similarity};
use untessellator_export::{ctm, report, stl};

/// The buffers the page reads and writes.
struct State {
    input: Vec<u8>,
    glb: Vec<u8>,
    report: Vec<u8>,
    info: Vec<u8>,
    planes: Vec<u8>,
    edges: Vec<u8>,
    fields: Vec<u8>,
    triangles: Vec<u8>,
    clouds: Vec<u8>,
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
    edges: Vec::new(),
    fields: Vec::new(),
    triangles: Vec::new(),
    clouds: Vec::new(),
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

/// Paints the input: `tol` the point tolerance (mm; 0 or less: read from the mesh's bends, then the tolerance game),
/// `face` the face tolerance (mm; 0 or less: each chord's own sag, at least the floor read from the bends). 0 when
/// painted (glb, report and info set), 1 on an error (info: {"error": ...}).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn paint(tol: f64, face: f64) -> u32 {
    let given = |x: f64| (x.is_finite() && x > 0.0).then_some(x);
    let data = std::mem::take(&mut state().input);
    let out = run(&data, given(tol), given(face), Some(&page_clock), &page_tell);
    let mut st = state();
    match out {
        Ok((glb, report, info, clouds)) => {
            st.glb = glb;
            st.clouds = clouds;
            st.report = report.into_bytes();
            st.info = info.into_bytes();
            0
        }
        Err(e) => {
            st.glb = Vec::new();
            st.clouds = Vec::new();
            st.report = Vec::new();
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

/// Experimental: the edge detection on the input ([`detect_edges`]): `tol` the point tolerance for the planes (mm; 0 or
/// less: the bends'), `with_planes` 1 to detect the planes first and add their outlines, `min_angle` the crease angle
/// (degrees; 0 or less: 30). 0 when detected (edges, planes and info set), 1 on an error (info: {"error": ...}).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edges(tol: f64, with_planes: u32, min_angle: f64) -> u32 {
    let given = (tol.is_finite() && tol > 0.0).then_some(tol);
    let data = std::mem::take(&mut state().input);
    let out = detect_edges(&data, given, with_planes != 0, min_angle, Some(&page_clock));
    let mut st = state();
    match out {
        Ok((edges, owner, info)) => {
            st.edges = edges;
            st.planes = owner.iter().flat_map(|o| o.to_le_bytes()).collect();
            st.info = info.into_bytes();
            0
        }
        Err(e) => {
            st.edges = Vec::new();
            st.planes = Vec::new();
            st.info = format!("{{\"error\":\"{}\"}}", esc(&e)).into_bytes();
            1
        }
    }
}

/// Experimental: the potential fields on the input ([`potential_fields`]), the walls found as [`edges`] finds them.
/// 0 when made (fields, edges, planes and info set), 1 on an error (info: {"error": ...}).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn fields(tol: f64, with_planes: u32, min_angle: f64) -> u32 {
    let given = (tol.is_finite() && tol > 0.0).then_some(tol);
    let data = std::mem::take(&mut state().input);
    let out = potential_fields(&data, given, with_planes != 0, min_angle, Some(&page_clock));
    let mut st = state();
    match out {
        Ok((fields, edges, owner, info)) => {
            st.fields = fields;
            st.edges = edges;
            st.planes = owner.iter().flat_map(|o| o.to_le_bytes()).collect();
            st.info = info.into_bytes();
            0
        }
        Err(e) => {
            st.fields = Vec::new();
            st.edges = Vec::new();
            st.planes = Vec::new();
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
    edges_ptr, edges_len, edges;
    fields_ptr, fields_len, fields;
    triangles_ptr, triangles_len, triangles;
    clouds_ptr, clouds_len, clouds;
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
    let mut found = plane_detection::planes(&mesh, &free, &similarity::Settings::default(), &watch).map_err(|e| e.to_string())?;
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

/// Experimental: the edge detection (ED: untessellator_core::edge_detection) on the file's bytes: every edge whose
/// facets turn apart by `min_angle` degrees or more, every open edge, and (`with_planes`: the plane detection first, at
/// the tolerance given, else the bends') every edge of a plane's outline. Each edge as 28 bytes (its two ends, six
/// little-endian f32, then a u32 of what it is: 1 a crease, 2 a plane's outline, 4 open); each facet's plane when
/// planes were detected (as [`detect_planes`]; else none); the info (JSON).
pub fn detect_edges(
    data: &[u8],
    tol: Option<f64>,
    with_planes: bool,
    min_angle: f64,
    clock: Option<&(dyn Fn() -> f64 + Sync)>,
) -> Result<(Vec<u8>, Vec<u32>, String), String> {
    edges_on(data, tol, with_planes, min_angle, clock).map(|(_, _, _, out, owner, info)| (out, owner, info))
}

/// What [`edges_on`] gives: the mesh, the planes (none without), the edges, their bytes, each facet's plane, the info.
type Edged = (Mesh, Vec<plane_detection::Plane>, Vec<edge_detection::FoundEdge>, Vec<u8>, Vec<u32>, String);

/// [`detect_edges`], with the mesh, the planes and the edges found too.
fn edges_on(data: &[u8], tol: Option<f64>, with_planes: bool, min_angle: f64, clock: Option<&(dyn Fn() -> f64 + Sync)>) -> Result<Edged, String> {
    let mesh = mesh_of(data)?;
    let (mesh, found, owner, planes_info) =
        if with_planes { planes_on(mesh, tol, clock)? } else { (mesh, Vec::new(), Vec::new(), "null".to_string()) };
    let settings = edge_detection::Settings {
        min_angle: if min_angle.is_finite() && min_angle > 0.0 { min_angle } else { edge_detection::Settings::default().min_angle },
    };
    let t0 = clock.map(|c| c());
    let edges = edge_detection::edges(&mesh, with_planes.then_some(&found[..]), &settings, &Watch::none()).map_err(|e| e.to_string())?;
    let seconds = clock.zip(t0).map(|(c, t0)| c() - t0);
    let mut out = Vec::with_capacity(edges.len() * 28);
    for e in &edges {
        for p in e.ends {
            for x in p {
                out.extend((x as f32).to_le_bytes());
            }
        }
        let kind = u32::from(e.crease) | (u32::from(e.plane_outline) << 1) | (u32::from(e.open) << 2);
        out.extend(kind.to_le_bytes());
    }
    let count = |f: fn(&edge_detection::FoundEdge) -> bool| edges.iter().filter(|e| f(e)).count();
    let num = |x: Option<f64>| x.filter(|v| v.is_finite()).map_or("null".to_string(), |v| format!("{v:e}"));
    let info = format!(
        "{{\"triangles\":{},\"minAngle\":{},\"edges\":{},\"creases\":{},\"outlines\":{},\"both\":{},\"open\":{},\"seconds\":{},\"planes\":{planes_info}}}",
        mesh.count,
        num(Some(settings.min_angle)),
        edges.len(),
        count(|e| e.crease),
        count(|e| e.plane_outline),
        count(|e| e.crease && e.plane_outline),
        count(|e| e.open),
        num(seconds)
    );
    Ok((mesh, found, edges, out, owner, info))
}

/// Experimental: the potential fields (PF: untessellator_core::potential_field) from the walls the edge detection finds
/// ([`detect_edges`], with its arguments; `with_planes`: the planes' facets left out of the fields, their outlines walls): each facet's jumps to the nearest wall and its shortest distance to one,
/// 8 bytes a facet (a little-endian u32, u32::MAX none; then an f32, infinite none); the edges, each facet's plane and
/// the info (JSON: the edge detection's, and the fields' largest values, the facets they reach and their seconds).
#[allow(clippy::type_complexity, reason = "the fields' bytes, the edges' bytes, each facet's plane and the info")]
pub fn potential_fields(
    data: &[u8],
    tol: Option<f64>,
    with_planes: bool,
    min_angle: f64,
    clock: Option<&(dyn Fn() -> f64 + Sync)>,
) -> Result<(Vec<u8>, Vec<u8>, Vec<u32>, String), String> {
    let (mesh, planes, walls, edges, owner, edges_info) = edges_on(data, tol, with_planes, min_angle, clock)?;
    let t0 = clock.map(|c| c());
    // the planes' facets left out of the fields (with_planes: their outlines are walls too)
    let f = potential_field::fields(&mesh, &walls, with_planes.then_some(&planes[..]), &Watch::none()).map_err(|e| e.to_string())?;
    let on_planes: usize = planes.iter().map(|p| p.facets.len()).sum();
    let seconds = clock.zip(t0).map(|(c, t0)| c() - t0);
    let mut out = Vec::with_capacity(mesh.count * 8);
    for (j, d) in f.jumps.iter().zip(&f.distance) {
        out.extend(j.to_le_bytes());
        out.extend((*d as f32).to_le_bytes());
    }
    let reached = f.jumps.iter().filter(|&&j| j != u32::MAX).count();
    let max_jumps = f.jumps.iter().filter(|&&j| j != u32::MAX).max().copied().unwrap_or(0);
    let max_distance = f.distance.iter().filter(|d| d.is_finite()).fold(0.0f64, |m, &d| m.max(d));
    let num = |x: Option<f64>| x.filter(|v| v.is_finite()).map_or("null".to_string(), |v| format!("{v:e}"));
    let info = format!(
        "{{\"triangles\":{},\"walls\":{},\"reached\":{reached},\"onPlanes\":{on_planes},\"maxJumps\":{max_jumps},\"maxDistance\":{},\"diagonal\":{},\"seconds\":{},\"edges\":{edges_info}}}",
        mesh.count,
        walls.len(),
        num(Some(max_distance)),
        num(Some(mesh.diagonal)),
        num(seconds)
    );
    Ok((out, edges, owner, info))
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
fn run_with_watch(data: &[u8], tol: Option<f64>, face: Option<f64>, watch: &Watch) -> Result<usize, String> {
    let positions = if ctm::is_ctm(data) { ctm::parse(data)? } else { stl::parse(data)? };
    if positions.is_empty() {
        return Err("no facets in the file".into());
    }
    let mesh = Mesh::new_watched(positions, watch).map_err(|e| e.to_string())?;
    let count = mesh.count;
    let options = Options { tol, settings: painting::Settings { face_tol: face, ..painting::Settings::default() }, solid: false };
    pipeline::untessellate(mesh, &options, watch, &Trace::off()).map_err(|e| e.to_string())?;
    Ok(count)
}

pub fn run(
    data: &[u8],
    tol: Option<f64>,
    face: Option<f64>,
    clock: Option<&(dyn Fn() -> f64 + Sync)>,
    tell: &(dyn Fn(&str) + Sync),
) -> Result<(Vec<u8>, String, String, Vec<u8>), String> {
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
    let options = Options { tol, settings: painting::Settings { face_tol: face, ..painting::Settings::default() }, solid: false };
    let Untessellated { mesh, settings, bends, no_chords, painted, deviation: dev, regions, .. } =
        pipeline::untessellate(mesh, &options, &watch, &Trace::off()).map_err(|e| e.to_string())?;
    let from_bends = bends.is_some() && !no_chords;
    // no clock here: the page times the painting
    let report = report::report_json("part", &mesh, &painted, &dev, 0.0, watch.peak(), watch.quota());
    let glb = report::glb(&mesh, &painted, &dev);
    let num = |x: Option<f64>| x.filter(|v| v.is_finite()).map_or("null".to_string(), |v| format!("{v:e}"));
    let info = format!(
        "{{\"triangles\":{},\"diagonal\":{},\"tol\":{},\"tolRel\":{},\"tolGiven\":{},\"faceTol\":{},\"faceFloor\":{},\"fromBends\":{},\"steps\":[{}]}}",
        mesh.count,
        num(Some(mesh.diagonal)),
        num(Some(mesh.exact())),
        num(Some(mesh.on_rel)),
        tol.is_some(),
        num(settings.face_tol),
        num(settings.face_floor),
        from_bends,
        steps.into_inner().unwrap_or_else(PoisonError::into_inner).join(",")
    );
    Ok((glb, report, info, clouds_of(&mesh, &regions, &painted.owner)))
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
        let (glb, report, info, clouds) = super::run(data, None, None, Some(&clock), &tell).expect("painted");
        // the regions' clouds: 20 bytes a point, some points, each at most 64 to a region
        assert!(!clouds.is_empty() && clouds.len().is_multiple_of(20));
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
    fn finds_the_sample_brackets_planes() {
        let data = include_bytes!("../../../testdata/SampleBracket.stl");
        let (owner, info) = super::detect_planes(data, None, None).expect("detected");
        let planes = owner.iter().filter(|&&o| o != u32::MAX).map(|&o| o as usize).max().map_or(0, |m| m + 1);
        assert!(planes > 0, "{info}");
        assert!(info.contains(&format!("\"planes\":{planes},")), "{info}");
    }

    #[test]
    fn finds_the_sample_brackets_edges_with_and_without_its_planes() {
        let data = include_bytes!("../../../testdata/SampleBracket.stl");
        let (alone, none, info) = super::detect_edges(data, None, false, 30.0, None).expect("detected");
        assert!(!alone.is_empty() && alone.len().is_multiple_of(28) && none.is_empty(), "{info}");
        assert!(info.contains("\"planes\":null"), "{info}");
        let (with, owner, info) = super::detect_edges(data, None, true, 30.0, None).expect("detected");
        // the planes' outlines added to the creases
        assert!(with.len() >= alone.len() && !owner.is_empty(), "{info}");
        assert!(info.contains("\"planes\":{"), "{info}");
    }

    #[test]
    fn makes_the_sample_brackets_fields() {
        let data = include_bytes!("../../../testdata/SampleBracket.stl");
        let (fields, edges, _, info) = super::potential_fields(data, None, true, 30.0, None).expect("made");
        assert!(!edges.is_empty() && fields.len().is_multiple_of(8), "{info}");
        // some facet a wall bounds (0 jumps), and one farther
        let jumps: Vec<u32> = fields.as_chunks::<8>().0.iter().map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        assert!(jumps.contains(&0) && jumps.iter().any(|&j| j > 0 && j != u32::MAX), "{info}");
    }

    #[test]
    fn a_broken_file_is_an_error() {
        assert!(super::run(b"solid nothing", None, None, None, &|_| {}).is_err());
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
