//! The planes among a region's facets, found by the facets alone ([`planes`]): from each facet no plane has, the
//! largest first, a plane grown over every facet beside it (in the region) that lies on it, its normal within
//! Settings::plane_angle of the plane's and each corner within the reach of it. The plane is its facets' area-weighted
//! mean normal through their area-weighted centroid, so it follows its facets and never bends. A plane of fewer than
//! Settings::plane_min facets is none (a flat band of a curve's facets, or the two halves of a quad) unless it stands
//! apart ([`stands_apart`]) and is a whole polygon ([`is_polygon`]: k facets a polygon of k + 2 corners, none inside,
//! its corners' angles all alike: two facets a rectangle, three a pentagon, four a hexagon) or creased all round
//! ([`creased_round`]: every side of its outline into a facet bending from it by Settings::wall or more). A crease all
//! round bounds a flat face of any outline, where a faceted curve's facets meet their next ones a chord's angle round,
//! under a wall but on a coarse curve; a coarse curve's panel, creased all round as well, is none when it and the
//! facets alike it across its walls lie on one cylinder or cone ([`chord_across_walls`]: its next panels either side).
//! A side with no facet beside it is a wall but no crease: an open seam tells nothing of what lies across it (a mesher
//! leaves one between a curve's panels as readily as round a face), so a small plane open on a side, or standing
//! apart only by being unlike its neighbours, must still be a whole polygon. A single facet is no plane, nor one with
//! a facet beside it (across a side that is no wall) alike the facet it borders ([`alike_beside`]): a band of a
//! faceted curve has, its next band. No plane, of any size, is an open strip ([`open_strip`]): each facet on its
//! outline, beside a facet across no wall, as a row of a faceted curve is (a flat face holds facets away from its
//! outline; a narrow one, a chamfer, meets its neighbours at creases), nor meets its neighbours gently over much of
//! its outline ([`gentle_outline`]: a flat panel of a faceted curve, the next panels a chord's angle round) unless it
//! is flat inside against them ([`flat_inside`]: its facets bend among themselves FLAT_APART times less than across
//! its gentle sides) and its corners lie on more than two lines ([`on_two_lines`]). A flat face meeting a fillet or a
//! curve tangent all round is coplanar to the rounding inside and bends at the curve's first row, by half its chord's
//! angle or more; a patch grown over a faceted curve bends between its own facets as at its outline. A row between two
//! rulings of a cylinder or a cone is flat whatever it lies on (two lines that meet or are parallel lie in one plane),
//! so its flatness tells nothing: a coarse fillet's first row beside its face is one, its next row across a wall, its
//! gentle side into the face (no cylinder holds the row and the face's facets, so [`chord_of_curve`] cannot tell it).
//! Nor is any other plane a chord of a curve ([`chord_of_curve`]: with the facets beside it gently, on one cylinder or
//! cone); one taken as flat inside with its corners on more than two lines is none: a faceted cylinder's or cone's
//! facets each lie between two of its rulings, so coplanar ones between the same two, their corners on two lines. A
//! larger plane may border alike facets: an evenly meshed face meets a gentle curve's facets of its own shape here and
//! there.

use super::geom::{V3, dot, norm, normalize, sub};
use super::mesh::{Mesh, exact_key};
use super::similarity::{bend, score};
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
    /// of 180 x k / (k + 2) degrees. A small plane creased all round needs none ([`creased_round`]).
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
    let mut since = watch.step_clock();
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
    watch.worked("the facets ordered, the largest first", order.len(), since);
    since = watch.step_clock();
    // the facets grown from seeds and given up since the last plane told: told together, a recording not filled with
    // the many seeds of a curved face
    let mut given_up = 0usize;
    watch.check()?;
    let mut out: Vec<Plane> = Vec::new();
    for &seed in watch.watched(&order) {
        if plane[seed] != FREE {
            continue;
        }
        let id = out.len();
        let begun = watch.step_clock();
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
        let rejected = open_strip(mesh, &grown, &plane, id, settings) || {
            // meeting its neighbours gently over much of its outline, a plane is a face's with a fillet or a curve
            // running on from it (true) when flat inside against them with its corners on more than two lines, and
            // then no chord of a curve either; else none (false)
            let tangent = gentle_outline(mesh, &grown, &plane, id, settings)
                .then(|| flat_inside(mesh, &grown, &plane, id, settings, watch) && !on_two_lines(mesh, &grown, sums.normal(), reach, watch));
            tangent == Some(false)
                || (small
                    && (grown.len() < 2
                        || alike_beside(mesh, &grown, &plane, id, settings)
                        || !stands_apart(mesh, &grown, &plane, id, settings)
                        || (!is_polygon(mesh, &grown, settings.polygon_angle)
                            && !(creased_round(mesh, &grown, &plane, id, settings)
                                && !chord_across_walls(mesh, &grown, &plane, id, settings, reach, watch)))))
                || (tangent.is_none() && chord_of_curve(mesh, &grown, &plane, id, settings, reach, watch))
        };
        if rejected {
            for &t in &grown {
                plane[t] = REJECTED;
            }
            given_up += grown.len();
            if !small {
                watch.worked("facets grown on a plane, refused: no plane of the part", grown.len(), begun);
            }
            continue;
        }
        watch.worked("a plane found: grown from its largest facet and judged", grown.len(), begun);
        if given_up > 0 {
            watch.worked("a plane looked for (the seeds given up before it inside)", given_up, since);
        }
        (since, given_up) = (watch.step_clock(), 0);
        out.push(Plane { facets: grown, normal: sums.normal(), point: sums.point() });
    }
    if given_up > 0 {
        watch.worked("planes looked for in the facets left: none", given_up, since);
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
        mesh.edges(t).iter().any(|e| {
            let u = e.neighbor;
            plane.get(u) != Some(&id) && bend(mesh, t, u) < settings.wall && score(mesh, t, u) >= settings.stop
        })
    })
}

/// The most of a plane's outline (its sides, by number) that may bend into its neighbours gently ([`gentle_outline`]).
pub const GENTLE_MOST: f64 = 0.4;

/// Whether plane `id` (its `facets`; `plane` each facet's plane) meets its neighbours gently: GENTLE_MOST of its
/// outline's sides or more across no wall (a bend below Settings::wall; a side with no neighbour is a wall). A flat face
/// meets the faces round it at creases, gently only where a fillet or a curve runs on from it tangent; a flat panel of
/// a faceted curve meets the next panels a chord's angle round, gently nearly all round. [`planes`] still takes a plane
/// that is flat inside against its gentle sides ([`flat_inside`]) with its corners on more than two lines
/// ([`on_two_lines`]): a face with a tangent fillet or curve round much of it.
pub fn gentle_outline(mesh: &Mesh, facets: &[usize], plane: &[usize], id: usize, settings: &Settings) -> bool {
    let (mut gentle, mut outline) = (0usize, 0usize);
    for &t in facets {
        let sides = mesh.edges(t);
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

/// How many times the least bend across a gentle side of a plane's outline must exceed the largest bend between two of
/// its facets side by side for the plane to be flat inside ([`flat_inside`]): an order of magnitude. On a faceted curve
/// the facets bend by its chord's angle inside a patch and across its outline alike (by a few times more or less where
/// it is faceted unevenly, as its facets' widths differ); a flat face's facets bend among themselves only by the
/// rounding of their corners, orders of magnitude below the chord's angle of any curve running on from it.
pub const FLAT_APART: f64 = 10.0;

/// Whether plane `id` (its `facets`; `plane` each facet's plane) is flat inside against its gentle sides: the least
/// bend across a side of its outline into a facet across no wall (a bend below Settings::wall) more than FLAT_APART
/// times the largest between two of its facets side by side. A flat face's facets are coplanar to the rounding of
/// their corners, and the surface first bends at the first row of the fillet or curve running on from it, by half that
/// curve's chord angle or more; a plane grown within the reach over a faceted curve bends between its own facets as
/// much as at its outline. False with no gentle side, or one into a coplanar facet.
pub fn flat_inside(mesh: &Mesh, facets: &[usize], plane: &[usize], id: usize, settings: &Settings, watch: &Watch) -> bool {
    let (mut inside, mut outline) = (0.0f64, f64::INFINITY);
    for &t in watch.watched(facets) {
        for e in mesh.edges(t) {
            let b = bend(mesh, t, e.neighbor);
            if plane.get(e.neighbor) == Some(&id) {
                inside = inside.max(b);
            } else if b < settings.wall {
                outline = outline.min(b);
            }
        }
    }
    outline.is_finite() && FLAT_APART * inside < outline
}

/// Whether every corner of `facets` (of one plane, its unit normal `n`) lies within `reach` of one of two lines in it.
/// Two lines that meet or are parallel lie in one plane: a row of a cylinder's or a cone's facets between two of its
/// rulings is flat whatever it lies on, so its flatness tells nothing of the surface. Read for each of the corners'
/// two ways of scatter: the corners split by the side of the line along it through their centroid they lie on, each
/// side's on the line through its own (its centroid, along its long way).
pub fn on_two_lines(mesh: &Mesh, facets: &[usize], n: V3, reach: f64, watch: &Watch) -> bool {
    use super::geom::{cross, perp};
    // a line in the plane: a point and a unit direction
    type Line = ((f64, f64), (f64, f64));
    let Some(&first) = facets.first() else { return false };
    let (xh, yh) = (perp(n), normalize(cross(n, perp(n))));
    let o = mesh.corner(first, 0);
    let at = |q: V3| {
        let d = sub(q, o);
        (dot(d, xh), dot(d, yh))
    };
    let corners = || watch.watched(facets).filter(|&&t| t < mesh.count).flat_map(|&t| (0..3).map(move |k| at(mesh.corner(t, k))));
    // points' sums of 1, u, v, uu, uv, vv; their centroid and their long way (the short way a quarter turn on)
    let add = |s: &mut [f64; 6], (u, v): (f64, f64)| {
        for (k, x) in [1.0, u, v, u * u, u * v, v * v].into_iter().enumerate() {
            s[k] += x;
        }
    };
    let long = |s: &[f64; 6]| -> Option<Line> {
        if !(s[0] > 0.0) {
            return None;
        }
        let (mu, mv) = (s[1] / s[0], s[2] / s[0]);
        let (cuu, cuv, cvv) = (s[3] / s[0] - mu * mu, s[4] / s[0] - mu * mv, s[5] / s[0] - mv * mv);
        let a = 0.5 * (2.0 * cuv).atan2(cuu - cvv);
        Some(((mu, mv), (a.cos(), a.sin())))
    };
    // how far a point lies off a line, signed by its side
    let off = |((mu, mv), (du, dv)): Line, (u, v): (f64, f64)| (v - mv) * du - (u - mu) * dv;
    let mut all = [0.0f64; 6];
    for q in corners() {
        add(&mut all, q);
    }
    let Some((c, (du, dv))) = long(&all) else { return false };
    [(c, (du, dv)), (c, (-dv, du))].into_iter().any(|mid| {
        let (mut a, mut b) = ([0.0f64; 6], [0.0f64; 6]);
        for q in corners() {
            add(if off(mid, q) < 0.0 { &mut a } else { &mut b }, q);
        }
        let (la, lb) = (long(&a), long(&b));
        let on = |l: Option<Line>, q| l.is_some_and(|l| off(l, q).abs() <= reach);
        !watch.stopped() && corners().all(|q| on(la, q) || on(lb, q))
    }) && !watch.stopped()
}

/// Whether plane `id` (its `facets`; `plane` each facet's plane) is an open strip: each of its facets on its outline
/// with a side of it into a facet across no wall (a bend below Settings::wall), so none inside it and none walled all
/// round. A row of a faceted curve is one, between its next rows turned a chord's angle either side, whatever walls
/// end it; a flat face holds facets away from its outline, a narrow one (a chamfer) meets its neighbours at creases.
pub fn open_strip(mesh: &Mesh, facets: &[usize], plane: &[usize], id: usize, settings: &Settings) -> bool {
    facets.iter().all(|&t| mesh.edges(t).iter().any(|e| plane.get(e.neighbor) != Some(&id) && bend(mesh, t, e.neighbor) < settings.wall))
}

/// Whether plane `id` (its `facets`; `plane` each facet's plane) is a chord of a curve: with the facets beside it across
/// no wall (a bend below Settings::wall), every corner within `reach` of one cylinder or cone. A faceted cylinder's or
/// cone's flat panel and the panels either side have their corners on it, a chord's angle round; a flat face's corners
/// spread over it, off any cylinder that holds a tangent fillet's first row beside it. [`planes`] does not ask it of a
/// plane flat inside against its gentle sides ([`flat_inside`]) with its corners on more than two lines
/// ([`on_two_lines`]): a faceted cylinder's or cone's facets each lie between two of its rulings, so coplanar ones
/// between the same two, their corners on two lines.
pub fn chord_of_curve(mesh: &Mesh, facets: &[usize], plane: &[usize], id: usize, settings: &Settings, reach: f64, watch: &Watch) -> bool {
    use super::fit::fit_region_as;
    use super::measurements::corner_dist;
    use super::surface::Kind;
    let mut all: Vec<usize> = facets.to_vec();
    for &t in watch.watched(facets) {
        for e in mesh.edges(t) {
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

/// Whether plane `id` (its `facets`; `plane` each facet's plane) is creased all round: every side of its outline into
/// a facet bending from it by Settings::wall or more (none open).
pub fn creased_round(mesh: &Mesh, facets: &[usize], plane: &[usize], id: usize, settings: &Settings) -> bool {
    facets.iter().all(|&t| {
        let sides = mesh.edges(t);
        sides.len() >= 3 && sides.iter().all(|e| plane.get(e.neighbor) == Some(&id) || bend(mesh, t, e.neighbor) >= settings.wall)
    })
}

/// Whether plane `id` (its `facets`; `plane` each facet's plane) and the facets alike them across walls (their score
/// Settings::stop or more) lie on one cylinder or cone, every corner within `reach`: a coarse curve's panel and its
/// next panels, a chord's angle round (read in closed form: on_round). False with none alike; a cone asked only of
/// three ways at least (the plane's and two more, apart by Settings::plane_angle): two planes meet along a line, not
/// at an apex.
pub fn chord_across_walls(mesh: &Mesh, facets: &[usize], plane: &[usize], id: usize, settings: &Settings, reach: f64, watch: &Watch) -> bool {
    let cos = settings.plane_angle.to_radians().cos();
    let mut all: Vec<usize> = facets.to_vec();
    let mut ways: Vec<V3> = facets.first().and_then(|&t| mesh.normals.get(t).copied()).into_iter().collect();
    for &t in watch.watched(facets) {
        for e in mesh.edges(t) {
            let u = e.neighbor;
            if plane.get(u) != Some(&id) && bend(mesh, t, u) >= settings.wall && score(mesh, t, u) >= settings.stop {
                all.push(u);
                let n = mesh.normals[u];
                if ways.len() < 3 && ways.iter().all(|&w| dot(w, n) < cos) {
                    ways.push(n);
                }
            }
        }
    }
    if ways.len() < 2 {
        return false;
    }
    all.sort_unstable();
    all.dedup();
    on_round(mesh, &all, ways.len() > 2, reach, watch)
}

/// Whether every corner of `set` lies within `reach` of one cylinder or cone, read in closed form, as a faceted one's
/// panels show it: a cylinder's axis square to every facet's normal (the least way of their scatter), its circle
/// through the corners seen along it; a cone's (asked when `cone`) axis at one angle to every normal (the least way of
/// their scatter about their mean), its apex the point every facet's plane passes through, its angle the corners'
/// mean. The fitter is not asked: a few facets whose corners lie on one exactly need no search, and it costs as much
/// as the rest of the detection.
fn on_round(mesh: &Mesh, set: &[usize], cone: bool, reach: f64, watch: &Watch) -> bool {
    use super::geom::{cross, eigen3, perp, solve3};
    let (mut nn, mut sum, mut nx) = ([0.0f64; 6], [0.0f64; 3], [0.0f64; 3]);
    for &t in watch.watched(set) {
        // a facet the mesh has none of shows nothing
        let (Some(&n), Some(&c)) = (mesh.normals.get(t), mesh.centroids.get(t)) else { continue };
        let d = dot(n, c);
        let row = [n[0] * n[0], n[0] * n[1], n[0] * n[2], n[1] * n[1], n[1] * n[2], n[2] * n[2]];
        for k in 0..6 {
            nn[k] += row[k];
        }
        for k in 0..3 {
            sum[k] += n[k];
            nx[k] += n[k] * d;
        }
    }
    if watch.stopped() || set.is_empty() {
        return false;
    }
    let count = set.len() as f64;
    let corners = || watch.watched(set).flat_map(|&t| (0..3).map(move |k| mesh.corner(t, k)));
    let Some(origin) = corners().next() else { return false };
    // a cylinder: the corners, seen along the axis, on one circle (fitted algebraically: u² + v² + D u + E v + F = 0)
    let axis = eigen3(nn).1[0];
    let (xh, yh) = (perp(axis), normalize(cross(axis, perp(axis))));
    let seen = |q: V3| {
        let d = sub(q, origin);
        (dot(d, xh), dot(d, yh))
    };
    let (mut m, mut r) = ([[0.0f64; 3]; 3], [0.0f64; 3]);
    for q in corners() {
        let (u, v) = seen(q);
        let (row, w) = ([u, v, 1.0], u * u + v * v);
        for i in 0..3 {
            for j in 0..3 {
                m[i][j] += row[i] * row[j];
            }
            r[i] -= row[i] * w;
        }
    }
    let cylinder = solve3(m, r).is_some_and(|[d, e, f]| {
        let (cu, cv) = (-d / 2.0, -e / 2.0);
        let radius = (cu * cu + cv * cv - f).sqrt();
        radius.is_finite()
            && corners().all(|q| {
                let (u, v) = seen(q);
                ((u - cu).hypot(v - cv) - radius).abs() <= reach
            })
    });
    if cylinder || !cone {
        return cylinder;
    }
    // a cone: the apex on every facet's plane, the corners at one angle to the axis from it
    let mean = [sum[0] / count, sum[1] / count, sum[2] / count];
    let scatter = [
        nn[0] / count - mean[0] * mean[0],
        nn[1] / count - mean[0] * mean[1],
        nn[2] / count - mean[0] * mean[2],
        nn[3] / count - mean[1] * mean[1],
        nn[4] / count - mean[1] * mean[2],
        nn[5] / count - mean[2] * mean[2],
    ];
    let axis = eigen3(scatter).1[0];
    let a = [[nn[0], nn[1], nn[2]], [nn[1], nn[3], nn[4]], [nn[2], nn[4], nn[5]]];
    let Some(apex) = solve3(a, nx) else { return false };
    // the angle of each corner off the axis (the axis turned toward the corners), and how far it lies from it
    let toward: f64 = corners().map(|q| dot(sub(q, apex), axis)).sum();
    let axis = if toward < 0.0 { [-axis[0], -axis[1], -axis[2]] } else { axis };
    let angle = |q: V3| {
        let d = sub(q, apex);
        let l = norm(d);
        (l, if l > 0.0 { (dot(d, axis) / l).clamp(-1.0, 1.0).acos() } else { 0.0 })
    };
    let (mut total, mut along) = (0.0f64, 0.0f64);
    for q in corners() {
        let (l, th) = angle(q);
        total += l * th;
        along += l;
    }
    if !(along > 0.0) {
        return false;
    }
    let half = total / along;
    corners().all(|q| {
        let (l, th) = angle(q);
        (l * (th - half).sin()).abs() <= reach
    })
}

/// The band round plane `id` (its `facets`; `plane` each facet's plane) within `all` (its facets and those beside it
/// gently): its facets with a side on its outline (a neighbour of another plane or none, or a side with none), and
/// the facets of `all` beside it. Sorted.
fn outline_band(mesh: &Mesh, facets: &[usize], plane: &[usize], id: usize, all: &[usize], watch: &Watch) -> Vec<usize> {
    let mut band: Vec<usize> = all.iter().copied().filter(|&t| plane.get(t) != Some(&id)).collect();
    for &t in watch.watched(facets) {
        let sides = mesh.edges(t);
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
        for e in mesh.edges(t) {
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

    // a closed solid of `faces` (each a loop of corners, anticlockwise seen from outside), each a fan from its first
    // corner
    fn solid(faces: &[Vec<[f64; 3]>]) -> Mesh {
        let mut p = Vec::new();
        for f in faces {
            for i in 1..f.len() - 1 {
                for c in [f[0], f[i], f[i + 1]] {
                    p.extend_from_slice(&c);
                }
            }
        }
        Mesh::new(p).unwrap()
    }

    // a prism, 1 tall, over `base` (anticlockwise seen from above, z = 0): its ends and its sides
    fn prism(base: &[[f64; 2]]) -> Vec<Vec<[f64; 3]>> {
        let at = |i: usize, z: f64| [base[i % base.len()][0], base[i % base.len()][1], z];
        let n = base.len();
        let mut faces = vec![(0..n).rev().map(|i| at(i, 0.0)).collect::<Vec<_>>(), (0..n).map(|i| at(i, 1.0)).collect()];
        for i in 0..n {
            faces.push(vec![at(i, 0.0), at(i + 1, 0.0), at(i + 1, 1.0), at(i, 1.0)]);
        }
        faces
    }

    // a prism over a trapezoid (corners of 45 and 135 degrees): its ends no whole polygon, two facets each
    const TRAPEZOID: [[f64; 2]; 4] = [[0.0, 0.0], [4.0, 0.0], [3.0, 1.0], [1.0, 1.0]];

    #[test]
    fn a_small_plane_creased_all_round_is_one_whatever_its_outline() {
        let m = solid(&prism(&TRAPEZOID));
        let all: Vec<usize> = (0..m.count).collect();
        // the ends, trapezoids of two facets, no whole polygon
        assert!(!is_polygon(&m, &[0, 1], 5.0) && !is_polygon(&m, &[2, 3], 5.0));
        // every side of their outline a crease (45 to 90 degrees) into a side, of no one cylinder or cone with them:
        // planes, as the four rectangular sides
        let found = planes(&m, &all, &Settings::default(), &Watch::none()).unwrap();
        assert_eq!(found.len(), 6);
        assert!(found.iter().all(|p| p.facets.len() == 2));
    }

    #[test]
    fn a_small_plane_open_on_a_side_needs_a_whole_polygon() {
        // the trapezoid prism without its long side: the ends' long sides have no facet beside them, which tells
        // nothing of what lies there (a seam the mesher left open runs between a curve's panels as well as round a
        // face), so the ends, no whole polygons, are none; the rectangles still are
        let mut faces = prism(&TRAPEZOID);
        faces.remove(2);
        let m = solid(&faces);
        let all: Vec<usize> = (0..m.count).collect();
        let found = planes(&m, &all, &Settings::default(), &Watch::none()).unwrap();
        assert_eq!(found.len(), 3);
        assert!(found.iter().all(|p| is_polygon(&m, &p.facets, 5.0)));
    }

    #[test]
    fn a_coarse_cylinders_panel_is_no_plane() {
        // a cylinder of eight panels (radius 2), cut square at z = 0 and aslant at z = 20 + x / 2: each panel a long
        // trapezoid of two facets (no whole polygon where its top falls steeply), its neighbours turned 45 degrees
        // (walls) and alike it (long needles all), all on the cylinder: a chord of a curve, though creased all round. Its ends are
        // planes: the square one a whole octagon, the slanting one creased all round
        let at = |i: usize, top: bool| {
            let a = std::f64::consts::TAU * (i % 8) as f64 / 8.0;
            let (x, y) = (2.0 * a.cos(), 2.0 * a.sin());
            [x, y, if top { 20.0 + x / 2.0 } else { 0.0 }]
        };
        let mut faces = vec![(0..8).rev().map(|i| at(i, false)).collect::<Vec<_>>(), (0..8).map(|i| at(i, true)).collect()];
        for i in 0..8 {
            faces.push(vec![at(i, false), at(i + 1, false), at(i + 1, true), at(i, true)]);
        }
        let m = solid(&faces);
        let all: Vec<usize> = (0..m.count).collect();
        // a panel (the second, 45 to 90 degrees round: facets 14 and 15 after the ends' six each): no whole polygon,
        // creased all round, a chord
        let panel = [14, 15];
        assert!(!is_polygon(&m, &panel, 5.0));
        let mut plane = vec![usize::MAX; m.count];
        for &t in &panel {
            plane[t] = 0;
        }
        let s = Settings::default();
        assert!(creased_round(&m, &panel, &plane, 0, &s));
        assert!(chord_across_walls(&m, &panel, &plane, 0, &s, s.reach(&m), &Watch::none()));
        let found = planes(&m, &all, &s, &Watch::none()).unwrap();
        assert_eq!(found.len(), 2);
        assert!(found.iter().all(|p| p.facets.len() == 6));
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

    // each facet of `planes` marked as its plane, the rest as none
    fn marks(m: &Mesh, planes: &[&[usize]]) -> Vec<usize> {
        let mut plane = vec![usize::MAX; m.count];
        for (id, facets) in planes.iter().enumerate() {
            for &t in facets.iter() {
                plane[t] = id;
            }
        }
        plane
    }

    // a cube of half size `a` with every edge rounded by `r` (its corners spheres), faceted on a grid over a larger
    // cube's faces: each face's flat part in `k` x `k` cells, each band from it to the cube's edge (45 degrees of the
    // rounding) in `m`; each grid point put on the box as the inner cube's nearest point and r on toward it
    fn rounded_box(a: f64, r: f64, k: usize, m: usize) -> Mesh {
        let s = a + r;
        let mut ticks: Vec<f64> = (0..m).map(|i| -s + r * i as f64 / m as f64).collect();
        ticks.extend((0..k).map(|i| -a + 2.0 * a * i as f64 / k as f64));
        ticks.extend((0..=m).map(|i| a + r * i as f64 / m as f64));
        let on_box = |p: [f64; 3]| -> [f64; 3] {
            let inner = [p[0].clamp(-a, a), p[1].clamp(-a, a), p[2].clamp(-a, a)];
            let d = normalize(sub(p, inner));
            [inner[0] + r * d[0], inner[1] + r * d[1], inner[2] + r * d[2]]
        };
        let mut pos = Vec::new();
        for i in 0..3 {
            let (j, l) = ((i + 1) % 3, (i + 2) % 3);
            for sign in [-1.0, 1.0] {
                let at = |u: usize, v: usize| {
                    let mut p = [0.0; 3];
                    (p[i], p[j], p[l]) = (sign * s, ticks[u], ticks[v]);
                    on_box(p)
                };
                for u in 0..ticks.len() - 1 {
                    for v in 0..ticks.len() - 1 {
                        // anticlockwise seen from outside: (j, l, i) turn right-handed
                        let mut quad = [at(u, v), at(u + 1, v), at(u + 1, v + 1), at(u, v + 1)];
                        if sign < 0.0 {
                            quad.reverse();
                        }
                        for c in [quad[0], quad[1], quad[2], quad[0], quad[2], quad[3]] {
                            pos.extend_from_slice(&c);
                        }
                    }
                }
            }
        }
        Mesh::new(pos).unwrap()
    }

    #[test]
    fn a_flat_face_filleted_all_round_is_one() {
        // a cube's faces, 3 x 3 cells of two facets each, every edge rounded in four rows to 45 degrees: each face
        // meets the rounding gently all round (its first row bends 7 degrees from it), but is flat inside against it
        let m = rounded_box(1.0, 0.5, 3, 4);
        let all: Vec<usize> = (0..m.count).collect();
        let s = Settings::default();
        let found = planes(&m, &all, &s, &Watch::none()).unwrap();
        assert_eq!(found.len(), 6);
        for p in &found {
            assert_eq!(p.facets.len(), 18);
            let plane = marks(&m, &[&p.facets]);
            assert!(gentle_outline(&m, &p.facets, &plane, 0, &s));
            assert!(flat_inside(&m, &p.facets, &plane, 0, &s, &Watch::none()));
            assert!(!on_two_lines(&m, &p.facets, p.normal, s.reach(&m), &Watch::none()));
        }
    }

    #[test]
    fn a_patch_of_a_faceted_sphere_is_no_plane() {
        // a cap of a sphere of radius 100, a grid of 40 x 40 cells half a unit wide seen from its centre (a third of
        // a degree a cell), the reach a hundredth; the region its middle 20 x 20 cells. Patches grow over several
        // cells, gentle all round, bending inside as at their outline (no cylinder or cone holds a sphere's patch)
        let (n, half) = (40usize, 10.0);
        let at = |i: usize, j: usize| {
            let q = normalize([-half + 2.0 * half * i as f64 / n as f64, -half + 2.0 * half * j as f64 / n as f64, 100.0]);
            [100.0 * q[0], 100.0 * q[1], 100.0 * q[2]]
        };
        let mut pos = Vec::new();
        let mut middle = Vec::new();
        for i in 0..n {
            for j in 0..n {
                if (n / 4..3 * n / 4).contains(&i) && (n / 4..3 * n / 4).contains(&j) {
                    middle.extend([pos.len() / 9, pos.len() / 9 + 1]);
                }
                for c in [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j), at(i + 1, j + 1), at(i, j + 1)] {
                    pos.extend_from_slice(&c);
                }
            }
        }
        let m = Mesh::new(pos).unwrap();
        let s = Settings { reach: Some(0.01), ..Settings::default() };
        assert!(planes(&m, &middle, &s, &Watch::none()).unwrap().is_empty());
        // walled round (every bend a wall) they are planes, none flat inside against the bends round it
        let found = planes(&m, &middle, &Settings { wall: 0.01, ..s }, &Watch::none()).unwrap();
        assert!(found.iter().filter(|p| p.facets.len() >= s.plane_min).count() >= 4);
        for p in found.iter().filter(|p| p.facets.len() >= s.plane_min) {
            let plane = marks(&m, &[&p.facets]);
            assert!(gentle_outline(&m, &p.facets, &plane, 0, &s) && !flat_inside(&m, &p.facets, &plane, 0, &s, &Watch::none()));
        }
    }

    #[test]
    fn a_row_of_a_coarse_fillet_beside_its_face_is_no_plane() {
        // a sheet bent round a corner, from z = 0 to 6: a face (y = 1, x from 0 to -4), a fillet of radius 1 about the
        // z axis in two rows of 45 degrees, a face (x = 1, y from 0 to -4). Each face in 24 facets: from its edge on
        // the fillet to a zigzag 1 and 2 away, on to 4 away. Each row (12 facets, in six quads) meets its face at
        // 22.5 degrees, gently, and the other row at 45, a wall: flat inside against its gentle side, but its corners
        // lie on two lines (the fillet's rulings), flat on any curve; with its face's facets beside it, it lies on no
        // one cylinder
        let r45 = std::f64::consts::FRAC_1_SQRT_2;
        let mut pos = Vec::new();
        let mut put = |tri: [[f64; 3]; 3]| {
            // turned to face away from the z axis
            let n = super::super::geom::cross(sub(tri[1], tri[0]), sub(tri[2], tri[0]));
            let c = [(tri[0][0] + tri[1][0] + tri[2][0]) / 3.0, (tri[0][1] + tri[1][1] + tri[2][1]) / 3.0, 0.0];
            let tri = if dot(n, c) < 0.0 { [tri[0], tri[2], tri[1]] } else { tri };
            for c in tri {
                pos.extend_from_slice(&c);
            }
        };
        // a face from its edge `e` on the fillet, `away` from it
        let face = |e: [f64; 2], away: [f64; 2], put: &mut dyn FnMut([[f64; 3]; 3])| {
            let at = |d: f64, z: usize| [e[0] + d * away[0], e[1] + d * away[1], z as f64];
            let zig = |z: usize| if z.is_multiple_of(2) { 1.0 } else { 2.0 };
            for z in 0..6 {
                put([at(0.0, z), at(zig(z + 1), z + 1), at(0.0, z + 1)]);
                put([at(0.0, z), at(zig(z), z), at(zig(z + 1), z + 1)]);
                put([at(4.0, z), at(4.0, z + 1), at(zig(z + 1), z + 1)]);
                put([at(4.0, z), at(zig(z + 1), z + 1), at(zig(z), z)]);
            }
        };
        let row = |p: [f64; 2], q: [f64; 2], put: &mut dyn FnMut([[f64; 3]; 3])| {
            for z in 0..6 {
                let (z0, z1) = (z as f64, z as f64 + 1.0);
                put([[p[0], p[1], z0], [q[0], q[1], z0], [q[0], q[1], z1]]);
                put([[p[0], p[1], z0], [q[0], q[1], z1], [p[0], p[1], z1]]);
            }
        };
        face([0.0, 1.0], [-1.0, 0.0], &mut put);
        row([0.0, 1.0], [r45, r45], &mut put);
        row([r45, r45], [1.0, 0.0], &mut put);
        face([1.0, 0.0], [0.0, -1.0], &mut put);
        let m = Mesh::new(pos).unwrap();
        let all: Vec<usize> = (0..m.count).collect();
        let s = Settings::default();
        let (face_a, row_a, row_b, face_b): (Vec<usize>, Vec<usize>, Vec<usize>, Vec<usize>) =
            ((0..24).collect(), (24..36).collect(), (36..48).collect(), (48..72).collect());
        assert!((m.normals[0][1] - 1.0).abs() < 1e-9 && (m.normals[48][0] - 1.0).abs() < 1e-9);
        let mut found: Vec<Vec<usize>> = planes(&m, &all, &s, &Watch::none())
            .unwrap()
            .into_iter()
            .map(|p| {
                let mut f = p.facets;
                f.sort_unstable();
                f
            })
            .collect();
        found.sort();
        assert_eq!(found, vec![face_a.clone(), face_b]);
        for row in [&row_a, &row_b] {
            let plane = marks(&m, &[row]);
            assert!(gentle_outline(&m, row, &plane, 0, &s) && flat_inside(&m, row, &plane, 0, &s, &Watch::none()));
            assert!(!open_strip(&m, row, &plane, 0, &s));
            assert!(!chord_of_curve(&m, row, &plane, 0, &s, s.reach(&m), &Watch::none()));
            assert!(on_two_lines(&m, row, m.normals[row[0]], s.reach(&m), &Watch::none()));
        }
        assert!(!on_two_lines(&m, &face_a, m.normals[0], s.reach(&m), &Watch::none()));
    }
}
