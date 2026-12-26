//! A linear extrusion: a profile swept straight along one direction, fitted to a face's facets as one surface. It is a
//! patch of degree 3 x 1 with two rows of control points a constant step apart ([`Nurbs::extrusion`]), so everything
//! that takes a patch takes it; the solid and the STEP file read more from it (its exact sections, a
//! SURFACE_OF_LINEAR_EXTRUSION).
//!
//! The direction starts as the one the facets' normals are most nearly square to. Each vertex's place along the
//! profile is walked over the facets, every edge its length square to the direction; the profile and the direction are
//! then one linear least squares, q = C(u) + h D: the profile's control points and D the unknowns, h the vertex's
//! height along the last direction. Then the direction is leaned to where the vertices lie nearest the surface
//! (`straightened`): long facets leaning across the sweep tell it to half a degree or so, the vertices far nearer.
//!
//! Lines a person draws along the sweep ([`fit_extruded_along`]: a patch's V guides, each a line of one u) or square
//! across it (its U guides, each a line of one v: an end cut square) say what the
//! facets do not: the direction is then the one that fits the lines best, fixed, no more an unknown
//! of the least squares; and a line marked a curvature break is a double knot of the profile at its place along it, as
//! where a line runs into an arc.

use super::super::geom::*;
use super::super::mesh::Mesh;
use super::super::nurbs::{Nurbs, basis, ders};
use super::super::painting::BEND_MAX;
use super::super::watch::{Watch, vec_bytes};
use super::cut::cut;
use super::guides::{Guide, Guided, Run, Use, Way, runs_of};
use super::{
    Banded, DEGREE, FAIR, GAIN, GAUSS, GUIDED_CORRECTIONS, MARGIN, MAX_HALVINGS, Patch, Refused, Region, Shape, clamped, finished, region,
    region_held, rows_of, shape, worst_of,
};

/// The most control points a profile may have: far past any a mesh's rows of facets ask for, and few enough that a loop
/// over them needs no watch.
const MAX_PROFILE: usize = 512;

/// The lean (a tangent) by which `straightened` tells how each point's distance answers the direction: far over
/// rounding, far under any bend of the profile; and the times it leans at the most.
const LEAN: f64 = 1e-4;
const LEANS: usize = 8;

/// A facet's normal is compared with the surface's only where the facet is this many tolerances high: with its corners
/// a tolerance off either way, a lower one may be turned by BEND_MAX and lie on the surface all the same.
const TELLING: f64 = 8.0;

/// A U line gives the direction only where the facets' normals are, root mean square, no farther from square to it than
/// this many degrees more than to their own: past that it is a slanted end of the face, no section of the sweep.
const SLANT: f64 = 3.0;

/// Facets within the tolerance of a plane still tell a direction where their normals turn about it by more than this
/// many degrees, root mean square, and TELLS times as far as they lean along it.
const TURNED: f64 = 1.0;
const TELLS: f64 = 3.0;

/// A border's edge is on a side along the sweep within this many degrees of it, and the sides are one direction where
/// each lies within this many of their mean.
const SIDE: f64 = 30.0;
const BESIDE: f64 = 5.0;

/// The places along a profile where its turning is held against the facets'.
const LOOKS: usize = 64;

/// Of the profiles that hold no face within the tolerance, a finer one is taken for a draft only where it brings the
/// farthest vertex this many times as near: the right shape does by far more, one that only waves by less.
const DRAFTED: f64 = 0.5;

/// What a fit holds through its rounds: the direction as given (`fixed`, no unknown), each curvature break's place along
/// the profile with the vertices on it (their parameter along the profile is that place), and the facets' `rows` across
/// the profile.
struct Held {
    fixed: bool,
    breaks: Vec<(f64, Vec<u32>)>,
    /// The places of the breaks drawn over the facets (patch/cut.rs), each with its break's place along the profile:
    /// no vertices of the region, they say where along the surface the break runs and nothing of where the surface lies.
    tail: Vec<(f64, V3)>,
    rows: f64,
}

/// One extrusion solved: its surface (u along the profile, v along the direction, both lengths), the direction, each
/// vertex's distance and parameters.
struct Solved {
    surface: Nurbs,
    dir: V3,
    d: Vec<f64>,
    uv: Vec<[f64; 2]>,
    /// `Held::tail`'s places as they fall on the surface.
    tail: Vec<V3>,
}

/// One linear extrusion fitted to the facets `facets` of `mesh`: the profile of the fewest control points found that
/// holds every vertex within `tol`, its direction fitted with it, its normal turned the way the facets face.
///
/// # Errors
/// What [`Refused`] says: as a patch's for the facets' shape (one piece, a border, not all round, not tangled);
/// `Flat` for facets on one plane; `Loose` where no extrusion holds them, with `Refused::Stopped` once the watch
/// stopped.
pub fn fit_extruded(mesh: &Mesh, facets: &[usize], tol: f64, watch: &Watch) -> Result<Patch, Refused> {
    extruded(mesh, facets, tol, &[], false, watch).map(|g| g.patch)
}

/// As [`fit_extruded`], but where that is refused as loose the answer is the nearest extrusion found: of the profiles
/// tried, the one of the fewest control points that no finer one brings nearer by half ([`DRAFTED`]; a
/// face that is no extrusion is brought no nearer by a finer profile, which would only wave). Its `worst` is then past
/// `tol`, which is how a caller tells: a draft to mend, not a face within its tolerance.
///
/// # Errors
/// As [`fit_extruded`], but for `Refused::Loose`; `Unsolved` where the nearest does not run as the facets do.
pub fn fit_extruded_near(mesh: &Mesh, facets: &[usize], tol: f64, watch: &Watch) -> Result<Patch, Refused> {
    extruded(mesh, facets, tol, &[], true, watch).map(|g| g.patch)
}

/// As [`fit_extruded`], with lines drawn: the V guides among `guides`, along the sweep, and the U guides, square across
/// it, fix the direction; V guides marked a break (`Guide::jump`) are double knots of the profile. What became of each is
/// in `uses`: a U guide on no section square to the sweep is left out (`Section`), a V guide not straight along one direction with those before it within `tol` is left out (`Bent`), and one that
/// does not run over the region as a patch's guide does says why as a patch's does. `levels`: each V line's u, each U line's v. With none
/// used, exactly what [`fit_extruded`] gives.
///
/// # Errors
/// As [`fit_extruded`]. No line is let go for the fit being loose: the direction is the person's.
pub fn fit_extruded_along(mesh: &Mesh, facets: &[usize], tol: f64, guides: &[Guide], watch: &Watch) -> Result<Guided, Refused> {
    extruded(mesh, facets, tol, guides, false, watch)
}

/// [`fit_extruded_along`], with the nearest where that is refused as loose (see [`fit_extruded_near`]).
///
/// # Errors
/// As [`fit_extruded_near`].
pub fn fit_extruded_along_near(mesh: &Mesh, facets: &[usize], tol: f64, guides: &[Guide], watch: &Watch) -> Result<Guided, Refused> {
    extruded(mesh, facets, tol, guides, true, watch)
}

/// [`fit_extruded_along`], or with `near` [`fit_extruded_along_near`]. With no line followed, the direction is the one
/// the vertices tell, and on a face that bends little they tell it poorly: leaned by some degrees it holds them all but
/// as well. So where the border has sides along the sweep ([`sides`]) and the extrusion along those holds the vertices
/// within `tol` too, by no more control points, it is that one: it lies as the face does.
fn extruded(mesh: &Mesh, facets: &[usize], tol: f64, guides: &[Guide], near: bool, watch: &Watch) -> Result<Guided, Refused> {
    let (free, along) = extruded_from(mesh, facets, tol, guides, near, None, watch)?;
    let Some(along) = along.filter(|_| free.patch.worst <= tol) else { return Ok(free) };
    match extruded_from(mesh, facets, tol, &[], false, Some(along), watch) {
        Ok((g, _)) if g.patch.surface.control().len() <= free.patch.surface.control().len() => Ok(Guided { patch: g.patch, ..free }),
        Err(Refused::Stopped(e)) => Err(Refused::Stopped(e)),
        _ => Ok(free),
    }
}

/// An extrusion, and the direction of the border's sides along its sweep where no line fixed it.
type Along = (Guided, Option<V3>);

/// [`extruded`], its direction the vertices' own (or the lines'), or `given`.
fn extruded_from(mesh: &Mesh, facets: &[usize], tol: f64, guides: &[Guide], near: bool, given: Option<V3>, watch: &Watch) -> Result<Along, Refused> {
    if !(tol > 0.0 && tol.is_finite()) {
        return Err(Refused::NoTolerance);
    }
    let r = region(mesh, facets, watch)?;
    // cut along the lines drawn over the facets (patch/cut.rs), to find each line's place; fitted uncut
    let cut_along = cut(mesh, &r, guides, tol, watch)?;
    let mut cut_held = watch.charge("an extrusion's cut region");
    if cut_along.as_ref().is_some_and(|c| cut_held.set(c.bytes())) {
        watch.check()?;
    }
    let lined = cut_along.as_ref().map_or(&r, |c| &c.region);
    let s = shape(lined, watch)?;
    let _kept = region_held(lined, &s, watch)?;
    let mut dir = match given {
        Some(d) => d,
        None => direction(&r, tol, watch)?,
    };
    // the lines drawn: which are followed, and the direction they fix
    let mut uses = vec![Use::Used; guides.len()];
    // a line drawn over the facets is its curve, not its points on them, off it by their sag
    let place = |v: u32| {
        let added = cut_along.as_ref().and_then(|c| (v as usize).checked_sub(r.points.len()).and_then(|k| c.places.get(k)));
        added.or_else(|| r.points.get(v as usize)).copied().unwrap_or_default()
    };
    let mut lines_held = watch.charge("an extrusion's lines");
    let mut runs: Vec<Run> = Vec::new();
    if !guides.is_empty() {
        runs = runs_of(mesh, lined, &s, guides, cut_along.as_ref().map(|c| &c.chains[..]), &mut uses, watch)?;
        // (each vertex's number again for the breaks)
        if lines_held.set(4 * runs.iter().map(|run| vec_bytes(&run.verts)).sum::<usize>()) {
            watch.check()?;
        }
        let without = dir;
        // lines across the sweep alone may but square the direction to them: it is the vertices' own to begin with
        if !runs.is_empty() && runs.iter().all(|run| run.way == Way::U) {
            match extruded_from(mesh, facets, tol, &[], true, None, watch) {
                Ok((g, _)) => {
                    let d = g.patch.surface.extrusion().map_or(dir, normalize);
                    dir = if dot(d, dir) < 0.0 { scale(d, -1.0) } else { d };
                }
                Err(Refused::Stopped(e)) => return Err(Refused::Stopped(e)),
                Err(_) => {}
            }
        }
        if let Some(d) = lines_direction(&r, dir, &place, &mut runs, &mut uses, tol, watch)? {
            dir = if dot(d, dir) < 0.0 { scale(d, -1.0) } else { d };
        }
        // (none followed: the fit is the one without them)
        if runs.is_empty() {
            dir = without;
        }
    }
    let beside = if runs.is_empty() && given.is_none() { sides(&r, &s, dir, watch)? } else { None };
    let along = profile_lengths(lined, dir, watch)?;
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for &u in watch.watched(&along) {
        (lo, hi) = (lo.min(u), hi.max(u));
    }
    watch.check()?;
    let margin = MARGIN * (hi - lo);
    if !(margin > 0.0 && margin.is_finite()) {
        return Err(Refused::Unsolved);
    }
    (lo, hi) = (lo - margin, hi + margin);
    let mut uv: Vec<[f64; 2]> = watch.map(along.get(..r.points.len()).unwrap_or(&along), |&u| [u, 0.0]);
    let rows = rows_of(&uv, &r.tris, watch)?[0];
    let breaks = breaks_of(&along, &runs, guides, &mut uses, tol, watch)?;
    for (level, verts) in &breaks {
        for &v in watch.watched(verts) {
            if let Some(p) = uv.get_mut(v as usize) {
                p[0] = *level;
            }
        }
    }
    watch.check()?;
    let own = (r.points.len() / 2).max(DEGREE + 1);
    let cap = own.min(MAX_PROFILE);
    // a cubic's inner knot twice: C1 there, its curvature free to jump
    let mut inner: Vec<f64> = breaks.iter().flat_map(|b| [b.0, b.0]).collect();
    let mut tail: Vec<(f64, V3)> = Vec::new();
    for (level, verts) in &breaks {
        tail.extend(watch.watched(verts).filter(|&&v| v as usize >= r.points.len()).map(|&v| (*level, place(v))));
    }
    let hold = Held { fixed: !runs.is_empty() || given.is_some(), breaks, tail, rows };
    let mut tail: Vec<V3> = hold.tail.iter().map(|t| t.1).collect();
    let closed = |s: Solved, worst: f64, at: usize, uses: Vec<Use>| -> Result<Guided, Refused> {
        let mut levels = vec![None; uses.len()];
        for run in &runs {
            let k = run.way.held();
            let (sum, n) = watch.watched(&run.verts).filter_map(|&v| s.uv.get(v as usize)).fold((0.0, 0usize), |(s, n), p| (s + p[k], n + 1));
            if let Some(l) = levels.get_mut(run.guide).filter(|_| uses.get(run.guide) == Some(&Use::Used)) {
                // a line drawn over the facets: its break's place, or where its curve lies on the surface
                let mark = run.verts.first().and_then(|v| hold.breaks.iter().find(|b| b.1.contains(v))).map(|b| b.0);
                *l = Some(match (&cut_along, mark) {
                    (None, _) => sum / n.max(1) as f64,
                    (Some(_), Some(level)) => level,
                    (Some(_), None) => {
                        let on = watch.watched(&run.verts).filter_map(|&v| s.surface.nearest(place(v), None)).map(|f| f.uv[k]);
                        on.sum::<f64>() / run.verts.len().max(1) as f64
                    }
                });
            }
        }
        let dom = s.surface.domain()[1];
        let (patch, turned) = finished(s.surface, &r, &s.d, &s.uv, worst, at, watch)?;
        // turned over, it is v that runs backwards: the V lines' levels, all u, stay
        if turned {
            for run in runs.iter().filter(|run| run.way == Way::U) {
                if let Some(Some(l)) = levels.get_mut(run.guide) {
                    *l = dom[0] + dom[1] - *l;
                }
            }
        }
        Ok(Guided { patch, uses, levels })
    };
    // the nearest so far, its worst distance and that vertex, and whether its profile turns with the facets
    let mut best: Option<(Solved, f64, usize, bool)> = None;
    let mut held = watch.charge("an extrusion's nearest fit");
    for _ in 0..=MAX_HALVINGS {
        let knots = clamped(lo, hi, &inner);
        let mut now = solved(&r.points, &uv, &tail, dir, &knots, &hold, watch)?;
        let (mut worst, mut at) = worst_of(&now.d, watch);
        for _ in 0..GUIDED_CORRECTIONS {
            if worst <= tol {
                break;
            }
            let next = solved(&r.points, &now.uv, &now.tail, now.dir, &knots, &hold, watch)?;
            let (w, a) = worst_of(&next.d, watch);
            if !(w < worst) {
                break;
            }
            (now, worst, at) = (next, w, a);
        }
        watch.check()?;
        if !hold.fixed {
            now = straightened(&r.points, now, &knots, rows, watch)?;
            (worst, at) = worst_of(&now.d, watch);
        }
        let turns = turns_along(&now.surface, &r, &now.uv, watch)?;
        if worst <= tol && turns {
            faces_along(&now.surface, &r, &now.uv, tol, watch)?;
            return Ok((closed(now, worst, at, uses)?, beside));
        }
        let net = inner.len() + DEGREE + 1;
        // the spans holding a vertex past the tolerance, halved; the farthest first where the facets' rows across the
        // profile set fewer control points than that (a cubic needs a row of data for each)
        let breaks = now.surface.breaks(0, watch);
        let mut far = vec![0.0f64; breaks.len().saturating_sub(1)];
        for (d, p) in watch.watched(now.d.iter().zip(&now.uv)) {
            let k = breaks.partition_point(|&b| b <= p[0]).saturating_sub(1).min(far.len().saturating_sub(1));
            if !(*d <= tol)
                && let Some(f) = far.get_mut(k)
            {
                *f = f.max(*d - tol);
            }
        }
        watch.check()?;
        let room = ((rows - 1.0).min(cap as f64) - net as f64).floor().max(0.0) as usize;
        let mut order: Vec<usize> = (0..far.len()).filter(|&k| far[k] > 0.0).collect();
        order.sort_by(|&a, &b| cmp_f64(far[b], far[a]).then(a.cmp(&b)));
        order.truncate(room);
        let last = order.is_empty();
        let next = (now.uv.clone(), now.dir, now.tail.clone());
        // (a profile that turns with the facets before any that curls to come nearer)
        if best.as_ref().is_none_or(|b| if turns == b.3 { worst < DRAFTED * b.1 } else { turns }) {
            if held.set(vec_bytes(&now.d) + vec_bytes(&now.uv) + size_of_val(now.surface.control())) {
                watch.check()?;
            }
            best = Some((now, worst, at, turns));
        }
        if last {
            let (worst, at) = match best {
                Some((s, worst, at, _)) if near => {
                    faces_along(&s.surface, &r, &s.uv, worst, watch)?;
                    return Ok((closed(s, worst, at, uses)?, beside));
                }
                // (within the tolerance only by curling: the nearest that does not says how far)
                Some((_, far, on, true)) if worst <= tol => (far, on),
                _ => (worst, at),
            };
            return Err(Refused::Loose { worst, at: r.points.get(at).copied().unwrap_or_default(), net: [net, 2], whole: cap < own });
        }
        inner.extend(order.iter().map(|&k| 0.5 * (breaks[k] + breaks[k + 1])));
        inner.sort_unstable_by(|a, b| cmp_f64(*a, *b));
        (uv, dir, tail) = next;
    }
    Err(Refused::Unsolved)
}

/// How the facets' normals lie: the spread of their squares along three axes square to each other, least first (each
/// normal weighted by its area).
fn turning(r: &Region, watch: &Watch) -> Result<([f64; 3], [V3; 3]), Refused> {
    let mut m = [0.0; 6];
    let mut total = 0.0;
    for tri in watch.watched(&r.tris) {
        let n = facet(r, tri).1;
        let area = norm(n);
        if area > 0.0 {
            total += area;
            for (k, (i, j)) in [(0, 0), (0, 1), (0, 2), (1, 1), (1, 2), (2, 2)].into_iter().enumerate() {
                m[k] += n[i] * n[j] / area;
            }
        }
    }
    watch.check()?;
    if !(total > 0.0 && total.is_finite()) {
        return Err(Refused::Empty);
    }
    Ok(eigen3(m.map(|x| x / total)))
}

/// Whether normals so spread ([`turning`]) tell a direction: they turn about it ([`TURNED`]).
fn tells(values: [f64; 3]) -> bool {
    values[1] > TURNED.to_radians().sin().powi(2).max(TELLS * TELLS * values[0])
}

/// The direction the facets' normals are most nearly square to (each weighted by its area). Refused (Flat) for facets
/// within `tol` of one plane whose normals tell none, every direction in it doing as well: a face that turns one way
/// has its direction however loose the tolerance.
fn direction(r: &Region, tol: f64, watch: &Watch) -> Result<V3, Refused> {
    let (values, axes) = turning(r, watch)?;
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for &p in watch.watched(&r.points) {
        let h = dot(p, axes[2]);
        (lo, hi) = (lo.min(h), hi.max(h));
    }
    watch.check()?;
    if hi - lo <= 2.0 * tol && !tells(values) {
        return Err(Refused::Flat);
    }
    let dir = normalize(axes[0]);
    if finite3(dir) { Ok(dir) } else { Err(Refused::Unsolved) }
}

/// The one direction that fits the lines `runs` best: along the V lines, square to the U lines (each the section of the
/// sweep at one height); least squares of their vertices' distances, from a line each along it and from a plane each
/// square to it. Taken in the order drawn: one with which a vertex of it or of those before it would lie past `tol` from
/// its line or its plane is let go (`Bent`, a U line `Section`), so a line drawn later never undoes one followed. U lines
/// alone say nothing of the sweep where they are straight (`dir`, the facets' own, is then turned square to them, no
/// more), and are none of its sections where the facets' normals are not square to what they say (a slanted end).
/// `runs` keeps those followed. None: no line left.
fn lines_direction(
    r: &Region,
    dir: V3,
    point: &dyn Fn(u32) -> V3,
    runs: &mut Vec<Run>,
    uses: &mut [Use],
    tol: f64,
    watch: &Watch,
) -> Result<Option<V3>, Refused> {
    let leaning = tilt(r, dir, watch)? + SLANT.to_radians().sin();
    // a line along which the facets turn more than across it runs along the bend, not along the sweep (where they tell)
    let (values, _) = turning(r, watch)?;
    let most = if tells(values) { (0.5 * (values[0] + values[1])).sqrt() } else { f64::INFINITY };
    let mut found: Option<V3> = None;
    // the lines followed so far, each with its vertices' middle, and the sum of their spreads about them: the U lines'
    // less the V lines', so that the direction is that of the least; and the U lines' vertices
    let mut kept: Vec<(Run, V3)> = Vec::with_capacity(runs.len());
    let (mut spread, mut across) = ([0.0; 6], 0usize);
    for run in std::mem::take(runs) {
        let sum = watch.watched(&run.verts).fold([0.0; 3], |s, &v| add(s, point(v)));
        let middle = scale(sum, 1.0 / run.verts.len().max(1) as f64);
        let section = run.way == Way::U;
        let sign = if section { 1.0 } else { -1.0 };
        let mut with = spread;
        for &v in watch.watched(&run.verts) {
            let q = sub(point(v), middle);
            for (k, (i, j)) in [(0, 0), (0, 1), (0, 2), (1, 1), (1, 2), (2, 2)].into_iter().enumerate() {
                with[k] += sign * q[i] * q[j];
            }
        }
        watch.check()?;
        let wide = across + if section { run.verts.len() } else { 0 };
        let guide = run.guide;
        kept.push((run, middle));
        let sections = kept.iter().all(|(run, _)| run.way == Way::U);
        let (values, axes) = eigen3(with);
        // U lines alone, no wider than this about one straight line, have no plane of their own
        let straight = sections && !(values[1] > (TELLING * tol).powi(2) * wide as f64);
        let to = if straight { sub(dir, scale(axes[2], dot(dir, axes[2]))) } else { axes[0] };
        let to = if norm(to) > 0.0 { normalize(to) } else { [f64::NAN; 3] };
        let holds = finite3(to)
            && kept.iter().all(|(run, middle)| {
                watch.watched(&run.verts).all(|&v| {
                    let q = sub(point(v), *middle);
                    let h = dot(q, to);
                    (if run.way == Way::U { h.abs() } else { norm(sub(q, scale(to, h))) }) <= tol
                })
            })
            && if sections { tilt(r, to, watch)? <= leaning } else { tilt(r, to, watch)? <= most };
        watch.check()?;
        if holds {
            (found, spread, across) = (Some(to), with, wide);
        } else {
            kept.pop();
            if let Some(u) = uses.get_mut(guide) {
                *u = if section { Use::Section } else { Use::Bent };
            }
        }
    }
    runs.extend(kept.into_iter().map(|(run, _)| run));
    Ok(found)
}

/// The direction of the border's sides along the sweep, `dir` being the vertices' own: the mean of the border's edges
/// within [`SIDE`] of it, by length. None where they are not two sides or more, each straight that way within
/// [`BESIDE`], or where the facets' normals are not square to it (as a U line's are asked to be: a slanted cut).
fn sides(r: &Region, s: &Shape, dir: V3, watch: &Watch) -> Result<Option<V3>, Refused> {
    let point = |v: u32| r.points.get(v as usize).copied().unwrap_or_default();
    let Some(border) = s.loops.first() else { return Ok(None) };
    let least = SIDE.to_radians().cos();
    // each side's edges added up, turned `dir`'s way; the border read from an edge that is on no side
    let edge = |k: usize| -> Option<V3> {
        let (a, b) = (*border.get(k % border.len())?, *border.get((k + 1) % border.len())?);
        let e = sub(point(b), point(a));
        let c = dot(e, dir);
        (c.abs() >= least * norm(e) && c != 0.0).then(|| if c < 0.0 { scale(e, -1.0) } else { e })
    };
    let Some(first) = watch.indices(border.len()).find(|&k| edge(k).is_none()) else { return Ok(None) };
    let mut all: Vec<V3> = Vec::new();
    let (mut held, mut open) = (watch.charge("an extrusion's sides"), false);
    for k in watch.indices(border.len()) {
        match (edge(first + k), all.last_mut()) {
            (Some(e), Some(side)) if open => *side = add(*side, e),
            (Some(e), _) => {
                all.push(e);
                open = true;
            }
            (None, _) => open = false,
        }
    }
    if held.set(vec_bytes(&all)) {
        watch.check()?;
    }
    let to = normalize(watch.watched(&all).fold([0.0; 3], |s, &e| add(s, e)));
    let near = BESIDE.to_radians().cos();
    let beside = all.len() > 1 && finite3(to) && watch.watched(&all).all(|&e| dot(normalize(e), to) >= near);
    watch.check()?;
    Ok((beside && tilt(r, to, watch)? <= tilt(r, dir, watch)? + SLANT.to_radians().sin()).then_some(to))
}

/// Whether the profile turns with the facets all along, its ends past them too: at [`LOOKS`] places along it, its
/// normal within BEND_MAX of the mean one of the facets there (by area; past the first and the last facet, theirs).
/// One that curls between or past the vertices comes nearer to them and is no nearer to the face.
fn turns_along(s: &Nurbs, r: &Region, uv: &[[f64; 2]], watch: &Watch) -> Result<bool, Refused> {
    let [[lo, hi], [v0, v1]] = s.domain();
    let step = (hi - lo) / (LOOKS - 1) as f64;
    let mut means = [[0.0; 3]; LOOKS];
    for tri in watch.watched(&r.tris) {
        let n = facet(r, tri).1;
        let at = tri.map(|v| uv.get(v as usize).map_or(lo, |p| p[0]));
        let (from, to) = (at[0].min(at[1]).min(at[2]), at[0].max(at[1]).max(at[2]));
        let place = |u: f64| (((u - lo) / step).max(0.0) as usize).min(LOOKS - 1);
        for m in means.iter_mut().take(place(to) + 1).skip(place(from)) {
            *m = add(*m, n);
        }
    }
    watch.check()?;
    let there = |m: &V3| norm(*m) > 0.0;
    let (Some(first), Some(last)) = (means.iter().position(there), means.iter().rposition(there)) else { return Ok(true) };
    let least = BEND_MAX.to_radians().cos();
    let (mut with, mut against) = (false, false);
    let mut mean = means[first];
    for k in 0..LOOKS {
        if let Some(m) = means.get(k.clamp(first, last)).filter(|m| there(m)) {
            mean = *m;
        }
        let turn = s.normal_at([lo + step * k as f64, 0.5 * (v0 + v1)]).map_or(0.0, |n| dot(n, normalize(mean)));
        with |= turn >= least;
        against |= turn <= -least;
        if turn.abs() < least {
            return Ok(false);
        }
    }
    Ok(!(with && against))
}

/// How far the facets' normals are from square to `dir`: the sine of the angle, root mean square over their area.
fn tilt(r: &Region, dir: V3, watch: &Watch) -> Result<f64, Refused> {
    let (mut sum, mut total) = (0.0, 0.0);
    for tri in watch.watched(&r.tris) {
        let n = facet(r, tri).1;
        let area = norm(n);
        if area > 0.0 {
            total += area;
            sum += dot(n, dir).powi(2) / area;
        }
    }
    watch.check()?;
    Ok((sum / total).sqrt())
}

/// Each curvature break's place along the profile (its vertices' mean) with its vertices, in order; two within `tol` of
/// each other (the pieces of one line) one. More than a profile has room for: left out (`Unordered`).
fn breaks_of(along: &[f64], runs: &[Run], guides: &[Guide], uses: &mut [Use], tol: f64, watch: &Watch) -> Result<Vec<(f64, Vec<u32>)>, Refused> {
    let mut all: Vec<(f64, &Run)> = Vec::new();
    for run in runs.iter().filter(|run| guides.get(run.guide).is_some_and(|g| g.jump && g.way == Way::V)) {
        let sum: f64 = watch.watched(&run.verts).filter_map(|&v| along.get(v as usize)).sum();
        all.push((sum / run.verts.len().max(1) as f64, run));
    }
    watch.check()?;
    all.sort_by(|a, b| cmp_f64(a.0, b.0).then(a.1.guide.cmp(&b.1.guide)));
    let mut out: Vec<(f64, Vec<u32>)> = Vec::new();
    for (level, run) in all {
        let full = DEGREE + 1 + 2 * (out.len() + 1) > MAX_PROFILE;
        match out.last_mut() {
            Some(last) if level - last.0 <= tol => last.1.extend(&run.verts),
            _ if full => {
                if let Some(u) = uses.get_mut(run.guide) {
                    *u = Use::Unordered;
                }
            }
            _ => out.push((level, run.verts.clone())),
        }
    }
    Ok(out)
}

/// A facet's corners and its normal, twice its area long.
fn facet(r: &Region, tri: &[u32; 3]) -> ([V3; 3], V3) {
    let p = tri.map(|v| r.points.get(v as usize).copied().unwrap_or_default());
    (p, cross(sub(p[1], p[0]), sub(p[2], p[0])))
}

/// Each vertex's length along the profile from the first one's: walked from facet to facet, each edge its length square
/// to `dir`, counted the way `dir` x the facet's normal runs. The region is in one piece (`shape`), so every vertex is
/// reached.
fn profile_lengths(r: &Region, dir: V3, watch: &Watch) -> Result<Vec<f64>, Refused> {
    let n = r.points.len();
    let mut held = watch.charge("an extrusion's profile");
    // each facet's edges, both ways: from, to, the length along the profile
    let mut edges: Vec<(u32, u32, f64)> = Vec::new();
    for (t, tri) in watch.watched(r.tris.iter().enumerate()) {
        if held.at(t, || vec_bytes(&edges)) {
            break;
        }
        let (p, normal) = facet(r, tri);
        let way = cross(dir, normal);
        for k in 0..3 {
            let j = (k + 1) % 3;
            let e = sub(p[j], p[k]);
            let flat = sub(e, scale(dir, dot(e, dir)));
            let long = if dot(flat, way) < 0.0 { -norm(flat) } else { norm(flat) };
            edges.push((tri[k], tri[j], long));
            edges.push((tri[j], tri[k], -long));
        }
    }
    watch.check()?;
    edges.sort_unstable_by_key(|e| (e.0, e.1));
    let mut out = vec![f64::NAN; n];
    let mut queue: Vec<u32> = vec![0];
    if held.set(vec_bytes(&edges) + 12 * n) {
        watch.check()?;
    }
    if let Some(first) = out.first_mut() {
        *first = 0.0;
    }
    let mut next = 0;
    while let Some(&v) = queue.get(next) {
        next += 1;
        if watch.ticks(8) {
            break;
        }
        let here = out.get(v as usize).copied().unwrap_or(0.0);
        let from = edges.partition_point(|e| e.0 < v);
        for &(_, to, long) in watch.watched(edges.get(from..).unwrap_or_default()).take_while(|e| e.0 == v) {
            if let Some(o) = out.get_mut(to as usize).filter(|o| o.is_nan()) {
                *o = here + long;
                queue.push(to);
            }
        }
    }
    watch.check()?;
    if watch.watched(&out).any(|u| !u.is_finite()) {
        return Err(Refused::Unsolved);
    }
    Ok(out)
}

/// The profile on `knots` and the direction, fitted together to the points `x`: at the parameters `uv` along the
/// profile and the heights along `dir` (which stays as it is where `hold` has it fixed). Then each vertex's foot on the
/// surface (its parameter along the profile kept where the facets' rows across it are no more than the control points:
/// the profile is the fit's choice there, not the data's; and a curvature break's vertices kept at its place). `tail`:
/// `hold`'s, as they fell on the surface before (at first the places themselves).
fn solved(x: &[V3], uv: &[[f64; 2]], tail: &[V3], dir: V3, knots: &[f64], hold: &Held, watch: &Watch) -> Result<Solved, Refused> {
    let n = knots.len() - DEGREE - 1;
    let mut held = watch.charge("an extrusion's fit");
    if held.set(x.len() * (size_of::<f64>() + size_of::<[f64; 2]>()) + n * (DEGREE + 4) * 2 * size_of::<f64>()) {
        watch.check()?;
    }
    // heights and places from the points' middle, so the sums keep their digits wherever the part lies
    let base = scale(watch.watched(x).fold([0.0; 3], |s, &p| add(s, p)), 1.0 / x.len().max(1) as f64);
    let mut data = Banded { n, band: DEGREE, a: vec![0.0; n * (DEGREE + 1)] };
    let mut fair = Banded { n, band: DEGREE, a: vec![0.0; n * (DEGREE + 1)] };
    let mut rhs = vec![[0.0; 3]; n];
    // the direction's column beside the profile's, its own square and its right side
    let mut column = vec![0.0; n];
    let (mut square, mut side) = (0.0, [0.0; 3]);
    let drawn = tail.iter().zip(&hold.tail).map(|(p, t)| (p, t.0));
    for (&p, u) in watch.watched(x.iter().zip(uv.iter().map(|at| at[0])).chain(drawn)) {
        let q = sub(p, base);
        let h = dot(q, dir);
        let (first, w) = basis(knots, DEGREE, n, u);
        for a in 0..=DEGREE {
            for b in 0..=a {
                data.add(first + a, first + b, w[a] * w[b]);
            }
            rhs[first + a] = add(rhs[first + a], scale(q, w[a]));
            column[first + a] += w[a] * h;
        }
        square += h * h;
        side = add(side, scale(q, h));
    }
    watch.check()?;
    // the fairing: the integral of |C''|^2, span by span
    for s in DEGREE..n {
        let (a, b) = (knots[s], knots[s + 1]);
        for (g, wg) in GAUSS {
            let (first, d) = ders(knots, DEGREE, n, 0.5 * (a + b) + 0.5 * (b - a) * g);
            for i in 0..=DEGREE {
                for j in 0..=i {
                    fair.add(first + i, first + j, 0.5 * wg * (b - a) * d[2][i] * d[2][j]);
                }
            }
        }
    }
    let (td, tf) = (data.diagonal_sum(watch), fair.diagonal_sum(watch));
    if tf > 0.0 && td > 0.0 {
        data.a.iter_mut().zip(&fair.a).for_each(|(d, f)| *d += FAIR * td / tf * f);
    }
    if !data.factor(watch) {
        watch.check()?;
        return Err(Refused::Unsolved);
    }
    // the direction eliminated: (h.h - c.A^-1 c) D = h.q - c.A^-1 b
    let mut turned = column.clone();
    let mut free = [vec![0.0; n], vec![0.0; n], vec![0.0; n]];
    let mut sound = data.solve(&mut turned, watch);
    for (k, f) in free.iter_mut().enumerate() {
        f.iter_mut().zip(&rhs).for_each(|(f, r)| *f = r[k]);
        sound &= data.solve(f, watch);
    }
    watch.check()?;
    let with = |v: &[f64]| -> f64 { column.iter().zip(v).map(|(a, b)| a * b).sum() };
    let left = square - with(&turned);
    if !(sound && (hold.fixed || left > 1e-12 * square)) {
        return Err(Refused::Unsolved);
    }
    let step: V3 = if hold.fixed { dir } else { [0, 1, 2].map(|k| (side[k] - with(&free[k])) / left) };
    let dir = normalize(step);
    if !(finite3(dir) && norm(step) > 0.0) {
        return Err(Refused::Unsolved);
    }
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for &p in watch.watched(x) {
        let h = dot(sub(p, base), dir);
        (lo, hi) = (lo.min(h), hi.max(h));
    }
    watch.check()?;
    let margin = MARGIN * (hi - lo);
    if !(margin > 0.0 && margin.is_finite()) {
        return Err(Refused::Unsolved);
    }
    (lo, hi) = (lo - margin, hi + margin);
    let leg = scale(dir, hi - lo);
    let mut control = Vec::with_capacity(2 * n);
    for i in 0..n {
        let p: V3 = [0, 1, 2].map(|k| free[k][i] - turned[i] * step[k]);
        // the profile in the plane square to the direction, at the lowest height
        let foot = add(base, add(sub(p, scale(dir, dot(p, dir))), scale(dir, lo)));
        control.extend([foot, add(foot, leg)]);
    }
    let surface = Nurbs::new([DEGREE, 1], [n, 2], control, [knots.to_vec(), vec![lo, lo, hi, hi]], watch).ok_or_else(|| match watch.check() {
        Err(e) => Refused::Stopped(e),
        Ok(()) => Refused::Unsolved,
    })?;
    let (first, last) = (knots[DEGREE], knots[n]);
    let mut d = Vec::with_capacity(x.len());
    let mut feet = Vec::with_capacity(x.len());
    for (&p, at) in watch.watched(x.iter().zip(uv)) {
        let here = [at[0], dot(sub(p, base), dir)];
        let (dist, foot) = surface.nearest(p, Some(here)).map_or((f64::INFINITY, here), |f| (f.distance.abs(), f.uv));
        d.push(dist);
        feet.push([if n as f64 >= hold.rows { at[0] } else { foot[0].clamp(first, last) }, foot[1]]);
    }
    for (level, verts) in &hold.breaks {
        for &v in watch.watched(verts) {
            if let Some(f) = feet.get_mut(v as usize) {
                f[0] = *level;
            }
        }
    }
    let tail = watch.map(&hold.tail, |&(u, p)| {
        let here = [u, dot(sub(p, base), dir)];
        surface.nearest(p, Some(here)).map_or(p, |f| surface.point(f.uv))
    });
    watch.check()?;
    Ok(Solved { surface, dir, d, uv: feet, tail })
}

/// The fit `now` with its direction turned to where the points `x` lie nearest its surface. In [`solved`] each point is
/// held to its place along the profile, so a direction a little off is taken for places a little off, and the two settle
/// slowly or not at all; here only the distances from the surface count. The direction is leaned a little each way
/// square to it, the profile fitted again each time, and from how each point's distance changed the lean that brings them
/// least is taken (Gauss-Newton), a few times over, while their mean square falls and the farthest is no farther.
fn straightened(x: &[V3], mut now: Solved, knots: &[f64], rows: f64, watch: &Watch) -> Result<Solved, Refused> {
    let hold = Held { fixed: true, breaks: Vec::new(), tail: Vec::new(), rows };
    // the profile fitted along `dir`, each point's place corrected once, and each point's distance, signed
    let along = |dir: V3, uv: &[[f64; 2]]| -> Result<(Solved, Vec<f64>), Refused> {
        let first = solved(x, uv, &[], dir, knots, &hold, watch)?;
        let s = solved(x, &first.uv, &[], dir, knots, &hold, watch)?;
        let off = signed(&s, x, watch);
        watch.check()?;
        Ok((s, off))
    };
    let mut held = watch.charge("an extrusion's direction");
    // four fits at once, and their signed distances
    if held.set(4 * x.len() * (2 * size_of::<f64>() + size_of::<[f64; 2]>())) {
        watch.check()?;
    }
    let square = |off: &[f64]| -> f64 { watch.watched(off).map(|d| d * d).sum() };
    let (mut base, mut off) = along(now.dir, &now.uv)?;
    for _ in 0..LEANS {
        let dir = base.dir;
        let a = normalize(cross(dir, if dir[0].abs() < 0.5 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] }));
        let ways = [a, cross(dir, a)];
        let mut change: Vec<Vec<f64>> = Vec::with_capacity(2);
        for w in ways {
            let (_, leaned) = along(normalize(add(dir, scale(w, LEAN))), &base.uv)?;
            change.push(leaned.iter().zip(&off).map(|(l, o)| (l - o) / LEAN).collect());
        }
        let sum = |a: &[f64], b: &[f64]| -> f64 { watch.watched(a).zip(b).map(|(a, b)| a * b).sum() };
        let (aa, ab, bb) = (sum(&change[0], &change[0]), sum(&change[0], &change[1]), sum(&change[1], &change[1]));
        let (ra, rb) = (sum(&change[0], &off), sum(&change[1], &off));
        watch.check()?;
        let det = aa * bb - ab * ab;
        // points that do not tell one lean from another (all but on a plane) leave the direction as it is
        if !(det > 1e-9 * (aa + bb) * (aa + bb)) {
            break;
        }
        let lean = [(ab * rb - bb * ra) / det, (ab * ra - aa * rb) / det];
        let to = normalize(add(dir, add(scale(ways[0], lean[0]), scale(ways[1], lean[1]))));
        if !finite3(to) {
            break;
        }
        let (next, closer) = along(to, &base.uv)?;
        let (was, is) = (square(&off), square(&closer));
        if !(is < was) {
            break;
        }
        (base, off) = (next, closer);
        if is > (1.0 - GAIN) * was {
            break;
        }
    }
    if worst_of(&base.d, watch).0 < worst_of(&now.d, watch).0 {
        now = base;
    }
    watch.check()?;
    Ok(now)
}

/// Each of the points `x`' distance from the surface of `s`, signed.
fn signed(s: &Solved, x: &[V3], watch: &Watch) -> Vec<f64> {
    watch.watched(x.iter().zip(&s.uv)).map(|(&p, &at)| s.surface.nearest(p, Some(at)).map_or(f64::INFINITY, |f| f.distance)).collect()
}

/// Whether the surface runs as the facets do, not only through their vertices: at each facet's middle its normal is
/// within BEND_MAX of the facet's, all of them on one side. Refused (Unsolved) otherwise.
fn faces_along(s: &Nurbs, r: &Region, uv: &[[f64; 2]], tol: f64, watch: &Watch) -> Result<(), Refused> {
    let least = BEND_MAX.to_radians().cos();
    let (mut with, mut against) = (false, false);
    for tri in watch.watched(&r.tris) {
        let (p, n) = facet(r, tri);
        let long = [0, 1, 2].map(|k| norm(sub(p[(k + 1) % 3], p[k]))).into_iter().fold(0.0, f64::max);
        if !(norm(n) > TELLING * tol * long) {
            continue;
        }
        let at = tri.map(|v| uv.get(v as usize).copied().unwrap_or_default());
        let middle = [0, 1].map(|k| (at[0][k] + at[1][k] + at[2][k]) / 3.0);
        let turn = s.normal_at(middle).map_or(0.0, |m| dot(m, normalize(n)));
        if turn >= least {
            with = true;
        } else if turn <= -least {
            against = true;
        } else {
            return Err(Refused::Unsolved);
        }
    }
    watch.check()?;
    if with && against { Err(Refused::Unsolved) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A test shape's point out of the axes, and rounded as an STL is.
    fn placed(q: V3) -> V3 {
        let q = [0.8 * q[0] - 0.6 * q[1], 0.6 * q[0] + 0.8 * q[1], q[2]];
        [q[0], 0.28 * q[1] - 0.96 * q[2] + 40.0, 0.96 * q[1] + 0.28 * q[2]].map(|x| f64::from(x as f32))
    }

    /// The surface `at(s, h)` over [0, 10] x [0, high], `n` x `m` cells of two facets, turned by `turn`.
    fn sheet(at: &dyn Fn(f64, f64) -> V3, [n, m]: [usize; 2], high: f64) -> Mesh {
        let p = |i: usize, j: usize| placed(at(10.0 * i as f64 / n as f64, high * j as f64 / m as f64));
        let mut flat = Vec::new();
        for i in 0..n {
            for j in 0..m {
                let (a, b, c, d) = (p(i, j), p(i + 1, j), p(i + 1, j + 1), p(i, j + 1));
                for q in [a, b, c, a, c, d] {
                    flat.extend(q);
                }
            }
        }
        Mesh::new(flat).unwrap()
    }

    fn turned(d: V3) -> V3 {
        let q = [0.8 * d[0] - 0.6 * d[1], 0.6 * d[0] + 0.8 * d[1], d[2]];
        normalize([q[0], 0.28 * q[1] - 0.96 * q[2], 0.96 * q[1] + 0.28 * q[2]])
    }

    fn fit(m: &Mesh, tol: f64) -> Result<Patch, Refused> {
        fit_extruded(m, &(0..m.count).collect::<Vec<_>>(), tol, &Watch::none())
    }

    const TOL: f64 = 1e-3;

    /// A wave, and a half turn and more of a spiral, one strip of facets high and many: an extrusion of that direction,
    /// every vertex within the tolerance, facing as the facets do, the same twice.
    #[test]
    fn an_extrusion_is_found_with_its_direction() {
        let wave = |s: f64, h: f64| [s, h, (0.9 * s).sin()];
        let spiral = |s: f64, h: f64| [(2.0 + 0.2 * s) * (0.45 * s).cos(), h, (2.0 + 0.2 * s) * (0.45 * s).sin()];
        let shapes: [(&str, &dyn Fn(f64, f64) -> V3); 2] = [("wave", &wave), ("spiral", &spiral)];
        for (name, at) in shapes {
            for (cells, high) in [([60, 1], 0.5), ([60, 1], 30.0), ([40, 12], 8.0)] {
                let m = sheet(at, cells, high);
                let p = fit(&m, TOL).unwrap_or_else(|e| panic!("{name} {cells:?}: {}", e.why()));
                let along = p.surface.extrusion().expect("an extrusion");
                let off = norm(cross(normalize(along), turned([0.0, 1.0, 0.0]))) * high;
                println!("{name} {cells:?} x {high}: net {:?}, worst {:.2e}, direction off by {off:.2e} over its length", p.surface.count(), p.worst);
                assert!(off <= 2.0 * TOL, "{name} {cells:?}: {off}");
                assert!(p.surface.degree() == [3, 1] && p.surface.count()[0] < cells[0], "{name} {cells:?}: {:?}", p.surface.count());
                for t in 0..m.count {
                    let c = [0, 1, 2].map(|k| m.corner(t, k));
                    assert!(c.iter().all(|&q| p.surface.distance(q).abs() <= TOL * 1.000_001), "{name} {cells:?}: facet {t}");
                    let n = normalize(cross(sub(c[1], c[0]), sub(c[2], c[0])));
                    assert!(dot(n, p.surface.normal(m.centroids[t])) > 0.8, "{name} {cells:?}: facet {t} faces the other way");
                }
                assert_eq!(fit(&m, TOL).unwrap(), p, "{name} {cells:?}: not the same twice");
            }
        }
    }

    /// Faces that are no extrusion, and a tube: refused with their reason, and never fitted by a net as fine as the facets.
    #[test]
    fn what_is_no_extrusion_is_refused() {
        let flat = sheet(&|s, h| [s, h, 0.0], [10, 10], 10.0);
        assert_eq!(fit(&flat, TOL), Err(Refused::Flat));
        let shapes: [(&str, Mesh); 3] = [
            ("a saddle", sheet(&|s, h| [s, h, 0.03 * (s - 5.0) * (h - 5.0)], [24, 24], 10.0)),
            ("a wave growing along it", sheet(&|s, h| [s, h, (0.6 + 0.02 * h) * (0.9 * s).sin()], [24, 24], 10.0)),
            ("a cone", sheet(&|s, h| [(2.0 + 0.3 * h) * (0.2 * s).cos(), h, (2.0 + 0.3 * h) * (0.2 * s).sin()], [30, 1], 10.0)),
        ];
        for (name, m) in &shapes {
            let e = fit(m, TOL);
            assert!(matches!(e, Err(Refused::Loose { .. } | Refused::Unsolved)), "{name}: {e:?}");
        }
        let tube = sheet(&|s, h| [2.0 * (0.2 * std::f64::consts::PI * s).cos(), h, 3.0 * (0.2 * std::f64::consts::PI * s).sin()], [40, 4], 10.0);
        assert_eq!(fit(&tube, TOL), Err(Refused::Round));
        let wave = sheet(&|s, h| [s, h, (0.9 * s).sin()], [20, 2], 5.0);
        assert_eq!(fit(&wave, 0.0), Err(Refused::NoTolerance));
        assert_eq!(fit_extruded(&wave, &[], TOL, &Watch::none()), Err(Refused::Empty));
    }

    /// Within the tolerance the nearest is the fit itself; past it, a draft that is an extrusion still, its worst the
    /// farthest vertex's, its profile no finer than brings it nearer. What has no direction or no border is refused.
    #[test]
    fn the_nearest_extrusion_is_a_draft() {
        let near = |m: &Mesh, tol: f64| fit_extruded_near(m, &(0..m.count).collect::<Vec<_>>(), tol, &Watch::none());
        let wave = sheet(&|s, h| [s, h, (0.9 * s).sin()], [60, 4], 10.0);
        assert_eq!(near(&wave, TOL), fit(&wave, TOL));
        let shapes: [(&str, Mesh); 2] = [
            ("a wave growing along it", sheet(&|s, h| [s, h, (0.6 + 0.02 * h) * (0.9 * s).sin()], [24, 24], 10.0)),
            ("an arc drafted a little", sheet(&|s, h| [(8.0 + 0.02 * h) * (0.2 * s).cos(), h, (8.0 + 0.02 * h) * (0.2 * s).sin()], [30, 6], 10.0)),
        ];
        for (name, m) in &shapes {
            assert!(fit(m, TOL).is_err(), "{name}");
            let p = near(m, TOL).unwrap_or_else(|e| panic!("{name}: {}", e.why()));
            println!("{name}: net {:?}, worst {:.2e}", p.surface.count(), p.worst);
            assert!(p.surface.extrusion().is_some() && p.worst > TOL && p.worst < 0.3, "{name}: {}", p.worst);
            let far = (0..m.count).flat_map(|t| [0, 1, 2].map(|k| p.surface.distance(m.corner(t, k)).abs())).fold(0.0, f64::max);
            assert!((far - p.worst).abs() <= 1e-6, "{name}: {far} for {}", p.worst);
            assert!(p.surface.count()[0] < 24, "{name}: {:?}", p.surface.count());
            assert_eq!(near(m, TOL).unwrap(), p, "{name}: not the same twice");
        }
        assert_eq!(near(&sheet(&|s, h| [s, h, 0.0], [10, 10], 10.0), TOL), Err(Refused::Flat));
        let tube = sheet(&|s, h| [2.0 * (0.2 * std::f64::consts::PI * s).cos(), h, 3.0 * (0.2 * std::f64::consts::PI * s).sin()], [40, 4], 10.0);
        assert_eq!(near(&tube, TOL), Err(Refused::Round));
    }

    fn drawn(m: &Mesh, tol: f64, lines: &[Guide]) -> Guided {
        fit_extruded_along_near(m, &(0..m.count).collect::<Vec<_>>(), tol, lines, &Watch::none()).unwrap_or_else(|e| panic!("{}", e.why()))
    }

    /// A line drawn along the sweep fixes the direction, exactly; one across the profile (a V line that bends)
    /// is left out, said why, the fit the one without it.
    #[test]
    fn a_line_drawn_fixes_the_direction() {
        // a wave growing along it: no extrusion, so the fit alone has a direction of its own
        let at = |s: f64, h: f64| [s, h, (0.6 + 0.02 * h) * (0.9 * s).sin() + 0.01 * h];
        let m = sheet(&at, [24, 8], 10.0);
        let line = |way: Way, i: Option<usize>| Guide {
            way,
            points: match i {
                Some(i) => (0..=8).map(|j| placed(at(10.0 * i as f64 / 24.0, 1.25 * j as f64))).collect(),
                None => (0..=24).map(|i| placed(at(10.0 * i as f64 / 24.0, 5.0))).collect(),
            },
            jump: false,
            on: Vec::new(),
        };
        let plain = drawn(&m, TOL, &[]);
        assert!(plain.uses.is_empty() && plain.patch == fit_extruded_near(&m, &(0..m.count).collect::<Vec<_>>(), TOL, &Watch::none()).unwrap());
        for i in [3, 11, 24] {
            let g = drawn(&m, TOL, &[line(Way::V, Some(i))]);
            assert_eq!(g.uses, [Use::Used], "line {i}");
            let dir = normalize(g.patch.surface.extrusion().expect("an extrusion"));
            let want = normalize(sub(placed(at(10.0 * i as f64 / 24.0, 10.0)), placed(at(10.0 * i as f64 / 24.0, 0.0))));
            assert!(norm(cross(dir, want)) < 1e-6, "line {i}: {:.2e} off", norm(cross(dir, want)));
            assert!(g.patch.worst >= 0.5 * plain.patch.worst && g.levels[0].is_some(), "line {i}");
        }
        let g = drawn(&m, TOL, &[line(Way::V, None)]);
        assert_eq!((g.uses, g.levels, g.patch), (vec![Use::Bent], vec![None], plain.patch));
        // beside one that is followed
        let g = drawn(&m, TOL, &[line(Way::V, Some(3)), line(Way::V, None), line(Way::V, Some(20))]);
        assert_eq!(g.uses, [Use::Used, Use::SameWay, Use::Bent], "it meets the first; it runs another way than the first");
        let g = drawn(&m, 0.2, &[line(Way::V, Some(3)), line(Way::V, Some(20))]);
        assert_eq!(g.uses, [Use::Used, Use::Used], "within a looser tolerance one direction fits both");
    }

    /// The end of a face marked a U line: the direction is square to it, exactly, where the facets alone find one a little
    /// off, and its level is the end's; with a V line that agrees both are followed. A slanted end is no section, alone or
    /// after a V line, and a V line that disagrees with an end is the one left out; the fit is then as without it. The end
    /// of a face whose profile is all but straight says only that the sweep is square to it.
    #[test]
    fn an_end_of_the_face_is_square_to_the_sweep() {
        let n = 24;
        let line = |at: &dyn Fn(f64, f64) -> V3, way: Way, k: usize| Guide {
            way,
            points: (0..=if way == Way::U { n } else { 8 })
                .map(|i| if way == Way::U { [i, k] } else { [k, i] })
                .map(|[i, j]| placed(at(10.0 * i as f64 / n as f64, 1.25 * j as f64)))
                .collect(),
            jump: false,
            on: Vec::new(),
        };
        let sweep = |g: &Guided| normalize(g.patch.surface.extrusion().expect("an extrusion"));
        let off = |d: V3, want: V3| norm(cross(d, want));
        let y = turned([0.0, 1.0, 0.0]);
        // it grows along the sweep, more at one side: no extrusion, so the facets' own direction is off
        let grown = |s: f64, h: f64| [s, h, (0.6 + 0.004 * h * s) * (0.9 * s).sin()];
        let m = sheet(&grown, [n, 8], 10.0);
        let plain = drawn(&m, TOL, &[]);
        assert!(off(sweep(&plain), y) > 1e-3);
        for end in [0, 8] {
            let g = drawn(&m, TOL, &[line(&grown, Way::U, end)]);
            assert_eq!(g.uses, [Use::Used]);
            assert!(off(sweep(&g), y) < 1e-6, "{:.2e}", off(sweep(&g), y));
            let v = g.levels[0].expect("its height");
            let at = placed(grown(5.0, 1.25 * end as f64));
            let u = g.patch.surface.nearest(at, None).expect("a foot").uv;
            assert!((u[1] - v).abs() < 0.01 && g.patch.surface.domain()[1][0] < v && v < g.patch.surface.domain()[1][1], "{u:?} for {v}");
        }
        let straight = |s: f64, h: f64| [s, h, (0.9 * s).sin()];
        let m = sheet(&straight, [n, 8], 10.0);
        let both = drawn(&m, TOL, &[line(&straight, Way::U, 0), line(&straight, Way::V, 5)]);
        assert_eq!(both.uses, [Use::Used, Use::Used]);
        // its far end cut slanted; its sides run along the sweep
        let slanted = |s: f64, h: f64| [s, h * (1.0 + 0.04 * s), (0.9 * s).sin()];
        let m = sheet(&slanted, [n, 8], 10.0);
        let plain = drawn(&m, TOL, &[]);
        let g = drawn(&m, TOL, &[line(&slanted, Way::U, 8)]);
        assert_eq!((g.uses, g.levels, g.patch), (vec![Use::Section], vec![None], plain.patch));
        let g = drawn(&m, TOL, &[line(&slanted, Way::V, 5), line(&slanted, Way::U, 8), line(&slanted, Way::U, 0)]);
        assert_eq!(g.uses, [Use::Used, Use::Section, Use::Used]);
        // a V line that is none of the sweep's, after an end that is
        let leant = |s: f64, h: f64| [s + 0.05 * h, h, (0.9 * (s + 0.05 * h)).sin()];
        let m = sheet(&leant, [n, 8], 10.0);
        let g = drawn(&m, TOL, &[line(&leant, Way::U, 0), line(&leant, Way::V, 0)]);
        assert_eq!(g.uses[0], Use::Used);
        assert_ne!(g.uses[1], Use::Used);
        assert!(off(sweep(&g), y) < 1e-6);
        // all but flat: the end a straight line within the tolerance's reach, square to it and no more is said
        let low = |s: f64, h: f64| [s, h, 0.004 * (s - 5.0).powi(2) / 25.0];
        let m = sheet(&low, [n, 8], 10.0);
        let g = drawn(&m, TOL, &[line(&low, Way::U, 0)]);
        assert_eq!(g.uses, [Use::Used]);
        assert!(off(sweep(&g), y) < 1e-2, "{:.2e}", off(sweep(&g), y));
    }

    /// A flat running tangent into an arc: with the line between them marked a break the profile has a double knot there
    /// and no more control points than without, within the tolerance.
    #[test]
    fn a_break_is_a_double_knot_of_the_profile() {
        let at = |s: f64, h: f64| {
            let a = (s - 5.0).max(0.0) / 3.0;
            [s.min(5.0) + 3.0 * a.sin(), h, 3.0 * (1.0 - a.cos())]
        };
        let m = sheet(&at, [40, 3], 6.0);
        let line = Guide { way: Way::V, points: (0..=3).map(|j| placed(at(5.0, 2.0 * j as f64))).collect(), jump: true, on: Vec::new() };
        let all: Vec<usize> = (0..m.count).collect();
        let plain = fit(&m, TOL).unwrap();
        let g = fit_extruded_along(&m, &all, TOL, &[line], &Watch::none()).unwrap_or_else(|e| panic!("{}", e.why()));
        println!("{:?} for {:?}, worst {:.2e} for {:.2e}", g.patch.surface.count(), plain.surface.count(), g.patch.worst, plain.worst);
        let level = g.levels[0].expect("its place");
        assert_eq!(g.uses, [Use::Used]);
        assert_eq!(g.patch.surface.knots()[0].iter().filter(|&&k| (k - level).abs() < 1e-9).count(), 2);
        assert!(g.patch.worst <= TOL && g.patch.surface.count()[0] <= plain.surface.count()[0]);
    }

    /// A patch's net is no extrusion, one with a leg moved is none, one turned over still is.
    #[test]
    fn only_a_constant_step_is_an_extrusion() {
        let w = Watch::none();
        let row = |i: usize| [i as f64, (i * i) as f64, 0.5];
        let knots = [vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0], vec![0.0, 0.0, 1.0, 1.0]];
        let net: Vec<V3> = (0..4).flat_map(|i| [row(i), add(row(i), [0.1, 0.2, 7.0])]).collect();
        let s = Nurbs::new([3, 1], [4, 2], net.clone(), knots.clone(), &w).unwrap();
        assert!(norm(sub(s.extrusion().unwrap(), [0.1, 0.2, 7.0])) < 1e-12);
        assert!(norm(add(s.flipped(&w).unwrap().extrusion().unwrap(), [0.1, 0.2, 7.0])) < 1e-12);
        let mut bent = net;
        bent[5][0] += 1e-6;
        assert_eq!(Nurbs::new([3, 1], [4, 2], bent, knots, &w).unwrap().extrusion(), None);
    }
}
