//! Freeform groups as B-spline surfaces (not in the studio).
//!
//! A group no analytic surface fits is described by the simplest of the forms STEP writes a freeform face as:
//!
//! - Extrusion (SURFACE_OF_LINEAR_EXTRUSION): a B-spline profile curve swept along a direction. A spur gear's
//!   tooth flank, an involute tessellated as flat strips along the axis, is one. Fitted here.
//! - Revolution (SURFACE_OF_REVOLUTION): a B-spline profile spun round an axis. A stub: never matched yet.
//! - Ruled: straight lines between two B-spline curves (degree 1 one way). A stub: never matched yet.
//! - Patch (B_SPLINE_SURFACE_WITH_KNOTS): a general grid of control points. A stub: no surface is fitted yet.
//!
//! An extrusion is found when every facet's normal is square to one direction (the smallest eigenvector of the
//! normals' spread), the vertices projected across it fall on one open profile (their projections coincide in
//! profile points, joined by the mesh's edges into a chain), and a clamped cubic B-spline through that profile, with
//! as few control points as will do, holds every vertex within the tolerance (Mesh::exact).

use crate::geom::*;
use crate::mesh::Mesh;
use crate::paint::Group;
use crate::par::par_map;
use std::collections::HashMap;

/// A facet belongs to an extrusion along d only when its normal is this square to d (|n . d|, about 1 degree).
const SQUARE: f64 = 0.0175;
/// An edge runs along an extrusion's direction within about 1, then 0.1 degree (|cos|), refining it.
const EDGE_ALONG: [f64; 2] = [0.99985, 0.9999985];
/// The most control points a profile ordered along its main direction (not one chain of edges) may take.
const MAIN_ORDER_CONTROL: usize = 64;
/// Projected vertices this close (x the diagonal) are one profile point.
const SAME_POINT: f64 = 1e-7;
/// The profile's degree (fewer points than this + 1: one less).
const DEGREE: usize = 3;
/// Rounds of parameter correction (each point's parameter moved to its nearest point on the curve, then refitted).
const CORRECTIONS: usize = 3;

/// The forms a freeform group can take, simplest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FreeformKind {
    Extrusion,
    Revolution,
    Ruled,
    Patch,
}

impl FreeformKind {
    pub const ALL: [FreeformKind; 4] = [
        FreeformKind::Extrusion,
        FreeformKind::Revolution,
        FreeformKind::Ruled,
        FreeformKind::Patch,
    ];

    pub fn name(self) -> &'static str {
        match self {
            FreeformKind::Extrusion => "extrusion",
            FreeformKind::Revolution => "revolution",
            FreeformKind::Ruled => "ruled",
            FreeformKind::Patch => "patch",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            FreeformKind::Extrusion => "Extrusion",
            FreeformKind::Revolution => "Revolution",
            FreeformKind::Ruled => "Ruled",
            FreeformKind::Patch => "Patch",
        }
    }

    pub fn rank(self) -> usize {
        self as usize
    }
}

/// A clamped B-spline curve in a plane.
#[derive(Clone, Debug)]
pub struct BSpline2 {
    pub degree: usize,
    pub knots: Vec<f64>,
    pub points: Vec<[f64; 2]>,
}

impl BSpline2 {
    /// The knot span holding t (clamped to the curve's ends).
    fn span(&self, t: f64) -> usize {
        let n = self.points.len();
        if t >= self.knots[n] {
            return n - 1;
        }
        if t <= self.knots[self.degree] {
            return self.degree;
        }
        // the last span whose start is at or before t
        self.knots[..n].partition_point(|&k| k <= t) - 1
    }

    /// The nonzero basis functions at t, for control points span - degree ..= span (The NURBS Book, A2.2).
    fn basis(&self, span: usize, t: f64) -> Vec<f64> {
        let p = self.degree;
        let mut n = vec![0.0; p + 1];
        let (mut left, mut right) = (vec![0.0; p + 1], vec![0.0; p + 1]);
        n[0] = 1.0;
        for j in 1..=p {
            left[j] = t - self.knots[span + 1 - j];
            right[j] = self.knots[span + j] - t;
            let mut saved = 0.0;
            for r in 0..j {
                let den = right[r + 1] + left[j - r];
                let tmp = if den != 0.0 { n[r] / den } else { 0.0 };
                n[r] = saved + right[r + 1] * tmp;
                saved = left[j - r] * tmp;
            }
            n[j] = saved;
        }
        n
    }

    pub fn eval(&self, t: f64) -> [f64; 2] {
        let s = self.span(t);
        let b = self.basis(s, t);
        let mut out = [0.0; 2];
        for (j, w) in b.iter().enumerate() {
            let q = self.points[s - self.degree + j];
            out[0] += w * q[0];
            out[1] += w * q[1];
        }
        out
    }

    /// The parameter of the curve's nearest point to q, and its distance: the best of a dense sampling, refined by
    /// Newton steps on the squared distance.
    pub fn nearest(&self, q: [f64; 2]) -> (f64, f64) {
        let d2 = |t: f64| {
            let c = self.eval(t);
            (c[0] - q[0]).powi(2) + (c[1] - q[1]).powi(2)
        };
        let samples = 16 * self.points.len();
        let mut best = (0.0, d2(0.0));
        for i in 1..=samples {
            let t = i as f64 / samples as f64;
            let d = d2(t);
            if d < best.1 {
                best = (t, d);
            }
        }
        let h = 1e-6;
        let mut t = best.0;
        for _ in 0..12 {
            let (a, b, c) = (d2((t - h).max(0.0)), d2(t), d2((t + h).min(1.0)));
            let (g, k) = ((c - a) / (2.0 * h), (c - 2.0 * b + a) / (h * h));
            if !(k > 0.0) {
                break;
            }
            let next = (t - g / k).clamp(0.0, 1.0);
            if (next - t).abs() < 1e-14 {
                t = next;
                break;
            }
            t = next;
        }
        if d2(t) > best.1 {
            t = best.0;
        }
        (t, d2(t).sqrt())
    }
}

/// A profile swept along a direction: points p = profile(s) in the (u, v) plane, plus h along `direction`, for h in
/// from ..= to.
#[derive(Clone, Debug)]
pub struct Extrusion {
    pub direction: V3,
    pub u: V3,
    pub v: V3,
    pub from: f64,
    pub to: f64,
    pub profile: BSpline2,
}

impl Extrusion {
    fn project(&self, q: V3) -> [f64; 2] {
        [dot(q, self.u), dot(q, self.v)]
    }

    pub fn distance(&self, q: V3) -> f64 {
        self.profile.nearest(self.project(q)).1
    }

    /// A profile control point in space, on the extrusion's start plane.
    pub fn control_point(&self, i: usize) -> V3 {
        let p = self.profile.points[i];
        add(
            add(scale(self.u, p[0]), scale(self.v, p[1])),
            scale(self.direction, self.from),
        )
    }
}

/// A fitted freeform surface.
#[derive(Clone, Debug)]
pub enum FreeformSurface {
    Extrusion(Extrusion),
}

impl FreeformSurface {
    pub fn distance(&self, q: V3) -> f64 {
        match self {
            FreeformSurface::Extrusion(e) => e.distance(q),
        }
    }

    /// A facet with normal n faces along the surface (within the angle whose sine is `sin_tol`): square to an
    /// extrusion's direction.
    pub fn faces_along(&self, n: V3, sin_tol: f64) -> bool {
        match self {
            FreeformSurface::Extrusion(e) => dot(n, e.direction).abs() <= sin_tol,
        }
    }

    pub fn control_points(&self) -> usize {
        match self {
            FreeformSurface::Extrusion(e) => e.profile.points.len(),
        }
    }
}

/// A freeform group's form, and its surface once fitted (None: a stub).
#[derive(Clone, Debug)]
pub struct Freeform {
    pub kind: FreeformKind,
    pub surface: Option<FreeformSurface>,
}

/// Clamped cubic (or lower) B-spline with `n` control points approximating `pts` at parameters `t` (both ends
/// interpolated, the rest least squares; knots by averaging, The NURBS Book 9.69).
fn least_squares(pts: &[[f64; 2]], t: &[f64], n: usize) -> Option<BSpline2> {
    let m = pts.len() - 1;
    let p = DEGREE.min(n - 1);
    let mut knots = vec![0.0; p + 1];
    if n > p + 1 {
        let d = (m + 1) as f64 / (n - p) as f64;
        for j in 1..(n - p) {
            let i = (j as f64 * d).floor() as usize;
            let a = j as f64 * d - i as f64;
            knots.push((1.0 - a) * t[i - 1] + a * t[i.min(m)]);
        }
    }
    knots.extend(std::iter::repeat_n(1.0, p + 1));
    let mut curve = BSpline2 {
        degree: p,
        knots,
        points: vec![[0.0; 2]; n],
    };
    curve.points[0] = pts[0];
    curve.points[n - 1] = pts[m];
    if n <= 2 {
        return Some(curve);
    }
    // rows: the interior points; columns: the interior control points
    let k = n - 2;
    let mut a = vec![vec![0.0; k]; k];
    let mut b = [vec![0.0; k], vec![0.0; k]];
    for r in 1..m {
        let s = curve.span(t[r]);
        let w = curve.basis(s, t[r]);
        let mut row = vec![0.0; n];
        for (j, x) in w.iter().enumerate() {
            row[s - p + j] = *x;
        }
        let rhs = [
            pts[r][0] - row[0] * pts[0][0] - row[n - 1] * pts[m][0],
            pts[r][1] - row[0] * pts[0][1] - row[n - 1] * pts[m][1],
        ];
        for i in 0..k {
            if row[i + 1] == 0.0 {
                continue;
            }
            for j in 0..k {
                a[i][j] += row[i + 1] * row[j + 1];
            }
            b[0][i] += row[i + 1] * rhs[0];
            b[1][i] += row[i + 1] * rhs[1];
        }
    }
    let x = solve_n(&a, &b[0])?;
    let y = solve_n(&a, &b[1])?;
    for i in 0..k {
        curve.points[i + 1] = [x[i], y[i]];
    }
    Some(curve)
}

/// The fewest-control-point B-spline holding every one of `pts` within `tol` (None: not even through every point),
/// trying every count of control points in turn; with `search` (points ordered along their main direction), at most
/// MAIN_ORDER_CONTROL of them.
fn fit_profile(pts: &[[f64; 2]], tol: f64, search: bool) -> Option<BSpline2> {
    let m = pts.len() - 1;
    // chord-length parameters
    let mut t = vec![0.0; m + 1];
    for i in 1..=m {
        t[i] = t[i - 1] + ((pts[i][0] - pts[i - 1][0]).hypot(pts[i][1] - pts[i - 1][1]));
    }
    let len = t[m];
    if !(len > 0.0) {
        return None;
    }
    for x in t.iter_mut() {
        *x /= len;
    }
    let worst = |c: &BSpline2| pts.iter().map(|&q| c.nearest(q).1).fold(0.0, f64::max);
    let fit = |n: usize| -> Option<BSpline2> {
        let mut tt = t.clone();
        let mut c = least_squares(pts, &tt, n)?;
        for _ in 0..CORRECTIONS {
            if worst(&c) <= tol {
                break;
            }
            for (i, q) in pts.iter().enumerate().take(m).skip(1) {
                tt[i] = c.nearest(*q).0;
            }
            // parameters must stay in order for the knots
            if tt.windows(2).any(|w| w[1] <= w[0]) {
                break;
            }
            match least_squares(pts, &tt, n) {
                Some(next) => c = next,
                None => break,
            }
        }
        (worst(&c) <= tol).then_some(c)
    };
    let most = if search {
        MAIN_ORDER_CONTROL.min(m + 1)
    } else {
        m + 1
    };
    (2..=most).find_map(fit)
}

/// The points of an open chain in order: two ends, every other point between two neighbours (None: not one chain).
fn chain(links: &[Vec<usize>], n: usize) -> Option<Vec<usize>> {
    if links.iter().any(|l| l.len() > 2) {
        return None;
    }
    let start = links.iter().position(|l| l.len() == 1)?;
    let mut order = vec![start];
    let mut prev = usize::MAX;
    let mut at = start;
    while let Some(&next) = links[at].iter().find(|&&n| n != prev) {
        if order.len() > n {
            return None;
        }
        order.push(next);
        prev = at;
        at = next;
    }
    (order.len() == n).then_some(order)
}

/// The points in order along their main direction (their spread's principal axis).
fn along_main(points: &[[f64; 2]]) -> Vec<usize> {
    let n = points.len() as f64;
    let c = points
        .iter()
        .fold([0.0, 0.0], |a, p| [a[0] + p[0] / n, a[1] + p[1] / n]);
    let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
    for p in points {
        let (x, y) = (p[0] - c[0], p[1] - c[1]);
        xx += x * x;
        xy += x * y;
        yy += y * y;
    }
    let angle = 0.5 * (2.0 * xy).atan2(xx - yy);
    let axis = [angle.cos(), angle.sin()];
    let mut order: Vec<usize> = (0..points.len()).collect();
    order.sort_by(|&a, &b| {
        let pa = (points[a][0] - c[0]) * axis[0] + (points[a][1] - c[1]) * axis[1];
        let pb = (points[b][0] - c[0]) * axis[0] + (points[b][1] - c[1]) * axis[1];
        pa.total_cmp(&pb)
    });
    order
}

/// The group as an extrusion, with its largest vertex distance, or None.
fn fit_extrusion(tris: &[usize], mesh: &Mesh) -> Option<(Extrusion, f64)> {
    // the direction the normals are square to
    let mut m = [0.0; 6];
    for &t in tris {
        let (n, a) = (mesh.normals[t], mesh.areas[t]);
        m[0] += a * n[0] * n[0];
        m[1] += a * n[0] * n[1];
        m[2] += a * n[0] * n[2];
        m[3] += a * n[1] * n[1];
        m[4] += a * n[1] * n[2];
        m[5] += a * n[2] * n[2];
    }
    let d = normalize(eigen3(m).1[0]);
    if tris
        .iter()
        .any(|&t| !mesh.degenerate[t] && dot(mesh.normals[t], d).abs() > SQUARE)
    {
        return None;
    }
    // the normals' direction first, as it is; then, when that gives no extrusion, refined by the edges along it
    extrusion_along(tris, mesh, d, false)
        .or_else(|| extrusion_along(tris, mesh, along_edges(tris, mesh, d), true))
}

/// The direction again from the group's edges that run nearly along `d`: skinny facets (a fan to a seam of many close
/// vertices) have imprecise normals, and a direction a fraction of a degree off parts a profile point's top and
/// bottom copies (stlhardwareparts_internal: 0.26 degrees, 13 um over a 3 mm tooth). Twice, the second time closer:
/// a quad strip's diagonals lean all one way, a little further off.
fn along_edges(tris: &[usize], mesh: &Mesh, d: V3) -> V3 {
    let mut d = d;
    for cos in EDGE_ALONG {
        let mut along = [0.0; 3];
        for &t in tris {
            for k in 0..3 {
                let e = sub(mesh.corner(t, (k + 1) % 3), mesh.corner(t, k));
                let l = norm(e);
                if l > 0.0 && (dot(e, d) / l).abs() >= cos {
                    along = add(along, scale(e, dot(e, d).signum()));
                }
            }
        }
        if norm(along) > 0.0 {
            d = normalize(along);
        }
    }
    d
}

/// The group as an extrusion along `d`, with its largest vertex distance, or None. Its profile's points are ordered as
/// one open chain of facet edges; with `fallback`, when they are not one (a group's boundary putting points between
/// the chain's: a seam's vertices on the profile), along their main direction, the final check holding every vertex
/// to the surface either way.
fn extrusion_along(tris: &[usize], mesh: &Mesh, d: V3, fallback: bool) -> Option<(Extrusion, f64)> {
    let tol = mesh.exact();
    let u = perp(d);
    let v = normalize(cross(d, u));
    // profile points: the vertices' projections, those within SAME_POINT one
    let cell = SAME_POINT * mesh.diagonal;
    let mut points: Vec<[f64; 2]> = Vec::new();
    let mut grid: HashMap<(i64, i64), usize> = HashMap::new();
    let mut point_of = |q: V3| -> usize {
        let p = [dot(q, u), dot(q, v)];
        let key = ((p[0] / cell).floor() as i64, (p[1] / cell).floor() as i64);
        for dx in -1..=1 {
            for dy in -1..=1 {
                if let Some(&i) = grid.get(&(key.0 + dx, key.1 + dy)) {
                    let o = points[i];
                    if (o[0] - p[0]).hypot(o[1] - p[1]) <= cell {
                        return i;
                    }
                }
            }
        }
        points.push(p);
        grid.insert(key, points.len() - 1);
        points.len() - 1
    };
    let (mut from, mut to) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut links: Vec<Vec<usize>> = Vec::new();
    for &t in tris {
        let ids: Vec<usize> = (0..3)
            .map(|k| {
                let q = mesh.corner(t, k);
                let h = dot(q, d);
                from = from.min(h);
                to = to.max(h);
                point_of(q)
            })
            .collect();
        let need = ids.iter().max().map_or(0, |m| m + 1);
        if links.len() < need {
            links.resize(need, Vec::new());
        }
        for (a, b) in [(0, 1), (1, 2), (2, 0)] {
            let (a, b) = (ids[a], ids[b]);
            if a != b && !links[a].contains(&b) {
                links[a].push(b);
                links[b].push(a);
            }
        }
    }
    if points.len() < 2 {
        return None;
    }
    let (order, search) = match chain(&links, points.len()) {
        Some(o) => (o, false),
        None if fallback => (along_main(&points), true),
        None => return None,
    };
    let pts: Vec<[f64; 2]> = order.iter().map(|&i| points[i]).collect();
    let profile = fit_profile(&pts, tol, search)?;
    let e = Extrusion {
        direction: d,
        u,
        v,
        from,
        to,
        profile,
    };
    let worst = mesh
        .vertex_values(tris, |q| e.distance(q))
        .into_iter()
        .fold(0.0, f64::max);
    (worst <= tol).then_some((e, worst))
}

/// The group as a surface of revolution. A stub: never matched yet.
fn fit_revolution(_tris: &[usize], _mesh: &Mesh) -> Option<(FreeformSurface, f64)> {
    None
}

/// The group as a ruled surface. A stub: never matched yet.
fn fit_ruled(_tris: &[usize], _mesh: &Mesh) -> Option<(FreeformSurface, f64)> {
    None
}

/// A freeform group's form and surface, with its largest vertex distance (NaN: no surface).
pub fn describe(tris: &[usize], mesh: &Mesh) -> (Freeform, f64) {
    if let Some((e, worst)) = fit_extrusion(tris, mesh) {
        let f = Freeform {
            kind: FreeformKind::Extrusion,
            surface: Some(FreeformSurface::Extrusion(e)),
        };
        return (f, worst);
    }
    for (kind, fit) in [
        (
            FreeformKind::Revolution,
            fit_revolution as fn(&[usize], &Mesh) -> _,
        ),
        (FreeformKind::Ruled, fit_ruled),
    ] {
        if let Some((s, worst)) = fit(tris, mesh) {
            let f = Freeform {
                kind,
                surface: Some(s),
            };
            return (f, worst);
        }
    }
    // a general patch: a stub, no surface fitted yet
    let f = Freeform {
        kind: FreeformKind::Patch,
        surface: None,
    };
    (f, f64::NAN)
}

/// How many groups take each freeform form, in FreeformKind::ALL order.
pub fn kind_counts(groups: &[Group]) -> [usize; 4] {
    let mut out = [0; 4];
    for g in groups {
        if let Some(f) = &g.freeform {
            out[f.kind.rank()] += 1;
        }
    }
    out
}

/// Describes every group without an analytic surface; returns how many were given a freeform surface. A group
/// whose analytic surface is only doubtful (past the on bar, PREFLIGHT_DEV) and is on no supergroup takes a fitted
/// freeform surface instead, when one holds it: identical faces then get one form, however each was painted.
pub fn describe_freeform(mesh: &Mesh, groups: &mut [Group]) -> usize {
    let bar = mesh.exact();
    let doubtful =
        |g: &Group| g.fit.is_some() && g.supergroup.is_none() && !(g.max_deviation <= bar);
    let free: Vec<usize> = (0..groups.len())
        .filter(|&g| {
            (groups[g].fit.is_none() || doubtful(&groups[g])) && !groups[g].tris.is_empty()
        })
        .collect();
    let found = par_map(free.len(), |i| describe(&groups[free[i]].tris, mesh));
    let mut fitted = 0;
    for (i, (f, worst)) in found.into_iter().enumerate() {
        let g = &mut groups[free[i]];
        if g.fit.is_some() {
            if f.surface.is_none() {
                continue;
            }
            g.fit = None;
            g.kind = None;
        }
        if f.surface.is_some() {
            g.max_deviation = worst;
            g.typed_by = match f.kind {
                FreeformKind::Extrusion => "freeform: a B-spline profile swept along a direction",
                FreeformKind::Revolution => "freeform: a B-spline profile spun round an axis",
                FreeformKind::Ruled => "freeform: lines between two B-spline curves",
                FreeformKind::Patch => "freeform: a B-spline patch",
            };
            fitted += 1;
        }
        g.freeform = Some(f);
    }
    fitted
}
