//! BARRIERS: edges of the mesh no NG walk steps across ([`ExplorerNg::barriers`]). Where two surfaces meet smoothly the
//! facets show no border between them, and a walk from one may hold facets of the other; a caller that knows the border
//! (a person who drew it) gives its edges, each as the two facets it lies between, and a walk stops at them as at
//! another region's facets. A barrier shuts the edge, not the facets beside it: a walk still reaches a facet behind it
//! round the barrier's end, over any edge left open, so a barrier parts two surfaces where it runs from one border of
//! theirs to another, or closes on itself.

use super::super::watch::vec_bytes;
use super::*;

/// The edges of one mesh shut to the walks.
#[derive(Clone, Debug, Default)]
pub struct Barriers {
    /// Each facet's neighbours across a shut edge: bit `k` for the `k`-th in Mesh::adjacency's list. Empty: none shut.
    shut: Vec<u8>,
    /// How many of the pairs given were neighbours: the edges shut.
    edges: usize,
}

impl Barriers {
    /// The barriers of `mesh` between the two facets of each of `pairs`. A pair that shares no edge of the mesh (no
    /// neighbours, no facets of it, one facet twice) shuts nothing; one given twice counts once ([`Barriers::edges`]).
    ///
    /// # Errors
    /// Error::Cancelled once `watch` says so; Error::OverQuota past its memory quota.
    pub fn new(mesh: &Mesh, pairs: &[(usize, usize)], watch: &Watch) -> Result<Barriers, Error> {
        let mut held = watch.charge("the barriers");
        if held.set(mesh.count) {
            watch.check()?;
        }
        let mut shut = vec![0u8; mesh.count];
        let mut edges = 0;
        for &(a, b) in watch.watched(pairs) {
            if a == b {
                continue;
            }
            let mut found = false;
            for (g, other) in [(a, b), (b, a)] {
                let (Some(near), Some(mask)) = (mesh.adjacency.get(g), shut.get_mut(g)) else { continue };
                // a facet has three edges; were two of them the same neighbour's, both shut
                for (k, e) in near.iter().enumerate().take(u8::BITS as usize) {
                    if e.neighbor == other && *mask >> k & 1 == 0 {
                        *mask |= 1 << k;
                        found = true;
                    }
                }
            }
            edges += usize::from(found);
        }
        // stopped: some pairs were not read
        watch.check()?;
        Ok(Barriers { shut, edges })
    }

    /// How many edges are shut.
    pub fn edges(&self) -> usize {
        self.edges
    }

    /// The bytes it holds (see watch.rs, the ledger): the NG loop counts them with the mesh's.
    pub fn bytes(&self) -> usize {
        vec_bytes(&self.shut)
    }

    /// Whether the edge from facet `g` to its `k`-th neighbour (Mesh::adjacency's list) is shut.
    pub fn shut(&self, g: usize, k: usize) -> bool {
        k < u8::BITS as usize && self.shut.get(g).is_some_and(|mask| mask >> k & 1 == 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A flat strip of `n` squares along x, each two facets (2i and 2i + 1): 2i + 1 lies beside 2i and beside 2i + 2.
    fn strip(n: usize) -> Mesh {
        let mut p = Vec::new();
        for i in 0..n {
            let (x0, x1) = (i as f64, i as f64 + 1.0);
            p.extend([x0, 0.0, 0.0, x1, 0.0, 0.0, x0, 1.0, 0.0]);
            p.extend([x1, 0.0, 0.0, x1, 1.0, 0.0, x0, 1.0, 0.0]);
        }
        Mesh::new(p).unwrap()
    }

    #[test]
    fn an_edge_is_shut_from_both_its_facets_and_no_other() {
        let m = strip(3);
        let b = Barriers::new(&m, &[(1, 2)], &Watch::none()).unwrap();
        assert_eq!(b.edges(), 1);
        for (g, near) in m.adjacency.iter().enumerate() {
            for (k, e) in near.iter().enumerate() {
                let between = (g, e.neighbor) == (1, 2) || (g, e.neighbor) == (2, 1);
                assert_eq!(b.shut(g, k), between, "facet {g} to {}", e.neighbor);
            }
        }
        assert!(!b.shut(m.count, 0) && !b.shut(0, 64), "past the mesh, past a facet's edges: open");
    }

    #[test]
    fn what_is_no_edge_of_the_mesh_shuts_nothing() {
        let m = strip(3);
        // not neighbours, one facet twice, no facet of the mesh; and the same edge given twice, either way round
        let b = Barriers::new(&m, &[(0, 4), (3, 3), (2, 99), (99, 98), (1, 2), (2, 1)], &Watch::none()).unwrap();
        assert_eq!(b.edges(), 1);
        let none = Barriers::new(&m, &[], &Watch::none()).unwrap();
        assert_eq!(none.edges(), 0);
        assert!((0..m.count).all(|g| (0..3).all(|k| !none.shut(g, k))));
        assert!(!Barriers::default().shut(0, 0));
    }

    #[test]
    fn stopped_it_gives_none() {
        let m = strip(3);
        let stop = || true;
        assert!(matches!(Barriers::new(&m, &[(1, 2)], &Watch::new(&stop, &|_| {})), Err(Error::Cancelled)));
    }
}
