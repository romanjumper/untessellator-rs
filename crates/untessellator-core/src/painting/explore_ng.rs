//! Exploring with several hypotheses at once ([`ExplorerNg`], an [`Explorer`]; rfc/0001-explorer-ng.md): facets scouted
//! round a seed, a candidate surface of each kind born on them, each grown along its own surface over a region of its
//! own, the best of them the answer. Not in the painting's flow yet (no [`Exploring`] picks it): called alone, by the
//! tests, while the RFC is worked on. Every decision is recorded (Event::ExploreCheckpoint, Event::ExploreHypothesis),
//! so its order can be checked.

use super::super::fit_ng::{Uncertainty, fit_region_why, uncertainty_of};
use super::super::steps::{Change, Held, Missed, Scouted, Sought};
use super::proof_ng::{Shown, along, along_miss, arcs_seen, enough_for, profile_seen, uncut};
use super::*;

/// The scouting's passes: the facets scouted by the end of each, the births tried then. Each twice the last: a kind with
/// more to fix (a torus) is told on more facets, and the few a small face has are tried first.
const PASSES: [usize; 4] = [12, 24, 48, 96];
/// The most facets scouted: past them a kind not born yet is none of the seed's face.
const SCOUT_MOST: usize = PASSES[PASSES.len() - 1];
/// A kind found this many times to hold none of the facets scouted is not tried again: a misfit at every pass.
const BIRTH_TRIES: usize = PASSES.len();
/// A birth no surface of its kind holds is tried on this share of its facets next.
const BIRTH_SHRINK: f64 = 0.7;
/// Two facets side by side less alike than this (similarity::score) are a soft barrier.
const ALIKE: f64 = 0.7;
/// A hypothesis whose uncertainty is past this loses to any that may win at or below it: its facets fix the
/// kind's curve too few times over (at 0.5, two places past the least that fix it, evenly spread), however it is
/// proven.
const SURE_U: f64 = 0.5;
/// The most facets a fit is made on directly (all those scouted, for a birth); past it, on a cloud of points sampled over
/// them.
const FIT_ON_FACETS: usize = SCOUT_MOST;
/// An unproven hypothesis is checked again once its bin has grown this many times since it last was.
const PROVE_GROWTH: f64 = 1.5;
/// A hypothesis holds a facet joining it within its hold limit (RFC 0003): its fit's deviation (the farthest corner of
/// the facets it was fitted on, at least the kind's tolerance) x dev_times(U), U its uncertainty now, and never under
/// SHORT_REACH x the tolerance. The times: DEV_FIXED at FIXED_U or less, DEV_TRUST at 1, exponential between.
const DEV_TRUST: f64 = 100.0;
const DEV_FIXED: f64 = 1.5;
const FIXED_U: f64 = 0.1;
/// A hypothesis is fitted again each time its bin has grown this many times: a surface its few facets barely fix would
/// take in the faces beside its own before its next fit.
const REFIT_GROWTH: f64 = 2.0;
/// A hypothesis with nothing left beside it within its hold limit is finished, and a fork of it goes on with a limit
/// this many times as wide, FORKS times in a row at most.
const FORK_WIDER: f64 = 2.0;
const FORKS: usize = 5;
/// A fork stands for the one it began from only while its bin's farthest corner lies within this many times that one's
/// (at least the kind's tolerance): past it, the wider limit let in another face.
const LEAP: f64 = 2.0;
/// A hypothesis's uncertainty is measured again, on its bin and its surface as they are, each time its bin has grown this
/// many times since it last was: on few facets with every one, on many ever more rarely, so the measuring stays a
/// small multiple of the bin.
const MEASURE_GROWTH: f64 = 1.125;
/// The widest a hold limit may be, x the diagonal's tolerance (PREFLIGHT_DEV x the diagonal), whatever the uncertainty: past
/// it an unsure hypothesis takes in the faces beside its own. No fit deviates more either: one is taken only with every
/// facet within the limit. SHORT_REACH x the kind's tolerance, where that is more, is the limit then.
const LIMIT_DIAG: f64 = 30.0;
/// A hypothesis is dominated when a larger proven one holds this share of its bin's area.
const DOMINATED: f64 = 0.9;
/// A hypothesis done following first is kept alone, the others ended, when its uncertainty is under DONE_U and it holds
/// more than DONE_SHARE of the mesh's facets.
const DONE_U: f64 = 0.1;
const DONE_SHARE: f64 = 0.5;
/// Two bins' areas within this share of each other are the same.
const SAME_AREA: f64 = 1e-9;
/// The checkpoint's phases, in their order, each recorded as it begins and ends (Event::Phase).
pub const PHASES: [&str; 4] = ["exploring: proofs and refits", "exploring: births", "exploring: following", "exploring: domination"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Live,
    /// Done growing: nothing left beside its bin it holds.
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
    /// Its bin's size when its last turn of following ended (as it was born, at first).
    turn_at: usize,
    checked_at: usize,
    born_with: usize,
    /// How uncertain it is now (RFC 0003): its bin's places on its surface, measured as the bin grows (Walk::measure),
    /// not only by its fits. With its deviation, its hold limit follows from it.
    unc: Uncertainty,
    /// Its bin's size when its uncertainty was last measured.
    measured_at: usize,
    /// Its last fit's deviation (the farthest corner of the facets it was fitted on).
    dev: f64,
    /// The most its hold limit may be: the least it has been (at birth none, infinite). A limit that followed the
    /// deviation up would feed itself: the facets it lets in, farther off, raise the deviation.
    cap: f64,
    /// How many times wider than its fit gives its hold limit is: FORK_WIDER for each fork it comes from.
    wider: f64,
    /// Facets its own following joined.
    followed: usize,
    /// The facets beside its bin its surface does not hold.
    failed: HashSet<usize>,
    /// Whether its bin gained a facet since the last checkpoint.
    gained: bool,
    /// Facets its bin gained since its last refit.
    fresh: usize,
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
/// BEND_MAX, onto facets no region has. It goes on, the births tried at the end of each of its PASSES,
/// until every kind is settled (one of it sure, or BIRTH_TRIES times a misfit on the facets scouted), SCOUT_MOST facets
/// at most: on fewer than show enough of it a kind only waits. No hypothesis grows before.
///
/// Each hypothesis (one open of each kind at most) is born on facets scouted, the most from the seed on that its
/// surface holds, and grows a region of its own, its bin: by following alone, whatever scouting and the other
/// hypotheses took. A facet joins within its hold limit (its fit's deviation x dev_times(U), U its uncertainty, measured
/// as its bin grows);
/// each time its bin doubles (REFIT_GROWTH) it is fitted again. With nothing left beside it within the limit it is
/// finished, and a fork of it goes on with a wider one (FORK_WIDER, FORKS times at most): for a rough face, whose
/// facets lie farther off than its first few told. The widest that stays as near its facets (LEAP) stands for the
/// line. A bin is one piece, the seed in it. At each checkpoint, in this order: proofs and refits, births, and once every kind is settled each live
/// hypothesis's following, then domination (DOMINATED): bins as born tell only how many facets were scouted then, not
/// which surface holds more. The walk ends with nothing left to scout for and no bin gaining.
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

/// A candidate of following: an open neighbour of a bin its surface holds.
#[derive(Clone, Copy, Debug)]
struct Near {
    facet: usize,
    /// The bin's facet beside it, and how alike the two are (similarity::score, 0 to 1).
    from: usize,
    alike: f64,
    /// Its farthest corner off the surface.
    off: f64,
}

/// Candidates by their cost (bits) as it was when they were put there, the least first; then by facet.
type ByCost = std::collections::BinaryHeap<std::cmp::Reverse<(u64, usize, usize)>>;

/// The candidates of one hypothesis's following.
#[derive(Default)]
struct Candidates {
    all: Vec<Near>,
    /// Each by its cost: (cost, facet, its place in `all`).
    order: ByCost,
}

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
    /// How many soft barriers were crossed.
    crossed: usize,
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
    /// dev_times(U) (U its bin's now), at least SHORT_REACH x the tolerance and at most LIMIT_DIAG x the diagonal's; never wider than
    /// it has been (Hypothesis::cap).
    fn hold_limit(&self, i: usize) -> f64 {
        let h = &self.hyps[i];
        self.hold_limit_of(h.kind(), h.unc.u, h.dev, h.wider).min(h.cap)
    }

    /// The hold limit of a fit of `kind` with uncertainty `u` and deviation `dev` (hold_limit).
    fn hold_limit_of(&self, kind: Kind, u: f64, dev: f64, wider: f64) -> f64 {
        let (least, most) = (SHORT_REACH * self.tol(kind), self.most_limit(kind));
        limit_between(wider * limit_between(dev_times(u) * dev.max(self.tol(kind)), least, most), least, most)
    }

    /// The widest any hold limit of `kind` may be (LIMIT_DIAG).
    fn most_limit(&self, kind: Kind) -> f64 {
        (LIMIT_DIAG * super::super::measurements::PREFLIGHT_DEV * self.mesh.diagonal).max(SHORT_REACH * self.tol(kind))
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
        self.record_scout(None);
    }

    /// Scouting as it is now, for a full recording; `last`: the facet just scouted, the region's beside it, and whether
    /// its step was a soft barrier.
    fn record_scout(&self, last: Option<(usize, usize, bool)>) {
        self.watch.record_step(|| {
            let s = &self.scout;
            let open = |q: &std::collections::BinaryHeap<std::cmp::Reverse<(u64, usize, usize, u64)>>| -> HashSet<usize> {
                self.watch.watched(q).map(|n| n.0.1).filter(|u| !s.inside.contains(u)).collect()
            };
            let (waiting, soft) = (open(&s.frontier), open(&s.soft));
            Event::ExploreScouted {
                size: s.region.len(),
                most: SCOUT_MOST,
                last: last.map(|(facet, from, crossed)| Scouted {
                    facet,
                    from,
                    alike: super::super::similarity::score(self.mesh, from, facet),
                    crossed,
                }),
                waiting: waiting.len(),
                barriers: soft.difference(&waiting).count(),
                crossed: s.crossed,
                reach: self.watch.watched(&s.region).map(|&u| self.seed_distance(u)).fold(0.0, f64::max),
                tries: BIRTH_TRIES,
                kinds: KINDS
                    .iter()
                    .zip(&self.trials)
                    .enumerate()
                    .map(|(k, (&kind, t))| Sought {
                        kind,
                        at: t.at,
                        misfits: t.misfits,
                        pending: self.pending(k),
                        by: self.hyps.iter().find(|h| h.open() && h.kind() == kind).map(|h| h.id),
                    })
                    .collect(),
            }
        });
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
            fresh: h.fresh,
        });
    }

    /// Why facet `n` joins hypothesis `i`'s bin, for a full recording: its cost, the least of the candidates', and its
    /// hold test's measures.
    fn admitted(&self, i: usize, n: &Near) {
        self.watch.record_step(|| {
            let h = &self.hyps[i];
            let u = n.facet;
            let (limit, tol) = (self.hold_limit(i), self.tol(h.kind()));
            let a = along(u, self.mesh, &h.surface, limit, self.face_tol);
            let held =
                Held { corner: corner_dist(u, self.mesh, &h.surface), limit, tol, edge: a.edge, lean: a.lean_past, centre: a.centre, most: a.most };
            Event::ExploreAdmitted { id: h.id, facet: u, from: n.from, uncertainty: h.unc.u, alike: n.alike, cost: self.cost(i, n), held }
        });
    }

    /// Facet `u`, `off` the surface, joins hypothesis `i`'s bin (from `f`).
    fn join(&mut self, i: usize, n: &Near) {
        self.admitted(i, n);
        let u = n.facet;
        let h = &mut self.hyps[i];
        h.inside.insert(u);
        h.bin.push(u);
        h.gained = true;
        h.fresh += 1;
        h.followed += 1;
        let measured = self.measure(i);
        let h = &self.hyps[i];
        let (id, fresh, misses, followed) = (h.id, h.fresh, h.failed.len(), h.followed);
        self.watch.record_step(|| Event::ExploreTally { id, facet: u, joined: true, fresh, misses, followed });
        if measured {
            self.record_bin(i);
        }
    }

    /// Hypothesis `i`'s uncertainty measured on its bin and its surface as they are, its bin grown MEASURE_GROWTH times
    /// since it last was: no fit, the surface staying. Its hold limit follows, tighter or as it was. One at FIXED_U or
    /// less, its limit at the least its uncertainty gives, is measured no more. Whether it
    /// was measured.
    fn measure(&mut self, i: usize) -> bool {
        let h = &self.hyps[i];
        let n = h.bin.len();
        let fixed = h.unc.u <= FIXED_U;
        if fixed || (n as f64) < MEASURE_GROWTH * h.measured_at as f64 {
            return false;
        }
        self.measure_now(i);
        true
    }

    fn measure_now(&mut self, i: usize) {
        let h = &self.hyps[i];
        let (t0, n) = (self.watch.step_clock(), h.bin.len());
        let (now, cap) = (uncertainty_of(&h.surface, &h.bin, self.mesh, self.base_limit(h.kind()), self.watch), self.hold_limit(i));
        self.watch.worked("a grown bin's uncertainty measured", n, t0);
        let h = &mut self.hyps[i];
        (h.unc, h.measured_at, h.cap) = (now, n, cap);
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

    /// Whether kind `k` (KINDS' index) is still to be settled: not a misfit too many times, and no open hypothesis of it
    /// sure (SURE_U). One born unsure, on too few facets to tell its surface, is tried again on more: a surer one takes
    /// its place (births).
    fn pending(&self, k: usize) -> bool {
        self.trials[k].misfits < BIRTH_TRIES && !self.hyps.iter().any(|h| h.open() && h.kind() == KINDS[k] && h.unc.u <= SURE_U)
    }

    /// Whether scouting has a kind to go on for and facets to take. Asked again after the checkpoint too: its following may
    /// leave a hypothesis starved and unsure, or end one, its kind to be settled again.
    fn may_scout(&self) -> bool {
        self.scout.region.len() < SCOUT_MOST
            && !(self.scout.frontier.is_empty() && self.scout.soft.is_empty())
            && (0..KINDS.len()).any(|k| self.pending(k))
    }

    /// Scouting: facets taken up to the end of the next pass while a kind is still to be settled. Whether any was.
    fn scouting(&mut self) -> bool {
        let before = self.scout.region.len();
        if !self.may_scout() {
            return false;
        }
        let until = PASSES.into_iter().find(|&n| n > before).unwrap_or(SCOUT_MOST);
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
            self.scout.crossed += usize::from(crossed);
            self.record_scout(Some((u, f, crossed)));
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
    fn try_fit(&self, kind: Kind, tris: &[usize], again: Option<(f64, f64)>) -> Option<Fitted> {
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
                    // limit, x dev_times(U), from that bar, not from nothing)
                    let dev =
                        if kind == Kind::Plane { measured.max(super::super::measurements::PREFLIGHT_DEV * self.mesh.diagonal) } else { measured };
                    let reach = again.map_or(self.base_limit(kind), |(limit, wider)| self.hold_limit_of(kind, unc.u, dev, wider).min(limit));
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
            trial.misfits = if matches!(change, Change::Dominated | Change::Overtaken) { BIRTH_TRIES } else { trial.misfits + 1 };
        }
        self.record_scout(None);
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
            turn_at: n,
            checked_at: n,
            born_with: n,
            unc,
            measured_at: n,
            dev,
            cap: f64::INFINITY,
            wider: 1.0,
            followed: 0,
            failed: HashSet::new(),
            gained: true,
            fresh: 0,
            state: State::Live,
        });
        self.record(id, Change::Born, None);
        if proven {
            self.record(id, Change::Proven, None);
        }
    }

    /// Births: each kind still to be settled tried on the facets scouted: on all of them, then on fewer from the seed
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
                found = self.try_fit(kind, &tris, None).map(|f| (f, tris));
                if found.is_some() || n <= least {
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
            self.record_scout(None);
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

    /// Hypothesis `i` fitted again on its bin, its hold limit at most `limit` and `wider` times what the fit gives: None where
    /// no surface holds the bin, or it was proven and is no longer.
    fn refitted(&self, i: usize, limit: f64, wider: f64) -> Option<Fitted> {
        let h = &self.hyps[i];
        self.try_fit(h.kind(), &h.bin, Some((limit, wider))).filter(|f| f.proven || !h.proven)
    }

    /// Hypothesis `i`, grown and with facets left to take, fitted again in place, its limit tighter or as it was; no such
    /// fit, it goes on as it is.
    fn refit(&mut self, i: usize) {
        let (cap, wider) = (self.hold_limit(i), self.hyps[i].wider);
        let fitted = self.refitted(i, cap, wider);
        if self.watch.stopped() {
            return;
        }
        let Some(f) = fitted else {
            self.record(i, Change::RefitRefused, None);
            return;
        };
        let h = &mut self.hyps[i];
        let (n, was_proven) = (h.bin.len(), h.proven);
        (h.surface, h.proven, h.unc, h.dev, h.cap) = (f.surface, f.proven, f.unc, f.dev, cap);
        (h.measured_at, h.fitted_at, h.checked_at, h.fresh) = (n, n, n, 0);
        h.failed.clear();
        self.record(i, Change::Refitted, None);
        if f.proven && !was_proven {
            self.record(i, Change::Proven, None);
        }
    }

    /// A fork of hypothesis `i`, finished: on its bin, its hold limit FORK_WIDER times as wide, its surface fitted on all of
    /// the bin (as it was where no such fit is taken). Its index.
    fn fork(&mut self, i: usize) -> usize {
        let wider = FORK_WIDER * self.hyps[i].wider;
        let cap = (FORK_WIDER * self.hold_limit(i)).min(self.most_limit(self.hyps[i].kind()));
        // nothing joined since its fit: the same again
        let fitted = if self.hyps[i].fresh > 0 { self.refitted(i, cap, wider) } else { None };
        let (id, h) = (self.hyps.len(), &self.hyps[i]);
        let (n, was_proven) = (h.bin.len(), h.proven);
        let f = fitted.unwrap_or(Fitted { surface: h.surface, proven: h.proven, unc: h.unc, dev: h.dev });
        let next = Hypothesis {
            id,
            surface: f.surface,
            proven: f.proven,
            inside: h.inside.clone(),
            bin: h.bin.clone(),
            fitted_at: if fitted.is_some() { n } else { h.fitted_at },
            turn_at: n,
            checked_at: n,
            born_with: h.born_with,
            unc: f.unc,
            measured_at: n,
            dev: f.dev,
            cap,
            wider,
            followed: h.followed,
            failed: HashSet::new(),
            gained: true,
            fresh: if fitted.is_some() { 0 } else { h.fresh },
            state: State::Live,
        };
        self.hyps.push(next);
        self.record(id, Change::Forked, Some(i));
        if f.proven && !was_proven {
            self.record(id, Change::Proven, None);
        }
        id
    }

    /// Which of `line` (a hypothesis and its forks, each from the one before) stands for them: the last to gain facets with
    /// its bin's farthest corner within LEAP x the first's. The others end, their bins let go.
    fn stand(&mut self, line: &[usize]) -> Option<usize> {
        let (&first, forks) = line.split_first()?;
        let worst = |i: usize| {
            let h = &self.hyps[i];
            self.watch.watched(&h.bin).map(|&u| corner_dist(u, self.mesh, &h.surface)).fold(self.tol(h.kind()), f64::max)
        };
        let most = LEAP * worst(first);
        let mut stands = first;
        for &f in forks {
            if self.hyps[f].bin.len() > self.hyps[stands].bin.len() && worst(f) <= most {
                stands = f;
            }
        }
        for &i in line.iter().filter(|&&i| i != stands) {
            self.hyps[i].state = State::Ended;
            self.record(i, Change::Outgrown, Some(stands));
            let h = &mut self.hyps[i];
            (h.bin, h.inside, h.failed) = (Vec::new(), HashSet::new(), HashSet::new());
        }
        Some(stands)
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

    /// The live hypotheses followed along their surfaces by turns, in birth order, each turn up to a fit (the costly part):
    /// grown on its surface as it is (grow), then fitted again in place; or, nothing left within its hold limit, finished,
    /// a fork of it going on with a wider one (fork). After FORKS of them, or with the limit at its widest, one of the
    /// line stands for it (stand). Once one standing is sure and holds most (finished) the others end, the work they had
    /// left not done; but the simpler kinds stay, the live ones going on, for domination to compare: a torus takes a
    /// sphere's shape, and may be done before it.
    fn follow(&mut self) {
        let mut charge = self.watch.charge("following's bins");
        // each one's line: itself, then its forks
        let mut turns: Vec<Vec<usize>> = (0..self.hyps.len()).filter(|&i| self.hyps[i].state == State::Live).map(|i| vec![i]).collect();
        while !turns.is_empty() && !self.watch.ticks(1) {
            let mut k = 0;
            while k < turns.len() {
                let Some(&i) = turns[k].last() else { return };
                let (t0, size) = (self.watch.step_clock(), self.hyps[i].bin.len());
                let bins: usize = self.hyps.iter().map(|h| h.bin.len() + h.failed.len()).sum();
                self.grow(i, &mut |n| charge.set((2 * bins + n) * (std::mem::size_of::<Near>() + 3 * std::mem::size_of::<usize>())));
                self.watch.worked("a hypothesis grown by its surface", self.hyps[i].bin.len() - size, t0);
                if self.watch.stopped() {
                    return;
                }
                let live = self.hyps[i].state == State::Live;
                if live {
                    self.refit(i);
                } else if turns[k].len() <= FORKS && self.hold_limit(i) < self.most_limit(self.hyps[i].kind()) {
                    let next = self.fork(i);
                    turns[k].push(next);
                } else {
                    let line = turns.remove(k);
                    if let Some(i) = self.stand(&line).filter(|&i| self.finished(i)) {
                        self.overtake(i, &mut turns);
                        k = 0;
                    }
                    continue;
                }
                if self.watch.stopped() {
                    return;
                }
                k += 1;
            }
        }
    }

    /// Hypothesis `i` finished first: the others ended, but those of a simpler kind; `turns` left with the live.
    fn overtake(&mut self, i: usize, turns: &mut Vec<Vec<usize>>) {
        let kind = self.hyps[i].kind() as u8;
        for o in 0..self.hyps.len() {
            if o != i && self.hyps[o].open() && self.hyps[o].kind() as u8 >= kind {
                self.end(o, Change::Overtaken, Some(i));
            }
        }
        turns.retain(|line| line.last().is_some_and(|&l| self.hyps[l].state == State::Live));
    }

    /// Hypothesis `i` grown on its surface as it is, no fit: of the open neighbours of its bin it holds, the one costing
    /// least first (Walk::cost), its own open neighbours then offered as well, until none is left (starved: done growing on
    /// it) or its bin is REFIT_GROWTH x what it was as its last turn ended. The costs change with the uncertainty as the bin grows: reckoned again each time it is
    /// measured. `held`: told how many candidates are held, true to stop.
    fn grow(&mut self, i: usize, held: &mut dyn FnMut(usize) -> bool) {
        let mut near = self.near_of(i);
        let most = (REFIT_GROWTH * self.hyps[i].turn_at.max(1) as f64).ceil() as usize;
        loop {
            let h = &self.hyps[i];
            if self.watch.ticks(1) || held(near.all.len()) {
                return;
            }
            if h.bin.len() >= most {
                self.hyps[i].turn_at = h.bin.len();
                return;
            }
            let Some(next) = near.order.pop().and_then(|n| near.all.get(n.0.2).copied()) else {
                // its uncertainty on its whole bin, as it is compared
                if h.measured_at != h.bin.len() {
                    self.measure_now(i);
                }
                self.hyps[i].state = State::Starved;
                self.record(i, Change::Starved, None);
                return;
            };
            if h.inside.contains(&next.facet) {
                continue;
            }
            let measured = h.measured_at;
            self.join(i, &next);
            self.near_of_into(i, next.facet, &mut near);
            if self.hyps[i].measured_at != measured {
                self.reckon(i, &mut near);
            }
        }
    }

    /// Whether hypothesis `i`, done following, is the answer with the others not done: nothing left beside its bin it
    /// holds, more than DONE_SHARE of the mesh's facets in it, its uncertainty under DONE_U.
    fn finished(&self, i: usize) -> bool {
        if self.hyps[i].state != State::Starved {
            return false;
        }
        let total = self.mesh.count;
        if (self.hyps[i].bin.len() as f64) <= DONE_SHARE * total as f64 {
            return false;
        }
        self.hyps[i].unc.u < DONE_U
    }

    /// What candidate `n` costs hypothesis `i`: how far off its surface it lies, in its hold limit, and how unlike the
    /// bin's facet beside it it is, the more the less certain the surface (x U): a surface barely fixed is no reason
    /// alone to step onto another faceting first, a certain one is. It orders them only: whether one joins is its hold
    /// test's to say.
    fn cost(&self, i: usize, n: &Near) -> f64 {
        n.off / self.hold_limit(i) + self.hyps[i].unc.u * (1.0 - n.alike)
    }

    fn offer(&self, i: usize, n: Near, near: &mut Candidates) {
        near.order.push(std::cmp::Reverse((self.cost(i, &n).max(0.0).to_bits(), n.facet, near.all.len())));
        near.all.push(n);
    }

    /// The candidates' costs reckoned again for hypothesis `i` as it is now: those joined since dropped, and those its
    /// limit, tighter, no longer takes.
    fn reckon(&mut self, i: usize, near: &mut Candidates) {
        let was = std::mem::take(near);
        for n in self.watch.watched(was.all) {
            if !self.hyps[i].inside.contains(&n.facet) && !self.hyps[i].failed.contains(&n.facet) && !self.missed(i, n.facet) {
                self.offer(i, n, near);
            }
        }
    }

    /// The candidates of hypothesis `i`'s following: the open neighbours of its bin its surface holds.
    fn near_of(&mut self, i: usize) -> Candidates {
        let mut near = Candidates::default();
        let t0 = self.watch.step_clock();
        let n = self.hyps[i].bin.len();
        for k in self.watch.indices(n) {
            let f = self.hyps[i].bin[k];
            self.near_of_into(i, f, &mut near);
        }
        self.watch.worked("the neighbours of a bin its surface holds gathered", n, t0);
        near
    }

    /// Facet `f`'s open neighbours hypothesis `i`'s surface holds, onto `near`; those it does not, tested once for each
    /// surface it takes (Hypothesis::failed).
    fn near_of_into(&mut self, i: usize, f: usize, near: &mut Candidates) {
        for k in 0..self.mesh.adjacency[f].len() {
            let u = self.mesh.adjacency[f][k].neighbor;
            let h = &self.hyps[i];
            if h.inside.contains(&u) || h.failed.contains(&u) || !self.open_edge(f, k) {
                continue;
            }
            let off = corner_dist(u, self.mesh, &h.surface);
            if !self.missed(i, u) {
                let alike = super::super::similarity::score(self.mesh, f, u).clamp(0.0, 1.0);
                self.offer(i, Near { facet: u, from: f, alike, off }, near);
            }
        }
    }

    /// Whether hypothesis `i`'s surface does not hold facet `u`, beside its bin, within its hold limit: told why, and
    /// remembered until it takes another surface (Hypothesis::failed; its limit only tightens).
    fn missed(&mut self, i: usize, u: usize) -> bool {
        let Some(why) = self.miss(u, &self.hyps[i].surface, self.hold_limit(i)) else { return false };
        let (id, limit) = (self.hyps[i].id, self.hold_limit_tols(i));
        self.watch.record_step(|| Event::ExploreMissed { facet: u, id, why, limit });
        self.hyps[i].failed.insert(u);
        true
    }

    /// The checkpoint: proofs and refits (birth order), births, then, with every kind settled, following and domination.
    /// Whether any bin gained.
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
        }
        phase(self.watch, PHASES[0], false);
        phase(self.watch, PHASES[1], true);
        self.births();
        phase(self.watch, PHASES[1], false);
        // every kind settled first: no hypothesis grows, or is compared, while scouting may still go on for another
        if self.may_scout() {
            return false;
        }
        phase(self.watch, PHASES[2], true);
        self.follow();
        phase(self.watch, PHASES[2], false);
        phase(self.watch, PHASES[3], true);
        self.dominate();
        phase(self.watch, PHASES[3], false);
        self.hyps.iter().any(|h| h.gained)
    }

    /// The walk, then the winner.
    fn run(&mut self) -> (Surface, Vec<usize>) {
        let t = self.seed;
        self.watch.record_coarse(|| Event::ExploreBegun { seed: t });
        self.scouted(t);
        self.record_scout(None);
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
            if charge.set(held * 3 * std::mem::size_of::<usize>() + steps * 4 * std::mem::size_of::<usize>())
                || (!scouted && !gained && !self.may_scout())
            {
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

/// How many times its fit's deviation a hypothesis of uncertainty `u` may hold a facet off it: DEV_FIXED at FIXED_U or
/// less, DEV_TRUST at 1, the same factor for each step of `u` between.
fn dev_times(u: f64) -> f64 {
    let up = (u.clamp(FIXED_U, 1.0) - FIXED_U) / (1.0 - FIXED_U);
    DEV_FIXED * (DEV_TRUST / DEV_FIXED).powf(up)
}

/// A hold limit kept between `least` and `most`; `least` where the two cross (a tolerance large against the diagonal).
fn limit_between(limit: f64, least: f64, most: f64) -> f64 {
    limit.min(most).max(least)
}

/// Whether a bin of kind and area `by` is larger than `one`, or as large (SAME_AREA) and of a simpler kind.
fn outranks(by: (Kind, f64), one: (Kind, f64)) -> bool {
    if (by.1 - one.1).abs() <= SAME_AREA * one.1 { (by.0 as u8) < one.0 as u8 } else { by.1 > one.1 }
}

#[cfg(test)]
mod tests {
    use super::{Candidate, Kind, best_candidate, dev_times, limit_between, may_dominate, outranks};

    /// The hold limit's times: 1.5 at an uncertainty of 0.1 or less, 100 at 1, x 1.595 for every 0.1 between.
    #[test]
    fn the_limit_s_times_grow_by_the_same_factor_with_each_step_of_uncertainty() {
        for (u, times) in [(0.0, 1.5), (0.1, 1.5), (0.15, 1.894), (0.2, 2.392), (0.5, 9.699), (0.8, 39.33), (1.0, 100.0)] {
            assert!((dev_times(u) / times - 1.0).abs() < 1e-3, "U {u}: x {} (expected {times})", dev_times(u));
        }
    }

    /// The hold limit between its least and its most, the least where the two cross.
    #[test]
    fn the_limit_stays_between_its_least_and_its_most() {
        for (limit, least, most, want) in [(1.0, 2.0, 30.0, 2.0), (9.0, 2.0, 30.0, 9.0), (100.0, 2.0, 30.0, 30.0), (100.0, 50.0, 30.0, 50.0)] {
            assert_eq!(limit_between(limit, least, most), want, "{limit} between {least} and {most}");
        }
    }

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
