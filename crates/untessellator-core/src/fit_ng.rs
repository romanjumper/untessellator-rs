//! Primitive fitting of a set of facets (js/gaussMap.js): the NG walk's own copy of fit.rs
//! (painting::ExplorerNg, RFC 0001), to be relaxed for it alone (fits on fewer facets, starts given) while the
//! classic walk and the painting keep fit.rs. Kept in no cache: Mesh::fits holds fit.rs's fits, keyed by the facets
//! alone.
//!
//! Each primitive has a closed-form fit, refined by Levenberg-Marquardt on the region's vertices (which lie ON the
//! surface for a CAD tessellation; centroids do not), with Cauchy re-weighting so a few stray facets do not drag
//! the fit. Several starts are refined and the one that explains both positions and normals best is kept
//! (refine_best).

use super::geom::*;
use super::hashing::{HashMap, HashSet};
use super::mesh::{Mesh, exact_key};
use super::surface::{Kind, Surface};
use super::watch::Watch;

/// A fitted surface. `residual` is the weighted RMS distance of the region's vertices.
#[derive(Clone, Copy, Debug)]
pub struct Fit {
    pub surface: Surface,
    pub residual: f64,
    /// The cone's combined position + normal cost; infinite when the fitter has none.
    pub score: f64,
    /// The cone's axis cost (spread of the normals' angle to the axis); infinite when none.
    pub axis_cost: f64,
    /// A start for refinement only, never a result itself.
    pub start_only: bool,
    /// How well the points it was fitted on fix it along its curvature (RFC 0003): filled for the fit returned.
    pub seen: Seen,
}

impl Fit {
    fn new(surface: Surface, residual: f64) -> Fit {
        Fit { surface, residual, score: f64::INFINITY, axis_cost: f64::INFINITY, start_only: false, seen: Seen::Nothing }
    }
    fn start(surface: Surface) -> Fit {
        Fit { start_only: true, ..Fit::new(surface, f64::INFINITY) }
    }
}

/// A region's facets (centroids, normals, areas) and its distinct vertices (area-weighted), and the watch its fits'
/// loops are counted to (watch.rs).
pub struct Gather<'w> {
    pub watch: &'w Watch<'w>,
    pub n: usize,
    pub p: Vec<V3>,
    pub nn: Vec<V3>,
    pub w: Vec<f64>,
    pub wsum: f64,
    pub vp: Vec<V3>,
    pub vw: Vec<f64>,
    pub vwsum: f64,
    /// The positional sample's weighted centre (positional): every fit of the region starts from it.
    pmean: V3,
    /// Median |k1| over the region: the torus fitter's tube-radius hint.
    pub kmajor: Option<f64>,
    /// What a cone fit needs whatever the axis: found once.
    cone: std::sync::OnceLock<ConeBase>,
    /// What a cylinder fit needs whatever the axis: found once.
    cylinder: std::sync::OnceLock<CylinderBase>,
}

pub fn gather<'w>(tris: &[usize], mesh: &Mesh, watch: &'w Watch<'w>) -> Gather<'w> {
    let n = tris.len();
    let mut p = Vec::with_capacity(n);
    let mut nn = Vec::with_capacity(n);
    let mut w = Vec::with_capacity(n);
    let mut wsum = 0.0;
    // a facet the mesh has none of: the region is left empty, as when stopped
    let mut strange = false;
    for &t in watch.watched(tris) {
        let (Some(&c), Some(&m), Some(&a)) = (mesh.centroids.get(t), mesh.normals.get(t), mesh.areas.get(t)) else {
            strange = true;
            break;
        };
        p.push(c);
        nn.push(m);
        w.push(a);
        wsum += a;
    }
    if strange {
        return Gather::empty(watch, [0.0; 3], None);
    }
    let mut index: HashMap<[u64; 3], usize> = HashMap::default();
    let mut vp: Vec<V3> = Vec::new();
    let mut vw: Vec<f64> = Vec::new();
    for (i, &t) in watch.watched(tris.iter().enumerate()) {
        for k in 0..3 {
            let q = mesh.corner(t, k);
            match index.get(&exact_key(q)) {
                Some(&j) => vw[j] += w[i] / 3.0,
                None => {
                    index.insert(exact_key(q), vp.len());
                    vp.push(q);
                    vw.push(w[i] / 3.0);
                }
            }
        }
    }
    let vwsum = watch.watched(&vw).sum();
    let c = &mesh.curvature;
    let mut a: Vec<f64> = watch.watched(tris).filter(|&&t| c.valid[t]).map(|&t| c.k1[t].abs()).collect();
    let kmajor = if a.len() >= 3 {
        let mid = a.len() / 2;
        Some(*a.select_nth_unstable_by(mid, |x, y| cmp_f64(*x, *y)).1)
    } else {
        None
    };
    let pmean = if vp.is_empty() { wmean(watch, &p, &w, wsum) } else { wmean(watch, &vp, &vw, vwsum) };
    // stopped: the arrays may be short of n; the region is left empty, which nothing fits
    if watch.stopped() {
        return Gather::empty(watch, pmean, kmajor);
    }
    Gather { watch, n, p, nn, w, wsum, vp, vw, vwsum, pmean, kmajor, cone: Default::default(), cylinder: Default::default() }
}

impl<'w> Gather<'w> {
    /// A region of no facets, which nothing fits.
    fn empty(watch: &'w Watch<'w>, pmean: V3, kmajor: Option<f64>) -> Gather<'w> {
        Gather {
            watch,
            n: 0,
            p: Vec::new(),
            nn: Vec::new(),
            w: Vec::new(),
            wsum: 0.0,
            vp: Vec::new(),
            vw: Vec::new(),
            vwsum: 0.0,
            pmean,
            kmajor,
            cone: Default::default(),
            cylinder: Default::default(),
        }
    }
}

/// The positional sample: the region's vertices.
struct Pos<'a> {
    watch: &'a Watch<'a>,
    p: &'a [V3],
    w: &'a [f64],
    wsum: f64,
}
impl<'a> Pos<'a> {
    fn n(&self) -> usize {
        self.p.len()
    }
}
fn positional<'a>(g: &'a Gather) -> Pos<'a> {
    let watch = g.watch;
    if !g.vp.is_empty() { Pos { watch, p: &g.vp, w: &g.vw, wsum: g.vwsum } } else { Pos { watch, p: &g.p, w: &g.w, wsum: g.wsum } }
}

fn fit_plane(g: &Gather) -> Fit {
    let pos = positional(g);
    let origin = g.pmean;
    let (_, vectors) = eigen3(wcov(g.watch, pos.p, pos.w, pos.wsum, origin));
    let mut normal = vectors[0];
    let mean_n = wmean(g.watch, &g.nn, &g.w, g.wsum);
    if dot(normal, mean_n) < 0.0 {
        normal = neg(normal);
    }
    let mut e = 0.0;
    for (q, &w) in g.watch.watched(pos.p.iter().zip(pos.w)) {
        let d = dot(sub(*q, origin), normal);
        e += w * d * d;
    }
    Fit::new(Surface::Plane { origin, normal }, (e / pos.wsum).sqrt())
}

/// The positional sample's weighted moments about its centre (Gather::cylinder), d each point less the centre: the sum
/// of the weights, of w d, of w d d^T and of w d_i d_j d_k. A circle fit across any axis is made of them: the point's
/// coordinates across the axis are d's along two directions square to it, and its squared distance from the axis
/// |d|^2 less its square along it, so every sum the fit takes is a sum of these.
struct CylinderBase {
    w: f64,
    d: V3,
    dd: [[f64; 3]; 3],
    ddd: [[[f64; 3]; 3]; 3],
    /// and of w d_i d_j d_k d_l, for the algebraic residual (cylinder_algebraic)
    dddd: [[[[f64; 3]; 3]; 3]; 3],
    /// What of those no axis changes, found once: sum of w |d|^4; of w |d|^2 d_j d_k; of w |d|^2 d; of w |d|^2; and
    /// sum of w (d . a)^4 as a quartic in a, its 15 coefficients (QUARTIC's monomials)
    pp: f64,
    pz: [[f64; 3]; 3],
    norm_d: V3,
    trace: f64,
    quartic: [f64; 15],
}

/// The monomials a0^p a1^q a2^r of a quartic in a (p + q + r = 4), and each one's multinomial count.
const QUARTIC: [([usize; 3], f64); 15] = [
    ([4, 0, 0], 1.0),
    ([0, 4, 0], 1.0),
    ([0, 0, 4], 1.0),
    ([3, 1, 0], 4.0),
    ([3, 0, 1], 4.0),
    ([1, 3, 0], 4.0),
    ([0, 3, 1], 4.0),
    ([1, 0, 3], 4.0),
    ([0, 1, 3], 4.0),
    ([2, 2, 0], 6.0),
    ([2, 0, 2], 6.0),
    ([0, 2, 2], 6.0),
    ([2, 1, 1], 12.0),
    ([1, 2, 1], 12.0),
    ([1, 1, 2], 12.0),
];

fn cylinder_base(g: &Gather) -> CylinderBase {
    let pos = positional(g);
    let origin = g.pmean;
    let mut m = CylinderBase {
        w: 0.0,
        d: [0.0; 3],
        dd: [[0.0; 3]; 3],
        ddd: [[[0.0; 3]; 3]; 3],
        dddd: [[[[0.0; 3]; 3]; 3]; 3],
        pp: 0.0,
        pz: [[0.0; 3]; 3],
        norm_d: [0.0; 3],
        trace: 0.0,
        quartic: [0.0; 15],
    };
    for (q, &w) in g.watch.watched(pos.p.iter().zip(pos.w)) {
        let d = sub(*q, origin);
        m.w += w;
        for i in 0..3 {
            let wi = w * d[i];
            m.d[i] += wi;
            for j in 0..3 {
                let wij = wi * d[j];
                m.dd[i][j] += wij;
                for k in 0..3 {
                    let wijk = wij * d[k];
                    m.ddd[i][j][k] += wijk;
                    for l in 0..3 {
                        m.dddd[i][j][k][l] += wijk * d[l];
                    }
                }
            }
        }
    }
    for i in 0..3 {
        m.trace += m.dd[i][i];
        for j in 0..3 {
            m.pp += m.dddd[i][i][j][j];
            m.norm_d[j] += m.ddd[i][i][j];
            for k in 0..3 {
                m.pz[j][k] += m.dddd[i][i][j][k];
            }
        }
    }
    for (c, (e, n)) in m.quartic.iter_mut().zip(QUARTIC) {
        // the moment with e[0] indices 0, e[1] indices 1, e[2] indices 2
        let mut ix = [0usize; 4];
        let mut at = 0;
        for (axis, &times) in e.iter().enumerate() {
            for _ in 0..times {
                if let Some(slot) = ix.get_mut(at) {
                    *slot = axis;
                }
                at += 1;
            }
        }
        *c = n * m.dddd[ix[0]][ix[1]][ix[2]][ix[3]];
    }
    m
}

/// The normal equations of the circle fit across `axis` (its frame `xh`, `yh`): for the rows [2u, 2v, 1] against
/// u^2 + v^2 of every point, from the moments alone.
#[allow(clippy::needless_range_loop)] // the moments' indices, taken together
fn cylinder_equations(m: &CylinderBase, axis: V3, xh: V3, yh: V3) -> ([[f64; 3]; 3], [f64; 3]) {
    let quad = |a: V3, b: V3| (0..3).map(|i| (0..3).map(|j| a[i] * m.dd[i][j] * b[j]).sum::<f64>()).sum::<f64>();
    let cubic = |a: V3, b: V3, c: V3| {
        let mut s = 0.0;
        for i in 0..3 {
            for j in 0..3 {
                for k in 0..3 {
                    s += a[i] * b[j] * c[k] * m.ddd[i][j][k];
                }
            }
        }
        s
    };
    // sum of w |d|^2 d, and of w |d|^2 (cylinder_base)
    let (norm_d, trace) = (m.norm_d, m.trace);
    // sum of w s u (s = |d|^2 - z^2, u = d . xh), and likewise along yh
    let su = dot(norm_d, xh) - cubic(axis, axis, xh);
    let sv = dot(norm_d, yh) - cubic(axis, axis, yh);
    let s = trace - quad(axis, axis);
    let (du, dv) = (dot(m.d, xh), dot(m.d, yh));
    let (uv, uu, vv) = (quad(xh, yh), quad(xh, xh), quad(yh, yh));
    let a = [[4.0 * uu, 4.0 * uv, 2.0 * du], [4.0 * uv, 4.0 * vv, 2.0 * dv], [2.0 * du, 2.0 * dv, m.w]];
    (a, [2.0 * su, 2.0 * sv, s])
}

/// The algebraic residual of the circle fit across `axis`, from the moments alone: the weighted mean of
/// (u^2 + v^2 - 2 a u - 2 b v - c)^2 at the circle's least squares, Sum w s^2 less the solution against the right-hand
/// side (s = u^2 + v^2). The squared distance to the circle times about 4 R^2 for points near it: it ranks axes as the
/// fit's own residual does, without a pass over the points. None where the equations are singular.
#[allow(clippy::needless_range_loop)] // the moments' indices, taken together
fn cylinder_algebraic(m: &CylinderBase, axis: V3) -> Option<f64> {
    let (xh, yh) = tangent_frame(axis);
    let (a, b) = cylinder_equations(m, axis, xh, yh);
    let sol = solve3(a, b)?;
    // Sum w s^2, s = |d|^2 - z^2: Sum w |d|^4 - 2 Sum w |d|^2 z^2 + Sum w z^4, from what cylinder_base found once
    let mut pz = 0.0;
    for j in 0..3 {
        for k in 0..3 {
            pz += m.pz[j][k] * axis[j] * axis[k];
        }
    }
    let pow = |x: f64, e: usize| (0..e).fold(1.0, |p, _| p * x);
    let zz: f64 = m.quartic.iter().zip(QUARTIC).map(|(c, (e, _))| c * pow(axis[0], e[0]) * pow(axis[1], e[1]) * pow(axis[2], e[2])).sum();
    let ss = m.pp - 2.0 * pz + zz;
    let e = (ss - (sol[0] * b[0] + sol[1] * b[1] + sol[2] * b[2])).max(0.0) / m.w;
    e.is_finite().then_some(e)
}

fn fit_cylinder(g: &Gather, axis: V3) -> Option<Fit> {
    let pos = positional(g);
    let origin = g.pmean;
    let (xh, yh) = tangent_frame(axis);
    // a point's coordinates on the plane across the axis
    let across = |q: V3| {
        let d = sub(q, origin);
        let z = dot(d, axis);
        let r = sub(d, scale(axis, z));
        (dot(r, xh), dot(r, yh))
    };
    // the circle across the axis from the moments, found once for every axis tried
    let (a, b) = cylinder_equations(g.cylinder.get_or_init(|| cylinder_base(g)), axis, xh, yh);
    let sol = solve3(a, b)?;
    let r2 = sol[2] + sol[0] * sol[0] + sol[1] * sol[1];
    if !(r2 > 0.0) || !r2.is_finite() {
        return None;
    }
    let radius = r2.sqrt();
    let point = add(origin, add(scale(xh, sol[0]), scale(yh, sol[1])));
    let mut e = 0.0;
    for span in g.watch.spans(pos.n()) {
        for (q, &w) in pos.p[span.clone()].iter().zip(&pos.w[span]) {
            let (u, v) = across(*q);
            let d = ((u - sol[0]).powi(2) + (v - sol[1]).powi(2)).sqrt() - radius;
            e += w * d * d;
        }
    }
    // stopped: the sums may be short
    if g.watch.stopped() {
        return None;
    }
    Some(Fit::new(Surface::Cylinder { axis, point, radius }, (e / pos.wsum).sqrt()))
}

/// The point every facet's tangent plane passes through (least squares): a cone's apex.
fn cone_apex_from_planes(g: &Gather) -> Option<V3> {
    let mut a = [[0.0; 3]; 3];
    let mut b = [0.0; 3];
    for span in g.watch.spans(g.n) {
        for i in span {
            accumulate(&mut a, &mut b, g.nn[i], g.w[i], dot(g.nn[i], g.p[i]));
        }
    }
    solve3(a, b).filter(|x| finite3(*x))
}

const TRIM_FRACTION: f64 = 0.2;
const MAX_HALF: f64 = 1.5533; // 89 degrees

/// A cone's axis cost: the spread of the normals' angle to the axis (the variance of n . axis), without the 20%
/// furthest from its mean on 8 facets or more. It depends on the axis alone, so the axis search ranks a candidate
/// by it before fitting the cone (refine_axis).
#[allow(clippy::needless_range_loop)] // weights and values of parallel arrays, summed in order
fn axis_spread(g: &Gather, ax: V3) -> f64 {
    let along: Vec<f64> = g.watch.map(&g.nn, |&n| dot(n, ax));
    let (mut sd, mut sdd) = (0.0, 0.0);
    for span in g.watch.spans(g.n) {
        for i in span {
            let a = along[i];
            sd += g.w[i] * a;
            sdd += g.w[i] * a * a;
        }
    }
    let var_na = (sdd / g.wsum - (sd / g.wsum).powi(2)).max(0.0);
    if g.n < 8 || g.watch.stopped() {
        return var_na;
    }
    // the `keep` nearest the mean (ties in index order), summed in index order
    let mean = sd / g.wsum;
    let keep = 4usize.max((g.n as f64 * (1.0 - TRIM_FRACTION)).floor() as usize);
    let off = |i: usize| (along[i] - mean).abs();
    let mut offs: Vec<f64> = g.watch.map_indices(g.n, off);
    // stopped: offs may be short
    if offs.len() < keep {
        return var_na;
    }
    let last = *offs.select_nth_unstable_by(keep - 1, f64::total_cmp).1;
    let mut ties = keep - offs[..keep].iter().filter(|&&o| o < last).count();
    let (mut tw, mut ts, mut tss) = (0.0, 0.0, 0.0);
    for span in g.watch.spans(g.n) {
        for i in span {
            let o = off(i);
            if o > last || (o == last && ties == 0) {
                continue;
            }
            if o == last {
                ties -= 1;
            }
            let a = along[i];
            tw += g.w[i];
            ts += g.w[i] * a;
            tss += g.w[i] * a * a;
        }
    }
    if tw > 0.0 { (tss / tw - (ts / tw).powi(2)).max(0.0) } else { var_na }
}

/// What a cone fit needs of a region whatever the axis (Gather::cone): its centre, the point its facets' tangent
/// planes pass through and how nearly they do (x the extent), and its spread round the centre.
#[derive(Clone, Copy)]
struct ConeBase {
    origin: V3,
    plane_apex: Option<V3>,
    concur: f64,
    scl: f64,
}

fn cone_base(g: &Gather) -> ConeBase {
    let pos = positional(g);
    let origin = g.pmean;
    let plane_apex = cone_apex_from_planes(g);
    let mut concur = f64::INFINITY;
    if let Some(pa) = plane_apex {
        let (mut acc, mut accw, mut ext) = (0.0, 0.0, 0.0f64);
        for span in g.watch.spans(g.n) {
            for i in span {
                acc += g.w[i] * dot(g.nn[i], sub(pa, g.p[i])).abs();
                accw += g.w[i];
                ext = ext.max(norm(sub(g.p[i], origin)));
            }
        }
        if accw > 0.0 && ext > 0.0 {
            concur = (acc / accw) / ext;
        }
    }
    let s2: f64 = pos.watch.indices(pos.n()).map(|i| pos.w[i] * dot(sub(pos.p[i], origin), sub(pos.p[i], origin))).fold(0.0, |a, b| a + b);
    let s = (s2 / pos.wsum).sqrt();
    ConeBase { origin, plane_apex, concur, scl: if s > 0.0 { s } else { 1.0 } }
}

/// `spread`: axis_spread(g, axis), when the caller has it.
fn fit_cone(g: &Gather, axis: V3, spread: Option<f64>) -> Option<Fit> {
    let pos = positional(g);
    let ConeBase { origin, plane_apex, concur, scl } = *g.cone.get_or_init(|| cone_base(g));
    let mut s_abs = 0.0;
    for span in g.watch.spans(g.n) {
        for i in span {
            s_abs += g.w[i] * dot(g.nn[i], axis).abs();
        }
    }
    let mut angles = vec![(s_abs / g.wsum).clamp(0.0, 1.0).asin()];
    if let Some(pa) = plane_apex.filter(|_| pos.n() >= 3 && concur < 1e-4) {
        for sgn in [1.0, -1.0] {
            let (mut acc, mut accw) = (0.0, 0.0);
            for span in pos.watch.spans(pos.n()) {
                for i in span {
                    let d = sub(pos.p[i], pa);
                    let l = norm(d);
                    if !(l > 1e-14) {
                        continue;
                    }
                    let c = sgn * dot(d, axis) / l;
                    acc += pos.w[i] * c.clamp(-1.0, 1.0).acos();
                    accw += pos.w[i];
                }
            }
            if accw > 0.0 {
                let a = acc / accw;
                if a > 1e-4 && a < MAX_HALF {
                    angles.push(a);
                    break;
                }
            }
        }
    }
    let mut best: Option<(V3, V3, f64)> = None;
    let mut best_cost = f64::INFINITY;
    for &cand in &angles {
        if !(cand > 1e-4) || cand > MAX_HALF {
            continue;
        }
        let tan_a = cand.tan();
        let (ca, sa) = (cand.cos(), cand.sin());
        for sg in [1.0, -1.0] {
            let cnd = scale(axis, sg);
            let mut z0 = 0.0;
            for span in pos.watch.spans(pos.n()) {
                for i in span {
                    let (z, r) = axial(pos.p[i], origin, cnd);
                    z0 += pos.w[i] * (z - r / tan_a);
                }
            }
            z0 /= pos.wsum;
            let axial_apex = add(origin, scale(cnd, z0));
            for ap in plane_apex.into_iter().chain([axial_apex]) {
                let mut e = 0.0;
                for span in pos.watch.spans(pos.n()) {
                    for i in span {
                        let (z, r) = axial(pos.p[i], ap, cnd);
                        let d = r * ca - z * sa;
                        e += pos.w[i] * d * d;
                    }
                }
                if e < best_cost {
                    best_cost = e;
                    best = Some((cnd, ap, cand));
                }
            }
        }
    }
    let (ax, apex, half) = best?;
    if !finite3(apex) {
        return None;
    }
    let (ca, sa) = (half.cos(), half.sin());
    let e = best_cost;
    let mut en = 0.0;
    for span in g.watch.spans(g.n) {
        for i in span {
            let pp = sub(g.p[i], apex);
            let z = dot(pp, ax);
            let mut r = sub(pp, scale(ax, z));
            let rn = norm(r);
            if rn > 1e-12 {
                r = scale(r, 1.0 / rn);
            }
            let nrm = sub(scale(r, ca), scale(ax, sa));
            let c = dot(g.nn[i], nrm);
            en += g.w[i] * (1.0 - c * c).max(0.0);
        }
    }
    // the same for -axis
    let var_na = spread.unwrap_or_else(|| axis_spread(g, ax));
    let mut fit = Fit::new(Surface::Cone { axis: ax, apex, half_angle: half }, (e / g.wsum).sqrt());
    fit.score = (e / pos.wsum + scl * scl * (en / g.wsum)).sqrt();
    fit.axis_cost = var_na;
    Some(fit)
}

/// The centre of the circle the tube's spine (P - s N) runs round, in the plane across `axis`.
fn spine_centre(g: &Gather, s: f64, axis: V3, m: V3) -> Option<V3> {
    let e1 = perp(axis);
    let e2 = cross(axis, e1);
    let mut a = [[0.0; 3]; 3];
    let mut b = [0.0; 3];
    for span in g.watch.spans(g.n) {
        for i in span {
            let d = sub(sub(g.p[i], scale(g.nn[i], s)), m);
            let (u, v, w) = (dot(d, e1), dot(d, e2), g.w[i]);
            let row = [u, v, 1.0];
            let rhs = -(u * u + v * v);
            for r in 0..3 {
                for c in 0..3 {
                    a[r][c] += w * row[r] * row[c];
                }
                b[r] += w * row[r] * rhs;
            }
        }
    }
    let x = solve3(a, b).filter(|x| finite3(*x))?;
    let (cu, cv) = (-x[0] / 2.0, -x[1] / 2.0);
    Some(add(m, add(scale(e1, cu), scale(e2, cv))))
}

#[derive(Clone, Copy)]
struct Probe {
    planar: f64,
    axis: V3,
    centre: V3,
    r: f64,
    sgn: f64,
}

fn golden(lo: f64, hi: f64, tol: f64, iters: usize, f: &dyn Fn(f64) -> f64) -> f64 {
    let phi = 0.6180339887;
    let (mut a, mut b) = (lo, hi);
    let (mut c1, mut c2) = (b - phi * (b - a), a + phi * (b - a));
    let (mut f1, mut f2) = (f(c1), f(c2));
    let mut it = 0;
    while it < iters && b - a > tol {
        if f1 < f2 {
            b = c2;
            c2 = c1;
            f2 = f1;
            c1 = b - phi * (b - a);
            f1 = f(c1);
        } else {
            a = c1;
            c1 = c2;
            f1 = f2;
            c2 = a + phi * (b - a);
            f2 = f(c2);
        }
        it += 1;
    }
    0.5 * (a + b)
}

/// Torus: offset every facet inward by the tube radius r and the points land on a circle (planar); scan r for the
/// flattest offset cloud, then the major radius from the spine; several starts to refine.
#[allow(clippy::needless_range_loop)] // weights and values of parallel arrays, summed in order
fn search_torus(g: &Gather) -> Option<Search> {
    let pos = positional(g);
    let (_, ext) = centre_extent(g.watch, &g.p, &g.w, g.wsum);
    if !(ext > 0.0) {
        return None;
    }
    // the facets offset by s r along their normals, q = p - s r n: their mean and covariance are p's less s r n's, the
    // covariance quadratic in s r (Cpp - s r (Cpn + Cnp) + r^2 Cnn), so every r is probed from these moments, found once
    let (mp, mn) = (wmean(g.watch, &g.p, &g.w, g.wsum), wmean(g.watch, &g.nn, &g.w, g.wsum));
    let (cpp, cnn) = (wcov(g.watch, &g.p, &g.w, g.wsum, mp), wcov(g.watch, &g.nn, &g.w, g.wsum, mn));
    let mut cpn = [[0.0; 3]; 3];
    for span in g.watch.spans(g.n) {
        for i in span {
            let (dp, dn) = (sub(g.p[i], mp), sub(g.nn[i], mn));
            for a in 0..3 {
                for b in 0..3 {
                    cpn[a][b] += g.w[i] * dp[a] * dn[b];
                }
            }
        }
    }
    let cpn = cpn.map(|row| row.map(|v| v / g.wsum));
    const PAIRS: [(usize, usize); 6] = [(0, 0), (0, 1), (0, 2), (1, 1), (1, 2), (2, 2)];
    let cov = |r: f64, sgn: f64| {
        let sr = sgn * r;
        let mut c = [0.0; 6];
        for (k, &(a, b)) in PAIRS.iter().enumerate() {
            c[k] = cpp[k] - sr * (cpn[a][b] + cpn[b][a]) + r * r * cnn[k];
        }
        c
    };
    // a probe in full (its plane's axis too); `flat` its flatness alone, for the scan and the search
    let probe = |r: f64, sgn: f64| -> Probe {
        let (values, vectors) = eigen3(cov(r, sgn));
        Probe { planar: values[0].max(0.0).sqrt(), axis: vectors[0], centre: sub(mp, scale(mn, sgn * r)), r, sgn }
    };
    let flat = |r: f64, sgn: f64| least_eigenvalue(cov(r, sgn)).max(0.0).sqrt();
    let hint = g.kmajor.filter(|k| *k > 1e-12).map(|k| 1.0 / k);
    let mut best: Option<Probe> = None;
    let mut minima: Vec<Probe> = Vec::new();
    for sgn in [1.0, -1.0] {
        // round the curvature's tube radius; one no region of this extent could show (most of the facets flat, beside a
        // narrow tube) says nothing of it: every radius scanned, as without one
        let (lo, hi) = match hint.map(|h| ((0.02 * ext).max(0.5 * h), (4.0 * ext).min(2.0 * h))) {
            Some((lo, hi)) if hi > lo => (lo, hi),
            _ => (0.02 * ext, 2.0 * ext),
        };
        let steps = 48;
        // the scan by flatness alone, each probe in full only where kept (its least, its local minima)
        let mut scan: Vec<(f64, f64)> = Vec::with_capacity(steps + 1);
        let mut bi: Option<(f64, f64)> = None;
        for i in 0..=steps {
            let r = lo + (hi - lo) * (i as f64 / steps as f64);
            let pr = (r, flat(r, sgn));
            if bi.is_none_or(|b| pr.1 < b.1) {
                bi = Some(pr);
            }
            scan.push(pr);
        }
        for i in 1..steps {
            if scan[i].1 <= scan[i - 1].1 && scan[i].1 <= scan[i + 1].1 {
                minima.push(probe(scan[i].0, sgn));
            }
        }
        let Some((bi_r, _)) = bi else { continue };
        let span = (hi - lo) / steps as f64;
        let r = golden(lo.max(bi_r - span), hi.min(bi_r + span), 1e-9 * ext, 40, &|x| flat(x, sgn));
        let pr = probe(r, sgn);
        if best.is_none_or(|b| pr.planar < b.planar) {
            best = Some(pr);
        }
    }
    let best = best?;
    if !(best.r > 0.0) {
        return None;
    }
    let ax = normalize(best.axis);
    let c0 = spine_centre(g, best.sgn * best.r, ax, best.centre).unwrap_or(best.centre);
    let np = pos.n();
    let mut rho = vec![0.0; np];
    let mut zz = vec![0.0; np];
    let mut w_all = 0.0;
    for span in pos.watch.spans(np) {
        for i in span {
            let d = sub(pos.p[i], c0);
            let z = dot(d, ax);
            rho[i] = norm(sub(d, scale(ax, z)));
            zz[i] = z;
            w_all += pos.w[i];
        }
    }
    let tube = |rr: f64, i: usize| ((rho[i] - rr).powi(2) + zz[i] * zz[i]).sqrt();
    let spread = |rr: f64| {
        let (mut sd, mut sdd) = (0.0, 0.0);
        for span in pos.watch.spans(np) {
            for i in span {
                let d = tube(rr, i);
                sd += pos.w[i] * d;
                sdd += pos.w[i] * d * d;
            }
        }
        let mean = sd / w_all;
        (mean, (sdd / w_all - mean * mean).max(0.0))
    };
    let misfit = |rr: f64, rfix: f64| {
        let mut e = 0.0;
        for span in pos.watch.spans(np) {
            for i in span {
                let d = tube(rr, i) - rfix;
                e += pos.w[i] * d * d;
            }
        }
        e / w_all
    };
    let mut r0 = 0.0;
    for span in pos.watch.spans(np) {
        for i in span {
            r0 += pos.w[i] * rho[i];
        }
    }
    r0 /= w_all;
    let mut candidates: Vec<(f64, f64)> = Vec::new();
    {
        let big_r = golden((r0 - 2.0 * best.r).max(1e-12), r0 + 2.0 * best.r, 1e-12 * ext, 60, &|x| spread(x).1);
        candidates.push((big_r, spread(big_r).0));
    }
    if let Some(h) = hint {
        let big_r = golden((r0 - 2.0 * h).max(1e-12), r0 + 2.0 * h, 1e-12 * ext, 60, &|x| misfit(x, h));
        candidates.push((big_r, h));
    }
    let mut chosen: Option<(f64, f64)> = None;
    let mut best_e = f64::INFINITY;
    for &(big_r, r) in &candidates {
        if !(big_r > 0.0) || !(r > 0.0) || !big_r.is_finite() || !r.is_finite() || r >= big_r {
            continue;
        }
        let e = misfit(big_r, r);
        if e < best_e {
            best_e = e;
            chosen = Some((big_r, r));
        }
    }
    let fit = chosen.map(|(big_r, r)| {
        let (mut e, mut ws) = (0.0, 0.0);
        for span in pos.watch.spans(np) {
            for i in span {
                let d = tube(big_r, i) - r;
                e += pos.w[i] * d * d;
                ws += pos.w[i];
            }
        }
        Fit::new(Surface::Torus { axis: ax, center: c0, major: big_r, minor: r }, (e / ws).sqrt())
    });
    // more starts: the other flat offsets, the curvature's tube radius, the candidates above
    let mut starts: Vec<Fit> = Vec::new();
    minima.sort_by(|a, b| cmp_f64(a.planar, b.planar));
    let mut tube_starts: Vec<Probe> = minima.into_iter().take(4).collect();
    if let Some(h) = hint {
        for sgn in [1.0, -1.0] {
            tube_starts.push(probe(h, sgn));
        }
    }
    for m in tube_starts {
        let axm = normalize(m.axis);
        let cm = spine_centre(g, m.sgn * m.r, axm, m.centre).unwrap_or(m.centre);
        let mut rm = 0.0;
        for span in g.watch.spans(g.n) {
            for i in span {
                let d = sub(sub(g.p[i], scale(g.nn[i], m.sgn * m.r)), cm);
                let z = dot(d, axm);
                rm += g.w[i] * (dot(d, d) - z * z).max(0.0).sqrt();
            }
        }
        rm /= g.wsum;
        if rm > 0.0 && rm.is_finite() {
            starts.push(Fit::start(Surface::Torus { axis: axm, center: cm, major: rm, minor: m.r }));
        }
    }
    for &(big_r, r) in &candidates {
        if big_r > 0.0 && r > 0.0 && big_r.is_finite() && r.is_finite() {
            starts.push(Fit::start(Surface::Torus { axis: ax, center: c0, major: big_r, minor: r }));
        }
    }
    Some(Search { best: fit, starts: fit.into_iter().chain(starts).collect(), dedupe: false })
}

fn fit_sphere(g: &Gather) -> Option<Fit> {
    // the point nearest every facet's normal line, then (better on vertices) an algebraic sphere through them
    let mut a = [[0.0; 3]; 3];
    let mut b = [0.0; 3];
    for span in g.watch.spans(g.n) {
        for i in span {
            let w = g.w[i];
            let n = g.nn[i];
            let pm = [
                [1.0 - n[0] * n[0], -n[0] * n[1], -n[0] * n[2]],
                [-n[1] * n[0], 1.0 - n[1] * n[1], -n[1] * n[2]],
                [-n[2] * n[0], -n[2] * n[1], 1.0 - n[2] * n[2]],
            ];
            for r in 0..3 {
                for c in 0..3 {
                    a[r][c] += w * pm[r][c];
                    b[r] += w * pm[r][c] * g.p[i][c];
                }
            }
        }
    }
    let mut centre = solve3(a, b)?;
    let pos = positional(g);
    if pos.n() >= 4 {
        let mut m = [[0.0; 4]; 4];
        let mut rhs = [0.0; 4];
        for span in pos.watch.spans(pos.n()) {
            for i in span {
                let q = pos.p[i];
                accumulate(&mut m, &mut rhs, [2.0 * q[0], 2.0 * q[1], 2.0 * q[2], 1.0], pos.w[i], dot(q, q));
            }
        }
        if let Some(sol) = solve_scaled::<4>(m, rhs) {
            let r2 = sol[3] + sol[0] * sol[0] + sol[1] * sol[1] + sol[2] * sol[2];
            if r2 > 0.0 && r2.is_finite() {
                centre = [sol[0], sol[1], sol[2]];
            }
        }
    }
    let (mut radius, mut rw) = (0.0, 0.0);
    for span in pos.watch.spans(pos.n()) {
        for i in span {
            radius += pos.w[i] * norm(sub(pos.p[i], centre));
            rw += pos.w[i];
        }
    }
    radius = if rw > 0.0 { radius / rw } else { 0.0 };
    if !(radius > 1e-9) || !radius.is_finite() {
        return None;
    }
    let (mut e, mut ew) = (0.0, 0.0);
    for span in pos.watch.spans(pos.n()) {
        for i in span {
            let d = norm(sub(pos.p[i], centre)) - radius;
            e += pos.w[i] * d * d;
            ew += pos.w[i];
        }
    }
    Some(Fit::new(Surface::Sphere { center: centre, radius }, (e / ew.max(1e-30)).sqrt()))
}

// ── refinement ───────────────────────────────────────────────────────────────

/// A step gaining no more than this share of the cost is the last. Most fits asked for are of a kind their facets are not
/// of, and creep towards a residual that is refused all the same; on a true surface each step gains far more than this
/// until the residual is the mesh's rounding.
const LEAST_GAIN: f64 = 1e-4;

/// Levenberg-Marquardt for K parameters on `m` residuals `resid(x, out)`, `slopes(x, rows)` giving each one's derivatives by
/// them, in one pass over the points where differences would take one for each parameter; `f` the residuals at `x0`. Each sum runs over the
/// residuals in order, as it would with K a variable: the result does not depend on how the loops are compiled. They
/// are counted to `watch` (watch.rs): stopped, it returns None.
#[allow(clippy::needless_range_loop)] // rows and columns of one matrix, indexed together
fn lm<const K: usize>(
    watch: &Watch,
    x0: &[f64; K],
    mut f: Vec<f64>,
    resid: &impl Fn(&[f64; K], &mut [f64]),
    slopes: &impl Fn(&[f64; K], &mut [[f64; K]]),
    max_iter: usize,
) -> Option<([f64; K], f64)> {
    let (mut x, m) = (*x0, f.len());
    // in order, a span at a time (each a plain loop: no check per residual)
    let sum_sq = |v: &[f64]| {
        let mut s = 0.0;
        for span in watch.spans(v.len()) {
            for a in &v[span] {
                s += a * a;
            }
        }
        s
    };
    let mut cost = sum_sq(&f);
    if !cost.is_finite() {
        return None;
    }
    // the Jacobian, a row of K derivatives per residual
    let mut jac = vec![[0.0; K]; m];
    let mut fnew = vec![0.0; m];
    let mut lam = 1e-3;
    let mut it = 0;
    while it < max_iter && cost > 0.0 && !watch.stopped() {
        it += 1;
        slopes(&x, &mut jac);
        let mut a = [[0.0; K]; K];
        let mut g = [0.0; K];
        for span in watch.spans(m) {
            for (row, &fi) in jac[span.clone()].iter().zip(&f[span]) {
                for p in 0..K {
                    let ja = row[p];
                    g[p] += ja * fi;
                    for q in p..K {
                        a[p][q] += ja * row[q];
                    }
                }
            }
        }
        let mut dmax = 0.0f64;
        for p in 0..K {
            for q in 0..p {
                a[p][q] = a[q][p];
            }
            dmax = dmax.max(a[p][p]);
        }
        if !(dmax > 0.0) {
            break;
        }
        let mut accepted = 0; // 0 no, 1 yes, 2 converged
        while lam < 1e10 {
            let mut mm = a;
            for p in 0..K {
                mm[p][p] += lam * a[p][p].max(1e-12 * dmax);
            }
            if let Some(dx) = solve_small(mm, g.map(|v| -v)) {
                let mut xn = x;
                for p in 0..K {
                    xn[p] += dx[p];
                }
                resid(&xn, &mut fnew);
                let cn = sum_sq(&fnew);
                if cn < cost {
                    let gain = cost - cn;
                    x = xn;
                    std::mem::swap(&mut f, &mut fnew);
                    cost = cn;
                    lam = (lam * 0.3).max(1e-12);
                    accepted = if gain > LEAST_GAIN * cost { 1 } else { 2 };
                    break;
                }
            }
            lam *= 10.0;
        }
        if accepted != 1 {
            break;
        }
    }
    (!watch.stopped()).then_some((x, cost))
}

/// geom::solve_n on the stack, for K unknowns: `m` the matrix, `b` the right-hand side.
#[inline(always)]
#[allow(clippy::needless_range_loop)] // rows and columns of one matrix, indexed together
fn solve_small<const K: usize>(mut m: [[f64; K]; K], mut b: [f64; K]) -> Option<[f64; K]> {
    for c in 0..K {
        let p = (c..K).fold(c, |p, r| if m[r][c].abs() > m[p][c].abs() { r } else { p });
        if !(m[p][c].abs() > 1e-300) {
            return None;
        }
        m.swap(c, p);
        b.swap(c, p);
        let (top, under) = (m[c], b[c]);
        for r in (c + 1)..K {
            let f = m[r][c] / top[c];
            for j in 0..K {
                m[r][j] -= f * top[j];
            }
            b[r] -= f * under;
        }
    }
    let mut x = [0.0; K];
    for i in (0..K).rev() {
        let mut s = b[i];
        for j in (i + 1)..K {
            s -= m[i][j] * x[j];
        }
        x[i] = s / m[i][i];
    }
    x.iter().all(|v| v.is_finite()).then_some(x)
}

fn tangent_frame(axis: V3) -> (V3, V3) {
    let t1 = perp(axis);
    (t1, normalize(cross(axis, t1)))
}

/// The weighted centre of points and the farthest of them from it (0 when they all lie there).
fn centre_extent(watch: &Watch, p: &[V3], w: &[f64], wsum: f64) -> (V3, f64) {
    let c = wmean(watch, p, w, wsum);
    let mut ext = 0.0f64;
    for q in watch.watched(p) {
        ext = ext.max(norm(sub(*q, c)));
    }
    (c, ext)
}

/// The vertices' centre and extent, 1 for none.
fn extent_of(pos: &Pos) -> (V3, f64) {
    let (c, ext) = centre_extent(pos.watch, pos.p, pos.w, pos.wsum);
    (c, if ext > 0.0 { ext } else { 1.0 })
}

/// A residual this small (x the extent) is the surface itself: refinement stops looking.
const EXACT_REL: f64 = 1e-6;

struct Robust<const K: usize> {
    x: [f64; K],
    rms: f64,
    d: Vec<f64>,
    d0: Vec<f64>,
}

/// Iteratively re-weighted (Cauchy) LM: points far off the fit in units of the robust scale count less.
fn robust_fit<const K: usize>(pos: &Pos, sample: &Sample, x0: [f64; K], shape: &impl Primitive<K>) -> Option<Robust<K>> {
    let n = pos.n();
    let watch = pos.watch;
    let (wn, ext, soa) = (&sample.wn, sample.ext, &sample.soa);
    let dist = |x: &[f64; K], out: &mut [f64]| each(watch, soa, out, shape.off(x));
    let mut d = vec![0.0; n];
    let floor = 1e-12 * ext;
    let scale_of = |d: &[f64]| mad_of(watch, d).max(floor);
    dist(&x0, &mut d);
    // stopped: wn may be short
    if watch.stopped() || !watch.watched(&d).all(|v| v.is_finite()) {
        return None;
    }
    let d0 = d.clone();
    let mut x = x0;
    let mut sigma = scale_of(&d);
    for _ in 0..8 {
        let sw: Vec<f64> = watch.map_indices(n, |i| (wn[i] / (1.0 + (d[i] / sigma).powi(2))).sqrt());
        // stopped: sw may be short
        if watch.stopped() {
            return None;
        }
        let resid = |xx: &[f64; K], o: &mut [f64]| {
            dist(xx, o);
            for span in watch.spans(n) {
                for (v, &w) in o[span.clone()].iter_mut().zip(&sw[span]) {
                    *v *= w;
                }
            }
        };
        let slopes = |xx: &[f64; K], rows: &mut [[f64; K]]| {
            each(watch, soa, rows, shape.slopes(xx));
            for span in watch.spans(n) {
                for (row, &w) in rows[span.clone()].iter_mut().zip(&sw[span]) {
                    for v in row {
                        *v *= w;
                    }
                }
            }
        };
        // the residuals at x: its distances, known, weighted
        let f = watch.map_indices(n, |i| d[i] * sw[i]);
        if watch.stopped() {
            return None;
        }
        let Some((xn, _)) = lm(watch, &x, f, &resid, &slopes, 100) else {
            break;
        };
        x = xn;
        dist(&x, &mut d);
        let next = scale_of(&d);
        let settled = (next - sigma).abs() <= 0.01 * sigma;
        sigma = next;
        if settled {
            break;
        }
    }
    let mut e = 0.0;
    for span in watch.spans(n) {
        for i in span {
            e += wn[i] * d[i] * d[i];
        }
    }
    (!watch.stopped()).then_some(Robust { x, rms: e.sqrt(), d, d0 })
}

/// What refining any start on a region's vertices needs of them alone, made once for all its starts: their centre and
/// extent (extent_of), their coordinates as three arrays, and their weights over the weights' sum.
struct Sample {
    c: V3,
    ext: f64,
    soa: Soa,
    wn: Vec<f64>,
}

impl Sample {
    fn of(pos: &Pos) -> Sample {
        let (c, ext) = extent_of(pos);
        Sample { c, ext, soa: Soa::of(pos.watch, pos.p), wn: pos.watch.map(pos.w, |w| w / pos.wsum) }
    }
}

/// Points as three coordinate arrays, for loops over them the compiler can vectorize.
struct Soa {
    x: Vec<f64>,
    y: Vec<f64>,
    z: Vec<f64>,
}

impl Soa {
    fn of(watch: &Watch, p: &[V3]) -> Soa {
        Soa { x: watch.map(p, |q| q[0]), y: watch.map(p, |q| q[1]), z: watch.map(p, |q| q[2]) }
    }
}

/// `out[i] = f(point i)`, over the points in order, in spans of the watch's (each span's loop vectorized).
#[inline(always)]
fn each<T>(watch: &Watch, soa: &Soa, out: &mut [T], f: impl Fn(V3) -> T) {
    let n = out.len().min(soa.x.len()).min(soa.y.len()).min(soa.z.len());
    for span in watch.spans(n) {
        let (xs, ys, zs) = (&soa.x[span.clone()], &soa.y[span.clone()], &soa.z[span.clone()]);
        for (((o, &x), &y), &z) in out[span].iter_mut().zip(xs).zip(ys).zip(zs) {
            *o = f([x, y, z]);
        }
    }
}

/// What a kind's search finds in a region, to be refined.
struct Search {
    /// The best as the search left it: the fit where refining finds none.
    best: Option<Fit>,
    starts: Vec<Fit>,
    /// Of the starts along one axis (a plane's: its normal) only the best-looking is refined.
    dedupe: bool,
}

/// A kind of surface, all the fitter needs to know of it: how its starts are found, and its surfaces round a start as K
/// parameters (lengths over the extent, so all are of one size), with how far off one a point lies and that distance's
/// derivatives by the parameters. What is done with them is the same for every kind (fit_as).
trait Primitive<const K: usize>: Sized {
    /// The kind's starts in a region; None: its points do not determine one.
    fn search(g: &Gather) -> Option<Search>;
    /// The surfaces round `start`, and its parameters among them; None when it is of another kind.
    fn round(start: &Surface, sample: &Sample) -> Option<(Self, [f64; K])>;
    /// The surface of parameters `x`, told by its point level with `c` where any of it would do; None: not a valid one.
    fn surface(&self, x: &[f64; K], c: V3) -> Option<Surface>;
    fn off(&self, x: &[f64; K]) -> impl Fn(V3) -> f64;
    fn slopes(&self, x: &[f64; K]) -> impl Fn(V3) -> [f64; K];
}

/// The start's frame: a point on its axis (a plane's: on it), its axis and two directions across it, and the extent.
struct Frame {
    c0: V3,
    ax0: V3,
    t1: V3,
    t2: V3,
    ext: f64,
}

impl Frame {
    /// The frame of a start round an axis: at the axis's point level with the vertices' centre.
    fn level(p: V3, axis: V3, sample: &Sample) -> Frame {
        let a = normalize(axis);
        Frame::new(add(p, scale(a, dot(sub(sample.c, p), a))), axis, sample.ext)
    }

    fn new(c0: V3, axis: V3, ext: f64) -> Frame {
        let ax0 = normalize(axis);
        let (t1, t2) = tangent_frame(ax0);
        Frame { c0, ax0, t1, t2, ext }
    }

    /// The point moved across the axis and along it.
    fn point(&self, u: f64, v: f64, w: f64) -> V3 {
        add(self.c0, scale(add(add(scale(self.t1, u), scale(self.t2, v)), scale(self.ax0, w)), self.ext))
    }

    /// The axis tilted.
    fn axis(&self, u: f64, v: f64) -> V3 {
        normalize(add(self.ax0, add(scale(self.t1, u), scale(self.t2, v))))
    }

    /// The tilted axis and its derivatives by the two tilts, across it.
    fn tilted(&self, u: f64, v: f64) -> (V3, V3, V3) {
        let long = add(self.ax0, add(scale(self.t1, u), scale(self.t2, v)));
        let (a, over) = (normalize(long), 1.0 / norm(long));
        let across = |t: V3| scale(sub(t, scale(a, dot(a, t))), over);
        (a, across(self.t1), across(self.t2))
    }
}

/// `d` from a point of axis `a`: how high along it, how far from it, and the direction it is off it (0 on the axis).
#[inline(always)]
fn round_axis(d: V3, a: V3) -> (f64, f64, V3) {
    let z = dot(d, a);
    let rho = (dot(d, d) - z * z).max(0.0).sqrt();
    let over = if rho > 0.0 { 1.0 / rho } else { 0.0 };
    (z, rho, scale(sub(d, scale(a, z)), over))
}

/// The tilts (2), the offset along the normal.
struct PlaneShape(Frame);

impl Primitive<3> for PlaneShape {
    /// The least-squares plane, and the normals of a few spread facets.
    fn search(g: &Gather) -> Option<Search> {
        let base = fit_plane(g);
        let mut starts = vec![base];
        starts.extend(plane_starts(g, 8));
        Some(Search { best: Some(base), starts, dedupe: true })
    }

    fn round(start: &Surface, sample: &Sample) -> Option<(Self, [f64; 3])> {
        let Surface::Plane { origin, normal } = *start else { return None };
        Some((PlaneShape(Frame::new(origin, normal, sample.ext)), [0.0; 3]))
    }

    fn surface(&self, x: &[f64; 3], c: V3) -> Option<Surface> {
        let (normal, o) = (self.0.axis(x[0], x[1]), self.0.point(0.0, 0.0, x[2]));
        let h = dot(sub(c, o), normal);
        finite3(normal).then(|| Surface::Plane { origin: sub(c, scale(normal, h)), normal })
    }

    fn off(&self, x: &[f64; 3]) -> impl Fn(V3) -> f64 {
        let (n, o) = (self.0.axis(x[0], x[1]), self.0.point(0.0, 0.0, x[2]));
        move |q| dot(sub(q, o), n)
    }

    fn slopes(&self, x: &[f64; 3]) -> impl Fn(V3) -> [f64; 3] {
        let (n, n1, n2) = self.0.tilted(x[0], x[1]);
        let (o, along) = (self.0.point(0.0, 0.0, x[2]), -self.0.ext * dot(self.0.ax0, n));
        move |q| {
            let d = sub(q, o);
            [dot(d, n1), dot(d, n2), along]
        }
    }
}

/// The axis moved across (2) and tilted (2), the radius.
struct CylinderShape(Frame);

impl Primitive<5> for CylinderShape {
    fn search(g: &Gather) -> Option<Search> {
        search_axes(g, Kind::Cylinder)
    }

    fn round(start: &Surface, sample: &Sample) -> Option<(Self, [f64; 5])> {
        let Surface::Cylinder { axis, point, radius } = *start else { return None };
        Some((CylinderShape(Frame::level(point, axis, sample)), [0.0, 0.0, 0.0, 0.0, radius / sample.ext]))
    }

    fn surface(&self, x: &[f64; 5], _: V3) -> Option<Surface> {
        let (point, axis, radius) = (self.0.point(x[0], x[1], 0.0), self.0.axis(x[2], x[3]), x[4] * self.0.ext);
        (radius > 0.0 && finite3(point)).then_some(Surface::Cylinder { axis, point, radius })
    }

    fn off(&self, x: &[f64; 5]) -> impl Fn(V3) -> f64 {
        let (p, a, r) = (self.0.point(x[0], x[1], 0.0), self.0.axis(x[2], x[3]), x[4] * self.0.ext);
        move |q| {
            let d = sub(q, p);
            let z = dot(d, a);
            (dot(d, d) - z * z).max(0.0).sqrt() - r
        }
    }

    fn slopes(&self, x: &[f64; 5]) -> impl Fn(V3) -> [f64; 5] {
        let (p, (a, a1, a2)) = (self.0.point(x[0], x[1], 0.0), self.0.tilted(x[2], x[3]));
        let (m1, m2, ext) = (scale(self.0.t1, self.0.ext), scale(self.0.t2, self.0.ext), self.0.ext);
        move |q| {
            let (z, _, u) = round_axis(sub(q, p), a);
            [-dot(u, m1), -dot(u, m2), -z * dot(u, a1), -z * dot(u, a2), -ext]
        }
    }
}

/// The axis moved across (2) and tilted (2), the radius level with the frame's point, the half angle. Not the apex: of a
/// cone nearly a cylinder it lies far off, and moves far for a small change.
struct ConeShape(Frame);

impl Primitive<6> for ConeShape {
    fn search(g: &Gather) -> Option<Search> {
        search_axes(g, Kind::Cone)
    }

    fn round(start: &Surface, sample: &Sample) -> Option<(Self, [f64; 6])> {
        let Surface::Cone { axis, apex, half_angle } = *start else { return None };
        let r0 = dot(sub(sample.c, apex), normalize(axis)) * half_angle.tan() / sample.ext;
        Some((ConeShape(Frame::level(apex, axis, sample)), [0.0, 0.0, 0.0, 0.0, r0, half_angle]))
    }

    fn surface(&self, x: &[f64; 6], _: V3) -> Option<Surface> {
        let (p, mut axis, mut half_angle) = (self.0.point(x[0], x[1], 0.0), self.0.axis(x[2], x[3]), x[5]);
        if half_angle < 0.0 {
            half_angle = -half_angle;
            axis = neg(axis);
        }
        let apex = sub(p, scale(axis, x[4] * self.0.ext / half_angle.tan()));
        (half_angle > 1e-4 && half_angle < MAX_HALF && finite3(apex)).then_some(Surface::Cone { axis, apex, half_angle })
    }

    fn off(&self, x: &[f64; 6]) -> impl Fn(V3) -> f64 {
        let (p, a, r0) = (self.0.point(x[0], x[1], 0.0), self.0.axis(x[2], x[3]), x[4] * self.0.ext);
        let (ca, ta) = (x[5].cos(), x[5].tan());
        move |q| {
            let d = sub(q, p);
            let z = dot(d, a);
            let rho = (dot(d, d) - z * z).max(0.0).sqrt();
            (rho - r0 - z * ta) * ca
        }
    }

    fn slopes(&self, x: &[f64; 6]) -> impl Fn(V3) -> [f64; 6] {
        let (p, (a, a1, a2), r0) = (self.0.point(x[0], x[1], 0.0), self.0.tilted(x[2], x[3]), x[4] * self.0.ext);
        let (m1, m2, ext) = (scale(self.0.t1, self.0.ext), scale(self.0.t2, self.0.ext), self.0.ext);
        let (sa, ca) = x[5].sin_cos();
        // the height a move across takes off, the axis tilted from the frame's
        let (z1, z2) = (dot(a, m1), dot(a, m2));
        move |q| {
            let (z, rho, u) = round_axis(sub(q, p), a);
            let tilt = -(z * ca + rho * sa);
            [sa * z1 - ca * dot(u, m1), sa * z2 - ca * dot(u, m2), tilt * dot(u, a1), tilt * dot(u, a2), -ca * ext, (r0 - rho) * sa - z * ca]
        }
    }
}

/// The centre moved (3), the radius.
struct SphereShape(Frame);

impl Primitive<4> for SphereShape {
    fn search(g: &Gather) -> Option<Search> {
        fit_sphere(g).map(|base| Search { best: Some(base), starts: vec![base], dedupe: false })
    }

    fn round(start: &Surface, sample: &Sample) -> Option<(Self, [f64; 4])> {
        let Surface::Sphere { center, radius } = *start else { return None };
        // any frame: x, y and z
        let frame = Frame { c0: center, ax0: [0.0, 0.0, 1.0], t1: [1.0, 0.0, 0.0], t2: [0.0, 1.0, 0.0], ext: sample.ext };
        Some((SphereShape(frame), [0.0, 0.0, 0.0, radius / sample.ext]))
    }

    fn surface(&self, x: &[f64; 4], _: V3) -> Option<Surface> {
        let (center, radius) = (self.0.point(x[0], x[1], x[2]), x[3] * self.0.ext);
        (radius > 0.0 && finite3(center)).then_some(Surface::Sphere { center, radius })
    }

    fn off(&self, x: &[f64; 4]) -> impl Fn(V3) -> f64 {
        let (c, r) = (self.0.point(x[0], x[1], x[2]), x[3] * self.0.ext);
        move |q| norm(sub(q, c)) - r
    }

    fn slopes(&self, x: &[f64; 4]) -> impl Fn(V3) -> [f64; 4] {
        let (c, ext) = (self.0.point(x[0], x[1], x[2]), self.0.ext);
        let (t1, t2, t3) = (self.0.t1, self.0.t2, self.0.ax0);
        move |q| {
            let d = sub(q, c);
            let l = norm(d);
            let over = if l > 0.0 { -ext / l } else { 0.0 };
            [over * dot(d, t1), over * dot(d, t2), over * dot(d, t3), -ext]
        }
    }
}

/// The centre moved (3), the axis tilted (2), the ring's radius, the tube's.
struct TorusShape(Frame);

impl Primitive<7> for TorusShape {
    fn search(g: &Gather) -> Option<Search> {
        search_torus(g)
    }

    fn round(start: &Surface, sample: &Sample) -> Option<(Self, [f64; 7])> {
        let Surface::Torus { axis, center, major, minor } = *start else { return None };
        let ext = sample.ext;
        Some((TorusShape(Frame::new(center, axis, ext)), [0.0, 0.0, 0.0, 0.0, 0.0, major / ext, minor / ext]))
    }

    fn surface(&self, x: &[f64; 7], _: V3) -> Option<Surface> {
        let (center, axis) = (self.0.point(x[0], x[1], x[2]), self.0.axis(x[3], x[4]));
        let (major, minor) = (x[5] * self.0.ext, x[6] * self.0.ext);
        (major > 0.0 && minor > 0.0 && finite3(center)).then_some(Surface::Torus { axis, center, major, minor })
    }

    fn off(&self, x: &[f64; 7]) -> impl Fn(V3) -> f64 {
        let (c, a, ext) = (self.0.point(x[0], x[1], x[2]), self.0.axis(x[3], x[4]), self.0.ext);
        let (ring, tube) = (x[5] * ext, x[6] * ext);
        move |q| {
            let d = sub(q, c);
            let z = dot(d, a);
            let rho = (dot(d, d) - z * z).max(0.0).sqrt();
            ((rho - ring).powi(2) + z * z).sqrt() - tube
        }
    }

    fn slopes(&self, x: &[f64; 7]) -> impl Fn(V3) -> [f64; 7] {
        let (c, (a, a1, a2), ext) = (self.0.point(x[0], x[1], x[2]), self.0.tilted(x[3], x[4]), self.0.ext);
        let (t1, t2, t3, ring) = (self.0.t1, self.0.t2, self.0.ax0, x[5] * ext);
        move |q| {
            let (z, rho, u) = round_axis(sub(q, c), a);
            let h = ((rho - ring).powi(2) + z * z).sqrt();
            let over = if h > 0.0 { 1.0 / h } else { 0.0 };
            // the direction from the tube's middle circle to the point: so much out from the axis, so much along it
            let (out, up) = ((rho - ring) * over, z * over);
            let w = scale(add(scale(u, out), scale(a, up)), -ext);
            // out x (-z) + up x rho: the two a tilt turns into each other
            let tilt = up * rho - out * z;
            [dot(w, t1), dot(w, t2), dot(w, t3), tilt * dot(u, a1), tilt * dot(u, a2), -ext * out, -ext]
        }
    }
}

/// A start refined: the vertices' residuals off it and off the surface found, and that surface's fit (None when it is
/// not a valid one).
struct Refined {
    d0: Vec<f64>,
    d: Vec<f64>,
    fit: Option<Fit>,
}

/// Refine `start`, of kind `P`.
fn refine<const K: usize, P: Primitive<K>>(pos: &Pos, sample: &Sample, start: &Surface) -> Option<Refined> {
    let (shape, x0) = P::round(start, sample)?;
    let t = robust_fit(pos, sample, x0, &shape)?;
    let fit = shape.surface(&t.x, sample.c).filter(|_| t.rms.is_finite()).map(|s| Fit::new(s, t.rms));
    Some(Refined { d0: t.d0, d: t.d, fit })
}

/// Starts for a plane: the normals of a few spread facets, besides the least-squares plane.
fn plane_starts(g: &Gather, k: usize) -> Vec<Fit> {
    let mean_n = wmean(g.watch, &g.nn, &g.w, g.wsum);
    let mut out = Vec::new();
    let stride = 1usize.max(g.n / k);
    let mut i = 0;
    while i < g.n && out.len() < k {
        let mut normal = g.nn[i];
        if norm(normal) > 0.5 {
            if dot(normal, mean_n) < 0.0 {
                normal = neg(normal);
            }
            out.push(Fit::start(Surface::Plane { origin: g.p[i], normal }));
        }
        i += stride;
    }
    out
}

/// sin of the angle between each facet's normal and the surface's normal at its centroid.
fn normal_misfit(s: &Surface, g: &Gather) -> Vec<f64> {
    g.watch.map_indices(g.n, |i| {
        let q = g.p[i];
        let v: V3 = match *s {
            Surface::Plane { normal, .. } => normal,
            Surface::Sphere { center, .. } => sub(q, center),
            Surface::Cylinder { axis, point, .. } => radial_unit(q, point, normalize(axis)),
            Surface::Cone { axis, apex, half_angle } => {
                let a = normalize(axis);
                let r = radial_unit(q, apex, a);
                sub(scale(r, half_angle.cos()), scale(a, half_angle.sin()))
            }
            Surface::Torus { axis, center, major, .. } => {
                let a = normalize(axis);
                let r = radial_unit(q, center, a);
                sub(sub(q, center), scale(r, major))
            }
        };
        let sl = norm(v);
        let c = if sl > 0.0 { dot(g.nn[i], v).abs() / sl } else { 0.0 };
        (1.0 - (c * c).min(1.0)).max(0.0).sqrt()
    })
}

fn radial_unit(q: V3, o: V3, a: V3) -> V3 {
    let d = sub(q, o);
    let r = sub(d, scale(a, dot(d, a)));
    let rn = norm(r);
    if rn > 0.0 { scale(r, 1.0 / rn) } else { r }
}

/// The largest coordinate, in absolute value.
fn max_abs(watch: &Watch, p: &[V3]) -> f64 {
    watch.watched(p).flatten().fold(0.0f64, |m, v| m.max(v.abs()))
}

fn mad_of(watch: &Watch, a: &[f64]) -> f64 {
    let mut s: Vec<f64> = watch.map(a, |v| v.abs());
    if s.is_empty() {
        return f64::INFINITY;
    }
    // the median: the middle element as a sort would place it
    let mid = s.len() / 2;
    1.4826 * *s.select_nth_unstable_by(mid, |p, q| cmp_f64(*p, *q)).1
}

/// Refine each start (best-looking first, one per axis when `dedupe`) and keep the candidate that explains the
/// vertices' positions and the facets' normals best, each in units of its own robust scale.
#[allow(clippy::needless_range_loop)] // weights and values of parallel arrays, summed in order
fn refine_best<const K: usize, P: Primitive<K>>(g: &Gather, starts: Vec<Fit>, dedupe: bool) -> Option<Fit> {
    let pos = &positional(g);
    let sample = Sample::of(pos);
    let ext = sample.ext;
    // each start's normals' misfit, kept for its candidate
    let mut ordered: Vec<(f64, usize, Fit, Vec<f64>)> = starts
        .into_iter()
        .enumerate()
        .map(|(i, s)| {
            let e = normal_misfit(&s.surface, g);
            (mad_of(g.watch, &e), i, s, e)
        })
        .collect();
    ordered.sort_by(|a, b| cmp_f64(a.0, b.0).then(a.1.cmp(&b.1)));
    // each candidate, its vertices' residuals and its facets' normals' misfit (None: still to measure)
    let mut cands: Vec<(Fit, Vec<f64>, Option<Vec<f64>>)> = Vec::new();
    let mut axes: Vec<V3> = Vec::new();
    let mut refined: Vec<Surface> = Vec::new();
    for (_, _, s, e) in ordered {
        if dedupe && let Some(dir) = s.surface.direction() {
            let a = normalize(dir);
            if axes.iter().any(|b| dot(a, *b).abs() > SAME_AXIS) {
                continue;
            }
            axes.push(a);
        }
        // the same surface again (a torus's search gives its best among the candidates too): the same refined
        if refined.contains(&s.surface) {
            continue;
        }
        refined.push(s.surface);
        let Some(Refined { d0, d, fit }) = refine::<K, P>(pos, &sample, &s.surface) else {
            continue;
        };
        if !s.start_only {
            cands.push((s, d0, Some(e)));
        }
        if let Some(f) = fit {
            let exact = f.residual <= EXACT_REL * ext;
            cands.push((f, d, None));
            if exact {
                break;
            }
        }
    }
    // stopped: the residuals and misfits may be short
    if g.watch.stopped() {
        return None;
    }
    if cands.len() <= 1 {
        return cands.into_iter().next().map(|c| c.0);
    }
    let big = max_abs(pos.watch, pos.p);
    let quantum = 6e-8 * big;
    let edge = (2.0 * g.wsum / g.n as f64).sqrt();
    let (mut sp, mut sn) = (f64::INFINITY, f64::INFINITY);
    let es: Vec<Vec<f64>> = cands.iter_mut().map(|c| c.2.take().unwrap_or_else(|| normal_misfit(&c.0.surface, g))).collect();
    if g.watch.stopped() {
        return None;
    }
    for (c, e) in cands.iter().zip(&es) {
        sp = sp.min(mad_of(g.watch, &c.1));
        sn = sn.min(mad_of(g.watch, e));
    }
    sp = sp.max(quantum).max(1e-12 * ext);
    sn = sn.max(if edge > 0.0 { quantum / edge } else { 0.0 }).max(1e-12);
    let mut best: Option<Fit> = None;
    let mut best_cost = f64::INFINITY;
    for (c, e) in cands.iter().zip(&es) {
        let mut cost = 0.0;
        for span in pos.watch.spans(pos.n()) {
            for i in span {
                cost += pos.w[i] * (c.1[i] / sp).powi(2).ln_1p();
            }
        }
        for span in g.watch.spans(g.n) {
            for i in span {
                cost += g.w[i] * (e[i] / sn).powi(2).ln_1p();
            }
        }
        if cost < best_cost {
            best_cost = cost;
            best = Some(c.0);
        }
    }
    best
}

// ── axis search for cylinders and cones ─────────────────────────────────────

fn axis_seeds(g: &Gather) -> Vec<V3> {
    let mean_n = wmean(g.watch, &g.nn, &g.w, g.wsum);
    let (_, gv) = eigen3(wcov(g.watch, &g.nn, &g.w, g.wsum, mean_n));
    let p_mean = wmean(g.watch, &g.p, &g.w, g.wsum);
    let (_, pv) = eigen3(wcov(g.watch, &g.p, &g.w, g.wsum, p_mean));
    [gv[0], gv[1], gv[2], pv[2], pv[1], perp(normalize(mean_n))].iter().map(|v| normalize(*v)).collect()
}

fn axis_cost(f: Option<&Fit>) -> f64 {
    match f {
        None => f64::INFINITY,
        Some(f) if f.axis_cost.is_finite() => f.axis_cost,
        Some(f) if f.score.is_finite() => f.score,
        Some(f) => f.residual,
    }
}

/// Two axes are one when the cosine between them is over this (about 1.1 degrees): of the starts along it one is refined.
const SAME_AXIS: f64 = 0.9998;
/// An axis search whose steps are this short (radians, about what SAME_AXIS allows) beside an axis found before is closing
/// in on it.
const CLOSING_STEP: f64 = 0.02;

/// Pattern search over the axis direction of a cylinder or a cone: steps on the tangent plane, halved when nothing
/// improves; a cylinder's by its algebraic residual (cylinder_algebraic), then fitted once. A cone's axis cost is its axis_spread, which depends on the axis alone: a candidate is fitted only when
/// that beats the best, as the fit would not be taken otherwise.
/// None, too, once it closes in on an axis of those `found` by the searches before: refine_best would drop one of the two.
fn refine_axis(g: &Gather, axis0: V3, kind: Kind, found: &[Fit]) -> Option<Fit> {
    let fit = |axis: V3, spread: Option<f64>| match kind {
        Kind::Cone => fit_cone(g, axis, spread),
        _ => fit_cylinder(g, axis),
    };
    let mut axis = normalize(axis0);
    let mut step = 0.2;
    let known =
        |axis: V3, step: f64| step < CLOSING_STEP && found.iter().filter_map(|f| f.surface.direction()).any(|a| dot(a, axis).abs() > SAME_AXIS);
    // a fit this close is exact (refine_best takes the first exact fit it meets): no search past it
    let e = extent(g);
    // a cylinder's axis searched by the algebraic residual (no pass over the points; cylinder_algebraic), to the
    // search's finest step: the fit below is made once, on the axis found, and the search by fits has nothing left
    if kind != Kind::Cone {
        let m = g.cylinder.get_or_init(|| cylinder_base(g));
        let cost = |a: V3| cylinder_algebraic(m, a).unwrap_or(f64::INFINITY);
        // exact: the algebraic residual about 4 R^2 times the squared distance, R at least about the extent, so below
        // this every point lies within EXACT_REL of the extent of the circle (refine_best takes such a fit as found)
        let exact = 4.0 * (EXACT_REL * e * e).powi(2);
        let mut best = cost(axis);
        let mut it = 0;
        while it < 80 && step > 1e-7 && !(best <= exact) {
            it += 1;
            if known(axis, step) {
                return None;
            }
            let (t1, t2) = tangent_frame(axis);
            let mut improved = false;
            for (du, dv) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0), (1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
                let cand = normalize(add(axis, scale(add(scale(t1, du), scale(t2, dv)), step)));
                let c = cost(cand);
                if c < best {
                    best = c;
                    axis = cand;
                    improved = true;
                }
            }
            if !improved {
                step *= 0.5;
            }
        }
        if g.watch.stopped() {
            return None;
        }
        // exact: the fit below on the axis found, no search by fits after it
        if best <= exact {
            step = 0.0;
        }
    }
    let mut best = fit(axis, None);
    let mut it = 0;
    while it < 80 && step > 1e-7 && !best.as_ref().is_some_and(|f| f.residual <= EXACT_REL * e) {
        it += 1;
        if known(axis, step) {
            return None;
        }
        let (t1, t2) = tangent_frame(axis);
        let mut improved = false;
        for (du, dv) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0), (1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
            let cand = normalize(add(axis, scale(add(scale(t1, du), scale(t2, dv)), step)));
            let spread = (kind == Kind::Cone).then(|| axis_spread(g, cand));
            if spread.is_some_and(|c| c.is_finite() && !(c < axis_cost(best.as_ref()))) {
                continue;
            }
            if let Some(f) = fit(cand, spread.filter(|c| c.is_finite()))
                && f.residual.is_finite()
                && axis_cost(Some(&f)) < axis_cost(best.as_ref())
            {
                best = Some(f);
                axis = cand;
                improved = true;
            }
        }
        if !improved {
            step *= 0.5;
        }
    }
    best
}

/// The axis searches for a cylinder or a cone, in seed order, the rest not searched once one is exact (refine_best takes
/// the first exact fit it meets): each axis found, the best first.
fn search_axes(g: &Gather, kind: Kind) -> Option<Search> {
    let ext = extent(g);
    let mut best: Option<Fit> = None;
    let mut found: Vec<Fit> = Vec::new();
    for s in axis_seeds(g) {
        let Some(r) = refine_axis(g, s, kind, &found) else {
            continue;
        };
        if r.residual.is_finite() {
            found.push(r);
            if axis_cost(Some(&r)) < axis_cost(best.as_ref()) {
                best = Some(r);
            }
        }
        if r.residual <= EXACT_REL * ext {
            break;
        }
    }
    let best = best?;
    found.sort_by(|a, c| cmp_f64(axis_cost(Some(a)), axis_cost(Some(c))));
    Some(Search { best: Some(best), starts: std::iter::once(best).chain(found).collect(), dedupe: true })
}

/// The facets' extent round their centre, 1 for none.
fn extent(g: &Gather) -> f64 {
    let (_, e) = centre_extent(g.watch, &g.p, &g.w, g.wsum);
    if e > 0.0 { e } else { 1.0 }
}

/// Why a fit is none the walk takes: the facets show too little of the kind to tell, or refute it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rejected {
    /// The facets show too little of the kind to fit it: too few corners, flat pieces or corners inside.
    TooFew,
    /// The points do not determine one: too few of them, or spread too little (a singular system, no start the kind's
    /// search can take).
    Undetermined,
    /// The surface found is of no plausible size for the mesh, or not finite.
    TooLarge,
    /// It passes through a facet, parts of it on both sides.
    CutsFacet,
    /// A facet it was fitted on lies off it, or not along it.
    OffFacet,
}

impl Rejected {
    /// It in words, as recordings tell it.
    pub fn why(self) -> &'static str {
        match self {
            Rejected::TooFew => "too few to tell: the facets show too little of the kind",
            Rejected::Undetermined => "too few to tell: the fitter found none",
            Rejected::TooLarge => "misfit: too large for the part",
            Rejected::CutsFacet => "misfit: it cuts through a facet",
            Rejected::OffFacet => "misfit: off a facet it was fitted on",
        }
    }

    /// [`Rejected::why`], of a fit refined from a surface given ([`refit_region_why`]).
    pub fn why_refined(self) -> &'static str {
        match self {
            Rejected::TooFew => "refined from its surface: too few to tell: the facets show too little of the kind",
            Rejected::Undetermined => "refined from its surface: too few to tell: the fitter found none",
            Rejected::TooLarge => "refined from its surface: misfit: too large for the part",
            Rejected::CutsFacet => "refined from its surface: misfit: it cuts through a facet",
            Rejected::OffFacet => "refined from its surface: misfit: off a facet it was fitted on",
        }
    }
}

/// Fit `tris` as `kind`; None when the region cannot be fitted as one, or the work is to stop (`watch`, watch.rs).
/// `reach`: how near two points are one place along the curvature ([`seen_in`]).
pub fn fit_region_as(kind: Kind, tris: &[usize], mesh: &Mesh, reach: f64, watch: &Watch) -> Option<Fit> {
    fit_region_why(kind, tris, mesh, reach, watch).ok()
}

/// [`fit_region_as`], with why none was found. The fitter makes the surface its equations determine, however far the
/// facets lie from it (the caller judges that against its tolerance): it refuses only where the points do not
/// determine one, Rejected::Undetermined (and once the work is to stop, the result to be discarded). The fit carries
/// what `tris` show of it ([`seen_in`], `reach` as there).
pub fn fit_region_why(kind: Kind, tris: &[usize], mesh: &Mesh, reach: f64, watch: &Watch) -> Result<Fit, Rejected> {
    fit_seen(kind, tris, mesh, reach, None, watch)
}

/// [`fit_region_why`] refined from `start` alone, no search for starts: a region grown round the facets `start` was
/// fitted on fitted again near it, where it lies near it still (the caller judges whether it does; where not, it searches
/// with fit_region_why). Rejected::Undetermined also where `start` is of another kind than `kind`.
pub fn refit_region_why(kind: Kind, tris: &[usize], mesh: &Mesh, reach: f64, start: &Surface, watch: &Watch) -> Result<Fit, Rejected> {
    if start.kind() != kind {
        return Err(Rejected::Undetermined);
    }
    fit_seen(kind, tris, mesh, reach, Some(start), watch)
}

/// The fit of `tris` as `kind` (from `start` alone when given), carrying what they show of it.
fn fit_seen(kind: Kind, tris: &[usize], mesh: &Mesh, reach: f64, start: Option<&Surface>, watch: &Watch) -> Result<Fit, Rejected> {
    let fit = fit_uncached(kind, tris, mesh, start, watch).map(|f| Fit { seen: seen_in(&f.surface, tris, mesh, reach, watch), ..f });
    if watch.stopped() { Err(Rejected::Undetermined) } else { fit }
}

fn fit_uncached(kind: Kind, tris: &[usize], mesh: &Mesh, start: Option<&Surface>, watch: &Watch) -> Result<Fit, Rejected> {
    let g = gather(tris, mesh, watch);
    if g.n < (if kind == Kind::Plane { 1 } else { 3 }) || g.wsum <= 0.0 {
        return Err(Rejected::Undetermined);
    }
    match kind {
        Kind::Plane => fit_as::<3, PlaneShape>(&g, start),
        Kind::Cylinder => fit_as::<5, CylinderShape>(&g, start),
        Kind::Cone => fit_as::<6, ConeShape>(&g, start),
        Kind::Sphere => fit_as::<4, SphereShape>(&g, start),
        Kind::Torus => fit_as::<7, TorusShape>(&g, start),
    }
    // none: the equations singular or no start found (the points too few or spread too little for the kind)
    .ok_or(Rejected::Undetermined)
}

/// A region fitted as kind `P`: its starts found, then refined; given a `start`, that one alone refined.
fn fit_as<const K: usize, P: Primitive<K>>(g: &Gather, start: Option<&Surface>) -> Option<Fit> {
    if let Some(s) = start {
        return refine_best::<K, P>(g, vec![Fit::start(*s)], false);
    }
    let Search { best, starts, dedupe } = P::search(g)?;
    refine_best::<K, P>(g, starts, dedupe).or(best)
}

// ── What the points show of the surface along its curvature (rfc/0003-fit-uncertainty.md) ───────────────────────────

/// A corner is right-angled when the cosine between its sides is at most this (about 0.06 degrees).
const RIGHT_COS: f64 = 1e-3;
/// Places round a whole circle (no ends): the gap across the cut at most this many times their median gap.
const CLOSED_GAP: f64 = 1.5;
/// Corners closer along the curvature than this share of the faceting's step (the median facet's span along it) are
/// one place: the faceting tells no step between them (a row of a sphere's corners, off the direction measured along
/// by a little).
const PLACE_SHARE: f64 = 0.5;

/// The places a fit's points take along one curvature.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Places {
    /// The distinct ones (merged within the reach).
    pub count: usize,
    /// Their effective count (Kish's, of their cells: the half gaps on either side of each): `count` when evenly spread.
    pub n_eff: f64,
    /// The arc they span, degrees; 360 round a whole circle.
    pub arc: f64,
}

/// What a fit's points show of its surface (RFC 0003): how likely that makes it is certainty.rs's to say.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seen {
    /// Nothing known of it.
    Nothing,
    /// A plane's `facets`; whether one has a right-angled corner (`right`: a CAD face's rectangle split in two, so one facet
    /// already tells its face's edges); whether a corner lies `off` it past the diagonal's tolerance (PREFLIGHT_DEV x the
    /// diagonal: no exact plane, its facets a near-flat curve's or a rough face's).
    Plane { facets: usize, right: bool, off: bool },
    /// A cylinder's places round its axis.
    Curve(Places),
    /// A sphere's places along its patch's longest direction; `strip`: its facets one strip, every corner of theirs on their
    /// outline (a band between two rings of corners lies on some sphere whatever it is of).
    Sphere { along: Places, strip: bool },
    /// A cone's places round its axis; its `taper`: how much its radius changes over the facets, in how far their farthest
    /// corner lies off it (at least the mesh's tolerance). Small, they lie as near a cylinder.
    Cone { round: Places, taper: f64 },
    /// A torus's round its axis and round its tube.
    Torus { axis: Places, tube: Places },
}

impl Seen {
    /// The places along its curvature, a torus's where they are fewer; a plane's its facets.
    pub fn places(&self) -> Places {
        match *self {
            Seen::Nothing => Places { count: 0, n_eff: 0.0, arc: 0.0 },
            Seen::Plane { facets, .. } => Places { count: facets, n_eff: facets as f64, arc: 0.0 },
            Seen::Curve(p) | Seen::Cone { round: p, .. } | Seen::Sphere { along: p, .. } => p,
            Seen::Torus { axis, tube } => {
                if tube.n_eff <= axis.n_eff {
                    tube
                } else {
                    axis
                }
            }
        }
    }
}

/// What the facets `tris` show of `s` (RFC 0003): their corners taken to the surface's coordinate along its
/// curvature (round the axis: a cylinder, a cone; round the axis and round the tube, each: a torus; along a sphere
/// patch's longest direction through its centre), those closer than `reach` (an arc length) one place. Nothing once
/// `watch` stops.
pub fn seen_in(s: &Surface, tris: &[usize], mesh: &Mesh, reach: f64, watch: &Watch) -> Seen {
    let mut charge = watch.charge("what the facets show of the fit: their corners");
    let mut corners: Vec<V3> = Vec::new();
    for (i, &t) in watch.watched(tris.iter().enumerate()) {
        corners.extend((0..3).map(|k| mesh.corner(t, k)));
        // the corners, and what is made of them at most as many (two coordinates each, places, gaps and cells)
        if charge.at(i, || 3 * super::watch::vec_bytes(&corners)) {
            break;
        }
    }
    if watch.stopped() {
        return Seen::Nothing;
    }
    // each corner's coordinate along the curvature and the length one unit of it spans there
    let round = |o: V3, a: V3, per: &dyn Fn(V3) -> f64| -> Vec<(f64, f64)> {
        let a = normalize(a);
        let (t1, t2) = tangent_frame(a);
        watch.map_indices(corners.len(), |i| {
            let d = sub(corners[i], o);
            (dot(d, t2).atan2(dot(d, t1)), per(d))
        })
    };
    let out = match *s {
        Surface::Plane { origin, normal } => plane_seen(origin, normal, &corners, mesh, watch),
        Surface::Cylinder { axis, point, radius } => Seen::Curve(places_of(round(point, axis, &|_| radius), reach, watch)),
        Surface::Cone { axis, apex, half_angle } => {
            let a = normalize(axis);
            let (mut low, mut high, mut off) = (f64::INFINITY, f64::NEG_INFINITY, mesh.exact());
            for &c in watch.watched(&corners) {
                let z = dot(sub(c, apex), a);
                (low, high, off) = (low.min(z), high.max(z), off.max(s.distance(c).abs()));
            }
            let round = places_of(round(apex, a, &|d| norm(sub(d, scale(a, dot(d, a))))), reach, watch);
            Seen::Cone { round, taper: (high - low) * half_angle.tan() / off }
        }
        Surface::Sphere { center, radius } => {
            let dirs: Vec<V3> = watch.map_indices(corners.len(), |i| normalize(sub(corners[i], center)));
            let sum = watch.watched(&dirs).fold([0.0; 3], |acc, &v| add(acc, v));
            let m = if norm(sum) > 0.0 { normalize(sum) } else { dirs.first().copied().unwrap_or([0.0, 0.0, 1.0]) };
            let (t1, t2) = tangent_frame(m);
            let flat: Vec<(f64, f64)> = watch.map_indices(dirs.len(), |i| (dot(dirs[i], t1), dot(dirs[i], t2)));
            let (c, s) = thinner(&flat, watch);
            // the longest direction: square to the thinner
            let e = add(scale(t1, -s), scale(t2, c));
            let along: Vec<(f64, f64)> = watch.map_indices(dirs.len(), |i| (dot(dirs[i], e).atan2(dot(dirs[i], m)), radius));
            Seen::Sphere { along: places_of(along, reach, watch), strip: one_strip(tris, mesh, watch) }
        }
        Surface::Torus { axis, center, minor, major } => {
            let a = normalize(axis);
            let round_axis = places_of(round(center, a, &|d| norm(sub(d, scale(a, dot(d, a))))), reach, watch);
            let tube: Vec<(f64, f64)> = watch.map_indices(corners.len(), |i| {
                let q = corners[i];
                let r = radial_unit(q, center, a);
                let e = sub(q, add(center, scale(r, major)));
                (dot(e, a).atan2(dot(e, r)), minor)
            });
            Seen::Torus { axis: round_axis, tube: places_of(tube, reach, watch) }
        }
    };
    if watch.stopped() { Seen::Nothing } else { out }
}

/// Whether the facets `tris` are one strip: every corner of theirs on their outline, on a side only one of them has (none inside,
/// where they close round it). A side's corners keyed by their exact position.
fn one_strip(tris: &[usize], mesh: &Mesh, watch: &Watch) -> bool {
    let mut charge = watch.charge("whether the facets are one strip: their sides");
    charge.set(tris.len() * 3 * (std::mem::size_of::<([[u64; 3]; 2], usize)>() + std::mem::size_of::<[u64; 3]>()) * 2);
    let key = |t: usize, k: usize| exact_key(mesh.corner(t, k % 3));
    let side = |t: usize, k: usize| {
        let (a, b) = (key(t, k), key(t, k + 1));
        if a <= b { [a, b] } else { [b, a] }
    };
    let mut sides: HashMap<[[u64; 3]; 2], usize> = HashMap::default();
    for &t in watch.watched(tris) {
        for k in 0..3 {
            *sides.entry(side(t, k)).or_default() += 1;
        }
    }
    let outline: HashSet<[u64; 3]> = watch.watched(&sides).filter(|s| *s.1 == 1).flat_map(|s| *s.0).collect();
    let all = watch.watched(tris).all(|&t| (0..3).all(|k| outline.contains(&key(t, k))));
    !watch.stopped() && all
}

/// What a plane's facets show of it, by their corners (three each, in order).
fn plane_seen(origin: V3, normal: V3, corners: &[V3], mesh: &Mesh, watch: &Watch) -> Seen {
    let n = normalize(normal);
    let facets = corners.len() / 3;
    if facets == 0 {
        return Seen::Nothing;
    }
    let far = watch.watched(corners).map(|&c| dot(sub(c, origin), n).abs()).fold(0.0, f64::max);
    let off = !(far <= super::measurements::PREFLIGHT_DEV * mesh.diagonal);
    let right = watch.watched(corners.as_chunks::<3>().0).any(|c| {
        (0..3).any(|k| {
            let (a, b) = (sub(c[(k + 1) % 3], c[k]), sub(c[(k + 2) % 3], c[k]));
            let (la, lb) = (norm(a), norm(b));
            la > 0.0 && lb > 0.0 && (dot(a, b) / (la * lb)).abs() <= RIGHT_COS
        })
    });
    Seen::Plane { facets, right, off }
}

/// The unit direction (cos, sin) along which the 2D points spread least (their covariance's minor axis).
fn thinner(p: &[(f64, f64)], watch: &Watch) -> (f64, f64) {
    let n = p.len().max(1) as f64;
    let (mx, my) = watch.watched(p).fold((0.0, 0.0), |(x, y), &(a, b)| (x + a / n, y + b / n));
    let (sxx, syy, sxy) = watch
        .watched(p)
        .fold((0.0, 0.0, 0.0), |(xx, yy, xy), &(a, b)| (xx + (a - mx) * (a - mx), yy + (b - my) * (b - my), xy + (a - mx) * (b - my)));
    // the major axis's angle, then square to it
    let major = 0.5 * (2.0 * sxy).atan2(sxx - syy);
    let minor = major + std::f64::consts::FRAC_PI_2;
    (minor.cos(), minor.sin())
}

/// The places points take round a circle (each its angle and the length a unit of it spans there; the facets' corners,
/// three by three): cut at their widest gap (none: round a whole circle); those closer (in length, from the first of a place) than PLACE_SHARE x the faceting's step along it (the
/// median facet's span), and at least `reach`, one place at their mean; then the places' cells, each the half gaps on
/// either side (an end's missing side its one gap again), and their Kish count.
fn places_of(mut v: Vec<(f64, f64)>, reach: f64, watch: &Watch) -> Places {
    use std::f64::consts::{PI, TAU};
    // each facet's span along the coordinate (an angle's difference the short way round), in length
    let apart = |a: f64, b: f64| ((a - b + PI).rem_euclid(TAU) - PI).abs();
    let mut spans: Vec<f64> = watch
        .watched(v.as_chunks::<3>().0)
        .filter(|c| c.iter().all(|p| p.0.is_finite() && p.1.is_finite()))
        .map(|c| {
            let per = c[0].1.max(c[1].1).max(c[2].1);
            apart(c[0].0, c[1].0).max(apart(c[1].0, c[2].0)).max(apart(c[0].0, c[2].0)) * per
        })
        .collect();
    spans.sort_by(f64::total_cmp);
    let step = spans.get(spans.len() / 2).copied().unwrap_or(0.0);
    let reach = reach.max(PLACE_SHARE * step);
    v.retain(|p| p.0.is_finite() && p.1.is_finite());
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    let m = v.len();
    if m == 0 {
        return Places { count: 0, n_eff: 0.0, arc: 0.0 };
    }
    if m > 1 {
        // start after the widest gap, the wrap included, so the values run up from there
        let gap = |i: usize| if i + 1 < m { v[i + 1].0 - v[i].0 } else { v[0].0 + TAU - v[m - 1].0 };
        let widest = watch.indices(m).max_by(|&a, &b| gap(a).total_cmp(&gap(b))).unwrap_or(m - 1);
        let start = (widest + 1) % m;
        v.rotate_left(start);
        for p in watch.watched(v.iter_mut().skip(m - start)) {
            p.0 += TAU;
        }
    }
    // places: (sum of values, count, first value, the largest length a unit spans)
    let mut places: Vec<(f64, f64, f64, f64)> = Vec::new();
    for &(at, per) in watch.watched(&v) {
        match places.last_mut() {
            Some(p) if (at - p.2) * per.max(p.3) <= reach => {
                p.0 += at;
                p.1 += 1.0;
                p.3 = p.3.max(per);
            }
            _ => places.push((at, 1.0, at, per)),
        }
    }
    let pos: Vec<f64> = watch.watched(&places).map(|p| p.0 / p.1).collect();
    let n = pos.len();
    let mut whole = false;
    let n_eff = if n < 2 {
        n as f64
    } else {
        let mut gaps: Vec<f64> = watch.indices(n - 1).map(|i| pos[i + 1] - pos[i]).collect();
        // stopped meanwhile: not every gap is there
        if watch.stopped() {
            return Places { count: 0, n_eff: 0.0, arc: 0.0 };
        }
        let wrap = pos[0] + TAU - pos[n - 1];
        let closed = {
            let mut sorted = gaps.clone();
            sorted.sort_by(f64::total_cmp);
            wrap <= CLOSED_GAP * sorted[sorted.len() / 2]
        };
        whole = closed;
        let cells: Vec<f64> = if closed {
            gaps.push(wrap);
            watch.indices(n).map(|i| 0.5 * (gaps[(i + n - 1) % n] + gaps[i])).collect()
        } else {
            watch.indices(n).map(|i| 0.5 * (gaps[i.saturating_sub(1)] + gaps[i.min(n - 2)])).collect()
        };
        let (sum, sq) = watch.watched(&cells).fold((0.0, 0.0), |(s, q), &c| (s + c, q + c * c));
        if sq > 0.0 { sum * sum / sq } else { n as f64 }
    };
    // the arc they span, cut at the widest gap above
    let arc = match (v.first(), v.last()) {
        _ if whole => 360.0,
        (Some(a), Some(b)) => (b.0 - a.0).to_degrees(),
        _ => 0.0,
    };
    Places { count: n, n_eff, arc }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stopped at any iteration, the places are counted to an end all the same (what they come to is discarded).
    #[test]
    fn places_stopped_at_any_iteration_come_to_an_end() {
        use super::super::watch::ASK_EVERY;
        let round: Vec<(f64, f64)> = (0..36).map(|i| (0.1 * (i / 3 + i % 3) as f64, 1.0)).collect();
        for before in 0..=ASK_EVERY {
            // the thread `before` iterations past its last ask, the next one told to stop
            let unwatched = Watch::none();
            unwatched.ticks(ASK_EVERY + 1);
            unwatched.ticks(before);
            places_of(round.clone(), 0.01, &Watch::new(&|| true, &|_| {}));
        }
    }

    /// `shape`'s slopes at `x` against its distances' central differences, at points all round its frame.
    fn slopes_are_the_distances<const K: usize>(name: &str, shape: &impl Primitive<K>, x: [f64; K]) {
        let h = 1e-5;
        for i in 0..60 {
            let t = i as f64;
            let q = [3.1 * (1.7 * t).sin() + 0.2, 2.6 * (2.3 * t + 0.4).sin() - 0.3, 2.9 * (0.9 * t + 1.1).sin() + 0.1];
            let row = shape.slopes(&x)(q);
            for j in 0..K {
                let at = |s: f64| {
                    let mut y = x;
                    y[j] += s;
                    shape.off(&y)(q)
                };
                let slope = (at(h) - at(-h)) / (2.0 * h);
                assert!((row[j] - slope).abs() < 1e-6, "{name}, by parameter {j} at {q:?}: {} against {slope}", row[j]);
            }
        }
    }

    #[test]
    fn each_shapes_slopes_are_its_distances_derivatives() {
        let frame = || Frame::new([0.3, -0.2, 0.5], [0.4, 0.5, 0.8], 1.9);
        slopes_are_the_distances("plane", &PlaneShape(frame()), [0.11, -0.07, 0.2]);
        slopes_are_the_distances("cylinder", &CylinderShape(frame()), [0.1, 0.2, -0.12, 0.09, 0.7]);
        slopes_are_the_distances("cone", &ConeShape(frame()), [0.1, 0.2, -0.12, 0.09, 0.7, 0.45]);
        slopes_are_the_distances("cone narrowing", &ConeShape(frame()), [-0.1, 0.2, 0.12, 0.09, 0.4, -0.6]);
        slopes_are_the_distances("sphere", &SphereShape(frame()), [0.1, -0.2, 0.3, 0.8]);
        slopes_are_the_distances("torus", &TorusShape(frame()), [0.1, -0.2, 0.3, 0.08, -0.11, 0.9, 0.3]);
    }

    /// A patch of a surface: a grid of `n` x `n` cells of the parameters (u, v), each from 0 to 1, onto it by `at`, each
    /// cell split in two.
    fn patch(n: usize, at: impl Fn(f64, f64) -> V3) -> Mesh {
        let mut p = Vec::new();
        let q = |i: usize, j: usize| at(i as f64 / n as f64, j as f64 / n as f64);
        for i in 0..n {
            for j in 0..n {
                let (a, b, c, d) = (q(i, j), q(i + 1, j), q(i + 1, j + 1), q(i, j + 1));
                for t in [[a, b, c], [a, c, d]] {
                    p.extend(t.iter().flatten());
                }
            }
        }
        Mesh::new(p).unwrap()
    }

    /// From a start a little off an exact primitive, its refinement alone finds the primitive again, for each kind; a start
    /// of another kind than asked is refused.
    #[test]
    fn refit_from_a_start_off_an_exact_primitive_finds_it() {
        let (z, deg) = ([0.0, 0.0, 1.0], |d: f64| d.to_radians());
        let round = |r: f64, a: f64, h: f64| [r * a.cos(), r * a.sin(), h];
        let tilted = normalize([0.02, -0.015, 1.0]);
        let cases: Vec<(Mesh, Surface, Surface)> = vec![
            (
                patch(8, |u, v| [4.0 * u, 3.0 * v, 1.0 + 0.1 * 4.0 * u + 0.2 * 3.0 * v]),
                Surface::Plane { origin: [0.0, 0.0, 1.0], normal: normalize([-0.1, -0.2, 1.0]) },
                Surface::Plane { origin: [0.05, -0.03, 1.04], normal: normalize([-0.12, -0.17, 1.0]) },
            ),
            (
                patch(8, |u, v| round(5.0, deg(90.0 * u), 4.0 * v)),
                Surface::Cylinder { axis: z, point: [0.0; 3], radius: 5.0 },
                Surface::Cylinder { axis: tilted, point: [0.06, -0.04, 0.0], radius: 5.08 },
            ),
            (
                patch(8, |u, v| {
                    let h = 2.0 + 3.0 * v;
                    round(h * deg(30.0).tan(), deg(120.0 * u), h)
                }),
                Surface::Cone { axis: z, apex: [0.0; 3], half_angle: deg(30.0) },
                Surface::Cone { axis: tilted, apex: [0.05, 0.04, -0.06], half_angle: deg(31.0) },
            ),
            (
                patch(8, |u, v| {
                    let lat = deg(-30.0 + 60.0 * v);
                    round(5.0 * lat.cos(), deg(90.0 * u), 5.0 * lat.sin())
                }),
                Surface::Sphere { center: [0.0; 3], radius: 5.0 },
                Surface::Sphere { center: [0.06, -0.05, 0.04], radius: 4.92 },
            ),
            (
                patch(8, |u, v| {
                    let t = deg(-45.0 + 90.0 * v);
                    round(10.0 + 2.0 * t.cos(), deg(60.0 * u), 2.0 * t.sin())
                }),
                Surface::Torus { axis: z, center: [0.0; 3], major: 10.0, minor: 2.0 },
                Surface::Torus { axis: tilted, center: [0.05, -0.06, 0.04], major: 10.1, minor: 1.95 },
            ),
        ];
        for (m, exact, start) in cases {
            let kind = exact.kind();
            let tris: Vec<usize> = (0..m.count).collect();
            let watch = Watch::none();
            let reach = 1e-3 * m.diagonal;
            let fit = refit_region_why(kind, &tris, &m, reach, &start, &watch).unwrap_or_else(|e| panic!("{kind:?}: {}", e.why()));
            assert_eq!(fit.surface.kind(), kind);
            // every corner on the surface found, to the coordinates' rounding, as on the exact one
            let farthest = |s: &Surface| m.positions.as_chunks::<3>().0.iter().map(|q| s.distance(*q).abs()).fold(0.0, f64::max);
            assert!(farthest(&exact) < 1e-9 * m.diagonal, "{kind:?}: the patch off its own surface");
            let far = farthest(&fit.surface);
            assert!(far < 1e-6 * m.diagonal, "{kind:?}: a corner {far:e} off the refit, from {start:?}: {:?}", fit.surface);
            assert!(start.distance(m.positions[..3].try_into().unwrap()).abs() > 1e-3 * m.diagonal, "{kind:?}: the start not off");
            // a start of another kind than asked: refused, nothing refined
            let other = if kind == Kind::Plane { Kind::Cylinder } else { Kind::Plane };
            assert_eq!(refit_region_why(other, &tris, &m, reach, &start, &watch).err(), Some(Rejected::Undetermined), "{kind:?} as {other:?}");
        }
    }
}
