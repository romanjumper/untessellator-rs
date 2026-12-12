//! The potential fields (PF): how far each facet lies from the walls, the edges the edge detection found (ED:
//! edge_detection.rs). Two fields, each a value a facet:
//!
//! - the jumps: the fewest steps from facet to neighbouring facet to reach a facet a wall bounds (0 on one);
//! - the distance: the shortest way along the surface to a wall, from the facet's centroid: from a facet a wall bounds,
//!   its centroid's distance to the wall's nearest edge; past it, from centroid to centroid (the way across the
//!   facets: a little longer than the straightest, never shorter).
//!
//! Neither crosses a wall: each side of it is measured from it. A facet no wall reaches (no wall round its part of the
//! mesh, or degenerate) has none of either.
//!
//! Given the planes (the plane detection, PD: plane_detection.rs), their facets are left out: they have none of
//! either, and the fields neither start from them nor cross them. A plane's outline is a wall when the edges were
//! found with the same planes (ED adds the outlines), so the fields round a plane start at its edge.
//!
//! Experimental: the web page's experimental bar shows it; nothing else calls it yet.

use super::edge_detection::FoundEdge;
use super::geom::*;
use super::mesh::Mesh;
use super::plane_detection::Plane;
use super::watch::{Error, Watch, vec_bytes};
use std::cmp::{Ordering, Reverse};
use std::collections::{BinaryHeap, HashSet, VecDeque};

/// The two fields, a value a facet: none (u32::MAX, f64::INFINITY) where no wall is reached.
#[derive(Clone, Debug, PartialEq)]
pub struct Fields {
    pub jumps: Vec<u32>,
    pub distance: Vec<f64>,
}

/// A distance as the heap orders it (the nearest first, with Reverse).
#[derive(Clone, Copy, PartialEq)]
struct Far(f64);
impl Eq for Far {}
impl PartialOrd for Far {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Far {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.total_cmp(&other.0)
    }
}

/// The distance from `p` to the segment `a`-`b`.
fn to_segment(p: V3, a: V3, b: V3) -> f64 {
    let ab = sub(b, a);
    let len2 = dot(ab, ab);
    let t = if len2 > 0.0 { (dot(sub(p, a), ab) / len2).clamp(0.0, 1.0) } else { 0.0 };
    norm(sub(p, add(a, scale(ab, t))))
}

/// The jumps and the distance of each facet of `mesh` from the walls `walls`, the facets of `planes` left out (see
/// the module). Stopped by `watch`: an error.
pub fn fields(mesh: &Mesh, walls: &[FoundEdge], planes: Option<&[Plane]>, watch: &Watch) -> Result<Fields, Error> {
    let n = mesh.count;
    let mut held = watch.charge("the potential fields");
    // the facets left out: degenerate, or on a plane given
    let mut out: Vec<bool> = watch.map_indices(n, |f| mesh.degenerate[f]);
    for p in watch.watched(planes.unwrap_or(&[])) {
        for &f in watch.watched(&p.facets) {
            if let Some(o) = out.get_mut(f) {
                *o = true;
            }
        }
    }
    watch.check()?;
    let mut jumps = vec![u32::MAX; n];
    let mut distance = vec![f64::INFINITY; n];
    // the pairs of facets a wall parts, and each facet a wall bounds at its centroid's distance to the nearest
    let mut parted: HashSet<(usize, usize)> = HashSet::new();
    for (i, w) in watch.watched(walls.iter().enumerate()) {
        held.at(i, || vec_bytes(&jumps) + vec_bytes(&distance) + vec_bytes(&out) + parted.len() * 2 * size_of::<(usize, usize)>());
        for f in std::iter::once(w.facet).chain(w.across) {
            if f >= n || out[f] {
                continue;
            }
            jumps[f] = 0;
            distance[f] = distance[f].min(to_segment(mesh.centroids[f], w.ends[0], w.ends[1]));
        }
        if let Some(b) = w.across {
            parted.insert((w.facet.min(b), w.facet.max(b)));
        }
    }
    watch.check()?;
    let crosses = |a: usize, b: usize| parted.contains(&(a.min(b), a.max(b)));
    // the jumps: breadth first from every facet a wall bounds
    let mut queue: VecDeque<usize> = watch.indices(n).filter(|&f| jumps[f] == 0).collect();
    while let Some(a) = queue.pop_front() {
        if watch.ticks(1) {
            break;
        }
        for e in &mesh.adjacency[a] {
            let b = e.neighbor;
            if jumps[b] == u32::MAX && !out[b] && !crosses(a, b) {
                jumps[b] = jumps[a].saturating_add(1);
                queue.push_back(b);
            }
        }
    }
    watch.check()?;
    // the distance: nearest first (Dijkstra) from the same facets, centroid to centroid
    let mut heap: BinaryHeap<(Reverse<Far>, usize)> =
        watch.indices(n).filter(|&f| distance[f].is_finite()).map(|f| (Reverse(Far(distance[f])), f)).collect();
    held.set(
        vec_bytes(&jumps)
            + vec_bytes(&distance)
            + vec_bytes(&out)
            + parted.len() * 2 * size_of::<(usize, usize)>()
            + heap.len() * size_of::<(Reverse<Far>, usize)>(),
    );
    watch.check()?;
    while let Some((Reverse(Far(d)), a)) = heap.pop() {
        if watch.ticks(1) {
            break;
        }
        if d > distance[a] {
            continue;
        }
        for e in &mesh.adjacency[a] {
            let b = e.neighbor;
            if out[b] || crosses(a, b) {
                continue;
            }
            let through = d + norm(sub(mesh.centroids[b], mesh.centroids[a]));
            if through < distance[b] {
                distance[b] = through;
                heap.push((Reverse(Far(through)), b));
            }
        }
    }
    watch.check()?;
    Ok(Fields { jumps, distance })
}

#[cfg(test)]
mod tests {
    use super::super::edge_detection::{Settings, edges};
    use super::super::mesh::Mesh;
    use super::super::watch::Watch;
    use super::fields;

    /// A flat strip of `n` unit squares along x (two facets each), and a fold of 90 degrees up at its far end.
    fn strip(n: usize) -> Mesh {
        let mut v = Vec::new();
        let mut quad = |a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3]| {
            for t in [[a, b, c], [a, c, d]] {
                for p in t {
                    v.extend(p);
                }
            }
        };
        for i in 0..n {
            let x = i as f64;
            quad([x, 0.0, 0.0], [x + 1.0, 0.0, 0.0], [x + 1.0, 1.0, 0.0], [x, 1.0, 0.0]);
        }
        let x = n as f64;
        quad([x, 0.0, 0.0], [x, 0.0, 1.0], [x, 1.0, 1.0], [x, 1.0, 0.0]);
        Mesh::new(v).unwrap()
    }

    #[test]
    fn the_fields_grow_away_from_the_fold_and_are_zero_beside_it() {
        let mesh = strip(6);
        // the fold (90 degrees) only: the strip's open borders are walls too, so measure from the fold alone
        let walls: Vec<_> = edges(&mesh, None, &Settings::default(), &Watch::none()).unwrap().into_iter().filter(|e| e.crease).collect();
        assert_eq!(walls.len(), 1);
        let f = fields(&mesh, &walls, None, &Watch::none()).unwrap();
        // the facet of the last square beside the fold, and the fold's facet across it, a wall bounds
        let beside = walls[0].facet.min(walls[0].across.unwrap());
        assert_eq!(f.jumps[beside], 0);
        // the first square, farthest from the fold: the most jumps and the farthest
        let far = (0..2).max_by_key(|&t| f.jumps[t]).unwrap();
        assert!(f.jumps[far] >= 10, "{:?}", f.jumps);
        assert!(f.distance[far] > 5.0 && f.distance[far] < 7.5, "{:?}", f.distance);
        // farther from the fold, never nearer
        for t in 0..10 {
            assert!(f.distance[t] >= f.distance[t + 2] - 1e-9, "{:?}", f.distance);
        }
    }

    #[test]
    fn a_planes_facets_are_left_out_and_not_crossed() {
        use super::super::plane_detection::Plane;
        let mesh = strip(6);
        let walls: Vec<_> = edges(&mesh, None, &Settings::default(), &Watch::none()).unwrap().into_iter().filter(|e| e.crease).collect();
        // a plane on the middle square (facets 4 and 5): none there, and the squares before it cut off from the fold
        let plane = [Plane { facets: vec![4, 5], normal: [0.0, 0.0, 1.0], point: [0.0; 3] }];
        let f = fields(&mesh, &walls, Some(&plane), &Watch::none()).unwrap();
        assert!([4, 5].iter().all(|&t| f.jumps[t] == u32::MAX && f.distance[t].is_infinite()));
        assert!((0..4).all(|t| f.jumps[t] == u32::MAX), "{:?}", f.jumps);
        // past it, toward the fold, as without the plane
        let without = fields(&mesh, &walls, None, &Watch::none()).unwrap();
        assert!((6..12).all(|t| f.jumps[t] == without.jumps[t] && f.distance[t] == without.distance[t]));
    }

    #[test]
    fn no_wall_no_field() {
        let f = fields(&strip(2), &[], None, &Watch::none()).unwrap();
        assert!(f.jumps.iter().all(|&j| j == u32::MAX) && f.distance.iter().all(|d| d.is_infinite()));
    }

    #[test]
    fn stopped_it_answers_an_error() {
        let stop = || true;
        let progress = |_: super::super::watch::Progress<'_>| {};
        let mesh = strip(3);
        let walls = edges(&mesh, None, &Settings::default(), &Watch::none()).unwrap();
        assert!(fields(&mesh, &walls, None, &Watch::new(&stop, &progress)).is_err());
    }
}
