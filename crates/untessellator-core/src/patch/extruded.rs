//! A linear extrusion: a profile swept straight along one direction, fitted to a face's facets as one surface. It is a
//! patch of degree 3 x 1 with two rows of control points a constant step apart ([`Nurbs::extrusion`]), so everything
//! that takes a patch takes it; the solid and the STEP file read more from it (its exact sections, a
//! SURFACE_OF_LINEAR_EXTRUSION).
//!
//! The direction starts as the one the facets' normals are most nearly square to. Each vertex's place along the
//! profile is walked over the facets, every edge its length square to the direction; the profile and the direction are
//! then one linear least squares, q = C(u) + h D: the profile's control points and D the unknowns, h the vertex's
//! height along the last direction.

use super::super::geom::*;
use super::super::mesh::Mesh;
use super::super::nurbs::{Nurbs, basis, ders};
use super::super::painting::BEND_MAX;
use super::super::watch::{Watch, vec_bytes};
use super::{
    Banded, DEGREE, FAIR, GAIN, GAUSS, GUIDED_CORRECTIONS, MARGIN, MAX_HALVINGS, Patch, Refused, Region, clamped, finished, region, region_held,
    rows_of, shape, worst_of,
};

/// The most control points a profile may have: far past any a mesh's rows of facets ask for, and few enough that a loop
/// over them needs no watch.
const MAX_PROFILE: usize = 512;

/// A facet's normal is compared with the surface's only where the facet is this many tolerances high: with its corners
/// a tolerance off either way, a lower one may be turned by BEND_MAX and lie on the surface all the same.
const TELLING: f64 = 8.0;

/// One extrusion solved: its surface (u along the profile, v along the direction, both lengths), the direction, each
/// vertex's distance and parameters.
struct Solved {
    surface: Nurbs,
    dir: V3,
    d: Vec<f64>,
    uv: Vec<[f64; 2]>,
}

/// One linear extrusion fitted to the facets `facets` of `mesh`: the profile of the fewest control points found that
/// holds every vertex within `tol`, its direction fitted with it, its normal turned the way the facets face.
///
/// # Errors
/// What [`Refused`] says: as a patch's for the facets' shape (one piece, a border, not all round, not tangled);
/// `Flat` for facets on one plane; `Loose` where no extrusion holds them, with `Refused::Stopped` once the watch
/// stopped.
pub fn fit_extruded(mesh: &Mesh, facets: &[usize], tol: f64, watch: &Watch) -> Result<Patch, Refused> {
    extruded(mesh, facets, tol, false, watch)
}

/// As [`fit_extruded`], but where that is refused as loose the answer is the nearest extrusion found: of the profiles
/// tried, the one of the fewest control points that no finer one brings nearer by more than [`GAIN`] of its distance (a
/// face that is no extrusion is brought no nearer by a finer profile, which would only wave). Its `worst` is then past
/// `tol`, which is how a caller tells: a draft to mend, not a face within its tolerance.
///
/// # Errors
/// As [`fit_extruded`], but for `Refused::Loose`; `Unsolved` where the nearest does not run as the facets do.
pub fn fit_extruded_near(mesh: &Mesh, facets: &[usize], tol: f64, watch: &Watch) -> Result<Patch, Refused> {
    extruded(mesh, facets, tol, true, watch)
}

/// [`fit_extruded`], or with `near` [`fit_extruded_near`].
fn extruded(mesh: &Mesh, facets: &[usize], tol: f64, near: bool, watch: &Watch) -> Result<Patch, Refused> {
    if !(tol > 0.0 && tol.is_finite()) {
        return Err(Refused::NoTolerance);
    }
    let r = region(mesh, facets, watch)?;
    let s = shape(&r, watch)?;
    let _kept = region_held(&r, &s, watch)?;
    let dir = direction(&r, tol, watch)?;
    let along = profile_lengths(&r, dir, watch)?;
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
    let mut uv: Vec<[f64; 2]> = watch.map(&along, |&u| [u, 0.0]);
    let rows = rows_of(&uv, &r.tris, watch)?[0];
    let own = (r.points.len() / 2).max(DEGREE + 1);
    let cap = own.min(MAX_PROFILE);
    let mut dir = dir;
    let mut inner: Vec<f64> = Vec::new();
    // the nearest so far, its worst distance and that vertex (`near` only)
    let mut best: Option<(Solved, f64, usize)> = None;
    let mut held = watch.charge("an extrusion's nearest fit");
    for _ in 0..=MAX_HALVINGS {
        let knots = clamped(lo, hi, &inner);
        let mut now = solved(&r.points, &uv, dir, &knots, rows, watch)?;
        let (mut worst, mut at) = worst_of(&now.d, watch);
        for _ in 0..GUIDED_CORRECTIONS {
            if worst <= tol {
                break;
            }
            let next = solved(&r.points, &now.uv, now.dir, &knots, rows, watch)?;
            let (w, a) = worst_of(&next.d, watch);
            if !(w < worst) {
                break;
            }
            (now, worst, at) = (next, w, a);
        }
        watch.check()?;
        if worst <= tol {
            faces_along(&now.surface, &r, &now.uv, tol, watch)?;
            return finished(now.surface, &r, &now.d, &now.uv, worst, at, watch).map(|(p, _)| p);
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
        let next = (now.uv.clone(), now.dir);
        if near && best.as_ref().is_none_or(|b| worst < (1.0 - GAIN) * b.1) {
            if held.set(vec_bytes(&now.d) + vec_bytes(&now.uv) + size_of_val(now.surface.control())) {
                watch.check()?;
            }
            best = Some((now, worst, at));
        }
        if last {
            if let Some((s, worst, at)) = best {
                faces_along(&s.surface, &r, &s.uv, worst, watch)?;
                return finished(s.surface, &r, &s.d, &s.uv, worst, at, watch).map(|(p, _)| p);
            }
            return Err(Refused::Loose { worst, at: r.points.get(at).copied().unwrap_or_default(), net: [net, 2], whole: cap < own });
        }
        inner.extend(order.iter().map(|&k| 0.5 * (breaks[k] + breaks[k + 1])));
        inner.sort_unstable_by(|a, b| cmp_f64(*a, *b));
        (uv, dir) = next;
    }
    Err(Refused::Unsolved)
}

/// The direction the facets' normals are most nearly square to (each weighted by its area). Refused (Flat) for facets
/// within `tol` of one plane: every direction in it would do.
fn direction(r: &Region, tol: f64, watch: &Watch) -> Result<V3, Refused> {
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
    let (_, axes) = eigen3(m.map(|x| x / total));
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for &p in watch.watched(&r.points) {
        let h = dot(p, axes[2]);
        (lo, hi) = (lo.min(h), hi.max(h));
    }
    watch.check()?;
    if hi - lo <= 2.0 * tol {
        return Err(Refused::Flat);
    }
    let dir = normalize(axes[0]);
    if finite3(dir) { Ok(dir) } else { Err(Refused::Unsolved) }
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
/// profile and the heights along `dir`. Then each vertex's foot on the surface (its parameter along the profile kept
/// where the facets' `rows` across it are no more than the control points: the profile is the fit's choice there, not
/// the data's).
fn solved(x: &[V3], uv: &[[f64; 2]], dir: V3, knots: &[f64], rows: f64, watch: &Watch) -> Result<Solved, Refused> {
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
    for (&p, at) in watch.watched(x.iter().zip(uv)) {
        let q = sub(p, base);
        let h = dot(q, dir);
        let (first, w) = basis(knots, DEGREE, n, at[0]);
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
    if !(sound && left > 1e-12 * square) {
        return Err(Refused::Unsolved);
    }
    let step: V3 = [0, 1, 2].map(|k| (side[k] - with(&free[k])) / left);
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
        feet.push([if n as f64 >= rows { at[0] } else { foot[0].clamp(first, last) }, foot[1]]);
    }
    watch.check()?;
    Ok(Solved { surface, dir, d, uv: feet })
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

    /// The surface `at(s, h)` over [0, 10] x [0, high], `n` x `m` cells of two facets, turned by `turn`.
    fn sheet(at: &dyn Fn(f64, f64) -> V3, [n, m]: [usize; 2], high: f64) -> Mesh {
        let p = |i: usize, j: usize| {
            let q = at(10.0 * i as f64 / n as f64, high * j as f64 / m as f64);
            // out of the axes, and rounded as an STL is
            let q = [0.8 * q[0] - 0.6 * q[1], 0.6 * q[0] + 0.8 * q[1], q[2]];
            [q[0], 0.28 * q[1] - 0.96 * q[2] + 40.0, 0.96 * q[1] + 0.28 * q[2]].map(|x| f64::from(x as f32))
        };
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
