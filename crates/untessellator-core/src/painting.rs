//! Helper surfaces read straight from the facets, with nothing painted (experimental), played as the game ([`Game`]):
//! each facet that no region holds yet, the largest first, seeds a region by exploring (the region round it grown on
//! its facets' normals, within the ranges of their angles it has, each kind fitted as it doubles, the simplest kind
//! alive at the last size any was); the regions fill from their seeds, fitted again as they double; then each region
//! overfills, its neighbours merged whole where one fit holds both, facets claimed past it where they fit it better or
//! make the two more compact. The regions go to the painting as those passes leave them.

use super::cloud::{CLOUD_SMALL, Cloud};
use super::fit::{Fit, Rejected, fit_region_why};
use super::geom::*;
use super::measurements::{
    FaceTol, corner_dist, face_distance, grown_outline, holds_all_faces, holds_face, lies_along, outline_ratio, owners_perimeter, shared_edge,
    shrunk_outline, worst_distance,
};
use super::mesh::{Mesh, exact_key};
use super::paint::{Group, Painted};
use super::scaffold::{Outcome, Step, Trace, built};
use super::sketch::{Axis, about as about_freely, axes_near};
use super::steps::{CloudChange, Event, Given, Refused};
use super::surface::{Kind, Surface};
use super::watch::{Error, Holder, Stage, Watch};
use std::collections::{HashMap, HashSet};

/// A painted region: its surface, the facets it holds (sorted), the
/// tolerance (model units) it holds them within, and whether it is kept as the sketch read it (a fillet meshed in one
/// chord: a plane holds its corners as well, with fewer parameters, so no pass fits it again).
#[derive(Clone, Debug)]
pub struct Region {
    pub surface: Surface,
    pub support: Vec<usize>,
    pub tol: f64,
    pub kept: bool,
    /// Its sparse cloud (cloud.rs): a few of its facets spread evenly over it, kept as it filled (Fill); empty for a
    /// region that never filled.
    pub cloud: Vec<usize>,
}

/// Facets between two progress reports.
const WATCH_EVERY: usize = 4096;
/// A facet both regions' surfaces hold moves to the one it lies closer to by its face distance by more than this
/// fraction of the mesh's tolerance, never to one it lies farther from by more (Game::step_watched): between, the
/// mesh's rounding, compactness decides.
const CLAIM_MARGIN: f64 = 0.1;
const CURVED_SEED: usize = 6;
/// A curve is followed across edges bending up to this (degrees); more is a hard stop, a crease between two surfaces
/// (exploring never crosses it, nor reads the curve across it: `curve_near`), so a walk past one begins afresh from
/// another seed. A surface's faceting steps by less (a quarter turn in three chords or more).
const BEND_MAX: f64 = 30.0;
/// An edge is a size crease when one facet beside it is more than this many times as high across it as the other (the
/// distance from the edge to the opposite corner), and its neighbourhood more than this many times as wide (see
/// local_width): a mesher keeps a curved face's facets about as large as their neighbours (within 3x on all but a few
/// in a thousand of a cylinder's or cone's edges, the gallery's STEP faces), and changes it where one face meets another
/// (half or more of the smooth edges between a plane or a cylinder and a torus or a sphere jump 10x).
const SIZE_CREASE: f64 = 10.0;
/// The kinds fitted, the simplest first: those straight along their generators (plane, cylinder, cone) before those
/// curved both ways (sphere, torus). A region whose corners lie on two circles round an axis (a band one facet high,
/// a fan to a point on it) is held by a cone and by a sphere alike, and shows nothing of a curve across it: the sphere
/// is taken only where a cone cannot hold the region, its curve seen in three circles or more.
const KINDS: [Kind; 5] = [Kind::Plane, Kind::Cylinder, Kind::Cone, Kind::Sphere, Kind::Torus];

/// The surfaces the facets lie on, as the regions' passes leave them. Each region holds its facets within a
/// tolerance of its own, set when it is taken: WIDEN_MARGIN past the farthest corner of the facets it was read on, at
/// least the mesh's tolerance and at most SHORT_REACH times it (a profile's region: its profile's tolerance).
///
/// # Errors
/// Error::Cancelled once `watch` says so.
pub fn surfaces(mesh: &Mesh, watch: &Watch) -> Result<Vec<Region>, Error> {
    surfaces_traced(mesh, watch, &Trace::off())
}

/// [`surfaces`], recording every surface each stage fits in `trace` (the viewer's construction geometry).
///
/// # Errors
/// Error::Cancelled once `watch` says so.
pub fn surfaces_traced(mesh: &Mesh, watch: &Watch, trace: &Trace) -> Result<Vec<Region>, Error> {
    Ok(surfaces_within(mesh, watch, WORK_PER_FACET, &Settings::default(), trace)?.0)
}

/// How the regions are read ([`surfaces_set`]).
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    /// Whether the sketch (sketch.rs) is read at all (by default not): its scaffold planes, each face plane set aside
    /// as a region of its own and walls for the fill, every scaffold plane as if it went on without end, and its axes,
    /// profiles and fillet strips seeding regions. Without it every region is explored from the facets alone.
    pub scaffold: bool,
    /// The most regions passes ([`PASSES`]): the first fill, then reclaiming passes while one makes the outlines
    /// shorter or the deviation lower (1: the fill alone).
    pub passes: usize,
    /// The face tolerance (mm): how far a facet's edges' midpoints may lie from the surface that holds it, in the
    /// regions and every pass after them, its corners within the region's own tolerance (measurements::lies_along);
    /// a chord of a curved surface sags off it at its midpoints, by how coarsely the surface was faceted, not by how
    /// precisely its vertices were placed. None: by each chord's own sag on the surface (FaceTol::Chord).
    pub face_tol: Option<f64>,
    /// With no face_tol: the least a facet's edges' midpoints may stray, each chord otherwise by its own sag
    /// (FaceTol::ChordAtLeast; bends::auto_tolerances reads it from the mesh). None: by each chord's sag alone.
    pub face_floor: Option<f64>,
    /// The most rounds the tolerance game plays ([`TRIAL_ROUNDS`], [`calibrate`]; 0: none, the tolerances as given).
    pub tol_rounds: usize,
    /// Whether the regions start from the planes among the facets (by default so; [`take_planes`]: plane detection),
    /// each a plane region, before the first pass explores and fills the rest. Off: every region explored and filled.
    pub planes: bool,
}

impl Settings {
    /// The face tolerance: within face_tol; else by each chord's sag, at least face_floor (each when it is a length:
    /// finite, above 0).
    pub fn face_tol(&self) -> FaceTol {
        let length = |a: &f64| a.is_finite() && *a > 0.0;
        match (self.face_tol.filter(length), self.face_floor.filter(length)) {
            (Some(f), _) => FaceTol::Within(f),
            (None, Some(f)) => FaceTol::ChordAtLeast(f),
            (None, None) => FaceTol::Chord,
        }
    }
}

/// The most regions passes, by default (Settings::passes).
pub const PASSES: usize = 8;

impl Default for Settings {
    fn default() -> Self {
        Settings { scaffold: false, passes: PASSES, face_tol: None, face_floor: None, tol_rounds: TRIAL_ROUNDS, planes: true }
    }
}

/// [`surfaces_traced`], read as `settings` says.
///
/// # Errors
/// Error::Cancelled once `watch` says so.
pub fn surfaces_set(mesh: &Mesh, watch: &Watch, settings: &Settings, trace: &Trace) -> Result<Vec<Region>, Error> {
    Ok(surfaces_within(mesh, watch, WORK_PER_FACET, settings, trace)?.0)
}

/// [`surfaces`] with at most `work_per_facet` x the mesh's facets fitted in all (each fit counts its facets); past it,
/// each facet left takes its own plane, no fit tried, so a mesh that no surface holds still ends soon. Returns the
/// regions and the work done, per facet. Every surface fitted is recorded in `trace`. Read as `settings` says.
///
/// # Errors
/// Error::Cancelled once `watch` says so.
pub fn surfaces_within(mesh: &Mesh, watch: &Watch, work_per_facet: f64, settings: &Settings, trace: &Trace) -> Result<(Vec<Region>, f64), Error> {
    watch.hold(Holder::Mesh, mesh.bytes())?;
    // 4.1 The sketch (sketch.rs), with the scaffold only: its scaffold face planes are regions of their own, the rest
    // is painted without them; without it, nothing sketched
    let step = watch.begin("4.1", "sketch");
    let sketched = if settings.scaffold {
        super::sketch::sketch(mesh, watch, trace)?
    } else {
        super::sketch::Sketch { axes: Vec::new(), profiles: Vec::new(), fillets: Vec::new(), face_planes: Vec::new(), loop_planes: Vec::new() }
    };
    step.done(|| {
        if settings.scaffold {
            format!(
                "{} axes, {} profiles, {} fillet strips, {} face planes, {} loop planes",
                sketched.axes.len(),
                sketched.profiles.len(),
                sketched.fillets.len(),
                sketched.face_planes.len(),
                sketched.loop_planes.len()
            )
        } else {
            "none (the scaffold is off)".to_string()
        }
    });
    watch.hold(Holder::Sketch, sketched.bytes(watch))?;
    let super::sketch::Sketch { axes, profiles, fillets, face_planes: planes, loop_planes } = sketched;
    // the first fill's walls: every scaffold plane, as if it went on without end
    let walls: Vec<Surface> = watch.watched(&planes).map(|f| f.surface).chain(watch.watched(&loop_planes).map(|l| l.surface)).collect();
    let tol = mesh.exact();
    let mut on_plane = vec![false; mesh.count];
    for f in watch.watched(&planes) {
        for &t in watch.watched(&f.tris) {
            if let Some(x) = on_plane.get_mut(t) {
                *x = true;
            }
        }
    }
    let rest: Vec<usize> = watch.indices(mesh.count).filter(|&t| !on_plane[t]).collect();
    watch.check()?;
    // the face planes' regions: each its plane and its facets, kept as read
    let mut regions: Vec<Region> = watch.map(&planes, |f| {
        let mut support = f.tris.clone();
        support.sort_unstable();
        Region { surface: f.surface, support, tol, kept: true, cloud: Vec::new() }
    });
    drop(planes);
    for v in watch.watched(&regions) {
        watch.record_coarse(|| Event::SetAside { kind: v.surface.kind(), facets: v.support.clone() });
        surfaced(watch, None, v, mesh);
    }
    watch.hold(Holder::Sketch, 0)?;
    if rest.is_empty() {
        regions.sort_by(by_size);
        return Ok((regions, 0.0));
    }
    // the rest, a mesh of its own (at the whole mesh's tolerance), painted alone: no facet of a face plane is a
    // neighbour any of its regions reaches, grows over or competes with
    let mut positions: Vec<f64> = Vec::with_capacity(rest.len() * 9);
    for &t in watch.watched(&rest) {
        positions.extend_from_slice(mesh.positions.get(9 * t..9 * t + 9).unwrap_or_default());
    }
    let mut part = Mesh::new_watched(positions, watch)?;
    part.set_tolerance(tol)?;
    // the sketch's axes, profiles and strips on it: their facets by its numbers, those on a face plane left out; no
    // face plane is in it
    let mut local = vec![usize::MAX; mesh.count];
    for (i, &t) in watch.watched(rest.iter().enumerate()) {
        local[t] = i;
    }
    let on_part = |tris: &[usize]| -> Vec<usize> { watch.watched(tris).map(|&t| local[t]).filter(|&i| i != usize::MAX).collect() };
    let axes = watch.map(&axes, |a| super::sketch::Axis { facets: on_part(&a.facets), ..a.clone() });
    let profiles = watch.map(&profiles, |p| super::sketch::Profile { tris: on_part(&p.tris), ..p.clone() });
    let fillets = watch.map(&fillets, |f| super::sketch::Face { surface: f.surface, tris: on_part(&f.tris) });
    let on_it = super::sketch::Sketch { axes, profiles, fillets, face_planes: Vec::new(), loop_planes: Vec::new() };
    // and the loop planes' edges, by its numbers (an edge beside a face plane is the part's border already)
    let outline: Vec<(usize, usize)> = watch
        .watched(&loop_planes)
        .flat_map(|l| l.edges.iter())
        .filter_map(|&(a, b)| Some((*local.get(a).filter(|&&i| i != usize::MAX)?, *local.get(b).filter(|&&i| i != usize::MAX)?)))
        .collect();
    drop(loop_planes);
    let bar = barriers(&part, &walls, &outline, tol, watch);
    drop((walls, outline));
    let aside = trace.aside();
    // the decisions recorded on the part numbered by the whole mesh's facets
    watch.map_step_facets(|| Some(rest.clone()));
    let painted = painted_on(&part, on_it, &bar, watch, work_per_facet, settings, &aside);
    watch.map_step_facets(|| None);
    let (painted, work) = painted?;
    watch.hold(Holder::Mesh, mesh.bytes() + part.bytes())?;
    // its facets by their numbers in the whole mesh (`rest` is sorted, so each region's stay sorted)
    let whole = |i: usize| rest.get(i).copied().unwrap_or(usize::MAX);
    for v in watch.watched(painted) {
        let support: Vec<usize> = watch.watched(&v.support).map(|&i| whole(i)).collect();
        regions.push(Region { support, ..v });
    }
    if trace.is_on() {
        let mut built = aside.take_built();
        for b in watch.watched(built.iter_mut()) {
            for t in watch.watched(b.tris.iter_mut()) {
                *t = whole(*t);
            }
        }
        trace.extend(built);
    }
    watch.check()?;
    regions.sort_by(by_size);
    // the work per facet of the whole mesh
    Ok((regions, work * rest.len() as f64 / mesh.count.max(1) as f64))
}

/// The regions on `mesh` (see [`surfaces_within`]), `sketched` its sketch, with nothing set aside, stage by stage
/// (each a step of the flow, pipeline.rs): the fillets the sketch read (4.2), the surfaces its profiles read (4.3), the
/// planes among the facets left (4.4), then the game (4.5: [`Game::play`], each pass a step). Returns the
/// regions and the work done, per facet.
fn painted_on(
    mesh: &Mesh,
    sketched: super::sketch::Sketch,
    bar: &Barriers,
    watch: &Watch,
    work_per_facet: f64,
    settings: &Settings,
    trace: &Trace,
) -> Result<(Vec<Region>, f64), Error> {
    let (passes, face_tol) = (settings.passes, settings.face_tol());
    watch.hold(Holder::Mesh, mesh.bytes())?;
    watch.hold(Holder::Sketch, sketched.bytes(watch) + bar.bytes())?;
    let budget = work_per_facet * mesh.count as f64;
    let mut order: Vec<usize> = watch.indices(mesh.count).filter(|&t| !mesh.degenerate[t]).collect();
    // the largest facet first
    order.sort_by(|&a, &b| mesh.areas[b].total_cmp(&mesh.areas[a]).then(a.cmp(&b)));
    let mut taken = Taken { mesh, held: vec![false; mesh.count], regions: Vec::new(), seeds: Vec::new(), regions_held: 0, work: 0 };

    // 4.2 The fillets meshed in one chord the sketch read (a strip between two planes), each kept as read
    take_fillets(&mut taken, &sketched.fillets, bar, face_tol, trace, watch)?;
    // 4.3 The surfaces the profiles round the axes read, each fitted again about its axis
    watch.check()?;
    take_profiles(&mut taken, &sketched.profiles, &sketched.axes, bar, face_tol, trace, watch)?;
    // 4.4 The planes among the facets left (PD)
    watch.check()?;
    take_planes(&mut taken, settings, trace, watch)?;
    watch.check()?;
    // 4.5 The game: the regions above fill first; then each facet no region has seeds a region by exploring (pass 1);
    // then the passes overfill, merge and claim (4.5.<pass>)
    let step = watch.begin("4.5", "the game");
    let Taken { regions, seeds, held, mut work, .. } = taken;
    drop(held);
    let mut game = Game::playing(mesh, sketched.axes, bar.clone(), face_tol);
    watch.record_coarse(|| Event::FillBegun);
    for (v, seed) in watch.watched(regions.into_iter().zip(&seeds)) {
        game.fill.add(v, seed, seed.len(), None, mesh, bar, watch);
    }
    drop(seeds);
    work += game.play(mesh, &order, budget - work as f64, passes, watch);
    watch.check()?;
    let regions: Vec<Region> = watch.watched(game.fill.into_regions(mesh, watch)).filter(|v| !v.support.is_empty()).collect();
    for v in watch.watched(&regions) {
        trace.record(|| {
            built(
                Step::Fill,
                v.surface,
                &v.support,
                format!("{} explored and filled: {} facets", v.surface.kind().name(), v.support.len()),
                Outcome::Taken,
            )
        });
    }
    watch.check()?;
    step.done(|| format!("{} regions", regions.len()));
    watch.progress(Stage::Painting, order.len(), order.len());
    Ok((regions, work as f64 / mesh.count.max(1) as f64))
}

/// The regions the painter's stages take before the game ([`painted_on`]): each with the facets it holds and its seed
/// (the facets its fill starts from, Game::play), the facets held, and the fits' work so far.
struct Taken<'m> {
    mesh: &'m Mesh,
    held: Vec<bool>,
    regions: Vec<Region>,
    seeds: Vec<Vec<usize>>,
    /// The regions' bytes so far, in the ledger as each region is taken.
    regions_held: usize,
    work: usize,
}

impl Taken<'_> {
    /// A region taken: its facets held, and it in the ledger (the mesh's too: its fits grow as they are made).
    fn take(&mut self, surface: Surface, support: Vec<usize>, own: f64, kept: bool, watch: &Watch) -> Result<(), Error> {
        for &f in watch.watched(&support) {
            self.held[f] = true;
        }
        let v = Region { surface, support, tol: own, kept, cloud: Vec::new() };
        self.regions_held += region_bytes(&v);
        watch.hold(Holder::Regions, self.regions_held)?;
        watch.hold(Holder::Mesh, self.mesh.bytes())?;
        self.regions.push(v);
        Ok(())
    }
}

/// 4.2 The fillets meshed in one chord the sketch read (a strip between two planes), each kept as read: regions
/// before any other, on the strip's facets and those beside them it holds.
fn take_fillets(
    taken: &mut Taken,
    fillets: &[super::sketch::Face],
    bar: &Barriers,
    face_tol: FaceTol,
    trace: &Trace,
    watch: &Watch,
) -> Result<(), Error> {
    let step = watch.begin("4.2", "fillets");
    let mesh = taken.mesh;
    let tol = mesh.exact();
    let before = taken.regions.len();
    for f in watch.watched(fillets) {
        // and the facets beside it the cylinder holds too (a fan where two fillets meet)
        let grown = grow_held(&f.tris, mesh, &f.surface, tol, face_tol, bar, watch);
        taken.work += grown.len();
        let support: Vec<usize> = watch.watched(grown).filter(|&t| !taken.held[t]).collect();
        if support.is_empty() {
            continue;
        }
        trace.record(|| {
            built(
                Step::Seeding,
                f.surface,
                &support,
                format!("cylinder read from a fillet's chord strip, on its {} facets", support.len()),
                Outcome::Taken,
            )
        });
        taken.seeds.push(support.clone());
        taken.take(f.surface, support, tol, true, watch)?;
    }
    step.done(|| format!("{} regions from {} fillet strips", taken.regions.len() - before, fillets.len()));
    Ok(())
}

/// 4.3 The surfaces the profiles round the axes read (sketch.rs), each fitted again about its axis on the facets it
/// holds and grown: regions before any patch, so a patch across a crease between two of them is not read as one
/// surface.
#[allow(clippy::too_many_arguments)] // reason: the regions taken, the profiles and their axes, the walls, the face tolerance, the trace and the watch
fn take_profiles(
    taken: &mut Taken,
    profiles: &[super::sketch::Profile],
    axes: &[Axis],
    bar: &Barriers,
    face_tol: FaceTol,
    trace: &Trace,
    watch: &Watch,
) -> Result<(), Error> {
    let step = watch.begin("4.3", "profiles");
    let mesh = taken.mesh;
    let tol = mesh.exact();
    let before = taken.regions.len();
    for p in watch.watched(profiles) {
        // a piece holding fewer facets than a curved seed is left to the patches (a ring's sliver across a fillet,
        // or a face's last row, would take facets from the surface they belong to)
        if p.tris.len() < CURVED_SEED {
            continue;
        }
        let Some(axis) = axes.get(p.axis) else { continue };
        // at the profile's own tolerance (wider than the mesh's for an arc read through vertices a little off it)
        let ptol = p.tol.max(tol);
        let support = grow_held(&p.tris, mesh, &p.surface, ptol, face_tol, bar, watch);
        taken.work += support.len();
        let refit = about(p.surface.kind(), &support, mesh, axis, watch).filter(|s| holds_all_faces(s, &support, mesh, ptol, face_tol, watch));
        let what = |s: &Surface, n: usize| format!("{} read from axis {}'s profile, on the {n} facets it holds", s.kind().name(), p.axis);
        trace.record(|| built(Step::Seeding, p.surface, &support, what(&p.surface, support.len()), outcome(refit.is_none(), true)));
        let (surface, support) = match refit {
            Some(s) => {
                let grown = grow_held(&support, mesh, &s, ptol, face_tol, bar, watch);
                trace.record(|| built(Step::Seeding, s, &grown, format!("{}, fitted again about the axis", what(&s, grown.len())), Outcome::Taken));
                (s, grown)
            }
            None => (p.surface, support),
        };
        if support.is_empty() {
            continue;
        }
        // its own tolerance: a little past the farthest corner it holds, within the profile's
        let far = watch.watched(&support).map(|&u| corner_dist(u, mesh, &surface)).fold(0.0, f64::max);
        let own = (WIDEN_MARGIN * far).clamp(tol, ptol);
        taken.seeds.push(p.tris.clone());
        taken.take(surface, support, own, false, watch)?;
    }
    step.done(|| format!("{} regions from {} profiles", taken.regions.len() - before, profiles.len()));
    Ok(())
}

/// 4.4 The planes among the facets no region above has (plane detection: plane_detection::planes), each a plane
/// region on its facets, its tolerance a little over their farthest corner; dropped when they cover less than
/// PLANES_MIN_COVER of those facets (too little of the mesh to start from). Off (Settings::planes): none.
fn take_planes(taken: &mut Taken, settings: &Settings, trace: &Trace, watch: &Watch) -> Result<(), Error> {
    use super::plane_detection::{Settings as Detection, planes};
    let step = watch.begin("4.4", "planes (PD)");
    if !settings.planes {
        step.done(|| "off".to_string());
        return Ok(());
    }
    let mesh = taken.mesh;
    let (tol, reach) = (mesh.exact(), SHORT_REACH * mesh.exact());
    let free: Vec<usize> = watch.indices(mesh.count).filter(|&t| !taken.held[t] && !mesh.degenerate[t]).collect();
    let flat = planes(mesh, &free, &Detection::default(), watch)?;
    let covered: usize = watch.watched(&flat).map(|p| p.facets.len()).sum();
    let dropped = (covered as f64) < PLANES_MIN_COVER * free.len() as f64;
    let count = flat.len();
    for p in watch.watched(flat).filter(|_| !dropped) {
        let mut support = p.facets;
        support.sort_unstable();
        let surface = Surface::Plane { origin: p.point, normal: p.normal };
        let far = watch.watched(&support).map(|&u| corner_dist(u, mesh, &surface)).fold(0.0, f64::max);
        trace.record(|| built(Step::Seeding, surface, &support, format!("plane (PD), on its {} facets", support.len()), Outcome::Taken));
        taken.seeds.push(support.clone());
        taken.take(surface, support, (WIDEN_MARGIN * far).clamp(tol, reach), true, watch)?;
    }
    step.done(|| format!("{count} planes covering {covered} of {} facets{}", free.len(), if dropped { "; too few: dropped" } else { "" }));
    Ok(())
}

/// The share of the facets left (no fillet's or profile's) the planes must cover to be taken (take_planes).
pub const PLANES_MIN_COVER: f64 = 0.1;

/// The regions the tolerance game reads at its first round (calibrate); each round after keeps them and adds as many
/// again: seeded from facets spread over the mesh, each outside those before.
const TRIAL_SEEDS: usize = 10;
/// How much the tolerance game widens both tolerances at a round (calibrate).
const TRIAL_STEP: f64 = 1.5;
/// How much more area a trial region must hold at the wider tolerances for them to help it (calibrate).
const TRIAL_GAIN: f64 = 1.1;
/// The most rounds the tolerance game plays by default (Settings::tol_rounds, calibrate).
pub const TRIAL_ROUNDS: usize = 20;
/// The facets nearest its seed a trial region's surface is explored on (calibrate): enough to tell its kind, few
/// enough that its fits stay cheap; it grows from there by distance alone (grow_held).
const TRIAL_REACH: usize = 96;

/// THE TOLERANCE GAME, before the painting: TRIAL_SEEDS regions (kept, and as many again added, each round after the first) seeded (explored from facets spread evenly over the
/// mesh, each outside those before, and grown over every facet beside them their surface holds) at the tolerances, and again from the
/// same facets at TRIAL_STEP x both; where more than half of them hold TRIAL_GAIN x their area or more, the wider
/// tolerances help: they are kept and the game plays again, at most Settings::tol_rounds times (and up to MAX_TOL x the
/// diagonal). The point tolerance (the mesh's) widens when `point`, the face tolerance's floor (Settings::face_floor)
/// when it has one; a face tolerance the caller set stays. Returns how many times they widened.
///
/// # Errors
/// Error::Cancelled once `watch` says so.
pub fn calibrate(mesh: &mut Mesh, point: bool, settings: &mut Settings, watch: &Watch) -> Result<usize, Error> {
    if !point && settings.face_floor.is_none() {
        return Ok(0);
    }
    // the facets a trial may explore: usize::MAX those free (explore's owners), set afresh for each trial
    let near = std::cell::RefCell::new(vec![0usize; mesh.count]);
    watch.hold(Holder::Regions, mesh.count * size_of::<usize>())?;
    let bar = Barriers::none();
    // a trial region from facet `t`: its surface explored on the TRIAL_REACH facets nearest it (by rings through the
    // edges), then grown over every facet joined to it that surface holds, at the mesh's tolerance and `face`
    let trial = |mesh: &Mesh, t: usize, face: FaceTol| -> Vec<usize> {
        let mut free = near.borrow_mut();
        let mut ring = vec![t];
        let mut k = 0;
        if let Some(x) = free.get_mut(t) {
            *x = usize::MAX;
        }
        while k < ring.len() && ring.len() < TRIAL_REACH {
            if watch.ticks(1) {
                break;
            }
            let f = ring[k];
            k += 1;
            for e in &mesh.adjacency[f] {
                if free.get(e.neighbor) == Some(&0) && ring.len() < TRIAL_REACH {
                    free[e.neighbor] = usize::MAX;
                    ring.push(e.neighbor);
                }
            }
        }
        let (surface, seed) = explore(t, mesh, &free, &[], &bar, face, watch);
        for &f in &ring {
            free[f] = 0;
        }
        drop(free);
        grow_held(&seed, mesh, &surface, mesh.exact(), face, &bar, watch)
    };
    let area = |mesh: &Mesh, tris: &[usize]| -> f64 { watch.watched(tris).map(|&t| mesh.areas.get(t).copied().unwrap_or(0.0)).sum() };
    // the seeds' starting places: spread evenly over the facets (each the first facet from there on outside the trial
    // regions before), so they fall where most of the facets are, not on the few largest
    let n = mesh.count;
    let mut widened = 0;
    // the trial regions, kept from round to round: each its seed facet and its area at the tolerances now; the facets
    // any of them held, at any round
    let mut seeds: Vec<(usize, f64)> = Vec::new();
    let mut taken = vec![false; n];
    for round in 1..=settings.tol_rounds {
        // as many new trial regions as there are (TRIAL_SEEDS at first), at the tolerances now, each seeded outside
        // those before, from starting places spread evenly over the facets
        let count = seeds.len().max(TRIAL_SEEDS).min(n);
        let face = settings.face_tol();
        for k in 0..count {
            let start = k * n / count;
            let Some(t) = watch.indices(n).map(|k| (start + k) % n).find(|&t| !taken[t] && !mesh.degenerate[t]) else { break };
            let tris = trial(mesh, t, face);
            for &u in watch.watched(&tris) {
                taken[u] = true;
            }
            taken[t] = true;
            seeds.push((t, area(mesh, &tris)));
        }
        watch.check()?;
        if seeds.is_empty() {
            break;
        }
        // the same seeds at TRIAL_STEP x both tolerances
        let (was_rel, was_floor) = (mesh.on_rel, settings.face_floor);
        let rel = if point { (TRIAL_STEP * was_rel).min(super::measurements::MAX_TOL) } else { was_rel };
        mesh.on_rel = rel;
        settings.face_floor = was_floor.map(|f| TRIAL_STEP * f);
        let wide = settings.face_tol();
        let mut helped = 0;
        // each region's area at the wider tolerances, its area at the tolerances now once they are kept
        let mut wider: Vec<(usize, f64)> = Vec::with_capacity(seeds.len());
        for &(t, before) in watch.watched(&seeds) {
            let tris = trial(mesh, t, wide);
            for &u in watch.watched(&tris) {
                taken[u] = true;
            }
            let after = area(mesh, &tris);
            if after >= TRIAL_GAIN * before {
                helped += 1;
            }
            wider.push((t, after));
        }
        watch.check()?;
        let n = seeds.len();
        let stop = 2 * helped <= n || (rel <= was_rel && settings.face_floor == was_floor);
        if stop {
            mesh.on_rel = was_rel;
            settings.face_floor = was_floor;
        }
        let (tol, face) = (mesh.exact(), settings.face_tol());
        let verdict = if stop { "kept" } else { "widened" };
        watch.note(|| {
            format!(
                "tolerance game round {round}: {helped} of {n} trial regions hold {TRIAL_GAIN}x their area or more at {TRIAL_STEP}x; {verdict}: point {tol:.3e}, face {}",
                face_text(face)
            )
        });
        if stop {
            break;
        }
        widened += 1;
        seeds = wider;
    }
    watch.hold(Holder::Regions, 0)?;
    Ok(widened)
}

/// A face tolerance in words (the tolerance game's notes).
fn face_text(face: FaceTol) -> String {
    match face {
        FaceTol::Within(f) => format!("{f:.3e}"),
        FaceTol::ChordAtLeast(f) => format!("each chord's own sag, at least {f:.3e}"),
        FaceTol::Chord => "each chord's own sag".to_string(),
    }
}

/// The most facets first; ties by the first facet.
fn by_size(a: &Region, b: &Region) -> std::cmp::Ordering {
    b.support.len().cmp(&a.support.len()).then(a.support.first().cmp(&b.support.first()))
}

/// A region's bytes (see watch.rs, the ledger): the region and its facets.
fn region_bytes(v: &Region) -> usize {
    std::mem::size_of::<Region>() + v.support.len() * std::mem::size_of::<usize>()
}

/// The first fill's walls (see [`surfaces_within`]): each facet's edges, in its adjacency's order, closed or not. An
/// edge is closed where a scaffold plane, taken as going on without end, passes between its two facets (each
/// centroid more than the tolerance off it, on either side), and along a scaffold loop plane's loop.
#[derive(Clone)]
pub(crate) struct Barriers {
    /// Where each facet's edges start in `closed`.
    start: Vec<usize>,
    /// Each edge's wall: 0 open, k + 1 the kth plane, OUTLINE a loop plane's loop.
    closed: Vec<u32>,
}

/// A wall along a scaffold loop plane's loop (Barriers::closed).
const OUTLINE: u32 = u32::MAX;

impl Barriers {
    /// No walls: every edge open.
    pub(crate) fn none() -> Barriers {
        Barriers { start: Vec::new(), closed: Vec::new() }
    }

    /// Whether facet `t`'s `k`th edge (in its adjacency) is a wall.
    fn blocks(&self, t: usize, k: usize) -> bool {
        self.wall(t, k) != 0
    }

    /// Facet `t`'s `k`th edge's wall (Barriers::closed).
    fn wall(&self, t: usize, k: usize) -> u32 {
        self.start.get(t).and_then(|&s| self.closed.get(s + k)).copied().unwrap_or(0)
    }

    fn bytes(&self) -> usize {
        self.start.len() * std::mem::size_of::<usize>() + self.closed.len() * std::mem::size_of::<u32>()
    }
}

/// The walls of `mesh` (see [`Barriers`]): `planes` as going on without end, and the edges between the facet pairs
/// of `outline`. A sharp edge is no wall: the fill scores it low ([`bend_score`]).
fn barriers(mesh: &Mesh, planes: &[Surface], outline: &[(usize, usize)], tol: f64, watch: &Watch) -> Barriers {
    let mut start = Vec::with_capacity(mesh.count + 1);
    let mut n = 0usize;
    for span in watch.spans(mesh.count) {
        for t in span {
            start.push(n);
            n += mesh.adjacency[t].len();
        }
    }
    if watch.stopped() || start.len() != mesh.count {
        return Barriers::none();
    }
    let mut closed = vec![0u32; n];
    // each facet's side of the plane: -1, 0 (within the tolerance), +1
    let mut side = vec![0i8; mesh.count];
    for (p, s) in watch.watched(planes.iter().enumerate()) {
        for span in watch.spans(mesh.count) {
            for t in span {
                let d = s.distance(mesh.centroids[t]);
                side[t] = if d > tol {
                    1
                } else if d < -tol {
                    -1
                } else {
                    0
                };
            }
        }
        for span in watch.spans(mesh.count) {
            for t in span {
                for (k, e) in mesh.adjacency[t].iter().enumerate() {
                    if side[t] * side.get(e.neighbor).copied().unwrap_or(0) < 0 && closed[start[t] + k] == 0 {
                        closed[start[t] + k] = p as u32 + 1;
                    }
                }
            }
        }
    }
    for &(a, b) in watch.watched(outline) {
        for (t, u) in [(a, b), (b, a)] {
            let Some(edges) = mesh.adjacency.get(t) else { continue };
            for (k, e) in edges.iter().enumerate() {
                if e.neighbor == u {
                    closed[start[t] + k] = OUTLINE;
                }
            }
        }
    }
    if watch.stopped() {
        return Barriers::none();
    }
    Barriers { start, closed }
}

/// The facets [`overfill`] adds to `support`, ring by ring (the nearest ring first).
fn overfill_rings(support: &[usize], mesh: &Mesh, s: &Surface, tol: f64, face_tol: FaceTol, watch: &Watch) -> Vec<usize> {
    let curved = s.kind().curved();
    let mut seen: HashSet<usize> = watch.watched(support).copied().collect();
    let mut ring: Vec<usize> = support.to_vec();
    let mut out: Vec<usize> = Vec::new();
    for _ in 0..OVERFILL_RINGS {
        let mut next = Vec::new();
        for &t in watch.watched(&ring) {
            for e in &mesh.adjacency[t] {
                let u = e.neighbor;
                if !seen.contains(&u) && !mesh.degenerate[u] && holds_face(u, mesh, s, tol, face_tol) && !(curved && size_crease(t, u, mesh)) {
                    seen.insert(u);
                    next.push(u);
                }
            }
        }
        if next.is_empty() || watch.stopped() {
            break;
        }
        out.extend_from_slice(&next);
        ring = next;
    }
    out
}

/// The fill's state (Game::play): the regions, each facet's region, and the border, the best score first.
pub struct Fill {
    regions: Vec<Region>,
    owner: Vec<usize>,
    /// (score, when it was reached, the region, the facet): the best score first, then the one reached first (a
    /// face of equal scores fills in rings round its seed)
    border: std::collections::BinaryHeap<(u64, std::cmp::Reverse<u64>, usize, usize)>,
    /// how many facets have been put on the border
    reached: u64,
    /// each region's area and perimeter, for the compactness in the score (compact_score)
    outline: Vec<(f64, f64)>,
    face_tol: FaceTol,
    /// Whether the regions are fitted again as they change (Fill::refit): each region's facets now, and how many it had
    /// when last fitted; how many fits were kept.
    refits: bool,
    count: Vec<usize>,
    fitted_at: Vec<usize>,
    refitted: usize,
    /// Each region's facets, as they were given it (some taken by another since: Fill::facets keeps those it has).
    members: Vec<Vec<usize>>,
    /// The regions that gained or lost facets to claims since they were last fitted (Fill::settle).
    unsettled: std::collections::BTreeSet<usize>,
    /// Each facet's region it was last claimed from (Game::step_watched), usize::MAX when none: it never goes back.
    left: Vec<usize>,
    /// The regions a pass has yet to visit (Game::play), by their facets now: (count, the region, the lowest first
    /// among equals), kept as the counts change (Fill::set_count), so the largest is the last; and whether each is
    /// in it.
    queue: std::collections::BTreeSet<(usize, std::cmp::Reverse<usize>)>,
    queued: Vec<bool>,
    /// Each region's sparse cloud (cloud.rs), kept as it gains and loses facets (Fill::cloud_gain).
    clouds: Vec<Cloud>,
}

impl Fill {
    fn new(mesh: &Mesh, face_tol: FaceTol) -> Fill {
        Fill {
            regions: Vec::new(),
            owner: vec![usize::MAX; mesh.count],
            border: std::collections::BinaryHeap::new(),
            reached: 0,
            outline: Vec::new(),
            face_tol,
            refits: false,
            count: Vec::new(),
            fitted_at: Vec::new(),
            refitted: 0,
            members: Vec::new(),
            unsettled: Default::default(),
            left: vec![usize::MAX; mesh.count],
            queue: Default::default(),
            queued: Vec::new(),
            clouds: Vec::new(),
        }
    }

    /// Region `i` has `n` facets now: its count, and its place in the queue when queued.
    fn set_count(&mut self, i: usize, n: usize) {
        let Some(c) = self.count.get_mut(i) else { return };
        let was = std::mem::replace(c, n);
        if self.queued.get(i) == Some(&true) && was != n {
            self.queue.remove(&(was, std::cmp::Reverse(i)));
            if n > 0 {
                self.queue.insert((n, std::cmp::Reverse(i)));
            }
        }
    }

    /// Every region with facets queued for a pass to visit, the largest first ([`Fill::next_largest`]).
    fn queue_all(&mut self) {
        self.queue.clear();
        self.queued = self.count.iter().map(|&c| c > 0).collect();
        for (i, &c) in self.count.iter().enumerate() {
            if c > 0 {
                self.queue.insert((c, std::cmp::Reverse(i)));
            }
        }
    }

    /// The largest region queued, by its facets now (the lowest numbered among equals), taken off the queue; None once
    /// it is empty.
    fn next_largest(&mut self) -> Option<usize> {
        let (_, std::cmp::Reverse(i)) = self.queue.pop_last()?;
        if let Some(q) = self.queued.get_mut(i) {
            *q = false;
        }
        Some(i)
    }

    /// Region `v` joins the fill from `seed`: the facets of it no region has yet are its, the facets beside them on the
    /// border. Its cloud `cloud` (exploring's, grown over the facets it explored: the fill taking them again offers it
    /// only those it does not hold), else one built on its facets. Returns its number.
    #[allow(clippy::too_many_arguments)] // reason: the region, its seed, its fit's size and cloud, the mesh, the walls, the watch
    fn add(&mut self, v: Region, seed: &[usize], fitted_on: usize, cloud: Option<Cloud>, mesh: &Mesh, bar: &Barriers, watch: &Watch) -> usize {
        let i = self.add_still(v, seed, fitted_on, cloud, mesh, watch);
        // in the order they were taken
        let mine = self.members.get(i).cloned().unwrap_or_default();
        for &t in watch.watched(&mine) {
            self.reach(t, mesh, bar, watch);
        }
        i
    }

    /// [`Fill::add`] without its border: the region is not grown by the fill (none of the facets beside it queued).
    fn add_still(&mut self, v: Region, seed: &[usize], fitted_on: usize, cloud: Option<Cloud>, mesh: &Mesh, watch: &Watch) -> usize {
        let i = self.regions.len();
        self.regions.push(v);
        self.outline.push((0.0, 0.0));
        let mut mine = Vec::new();
        for &t in watch.watched(seed) {
            if self.owner.get(t) == Some(&usize::MAX) {
                self.outline[i] = grown_outline(self.outline[i], t, mesh, |n| self.owner.get(n) == Some(&i));
                self.owner[t] = i;
                mine.push(t);
            }
        }
        watch.record_coarse(|| Event::RegionAdded { region: i, kind: self.regions[i].surface.kind(), facets: mine.clone() });
        if let Some(v) = self.regions.get(i) {
            surfaced(watch, Some(i), v, mesh);
        }
        self.clouds.push(cloud.unwrap_or_else(|| Cloud::build(mesh, &mine, watch)));
        watch.record_step(|| Event::CloudSet { region: i, facets: self.clouds.last().map(|c| c.facets.clone()).unwrap_or_default() });
        self.members.push(mine.clone());
        self.count.push(mine.len());
        self.queued.push(false);
        self.fitted_at.push(fitted_on.max(mine.len()).max(1));
        i
    }

    /// Region `j`'s facets (`theirs`) all go to region `i`, on `surface` (fitted on both) or its own (None): its region
    /// the two joined, the edges between them off the perimeter; `j` left with none. Then the facets beside a facet no
    /// region has reach again: those it took, or all of its with a new surface; on its own surface, fitted again once
    /// its facets have doubled since its last fit ([`Fill::refit`]).
    #[allow(clippy::too_many_arguments)] // reason: the fill's own state, the two regions and what moves between them
    fn merge(&mut self, j: usize, i: usize, surface: Option<Surface>, theirs: &[usize], mesh: &Mesh, bar: &Barriers, watch: &Watch) {
        let between: f64 = watch
            .watched(theirs)
            .map(|&t| {
                mesh.adjacency[t].iter().filter(|e| self.owner.get(e.neighbor) == Some(&i)).map(|e| shared_edge(mesh, t, e.neighbor)).sum::<f64>()
            })
            .sum();
        if let (Some(&a), Some(&b)) = (self.outline.get(i), self.outline.get(j)) {
            self.outline[i] = (a.0 + b.0, (a.1 + b.1 - 2.0 * between).max(0.0));
            self.outline[j] = (0.0, 0.0);
        }
        for &t in watch.watched(theirs) {
            self.owner[t] = i;
        }
        if let Some(m) = self.members.get_mut(i) {
            m.extend_from_slice(theirs);
        }
        if let Some(m) = self.members.get_mut(j) {
            m.clear();
        }
        let (n, at) = (self.count.get(j).copied().unwrap_or(0), self.count.get(i).copied().unwrap_or(0));
        self.set_count(i, at + n);
        self.set_count(j, 0);
        // the cloud of the two as one, from their two clouds (built over all the facets once they double)
        let theirs_cloud = self.clouds.get_mut(j).map(std::mem::take).unwrap_or_default();
        if let Some(c) = self.clouds.get_mut(i) {
            *c = Cloud::merged(mesh, c, &theirs_cloud, at + n, watch);
            watch.record_step(|| Event::CloudSet { region: i, facets: c.facets.clone() });
        }
        watch.record_coarse(|| Event::Merged { from: j, into: i, refitted: surface.map(|s| s.kind()) });
        let from = match (surface, self.regions.get_mut(i)) {
            (Some(s), Some(v)) => {
                v.surface = s;
                surfaced(watch, Some(i), v, mesh);
                self.facets(i, watch)
            }
            _ => theirs.to_vec(),
        };
        for &t in watch.watched(&from) {
            if mesh.adjacency[t].iter().any(|e| self.owner.get(e.neighbor) == Some(&usize::MAX)) {
                self.reach(t, mesh, bar, watch);
            }
        }
        // fitted on both: fitted at its size now; taken on its own surface, fitted again once its facets double since
        // its last fit, as it grows facet by facet (Fill::step): a surface read on a few facets, holding many more
        // within the tolerance, is no closer for them until fitted on them
        if surface.is_some() {
            if let Some(f) = self.fitted_at.get_mut(i) {
                *f = (at + n).max(1);
            }
        } else if self.refits && self.fitted_at.get(i).is_some_and(|&f| at + n >= 2 * f) {
            self.refit(i, "a merge doubled its facets since its last fit", mesh, bar, watch);
        }
    }

    /// Facets `tris` of region `i` given up: no region's, the region's outline shrunk round them, its surface as it
    /// was (it holds the rest); a region left with none takes no more (Fill::step).
    fn release(&mut self, i: usize, tris: &[usize], mesh: &Mesh, watch: &Watch) {
        for &t in watch.watched(tris) {
            if self.owner.get(t) != Some(&i) {
                continue;
            }
            if let Some(&o) = self.outline.get(i) {
                self.outline[i] = shrunk_outline(o, t, mesh, |n| self.owner.get(n) == Some(&i));
            }
            self.owner[t] = usize::MAX;
            watch.record_step(|| Event::Released { region: i, facet: t });
            let c = self.count.get(i).copied().unwrap_or(0);
            self.set_count(i, c.saturating_sub(1));
        }
        if self.count.get(i) == Some(&0)
            && let Some(o) = self.outline.get_mut(i)
        {
            *o = (0.0, 0.0);
        }
        let owner = &self.owner;
        if let Some(c) = self.clouds.get_mut(i) {
            for t in c.retain(|t| owner.get(t) == Some(&i)) {
                watch.record_step(|| Event::Cloud { region: Some(i), facet: t, change: CloudChange::Dropped });
            }
        }
    }

    /// Facet `t` joined region `i`: offered to its cloud (Cloud::offer: added, or taking the place of a point of its
    /// closest pair, or not).
    fn cloud_gain(&mut self, i: usize, t: usize, mesh: &Mesh, watch: &Watch) {
        let n = self.count.get(i).copied().unwrap_or(0);
        if let Some(change) = self.clouds.get_mut(i).and_then(|c| c.offer(mesh, t, n)) {
            watch.record_step(|| Event::Cloud { region: Some(i), facet: t, change });
        }
    }

    /// Each region that gained or lost facets to claims fitted again ([`Fill::refit`]), once.
    fn settle(&mut self, mesh: &Mesh, bar: &Barriers, watch: &Watch) {
        for i in std::mem::take(&mut self.unsettled) {
            if watch.stopped() {
                return;
            }
            self.refit(i, "it gained or lost facets to claims", mesh, bar, watch);
        }
    }

    /// Region `i`'s cloud now (cloud.rs): the facets of it still its own, a few spread evenly over it.
    fn cloud(&self, i: usize) -> Vec<usize> {
        let Some(c) = self.clouds.get(i) else { return Vec::new() };
        c.facets.iter().copied().filter(|&t| self.owner.get(t) == Some(&i)).collect()
    }

    /// The facets region `i` (its facets now, `mine`) is fitted on: its cloud once it has more than a small cloud's
    /// points (a few facets spread evenly over it: where it is densely faceted, its many facets do not outweigh the
    /// rest), else all of them. A surface fitted on it is then held to every facet.
    fn fit_set(&self, i: usize, mine: &[usize]) -> Vec<usize> {
        let cloud = if mine.len() > CLOUD_SMALL { self.cloud(i) } else { Vec::new() };
        if cloud.len() >= CURVED_SEED { cloud } else { mine.to_vec() }
    }

    /// Region `i`'s facets now, sorted.
    fn facets(&self, i: usize, watch: &Watch) -> Vec<usize> {
        let Some(m) = self.members.get(i) else { return Vec::new() };
        let mut out: Vec<usize> = watch.watched(m).copied().filter(|&t| self.owner.get(t) == Some(&i)).collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Facet `t` (no region's, or another's) is region `i`'s now.
    fn give(&mut self, t: usize, i: usize) {
        if let Some(o) = self.owner.get_mut(t) {
            *o = i;
        }
        if let Some(m) = self.members.get_mut(i) {
            m.push(t);
        }
    }

    /// FITTED AGAIN. Region `i`'s kind fitted on its facets now (its cloud once large: fit_set), kept when it holds
    /// every one of them (at the region's tolerance, facing along); then its facets beside a facet no region has reach again, so the facets the new
    /// surface holds join the border (it only grows). `why`: what asked for it (recorded).
    fn refit(&mut self, i: usize, why: &'static str, mesh: &Mesh, bar: &Barriers, watch: &Watch) {
        let since = self.fitted_at.get(i).copied().unwrap_or(0);
        if let Some(c) = self.count.get(i).copied() {
            self.fitted_at[i] = c.max(1);
        }
        let support = self.facets(i, watch);
        let Some(v) = self.regions.get(i) else { return };
        if support.len() < CURVED_SEED || watch.stopped() {
            return;
        }
        // fitted on its cloud once large (fit_set), the surface then held to those facets first, at a glance, then to
        // every facet
        let on = self.fit_set(i, &support);
        let t0 = watch.step_clock();
        let fit = fit_region_as(v.surface.kind(), &on, mesh, watch);
        let held = fit.as_ref().is_some_and(|fit| {
            holds_all_faces(&fit.surface, &on, mesh, v.tol, self.face_tol, watch)
                && holds_all_faces(&fit.surface, &support, mesh, v.tol, self.face_tol, watch)
        });
        watch.record_coarse(|| {
            let worst = fit.as_ref().map_or(f64::INFINITY, |f| {
                watch.watched(&support).map(|&t| corner_dist(t, mesh, &f.surface)).fold(0.0, f64::max) / v.tol.max(f64::MIN_POSITIVE)
            });
            Event::Refit { region: i, kind: v.surface.kind(), on: on.len(), held, worst, took: (watch.step_clock() - t0).max(0.0), why, since }
        });
        let Some(fit) = fit else { return };
        if !held {
            return;
        }
        self.regions[i].surface = fit.surface;
        surfaced(watch, Some(i), &self.regions[i], mesh);
        self.refitted += 1;
        for &t in watch.watched(&support) {
            if mesh.adjacency[t].iter().any(|e| self.owner.get(e.neighbor) == Some(&usize::MAX)) {
                self.reach(t, mesh, bar, watch);
            }
        }
    }

    /// The facets beside facet `t` (its region's) that its region's surface holds, onto the border.
    fn reach(&mut self, t: usize, mesh: &Mesh, bar: &Barriers, watch: &Watch) {
        let Some(&i) = self.owner.get(t) else { return };
        let Some(v) = self.regions.get(i) else { return };
        let Some(&outline) = self.outline.get(i) else { return };
        let curved = v.surface.kind().curved();
        for (k, e) in mesh.adjacency[t].iter().enumerate() {
            let u = e.neighbor;
            // the tests in order, the first failing one the reason (recorded: steps.rs)
            let why = match self.owner.get(u).copied() {
                None => Some(Refused::Taken(usize::MAX)),
                Some(o) if o != usize::MAX => Some(Refused::Taken(o)),
                _ if bar.blocks(t, k) => Some(Refused::Wall),
                _ if mesh.degenerate[u] => Some(Refused::Degenerate),
                // how far off: measured only when recorded
                _ if !holds_face(u, mesh, &v.surface, v.tol, self.face_tol) => Some(Refused::Off(f64::NAN)),
                _ if curved && size_crease(t, u, mesh) => Some(Refused::Crease),
                _ => None,
            };
            if let Some(why) = why {
                // a facet of its own region is no decision
                if why != Refused::Taken(i) {
                    watch.record_step(|| {
                        let why = match why {
                            Refused::Off(_) => Refused::Off(corner_dist(u, mesh, &v.surface) / v.tol.max(f64::MIN_POSITIVE)),
                            w => w,
                        };
                        Event::NotReached { region: i, facet: u, from: t, why }
                    });
                }
                continue;
            }
            let (area, perimeter) = grown_outline(outline, u, mesh, |n| self.owner.get(n) == Some(&i));
            let score = join_score(e.angle, t, u, mesh) * compact_score(area, perimeter);
            watch.record_step(|| Event::Reached { region: i, facet: u, from: t, score });
            self.border.push((score.max(0.0).to_bits(), std::cmp::Reverse(self.reached), i, u));
            self.reached += 1;
        }
    }

    /// Facet `u` goes to region `i` whoever has it (the overfill), and the facets beside it it holds join the border.
    fn claim(&mut self, u: usize, i: usize, mesh: &Mesh, bar: &Barriers, watch: &Watch) {
        let Some(&was) = self.owner.get(u) else { return };
        if was == i {
            return;
        }
        if was != usize::MAX
            && let Some(&o) = self.outline.get(was)
        {
            self.outline[was] = shrunk_outline(o, u, mesh, |n| self.owner.get(n) == Some(&was));
        }
        if let Some(&o) = self.outline.get(i) {
            self.outline[i] = grown_outline(o, u, mesh, |n| self.owner.get(n) == Some(&i));
        }
        self.give(u, i);
        watch.record_step(|| Event::Given { region: i, facet: u, was: (was != usize::MAX).then_some(was), how: Given::Claimed });
        let c = self.count.get(i).copied().unwrap_or(0);
        self.set_count(i, c + 1);
        if let Some(&c) = self.count.get(was) {
            self.set_count(was, c.saturating_sub(1));
        }
        if let Some(c) = self.clouds.get_mut(was) {
            for t in c.retain(|t| t != u) {
                watch.record_step(|| Event::Cloud { region: Some(was), facet: t, change: CloudChange::Dropped });
            }
        }
        self.cloud_gain(i, u, mesh, watch);
        self.reach(u, mesh, bar, watch);
        // both to be fitted again, the one that gains it and the one that loses it, once the claims settle
        // (Fill::settle: one fit each, however many facets moved)
        if self.refits {
            self.unsettled.insert(i);
            if was != usize::MAX {
                self.unsettled.insert(was);
            }
        }
    }

    /// The best-scored facet on the border no region has yet goes to the region that reached it: (the facet, the region).
    /// None once the border is empty.
    /// With refits, the region fitted again each time its facets double.
    fn step(&mut self, mesh: &Mesh, bar: &Barriers, watch: &Watch) -> Option<(usize, usize)> {
        while let Some((_, _, i, u)) = self.border.pop() {
            // a facet taken by then, or a region merged into another (none of its own left)
            if self.owner.get(u) != Some(&usize::MAX) || (self.refits && self.count.get(i) == Some(&0)) {
                continue;
            }
            if let Some(&o) = self.outline.get(i) {
                self.outline[i] = grown_outline(o, u, mesh, |n| self.owner.get(n) == Some(&i));
            }
            self.give(u, i);
            watch.record_step(|| Event::Given { region: i, facet: u, was: None, how: Given::Grown });
            let c = self.count.get(i).copied().unwrap_or(0);
            self.set_count(i, c + 1);
            self.cloud_gain(i, u, mesh, watch);
            self.reach(u, mesh, bar, watch);
            if self.refits && self.count.get(i).zip(self.fitted_at.get(i)).is_some_and(|(&c, &f)| c >= 2 * f) {
                self.refit(i, "growing, its facets doubled since its last fit", mesh, bar, watch);
            }
            return Some((u, i));
        }
        None
    }

    fn bytes(&self) -> usize {
        self.border.capacity() * std::mem::size_of::<(u64, std::cmp::Reverse<u64>, usize, usize)>()
            + (self.owner.len() + self.left.len()) * std::mem::size_of::<usize>()
            + self.members.iter().map(|m| m.len() * std::mem::size_of::<usize>()).sum::<usize>()
            + (self.queue.len() + self.queued.len()) * 2 * std::mem::size_of::<usize>()
            + self.clouds.iter().map(Cloud::bytes).sum::<usize>()
    }

    /// The regions, each on the facets it filled (sorted), in the order they joined.
    fn into_regions(self, mesh: &Mesh, watch: &Watch) -> Vec<Region> {
        let mut on: Vec<Vec<usize>> = vec![Vec::new(); self.regions.len()];
        for t in watch.indices(mesh.count) {
            if let Some(list) = self.owner.get(t).and_then(|&o| on.get_mut(o)) {
                list.push(t);
            }
        }
        let owner = &self.owner;
        let clouds = self.clouds;
        watch
            .watched(self.regions.into_iter().zip(on).enumerate())
            .map(|(i, (v, support))| {
                let cloud = clouds.get(i).map(|c| c.facets.iter().copied().filter(|&t| owner.get(t) == Some(&i)).collect()).unwrap_or_default();
                Region { support, cloud, ..v }
            })
            .collect()
    }
}

/// A painting's outlines and deviation (Game::score).
struct Score {
    perimeter: f64,
    rms: f64,
    worst: f64,
    /// The facets' face distances (measurements::face_distance: the farthest of each one's corners and edge midpoints)
    /// from their regions' surfaces: the RMS, by area, and the worst.
    face_rms: f64,
    face_worst: f64,
}

impl Score {
    fn say(&self, mesh: &Mesh) -> String {
        let tol = mesh.exact().max(f64::MIN_POSITIVE);
        format!(
            "perimeter {:.6}, rms {:.3}x the tolerance, worst {:.2}x, face distance rms {:.3}x, worst {:.2}x",
            self.perimeter,
            self.rms / tol,
            self.worst / tol,
            self.face_rms / tol,
            self.face_worst / tol
        )
    }
}

/// `now` against `was`, in percent.
fn change(now: f64, was: f64) -> f64 {
    if was > 0.0 { 100.0 * (now - was) / was } else { 0.0 }
}

/// THE GAME: the regions' seeding, fill and reclaiming passes ([`Game::play`]), within the walls (every scaffold plane
/// as going on without end, the loop planes' loops): each facet no region has seeds a region by exploring
/// ([`Game::seed`]), the regions fill one facet at a time ([`Game::step_watched`]), and each region overfills in turn
/// ([`Game::overfill`]).
struct Game {
    axes: Vec<Axis>,
    bar: Barriers,
    fill: Fill,
    /// Facets an overfill claims, each for its region, the nearest ring first (taken before the fill goes on).
    claims: std::collections::VecDeque<(usize, usize)>,
    /// The claims made for compactness (Game::compacts); the facets claimed this overfill.
    compacted: usize,
    moved: HashSet<usize>,
    /// How many groups merged whole into another (Game::merge_neighbours).
    merged: usize,
    /// how many regions the passes' removal fitted as another kind (Game::better_kind)
    retyped: usize,
    /// How many facets the last seed was picked on.
    explored: usize,
    /// The regions that did not merge into a region (Game::merge_neighbours): (it, the neighbour), the neighbour's size and
    /// this region's kind then.
    unmerged: HashMap<(usize, usize), (usize, Kind)>,
    /// Each region no simpler kind held (Game::simplify_kinds), with its facet count then: tried again only once it
    /// has changed.
    unsimplified: HashMap<usize, usize>,
}

impl Game {
    /// A game on `mesh` with `axes` and its walls `bar`, facets' edges' midpoints within what `face_tol` allows of
    /// their surface (measurements::lies_along).
    fn playing(mesh: &Mesh, axes: Vec<Axis>, bar: Barriers, face_tol: FaceTol) -> Game {
        Game {
            axes,
            bar,
            fill: Fill { refits: true, ..Fill::new(mesh, face_tol) },
            claims: Default::default(),
            compacted: 0,
            moved: HashSet::new(),
            merged: 0,
            retyped: 0,
            explored: 0,
            unmerged: HashMap::new(),
            unsimplified: HashMap::new(),
        }
    }

    /// A region seeded at facet `t` (one no region has), its kind found by exploring ([`explore`]): the region grown
    /// from it, on its facets' normals, with no surface yet; at each size every kind fitted on it, alive while it holds
    /// all of it; at the last size any kind is alive, the simplest of those. Then (the rewind: the exploring took
    /// nothing) the region on the surface fitted on the facets it was picked on, its tolerance a little over their
    /// farthest corner (at most SHORT_REACH x the mesh's), and the fill starts again from `t` alone, knowing its
    /// surface. Returns its number, None when `t` is taken.
    fn seed(&mut self, mesh: &Mesh, t: usize, watch: &Watch) -> Option<usize> {
        if self.fill.owner.get(t) != Some(&usize::MAX) || mesh.degenerate.get(t) != Some(&false) {
            return None;
        }
        let tol = mesh.exact();
        let (surface, seed, cloud) = explore_cloud(t, mesh, &self.fill.owner, &self.axes, &self.bar, self.fill.face_tol, watch);
        self.explored = seed.len();
        let far = watch.watched(&seed).map(|&u| corner_dist(u, mesh, &surface)).fold(0.0, f64::max);
        let start = (WIDEN_MARGIN * far).clamp(tol, SHORT_REACH * tol);
        // the surface as explored, not grown nor fitted again before the fill (grown over all it held, past any
        // crease, and fitted again there, a cone would bend onto the cylinder beside it): the fill refits it on the
        // facets it takes
        let own = start;
        let v = Region { surface, support: Vec::new(), tol: own, kept: false, cloud: Vec::new() };
        // the region is the facets explored, with the cloud exploring grew over them: exploring takes the place of
        // the regrow from `t` and of the fill over them (neither run again)
        Some(self.fill.add_still(v, &seed, seed.len(), Some(cloud).filter(|c| !c.facets.is_empty()), mesh, watch))
    }

    /// [`Game::step`], asking `watch`.
    ///
    /// A facet both regions' surfaces hold moves to the one it lies closer to by its face distance by more than
    /// CLAIM_MARGIN of the tolerance, never to one it lies farther from by more; the reverse is then farther, so never
    /// made.
    fn step_watched(&mut self, mesh: &Mesh, watch: &Watch) -> Option<(usize, usize)> {
        while let Some((u, i)) = self.claims.pop_front() {
            if watch.ticks(1) {
                return None;
            }
            // ONE WAY. A facet no region has, this region's surface holding it; or another region's: where its own
            // surface no longer holds it and it lies closer to this one; where both hold it and it lies clearly closer
            // to this one by its face distance; or where both hold it, it lies about as close to either, this one within
            // the mesh's tolerance, and the two outlines get more compact (compacts: the outline outranks how close each surface lies, within tolerance). The reverse of a move is so
            // refused (its outlines less compact, or a facet its claimer does not hold), and a facet never goes back to
            // the region it was claimed from; each facet once an overfill, so the claims end
            let j = self.fill.owner.get(u).copied().unwrap_or(usize::MAX);
            if j == i || !self.moved.insert(u) || self.fill.left.get(u) == Some(&i) {
                continue;
            }
            let face_tol = self.fill.face_tol;
            let Some(a) = self.fill.regions.get(i) else { continue };
            if !holds_face(u, mesh, &a.surface, a.tol, face_tol) {
                continue;
            }
            if let Some(b) = self.fill.regions.get(j) {
                // its own surface no longer holding it: onto this one only if it lies closer to it
                if !holds_face(u, mesh, &b.surface, b.tol, face_tol) {
                    if corner_dist(u, mesh, &a.surface) >= corner_dist(u, mesh, &b.surface) {
                        continue;
                    }
                } else {
                    // both holding it: by its face distance (its edges' midpoints too: a facet with its corners on a
                    // rim lies off the curve between them), onto this one where it lies clearly closer to it; never
                    // where clearly farther; about as close (the mesh's rounding), for compactness alone, only onto a
                    // surface within the mesh's tolerance of it (a region's own may be wider): the outline bought with
                    // no deviation past the one asked for
                    let (fa, fb) = (face_distance(u, mesh, &a.surface), face_distance(u, mesh, &b.surface));
                    let margin = CLAIM_MARGIN * mesh.exact();
                    if fa > fb + margin {
                        continue;
                    }
                    if fa + margin >= fb {
                        if !holds_face(u, mesh, &a.surface, mesh.exact(), face_tol) || !self.compacts(u, i, j, mesh) {
                            continue;
                        }
                        self.compacted += 1;
                    }
                }
            }
            if j != usize::MAX
                && let Some(l) = self.fill.left.get_mut(u)
            {
                *l = j;
            }
            self.fill.claim(u, i, mesh, &self.bar, watch);
            // and on: each neighbour of it another region has that this region's surface holds (decided as it comes up)
            if let Some(a) = self.fill.regions.get(i) {
                let curved = a.surface.kind().curved();
                for e in &mesh.adjacency[u] {
                    let n = e.neighbor;
                    if self.fill.owner.get(n).is_some_and(|&j| j != i && j != usize::MAX)
                        && !self.moved.contains(&n)
                        && !mesh.degenerate[n]
                        && holds_face(n, mesh, &a.surface, a.tol, self.fill.face_tol)
                        && !(curved && size_crease(u, n, mesh))
                    {
                        self.claims.push_back((n, i));
                    }
                }
            }
            return Some((u, i));
        }
        // the claims settled: the regions they moved facets between fitted again, then the fill goes on
        if !self.fill.unsettled.is_empty() {
            self.fill.settle(mesh, &self.bar, watch);
        }
        self.fill.step(mesh, &self.bar, watch)
    }

    /// The game played with no hand on it, as the painting seeds its regions ([`painted_on`]): the regions it was given
    /// fill first; then each facet of `order` no region has seeds a region ([`Game::seed`]: explored, the fill started
    /// again from it alone, knowing its kind) and the regions fill until none can go on; past `budget` facets explored
    /// in all, a facet seeds its own plane instead: the first pass. Then, up to `passes` in all, passes reclaiming:
    /// first the facets past the face tolerance given up by their regions ([`Game::remove_unheld`]), then each region in
    /// turn overfills ([`Game::overfill`]: its neighbours merged whole where one fit holds both, then facets claimed past
    /// it, another region's or none's, while its surface holds them) and the fill goes on, and last the facets left
    /// unpainted seeded and filled as in the first pass ([`Game::seed_unpainted`]); while a pass makes the outlines
    /// shorter, the deviation or the face distances lower (Game::score; each pass told to the watch's debug). Returns
    /// the facets explored.
    #[allow(clippy::too_many_arguments)] // reason: the game, the facets in order, the budget, the passes and whether the first is played
    fn play(&mut self, mesh: &Mesh, order: &[usize], budget: f64, passes: usize, watch: &Watch) -> usize {
        let mut work = 0usize;
        let mut charge = watch.charge("the game's fill");
        // 4.5.1 the first pass (the fill, exploring each facet left)
        let step = watch.begin("4.5.1", "pass 1: the fill, exploring");
        {
            phase(watch, "the fill", true);
            self.run(mesh, &mut charge, watch);
            phase(watch, "the fill", false);
            phase(watch, "simpler kinds", true);
            self.simplify_kinds(mesh, 1, watch);
            phase(watch, "simpler kinds", false);
            phase(watch, "parts too small for their kind released", true);
            self.release_unsupported(mesh, 1, watch);
            phase(watch, "parts too small for their kind released", false);
            phase(watch, "the facets left seeded and filled", true);
            self.seed_unpainted(mesh, order, budget, &mut work, &mut charge, true, watch);
            phase(watch, "the facets left seeded and filled", false);
        }
        // the passes: the first, the fill above; then, up to `passes` in all, reclaiming each region's neighbours (each
        // region in turn overfilling, then the fill), while one makes the outlines shorter, the deviation or the face
        // distances lower
        phase(watch, "scoring", true);
        let mut was = self.score(mesh, watch);
        phase(watch, "scoring", false);
        step.done(|| format!("{} regions; {}", self.fill.count.iter().filter(|&&c| c > 0).count(), was.say(mesh)));
        for pass in 2..=passes {
            // 4.5.<pass> a pass reclaiming
            let step = watch.begin(format!("4.5.{pass}"), "pass: reclaiming");
            let (merged, compacted, refitted) = (self.merged, self.compacted, self.fill.refitted);
            // first, the facets past the face tolerance given up by their regions, open to the claims
            let retyped = self.retyped;
            phase(watch, "facets off their surfaces removed", true);
            let (removed, emptied) = self.remove_unheld(mesh, pass, watch);
            phase(watch, "facets off their surfaces removed", false);
            let taken: usize = self.fill.count.iter().sum();
            let mut moved = 0usize;
            // the largest region first, by its facets as they are when its turn comes (merges and claims change them
            // as the pass goes): it takes in the smaller ones beside it before they claim from it
            phase(watch, "each region overfilling, the largest first", true);
            self.fill.queue_all();
            while let Some(i) = self.fill.next_largest() {
                if watch.ticks(1) {
                    break;
                }
                let Some(&t) = self.fill.facets(i, watch).first() else { continue };
                let t0 = watch.step_clock();
                self.overfill(mesh, t, watch);
                let claims = self.claims.len();
                moved += claims;
                self.run(mesh, &mut charge, watch);
                let took = (watch.step_clock() - t0).max(0.0);
                watch.record_coarse(|| Event::Tried {
                    what: "overfill",
                    region: i,
                    other: None,
                    ok: claims > 0,
                    why: if claims > 0 {
                        "its neighbours merged, facets claimed, the fill gone on"
                    } else {
                        "its neighbours merged where one fit holds both; nothing to claim"
                    },
                    count: claims,
                    took,
                });
            }
            phase(watch, "each region overfilling, the largest first", false);
            // last, the regions left too small for their kind given up, and the facets no region took seeded as in the
            // first pass, and filled
            phase(watch, "simpler kinds", true);
            self.simplify_kinds(mesh, pass, watch);
            phase(watch, "simpler kinds", false);
            phase(watch, "parts too small for their kind released", true);
            self.release_unsupported(mesh, pass, watch);
            phase(watch, "parts too small for their kind released", false);
            let regions_before = self.fill.regions.len();
            phase(watch, "the facets left seeded and filled", true);
            self.seed_unpainted(mesh, order, budget, &mut work, &mut charge, false, watch);
            phase(watch, "the facets left seeded and filled", false);
            if !watch.stopped() {
                for i in regions_before..self.fill.regions.len() {
                    watch.note(|| format!("pass {pass} seeded region {i}: {}", self.region_says(i, mesh, watch)));
                }
            }
            let seeded = self.fill.regions.len() - regions_before;
            if watch.stopped() {
                break;
            }
            phase(watch, "scoring", true);
            let now = self.score(mesh, watch);
            phase(watch, "scoring", false);
            // a pass that painted facets none had is no worse for scoring over more of the mesh: the next pass merges
            // what it seeded
            let painted_more = self.fill.count.iter().sum::<usize>() > taken;
            let better = painted_more || now.perimeter < was.perimeter || now.rms < was.rms || now.face_rms < was.face_rms;
            step.done(|| {
                format!(
                    "{} regions, {} retyped, {} facets removed ({} regions emptied), {} seeded, {} merged, {} facets to claim, {} for compactness, {} refits, {} facets more filled; {} (perimeter {:+.2}%, rms {:+.2}%, face distance rms {:+.2}%){}",
                    self.fill.count.iter().filter(|&&c| c > 0).count(),
                    self.retyped - retyped,
                    removed,
                    emptied,
                    seeded,
                    self.merged - merged,
                    moved,
                    self.compacted - compacted,
                    self.fill.refitted - refitted,
                    self.fill.count.iter().sum::<usize>().saturating_sub(taken),
                    now.say(mesh),
                    change(now.perimeter, was.perimeter),
                    change(now.rms, was.rms),
                    change(now.face_rms, was.face_rms),
                    if better { "" } else { ": none lower, the last pass" }
                )
            });
            was = now;
            if !better {
                break;
            }
        }
        work
    }

    /// SEEDED. Each facet of `order` no region has seeds a region ([`Game::seed`]: explored, the fill started again
    /// from it alone, knowing its kind), past `budget` facets explored in all (`work`) its own plane instead, and the
    /// regions fill until none can go on: the first pass over the whole mesh, and the end of each reclaiming pass over
    /// the facets it left unpainted (`progress`: the first, told to the watch).
    #[allow(clippy::too_many_arguments)] // reason: the game, the facets in order, the budget and the work done, the fill's ledger entry
    fn seed_unpainted(
        &mut self,
        mesh: &Mesh,
        order: &[usize],
        budget: f64,
        work: &mut usize,
        charge: &mut super::watch::Charge,
        progress: bool,
        watch: &Watch,
    ) {
        for (k, &t) in watch.watched(order.iter().enumerate()) {
            if progress && k % WATCH_EVERY == 0 {
                watch.progress(Stage::Painting, k, order.len());
            }
            if self.fill.owner.get(t) != Some(&usize::MAX) || mesh.degenerate.get(t) != Some(&false) {
                continue;
            }
            if (*work as f64) < budget {
                let seeded = self.seed(mesh, t, watch);
                *work += self.explored;
                if !progress && let Some(i) = seeded {
                    let explored = self.explored;
                    watch.note(|| {
                        let Some(v) = self.fill.regions.get(i) else { return String::new() };
                        format!(
                            "  explored from facet {t}: typed {} on {explored} facets, its tolerance {:.2}x the mesh's; the fill starts again from the facet alone",
                            v.surface.kind().name(),
                            v.tol / mesh.exact().max(f64::MIN_POSITIVE)
                        )
                    });
                }
            } else {
                let tol = mesh.exact();
                let surface = Surface::Plane { origin: mesh.centroids[t], normal: mesh.normals[t] };
                let v = Region { surface, support: Vec::new(), tol, kept: false, cloud: Vec::new() };
                self.fill.add(v, &[t], 1, None, mesh, &self.bar, watch);
            }
            self.run(mesh, charge, watch);
        }
    }

    /// Each region with a facet past its tolerance by face distance (its chords' sag) on a simpler kind where one holds
    /// every facet it has (within its tolerance, by face distance too) and lies closer to them by the farthest face
    /// distance: claims leave a region with fewer facets than it was read
    /// on, and those may be flat or round however the whole was. The simplest such kind (fit_region_as: none on too few
    /// inner vertices). Returns how many were retyped.
    fn simplify_kinds(&mut self, mesh: &Mesh, pass: usize, watch: &Watch) -> usize {
        let face_tol = self.fill.face_tol;
        let mut retyped = 0;
        for i in watch.indices(self.fill.regions.len()) {
            if self.fill.count.get(i).is_none_or(|&c| c == 0) {
                continue;
            }
            let Some(v) = self.fill.regions.get(i) else { continue };
            let (surface, tol) = (v.surface, v.tol);
            let kind = surface.kind();
            let count = self.fill.count.get(i).copied().unwrap_or(0);
            if kind == Kind::Plane || self.unsimplified.get(&i) == Some(&count) {
                continue;
            }
            let t0 = watch.step_clock();
            let mine = self.fill.facets(i, watch);
            let tried = |ok: bool, why: &'static str| {
                watch.record_coarse(|| Event::Tried {
                    what: "a simpler kind",
                    region: i,
                    other: None,
                    ok,
                    why,
                    count: mine.len(),
                    took: (watch.step_clock() - t0).max(0.0),
                });
            };
            let farthest = |s: &Surface| watch.watched(&mine).map(|&t| face_distance(t, mesh, s)).fold(0.0, f64::max);
            let on = self.fill.fit_set(i, &mine);
            let now = farthest(&surface);
            // within its tolerance everywhere: no simpler kind lies much closer
            if now <= tol {
                tried(false, "every facet within its tolerance by face distance: kept");
                self.unsimplified.insert(i, count);
                continue;
            }
            let simpler = KINDS.into_iter().filter(|k| k.rank() < kind.rank()).find_map(|k| {
                let fit = fit_region_as(k, &on, mesh, watch)?;
                (super::scaffold::surface_plausible(&fit.surface, mesh)
                    && holds_all_faces(&fit.surface, &mine, mesh, tol, face_tol, watch)
                    && farthest(&fit.surface) < now)
                    .then_some(fit.surface)
            });
            let Some(s) = simpler else {
                tried(false, "no simpler kind holds every facet closer");
                self.unsimplified.insert(i, count);
                continue;
            };
            tried(true, "retyped: a simpler kind holds every facet closer");
            watch.note(|| {
                format!(
                    "pass {pass} retypes region {i} from {} to {} on its {} facets: a simpler kind holds them",
                    kind.name(),
                    s.kind().name(),
                    mine.len()
                )
            });
            if let Some(r) = self.fill.regions.get_mut(i) {
                r.surface = s;
                surfaced(watch, Some(i), r, mesh);
            }
            retyped += 1;
        }
        self.retyped += retyped;
        retyped
    }

    /// Each connected part of a region (each becomes a group of its own) with fewer vertices inside it (each a corner of 3
    /// or more of its facets) than its kind needs (inner_corners), or whose profile circle is not seen in them
    /// (profile_seen), given up, its facets unpainted: claims took the facets it was read on, and a surface of that kind
    /// is no longer seen in the rest.
    fn release_unsupported(&mut self, mesh: &Mesh, pass: usize, watch: &Watch) {
        for i in watch.indices(self.fill.regions.len()) {
            if self.fill.count.get(i).is_none_or(|&c| c == 0) {
                continue;
            }
            let Some(surface) = self.fill.regions.get(i).map(|v| v.surface) else { continue };
            let kind = surface.kind();
            if kind == Kind::Plane {
                continue;
            }
            // each connected part on its own: each becomes a group of its own (parts_painted)
            let mine = self.fill.facets(i, watch);
            for part in mesh.parts(&mine, watch) {
                if mesh.shared_corners(&part, inner_corners(kind), watch)
                    && profile_seen(&surface, &part, mesh, watch)
                    && arcs_seen(&surface, &part, mesh, watch)
                    && uncut(&surface, &part, mesh, watch)
                {
                    continue;
                }
                watch.record_coarse(|| Event::Tried {
                    what: "a part kept",
                    region: i,
                    other: None,
                    ok: false,
                    why: "too few vertices inside it or profile points for its kind: released",
                    count: part.len(),
                    took: 0.0,
                });
                watch.note(|| {
                    format!(
                        "pass {pass} gives up {} of region {i}'s facets: a {} part too few inner vertices or profile points for it",
                        part.len(),
                        kind.name()
                    )
                });
                self.fill.release(i, &part, mesh, watch);
            }
        }
    }

    /// REMOVED. Each region's facets whose edges' midpoints lie farther from its surface than the face tolerance
    /// allows past the region's own (Settings::face_tol, measurements::lies_along; the corners not judged), as the fill's refits, merges and claims left them, given up: no region's, the region keeping the
    /// rest on its surface. The facets beside them reach their regions' borders again, so those regions take the
    /// facets their surfaces hold (within their own limits), and the claims and the seeding at the pass's end the
    /// rest. Returns the facets freed and the regions left with none.
    fn remove_unheld(&mut self, mesh: &Mesh, pass: usize, watch: &Watch) -> (usize, usize) {
        let (mut freed, mut emptied) = (Vec::new(), 0usize);
        for i in watch.indices(self.fill.regions.len()) {
            if self.fill.count.get(i).is_none_or(|&c| c == 0) {
                continue;
            }
            let Some(v) = self.fill.regions.get(i) else { continue };
            let (surface, tol) = (v.surface, v.tol);
            let mine = self.fill.facets(i, watch);
            let mut far: Vec<usize> = watch.watched(&mine).copied().filter(|&t| !lies_along(t, mesh, &surface, tol, self.fill.face_tol)).collect();
            if far.is_empty() {
                continue;
            }
            // another kind fitted on all of them that holds more (retyped): the region on it, giving up only the
            // facets it does not hold
            let t0 = watch.step_clock();
            let better = self.better_kind(i, &mine, far.len(), mesh, watch);
            watch.record_coarse(|| Event::Tried {
                what: "a kind holding more",
                region: i,
                other: None,
                ok: better.is_some(),
                why: if better.is_some() { "retyped: another kind holds more of its facets" } else { "no other kind holds more of its facets" },
                count: far.len(),
                took: (watch.step_clock() - t0).max(0.0),
            });
            if let Some((s, unheld)) = better {
                watch.note(|| {
                    format!(
                        "pass {pass} retypes region {i} from {} to {}: {} facets past the face tolerance, {} not held after",
                        surface.kind().name(),
                        s.kind().name(),
                        far.len(),
                        unheld.len()
                    )
                });
                if let Some(r) = self.fill.regions.get_mut(i) {
                    r.surface = s;
                    surfaced(watch, Some(i), r, mesh);
                }
                self.retyped += 1;
                far = unheld;
                if far.is_empty() {
                    continue;
                }
            }
            watch.note(|| {
                format!(
                    "pass {pass} removes {} of region {i}'s facets, their edges' midpoints past the face tolerance: {}",
                    far.len(),
                    self.region_says(i, mesh, watch)
                )
            });
            self.fill.release(i, &far, mesh, watch);
            if self.fill.count.get(i) == Some(&0) {
                emptied += 1;
            }
            freed.extend(far);
        }
        for &t in watch.watched(&freed) {
            for e in &mesh.adjacency[t] {
                if self.fill.owner.get(e.neighbor).is_some_and(|&o| o != usize::MAX) {
                    self.fill.reach(e.neighbor, mesh, &self.bar, watch);
                }
            }
        }
        (freed.len(), emptied)
    }

    /// RETYPED. Region `i` (its facets `mine`, `far` of them past the face tolerance on its surface) fitted on all of
    /// them as each other kind: the one holding the most of them (the simplest of equals), when it holds more than its
    /// surface keeps (each facet within the region's tolerance at its corners and the face tolerance at its edges'
    /// midpoints: holds_face), of a plausible size. Returns the surface and the facets it does not hold.
    fn better_kind(&self, i: usize, mine: &[usize], far: usize, mesh: &Mesh, watch: &Watch) -> Option<(Surface, Vec<usize>)> {
        let v = self.fill.regions.get(i)?;
        let face_tol = self.fill.face_tol;
        let mut best: Option<(Surface, Vec<usize>)> = None;
        let on = self.fill.fit_set(i, mine);
        for kind in KINDS {
            if kind == v.surface.kind() || watch.stopped() {
                continue;
            }
            let Some(fit) = fit_region_as(kind, &on, mesh, watch) else { continue };
            if !super::scaffold::surface_plausible(&fit.surface, mesh) {
                continue;
            }
            let unheld: Vec<usize> = watch.watched(mine).copied().filter(|&t| !holds_face(t, mesh, &fit.surface, v.tol, face_tol)).collect();
            if unheld.len() < best.as_ref().map_or(far, |b| b.1.len()) {
                best = Some((fit.surface, unheld));
            }
        }
        best
    }

    /// Region `i` told (the passes' debug): its kind, facets, own tolerance, its facets' deviation and face distance
    /// (RMS by area, worst, x its tolerance), its outline's compactness (compact_score), the area share of its facets
    /// its surface holds (holds_face), and a score: the compactness times the share held times how far the face
    /// distance's RMS stays within the tolerance (1 - rms / tol, at least 0).
    fn region_says(&self, i: usize, mesh: &Mesh, watch: &Watch) -> String {
        let Some(v) = self.fill.regions.get(i) else { return String::new() };
        let mine = self.fill.facets(i, watch);
        let tol = v.tol.max(f64::MIN_POSITIVE);
        let (mut area, mut held, mut sq, mut fsq, mut worst, mut fworst) = (0.0, 0.0, 0.0, 0.0, 0.0f64, 0.0f64);
        for &t in watch.watched(&mine) {
            let a = mesh.areas[t];
            let (c, f) = (corner_dist(t, mesh, &v.surface), face_distance(t, mesh, &v.surface));
            area += a;
            sq += a * c * c;
            fsq += a * f * f;
            worst = worst.max(c);
            fworst = fworst.max(f);
            if holds_face(t, mesh, &v.surface, v.tol, self.fill.face_tol) {
                held += a;
            }
        }
        let area = area.max(f64::MIN_POSITIVE);
        let (rms, frms, share) = ((sq / area).sqrt(), (fsq / area).sqrt(), held / area);
        let (oa, op) = self.fill.outline.get(i).copied().unwrap_or((0.0, 0.0));
        let compact = compact_score(oa, op);
        let score = compact * share * (1.0 - frms / tol).max(0.0);
        format!(
            "{} on {} facets, tolerance {:.2}x the mesh's; deviation rms {:.2}x, worst {:.2}x; face distance rms {:.2}x, worst {:.2}x; held {:.1}%; perimeter {:.3}, compactness {:.3}; score {:.3}",
            v.surface.kind().name(),
            mine.len(),
            v.tol / mesh.exact().max(f64::MIN_POSITIVE),
            rms / tol,
            worst / tol,
            frms / tol,
            fworst / tol,
            100.0 * share,
            op,
            compact,
            score
        )
    }

    /// The painting as the fill has it: the outlines' length (each edge between two regions, or a region and a facet
    /// none has, once), the facets' deviation from their regions' surfaces (each facet's farthest corner: the RMS, by
    /// area, and the worst), and their face distances from them (the RMS, by area, and the worst).
    fn score(&self, mesh: &Mesh, watch: &Watch) -> Score {
        let (mut sq, mut area, mut worst) = (0.0, 0.0, 0.0f64);
        let (mut face_sq, mut face_worst) = (0.0, 0.0f64);
        let perimeter = owners_perimeter(mesh, &self.fill.owner, watch);
        for t in watch.indices(mesh.count) {
            let o = self.fill.owner[t];
            if let Some(v) = self.fill.regions.get(o) {
                let d = corner_dist(t, mesh, &v.surface);
                sq += mesh.areas[t] * d * d;
                area += mesh.areas[t];
                worst = worst.max(d);
                let f = face_distance(t, mesh, &v.surface);
                face_sq += mesh.areas[t] * f * f;
                face_worst = face_worst.max(f);
            }
        }
        let rms = |sq: f64| if area > 0.0 { (sq / area).sqrt() } else { 0.0 };
        Score { perimeter, rms: rms(sq), worst, face_rms: rms(face_sq), face_worst }
    }

    /// The fill (and an overfill's claims) run until no region can go on, the fill's arrays in the ledger.
    fn run(&mut self, mesh: &Mesh, charge: &mut super::watch::Charge, watch: &Watch) {
        let mut taken = 0usize;
        while self.step_watched(mesh, watch).is_some() {
            if watch.ticks(1) {
                return;
            }
            taken += 1;
            if taken.is_multiple_of(super::watch::ASK_EVERY) && charge.set(self.fill.bytes()) {
                return;
            }
        }
        charge.set(self.fill.bytes());
    }

    /// MERGED WHOLE. Each group beside region `i` and no larger, near one surface with it (either's surface reaching
    /// every facet of the other, or two planes at a slight bend), fitted with it as one as every kind: of the fits that
    /// hold every facet of both within the mesh's tolerance (facing along), the simplest is kept, unless a more complex
    /// one is MERGE_DEVIATION_GAIN times closer (its worst corner; none tried past a fit within MERGE_NOISE of the
    /// tolerance), and the group joins `i` on it; if none holds, the group stays. Tried again until no neighbour
    /// merges.
    fn merge_neighbours(&mut self, i: usize, mesh: &Mesh, watch: &Watch) {
        let tol = mesh.exact();
        let face_tol = self.fill.face_tol;
        let mut mine = self.fill.facets(i, watch);
        // the facets to look round for neighbours: all of this region's at first, then those each sweep merged
        let mut fresh = mine.clone();
        while !fresh.is_empty() && !watch.stopped() {
            let mut next: Vec<usize> = watch
                .watched(&fresh)
                .flat_map(|&t| mesh.adjacency[t].iter().map(|e| e.neighbor))
                .filter_map(|n| self.fill.owner.get(n).copied().filter(|&j| j != i && j != usize::MAX))
                .collect();
            next.sort_unstable();
            next.dedup();
            // a neighbour that did not merge is tried again only once it or this region's kind has changed since: this
            // region growing on one surface does not help (no surface holds the two once none held them with less of
            // this one), a new kind may (two planes merged as a cylinder hold the next strip)
            let kind = self.fill.regions.get(i).map(|v| v.surface.kind());
            next.retain(|&j| self.unmerged.get(&(i, j)).map(|&(n, k)| (n, k)) != self.fill.count.get(j).copied().zip(kind));
            // and only a neighbour no larger than this region: a larger one takes this one in on its own turn
            fresh.clear();
            for &j in watch.watched(&next) {
                if self.fill.count.get(j) > self.fill.count.get(i) {
                    continue;
                }
                let (Some(va), Some(vb)) = (self.fill.regions.get(i), self.fill.regions.get(j)) else { continue };
                let a = va.surface.kind();
                let t0 = watch.step_clock();
                let theirs = self.fill.facets(j, watch);
                let tried = |ok: bool, why: &'static str| {
                    watch.record_coarse(|| Event::Tried {
                        what: "a merge",
                        region: i,
                        other: Some(j),
                        ok,
                        why,
                        count: theirs.len(),
                        took: (watch.step_clock() - t0).max(0.0),
                    });
                };
                // fitted as one only where they are already near one surface: either's surface reaching every facet of
                // the other (SHORT_REACH x the tolerance, facing along), or two planes at a slight bend (strips of one
                // curved face, finely faceted: each held by a plane, the curve showing only across both). Farther, a
                // fit of both is a flexible kind spanning two faces (a torus over a plane and the fillet beside it)
                let reaches = |s: &Surface, set: &[usize]| {
                    watch.watched(set).all(|&t| corner_dist(t, mesh, s) <= SHORT_REACH * tol && lies_along(t, mesh, s, SHORT_REACH * tol, face_tol))
                };
                // each surface tried on the other's cloud first: one that misses a facet of it misses one of the whole
                let (cloud_i, cloud_j) = (self.fill.cloud(i), self.fill.cloud(j));
                let reaches = |s: &Surface, cloud: &[usize], set: &[usize]| reaches(s, cloud) && reaches(s, set);
                let strips = matches!((va.surface, vb.surface), (Surface::Plane { normal: na, .. }, Surface::Plane { normal: nb, .. })
                    if dot(na, nb) >= STRIP_BEND_MAX.to_radians().cos());
                let near = strips || reaches(&va.surface, &cloud_j, &theirs) || reaches(&vb.surface, &cloud_i, &mine);
                // the two as one, fitted as every kind; of the fits holding every facet of both, the simplest, unless
                // a more complex one is at least MERGE_DEVIATION_GAIN times closer (its worst corner); none: no merge
                // this region's own surface already holding every facet of the neighbour within the mesh's tolerance
                // (facing along): it takes them on it, not fitted again (the fill refits it as it grows)
                if near
                    && holds_all_faces(&va.surface, &cloud_j, mesh, tol, face_tol, watch)
                    && holds_all_faces(&va.surface, &theirs, mesh, tol, face_tol, watch)
                {
                    tried(true, "its surface holds every facet of the other: taken on it");
                    self.fill.merge(j, i, None, &theirs, mesh, &self.bar, watch);
                    self.merged += 1;
                    mine.extend_from_slice(&theirs);
                    fresh.extend_from_slice(&theirs);
                    if watch.stopped() {
                        return;
                    }
                    continue;
                }
                // fitted on each region's cloud when it is large, its facets when small (a small region's few facets
                // count as they are beside a large one's cloud)
                let on: Vec<usize> =
                    if near { self.fill.fit_set(i, &mine).into_iter().chain(self.fill.fit_set(j, &theirs)).collect() } else { Vec::new() };
                let surface = if near { merged_fit(&on, &[mine.as_slice(), &theirs].concat(), mesh, face_tol, watch) } else { None };
                let Some(surface) = surface else {
                    tried(
                        false,
                        if near { "no fit of both holds every facet of both" } else { "not near one surface: neither reaches the other's facets" },
                    );
                    let at = self.fill.count.get(j).copied().unwrap_or(0);
                    self.unmerged.insert((i, j), (at, a));
                    continue;
                };
                tried(true, "a fit of both holds every facet of both: merged on it");
                self.fill.merge(j, i, Some(surface), &theirs, mesh, &self.bar, watch);
                self.merged += 1;
                mine.extend_from_slice(&theirs);
                if self.fill.regions.get(i).is_some_and(|v| v.surface.kind() != a) {
                    // a new kind: every neighbour round the whole region is tried again on it in the next sweep
                    fresh.clone_from(&mine);
                } else {
                    fresh.extend_from_slice(&theirs);
                }
                if watch.stopped() {
                    return;
                }
            }
        }
    }

    /// Whether facet `u` going from region `j` to region `i` makes the two more compact: the sum of their perimeters
    /// over their areas (outline_ratio) goes down.
    fn compacts(&self, u: usize, i: usize, j: usize, mesh: &Mesh) -> bool {
        let (Some(&oi), Some(&oj)) = (self.fill.outline.get(i), self.fill.outline.get(j)) else { return false };
        let ni = grown_outline(oi, u, mesh, |n| self.fill.owner.get(n) == Some(&i));
        let nj = shrunk_outline(oj, u, mesh, |n| self.fill.owner.get(n) == Some(&j));
        outline_ratio(ni) + outline_ratio(nj) < outline_ratio(oi) + outline_ratio(oj)
    }

    /// The overfill of facet `t`'s region: first each group beside it merged whole where one fit holds both within the
    /// tolerance ([`Game::merge_neighbours`]); then OVERFILL_RINGS rings of facets past where it stopped, walls or not, every
    /// one its surface holds (overfill_rings), claimed a step each ([`Game::step_watched`], one way): one no region has,
    /// or another region's its own surface no longer holds, or that makes the two outlines more compact; from each, the
    /// region fills on, and claims on into the other regions' facets beside it, until none is left (the equilibrium). Returns how many facets it will claim, None when no region has `t`.
    fn overfill(&mut self, mesh: &Mesh, t: usize, watch: &Watch) -> Option<usize> {
        let i = *self.fill.owner.get(t).filter(|&&i| i != usize::MAX)?;
        self.merge_neighbours(i, mesh, watch);
        let support = self.fill.facets(i, watch);
        let v = self.fill.regions.get(i)?;
        let more = overfill_rings(&support, mesh, &v.surface, v.tol, self.fill.face_tol, watch);
        let n = more.len();
        self.moved.clear();
        self.claims.extend(more.into_iter().map(|u| (u, i)));
        Some(n)
    }
}

/// Two regions merged are fitted as every kind: a more complex kind is taken over a simpler one that holds both only
/// when its worst corner is at least this many times closer (see `merge_neighbours`).
const MERGE_DEVIATION_GAIN: f64 = 1.2;
/// A merge's fit whose worst corner is within this fraction of the tolerance is as close as the facets show: no more
/// complex kind is tried after it.
const MERGE_NOISE: f64 = 0.3;
/// Two plane regions side by side are fitted together when their planes bend apart by no more than this (degrees): a
/// curved face faceted finely enough for a plane to hold a few strips of it (see `merge_neighbours`).
const STRIP_BEND_MAX: f64 = 20.0;

/// While exploring follows the curve, the region is fitted each time it reaches a multiple of this many facets, not
/// only when the walk stops: a surface found early takes over the growth (guided by the fit) before the walk drifts.
const EXPLORE_FIT_EVERY: usize = 12;

/// A kind too few to tell yet (Rejected::TooFew) keeps exploring growing past the last result, the region at most this
/// many times the last result's size: past it, the region shows enough of any kind it could be.
const EXPLORE_WAIT: usize = 2;

/// The clouds exploring keeps of its region (cloud.rs, [`Grown`]), each this many points, each a level once the region
/// has more than twice as many facets.
const EXPLORE_CLOUDS: [usize; 2] = [16, 32];

/// Why an exploring fit (fit_grown) came out as it did, on the level last fitted on (a cloud of EXPLORE_CLOUDS points, by
/// its points; none: the region's facets): `outcome` 0 held every level's facets, 1 too few to tell (Rejected::TooFew),
/// 2 off the level's own facets, 3 refuted otherwise (Rejected::Misfit: it cuts through a facet).
fn explore_fit_why(outcome: u8, cloud: Option<usize>) -> &'static str {
    match (outcome, cloud) {
        (0, Some(16)) => "held: fitted on the 16-point cloud, every level's facets on it",
        (0, Some(_)) => "held: fitted on the 32-point cloud, every level's facets on it",
        (0, None) => "held: fitted on the region's facets, all on it",
        (1, Some(16)) => "too few to tell on the 16-point cloud: none determined, or its shape not seen yet",
        (1, Some(_)) => "too few to tell on the 32-point cloud: none determined, or its shape not seen yet",
        (1, None) => "too few to tell on the region's facets: none determined, or its shape not seen yet",
        (2, Some(16)) => "misfit: off the 16-point cloud it was fitted on",
        (2, Some(_)) => "misfit: off the 32-point cloud it was fitted on",
        (2, None) => "misfit: off the region's facets it was fitted on",
        (_, Some(16)) => "misfit: it cuts through a facet of the 16-point cloud",
        (_, Some(_)) => "misfit: it cuts through a facet of the 32-point cloud",
        (_, None) => "misfit: it cuts through a facet of the region",
    }
}

/// A region as exploring grows it: its facets in the order they joined, and its clouds as a mipmap (EXPLORE_CLOUDS),
/// each grown with it from its first facet: offered each facet as it joins (Cloud::offer_up_to), never sampled again.
#[derive(Default)]
struct Grown {
    facets: Vec<usize>,
    clouds: [Cloud; EXPLORE_CLOUDS.len()],
}

impl Grown {
    /// Facet `u` joined: in the region, and offered to each cloud.
    fn push(&mut self, u: usize, mesh: &Mesh) {
        self.facets.push(u);
        for (c, &most) in self.clouds.iter_mut().zip(&EXPLORE_CLOUDS) {
            c.offer_up_to(mesh, u, most);
        }
    }

    /// The levels a fit is made and checked on, coarsest first: each cloud, then the region's own facets while it has
    /// no more than twice the largest cloud's points. The last is the one a fit must hold.
    /// Each with whether it is a cloud (else the region's facets).
    fn levels(&self) -> Vec<(&[usize], bool)> {
        let n = self.facets.len();
        let mut levels: Vec<(&[usize], bool)> =
            self.clouds.iter().zip(&EXPLORE_CLOUDS).filter(|&(_, &most)| n > 2 * most).map(|(c, _)| (c.facets.as_slice(), true)).collect();
        if EXPLORE_CLOUDS.last().is_none_or(|&most| self.facets.len() <= 2 * most) {
            levels.push((&self.facets, false));
        }
        levels
    }
}

/// EXPLORING. From facet `t`, a region grown with no surface yet, following the curve its facets show. Each edge
/// between two facets is a hinge ([`hinge`]): cut across, the two facets are two chords (each its height off the
/// edge) meeting at the bend, and the circle through their three points is the surface's curve across the edge, its
/// curvature signed convex or concave. The region's bends near a facet, those not flat, give its curvature in each
/// direction ([`curve_near`]: the least that shows them, so a cylinder's strips give a curve round the axis and none
/// along it); a neighbour across an edge joins when its far corner lies within the tolerance of where that curve
/// puts it, over the facet's own height off the edge (a flat edge always: one flat piece). Past it is a soft barrier.
/// Across no wall and no edge bending more than BEND_MAX, onto facets no region has (`owner`). By levels: each grown
/// until no neighbour follows the curve (the first a plane: no bends yet), the soft barriers the region has grown to
/// follow crossed in it; at its end the region fitted (each kind in one run on its cloud mipmap: Grown, fit_grown), from two facets (every kind, freely and a curved kind about
/// each axis near it; a plane only on fewer than CURVED_SEED, too few for a curved kind): the simplest kind holding all
/// of it within SHORT_REACH times the tolerance the result so far (promoted); a result grown guided by its surface (every
/// open neighbour of the border it holds joins, until none does), standing at that size (the checkpoint), and the walk
/// carried on from the facets joined; when nothing more joins, the next level the best soft
/// barrier crossed, each taken on trial (`trial`, `Prospect::rank`: the one keeping the region's bends nearest one
/// curve, then the one whose curve carries on furthest beyond it), its bend a curve to follow; none holding it, back
/// to the last result (reverted), and it stops (on fewer than CURVED_SEED, it grows on). The pick: the last result, on the facets it was fitted on; none, a plane on
/// fewer facets, down to the facet's own. Returns the surface and the facets it was picked on.
fn explore(t: usize, mesh: &Mesh, owner: &[usize], axes: &[Axis], bar: &Barriers, face_tol: FaceTol, watch: &Watch) -> (Surface, Vec<usize>) {
    let (surface, seed, _) = explore_cloud(t, mesh, owner, axes, bar, face_tol, watch);
    (surface, seed)
}

/// [`explore`], with the largest of its clouds (EXPLORE_CLOUDS) as it stood at the result picked, grown with the
/// region: a region seeded with the result starts with it (Fill::add), not grown again over the facets explored. Empty
/// when the pick is not a result of exploring's (a plane on fewer facets).
fn explore_cloud(
    t: usize,
    mesh: &Mesh,
    owner: &[usize],
    axes: &[Axis],
    bar: &Barriers,
    face_tol: FaceTol,
    watch: &Watch,
) -> (Surface, Vec<usize>, Cloud) {
    let tol = mesh.exact();
    let reach = SHORT_REACH * tol;
    watch.record_coarse(|| Event::ExploreBegun { seed: t });
    let mut grown = Grown::default();
    grown.push(t, mesh);
    let mut inside: HashSet<usize> = HashSet::from([t]);
    // how far the far corner of `u`, across the edge from `f` in the region, lies off the curve the region shows at
    // `f`, less the tolerance (at most 0: it follows); `curve` the region's curvature at `f`, found once for its edges
    let past = |f: usize, u: usize, angle: f64, inside: &HashSet<usize>, track: &Track, curve: &mut Option<(usize, CurveAt)>| -> f64 {
        let Some(h) = hinge(f, u, angle, mesh) else { return f64::INFINITY };
        if h.flat(tol) {
            return f64::NEG_INFINITY;
        }
        if curve.as_ref().is_none_or(|c| c.0 != f) {
            *curve = Some((f, curve_near(f, mesh, inside, &track.prior(f), tol, false, watch)));
        }
        curve.as_ref().map_or(f64::INFINITY, |c| h.over(&c.1, tol))
    };
    let mut queue: std::collections::VecDeque<usize> = std::collections::VecDeque::from([t]);
    // the soft barriers met: the facet, the one beside it in the region, the edge's bend (degrees), how far past what
    // the curve allows its far corner lay when last looked at
    let mut soft: Vec<(usize, usize, f64, f64)> = Vec::new();
    // the curve the walk carries (Track): at each facet, where the bends near it show none
    let mut track = Track::default();
    track.join(t, None, &inside, mesh, tol, watch);
    let join = |u: usize, f: usize, grown: &mut Grown, inside: &mut HashSet<usize>, track: &mut Track| {
        if !inside.insert(u) {
            return false;
        }
        track.join(u, Some(f), inside, mesh, tol, watch);
        grown.push(u, mesh);
        watch.record_step(|| Event::ExploreJoined { facet: u, size: grown.facets.len() });
        true
    };
    // each kind's best fit on `tris`: (the fit, its farthest corner, its facets not facing along); alive when it holds.
    // `cloud`: `tris` a cloud (facets spread apart: fit_checked asks no shared vertices of them)
    // none found: why the free fit was refused (TooFew where it gives none: a fit about an axis, none plausible)
    let fitted = |kind: Kind, tris: &[usize], cloud: bool| -> Result<(Surface, f64, usize), Rejected> {
        let near = if kind.curved() { axes_near(tris, mesh, axes, watch) } else { Vec::new() };
        let (fits, rejected) = candidates(kind, tris, mesh, axes, &near, !cloud, watch);
        fits.into_iter()
            .filter(|(s, _)| super::scaffold::surface_plausible(s, mesh))
            .map(|(s, _)| {
                let far = watch.watched(tris).map(|&u| corner_dist(u, mesh, &s)).fold(0.0, f64::max);
                let away = watch.watched(tris).filter(|&&u| !lies_along(u, mesh, &s, reach, face_tol)).count();
                (s, far, away)
            })
            .min_by(|a, b| a.2.cmp(&b.2).then(a.1.total_cmp(&b.1)))
            .ok_or(rejected.unwrap_or(Rejected::TooFew))
    };
    // exploring's own work between its fits, timed from `t0` and recorded as an attempt (steps.rs: on the timeline)
    let spent = |what: &'static str, why: &'static str, count: usize, t0: f64| {
        watch.record_coarse(|| Event::Tried {
            what,
            region: usize::MAX,
            other: None,
            ok: true,
            why,
            count,
            took: (watch.step_clock() - t0).max(0.0),
        });
    };
    // whether facet `u` holds surface `s` (as a fit must hold each of its region's facets)
    let holds = |u: usize, s: &Surface| corner_dist(u, mesh, s) <= reach && lies_along(u, mesh, s, reach, face_tol);
    // kind `kind` fitted on the region `grown`, in one run spending least on a kind that is refused: fitted on its
    // coarsest level (Grown::levels), and refused at once when the fitter finds none there or that fit does not hold
    // the level's own facets; held, checked on the finer levels' facets, coarsest first, each facet once, to the first
    // off it, and fitted again on that facet's level (the facets not checked yet checked against the new fit). The fit
    // holding every level's facets; recorded once (steps.rs)
    let fit_grown = |kind: Kind, grown: &Grown| -> Result<Surface, Rejected> {
        let mut levels = grown.levels();
        // a torus never on the smallest cloud: too few points for its seven parameters to tell it from a cone or a
        // cylinder across a band; on the next cloud, or the region's facets while it has none
        if kind == Kind::Torus
            && let Some(small) = grown.clouds.first()
        {
            levels.retain(|&(level, cloud)| !(cloud && std::ptr::eq(level.as_ptr(), small.facets.as_ptr())));
        }
        let t0 = watch.step_clock();
        let mut at = 0;
        let mut checked: Vec<usize> = Vec::new();
        let mut verdict: (Option<Surface>, f64, usize, usize) = (None, f64::INFINITY, 0, 0);
        // why it came out so: the outcome (explore_fit_why) and the cloud last fitted on (its index; none: the facets)
        let mut why: (u8, Option<usize>) = (1, None);
        'fit: while let Some(&(level, cloud)) = levels.get(at) {
            if watch.stopped() {
                break;
            }
            why.1 = cloud.then_some(level.len());
            let (s, far, away) = match fitted(kind, level, cloud) {
                Ok(f) => f,
                Err(r) => {
                    verdict.3 = level.len();
                    why.0 = if r == Rejected::TooFew { 1 } else { 3 };
                    break;
                }
            };
            verdict = (None, far, away, level.len());
            if far > reach || away > 0 {
                why.0 = 2;
                break;
            }
            checked.clear();
            checked.extend_from_slice(level);
            let mut farthest = far;
            for (l, &(finer, _)) in levels.iter().enumerate().skip(at + 1) {
                for &u in watch.watched(finer) {
                    if checked.contains(&u) {
                        continue;
                    }
                    if !holds(u, &s) {
                        at = l;
                        continue 'fit;
                    }
                    farthest = farthest.max(corner_dist(u, mesh, &s));
                    checked.push(u);
                }
            }
            verdict = (Some(s), farthest, 0, level.len());
            why.0 = 0;
            break;
        }
        let (alive, far, away, on) = verdict;
        watch.record_coarse(|| Event::ExploreFit {
            kind,
            size: grown.facets.len(),
            on,
            far: far / tol.max(f64::MIN_POSITIVE),
            away,
            alive: alive.is_some(),
            why: explore_fit_why(why.0, why.1),
            took: (watch.step_clock() - t0).max(0.0),
        });
        alive.ok_or(if why.0 == 1 { Rejected::TooFew } else { Rejected::Misfit })
    };
    // the simplest kind holding all of the region (fit_grown); none, whether to grow on rather than go back to the last
    // result: too few facets for a curved kind, or a kind too few to tell yet (Rejected::TooFew, none refuting it all)
    // while `may_wait`
    // `small`: too few facets for a curved kind (`kinds` the plane alone)
    let fit_all = |grown: &Grown, kinds: &[Kind], small: bool, may_wait: bool| -> (Option<Surface>, bool) {
        let mut too_few = false;
        let alive = kinds.iter().find_map(|&kind| match fit_grown(kind, grown) {
            Ok(s) => Some(s),
            Err(r) => {
                too_few |= r == Rejected::TooFew && kind.curved();
                None
            }
        });
        let early = alive.is_none() && !small && too_few && may_wait;
        watch.record_step(|| Event::ExploreVerdict {
            size: grown.facets.len(),
            alive: alive.map(|s| s.kind()),
            why: match (alive.is_some(), small, early) {
                (true, ..) => "the simplest kind holding it all: the result so far, grown on",
                (false, true, _) => "too few for a curved kind, no plane holds it: grown on",
                (false, false, true) => "a curved kind too few to tell yet, none holding it: grown on, the last result kept",
                (false, false, false) => "no kind holds it all: back to the last result",
            },
        });
        (alive, small || early)
    };
    // the last fit that held: the surface, the region's size then and its largest cloud then
    let mut last: Option<(Surface, usize, Cloud)> = None;
    // of the region's facets, how many the guided growth has started from under the last fit's surface (none: a new
    // surface, every facet a start)
    let mut guided = 0usize;
    // whether a neighbour across edge `k` of `g` may join at all: no region's, not degenerate, no sharp bend, no wall
    let open = |g: usize, k: usize| {
        mesh.adjacency[g]
            .get(k)
            .is_some_and(|e| owner.get(e.neighbor) == Some(&usize::MAX) && !mesh.degenerate[e.neighbor] && e.angle <= BEND_MAX && !bar.blocks(g, k))
    };
    // the region's curvature at the facet last asked about (`past`)
    let mut curve: Option<(usize, CurveAt)> = None;
    // when the level's walk began (spent)
    let mut walked = watch.step_clock();
    // the size at which the walk next pauses for a fit (EXPLORE_FIT_EVERY), and whether it paused (the walk not done)
    let mut next_fit = EXPLORE_FIT_EVERY;
    loop {
        let mut paused = false;
        while let Some(f) = queue.pop_front() {
            // `f`'s neighbours joining change the curve at the facets near them
            curve = None;
            if watch.ticks(1) {
                break;
            }
            for (k, e) in mesh.adjacency[f].iter().enumerate() {
                let u = e.neighbor;
                // the tests in order, the first failing one the reason (recorded: steps.rs); a facet inside is none
                if inside.contains(&u) {
                    continue;
                }
                let why = match owner.get(u).copied() {
                    Some(o) if o != usize::MAX => Some(Refused::Taken(o)),
                    None => Some(Refused::Taken(usize::MAX)),
                    _ if mesh.degenerate[u] => Some(Refused::Degenerate),
                    _ if e.angle > BEND_MAX => Some(Refused::Bend(e.angle)),
                    _ if bar.blocks(f, k) => Some(Refused::Wall),
                    _ => None,
                };
                if let Some(why) = why {
                    watch.record_step(|| Event::ExploreRefused { facet: u, from: f, why });
                    continue;
                }
                let over = past(f, u, e.angle, &inside, &track, &mut curve);
                if over > 0.0 {
                    watch.record_step(|| Event::ExploreRefused { facet: u, from: f, why: Refused::Soft((over + tol) / tol.max(f64::MIN_POSITIVE)) });
                    soft.push((u, f, e.angle, over));
                    continue;
                }
                watch.record_step(|| Event::ExploreReached { facet: u, from: f, bend: e.angle.max(0.0) });
                if join(u, f, &mut grown, &mut inside, &mut track) {
                    queue.push_back(u);
                    if grown.facets.len() >= next_fit {
                        paused = true;
                        break;
                    }
                }
            }
            if paused {
                // `f`'s other neighbours looked at when the walk resumes
                queue.push_front(f);
                break;
            }
        }
        if watch.stopped() {
            break;
        }
        // paused for a fit: the soft barriers left for the walk's end
        let mut crossed = false;
        for (u, f, angle, _) in if paused { Vec::new() } else { std::mem::take(&mut soft) } {
            if watch.ticks(1) {
                break;
            }
            if inside.contains(&u) {
                continue;
            }
            let over = past(f, u, angle, &inside, &track, &mut curve);
            if over <= 0.0 {
                watch.record_step(|| Event::ExploreReached { facet: u, from: f, bend: angle.max(0.0) });
                if join(u, f, &mut grown, &mut inside, &mut track) {
                    queue.push_back(u);
                    crossed = true;
                    curve = None;
                }
            } else {
                soft.push((u, f, angle, over));
            }
        }
        if crossed {
            continue;
        }
        // the level's end (nothing within the ranges left), or the walk paused at EXPLORE_FIT_EVERY: the region fitted,
        // from two facets; a kind holding it all the result so far (promoted), none, back to the last result (reverted)
        let size = grown.facets.len();
        next_fit = (size / EXPLORE_FIT_EVERY + 1) * EXPLORE_FIT_EVERY;
        watch.record_coarse(|| Event::ExploreLevel {
            size,
            soft: soft.len(),
            nearest: soft.iter().map(|b| b.3).fold(f64::INFINITY, f64::min) / tol.max(f64::MIN_POSITIVE),
            took: (watch.step_clock() - walked).max(0.0),
        });
        // the facets joined since the last fit, against its surface: all holding it, it stands at this size, no fit
        // (a kind holding them all holds the region; the simplest it was, no simpler holds more)
        let checked = watch.step_clock();
        let joined = last.as_ref().map_or(0, |l| size.saturating_sub(l.1));
        let off = last
            .as_ref()
            .and_then(|(s, n, _)| watch.watched(&grown.facets[(*n).min(size)..]).find(|&&u| !holds(u, s)).map(|&u| (u, corner_dist(u, mesh, s))));
        let kept = size >= 2 && last.as_ref().is_some_and(|l| l.1 != size) && off.is_none();
        if last.as_ref().is_some_and(|l| l.1 != size) {
            watch.record_coarse(|| Event::ExploreCheck {
                size,
                joined,
                off: off.map(|o| o.0),
                by: off.map_or(0.0, |o| o.1 / tol.max(f64::MIN_POSITIVE)),
                kept,
                took: (watch.step_clock() - checked).max(0.0),
            });
        }
        if kept && let Some(l) = last.as_mut() {
            l.1 = size;
            l.2 = grown.clouds.last().cloned().unwrap_or_default();
        } else if size >= 2 && last.as_ref().is_none_or(|l| l.1 != size) {
            guided = 0;
            // fewer than CURVED_SEED facets: a plane only (too few for a curved kind); none holding it, no revert while
            // too few to tell (fit_all)
            let small = size < CURVED_SEED;
            // from the kind that held last, by KINDS' order, never a simpler one: each simpler was refused on the
            // smaller region it held (the simplest holding is the one taken)
            let from = last.as_ref().and_then(|l| KINDS.iter().position(|&k| k == l.0.kind())).unwrap_or(0);
            let kinds: &[Kind] = if small { &[Kind::Plane] } else { KINDS.get(from..).unwrap_or(&KINDS) };
            // too few to tell: grown on (the last result kept) while the region is within EXPLORE_WAIT of the last
            // result's size, or of EXPLORE_FIT_EVERY with none
            let may_wait = size <= EXPLORE_WAIT * last.as_ref().map_or(EXPLORE_FIT_EVERY, |l| l.1.max(EXPLORE_FIT_EVERY));
            match fit_all(&grown, kinds, small, may_wait) {
                (Some(s), _) => last = Some((s, size, grown.clouds.last().cloned().unwrap_or_default())),
                (None, true) => {}
                (None, false) => break,
            }
        }
        // guided by the fit: from the region's border, every open neighbour its surface holds joins, until none does;
        // then the same kind fitted again on the region grown (a surface on more of it, nearer the whole), and grown on
        // by that, until a fit again adds none: only then the result stands at that size (the checkpoint), and the walk
        // carries on from the facets joined, by the curve again
        if let Some(mut s) = last.as_ref().filter(|l| l.1 == grown.facets.len()).map(|l| l.0) {
            let start = grown.facets.len();
            loop {
                let t0 = watch.step_clock();
                let before = grown.facets.len();
                let mut at = guided.min(before);
                while let Some(&f) = grown.facets.get(at) {
                    at += 1;
                    if watch.ticks(1) {
                        break;
                    }
                    for (k, e) in mesh.adjacency[f].iter().enumerate() {
                        let u = e.neighbor;
                        if inside.contains(&u) || !open(f, k) || !holds(u, &s) {
                            continue;
                        }
                        watch.record_step(|| Event::ExploreReached { facet: u, from: f, bend: e.angle.max(0.0) });
                        join(u, f, &mut grown, &mut inside, &mut track);
                    }
                }
                guided = grown.facets.len();
                let joined = grown.facets.len() - before;
                spent("exploring: guided by the fit", "every neighbour the surface holds joined, from the region's border", joined, t0);
                if watch.stopped() || joined == 0 {
                    break;
                }
                // the same kind again on the region grown: holding it, grown on from every facet by the new surface
                match fit_grown(s.kind(), &grown) {
                    Ok(again) => {
                        s = again;
                        guided = 0;
                    }
                    Err(_) => break,
                }
            }
            if watch.stopped() {
                break;
            }
            if grown.facets.len() > start {
                last = Some((s, grown.facets.len(), grown.clouds.last().cloned().unwrap_or_default()));
                queue.extend(grown.facets[start..].iter().copied());
                curve = None;
                walked = watch.step_clock();
                next_fit = (grown.facets.len() / EXPLORE_FIT_EVERY + 1) * EXPLORE_FIT_EVERY;
                continue;
            }
        }
        // paused for a fit, the walk not done: on with it
        if paused && !queue.is_empty() {
            curve = None;
            walked = watch.step_clock();
            continue;
        }
        // the next level: of the soft barriers, first those on the result so far (a facet its surface holds: the good
        // surface taken whole before any other), then the best step taken on trial (Prospect::rank: one curve still
        // holding the region's bends near it, the curve carrying on furthest beyond it, the least misfit, the nearest),
        // crossed
        soft.retain(|b| !inside.contains(&b.0));
        soft.sort_unstable_by_key(|a| (a.0, a.1));
        soft.dedup_by(|a, b| (a.0, a.1) == (b.0, b.1));
        let on_last = |u: usize| last.as_ref().is_some_and(|(s, ..)| corner_dist(u, mesh, s) <= reach && lies_along(u, mesh, s, reach, face_tol));
        let mut best: Option<(usize, bool, Prospect)> = None;
        let t0 = watch.step_clock();
        for k in watch.indices(soft.len()) {
            let (u, f, angle, _) = soft[k];
            let Some(p) = trial(u, f, angle, &inside, &track.prior(f), &open, mesh, tol, watch) else { continue };
            let on = on_last(u);
            if best.as_ref().is_none_or(|b| (!on).cmp(&!b.1).then(p.rank(&b.2, tol)).is_lt()) {
                best = Some((k, on, p));
            }
        }
        spent("exploring: the trial steps", "each soft barrier taken on trial, the best next step picked", soft.len(), t0);
        walked = watch.step_clock();
        if watch.stopped() {
            break;
        }
        let Some((k, ..)) = best else {
            break;
        };
        let (u, f, angle, _) = soft.swap_remove(k);
        watch.record_step(|| Event::ExploreReached { facet: u, from: f, bend: angle.max(0.0) });
        if join(u, f, &mut grown, &mut inside, &mut track) {
            queue.push_back(u);
            curve = None;
        }
    }
    let region = grown.facets;
    let (alive, cloud) = match last {
        Some((s, n, c)) => (Some((s, region[..n].to_vec())), c),
        None => (None, Cloud::default()),
    };
    let (surface, seed) = alive.unwrap_or_else(|| {
        // too few facets, or nothing holding them all: a plane on fewer facets, down to the facet's own
        let own = (Surface::Plane { origin: mesh.centroids[t], normal: mesh.normals[t] }, vec![t]);
        let plane = (2..CURVED_SEED.min(region.len() + 1)).rev().find_map(|n| {
            let tris = &region[..n];
            let (s, far, away) = fitted(Kind::Plane, tris, false).ok()?;
            (far <= reach && away == 0).then(|| (s, tris.to_vec()))
        });
        plane.unwrap_or(own)
    });
    let mut seed = seed;
    seed.sort_unstable();
    watch.record_coarse(|| Event::ExploreEnded { seed: t, kind: surface.kind(), facets: seed.len(), grown: region.len() });
    (surface, seed, cloud)
}

/// The edge two facets share, cut across (EXPLORING): each facet a chord, its height off the edge, the two meeting at
/// the edge's bend.
struct Hinge {
    /// The edge's two ends, and its direction (unit).
    a: V3,
    b: V3,
    e: V3,
    /// The two facets' corners off the edge.
    near_corner: V3,
    far_corner: V3,
    /// Across the edge, in the two facets' mean plane (unit).
    across: V3,
    /// The bend (radians), signed: positive convex (the second facet falls away behind the first's plane), negative
    /// concave.
    bend: f64,
    /// The first facet's height off the edge.
    near: f64,
    /// The second facet's height off the edge: how far its far corner swings for a bend.
    far: f64,
}

impl Hinge {
    /// No bend the facets' corners show: within `tol` at the farther one.
    fn flat(&self, tol: f64) -> bool {
        self.bend.abs() * self.near.max(self.far) <= tol
    }

    /// The bend at which both chords lie on a circle of curvature `k` (signed as the bend): each chord turns from the
    /// circle's tangent at the edge by half the arc it spans.
    fn bend_at(&self, k: f64) -> f64 {
        (0.5 * self.near * k).clamp(-1.0, 1.0).asin() + (0.5 * self.far * k).clamp(-1.0, 1.0).asin()
    }

    /// The curvature (signed as the bend) of the circle through the three points of the cut: the edge and the two far
    /// corners. The chord between the far corners faces the bend's supplement at the edge, so the circle's diameter is
    /// that chord over the bend's sine.
    fn curvature(&self) -> Option<f64> {
        let c2 = self.near * self.near + self.far * self.far + 2.0 * self.near * self.far * self.bend.cos();
        (c2 > 0.0).then(|| 2.0 * self.bend.sin() / c2.sqrt())
    }

    /// How far the second facet's far corner lies off where `curve` puts it: its height off the edge times the bend
    /// it shows less the bend the curve has across the edge.
    fn off(&self, curve: &CurveAt) -> f64 {
        self.far * (self.bend - self.bend_at(curve.towards(self.across))).abs()
    }

    /// How far past what `curve` allows the far corner lies (at most 0: the facet follows the curve): within `tol` of
    /// where the curve puts it, or its bend within CURVE_DRIFT of the curve's (a curve drifting as it goes, its
    /// curvature read from a few chords; a corner, a tangent surface or a turn the other way changes it by more).
    fn over(&self, curve: &CurveAt, tol: f64) -> f64 {
        let expected = self.bend_at(curve.towards(self.across));
        self.far * (self.bend - expected).abs() - tol.max(CURVE_DRIFT * self.far * expected.abs())
    }
}

/// The share of the bend the curve shows across an edge that the facet beyond may bend more or less and still follow
/// it (Hinge::over): a smooth curve's bend drifts from one chord to the next by far less; one that stops (a tangent
/// plane: none; a corner; a turn the other way) changes it by all of it or more.
const CURVE_DRIFT: f64 = 0.25;

/// Corners closer than this, against the mesh's diagonal, are one (the mesh welds its corners within 1e-6 of it; twice
/// that, as two corners welded through a third may lie that far apart).
const HINGE_WELD: f64 = 2e-6;

/// The hinge between facets `f` and `u` across their shared edge, bending `angle` degrees; None when they share no
/// edge or one has no height off it. Their corners are matched as the mesh welds them, not by their bits: two facets
/// the mesh joins may have their shared corners a rounding apart.
fn hinge(f: usize, u: usize, angle: f64, mesh: &Mesh) -> Option<Hinge> {
    let weld = HINGE_WELD * mesh.diagonal;
    let theirs = [0, 1, 2].map(|k| mesh.corner(u, k));
    let own = [0, 1, 2].map(|k| mesh.corner(f, k));
    let on = |p: V3, set: &[V3; 3]| set.iter().any(|&q| norm(sub(p, q)) <= weld);
    let apex_f = (0..3).filter(|&k| !on(own[k], &theirs)).collect::<Vec<_>>();
    let apex_u = (0..3).filter(|&k| !on(theirs[k], &own)).collect::<Vec<_>>();
    let (&[af], &[au]) = (&apex_f[..], &apex_u[..]) else { return None };
    let (a, b) = (mesh.corner(f, (af + 1) % 3), mesh.corner(f, (af + 2) % 3));
    let edge = sub(b, a);
    if !(norm(edge) > 0.0) {
        return None;
    }
    let e = normalize(edge);
    let height = |p: V3| norm(cross(sub(p, a), e));
    let (near_corner, far_corner) = (mesh.corner(f, af), mesh.corner(u, au));
    let (near, far) = (height(near_corner), height(far_corner));
    let mean = add(mesh.normals[f], mesh.normals[u]);
    if !(near > 0.0 && far > 0.0 && norm(mean) > 0.0) {
        return None;
    }
    let side = if dot(mesh.normals[f], sub(mesh.centroids[u], mesh.centroids[f])) > 0.0 { -1.0 } else { 1.0 };
    Some(Hinge {
        a,
        b,
        e,
        near_corner,
        far_corner,
        across: normalize(cross(e, normalize(mean))),
        bend: side * angle.max(0.0).to_radians(),
        near,
        far,
    })
}

/// The facets a region holds, as `curve_near` reads them: a set, or a set with facets taken on trial beside it.
trait Holds {
    fn holds(&self, t: usize) -> bool;
}

impl Holds for HashSet<usize> {
    fn holds(&self, t: usize) -> bool {
        self.contains(&t)
    }
}

/// A region and the facets taken on trial beside it (`trial`).
struct WithTrial<'a> {
    region: &'a HashSet<usize>,
    trial: &'a HashSet<usize>,
}

impl Holds for WithTrial<'_> {
    fn holds(&self, t: usize) -> bool {
        self.region.contains(&t) || self.trial.contains(&t)
    }
}

/// A curvature as a tensor in space (tangent to a facet: the curvature towards unit t being tᵀ K t), row by row: the
/// curve a region's walk carries to each facet ([`Track`]).
type Tensor = [[f64; 3]; 3];

/// The curve carried along a region's walk (EXPLORING): each facet joined reads the curve near it (`curve_near`)
/// starting from the one carried to the facet it was reached from (its tensor put into the new facet's plane), so
/// what its own bends near do not show it keeps from those met before it on the walk (a doubly curved surface walked
/// one way: the other way's curve seen where it was crossed; a cone walked round: none along its lines). At the walk's
/// start, from none.
#[derive(Default)]
struct Track {
    at: HashMap<usize, Tensor>,
}

impl Track {
    /// Facet `u` joined to the region (`inside`, holding it) from its facet `from` (None: the walk's start): its curve
    /// read, the one carried to `from` its start.
    fn join(&mut self, u: usize, from: Option<usize>, inside: &impl Holds, mesh: &Mesh, tol: f64, watch: &Watch) {
        let start = from.map_or([[0.0; 3]; 3], |f| self.prior(f));
        let c = curve_near(u, mesh, inside, &start, tol, false, watch);
        self.at.insert(u, c.tensor());
    }

    /// The regions `inside`'s walk, as each of its facets in `order` not yet reached begins one (breadth first over the
    /// edges bending no more than BEND_MAX).
    fn of(order: &[usize], inside: &HashSet<usize>, mesh: &Mesh, tol: f64, watch: &Watch) -> Track {
        let mut track = Track::default();
        let mut queue = std::collections::VecDeque::new();
        for &t in watch.watched(order) {
            if !inside.contains(&t) || track.at.contains_key(&t) {
                continue;
            }
            track.join(t, None, inside, mesh, tol, watch);
            queue.push_back(t);
            while let Some(g) = queue.pop_front() {
                if watch.ticks(1) {
                    return track;
                }
                for e in &mesh.adjacency[g] {
                    let v = e.neighbor;
                    if e.angle <= BEND_MAX && inside.contains(&v) && !track.at.contains_key(&v) {
                        track.join(v, Some(g), inside, mesh, tol, watch);
                        queue.push_back(v);
                    }
                }
            }
        }
        track
    }

    /// The curve carried to `f`; none (a plane) for a facet not on the walk.
    fn prior(&self, f: usize) -> Tensor {
        self.at.get(&f).copied().unwrap_or([[0.0; 3]; 3])
    }
}

/// The most facets of a region read for its curvature at one facet (`curve_near`).
const CURVE_WINDOW: usize = 24;

/// One hinge a region's curve is read from ([`CurveAt`]).
#[derive(Clone, Debug)]
pub struct CurveSample {
    /// The two facets.
    pub facets: [usize; 2],
    /// The edge's two ends.
    pub edge: [V3; 2],
    /// Across the edge, in the two facets' mean plane (unit).
    pub across: V3,
    /// The bend (radians), signed: positive convex.
    pub bend: f64,
    /// The curvature of the circle through the cut's three points (signed as the bend).
    pub curvature: f64,
}

/// A region's curve at one facet as exploring reads it (EXPLORING): in the facet's plane, a frame and the curvature
/// form (k11, sqrt 2 k12, k22) in it, the curvature towards unit direction (x, y) being k11 x² + 2 k12 x y + k22 y²;
/// the facets it was read from and (when kept) the hinges between them that bend.
#[derive(Clone, Debug)]
pub struct CurveAt {
    pub frame: [V3; 2],
    pub form: V3,
    pub window: Vec<usize>,
    pub samples: Vec<CurveSample>,
}

impl CurveAt {
    /// The curvature towards `dir`, put into the frame's plane; none along the normal.
    pub fn towards(&self, dir: V3) -> f64 {
        let (x, y) = (dot(dir, self.frame[0]), dot(dir, self.frame[1]));
        let r2 = x * x + y * y;
        if !(r2 > 0.0) {
            return 0.0;
        }
        let s = self.form;
        (s[0] * x * x + s[1] * std::f64::consts::SQRT_2 * x * y + s[2] * y * y) / r2
    }

    /// The form as a tensor in space, tangent to the frame's plane.
    fn tensor(&self) -> Tensor {
        let [a, b] = self.frame;
        let s = [[self.form[0], self.form[1] / std::f64::consts::SQRT_2], [self.form[1] / std::f64::consts::SQRT_2, self.form[2]]];
        let mut k = [[0.0; 3]; 3];
        for (i, ki) in k.iter_mut().enumerate() {
            for (j, kij) in ki.iter_mut().enumerate() {
                let (p, q) = ([a[i], b[i]], [a[j], b[j]]);
                *kij = (0..2).map(|m| (0..2).map(|n| s[m][n] * p[m] * q[n]).sum::<f64>()).sum();
            }
        }
        k
    }

    /// The two principal curvatures and their directions (unit, in the frame's plane), the larger first.
    pub fn principal(&self) -> [(f64, V3); 2] {
        let (a, b, c) = (self.form[0], self.form[1] / std::f64::consts::SQRT_2, self.form[2]);
        // the eigenvectors of [[a, b], [b, c]]: at angle t with tan 2t = 2b / (a - c)
        let t = 0.5 * (2.0 * b).atan2(a - c);
        let dir = |t: f64| add(scale(self.frame[0], t.cos()), scale(self.frame[1], t.sin()));
        let along = |t: f64| a * t.cos() * t.cos() + 2.0 * b * t.cos() * t.sin() + c * t.sin() * t.sin();
        let (k1, k2) = (along(t), along(t + std::f64::consts::FRAC_PI_2));
        let one = (k1, dir(t));
        let two = (k2, dir(t + std::f64::consts::FRAC_PI_2));
        if k1.abs() >= k2.abs() { [one, two] } else { [two, one] }
    }
}

/// The region's curvature at facet `f` (EXPLORING), from its facets (`inside`) within two edges of it (at most
/// CURVE_WINDOW), across no crease (BEND_MAX). Each hinge between them not flat gives the curvature across it, towards its `across`; the form is
/// the one nearest the curve carried to `f` (`prior`, [`Track`]) that shows them all, so the directions no hinge
/// near shows curve as the walk carried it, and with no hinge near the form is the carried one (none for a plane). The hinges
/// kept in the answer only when `keep`.
fn curve_near(f: usize, mesh: &Mesh, inside: &impl Holds, prior: &Tensor, tol: f64, keep: bool, watch: &Watch) -> CurveAt {
    let n = mesh.normals[f];
    let pick = if n[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    let e1 = normalize(cross(n, pick));
    let frame = [e1, cross(n, e1)];
    // the facets two edges from `f` at most, through the region
    let mut window = vec![f];
    let mut start = 0;
    for _ in 0..2 {
        let end = window.len();
        for i in start..end {
            for e in &mesh.adjacency[window[i]] {
                if window.len() < CURVE_WINDOW && e.angle <= BEND_MAX && inside.holds(e.neighbor) && !window.contains(&e.neighbor) {
                    window.push(e.neighbor);
                }
            }
        }
        start = end;
    }
    // the normal equations, each hinge a row (x², sqrt 2 x y, y²) of unit length, with a slight pull to no curve
    let mut a = [[0.0; 3]; 3];
    let mut b = [0.0; 3];
    let mut rows = 0usize;
    let mut samples = Vec::new();
    for &g in watch.watched(&window) {
        for e in &mesh.adjacency[g] {
            let v = e.neighbor;
            if v <= g || e.angle > BEND_MAX || !window.contains(&v) {
                continue;
            }
            let Some(h) = hinge(g, v, e.angle, mesh) else { continue };
            if h.flat(tol) {
                continue;
            }
            let Some(k) = h.curvature() else { continue };
            let (x, y) = (dot(h.across, frame[0]), dot(h.across, frame[1]));
            let r2 = x * x + y * y;
            if !(r2 > 0.0) {
                continue;
            }
            let row = [x * x / r2, std::f64::consts::SQRT_2 * x * y / r2, y * y / r2];
            for i in 0..3 {
                for j in 0..3 {
                    a[i][j] += row[i] * row[j];
                }
                b[i] += row[i] * k;
            }
            rows += 1;
            if keep {
                samples.push(CurveSample { facets: [g, v], edge: [h.a, h.b], across: h.across, bend: h.bend, curvature: k });
            }
        }
    }
    // the region's tensor in the frame: what the directions no hinge near shows are drawn to
    let kv = |p: V3, q: V3| (0..3).map(|i| p[i] * (0..3).map(|j| prior[i][j] * q[j]).sum::<f64>()).sum::<f64>();
    let whole = [kv(frame[0], frame[0]), std::f64::consts::SQRT_2 * kv(frame[0], frame[1]), kv(frame[1], frame[1])];
    let form = if rows == 0 {
        whole
    } else {
        let pull = 1e-9 * rows as f64;
        for (i, r) in a.iter_mut().enumerate() {
            r[i] += pull;
            b[i] += pull * whole[i];
        }
        solve3(a, b).unwrap_or(whole)
    };
    CurveAt { frame, form, window, samples }
}

/// Exploring's curve read on a region a page gives (EXPLORING, for the page's curve lab): the region's curve at facet
/// `f` ([`curve_near`], the hinges kept), at the mesh's tolerance.
pub fn curve_at(f: usize, region: &[usize], mesh: &Mesh, watch: &Watch) -> Option<CurveAt> {
    if f >= mesh.count {
        return None;
    }
    let inside: HashSet<usize> = watch.watched(region).copied().filter(|&t| t < mesh.count).chain([f]).collect();
    let prior = Track::of(region, &inside, mesh, mesh.exact(), watch).prior(f);
    Some(curve_near(f, mesh, &inside, &prior, mesh.exact(), true, watch))
}

/// One edge as exploring reads it (EXPLORING, for the page's curve lab): from facet `from`, in the region, to `to`.
#[derive(Clone, Debug)]
pub struct EdgeProbe {
    pub from: usize,
    pub to: usize,
    /// The edge's two ends.
    pub edge: [V3; 2],
    /// The two facets' corners off the edge, and where the second's lies on the edge's line.
    pub near_corner: V3,
    pub far_corner: V3,
    pub foot: V3,
    /// Across the edge, in the two facets' mean plane (unit).
    pub across: V3,
    /// The two facets' heights off the edge.
    pub near: f64,
    pub far: f64,
    /// The bend (radians, positive convex) and the curvature of the circle through the cut's three points.
    pub bend: f64,
    pub curvature: Option<f64>,
    /// No bend the corners show (one flat piece: it follows).
    pub flat: bool,
    /// The edge bends more than BEND_MAX: a crease exploring never crosses.
    pub crease: bool,
    /// The region's curvature across the edge, the bend it gives, and where it puts the far corner (a flat edge: none,
    /// its own bend, the far corner itself).
    pub expected: f64,
    pub expected_bend: f64,
    pub expected_corner: V3,
    /// How far the far corner lies off it, the tolerance, and whether it follows (joins without a level's end).
    pub off: f64,
    pub tol: f64,
    pub follows: bool,
    /// The region's curve at `from`.
    pub curve: CurveAt,
}

/// The edge from facet `from` (in `region`) to its neighbour `to`, read as exploring reads it ([`EdgeProbe`]); None when
/// the two are no neighbours or share no edge with height.
pub fn curve_edge(from: usize, to: usize, region: &[usize], mesh: &Mesh, watch: &Watch) -> Option<EdgeProbe> {
    let angle = mesh.adjacency.get(from)?.iter().find(|e| e.neighbor == to)?.angle;
    let h = hinge(from, to, angle, mesh)?;
    let tol = mesh.exact();
    let inside: HashSet<usize> = watch.watched(region).copied().filter(|&t| t < mesh.count && t != to).chain([from]).collect();
    let prior = Track::of(region, &inside, mesh, tol, watch).prior(from);
    let curve = curve_near(from, mesh, &inside, &prior, tol, true, watch);
    // a flat edge (one flat piece, as a quad's two halves) reads no curve: what follows is the facets' own plane, the
    // far corner where it is
    let flat = h.flat(tol);
    let expected = if flat { 0.0 } else { curve.towards(h.across) };
    let expected_bend = if flat { h.bend } else { h.bend_at(expected) };
    let off = if flat { 0.0 } else { h.off(&curve) };
    // the far corner swung about the edge: from the edge's foot, the near facet's way continued (straight on), turned
    // by the bend towards behind the near facet's plane
    let foot = add(h.a, scale(h.e, dot(sub(h.far_corner, h.a), h.e)));
    let near_foot = add(h.a, scale(h.e, dot(sub(h.near_corner, h.a), h.e)));
    let on = sub(near_foot, h.near_corner);
    let on = if norm(on) > 0.0 { normalize(on) } else { h.across };
    let behind = scale(mesh.normals[from], -1.0);
    let expected_corner = add(foot, scale(add(scale(on, expected_bend.cos()), scale(behind, expected_bend.sin())), h.far));
    Some(EdgeProbe {
        from,
        to,
        edge: [h.a, h.b],
        near_corner: h.near_corner,
        far_corner: h.far_corner,
        foot,
        across: h.across,
        near: h.near,
        far: h.far,
        bend: h.bend,
        curvature: h.curvature(),
        flat,
        crease: angle > BEND_MAX,
        expected,
        expected_bend,
        expected_corner,
        off,
        tol,
        follows: angle <= BEND_MAX && (flat || h.over(&curve, tol) <= 0.0),
        curve,
    })
}

/// Exploring's growing within one level (EXPLORING, for the page's curve lab): from `region`, every neighbour that
/// follows its curve joins, as long as one does, across no edge bending more than BEND_MAX, onto no degenerate facet
/// and none `taken` (another region's; the lab has no walls). Returns the region grown and the soft barriers left: the
/// facet, the one beside it in the region, how far its far corner lies off the curve.
pub fn curve_follow(region: &[usize], taken: &[usize], mesh: &Mesh, watch: &Watch) -> (Vec<usize>, Vec<(usize, usize, f64)>) {
    let tol = mesh.exact();
    let taken: HashSet<usize> = watch.watched(taken).copied().collect();
    let mut grown: Vec<usize> = Vec::new();
    let mut inside: HashSet<usize> = HashSet::new();
    for &t in watch.watched(region) {
        if t < mesh.count && inside.insert(t) {
            grown.push(t);
        }
    }
    let mut queue: std::collections::VecDeque<usize> = grown.iter().copied().collect();
    let mut soft: Vec<(usize, usize, f64)> = Vec::new();
    let mut track = Track::of(&grown, &inside, mesh, tol, watch);
    let past = |f: usize, u: usize, angle: f64, inside: &HashSet<usize>, track: &Track| -> f64 {
        let Some(h) = hinge(f, u, angle, mesh) else { return f64::INFINITY };
        if h.flat(tol) {
            return f64::NEG_INFINITY;
        }
        h.over(&curve_near(f, mesh, inside, &track.prior(f), tol, false, watch), tol)
    };
    loop {
        while let Some(f) = queue.pop_front() {
            if watch.ticks(1) {
                break;
            }
            for e in &mesh.adjacency[f] {
                let u = e.neighbor;
                if inside.contains(&u) || taken.contains(&u) || mesh.degenerate[u] || e.angle > BEND_MAX {
                    continue;
                }
                let over = past(f, u, e.angle, &inside, &track);
                if over > 0.0 {
                    soft.push((u, f, e.angle));
                } else if inside.insert(u) {
                    track.join(u, Some(f), &inside, mesh, tol, watch);
                    grown.push(u);
                    queue.push_back(u);
                }
            }
        }
        if watch.stopped() {
            break;
        }
        // nothing else left: the soft barriers the curve reaches now crossed
        let mut crossed = false;
        for (u, f, angle) in std::mem::take(&mut soft) {
            if watch.ticks(1) {
                break;
            }
            if inside.contains(&u) {
                continue;
            }
            if past(f, u, angle, &inside, &track) <= 0.0 {
                if inside.insert(u) {
                    track.join(u, Some(f), &inside, mesh, tol, watch);
                    grown.push(u);
                    queue.push_back(u);
                    crossed = true;
                }
            } else {
                soft.push((u, f, angle));
            }
        }
        if !crossed {
            break;
        }
    }
    let left = watch.watched(soft).filter(|s| !inside.contains(&s.0)).map(|(u, f, angle)| (u, f, past(f, u, angle, &inside, &track) + tol)).collect();
    (grown, left)
}

/// A region's border as exploring reads it (EXPLORING, for the page's curve lab): each neighbour it may cross (no edge
/// bending more than BEND_MAX, no degenerate facet, none `taken`), the facet beside it in the region, how far its far
/// corner lies off the region's curve there (0 across a flat edge), and whether it follows (joins within the level);
/// the region's curve read once at each of its facets on the border.
pub fn curve_border(region: &[usize], taken: &[usize], mesh: &Mesh, watch: &Watch) -> Vec<(usize, usize, f64, bool)> {
    let tol = mesh.exact();
    let taken: HashSet<usize> = watch.watched(taken).copied().collect();
    let inside: HashSet<usize> = watch.watched(region).copied().filter(|&t| t < mesh.count).collect();
    let track = Track::of(region, &inside, mesh, tol, watch);
    let mut out = Vec::new();
    for &f in watch.watched(region) {
        if f >= mesh.count {
            continue;
        }
        let mut curve: Option<CurveAt> = None;
        for e in &mesh.adjacency[f] {
            let u = e.neighbor;
            if inside.contains(&u) || taken.contains(&u) || mesh.degenerate[u] || e.angle > BEND_MAX {
                continue;
            }
            let Some(h) = hinge(f, u, e.angle, mesh) else { continue };
            if h.flat(tol) {
                out.push((u, f, 0.0, true));
                continue;
            }
            let c = curve.get_or_insert_with(|| curve_near(f, mesh, &inside, &track.prior(f), tol, false, watch));
            out.push((u, f, h.off(c), h.over(c, tol) <= 0.0));
        }
    }
    out
}

/// The most facets a trial step looks ahead over (`curve_prospect`).
const PROSPECT_AHEAD: usize = 24;

/// A neighbour taken on trial (EXPLORING, for the page's curve lab: [`curve_prospect`]).
#[derive(Clone, Copy, Debug)]
pub struct Prospect {
    /// How far its far corner lies off the region's curve now (0 across a flat edge).
    pub off: f64,
    /// Whether it follows now.
    pub follows: bool,
    /// Its clearance with the facets now in the region: with it taken, the farthest any bending edge near it lies off
    /// the one curve read beside it (each edge's far corner against the curve's bend across it).
    pub misfit: f64,
    /// Its clearance with the facets to come: with it taken, the bending edges beyond it that follow the curve, as
    /// far as it is followed from it (at most PROSPECT_AHEAD facets); flat edges are passed over, as they show no curve.
    pub ahead: usize,
}

impl Prospect {
    /// The order of two neighbours as steps to take, the better first: one keeping the region's bends within `tol`
    /// of one curve; one that follows now before a soft barrier; then the one whose curve carries on furthest beyond
    /// it, the least misfit, the nearest the curve now.
    pub fn rank(&self, other: &Prospect, tol: f64) -> std::cmp::Ordering {
        (self.misfit > tol)
            .cmp(&(other.misfit > tol))
            .then((!self.follows).cmp(&!other.follows))
            .then(other.ahead.cmp(&self.ahead))
            .then(self.misfit.total_cmp(&other.misfit))
            .then(self.off.total_cmp(&other.off))
    }
}

/// Neighbour `u` of the region, beside its facet `f`, taken on trial ([`Prospect`]): its distance off the curve now,
/// then with it taken, how well one curve still holds the bends near it and how far that curve carries on beyond it.
/// None when the two share no edge with height.
pub fn curve_prospect(region: &[usize], taken: &[usize], u: usize, f: usize, mesh: &Mesh, watch: &Watch) -> Option<Prospect> {
    let angle = mesh.adjacency.get(f)?.iter().find(|e| e.neighbor == u)?.angle;
    let taken: HashSet<usize> = watch.watched(taken).copied().collect();
    let inside: HashSet<usize> = watch.watched(region).copied().filter(|&t| t < mesh.count).collect();
    let open = |g: usize, k: usize| {
        mesh.adjacency[g].get(k).is_some_and(|e| !taken.contains(&e.neighbor) && !mesh.degenerate[e.neighbor] && e.angle <= BEND_MAX)
    };
    let prior = Track::of(region, &inside, mesh, mesh.exact(), watch).prior(f);
    trial(u, f, angle, &inside, &prior, &open, mesh, mesh.exact(), watch)
}

/// Neighbour `u` of the region (`inside`), across the edge from its facet `f` bending `angle` degrees, taken on trial
/// ([`Prospect`]), the curve carried to `f` `prior` ([`Track`]), at tolerance `tol`; growing on from it only across the edges `open` lets through (facet, the edge's
/// number in its adjacency). None when the two share no edge with height.
fn trial(
    u: usize,
    f: usize,
    angle: f64,
    inside: &HashSet<usize>,
    prior: &Tensor,
    open: &dyn Fn(usize, usize) -> bool,
    mesh: &Mesh,
    tol: f64,
    watch: &Watch,
) -> Option<Prospect> {
    let h = hinge(f, u, angle, mesh)?;
    let flat = h.flat(tol);
    let here = curve_near(f, mesh, inside, prior, tol, false, watch);
    let (off, over) = if flat { (0.0, 0.0) } else { (h.off(&here), h.over(&here, tol)) };
    let mut extra: HashSet<usize> = HashSet::from([u]);
    // the current facets: with `u` taken, every bending edge near the region's facet beside it against the one curve
    // read there (its window holds `u` and the region's facets behind it; `u`'s own may hold its edge alone, which any
    // curve shows)
    let curve = curve_near(f, mesh, &WithTrial { region: inside, trial: &extra }, prior, tol, false, watch);
    let mut misfit: f64 = 0.0;
    for &g in watch.watched(&curve.window) {
        for e in &mesh.adjacency[g] {
            let v = e.neighbor;
            if v <= g || e.angle > BEND_MAX || !curve.window.contains(&v) {
                continue;
            }
            if let Some(x) = hinge(g, v, e.angle, mesh).filter(|x| !x.flat(tol)) {
                misfit = misfit.max(x.off(&curve));
            }
        }
    }
    // the facets to come: grown from `u` alone as the curve is followed, its bending edges counted
    let mut queue = std::collections::VecDeque::from([u]);
    let mut ahead = 0usize;
    while let Some(g) = queue.pop_front() {
        if watch.ticks(1) || extra.len() > PROSPECT_AHEAD {
            break;
        }
        let mut here: Option<CurveAt> = None;
        for (k, e) in mesh.adjacency[g].iter().enumerate() {
            let v = e.neighbor;
            if inside.contains(&v) || extra.contains(&v) || !open(g, k) || extra.len() > PROSPECT_AHEAD {
                continue;
            }
            let Some(x) = hinge(g, v, e.angle, mesh) else { continue };
            if !x.flat(tol) {
                let c = here.get_or_insert_with(|| curve_near(g, mesh, &WithTrial { region: inside, trial: &extra }, prior, tol, false, watch));
                if x.over(c, tol) > 0.0 {
                    continue;
                }
                ahead += 1;
            }
            extra.insert(v);
            queue.push_back(v);
        }
    }
    Some(Prospect { off, follows: angle <= BEND_MAX && over <= 0.0, misfit, ahead })
}

/// A region's compactness as a score: its perimeter against a circle's of its area (`q`, 1 for a circle, more for
/// anything else): 1 for a circle, 0.98 for twice a circle's perimeter, 0.98 again for each more, never below
/// COMPACT_FLOOR.
fn compact_score(area: f64, perimeter: f64) -> f64 {
    if !(area > 0.0) {
        return 1.0;
    }
    let q = (perimeter / (2.0 * (std::f64::consts::PI * area).sqrt())).max(1.0);
    0.98f64.powf(q - 1.0).max(COMPACT_FLOOR)
}

/// The least the compactness takes off a facet's score (compact_score).
const COMPACT_FLOOR: f64 = 0.9;

/// How well facet `u` joins facet `t` across their shared edge (bending `angle` degrees), from 1 (best) down: the
/// bend's score ([`bend_score`]) times the shapes' ([`size_score`]) (the fill and exploring multiply it by the
/// region's compactness once `u` joins it, compact_score): each facet's ratio of its other two edges (the
/// longer over the shorter), the two ratios compared. Facets of one shape score alike whatever their size (the two
/// halves of a quad, a fan's facets); a sliver beside a fat facet scores low.
fn join_score(angle: f64, t: usize, u: usize, mesh: &Mesh) -> f64 {
    // each facet's shape: the ratio of its other two edges; the two facets' ratios compared
    let sizes = match (other_edges(t, u, mesh), other_edges(u, t, mesh)) {
        (Some([a0, a1]), Some([b0, b1])) => size_score(ratio_diff(ratio_diff(a0, a1) + 1.0, ratio_diff(b0, b1) + 1.0)),
        _ => 1.0,
    };
    bend_score(angle) * sizes
}

/// A bend's score: 1 flat, 0.3 at 30 degrees (linear between), then 0.1 less for every 10 degrees more.
fn bend_score(angle: f64) -> f64 {
    if angle <= 30.0 { 1.0 - 0.7 * angle / 30.0 } else { 0.3 - 0.01 * (angle - 30.0) }
}

/// How much two lengths differ: the longer over the shorter, less 1 (0 alike, 1 one twice the other); infinite where
/// one is 0.
fn ratio_diff(a: f64, b: f64) -> f64 {
    let (lo, hi) = (a.min(b), a.max(b));
    if lo > 0.0 {
        hi / lo - 1.0
    } else if hi > 0.0 {
        f64::INFINITY
    } else {
        0.0
    }
}

/// The shapes' score, for two facets' edge ratios differing by `diff` (ratio_diff): 1 alike, 0.05 less for every 0.1
/// of difference, never below 0.8.
fn size_score(diff: f64) -> f64 {
    (1.0 - 0.5 * diff).max(0.8)
}

/// The lengths of facet `t`'s two edges not shared with facet `u`, the shorter first: None when they share no edge.
fn other_edges(t: usize, u: usize, mesh: &Mesh) -> Option<[f64; 2]> {
    let c = [mesh.corner(t, 0), mesh.corner(t, 1), mesh.corner(t, 2)];
    let theirs = [exact_key(mesh.corner(u, 0)), exact_key(mesh.corner(u, 1)), exact_key(mesh.corner(u, 2))];
    let own: Vec<usize> = (0..3).filter(|&k| !theirs.contains(&exact_key(c[k]))).collect();
    let [apex] = own[..] else { return None };
    let (a, b) = (norm(sub(c[apex], c[(apex + 1) % 3])), norm(sub(c[apex], c[(apex + 2) % 3])));
    Some([a.min(b), a.max(b)])
}

/// The rings of facets a region overfills past where it stopped (see [`Game::merge_neighbours`]).
const OVERFILL_RINGS: usize = 2;

/// The facets joined to `seed` (through each other) that `s` holds, `seed`'s held ones among them; a curved `s` across
/// no size crease (size_crease).
fn grow_held(seed: &[usize], mesh: &Mesh, s: &Surface, tol: f64, face_tol: FaceTol, bar: &Barriers, watch: &Watch) -> Vec<usize> {
    // a curved surface stops at a size crease: a large flat facet beyond a fillet's chords can lie on a sphere through
    // their corners
    let curved = s.kind().curved();
    let mut seen: HashSet<usize> = HashSet::new();
    let mut stack: Vec<usize> = watch.watched(seed).copied().filter(|&t| holds_face(t, mesh, s, tol, face_tol) && seen.insert(t)).collect();
    let mut out = Vec::new();
    while let Some(t) = stack.pop() {
        // each facet a tick: stopped, what it grew over so far
        if watch.ticks(1) {
            break;
        }
        out.push(t);
        for (k, e) in mesh.adjacency[t].iter().enumerate() {
            let u = e.neighbor;
            if !seen.contains(&u)
                && !bar.blocks(t, k)
                && !mesh.degenerate[u]
                && holds_face(u, mesh, s, tol, face_tol)
                && !(curved && size_crease(t, u, mesh))
            {
                seen.insert(u);
                stack.push(u);
            }
        }
    }
    out.sort_unstable();
    out
}

/// A facet's width: twice its area over its longest edge (its size across the curvature on a curved face, whatever its
/// length along a cylinder's or a cone's straight lines).
fn width(t: usize, mesh: &Mesh) -> f64 {
    let c = [mesh.corner(t, 0), mesh.corner(t, 1), mesh.corner(t, 2)];
    let longest = (0..3).map(|k| norm(sub(c[k], c[(k + 1) % 3]))).fold(0.0, f64::max);
    if longest > 0.0 { 2.0 * mesh.areas.get(t).copied().unwrap_or(0.0) / longest } else { 0.0 }
}

/// The width of the mesh round facet `t`: the median of its own width and its neighbours' (the mean of the middle two of
/// four). A needle alone between wide facets of its surface (a strip split into a triangle and a sliver) takes their
/// size; a band of thin chords (a fillet's) stays thin.
fn local_width(t: usize, mesh: &Mesh) -> f64 {
    let mut w: Vec<f64> = std::iter::once(t).chain(mesh.adjacency[t].iter().map(|e| e.neighbor)).map(|u| width(u, mesh)).collect();
    w.sort_by(|a, b| a.total_cmp(b));
    let n = w.len();
    match n {
        0 => 0.0,
        _ if n % 2 == 1 => w[n / 2],
        _ => 0.5 * (w[n / 2 - 1] + w[n / 2]),
    }
}

/// Whether the edge between facets `t` and `u` (neighbours) is a size crease: one of them more than SIZE_CREASE times as
/// high across it as the other, and the mesh round it (local_width) more than SIZE_CREASE times as wide.
fn size_crease(t: usize, u: usize, mesh: &Mesh) -> bool {
    let (Some(&at), Some(&au)) = (mesh.areas.get(t), mesh.areas.get(u)) else { return false };
    let ct = [mesh.corner(t, 0), mesh.corner(t, 1), mesh.corner(t, 2)];
    let cu = [mesh.corner(u, 0), mesh.corner(u, 1), mesh.corner(u, 2)];
    // the shared edge: the two corners of t nearest u's (the third is its opposite corner)
    let off = |p: V3| cu.iter().map(|&q| norm(sub(p, q))).fold(f64::INFINITY, f64::min);
    let far = (0..3).max_by(|&a, &b| off(ct[a]).total_cmp(&off(ct[b]))).unwrap_or(0);
    let len = norm(sub(ct[(far + 1) % 3], ct[(far + 2) % 3]));
    if !(len > 0.0) {
        return false;
    }
    let (ht, hu) = (2.0 * at / len, 2.0 * au / len);
    if ht.max(hu) <= SIZE_CREASE * ht.min(hu) {
        return false;
    }
    let (wt, wu) = (local_width(t, mesh), local_width(u, mesh));
    wt.min(wu) > 0.0 && wt.max(wu) > SIZE_CREASE * wt.min(wu)
}

/// The vertices a curved kind of two curvatures needs inside a patch (each a corner of 3 or more of its facets) before
/// a patch is read as it: a sphere bends every way at once, so a strip of facets one wide, each edge a chord of some
/// circle, fits one; a torus bends two ways, so needs a vertex inside its patch along each.
fn inner_corners(kind: Kind) -> usize {
    match kind {
        Kind::Sphere => 1,
        Kind::Torus => 2,
        Kind::Plane | Kind::Cylinder | Kind::Cone => 0,
    }
}

/// Regions merged as one (Game::merge_neighbours): `tris` fitted as every kind, on `on` (each region's cloud when it
/// is large, its facets when small: Fill::fit_set); of the fits holding every facet
/// within the tolerance (facing along), the simplest, unless a more complex one is at least MERGE_DEVIATION_GAIN times
/// closer (its worst corner); none tried past one within MERGE_NOISE of the tolerance.
fn merged_fit(on: &[usize], tris: &[usize], mesh: &Mesh, face_tol: FaceTol, watch: &Watch) -> Option<Surface> {
    let tol = mesh.exact();
    let mut surface: Option<(Surface, f64)> = None;
    for kind in KINDS {
        let Some(fit) = fit_region_as(kind, on, mesh, watch) else { continue };
        // held to the facets it was fitted on first, at a glance, then to every facet
        if !super::scaffold::surface_plausible(&fit.surface, mesh)
            || !holds_all_faces(&fit.surface, on, mesh, tol, face_tol, watch)
            || !holds_all_faces(&fit.surface, tris, mesh, tol, face_tol, watch)
        {
            continue;
        }
        let worst = watch.watched(tris).map(|&t| corner_dist(t, mesh, &fit.surface)).fold(0.0, f64::max);
        if surface.is_none_or(|(_, w)| w >= MERGE_DEVIATION_GAIN * worst) {
            surface = Some((fit.surface, worst));
        }
        // a fit this close is the mesh's rounding: a more complex kind closer still is not seen in the facets, and is
        // not fitted
        if surface.is_some_and(|(_, w)| w < MERGE_NOISE * tol) {
            break;
        }
    }
    surface.map(|(s, _)| s)
}

/// A curved surface is read in a patch only when its facets show its faceting's step (see [`arcs_seen`]): its
/// largest arc, give or take this fraction, on at least ARC_SEGMENTS segments.
const ARC_NEAR: f64 = 0.25;
/// The segments a curved surface's largest arc must be seen on: on one alone it may be no step of the faceting (a flat
/// face laid under a wide arc between two narrow ones), on two it is the faceting's own.
const ARC_SEGMENTS: usize = 2;

/// Whether the facets of `tris` show `s`'s faceting (a curved kind; any other: true): the segments they lie on (their
/// flat pieces: [`flat_pieces`]; a quad's two halves one, though on a cone they span a little apart), round its centre
/// (a cylinder's or a cone's axis; a torus's axis and its tube, each; a sphere's centre), the arc of each (the angle its
/// corners span round it), the largest seen on at least ARC_SEGMENTS of them, give or take ARC_NEAR
/// ([`largest_repeats`]). Uneven faceting passes (a step split by a vertex in two
/// smaller arcs); one arc wider than the rest does not.
fn arcs_seen(s: &Surface, tris: &[usize], mesh: &Mesh, watch: &Watch) -> bool {
    // the angle round `axis` (through `at`) of point `q` (degrees), from a direction across it
    let round = |axis: V3, at: V3| {
        let a = normalize(cross(axis, if axis[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] }));
        let b = cross(axis, a);
        move |q: V3| {
            let d = sub(q, at);
            dot(d, b).atan2(dot(d, a)).to_degrees()
        }
    };
    match *s {
        Surface::Plane { .. } => true,
        Surface::Cylinder { axis, point, .. } => largest_repeats(&segment_arcs(tris, mesh, round(axis, point), watch), watch),
        Surface::Cone { axis, apex, .. } => largest_repeats(&segment_arcs(tris, mesh, round(axis, apex), watch), watch),
        Surface::Torus { axis, center, major, .. } => {
            let tube = |q: V3| {
                let d = sub(q, center);
                let z = dot(d, axis);
                z.atan2(norm(sub(d, scale(axis, z))) - major).to_degrees()
            };
            largest_repeats(&segment_arcs(tris, mesh, round(axis, center), watch), watch)
                && largest_repeats(&segment_arcs(tris, mesh, tube, watch), watch)
        }
        Surface::Sphere { center, .. } => largest_repeats(&flat_arcs(tris, mesh, center, watch), watch),
    }
}

/// Whether no facet of `tris` is cut through by `s` (a cone; any other kind: true): a faceted surface's facet is a chord,
/// its corners on the surface and the rest to one side, so a facet with points beyond the mesh's tolerance on both
/// sides (of its corners, its sides' middles and its centroid) has the surface passing through it, and is no facet of
/// it.
fn uncut(s: &Surface, tris: &[usize], mesh: &Mesh, watch: &Watch) -> bool {
    if !matches!(s, Surface::Cone { .. }) {
        return true;
    }
    let noise = mesh.exact();
    watch.watched(tris).filter(|&&t| t < mesh.count).all(|&t| {
        let c = [0, 1, 2].map(|k| mesh.corner(t, k));
        let mid = |a: V3, b: V3| scale(add(a, b), 0.5);
        let points = [c[0], c[1], c[2], mid(c[0], c[1]), mid(c[1], c[2]), mid(c[2], c[0]), mesh.centroids[t]];
        let d = points.map(|q| s.distance(q));
        !(d.iter().any(|&x| x > noise) && d.iter().any(|&x| x < -noise))
    })
}

/// The flat pieces the facets of `tris` make: each the facets grown from one across their shared edges while on its
/// plane (each corner within the mesh's tolerance of it, facing alike; measured from the first facet, not each from the
/// last, so a fan of facets each all but on its neighbour's plane is no one piece). Empty once `watch` stops.
fn flat_pieces(tris: &[usize], mesh: &Mesh, watch: &Watch) -> Vec<Vec<usize>> {
    let mut sorted: Vec<usize> = tris.iter().copied().filter(|&t| t < mesh.count).collect();
    sorted.sort_unstable();
    sorted.dedup();
    let at = |t: usize| sorted.binary_search(&t).ok();
    let on = mesh.exact();
    let mut taken = vec![false; sorted.len()];
    let mut pieces = Vec::new();
    let mut stack = Vec::new();
    for (i, &first) in watch.watched(&sorted).enumerate() {
        if taken[i] {
            continue;
        }
        taken[i] = true;
        let (n, o) = (mesh.normals[first], mesh.corner(first, 0));
        let mut run = vec![first];
        stack.push(first);
        while let Some(t) = stack.pop() {
            if watch.stopped() {
                return Vec::new();
            }
            for e in mesh.adjacency.get(t).map_or(&[][..], |a| &a[..]) {
                let u = e.neighbor;
                let Some(j) = at(u) else { continue };
                if !taken[j] && dot(n, mesh.normals[u]) > 0.0 && (0..3).all(|k| dot(sub(mesh.corner(u, k), o), n).abs() <= on) {
                    taken[j] = true;
                    run.push(u);
                    stack.push(u);
                }
            }
        }
        pieces.push(run);
    }
    pieces
}

/// The arcs (degrees) of the segments the facets of `tris` lie on (their flat pieces: [`flat_pieces`]), `angle` giving
/// each corner's angle round the centre: each piece's span of its corners' angles.
fn segment_arcs(tris: &[usize], mesh: &Mesh, angle: impl Fn(V3) -> f64, watch: &Watch) -> Vec<f64> {
    let wrap = |d: f64| d - 360.0 * (d / 360.0).round();
    let mut arcs = Vec::new();
    for piece in flat_pieces(tris, mesh, watch) {
        let a: Vec<f64> = piece.iter().flat_map(|&t| [0, 1, 2].map(|k| angle(mesh.corner(t, k)))).collect();
        let Some(&first) = a.first() else { continue };
        let (lo, hi) = a.iter().fold((0.0f64, 0.0f64), |(lo, hi), &x| (lo.min(wrap(x - first)), hi.max(wrap(x - first))));
        arcs.push(hi - lo);
    }
    arcs
}

/// The arcs (degrees) of the flat pieces of `tris` ([`flat_pieces`]) round `center` (a sphere's, whose faceting has no
/// one direction round it): each the widest angle two of its corners span from the centre (the corner farthest from
/// the piece's middle direction, and the corner farthest from that).
fn flat_arcs(tris: &[usize], mesh: &Mesh, center: V3, watch: &Watch) -> Vec<f64> {
    let angle = |a: V3, b: V3| dot(a, b).clamp(-1.0, 1.0).acos().to_degrees();
    let mut arcs = Vec::new();
    for piece in flat_pieces(tris, mesh, watch) {
        let d: Vec<V3> = piece.iter().flat_map(|&t| [0, 1, 2].map(|k| normalize(sub(mesh.corner(t, k), center)))).collect();
        let middle = normalize(d.iter().fold([0.0; 3], |s, &v| add(s, v)));
        let far = |from: V3| d.iter().copied().max_by(|&a, &b| angle(from, a).total_cmp(&angle(from, b)));
        let Some(p) = far(middle) else { continue };
        arcs.push(angle(p, far(p).unwrap_or(p)));
    }
    arcs
}

/// Whether the largest of `arcs` is seen, give or take ARC_NEAR, on ARC_SEGMENTS of them or more.
fn largest_repeats(arcs: &[f64], watch: &Watch) -> bool {
    let most = watch.watched(arcs).copied().fold(0.0, f64::max);
    most > 0.0 && watch.watched(arcs).filter(|&&a| a >= (1.0 - ARC_NEAR) * most).count() >= ARC_SEGMENTS
}

/// The distinct points a circle of a surface's profile needs among a patch's vertices before the patch is read as it:
/// one more than pass through it whatever it is (any 3 points lie on a circle), so the circle is seen in the facets,
/// not made up between them (two strips of flat facets read as a cylinder, a frustum's two rims as a torus).
const PROFILE_POINTS: usize = 4;

/// Whether `s`'s profile circle (a cylinder's cross-section, a torus's tube) passes through at least PROFILE_POINTS
/// distinct points of `tris`' vertices (apart by more than SHORT_REACH x the tolerance); a cone's, its cross-section
/// at the height of the patch's first corner off the apex, each vertex moved there along its line through the apex (a line's
/// vertices one point, as a cylinder's cross-section takes them; the apex itself none); a sphere, through one more
/// than any 4 points lie on (PROFILE_POINTS + 1 distinct vertices); a torus, its tube in its meridian, as a sphere one
/// more (PROFILE_POINTS + 1: its axis and major radius move the tube's circle, so a fit lays one through any 4 rings
/// of points, as a cylinder's two rims and a ring beside each); a plane: true.
fn profile_seen(s: &Surface, tris: &[usize], mesh: &Mesh, watch: &Watch) -> bool {
    let apart = SHORT_REACH * mesh.exact();
    // a cone's section height: the first corner's off the apex, along the axis from it
    let section = match *s {
        Surface::Cone { axis, apex, .. } => watch
            .watched(tris)
            .filter(|&&t| t < mesh.count)
            .flat_map(|&t| (0..3).map(move |k| dot(sub(mesh.corner(t, k), apex), axis)))
            .find(|z| z.abs() > apart)
            .unwrap_or(0.0),
        _ => 0.0,
    };
    let flat = |q: V3| -> Option<Option<V3>> {
        match *s {
            Surface::Cylinder { axis, point, .. } => {
                let d = sub(q, point);
                Some(Some(sub(d, scale(axis, dot(d, axis)))))
            }
            Surface::Cone { axis, apex, .. } => {
                let d = sub(q, apex);
                let z = dot(d, axis);
                // a vertex at the apex lies on every line: no point of the section
                Some((z.abs() > apart).then(|| scale(sub(d, scale(axis, z)), section / z)))
            }
            Surface::Torus { axis, center, .. } => {
                let d = sub(q, center);
                let z = dot(d, axis);
                Some(Some([norm(sub(d, scale(axis, z))), z, 0.0]))
            }
            Surface::Sphere { .. } => Some(Some(q)),
            Surface::Plane { .. } => None,
        }
    };
    let needed = if matches!(s, Surface::Sphere { .. } | Surface::Torus { .. }) { PROFILE_POINTS + 1 } else { PROFILE_POINTS };
    if mesh.count == 0 || flat(mesh.corner(0, 0)).is_none() || (matches!(s, Surface::Cone { .. }) && section.abs() <= apart) {
        return true;
    }
    let mut seen: Vec<V3> = Vec::new();
    for &t in watch.watched(tris) {
        for k in 0..3 {
            let Some(p) = flat(mesh.corner(t, k)) else { return true };
            let Some(p) = p else { continue };
            if seen.iter().all(|&o| norm(sub(o, p)) > apart) {
                seen.push(p);
                if seen.len() >= needed {
                    return true;
                }
            }
        }
    }
    false
}

/// `kind` fitted on `tris` (fit::fit_region_as), none where the patch has fewer inner vertices than the kind needs
/// (inner_corners) or its profile circle is not seen in them (profile_seen).
/// A phase of a stage begun or ended, told to the recorder only (steps.rs).
/// Region `region`'s surface (None: the facets set aside last), `v`'s, told to the recorder with the distance its
/// corners are on it within (as the deviation's verdict measures: its tolerance, at least the mesh's).
fn surfaced(watch: &Watch, region: Option<usize>, v: &Region, mesh: &Mesh) {
    watch.record_step(|| Event::Surfaced { region, surface: v.surface, on: v.tol.max(mesh.exact()) });
}

fn phase(watch: &Watch, name: &'static str, begun: bool) {
    watch.record_coarse(|| Event::Phase { name, begun });
}

fn fit_region_as(kind: Kind, tris: &[usize], mesh: &Mesh, watch: &Watch) -> Option<Fit> {
    fit_checked(kind, tris, mesh, true, watch).ok()
}

/// [`fit_region_as`]; `shared`: the facets must share inner_corners(kind) vertices, as a patch of joined facets does
/// (false for a cloud: facets spread apart over the region, sharing none, their many corners meeting what it guards).
fn fit_checked(kind: Kind, tris: &[usize], mesh: &Mesh, shared: bool, watch: &Watch) -> Result<Fit, Rejected> {
    let t0 = watch.step_clock();
    // too few to tell: too few vertices, the fitter finding none, its profile or arcs not seen yet; refuted: it cuts
    // through a facet
    let (fit, why) = if shared && !mesh.shared_corners(tris, inner_corners(kind), watch) {
        (Err(Rejected::TooFew), "too few to tell: too few vertices inside the facets for the kind")
    } else {
        match fit_region_why(kind, tris, mesh, watch) {
            Err(r) => (Err(r), "too few to tell: the fitter found none (the points do not determine one)"),
            Ok(f) if !profile_seen(&f.surface, tris, mesh, watch) => {
                (Err(Rejected::TooFew), "too few to tell: its profile circle not seen in the facets")
            }
            Ok(f) if !arcs_seen(&f.surface, tris, mesh, watch) => {
                (Err(Rejected::TooFew), "too few to tell: its largest arc not seen on two segments of the facets")
            }
            Ok(f) if !uncut(&f.surface, tris, mesh, watch) => (Err(Rejected::Misfit), "misfit: it cuts through a facet (corners on both sides)"),
            f => (f, "fitted"),
        }
    };
    watch.record_coarse(|| Event::Fitted { kind, on: tris.len(), ok: fit.is_ok(), why, took: (watch.step_clock() - t0).max(0.0) });
    fit
}

/// `kind` fitted on `tris` about `axis` (sketch::about), none where the patch has fewer inner vertices than the kind
/// needs (inner_corners), its profile circle or its faceting's step is not seen in it (profile_seen, arcs_seen), or it
/// cuts through a facet (uncut).
fn about(kind: Kind, tris: &[usize], mesh: &Mesh, axis: &Axis, watch: &Watch) -> Option<Surface> {
    if !mesh.shared_corners(tris, inner_corners(kind), watch) {
        return None;
    }
    about_freely(kind, tris, mesh, axis, watch)
        .filter(|s| profile_seen(s, tris, mesh, watch) && arcs_seen(s, tris, mesh, watch) && uncut(s, tris, mesh, watch))
}

/// `kind` fitted on `tris` freely, then (a curved kind) about each of the axes `near` (indices into `axes`), each with
/// the axis it was fitted about.
/// `shared` as [`fit_checked`] has it.
/// `rejected`: why the free fit was refused (fit_checked), none when it was found.
fn candidates(
    kind: Kind,
    tris: &[usize],
    mesh: &Mesh,
    axes: &[Axis],
    near: &[usize],
    shared: bool,
    watch: &Watch,
) -> (Vec<(Surface, Option<usize>)>, Option<Rejected>) {
    let free = fit_checked(kind, tris, mesh, shared, watch);
    let rejected = free.err();
    let mut fits: Vec<(Surface, Option<usize>)> = free.map(|f| (f.surface, None)).into_iter().collect();
    if kind.curved() {
        fits.extend(near.iter().filter_map(|&a| about(kind, tris, mesh, axes.get(a)?, watch).map(|f| (f, Some(a)))));
    }
    (fits, rejected)
}

/// A surface's outcome: taken, else whether it held the facets it was tried on.
fn outcome(taken: bool, held: bool) -> Outcome {
    if taken {
        Outcome::Taken
    } else if held {
        Outcome::Held
    } else {
        Outcome::Missed
    }
}

/// A region's own tolerance is this much past the farthest corner of the facets it was read on (see [`surfaces`]).
pub(crate) const WIDEN_MARGIN: f64 = 1.05;
/// A region's own tolerance is at most this many times the mesh's (see [`surfaces`]); the exploring holds a patch
/// within as much.
pub(crate) const SHORT_REACH: f64 = 2.5;

/// The facets [`surfaces`] fits in all, per facet of the mesh, before it stops fitting.
const WORK_PER_FACET: f64 = 8.0;

/// The regions as a painting, to look at and measure as one (the partition a solid built from them would have): each
/// region's facets, in their connected parts, a group on its surface; the facets no region kept, in their parts, groups
/// with no surface. Nothing is grown, joined or refined: the
/// regions' passes did that.
pub fn painted(mesh: &Mesh, regions: &[Region], watch: &Watch) -> Result<Painted, Error> {
    painted_traced(mesh, regions, watch, &Trace::off())
}

/// [`painted`], with a trace (the painting records nothing in it now: kept for the callers that pass one).
///
/// # Errors
/// Error::Cancelled once `watch` says so.
pub fn painted_traced(mesh: &Mesh, regions: &[Region], watch: &Watch, trace: &Trace) -> Result<Painted, Error> {
    let _ = trace;
    watch.check()?;
    watch.progress(Stage::Grouping, 0, 1);
    let p = parts_painted(mesh, regions, watch);
    // the groups' facets and each facet's group, in the ledger
    let painting = |p: &Painted| {
        watch.watched(&p.groups).map(|g| std::mem::size_of_val(g) + g.tris.len() * std::mem::size_of::<usize>()).sum::<usize>()
            + p.owner.len() * std::mem::size_of::<i64>()
    };
    watch.hold(Holder::Painting, painting(&p))?;
    watch.check()?;
    watch.progress(Stage::Grouping, 1, 1);
    Ok(p)
}

/// The regions' facets, each region's connected parts a group on its surface, the rest groups with no surface.
fn parts_painted(mesh: &Mesh, regions: &[Region], watch: &Watch) -> Painted {
    let mut groups: Vec<Group> = Vec::new();
    let mut owner = vec![-1i64; mesh.count];
    for v in watch.watched(regions) {
        for part in mesh.parts(&v.support, watch) {
            let max_deviation = worst_distance(&part, mesh, &v.surface, f64::INFINITY, watch);
            let fit = Fit {
                surface: v.surface,
                residual: max_deviation,
                score: f64::INFINITY,
                axis_cost: f64::INFINITY,
                start_only: false,
                rel_residual: f64::INFINITY,
            };
            let kind = Some(v.surface.kind());
            groups.push(Group {
                tol: Some(v.tol),
                id: groups.len(),
                tris: part,
                painted: kind,
                kind,
                fit: Some(fit),
                max_deviation,
                typed_by: "painted",
            });
        }
    }
    for g in watch.watched(&groups) {
        for &t in watch.watched(&g.tris) {
            owner[t] = g.id as i64;
        }
    }
    let left: Vec<usize> = watch.indices(mesh.count).filter(|&t| owner[t] < 0).collect();
    for part in mesh.parts(&left, watch) {
        for &t in watch.watched(&part) {
            owner[t] = groups.len() as i64;
        }
        groups.push(Group {
            tol: None,
            id: groups.len(),
            tris: part,
            painted: None,
            kind: None,
            fit: None,
            max_deviation: f64::NAN,
            typed_by: "painted: none",
        });
    }
    // the facets in no group (those no region kept are in groups with no surface)
    let unpainted = watch.watched(&owner).filter(|&&o| o < 0).count();
    Painted { groups, owner, fills: regions.len(), unpainted }
}

#[cfg(test)]
mod fill_tests {
    use super::{bend_score, compact_score, ratio_diff, size_score};

    #[test]
    fn compactness_scores_as_set() {
        let pi = std::f64::consts::PI;
        // a circle of radius 1: no penalty; twice a circle's perimeter: 0.98; three times: 0.98 squared
        assert!((compact_score(pi, 2.0 * pi) - 1.0).abs() < 1e-12);
        assert!((compact_score(pi, 4.0 * pi) - 0.98).abs() < 1e-12);
        assert!((compact_score(pi, 6.0 * pi) - 0.98 * 0.98).abs() < 1e-12);
        // a long strip: the floor
        assert_eq!(compact_score(1.0, 100.0), 0.9);
    }

    #[test]
    fn bends_score_as_set() {
        for (angle, want) in [(0.0, 1.0), (15.0, 0.65), (30.0, 0.3), (40.0, 0.2), (50.0, 0.1), (60.0, 0.0)] {
            assert!((bend_score(angle) - want).abs() < 1e-12, "{angle}: {} against {want}", bend_score(angle));
        }
    }

    #[test]
    fn ratios_differ_as_set() {
        assert!((ratio_diff(1.0, 1.1) - 0.1).abs() < 1e-12);
        assert!((ratio_diff(2.0, 1.0) - 1.0).abs() < 1e-12);
        assert_eq!(ratio_diff(0.0, 1.0), f64::INFINITY);
        assert_eq!(ratio_diff(0.0, 0.0), 0.0);
        // a sliver (other edges 0.05 and 1.95) beside a fat facet (1 and 1): the floor
        assert!((size_score(ratio_diff(ratio_diff(0.05, 1.95) + 1.0, ratio_diff(1.0, 1.0) + 1.0)) - 0.8).abs() < 1e-12);
        // one shape at two sizes (other edges 1 and 2, then 3 and 6): alike
        assert_eq!(size_score(ratio_diff(ratio_diff(1.0, 2.0) + 1.0, ratio_diff(3.0, 6.0) + 1.0)), 1.0);
    }

    #[test]
    fn sizes_score_as_set() {
        for (diff, want) in [(0.0, 1.0), (0.1, 0.95), (0.2, 0.9), (0.4, 0.8), (0.9, 0.8)] {
            assert!((size_score(diff) - want).abs() < 1e-12, "{diff}: {} against {want}", size_score(diff));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_curve_is_read_only_where_its_largest_arc_repeats() {
        // one arc wider than the rest: no step of the faceting
        assert!(!largest_repeats(&[2.0, 4.0, 2.0], &Watch::none()));
        // a step split by a vertex in two smaller arcs: the largest seen twice, and 1.5 within a quarter of it
        assert!(largest_repeats(&[2.0, 0.5, 1.5, 2.0], &Watch::none()));
        // a step split by a vertex all but on its end: the largest seen three times
        assert!(largest_repeats(&[2.0, 0.001, 2.0, 2.0], &Watch::none()));
        // a flat face under a wide arc between two narrow strips
        assert!(!largest_repeats(&[0.34, 10.91, 0.34], &Watch::none()));
        // one segment alone
        assert!(!largest_repeats(&[5.6], &Watch::none()));
        assert!(largest_repeats(&[45.0, 45.0], &Watch::none()));
    }

    /// Facets [207, 208, 566, 567, 1251, 1252] of a bracket's mesh: a flat quad between two narrow strips each bent by
    /// 11 degrees.
    #[rustfmt::skip]
    const FLAT_BETWEEN_STRIPS_A: [f64; 54] = [
        6.5, 20.87557029724121, 23.145143508911133, 6.5, 19.498403549194336, 24.192035675048828, 7.0740251541137695, 20.816701889038086, 23.047306060791016,
        7.0740251541137695, 20.816701889038086, 23.047306060791016, 6.5, 19.498403549194336, 24.192035675048828, 7.0740251541137695, 19.41988182067871, 24.109142303466797,
        6.5, 20.87557029724121, 23.145143508911133, 1.5, 20.87557029724121, 23.145143508911133, 6.5, 19.498403549194336, 24.192035675048828,
        1.5, 20.87557029724121, 23.145143508911133, 1.5, 19.498403549194336, 24.192035675048828, 6.5, 19.498403549194336, 24.192035675048828,
        0.9259748458862305, 20.816701889038086, 23.047306060791016, 0.9259748458862305, 19.41988182067871, 24.109142303466797, 1.5, 20.87557029724121, 23.145143508911133,
        1.5, 20.87557029724121, 23.145143508911133, 0.9259748458862305, 19.41988182067871, 24.109142303466797, 1.5, 19.498403549194336, 24.192035675048828,
    ];
    /// Facets [211, 212, 570, 571, 1255, 1256] of a bracket's mesh: a flat quad between two narrow strips each bent by
    /// 11 degrees.
    #[rustfmt::skip]
    const FLAT_BETWEEN_STRIPS_B: [f64; 54] = [
        6.5, 18.378488540649414, 25.5105037689209, 6.5, 17.568185806274414, 27.038894653320312, 7.0740251541137695, 18.283981323242188, 25.446426391601562,
        7.0740251541137695, 18.283981323242188, 25.446426391601562, 6.5, 17.568185806274414, 27.038894653320312, 7.0740251541137695, 17.462116241455078, 26.996633529663086,
        6.5, 18.378488540649414, 25.5105037689209, 1.5, 18.378488540649414, 25.5105037689209, 6.5, 17.568185806274414, 27.038894653320312,
        1.5, 18.378488540649414, 25.5105037689209, 1.5, 17.568185806274414, 27.038894653320312, 6.5, 17.568185806274414, 27.038894653320312,
        0.9259748458862305, 18.283981323242188, 25.446426391601562, 0.9259748458862305, 17.462116241455078, 26.996633529663086, 1.5, 18.378488540649414, 25.5105037689209,
        1.5, 18.378488540649414, 25.5105037689209, 0.9259748458862305, 17.462116241455078, 26.996633529663086, 1.5, 17.568185806274414, 27.038894653320312,
    ];
    /// Facets [221, 222, 580, 581, 1265, 1266] of a bracket's mesh: a flat quad between two narrow strips each bent by
    /// 11 degrees.
    #[rustfmt::skip]
    const FLAT_BETWEEN_STRIPS_C: [f64; 54] = [
        6.5, 17.931901931762695, 33.74726867675781, 6.5, 18.9027042388916, 35.1790885925293, 7.0740251541137695, 17.831024169921875, 33.800750732421875,
        7.0740251541137695, 17.831024169921875, 33.800750732421875, 6.5, 18.9027042388916, 35.1790885925293, 7.0740251541137695, 18.8156795501709, 35.25300979614258,
        6.5, 17.931901931762695, 33.74726867675781, 1.5, 17.931901931762695, 33.74726867675781, 6.5, 18.9027042388916, 35.1790885925293,
        1.5, 17.931901931762695, 33.74726867675781, 1.5, 18.9027042388916, 35.1790885925293, 6.5, 18.9027042388916, 35.1790885925293,
        0.9259748458862305, 17.831024169921875, 33.800750732421875, 0.9259748458862305, 18.8156795501709, 35.25300979614258, 1.5, 17.931901931762695, 33.74726867675781,
        1.5, 17.931901931762695, 33.74726867675781, 0.9259748458862305, 18.8156795501709, 35.25300979614258, 1.5, 18.9027042388916, 35.1790885925293,
    ];

    #[test]
    fn a_flat_quad_between_two_strips_is_no_cone() {
        for (k, patch) in [FLAT_BETWEEN_STRIPS_A, FLAT_BETWEEN_STRIPS_B, FLAT_BETWEEN_STRIPS_C].iter().enumerate() {
            let m = Mesh::new(patch.to_vec()).unwrap();
            let all: Vec<usize> = (0..m.count).collect();
            for kind in [Kind::Cylinder, Kind::Cone, Kind::Sphere, Kind::Torus] {
                // the middle quad's arc seen once: no faceting's step
                assert!(fit_region_as(kind, &all, &m, &Watch::none()).is_none(), "patch {k} read as a {kind:?}");
            }
        }
    }

    #[test]
    fn a_cone_through_facets_is_refused() {
        // a cone round z, apex at the origin, 45 degrees: facets between rings at heights 1 and 2, 8 round
        let ring = |h: f64, k: usize| {
            let a = (k as f64 * 45.0).to_radians();
            [h * a.cos(), h * a.sin(), h]
        };
        let mut p = Vec::new();
        for k in 0..8 {
            for q in [ring(1.0, k), ring(1.0, k + 1), ring(2.0, k + 1), ring(1.0, k), ring(2.0, k + 1), ring(2.0, k)] {
                p.extend(q);
            }
        }
        let m = Mesh::new(p).unwrap();
        let all: Vec<usize> = (0..m.count).collect();
        let own = Surface::Cone { axis: [0.0, 0.0, 1.0], apex: [0.0; 3], half_angle: 45f64.to_radians() };
        assert!(uncut(&own, &all, &m, &Watch::none()));
        // the same cone 0.01 higher: the facets' corners outside it, their middles inside
        let high = Surface::Cone { axis: [0.0, 0.0, 1.0], apex: [0.0, 0.0, 0.01], half_angle: 45f64.to_radians() };
        assert!(!uncut(&high, &all, &m, &Watch::none()));
    }

    #[test]
    fn exploring_follows_a_curve_of_uneven_strips_and_stops_at_a_tangent_plane() {
        // a cylinder of radius 10 round z, strips of uneven widths from 0 to 90 degrees, then a plane tangent to it
        let at = |deg: f64, z: f64| {
            let a = deg.to_radians();
            [10.0 * a.cos(), 10.0 * a.sin(), z]
        };
        let quad = |p: &mut Vec<f64>, a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3]| {
            for q in [a, b, c, a, c, d] {
                p.extend(q);
            }
        };
        let mut p = Vec::new();
        let angles = [0.0, 10.0, 25.0, 45.0, 57.0, 70.0, 90.0];
        for w in angles.windows(2) {
            quad(&mut p, at(w[0], 0.0), at(w[1], 0.0), at(w[1], 5.0), at(w[0], 5.0));
        }
        quad(&mut p, [0.0, 10.0, 0.0], [-15.0, 10.0, 0.0], [-15.0, 10.0, 5.0], [0.0, 10.0, 5.0]);
        let m = Mesh::new(p).unwrap();
        let w = Watch::none();
        let cylinder: Vec<usize> = (0..12).collect();
        // from the first two strips, every strip follows; the plane is a soft barrier
        let (mut grown, soft) = curve_follow(&[0, 1, 2, 3], &[], &m, &w);
        grown.sort_unstable();
        assert_eq!(grown, cylinder);
        assert!(soft.iter().all(|s| s.0 >= 12) && !soft.is_empty());
        // an edge of the curve: the far corner where the curve puts it
        let e =
            curve_edge(2, (0..m.count).find(|&u| u >= 4 && m.adjacency[2].iter().any(|e| e.neighbor == u)).unwrap(), &[0, 1, 2, 3], &m, &w).unwrap();
        assert!(e.follows && !e.flat, "{e:?}");
        assert!(norm(sub(e.expected_corner, e.far_corner)) < 1e-6, "{e:?}");
        assert!((e.expected - 0.1).abs() < 1e-6);
        // the curve read across the strips: round the axis, none along it
        let c = curve_at(5, &cylinder, &m, &w).unwrap();
        let [(k1, d1), (k2, _)] = c.principal();
        assert!((k1 - 0.1).abs() < 1e-6 && k2.abs() < 1e-6 && d1[2].abs() < 1e-9);
    }

    /// A closed cylinder of radius 10 round z, height 5: `around` quads, each split in half along a diagonal.
    fn split_cylinder(around: usize) -> Mesh {
        let at = |k: usize, z: f64| {
            let a = (k % around) as f64 * std::f64::consts::TAU / around as f64;
            [10.0 * a.cos(), 10.0 * a.sin(), z]
        };
        let mut p = Vec::new();
        for k in 0..around {
            let (a, b, c, d) = (at(k, 0.0), at(k + 1, 0.0), at(k + 1, 5.0), at(k, 5.0));
            for q in [a, b, c, a, c, d] {
                p.extend(q);
            }
        }
        Mesh::new(p).unwrap()
    }

    /// A quarter fillet of radius 10 round z (6 strips, facets 4 to 15) between two planes tangent to it (x from -20 to
    /// 0 at y = 10, facets 0 to 3; y from 0 to -20 at x = 10, facets 16 to 19), height 5, each quad split in half.
    fn fillet_between_planes() -> Mesh {
        let at = |deg: f64, z: f64| {
            let a = deg.to_radians();
            [10.0 * a.cos(), 10.0 * a.sin(), z]
        };
        let mut p = Vec::new();
        let mut quad = |a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3]| {
            for q in [a, b, c, a, c, d] {
                p.extend(q);
            }
        };
        for x0 in [-20.0, -10.0] {
            quad([x0, 10.0, 0.0], [x0, 10.0, 5.0], [x0 + 10.0, 10.0, 5.0], [x0 + 10.0, 10.0, 0.0]);
        }
        for k in 0..6 {
            let (a0, a1) = (90.0 - 15.0 * k as f64, 75.0 - 15.0 * k as f64);
            quad(at(a0, 0.0), at(a0, 5.0), at(a1, 5.0), at(a1, 0.0));
        }
        for y0 in [0.0, -10.0] {
            quad([10.0, y0, 0.0], [10.0, y0, 5.0], [10.0, y0 - 10.0, 5.0], [10.0, y0 - 10.0, 0.0]);
        }
        Mesh::new(p).unwrap()
    }

    #[test]
    fn exploring_takes_the_fillet_not_the_tangent_plane() {
        let m = fillet_between_planes();
        let owner = vec![usize::MAX; m.count];
        let fillet: Vec<usize> = (4..16).collect();
        // from the fillet's strip beside a plane (the plane's bend there the smaller), and from its middle
        for seed in [4, 8, 15] {
            let (s, mut tris) = explore(seed, &m, &owner, &[], &Barriers::none(), FaceTol::Chord, &Watch::none());
            tris.sort_unstable();
            assert_eq!(s.kind(), Kind::Cylinder, "from {seed}: {s:?} on {tris:?}");
            assert_eq!(tris, fillet, "from {seed}");
        }
    }

    #[test]
    fn a_rejected_level_falls_back_and_the_rest_is_seeded_again() {
        let m = fillet_between_planes();
        let w = Watch::none();
        // from a plane's facet: the plane is the checkpoint, the fillet past it rejected; the plane returned alone
        let (s, mut tris) = explore(0, &m, &vec![usize::MAX; m.count], &[], &Barriers::none(), FaceTol::Chord, &w);
        tris.sort_unstable();
        assert_eq!((s.kind(), tris), (Kind::Plane, vec![0, 1, 2, 3]));
        // the game: each facet left unpainted seeded in turn, so the fillet and the other plane are found from theirs
        let mut game = Game::playing(&m, Vec::new(), Barriers::none(), FaceTol::Chord);
        let order: Vec<usize> = (0..m.count).collect();
        let mut charge = w.charge("test");
        let mut work = 0;
        game.seed_unpainted(&m, &order, f64::INFINITY, &mut work, &mut charge, false, &w);
        let mut regions: Vec<(Kind, Vec<usize>)> = game
            .fill
            .regions
            .iter()
            .enumerate()
            .map(|(i, v)| (v.surface.kind(), (0..m.count).filter(|&f| game.fill.owner[f] == i).collect::<Vec<_>>()))
            .filter(|r| !r.1.is_empty())
            .collect();
        regions.sort_by_key(|r| r.1[0]);
        assert_eq!(regions, vec![(Kind::Plane, (0..4).collect()), (Kind::Cylinder, (4..16).collect()), (Kind::Plane, (16..20).collect())],);
    }

    #[test]
    fn a_crease_stops_the_curve() {
        // four strips of a cylinder of radius 10 round z (15 degrees each, facets 0 to 7), then past a 60 degree crease
        // at its last edge a flat strip (facets 8 and 9), each quad split in half
        let at = |deg: f64, z: f64| {
            let a = deg.to_radians();
            [10.0 * a.cos(), 10.0 * a.sin(), z]
        };
        let mut p = Vec::new();
        let mut quad = |a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3]| {
            for q in [a, b, c, a, c, d] {
                p.extend(q);
            }
        };
        for k in 0..4 {
            let (a0, a1) = (15.0 * k as f64, 15.0 * (k + 1) as f64);
            quad(at(a0, 0.0), at(a1, 0.0), at(a1, 5.0), at(a0, 5.0));
        }
        // the last strip's chord (from 45 to 60 degrees: towards 142.5 degrees), turned 60 degrees further: on 10 mm
        let (e0, e1) = (at(60.0, 0.0), at(60.0, 5.0));
        let d = (142.5f64 + 60.0).to_radians();
        let off = [10.0 * d.cos(), 10.0 * d.sin(), 0.0];
        quad(e0, add(e0, off), add(e1, off), e1);
        let m = Mesh::new(p).unwrap();
        let bend = m.adjacency[7].iter().chain(&m.adjacency[6]).find(|e| e.neighbor >= 8).map(|e| e.angle).unwrap();
        assert!(bend > BEND_MAX, "the crease bends {bend}");
        let all: Vec<usize> = (0..m.count).collect();
        let w = Watch::none();
        // on the cylinder, its curve round the axis; on the flat strip past the crease, none: not the cylinder's
        let k = 0.1;
        let round = curve_at(2, &all, &m, &w).unwrap().principal()[0].0.abs();
        assert!((round - k).abs() < 0.2 * k, "on the cylinder {round}, not {k}");
        let past = curve_at(8, &all, &m, &w).unwrap().principal()[0].0.abs();
        assert!(past < 1e-6, "past the crease {past}");
        // exploring from the cylinder never crosses it
        let (_, tris) = explore(2, &m, &vec![usize::MAX; m.count], &[], &Barriers::none(), FaceTol::Chord, &w);
        assert!(!tris.contains(&8) && !tris.contains(&9), "{tris:?}");
    }

    #[test]
    fn a_hinge_is_read_across_corners_a_rounding_apart() {
        // two facets bending along the z axis, the second's corners on the edge off the first's by a rounding (as the
        // cosine of 90 degrees is 6e-17, not 0)
        let eps = 6.123e-16;
        let p = vec![-10.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 5.0, eps, 0.0, 5.0, eps, 0.0, 0.0, 7.0, -7.0, 2.5];
        let m = Mesh::new(p).unwrap();
        let e = m.adjacency[0].iter().find(|e| e.neighbor == 1).expect("welded neighbours");
        let h = hinge(0, 1, e.angle, &m).expect("a hinge across the welded edge");
        assert!(h.near > 9.9 && h.far > 6.9);
    }

    #[test]
    fn a_walk_round_a_cylinder_of_split_quads() {
        let m = split_cylinder(30);
        let w = Watch::none();
        let all: Vec<usize> = (0..m.count).collect();
        // from one facet: its quad's other half follows (flat), the next strips are soft barriers (a plane so far)
        let (grown, soft) = curve_follow(&[0], &[], &m, &w);
        eprintln!("from facet 0: {:?}, soft {:?}", grown, soft);
        let mut g = grown.clone();
        g.sort_unstable();
        assert_eq!(g, vec![0, 1]);
        assert_eq!(soft.len(), 2, "{soft:?}");
        // the border: two soft barriers, none following
        let border = curve_border(&grown, &[], &m, &w);
        eprintln!("border: {border:?}");
        assert!(border.iter().all(|b| !b.3) && border.len() == 2);
        // exploring's next level: the nearest crossed, then the curve followed all the way round
        let next = border.iter().min_by(|a, b| a.2.total_cmp(&b.2)).unwrap();
        let mut region = grown.clone();
        region.push(next.0);
        let (grown, soft) = curve_follow(&region, &[], &m, &w);
        let mut g = grown.clone();
        g.sort_unstable();
        eprintln!("after one crossing: {} facets, soft {:?}", g.len(), soft);
        assert_eq!(g, all);
        assert!(soft.is_empty());
        // by hand: edge after edge round the cylinder, each read as exploring reads it
        let mut region = vec![0usize, 1];
        let mut steps = 0;
        while region.len() < m.count && steps < 200 {
            steps += 1;
            let Some((f, u)) = region.iter().find_map(|&f| m.adjacency[f].iter().map(|e| e.neighbor).find(|u| !region.contains(u)).map(|u| (f, u)))
            else {
                break;
            };
            let e = curve_edge(f, u, &region, &m, &w).unwrap();
            eprintln!(
                "{f:>2} -> {u:>2}: flat {} follows {} bend {:.3}° k {:?} expected {:.5} off {:.2e}",
                e.flat,
                e.follows,
                e.bend.to_degrees(),
                e.curvature,
                e.expected,
                e.off
            );
            // once a bend is in the region, every strip follows
            if region.len() > 2 {
                assert!(e.follows, "{f} -> {u}: {e:?}");
                assert!((e.expected - 0.1).abs() < 1e-6 || e.flat);
            }
            region.push(u);
        }
        assert_eq!(region.len(), m.count);
    }

    #[test]
    fn a_sphere_is_read_by_its_flat_pieces() {
        // a unit sphere's points at (longitude, latitude) in degrees
        let at = |lo: f64, la: f64| {
            let (lo, la) = (lo.to_radians(), la.to_radians());
            [la.cos() * lo.cos(), la.cos() * lo.sin(), la.sin()]
        };
        // quads between longitudes `los` and latitudes 0 and 10, each two facets on one plane
        let band = |los: &[f64]| -> Mesh {
            let mut p = Vec::new();
            for w in los.windows(2) {
                let (a, b, c, d) = (at(w[0], 0.0), at(w[1], 0.0), at(w[1], 10.0), at(w[0], 10.0));
                for q in [a, b, c, a, c, d] {
                    p.extend(q);
                }
            }
            Mesh::new(p).unwrap()
        };
        let sphere = Surface::Sphere { center: [0.0; 3], radius: 1.0 };
        let all = |m: &Mesh| (0..m.count).collect::<Vec<_>>();
        // even pieces: the faceting's step seen on each
        let even = band(&[0.0, 10.0, 20.0, 30.0]);
        assert_eq!(flat_arcs(&all(&even), &even, [0.0; 3], &Watch::none()).len(), 3);
        assert!(arcs_seen(&sphere, &all(&even), &even, &Watch::none()));
        // one wide piece between two narrow ones: no step of a faceting
        let wide = band(&[0.0, 2.0, 32.0, 34.0]);
        assert!(!arcs_seen(&sphere, &all(&wide), &wide, &Watch::none()));
    }

    /// A unit cube's 12 triangles.
    fn cube() -> Mesh {
        let v = |i: usize| [(i & 1) as f64, ((i >> 1) & 1) as f64, ((i >> 2) & 1) as f64];
        let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
        let mut pos = Vec::new();
        for q in quads {
            for tri in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
                for i in tri {
                    pos.extend(v(i));
                }
            }
        }
        Mesh::new(pos).unwrap()
    }

    #[test]
    fn a_cube_paints_as_six_planes() {
        let mesh = cube();
        let regions = surfaces(&mesh, &Watch::none()).unwrap();
        assert_eq!(regions.len(), 6);
        assert!(regions.iter().all(|v| v.surface.kind() == Kind::Plane && v.support.len() == 2));
        let p = painted(&mesh, &regions, &Watch::none()).unwrap();
        assert_eq!(p.groups.len(), 6);
        assert!(p.owner.iter().all(|&o| o >= 0));
    }
}
