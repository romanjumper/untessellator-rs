//! The painter: the surfaces the facets lie on, read from the facets alone, as regions ([`Region`]), and the painting
//! made of them ([`painted`]).
//!
//! First the planes among the facets (plane detection), each a region. Then the game ([`Game`]): each facet no region
//! holds yet, the largest first, seeds a region by exploring (grown along the curve its facets show, each kind fitted
//! as it doubles, the simplest kind holding it at the last size any did); the regions fill from their seeds, fitted
//! again as they double; then each region overfills, its neighbours merged whole where one fit holds both, facets
//! claimed past it where they fit it better or make the two more compact. The painting: each region's connected
//! parts a group ([`Group`]) on its surface, the facets no region kept groups with none.

use super::cloud::{CLOUD_SMALL, Cloud};
use super::fit::{Fit, Rejected, fit_region_why};
use super::geom::*;
use super::measurements::{
    FaceTol, corner_dist, face_distance, grown_outline, holds_all_faces, holds_face, lies_along, outline_ratio, owners_perimeter, shared_edge,
    shrunk_outline, worst_distance,
};
use super::mesh::{Mesh, exact_key};
use super::steps::{CloudChange, Event, Given, Refused};
use super::surface::{Kind, Surface};
use super::watch::{Error, Holder, Stage, Watch};
use std::collections::{HashMap, HashSet};

/// A painted region: its surface, the facets it holds (sorted), the tolerance (model units) it holds them within, and
/// whether it is kept as it was taken (a plane the plane detection found: no pass fits it again).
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
/// Exploring walks across edges bending up to this (degrees); more is a hard stop, a crease between two surfaces
/// (exploring never crosses it), so a walk past one begins afresh from another seed. A surface's faceting steps by less (a quarter turn in three chords or more).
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
/// least the mesh's tolerance and at most SHORT_REACH times it.
///
/// # Errors
/// Error::Cancelled once `watch` says so.
pub fn surfaces(mesh: &Mesh, watch: &Watch) -> Result<Vec<Region>, Error> {
    Ok(surfaces_within(mesh, watch, WORK_PER_FACET, &Settings::default())?.0)
}

/// How the regions are read ([`surfaces_set`]).
#[derive(Clone, Copy, Debug)]
pub struct Settings {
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
        Settings { passes: PASSES, face_tol: None, face_floor: None, tol_rounds: TRIAL_ROUNDS, planes: true }
    }
}

/// [`surfaces`], read as `settings` says.
///
/// # Errors
/// Error::Cancelled once `watch` says so.
pub fn surfaces_set(mesh: &Mesh, watch: &Watch, settings: &Settings) -> Result<Vec<Region>, Error> {
    Ok(surfaces_within(mesh, watch, WORK_PER_FACET, settings)?.0)
}

/// How curved the surface is at facet `t`, looking two facets out every way: of each facet `w` reached across two
/// edges bending at most BEND_MAX (through `u`), the angle between its normal and `t`'s over the path walked between
/// their centroids (t to u to w: the arc the turn spreads over, not the chord, short where facets fan about a vertex),
/// the largest whose angle stays under BEND_MAX (a sharp edge between them is no curvature); 0: none reached. Each
/// facet's normal is known only to its corners' rounding over its height, so as much of the angle is no curvature (a
/// sliver's normal none at all).
fn seed_curvature(t: usize, mesh: &Mesh) -> f64 {
    // the corners' rounding (single precision, as STL and OpenCTM keep them, of the part's size): not the painting's
    // tolerance, which is how far the facets may lie off their surface, not how far their normals are off
    let eps = f64::from(f32::EPSILON) * mesh.diagonal;
    // the angle a facet's normal may be off by: the rounding over its height (twice its area over its longest edge)
    let unsure = |f: usize| {
        let longest = (0..3).map(|k| norm(sub(mesh.corner(f, (k + 1) % 3), mesh.corner(f, k)))).fold(0.0, f64::max);
        let height = 2.0 * mesh.areas[f] / longest.max(f64::MIN_POSITIVE);
        (eps / height.max(f64::MIN_POSITIVE)).min(std::f64::consts::PI).to_degrees()
    };
    let (c, n, off) = (mesh.centroids[t], mesh.normals[t], unsure(t));
    let mut best = 0.0f64;
    for e in &mesh.adjacency[t] {
        let u = e.neighbor;
        if e.angle > BEND_MAX || mesh.degenerate[u] {
            continue;
        }
        let first = norm(sub(mesh.centroids[u], c));
        for f in &mesh.adjacency[u] {
            let w = f.neighbor;
            if w == t || f.angle > BEND_MAX || mesh.degenerate[w] {
                continue;
            }
            let turn = dot(n, mesh.normals[w]).clamp(-1.0, 1.0).acos().to_degrees();
            let path = first + norm(sub(mesh.centroids[w], mesh.centroids[u]));
            if turn < BEND_MAX && path > 0.0 {
                best = best.max((turn - off - unsure(w)).max(0.0) / path);
            }
        }
    }
    best
}

/// [`surfaces`] with at most `work_per_facet` x the mesh's facets fitted in all (each fit counts its facets); past it,
/// each facet left takes its own plane, no fit tried, so a mesh that no surface holds still ends soon. Returns the
/// regions and the work done, per facet. Every surface fitted is recorded in `trace`. Read as `settings` says.
///
/// # Errors
/// Error::Cancelled once `watch` says so.
pub fn surfaces_within(mesh: &Mesh, watch: &Watch, work_per_facet: f64, settings: &Settings) -> Result<(Vec<Region>, f64), Error> {
    let (passes, face_tol) = (settings.passes, settings.face_tol());
    watch.hold(Holder::Mesh, mesh.bytes())?;
    let budget = work_per_facet * mesh.count as f64;
    let mut order: Vec<usize> = watch.indices(mesh.count).filter(|&t| !mesh.degenerate[t]).collect();
    // the most curved facet first (seed_curvature), then the largest
    let bent: Vec<f64> = watch.indices(mesh.count).map(|t| seed_curvature(t, mesh)).collect();
    let mut charged = watch.charge("the seeds' curvature");
    // past the quota the watch has stopped: its check says why
    charged.set(bent.len() * std::mem::size_of::<f64>());
    watch.check()?;
    order.sort_by(|&a, &b| bent[b].total_cmp(&bent[a]).then(mesh.areas[b].total_cmp(&mesh.areas[a])).then(a.cmp(&b)));
    let mut taken = Taken { mesh, held: vec![false; mesh.count], regions: Vec::new(), seeds: Vec::new(), regions_held: 0, work: 0, plane_tol: None };
    // 4.1 The planes among the facets (PD)
    drop(bent);
    drop(charged);
    take_planes(&mut taken, settings, watch)?;
    watch.check()?;
    // 4.2 The game: the planes fill first; then each facet no region has seeds a region by exploring (pass 1); then
    // the passes overfill, merge and claim (4.2.<pass>)
    let step = watch.begin("4.2", "the game");
    let Taken { regions, seeds, held, mut work, plane_tol, .. } = taken;
    drop(held);
    let mut game = Game::playing(mesh, face_tol);
    game.fill.plane_tol = plane_tol.unwrap_or_else(|| mesh.exact());
    watch.record_coarse(|| Event::FillBegun);
    for (v, seed) in watch.watched(regions.into_iter().zip(&seeds)) {
        game.fill.add(v, seed, seed.len(), mesh, watch);
    }
    drop(seeds);
    work += game.play(mesh, &order, budget - work as f64, passes, watch);
    watch.check()?;
    step.done(|| format!("{} regions", game.fill.regions.len()));
    // 4.3 The borders onto the surfaces' intersections
    let step = watch.begin("4.3", "the borders");
    let moved = settle_borders(&mut game.fill, mesh, watch);
    watch.check()?;
    step.done(|| format!("{moved} facets moved onto the surface beside them"));
    let mut regions: Vec<Region> = watch.watched(game.fill.into_regions(mesh, watch)).filter(|v| !v.support.is_empty()).collect();
    watch.check()?;
    watch.progress(Stage::Painting, order.len(), order.len());
    regions.sort_by(by_size);
    Ok((regions, work as f64 / mesh.count.max(1) as f64))
}

/// The most rounds [`settle_borders`] makes: each moves the facets beside those the last one moved.
const BORDER_ROUNDS: usize = 16;

/// THE BORDERS. Where two regions meet, the true edge is where their surfaces intersect: a facet on the border that
/// its own surface does not hold within the mesh's tolerance (a region's own may be wider), and that a neighbouring
/// region's surface holds within it (holds_face: corners, midpoints, facing), lies on the far side of the
/// intersection: it goes to that region (of several, the one it lies closest to), where its own surface no longer
/// holds it within its region's tolerance, or where the two outlines get more compact (Fill::compacts). Round by round, from the facets
/// beside those moved, until none moves (at most BORDER_ROUNDS). A facet moves only onto a surface holding it within
/// the mesh's tolerance, from one that does not, so it never moves back. The surfaces are not fitted again: each
/// region keeps the facets its surface held, and gains facets its surface holds closer than their own did. Returns how
/// many facets moved.
fn settle_borders(fill: &mut Fill, mesh: &Mesh, watch: &Watch) -> usize {
    let (exact, face_tol) = (mesh.exact(), fill.face_tol);
    let mut held = watch.charge("the borders: the facets to judge");
    // the facets to judge: at first every facet beside another region
    let owner_of = |fill: &Fill, t: usize| fill.owner.get(t).copied().unwrap_or(usize::MAX);
    let mut judge: Vec<usize> = watch
        .indices(mesh.count)
        .filter(|&t| {
            let o = owner_of(fill, t);
            o != usize::MAX && mesh.adjacency[t].iter().any(|e| owner_of(fill, e.neighbor) != o && owner_of(fill, e.neighbor) != usize::MAX)
        })
        .collect();
    let mut moved = 0;
    for _ in 0..BORDER_ROUNDS {
        if judge.is_empty() || held.set(super::watch::vec_bytes(&judge)) {
            break;
        }
        phase(watch, "the borders: a round, on the facets beside those moved (at first every facet on a border)", true);
        let mut next = Vec::new();
        for &t in watch.watched(&judge) {
            let a = owner_of(fill, t);
            let Some(va) = fill.regions.get(a) else { continue };
            if mesh.degenerate[t] || corner_dist(t, mesh, &va.surface) <= exact {
                continue;
            }
            let t0 = watch.step_clock();
            // the neighbouring region whose surface holds it within the mesh's tolerance, closest
            let mut best: Option<(f64, usize)> = None;
            for e in &mesh.adjacency[t] {
                let b = owner_of(fill, e.neighbor);
                if b == a || b == usize::MAX || best.is_some_and(|(_, q)| q == b) {
                    continue;
                }
                let Some(vb) = fill.regions.get(b) else { continue };
                if !holds_face(t, mesh, &vb.surface, exact, face_tol) {
                    continue;
                }
                let d = corner_dist(t, mesh, &vb.surface);
                if best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, b));
                }
            }
            let tried = |other: Option<usize>, ok: bool, why: &'static str| {
                watch.record_step(|| Event::Tried {
                    what: "a border facet moved",
                    region: a,
                    other,
                    ok,
                    why,
                    count: 1,
                    took: (watch.step_clock() - t0).max(0.0),
                });
            };
            let Some((_, b)) = best else {
                tried(None, false, "off its own surface past the mesh's tolerance; no neighbouring surface holds it within it");
                continue;
            };
            // held by its own surface within its region's own tolerance: moved only where the two outlines get more
            // compact (the outline outranks a deviation within tolerance), else the moves zigzag along the border
            let misfit = !holds_face(t, mesh, &va.surface, va.tol, face_tol);
            if !misfit && !fill.compacts(t, b, a, mesh) {
                tried(
                    Some(b),
                    false,
                    "the neighbour's surface holds it within the mesh's tolerance, its own within its region's: the outlines no more compact",
                );
                continue;
            }
            tried(
                Some(b),
                true,
                if misfit {
                    "its own surface no longer holds it within its region's tolerance, the neighbour's within the mesh's"
                } else {
                    "the neighbour's surface holds it within the mesh's tolerance, its own within its region's: the outlines more compact"
                },
            );
            // each facet moves once at most: the surface it goes to holds it within the mesh's tolerance
            fill.claim_as(t, b, Given::Bordered, mesh, watch);
            moved += 1;
            next.extend(mesh.adjacency[t].iter().map(|e| e.neighbor).filter(|&n| owner_of(fill, n) != usize::MAX));
        }
        next.sort_unstable();
        next.dedup();
        judge = next;
        phase(watch, "the borders: a round, on the facets beside those moved (at first every facet on a border)", false);
    }
    moved
}

/// The regions taken before the game ([`surfaces_within`]): each with the facets it holds and its seed
/// (the facets its fill starts from, Game::play), the facets held, and the fits' work so far.
struct Taken<'m> {
    mesh: &'m Mesh,
    held: Vec<bool>,
    regions: Vec<Region>,
    seeds: Vec<Vec<usize>>,
    /// The regions' bytes so far, in the ledger as each region is taken.
    regions_held: usize,
    work: usize,
    /// The planes' tolerance plane detection reads (take_planes): what exploring holds a plane within.
    plane_tol: Option<f64>,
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

/// 4.1 The planes among the facets (plane detection: plane_detection::planes), each a plane
/// region on its facets, found by the diagonal's tolerance (PREFLIGHT_DEV x the diagonal, whatever the tolerance game
/// set), its tolerance a little over their farthest corner, within it and SHORT_REACH x it; dropped when they cover less than
/// PLANES_MIN_COVER of those facets (too little of the mesh to start from). Off (Settings::planes): none.
fn take_planes(taken: &mut Taken, settings: &Settings, watch: &Watch) -> Result<(), Error> {
    use super::plane_detection::{Settings as Detection, planes};
    let step = watch.begin("4.1", "planes (PD)");
    if !settings.planes {
        step.done(|| "off".to_string());
        return Ok(());
    }
    let mesh = taken.mesh;
    // a plane by the diagonal's tolerance (PREFLIGHT_DEV x the diagonal), not the tolerance game's: a flat face's
    // facets lie on it to the mesh's rounding however coarse its curves are, which the game widens for
    let tol = super::measurements::PREFLIGHT_DEV * mesh.diagonal;
    let reach = SHORT_REACH * tol;
    let free: Vec<usize> = watch.indices(mesh.count).filter(|&t| !taken.held[t] && !mesh.degenerate[t]).collect();
    let flat = planes(mesh, &free, &Detection { reach: Some(reach), ..Detection::default() }, watch)?;
    let covered: usize = watch.watched(&flat).map(|p| p.facets.len()).sum();
    // the planes' tolerance exploring holds a plane within: PLANE_TOL_TIMES x the farthest corner off the largest
    // plane found (by its facets' area), at least the diagonal's tolerance (an exact plane, as an axis-aligned one's
    // corners are, tells nothing of how far the mesh's other flat faces stray); none found, the point tolerance
    let area = |p: &super::plane_detection::Plane| watch.watched(&p.facets).filter_map(|&u| mesh.areas.get(u)).sum::<f64>();
    let largest = watch.watched(&flat).max_by(|a, b| area(a).total_cmp(&area(b)));
    taken.plane_tol = largest.map(|p| {
        let s = Surface::Plane { origin: p.point, normal: p.normal };
        let far = watch.watched(&p.facets).map(|&u| corner_dist(u, mesh, &s)).fold(0.0, f64::max);
        (PLANE_TOL_TIMES * far).max(tol)
    });
    let dropped = (covered as f64) < PLANES_MIN_COVER * free.len() as f64;
    let count = flat.len();
    for p in watch.watched(flat).filter(|_| !dropped) {
        let mut support = p.facets;
        support.sort_unstable();
        let surface = Surface::Plane { origin: p.point, normal: p.normal };
        let far = watch.watched(&support).map(|&u| corner_dist(u, mesh, &surface)).fold(0.0, f64::max);
        taken.seeds.push(support.clone());
        taken.take(surface, support, (WIDEN_MARGIN * far).clamp(tol, reach), true, watch)?;
    }
    let told = taken.plane_tol.map_or_else(|| "none".to_string(), |p| format!("{p:.3e}"));
    step.done(|| {
        format!(
            "{count} planes covering {covered} of {} facets{}; planes' tolerance {told}",
            free.len(),
            if dropped { "; too few: dropped" } else { "" }
        )
    });
    Ok(())
}

/// The planes' tolerance exploring holds a plane within: this many times the largest detected plane's farthest corner
/// (take_planes).
pub const PLANE_TOL_TIMES: f64 = 5.0;

/// The share of the facets the planes must cover to be taken (take_planes).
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
        let (surface, seed) = explore(t, mesh, &free, face, watch);
        for &f in &ring {
            free[f] = 0;
        }
        drop(free);
        grow_held(&seed, mesh, &surface, mesh.exact(), face, watch)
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
    /// The tolerance exploring holds a plane within (take_planes: the planes plane detection finds; none, the mesh's).
    plane_tol: f64,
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
            plane_tol: mesh.exact(),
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
    /// border; its cloud built on its facets. Returns its number.
    fn add(&mut self, v: Region, seed: &[usize], fitted_on: usize, mesh: &Mesh, watch: &Watch) -> usize {
        let i = self.add_still(v, seed, fitted_on, None, mesh, watch);
        // in the order they were taken
        let mine = self.members.get(i).cloned().unwrap_or_default();
        for &t in watch.watched(&mine) {
            self.reach(t, mesh, watch);
        }
        i
    }

    /// [`Fill::add`] without its border: the region is not grown by the fill (none of the facets beside it queued). Its
    /// cloud `cloud` (exploring's, grown over the facets it explored), else one built on its facets.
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
    fn merge(&mut self, j: usize, i: usize, surface: Option<Surface>, theirs: &[usize], mesh: &Mesh, watch: &Watch) {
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
                self.reach(t, mesh, watch);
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
            self.refit(i, "a merge doubled its facets since its last fit", mesh, watch);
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
    fn settle(&mut self, mesh: &Mesh, watch: &Watch) {
        for i in std::mem::take(&mut self.unsettled) {
            if watch.stopped() {
                return;
            }
            self.refit(i, "it gained or lost facets to claims", mesh, watch);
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
    fn refit(&mut self, i: usize, why: &'static str, mesh: &Mesh, watch: &Watch) {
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
                self.reach(t, mesh, watch);
            }
        }
    }

    /// The facets beside facet `t` (its region's) that its region's surface holds, onto the border.
    fn reach(&mut self, t: usize, mesh: &Mesh, watch: &Watch) {
        let Some(&i) = self.owner.get(t) else { return };
        let Some(v) = self.regions.get(i) else { return };
        let Some(&outline) = self.outline.get(i) else { return };
        let curved = v.surface.kind().curved();
        for e in &mesh.adjacency[t] {
            let u = e.neighbor;
            // the tests in order, the first failing one the reason (recorded: steps.rs)
            let why = match self.owner.get(u).copied() {
                None => Some(Refused::Taken(usize::MAX)),
                Some(o) if o != usize::MAX => Some(Refused::Taken(o)),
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
    fn claim(&mut self, u: usize, i: usize, mesh: &Mesh, watch: &Watch) {
        self.claim_as(u, i, Given::Claimed, mesh, watch);
    }

    /// [`Fill::claim`], told as `how`.
    fn claim_as(&mut self, u: usize, i: usize, how: Given, mesh: &Mesh, watch: &Watch) {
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
        watch.record_step(|| Event::Given { region: i, facet: u, was: (was != usize::MAX).then_some(was), how });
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
        self.reach(u, mesh, watch);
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
    fn step(&mut self, mesh: &Mesh, watch: &Watch) -> Option<(usize, usize)> {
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
            self.reach(u, mesh, watch);
            if self.refits && self.count.get(i).zip(self.fitted_at.get(i)).is_some_and(|(&c, &f)| c >= 2 * f) {
                self.refit(i, "growing, its facets doubled since its last fit", mesh, watch);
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
    /// Whether facet `u` going from region `j` to region `i` makes the two more compact: the sum of their perimeters
    /// over their areas (outline_ratio) goes down.
    fn compacts(&self, u: usize, i: usize, j: usize, mesh: &Mesh) -> bool {
        let (Some(&oi), Some(&oj)) = (self.outline.get(i), self.outline.get(j)) else { return false };
        let ni = grown_outline(oi, u, mesh, |n| self.owner.get(n) == Some(&i));
        let nj = shrunk_outline(oj, u, mesh, |n| self.owner.get(n) == Some(&j));
        outline_ratio(ni) + outline_ratio(nj) < outline_ratio(oi) + outline_ratio(oj)
    }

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

/// THE GAME: the regions' seeding, fill and reclaiming passes ([`Game::play`]): each facet no region has seeds a region
/// by exploring
/// ([`Game::seed`]), the regions fill one facet at a time ([`Game::step_watched`]), and each region overfills in turn
/// ([`Game::overfill`]).
struct Game {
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
    /// A game on `mesh`, facets' edges' midpoints within what `face_tol` allows of their surface
    /// (measurements::lies_along).
    fn playing(mesh: &Mesh, face_tol: FaceTol) -> Game {
        Game {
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

    /// A region seeded at facet `t` (one no region has), found by exploring ([`explore_cloud`]): the facets explored
    /// and the cloud grown over them, on the surface exploring picked, its tolerance a little over their farthest corner
    /// (at most SHORT_REACH x the mesh's). Exploring is its growth: the fill does not grow it (Fill::add_still), the
    /// claims and merges change it after. Returns its number, None when `t` is taken.
    fn seed(&mut self, mesh: &Mesh, t: usize, watch: &Watch) -> Option<usize> {
        if self.fill.owner.get(t) != Some(&usize::MAX) || mesh.degenerate.get(t) != Some(&false) {
            return None;
        }
        let (surface, seed, cloud) = explore_cloud(t, mesh, &self.fill.owner, self.fill.face_tol, self.fill.plane_tol, watch);
        // a plane's tolerance the planes' (Fill::plane_tol), any other kind's the mesh's
        let tol = if surface.kind() == Kind::Plane { self.fill.plane_tol } else { mesh.exact() };
        self.explored = seed.len();
        let far = watch.watched(&seed).map(|&u| corner_dist(u, mesh, &surface)).fold(0.0, f64::max);
        let start = (WIDEN_MARGIN * far).clamp(tol, SHORT_REACH * tol);
        // the surface as explored, not fitted again: refitted as claims and merges change its facets
        let v = Region { surface, support: Vec::new(), tol: start, kept: false, cloud: Vec::new() };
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
            self.fill.claim(u, i, mesh, watch);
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
            self.fill.settle(mesh, watch);
        }
        self.fill.step(mesh, watch)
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
        // 4.2.1 the first pass (the fill, exploring each facet left)
        let step = watch.begin("4.2.1", "pass 1: the fill, exploring");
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
            // 4.2.<pass> a pass reclaiming
            let step = watch.begin(format!("4.2.{pass}"), "pass: reclaiming");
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
                            "  explored from facet {t}: typed {} on {explored} facets, its tolerance {:.2}x the mesh's: the region",
                            v.surface.kind().name(),
                            v.tol / mesh.exact().max(f64::MIN_POSITIVE)
                        )
                    });
                }
            } else {
                let tol = mesh.exact();
                let surface = Surface::Plane { origin: mesh.centroids[t], normal: mesh.normals[t] };
                let v = Region { surface, support: Vec::new(), tol, kept: false, cloud: Vec::new() };
                self.fill.add(v, &[t], 1, mesh, watch);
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
                (super::measurements::surface_plausible(&fit.surface, mesh)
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
                    self.fill.reach(e.neighbor, mesh, watch);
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
            if !super::measurements::surface_plausible(&fit.surface, mesh) {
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
                    self.fill.merge(j, i, None, &theirs, mesh, watch);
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
                self.fill.merge(j, i, Some(surface), &theirs, mesh, watch);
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
        self.fill.compacts(u, i, j, mesh)
    }

    /// The overfill of facet `t`'s region: first each group beside it merged whole where one fit holds both within the
    /// tolerance ([`Game::merge_neighbours`]); then OVERFILL_RINGS rings of facets past where it stopped, every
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
/// Exploring's soft barrier: a step (each of two facets' centres off the other's plane, the larger) more than this
/// times the walk's average step so far.
const EXPLORE_STEP_JUMP: f64 = 1.2;
/// Exploring's other soft barrier: two facets side by side less alike than this (similarity::score), a change in
/// the faceting, as where one face's mesh meets another's.
const EXPLORE_ALIKE: f64 = 0.7;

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

/// EXPLORING. From facet `t`, a region grown with no surface yet, the neighbour of the least step first: between a
/// facet and its neighbour, how far each one's centre lies off the other's plane, the larger of the two (as small
/// across an edge of one surface's faceting, a surface curving smoothly, as along it). The seed's neighbour of the
/// least step joins unchecked, its step the walk's first average; a step more than EXPLORE_STEP_JUMP times the walk's
/// average so far (never less than the mesh's tolerance) is a soft barrier, and so is a neighbour less alike than
/// EXPLORE_ALIKE (similarity::score), whatever its step. Across no edge bending more than
/// BEND_MAX, onto facets no region has (`owner`). By levels: each grown until only soft barriers are left; at its end
/// the region fitted (each kind in one run on its cloud mipmap: Grown, fit_grown), from two facets (every kind; a
/// plane only on fewer than CURVED_SEED, too few for a curved kind): the simplest kind holding all of it within
/// SHORT_REACH times the tolerance the result so far (promoted); a result grown guided by its surface (every open
/// neighbour of the border it holds joins, until none does), standing at that size (the checkpoint), and the walk
/// carried on from the facets joined; when nothing more joins, the next level the soft barrier crossed that the last
/// result holds, else the one of the least step; none holding it, back to the last result (reverted), and it stops
/// (on fewer than CURVED_SEED, it grows on). The pick: the last result, on the facets it was fitted on; none, a plane
/// on fewer facets, down to the facet's own. Returns the surface and the facets it was picked on.
fn explore(t: usize, mesh: &Mesh, owner: &[usize], face_tol: FaceTol, watch: &Watch) -> (Surface, Vec<usize>) {
    let (surface, seed, _) = explore_cloud(t, mesh, owner, face_tol, mesh.exact(), watch);
    (surface, seed)
}

/// [`explore`], with the largest of its clouds (EXPLORE_CLOUDS) as it stood at the result picked, grown with the
/// region: a region seeded with the result starts with it (Fill::add_still), not built again on the facets. Empty
/// when the pick is not a result of exploring's (a plane on fewer facets).
fn explore_cloud(t: usize, mesh: &Mesh, owner: &[usize], face_tol: FaceTol, plane_tol: f64, watch: &Watch) -> (Surface, Vec<usize>, Cloud) {
    // the walk's own scale (the step barrier's floor) the point tolerance; a surface holds its facets within
    // SHORT_REACH x its kind's tolerance: a plane's `plane_tol` (the planes plane detection found), any other's the
    // mesh's
    let tol = mesh.exact();
    let kind_tol = |kind: Kind| if kind == Kind::Plane { plane_tol } else { tol };
    let reach = |kind: Kind| SHORT_REACH * kind_tol(kind);
    watch.record_coarse(|| Event::ExploreBegun { seed: t });
    let mut grown = Grown::default();
    grown.push(t, mesh);
    let mut inside: HashSet<usize> = HashSet::from([t]);
    // the step between `f` in the region and its neighbour `u`: how far each one's centre lies off the other's plane,
    // the larger of the two
    let step = |f: usize, u: usize| {
        let d = sub(mesh.centroids[u], mesh.centroids[f]);
        dot(d, mesh.normals[f]).abs().max(dot(d, mesh.normals[u]).abs())
    };
    // whether neighbour `u` of `f` is alike it (EXPLORE_ALIKE): less alike, a soft barrier whatever its step
    let alike = |f: usize, u: usize| super::similarity::score(mesh, f, u) >= EXPLORE_ALIKE;
    // the walk's candidates, the least step first: (the step's bits, the facet, the one beside it in the region, the
    // edge's bend in degrees); a step is never negative, so its bits order as it does
    let mut frontier: std::collections::BinaryHeap<std::cmp::Reverse<(u64, usize, usize, u64)>> = std::collections::BinaryHeap::new();
    // the soft barriers met: the facet, the one beside it in the region, the edge's bend (degrees), how far past the
    // walk's limit its step was when last looked at
    let mut soft: Vec<(usize, usize, f64, f64)> = Vec::new();
    // the steps joined so far, their sum and count: the walk's average step (EXPLORE_STEP_JUMP)
    let mut steps = (0.0f64, 0usize);
    let join = |u: usize, _f: usize, grown: &mut Grown, inside: &mut HashSet<usize>| {
        if !inside.insert(u) {
            return false;
        }
        grown.push(u, mesh);
        watch.record_step(|| Event::ExploreJoined { facet: u, size: grown.facets.len() });
        true
    };
    // each kind's best fit on `tris` (enough_data asked before): (the fit, its farthest corner, its facets not facing
    // along); alive when it holds. None found: why the free fit was refused (TooFew where it gives none: none plausible)
    let fitted = |kind: Kind, tris: &[usize]| -> Result<(Surface, f64, usize), Rejected> {
        let free = fit_checked(kind, tris, mesh, watch);
        let rejected = free.as_ref().err().copied();
        free.into_iter()
            .map(|f| f.surface)
            .filter(|s| super::measurements::surface_plausible(s, mesh))
            .map(|s| {
                let far = watch.watched(tris).map(|&u| corner_dist(u, mesh, &s)).fold(0.0, f64::max);
                let away = watch.watched(tris).filter(|&&u| !lies_along(u, mesh, &s, reach(kind), face_tol)).count();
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
    let holds = |u: usize, s: &Surface| {
        let reach = reach(s.kind());
        corner_dist(u, mesh, s) <= reach && lies_along(u, mesh, s, reach, face_tol)
    };
    // kind `kind` fitted on the region `grown`, in one run spending least on a kind that is refused: fitted on its
    // coarsest level (Grown::levels), and refused at once when the fitter finds none there or that fit does not hold
    // the level's own facets; held, checked on the finer levels' facets, coarsest first, each facet once, to the first
    // off it, and fitted again on that facet's level (the facets not checked yet checked against the new fit). The fit
    // holding every level's facets; recorded once (steps.rs)
    // the kinds from `from` on each level shows enough of (enough_data), level by level (Grown::levels)
    let enough_on = |from: Kind, grown: &Grown| -> Vec<Vec<Kind>> {
        let smallest = grown.clouds.first().map(|c| c.facets.as_ptr());
        grown
            .levels()
            .iter()
            .map(|&(level, cloud)| {
                let shown = match cloud {
                    false => Shown::Patch,
                    true if Some(level.as_ptr()) == smallest => Shown::SmallestCloud,
                    true => Shown::Cloud,
                };
                enough_data(from, level, shown, mesh, watch)
            })
            .collect()
    };
    // `enough`: enough_on(.., grown) for a kind no later than `kind`. A level showing too little of the kind is passed
    // over for the next finer one; none left, too few to tell
    let fit_grown = |kind: Kind, grown: &Grown, enough: &[Vec<Kind>]| -> Result<Surface, Rejected> {
        let all = grown.levels();
        let mut levels: Vec<(&[usize], bool)> = Vec::new();
        for (l, &level) in all.iter().enumerate() {
            if enough.get(l).is_some_and(|k| k.contains(&kind)) {
                levels.push(level);
            } else if !level.1 {
                // the region's own facets (the last level) too few: too few to tell there, as on no level
                levels.push(level);
            }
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
            if !cloud && !enough.get(all.len().saturating_sub(1)).is_some_and(|k| k.contains(&kind)) {
                too_few_data(kind, level, watch);
                verdict.3 = level.len();
                why.0 = 1;
                break;
            }
            let (s, far, away) = match fitted(kind, level) {
                Ok(f) => f,
                Err(r) => {
                    verdict.3 = level.len();
                    why.0 = if r == Rejected::TooFew { 1 } else { 3 };
                    break;
                }
            };
            verdict = (None, far, away, level.len());
            if far > reach(kind) || away > 0 {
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
            far: far / kind_tol(kind).max(f64::MIN_POSITIVE),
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
        let enough = kinds.first().map_or_else(Vec::new, |&from| enough_on(from, grown));
        let alive = kinds.iter().find_map(|&kind| match fit_grown(kind, grown, &enough) {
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
    // whether a neighbour across edge `k` of `g` may join at all: no region's, not degenerate, no sharp bend
    let open = |g: usize, k: usize| {
        mesh.adjacency[g].get(k).is_some_and(|e| owner.get(e.neighbor) == Some(&usize::MAX) && !mesh.degenerate[e.neighbor] && e.angle <= BEND_MAX)
    };
    // `g`'s open neighbours offered to the walk, each with its step from `g` (a facet refused said why: steps.rs)
    let offer = |g: usize, inside: &HashSet<usize>, frontier: &mut std::collections::BinaryHeap<std::cmp::Reverse<(u64, usize, usize, u64)>>| {
        for e in &mesh.adjacency[g] {
            let u = e.neighbor;
            if inside.contains(&u) {
                continue;
            }
            let why = match owner.get(u).copied() {
                Some(o) if o != usize::MAX => Some(Refused::Taken(o)),
                None => Some(Refused::Taken(usize::MAX)),
                _ if mesh.degenerate[u] => Some(Refused::Degenerate),
                _ if e.angle > BEND_MAX => Some(Refused::Bend(e.angle)),
                _ => None,
            };
            if let Some(why) = why {
                watch.record_step(|| Event::ExploreRefused { facet: u, from: g, why });
                continue;
            }
            frontier.push(std::cmp::Reverse((step(g, u).to_bits(), u, g, e.angle.to_bits())));
        }
    };
    // the seed's neighbour of the least step joins unchecked: its step the walk's first average; the seed's other
    // neighbours wait among the candidates, judged as any
    offer(t, &inside, &mut frontier);
    if let Some(std::cmp::Reverse((_, u, f, angle))) = frontier.pop() {
        let angle = f64::from_bits(angle);
        watch.record_step(|| Event::ExploreReached { facet: u, from: f, bend: angle.max(0.0) });
        if join(u, f, &mut grown, &mut inside) {
            steps = (step(f, u), 1);
            offer(u, &inside, &mut frontier);
        }
    }
    // when the level's walk began (spent)
    let mut walked = watch.step_clock();
    // the size at which the walk next pauses for a fit (EXPLORE_FIT_EVERY), and whether it paused (the walk not done)
    let mut next_fit = EXPLORE_FIT_EVERY;
    loop {
        let mut paused = false;
        while let Some(std::cmp::Reverse((d, u, f, angle))) = frontier.pop() {
            if watch.ticks(1) {
                break;
            }
            if inside.contains(&u) {
                continue;
            }
            let (d, angle) = (f64::from_bits(d), f64::from_bits(angle));
            // past EXPLORE_STEP_JUMP times the average step (a step within the tolerance always taken: no bend shows),
            // or less alike than EXPLORE_ALIKE
            let over = d - (EXPLORE_STEP_JUMP * steps.0 / steps.1.max(1) as f64).max(tol);
            if (steps.1 > 0 && over > 0.0) || !alike(f, u) {
                watch.record_step(|| Event::ExploreRefused {
                    facet: u,
                    from: f,
                    why: Refused::Soft((over.max(0.0) + tol) / tol.max(f64::MIN_POSITIVE)),
                });
                soft.push((u, f, angle, over));
                continue;
            }
            watch.record_step(|| Event::ExploreReached { facet: u, from: f, bend: angle.max(0.0) });
            if join(u, f, &mut grown, &mut inside) {
                steps = (steps.0 + step(f, u), steps.1 + 1);
                offer(u, &inside, &mut frontier);
                if grown.facets.len() >= next_fit {
                    paused = true;
                    break;
                }
            }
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
            let over = step(f, u) - (EXPLORE_STEP_JUMP * steps.0 / steps.1.max(1) as f64).max(tol);
            if over <= 0.0 && alike(f, u) {
                watch.record_step(|| Event::ExploreReached { facet: u, from: f, bend: angle.max(0.0) });
                if join(u, f, &mut grown, &mut inside) {
                    steps = (steps.0 + step(f, u), steps.1 + 1);
                    offer(u, &inside, &mut frontier);
                    crossed = true;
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
            // every kind, by KINDS' order (the simplest holding is the one taken), but a plane once a curved kind held:
            // a simpler curved kind too few to tell on the smaller region (a cylinder on a patch a flat cone holds as
            // well) is tried again, never refuted there; a plane, refuted where a curve held, is not
            let from = if last.as_ref().is_some_and(|l| l.0.kind().curved()) { Kind::Cylinder } else { Kind::Plane };
            let kinds = enough_data(from, &grown.facets, Shown::Region, mesh, watch);
            // too few to tell: grown on (the last result kept) while the region is within EXPLORE_WAIT of the last
            // result's size, or of EXPLORE_FIT_EVERY with none
            let may_wait = size <= EXPLORE_WAIT * last.as_ref().map_or(EXPLORE_FIT_EVERY, |l| l.1.max(EXPLORE_FIT_EVERY));
            match fit_all(&grown, &kinds, small, may_wait) {
                (Some(s), _) => last = Some((s, size, grown.clouds.last().cloned().unwrap_or_default())),
                (None, true) => {}
                (None, false) => break,
            }
        }
        // guided by the fit: from the region's border, every open neighbour its surface holds joins, until none does;
        // then the same kind fitted again on the region grown (a surface on more of it, nearer the whole), and grown on
        // by that, until a fit again adds none: only then the result stands at that size (the checkpoint), and the walk
        // carries on from the facets joined, the least step first again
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
                        join(u, f, &mut grown, &mut inside);
                    }
                }
                guided = grown.facets.len();
                let joined = grown.facets.len() - before;
                spent("exploring: guided by the fit", "every neighbour the surface holds joined, from the region's border", joined, t0);
                if watch.stopped() || joined == 0 {
                    break;
                }
                // the same kind again on the region grown: holding it, grown on from every facet by the new surface
                match fit_grown(s.kind(), &grown, &enough_on(s.kind(), &grown)) {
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
                for k in start..grown.facets.len() {
                    if let Some(&g) = grown.facets.get(k) {
                        offer(g, &inside, &mut frontier);
                    }
                }
                walked = watch.step_clock();
                next_fit = (grown.facets.len() / EXPLORE_FIT_EVERY + 1) * EXPLORE_FIT_EVERY;
                continue;
            }
        }
        // paused for a fit, the walk not done: on with it
        if paused && !frontier.is_empty() {
            walked = watch.step_clock();
            continue;
        }
        // the next level: of the soft barriers, first those on the result so far (a facet its surface holds: the good
        // surface taken whole before any other), then the least step, crossed
        soft.retain(|b| !inside.contains(&b.0));
        soft.sort_unstable_by_key(|a| (a.0, a.1));
        soft.dedup_by(|a, b| (a.0, a.1) == (b.0, b.1));
        let on_last = |u: usize| last.as_ref().is_some_and(|(s, ..)| holds(u, s));
        // the next level: one on the last result first, then the least step
        let t0 = watch.step_clock();
        let best = watch.indices(soft.len()).min_by(|&a, &b| {
            let (ua, fa, ..) = soft[a];
            let (ub, fb, ..) = soft[b];
            (!on_last(ua)).cmp(&!on_last(ub)).then(step(fa, ua).total_cmp(&step(fb, ub))).then(a.cmp(&b))
        });
        spent("exploring: the next level", "of the soft barriers, one on the last result first, then the least step", soft.len(), t0);
        walked = watch.step_clock();
        if watch.stopped() {
            break;
        }
        let Some(k) = best else {
            break;
        };
        let (u, f, angle, _) = soft.swap_remove(k);
        watch.record_step(|| Event::ExploreReached { facet: u, from: f, bend: angle.max(0.0) });
        let d = step(f, u);
        if join(u, f, &mut grown, &mut inside) {
            steps = (steps.0 + d, steps.1 + 1);
            offer(u, &inside, &mut frontier);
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
            let (s, far, away) = fitted(Kind::Plane, tris).ok()?;
            (far <= reach(Kind::Plane) && away == 0).then(|| (s, tris.to_vec()))
        });
        plane.unwrap_or(own)
    });
    let mut seed = seed;
    seed.sort_unstable();
    watch.record_coarse(|| Event::ExploreEnded { seed: t, kind: surface.kind(), facets: seed.len(), grown: region.len() });
    (surface, seed, cloud)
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
fn grow_held(seed: &[usize], mesh: &Mesh, s: &Surface, tol: f64, face_tol: FaceTol, watch: &Watch) -> Vec<usize> {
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
        for e in &mesh.adjacency[t] {
            let u = e.neighbor;
            if !seen.contains(&u) && !mesh.degenerate[u] && holds_face(u, mesh, s, tol, face_tol) && !(curved && size_crease(t, u, mesh)) {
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
        if !super::measurements::surface_plausible(&fit.surface, mesh)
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
/// The fewest distinct points of a torus's tube that tell it (profile_seen): three fix the tube's circle, and the
/// simpler kinds are ruled out by where they lie, not by more of them (see profile_points).
const TORUS_TUBE_POINTS: usize = 3;

/// Whether `s`'s profile circle (a cylinder's cross-section, a torus's tube) passes through at least PROFILE_POINTS
/// distinct points of `tris`' vertices (apart by more than SHORT_REACH x the tolerance); a cone's, its cross-section
/// at the height of the patch's first corner off the apex, each vertex moved there along its line through the apex (a line's
/// vertices one point, as a cylinder's cross-section takes them; the apex itself none); a sphere, through one more
/// than any 4 points lie on (PROFILE_POINTS + 1 distinct vertices); a torus, its tube in its meridian, as a sphere one
/// more (PROFILE_POINTS + 1: its axis and major radius move the tube's circle, so a fit lays one through any 4 rings
/// of points, as a cylinder's two rims and a ring beside each), or TORUS_TUBE_POINTS where no simpler kind could lie
/// through them (tube_told); a plane: true.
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
    // a torus's tube on fewer: TORUS_TUBE_POINTS of them tell it where no simpler kind could hold them, the tube's
    // circle through them fixed: not on one line in the meridian (a cylinder's or a cone's rings, coaxial, lie on
    // one) and the circle through them not centred on the axis (a sphere's lie on one so), each by more than `apart`;
    // and where they divide the tube evenly (tube_even): a tessellation steps across one surface in equal steps, while
    // a cylinder's rims with a ring of the fillet beside each lie on a circle too (any four placed symmetrically do),
    // in steps far apart (the cylinder's whole length one step, the fillet's a small one)
    let Surface::Torus { major, minor, .. } = *s else { return false };
    seen.len() >= TORUS_TUBE_POINTS && tube_told(&seen, apart, watch) && tube_even(&seen, major, minor, apart)
}

/// How unevenly a tessellation may step across a torus's tube (tube_even): its largest step at most this many times its
/// smallest (equal steps, give or take rounding them to whole facets).
const TUBE_STEPS_EVEN: f64 = 1.5;

/// Whether `points` (a torus's tube in its meridian: distance from the axis, height along it) divide its tube about
/// its centre (`major` from the axis, at the centre's height) in steps alike: the largest between two next to each
/// other round it at most TUBE_STEPS_EVEN x the smallest. Three of them span at most a quarter of the tube (a
/// fillet's, in two steps), give or take the angle `apart` makes at its radius `minor`: three points fit a circle
/// whatever they are, so they tell a tube only where it bends no further than a fillet does.
fn tube_even(points: &[V3], major: f64, minor: f64, apart: f64) -> bool {
    let mut at: Vec<f64> = points.iter().map(|p| p[1].atan2(p[0] - major)).collect();
    at.sort_unstable_by(f64::total_cmp);
    // the steps between next ones round the tube, the gap the tube leaves unseen (the largest, past the last) not one
    let mut steps: Vec<f64> = at.windows(2).map(|w| w[1] - w[0]).collect();
    if let (Some(&first), Some(&last)) = (at.first(), at.last()) {
        steps.push(std::f64::consts::TAU - (last - first));
    }
    let Some(gap) = steps.iter().copied().enumerate().max_by(|a, b| a.1.total_cmp(&b.1)).map(|g| g.0) else { return false };
    steps.remove(gap);
    let most = steps.iter().copied().fold(0.0, f64::max);
    let least = steps.iter().copied().fold(f64::INFINITY, f64::min);
    let span: f64 = steps.iter().sum();
    let quarter = points.len() > TORUS_TUBE_POINTS || span <= std::f64::consts::FRAC_PI_2 + apart / minor.max(f64::MIN_POSITIVE);
    least > 0.0 && most <= TUBE_STEPS_EVEN * least && quarter
}

/// Whether some three of `points` (a torus's tube in its meridian: distance from the axis, height along it) lie off one
/// line and on a circle centred off the axis, each by more than `apart` (profile_seen).
fn tube_told(points: &[V3], apart: f64, watch: &Watch) -> bool {
    let n = points.len();
    for i in watch.indices(n) {
        for j in i + 1..n {
            for k in j + 1..n {
                let (a, b, c) = (points[i], points[j], points[k]);
                let (ab, ac) = ([b[0] - a[0], b[1] - a[1]], [c[0] - a[0], c[1] - a[1]]);
                let cross = ab[0] * ac[1] - ab[1] * ac[0];
                let span = (ab[0] * ab[0] + ab[1] * ab[1]).max(ac[0] * ac[0] + ac[1] * ac[1]).sqrt();
                // off the line by more than `apart`: twice the triangle's area over its longest side from `a`
                if span <= 0.0 || cross.abs() / span <= apart {
                    continue;
                }
                // the circumcentre, from `a`: its distance from the axis (r) is a's r plus its offset
                let (l1, l2) = (ab[0] * ab[0] + ab[1] * ab[1], ac[0] * ac[0] + ac[1] * ac[1]);
                let r = a[0] + (ac[1] * l1 - ab[1] * l2) / (2.0 * cross);
                if r.abs() > apart {
                    return true;
                }
            }
        }
    }
    false
}

/// What a set of facets is to [`enough_data`]: exploring's region as a whole, a patch of joined facets, or a cloud
/// (facets spread apart over a region, sharing no vertices), exploring's smallest one apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shown {
    Region,
    Patch,
    Cloud,
    SmallestCloud,
}

/// The kinds from `from` on (KINDS' order) that facets `tris` show enough of to be fitted at all, before any fit; a
/// kind left out is too few to tell (Rejected::TooFew), never refuted. A plane always; a curved kind:
/// - on a region of CURVED_SEED facets or more (fewer: too few for a curved kind);
/// - on a patch of joined facets, a sphere or a torus with inner_corners(kind) vertices inside it;
/// - on exploring's smallest cloud, never a torus: too few points for its seven parameters to tell it from a cone or
///   a cylinder across a band;
/// - on a patch or a cloud, what any fit of it must show, as far as the facets alone tell (the checks on the fit,
///   [`fit_checked`], ask the rest): its profile circle through PROFILE_POINTS distinct points (profile_seen) needs
///   as many distinct vertices (a sphere's or a torus's one more; a cone's profile, read at a height, needs none), and
///   its largest arc seen on ARC_SEGMENTS flat pieces (arcs_seen) as many pieces.
fn enough_data(from: Kind, tris: &[usize], shown: Shown, mesh: &Mesh, watch: &Watch) -> Vec<Kind> {
    if shown == Shown::Region && tris.len() < CURVED_SEED {
        return vec![Kind::Plane];
    }
    let start = KINDS.iter().position(|&k| k == from).unwrap_or(0);
    let kinds = KINDS.get(start..).unwrap_or(&KINDS);
    let seen = shows(kinds, tris, shown, mesh, watch);
    kinds.iter().copied().filter(|&k| allows(k, &seen, tris, shown)).collect()
}

/// Whether facets `tris` show enough of `kind` to fit it at all ([`enough_data`], for one kind).
fn enough_for(kind: Kind, tris: &[usize], shown: Shown, mesh: &Mesh, watch: &Watch) -> bool {
    allows(kind, &shows(&[kind], tris, shown, mesh, watch), tris, shown)
}

/// What a set of facets shows, counted only as far as [`enough_data`]'s rules for some kinds ask: its vertices
/// inside (each a corner of 3 or more of its facets: a patch's), its distinct vertices and its flat pieces.
struct Shows {
    inner: usize,
    corners: usize,
    pieces: usize,
}

/// What `tris` shows of `kinds` ([`Shows`]).
fn shows(kinds: &[Kind], tris: &[usize], shown: Shown, mesh: &Mesh, watch: &Watch) -> Shows {
    let curved = shown != Shown::Region && kinds.iter().any(|k| k.curved());
    let inner_need = if shown == Shown::Patch { kinds.iter().map(|&k| inner_corners(k)).max().unwrap_or(0) } else { 0 };
    let inner = (1..=inner_need).rev().find(|&n| mesh.shared_corners(tris, n, watch)).unwrap_or(0);
    let corners_need = kinds.iter().map(|&k| profile_vertices(k)).max().unwrap_or(0);
    let corners = if curved { distinct_corners(tris, corners_need, mesh, watch) } else { 0 };
    let pieces = if curved { flat_pieces(tris, mesh, watch).len() } else { 0 };
    Shows { inner, corners, pieces }
}

/// Whether `seen` (of `tris`, as `shown`) is enough of `kind` ([`enough_data`]'s rules).
fn allows(kind: Kind, seen: &Shows, tris: &[usize], shown: Shown) -> bool {
    if !kind.curved() {
        return true;
    }
    match shown {
        Shown::Region => tris.len() >= CURVED_SEED,
        Shown::SmallestCloud if kind == Kind::Torus => false,
        _ => (shown != Shown::Patch || seen.inner >= inner_corners(kind)) && seen.corners >= profile_vertices(kind) && seen.pieces >= ARC_SEGMENTS,
    }
}

/// The distinct vertices a fit of `kind` needs for profile_seen to see its profile circle: as many as the points it
/// asks (a vertex is one point of the profile, or none). A cone's is read at a height of its own, none asked.
fn profile_vertices(kind: Kind) -> usize {
    match kind {
        Kind::Cylinder => PROFILE_POINTS,
        Kind::Sphere => PROFILE_POINTS + 1,
        Kind::Torus => TORUS_TUBE_POINTS,
        Kind::Plane | Kind::Cone => 0,
    }
}

/// The distinct corners of `tris` (by their bits), counted up to `most`.
fn distinct_corners(tris: &[usize], most: usize, mesh: &Mesh, watch: &Watch) -> usize {
    let mut seen: HashSet<[u64; 3]> = HashSet::new();
    for &t in watch.watched(tris) {
        if t >= mesh.count {
            continue;
        }
        for k in 0..3 {
            seen.insert(exact_key(mesh.corner(t, k)));
            if seen.len() >= most {
                return seen.len();
            }
        }
    }
    seen.len()
}

/// `kind` fitted on `tris` (fit::fit_region_as), none where the patch shows too little of it ([`enough_data`]) or its
/// profile circle is not seen in them (profile_seen).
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
    if !enough_for(kind, tris, Shown::Patch, mesh, watch) {
        too_few_data(kind, tris, watch);
        return None;
    }
    fit_checked(kind, tris, mesh, watch).ok()
}

/// A kind not fitted on `tris`, the facets showing too little of it ([`enough_data`]), told to the recorder.
fn too_few_data(kind: Kind, tris: &[usize], watch: &Watch) {
    watch.record_coarse(|| Event::Fitted {
        kind,
        on: tris.len(),
        ok: false,
        why: "too few to tell: too few vertices inside the facets for the kind",
        took: 0.0,
    });
}

/// `kind` fitted on `tris`, as much of it as they show enough of ([`enough_data`], asked first), and checked on what
/// the fit must show: too few to tell, the fitter finding none or its profile or arcs not seen yet; refuted, it cuts
/// through a facet.
fn fit_checked(kind: Kind, tris: &[usize], mesh: &Mesh, watch: &Watch) -> Result<Fit, Rejected> {
    let t0 = watch.step_clock();
    let (fit, why) = {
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

/// A region's own tolerance is this much past the farthest corner of the facets it was read on (see [`surfaces`]).
pub(crate) const WIDEN_MARGIN: f64 = 1.05;
/// A region's own tolerance is at most this many times the mesh's (see [`surfaces`]); the exploring holds a patch
/// within as much.
pub(crate) const SHORT_REACH: f64 = 2.5;

/// The facets [`surfaces`] fits in all, per facet of the mesh, before it stops fitting.
const WORK_PER_FACET: f64 = 8.0;

/// A face group of the painting: a connected piece of one region's facets on its surface, or of the facets no region
/// kept, with none.
pub struct Group {
    pub id: usize,
    pub tris: Vec<usize>,
    /// Its region's surface (None: its facets no region's).
    pub surface: Option<Surface>,
    /// The largest distance of its vertices from its surface (NaN: none).
    pub max_deviation: f64,
    /// Its region's tolerance (model units), which the deviation verdicts judge it against; None: the mesh's.
    pub tol: Option<f64>,
}

impl Group {
    /// Its surface's kind (None: no surface).
    pub fn kind(&self) -> Option<Kind> {
        self.surface.map(|s| s.kind())
    }
}

/// The painting: its groups, each facet's group (`owner`, -1: none), how many regions it was painted from (`fills`)
/// and how many facets no group holds (`unpainted`).
#[derive(Default)]
pub struct Painted {
    pub groups: Vec<Group>,
    pub owner: Vec<i64>,
    pub fills: usize,
    pub unpainted: usize,
}

/// A group's name as the report and the viewer show it: its kind, numbered from 1.
pub fn group_name(g: &Group) -> String {
    // the kind's name, capitalised
    let mut name = g.kind().map_or("freeform", Kind::name).chars();
    let t: String = name.next().map(|c| c.to_ascii_uppercase()).into_iter().chain(name).collect();
    format!("{t} {}", g.id + 1)
}

/// How many groups of each type: plane, cylinder, cone, sphere, torus, then untyped.
pub fn type_counts(groups: &[Group]) -> [usize; 6] {
    let mut counts = [0usize; 6];
    for g in groups {
        counts[g.kind().map_or(5, |k| k.rank())] += 1;
    }
    counts
}

/// The regions as a painting, to look at and measure as one (the partition a solid built from them would have): each
/// region's facets, in their connected parts, a group on its surface; the facets no region kept, in their parts, groups
/// with no surface. Nothing is grown, joined or refined: the
/// regions' passes did that.
///
/// # Errors
/// Error::Cancelled once `watch` says so.
pub fn painted(mesh: &Mesh, regions: &[Region], watch: &Watch) -> Result<Painted, Error> {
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
            groups.push(Group { id: groups.len(), tris: part, surface: Some(v.surface), max_deviation, tol: Some(v.tol) });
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
        groups.push(Group { id: groups.len(), tris: part, surface: None, max_deviation: f64::NAN, tol: None });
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
            let (s, mut tris) = explore(seed, &m, &owner, FaceTol::Chord, &Watch::none());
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
        let (s, mut tris) = explore(0, &m, &vec![usize::MAX; m.count], FaceTol::Chord, &w);
        tris.sort_unstable();
        assert_eq!((s.kind(), tris), (Kind::Plane, vec![0, 1, 2, 3]));
        // the game: each facet left unpainted seeded in turn, so the fillet and the other plane are found from theirs
        let mut game = Game::playing(&m, FaceTol::Chord);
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
        let w = Watch::none();
        // exploring from the cylinder never crosses it
        let (_, tris) = explore(2, &m, &vec![usize::MAX; m.count], FaceTol::Chord, &w);
        assert!(!tris.contains(&8) && !tris.contains(&9), "{tris:?}");
    }

    /// Exploring `m` from `seed` with nothing owned: the kind found and its facets, sorted.
    fn explored(m: &Mesh, seed: usize) -> (Kind, Vec<usize>) {
        let (s, mut tris) = explore(seed, m, &vec![usize::MAX; m.count], FaceTol::Chord, &Watch::none());
        tris.sort_unstable();
        (s.kind(), tris)
    }

    #[test]
    fn exploring_takes_each_primitive_whole() {
        use super::super::shapes::{cone, cylinder, plane, sphere, torus};
        let cases = [
            ("a plane patch", plane(4.0, 3.0, 4, 3), Kind::Plane),
            ("a quarter cylinder", cylinder(5.0, 4.0, 3, 0.0, 90.0, 12), Kind::Cylinder),
            ("a cone", cone(2.0, 4.0, 3.0, 3, 0.0, 120.0, 12), Kind::Cone),
            ("a sphere's band", sphere(5.0, -30.0, 30.0, 6, 0.0, 90.0, 12), Kind::Sphere),
            ("a torus's outer quarter", torus(10.0, 2.0, -45.0, 45.0, 6, 0.0, 60.0, 12), Kind::Torus),
        ];
        for (name, soup, want) in cases {
            for (how, s) in [("as made", soup.clone()), ("turned", soup.clone().turned(30.0).moved([3.0, -2.0, 5.0]))] {
                let m = s.mesh();
                let all: Vec<usize> = (0..m.count).collect();
                // from its first facet (a corner of the patch) and from one in its middle
                for seed in [0, m.count / 2] {
                    assert_eq!(explored(&m, seed), (want, all.clone()), "{name} {how}, from {seed}");
                }
            }
        }
    }

    #[test]
    fn exploring_stops_at_a_crease_between_two_planes() {
        use super::super::shapes::plane;
        // z = 0 for x from 0 to 4, and folded up along x = 0 to x = 0 for z from 0 to 4: a 90 degree crease
        let flat = plane(4.0, 3.0, 4, 3);
        let wall = flat.clone().map(|[x, y, _]| [0.0, y, x]);
        let n = flat.count();
        let m = flat.and(&wall).mesh();
        for seed in [0, n - 1, n, m.count - 1] {
            let own: Vec<usize> = if seed < n { (0..n).collect() } else { (n..m.count).collect() };
            assert_eq!(explored(&m, seed), (Kind::Plane, own), "from {seed}");
        }
    }

    #[test]
    fn exploring_from_any_facet_returns_its_own_face() {
        let m = fillet_between_planes();
        for seed in 0..m.count {
            let want = match seed {
                0..4 => (Kind::Plane, (0..4).collect()),
                4..16 => (Kind::Cylinder, (4..16).collect()),
                _ => (Kind::Plane, (16..20).collect()),
            };
            assert_eq!(explored(&m, seed), want, "from {seed}");
        }
    }

    #[test]
    fn exploring_leaves_facets_others_own() {
        use super::super::shapes::cylinder;
        // a quarter cylinder, its first half of columns owned by region 0 (facets in column order: 6 a column)
        let m = cylinder(5.0, 4.0, 3, 0.0, 90.0, 12).mesh();
        let owner: Vec<usize> = (0..m.count).map(|f| if f < m.count / 2 { 0 } else { usize::MAX }).collect();
        let (s, mut tris) = explore(m.count - 1, &m, &owner, FaceTol::Chord, &Watch::none());
        tris.sort_unstable();
        assert_eq!(s.kind(), Kind::Cylinder);
        assert_eq!(tris, (m.count / 2..m.count).collect::<Vec<_>>());
    }

    #[test]
    fn exploring_twice_gives_the_same_result() {
        use super::super::shapes::{cylinder, torus};
        let m = torus(10.0, 2.0, -45.0, 45.0, 6, 0.0, 60.0, 12).and(&cylinder(3.0, 2.0, 2, 0.0, 90.0, 8).moved([30.0, 0.0, 0.0])).mesh();
        // the same surface, to the bit, and the same facets in the same order
        let run = |seed: usize| format!("{:?}", explore(seed, &m, &vec![usize::MAX; m.count], FaceTol::Chord, &Watch::none()));
        for seed in [0, m.count / 3, m.count - 1] {
            assert_eq!(run(seed), run(seed), "from {seed}");
        }
    }

    #[test]
    fn a_stopped_walk_returns_only_facets_of_the_mesh() {
        use super::super::shapes::torus;
        let m = torus(10.0, 2.0, -45.0, 45.0, 6, 0.0, 60.0, 12).mesh();
        let (stop, quiet) = (|| true, |_: super::super::watch::Progress<'_>| {});
        let w = Watch::new(&stop, &quiet);
        let (_, tris) = explore(m.count / 2, &m, &vec![usize::MAX; m.count], FaceTol::Chord, &w);
        assert!(tris.iter().all(|&f| f < m.count), "{tris:?}");
    }

    /// A test shape: its name, facets, kind and the projection of a point onto its surface.
    type Primitive = (&'static str, super::super::shapes::Soup, Kind, Box<dyn Fn(V3) -> V3>);

    /// The five primitives (as in exploring_takes_each_primitive_whole), each with its kind and the projection of a
    /// point onto its surface.
    fn primitives() -> Vec<Primitive> {
        use super::super::shapes::{cone, cylinder, plane, sphere, torus};
        let rho = |q: V3| q[0].hypot(q[1]);
        // the cone's meridian from (2, 0) towards (4, 3), its unit direction
        let (dr, dz) = (2.0 / 13f64.sqrt(), 3.0 / 13f64.sqrt());
        vec![
            ("a plane patch", plane(4.0, 3.0, 4, 3), Kind::Plane, Box::new(|q: V3| [q[0], q[1], 0.0])),
            (
                "a quarter cylinder",
                cylinder(5.0, 4.0, 3, 0.0, 90.0, 12),
                Kind::Cylinder,
                Box::new(move |q: V3| [5.0 * q[0] / rho(q), 5.0 * q[1] / rho(q), q[2]]),
            ),
            (
                "a cone",
                cone(2.0, 4.0, 3.0, 3, 0.0, 120.0, 12),
                Kind::Cone,
                Box::new(move |q: V3| {
                    let s = (rho(q) - 2.0) * dr + q[2] * dz;
                    let r = 2.0 + s * dr;
                    [r * q[0] / rho(q), r * q[1] / rho(q), s * dz]
                }),
            ),
            ("a sphere's band", sphere(5.0, -30.0, 30.0, 6, 0.0, 90.0, 12), Kind::Sphere, Box::new(|q: V3| scale(q, 5.0 / norm(q)))),
            (
                "a torus's outer quarter",
                torus(10.0, 2.0, -45.0, 45.0, 6, 0.0, 60.0, 12),
                Kind::Torus,
                Box::new(move |q: V3| {
                    let c = scale([q[0], q[1], 0.0], 10.0 / rho(q));
                    add(c, scale(sub(q, c), 2.0 / norm(sub(q, c))))
                }),
            ),
        ]
    }

    /// Where exploring misreads the primitives named in `names`, each changed by `change` (from a seed, 1 to 4): from
    /// its first, middle and last facet, anything but its own kind on every facet.
    fn misread(names: &[&str], change: impl Fn(&super::super::shapes::Soup, u64, &dyn Fn(V3) -> V3) -> super::super::shapes::Soup) -> Vec<String> {
        let mut bad = Vec::new();
        for (name, soup, want, onto) in primitives().iter().filter(|p| names.iter().any(|n| p.0.contains(n))) {
            for seed in 1..=4 {
                let m = change(soup, seed, onto).mesh();
                let all: Vec<usize> = (0..m.count).collect();
                for t in [0, m.count / 2, m.count - 1] {
                    let (kind, tris) = explored(&m, t);
                    if (kind, &tris) != (*want, &all) {
                        bad.push(format!("{name}, seed {seed}, from {t}: {kind:?} on {} of {}", tris.len(), m.count));
                    }
                }
            }
        }
        bad
    }

    const CURVES: [&str; 4] = ["cylinder", "cone", "sphere", "torus"];

    #[test]
    fn exploring_ignores_the_facets_order() {
        let bad = misread(&["plane", "cylinder", "cone", "sphere", "torus"], |s, seed, _| s.clone().shuffled(seed));
        assert!(bad.is_empty(), "{bad:#?}");
    }

    #[test]
    fn exploring_takes_a_plane_however_it_is_faceted() {
        let changes: [(&str, &dyn Fn(&super::super::shapes::Soup, u64) -> super::super::shapes::Soup); 5] = [
            ("split", &|s, seed| s.clone().split(seed, 0.4, (0.2, 0.8), |q| q)),
            ("slivers", &|s, seed| s.clone().split(seed, 0.3, (0.01, 0.05), |q| q)),
            ("flipped", &|s, seed| s.clone().flipped(seed, 0.5)),
            ("noise", &|s, seed| s.clone().noisy(seed, 0.3 * s.mesh().exact())),
            ("all", &|s, seed| s.clone().split(seed, 0.4, (0.2, 0.8), |q| q).flipped(seed, 0.5).shuffled(seed).noisy(seed, 0.3 * s.mesh().exact())),
        ];
        for (how, change) in changes {
            let bad = misread(&["plane"], |s, seed, _| change(s, seed));
            assert!(bad.is_empty(), "{how}: {bad:#?}");
        }
    }

    /// Edges split at points moved onto the surface (as a finer export would place them).
    fn split_onto(s: &super::super::shapes::Soup, seed: u64, onto: &dyn Fn(V3) -> V3) -> super::super::shapes::Soup {
        s.clone().split(seed, 0.4, (0.2, 0.8), onto)
    }

    /// Every corner off the surface by up to 0.3 x the point tolerance.
    fn noisy(s: &super::super::shapes::Soup, seed: u64, _: &dyn Fn(V3) -> V3) -> super::super::shapes::Soup {
        s.clone().noisy(seed, 0.3 * s.mesh().exact())
    }

    /// Split onto the surface, half the diagonals flipped, shuffled.
    fn all_changes(s: &super::super::shapes::Soup, seed: u64, onto: &dyn Fn(V3) -> V3) -> super::super::shapes::Soup {
        split_onto(s, seed, onto).flipped(seed, 0.5).shuffled(seed)
    }

    #[test]
    fn exploring_takes_a_cylinder_and_a_sphere_split_onto_them_or_with_noise() {
        let bad = misread(&["cylinder", "sphere"], split_onto);
        assert!(bad.is_empty(), "split onto: {bad:#?}");
        let bad = misread(&["cylinder", "sphere"], noisy);
        assert!(bad.is_empty(), "noise: {bad:#?}");
    }

    #[test]
    #[ignore = "known fault: a cone and a torus split onto them are misread from some seeds (planes on one facet, or a \
                torus on all but one facet)"]
    fn exploring_takes_a_cone_and_a_torus_split_onto_them() {
        let bad = misread(&["cone", "torus"], split_onto);
        assert!(bad.is_empty(), "{bad:#?}");
    }

    #[test]
    #[ignore = "known fault: a torus with its corners off it by 0.3 x the point tolerance is read as a cone on 24 \
                facets; a cone so, from one seed"]
    fn exploring_takes_a_cone_and_a_torus_with_noise() {
        let bad = misread(&["cone", "torus"], noisy);
        assert!(bad.is_empty(), "{bad:#?}");
    }

    #[test]
    #[ignore = "known fault: with half the diagonals flipped, a cone, a sphere and a torus are misread from some seeds"]
    fn exploring_takes_curves_with_flipped_diagonals() {
        let bad = misread(&CURVES, |s, seed, _| s.clone().flipped(seed, 0.5));
        assert!(bad.is_empty(), "{bad:#?}");
    }

    #[test]
    #[ignore = "known fault: split onto them, flipped and shuffled, every curved kind is misread from some seeds"]
    fn exploring_takes_curves_split_flipped_and_shuffled() {
        let bad = misread(&CURVES, all_changes);
        assert!(bad.is_empty(), "{bad:#?}");
    }

    /// Where exploring a swept shape misreads a face: anything but the face's own kind on exactly its facets. Seeded
    /// from `every` facet, or from each face's first, middle and last (a walk takes tens of milliseconds: the tests
    /// that run with the rest sample).
    fn misread_faces(name: &str, s: &super::super::shapes::Swept, every: bool) -> Vec<String> {
        let m = s.soup.mesh();
        let faces = s.faces();
        let mut seeds: Vec<usize> = faces.iter().flat_map(|f| [f[0], f[f.len() / 2], f[f.len() - 1]]).collect();
        seeds.dedup();
        if every {
            seeds = (0..m.count).collect();
        }
        let mut bad = Vec::new();
        for t in seeds {
            let want = (s.kinds[s.face[t]], faces[s.face[t]].clone());
            let got = explored(&m, t);
            if got != want {
                let on: Vec<usize> = (0..faces.len()).map(|f| got.1.iter().filter(|&&u| s.face[u] == f).count()).collect();
                bad.push(format!("{name}, from {t} (face {} {:?}): {:?} on {on:?} facets by face", s.face[t], want.0, got.0));
            }
        }
        bad
    }

    /// A quarter turn in 8 columns: every revolved shape below is swept through it.
    fn quarter() -> Vec<f64> {
        super::super::shapes::steps(0.0, 90.0, 8)
    }

    #[test]
    fn two_coaxial_cones_at_a_crease_stay_two() {
        use super::super::shapes::Profile;
        // the crease of 20 degrees (under BEND_MAX: the walk may cross it) and of 40 (past it)
        let cases = [
            ("20 degrees", Profile::start((5.0, 0.0)).line((6.0, 3.0), 3).line((8.0, 5.0), 3)),
            ("40 degrees", Profile::start((5.0, 0.0)).line((5.5, 3.0), 3).line((8.0, 5.0), 3)),
        ];
        for (name, p) in cases {
            let bad = misread_faces(name, &p.revolve(&quarter()), false);
            assert!(bad.is_empty(), "{bad:#?}");
        }
    }

    #[test]
    fn a_cup_is_explored_face_by_face() {
        use super::super::shapes::Profile;
        // a flat floor ring, a quarter fillet, a straight wall, a cone flaring out
        let p = Profile::start((2.0, 0.0)).line((8.0, 0.0), 3).arc((8.0, 2.0), 90.0, 4).line((10.0, 8.0), 3).line((11.0, 10.0), 2);
        let bad = misread_faces("a cup", &p.revolve(&quarter()), false);
        assert!(bad.is_empty(), "{bad:#?}");
    }

    #[test]
    #[ignore = "known fault: from the fillet's first strip (beside the plane, and flat itself) the walk returns that \
                strip alone, as a plane"]
    fn a_plane_strip_into_a_fillet_is_explored_face_by_face() {
        use super::super::shapes::Profile;
        // a strip one quad wide (and six), a quarter fillet of radius 5 in 6 strips, a plane tangent to it
        for (name, wide) in [("narrow", 1.0), ("wide", 6.0)] {
            let spans = if wide > 1.0 { 3 } else { 1 };
            let p = Profile::start((0.0, 0.0)).line((wide, 0.0), spans).arc((wide, 5.0), 90.0, 6).tangent_line(10.0, 2);
            let bad = misread_faces(name, &p.extrude(5.0, 2), true);
            assert!(bad.is_empty(), "{bad:#?}");
        }
    }

    #[test]
    #[ignore = "known fault: from every facet of the torus the walk returns a ring of 8 facets read as a cylinder; with \
                a cone of three rings beyond it, also the cone's seeds return planes on 6 facets"]
    fn a_torus_tube_into_a_tangent_cone_is_explored_face_by_face() {
        use super::super::shapes::Profile;
        // the tube (radius 2, 10 from the axis) from its outer equator up 60 degrees in 4 rings, then a cone tangent
        // to it of one ring, and of three
        for (name, length, rings) in [("one ring", 2.0, 1), ("three rings", 3.0, 3)] {
            let p = Profile::start((12.0, 0.0)).arc((10.0, 0.0), 60.0, 4).tangent_line(length, rings);
            let bad = misread_faces(name, &p.revolve(&quarter()), true);
            assert!(bad.is_empty(), "{bad:#?}");
        }
    }

    #[test]
    #[ignore = "known fault: from the cap's facets the walk returns one ring of 16 facets read as a cone"]
    fn a_cylinder_with_a_tangent_sphere_cap_is_explored_face_by_face() {
        use super::super::shapes::Profile;
        // a cylinder of radius 5, 6 high in 3 rings, then the sphere of radius 5 tangent to its rim, 60 degrees in 4
        let p = Profile::start((5.0, 0.0)).line((5.0, 6.0), 3).arc((0.0, 6.0), 60.0, 4);
        let bad = misread_faces("a capped cylinder", &p.revolve(&quarter()), true);
        assert!(bad.is_empty(), "{bad:#?}");
    }

    #[test]
    #[ignore = "known fault: from 6 of the cone's facets the walk returns them alone, as a plane"]
    fn a_cylinder_into_a_cone_through_a_fillet_is_explored_face_by_face() {
        use super::super::shapes::Profile;
        // a cylinder of radius 5, a torus fillet of radius 2 turning in by 45 degrees, a cone tangent to it
        let p = Profile::start((5.0, 0.0)).line((5.0, 4.0), 2).arc((3.0, 4.0), 45.0, 3).tangent_line(4.0, 3);
        let bad = misread_faces("cylinder, fillet, cone", &p.revolve(&quarter()), true);
        assert!(bad.is_empty(), "{bad:#?}");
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

    /// Each kind's verdict on facets `all` of `mesh` as exploring gives it at a level's end (explore_cloud's `fitted`):
    /// fitted and checked (fit_checked), plausible, every corner within SHORT_REACH x the tolerance and every facet
    /// along it by `face`; Err says why not.
    fn verdicts(mesh: &Mesh, all: &[usize], face: FaceTol) -> Vec<(Kind, Result<Surface, String>)> {
        let w = Watch::none();
        let reach = SHORT_REACH * mesh.exact();
        KINDS
            .iter()
            .map(|&kind| {
                let v = match fit_checked(kind, all, mesh, &w) {
                    Err(r) => Err(format!("{r:?}")),
                    Ok(f) if !super::super::measurements::surface_plausible(&f.surface, mesh) => Err(format!("implausible {:?}", f.surface)),
                    Ok(f) => {
                        let far = all.iter().map(|&u| corner_dist(u, mesh, &f.surface)).fold(0.0, f64::max);
                        let away = all.iter().filter(|&&u| !lies_along(u, mesh, &f.surface, reach, face)).count();
                        if far > reach || away > 0 {
                            Err(format!("off: far {:.2} x the tolerance, {away} facing off", far / mesh.exact()))
                        } else {
                            Ok(f.surface)
                        }
                    }
                };
                (kind, v)
            })
            .collect()
    }

    /// The kind exploring reads `soup` as: the simplest holding all of it ([`verdicts`], in KINDS order), at the
    /// default tolerance and each chord by its own sag; also moved, turned and in metres. Panics naming every verdict
    /// when it is not `want`.
    fn reads_as(name: &str, soup: &super::super::shapes::Soup, want: Kind) {
        let placed =
            [("as made", soup.clone()), ("turned", soup.clone().turned(30.0).moved([3.0, -2.0, 5.0])), ("in metres", soup.clone().scaled(0.001))];
        for (how, s) in placed {
            let m = s.mesh();
            let v = verdicts(&m, &(0..m.count).collect::<Vec<_>>(), FaceTol::Chord);
            let first = v.iter().find(|(_, r)| r.is_ok()).map(|(k, _)| *k);
            assert_eq!(first, Some(want), "{name} {how}: {v:#?}");
        }
    }

    #[test]
    fn each_primitive_is_read_as_itself_not_a_simpler_or_other_kind() {
        use super::super::shapes::{cone, cylinder, plane, sphere, torus};
        reads_as("a plane patch", &plane(4.0, 3.0, 4, 3), Kind::Plane);
        reads_as("a quarter cylinder, 3 rows", &cylinder(5.0, 4.0, 3, 0.0, 90.0, 12), Kind::Cylinder);
        reads_as("a half cylinder, its rims only", &cylinder(5.0, 4.0, 1, 0.0, 180.0, 24), Kind::Cylinder);
        reads_as("a cone, 3 rows", &cone(2.0, 4.0, 3.0, 3, 0.0, 120.0, 12), Kind::Cone);
        reads_as("a sphere's band", &sphere(5.0, -30.0, 30.0, 6, 0.0, 90.0, 12), Kind::Sphere);
        reads_as("a torus's outer quarter", &torus(10.0, 2.0, -45.0, 45.0, 6, 0.0, 60.0, 12), Kind::Torus);
    }

    /// A counterbore's straight wall faceted as an exporter does, its rims only (rim to rim facets), finely round:
    /// every vertex lies on the cylinder and on the sphere through both rims (centred mid-height, R^2 = r^2 + (h/2)^2),
    /// and each rim-to-rim edge's midpoint is off that sphere by exactly the sag such a chord has on it.
    #[test]
    #[ignore = "known fault: at a coarse point tolerance flat_pieces joins several of the wall's segments into one, so \
                arcs_seen refuses the cylinder, and the sphere through both rims is taken; that refusal is also what \
                stops the tolerance game widening exact meshes, so it waits on the game"]
    fn a_straight_wall_faceted_rim_to_rim_is_a_cylinder_not_the_sphere_through_its_rims() {
        use super::super::shapes::{cylinder, plane};
        // fine: the default tolerance
        reads_as("a full wall, its rims only", &cylinder(3.0, 3.3, 1, 0.0, 360.0, 126), Kind::Cylinder);
        // coarse, in metres: the wall (radius 3 mm, 3.3 mm high) in a part 0.2 across (a plate far off), the point
        // tolerance 0.22 mm (1.1e-3 x the diagonal, as the bends may read it off a mesh of fine holes), the face
        // floor half as much again
        let wall = cylinder(0.003, 0.0033, 1, 0.0, 360.0, 126);
        let n = wall.count();
        let mut m = wall.and(&plane(0.02, 0.02, 1, 1).moved([0.15, 0.12, 0.0])).mesh();
        m.set_tolerance(2.2e-4).unwrap();
        let v = verdicts(&m, &(0..n).collect::<Vec<_>>(), FaceTol::ChordAtLeast(3.4e-4));
        let first = v.iter().find(|(_, r)| r.is_ok()).map(|(k, _)| *k);
        assert_eq!(first, Some(Kind::Cylinder), "coarse: {v:#?}");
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
