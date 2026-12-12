//! The facets of a region no plane holds, painted into fills of alike facets ([`paint`]): from the largest facet left,
//! a fill takes the facets beside it (left, in the region), the most alike first (its score against the facet it is
//! reached from), across no wall (a bend of Settings::wall or more), and none less alike than Settings::stop; then the
//! next fill from the largest facet still left, until every one is in a fill. A sliver (a facet narrower than the
//! reach: a seam of no width, where a quad was split unevenly) is stepped over: it is scored by how alike the facets
//! beyond it are to the facet the fill reached it from, and the facets beyond scored against that facet, not it.
//! With a fit ([`paint_fitted`]), each fill, once grown, is fitted and grown on its surface (any facet on it, however
//! unlike, across no wall), fitted again and grown, before the next seed starts a fill (the viewer's game's rounds).
//! As in the viewer's game, no pocket is taken in: a facet left inside a fill, unlike it and on none of its surface,
//! starts a fill of its own (the passes claim it later).

use super::super::mesh::Mesh;
use super::super::plane_detection::Plane;
use super::super::watch::{Error, Watch, vec_bytes};
use super::Settings;
use super::similarity::{bend, score};
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// A fill: its facets in the order taken (the first its seed) and each one's score (the seed's 1).
#[derive(Clone, Debug, PartialEq)]
pub struct Fill {
    pub facets: Vec<usize>,
    pub scores: Vec<f64>,
}

/// How many times at most a fill is fitted again and grown on its surface ([`paint_fitted`]).
pub const REFITS: usize = 10;

/// The facets of `facets` (a region of `mesh`) on none of `planes`, painted into fills; degenerate facets and those
/// off the mesh left out. Empty once the watch says to stop.
///
/// # Errors
/// Error::Cancelled once `watch` says so; Error::Refused past its memory quota.
pub fn paint(mesh: &Mesh, facets: &[usize], planes: &[Plane], settings: &Settings, watch: &Watch) -> Result<Vec<Fill>, Error> {
    let fills = paint_fitted(mesh, facets, planes, settings, |_: &[usize]| None::<()>, |_: &(), _| true, watch)?;
    Ok(fills.into_iter().map(|(f, _)| f).collect())
}

/// The facets of `facets` painted into fills as [`paint`] does, each fill, once grown by likeness, fitted (`fit`: a
/// surface holding its facets, or none) and grown on: from each of its facets, across no wall, any facet left that lies
/// on its surface (`on`), however unlike; then fitted again on all of them and grown on, up to REFITS times, until a fit
/// fails or it grows no more. Only then does the next seed start a fill: a fill on a surface takes what lies on it
/// before a fill seeded beside it can. Each fill with the surface it last grew on (none if it was never fitted).
///
/// # Errors
/// Error::Cancelled once `watch` says so; Error::Refused past its memory quota.
pub fn paint_fitted<S>(
    mesh: &Mesh,
    facets: &[usize],
    planes: &[Plane],
    settings: &Settings,
    mut fit: impl FnMut(&[usize]) -> Option<S>,
    on: impl Fn(&S, usize) -> bool,
    watch: &Watch,
) -> Result<Vec<(Fill, Option<S>)>, Error> {
    // each facet: left (in the region, on no plane, in no fill yet) or not
    let mut left = vec![false; mesh.count];
    let mut held = watch.charge("similarity: the pocket fills");
    for (i, &t) in watch.watched(facets.iter().enumerate()) {
        held.at(i, || vec_bytes(&left));
        if t < mesh.count && !mesh.degenerate[t] {
            left[t] = true;
        }
    }
    for p in watch.watched(planes) {
        for &t in watch.watched(&p.facets) {
            if let Some(x) = left.get_mut(t) {
                *x = false;
            }
        }
    }
    let mut order: Vec<usize> = watch.watched(facets).copied().filter(|&t| left.get(t) == Some(&true)).collect();
    order.sort_unstable_by(|&a, &b| mesh.areas[b].total_cmp(&mesh.areas[a]).then(a.cmp(&b)));
    order.dedup();
    watch.check()?;
    let mut fills: Vec<Fill> = Vec::new();
    // each fill's surface, as fitted last
    let mut surfaces: Vec<Option<S>> = Vec::new();
    // each facet taken stands for itself; a sliver for the facet the fill reached it from (as that one stands)
    let reach = settings.reach(mesh);
    let sliver = |t: usize| is_sliver(mesh, t, reach);
    let mut proxy = vec![usize::MAX; mesh.count];
    held.at(0, || vec_bytes(&left) + vec_bytes(&proxy));
    // the border: (score, first reached first, facet, the facet it is scored against); scores are 0 to 1, so their
    // bits order as they do
    let mut border: BinaryHeap<(u64, Reverse<u64>, usize, usize)> = BinaryHeap::new();
    let mut reached = 0u64;
    for &seed in watch.watched(&order) {
        if !left[seed] {
            continue;
        }
        left[seed] = false;
        proxy[seed] = seed;
        let mut fill = Fill { facets: vec![seed], scores: vec![1.0] };
        border.clear();
        let mut offer = |t: usize, p: usize, border: &mut BinaryHeap<(u64, Reverse<u64>, usize, usize)>, left: &[bool]| {
            for e in &mesh.adjacency[t] {
                let u = e.neighbor;
                if left.get(u) != Some(&true) || bend(mesh, t, u) >= settings.wall {
                    continue;
                }
                // a sliver: as alike as the best facet beyond it (left, no sliver, no wall) is to the facet `p`
                let s = if sliver(u) {
                    let beyond = mesh.adjacency[u].iter().map(|e| e.neighbor);
                    let beyond = beyond.filter(|&v| v != t && left.get(v) == Some(&true) && !sliver(v) && bend(mesh, u, v) < settings.wall);
                    beyond.map(|v| score(mesh, p, v)).fold(0.0, f64::max)
                } else {
                    score(mesh, p, u)
                };
                border.push((s.to_bits(), Reverse(reached), u, p));
                reached += 1;
            }
        };
        offer(seed, seed, &mut border, &left);
        while let Some((bits, _, u, p)) = border.pop() {
            if watch.ticks(1) {
                break;
            }
            let s = f64::from_bits(bits);
            if !left[u] || s < settings.stop {
                continue;
            }
            left[u] = false;
            proxy[u] = if sliver(u) { p } else { u };
            fill.facets.push(u);
            fill.scores.push(s);
            offer(u, proxy[u], &mut border, &left);
        }
        // fitted, and grown on its surface from all its facets: any facet on it, however unlike; again while it grows
        let mut surface = None;
        for _ in 0..REFITS {
            if watch.stopped() {
                break;
            }
            let Some(s) = fit(&fill.facets) else { break };
            let before = fill.facets.len();
            border.clear();
            for i in watch.indices(before) {
                let t = fill.facets[i];
                offer(t, proxy[t], &mut border, &left);
            }
            while let Some((bits, _, u, p)) = border.pop() {
                if watch.ticks(1) {
                    break;
                }
                if !left[u] || !on(&s, u) {
                    continue;
                }
                left[u] = false;
                proxy[u] = if sliver(u) { p } else { u };
                fill.facets.push(u);
                fill.scores.push(f64::from_bits(bits));
                offer(u, proxy[u], &mut border, &left);
            }
            surface = Some(s);
            if fill.facets.len() == before {
                break;
            }
        }
        held.at(fills.len(), || vec_bytes(&left) + vec_bytes(&proxy) + fills.iter().map(|f| vec_bytes(&f.facets) * 2).sum::<usize>());
        if watch.stopped() {
            return Ok(Vec::new());
        }
        fills.push(fill);
        surfaces.push(surface);
    }
    watch.check()?;
    Ok(fills.into_iter().zip(surfaces).filter(|(f, _)| !f.facets.is_empty()).collect())
}

/// Whether facet `t` is a sliver: narrower than `reach` (twice its area over its longest side), with some length.
pub fn is_sliver(mesh: &Mesh, t: usize, reach: f64) -> bool {
    let long = super::similarity::sides(mesh, t)[2];
    long > reach && mesh.areas.get(t).is_some_and(|&a| 2.0 * a / long < reach)
}

#[cfg(test)]
mod tests {
    use super::*;

    // a strip of four unit squares along x (eight facets), then a large facet beside its end, in the same plane
    fn strip() -> Mesh {
        let mut p = Vec::new();
        for i in 0..4 {
            let x = i as f64;
            p.extend_from_slice(&[x, 0.0, 0.0, x + 1.0, 0.0, 0.0, x + 1.0, 1.0, 0.0]);
            p.extend_from_slice(&[x, 0.0, 0.0, x + 1.0, 1.0, 0.0, x, 1.0, 0.0]);
        }
        p.extend_from_slice(&[4.0, 0.0, 0.0, 9.0, 0.5, 0.0, 4.0, 1.0, 0.0]);
        Mesh::new(p).unwrap()
    }

    #[test]
    fn alike_facets_fill_together() {
        let m = strip();
        let all: Vec<usize> = (0..m.count).collect();
        let fills = paint(&m, &all, &[], &Settings::default(), &Watch::none()).unwrap();
        // the large facet alone (it seeds first), the strip's eight in one fill
        assert_eq!(fills.len(), 2);
        assert_eq!(fills[0].facets, vec![8]);
        assert_eq!(fills[1].facets.len(), 8);
        assert!(fills[1].scores.iter().all(|&s| s >= 0.7));
    }

    #[test]
    fn a_planes_facets_are_left_out() {
        let m = strip();
        let all: Vec<usize> = (0..m.count).collect();
        let plane = Plane { facets: vec![0, 1, 2, 3], normal: [0.0, 0.0, 1.0], point: [0.0; 3] };
        let fills = paint(&m, &all, &[plane], &Settings::default(), &Watch::none()).unwrap();
        assert_eq!(fills.iter().map(|f| f.facets.len()).sum::<usize>(), 5);
    }

    #[test]
    fn a_fitted_fill_grows_on_its_surface_past_unlike_facets() {
        // the large facet seeds first, alone by likeness; once fitted (the plane all lie on) it takes the strip too,
        // however unlike, before the strip seeds a fill of its own
        let m = strip();
        let all: Vec<usize> = (0..m.count).collect();
        let fit = |facets: &[usize]| Some(facets.len());
        let fills = paint_fitted(&m, &all, &[], &Settings::default(), fit, |_: &usize, _| true, &Watch::none()).unwrap();
        assert_eq!(fills.len(), 1);
        assert_eq!(fills[0].0.facets.len(), 9);
        // fitted on its one facet, then on all nine (grown no more): the last fit on nine
        assert_eq!(fills[0].1, Some(9));
    }

    #[test]
    fn a_fill_grows_only_on_facets_on_its_surface() {
        // a surface holding the large facet and the strip's last square alone: the fill stops there
        let m = strip();
        let all: Vec<usize> = (0..m.count).collect();
        let on = |_: &(), t: usize| t >= 6;
        let fills = paint_fitted(&m, &all, &[], &Settings::default(), |_: &[usize]| Some(()), on, &Watch::none()).unwrap();
        let mut first = fills[0].0.facets.clone();
        first.sort_unstable();
        assert_eq!(first, vec![6, 7, 8]);
    }
}

#[cfg(test)]
mod examples {
    use super::super::examples::{PATCH_2577, PATCH_2577_FACET};
    use super::*;

    /// The fill holding facet `t`.
    fn fill_of(fills: &[Fill], t: usize) -> Option<usize> {
        fills.iter().position(|f| f.facets.contains(&t))
    }

    /// Facet 2577 of 1.stl and its three neighbours, all in one fill.
    fn with_its_neighbours(settings: &Settings) {
        let m = Mesh::new(PATCH_2577.to_vec()).unwrap();
        let all: Vec<usize> = (0..m.count).collect();
        let fills = paint(&m, &all, &[], settings, &Watch::none()).unwrap();
        let t = PATCH_2577_FACET;
        let home = fill_of(&fills, t);
        assert!(home.is_some());
        assert_eq!(m.adjacency[t].len(), 3);
        for e in &m.adjacency[t] {
            assert_eq!(fill_of(&fills, e.neighbor), home, "facet {t}'s neighbour {} in another fill", e.neighbor);
        }
    }

    #[test]
    fn a_facet_the_fill_surrounds_is_in_it() {
        // taken by likeness: one neighbour scores 0.79, past the stop
        with_its_neighbours(&Settings::default());
    }
}

#[cfg(test)]
mod rows {
    use super::super::examples::{PATCH_51, PATCH_51_PAIR, PATCH_51_REACH};
    use super::*;

    #[test]
    fn a_fill_takes_the_wider_row_of_an_unevenly_cut_arc() {
        let m = Mesh::new(PATCH_51.to_vec()).unwrap();
        let s = Settings { reach: Some(PATCH_51_REACH), ..Settings::default() };
        let all: Vec<usize> = (0..m.count).collect();
        let fills = paint(&m, &all, &[], &s, &Watch::none()).unwrap();
        let of = |t: usize| fills.iter().position(|f| f.facets.contains(&t));
        let [wide, narrow] = PATCH_51_PAIR;
        assert!(of(narrow).is_some());
        assert_eq!(of(wide), of(narrow));
    }
}

#[cfg(test)]
mod slivers {
    use super::super::examples::{PATCH_17651, PATCH_17651_REACH, PATCH_17651_SIDES, PATCH_17651_SLIVER};
    use super::*;

    #[test]
    fn a_fill_steps_over_a_sliver() {
        // the reach on the whole part (its tolerance by its diagonal), not on the patch cut from it
        let m = Mesh::new(PATCH_17651.to_vec()).unwrap();
        let s = Settings { reach: Some(PATCH_17651_REACH), ..Settings::default() };
        let [a, b] = PATCH_17651_SIDES;
        assert!(is_sliver(&m, PATCH_17651_SLIVER, s.reach(&m)));
        assert!(!is_sliver(&m, a, s.reach(&m)) && !is_sliver(&m, b, s.reach(&m)));
        // as long as they are, the sliver is alike them (its width aside: measured against their length)
        assert!(score(&m, a, PATCH_17651_SLIVER) > s.stop && score(&m, a, b) > 0.9);
        let all: Vec<usize> = (0..m.count).collect();
        let fills = paint(&m, &all, &[], &s, &Watch::none()).unwrap();
        let of = |t: usize| fills.iter().position(|f| f.facets.contains(&t));
        assert!(of(a).is_some());
        assert_eq!(of(PATCH_17651_SLIVER), of(a));
        assert_eq!(of(b), of(a));
    }

    #[test]
    fn no_sliver_at_the_patchs_own_reach() {
        // narrower than the part's reach, wider than the patch's: no sliver there, yet the fill takes it, alike its
        // neighbours by their length
        let m = Mesh::new(PATCH_17651.to_vec()).unwrap();
        let s = Settings::default();
        assert!(!is_sliver(&m, PATCH_17651_SLIVER, s.reach(&m)));
        let all: Vec<usize> = (0..m.count).collect();
        let fills = paint(&m, &all, &[], &s, &Watch::none()).unwrap();
        let of = |t: usize| fills.iter().position(|f| f.facets.contains(&t));
        let [a, b] = PATCH_17651_SIDES;
        assert_eq!(of(PATCH_17651_SLIVER), of(a));
        assert_eq!(of(b), of(a));
    }
}
