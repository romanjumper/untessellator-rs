//! THE CLEANUP OF THE NG LOOP (painting::surfaces_ng, after its walks): a region whose facets another region holds every one
//! of adds nothing to the painting, and goes. Of two holding the same facets the one found first stays.

use super::super::watch::{Error, Watch};
use super::Region;

/// `regions` without those another covers: whose every facet one other region holds, larger or, as large, found earlier
/// (so of several alike one stays, and a region is never dropped for one dropped itself: covering passes on). `facets`: the
/// mesh's count.
///
/// # Errors
/// Error::Cancelled once `watch` says so; Error::OverQuota past its memory quota.
pub fn uncovered(regions: Vec<Region>, facets: usize, watch: &Watch) -> Result<Vec<Region>, Error> {
    // each facet's regions, as one list: where each facet's begin, then the regions
    let held: usize = watch.watched(&regions).map(|v| v.support.len()).sum();
    let mut charge = watch.charge("the NG cleanup: each facet's regions");
    charge.set((facets + 1 + held + regions.len()) * std::mem::size_of::<usize>());
    watch.check()?;
    let mut start = vec![0usize; facets + 1];
    for v in watch.watched(&regions) {
        for &t in watch.watched(&v.support) {
            if let Some(n) = start.get_mut(t + 1) {
                *n += 1;
            }
        }
    }
    for t in watch.indices(facets) {
        start[t + 1] += start[t];
    }
    let mut next = start.clone();
    let mut holders = vec![usize::MAX; held];
    for (r, v) in watch.watched(regions.iter().enumerate()) {
        for &t in watch.watched(&v.support) {
            if let Some(at) = next.get_mut(t) {
                if let Some(slot) = holders.get_mut(*at) {
                    *slot = r;
                }
                *at += 1;
            }
        }
    }
    watch.check()?;
    let of = |t: usize| start.get(t).zip(start.get(t + 1)).and_then(|(&a, &b)| holders.get(a..b)).unwrap_or(&[]);
    // whether region `j` outranks `i`: larger, or as large and found earlier
    let outranks = |j: usize, i: usize| {
        let (a, b) = (regions[j].support.len(), regions[i].support.len());
        a > b || (a == b && j < i)
    };
    let covered: Vec<bool> = watch
        .watched(regions.iter().enumerate())
        .map(|(i, v)| {
            let Some(&first) = v.support.first() else { return false };
            of(first).iter().any(|&j| j != i && outranks(j, i) && watch.watched(&v.support).all(|&t| of(t).contains(&j)))
        })
        .collect();
    watch.check()?;
    Ok(regions.into_iter().zip(covered).filter(|(_, c)| !c).map(|(v, _)| v).collect())
}

#[cfg(test)]
mod tests {
    use super::super::super::surface::Surface;
    use super::*;

    fn region(support: Vec<usize>) -> Region {
        let surface = Surface::Plane { origin: [0.0; 3], normal: [0.0, 0.0, 1.0] };
        Region { surface, support, tol: 0.01, kept: false, cloud: Vec::new(), weak: false }
    }

    fn kept(regions: Vec<Vec<usize>>) -> Vec<Vec<usize>> {
        let regions = regions.into_iter().map(region).collect();
        uncovered(regions, 10, &Watch::none()).unwrap().into_iter().map(|v| v.support).collect()
    }

    /// One whose every facet another holds goes, whichever came first; one partly held stays; of the same facets twice,
    /// the first stays.
    #[test]
    fn a_region_another_covers_goes() {
        assert_eq!(kept(vec![vec![1, 2], vec![0, 1, 2, 3]]), vec![vec![0, 1, 2, 3]]);
        assert_eq!(kept(vec![vec![0, 1, 2, 3], vec![1, 2]]), vec![vec![0, 1, 2, 3]]);
        assert_eq!(kept(vec![vec![0, 1, 2], vec![2, 3, 4]]), vec![vec![0, 1, 2], vec![2, 3, 4]]);
        assert_eq!(kept(vec![vec![4, 5], vec![4, 5]]), vec![vec![4, 5]]);
        // nested three deep, the middle one dropped too: the outermost covers all
        assert_eq!(kept(vec![vec![3], vec![2, 3], vec![1, 2, 3]]), vec![vec![1, 2, 3]]);
    }

    /// Covered by two together, by neither alone: it stays.
    #[test]
    fn a_region_two_others_cover_between_them_stays() {
        assert_eq!(kept(vec![vec![0, 1, 2], vec![2, 3, 4], vec![2, 3]]).len(), 2);
        assert_eq!(kept(vec![vec![0, 1], vec![2, 3], vec![1, 2]]).len(), 3);
    }
}
