//! The planes among a region's facets, found by the facets alone ([`planes`]): from each facet no plane has, the
//! largest first, a plane grown over every facet beside it (in the region) that lies on it, its normal within
//! Settings::plane_angle of the plane's and each corner within the reach of it. The plane is its facets' area-weighted
//! mean normal through their area-weighted centroid, so it follows its facets and never bends. A plane of fewer than
//! Settings::plane_min facets is none (a flat band of a curve's facets, or the two halves of a quad) unless it stands
//! apart ([`stands_apart`]) and is a whole polygon ([`is_polygon`]: k facets a polygon of k + 2 corners, none inside,
//! its corners' angles all alike: two facets a rectangle, three a pentagon, four a hexagon); a single facet is no
//! plane, nor one with a facet beside it (across a side that is no wall) alike the facet it borders ([`alike_beside`]):
//! a band of a faceted curve has, its next band. No plane, of any size, is an open strip ([`open_strip`]): each facet
//! on its outline, beside a facet across no wall, as a row of a faceted curve is (a flat face holds facets away from
//! its outline; a narrow one, a chamfer, meets its neighbours at creases), nor meets its neighbours gently over much
//! of its outline ([`gentle_outline`]: a flat panel of a faceted curve, the next panels a chord's angle round), nor is
//! a chord of a curve ([`chord_of_curve`]: with the facets beside it gently, on one cylinder or cone). A
//! larger plane may border alike facets: an evenly meshed face meets a gentle curve's facets of its own shape here and
//! there.

use super::geom::{V3, dot, norm, normalize, sub};
use super::mesh::{Mesh, exact_key};
use super::watch::{Error, Watch, vec_bytes};

/// What the detection reads by (the viewer's Similar game's defaults too).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// Two facets bending apart by this much or more (degrees) are walled: no plane crosses between them.
    pub wall: f64,
    /// A facet is on a plane while its normal turns from the plane's by less than this (degrees).
    pub plane_angle: f64,
    /// How far a corner may lie off a plane (mm); None: the mesh's tolerance x SHORT_REACH.
    pub reach: Option<f64>,
    /// The fewest facets a plane needs, unless it stands apart ([`stands_apart`]).
    pub plane_min: usize,
    /// A smaller plane stands apart when no facet beside it is this alike or more (or when walled all round).
    pub apart: f64,
    /// A small plane's corners may differ from a whole polygon's by this much (degrees): k facets k + 2 corners, each
    /// of 180 x k / (k + 2) degrees.
    pub polygon_angle: f64,
    /// A facet beside a plane this alike or more to the plane's facet it borders is alike it ([`alike_beside`]).
    pub stop: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { wall: 30.0, plane_angle: 1.0, reach: None, plane_min: 10, apart: 0.05, polygon_angle: 5.0, stop: 0.7 }
    }
}

impl Settings {
    /// How far a corner may lie off a plane on `mesh` (mm).
    pub fn reach(&self, mesh: &Mesh) -> f64 {
        self.reach.filter(|r| r.is_finite() && *r > 0.0).unwrap_or(super::painting::SHORT_REACH * mesh.exact())
    }
}

/// The relative difference of a side or the area at which two facets score 0 ([`score`]).
pub const UNLIKE: f64 = 0.25;
/// Two sides within this many degrees of parallel make their facets one band of a strip ([`score`]).
pub const PARALLEL: f64 = 4.0;
/// How many times less the sizes count for facets with parallel sides ([`score`]).
pub const PARALLEL_EASE: f64 = 4.0;

/// Facet `t`'s sides' lengths, sorted; zeros for a facet not on the mesh.
pub fn sides(mesh: &Mesh, t: usize) -> [f64; 3] {
    if t >= mesh.count {
        return [0.0; 3];
    }
    let c = |k: usize| mesh.corner(t, k);
    let mut s = [norm(sub(c(1), c(0))), norm(sub(c(2), c(1))), norm(sub(c(0), c(2)))];
    s.sort_unstable_by(f64::total_cmp);
    s
}

/// How alike facets `f` and `g` are, 0 (unlike) to 1 (the same); 0 for a facet not on the mesh. Their sides sorted by
/// length (so a facet mirrored or turned over an edge, the other half of a quad, is the same), the worst difference of
/// a side, and of their areas, against UNLIKE (a facet differing by that much scores 0). The differences are measured
/// against the facets' size: a side's against the longest side of the two, the area's against the equilateral
/// triangle on that side. So two near equilateral facets compare as by their own sides and areas, and two long thin
/// ones (rows of a ruled surface, cut across its curve unevenly) by their length: a needle twice as wide as another is
/// as much a needle. Two facets side by side with a pair of parallel sides (besides the one they share, within
/// PARALLEL degrees: a quad's halves, a row along a curve, a trapezoid strip) are one band of a strip: their sizes
/// count PARALLEL_EASE times less.
pub fn score(mesh: &Mesh, f: usize, g: usize) -> f64 {
    if f >= mesh.count || g >= mesh.count {
        return 0.0;
    }
    let (a, b) = (sides(mesh, f), sides(mesh, g));
    // the facets' size: the longest side of the two, and the equilateral triangle's area on it
    let longest = a[2].max(b[2]);
    let full = 3f64.sqrt() / 4.0 * longest * longest;
    if longest <= 0.0 || full <= 0.0 {
        return if a == b { 1.0 } else { 0.0 };
    }
    let mut worst = (mesh.areas[f] - mesh.areas[g]).abs() / full;
    for k in 0..3 {
        worst = worst.max((a[k] - b[k]).abs() / longest);
    }
    if parallel(mesh, f, g) <= PARALLEL {
        worst /= PARALLEL_EASE;
    }
    if !worst.is_finite() {
        return 0.0;
    }
    (1.0 - worst / UNLIKE).max(0.0)
}

/// The bend between facets `f` and `g` (degrees, 0 coplanar): the angle between their normals.
pub fn bend(mesh: &Mesh, f: usize, g: usize) -> f64 {
    match (mesh.normals.get(f), mesh.normals.get(g)) {
        (Some(&a), Some(&b)) => dot(a, b).clamp(-1.0, 1.0).acos().to_degrees(),
        _ => 180.0,
    }
}

/// The corners facet `t` shares with facet `u` (within a millionth of the diagonal): their numbers 0 to 2 in `t`.
fn shared(mesh: &Mesh, t: usize, u: usize) -> Vec<usize> {
    let close = 1e-6 * mesh.diagonal;
    (0..3).filter(|&k| (0..3).any(|j| norm(sub(mesh.corner(t, k), mesh.corner(u, j))) <= close)).collect()
}

/// Facet `t`'s side from corner `k` to the next, its direction (unit; zero for none).
fn side_dir(mesh: &Mesh, t: usize, k: usize) -> V3 {
    let d = sub(mesh.corner(t, (k + 1) % 3), mesh.corner(t, k));
    let l = norm(d);
    if l > 0.0 { [d[0] / l, d[1] / l, d[2] / l] } else { [0.0; 3] }
}

/// The least angle (degrees) between a side of facet `f` and a side of facet `g`, as lines (either way along), the
/// side they share left out; 90 for facets that share no side.
pub fn parallel(mesh: &Mesh, f: usize, g: usize) -> f64 {
    if f >= mesh.count || g >= mesh.count {
        return 90.0;
    }
    let (sf, sg) = (shared(mesh, f, g), shared(mesh, g, f));
    if sf.len() != 2 || sg.len() != 2 {
        return 90.0;
    }
    // the sides not shared: those from a corner to the next where not both are shared
    let own = |s: &[usize]| -> Vec<usize> { (0..3).filter(|&k| !(s.contains(&k) && s.contains(&((k + 1) % 3)))).collect() };
    let mut best = 0.0f64;
    for &i in &own(&sf) {
        for &j in &own(&sg) {
            best = best.max(dot(side_dir(mesh, f, i), side_dir(mesh, g, j)).abs());
        }
    }
    best.min(1.0).acos().to_degrees()
}

/// A plane: its facets (the first its seed) and the plane they lie on.
#[derive(Clone, Debug, PartialEq)]
pub struct Plane {
    pub facets: Vec<usize>,
    /// Its unit normal and a point on it (the facets' area-weighted centroid).
    pub normal: V3,
    pub point: V3,
}

/// A plane as it grows: its facets' area-weighted sums of normals and centroids.
struct Sums {
    n: V3,
    c: V3,
    a: f64,
}

impl Sums {
    fn of(mesh: &Mesh, t: usize) -> Sums {
        let mut s = Sums { n: [0.0; 3], c: [0.0; 3], a: 0.0 };
        s.add(mesh, t);
        s
    }
    fn add(&mut self, mesh: &Mesh, t: usize) {
        let a = mesh.areas[t];
        for k in 0..3 {
            self.n[k] += mesh.normals[t][k] * a;
            self.c[k] += mesh.centroids[t][k] * a;
        }
        self.a += a;
    }
    fn normal(&self) -> V3 {
        normalize(self.n)
    }
    fn point(&self) -> V3 {
        if self.a > 0.0 { [self.c[0] / self.a, self.c[1] / self.a, self.c[2] / self.a] } else { self.c }
    }
    /// Facet `t`'s farthest corner from the plane, None when its normal turns from the plane's by `angle` degrees or
    /// more or a corner lies past `reach`.
    fn holds(&self, mesh: &Mesh, t: usize, angle: f64, reach: f64) -> Option<f64> {
        let (n, c) = (self.normal(), self.point());
        if dot(n, mesh.normals[t]) < angle.to_radians().cos() {
            return None;
        }
        let far = (0..3).map(|k| {
            let p = mesh.corner(t, k);
            ((p[0] - c[0]) * n[0] + (p[1] - c[1]) * n[1] + (p[2] - c[2]) * n[2]).abs()
        });
        let far = far.fold(0.0, f64::max);
        (far <= reach).then_some(far)
    }
}

/// The planes among `facets` (a region of `mesh`), the largest seed first; facets of none, degenerate or off the mesh
/// are left out. Empty once the watch says to stop.
///
/// # Errors
/// Error::Cancelled once `watch` says so; Error::Refused past its memory quota.
pub fn planes(mesh: &Mesh, facets: &[usize], settings: &Settings, watch: &Watch) -> Result<Vec<Plane>, Error> {
    let reach = settings.reach(mesh);
    // each facet's plane: NONE outside the region, FREE in it and on none yet, REJECTED on a plane too small
    const NONE: usize = usize::MAX;
    const FREE: usize = usize::MAX - 1;
    const REJECTED: usize = usize::MAX - 2;
    let mut plane = vec![NONE; mesh.count];
    let mut held = watch.charge("plane detection: the planes");
    for (i, &t) in watch.watched(facets.iter().enumerate()) {
        held.at(i, || vec_bytes(&plane));
        if t < mesh.count && !mesh.degenerate[t] && mesh.areas[t] > 0.0 {
            plane[t] = FREE;
        }
    }
    let mut order: Vec<usize> = watch.watched(facets).copied().filter(|&t| plane.get(t) == Some(&FREE)).collect();
    order.sort_unstable_by(|&a, &b| mesh.areas[b].total_cmp(&mesh.areas[a]).then(a.cmp(&b)));
    order.dedup();
    watch.check()?;
    let mut out: Vec<Plane> = Vec::new();
    for &seed in watch.watched(&order) {
        if plane[seed] != FREE {
            continue;
        }
        let id = out.len();
        plane[seed] = id;
        let mut sums = Sums::of(mesh, seed);
        let mut grown = vec![seed];
        let mut i = 0;
        while i < grown.len() {
            if watch.ticks(1) {
                break;
            }
            let t = grown[i];
            i += 1;
            for e in &mesh.adjacency[t] {
                let u = e.neighbor;
                if plane.get(u) == Some(&FREE) && sums.holds(mesh, u, settings.plane_angle, reach).is_some() {
                    plane[u] = id;
                    sums.add(mesh, u);
                    grown.push(u);
                }
            }
        }
        held.at(id, || vec_bytes(&plane) + out.iter().map(|p| vec_bytes(&p.facets)).sum::<usize>());
        if watch.stopped() {
            return Ok(Vec::new());
        }
        let small = grown.len() < settings.plane_min;
        let rejected = open_strip(mesh, &grown, &plane, id, settings)
            || gentle_outline(mesh, &grown, &plane, id, settings)
            || (small
                && (grown.len() < 2
                    || alike_beside(mesh, &grown, &plane, id, settings)
                    || !stands_apart(mesh, &grown, &plane, id, settings)
                    || !is_polygon(mesh, &grown, settings.polygon_angle)))
            || chord_of_curve(mesh, &grown, &plane, id, settings, reach, watch);
        if rejected {
            for &t in &grown {
                plane[t] = REJECTED;
            }
            continue;
        }
        out.push(Plane { facets: grown, normal: sums.normal(), point: sums.point() });
    }
    watch.check()?;
    Ok(out)
}

/// The most facets a polygon may have ([`is_polygon`]).
pub const POLYGON_MOST: usize = 30;

/// Whether `facets` (a few, of one plane) make a whole polygon: their outline one loop of as many corners as facets
/// and two (so no corner inside it), each corner's angle within `tolerance` degrees of 180 x (k / (k + 2)) for k
/// facets (90 for two: a rectangle; 108 for three: a pentagon). Corners match by their exact position.
pub fn is_polygon(mesh: &Mesh, facets: &[usize], tolerance: f64) -> bool {
    // a polygon of a few facets: past POLYGON_MOST none (and no outline walked longer than that)
    if facets.len() > POLYGON_MOST {
        return false;
    }
    let key = |t: usize, k: usize| exact_key(mesh.corner(t, k));
    // the outline: each facet's sides (corner to next) that no other of the facets has (the other way along)
    let mut sides: Vec<([u64; 3], [u64; 3], V3, V3)> = Vec::new();
    for &t in facets {
        if t >= mesh.count {
            return false;
        }
        for k in 0..3 {
            let (a, b) = (key(t, k), key(t, (k + 1) % 3));
            let inner = facets.iter().any(|&u| u != t && u < mesh.count && (0..3).any(|j| key(u, j) == b && key(u, (j + 1) % 3) == a));
            if !inner {
                sides.push((a, b, mesh.corner(t, k), mesh.corner(t, (k + 1) % 3)));
            }
        }
    }
    let n = facets.len() + 2;
    if sides.len() != n {
        return false;
    }
    // one loop through them all, each corner's angle between the side in and the side out
    let want = 180.0 * facets.len() as f64 / n as f64;
    let mut at = 0;
    for _ in 0..n {
        let (_, b, pa, pb) = sides[at];
        let Some(next) = sides.iter().position(|s| s.0 == b) else { return false };
        let pc = sides[next].3;
        let (u, w) = (sub(pa, pb), sub(pc, pb));
        let (lu, lw) = (norm(u), norm(w));
        if lu <= 0.0 || lw <= 0.0 {
            return false;
        }
        let angle = (dot(u, w) / (lu * lw)).clamp(-1.0, 1.0).acos().to_degrees();
        if (angle - want).abs() > tolerance {
            return false;
        }
        at = next;
    }
    at == 0
}

/// Whether plane `id` (its `facets`; `plane` each facet's plane) has a facet beside it, across a side that is no
/// wall (a bend below Settings::wall), alike the facet it borders (its score Settings::stop or more): a plane's facets
/// are none like their neighbours, a band of a faceted curve is (its next band, turned by a chord's angle).
pub fn alike_beside(mesh: &Mesh, facets: &[usize], plane: &[usize], id: usize, settings: &Settings) -> bool {
    facets.iter().any(|&t| {
        mesh.adjacency[t].iter().any(|e| {
            let u = e.neighbor;
            plane.get(u) != Some(&id) && bend(mesh, t, u) < settings.wall && score(mesh, t, u) >= settings.stop
        })
    })
}

/// How many kinds of corner the outline of `facets` (of one plane, its unit `normal`) has: the angle inside it at each
/// corner of each loop of the outline (holes too; 0 to 360, the inside on the left of the facets' sides along it), a
/// corner within `tolerance` degrees of straight (180) none, and corners within `tolerance` of the first of a kind
/// that kind. Corners match by their exact position. A flat face's outline turns at a few kinds of corner (a
/// rectangle's 90 degrees, a faceted circle's one angle again and again); a patch of a curve flat within the plane's
/// tolerance ends wherever its facets stop lying on it, at corners of every angle. Watched: counts what it walked
/// once the watch says to stop.
pub fn corner_kinds(mesh: &Mesh, facets: &[usize], normal: V3, tolerance: f64, watch: &Watch) -> usize {
    use std::collections::{HashMap, HashSet};
    let key = |t: usize, k: usize| exact_key(mesh.corner(t, k));
    // every side of the facets, by its corners; the outline's: those no other facet has the other way along
    let mut all: HashSet<([u64; 3], [u64; 3])> = HashSet::new();
    for &t in watch.watched(facets) {
        if t < mesh.count {
            for k in 0..3 {
                all.insert((key(t, k), key(t, (k + 1) % 3)));
            }
        }
    }
    let mut next: HashMap<[u64; 3], (V3, V3)> = HashMap::new();
    for &t in watch.watched(facets) {
        if t >= mesh.count {
            continue;
        }
        for k in 0..3 {
            let (a, b) = (key(t, k), key(t, (k + 1) % 3));
            if !all.contains(&(b, a)) {
                next.insert(a, (mesh.corner(t, k), mesh.corner(t, (k + 1) % 3)));
            }
        }
    }
    // each outline corner's inside angle: from the side into it to the side out of it, turned about the normal
    let mut angles: Vec<f64> = Vec::new();
    for (pa, pb) in watch.watched(next.values()) {
        let Some(&(_, pc)) = next.get(&exact_key(*pb)) else { continue };
        let (u, w) = (sub(*pb, *pa), sub(pc, *pb));
        let turn = dot(normal, super::geom::cross(u, w)).atan2(dot(u, w)).to_degrees();
        let inside = 180.0 - turn;
        if (inside - 180.0).abs() > tolerance {
            angles.push(inside);
        }
    }
    angles.sort_unstable_by(f64::total_cmp);
    let mut kinds = 0;
    let mut first = f64::NEG_INFINITY;
    for &a in &angles {
        if a - first > tolerance {
            kinds += 1;
            first = a;
        }
    }
    kinds
}

/// The most of a plane's outline (its sides, by number) that may bend into its neighbours gently ([`gentle_outline`]).
pub const GENTLE_MOST: f64 = 0.4;

/// Whether plane `id` (its `facets`; `plane` each facet's plane) meets its neighbours gently: GENTLE_MOST of its
/// outline's sides or more across no wall (a bend below Settings::wall; a side with no neighbour is a wall). A flat face
/// meets the faces round it at creases, gently only where a fillet or a curve runs on from it tangent; a flat panel of
/// a faceted curve meets the next panels a chord's angle round, gently nearly all round.
pub fn gentle_outline(mesh: &Mesh, facets: &[usize], plane: &[usize], id: usize, settings: &Settings) -> bool {
    let (mut gentle, mut outline) = (0usize, 0usize);
    for &t in facets {
        let sides = &mesh.adjacency[t];
        outline += 3usize.saturating_sub(sides.len());
        for e in sides {
            if plane.get(e.neighbor) != Some(&id) {
                outline += 1;
                if bend(mesh, t, e.neighbor) < settings.wall {
                    gentle += 1;
                }
            }
        }
    }
    outline > 0 && gentle as f64 >= GENTLE_MOST * outline as f64
}

/// Whether plane `id` (its `facets`; `plane` each facet's plane) is an open strip: each of its facets on its outline
/// with a side of it into a facet across no wall (a bend below Settings::wall), so none inside it and none walled all
/// round. A row of a faceted curve is one, between its next rows turned a chord's angle either side, whatever walls
/// end it; a flat face holds facets away from its outline, a narrow one (a chamfer) meets its neighbours at creases.
pub fn open_strip(mesh: &Mesh, facets: &[usize], plane: &[usize], id: usize, settings: &Settings) -> bool {
    facets.iter().all(|&t| mesh.adjacency[t].iter().any(|e| plane.get(e.neighbor) != Some(&id) && bend(mesh, t, e.neighbor) < settings.wall))
}

/// Whether plane `id` (its `facets`; `plane` each facet's plane) is a chord of a curve: with the facets beside it across
/// no wall (a bend below Settings::wall), every corner within `reach` of one cylinder or cone. A faceted cylinder's or
/// cone's flat panel and the panels either side have their corners on it, a chord's angle round; a flat face's corners
/// spread over it, off any cylinder that holds a tangent fillet's first row beside it.
pub fn chord_of_curve(mesh: &Mesh, facets: &[usize], plane: &[usize], id: usize, settings: &Settings, reach: f64, watch: &Watch) -> bool {
    use super::fit::fit_region_as;
    use super::measurements::corner_dist;
    use super::surface::Kind;
    let mut all: Vec<usize> = facets.to_vec();
    for &t in watch.watched(facets) {
        for e in &mesh.adjacency[t] {
            let u = e.neighbor;
            if plane.get(u) != Some(&id) && bend(mesh, t, u) < settings.wall {
                all.push(u);
            }
        }
    }
    if all.len() == facets.len() {
        return false;
    }
    all.sort_unstable();
    all.dedup();
    let holds = |set: &[usize]| {
        [Kind::Cylinder, Kind::Cone].into_iter().any(|k| {
            fit_region_as(k, set, mesh, watch)
                .is_some_and(|f| !f.start_only && watch.watched(set).all(|&t| corner_dist(t, mesh, &f.surface) <= reach))
        })
    };
    // a large plane: its band first, its facets on its outline and the facets beside it gently, where a curve it is a
    // chord of shows (its inside lies flat on any such surface). Fitted on a few hundred facets rather than thousands:
    // none holding the band is taken as none holding the whole. A band of half the facets or more is no cheaper: the
    // whole fitted alone, as it is
    let band = outline_band(mesh, facets, plane, id, &all, watch);
    if band.len() * 2 < all.len() && !holds(&band) {
        return false;
    }
    holds(&all)
}

/// The band round plane `id` (its `facets`; `plane` each facet's plane) within `all` (its facets and those beside it
/// gently): its facets with a side on its outline (a neighbour of another plane or none, or a side with none), and
/// the facets of `all` beside it. Sorted.
fn outline_band(mesh: &Mesh, facets: &[usize], plane: &[usize], id: usize, all: &[usize], watch: &Watch) -> Vec<usize> {
    let mut band: Vec<usize> = all.iter().copied().filter(|&t| plane.get(t) != Some(&id)).collect();
    for &t in watch.watched(facets) {
        let sides = &mesh.adjacency[t];
        if sides.len() < 3 || sides.iter().any(|e| plane.get(e.neighbor) != Some(&id)) {
            band.push(t);
        }
    }
    band.sort_unstable();
    band
}

/// Whether plane `id` (its `facets`; `plane` each facet's plane) stands apart: every side of its outline a wall (a
/// bend of Settings::wall or more, or no neighbour), or no facet beside it alike (its score against the facet it
/// borders below Settings::apart).
pub fn stands_apart(mesh: &Mesh, facets: &[usize], plane: &[usize], id: usize, settings: &Settings) -> bool {
    let (mut walled, mut unlike) = (true, true);
    for &t in facets {
        for e in &mesh.adjacency[t] {
            let u = e.neighbor;
            if plane.get(u) == Some(&id) {
                continue;
            }
            if bend(mesh, t, u) < settings.wall {
                walled = false;
            }
            if score(mesh, t, u) >= settings.apart {
                unlike = false;
            }
            if !walled && !unlike {
                return false;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    // a unit square of two facets, and a third facet beside it, twice as long, folded up by 90 degrees
    fn folded() -> Mesh {
        #[rustfmt::skip]
        let p = vec![
            0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0,
            0.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0,
            1.0, 0.0, 0.0, 1.0, 0.0, 2.0, 1.0, 1.0, 0.0,
        ];
        Mesh::new(p).unwrap()
    }

    #[test]
    fn a_quads_halves_are_the_same() {
        let m = folded();
        assert!((score(&m, 0, 1) - 1.0).abs() < 1e-12);
        assert!(parallel(&m, 0, 1) < 1e-9);
        assert!(bend(&m, 0, 1) < 1e-9);
    }

    #[test]
    fn needles_of_one_length_are_alike_however_wide() {
        // two rows of a ruled surface side by side, 0.94 long, one 0.001 wide and one 0.0005 (as an arc cut unevenly)
        #[rustfmt::skip]
        let p = vec![
            0.0, 0.0, 0.0, 0.94, 0.0, 0.0, 0.0, 0.001, 0.0,
            0.94, 0.0, 0.0, 0.0, 0.0, 0.0, 0.94, -0.0005, 0.0,
        ];
        let m = Mesh::new(p).unwrap();
        assert!(score(&m, 0, 1) > 0.99);
        // two equilateral facets scaled by a tenth: their area a fifth apart, as compared by their own size
        let e = |s: f64, x: f64| vec![x, 0.0, 0.0, x + s, 0.0, 0.0, x + s / 2.0, s * 3f64.sqrt() / 2.0, 0.0];
        let m = Mesh::new([e(1.0, 0.0), e(0.9, 5.0)].concat()).unwrap();
        assert!((score(&m, 0, 1) - (1.0 - 0.19 / UNLIKE)).abs() < 1e-9);
    }

    #[test]
    fn rows_of_an_unevenly_cut_arc_are_alike() {
        use super::super::plane_examples::{PATCH_51, PATCH_51_PAIR};
        let m = Mesh::new(PATCH_51.to_vec()).unwrap();
        let [wide, narrow] = PATCH_51_PAIR;
        // twice as wide, as long: alike (by their own widths only 0.5)
        assert!(score(&m, wide, narrow) > 0.99, "{}", score(&m, wide, narrow));
    }

    #[test]
    fn a_larger_facet_is_unlike() {
        let m = folded();
        assert_eq!(score(&m, 0, 2), 0.0);
        assert!((bend(&m, 0, 2) - 90.0).abs() < 1e-9);
        assert_eq!(score(&m, 0, 99), 0.0);
    }

    // a unit cube, two facets a face
    fn cube() -> Mesh {
        let v = |i: usize| -> [f64; 3] { [(i & 1) as f64, ((i >> 1) & 1) as f64, ((i >> 2) & 1) as f64] };
        let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
        let mut p = Vec::new();
        for q in quads {
            for tri in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
                for i in tri {
                    p.extend_from_slice(&v(i));
                }
            }
        }
        Mesh::new(p).unwrap()
    }

    #[test]
    fn a_cubes_faces_are_planes_standing_apart() {
        let m = cube();
        let all: Vec<usize> = (0..m.count).collect();
        let found = planes(&m, &all, &Settings::default(), &Watch::none()).unwrap();
        assert_eq!(found.len(), 6);
        assert!(found.iter().all(|p| p.facets.len() == 2));
    }

    #[test]
    fn small_planes_need_to_stand_apart() {
        let m = cube();
        let all: Vec<usize> = (0..m.count).collect();
        // walls of 90 degrees no more: the faces' neighbours are alike, so none stands apart
        let s = Settings { wall: 120.0, ..Settings::default() };
        assert!(planes(&m, &all, &s, &Watch::none()).unwrap().is_empty());
        // nor as planes of any size: each face borders squares alike its own across sides no longer walls (a band of
        // a faceted curve)
        let s = Settings { wall: 120.0, plane_min: 2, ..Settings::default() };
        assert!(planes(&m, &all, &s, &Watch::none()).unwrap().is_empty());
        // nor with alike neighbours no matter: each face, both its facets on its outline and no wall round it, is an
        // open strip
        let s = Settings { wall: 120.0, plane_min: 2, stop: 1.1, ..Settings::default() };
        assert!(planes(&m, &all, &s, &Watch::none()).unwrap().is_empty());
        // a plane needs no more than two facets: at walls of 90 degrees again, six
        let s = Settings { plane_min: 2, stop: 1.1, ..Settings::default() };
        assert_eq!(planes(&m, &all, &s, &Watch::none()).unwrap().len(), 6);
    }

    #[test]
    fn only_the_regions_facets() {
        let m = cube();
        // a face's two facets a plane; facet 2 alone none: its other half, outside the region, is a neighbour on the
        // mesh all the same, coplanar and alike, so it does not stand apart
        let found = planes(&m, &[0, 1, 2, 99], &Settings::default(), &Watch::none()).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].facets.len(), 2);
    }

    // a regular polygon of `corners` corners as a fan from its first corner, z = 0; stretched along x by `stretch`
    fn fan(corners: usize, stretch: f64) -> Mesh {
        let at = |i: usize| {
            let a = std::f64::consts::TAU * i as f64 / corners as f64;
            [stretch * a.cos(), a.sin(), 0.0]
        };
        let mut p = Vec::new();
        for i in 1..corners - 1 {
            for c in [at(0), at(i), at(i + 1)] {
                p.extend_from_slice(&c);
            }
        }
        Mesh::new(p).unwrap()
    }

    #[test]
    fn whole_polygons() {
        for corners in 4..=7 {
            let m = fan(corners, 1.0);
            let all: Vec<usize> = (0..m.count).collect();
            assert!(is_polygon(&m, &all, 5.0), "{corners} corners");
            assert!(!is_polygon(&m, &all[1..], 5.0), "{corners} corners, a facet short");
        }
        // a rectangle of two facets is one, however long; a rhombus is none
        let m = fan(4, 1.0);
        let r = Mesh::new(vec![0.0, 0.0, 0.0, 5.0, 0.0, 0.0, 5.0, 1.0, 0.0, 0.0, 0.0, 0.0, 5.0, 1.0, 0.0, 0.0, 1.0, 0.0]).unwrap();
        assert!(is_polygon(&r, &[0, 1], 5.0));
        let rhombus = fan(4, 2.0);
        assert!(is_polygon(&m, &[0, 1], 5.0) && !is_polygon(&rhombus, &[0, 1], 5.0));
        // a pentagon stretched by a fifth: its corners off by more than five degrees
        assert!(!is_polygon(&fan(5, 1.2), &[0, 1, 2], 5.0));
    }

    #[test]
    fn two_flat_facets_of_a_fillet_are_no_plane() {
        use super::super::plane_examples::{PATCH_1354, PATCH_1354_PAIR};
        let m = Mesh::new(PATCH_1354.to_vec()).unwrap();
        assert!(!is_polygon(&m, &PATCH_1354_PAIR, 5.0));
        // the two alone, a region (the facets beside them on the mesh all the same); the reach on the whole part
        let s = Settings { reach: Some(0.0174927), ..Settings::default() };
        assert!(planes(&m, &PATCH_1354_PAIR, &s, &Watch::none()).unwrap().is_empty());
        // nor without the polygon rule: both beside the fillet's next facets across no wall, an open strip
        let s = Settings { polygon_angle: 180.0, ..s };
        assert!(planes(&m, &PATCH_1354_PAIR, &s, &Watch::none()).unwrap().is_empty());
        // with every side a wall as well they are one: walled round, they stand apart
        let s = Settings { wall: 0.0, ..s };
        let found = planes(&m, &PATCH_1354_PAIR, &s, &Watch::none()).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].facets.len(), 2);
    }

    #[test]
    fn a_single_facet_is_no_plane() {
        // one facet, walled all round (no neighbour): standing apart, but alone
        let m = Mesh::new(vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]).unwrap();
        assert!(planes(&m, &[0], &Settings::default(), &Watch::none()).unwrap().is_empty());
    }

    #[test]
    fn a_band_of_a_faceted_cone_is_no_plane() {
        use super::super::plane_examples::{PATCH_BAND, PATCH_BAND_FACETS, PATCH_BAND_REACH};
        let m = Mesh::new(PATCH_BAND.to_vec()).unwrap();
        let all: Vec<usize> = (0..m.count).collect();
        let s = Settings { reach: Some(PATCH_BAND_REACH), ..Settings::default() };
        let holds_band = |found: &[Plane]| found.iter().any(|p| PATCH_BAND_FACETS.iter().all(|t| p.facets.contains(t)));
        // each facet of it on its outline, beside its next bands across 2.8 degrees (no wall): an open strip, no plane
        let found = planes(&m, &all, &s, &Watch::none()).unwrap();
        assert!(!holds_band(&found));
        // with walls below those bends it is one, of all twelve
        let found = planes(&m, &all, &Settings { wall: 2.0, ..s }, &Watch::none()).unwrap();
        assert!(holds_band(&found));
    }

    #[test]
    fn a_row_of_a_faceted_fillet_is_no_plane() {
        use super::super::plane_examples::{PATCH_STRIP, PATCH_STRIP_FACETS, PATCH_STRIP_REACH};
        let m = Mesh::new(PATCH_STRIP.to_vec()).unwrap();
        let all: Vec<usize> = (0..m.count).collect();
        let s = Settings { reach: Some(PATCH_STRIP_REACH), ..Settings::default() };
        let holds_strip = |found: &[Plane]| found.iter().any(|p| PATCH_STRIP_FACETS.iter().any(|t| p.facets.contains(t)));
        // each facet of it on its outline, beside the flat face or the next row across no wall: no plane
        assert!(!holds_strip(&planes(&m, &all, &s, &Watch::none()).unwrap()));
        // with walls at every bend round it (1 degree and more) it is no open strip and meets nothing gently: a plane
        // of all ten
        let found = planes(&m, &all, &Settings { wall: 1.0, ..s }, &Watch::none()).unwrap();
        assert!(found.iter().any(|p| p.facets.len() == PATCH_STRIP_FACETS.len() && PATCH_STRIP_FACETS.iter().all(|t| p.facets.contains(t))));
    }
}
