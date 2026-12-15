//! Exploring with several hypotheses at once ([`ExplorerNg`], an [`Explorer`]; rfc/0001-explorer-ng.md): facets scouted
//! round a seed, a candidate surface of each kind born on them, each grown along its own surface over a region of its
//! own, the best of them the answer. Not in the painting's flow yet (no [`Exploring`] picks it): called alone, by the
//! tests, while the RFC is worked on. Every decision is recorded (Event::ExploreCheckpoint, Event::ExploreHypothesis),
//! so its order can be checked.

use super::super::fit_ng::{Uncertainty, fit_region_why, uncertainty_of};
use super::super::steps::{Change, Gate, Held, Missed, Via};
use super::proof_ng::{Shown, along, along_miss, arcs_seen, enough_for, profile_seen, uncut};
use super::*;

/// The facets scouted between two checkpoints (proofs, refits, births, domination, following).
const CHECK_EVERY: usize = 12;
/// The most facets scouted: past them a kind not born yet is none of the seed's face.
const SCOUT_MOST: usize = 64;
/// A kind found this many times to hold none of the facets scouted is not tried again.
const BIRTH_TRIES: usize = 2;
/// A birth no surface of its kind holds is tried on this share of its facets next.
const BIRTH_SHRINK: f64 = 0.7;
/// Two facets side by side less alike than this (similarity::score) are a soft barrier.
const ALIKE: f64 = 0.7;
/// A hypothesis whose fit's uncertainty is below this is trusted: its hold test alone decides its gate, not ALIKE.
const TRUSTED_U: f64 = 0.1;
/// A hypothesis whose fit's uncertainty is past this loses to any that may win at or below it: its facets fix the
/// kind's curve too few times over (at 0.5, two places past the least that fix it, evenly spread), however it is
/// proven.
const SURE_U: f64 = 0.5;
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
/// The most a hypothesis's fit may deviate, x the diagonal's tolerance (PREFLIGHT_DEV x the diagonal): no birth past
/// it, and one fitted again past it ends (Change::Deviated).
const DEV_DIAG: f64 = 100.0;
/// An unproven hypothesis follows its surface up to this many times its bin when its proof was last looked for, then
/// waits for its next check (above PROVE_GROWTH, so it has one).
const UNPROVEN_REACH: f64 = 3.0;
/// A hypothesis is dominated when a larger proven one holds this share of its bin's area.
const DOMINATED: f64 = 0.9;
/// Two bins' areas within this share of each other are the same.
const SAME_AREA: f64 = 1e-9;
/// The checkpoint's phases, in their order, each recorded as it begins and ends (Event::Phase).
pub const PHASES: [&str; 4] = ["exploring: proofs and refits", "exploring: births", "exploring: domination", "exploring: following"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Live,
    /// Nothing left to follow, until it is fitted again.
    Starved,
    Ended,
}

/// A candidate surface and the region it grew: its bin.
struct Hypothesis {
    id: usize,
    surface: Surface,
    proven: bool,
    /// The facets it holds, in the order they joined it: one piece, the seed first.
    bin: Vec<usize>,
    inside: HashSet<usize>,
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
    /// Facets its own following joined.
    followed: usize,
    /// The facets beside its bin its surface does not hold.
    failed: HashSet<usize>,
    /// Whether its bin gained a facet since the last checkpoint.
    gained: bool,
    /// Facets its bin gained since its last refit.
    fresh: usize,
    /// Its bin's size at its last refit refused (usize::MAX: none since one taken): a refit forced for its fresh
    /// facets is not tried again on the same bin.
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

/// EXPLORING WITH SEVERAL HYPOTHESES (RFC 0001, 4.13). Scouting grows a region of its own from the seed, with no surface:
/// the open neighbour nearest the seed first (its centre's distance from the seed's), one less alike than ALIKE the
/// facet beside it a soft barrier, the nearest of them crossed when nothing else is left; across no edge bending past
/// BEND_MAX, onto facets no region has. It goes on until every kind is decided (born, or BIRTH_TRIES times a misfit on
/// the facets scouted), SCOUT_MOST facets at most: on fewer than show enough of it a kind only waits.
///
/// Each hypothesis (one open of each kind at most) is born on facets scouted, the most from the seed on that its
/// surface holds, and grows a region of its own, its bin: by following alone, whatever scouting and the other
/// hypotheses took. A facet joins within its hold limit (its fit's deviation x DEV_TRUST^U, U the fit's uncertainty);
/// one joining far enough off it (REFIT_SHARE of the limit) has it fitted again at once. So a bin is one piece, the
/// seed in it. At each checkpoint (CHECK_EVERY facets scouted), in this order: proofs and refits, births, domination
/// (DOMINATED), then each live hypothesis's following. The walk ends with nothing left to scout for and no bin gaining.
/// The winner: of those proven or sure, the simplest kind, then the largest bin; fitted once more on it. None: a plane
/// on fewer facets, as the classic walk's. No cloud returned: a region seeded with it builds its own.
#[derive(Clone, Copy, Debug, Default)]
pub struct ExplorerNg;

impl Explorer for ExplorerNg {
    fn explore(&self, seed: usize, mesh: &Mesh, owner: &[usize], face_tol: FaceTol, plane_tol: f64, watch: &Watch) -> Explored {
        let mut walk = Walk::new(seed, mesh, owner, face_tol, plane_tol, watch);
        let (surface, facets) = walk.run();
        Explored { surface, facets, cloud: Cloud::default() }
    }
}

/// A candidate of following: its farthest corner off the surface (bits), the facet, the bin facet beside it; the
/// nearest first.
type Near = std::cmp::Reverse<(u64, usize, usize)>;

/// The facets scouted: a region no hypothesis's surface has a say in.
#[derive(Default)]
struct Scout {
    /// In join order, the seed first.
    region: Vec<usize>,
    inside: HashSet<usize>,
    /// The open neighbours: the distance from the seed (bits), the facet, the region's facet beside it, the bend
    /// between them (bits).
    frontier: std::collections::BinaryHeap<std::cmp::Reverse<(u64, usize, usize, u64)>>,
    /// The soft barriers: as the frontier's.
    soft: std::collections::BinaryHeap<std::cmp::Reverse<(u64, usize, usize, u64)>>,
}

/// What scouting still has to find out of a kind.
#[derive(Clone, Copy, Debug, Default)]
struct Trial {
    /// The facets scouted when it was last tried.
    at: usize,
    /// How many times it was found a misfit.
    misfits: usize,
}

/// The walk's state (see [`ExplorerNg`]).
struct Walk<'a, 'w, 'b> {
    seed: usize,
    mesh: &'a Mesh,
    owner: &'a [usize],
    face_tol: FaceTol,
    plane_tol: f64,
    watch: &'w Watch<'b>,
    scout: Scout,
    /// Each kind's births (KINDS' order).
    trials: [Trial; KINDS.len()],
    hyps: Vec<Hypothesis>,
}

impl<'a, 'w, 'b> Walk<'a, 'w, 'b> {
    fn new(seed: usize, mesh: &'a Mesh, owner: &'a [usize], face_tol: FaceTol, plane_tol: f64, watch: &'w Watch<'b>) -> Self {
        Walk { seed, mesh, owner, face_tol, plane_tol, watch, scout: Scout::default(), trials: Default::default(), hyps: Vec::new() }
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

    /// How far off hypothesis `i`'s surface a facet joining it asks it fitted again: min(REFIT_SHARE, 1 − U) of its hold
    /// limit.
    fn refit_at(&self, i: usize) -> f64 {
        REFIT_SHARE.min(1.0 - self.hyps[i].unc.u) * self.hold_limit(i)
    }

    /// Hypothesis `i`'s hold limit in tolerances of its kind, as the trace gives it.
    fn hold_limit_tols(&self, i: usize) -> f64 {
        self.hold_limit(i) / self.tol(self.hyps[i].kind())
    }

    /// How far facet `u`'s centre lies from the seed's: scouting takes the nearest first.
    fn seed_distance(&self, u: usize) -> f64 {
        let m = self.mesh;
        norm(sub(m.centroids[u], m.centroids[self.seed]))
    }

    /// Whether facets `f` and `u`, side by side, are alike (ALIKE).
    fn alike(&self, f: usize, u: usize) -> bool {
        super::super::similarity::score(self.mesh, f, u) >= ALIKE
    }

    /// Whether hypothesis `i`'s gate from its bin's facet `f` to `u`, a neighbour it holds, is shut: open once it is
    /// trusted (TRUSTED_U), its hold test enough; else only onto a facet like `f`.
    fn gate_shut(&self, i: usize, f: usize, u: usize) -> bool {
        self.hyps[i].unc.u >= TRUSTED_U && !self.alike(f, u)
    }

    /// Whether the neighbour across edge `k` of `g` may join at all: no region's, not degenerate, no sharp bend.
    fn open_edge(&self, g: usize, k: usize) -> bool {
        let m = self.mesh;
        m.adjacency[g].get(k).is_some_and(|e| self.owner.get(e.neighbor) == Some(&usize::MAX) && !m.degenerate[e.neighbor] && e.angle <= BEND_MAX)
    }

    fn record(&self, i: usize, change: Change, other: Option<usize>) {
        let h = &self.hyps[i];
        let (id, kind, bin, size) = (h.id, h.kind(), h.bin.len(), self.scout.region.len());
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
            misses: h.failed.len(),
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

    /// Why facet `u`, stepped to from `f` (`via`), joins hypothesis `i`'s bin, for a full recording: its gate and its
    /// hold test's measures.
    fn admitted(&self, i: usize, u: usize, f: usize, via: Via) {
        self.watch.record_step(|| {
            let h = &self.hyps[i];
            let gate = if h.unc.u < TRUSTED_U {
                Gate::Trusted { id: h.id, uncertainty: h.unc.u }
            } else {
                Gate::Alike { score: super::super::similarity::score(self.mesh, f, u), least: ALIKE }
            };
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
                refit_at: self.refit_at(i),
            };
            Event::ExploreAdmitted { id: h.id, facet: u, from: f, via, seed_distance: self.seed_distance(u), gate, held }
        });
    }

    /// Facet `u`, `off` the surface, joins hypothesis `i`'s bin (from `f`).
    fn join(&mut self, i: usize, u: usize, f: usize, off: f64, via: Via) {
        self.admitted(i, u, f, via);
        let due = off >= self.refit_at(i);
        let h = &mut self.hyps[i];
        h.inside.insert(u);
        h.bin.push(u);
        h.due |= due;
        h.gained = true;
        h.fresh += 1;
        h.followed += 1;
        let (id, fresh, misses, followed, due) = (h.id, h.fresh, h.failed.len(), h.followed, h.due);
        self.watch.record_step(|| Event::ExploreTally { id, facet: u, joined: true, fresh, misses, followed, due });
    }

    /// Facet `u` joins the region scouted, its open neighbours offered to it.
    fn scouted(&mut self, u: usize) {
        self.scout.inside.insert(u);
        self.scout.region.push(u);
        for k in 0..self.mesh.adjacency[u].len() {
            let e = &self.mesh.adjacency[u][k];
            let v = e.neighbor;
            if self.scout.inside.contains(&v) {
                continue;
            }
            if !self.open_edge(u, k) {
                let why = match self.owner.get(v).copied() {
                    Some(o) if o != usize::MAX => Refused::Taken(o),
                    None => Refused::Taken(usize::MAX),
                    _ if self.mesh.degenerate[v] => Refused::Degenerate,
                    _ => Refused::Bend(e.angle),
                };
                self.watch.record_step(|| Event::ExploreRefused { facet: v, from: u, why });
                continue;
            }
            self.scout.frontier.push(std::cmp::Reverse((self.seed_distance(v).to_bits(), v, u, e.angle.to_bits())));
        }
    }

    /// Whether `kind` (KINDS' index `k`) is still to be decided: not a misfit too many times, and none of it open but one
    /// starved and unsure (past SURE_U): born on too few facets to tell its surface, it went nowhere.
    fn pending(&self, k: usize) -> bool {
        let decided = |h: &Hypothesis| h.state == State::Live || (h.state == State::Starved && h.unc.u <= SURE_U);
        self.trials[k].misfits < BIRTH_TRIES && !self.hyps.iter().any(|h| h.kind() == KINDS[k] && decided(h))
    }

    /// Scouting: facets taken up to the next checkpoint while a kind is still to be decided. Whether any was.
    fn scouting(&mut self) -> bool {
        let before = self.scout.region.len();
        if !(0..KINDS.len()).any(|k| self.pending(k)) {
            return false;
        }
        let until = ((before / CHECK_EVERY + 1) * CHECK_EVERY).min(SCOUT_MOST);
        let t0 = self.watch.step_clock();
        while self.scout.region.len() < until && !self.watch.ticks(1) {
            // the nearest the seed; with nothing else left, the soft barrier nearest it
            let (next, crossed) = match self.scout.frontier.pop() {
                Some(n) => (n, false),
                None => match self.scout.soft.pop() {
                    Some(n) => (n, true),
                    None => break,
                },
            };
            let std::cmp::Reverse((_, u, f, bend)) = next;
            if self.scout.inside.contains(&u) {
                continue;
            }
            if !crossed && !self.alike(f, u) {
                self.scout.soft.push(next);
                continue;
            }
            self.watch.record_step(|| Event::ExploreReached { facet: u, from: f, bend: f64::from_bits(bend).max(0.0) });
            self.scouted(u);
            let size = self.scout.region.len();
            self.watch.record_step(|| Event::ExploreJoined { facet: u, size });
        }
        let n = self.scout.region.len() - before;
        self.watch.worked("facets scouted, the nearest the seed first", n, t0);
        n > 0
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
        let size = self.scout.region.len();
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
        // another of its kind may be born on more facets scouted, unless a better surface took its facets
        let kind = self.hyps[i].kind();
        if let Some(trial) = KINDS.iter().position(|&k| k == kind).and_then(|k| self.trials.get_mut(k)) {
            trial.misfits = if change == Change::Dominated { BIRTH_TRIES } else { trial.misfits + 1 };
        }
    }

    /// A hypothesis born of `fitted` on `bin`.
    fn born(&mut self, fitted: Fitted, bin: Vec<usize>) {
        let Fitted { surface, proven, unc, dev } = fitted;
        let (id, n) = (self.hyps.len(), bin.len());
        self.hyps.push(Hypothesis {
            id,
            surface,
            proven,
            inside: self.watch.watched(&bin).copied().collect(),
            bin,
            fitted_at: n,
            checked_at: n,
            born_with: n,
            unc,
            dev,
            cap: f64::INFINITY,
            due: false,
            followed: 0,
            failed: HashSet::new(),
            gained: true,
            fresh: 0,
            refused_at: usize::MAX,
            state: State::Live,
        });
        self.record(id, Change::Born, None);
        if proven {
            self.record(id, Change::Proven, None);
        }
    }

    /// Births: each kind still to be decided tried on the facets scouted: on all of them, then on fewer from the seed
    /// on (those past an edge of its face let no surface hold them all), down to the fewest that show enough of it, CURVED_SEED at
    /// least (a plane too: a curve's facets are flat by twos, a plane on two of them no rival of it), or to as many as
    /// it was last tried on. With too few for it, it waits for more; holding none of them, a misfit, it is tried again as more are scouted,
    /// BIRTH_TRIES times in all.
    fn births(&mut self) {
        let size = self.scout.region.len();
        for (k, &kind) in KINDS.iter().enumerate() {
            if self.watch.stopped() {
                return;
            }
            if !self.pending(k) || self.trials[k].at >= size {
                continue;
            }
            let before = std::mem::replace(&mut self.trials[k].at, size);
            let least = CURVED_SEED;
            let mut n = size;
            let mut enough = false;
            let mut found = None;
            while n >= least.min(size) && n > 0 && !self.watch.ticks(1) {
                let tris = self.scout.region[..n].to_vec();
                if !enough_for(kind, &tris, Shown::Patch, self.mesh, self.watch) {
                    break;
                }
                enough = true;
                found = self.try_fit(kind, &tris, None).filter(|f| !self.strayed(f.dev)).map(|f| (f, tris));
                if found.is_some() || n == least {
                    break;
                }
                n = ((n as f64 * BIRTH_SHRINK) as usize).max(least);
                if n <= before {
                    break;
                }
            }
            // one of its kind open, starved and unsure: the new one in its place when surer
            let old = self.hyps.iter().position(|h| h.open() && h.kind() == kind);
            let surer = |f: &Fitted| old.and_then(|i| self.hyps.get(i)).is_none_or(|h| f.unc.u < h.unc.u);
            match found.filter(|(f, _)| surer(f)) {
                Some((fitted, tris)) => {
                    self.born(fitted, tris);
                    if let (Some(i), Some(id)) = (old, self.hyps.last().map(|h| h.id)) {
                        self.end(i, Change::Dominated, Some(id));
                        self.trials[k].misfits = 0;
                    }
                }
                None if enough => self.trials[k].misfits += 1,
                None => {}
            }
        }
    }

    /// Each unproven hypothesis whose bin grew PROVE_GROWTH times since last checked, checked again on its bin.
    fn prove(&mut self, i: usize) {
        let h = &self.hyps[i];
        if h.proven || !h.open() || (h.bin.len() as f64) < PROVE_GROWTH * h.checked_at.max(1) as f64 {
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
    /// as it was (Hypothesis::cap). Every facet of its bin holds (try_fit); those it failed may hold now.
    fn take(&mut self, i: usize, fitted: Fitted) {
        let cap = self.hold_limit(i);
        let h = &mut self.hyps[i];
        (h.surface, h.unc, h.dev, h.cap) = (fitted.surface, fitted.unc, fitted.dev, cap);
        h.failed.clear();
        (h.fitted_at, h.fresh, h.refused_at) = (h.bin.len(), 0, usize::MAX);
    }

    /// Hypothesis `i`, if a facet joined it far enough off it (`due`, REFIT_SHARE), fitted again on its bin: the new
    /// surface taken when it holds every facet of the bin (and, proven before, it still is); an unproven one whose own
    /// kind holds its bin no longer ends. Whether a new surface was taken.
    fn refit(&mut self, i: usize) -> bool {
        let h = &self.hyps[i];
        if !h.open() || !h.due {
            return false;
        }
        let (kind, bin, was_proven, limit) = (h.kind(), h.bin.clone(), h.proven, self.hold_limit(i));
        self.hyps[i].due = false;
        match self.try_fit(kind, &bin, Some(limit)) {
            Some(fitted) if self.strayed(fitted.dev) => self.end(i, Change::Deviated, None),
            Some(fitted) if fitted.proven || !was_proven => {
                let proven = fitted.proven;
                self.take(i, fitted);
                let was_starved = self.hyps[i].state == State::Starved;
                self.hyps[i].state = State::Live;
                self.record(i, Change::Refitted, None);
                if was_starved {
                    self.record(i, Change::Fed, None);
                }
                if proven && !was_proven {
                    self.hyps[i].proven = true;
                    self.hyps[i].checked_at = bin.len();
                    self.record(i, Change::Proven, None);
                }
                return true;
            }
            None if !was_proven => self.end(i, Change::Refuted, None),
            _ => {
                // refused: its gained facets still unseen by its fit
                self.hyps[i].refused_at = bin.len();
                self.record(i, Change::RefitRefused, None);
            }
        }
        false
    }

    /// Hypothesis `i`, its bin grown since its last fit: a refit due when the bin's own uncertainty on its surface is
    /// SETTLE_SHARE of its fit's or less, or when it is starved with facets its fit has not seen (fitted again on them
    /// it may hold facets beside its bin it failed).
    fn settle(&mut self, i: usize) {
        let h = &self.hyps[i];
        if !h.open() || h.due || h.fresh == 0 || h.refused_at == h.bin.len() {
            return;
        }
        if h.state == State::Starved {
            self.hyps[i].due = true;
            return;
        }
        if h.unc.u <= 0.0 {
            return;
        }
        let t0 = self.watch.step_clock();
        let now = uncertainty_of(&h.surface, &h.bin, self.mesh, self.base_limit(h.kind()), self.watch);
        self.watch.worked("a grown bin's uncertainty measured", h.bin.len(), t0);
        if now.u <= SETTLE_SHARE * h.unc.u {
            self.hyps[i].due = true;
        }
    }

    /// Domination: a larger proven hypothesis holding DOMINATED of one's bin by area ends it, unless it is the less sure
    /// past SURE_U (may_dominate). As large (SAME_AREA), only one of a simpler kind does: two bins of the same facets
    /// differ by the rounding of their sums.
    fn dominate(&mut self) {
        let t0 = self.watch.step_clock();
        let areas: Vec<f64> = self.hyps.iter().map(|h| if h.open() { self.area(&h.bin) } else { 0.0 }).collect();
        self.watch.worked("each hypothesis's bin's area summed", self.open_count(), t0);
        for a in 0..self.hyps.len() {
            if !self.hyps[a].open() || areas[a] <= 0.0 {
                continue;
            }
            let by = (0..self.hyps.len()).find(|&b| {
                b != a
                    && self.hyps[b].open()
                    && self.hyps[b].proven
                    && outranks((self.hyps[b].kind(), areas[b]), (self.hyps[a].kind(), areas[a]))
                    && may_dominate(self.hyps[b].unc.u, self.hyps[a].unc.u)
                    && {
                        let s = self.hyps[b].surface;
                        let held: f64 = self.watch.watched(&self.hyps[a].bin).filter(|&&u| self.holds(u, &s)).map(|&u| self.mesh.areas[u]).sum();
                        held >= DOMINATED * areas[a]
                    }
            });
            if let Some(b) = by {
                let other = self.hyps[b].id;
                self.end(a, Change::Dominated, Some(other));
            }
        }
    }

    /// Each live hypothesis followed along its surface, in birth order: the open neighbours of its bin it holds, the
    /// nearest its surface first (its farthest corner off it), each joining unless its gate is shut (gate_shut), its own
    /// open neighbours then offered as well. With none but shut gates left, it crosses the nearest: a sure one (SURE_U)
    /// whatever it holds, another only a facet its surface meets within the base limit, as it would its own face's. A
    /// refit moves the surface: the candidates gathered again. An unproven one grows to UNPROVEN_REACH x its bin when its
    /// proof was last looked for, then waits for the next checkpoint's; one with nothing left to follow is starved, until
    /// a refit.
    fn follow(&mut self) {
        let mut charge = self.watch.charge("following's candidates");
        for i in 0..self.hyps.len() {
            if self.hyps[i].state != State::Live {
                continue;
            }
            let (t0, size) = (self.watch.step_clock(), self.hyps[i].bin.len());
            let mut near = self.near_of(i);
            let mut shut: std::collections::BinaryHeap<Near> = Default::default();
            let mut popped = 0usize;
            loop {
                let h = &self.hyps[i];
                let reach = (UNPROVEN_REACH * h.checked_at.max(1) as f64) as usize;
                if h.state != State::Live || (!h.proven && h.bin.len() >= reach) || self.watch.ticks(1) {
                    break;
                }
                popped += 1;
                if charge.at(popped, || (near.len() + shut.len()) * std::mem::size_of::<Near>()) {
                    break;
                }
                let (next, via) = match near.pop() {
                    Some(n) => (n, Via::Followed),
                    None => match shut.pop().filter(|n| h.unc.u <= SURE_U || f64::from_bits(n.0.0) <= self.base_limit(h.kind())) {
                        Some(n) => (n, Via::Crossed),
                        None => {
                            self.hyps[i].state = State::Starved;
                            self.record(i, Change::Starved, None);
                            break;
                        }
                    },
                };
                let std::cmp::Reverse((off, u, f)) = next;
                if h.inside.contains(&u) {
                    continue;
                }
                if via == Via::Followed && self.gate_shut(i, f, u) {
                    shut.push(next);
                    continue;
                }
                self.join(i, u, f, f64::from_bits(off), via);
                if self.hyps[i].due && self.refit(i) {
                    near = self.near_of(i);
                    shut.clear();
                } else {
                    self.near_of_into(i, u, &mut near);
                }
            }
            self.watch.worked("a hypothesis grown by its surface", self.hyps[i].bin.len() - size, t0);
            if self.watch.stopped() {
                return;
            }
        }
    }

    /// The open neighbours of hypothesis `i`'s bin its surface holds, keyed by their farthest corner off it.
    fn near_of(&mut self, i: usize) -> std::collections::BinaryHeap<Near> {
        let mut near = std::collections::BinaryHeap::new();
        let t0 = self.watch.step_clock();
        let n = self.hyps[i].bin.len();
        for k in self.watch.indices(n) {
            let f = self.hyps[i].bin[k];
            self.near_of_into(i, f, &mut near);
        }
        self.watch.worked("the neighbours of a bin its surface holds gathered", n, t0);
        near
    }

    /// Facet `f`'s open neighbours hypothesis `i`'s surface holds, onto `near` by their farthest corner off it; those it
    /// does not, tested once for each surface it takes (Hypothesis::failed).
    fn near_of_into(&mut self, i: usize, f: usize, near: &mut std::collections::BinaryHeap<Near>) {
        for k in 0..self.mesh.adjacency[f].len() {
            let u = self.mesh.adjacency[f][k].neighbor;
            let h = &self.hyps[i];
            if h.inside.contains(&u) || h.failed.contains(&u) || !self.open_edge(f, k) {
                continue;
            }
            match self.miss(u, &h.surface, self.hold_limit(i)) {
                None => near.push(std::cmp::Reverse((corner_dist(u, self.mesh, &h.surface).to_bits(), u, f))),
                Some(why) => {
                    let (id, limit) = (h.id, self.hold_limit_tols(i));
                    self.watch.record_step(|| Event::ExploreMissed { facet: u, id, why, limit });
                    self.hyps[i].failed.insert(u);
                }
            }
        }
    }

    /// The checkpoint: proofs and refits (birth order), births, domination, following. Whether any bin gained.
    fn checkpoint(&mut self) -> bool {
        self.watch.record_coarse(|| {
            let held = |u: &usize| self.hyps.iter().any(|h| h.open() && h.inside.contains(u));
            let orphans = self.scout.region.iter().filter(|u| !held(u)).count();
            Event::ExploreCheckpoint { size: self.scout.region.len(), live: self.open_count(), orphans }
        });
        // each open hypothesis as it is since the last checkpoint
        for i in 0..self.hyps.len() {
            self.hyps[i].gained = false;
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
        phase(self.watch, PHASES[1], true);
        self.births();
        phase(self.watch, PHASES[1], false);
        phase(self.watch, PHASES[2], true);
        self.dominate();
        phase(self.watch, PHASES[2], false);
        phase(self.watch, PHASES[3], true);
        self.follow();
        phase(self.watch, PHASES[3], false);
        self.hyps.iter().any(|h| h.gained)
    }

    /// The walk, then the winner.
    fn run(&mut self) -> (Surface, Vec<usize>) {
        let t = self.seed;
        self.watch.record_coarse(|| Event::ExploreBegun { seed: t });
        self.scouted(t);
        let mut charge = self.watch.charge("exploring's hypotheses");
        loop {
            let scouted = self.scouting();
            if self.watch.stopped() {
                break;
            }
            let gained = self.checkpoint();
            // a facet in a list, in a set, and the frontiers' steps
            let held = self.scout.region.len() + self.hyps.iter().map(|h| h.bin.len() + h.failed.len()).sum::<usize>();
            let steps = self.scout.frontier.len() + self.scout.soft.len();
            if charge.set(held * 3 * std::mem::size_of::<usize>() + steps * 4 * std::mem::size_of::<usize>()) || (!scouted && !gained) {
                break;
            }
        }
        drop(charge);
        let (surface, facets) = if self.watch.stopped() { (self.own_plane(), vec![t]) } else { self.winner() };
        let grown = self.scout.region.len();
        self.watch.record_coarse(|| Event::ExploreEnded { seed: t, kind: surface.kind(), facets: facets.len(), grown });
        (surface, facets)
    }

    fn own_plane(&self) -> Surface {
        let t = self.seed;
        Surface::Plane { origin: self.mesh.centroids[t], normal: self.mesh.normals[t] }
    }

    /// The winner (see [`ExplorerNg`]): its surface, fitted once more on its bin, and its bin, sorted.
    fn winner(&mut self) -> (Surface, Vec<usize>) {
        let t0 = self.watch.step_clock();
        let mut cands: Vec<(usize, Candidate)> = Vec::new();
        for (i, h) in self.hyps.iter().enumerate().filter(|(_, h)| h.open()) {
            let proven = h.proven || self.proven(&h.surface, &h.bin);
            cands.push((i, Candidate { kind: h.kind(), proven, u: h.unc.u, area: self.area(&h.bin) }));
        }
        let ranked: Vec<Candidate> = cands.iter().map(|c| c.1).collect();
        self.watch.worked("the hypotheses open at the end compared", ranked.len(), t0);
        if let Some(&(i, _)) = best_candidate(&ranked).and_then(|k| cands.get(k)) {
            let mut facets = self.hyps[i].bin.clone();
            let surface = match self.try_fit(self.hyps[i].kind(), &facets, None) {
                Some(f) => f.surface,
                None => self.hyps[i].surface,
            };
            self.record(i, Change::Won, None);
            facets.sort_unstable();
            return (surface, facets);
        }
        // none: a plane on fewer facets, down to the facet's own
        let n = CURVED_SEED.min(self.scout.region.len());
        for n in (2..=n).rev() {
            let tris: Vec<usize> = self.scout.region[..n].to_vec();
            if let Some(f) = self.try_fit(Kind::Plane, &tris, None) {
                let mut facets = tris;
                facets.sort_unstable();
                return (f.surface, facets);
            }
        }
        (self.own_plane(), vec![self.seed])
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

/// Whether a bin of kind and area `by` is larger than `one`, or as large (SAME_AREA) and of a simpler kind.
fn outranks(by: (Kind, f64), one: (Kind, f64)) -> bool {
    if (by.1 - one.1).abs() <= SAME_AREA * one.1 { (by.0 as u8) < one.0 as u8 } else { by.1 > one.1 }
}

#[cfg(test)]
mod tests {
    use super::{Candidate, Kind, best_candidate, may_dominate, outranks};

    /// A sphere and a torus holding the same facets, their areas summed in other orders: the sphere outranks the torus
    /// either way; a larger bin outranks whatever its kind.
    #[test]
    fn of_two_bins_as_large_the_simpler_kind_outranks() {
        let (less, more) = (144.0, 144.0 + 1e-12);
        assert!(outranks((Kind::Sphere, less), (Kind::Torus, more)));
        assert!(!outranks((Kind::Torus, more), (Kind::Sphere, less)));
        assert!(!outranks((Kind::Torus, less), (Kind::Torus, more)));
        assert!(outranks((Kind::Torus, 150.0), (Kind::Sphere, less)));
    }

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
