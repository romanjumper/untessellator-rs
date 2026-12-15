//! Exploring with several hypotheses at once ([`ExplorerNg`], an [`Explorer`]; rfc/0001-explorer-ng.md):
//! the walk grows a region from a seed facet as the classic walk does, and keeps a few candidate surfaces, each with
//! its bin of the region's facets it holds. Not in the painting's flow yet (no [`Exploring`] picks it): called
//! alone, by the tests, while the RFC is worked on. Every decision is recorded (Event::ExploreCheckpoint,
//! Event::ExploreHypothesis), so its order can be checked.

use super::super::fit_ng::{Uncertainty, fit_region_why, uncertainty_of};
use super::super::steps::{Change, Gate, Held, Missed, Via};
use super::proof_ng::{Shown, along, along_miss, arcs_seen, enough_for, profile_seen, uncut};
use super::*;

/// The region is checked (proofs, refits, births, starving, domination) each time it reaches a multiple of this many
/// facets, and at each level's end.
const CHECK_EVERY: usize = 12;
/// The walk's soft barrier: two facets side by side less alike than this (similarity::score).
const ALIKE: f64 = 0.7;
/// A hypothesis whose fit's uncertainty is below this is trusted: from a facet of its bin the walk's way is its own
/// test (a neighbour it holds no barrier, however unlike; one it does not a soft barrier, however alike), not ALIKE.
const TRUSTED_U: f64 = 0.1;
/// A hypothesis whose fit's uncertainty is past this loses to any that may win at or below it: its facets fix the
/// kind's curve too few times over (at 0.5, two places past the least that fix it, evenly spread), however it is
/// proven.
const SURE_U: f64 = 0.5;
/// The most hypotheses kept at once (at most 8: one bit each in a facet's mask).
const MAX_HYPS: usize = 4;
/// A piece of facets no hypothesis holds starts a birth at this many facets.
const SPAWN_MIN: usize = CURVED_SEED;
/// The most facets a fit is made on directly; past it, on a cloud of points sampled over them.
const FIT_ON_FACETS: usize = 64;
/// An unproven hypothesis is checked again once its bin has grown this many times since it last was.
const PROVE_GROWTH: f64 = 1.5;
/// A hypothesis holds a facet joining it within its hold limit (RFC 0003): its fit's deviation (the farthest
/// corner of the facets it was fitted on, at least the kind's tolerance) x DEV_TRUST^U, U its fit's uncertainty (x 100
/// fitted on points that barely fix it, x 10 half fixed), at least DEV_FIXED (fixed), and never under SHORT_REACH x
/// the tolerance.
const DEV_TRUST: f64 = 100.0;
const DEV_FIXED: f64 = 1.5;
/// A facet joining a bin this share of its hold limit off the surface or farther asks its hypothesis to be fitted
/// again at once; less as its uncertainty nears 1 (min(REFIT_SHARE, 1 − U): at U = 1, every facet).
const REFIT_SHARE: f64 = 0.5;
/// At a checkpoint, a hypothesis whose bin, measured on its own surface, would leave this share of its fit's
/// uncertainty or less is fitted again: its bin has grown into places its fit never saw (a clean surface, no facet far
/// enough off to ask it), and the refit's lower uncertainty tightens its hold limit.
const SETTLE_SHARE: f64 = 0.5;
/// The most rounds at the walk's end: each hypothesis whose bin gained facets since its last refit fitted again, the
/// region tested against it and the soft barriers it now holds reopened, the walk going on from them. A bound only,
/// for refits that keep moving a bin's edge.
const END_ROUNDS: usize = 8;
/// The most a hypothesis's fit may deviate, x the diagonal's tolerance (PREFLIGHT_DEV x the diagonal): no birth past
/// it, and one fitted again past it ends (Change::Deviated).
const DEV_DIAG: f64 = 100.0;
/// An unproven hypothesis's own following stops at this many times its bin at birth, until it is proven (above
/// PROVE_GROWTH squared, so it reaches its next check by its own growth).
const UNPROVEN_REACH: f64 = 3.0;
/// Facets joined beside a bin that fail it, with none joining it, that starve a hypothesis.
const STARVE_MISSES: usize = CHECK_EVERY;
/// A hypothesis is dominated when a larger proven one holds this share of its home piece's area.
const DOMINATED: f64 = 0.9;
/// The walk ends once this many times CHECK_EVERY facets have joined with no bin gaining (orphans alone keep no walk
/// alive).
const WALK_IDLE: usize = 2;
/// No soft barrier is crossed while the facets no hypothesis holds, and lying beside none's bin, pass this share of
/// the region: nothing holds what the walk keeps reaching.
const ORPHAN_SHARE: f64 = 0.5;
/// The checkpoint's phases, in their order, each recorded as it begins and ends (Event::Phase).
pub const PHASES: [&str; 5] =
    ["exploring: proofs and refits", "exploring: births", "exploring: starving", "exploring: domination and the slot limit", "exploring: following"];

/// A birth duplicating a live hypothesis of its kind (sharing this share of its bin) is not born.
const DUPLICATE: f64 = 0.9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Live,
    Starved,
    Ended,
}

/// A candidate surface and the region's facets it holds.
struct Hypothesis {
    id: usize,
    surface: Surface,
    proven: bool,
    /// The region's facets it holds, in the order they joined it.
    bin: Vec<usize>,
    /// A facet it was born on: its home piece is the piece of its bin holding it.
    home: usize,
    fitted_at: usize,
    checked_at: usize,
    born_with: usize,
    /// Its last fit's uncertainty (RFC 0003) and deviation (the farthest corner of the facets it was fitted on): its
    /// hold limit follows from them.
    unc: Uncertainty,
    dev: f64,
    /// The most its hold limit may be: the limit its last fit was taken under (at birth none, infinite). A limit that
    /// followed the deviation up would feed itself: the facets it lets in, farther off, raise the deviation.
    cap: f64,
    /// Whether a facet joined it far enough off it to ask it fitted again (REFIT_SHARE).
    due: bool,
    /// Facets its own following joined while unproven.
    followed: usize,
    /// Facets joined beside its bin that failed it, since it last gained one.
    misses: usize,
    /// Whether its bin gained a facet since the last checkpoint.
    gained: bool,
    /// Facets its bin gained since its last refit (joining, or taken in as the region was tested against a refit):
    /// more than none at the walk's end, it is fitted again and the walk goes on (END_ROUNDS).
    fresh: usize,
    /// Its bin's size at its last refit refused (usize::MAX: none since one taken): a refit forced for its fresh
    /// facets (starved, or at the walk's end) is not tried again on the same bin.
    refused_at: usize,
    state: State,
}

/// A fit the walk takes (Walk::try_fit): its surface, whether it is proven, its uncertainty (RFC 0003) and its deviation
/// (the farthest corner of the facets it was fitted on, model units).
#[derive(Clone, Copy, Debug)]
struct Fitted {
    surface: Surface,
    proven: bool,
    unc: Uncertainty,
    dev: f64,
}

impl Hypothesis {
    fn kind(&self) -> Kind {
        self.surface.kind()
    }

    fn open(&self) -> bool {
        self.state != State::Ended
    }
}

/// EXPLORING WITH SEVERAL HYPOTHESES (RFC 0001). The walk keeps its perimeter (the region's open neighbours) and takes
/// the one nearest the seed first (its centre's distance from the seed's), a neighbour less alike than ALIKE the facet
/// beside it a soft barrier (beside a trusted hypothesis's bin, TRUSTED_U: one failing its test), a level's end crossing the one of them nearest the seed; across no edge bending past
/// BEND_MAX, onto facets no region has. Each facet
/// joined is tested against every hypothesis kept (its corners and edges within the hypothesis's hold limit: its
/// fit's deviation x DEV_TRUST^U, U the fit's uncertainty) and goes into each bin it holds, or among the orphans; one
/// joining far enough off it (REFIT_SHARE of the limit) has it fitted again at once. At each checkpoint (CHECK_EVERY
/// facets, and each level's end), in this order: unproven hypotheses proof-checked as their bins grow (PROVE_GROWTH),
/// births on pieces of orphans (SPAWN_MIN), starving
/// (STARVE_MISSES), domination (DOMINATED) and the slot limit (MAX_HYPS), then each live hypothesis's following. The
/// walk ends with the frontier, after WALK_IDLE idle checkpoints, or at a soft barrier with too many orphans
/// (ORPHAN_SHARE). The winner: of those holding the seed, proven on their piece holding it, the simplest kind, then the
/// largest piece, then the first born; fitted once more on that piece. None: a plane on fewer facets, as the classic
/// walk's. No cloud returned: a region seeded with it builds its own.
#[derive(Clone, Copy, Debug, Default)]
pub struct ExplorerNg;

impl Explorer for ExplorerNg {
    fn explore(&self, seed: usize, mesh: &Mesh, owner: &[usize], face_tol: FaceTol, plane_tol: f64, watch: &Watch) -> Explored {
        let mut walk = Walk::new(seed, mesh, owner, face_tol, plane_tol, watch);
        let (surface, facets) = walk.run();
        Explored { surface, facets, cloud: Cloud::default() }
    }
}

/// A candidate of following: its farthest corner off the surface (bits), the facet, the bin facet beside it, the
/// bend between them (bits); the nearest first.
type Near = std::cmp::Reverse<(u64, usize, usize, u64)>;

/// The walk's state (see [`ExplorerNg`]).
struct Walk<'a, 'w, 'b> {
    seed: usize,
    mesh: &'a Mesh,
    owner: &'a [usize],
    face_tol: FaceTol,
    plane_tol: f64,
    watch: &'w Watch<'b>,
    /// The region, in join order.
    region: Vec<usize>,
    /// Each region facet's bits: one per hypothesis slot (Hypothesis::id modulo nothing: the slot is its index in
    /// `hyps` among the open ones, kept in `slot`).
    member: HashMap<usize, u8>,
    hyps: Vec<Hypothesis>,
    /// Each open hypothesis's slot (its bit), by its index in `hyps`.
    slot: Vec<Option<u8>>,
    orphans: Vec<usize>,
    /// Failed births: the piece's first facet (usize::MAX: all the orphans together) and its size then.
    tried: Vec<(usize, usize)>,
    frontier: std::collections::BinaryHeap<std::cmp::Reverse<(u64, usize, usize, u64)>>,
    soft: Vec<(usize, usize, f64)>,
    /// The region's size when a bin last gained.
    gained_at: usize,
}

impl<'a, 'w, 'b> Walk<'a, 'w, 'b> {
    fn new(seed: usize, mesh: &'a Mesh, owner: &'a [usize], face_tol: FaceTol, plane_tol: f64, watch: &'w Watch<'b>) -> Self {
        Walk {
            seed,
            mesh,
            owner,
            face_tol,
            plane_tol,
            watch,
            region: Vec::new(),
            member: HashMap::new(),
            hyps: Vec::new(),
            slot: Vec::new(),
            orphans: Vec::new(),
            tried: Vec::new(),
            frontier: std::collections::BinaryHeap::new(),
            soft: Vec::new(),
            gained_at: 0,
        }
    }

    fn tol(&self, kind: Kind) -> f64 {
        if kind == Kind::Plane { self.plane_tol } else { self.mesh.exact() }
    }

    /// How near two points along a surface of `kind` are one place (its fit's uncertainty): its holds limit when fixed.
    fn base_limit(&self, kind: Kind) -> f64 {
        SHORT_REACH * self.tol(kind)
    }

    /// Whether surface `s` holds facet `u`: its corners within SHORT_REACH x the kind's tolerance, its edges along it.
    fn holds(&self, u: usize, s: &Surface) -> bool {
        self.miss(u, s, SHORT_REACH * self.tol(s.kind())).is_none()
    }

    /// Why surface `s` does not hold facet `u` within `reach` (model units): its farthest corner off it, in the kind's
    /// tolerances, or how it does not lie along it; None: it holds it.
    fn miss(&self, u: usize, s: &Surface, reach: f64) -> Option<Missed> {
        let tol = self.tol(s.kind());
        let corner = corner_dist(u, self.mesh, s);
        if !(corner <= reach) {
            return Some(Missed::Corner(corner / tol));
        }
        along_miss(u, self.mesh, s, reach, self.face_tol)
    }

    /// Hypothesis `i`'s hold limit (RFC 0003, model units): its fit's deviation (at least the kind's tolerance) x
    /// DEV_TRUST^U, at least DEV_FIXED, and at least SHORT_REACH x the tolerance; never wider than before its last fit
    /// (Hypothesis::cap).
    fn hold_limit(&self, i: usize) -> f64 {
        let h = &self.hyps[i];
        self.hold_limit_of(h.kind(), h.unc.u, h.dev).min(h.cap)
    }

    /// Whether a fit's deviation `dev` is past the most any may have (DEV_DIAG x the diagonal's tolerance).
    fn strayed(&self, dev: f64) -> bool {
        !(dev <= DEV_DIAG * super::super::measurements::PREFLIGHT_DEV * self.mesh.diagonal)
    }

    /// The hold limit of a fit of `kind` with uncertainty `u` and deviation `dev` (hold_limit).
    fn hold_limit_of(&self, kind: Kind, u: f64, dev: f64) -> f64 {
        let tol = self.tol(kind);
        let times = DEV_TRUST.powf(u.clamp(0.0, 1.0)).max(DEV_FIXED);
        (times * dev.max(tol)).max(SHORT_REACH * tol)
    }

    /// Facet `u` against hypothesis `i` (its hold test, within its hold limit): Ok(whether it lies far
    /// enough off it to ask it fitted again: min(REFIT_SHARE, 1 − U) of the limit or more), or why not.
    fn hold_test(&self, u: usize, i: usize) -> Result<bool, Missed> {
        let h = &self.hyps[i];
        let limit = self.hold_limit(i);
        match self.miss(u, &h.surface, limit) {
            Some(why) => Err(why),
            None => Ok(corner_dist(u, self.mesh, &h.surface) >= REFIT_SHARE.min(1.0 - h.unc.u) * limit),
        }
    }

    /// Hypothesis `i`'s hold limit in tolerances of its kind, as the trace gives it.
    fn hold_limit_tols(&self, i: usize) -> f64 {
        self.hold_limit(i) / self.tol(self.hyps[i].kind())
    }

    /// How far facet `u`'s centre lies from the seed's: the walk takes its perimeter's nearest first.
    fn seed_distance(&self, u: usize) -> f64 {
        let m = self.mesh;
        norm(sub(m.centroids[u], m.centroids[self.seed]))
    }

    fn alike(&self, f: usize, u: usize) -> bool {
        super::super::similarity::score(self.mesh, f, u) >= ALIKE
    }

    /// Whether the walk's way from `f` to its neighbour `u` is a soft barrier: from a facet of a trusted hypothesis's
    /// bin (TRUSTED_U), a neighbour holding none of them; else a facet unlike `f`.
    fn gate_shut(&self, f: usize, u: usize) -> bool {
        let bits = self.member.get(&f).copied().unwrap_or(0);
        let mut trusted = false;
        for i in 0..self.hyps.len() {
            let Some(bit) = self.slot[i] else { continue };
            let h = &self.hyps[i];
            if bits & (1 << bit) == 0 || !h.open() || h.unc.u >= TRUSTED_U {
                continue;
            }
            if self.hold_test(u, i).is_ok() {
                return false;
            }
            trusted = true;
        }
        trusted || !self.alike(f, u)
    }

    /// The soft barriers met before that are none now (a hypothesis since trusted, holding the neighbour): back on
    /// the frontier.
    fn reopen(&mut self) {
        let t0 = self.watch.step_clock();
        let soft = std::mem::take(&mut self.soft);
        for &(u, f, angle) in self.watch.watched(&soft) {
            if self.inside(u) {
                continue;
            }
            if self.gate_shut(f, u) {
                self.soft.push((u, f, angle));
            } else {
                self.frontier.push(std::cmp::Reverse((self.seed_distance(u).to_bits(), u, f, angle.to_bits())));
            }
        }
        self.watch.worked("the soft barriers met tried again", soft.len(), t0);
    }

    fn inside(&self, u: usize) -> bool {
        self.member.contains_key(&u)
    }

    /// Whether the neighbour across edge `k` of `g` may join at all: no region's, not degenerate, no sharp bend.
    fn open_edge(&self, g: usize, k: usize) -> bool {
        let m = self.mesh;
        m.adjacency[g].get(k).is_some_and(|e| self.owner.get(e.neighbor) == Some(&usize::MAX) && !m.degenerate[e.neighbor] && e.angle <= BEND_MAX)
    }

    /// `g`'s open neighbours offered to the walk, by their steps.
    fn offer(&mut self, g: usize) {
        for k in 0..self.mesh.adjacency[g].len() {
            let e = &self.mesh.adjacency[g][k];
            let u = e.neighbor;
            if self.inside(u) {
                continue;
            }
            if !self.open_edge(g, k) {
                let why = match self.owner.get(u).copied() {
                    Some(o) if o != usize::MAX => Refused::Taken(o),
                    None => Refused::Taken(usize::MAX),
                    _ if self.mesh.degenerate[u] => Refused::Degenerate,
                    _ => Refused::Bend(e.angle),
                };
                self.watch.record_step(|| Event::ExploreRefused { facet: u, from: g, why });
                continue;
            }
            let angle = e.angle;
            self.frontier.push(std::cmp::Reverse((self.seed_distance(u).to_bits(), u, g, angle.to_bits())));
        }
    }

    fn record(&self, i: usize, change: Change, other: Option<usize>) {
        let h = &self.hyps[i];
        let (id, kind, bin, size) = (h.id, h.kind(), h.bin.len(), self.region.len());
        self.watch.record_coarse(|| Event::ExploreHypothesis { id, kind, change, other, bin, size });
        self.record_bin(i);
    }

    /// Hypothesis `i` as it is now, for a full recording (its bin's facets copied only when one is made).
    fn record_bin(&self, i: usize) {
        let Some(h) = self.hyps.get(i) else { return };
        self.watch.record_step(|| Event::ExploreBin {
            id: h.id,
            surface: h.surface,
            proven: h.proven,
            starved: h.state == State::Starved,
            ended: h.state == State::Ended,
            facets: h.bin.clone(),
            misses: h.misses,
            followed: h.followed,
            born_with: h.born_with,
            fitted_at: h.fitted_at,
            uncertainty: h.unc.u,
            n_eff: h.unc.n_eff,
            places: h.unc.places,
            deviation: h.dev,
            limit: self.hold_limit(i),
            due: h.due,
            fresh: h.fresh,
        });
    }

    /// Hypothesis `i`'s counters as facet `u` changed them (`joined`: into its bin), for a full recording.
    fn tally(&self, i: usize, u: usize, joined: bool) {
        let Some(h) = self.hyps.get(i) else { return };
        let (id, fresh, misses, followed, due) = (h.id, h.fresh, h.misses, h.followed, h.due);
        self.watch.record_step(|| Event::ExploreTally { id, facet: u, joined, fresh, misses, followed, due });
    }

    /// Why facet `u`, stepped to from `f` (`via`), joins hypothesis `i`'s bin, for a full recording: what let it past
    /// the soft barrier (gate_shut's own test) and its test's measures.
    fn admitted(&self, i: usize, u: usize, f: usize, via: Via) {
        self.watch.record_step(|| {
            let bits = self.member.get(&f).copied().unwrap_or(0);
            let mut gate = None;
            for j in 0..self.hyps.len() {
                let Some(bit) = self.slot[j] else { continue };
                let h = &self.hyps[j];
                if bits & (1 << bit) == 0 || !h.open() || h.unc.u >= TRUSTED_U {
                    continue;
                }
                if self.hold_test(u, j).is_ok() {
                    gate = Some(Gate::Trusted { id: h.id, uncertainty: h.unc.u });
                    break;
                }
                gate = Some(Gate::Untrusted);
            }
            let gate = gate.unwrap_or_else(|| Gate::Alike { score: super::super::similarity::score(self.mesh, f, u), least: ALIKE });
            let h = &self.hyps[i];
            let (limit, tol) = (self.hold_limit(i), self.tol(h.kind()));
            let a = along(u, self.mesh, &h.surface, limit, self.face_tol);
            let held = Held {
                corner: corner_dist(u, self.mesh, &h.surface),
                limit,
                tol,
                edge: a.edge,
                lean: a.lean_past,
                centre: a.centre,
                most: a.most,
                refit_at: REFIT_SHARE.min(1.0 - h.unc.u) * limit,
            };
            Event::ExploreAdmitted { id: h.id, facet: u, from: f, via, seed_distance: self.seed_distance(u), gate, held }
        });
    }

    /// Facet `u` joins the region (from `f`): into each open hypothesis's bin it holds, else among the orphans; a
    /// hypothesis it fails, beside its bin, misses it.
    fn join(&mut self, u: usize, f: usize, bend: f64, via: Via) -> bool {
        if self.inside(u) {
            return false;
        }
        self.watch.record_step(|| Event::ExploreReached { facet: u, from: f, bend: bend.max(0.0) });
        self.region.push(u);
        let mut bits = 0u8;
        for i in 0..self.hyps.len() {
            let Some(bit) = self.slot[i] else { continue };
            let tested = self.hold_test(u, i);
            if let Ok(due) = tested {
                self.admitted(i, u, f, via);
                bits |= 1 << bit;
                let h = &mut self.hyps[i];
                h.due |= due;
                h.bin.push(u);
                h.gained = true;
                h.fresh += 1;
                h.misses = 0;
                let starved = h.state == State::Starved;
                self.tally(i, u, true);
                if starved {
                    self.hyps[i].state = State::Live;
                    self.record(i, Change::Fed, None);
                }
            } else {
                if let Err(why) = tested {
                    let (id, limit) = (self.hyps[i].id, self.hold_limit_tols(i));
                    self.watch.record_step(|| Event::ExploreMissed { facet: u, id, why, limit });
                }
                if self.mesh.adjacency[u].iter().any(|e| self.member.get(&e.neighbor).is_some_and(|m| m & (1 << bit) != 0)) {
                    self.hyps[i].misses += 1;
                    self.tally(i, u, false);
                }
            }
        }
        self.member.insert(u, bits);
        if bits == 0 {
            self.orphans.push(u);
        }
        let size = self.region.len();
        self.watch.record_step(|| Event::ExploreJoined { facet: u, size });
        self.offer(u);
        true
    }

    /// The piece of `facets` (connected through the mesh's edges) holding `from`: in the order reached.
    fn piece(&self, facets: &[usize], from: usize) -> Vec<usize> {
        let set: HashSet<usize> = self.watch.watched(facets).copied().collect();
        if !set.contains(&from) {
            return Vec::new();
        }
        let mut seen = HashSet::from([from]);
        let mut out = vec![from];
        let mut k = 0;
        while let Some(&f) = out.get(k) {
            k += 1;
            if self.watch.ticks(1) {
                break;
            }
            for e in &self.mesh.adjacency[f] {
                if set.contains(&e.neighbor) && seen.insert(e.neighbor) {
                    out.push(e.neighbor);
                }
            }
        }
        out
    }

    fn area(&self, facets: &[usize]) -> f64 {
        self.watch.watched(facets).map(|&f| self.mesh.areas[f]).sum()
    }

    /// The facets a fit on `tris` is made on: themselves up to FIT_ON_FACETS, else a cloud sampled over them.
    fn fit_on(&self, tris: &[usize]) -> Vec<usize> {
        if tris.len() <= FIT_ON_FACETS {
            tris.to_vec()
        } else {
            let most = if tris.len() > 512 { 64 } else { 32 };
            Cloud::sample(self.mesh, tris, most, self.watch).facets
        }
    }

    /// Kind `kind` fitted on `tris` (as fit_on gives them): the surface, whether it is proven (its profile and its
    /// largest arc seen), its uncertainty (on every facet given) and deviation (on those fitted on), when the facets
    /// show enough of the kind, it is plausible, it cuts no facet and holds every facet: within the base reach
    /// (SHORT_REACH x the tolerance), or for a bin fitted again (`again`: its hypothesis's hold limit now) within the
    /// new fit's own hold limit, no wider than that (a bin takes its facets within its hypothesis's limit, past the
    /// base reach where its uncertainty is high: held to the base reach its refit would never be taken).
    fn try_fit(&self, kind: Kind, tris: &[usize], again: Option<f64>) -> Option<Fitted> {
        let t0 = self.watch.step_clock();
        let on = self.fit_on(tris);
        let reach = self.base_limit(kind);
        let mut far = 0.0;
        // what the facets show of the kind, on all of them: a cloud sampled over them (past FIT_ON_FACETS) is scattered
        // facets sharing no corner, no patch, and shows none of any curved kind's
        let enough = enough_for(kind, tris, Shown::Patch, self.mesh, self.watch);
        self.watch.worked("what the facets show of the kind", tris.len(), t0);
        let (out, why) = if !enough {
            (None, "too few to tell: the facets show too little of the kind")
        } else {
            // its uncertainty on every facet given, not only on those fitted on (a cloud of them past FIT_ON_FACETS)
            let begun = self.watch.step_clock();
            let fitted = fit_region_why(kind, &on, self.mesh, reach, self.watch);
            let (ok, said) = match &fitted {
                Ok(_) => (true, "fitted"),
                Err(_) => (false, "too few to tell: the fitter found none"),
            };
            self.watch.record_coarse(|| Event::Fitted { kind, on: on.len(), ok, why: said, took: (self.watch.step_clock() - begun).max(0.0) });
            let checked = self.watch.step_clock();
            let fitted = fitted.map(|f| {
                let unc = if on.len() == tris.len() { f.uncertainty } else { uncertainty_of(&f.surface, tris, self.mesh, reach, self.watch) };
                (f, unc)
            });
            let judged = match fitted {
                Err(_) => (None, "too few to tell: the fitter found none"),
                Ok((f, _)) if !super::super::measurements::surface_plausible(&f.surface, self.mesh) => (None, "implausible"),
                Ok((f, _)) if !uncut(&f.surface, tris, self.mesh, self.watch) => (None, "misfit: it cuts through a facet"),
                Ok((f, unc)) => {
                    let measured = self.watch.watched(&on).map(|&u| corner_dist(u, self.mesh, &f.surface)).fold(0.0, f64::max);
                    far = measured / self.tol(kind);
                    // a plane's deviation at least the diagonal's tolerance (PREFLIGHT_DEV x the diagonal): an exact
                    // plane's facets lie on it to their rounding, a zero deviation no measure of what it may hold (its
                    // limit, x 100^U, from that bar, not from nothing)
                    let dev =
                        if kind == Kind::Plane { measured.max(super::super::measurements::PREFLIGHT_DEV * self.mesh.diagonal) } else { measured };
                    let reach = again.map_or(self.base_limit(kind), |limit| self.hold_limit_of(kind, unc.u, dev).min(limit));
                    if !self.watch.watched(tris).all(|&u| self.miss(u, &f.surface, reach).is_none()) {
                        (None, "misfit: off a facet it was fitted on")
                    } else {
                        let proven = kind == Kind::Plane || self.proven(&f.surface, tris);
                        (Some(Fitted { surface: f.surface, proven, unc, dev }), if proven { "held, proven" } else { "held, not proven" })
                    }
                }
            };
            if ok {
                self.watch.worked("the fit checked on its facets", tris.len(), checked);
            }
            judged
        };
        let size = self.region.len();
        self.watch.record_coarse(|| Event::ExploreFit {
            kind,
            size,
            on: on.len(),
            far,
            away: 0,
            alive: out.is_some(),
            why,
            took: (self.watch.step_clock() - t0).max(0.0),
        });
        out
    }

    /// Whether `s`'s shape shows in `tris`: its profile circle and its largest arc (a plane always).
    fn proven(&self, s: &Surface, tris: &[usize]) -> bool {
        s.kind() == Kind::Plane || (profile_seen(s, tris, self.mesh, self.watch) && arcs_seen(s, tris, self.mesh, self.watch))
    }

    fn open_count(&self) -> usize {
        self.hyps.iter().filter(|h| h.open()).count()
    }

    fn end(&mut self, i: usize, change: Change, other: Option<usize>) {
        // ended first: its snapshot says so
        self.hyps[i].state = State::Ended;
        self.record(i, change, other);
        if let Some(bit) = self.slot[i].take() {
            for m in self.watch.watched(self.member.values_mut()) {
                *m &= !(1 << bit);
            }
        }
        self.recount_orphans();
    }

    fn recount_orphans(&mut self) {
        let member = &self.member;
        self.orphans = self.watch.watched(&self.region).copied().filter(|u| member.get(u) == Some(&0)).collect();
    }

    /// Surface `s` taken by hypothesis `i`: every region facet tested against it again, its bin and bit rebuilt.
    fn retest(&mut self, i: usize) {
        let Some(bit) = self.slot[i] else { return };
        let t0 = self.watch.step_clock();
        let s = self.hyps[i].surface;
        let (id, reach, limit) = (self.hyps[i].id, self.hold_limit(i), self.hold_limit_tols(i));
        let mut bin = Vec::new();
        let mut gained = 0;
        for k in self.watch.indices(self.region.len()) {
            let u = self.region[k];
            let why = self.miss(u, &s, reach);
            let on = why.is_none();
            if let Some(m) = self.member.get_mut(&u) {
                if on && *m & (1 << bit) == 0 {
                    gained += 1;
                }
                if let Some(why) = why.filter(|_| *m & (1 << bit) != 0) {
                    self.watch.record_step(|| Event::ExploreMissed { facet: u, id, why, limit });
                }
                if on {
                    *m |= 1 << bit;
                } else {
                    *m &= !(1 << bit);
                }
            }
            if on {
                bin.push(u);
            }
        }
        self.hyps[i].bin = bin;
        self.hyps[i].fresh += gained;
        self.recount_orphans();
        self.watch.worked("the region's facets tested against a hypothesis's new surface", self.region.len(), t0);
    }

    /// A hypothesis born of `surface`, its bin every region facet it holds: its index, or None with no slot free.
    fn born(&mut self, fitted: Fitted, home: usize) -> Option<usize> {
        let Fitted { surface, proven, unc, dev } = fitted;
        let used: Vec<u8> = self.slot.iter().flatten().copied().collect();
        let bit = (0..8u8).find(|b| !used.contains(b))?;
        let i = self.hyps.len();
        self.hyps.push(Hypothesis {
            id: i,
            surface,
            proven,
            bin: Vec::new(),
            home,
            fitted_at: 0,
            checked_at: 0,
            born_with: 0,
            unc,
            dev,
            cap: f64::INFINITY,
            due: false,
            followed: 0,
            misses: 0,
            gained: true,
            fresh: 0,
            refused_at: usize::MAX,
            state: State::Live,
        });
        self.slot.push(Some(bit));
        self.retest(i);
        let h = &mut self.hyps[i];
        (h.fitted_at, h.checked_at, h.born_with, h.fresh) = (h.bin.len(), h.bin.len(), h.bin.len(), 0);
        self.record(i, Change::Born, None);
        if proven {
            self.record(i, Change::Proven, None);
        }
        Some(i)
    }

    /// The pieces of orphans, each in join order, the largest first (ties: the first joined).
    fn orphan_pieces(&self) -> Vec<Vec<usize>> {
        let t0 = self.watch.step_clock();
        let mut left: Vec<usize> = self.orphans.clone();
        let order: HashMap<usize, usize> = self.watch.watched(self.region.iter().enumerate()).map(|(k, &u)| (u, k)).collect();
        let mut pieces = Vec::new();
        while let Some(&first) = left.first() {
            if self.watch.stopped() {
                break;
            }
            let piece = self.piece(&left, first);
            let set: HashSet<usize> = self.watch.watched(&piece).copied().collect();
            left = self.watch.watched(&left).copied().filter(|u| !set.contains(u)).collect();
            let mut piece = piece;
            piece.sort_by_key(|u| order.get(u).copied().unwrap_or(usize::MAX));
            pieces.push(piece);
        }
        pieces.sort_by(|a, b| b.len().cmp(&a.len()).then(a[0].cmp(&b[0])));
        self.watch.worked("the pieces of facets no hypothesis holds found", self.orphans.len(), t0);
        pieces
    }

    /// Births on each piece of orphans of SPAWN_MIN facets (with no hypothesis open, on any of two), or smaller with
    /// its ring of region facets CURVED_SEED (a curved kind's only try there): first the piece offered to each open
    /// hypothesis beside it (extend); taken by none, every kind holding the piece's first FIT_ON_FACETS facets, unless
    /// one of its kind open holds as much (DUPLICATE). A piece neither taken nor born on is not tried again until it
    /// has doubled. Orphans in several pieces are tried once more all together, for the curved kinds only: a
    /// hypothesis holding facets between them (a plane on one strip of a curve's faceting) parts what one curve holds.
    fn spawn(&mut self) {
        let none_open = self.open_count() == 0;
        let least = if none_open { 2 } else { SPAWN_MIN };
        let mut pieces = self.orphan_pieces();
        let parted = pieces.len();
        if parted > 1 {
            pieces.push(self.orphans.clone());
        }
        for (k, piece) in pieces.into_iter().enumerate() {
            if self.watch.stopped() {
                break;
            }
            let first = piece[0];
            let key = if k == parted { usize::MAX } else { first };
            if (piece.len() < least && k != parted)
                || piece.len() < 2
                || self.tried.iter().any(|&(f, n)| f == key && piece.len() < 2 * n)
                || self.member.get(&first) != Some(&0)
            {
                continue;
            }
            let on: Vec<usize> = piece.iter().copied().take(FIT_ON_FACETS).collect();
            // the piece and the ring of region facets round it: a curved kind's second try, where the piece alone
            // shows too little of it (one strip of a curve's faceting is flat)
            let ringed: Vec<usize> = {
                let set: HashSet<usize> = on.iter().copied().collect();
                let mut ring: Vec<usize> = Vec::new();
                for &f in &on {
                    for e in &self.mesh.adjacency[f] {
                        let u = e.neighbor;
                        if self.inside(u) && !set.contains(&u) && !ring.contains(&u) {
                            ring.push(u);
                        }
                    }
                }
                on.iter().copied().chain(ring).take(FIT_ON_FACETS).collect()
            };
            // all the orphans together: no patch (no plane born on them)
            let small = piece.len() < least || k == parted;
            if small && ringed.len() < CURVED_SEED {
                continue;
            }
            // the curved hypotheses beside it first: a curve fitted on one strip of its faceting is any of several (a
            // band of a torus is one of a cone's and of a sphere's too), the strip beside it telling which; a plane
            // its facets determine, the piece beside it already off it
            let mut taken = false;
            for i in 0..self.hyps.len() {
                if self.hyps[i].open() && self.hyps[i].kind().curved() && self.borders(i, &piece) {
                    taken |= self.extend(i, &piece);
                }
            }
            if taken || self.pruned_at_once(&piece) {
                continue;
            }
            for &kind in &KINDS {
                // one past the limit at most: the prune that follows keeps the best (a hypothesis born late on what
                // the first ones, proven on few facets, fail is no worse for being late)
                if self.open_count() > MAX_HYPS {
                    break;
                }
                let tries: Vec<&[usize]> = match (kind.curved(), on.len() < CURVED_SEED) {
                    (false, _) if small => continue,
                    (false, _) => vec![&on],
                    (true, false) => vec![&on, &ringed],
                    (true, true) => vec![&ringed],
                };
                let Some(fitted) = tries
                    .into_iter()
                    .filter(|tris| !kind.curved() || tris.len() >= CURVED_SEED)
                    .find_map(|tris| self.try_fit(kind, tris, None).filter(|f| !self.strayed(f.dev)))
                else {
                    continue;
                };
                // the same surface again: one of its kind holding as much of the region
                let t0 = self.watch.step_clock();
                let s = fitted.surface;
                let held: Vec<usize> = self.watch.watched(&self.region).copied().filter(|&u| self.holds(u, &s)).collect();
                let twin = self.hyps.iter().any(|h| {
                    h.open() && h.kind() == kind && {
                        let theirs: HashSet<usize> = self.watch.watched(&h.bin).copied().collect();
                        self.watch.watched(&held).filter(|u| theirs.contains(u)).count() as f64 >= DUPLICATE * held.len().max(h.bin.len()) as f64
                    }
                });
                self.watch.worked("a birth compared with the hypotheses of its kind", held.len(), t0);
                if twin {
                    continue;
                }
                self.born(fitted, first);
            }
            // born on or not, tried: a birth the prune ends at once leaves the piece to its orphans again, not to be
            // tried before it has doubled; but only once every kind could be tried on it (a piece too small for a
            // curved kind is tried again as it grows)
            if ringed.len() >= CURVED_SEED {
                self.tried.retain(|&(f, _)| f != key);
                self.tried.push((key, piece.len()));
            }
        }
    }

    /// Whether a birth on `piece` would be the one the slot limit ends at once (prune): the slots full of proven
    /// hypotheses, each home piece larger than it by area.
    fn pruned_at_once(&self, piece: &[usize]) -> bool {
        if self.open_count() < MAX_HYPS {
            return false;
        }
        let area = self.area(piece);
        self.hyps.iter().filter(|h| h.open()).all(|h| h.proven && self.area(&self.piece(&h.bin, h.home)) > area)
    }

    /// Whether a facet of `piece` lies beside one of hypothesis `i`'s bin.
    fn borders(&self, i: usize, piece: &[usize]) -> bool {
        let Some(bit) = self.slot[i] else { return false };
        self.watch.watched(piece).any(|&u| self.mesh.adjacency[u].iter().any(|e| self.member.get(&e.neighbor).is_some_and(|m| m & (1 << bit) != 0)))
    }

    /// Hypothesis `i` fitted again on its bin and `piece`: taken where the new surface holds every facet of both (a
    /// proven one only proven still), the piece then in its bin. Whether it was taken.
    fn extend(&mut self, i: usize, piece: &[usize]) -> bool {
        let h = &self.hyps[i];
        let (kind, was_proven) = (h.kind(), h.proven);
        let tris: Vec<usize> = self.watch.watched(&h.bin).chain(piece).copied().collect();
        let Some(fitted) = self.try_fit(kind, &tris, None) else { return false };
        if self.strayed(fitted.dev) {
            self.end(i, Change::Deviated, None);
            return false;
        }
        let proven = fitted.proven;
        if was_proven && !proven {
            return false;
        }
        self.take(i, fitted);
        self.retest(i);
        let h = &mut self.hyps[i];
        (h.state, h.misses, h.gained, h.fitted_at) = (State::Live, 0, true, h.bin.len());
        self.record(i, Change::Extended, None);
        if proven && !was_proven {
            let h = &mut self.hyps[i];
            (h.proven, h.checked_at) = (true, h.bin.len());
            self.record(i, Change::Proven, None);
        }
        true
    }

    /// Each unproven hypothesis whose bin grew PROVE_GROWTH times since last checked (or whose following reached
    /// its cap), checked again on its bin.
    fn prove(&mut self, i: usize) {
        let h = &self.hyps[i];
        let cap = (UNPROVEN_REACH * h.born_with.max(1) as f64) as usize;
        if h.proven || !h.open() || ((h.bin.len() as f64) < PROVE_GROWTH * h.checked_at.max(1) as f64 && h.followed < cap) {
            return;
        }
        let t0 = self.watch.step_clock();
        let proven = self.proven(&h.surface, &h.bin);
        self.watch.worked("a hypothesis's proof looked for in its bin", h.bin.len(), t0);
        let h = &mut self.hyps[i];
        h.checked_at = h.bin.len();
        if proven {
            h.proven = true;
            self.record(i, Change::Proven, None);
        }
    }

    /// Fit `fitted` taken by hypothesis `i`: its surface, uncertainty and deviation, its hold limit with them, tighter or
    /// as it was (Hypothesis::cap).
    fn take(&mut self, i: usize, fitted: Fitted) {
        let cap = self.hold_limit(i);
        let h = &mut self.hyps[i];
        (h.surface, h.unc, h.dev, h.cap) = (fitted.surface, fitted.unc, fitted.dev, cap);
    }

    /// Hypothesis `i`, if a facet joined it far enough off it (`due`, REFIT_SHARE), fitted again on its bin: the new
    /// surface taken when it holds every facet of the bin (and, proven before, it still is), the region tested
    /// against it again; an unproven one whose own kind holds its bin no longer ends.
    fn refit(&mut self, i: usize) {
        let h = &self.hyps[i];
        if !h.open() || !h.due {
            return;
        }
        let (kind, bin, was_proven, limit) = (h.kind(), h.bin.clone(), h.proven, self.hold_limit(i));
        let h = &mut self.hyps[i];
        h.due = false;
        match self.try_fit(kind, &bin, Some(limit)) {
            Some(fitted) if self.strayed(fitted.dev) => self.end(i, Change::Deviated, None),
            Some(fitted) if fitted.proven || !was_proven => {
                let proven = fitted.proven;
                // taken: the facets it gained so far seen by it (those its region test takes in now counted afresh)
                let h = &mut self.hyps[i];
                (h.fitted_at, h.fresh, h.refused_at) = (bin.len(), 0, usize::MAX);
                self.take(i, fitted);
                self.retest(i);
                self.record(i, Change::Refitted, None);
                // starved, and the refit took facets in: live again, its following trying its border afresh
                let h = &mut self.hyps[i];
                if h.state == State::Starved && h.fresh > 0 {
                    (h.state, h.misses) = (State::Live, 0);
                    self.record(i, Change::Fed, None);
                }
                if proven && !was_proven {
                    self.hyps[i].proven = true;
                    self.hyps[i].checked_at = self.hyps[i].bin.len();
                    self.record(i, Change::Proven, None);
                }
            }
            None if !was_proven => self.end(i, Change::Refuted, None),
            _ => {
                // refused: its gained facets still unseen by its fit
                self.hyps[i].refused_at = bin.len();
                self.record(i, Change::RefitRefused, None);
            }
        }
    }

    /// Hypothesis `i`, its bin grown since its last fit: a refit due when the bin's own uncertainty on its surface is
    /// SETTLE_SHARE of its fit's or less, or when it is starved with facets its fit has not seen (refitted on them it
    /// may hold facets beside its bin it missed: fed again, its following tries them).
    fn settle(&mut self, i: usize) {
        let h = &self.hyps[i];
        if h.state == State::Starved && h.fresh > 0 {
            if h.refused_at != h.bin.len() {
                self.hyps[i].due = true;
            }
            return;
        }
        if !h.open() || h.due || h.unc.u <= 0.0 || h.bin.len() <= h.fitted_at || h.refused_at == h.bin.len() {
            return;
        }
        let t0 = self.watch.step_clock();
        let reach = self.base_limit(h.kind());
        let now = uncertainty_of(&h.surface, &h.bin, self.mesh, reach, self.watch);
        self.watch.worked("a grown bin's uncertainty measured", h.bin.len(), t0);
        if now.u <= SETTLE_SHARE * h.unc.u {
            self.hyps[i].due = true;
        }
    }

    /// At the walk's end: each open hypothesis whose bin gained facets since its last refit fitted again (its region
    /// tested against it), then the soft barriers it now holds reopened. Whether any was.
    fn end_round(&mut self) -> bool {
        let mut any = false;
        for h in self.hyps.iter_mut().filter(|h| h.open() && h.fresh > 0 && h.refused_at != h.bin.len()) {
            h.due = true;
            any = true;
        }
        if any {
            self.refit_due();
            self.reopen();
        }
        any
    }

    /// Every hypothesis a facet asked fitted again (refit), in birth order.
    fn refit_due(&mut self) {
        for i in 0..self.hyps.len() {
            if self.hyps[i].due {
                self.refit(i);
            }
        }
    }

    /// Hypotheses missing STARVE_MISSES facets beside their bins with none joining: starved.
    fn starve(&mut self) {
        for i in 0..self.hyps.len() {
            if self.hyps[i].state == State::Live && self.hyps[i].misses >= STARVE_MISSES {
                self.hyps[i].state = State::Starved;
                self.record(i, Change::Starved, None);
            }
        }
    }

    /// Domination (a larger proven hypothesis holding DOMINATED of one's home piece by area ends it, unless it is the
    /// less sure past SURE_U: may_dominate), then the slot limit (past MAX_HYPS, the unproven first, then those past
    /// SURE_U, the smallest home piece first).
    fn prune(&mut self) {
        let t0 = self.watch.step_clock();
        let homes: Vec<(Vec<usize>, f64)> = (0..self.hyps.len())
            .map(|i| {
                let h = &self.hyps[i];
                if !h.open() {
                    return (Vec::new(), 0.0);
                }
                let p = self.piece(&h.bin, h.home);
                let a = self.area(&p);
                (p, a)
            })
            .collect();
        self.watch.worked("each hypothesis's home piece found", self.open_count(), t0);
        for a in 0..self.hyps.len() {
            if !self.hyps[a].open() || homes[a].1 <= 0.0 {
                continue;
            }
            let by = (0..self.hyps.len()).find(|&b| {
                b != a
                    && self.hyps[b].open()
                    && self.hyps[b].proven
                    && homes[b].1 > homes[a].1
                    && may_dominate(self.hyps[b].unc.u, self.hyps[a].unc.u)
                    && {
                        let s = self.hyps[b].surface;
                        let held: f64 = self.watch.watched(&homes[a].0).filter(|&&u| self.holds(u, &s)).map(|&u| self.mesh.areas[u]).sum();
                        held >= DOMINATED * homes[a].1
                    }
            });
            if let Some(b) = by {
                let other = self.hyps[b].id;
                self.end(a, Change::Dominated, Some(other));
            }
        }
        while self.open_count() > MAX_HYPS {
            let Some(i) = (0..self.hyps.len()).filter(|&i| self.hyps[i].open()).min_by(|&a, &b| {
                let sure = |i: usize| self.hyps[i].unc.u <= SURE_U;
                self.hyps[a].proven.cmp(&self.hyps[b].proven).then(sure(a).cmp(&sure(b))).then(homes[a].1.total_cmp(&homes[b].1)).then(a.cmp(&b))
            }) else {
                break;
            };
            self.end(i, Change::Pruned, None);
        }
    }

    /// Each live hypothesis followed along its surface, in birth order: the open neighbours of its bin it holds, the
    /// nearest its surface first (its farthest corner off it), each joining unless its gate is shut (gate_shut), its own
    /// open neighbours then offered as well (an unproven one's growth capped at UNPROVEN_REACH x its bin at birth), until
    /// none is left. A barrier waits for the level's end, as scouting's. A refit moves the surface: the candidates
    /// gathered again from the retested bin.
    fn follow(&mut self) {
        let mut charge = self.watch.charge("following's candidates");
        for i in 0..self.hyps.len() {
            if self.hyps[i].state != State::Live {
                continue;
            }
            let (t0, size) = (self.watch.step_clock(), self.region.len());
            let mut near = self.near_of(i);
            let mut popped = 0usize;
            loop {
                let h = &self.hyps[i];
                let cap = (UNPROVEN_REACH * h.born_with.max(1) as f64) as usize;
                if h.state != State::Live || (!h.proven && h.bin.len() >= cap) || self.watch.ticks(1) {
                    break;
                }
                popped += 1;
                if charge.at(popped, || near.len() * std::mem::size_of::<Near>()) {
                    break;
                }
                let Some(std::cmp::Reverse((_, u, f, angle))) = near.pop() else { break };
                if self.inside(u) || self.gate_shut(f, u) || self.hold_test(u, i).is_err() {
                    continue;
                }
                if self.join(u, f, f64::from_bits(angle), Via::Followed) && !self.hyps[i].proven {
                    self.hyps[i].followed += 1;
                    self.tally(i, u, false);
                }
                // asked fitted again: at once, and the candidates gathered again round its rebuilt bin
                if self.hyps[i].due {
                    self.refit(i);
                    near = self.near_of(i);
                } else if self.member.get(&u).is_some_and(|&m| self.slot[i].is_some_and(|bit| m & (1 << bit) != 0)) {
                    self.near_of_into(i, u, &mut near);
                }
            }
            self.watch.worked("a hypothesis grown by its surface", self.region.len() - size, t0);
            if self.watch.stopped() {
                return;
            }
            self.refit_due();
        }
    }

    /// The open neighbours of hypothesis `i`'s bin its surface holds, keyed by their farthest corner off it.
    fn near_of(&self, i: usize) -> std::collections::BinaryHeap<Near> {
        let mut near = std::collections::BinaryHeap::new();
        if let Some(h) = self.hyps.get(i) {
            let t0 = self.watch.step_clock();
            for &f in self.watch.watched(&h.bin) {
                self.near_of_into(i, f, &mut near);
            }
            self.watch.worked("the neighbours of a bin its surface holds gathered", h.bin.len(), t0);
        }
        near
    }

    /// Facet `f`'s open neighbours hypothesis `i`'s surface holds, onto `near` by their farthest corner off it.
    fn near_of_into(&self, i: usize, f: usize, near: &mut std::collections::BinaryHeap<Near>) {
        let Some(h) = self.hyps.get(i) else { return };
        for k in 0..self.mesh.adjacency[f].len() {
            let e = &self.mesh.adjacency[f][k];
            let u = e.neighbor;
            if self.inside(u) || !self.open_edge(f, k) || self.hold_test(u, i).is_err() {
                continue;
            }
            let d = corner_dist(u, self.mesh, &h.surface);
            let d = if d >= 0.0 { d } else { f64::INFINITY };
            near.push(std::cmp::Reverse((d.to_bits(), u, f, e.angle.to_bits())));
        }
    }

    /// The checkpoint, in the RFC's order: proofs and refits (birth order), births, starving, domination and the slot
    /// limit, following. Whether any bin gained since the last.
    fn checkpoint(&mut self) -> bool {
        let (size, live, orphans) = (self.region.len(), self.open_count(), self.orphans.len());
        self.watch.record_coarse(|| Event::ExploreCheckpoint { size, live, orphans });
        // each open hypothesis as the joins since the last checkpoint left it
        for i in 0..self.hyps.len() {
            if self.hyps[i].open() {
                self.record_bin(i);
            }
        }
        phase(self.watch, PHASES[0], true);
        for i in 0..self.hyps.len() {
            if self.watch.stopped() {
                return false;
            }
            self.prove(i);
            self.settle(i);
            self.refit(i);
        }
        phase(self.watch, PHASES[0], false);
        let before = self.hyps.len();
        phase(self.watch, PHASES[1], true);
        self.spawn();
        phase(self.watch, PHASES[1], false);
        phase(self.watch, PHASES[2], true);
        self.starve();
        phase(self.watch, PHASES[2], false);
        phase(self.watch, PHASES[3], true);
        self.prune();
        phase(self.watch, PHASES[3], false);
        phase(self.watch, PHASES[4], true);
        self.follow();
        phase(self.watch, PHASES[4], false);
        let gained = self.hyps.len() > before || self.hyps.iter().any(|h| h.open() && h.gained);
        for h in &mut self.hyps {
            h.gained = false;
        }
        gained
    }

    /// Whether a soft barrier may be crossed: the orphans beside no open bin no more than ORPHAN_SHARE of the region.
    /// Only the orphans of pieces births were tried on twice count (2 x SPAWN_MIN facets: tried at SPAWN_MIN, then
    /// again doubled): a fit on the fewest facets a kind needs is a poor test (a torus is not found on six of its own
    /// facets), so a smaller piece's facets are none that nothing holds yet.
    fn may_cross(&self) -> bool {
        if self.orphans.len() < 2 * SPAWN_MIN {
            return true;
        }
        let beside = |u: usize| self.mesh.adjacency[u].iter().any(|e| self.member.get(&e.neighbor).is_some_and(|&m| m != 0));
        let far: usize =
            self.orphan_pieces().iter().filter(|p| p.len() >= 2 * SPAWN_MIN).map(|p| self.watch.watched(p).filter(|&&u| !beside(u)).count()).sum();
        (far as f64) <= ORPHAN_SHARE * self.region.len() as f64
    }

    /// The walk, then the winner.
    fn run(&mut self) -> (Surface, Vec<usize>) {
        let t = self.seed;
        self.watch.record_coarse(|| Event::ExploreBegun { seed: t });
        self.member.insert(t, 0);
        self.region.push(t);
        self.orphans.push(t);
        self.offer(t);
        let mut next = CHECK_EVERY;
        let mut rounds = 0;
        let mut charge = self.watch.charge("exploring's hypotheses");
        loop {
            let mut paused = false;
            let (t0, size) = (self.watch.step_clock(), self.region.len());
            while let Some(std::cmp::Reverse((_, u, f, angle))) = self.frontier.pop() {
                if self.watch.ticks(1) {
                    break;
                }
                if self.inside(u) {
                    continue;
                }
                let angle = f64::from_bits(angle);
                if self.gate_shut(f, u) {
                    self.soft.push((u, f, angle));
                    continue;
                }
                if self.join(u, f, angle, Via::Scouted) {
                    self.refit_due();
                    if self.region.len() >= next {
                        paused = true;
                        break;
                    }
                }
            }
            self.watch.worked("the frontier walked, the facet nearest the seed first", self.region.len() - size, t0);
            if self.watch.stopped() {
                break;
            }
            next = (self.region.len() / CHECK_EVERY + 1) * CHECK_EVERY;
            let bytes = self.region.len() * (2 * std::mem::size_of::<usize>() + 1 + self.hyps.len() * std::mem::size_of::<usize>());
            if charge.set(bytes) {
                break;
            }
            if self.checkpoint() {
                self.gained_at = self.region.len();
            } else if self.region.len() >= self.gained_at + WALK_IDLE * CHECK_EVERY {
                if rounds < END_ROUNDS && self.end_round() {
                    rounds += 1;
                    // the walk's way from the facets reopened, as from new ones
                    self.gained_at = self.region.len();
                    continue;
                }
                break;
            }
            self.reopen();
            if paused || !self.frontier.is_empty() {
                continue;
            }
            // the level's end: the soft barrier nearest the seed crossed, unless too many orphans
            self.soft.retain(|b| !self.member.contains_key(&b.0));
            if self.soft.is_empty() || !self.may_cross() {
                if rounds < END_ROUNDS && self.end_round() {
                    rounds += 1;
                    continue;
                }
                break;
            }
            let best = self.watch.indices(self.soft.len()).min_by(|&a, &b| {
                let (ua, fa, _) = self.soft[a];
                let (ub, fb, _) = self.soft[b];
                self.seed_distance(ua).total_cmp(&self.seed_distance(ub)).then(ua.cmp(&ub)).then(fa.cmp(&fb))
            });
            let Some(k) = best else { break };
            let (u, f, angle) = self.soft.swap_remove(k);
            self.join(u, f, angle, Via::Crossed);
            self.refit_due();
        }
        drop(charge);
        let (surface, facets) = if self.watch.stopped() { (self.own_plane(), vec![t]) } else { self.winner() };
        self.watch.record_coarse(|| Event::ExploreEnded { seed: t, kind: surface.kind(), facets: facets.len(), grown: self.region.len() });
        (surface, facets)
    }

    fn own_plane(&self) -> Surface {
        let t = self.seed;
        Surface::Plane { origin: self.mesh.centroids[t], normal: self.mesh.normals[t] }
    }

    /// The winner (see [`ExplorerNg`]): its surface, fitted once more on its seed piece, and that piece, sorted.
    fn winner(&mut self) -> (Surface, Vec<usize>) {
        let t = self.seed;
        let t0 = self.watch.step_clock();
        let mut cands: Vec<(usize, Vec<usize>, Candidate)> = Vec::new();
        for i in 0..self.hyps.len() {
            let h = &self.hyps[i];
            if !h.open() {
                continue;
            }
            let piece = self.piece(&h.bin, t);
            if piece.is_empty() {
                continue;
            }
            let proven = h.proven || self.proven(&h.surface, &piece);
            let c = Candidate { kind: h.kind(), proven, u: h.unc.u, area: self.area(&piece) };
            cands.push((i, piece, c));
        }
        let ranked: Vec<Candidate> = cands.iter().map(|c| c.2).collect();
        self.watch.worked("the hypotheses open at the end compared, on their pieces holding the seed", ranked.len(), t0);
        if let Some((i, piece, _)) = best_candidate(&ranked).and_then(|k| cands.into_iter().nth(k)) {
            let kind = self.hyps[i].kind();
            let surface = match self.try_fit(kind, &piece, None) {
                Some(f) => f.surface,
                None => self.hyps[i].surface,
            };
            self.record(i, Change::Won, None);
            let mut facets = piece;
            facets.sort_unstable();
            return (surface, facets);
        }
        // none: a plane on fewer facets, down to the facet's own
        let n = CURVED_SEED.min(self.region.len());
        for n in (2..=n).rev() {
            let tris: Vec<usize> = self.region[..n].to_vec();
            if let Some(f) = self.try_fit(Kind::Plane, &tris, None) {
                let mut facets = tris;
                facets.sort_unstable();
                return (f.surface, facets);
            }
        }
        (self.own_plane(), vec![t])
    }
}

/// A hypothesis open at the walk's end, as the winner is chosen among them: its kind, whether it is proven (or proves
/// on its piece holding the seed), its fit's uncertainty and that piece's area.
#[derive(Clone, Copy, Debug)]
struct Candidate {
    kind: Kind,
    proven: bool,
    u: f64,
    area: f64,
}

/// The winner among `cands`: those proven, or whose fit's uncertainty is SURE_U or less (their facets fix the curve
/// twice over past the least that fix it, a proof of its own); of them, those past SURE_U only when none is at or below
/// it; then the simplest kind, then the largest area, then the first.
fn best_candidate(cands: &[Candidate]) -> Option<usize> {
    let may = |c: &Candidate| c.proven || c.u <= SURE_U;
    let sure = cands.iter().any(|c| may(c) && c.u <= SURE_U);
    let fit = |c: &Candidate| may(c) && (!sure || c.u <= SURE_U);
    let mut best: Option<usize> = None;
    for (i, c) in cands.iter().enumerate() {
        if !fit(c) {
            continue;
        }
        let better = best.and_then(|b| cands.get(b)).is_none_or(|b| {
            let (kb, ki) = (b.kind as u8, c.kind as u8);
            ki < kb || (ki == kb && c.area > b.area)
        });
        if better {
            best = Some(i);
        }
    }
    best
}

/// Whether a hypothesis of uncertainty `by` may end one of uncertainty `u` by domination: not when it is past SURE_U
/// and the other is not, more sure of its curve (holding a piece's facets within the base reach says little of a fit
/// sure of nothing, as a large sphere passes close to a cylinder's facets).
fn may_dominate(by: f64, u: f64) -> bool {
    by <= SURE_U || by <= u
}

#[cfg(test)]
mod tests {
    use super::{Candidate, Kind, best_candidate, may_dominate};

    fn c(kind: Kind, proven: bool, u: f64, area: f64) -> Candidate {
        Candidate { kind, proven, u, area }
    }

    /// A cylinder and a cone fitted closely on many places, unproven, against a sphere proven on a bin it fits loosely
    /// with its uncertainty still 1: the cylinder wins (a sphere that sure of nothing never wins; of the two that fit,
    /// the simpler kind).
    #[test]
    fn a_proven_sphere_sure_of_nothing_loses_to_a_cylinder_fitted_on_many_places() {
        let cands = [c(Kind::Cylinder, false, 0.10, 24.0), c(Kind::Cone, false, 0.11, 22.0), c(Kind::Sphere, true, 1.0, 38.0)];
        assert_eq!(best_candidate(&cands), Some(0));
    }

    /// All three proven: a cylinder sure of its curve (U 0.07) on fewer facets, against a sphere and a torus on more,
    /// both sure of nothing (U 1): the cylinder wins.
    #[test]
    fn a_proven_cylinder_sure_of_its_curve_beats_a_larger_sphere_and_torus_sure_of_nothing() {
        let cands = [c(Kind::Cylinder, true, 0.07, 36.0), c(Kind::Sphere, true, 1.0, 48.0), c(Kind::Torus, true, 1.0, 47.0)];
        assert_eq!(best_candidate(&cands), Some(0));
    }

    /// The same three before the winner is chosen: neither the sphere nor the torus (U 1), larger, ends the cylinder
    /// (U 0.07) by domination; the cylinder sure of its curve still may end either, and two alike sure end each other.
    #[test]
    fn a_fit_sure_of_nothing_dominates_none_surer() {
        assert!(!may_dominate(1.0, 0.07), "the sphere ended the cylinder");
        assert!(!may_dominate(1.0, 0.5));
        assert!(may_dominate(0.07, 1.0));
        assert!(may_dominate(1.0, 1.0));
        assert!(may_dominate(0.3, 0.1));
    }

    /// Past SURE_U a hypothesis loses to any that may win at it or below, whatever its kind or area; alone, proven, it
    /// still wins (a narrow strip or a torus's tube shows its curve few times over and is no worse for it).
    #[test]
    fn past_half_uncertainty_loses_to_any_surer() {
        assert_eq!(best_candidate(&[c(Kind::Plane, true, 0.6, 100.0), c(Kind::Torus, true, 0.3, 10.0)]), Some(1));
        assert_eq!(best_candidate(&[c(Kind::Plane, true, 0.51, 100.0), c(Kind::Cylinder, true, 0.5, 10.0)]), Some(1));
        assert_eq!(best_candidate(&[c(Kind::Plane, true, 0.6, 100.0)]), Some(0));
        // unproven and past SURE_U too: no rival, the proven one wins
        assert_eq!(best_candidate(&[c(Kind::Sphere, true, 0.9, 100.0), c(Kind::Plane, false, 0.6, 10.0)]), Some(0));
    }

    /// Unproven, a hypothesis wins only at SURE_U or less: its uncertainty its proof.
    #[test]
    fn unproven_wins_only_at_half_uncertainty_or_less() {
        assert_eq!(best_candidate(&[c(Kind::Cylinder, false, 0.6, 50.0)]), None);
        assert_eq!(best_candidate(&[c(Kind::Cylinder, false, 0.5, 50.0)]), Some(0));
        assert_eq!(best_candidate(&[c(Kind::Cylinder, false, 0.1, 50.0)]), Some(0));
    }

    /// A cylinder born late, unproven on 18 facets but fitted on enough places (U 0.2), against a sphere proven on 38
    /// with its uncertainty still 1: the cylinder wins.
    #[test]
    fn an_unproven_cylinder_at_low_uncertainty_beats_a_proven_sphere_sure_of_nothing() {
        let cands = [c(Kind::Cylinder, false, 0.2, 18.0), c(Kind::Sphere, true, 1.0, 38.0)];
        assert_eq!(best_candidate(&cands), Some(0));
    }

    /// Of those that may win: the simplest kind, then the largest area.
    #[test]
    fn the_simplest_kind_then_the_largest_area() {
        let cands = [c(Kind::Cone, true, 0.2, 90.0), c(Kind::Cylinder, true, 0.2, 40.0), c(Kind::Cylinder, true, 0.05, 60.0)];
        assert_eq!(best_candidate(&cands), Some(2));
    }
}
