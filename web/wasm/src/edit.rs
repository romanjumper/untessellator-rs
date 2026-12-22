//! The Edit state's editor (the page's edit.js): a painting made or changed by hand, then applied as the painting kept.
//! Opened from the painting kept (`edit_from_painting`: each group on a surface a region, its surface, its tolerance,
//! its facets; the facets of the groups with none unpainted) or from the input (`edit_open(tol, face)`: the mesh at the
//! flow's tolerances, as manual painting opens it, nothing painted). Then, each one step to undo:
//! - `edit_bucket(facet)`: one NG walk from an unpainted facet over the unpainted facets (painting::ExplorerNg, as
//!   manual painting's walk), its facets a new region on the walk's surface; the seams the page drew (`seams`) are
//!   barriers it steps across nowhere (painting::Barriers);
//! - `edit_brush(facet, x, y, z, radius, target)` while the button is held: the facets round the point hit (their
//!   centroids within `radius` of it, reached from the facet hit across its edges) painted into region `target` (-1: a
//!   new one, made at the stroke's first call; -2: unpainted, the eraser), the facets other regions hold taken too;
//!   `edit_stroke_end(kind)` once released: each region that gained or lost facets fitted again as its own kind from its
//!   surface (fit_ng::refit_region_why, else the search fit_ng::fit_region_why; both refused: its surface kept), a
//!   region left with none gone; a new region fitted as `kind` (refused: the stroke undone), or as the kind the NG walk
//!   reads on the stroke's facets alone (`kind` 0, Auto; that fit refused: the walk's own surface);
//! - `edit_remove(region)`, `edit_retype(region, kind, seed)` (refused: nothing changed, why said), `edit_clear()`,
//!   `edit_discard()` (back to the painting as it was opened), `edit_undo()`, `edit_redo()`;
//! - `edit_remove_demoted()`: the faces the solid of the painting opened demoted to facets (brep's demotions: faces
//!   on a surface whose neighbours' surfaces do not meet near the mesh) unpainted, as the eraser unpaints them, each
//!   region that lost facets fitted again, one left with none gone. Only a face whose facets are all still in the
//!   region that held them when the painting was opened, that region still on the surface it had then: a face whose
//!   region changed since is left, and said. Refused when no solid was built of the painting opened (lib.rs's
//!   `solid()`, while it is kept), or the editor was opened from the input. Info adds `demoted`: `faces` (the solid's
//!   demoted), `unpainted` (faces), `facets` (unpainted), `left` (faces whose region changed), `already` (faces with
//!   no facet painted).
//!
//! A region a hand made holds its facets within the mesh's tolerance; one taken from the painting keeps its own.
//! `edit_apply()` makes the regions a painting (painting::painted: each region's connected parts a group on its
//! surface, the facets no region holds groups with none), measured and judged as a painting's (lib.rs,
//! painting_output), which replaces the painting kept, its info's `edited` saying what the hand changed; the editor
//! goes. `edit_close()` lets it go with nothing applied.
//!
//! Each call answers 0 (done) or 1 (an error: info {"error": ...}). Its info (JSON): `said` (what it did, or why it did
//! nothing), `regions` (each region changed: `region` its number, `kind` (null while a new region's stroke is open),
//! `p` its surface's numbers (manual.rs's), `surface`, `tol`, `facets`, `worst` its farthest corner from its surface,
//! `group` the painting's group it was opened from, or null), `gone` (the regions no more), `count` (regions),
//! `unpainted` (facets), `undo` and `redo` (steps), `changed` (whether the painting differs from the one opened; not
//! said by a brush's call: null), and for a brush call `region` (the region it paints, -1 for the eraser). And
//! `edit_ptr`/`edit_len`: the facets it changed, each its number and its region now (two little-endian u32;
//! u32::MAX unpainted); opened, every facet a region holds.

use super::manual::{Opened, num, numbers, opened, surface_json};
use super::{Basis, Kept, State, esc, painting_output, state};
use untessellator_core::brep::Brep;
use untessellator_core::cloud::Cloud;
use untessellator_core::fit_ng::{fit_region_why, refit_region_why};
use untessellator_core::measurements::{self, FaceTol};
use untessellator_core::mesh::Mesh;
use untessellator_core::painting::{self, Explorer, ExplorerNg};
use untessellator_core::pipeline;
use untessellator_core::surface::{Kind, Surface};
use untessellator_core::watch::Watch;

/// No region: a facet unpainted.
const NONE: usize = usize::MAX;
/// How far a region's facets may lie from its surface for a fit to see them on it, x its tolerance: the walks' own reach
/// (painting::SHORT_REACH).
const REACH: f64 = 2.5;
/// The kinds by their numbers in the calls (0: Auto).
const KINDS: [Kind; 5] = [Kind::Plane, Kind::Cylinder, Kind::Cone, Kind::Sphere, Kind::Torus];

/// A region being edited: its surface (none while the stroke that makes it is open), the tolerance it holds its facets
/// within, its farthest corner from its surface, and the painting's group it was opened from.
#[derive(Clone, Debug, PartialEq)]
struct Region {
    surface: Option<Surface>,
    tol: f64,
    worst: f64,
    group: Option<usize>,
}

/// One step to undo: each facet's region before and after (in the order changed), each region's before and after.
#[derive(Default, Debug)]
struct Step {
    facets: Vec<(usize, usize, usize)>,
    regions: Vec<(usize, Option<Region>, Option<Region>)>,
}

/// A brush stroke under way: its changes so far, the region it made (if any) and the first facet painted into it, the
/// regions it touched.
#[derive(Default)]
struct Stroke {
    step: Step,
    made: Option<usize>,
    first: Option<usize>,
    touched: Vec<usize>,
}

/// The editing (see the module): each facet's region, the regions (by number; a region gone stays a None, so the
/// numbers hold through undo), how many facets each holds, the state opened, the steps to undo and redo.
pub struct Editor {
    /// The mesh opened from the input; none when opened from the painting kept (its mesh is the kept one's).
    own: Option<Mesh>,
    from_input: bool,
    face: FaceTol,
    /// The info and report's settings of a painting applied from the input.
    basis: Basis,
    owner: Vec<usize>,
    regions: Vec<Option<Region>>,
    counts: Vec<usize>,
    unpainted: usize,
    opened: (Vec<usize>, Vec<Option<Region>>),
    undo: Vec<Step>,
    redo: Vec<Step>,
    stroke: Option<Stroke>,
    /// The painting kept it was opened from (lib.rs's count of paintings kept); none from the input.
    serial: Option<u64>,
    // the brush's facets seen, by the call's stamp
    seen: Vec<u32>,
    stamp: u32,
}

/// The faces a solid demoted to facets (Brep::demotions), each as the mesh's facets it lies on (ascending), and which
/// painting kept the solid was built from (lib.rs's count of paintings kept; none: not known, so never used).
#[derive(Debug, Default)]
pub struct Demoted {
    pub(crate) serial: Option<u64>,
    faces: Vec<Vec<usize>>,
}

impl Demoted {
    /// None: no solid built.
    pub const fn empty() -> Demoted {
        Demoted { serial: None, faces: Vec::new() }
    }

    /// The faces `b` demoted, each as the facets of its mesh whose face (Brep::facet_face) is one of the facet faces
    /// it became; the painting it was built from not known yet.
    pub fn of(b: &Brep) -> Demoted {
        let mut which = vec![NONE; b.faces.len()];
        for (k, d) in b.demotions.iter().enumerate() {
            for &f in &d.faces {
                if let Some(w) = which.get_mut(f) {
                    *w = k;
                }
            }
        }
        let mut faces = vec![Vec::new(); b.demotions.len()];
        for (t, &f) in b.facet_face.iter().enumerate() {
            if let Some(&k) = which.get(f)
                && let Some(list) = faces.get_mut(k)
            {
                list.push(t);
            }
        }
        Demoted { serial: None, faces }
    }
}

/// What an operation did: its changes and what it says.
struct Done {
    step: Step,
    said: String,
    extra: String,
    changed: bool,
}

impl Done {
    fn said(said: impl Into<String>) -> Done {
        Done { step: Step::default(), said: said.into(), extra: String::new(), changed: true }
    }
}

impl Editor {
    fn new(own: Option<Mesh>, count: usize, face: FaceTol, basis: Basis) -> Editor {
        Editor {
            from_input: own.is_some(),
            own,
            face,
            basis,
            owner: vec![NONE; count],
            regions: Vec::new(),
            counts: Vec::new(),
            unpainted: count,
            opened: (Vec::new(), Vec::new()),
            undo: Vec::new(),
            redo: Vec::new(),
            stroke: None,
            serial: None,
            seen: vec![0; count],
            stamp: 0,
        }
    }

    /// Facet `t` into region `to` (NONE: unpainted), the change kept in `step`.
    fn set_owner(&mut self, t: usize, to: usize, step: &mut Step) {
        let from = self.owner[t];
        if from == to {
            return;
        }
        self.put_owner(t, to);
        step.facets.push((t, from, to));
    }

    fn put_owner(&mut self, t: usize, to: usize) {
        let from = self.owner[t];
        if from == NONE {
            self.unpainted -= 1;
        } else if let Some(c) = self.counts.get_mut(from) {
            *c = c.saturating_sub(1);
        }
        if to == NONE {
            self.unpainted += 1;
        } else if let Some(c) = self.counts.get_mut(to) {
            *c += 1;
        }
        self.owner[t] = to;
    }

    /// Region `r` set to `to`, the change kept in `step`.
    fn set_region(&mut self, r: usize, to: Option<Region>, step: &mut Step) {
        let from = self.regions[r].clone();
        if from == to {
            return;
        }
        self.regions[r] = to.clone();
        step.regions.push((r, from, to));
    }

    /// A new region's number (its region set by the caller).
    fn add_region(&mut self) -> usize {
        self.regions.push(None);
        self.counts.push(0);
        self.regions.len() - 1
    }

    /// `step` undone (`back`) or done again.
    fn replay(&mut self, step: &Step, back: bool) {
        if back {
            for &(t, from, _) in step.facets.iter().rev() {
                self.put_owner(t, from);
            }
            for (r, from, _) in step.regions.iter().rev() {
                self.regions[*r] = from.clone();
            }
        } else {
            for &(t, _, to) in &step.facets {
                self.put_owner(t, to);
            }
            for (r, _, to) in &step.regions {
                self.regions[*r] = to.clone();
            }
        }
    }

    /// Region `r`'s facets, ascending.
    fn facets_of(&self, r: usize) -> Vec<usize> {
        (0..self.owner.len()).filter(|&t| self.owner[t] == r).collect()
    }

    /// Whether the painting differs from the one opened.
    fn changed(&self) -> bool {
        let (owner, regions) = &self.opened;
        self.owner != *owner || self.regions.iter().enumerate().any(|(r, v)| regions.get(r).map_or(v.is_some(), |w| w != v))
    }

    /// How many regions differ from the painting opened (made, gone, refitted, or holding other facets).
    fn regions_changed(&self) -> usize {
        let (owner, regions) = &self.opened;
        let mut differs = vec![false; self.regions.len()];
        for (r, v) in self.regions.iter().enumerate() {
            differs[r] = regions.get(r).map_or(v.is_some(), |w| w != v);
        }
        for (&now, &was) in self.owner.iter().zip(owner) {
            if now != was {
                for r in [now, was] {
                    if let Some(d) = differs.get_mut(r) {
                        *d = true;
                    }
                }
            }
        }
        differs.iter().filter(|&&d| d).count()
    }

    /// The painting as it is now the one opened, to compare with and discard back to.
    fn seal(&mut self) {
        self.opened = (self.owner.clone(), self.regions.clone());
    }

    /// The regions alive.
    fn alive(&self) -> usize {
        self.regions.iter().filter(|v| v.is_some()).count()
    }
}

/// The farthest corner of `tris` from `s` (0 for none).
fn worst_of(mesh: &Mesh, tris: &[usize], s: &Surface) -> f64 {
    let mut worst = 0.0f64;
    for &t in tris {
        for k in 0..3 {
            worst = worst.max(s.distance(mesh.corner(t, k)).abs());
        }
    }
    worst
}

fn kind_named(k: Kind) -> &'static str {
    k.name()
}

/// The kind asked by its number (1 plane .. 5 torus; else none: Auto).
fn kind_asked(kind: u32) -> Option<Kind> {
    usize::try_from(kind).ok().and_then(|k| k.checked_sub(1)).and_then(|k| KINDS.get(k).copied())
}

/// The kind the NG walk reads from `seed` walking `tris` alone (every other facet fenced), and its surface.
fn walked(mesh: &Mesh, tris: &[usize], seed: usize, face: FaceTol) -> Surface {
    let mut walls = vec![0usize; mesh.count];
    for &t in tris {
        walls[t] = NONE;
    }
    // what was painted by hand is one region whatever seams cross it: no barriers
    let explorer = ExplorerNg { overlap: false, weak_fences: true, barriers: None };
    explorer.explore(seed, mesh, &walls, face, mesh.exact(), &Watch::none()).surface
}

/// `tris` fitted as `kind` (none: the kind the NG walk reads on them from `seed`, its fit as that kind, else the walk's
/// own surface), held within `tol`. Refused: why.
fn fit_as(mesh: &Mesh, tris: &[usize], kind: Option<Kind>, seed: usize, tol: f64, face: FaceTol) -> Result<Surface, String> {
    let reach = REACH * tol;
    match kind {
        Some(k) => fit_region_why(k, tris, mesh, reach, &Watch::none()).map(|f| f.surface).map_err(|r| r.why().to_string()),
        None => {
            let w = walked(mesh, tris, seed, face);
            Ok(fit_region_why(w.kind(), tris, mesh, reach, &Watch::none()).map_or(w, |f| f.surface))
        }
    }
}

/// A region's name as the page shows it: its kind, numbered from 1 (a new one's before its kind is known: Region).
fn name_of(r: usize, v: Option<&Region>) -> String {
    let kind = v.and_then(|v| v.surface).map_or("region", |s| kind_named(s.kind()));
    let mut c = kind.chars();
    let head: String = c.next().map(|c| c.to_ascii_uppercase()).into_iter().chain(c).collect();
    format!("{head} {}", r + 1)
}

/// Region `r` as the info says it.
fn region_json(ed: &Editor, r: usize) -> String {
    let Some(Some(v)) = ed.regions.get(r) else { return String::new() };
    let (kind, p, surface) = match &v.surface {
        Some(s) => (format!("\"{}\"", kind_named(s.kind())), numbers(s).iter().map(|&x| num(x)).collect::<Vec<_>>().join(","), surface_json(s)),
        None => ("null".into(), String::new(), "null".into()),
    };
    format!(
        "{{\"region\":{r},\"kind\":{kind},\"p\":[{p}],\"surface\":{surface},\"tol\":{},\"facets\":{},\"worst\":{},\"group\":{}}}",
        num(v.tol),
        ed.counts.get(r).copied().unwrap_or(0),
        num(v.worst),
        v.group.map_or("null".into(), |g| g.to_string())
    )
}

/// The page's answer to an operation `done` on `ed`: the facets changed (each with its region now) and the info.
fn answer(ed: &Editor, done: &Done, all: bool) -> (Vec<u8>, String) {
    let mut out = Vec::new();
    let put = |out: &mut Vec<u8>, t: usize, r: usize| {
        out.extend(u32::try_from(t).unwrap_or(u32::MAX).to_le_bytes());
        out.extend(u32::try_from(r).unwrap_or(u32::MAX).to_le_bytes());
    };
    let mut regions: Vec<usize> = done.step.regions.iter().map(|(r, ..)| *r).collect();
    if all {
        for (t, &r) in ed.owner.iter().enumerate() {
            if r != NONE {
                put(&mut out, t, r);
            }
        }
        regions = (0..ed.regions.len()).collect();
    } else {
        // each facet changed once, as it is now; the regions it left or joined (their counts changed)
        let mut listed = Vec::with_capacity(done.step.facets.len());
        for &(t, from, to) in &done.step.facets {
            listed.push(t);
            regions.extend([from, to].into_iter().filter(|&r| r != NONE));
        }
        listed.sort_unstable();
        listed.dedup();
        for t in listed {
            put(&mut out, t, ed.owner[t]);
        }
    }
    regions.sort_unstable();
    regions.dedup();
    let (alive, gone): (Vec<usize>, Vec<usize>) = regions.into_iter().partition(|&r| ed.regions.get(r).is_some_and(Option::is_some));
    let list: Vec<String> = alive.iter().map(|&r| region_json(ed, r)).collect();
    let gone: Vec<String> = if all { Vec::new() } else { gone.iter().map(|r| r.to_string()).collect() };
    let info = format!(
        "{{\"said\":\"{}\",\"regions\":[{}],\"gone\":[{}],\"count\":{},\"unpainted\":{},\"undo\":{},\"redo\":{},\"changed\":{}{}}}",
        esc(&done.said),
        list.join(","),
        gone.join(","),
        ed.alive(),
        ed.unpainted,
        ed.undo.len(),
        ed.redo.len(),
        if done.changed { ed.changed().to_string() } else { "null".into() },
        done.extra
    );
    (out, info)
}

/// Runs `op` on the editor and its mesh, its answer set (0), or its error said (1).
fn with_editor(op: impl FnOnce(&Mesh, &mut Editor) -> Result<Done, String>) -> u32 {
    let mut guard = state();
    let st: &mut State = &mut guard;
    let out = match st.edit.as_mut() {
        None => Err("nothing opened to edit".to_string()),
        Some(ed) => {
            let mesh = match (ed.own.take(), &st.kept) {
                (Some(m), _) => Ok(Some(m)),
                (None, Some(_)) => Ok(None),
                (None, None) => Err("no mesh to edit: the painting kept was let go".to_string()),
            };
            match mesh {
                Err(e) => Err(e),
                Ok(own) => {
                    let result = match (&own, &st.kept) {
                        (Some(m), _) => op(m, ed),
                        (None, Some(k)) => op(&k.mesh, ed),
                        (None, None) => Err("no mesh".into()),
                    };
                    ed.own = own;
                    result.map(|done| answer(ed, &done, false))
                }
            }
        }
    };
    match out {
        Ok((changes, info)) => {
            st.edit_changes = changes;
            st.info = info.into_bytes();
            0
        }
        Err(e) => {
            st.edit_changes = Vec::new();
            st.info = format!("{{\"error\":\"{}\"}}", esc(&e)).into_bytes();
            1
        }
    }
}

/// The editor opened (`ed`), its answer set: every region and every facet painted.
fn opened_answer(st: &mut State, mut ed: Editor, said: String) -> u32 {
    ed.seal();
    let (changes, info) = answer(&ed, &Done { step: Step::default(), said, extra: String::new(), changed: true }, true);
    st.edit_changes = changes;
    st.info = info.into_bytes();
    st.edit = Some(ed);
    0
}

/// Opens the painting kept for editing: each group on a surface a region (its surface, tolerance and facets), the
/// facets of the groups with none unpainted. 1 when no painting is kept.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_from_painting() -> u32 {
    let mut st = state();
    let Some(k) = st.kept.as_ref() else {
        st.info = "{\"error\":\"no painting kept: paint again\"}".as_bytes().to_vec();
        return 1;
    };
    let mut ed = from_painting(k);
    ed.serial = Some(st.kept_serial);
    let said = format!("{} regions from the painting, {} facets unpainted", ed.alive(), ed.unpainted);
    opened_answer(&mut st, ed, said)
}

fn from_painting(k: &Kept) -> Editor {
    let mesh = &k.mesh;
    let mut ed = Editor::new(None, mesh.count, k.face_tol, k.basis.clone());
    for g in &k.painted.groups {
        let Some(surface) = g.surface else { continue };
        let r = ed.add_region();
        let worst = if g.max_deviation.is_finite() { g.max_deviation } else { worst_of(mesh, &g.tris, &surface) };
        ed.regions[r] = Some(Region { surface: Some(surface), tol: g.tol.unwrap_or(mesh.exact()), worst, group: Some(g.id) });
        for &t in &g.tris {
            if t < mesh.count {
                ed.put_owner(t, r);
            }
        }
    }
    ed
}

/// Opens the input (its bytes in the input buffer) for painting by hand, nothing painted: the mesh at the tolerances
/// given (mm; 0 or less: found as the flow's steps 1 and 2 find them), as manual painting opens it. Any painting kept
/// is let go. Info adds `facets`, `tol` and `tolerances` (said).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_open(tol: f64, face: f64) -> u32 {
    let given = |x: f64| (x.is_finite() && x > 0.0).then_some(x);
    let data = {
        let mut st = state();
        st.forget();
        std::mem::take(&mut st.input)
    };
    let out = opened(&data, given(tol), given(face));
    let mut st = state();
    match out {
        Ok(Opened { mesh, settings, said, from_bends }) => {
            let basis = Basis {
                tol_given: given(tol).is_some(),
                face_tol: settings.face_tol,
                face_floor: settings.face_floor,
                from_bends,
                steps: String::new(),
                memory: (0, None),
                barriers: None,
            };
            let (count, exact) = (mesh.count, mesh.exact());
            let ed = Editor::new(Some(mesh), count, settings.face_tol(), basis);
            let r = opened_answer(&mut st, ed, format!("{count} facets opened; tolerances: {said}"));
            let info = String::from_utf8_lossy(&st.info).to_string();
            let more = format!(",\"facets\":{count},\"tol\":{},\"tolerances\":\"{}\"}}", num(exact), esc(&said));
            st.info = format!("{}{more}", info.strip_suffix('}').unwrap_or(&info)).into_bytes();
            r
        }
        Err(e) => {
            st.edit = None;
            st.info = format!("{{\"error\":\"{}\"}}", esc(&e)).into_bytes();
            1
        }
    }
}

/// The facet number the page gives (a number; anything else: none).
fn facet_at(x: f64, count: usize) -> Result<usize, String> {
    let t = if x.is_finite() && x >= 0.0 { x as usize } else { usize::MAX };
    if t < count { Ok(t) } else { Err(format!("no facet {x}")) }
}

/// The region number the page gives, a region alive.
fn region_at(ed: &Editor, x: f64) -> Result<usize, String> {
    let r = if x.is_finite() && x >= 0.0 { x as usize } else { usize::MAX };
    match ed.regions.get(r) {
        Some(Some(_)) => Ok(r),
        _ => Err(format!("no region {x}")),
    }
}

/// A step done: kept to undo (when it changed anything), the steps undone forgotten.
fn record(ed: &mut Editor, step: Step) -> Step {
    if step.facets.is_empty() && step.regions.is_empty() {
        return step;
    }
    ed.redo.clear();
    // the answer is the step's: a copy kept to undo
    let copy = Step { facets: step.facets.clone(), regions: step.regions.clone() };
    ed.undo.push(copy);
    step
}

fn no_stroke(ed: &Editor) -> Result<(), String> {
    if ed.stroke.is_some() { Err("a brush stroke is open: end it first".into()) } else { Ok(()) }
}

/// One NG walk from unpainted facet `facet` over the unpainted facets, its facets a new region on the walk's surface
/// (the mesh's tolerance). On a painted facet: whose it is said, nothing changed.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_bucket(facet: f64) -> u32 {
    let seams = super::seam_pairs(&state());
    with_editor(|m, ed| bucket(m, ed, facet, &seams))
}

/// The bucket: the edges `seams` (each the two facets it lies between) barriers to its walk.
fn bucket(mesh: &Mesh, ed: &mut Editor, facet: f64, seams: &[(usize, usize)]) -> Result<Done, String> {
    no_stroke(ed)?;
    let seed = facet_at(facet, mesh.count)?;
    let held = ed.owner[seed];
    if held != NONE {
        return Ok(Done::said(format!("facet {seed} is {}'s: nothing changed", name_of(held, ed.regions[held].as_ref()))));
    }
    let barriers = super::barriers_of(mesh, seams, &Watch::none())?;
    let explorer = ExplorerNg { overlap: false, weak_fences: true, barriers: barriers.as_ref() };
    let got = explorer.explore(seed, mesh, &ed.owner, ed.face, mesh.exact(), &Watch::none());
    let tris: Vec<usize> = got.facets.iter().copied().filter(|&t| t < mesh.count && ed.owner[t] == NONE).collect();
    if tris.is_empty() {
        return Ok(Done::said(format!("the walk from facet {seed} took no facet")));
    }
    let mut step = Step::default();
    let r = ed.add_region();
    let worst = worst_of(mesh, &tris, &got.surface);
    ed.set_region(r, Some(Region { surface: Some(got.surface), tol: mesh.exact(), worst, group: None }), &mut step);
    for &t in &tris {
        ed.set_owner(t, r, &mut step);
    }
    let shut = barriers.map_or(String::new(), |b| format!("; {} shut to the walk by the seams drawn", counted(b.edges(), "edge")));
    let said = format!("{} from facet {seed}: {} facets{shut}", name_of(r, ed.regions[r].as_ref()), tris.len());
    Ok(Done { step: record(ed, step), said, extra: String::new(), changed: true })
}

/// The facets the brush reaches: those whose centroids lie within `radius` of `at`, reached from facet `hit` across
/// shared edges through such facets (so never the far side of a thin wall), `hit` always.
fn reached(mesh: &Mesh, ed: &mut Editor, hit: usize, at: [f64; 3], radius: f64) -> Vec<usize> {
    ed.stamp = ed.stamp.wrapping_add(1);
    if ed.stamp == 0 {
        ed.seen.fill(0);
        ed.stamp = 1;
    }
    let stamp = ed.stamp;
    let within = |t: usize| {
        let c = mesh.centroids[t];
        let d = [c[0] - at[0], c[1] - at[1], c[2] - at[2]];
        d[0] * d[0] + d[1] * d[1] + d[2] * d[2] <= radius * radius
    };
    let mut out = vec![hit];
    ed.seen[hit] = stamp;
    let mut i = 0;
    while i < out.len() {
        let t = out[i];
        i += 1;
        for e in &mesh.adjacency[t] {
            let u = e.neighbor;
            if u < mesh.count && ed.seen[u] != stamp {
                ed.seen[u] = stamp;
                if within(u) {
                    out.push(u);
                }
            }
        }
    }
    out
}

/// The brush at the point `x, y, z` on facet `facet`: the facets within `radius` (see [`reached`]) painted into region
/// `target` (-1: a new region, made at the stroke's first call and painted into for the rest of it; -2: unpainted, the
/// eraser), taken from any region holding them. Opens a stroke when none is: `edit_stroke_end` closes it. Info adds
/// `region`: the region painted into (-1 erasing).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_brush(facet: f64, x: f64, y: f64, z: f64, radius: f64, target: f64) -> u32 {
    with_editor(|m, ed| brush(m, ed, facet, x, y, z, radius, target))
}

#[allow(clippy::too_many_arguments, reason = "the brush's point, its facet, radius and target, as the page gives them")]
fn brush(mesh: &Mesh, ed: &mut Editor, facet: f64, x: f64, y: f64, z: f64, radius: f64, target: f64) -> Result<Done, String> {
    let hit = facet_at(facet, mesh.count)?;
    if ![x, y, z, radius].iter().all(|v| v.is_finite()) || radius < 0.0 {
        return Err("the brush's point or radius is not a number".into());
    }
    let mut stroke = ed.stroke.take().unwrap_or_default();
    let to = if target <= -1.5 {
        NONE
    } else if target < 0.0 {
        match stroke.made {
            Some(r) => r,
            None => {
                let r = ed.add_region();
                ed.set_region(r, Some(Region { surface: None, tol: mesh.exact(), worst: f64::NAN, group: None }), &mut stroke.step);
                stroke.made = Some(r);
                stroke.first = Some(hit);
                r
            }
        }
    } else {
        match region_at(ed, target) {
            Ok(r) => r,
            Err(e) => {
                ed.stroke = Some(stroke);
                return Err(e);
            }
        }
    };
    let tris = reached(mesh, ed, hit, [x, y, z], radius);
    let mut step = Step::default();
    for t in tris {
        let from = ed.owner[t];
        if from != to {
            ed.set_owner(t, to, &mut step);
            for r in [from, to] {
                if r != NONE && !stroke.touched.contains(&r) {
                    stroke.touched.push(r);
                }
            }
        }
    }
    // the region made is in this call's answer when made by it
    if stroke.made == Some(to) && stroke.step.facets.is_empty() {
        step.regions.clone_from(&stroke.step.regions);
    }
    stroke.step.facets.extend(step.facets.iter().copied());
    ed.stroke = Some(stroke);
    let region = if to == NONE { -1 } else { i64::try_from(to).unwrap_or(-1) };
    Ok(Done { step, said: String::new(), extra: format!(",\"region\":{region}"), changed: false })
}

/// Ends the brush stroke open: each region it changed fitted again (see the module), a new region it made fitted as
/// `kind` (1 plane .. 5 torus; 0 Auto), the stroke one step to undo. A new region whose kind is refused: the stroke
/// undone, why said. Info adds `undone` (whether the stroke was undone).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_stroke_end(kind: u32) -> u32 {
    with_editor(|m, ed| stroke_end(m, ed, kind))
}

fn stroke_end(mesh: &Mesh, ed: &mut Editor, kind: u32) -> Result<Done, String> {
    let Some(stroke) = ed.stroke.take() else { return Ok(Done::said("no stroke open")) };
    let Stroke { mut step, made, first, touched } = stroke;
    let mut said = Vec::new();
    // the facets of each region touched, in one pass
    let mut of: Vec<Vec<usize>> = vec![Vec::new(); touched.len()];
    let mut slot = vec![NONE; ed.regions.len()];
    for (i, &r) in touched.iter().enumerate() {
        slot[r] = i;
    }
    for (t, &r) in ed.owner.iter().enumerate() {
        if r != NONE && slot[r] != NONE {
            of[slot[r]].push(t);
        }
    }
    // the new region first: its kind refused undoes the whole stroke
    if let Some(r) = made {
        let tris = if slot[r] == NONE { Vec::new() } else { std::mem::take(&mut of[slot[r]]) };
        if tris.is_empty() {
            ed.set_region(r, None, &mut step);
        } else {
            let seed = first.filter(|t| tris.binary_search(t).is_ok()).unwrap_or(tris[0]);
            let asked = kind_asked(kind);
            match fit_as(mesh, &tris, asked, seed, mesh.exact(), ed.face) {
                Ok(s) => {
                    let worst = worst_of(mesh, &tris, &s);
                    ed.set_region(r, Some(Region { surface: Some(s), tol: mesh.exact(), worst, group: None }), &mut step);
                    said.push(format!("{}: {} facets", name_of(r, ed.regions[r].as_ref()), tris.len()));
                }
                Err(why) => {
                    ed.replay(&step, true);
                    let name = asked.map_or("auto", kind_named);
                    let said = format!("not a {name}: {why}; the stroke undone");
                    return Ok(Done { step, said, extra: ",\"undone\":true".into(), changed: true });
                }
            }
        }
    }
    for (i, &r) in touched.iter().enumerate() {
        if Some(r) == made {
            continue;
        }
        let Some(Some(v)) = ed.regions.get(r).cloned() else { continue };
        let tris = std::mem::take(&mut of[i]);
        let name = name_of(r, Some(&v));
        if tris.is_empty() {
            ed.set_region(r, None, &mut step);
            said.push(format!("{name} left with no facets: gone"));
            continue;
        }
        let Some(s) = v.surface else { continue };
        let reach = REACH * v.tol;
        let watch = Watch::none();
        let fit = refit_region_why(s.kind(), &tris, mesh, reach, &s, &watch).or_else(|_| fit_region_why(s.kind(), &tris, mesh, reach, &watch));
        match fit {
            Ok(f) => {
                let worst = worst_of(mesh, &tris, &f.surface);
                ed.set_region(r, Some(Region { surface: Some(f.surface), worst, ..v }), &mut step);
                said.push(format!("{name} fitted again on {} facets", tris.len()));
            }
            Err(why) => {
                let worst = worst_of(mesh, &tris, &s);
                ed.set_region(r, Some(Region { worst, ..v }), &mut step);
                said.push(format!("{name} kept its surface ({})", why.why()));
            }
        }
    }
    let said = if said.is_empty() { "the stroke changed nothing".to_string() } else { said.join("; ") };
    Ok(Done { step: record(ed, step), said, extra: ",\"undone\":false".into(), changed: true })
}

/// Region `region` removed, its facets unpainted.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_remove(region: f64) -> u32 {
    with_editor(|m, ed| remove(m, ed, region))
}

fn remove(_mesh: &Mesh, ed: &mut Editor, region: f64) -> Result<Done, String> {
    no_stroke(ed)?;
    let r = region_at(ed, region)?;
    let name = name_of(r, ed.regions[r].as_ref());
    let mut step = Step::default();
    for t in ed.facets_of(r) {
        ed.set_owner(t, NONE, &mut step);
    }
    ed.set_region(r, None, &mut step);
    Ok(Done { step: record(ed, step), said: format!("{name} removed"), extra: String::new(), changed: true })
}

/// Region `region`'s facets fitted as `kind` (1 plane .. 5 torus; 0 Auto: the kind the NG walk reads on them from
/// facet `seed`, or their first facet where `seed` is not theirs). Refused: why said, nothing changed.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_retype(region: f64, kind: u32, seed: f64) -> u32 {
    with_editor(|m, ed| retype(m, ed, region, kind, seed))
}

fn retype(mesh: &Mesh, ed: &mut Editor, region: f64, kind: u32, seed: f64) -> Result<Done, String> {
    no_stroke(ed)?;
    let r = region_at(ed, region)?;
    let Some(v) = ed.regions[r].clone() else { return Err(format!("no region {region}")) };
    let tris = ed.facets_of(r);
    let Some(&head) = tris.first() else { return Err("the region has no facets".into()) };
    let seed = facet_at(seed, mesh.count).ok().filter(|&t| ed.owner[t] == r).unwrap_or(head);
    let asked = kind_asked(kind);
    let name = name_of(r, Some(&v));
    match fit_as(mesh, &tris, asked, seed, v.tol, ed.face) {
        Ok(s) => {
            let mut step = Step::default();
            let worst = worst_of(mesh, &tris, &s);
            ed.set_region(r, Some(Region { surface: Some(s), worst, ..v }), &mut step);
            let now = name_of(r, ed.regions[r].as_ref());
            Ok(Done { step: record(ed, step), said: format!("{name} now {now}"), extra: String::new(), changed: true })
        }
        Err(why) => Ok(Done::said(format!("{name} is no {}: {why}; nothing changed", asked.map_or("auto", kind_named)))),
    }
}

/// Every region removed, every facet unpainted (one step).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_clear() -> u32 {
    with_editor(clear)
}

fn clear(_mesh: &Mesh, ed: &mut Editor) -> Result<Done, String> {
    no_stroke(ed)?;
    let mut step = Step::default();
    for t in 0..ed.owner.len() {
        ed.set_owner(t, NONE, &mut step);
    }
    for r in 0..ed.regions.len() {
        ed.set_region(r, None, &mut step);
    }
    Ok(Done { step: record(ed, step), said: "every region removed".into(), extra: String::new(), changed: true })
}

/// Back to the painting as it was opened (one step, undone as any other).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_discard() -> u32 {
    with_editor(discard)
}

fn discard(_mesh: &Mesh, ed: &mut Editor) -> Result<Done, String> {
    no_stroke(ed)?;
    let (owner, regions) = std::mem::take(&mut ed.opened);
    let mut step = Step::default();
    for (t, &r) in owner.iter().enumerate() {
        ed.set_owner(t, r, &mut step);
    }
    for r in 0..ed.regions.len() {
        ed.set_region(r, regions.get(r).cloned().flatten(), &mut step);
    }
    ed.opened = (owner, regions);
    Ok(Done { step: record(ed, step), said: "the edits discarded".into(), extra: String::new(), changed: true })
}

/// The faces the solid of the painting opened demoted to facets, unpainted (see the module): one step.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_remove_demoted() -> u32 {
    // the solid's list taken out for the call (the editor's call takes the state), put back after
    let demoted = std::mem::take(&mut state().solid.demoted);
    let out = with_editor(|m, ed| remove_demoted(m, ed, &demoted));
    state().solid.demoted = demoted;
    out
}

/// `n` and `one`, or its plural with an s.
fn counted(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

fn remove_demoted(mesh: &Mesh, ed: &mut Editor, demoted: &Demoted) -> Result<Done, String> {
    no_stroke(ed)?;
    if ed.from_input || ed.serial.is_none() {
        return Err("painted from nothing: there is no solid, so no face demoted".into());
    }
    if demoted.serial != ed.serial {
        return Err("no solid built of the painting opened: build it first".into());
    }
    let n = demoted.faces.len();
    let tally = |unpainted: usize, facets: usize, left: usize, already: usize| {
        format!(",\"demoted\":{{\"faces\":{n},\"unpainted\":{unpainted},\"facets\":{facets},\"left\":{left},\"already\":{already}}}")
    };
    if n == 0 {
        return Ok(Done {
            step: Step::default(),
            said: "the solid demoted no face: nothing changed".into(),
            extra: tally(0, 0, 0, 0),
            changed: true,
        });
    }
    // each face's facets painted now, all still in the region that held them when opened, on the surface it had then;
    // else the face is left (its region changed since), or has none painted (already unpainted)
    let (owner, regions) = &ed.opened;
    let unchanged = |r: usize| match (regions.get(r), ed.regions.get(r)) {
        (Some(Some(then)), Some(Some(now))) => then.surface.is_some() && then.surface == now.surface && then.tol == now.tol,
        _ => false,
    };
    let mut taken: Vec<usize> = Vec::new();
    let (mut faces, mut left, mut already) = (0, 0, 0);
    for tris in &demoted.faces {
        let painted: Vec<usize> = tris.iter().copied().filter(|&t| ed.owner.get(t).is_some_and(|&r| r != NONE)).collect();
        if tris.iter().any(|&t| t >= ed.owner.len()) {
            return Err("the solid's facets are not the mesh's: build it again".into());
        }
        if painted.is_empty() {
            already += 1;
        } else if painted.iter().all(|&t| ed.owner[t] == owner.get(t).copied().unwrap_or(NONE) && unchanged(ed.owner[t])) {
            faces += 1;
            taken.extend(painted);
        } else {
            left += 1;
        }
    }
    let mut rest = Vec::new();
    if left > 0 {
        rest.push(format!("{left} left, {} changed since", if left == 1 { "its region" } else { "their regions" }));
    }
    if already > 0 {
        rest.push(format!("{already} already unpainted"));
    }
    if taken.is_empty() {
        let said = format!("no demoted face to unpaint: {}; nothing changed", rest.join("; "));
        return Ok(Done { step: Step::default(), said, extra: tally(0, 0, left, already), changed: true });
    }
    // unpainted as the eraser's stroke does it, then the stroke ended: the regions that lost facets fitted again, one
    // left with none gone, the whole one step
    let mut stroke = Stroke::default();
    for &t in &taken {
        let from = ed.owner[t];
        ed.set_owner(t, NONE, &mut stroke.step);
        if !stroke.touched.contains(&from) {
            stroke.touched.push(from);
        }
    }
    ed.stroke = Some(stroke);
    let done = stroke_end(mesh, ed, 0)?;
    // the regions refitted each said; those gone counted when they are many
    const GONE: &str = " left with no facets: gone";
    let (gone, refit): (Vec<&str>, Vec<&str>) = done.said.split("; ").partition(|p| p.ends_with(GONE));
    let mut parts: Vec<String> = refit.iter().map(|p| p.to_string()).collect();
    if gone.len() > 3 {
        parts.push(format!("{} regions{GONE}", gone.len()));
    } else {
        parts.extend(gone.iter().map(|p| p.to_string()));
    }
    let mut said = format!("{} unpainted: {} ({})", counted(faces, "demoted face"), counted(taken.len(), "facet"), parts.join("; "));
    for r in rest {
        said.push_str("; ");
        said.push_str(&r);
    }
    Ok(Done { step: done.step, said, extra: tally(faces, taken.len(), left, already), changed: true })
}

/// The last step undone (`back`) or the last undone done again.
fn undo_redo(ed: &mut Editor, back: bool) -> Result<Done, String> {
    no_stroke(ed)?;
    let popped = if back { ed.undo.pop() } else { ed.redo.pop() };
    let Some(step) = popped else { return Ok(Done::said(if back { "nothing to undo" } else { "nothing to redo" })) };
    ed.replay(&step, back);
    let copy = Step { facets: step.facets.clone(), regions: step.regions.clone() };
    if back {
        ed.redo.push(copy)
    } else {
        ed.undo.push(copy)
    }
    Ok(Done { step, said: if back { "undone".into() } else { "done again".into() }, extra: String::new(), changed: true })
}

/// The last step undone.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_undo() -> u32 {
    with_editor(|_, ed| undo_redo(ed, true))
}

/// The last step undone done again.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_redo() -> u32 {
    with_editor(|_, ed| undo_redo(ed, false))
}

/// The editor let go, nothing applied.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_close() {
    let mut st = state();
    st.edit = None;
    st.edit_changes = Vec::new();
}

/// The edits applied: the regions made a painting, measured and judged as a painting is, its outputs set as `paint`
/// sets them (glb, report, info with `edited`, clouds; lib.rs) and kept for its solid in place of the painting kept;
/// the editor goes. 0 when applied, 1 on an error (info: {"error": ...}): with a stroke open, the editor and the
/// painting kept left as they were; a painting that could not be made leaves none kept (paint again).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_apply() -> u32 {
    let mut st = state();
    let Some(mut ed) = st.edit.take() else {
        st.info = "{\"error\":\"nothing opened to edit\"}".as_bytes().to_vec();
        return 1;
    };
    if ed.stroke.is_some() {
        st.edit = Some(ed);
        st.info = "{\"error\":\"a brush stroke is open: end it first\"}".as_bytes().to_vec();
        return 1;
    }
    let out = match ed.own.take() {
        Some(m) => applied(m, &ed, ed.basis.clone()),
        None => match st.kept.take() {
            Some(k) => applied_to(k, &ed),
            None => {
                st.info = "{\"error\":\"no mesh to edit: the painting kept was let go\"}".as_bytes().to_vec();
                return 1;
            }
        },
    };
    st.forget();
    super::shown(&mut st, out)
}

/// The painting of `ed`'s regions on the mesh of the painting `kept` it was opened from ([`applied`]). Of bodies
/// painted apart it stays one: each body's painting made of the regions' facets on it, of its own mesh and measured by
/// its own tolerance (a region that lies on several bodies is one on each), and laid in place of the one the body had
/// (pipeline::put), so the bodies keep their tolerances and each one's solid is still built on its own.
fn applied_to(kept: Kept, ed: &Editor) -> Result<super::Output, String> {
    let (mut u, _, basis) = match kept.into_flow() {
        Ok(flow) => flow,
        Err(kept) => return applied(kept.mesh, ed, kept.basis),
    };
    let watch = Watch::none();
    for k in 0..u.bodies.len() {
        let Some(b) = u.bodies.get(k) else { break };
        // the regions' facets on this body, as it numbers them, the regions in their order
        let mut support: std::collections::BTreeMap<usize, Vec<usize>> = std::collections::BTreeMap::new();
        for (own, &t) in b.facets.iter().enumerate() {
            if let Some(&r) = ed.owner.get(t).filter(|&&r| r < ed.regions.len()) {
                support.entry(r).or_default().push(own);
            }
        }
        let regions: Vec<painting::Region> = support
            .into_iter()
            .filter_map(|(r, support)| {
                let v = ed.regions.get(r)?.as_ref()?;
                let surface = v.surface?;
                let cloud = Cloud::build(&b.mesh, &support, &watch).facets;
                Some(painting::Region { surface, support, tol: v.tol, kept: false, cloud, weak: false })
            })
            .collect();
        let painted = painting::painted(&b.mesh, &regions, &watch).map_err(|e| e.to_string())?;
        let deviation = measurements::measure(&b.mesh, &painted, &watch);
        u = pipeline::put(u, k, pipeline::Piece { regions, painted, deviation }, &watch).map_err(|e| e.to_string())?;
    }
    painting_output(u, ed.face, basis, Some(&ed.edited()), &watch)
}

/// The painting of `ed`'s regions on `mesh` ([`Editor`]), as lib.rs's painting_output gives it, `edited` in its info.
fn applied(mesh: Mesh, ed: &Editor, basis: Basis) -> Result<super::Output, String> {
    let watch = Watch::none();
    let mut support: Vec<Vec<usize>> = vec![Vec::new(); ed.regions.len()];
    for (t, &r) in ed.owner.iter().enumerate() {
        if let Some(s) = support.get_mut(r) {
            s.push(t);
        }
    }
    let regions: Vec<painting::Region> = ed
        .regions
        .iter()
        .zip(support)
        .filter_map(|(v, support)| {
            let v = v.as_ref()?;
            let surface = v.surface?;
            if support.is_empty() {
                return None;
            }
            // its sparse cloud for the Points view, as a region filled has one
            let cloud = Cloud::build(&mesh, &support, &watch).facets;
            Some(painting::Region { surface, support, tol: v.tol, kept: false, cloud, weak: false })
        })
        .collect();
    let painted = painting::painted(&mesh, &regions, &watch).map_err(|e| e.to_string())?;
    let deviation = measurements::measure(&mesh, &painted, &watch);
    let u = pipeline::Untessellated {
        mesh,
        settings: painting::Settings::default(),
        bends: None,
        no_chords: false,
        regions,
        painted,
        deviation,
        bodies: Vec::new(),
    };
    painting_output(u, ed.face, basis, Some(&ed.edited()), &watch)
}

impl Editor {
    /// What the hand changed, for the info's `edited`.
    fn edited(&self) -> String {
        format!(
            "{{\"regions\":{},\"unpainted\":{},\"from\":\"{}\"}}",
            self.regions_changed(),
            self.unpainted,
            if self.from_input { "input" } else { "painting" }
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sample painted by the NG flow, as the page paints it.
    fn sample() -> super::super::Output {
        let data = include_bytes!("../../../testdata/SampleBracket.stl");
        super::super::run(data, &super::super::asked(None, None, 1), None, &|_: &str| {}).expect("painted")
    }

    fn opened_on(k: &Kept) -> Editor {
        let mut ed = from_painting(k);
        ed.seal();
        ed
    }

    type Snapshot = (Vec<usize>, Vec<Option<Region>>, Vec<usize>, usize);
    /// The facets' regions, the regions (those made and gone again at the end left out: their numbers are not
    /// taken again), their facets, the facets unpainted.
    fn snapshot(ed: &Editor) -> Snapshot {
        let mut regions = ed.regions.clone();
        while regions.last().is_some_and(Option::is_none) {
            regions.pop();
        }
        let counts = ed.counts[..regions.len()].to_vec();
        assert!(ed.counts[regions.len()..].iter().all(|&c| c == 0));
        (ed.owner.clone(), regions, counts, ed.unpainted)
    }

    /// The facets' regions and the regions' surfaces as they were before the last step, once it is undone; as after
    /// it, once done again; left undone.
    fn undoes(ed: &mut Editor, before: &Snapshot) {
        let after = snapshot(ed);
        undo_redo(ed, true).expect("undone");
        assert!(snapshot(ed) == *before, "undo restores the regions and surfaces exactly");
        undo_redo(ed, false).expect("done again");
        assert!(snapshot(ed) == after, "redo restores the step");
        undo_redo(ed, true).expect("undone");
        assert!(snapshot(ed) == *before);
    }

    /// The largest region of `kind`.
    fn largest(ed: &Editor, kind: Kind) -> usize {
        (0..ed.regions.len())
            .filter(|&r| ed.regions[r].as_ref().and_then(|v| v.surface).is_some_and(|s| s.kind() == kind))
            .max_by_key(|&r| ed.counts[r])
            .expect("a region of the kind")
    }

    fn kind_of(ed: &Editor, r: usize) -> Option<Kind> {
        ed.regions.get(r)?.as_ref()?.surface.map(|s| s.kind())
    }

    /// Two cubes painted body by body, opened and applied: unchanged, the same painting and report, the bodies and
    /// their tolerances kept; with one face of the small cube removed, still two bodies at their tolerances, that body
    /// with a group on no surface, the other's groups as they were, and the solid each body's built on its own.
    #[test]
    fn an_edit_applied_to_bodies_painted_apart_keeps_them() {
        let data = super::super::cubes_stl(&[([0.0; 3], 100.0), ([200.0, 0.0, 0.0], 1.0)]);
        let paint = || super::super::run(&data, &super::super::asked(None, None, 1), None, &|_: &str| {}).expect("painted");
        let (first, again) = (paint(), paint());
        let tols: Vec<f64> = first.kept.bodies().iter().map(|b| b.tol).collect();
        assert!(tols.len() == 2 && tols[1] < 0.02 * tols[0], "{tols:?}");
        let ed = opened_on(&again.kept);
        assert!(ed.alive() == 12 && !ed.changed());
        let same = applied_to(again.kept, &ed).expect("applied");
        assert_eq!(same.kept.bodies().iter().map(|b| b.tol).collect::<Vec<_>>(), tols);
        assert_eq!((&same.kept.painted.owner, &same.bodies), (&first.kept.painted.owner, &first.bodies));
        for (g, h) in first.kept.painted.groups.iter().zip(&same.kept.painted.groups) {
            assert_eq!((g.id, &g.tris, g.surface, g.tol), (h.id, &h.tris, h.surface, h.tol));
        }
        assert_eq!(first.report, same.report);
        assert!(same.info.contains("\"bodies\":2,") && same.info.contains("\"edited\":{\"regions\":0,"), "{}", same.info);

        let mut ed = opened_on(&same.kept);
        let face = ed.owner[23];
        remove(&same.kept.mesh, &mut ed, face as f64).expect("removed");
        let cut = applied_to(same.kept, &ed).expect("applied");
        assert_eq!(cut.kept.bodies().iter().map(|b| b.tol).collect::<Vec<_>>(), tols);
        assert!(cut.info.contains("\"bodies\":2,") && cut.info.contains("\"edited\":{\"regions\":1,\"unpainted\":2,"), "{}", cut.info);
        let [big, small] = cut.kept.bodies() else { panic!("{} bodies", cut.kept.bodies().len()) };
        assert_eq!((big.groups.clone(), small.groups.start), (0..6, 6));
        let groups = &cut.kept.painted.groups;
        assert!(
            groups[..6].iter().zip(&first.kept.painted.groups).all(|(g, h)| (g.id, &g.tris, g.surface, g.tol) == (h.id, &h.tris, h.surface, h.tol))
        );
        let own = &groups[small.groups.clone()];
        assert_eq!(own.iter().filter(|g| g.surface.is_some()).count(), 5);
        assert!(own.iter().all(|g| g.tris.iter().all(|&t| t >= 12)) && own.iter().any(|g| g.surface.is_none() && g.tris.contains(&23)));
        assert!(cut.report.contains("\"name\":\"Body 2\"") && cut.report.contains("\"plane\":5,"), "{}", cut.report);
        let solid = super::super::solid_of(Some(&cut.kept), b"cubes", None).expect("a solid").info;
        assert!(solid.contains("\"bodies\":2,\"surfaceFaces\":11,\"facetFaces\":2,") && solid.contains("\"apart\":true,"), "{solid}");
    }

    #[test]
    fn opens_the_painting_and_applies_it_unchanged() {
        let first = sample();
        let again = sample();
        let ed = opened_on(&again.kept);
        // every group on a surface a region, in the groups' order
        let surfaced = first.kept.painted.groups.iter().filter(|g| g.surface.is_some()).count();
        assert_eq!(ed.alive(), surfaced);
        assert_eq!(ed.unpainted, first.kept.painted.groups.iter().filter(|g| g.surface.is_none()).map(|g| g.tris.len()).sum::<usize>());
        assert!(!ed.changed());
        let k = again.kept;
        let out = applied(k.mesh, &ed, k.basis).expect("applied");
        let (a, b) = (&first.kept.painted, &out.kept.painted);
        assert_eq!(a.groups.len(), b.groups.len());
        for (g, h) in a.groups.iter().zip(&b.groups) {
            assert_eq!((g.id, &g.tris, g.surface, g.tol), (h.id, &h.tris, h.surface, h.tol));
            assert!(g.max_deviation == h.max_deviation || (g.max_deviation.is_nan() && h.max_deviation.is_nan()));
        }
        assert_eq!(a.owner, b.owner);
        // the same report
        assert_eq!(first.report, out.report);
        // the same solid, byte for byte
        let one = super::super::solid_of(Some(&first.kept), b"SampleBracket", None).expect("a solid").text;
        let two = super::super::solid_of(Some(&out.kept), b"SampleBracket", None).expect("a solid").text;
        assert!(one == two, "the STEP text of the painting applied unchanged is the painting's");
        assert!(out.info.contains("\"edited\":{\"regions\":0,"), "{}", out.info);
    }

    #[test]
    fn each_operation_undoes_exactly() {
        let out = sample();
        let k = &out.kept;
        let mesh = &k.mesh;
        let mut ed = opened_on(k);
        // remove a cylinder, then fill it again from its first facet: a cylinder again
        let cyl = largest(&ed, Kind::Cylinder);
        let seed = ed.facets_of(cyl)[0];
        let before = snapshot(&ed);
        remove(mesh, &mut ed, cyl as f64).expect("removed");
        assert!(ed.regions[cyl].is_none() && ed.owner[seed] == NONE);
        undoes(&mut ed, &before);
        remove(mesh, &mut ed, cyl as f64).expect("removed");
        let before = snapshot(&ed);
        let done = bucket(mesh, &mut ed, seed as f64, &[]).expect("filled");
        let made = ed.owner[seed];
        assert!(made != NONE && made != cyl, "{}", done.said);
        assert_eq!(kind_of(&ed, made), Some(Kind::Cylinder), "{}", done.said);
        undoes(&mut ed, &before);
        // the bucket on a painted facet: nothing changes
        let before = snapshot(&ed);
        let painted = ed.facets_of(largest(&ed, Kind::Plane))[0];
        let done = bucket(mesh, &mut ed, painted as f64, &[]).expect("said");
        assert!(done.said.contains("nothing changed") && snapshot(&ed) == before, "{}", done.said);
        undo_redo(&mut ed, true).expect("the removal undone");
        assert!(!ed.changed());
        // a stroke of the brush making a new region, a plane chosen, on the largest plane: a plane, the facets it took
        // fitted again in the region it took them from
        let plane = largest(&ed, Kind::Plane);
        let hit = ed.facets_of(plane)[ed.counts[plane] / 2];
        let at = mesh.centroids[hit];
        let before = snapshot(&ed);
        brush(mesh, &mut ed, hit as f64, at[0], at[1], at[2], 0.05 * mesh.diagonal, -1.0).expect("brushed");
        let made = ed.owner[hit];
        assert!(made != plane && kind_of(&ed, made).is_none());
        let done = stroke_end(mesh, &mut ed, 1).expect("ended");
        assert_eq!(kind_of(&ed, made), Some(Kind::Plane), "{}", done.said);
        assert!(ed.counts[made] > 1 && ed.counts[plane] > 0, "{}", done.said);
        undoes(&mut ed, &before);
        // the same stroke with a cylinder asked: refused on a plane's facets, the stroke undone
        let before = snapshot(&ed);
        brush(mesh, &mut ed, hit as f64, at[0], at[1], at[2], 0.05 * mesh.diagonal, -1.0).expect("brushed");
        let done = stroke_end(mesh, &mut ed, 2).expect("ended");
        println!("a cylinder on a plane's facets: {}", done.said);
        assert!(done.said.contains("the stroke undone") && snapshot(&ed) == before, "{}", done.said);
        // Auto: the walk's kind on the stroke's facets, a plane here
        let before = snapshot(&ed);
        brush(mesh, &mut ed, hit as f64, at[0], at[1], at[2], 0.05 * mesh.diagonal, -1.0).expect("brushed");
        let done = stroke_end(mesh, &mut ed, 0).expect("ended");
        assert_eq!(kind_of(&ed, ed.owner[hit]), Some(Kind::Plane), "{}", done.said);
        undoes(&mut ed, &before);
        // the brush extending a region over its neighbours, and the eraser, then their strokes ended: refitted
        let before = snapshot(&ed);
        brush(mesh, &mut ed, hit as f64, at[0], at[1], at[2], 0.1 * mesh.diagonal, plane as f64).expect("brushed");
        brush(mesh, &mut ed, hit as f64, at[0], at[1], at[2], 0.02 * mesh.diagonal, -2.0).expect("erased");
        assert!(ed.owner[hit] == NONE);
        let done = stroke_end(mesh, &mut ed, 0).expect("ended");
        assert!(done.said.contains("fitted again") || done.said.contains("kept its surface"), "{}", done.said);
        undoes(&mut ed, &before);
        // a cylinder retyped as a plane: fitted, then undone; as a torus refused or fitted
        let before = snapshot(&ed);
        let done = retype(mesh, &mut ed, cyl as f64, 1, -1.0).expect("retyped");
        assert_eq!(kind_of(&ed, cyl), Some(Kind::Plane), "{}", done.said);
        undoes(&mut ed, &before);
        let done = retype(mesh, &mut ed, cyl as f64, 0, seed as f64).expect("retyped");
        assert_eq!(kind_of(&ed, cyl), Some(Kind::Cylinder), "{}", done.said);
        // clear, then discard: back to the painting opened
        let before = snapshot(&ed);
        clear(mesh, &mut ed).expect("cleared");
        assert!(ed.alive() == 0 && ed.unpainted == mesh.count);
        undoes(&mut ed, &before);
        assert!(ed.changed());
        discard(mesh, &mut ed).expect("discarded");
        assert!(!ed.changed());
        // the answer of the stroke: each facet changed once, as it is now
        let hit2 = ed.facets_of(cyl)[0];
        let c = mesh.centroids[hit2];
        let done = brush(mesh, &mut ed, hit2 as f64, c[0], c[1], c[2], 0.03 * mesh.diagonal, -2.0).expect("erased");
        let (bytes, info) = answer(&ed, &done, false);
        assert!(!bytes.is_empty() && bytes.chunks(8).all(|r| r[4..] == [0xff; 4]), "{info}");
        assert!(info.contains("\"region\":-1") && info.contains("\"changed\":null"), "{info}");
        stroke_end(mesh, &mut ed, 0).expect("ended");
    }

    /// Each region of the sample removed, then filled from its first facet: the kind it had, for the largest of each
    /// kind (and how many of all, said).
    #[test]
    fn a_region_removed_and_filled_again_is_of_its_kind() {
        let out = sample();
        let k = &out.kept;
        let mut ed = opened_on(k);
        let (mut same, mut all) = (0, 0);
        let kinds: Vec<Kind> = KINDS.iter().copied().filter(|&kind| (0..ed.regions.len()).any(|r| kind_of(&ed, r) == Some(kind))).collect();
        let largest: Vec<usize> = kinds.iter().map(|&kind| largest(&ed, kind)).collect();
        for r in 0..ed.regions.len() {
            let was = kind_of(&ed, r);
            let seed = ed.facets_of(r)[0];
            remove(&k.mesh, &mut ed, r as f64).expect("removed");
            bucket(&k.mesh, &mut ed, seed as f64, &[]).expect("filled");
            let now = kind_of(&ed, ed.owner[seed]);
            all += 1;
            same += usize::from(now == was);
            if largest.contains(&r) {
                assert_eq!(now, was, "region {r}");
            }
            undo_redo(&mut ed, true).expect("undone");
            undo_redo(&mut ed, true).expect("undone");
        }
        assert!(!ed.changed());
        println!("{same} of {all} regions filled again as their kind");
    }

    #[test]
    fn a_painting_edited_builds_its_solid() {
        let out = sample();
        let k = out.kept;
        let mut ed = opened_on(&k);
        let cyl = largest(&ed, Kind::Cylinder);
        let removed = ed.counts[cyl];
        remove(&k.mesh, &mut ed, cyl as f64).expect("removed");
        let applied = applied(k.mesh, &ed, k.basis).expect("applied");
        assert!(applied.info.contains(&format!("\"edited\":{{\"regions\":1,\"unpainted\":{removed},\"from\":\"painting\"}}")), "{}", applied.info);
        assert_eq!(applied.kept.painted.unpainted, 0);
        // the facets unpainted a group with no surface: facet faces in the solid
        assert!(applied.kept.painted.groups.iter().any(|g| g.surface.is_none() && g.tris.len() == removed));
        match super::super::solid_of(Some(&applied.kept), b"edited", None) {
            Ok(b) => assert!(b.info.contains(&format!("\"facetFaces\":{removed}")) || b.info.contains("\"facetFaces\":"), "{}", b.info),
            Err(e) => panic!("no solid: {}", e.why),
        }
    }

    #[test]
    fn paints_from_scratch() {
        let data = include_bytes!("../../../testdata/SampleBracket.stl");
        let Opened { mesh, settings, .. } = opened(data, None, None).expect("opened");
        let n = mesh.count;
        let mut ed = Editor::new(None, n, settings.face_tol(), Basis::default());
        ed.seal();
        // bucket from a facet after another, until every facet is painted or none more is taken
        let mut regions = 0;
        for t in 0..n {
            if ed.owner[t] == NONE {
                bucket(&mesh, &mut ed, t as f64, &[]).expect("filled");
                regions += 1;
            }
        }
        assert!(ed.alive() == regions && ed.unpainted == 0 && ed.changed());
        let out = applied(mesh, &ed, Basis::default()).expect("applied");
        assert!(out.info.contains("\"edited\":"), "{}", out.info);
        let solid = super::super::solid_of(Some(&out.kept), b"scratch", None);
        assert!(solid.is_ok(), "{:?}", solid.err());
    }

    /// The bucket's walk steps across no seam: a face it fills whole is filled to the seed's side of a seam cut across it.
    #[test]
    fn the_bucket_stops_at_the_seams() {
        let data = include_bytes!("../../../testdata/SampleBracket.stl");
        let Opened { mesh, settings, .. } = opened(data, None, None).expect("opened");
        let fresh = || {
            let mut ed = Editor::new(None, mesh.count, settings.face_tol(), Basis::default());
            ed.seal();
            ed
        };
        // the largest face a bucket fills from any of a few facets
        let (seed, face) = (0..mesh.count)
            .step_by(mesh.count / 12)
            .map(|t| {
                let mut ed = fresh();
                bucket(&mesh, &mut ed, t as f64, &[]).expect("filled");
                (t, ed.facets_of(0))
            })
            .max_by_key(|(_, f)| f.len())
            .expect("a face");
        let (pairs, first) = super::super::cut_of(&mesh, &face);
        assert!(pairs.len() > 2 && face.contains(&seed));
        let mut ed = fresh();
        let done = bucket(&mesh, &mut ed, seed as f64, &pairs).expect("filled");
        let got = ed.facets_of(0);
        assert!(done.said.contains(&format!("{} edges shut", pairs.len())), "{}", done.said);
        assert!(!got.is_empty() && got.len() < face.len(), "{} of {} facets", got.len(), face.len());
        assert!(got.iter().all(|&t| first(t) == first(seed)), "the bucket crossed the seam");
        // the other side, filled from a facet of it: the rest of the face
        let other = *face.iter().find(|&&t| first(t) != first(seed)).expect("a facet beyond the seam");
        bucket(&mesh, &mut ed, other as f64, &pairs).expect("filled");
        let rest = ed.facets_of(1);
        assert!(
            rest.iter().all(|&t| first(t) != first(seed)) && got.len() + rest.len() == face.len(),
            "{} and {} of {}",
            got.len(),
            rest.len(),
            face.len()
        );
    }

    /// A unit cube, two facets a side (top, bottom, y = 0, y = 1, x = 0, x = 1), painted by hand on the sides' planes,
    /// the top's lifted `lift` x the mesh's tolerance: kept as a painting is.
    fn cube_kept(lift: f64) -> Kept {
        use untessellator_core::painting::{Group, Painted};
        let c = |i: usize| [if i & 1 == 0 { 0.0 } else { 1.0 }, if i & 2 == 0 { 0.0 } else { 1.0 }, if i & 4 == 0 { 0.0 } else { 1.0 }];
        // each side's corners, counter-clockwise seen from outside
        let sides = [[4, 5, 7, 6], [0, 2, 3, 1], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
        let p: Vec<f64> = sides.iter().flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]).flat_map(|t| t.map(c).concat()).collect();
        let mesh = Mesh::new(p).expect("a cube");
        let top = 1.0 + lift * mesh.exact();
        let plane = |origin: [f64; 3], normal: [f64; 3]| Surface::Plane { origin, normal };
        let surfaces = [
            plane([0.0, 0.0, top], [0.0, 0.0, 1.0]),
            plane([0.0; 3], [0.0, 0.0, -1.0]),
            plane([0.0; 3], [0.0, -1.0, 0.0]),
            plane([0.0, 1.0, 0.0], [0.0, 1.0, 0.0]),
            plane([0.0; 3], [-1.0, 0.0, 0.0]),
            plane([1.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
        ];
        let groups: Vec<Group> = surfaces
            .iter()
            .enumerate()
            .map(|(id, s)| Group { id, tris: vec![2 * id, 2 * id + 1], surface: Some(*s), patch: None, max_deviation: 0.0, tol: None })
            .collect();
        let painted = Painted { fills: 6, owner: (0..12).map(|t| t / 2).collect(), groups, unpainted: 0 };
        Kept { mesh, painted, face_tol: FaceTol::Chord, basis: Basis::default(), apart: None }
    }

    /// The faces demoted in the solid of `k`, as built for the page, said to be of painting `serial`.
    fn demoted_of(k: &Kept, serial: u64) -> Demoted {
        let built = super::super::solid_of(Some(k), b"cube", None).expect("a solid");
        let mut d = built.solid.demoted;
        d.serial = Some(serial);
        d
    }

    fn opened_as(k: &Kept, serial: u64) -> Editor {
        let mut ed = opened_on(k);
        ed.serial = Some(serial);
        ed
    }

    #[test]
    fn the_faces_demoted_are_unpainted_and_only_they() {
        // the top's plane a thousand tolerances above its facets: the top demoted, alone
        let k = cube_kept(1000.0);
        let demoted = demoted_of(&k, 7);
        assert_eq!(demoted.faces, vec![vec![0, 1]]);
        let mut ed = opened_as(&k, 7);
        let before = snapshot(&ed);
        let done = remove_demoted(&k.mesh, &mut ed, &demoted).expect("done");
        assert!(done.said.starts_with("1 demoted face unpainted: 2 facets (Plane 1 left with no facets: gone)"), "{}", done.said);
        // the top's facets unpainted, its region gone, nothing else changed
        assert!((0..12).all(|t| (ed.owner[t] == NONE) == (t < 2) && (t < 2 || ed.owner[t] == before.0[t])));
        assert!(ed.regions[0].is_none() && ed.regions[1..] == before.1[1..]);
        assert_eq!((ed.unpainted, ed.undo.len()), (2, 1));
        let (bytes, info) = answer(&ed, &done, false);
        assert!(bytes.len() == 16 && info.contains("\"gone\":[0]"), "{info}");
        assert!(info.contains("\"demoted\":{\"faces\":1,\"unpainted\":1,\"facets\":2,\"left\":0,\"already\":0}"), "{info}");
        // one step: undone exactly, done again
        undoes(&mut ed, &before);
        // once undone, again: and a second time nothing is left
        remove_demoted(&k.mesh, &mut ed, &demoted).expect("done");
        let again = remove_demoted(&k.mesh, &mut ed, &demoted).expect("said");
        assert!(again.said == "no demoted face to unpaint: 1 already unpainted; nothing changed" && ed.undo.len() == 1, "{}", again.said);
    }

    #[test]
    fn a_demoted_face_whose_region_changed_is_left() {
        let k = cube_kept(1000.0);
        let demoted = demoted_of(&k, 3);
        let mut ed = opened_as(&k, 3);
        // the top refitted on its own facets first: on another plane now
        retype(&k.mesh, &mut ed, 0.0, 1, -1.0).expect("retyped");
        assert!(ed.regions[0] != ed.opened.1[0]);
        let before = snapshot(&ed);
        let undo = ed.undo.len();
        let done = remove_demoted(&k.mesh, &mut ed, &demoted).expect("said");
        assert_eq!(done.said, "no demoted face to unpaint: 1 left, its region changed since; nothing changed");
        assert!(snapshot(&ed) == before && ed.undo.len() == undo && done.step.facets.is_empty());
        // undone: the region as opened, the face unpainted again
        undo_redo(&mut ed, true).expect("undone");
        let done = remove_demoted(&k.mesh, &mut ed, &demoted).expect("done");
        assert!(done.said.starts_with("1 demoted face unpainted"), "{}", done.said);
    }

    #[test]
    fn a_face_demoted_within_a_region_leaves_the_rest_fitted_again() {
        let k = cube_kept(0.0);
        let mut ed = opened_as(&k, 1);
        // a demoted face of one facet in the side y = 0 (and the top's, whose region the side's refit leaves as it
        // was), as a solid could list them
        let demoted = Demoted { serial: Some(1), faces: vec![vec![4], vec![0, 1]] };
        let before = snapshot(&ed);
        let done = remove_demoted(&k.mesh, &mut ed, &demoted).expect("done");
        assert!(done.said.starts_with("2 demoted faces unpainted: 3 facets ("), "{}", done.said);
        assert!(done.said.contains("Plane 3 fitted again on 1 facets") || done.said.contains("Plane 3 kept its surface"), "{}", done.said);
        assert!(ed.owner[4] == NONE && ed.owner[5] == 2 && ed.regions[2].is_some() && ed.unpainted == 3);
        undoes(&mut ed, &before);
        // many regions gone: counted, not each said
        let many = Demoted { serial: Some(1), faces: vec![vec![0, 1], vec![2, 3], vec![6, 7], vec![8, 9]] };
        let done = remove_demoted(&k.mesh, &mut ed, &many).expect("done");
        assert_eq!(done.said, "4 demoted faces unpainted: 8 facets (4 regions left with no facets: gone)");
        undoes(&mut ed, &before);
    }

    #[test]
    fn no_demotion_changes_nothing_and_a_stale_list_is_refused() {
        // the cube's planes on its facets: nothing demoted
        let k = cube_kept(0.0);
        let demoted = demoted_of(&k, 5);
        assert!(demoted.faces.is_empty());
        let mut ed = opened_as(&k, 5);
        let before = snapshot(&ed);
        let done = remove_demoted(&k.mesh, &mut ed, &demoted).expect("said");
        assert!(done.said == "the solid demoted no face: nothing changed" && snapshot(&ed) == before && ed.undo.is_empty(), "{}", done.said);
        // the list of another painting's solid, of none, or an editor opened from the input: refused
        let other = demoted_of(&cube_kept(1000.0), 6);
        assert!(remove_demoted(&k.mesh, &mut ed, &other).is_err());
        assert!(remove_demoted(&k.mesh, &mut ed, &Demoted::empty()).is_err());
        let mut input = Editor::new(None, 12, FaceTol::Chord, Basis::default());
        assert!(remove_demoted(&k.mesh, &mut input, &Demoted { serial: None, faces: vec![vec![0]] }).is_err());
        assert!(snapshot(&ed) == before);
    }
}
