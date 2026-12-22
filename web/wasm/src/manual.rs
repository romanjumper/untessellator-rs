//! Experimental: manual painting. The page opens the input once (`manual_open`: the mesh read and its tolerances found
//! as the flow's steps 1 and 2 find them), then each facet clicked is explored from (`manual_explore`: one walk of an
//! explorer, painting::Classic or painting::ExplorerNg, leaving the facets earlier walks took; the second takes them too if
//! asked), its facets a region
//! of their own. In the debug build (the `steps` feature) a walk may be recorded event by event, as the debugger's
//! recording is (debug.rs): steps, step_lists and step_times.
//!
//! Outputs: `manual_ptr`/`manual_len`, the last walk's facets (little-endian u32, in order), and the info (JSON).

use super::{esc, mesh_of, page_clock, state};
use std::sync::{Mutex, MutexGuard, PoisonError};
use untessellator_core::measurements::FaceTol;
use untessellator_core::mesh::Mesh;
use untessellator_core::painting::{self, Classic, Explorer, ExplorerNg};
use untessellator_core::surface::Surface;
use untessellator_core::watch::Watch;
use untessellator_core::{bends, pipeline};

/// The mesh opened, its face tolerance, each facet's region (usize::MAX: none yet; no seed taken on it), the one a walk
/// stops at (none where only weak regions hold it: painting::Region::weak) and the regions made.
struct Manual {
    mesh: Mesh,
    face: FaceTol,
    owner: Vec<usize>,
    walls: Vec<usize>,
    regions: usize,
}

static MANUAL: Mutex<Option<Manual>> = Mutex::new(None);

fn manual() -> MutexGuard<'static, Option<Manual>> {
    MANUAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Opens the input for manual painting: `tol` the point tolerance, `face` the face tolerance (mm; 0 or less: found as
/// the flow finds them, from the bends, then the tolerance game). 0 when opened (info: the facets, the tolerances), 1
/// on an error (info: {"error": ...}).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn manual_open(tol: f64, face: f64) -> u32 {
    let given = |x: f64| (x.is_finite() && x > 0.0).then_some(x);
    let data = std::mem::take(&mut state().input);
    let t0 = page_clock();
    let out = open(&data, given(tol), given(face));
    let secs = page_clock() - t0;
    let mut st = state();
    st.manual = Vec::new();
    match out {
        Ok((m, said)) => {
            st.info = format!("{{\"facets\":{},\"tol\":{},\"tolerances\":\"{}\",\"seconds\":{secs}}}", m.mesh.count, m.mesh.exact(), esc(&said))
                .into_bytes();
            *manual() = Some(m);
            0
        }
        Err(e) => {
            *manual() = None;
            st.info = format!("{{\"error\":\"{}\"}}", esc(&e)).into_bytes();
            1
        }
    }
}

/// The mesh of `data` at the flow's tolerances (its steps 1 and 2, each where none is given) and how a reader says them.
fn open(data: &[u8], tol: Option<f64>, face: Option<f64>) -> Result<(Manual, String), String> {
    let Opened { mesh, settings, said, .. } = opened(data, tol, face)?;
    let owner = vec![usize::MAX; mesh.count];
    let walls = owner.clone();
    Ok((Manual { face: settings.face_tol(), mesh, owner, walls, regions: 0 }, said))
}

/// A mesh opened to be painted by hand, at the flow's tolerances: the settings with its face tolerance, how a reader says
/// them, and whether the point tolerance was read from the mesh's bends.
pub(crate) struct Opened {
    pub mesh: Mesh,
    pub settings: painting::Settings,
    pub said: String,
    pub from_bends: bool,
}

/// The mesh of `data` at the flow's tolerances (its steps 1 and 2, each where none is given: the bends, then the
/// tolerance game). For manual painting and the Edit state from the input (edit.rs).
pub(crate) fn opened(data: &[u8], tol: Option<f64>, face: Option<f64>) -> Result<Opened, String> {
    let watch = Watch::none();
    let mut mesh = mesh_of(data)?;
    let mut settings = painting::Settings { face_tol: face, ..painting::Settings::default() };
    let mut from_bends = false;
    if let Some(t) = tol {
        mesh.set_tolerance(t)?;
    }
    if tol.is_none() || face.is_none() {
        let (_, both) = bends::auto_tolerances(&mesh, &watch).map_err(|e| e.to_string())?;
        if let Some((point, floor)) = both {
            if tol.is_none() {
                mesh.set_tolerance(point)?;
                from_bends = true;
            }
            if face.is_none() {
                settings.face_floor = Some(floor.max(mesh.exact()));
            }
        }
    }
    if tol.is_none() {
        painting::calibrate(&mut mesh, true, &mut settings, &watch).map_err(|e| e.to_string())?;
    }
    let said = pipeline::tolerances(&mesh, &settings);
    Ok(Opened { mesh, settings, said, from_bends })
}

/// Explores from facet `seed` with explorer `which` (0: the classic walk, 1: the NG walk, 2: the NG walk
/// taking the facets of earlier walks too; with 4 added, weak regions leave their facets open, else they fence as the others), the facets earlier walks took left
/// out but for 2 (and but those only weak regions took, with 4: open to later walks, though no seed is taken on them); its facets a new region. `record` (the debug build
/// only; 0: not): the walk recorded event by event (steps, step_lists, step_times; the info's fields as `steps`'s).
/// 0 when explored (manual and info set: the region, the kind, the surface and its numbers `p`, the facets, the
/// seconds), 1 on an error
/// (info: {"error": ...}).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn manual_explore(seed: f64, which: u32, record: u32) -> u32 {
    let mut guard = manual();
    let fail = |e: String| {
        let mut st = state();
        st.manual = Vec::new();
        st.info = format!("{{\"error\":\"{}\"}}", esc(&e)).into_bytes();
        1
    };
    let Some(m) = guard.as_mut() else { return fail("no mesh opened for manual painting".into()) };
    let t = if seed.is_finite() && seed >= 0.0 { seed as usize } else { usize::MAX };
    if t >= m.mesh.count {
        return fail(format!("no facet {seed}"));
    }
    if m.owner[t] != usize::MAX {
        return fail(format!("facet {t} is region {}'s already", m.owner[t]));
    }
    let fences = which & 4 == 0;
    let which = which & 3;
    let explorer: &dyn Explorer = match which {
        1 => &ExplorerNg { overlap: false, weak_fences: fences, barriers: None },
        2 => &ExplorerNg { overlap: true, weak_fences: fences, barriers: None },
        _ => &Classic,
    };
    let name = if matches!(which, 1 | 2) { "ng" } else { "classic" };
    warm(explorer, t, m, record != 0);
    let t0 = page_clock();
    let (got, fields) = walk(explorer, t, m, record != 0);
    let secs = page_clock() - t0;
    let region = m.regions;
    let mut mine = Vec::with_capacity(got.facets.len());
    for &f in &got.facets {
        let (Some(o), Some(w)) = (m.owner.get_mut(f), m.walls.get_mut(f)) else { continue };
        let open = *w == usize::MAX;
        if *o == usize::MAX {
            *o = region;
        }
        if open && (!got.weak || fences) {
            *w = region;
        }
        if open || which == 2 {
            mine.push(f);
        }
    }
    m.regions += 1;
    let mut st = state();
    st.manual = mine.iter().flat_map(|&f| (f as u32).to_le_bytes()).collect();
    st.info = format!(
        "{{\"region\":{region},\"seed\":{t},\"explorer\":\"{name}\",\"kind\":\"{}\",\"surface\":{},\"p\":[{}],\"facets\":{},\"weak\":{},\"seconds\":{secs}{fields}}}",
        got.surface.kind().name(),
        surface_json(&got.surface),
        numbers(&got.surface).iter().map(|&x| num(x)).collect::<Vec<_>>().join(","),
        mine.len(),
        got.weak
    )
    .into_bytes();
    0
}

/// A walk to be recorded walked (and recorded) once before, its recording dropped: the browser compiles each of the
/// module's functions as it is first called, which takes longer than a short walk's own work and would show as gaps in
/// its times. The fits made on the mesh are set aside meanwhile, so the walk recorded makes its own.
#[cfg(feature = "steps")]
fn warm(explorer: &dyn Explorer, t: usize, m: &mut Manual, record: bool) {
    if record {
        let fits = std::mem::take(&mut m.mesh.fits);
        walk(explorer, t, m, true);
        m.mesh.fits = fits;
    }
}

/// Nothing to warm (no recording in this build).
#[cfg(not(feature = "steps"))]
fn warm(_explorer: &dyn Explorer, _t: usize, _m: &mut Manual, _record: bool) {}

/// The walk, recorded when `record` is asked of the debug build: what it explored and the recording's info fields
/// (",..." or nothing).
#[cfg(feature = "steps")]
fn walk(explorer: &dyn Explorer, t: usize, m: &Manual, record: bool) -> (painting::Explored, String) {
    use untessellator_core::steps::{Steps, Window};
    use untessellator_core::watch::Progress;
    if !record {
        return (explorer.explore(t, &m.mesh, &m.walls, m.face, m.mesh.exact(), &Watch::none()), String::new());
    }
    // the clock read at every event: a walk's are few, and each then stands where it was made
    let recorder = Steps::new(Window::ALL, 1, 5_000_000);
    let (never, told) = (|| false, |_: Progress<'_>| {});
    let watch = Watch::new(&never, &told).with_clock(&page_clock).with_steps(&recorder);
    let got = explorer.explore(t, &m.mesh, &m.walls, m.face, m.mesh.exact(), &watch);
    drop(watch);
    let recorded = recorder.into_recorded();
    let fields = super::debug::kept(&mut state(), &recorded);
    (got, format!(",\"recorded\":true,{fields}"))
}

/// The walk (no recording in this build).
#[cfg(not(feature = "steps"))]
fn walk(explorer: &dyn Explorer, t: usize, m: &Manual, _record: bool) -> (painting::Explored, String) {
    (explorer.explore(t, &m.mesh, &m.walls, m.face, m.mesh.exact(), &Watch::none()), String::new())
}

/// Every region of manual painting let go: each facet free again.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn manual_reset() {
    if let Some(m) = manual().as_mut() {
        m.owner.fill(usize::MAX);
        m.walls.fill(usize::MAX);
        m.regions = 0;
    }
    state().manual = Vec::new();
}

/// `s` as JSON: its parameters by name (the report's).
pub(crate) fn surface_json(s: &Surface) -> String {
    let v3 = |v: [f64; 3]| format!("[{},{},{}]", num(v[0]), num(v[1]), num(v[2]));
    match *s {
        Surface::Plane { origin, normal } => format!("{{\"origin\":{},\"normal\":{}}}", v3(origin), v3(normal)),
        Surface::Cylinder { axis, point, radius } => format!("{{\"axis\":{},\"point\":{},\"radius\":{}}}", v3(axis), v3(point), num(radius)),
        Surface::Cone { axis, apex, half_angle } => {
            format!("{{\"axis\":{},\"apex\":{},\"halfAngleDeg\":{}}}", v3(axis), v3(apex), num(half_angle.to_degrees()))
        }
        Surface::Sphere { center, radius } => format!("{{\"center\":{},\"radius\":{}}}", v3(center), num(radius)),
        Surface::Torus { axis, center, major, minor } => {
            format!("{{\"axis\":{},\"center\":{},\"majorRadius\":{},\"minorRadius\":{}}}", v3(axis), v3(center), num(major), num(minor))
        }
    }
}

/// `s`'s numbers as the page's views measure with them (debug.rs's order): a plane's origin and normal; a sphere's
/// centre and radius; a cylinder's, cone's or torus's axis, point (apex, centre), then its radius (half angle, major
/// radius) and minor radius.
pub(crate) fn numbers(s: &Surface) -> [f64; 8] {
    match *s {
        Surface::Plane { origin: o, normal: n } => [o[0], o[1], o[2], n[0], n[1], n[2], 0.0, 0.0],
        Surface::Cylinder { axis: a, point: p, radius } => [a[0], a[1], a[2], p[0], p[1], p[2], radius, 0.0],
        Surface::Cone { axis: a, apex: p, half_angle } => [a[0], a[1], a[2], p[0], p[1], p[2], half_angle, 0.0],
        Surface::Sphere { center: c, radius } => [c[0], c[1], c[2], radius, 0.0, 0.0, 0.0, 0.0],
        Surface::Torus { axis: a, center: c, major, minor } => [a[0], a[1], a[2], c[0], c[1], c[2], major, minor],
    }
}

/// A number for JSON: null where it is not finite.
pub(crate) fn num(x: f64) -> String {
    if x.is_finite() { format!("{x}") } else { "null".into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explores_the_sample_bracket_facet_by_facet() {
        let _alone = super::super::alone();
        state().input = std::fs::read("../../testdata/SampleBracket.stl").expect("the sample");
        assert_eq!(manual_open(0.0, 0.0), 0, "{}", String::from_utf8_lossy(&state().info));
        assert_eq!(manual_explore(0.0, 0, 0), 0, "{}", String::from_utf8_lossy(&state().info));
        let first = state().manual.len() / 4;
        assert!(first > 0);
        // the same facet again: taken
        assert_eq!(manual_explore(0.0, 1, 0), 1);
        // the NG walk from the last facet, then everything let go
        let last = manual().as_ref().map_or(0, |m| m.mesh.count - 1);
        assert_eq!(manual_explore(last as f64, 1, 1), 0, "{}", String::from_utf8_lossy(&state().info));
        let info = String::from_utf8_lossy(&state().info).to_string();
        assert!(info.contains("\"explorer\":\"ng\""), "{info}");
        manual_reset();
        assert_eq!(manual_explore(0.0, 0, 0), 0);
        assert_eq!(state().manual.len() / 4, first);
    }
}
