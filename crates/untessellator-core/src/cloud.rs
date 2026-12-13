//! A region's sparse cloud: a few of its facets spread fairly evenly over it, for fitting and testing the region
//! cheaply as it grows or merges (a fit on the cloud's facets, their corners and normals, stands for the region's whole
//! extent, not only where it is densely faceted).
//!
//! A region's first cloud is picked by farthest-point sampling on the facets' centroids ([`Cloud::build`]): from a
//! first facet, each next one the facet farthest from every one picked, until [`cap`] are picked. As the region grows
//! the cloud is adjusted a facet at a time, never built again ([`Cloud::offer`]): a facet joining is added while the
//! cloud is under its cap; at its cap, it takes the place of one of the two points nearest each other when it lies
//! farther from every point than they lie from each other. So the cloud spreads out after the region a step at a time
//! (each step widening its closest gap), at the cost of one look over its points a join, not a sampling over the region.

use super::geom::{V3, dot, eigen3, norm, sub};
use super::mesh::Mesh;
use super::steps::CloudChange;
use super::watch::Watch;

/// The most points of a cloud on a region of up to CLOUD_SMALL_REGION facets.
pub const CLOUD_SMALL: usize = 32;
/// The most points of a cloud on a larger region.
pub const CLOUD_LARGE: usize = 64;
/// The most facets of a region whose cloud has at most CLOUD_SMALL points.
pub const CLOUD_SMALL_REGION: usize = 512;

/// The most points of the cloud of a region of `facets` facets.
pub fn cap(facets: usize) -> usize {
    if facets <= CLOUD_SMALL_REGION { CLOUD_SMALL } else { CLOUD_LARGE }
}

/// A region's sparse cloud: its facets, each with its centroid and its nearest other point.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cloud {
    /// The facets in it.
    pub facets: Vec<usize>,
    /// Each one's centroid.
    at: Vec<V3>,
    /// Each one's nearest other point (its index) and how far it lies (infinite: no other point).
    near: Vec<(usize, f64)>,
}

impl Cloud {
    /// The cloud of the region of `facets` (of `mesh`): [`cap`] of them at most, by farthest-point sampling on their
    /// centroids from the first. Empty once the watch says to stop.
    pub fn build(mesh: &Mesh, facets: &[usize], watch: &Watch) -> Cloud {
        Cloud::sample(mesh, facets, cap(facets.len()), watch)
    }

    /// The cloud of two regions joined (of `count` facets in all), picked from their two clouds alone (as evenly as
    /// they let it, at no cost of the region's size).
    pub fn merged(mesh: &Mesh, a: &Cloud, b: &Cloud, count: usize, watch: &Watch) -> Cloud {
        let mut both = a.facets.clone();
        both.extend(b.facets.iter().copied().filter(|t| !a.facets.contains(t)));
        Cloud::sample(mesh, &both, cap(count), watch)
    }

    /// At most `most` of `facets`, by farthest-point sampling on their centroids from the first.
    pub fn sample(mesh: &Mesh, facets: &[usize], most: usize, watch: &Watch) -> Cloud {
        let at: Vec<V3> = watch.watched(facets).filter_map(|&t| mesh.centroids.get(t).copied()).collect();
        let most = most.min(at.len());
        let mut cloud = Cloud::default();
        if most == 0 || at.len() != facets.len() {
            return cloud;
        }
        // each facet's distance to the nearest facet picked
        let mut near = vec![f64::INFINITY; at.len()];
        let mut pick = 0usize;
        for _ in 0..most {
            if watch.stopped() {
                return Cloud::default();
            }
            cloud.push(facets[pick], at[pick]);
            let p = at[pick];
            let (mut far, mut farthest) = (0.0f64, None);
            for (k, q) in watch.watched(at.iter().enumerate()) {
                near[k] = near[k].min(norm(sub(*q, p)));
                // the farthest, the first among equals
                if near[k] > far {
                    far = near[k];
                    farthest = Some(k);
                }
            }
            // every facet on a point already (none farther than 0): no more to pick
            let Some(next) = farthest else { break };
            pick = next;
        }
        cloud
    }

    /// The distance between the two points nearest each other (infinite: fewer than two).
    pub fn spacing(&self) -> f64 {
        self.near.iter().map(|n| n.1).fold(f64::INFINITY, f64::min)
    }

    /// `t` (at `p`) added, the points' nearest kept.
    fn push(&mut self, t: usize, p: V3) {
        let k = self.at.len();
        let mut mine = (usize::MAX, f64::INFINITY);
        for (j, q) in self.at.iter().enumerate() {
            let d = norm(sub(*q, p));
            if d < self.near[j].1 {
                self.near[j] = (k, d);
            }
            if d < mine.1 {
                mine = (j, d);
            }
        }
        self.facets.push(t);
        self.at.push(p);
        self.near.push(mine);
    }

    /// Point `k` taken out; the points whose nearest it was look again (each over the points).
    fn take(&mut self, k: usize) {
        if k >= self.at.len() {
            return;
        }
        let last = self.at.len() - 1;
        self.facets.swap_remove(k);
        self.at.swap_remove(k);
        self.near.swap_remove(k);
        for j in 0..self.near.len() {
            // the last point moved into k
            if self.near[j].0 == last {
                self.near[j].0 = k;
            } else if self.near[j].0 == k {
                self.near[j] = (usize::MAX, f64::INFINITY);
            }
        }
        for j in 0..self.at.len() {
            if self.near[j].0 != usize::MAX {
                continue;
            }
            let p = self.at[j];
            self.near[j] = self.at.iter().enumerate().filter(|&(i, _)| i != j).fold((usize::MAX, f64::INFINITY), |m, (i, q)| {
                let d = norm(sub(*q, p));
                if d < m.1 { (i, d) } else { m }
            });
        }
    }

    /// Facet `t` joined the region (of `count` facets now): added while the cloud is under its cap; at it, it takes
    /// the place of a point of the closest pair when it lies farther from every point than they lie from each other.
    /// Returns how the cloud changed (None: it did not).
    pub fn offer(&mut self, mesh: &Mesh, t: usize, count: usize) -> Option<CloudChange> {
        self.offer_up_to(mesh, t, cap(count))
    }

    /// Facet `t` joined the region, the cloud at most `most` points: as [`Cloud::offer`].
    pub fn offer_up_to(&mut self, mesh: &Mesh, t: usize, most: usize) -> Option<CloudChange> {
        let p = *mesh.centroids.get(t)?;
        if self.facets.contains(&t) {
            return None;
        }
        if self.facets.len() < most {
            self.push(t, p);
            return Some(CloudChange::Added);
        }
        // the closest pair's point, and whether t lies farther from every point than it from its nearest (looked at
        // until a point lies nearer: most facets joining lie inside the cloud)
        let (k, gap) = self.near.iter().map(|n| n.1).enumerate().min_by(|a, b| a.1.total_cmp(&b.1))?;
        if self.at.iter().any(|q| norm(sub(*q, p)) <= gap) {
            return None;
        }
        let old = self.facets.get(k).copied()?;
        self.take(k);
        self.push(t, p);
        Some(CloudChange::Replaced(old))
    }

    /// The cloud's facets that `keep` says are still the region's; the rest taken out (returned).
    pub fn retain(&mut self, keep: impl Fn(usize) -> bool) -> Vec<usize> {
        let mut gone = Vec::new();
        let mut k = 0;
        while k < self.facets.len() {
            if keep(self.facets[k]) {
                k += 1;
            } else {
                gone.push(self.facets[k]);
                self.take(k);
            }
        }
        gone
    }

    /// The bytes it holds.
    pub fn bytes(&self) -> usize {
        self.facets.capacity() * size_of::<usize>() + self.at.capacity() * size_of::<V3>() + self.near.capacity() * size_of::<(usize, f64)>()
    }
}

/// How a set of facets (a cloud's, mostly) spreads, for telling at a glance which kinds of surface it cannot lie on:
/// see the rules on its methods.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spread {
    /// The facets summed.
    pub count: usize,
    /// The corners' spread along their three principal axes: the root of each eigenvalue of their covariance,
    /// ascending (the last: along the set's length; the first: across its thickness).
    pub axes: [f64; 3],
    /// The farthest corner from the corners' best plane (through their mean, across the first axis).
    pub bulge: f64,
    /// The facets' normals' second moment's eigenvalues, ascending (summing to 1): one near 1 and two near 0, the
    /// normals all parallel (a plane); one near 0, they lie round a great circle (a cylinder, about its axis);
    /// none near 0, they spread every way (a sphere, a torus, a cone's apex region).
    pub normals: [f64; 3],
}

impl Spread {
    /// The spread of `facets` of `mesh` (degenerate facets' normals left out). Default once the watch says to stop.
    pub fn of(mesh: &Mesh, facets: &[usize], watch: &Watch) -> Spread {
        let mut n = 0.0f64;
        let mut mean = [0.0; 3];
        let corners = |t: usize| (0..3).map(move |k| mesh.corner(t, k));
        for &t in watch.watched(facets) {
            for c in corners(t) {
                n += 1.0;
                for a in 0..3 {
                    mean[a] += c[a];
                }
            }
        }
        if n == 0.0 || watch.stopped() {
            return Spread::default();
        }
        mean = mean.map(|m| m / n);
        let (mut cov, mut nn, mut faces) = ([0.0f64; 6], [0.0f64; 6], 0.0f64);
        let add = |m: &mut [f64; 6], v: V3, w: f64| {
            let k = [(0, 0), (0, 1), (0, 2), (1, 1), (1, 2), (2, 2)];
            for (i, &(a, b)) in k.iter().enumerate() {
                m[i] += w * v[a] * v[b];
            }
        };
        for &t in watch.watched(facets) {
            for c in corners(t) {
                add(&mut cov, sub(c, mean), 1.0 / n);
            }
            if !mesh.degenerate.get(t).copied().unwrap_or(true)
                && let Some(&v) = mesh.normals.get(t)
            {
                add(&mut nn, v, 1.0);
                faces += 1.0;
            }
        }
        let (values, vectors) = eigen3(cov);
        let across = vectors[0];
        let mut bulge = 0.0f64;
        for &t in watch.watched(facets) {
            for c in corners(t) {
                bulge = bulge.max(dot(sub(c, mean), across).abs());
            }
        }
        let normals = if faces > 0.0 { eigen3(nn.map(|x| x / faces)).0 } else { [0.0; 3] };
        Spread { count: facets.len(), axes: values.map(|v| v.max(0.0).sqrt()), bulge, normals }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // a grid of `n` x `n` unit squares in z = 0, two facets each
    fn grid(n: usize) -> Mesh {
        let mut p = Vec::new();
        for i in 0..n {
            for j in 0..n {
                let (x, y) = (i as f64, j as f64);
                p.extend_from_slice(&[x, y, 0.0, x + 1.0, y, 0.0, x + 1.0, y + 1.0, 0.0]);
                p.extend_from_slice(&[x, y, 0.0, x + 1.0, y + 1.0, 0.0, x, y + 1.0, 0.0]);
            }
        }
        Mesh::new(p).unwrap()
    }

    #[test]
    fn a_small_region_gives_every_facet() {
        let m = grid(2);
        let all: Vec<usize> = (0..m.count).collect();
        let c = Cloud::build(&m, &all, &Watch::none());
        assert_eq!(c.facets.len(), 8);
    }

    #[test]
    fn the_cap_follows_the_region_size() {
        // 2 x 16 x 16 = 512 facets: 32 points; 2 x 17 x 17 = 578: 64
        let m = grid(16);
        let all: Vec<usize> = (0..m.count).collect();
        assert_eq!(Cloud::build(&m, &all, &Watch::none()).facets.len(), CLOUD_SMALL);
        let m = grid(17);
        let all: Vec<usize> = (0..m.count).collect();
        assert_eq!(Cloud::build(&m, &all, &Watch::none()).facets.len(), CLOUD_LARGE);
    }

    #[test]
    fn the_points_spread_evenly() {
        // 32 points over a 16 x 16 square: every facet within the spacing of one, and no two closer than it
        let m = grid(16);
        let all: Vec<usize> = (0..m.count).collect();
        let c = Cloud::build(&m, &all, &Watch::none());
        let d = |a: usize, b: usize| norm(sub(m.centroids[a], m.centroids[b]));
        let gap = c.spacing();
        assert!(gap > 1.0 && gap < 5.0, "{gap}");
        for &t in &all {
            assert!(c.facets.iter().any(|&u| d(t, u) <= 2.0 * gap + 1e-9));
        }
    }

    #[test]
    fn the_cloud_spreads_out_after_a_growing_region() {
        // facets joining in rows from one corner of a 16 x 16 square: the first 32 fill the cloud bunched in the
        // first row; the rest move it out over the square, its closest gap widening
        let m = grid(16);
        let mut order: Vec<usize> = (0..m.count).collect();
        order.sort_by(|&a, &b| m.centroids[a][0].total_cmp(&m.centroids[b][0]).then(m.centroids[a][1].total_cmp(&m.centroids[b][1])));
        let mut c = Cloud::default();
        let mut bunched = 0.0;
        for (n, &t) in order.iter().enumerate() {
            c.offer(&m, t, n + 1);
            if n + 1 == CLOUD_SMALL {
                bunched = c.spacing();
            }
        }
        assert_eq!(c.facets.len(), CLOUD_SMALL);
        assert!(c.spacing() > 3.0 * bunched, "{bunched} -> {}", c.spacing());
        // every quarter of the square has points
        for (x, y) in [(0.0, 0.0), (8.0, 0.0), (0.0, 8.0), (8.0, 8.0)] {
            let inside = |t: &usize| (x..x + 8.0).contains(&m.centroids[*t][0]) && (y..y + 8.0).contains(&m.centroids[*t][1]);
            assert!(c.facets.iter().any(inside), "none in the quarter at {x}, {y}");
        }
    }

    #[test]
    fn a_point_taken_out_leaves_its_neighbours_their_nearest() {
        let m = grid(4);
        let all: Vec<usize> = (0..m.count).collect();
        let mut c = Cloud::build(&m, &all, &Watch::none());
        let gone = c.facets[3];
        c.retain(|t| t != gone);
        for (k, &(j, d)) in c.near.iter().enumerate() {
            let best = c.at.iter().enumerate().filter(|&(i, _)| i != k).map(|(_, q)| norm(sub(*q, c.at[k]))).fold(f64::INFINITY, f64::min);
            assert!(j < c.at.len() && (d - best).abs() < 1e-12);
        }
    }

    #[test]
    fn two_clouds_merge_into_one_spread_over_both() {
        // the two halves of a 16 x 16 square, each its own cloud: the merged one at most 32 of their points, from
        // both halves
        let m = grid(16);
        let (left, right): (Vec<usize>, Vec<usize>) = (0..m.count).partition(|&t| m.centroids[t][0] < 8.0);
        let (a, b) = (Cloud::build(&m, &left, &Watch::none()), Cloud::build(&m, &right, &Watch::none()));
        let c = Cloud::merged(&m, &a, &b, m.count, &Watch::none());
        assert_eq!(c.facets.len(), CLOUD_SMALL);
        assert!(c.facets.iter().any(|t| left.contains(t)) && c.facets.iter().any(|t| right.contains(t)));
        assert!(c.facets.iter().all(|t| a.facets.contains(t) || b.facets.contains(t)));
    }
}
