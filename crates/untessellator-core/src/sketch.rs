//! The first pass, before the votes, and traced only (construction geometry: nothing is painted from it yet). The
//! planes: from the largest facet down, each facet no plane holds yet grows over the facets joined to it that its own
//! plane holds, and the plane fitted on them grows again. Then each plane's outline: its boundary edges followed into
//! loops, and each loop read as lines, arcs and circles through its vertices, which lie on the part's edges.

use super::fit::fit_region_as;
use super::geom::*;
use super::mesh::{Mesh, exact_key};
use super::scaffold::{Figure, Outcome, Step, Trace, drawn, holds_facet};
use super::surface::{Kind, Surface};
use super::watch::{Error, Watch};
use std::collections::{HashMap, HashSet};

/// A plane holding at least this many facets is a face, its outline followed; fewer (a quad's two triangles: a
/// chord of a curved face as often as a face) is only held.
const PLANE_FACETS: usize = 3;
/// The most an arc turns at one vertex (degrees): a sharper turn is a corner.
const ARC_TURN: f64 = 46.0;
/// An arc runs through at least this many vertices: three fix any circle, so a fourth is the first evidence.
const ARC_POINTS: usize = 4;
/// Facets between two cancel checks.
const WATCH_EVERY: usize = 4096;

/// The planes and their outlines, recorded in `trace` (nothing done when it is off).
///
/// # Errors
/// Error::Cancelled once `watch` says so.
pub fn sketch(mesh: &Mesh, watch: &Watch, trace: &Trace) -> Result<(), Error> {
    if !trace.is_on() {
        return Ok(());
    }
    let tol = mesh.exact();
    let cos_tol = super::grow::tolerances(mesh).1;
    let mut order: Vec<usize> = (0..mesh.count).filter(|&t| !mesh.degenerate[t]).collect();
    order.sort_by(|&a, &b| mesh.areas[b].total_cmp(&mesh.areas[a]).then(a.cmp(&b)));
    let mut taken = vec![false; mesh.count];
    let mut faces = 0;
    for (k, &t) in order.iter().enumerate() {
        if k % WATCH_EVERY == 0 {
            watch.check()?;
        }
        if taken[t] {
            continue;
        }
        let own = Surface::Plane { origin: mesh.centroids[t], normal: mesh.normals[t] };
        let mut plane = own;
        let mut region = grown(&[t], mesh, &own, &taken, tol, cos_tol);
        if region.len() >= PLANE_FACETS
            && let Some(f) = fit_region_as(Kind::Plane, &region, mesh)
            && region.iter().all(|&u| holds_facet(u, mesh, &f.surface, tol, cos_tol))
        {
            plane = f.surface;
            region = grown(&region, mesh, &plane, &taken, tol, cos_tol);
        }
        taken[t] = true;
        for &u in &region {
            taken[u] = true;
        }
        if region.len() < 2 {
            continue;
        }
        let face = region.len() >= PLANE_FACETS;
        let id = faces;
        trace.record(|| {
            let what = if face {
                format!("plane {id}, of {} facets", region.len())
            } else {
                format!("a plane of {} facets, a chord or a face", region.len())
            };
            drawn(Step::Planes, Figure::Surface(plane), &region, what, if face { Outcome::Taken } else { Outcome::Held })
        });
        if face {
            faces += 1;
            let normal = plane.normal(mesh.centroids[t]);
            outlines(mesh, &region, id, normal, tol, trace);
        }
    }
    Ok(())
}

/// The facets joined to `seeds` (through each other), none `taken`, that plane `s` holds.
fn grown(seeds: &[usize], mesh: &Mesh, s: &Surface, taken: &[bool], tol: f64, cos_tol: f64) -> Vec<usize> {
    let mut seen: HashSet<usize> = HashSet::new();
    let mut stack: Vec<usize> = seeds.iter().copied().filter(|&t| !taken[t] && holds_facet(t, mesh, s, tol, cos_tol) && seen.insert(t)).collect();
    let mut out = Vec::new();
    while let Some(t) = stack.pop() {
        out.push(t);
        for e in &mesh.adjacency[t] {
            let u = e.neighbor;
            if !taken[u] && !mesh.degenerate[u] && !seen.contains(&u) && holds_facet(u, mesh, s, tol, cos_tol) {
                seen.insert(u);
                stack.push(u);
            }
        }
    }
    out.sort_unstable();
    out
}

/// A boundary edge of a region, as its facet runs it: from `a` to `b`, and the facet.
struct BoundaryEdge {
    from: [u64; 3],
    to: [u64; 3],
    a: V3,
    b: V3,
    facet: usize,
}

/// Plane `id`'s outline: the loops of its boundary edges (each edge of a facet of `region` that no other of its
/// facets shares), each recorded, then read as lines, arcs and circles, each recorded with the facets along it.
fn outlines(mesh: &Mesh, region: &[usize], id: usize, normal: V3, tol: f64, trace: &Trace) {
    let mut count: HashMap<([u64; 3], [u64; 3]), usize> = HashMap::new();
    let mut edges = Vec::new();
    for &t in region {
        for k in 0..3 {
            let (a, b) = (mesh.corner(t, k), mesh.corner(t, (k + 1) % 3));
            let (ka, kb) = (exact_key(a), exact_key(b));
            *count.entry(if ka < kb { (ka, kb) } else { (kb, ka) }).or_default() += 1;
            edges.push(BoundaryEdge { from: ka, to: kb, a, b, facet: t });
        }
    }
    edges.retain(|e| count.get(&if e.from < e.to { (e.from, e.to) } else { (e.to, e.from) }) == Some(&1));
    // each vertex's edges leaving it, in order
    let mut leaving: HashMap<[u64; 3], Vec<usize>> = HashMap::new();
    for (i, e) in edges.iter().enumerate() {
        leaving.entry(e.from).or_default().push(i);
    }
    let mut used = vec![false; edges.len()];
    let mut loop_id = 0;
    for first in 0..edges.len() {
        if used[first] {
            continue;
        }
        used[first] = true;
        let mut chain = vec![first];
        let start = edges[first].from;
        let mut at = edges[first].to;
        while at != start {
            let Some(&n) = leaving.get(&at).and_then(|v| v.iter().find(|&&i| !used[i])) else { break };
            used[n] = true;
            chain.push(n);
            at = edges[n].to;
        }
        let closed = at == start;
        let mut points: Vec<V3> = chain.iter().map(|&i| edges[i].a).collect();
        if !closed && let Some(&last) = chain.last() {
            points.push(edges[last].b);
        }
        let facets: Vec<usize> = chain.iter().map(|&i| edges[i].facet).collect();
        let length: f64 = chain.iter().map(|&i| norm(sub(edges[i].b, edges[i].a))).sum();
        let l = loop_id;
        loop_id += 1;
        trace.record(|| {
            let what = format!("plane {id}'s outline {l}: {} edges, {length:.4} long{}", chain.len(), if closed { "" } else { ", open" });
            drawn(Step::Outlines, Figure::Polyline { points: points.clone(), closed }, &facets, what, Outcome::Taken)
        });
        for (figure, edges_of) in pieces(&points, closed, normal, tol) {
            let along: Vec<usize> = edges_of.iter().filter_map(|&e| facets.get(e).copied()).collect();
            let n = edges_of.len();
            let what = match &figure {
                Figure::Line { from, to } => format!("plane {id}, outline {l}: a line of {n} edges, {:.4} long", norm(sub(*to, *from))),
                Figure::Arc { radius, sweep, .. } => {
                    format!("plane {id}, outline {l}: an arc of radius {radius:.4} through {:.1} degrees, {n} edges", sweep.to_degrees())
                }
                Figure::Circle { radius, .. } => format!("plane {id}, outline {l}: a circle of radius {radius:.4}, {n} edges"),
                _ => format!("plane {id}, outline {l}: {n} edges"),
            };
            trace.record(|| drawn(Step::Outlines, figure, &along, what, Outcome::Taken));
        }
    }
}

/// The signed turn (radians, right-handed round `normal`) from direction `d1` to `d2`.
fn turn(d1: V3, d2: V3, normal: V3) -> f64 {
    dot(cross(d1, d2), normal).atan2(dot(d1, d2))
}

/// The circle through three points: its centre, unit normal (turning a to b to c) and radius.
fn circle3(a: V3, b: V3, c: V3) -> Option<(V3, V3, f64)> {
    let (u, v) = (sub(b, a), sub(c, a));
    let n = cross(u, v);
    let nn = dot(n, n);
    if !(nn > 1e-24 * dot(u, u) * dot(v, v)) {
        return None;
    }
    let off = scale(add(scale(cross(n, u), dot(v, v)), scale(cross(v, n), dot(u, u))), 0.5 / nn);
    Some((add(a, off), scale(n, 1.0 / nn.sqrt()), norm(off)))
}

/// Every point of `q` within `tol` of the segment from its first to its last, in order along it.
fn line_fits(q: &[V3], tol: f64) -> bool {
    let (Some(&a), Some(&b)) = (q.first(), q.last()) else { return false };
    let d = sub(b, a);
    let len = norm(d);
    len > tol
        && q.iter().all(|&p| {
            let along = dot(sub(p, a), d) / len;
            norm(cross(sub(p, a), d)) / len <= tol && along >= -tol && along <= len + tol
        })
}

/// The arc through `q` (ARC_POINTS of them at least), when there is one within `tol`: every point on the circle
/// through its first, middle and last, every turn between them one way and at most ARC_TURN.
fn arc_through(q: &[V3], normal: V3, tol: f64) -> Option<Figure> {
    if q.len() < ARC_POINTS {
        return None;
    }
    let turns: Vec<f64> = q.windows(3).map(|w| turn(sub(w[1], w[0]), sub(w[2], w[1]), normal)).collect();
    let limit = ARC_TURN.to_radians();
    let one_way = turns.iter().all(|&t| t > 0.0) || turns.iter().all(|&t| t < 0.0);
    if !one_way || turns.iter().any(|t| t.abs() > limit) {
        return None;
    }
    let (c, mut n, r) = circle3(q[0], q[q.len() / 2], q[q.len() - 1])?;
    if !q.iter().all(|&p| (norm(sub(p, c)) - r).abs() <= tol && dot(sub(p, c), n).abs() <= tol) {
        return None;
    }
    let mut sweep: f64 = q.windows(2).map(|w| turn(sub(w[0], c), sub(w[1], c), n)).sum();
    if sweep < 0.0 {
        n = neg(n);
        sweep = -sweep;
    }
    Some(Figure::Arc { center: c, normal: n, radius: r, from: q[0], sweep })
}

/// A loop of points (each edge from a point to the next, the last back to the first when `closed`) read as lines,
/// arcs and circles: the whole loop one circle when one holds it; else from its sharpest corner, each piece as long as
/// it goes, an arc where it goes further than a line. Each with its edges (indices into the loop's).
fn pieces(points: &[V3], closed: bool, normal: V3, tol: f64) -> Vec<(Figure, Vec<usize>)> {
    let n = points.len();
    if n < 2 {
        return Vec::new();
    }
    // the path to read, starting at the sharpest corner of a closed loop, and each of its edges' index in the loop
    let (path, edge_of): (Vec<V3>, Vec<usize>) = if closed {
        let at = |i: usize| points[i % n];
        let turns: Vec<f64> = (0..n).map(|i| turn(sub(at(i), at(i + n - 1)), sub(at(i + 1), at(i)), normal)).collect();
        let limit = ARC_TURN.to_radians();
        let one_way = turns.iter().all(|&t| t > 0.0) || turns.iter().all(|&t| t < 0.0);
        if n >= ARC_POINTS
            && one_way
            && turns.iter().all(|t| t.abs() <= limit)
            && let Some((c, nrm, r)) = circle3(at(0), at(n / 3), at(2 * n / 3))
            && points.iter().all(|&p| (norm(sub(p, c)) - r).abs() <= tol && dot(sub(p, c), nrm).abs() <= tol)
        {
            return vec![(Figure::Circle { center: c, normal: nrm, radius: r }, (0..n).collect())];
        }
        let start = (0..n).max_by(|&a, &b| turns[a].abs().total_cmp(&turns[b].abs()).then(b.cmp(&a))).unwrap_or(0);
        ((0..=n).map(|j| at(start + j)).collect(), (0..n).map(|j| (start + j) % n).collect())
    } else {
        (points.to_vec(), (0..n - 1).collect())
    };
    let m = path.len();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < m {
        let mut line_end = i + 1;
        while line_end + 1 < m && line_fits(&path[i..=line_end + 1], tol) {
            line_end += 1;
        }
        let mut arc: Option<(usize, Figure)> = None;
        let mut j = i + ARC_POINTS - 1;
        while j < m {
            match arc_through(&path[i..=j], normal, tol) {
                Some(f) => arc = Some((j, f)),
                None => break,
            }
            j += 1;
        }
        let (end, figure) = match arc {
            Some((end, f)) if end > line_end => (end, f),
            _ => (line_end, Figure::Line { from: path[i], to: path[line_end] }),
        };
        out.push((figure, edge_of.get(i..end).map(<[usize]>::to_vec).unwrap_or_default()));
        i = end;
    }
    out
}
