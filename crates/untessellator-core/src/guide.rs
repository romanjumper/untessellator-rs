//! The fillet guide (not in the studio): a 3D sketch of the part's rounds, each as its spine, the path of the centre
//! of the ball that rolls along it touching the faces it joins.
//!
//! A round is a cylinder or torus group that meets its neighbours tangentially on two sides of its profile: a blend,
//! not a hole or a boss, whatever pass found it. Its spine is the axis between its ends (a cylinder) or the arc of
//! its centre circle it covers (a torus). Spines that meet end to end with one radius are chained into one run: a
//! fillet along an edge and round its corners is one line.

use crate::geom::*;
use crate::mesh::Mesh;
use crate::paint::Group;
use crate::surface::Surface;

/// One run of rounds: its spine as a polyline (closed when it comes back to its start), its radius, and its groups
/// in order along it.
#[derive(Clone, Debug, PartialEq)]
pub struct Spine {
    pub points: Vec<V3>,
    pub closed: bool,
    pub radius: f64,
    pub groups: Vec<usize>,
}

/// Surfaces this nearly tangent (radians) meet smoothly; two tangent sides this far apart in the profile (radians)
/// are two sides; a torus's arc is sampled at most this far apart (radians), and is whole when its vertices leave no
/// gap this wide.
const TANGENT: f64 = 3.0 * std::f64::consts::PI / 180.0;
const SIDES: f64 = 10.0 * std::f64::consts::PI / 180.0;
const ARC_STEP: f64 = 5.0 * std::f64::consts::PI / 180.0;
const WHOLE_GAP: f64 = 10.0 * std::f64::consts::PI / 180.0;

/// The part's rounds as spines: `groups` as painted, `owner` each facet's group (-1 none). Groups within the
/// tolerance (Mesh::exact) of their surface only.
pub fn fillet_spines(mesh: &Mesh, groups: &[Group], owner: &[i64]) -> Vec<Spine> {
    let tol = mesh.exact();
    let mut pieces: Vec<Spine> = Vec::new();
    for (gi, g) in groups.iter().enumerate() {
        let Some(s) = g.fit.map(|f| f.surface) else { continue };
        if g.max_deviation > tol || g.tris.is_empty() || !matches!(s, Surface::Cylinder { .. } | Surface::Torus { .. }) {
            continue;
        }
        if !blends(mesh, groups, owner, gi, &s) {
            continue;
        }
        if let Some(spine) = spine_of(mesh, &g.tris, &s) {
            pieces.push(Spine { groups: vec![gi], ..spine });
        }
    }
    chain(pieces, tol)
}

/// The corners of facet `t`.
fn corners(mesh: &Mesh, t: usize) -> [V3; 3] {
    let p = |k: usize| {
        let i = 9 * t + 3 * k;
        match mesh.positions.get(i..i + 3) {
            Some(&[x, y, z]) => [x, y, z],
            _ => [0.0; 3],
        }
    };
    [p(0), p(1), p(2)]
}

/// Whether group `gi` on `s` meets exact neighbours tangentially on two sides of its profile.
fn blends(mesh: &Mesh, groups: &[Group], owner: &[i64], gi: usize, s: &Surface) -> bool {
    let tol = mesh.exact();
    let same = 1e-9 * mesh.diagonal.max(1e-300);
    let mut sides: Vec<f64> = Vec::new();
    for &t in &groups[gi].tris {
        for e in &mesh.adjacency[t] {
            let Ok(h) = usize::try_from(owner[e.neighbor]) else { continue };
            if h == gi {
                continue;
            }
            let Some(hs) = groups.get(h).filter(|g| g.max_deviation <= tol).and_then(|g| g.fit.map(|f| f.surface)) else { continue };
            // the edge they share: its midpoint
            let (a, b) = (corners(mesh, t), corners(mesh, e.neighbor));
            let shared: Vec<V3> = a.into_iter().filter(|p| b.iter().any(|q| norm(sub(*p, *q)) <= same)).collect();
            let [p, q] = shared[..] else { continue };
            let m = scale(add(p, q), 0.5);
            let (n, nh) = (s.normal(m), hs.normal(m));
            if dot(n, nh).abs() < TANGENT.cos() {
                continue;
            }
            sides.push(profile_angle(s, m, n));
        }
    }
    let (lo, hi) = sides.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &x| (lo.min(x), hi.max(x)));
    hi - lo > SIDES
}

/// Where normal `n` at `m` lies round the profile of `s`: about a cylinder's axis, or round a torus's tube.
fn profile_angle(s: &Surface, m: V3, n: V3) -> f64 {
    match *s {
        Surface::Cylinder { axis, .. } => {
            let u = perp(axis);
            let w = cross(axis, u);
            dot(n, w).atan2(dot(n, u))
        }
        Surface::Torus { axis, center, .. } => {
            let d = sub(m, center);
            let radial = sub(d, scale(axis, dot(d, axis)));
            let rn = if norm(radial) > 0.0 { normalize(radial) } else { perp(axis) };
            dot(n, axis).atan2(dot(n, rn))
        }
        _ => 0.0,
    }
}

/// The spine of `tris` on `s`: a cylinder's axis between its ends, or the arc of a torus's centre circle it covers.
fn spine_of(mesh: &Mesh, tris: &[usize], s: &Surface) -> Option<Spine> {
    let verts = tris.iter().flat_map(|&t| corners(mesh, t));
    match *s {
        Surface::Cylinder { axis, point, radius } => {
            let (lo, hi) = verts.map(|v| dot(sub(v, point), axis)).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| (lo.min(x), hi.max(x)));
            (hi > lo).then(|| Spine {
                points: vec![add(point, scale(axis, lo)), add(point, scale(axis, hi))],
                closed: false,
                radius,
                groups: Vec::new(),
            })
        }
        Surface::Torus { axis, center, major, minor } => {
            let u = perp(axis);
            let w = cross(axis, u);
            let mut angles: Vec<f64> = verts
                .filter_map(|v| {
                    let d = sub(v, center);
                    let r = sub(d, scale(axis, dot(d, axis)));
                    (norm(r) > 0.0).then(|| dot(r, w).atan2(dot(r, u)))
                })
                .collect();
            angles.sort_by(|a, b| a.total_cmp(b));
            angles.dedup_by(|a, b| (*a - *b).abs() < 1e-12);
            let (&first, &last) = (angles.first()?, angles.last()?);
            // the widest gap between the angles round the circle: the arc is the rest
            let tau = std::f64::consts::TAU;
            let (mut gap, mut start) = (first + tau - last, first);
            for p in angles.windows(2) {
                if p[1] - p[0] > gap {
                    (gap, start) = (p[1] - p[0], p[1]);
                }
            }
            let closed = gap < WHOLE_GAP;
            let (start, span) = if closed { (0.0, tau) } else { (start, tau - gap) };
            let steps = ((span / ARC_STEP).ceil() as usize).max(1);
            let at = |a: f64| add(center, add(scale(u, major * a.cos()), scale(w, major * a.sin())));
            let points: Vec<V3> = (0..steps + usize::from(!closed)).map(|i| at(start + span * i as f64 / steps as f64)).collect();
            Some(Spine { points, closed, radius: minor, groups: Vec::new() })
        }
        _ => None,
    }
}

/// Spines that meet end to end (within `tol`, and a little of their radius) with one radius, chained into runs.
fn chain(mut pieces: Vec<Spine>, tol: f64) -> Vec<Spine> {
    let mut runs: Vec<Spine> = Vec::new();
    while let Some(mut run) = pieces.pop() {
        loop {
            if run.closed {
                break;
            }
            let near = |a: V3, b: V3, r: f64| norm(sub(a, b)) <= tol.max(1e-3 * r) * 10.0;
            let Some(&head) = run.points.first() else { break };
            let Some(&tail) = run.points.last() else { break };
            let found = pieces.iter().position(|p| {
                !p.closed
                    && (p.radius - run.radius).abs() <= tol
                    && p.points
                        .first()
                        .zip(p.points.last())
                        .is_some_and(|(&a, &b)| [a, b].iter().any(|&e| near(e, head, run.radius) || near(e, tail, run.radius)))
            });
            let Some(i) = found else { break };
            let mut p = pieces.swap_remove(i);
            let (Some(&a), Some(&b)) = (p.points.first(), p.points.last()) else { break };
            if near(a, tail, run.radius) {
                run.points.extend(p.points.drain(1..));
                run.groups.append(&mut p.groups);
            } else if near(b, tail, run.radius) {
                p.points.reverse();
                run.points.extend(p.points.drain(1..));
                p.groups.reverse();
                run.groups.append(&mut p.groups);
            } else if near(b, head, run.radius) {
                p.points.truncate(p.points.len().saturating_sub(1));
                p.points.append(&mut run.points);
                run.points = p.points;
                p.groups.append(&mut run.groups);
                run.groups = p.groups;
            } else {
                p.points.reverse();
                p.points.truncate(p.points.len().saturating_sub(1));
                p.points.append(&mut run.points);
                run.points = p.points;
                p.groups.reverse();
                p.groups.append(&mut run.groups);
                run.groups = p.groups;
            }
            // back at its start: a closed loop
            if let (Some(&h), Some(&t)) = (run.points.first(), run.points.last())
                && run.points.len() > 2
                && near(h, t, run.radius)
            {
                run.points.pop();
                run.closed = true;
            }
        }
        runs.push(run);
    }
    runs.reverse();
    runs
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cylinder spine and a torus arc meeting at its end, with one radius, are one run; another radius is not.
    #[test]
    fn spines_meeting_end_to_end_are_one_run() {
        let a = Spine { points: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]], closed: false, radius: 0.5, groups: vec![0] };
        let b = Spine { points: vec![[2.0, 1.0, 0.0], [1.0, 0.0, 0.0]], closed: false, radius: 0.5, groups: vec![1] };
        let c = Spine { points: vec![[0.0, 0.0, 0.0], [0.0, 1.0, 0.0]], closed: false, radius: 0.7, groups: vec![2] };
        let runs = chain(vec![a, b, c], 1e-6);
        assert_eq!(runs.len(), 2);
        let run = runs.iter().find(|r| r.groups.len() == 2).unwrap();
        assert_eq!(run.points.len(), 3);
        assert!(!run.closed);
    }
}
