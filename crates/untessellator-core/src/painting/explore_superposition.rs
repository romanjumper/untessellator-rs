//! Exploring with several hypotheses at once ([`Superposition`], an [`Explorer`]; rfc/0001-superposition-exploring.md):
//! the walk grows a region from a seed facet as the classic walk does, and keeps a few candidate surfaces, each with
//! its bin of the region's facets that hold it. Not in the painting's flow yet (no [`Exploring`] picks it): called
//! alone, by the tests, while the RFC is worked on. Every decision is recorded (Event::ExploreCheckpoint,
//! Event::ExploreHypothesis), so its order can be checked.

use super::super::fit_ng::fit_region_why;
use super::super::steps::{Change, Missed};
use super::proof_ng::{Shown, along_miss, arcs_seen, enough_for, profile_seen, uncut};
use super::*;

/// The region is checked (proofs, refits, births, starving, domination) each time it reaches a multiple of this many
/// facets, and at each level's end.
const CHECK_EVERY: usize = 12;
/// The walk's soft barrier: two facets side by side less alike than this (similarity::score).
const ALIKE: f64 = 0.7;
/// The most hypotheses kept at once (at most 8: one bit each in a facet's mask).
const MAX_HYPS: usize = 4;
/// A piece of facets no hypothesis holds starts a birth at this many facets.
const SPAWN_MIN: usize = CURVED_SEED;
/// The most facets a fit is made on directly; past it, on a cloud of points sampled over them.
const FIT_ON_FACETS: usize = 64;
/// An unproven hypothesis is checked again once its bin has grown this many times since it last was.
const PROVE_GROWTH: f64 = 1.5;
/// A hypothesis is fitted again once its bin has grown this many times since it last was.
const REFIT_GROWTH: f64 = 2.0;
/// An unproven hypothesis's own guided growth stops at this many times its bin at birth, until it is proven (above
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
pub const PHASES: [&str; 5] = [
    "exploring: proofs and refits",
    "exploring: births",
    "exploring: starving",
    "exploring: domination and the slot limit",
    "exploring: guided growth",
];

/// A birth duplicating a live hypothesis of its kind (sharing this share of its bin) is not born.
const DUPLICATE: f64 = 0.9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Live,
    Starved,
    Ended,
}

/// A candidate surface and the region's facets holding it.
struct Hypothesis {
    id: usize,
    surface: Surface,
    proven: bool,
    /// The region's facets holding it, in the order they joined it.
    bin: Vec<usize>,
    /// A facet it was born on: its home piece is the piece of its bin holding it.
    home: usize,
    fitted_at: usize,
    checked_at: usize,
    born_with: usize,
    /// Facets its own guided growth joined while unproven.
    guided: usize,
    /// Facets joined beside its bin that failed it, since it last gained one.
    misses: usize,
    /// Whether its bin gained a facet since the last checkpoint.
    gained: bool,
    state: State,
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
/// beside it a soft barrier, a level's end crossing the one of them nearest the seed; across no edge bending past
/// BEND_MAX, onto facets no region has. Each facet
/// joined is tested against every hypothesis kept (holds: its corners within SHORT_REACH x its kind's tolerance, its
/// edges along it) and goes into each bin it holds, or among the orphans. At each checkpoint (CHECK_EVERY facets, and
/// each level's end), in this order: unproven hypotheses proof-checked as their bins grow (PROVE_GROWTH), each
/// hypothesis fitted again as its bin doubles (REFIT_GROWTH), births on pieces of orphans (SPAWN_MIN), starving
/// (STARVE_MISSES), domination (DOMINATED) and the slot limit (MAX_HYPS), then each live hypothesis's guided growth. The
/// walk ends with the frontier, after WALK_IDLE idle checkpoints, or at a soft barrier with too many orphans
/// (ORPHAN_SHARE). The winner: of those holding the seed, proven on their piece holding it, the simplest kind, then the
/// largest piece, then the first born; fitted once more on that piece. None: a plane on fewer facets, as the classic
/// walk's. No cloud returned: a region seeded with it builds its own.
#[derive(Clone, Copy, Debug, Default)]
pub struct Superposition;

impl Explorer for Superposition {
    fn explore(&self, seed: usize, mesh: &Mesh, owner: &[usize], face_tol: FaceTol, plane_tol: f64, watch: &Watch) -> Explored {
        let mut walk = Walk::new(seed, mesh, owner, face_tol, plane_tol, watch);
        let (surface, facets) = walk.run();
        Explored { surface, facets, cloud: Cloud::default() }
    }
}

/// The walk's state (see [`Superposition`]).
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

    /// Whether facet `u` holds surface `s`: its corners within SHORT_REACH x the kind's tolerance, its edges along it.
    fn holds(&self, u: usize, s: &Surface) -> bool {
        self.miss(u, s).is_none()
    }

    /// Why facet `u` does not hold surface `s` (holds' test): its farthest corner off it, in the kind's tolerances,
    /// or how it does not lie along it; None: it holds it.
    fn miss(&self, u: usize, s: &Surface) -> Option<Missed> {
        let tol = self.tol(s.kind());
        let reach = SHORT_REACH * tol;
        let corner = corner_dist(u, self.mesh, s);
        if !(corner <= reach) {
            return Some(Missed::Corner(corner / tol));
        }
        along_miss(u, self.mesh, s, reach, self.face_tol)
    }

    /// How far facet `u`'s centre lies from the seed's: the walk takes its perimeter's nearest first.
    fn seed_distance(&self, u: usize) -> f64 {
        let m = self.mesh;
        norm(sub(m.centroids[u], m.centroids[self.seed]))
    }

    fn alike(&self, f: usize, u: usize) -> bool {
        super::super::similarity::score(self.mesh, f, u) >= ALIKE
    }

    /// Whether the walk's way from `f` to its neighbour `u` is a soft barrier: a facet unlike `f`.
    fn barrier(&self, f: usize, u: usize) -> bool {
        !self.alike(f, u)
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
            guided: h.guided,
            born_with: h.born_with,
            fitted_at: h.fitted_at,
        });
    }

    /// Facet `u` joins the region (from `f`): into each open hypothesis's bin it holds, else among the orphans; a
    /// hypothesis it fails, beside its bin, misses it.
    fn join(&mut self, u: usize, f: usize, bend: f64) -> bool {
        if self.inside(u) {
            return false;
        }
        self.watch.record_step(|| Event::ExploreReached { facet: u, from: f, bend: bend.max(0.0) });
        self.region.push(u);
        let mut bits = 0u8;
        for i in 0..self.hyps.len() {
            let Some(bit) = self.slot[i] else { continue };
            let why = self.miss(u, &self.hyps[i].surface);
            if why.is_none() {
                bits |= 1 << bit;
                let h = &mut self.hyps[i];
                h.bin.push(u);
                h.gained = true;
                h.misses = 0;
                if h.state == State::Starved {
                    h.state = State::Live;
                    self.record(i, Change::Fed, None);
                }
            } else {
                if let Some(why) = why {
                    let id = self.hyps[i].id;
                    self.watch.record_step(|| Event::ExploreMissed { facet: u, id, why });
                }
                if self.mesh.adjacency[u].iter().any(|e| self.member.get(&e.neighbor).is_some_and(|m| m & (1 << bit) != 0)) {
                    self.hyps[i].misses += 1;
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

    /// Kind `kind` fitted on `tris` (as fit_on gives them): the surface and whether it is proven (its profile and its
    /// largest arc seen), when the facets show enough of the kind, it is plausible, it cuts no facet and every facet
    /// holds it.
    fn fit(&self, kind: Kind, tris: &[usize]) -> Option<(Surface, bool)> {
        let on = self.fit_on(tris);
        let t0 = self.watch.step_clock();
        let (out, why) = if !enough_for(kind, &on, Shown::Patch, self.mesh, self.watch) {
            (None, "too few to tell: the facets show too little of the kind")
        } else {
            match fit_region_why(kind, &on, self.mesh, self.watch) {
                Err(_) => (None, "too few to tell: the fitter found none"),
                Ok(f) if !super::super::measurements::surface_plausible(&f.surface, self.mesh) => (None, "implausible"),
                Ok(f) if !uncut(&f.surface, tris, self.mesh, self.watch) => (None, "misfit: it cuts through a facet"),
                Ok(f) if !self.watch.watched(tris).all(|&u| self.holds(u, &f.surface)) => (None, "misfit: off a facet it was fitted on"),
                Ok(f) => {
                    let proven = kind == Kind::Plane || self.proven(&f.surface, tris);
                    (Some((f.surface, proven)), if proven { "held, proven" } else { "held, not proven" })
                }
            }
        };
        let size = self.region.len();
        self.watch.record_coarse(|| Event::ExploreFit {
            kind,
            size,
            on: on.len(),
            far: 0.0,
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
    fn rebin(&mut self, i: usize) {
        let Some(bit) = self.slot[i] else { return };
        let s = self.hyps[i].surface;
        let mut bin = Vec::new();
        for k in self.watch.indices(self.region.len()) {
            let u = self.region[k];
            let why = self.miss(u, &s);
            let on = why.is_none();
            if let Some(m) = self.member.get_mut(&u) {
                if let Some(why) = why.filter(|_| *m & (1 << bit) != 0) {
                    let id = self.hyps[i].id;
                    self.watch.record_step(|| Event::ExploreMissed { facet: u, id, why });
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
        self.recount_orphans();
    }

    /// A hypothesis born of `surface`, its bin every region facet holding it: its index, or None with no slot free.
    fn born(&mut self, surface: Surface, proven: bool, home: usize) -> Option<usize> {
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
            guided: 0,
            misses: 0,
            gained: true,
            state: State::Live,
        });
        self.slot.push(Some(bit));
        self.rebin(i);
        let h = &mut self.hyps[i];
        (h.fitted_at, h.checked_at, h.born_with) = (h.bin.len(), h.bin.len(), h.bin.len());
        self.record(i, Change::Born, None);
        if proven {
            self.record(i, Change::Proven, None);
        }
        Some(i)
    }

    /// The pieces of orphans, each in join order, the largest first (ties: the first joined).
    fn orphan_pieces(&self) -> Vec<Vec<usize>> {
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
                let Some((s, proven)) =
                    tries.into_iter().filter(|tris| !kind.curved() || tris.len() >= CURVED_SEED).find_map(|tris| self.fit(kind, tris))
                else {
                    continue;
                };
                // the same surface again: one of its kind holding as much of the region
                let held: Vec<usize> = self.watch.watched(&self.region).copied().filter(|&u| self.holds(u, &s)).collect();
                let twin = self.hyps.iter().any(|h| {
                    h.open() && h.kind() == kind && {
                        let theirs: HashSet<usize> = self.watch.watched(&h.bin).copied().collect();
                        self.watch.watched(&held).filter(|u| theirs.contains(u)).count() as f64 >= DUPLICATE * held.len().max(h.bin.len()) as f64
                    }
                });
                if twin {
                    continue;
                }
                self.born(s, proven, first);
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

    /// Hypothesis `i` fitted again on its bin and `piece`: taken where every facet of both holds the new surface (a
    /// proven one only proven still), the piece then in its bin. Whether it was taken.
    fn extend(&mut self, i: usize, piece: &[usize]) -> bool {
        let h = &self.hyps[i];
        let (kind, was_proven) = (h.kind(), h.proven);
        let tris: Vec<usize> = self.watch.watched(&h.bin).chain(piece).copied().collect();
        let Some((s, proven)) = self.fit(kind, &tris) else { return false };
        if was_proven && !proven {
            return false;
        }
        self.hyps[i].surface = s;
        self.rebin(i);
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

    /// Each unproven hypothesis whose bin grew PROVE_GROWTH times since last checked (or whose guided growth reached
    /// its cap), checked again on its bin.
    fn prove(&mut self, i: usize) {
        let h = &self.hyps[i];
        let cap = (UNPROVEN_REACH * h.born_with.max(1) as f64) as usize;
        if h.proven || !h.open() || ((h.bin.len() as f64) < PROVE_GROWTH * h.checked_at.max(1) as f64 && h.guided < cap) {
            return;
        }
        let proven = self.proven(&h.surface, &h.bin);
        let h = &mut self.hyps[i];
        h.checked_at = h.bin.len();
        if proven {
            h.proven = true;
            self.record(i, Change::Proven, None);
        }
    }

    /// Each hypothesis whose bin doubled since last fitted, fitted again on it: the new surface taken when every
    /// facet of the bin holds it (and, proven before, it still is), the region tested against it again; an unproven
    /// one whose own kind holds its bin no longer ends.
    fn refit(&mut self, i: usize) {
        let h = &self.hyps[i];
        if !h.open() || (h.bin.len() as f64) < REFIT_GROWTH * h.fitted_at.max(1) as f64 {
            return;
        }
        let (kind, bin, was_proven) = (h.kind(), h.bin.clone(), h.proven);
        self.hyps[i].fitted_at = bin.len();
        match self.fit(kind, &bin) {
            Some((s, proven)) if proven || !was_proven => {
                self.hyps[i].surface = s;
                self.rebin(i);
                self.record(i, Change::Refitted, None);
                if proven && !was_proven {
                    self.hyps[i].proven = true;
                    self.hyps[i].checked_at = self.hyps[i].bin.len();
                    self.record(i, Change::Proven, None);
                }
            }
            None if !was_proven => self.end(i, Change::Refuted, None),
            _ => self.record(i, Change::RefitRefused, None),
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

    /// Domination (a larger proven hypothesis holding DOMINATED of one's home piece by area ends it), then the slot
    /// limit (past MAX_HYPS, the unproven first, the smallest home piece first).
    fn prune(&mut self) {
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
        for a in 0..self.hyps.len() {
            if !self.hyps[a].open() || homes[a].1 <= 0.0 {
                continue;
            }
            let by = (0..self.hyps.len()).find(|&b| {
                b != a && self.hyps[b].open() && self.hyps[b].proven && homes[b].1 > homes[a].1 && {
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
            let Some(i) = (0..self.hyps.len())
                .filter(|&i| self.hyps[i].open())
                .min_by(|&a, &b| self.hyps[a].proven.cmp(&self.hyps[b].proven).then(homes[a].1.total_cmp(&homes[b].1)).then(a.cmp(&b)))
            else {
                break;
            };
            self.end(i, Change::Pruned, None);
        }
    }

    /// Each live hypothesis grown by its surface, in birth order: every open neighbour of its bin that holds it and is
    /// no soft barrier (alike, its step within the average's jump) joins (an unproven one's growth capped at
    /// UNPROVEN_REACH x its bin at birth), until none does. A barrier waits for the level's end, as the frontier's.
    fn guide(&mut self) {
        for i in 0..self.hyps.len() {
            if self.hyps[i].state != State::Live {
                continue;
            }
            let mut at = 0;
            loop {
                let h = &self.hyps[i];
                let cap = (UNPROVEN_REACH * h.born_with.max(1) as f64) as usize;
                if (!h.proven && h.bin.len() >= cap) || self.watch.ticks(1) {
                    break;
                }
                let Some(&f) = h.bin.get(at) else { break };
                at += 1;
                for k in 0..self.mesh.adjacency[f].len() {
                    let e = &self.mesh.adjacency[f][k];
                    let (u, angle) = (e.neighbor, e.angle);
                    if self.inside(u) || !self.open_edge(f, k) || self.barrier(f, u) || !self.holds(u, &self.hyps[i].surface) {
                        continue;
                    }
                    if self.join(u, f, angle) && !self.hyps[i].proven {
                        self.hyps[i].guided += 1;
                    }
                }
            }
        }
    }

    /// The checkpoint, in the RFC's order: proofs and refits (birth order), births, starving, domination and the slot
    /// limit, guided growth. Whether any bin gained since the last.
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
        self.guide();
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
        let mut charge = self.watch.charge("exploring's hypotheses");
        loop {
            let mut paused = false;
            while let Some(std::cmp::Reverse((_, u, f, angle))) = self.frontier.pop() {
                if self.watch.ticks(1) {
                    break;
                }
                if self.inside(u) {
                    continue;
                }
                let angle = f64::from_bits(angle);
                if self.barrier(f, u) {
                    self.soft.push((u, f, angle));
                    continue;
                }
                if self.join(u, f, angle) && self.region.len() >= next {
                    paused = true;
                    break;
                }
            }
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
                break;
            }
            if paused || !self.frontier.is_empty() {
                continue;
            }
            // the level's end: the soft barrier nearest the seed crossed, unless too many orphans
            self.soft.retain(|b| !self.member.contains_key(&b.0));
            if self.soft.is_empty() || !self.may_cross() {
                break;
            }
            let best = self.watch.indices(self.soft.len()).min_by(|&a, &b| {
                let (ua, fa, _) = self.soft[a];
                let (ub, fb, _) = self.soft[b];
                self.seed_distance(ua).total_cmp(&self.seed_distance(ub)).then(ua.cmp(&ub)).then(fa.cmp(&fb))
            });
            let Some(k) = best else { break };
            let (u, f, angle) = self.soft.swap_remove(k);
            self.join(u, f, angle);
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

    /// The winner (see [`Superposition`]): its surface, fitted once more on its seed piece, and that piece, sorted.
    fn winner(&mut self) -> (Surface, Vec<usize>) {
        let t = self.seed;
        let mut best: Option<(usize, Vec<usize>, f64)> = None;
        for i in 0..self.hyps.len() {
            if !self.hyps[i].open() {
                continue;
            }
            let piece = self.piece(&self.hyps[i].bin, t);
            if piece.is_empty() || !(self.hyps[i].proven || self.proven(&self.hyps[i].surface, &piece)) {
                continue;
            }
            let area = self.area(&piece);
            let better = best.as_ref().is_none_or(|(b, _, ba)| {
                let (kb, ki) = (self.hyps[*b].kind() as u8, self.hyps[i].kind() as u8);
                ki < kb || (ki == kb && area > *ba)
            });
            if better {
                best = Some((i, piece, area));
            }
        }
        if let Some((i, piece, _)) = best {
            let kind = self.hyps[i].kind();
            let surface = match self.fit(kind, &piece) {
                Some((s, _)) => s,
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
            if let Some((s, _)) = self.fit(Kind::Plane, &tris) {
                let mut facets = tris;
                facets.sort_unstable();
                return (s, facets);
            }
        }
        (self.own_plane(), vec![t])
    }
}
