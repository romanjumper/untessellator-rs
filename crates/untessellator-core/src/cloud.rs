//! A region's sparse cloud: a few of its facets spread as evenly as they can be over it, for fitting and testing the
//! region cheaply as it grows or merges (a fit on the cloud's facets, their corners and normals, stands for the
//! region's whole extent, not only where it is densely faceted).
//!
//! The cloud is picked by farthest-point sampling on the facets' centroids ([`Cloud::build`]): from a first facet,
//! each next one the facet farthest from every one picked, until [`cap`] are picked; its spacing is how far the
//! farthest facet left lies from every point (every facet of the region lies that near a point, and no two points lie
//! nearer each other). As the
//! region grows, a facet that joins farther than the spacing from every point is added ([`Cloud::offer`]) while the
//! cloud is under its cap; the owner builds it again over the region's facets as they double, so the points spread
//! again over all of it.

use super::geom::{V3, norm, sub};
use super::mesh::Mesh;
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

/// A region's sparse cloud: its facets, and the spacing they were picked at.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cloud {
    /// The facets picked, in the order picked (the first: the one the sampling started from).
    pub facets: Vec<usize>,
    /// How far the farthest facet of the region lay from every point when built (0: every facet picked).
    pub spacing: f64,
    /// How many facets the region had when the cloud was last built.
    pub built_at: usize,
}

impl Cloud {
    /// The cloud of the region of `facets` (of `mesh`): [`cap`] of them at most, by farthest-point sampling on their
    /// centroids from the first. Empty once the watch says to stop.
    pub fn build(mesh: &Mesh, facets: &[usize], watch: &Watch) -> Cloud {
        Cloud::sample(mesh, facets, cap(facets.len()), facets.len(), watch)
    }

    /// The cloud of two regions joined (of `count` facets in all), picked from their two clouds alone (as evenly as
    /// they let it, at no cost of the region's size): the owner builds it over all the facets again once they double.
    pub fn merged(mesh: &Mesh, a: &Cloud, b: &Cloud, count: usize, watch: &Watch) -> Cloud {
        let mut both = a.facets.clone();
        both.extend(b.facets.iter().copied().filter(|t| !a.facets.contains(t)));
        let mut c = Cloud::sample(mesh, &both, cap(count), count, watch);
        c.built_at = a.built_at.max(b.built_at).max(1);
        // the facets between the points lie as far as either cloud let them
        c.spacing = c.spacing.max(a.spacing).max(b.spacing);
        c
    }

    /// At most `most` of `facets`, by farthest-point sampling on their centroids from the first; built at `count`.
    fn sample(mesh: &Mesh, facets: &[usize], most: usize, count: usize, watch: &Watch) -> Cloud {
        let at: Vec<V3> = watch.watched(facets).filter_map(|&t| mesh.centroids.get(t).copied()).collect();
        let most = most.min(at.len());
        let mut cloud = Cloud { facets: Vec::with_capacity(most), spacing: 0.0, built_at: count };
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
            let p = at[pick];
            cloud.facets.push(facets[pick]);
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
            cloud.spacing = far;
            pick = next;
        }
        // every facet picked: none lies off a point
        if cloud.facets.len() == at.len() {
            cloud.spacing = 0.0;
        }
        cloud
    }

    /// Facet `t` joined the region (of `count` facets now): added to the cloud when it is under its cap and `t` lies
    /// farther than the spacing from every point. Returns whether it was added.
    pub fn offer(&mut self, mesh: &Mesh, t: usize, count: usize) -> bool {
        let Some(&p) = mesh.centroids.get(t) else { return false };
        if self.facets.len() >= cap(count) || self.facets.contains(&t) {
            return false;
        }
        let far = self.facets.iter().filter_map(|&u| mesh.centroids.get(u)).all(|&q| norm(sub(q, p)) > self.spacing);
        if far {
            self.facets.push(t);
        }
        far
    }

    /// The cloud's facets that `keep` says are still the region's; the rest dropped.
    pub fn retain(&mut self, keep: impl Fn(usize) -> bool) {
        self.facets.retain(|&t| keep(t));
    }

    /// The bytes it holds.
    pub fn bytes(&self) -> usize {
        self.facets.capacity() * size_of::<usize>()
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
        assert_eq!(c.spacing, 0.0);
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
        assert!(c.spacing > 1.0 && c.spacing < 5.0, "{}", c.spacing);
        let d = |a: usize, b: usize| norm(sub(m.centroids[a], m.centroids[b]));
        for &t in &all {
            assert!(c.facets.iter().any(|&u| d(t, u) <= c.spacing + 1e-9));
        }
        for (k, &a) in c.facets.iter().enumerate() {
            for &b in &c.facets[k + 1..] {
                assert!(d(a, b) >= c.spacing - 1e-9);
            }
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

    #[test]
    fn a_far_facet_joins_a_near_one_does_not() {
        let m = grid(4);
        let mut c = Cloud::build(&m, &[0, 1, 2, 3], &Watch::none());
        assert_eq!(c.facets.len(), 4);
        c.spacing = 1.0;
        // facet 31: the far corner square; facet 0 is in already
        assert!(c.offer(&m, 31, 5));
        assert!(!c.offer(&m, 0, 5));
        c.retain(|t| t != 31);
        assert!(!c.facets.contains(&31));
    }
}
