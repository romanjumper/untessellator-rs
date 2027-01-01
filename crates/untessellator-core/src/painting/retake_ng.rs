//! THE RETAKING OF THE NG LOOP (painting::surfaces_ng, as each walk's region is added): facets go back from a region
//! painted before to the surface they were cut from. A walk begun where two surfaces meet, no more than a few facets of
//! either near it, may win a loose surface lying across both, within the tolerance of each and on neither. The walk that
//! finds one of the two after it stops at those facets, though they lie on its surface as closely as its own do.
//!
//! So a region whose facets lie on it many times closer (TIGHTER) than another's do on theirs takes of that one the facets
//! it reaches from its own, smoothly, that lie on it as closely (AS_CLOSE) and along it (proof_ng::along_miss, the walk's own test). How closely a whole
//! region fits decides, not one facet, which may lie near any surface by chance; where the mesh is noisy both fit as
//! loosely, and nothing goes.
//!
//! No plane takes from a plane: one that holds the facets of both within its tolerance is one flat face, and its steps,
//! lower than that, are no reason for a longer outline. A loose surface across two faces bends from one to the other.
//!
//! A narrow round cut in strips many times longer than wide may have some read by themselves: one lies on toruses of many
//! axes, and on a sphere or a cylinder nearly as well. They fit as closely as the round itself does. So a torus also takes
//! a region beside it that lies on it whole, as closely and along it (held), but no plane: a flat across a round's end
//! has all its corners on its rim.
//!
//! Such a torus may hold needles of that flat too, between corners of the circle the two touch along: their corners lie on
//! both, the rest of each on the plane alone. The plane takes them (needle_of), from a torus that took facets itself (`pieced`):
//! from every torus, outlines came out longer.
//!
//! What a region that loses half its facets or more (LOST) has left was read together with facets of another surface, so its own says nothing of them either:
//! they are open again, for the walks still to come. A facet is opened again once at most, so the loop ends.

use super::super::geom::dot;
use super::super::hashing::{HashMap, HashSet};
use super::super::measurements::{corner_dist, worst_distance};
use super::super::mesh::Mesh;
use super::super::steps::{Event, Given};
use super::super::surface::{Kind, Surface};
use super::super::watch::{Error, Watch};
use super::bend_ng::side;
use super::claim_ng::told;
use super::loop_ng::region_tol;
use super::proof_ng::along_miss;
use super::{BEND_MAX, Barriers, FaceTol, Region};

/// How many times farther off its surface a region's farthest corner must lie than the new region's off its own.
const TIGHTER: f64 = 10.0;

/// The share of its facets a region must lose for the rest to be opened again: where most were another surface's, its own
/// was read on that one. Opened for less, whole regions are walked again for a few facets on their border.
const LOST: f64 = 0.5;

/// How far off the new region a facet it takes may lie, x its own farthest corner.
const AS_CLOSE: f64 = 2.0;

/// A plane lies across a torus's axis where the cosine of its normal to it is above this (0.08 degrees).
const ACROSS: f64 = 1.0 - 1e-6;

/// What `retake` changed: how many facets went to a region that fits closer, and how many are open again.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Retaken {
    pub went: usize,
    pub opened: usize,
    /// The regions that fit many times closer now, rid of facets that lay loosely on them.
    closer: Vec<usize>,
}

impl Retaken {
    fn add(&mut self, more: Retaken) {
        self.went += more.went;
        self.opened += more.opened;
        self.closer.extend(more.closer);
    }
}

/// The retaking region `new`, just added, brings about: of it on the regions beside it, and on it of those beside it.
/// `fits`: how far each region's farthest corner lay off its surface as its walk won it, at least the mesh's rounding; of
/// one that gave its loose facets away, how far those it kept do, and it takes from the regions beside it in its turn. What a region that lost any has left is opened again (`owner`
/// usize::MAX), but the facets `opened` before, which stay. The supports, the owners and the tolerances follow; a region
/// left with no facet stays, empty. `pieced`: the toruses that took facets.
///
/// # Errors
/// Error::Cancelled once `watch` says so; Error::OverQuota past its memory quota.
#[allow(clippy::too_many_arguments, reason = "the loop's state, changed as it is")]
pub(super) fn retake(
    new: usize,
    regions: &mut [Region],
    fits: &mut [f64],
    pieced: &mut HashSet<usize>,
    owner: &mut [usize],
    opened: &mut [bool],
    barriers: Option<&Barriers>,
    mesh: &Mesh,
    face_tol: FaceTol,
    watch: &Watch,
) -> Result<Retaken, Error> {
    let (Some(v), Some(&fit)) = (regions.get(new), fits.get(new)) else { return Ok(Retaken::default()) };
    // the facets beside the new region of those that fit closer than it does, or whose surface holds it whole, and of the
    // planes beside a torus
    let mut holds: HashMap<usize, bool> = HashMap::default();
    let mut closer: Vec<(usize, usize)> = watch
        .watched(&v.support)
        .flat_map(|&t| mesh.adjacency[t].iter().map(|e| e.neighbor))
        .filter_map(|n| owner.get(n).map(|&r| (r, n)))
        .filter(|&(r, _)| {
            let Some(&f) = fits.get(r).filter(|_| r != new) else { return false };
            fit >= TIGHTER * f
                || regions[r].surface.kind() == Kind::Plane && v.surface.kind() == Kind::Torus
                || *holds.entry(r).or_insert_with(|| held(v, &regions[r].surface, fit.min(f), mesh, face_tol, watch))
        })
        .collect();
    closer.sort_unstable();
    closer.dedup();
    let from = v.support.clone();
    let mut charge = watch.charge("the NG retaking: the facets beside the region");
    charge.set(closer.capacity() * std::mem::size_of::<(usize, usize)>());
    watch.check()?;
    let mut all = taken_by(new, from, regions, fits, pieced, owner, opened, barriers, mesh, face_tol, watch)?;
    for of in closer.chunk_by(|a, b| a.0 == b.0) {
        let Some(&(r, _)) = of.first() else { continue };
        let from = of.iter().map(|&(_, n)| n).collect();
        let more = taken_by(r, from, regions, fits, pieced, owner, opened, barriers, mesh, face_tol, watch)?;
        all.add(more);
    }
    // a region rid of its loose facets fits closer, and takes back in its turn what lies on it
    while let Some(r) = all.closer.pop() {
        let from = regions.get(r).map_or_else(Vec::new, |v| v.support.clone());
        let more = taken_by(r, from, regions, fits, pieced, owner, opened, barriers, mesh, face_tol, watch)?;
        all.add(more);
    }
    Ok(all)
}

/// Whether region `v`, no plane, lies whole on the torus `s` of a neighbour, as closely as the closer of the two fits its
/// own (`fit`), and along it: a strip of a narrow round read by itself.
fn held(v: &Region, s: &Surface, fit: f64, mesh: &Mesh, face_tol: FaceTol, watch: &Watch) -> bool {
    s.kind() == Kind::Torus
        && v.surface.kind() != Kind::Plane
        && !v.support.is_empty()
        && worst_distance(&v.support, mesh, s, AS_CLOSE * fit, watch) <= AS_CLOSE * fit
        && watch.watched(&v.support).all(|&t| along_miss(t, mesh, s, mesh.exact(), face_tol).is_none())
}

/// Whether facet `t` of the torus `s`, which fits `fit`, is a needle of the plane `flat` across its axis: it lies in that
/// plane, so its corners are on the circle the two touch along, and the rest of it off the torus.
fn needle_of(t: usize, flat: &Surface, s: &Surface, fit: f64, mesh: &Mesh) -> bool {
    let (Surface::Plane { normal, .. }, Surface::Torus { axis, .. }) = (flat, s) else { return false };
    dot(*normal, *axis).abs() > ACROSS && corner_dist(t, mesh, flat) <= AS_CLOSE * fit
}

/// The facets region `new` takes from those that fit looser, from its facets `next` on (retake).
#[allow(clippy::too_many_arguments, reason = "the loop's state, changed as it is")]
fn taken_by(
    new: usize,
    mut next: Vec<usize>,
    regions: &mut [Region],
    fits: &mut [f64],
    pieced: &mut HashSet<usize>,
    owner: &mut [usize],
    opened: &mut [bool],
    barriers: Option<&Barriers>,
    mesh: &Mesh,
    face_tol: FaceTol,
    watch: &Watch,
) -> Result<Retaken, Error> {
    let (Some(v), Some(&fit)) = (regions.get(new), fits.get(new)) else { return Ok(Retaken::default()) };
    if !told(v) {
        return Ok(Retaken::default());
    }
    let mut charge = watch.charge("the NG retaking: the facets reached");
    let s = v.surface;
    let flat = |v: &Region| v.surface.kind() == Kind::Plane;
    let level = flat(v);
    let mut whole: HashMap<usize, bool> = HashMap::default();
    // a region that fits looser, or one that lies on this surface whole (held)
    let mut gives = |r: usize, regions: &[Region]| {
        let (Some(v), Some(&f)) = (regions.get(r).filter(|_| r != new), fits.get(r)) else { return false };
        !(level && flat(v)) && (f >= TIGHTER * fit || *whole.entry(r).or_insert_with(|| held(v, &s, fit.min(f), mesh, face_tol, watch)))
    };
    charge.set(next.len() * std::mem::size_of::<usize>());
    let mut went: Vec<usize> = Vec::new();
    let mut from: HashSet<usize> = HashSet::default();
    while let Some(f) = next.pop() {
        if watch.ticks(1) {
            break;
        }
        for (k, e) in mesh.adjacency[f].iter().enumerate() {
            let t = e.neighbor;
            let Some(&was) = owner.get(t) else { continue };
            let needle = || {
                level
                    && pieced.contains(&was)
                    && regions.get(was).zip(fits.get(was)).is_some_and(|(v, f)| needle_of(t, &s, &v.surface, fit.min(*f), mesh))
            };
            if e.angle > BEND_MAX || !(gives(was, regions) || needle()) || barriers.is_some_and(|b| b.shut(f, k)) {
                continue;
            }
            let on = corner_dist(t, mesh, &s) <= AS_CLOSE * fit && side(t, mesh, &s) * side(f, mesh, &s) >= 0;
            if !on || along_miss(t, mesh, &s, mesh.exact(), face_tol).is_some() {
                continue;
            }
            owner[t] = new;
            watch.record_step(|| Event::Given { region: new, facet: t, was: Some(was), how: Given::Claimed });
            from.insert(was);
            went.push(t);
            next.push(t);
        }
    }
    charge.set((next.len() + 2 * went.len()) * std::mem::size_of::<usize>());
    watch.check()?;
    if went.is_empty() {
        return Ok(Retaken::default());
    }
    if s.kind() == Kind::Torus {
        pieced.insert(new);
    }
    regions[new].support.extend(&went);
    regions[new].support.sort_unstable();
    let mut changed: Vec<usize> = from.into_iter().collect();
    changed.sort_unstable();
    let (mut open, mut closer) = (0, Vec::new());
    for &r in &changed {
        let had = std::mem::take(&mut regions[r].support);
        let left = watch.watched(&had).filter(|&&t| owner[t] == r).count();
        let reopened = (had.len() - left) as f64 >= LOST * had.len() as f64;
        for t in watch.watched(had).filter(|&t| owner[t] == r).collect::<Vec<_>>() {
            if opened[t] || !reopened {
                regions[r].support.push(t);
            } else {
                opened[t] = true;
                owner[t] = usize::MAX;
                open += 1;
            }
        }
        let now = worst_distance(&regions[r].support, mesh, &regions[r].surface, f64::INFINITY, watch).max(mesh.rounding);
        if !regions[r].support.is_empty() && fits[r] >= TIGHTER * now {
            fits[r] = now;
            closer.push(r);
        }
    }
    changed.retain(|&r| !regions[r].support.is_empty());
    changed.push(new);
    for r in changed {
        regions[r].tol = region_tol(&regions[r], mesh, watch);
        super::surfaced(watch, Some(r), &regions[r], mesh);
    }
    watch.check()?;
    Ok(Retaken { went: went.len(), opened: open, closer })
}

#[cfg(test)]
mod tests {
    use super::super::super::geom::V3;
    use super::super::super::surface::Surface;
    use super::*;

    const CYLINDER: Surface = Surface::Cylinder { point: [0.0, 0.0, 10.0], axis: [0.0, 1.0, 0.0], radius: 10.0 };
    const PLANE: Surface = Surface::Plane { origin: [0.0; 3], normal: [0.0, 0.0, 1.0] };
    /// Across both: on neither.
    const LOOSE: Surface = Surface::Cylinder { point: [0.0, 0.0, 20.0], axis: [0.0, 1.0, 0.0], radius: 20.0 };
    /// The plane's strips and the round's, two facets each, and the angle of a chord (degrees).
    const FLAT: usize = 6;
    const ROUND: usize = 12;
    const CHORD: f64 = 3.0;

    /// A plane running into a round tangent to it, the plane's strips as wide as the round's chords.
    fn mesh() -> Mesh {
        let at = |k: usize| {
            let k = k as f64 - FLAT as f64;
            let a = (k * CHORD).to_radians();
            if k <= 0.0 { (10.0 * a, 0.0) } else { (10.0 * a.sin(), 10.0 - 10.0 * a.cos()) }
        };
        let mut soup: Vec<[V3; 3]> = Vec::new();
        for k in 0..FLAT + ROUND {
            let ((x, z), (u, w)) = (at(k), at(k + 1));
            let [a, b, c, d] = [[x, 0.0, z], [u, 0.0, w], [u, 8.0, w], [x, 8.0, z]];
            soup.push([a, b, c]);
            soup.push([a, c, d]);
        }
        Mesh::new(soup.concat().concat()).unwrap()
    }

    /// The facets of strips `from` to `to`.
    fn strips(from: usize, to: usize) -> Vec<usize> {
        (2 * from..2 * to).collect()
    }

    /// The retaking with the plane's strips up to `from` painted, a loose region's from there to `to`, and the round's
    /// after, region `new` the last added: the three regions' facets, and those open.
    fn after(from: usize, to: usize, new: usize, mut fits: [f64; 3], opened: bool) -> ([Vec<usize>; 3], Vec<usize>) {
        let m = mesh();
        let region = |surface, support| Region { surface, support, tol: 0.2, kept: false, cloud: Vec::new() };
        let mut regions = [region(PLANE, strips(0, from)), region(LOOSE, strips(from, to)), region(CYLINDER, strips(to, FLAT + ROUND))];
        let mut owner = vec![usize::MAX; m.count];
        for (r, v) in regions.iter().enumerate() {
            v.support.iter().for_each(|&t| owner[t] = r);
        }
        let mut opened = vec![opened; m.count];
        let back =
            retake(new, &mut regions, &mut fits, &mut HashSet::default(), &mut owner, &mut opened, None, &m, FaceTol::Chord, &Watch::none()).unwrap();
        let open: Vec<usize> = (0..m.count).filter(|&t| owner[t] == usize::MAX).collect();
        assert_eq!(back.opened, open.len());
        for (r, v) in regions.iter().enumerate() {
            assert!(v.support.is_sorted() && v.support.iter().all(|&t| owner[t] == r), "region {r}");
        }
        assert_eq!(open.len() + regions.iter().map(|v| v.support.len()).sum::<usize>(), m.count);
        (regions.map(|v| v.support), open)
    }

    const FITS: [f64; 3] = [1e-5, 1e-2, 1e-5];

    #[test]
    fn a_region_that_fits_closer_takes_its_facets_back_and_the_rest_is_open_again() {
        let (got, open) = after(FLAT - 2, FLAT + 2, 2, FITS, false);
        assert_eq!(got, [strips(0, FLAT - 2), vec![], strips(FLAT, FLAT + ROUND)]);
        assert_eq!(open, strips(FLAT - 2, FLAT));
    }

    #[test]
    fn a_loose_region_added_last_loses_them_too() {
        let (got, _) = after(FLAT - 2, FLAT + 2, 1, FITS, true);
        assert_eq!(got, [strips(0, FLAT), vec![], strips(FLAT, FLAT + ROUND)]);
    }

    #[test]
    fn a_facet_is_opened_again_once_only() {
        let (got, open) = after(FLAT - 2, FLAT + 2, 2, FITS, true);
        assert_eq!(got[1], strips(FLAT - 2, FLAT));
        assert_eq!(open, vec![]);
    }

    #[test]
    fn a_region_that_loses_few_facets_keeps_the_rest() {
        // one strip of the round among the loose region's twelve
        let (got, open) = after(1, FLAT + ROUND - 1, 0, [1e-2, 1e-5, 1e-2], false);
        assert_eq!((got[1].len(), open.len()), (2 * (FLAT + ROUND - 2), 0));
        let (got, open) = after(FLAT - 1, FLAT + ROUND - 1, 0, FITS, false);
        assert_eq!((got[0].clone(), got[1].len(), open.len()), (strips(0, FLAT), 2 * (ROUND - 1), 0));
    }

    #[test]
    fn no_plane_takes_from_a_plane() {
        let m = mesh();
        let region = |support| Region { surface: PLANE, support, tol: 0.2, kept: false, cloud: Vec::new() };
        let mut regions = [region(strips(0, 3)), region(strips(3, FLAT))];
        let mut owner: Vec<usize> = (0..m.count)
            .map(|t| {
                if t < 6 {
                    0
                } else if t < 2 * FLAT {
                    1
                } else {
                    usize::MAX
                }
            })
            .collect();
        let mut opened = vec![false; m.count];
        let back =
            retake(0, &mut regions, &mut [1e-5, 1e-2], &mut HashSet::default(), &mut owner, &mut opened, None, &m, FaceTol::Chord, &Watch::none())
                .unwrap();
        assert_eq!(back, Retaken::default());
        regions[1].surface = LOOSE;
        let back =
            retake(0, &mut regions, &mut [1e-5, 1e-2], &mut HashSet::default(), &mut owner, &mut opened, None, &m, FaceTol::Chord, &Watch::none())
                .unwrap();
        assert_eq!((back.went, regions[0].support.clone()), (6, strips(0, FLAT)));
    }

    /// A strip of a narrow round painted by itself goes to the torus beside it that holds it whole, whichever of the two is
    /// added last. A plane does not, nor does a strip with a corner off the torus.
    #[test]
    fn a_torus_takes_a_strip_that_lies_on_it_whole() {
        const ROWS: usize = 10;
        let torus = Surface::Torus { center: [0.0; 3], axis: [0.0, 0.0, 1.0], major: 20.0, minor: 1.0 };
        let at = |k: usize, j: usize, off: f64| {
            let (a, b) = ((k as f64 * 2.0).to_radians(), (j as f64 * 45.0).to_radians());
            let r = 20.0 + (1.0 + off) * b.cos();
            [r * a.cos(), r * a.sin(), (1.0 + off) * b.sin()]
        };
        let kept = |surface: Surface, new: usize, off: f64| {
            // strips across the round, two chords of its section each; strip 4 is the region by itself
            let bump = |k: usize, j: usize| at(k, j, if (k, j) == (5, 1) { off } else { 0.0 });
            let mut soup: Vec<[V3; 3]> = Vec::new();
            for k in 0..ROWS {
                for j in 0..2 {
                    let [a, b, c, d] = [bump(k, j), bump(k + 1, j), bump(k + 1, j + 1), bump(k, j + 1)];
                    soup.extend([[a, b, c], [a, c, d]]);
                }
            }
            let m = Mesh::new(soup.concat().concat()).unwrap();
            let (own, rest): (Vec<usize>, Vec<usize>) = (0..m.count).partition(|t| t / 4 == 4);
            let region = |surface, support| Region { surface, support, tol: 0.2, kept: false, cloud: Vec::new() };
            let mut regions = [region(torus, rest), region(surface, own.clone())];
            let mut owner: Vec<usize> = (0..m.count).map(|t| usize::from(own.contains(&t))).collect();
            let (mut fits, mut opened) = ([1e-5, 1e-5], vec![false; m.count]);
            retake(new, &mut regions, &mut fits, &mut HashSet::default(), &mut owner, &mut opened, None, &m, FaceTol::Chord, &Watch::none()).unwrap();
            assert_eq!(regions[0].support.len() + regions[1].support.len(), m.count);
            regions[1].support.len()
        };
        let sphere = Surface::Sphere { center: [20.0, 0.0, 0.0], radius: 1.0 };
        assert_eq!([0, 1].map(|new| kept(sphere, new, 0.0)), [0, 0]);
        assert_eq!([0, 1].map(|new| kept(PLANE, new, 0.0)), [4, 4]);
        assert_eq!([0, 1].map(|new| kept(sphere, new, 0.01)), [4, 4]);
    }

    /// The round's region held the plane's last strips too, so it was no closer than the loose one beside it, until the plane
    /// takes them: then it takes back its own.
    #[test]
    fn a_region_rid_of_its_loose_facets_takes_back_its_own() {
        let m = mesh();
        let region = |surface, support| Region { surface, support, tol: 0.2, kept: false, cloud: Vec::new() };
        let round = [strips(FLAT - 2, FLAT), strips(FLAT + 2, FLAT + ROUND)].concat();
        let mut regions = [region(PLANE, strips(0, FLAT - 2)), region(LOOSE, strips(FLAT, FLAT + 2)), region(CYLINDER, round)];
        let mut owner = vec![usize::MAX; m.count];
        for (r, v) in regions.iter().enumerate() {
            v.support.iter().for_each(|&t| owner[t] = r);
        }
        let (mut fits, mut opened) = ([1e-5, 1e-2, 1e-2], vec![false; m.count]);
        let back =
            retake(0, &mut regions, &mut fits, &mut HashSet::default(), &mut owner, &mut opened, None, &m, FaceTol::Chord, &Watch::none()).unwrap();
        assert_eq!((back.went, back.opened), (8, 0));
        assert_eq!(regions.map(|v| v.support), [strips(0, FLAT), vec![], strips(FLAT, FLAT + ROUND)]);
    }

    /// Needles between corners of the circle a flat and a round touch along lie on both: the plane takes them from a torus
    /// that took facets itself, whichever of the two is added last, and nothing else. From a torus walked whole it takes none.
    #[test]
    fn a_plane_takes_its_needles_from_a_torus_that_took_facets() {
        const ROWS: usize = 12;
        let torus = Surface::Torus { center: [0.0; 3], axis: [0.0, 0.0, 1.0], major: 20.0, minor: 1.0 };
        let top = Surface::Plane { origin: [0.0, 0.0, 1.0], normal: [0.0, 0.0, 1.0] };
        let at = |k: usize, j: usize| {
            let (a, b) = ((k as f64 * 2.0).to_radians(), (j as f64 * 45.0).to_radians());
            let r = 20.0 + b.cos();
            [r * a.cos(), r * a.sin(), b.sin()]
        };
        // the round's strips, then over each two of them a needle and the flat's facet beside it
        let mut soup: Vec<[V3; 3]> = Vec::new();
        for k in 0..ROWS {
            for j in 0..2 {
                let [a, b, c, d] = [at(k, j), at(k + 1, j), at(k + 1, j + 1), at(k, j + 1)];
                soup.extend([[a, b, c], [a, c, d]]);
            }
        }
        let round = soup.len();
        for k in (0..ROWS).step_by(2) {
            soup.extend([[at(k, 2), at(k + 1, 2), at(k + 2, 2)], [[0.0, 0.0, 1.0], at(k, 2), at(k + 2, 2)]]);
        }
        let m = Mesh::new(soup.concat().concat()).unwrap();
        let (flat, ring): (Vec<usize>, Vec<usize>) = (0..m.count).partition(|&t| t > round && (t - round) % 2 == 1);
        for (new, took) in [(0, true), (1, true), (0, false), (1, false)] {
            let region = |surface, support| Region { surface, support, tol: 0.2, kept: false, cloud: Vec::new() };
            let mut regions = [region(torus, ring.clone()), region(top, flat.clone())];
            let mut owner: Vec<usize> = (0..m.count).map(|t| usize::from(flat.contains(&t))).collect();
            let (mut fits, mut opened) = ([1e-5, 1e-5], vec![false; m.count]);
            let mut pieced: HashSet<usize> = took.then_some(0).into_iter().collect();
            retake(new, &mut regions, &mut fits, &mut pieced, &mut owner, &mut opened, None, &m, FaceTol::Chord, &Watch::none()).unwrap();
            let want = if took { [(0..round).collect(), (round..m.count).collect::<Vec<_>>()] } else { [ring.clone(), flat.clone()] };
            assert_eq!(regions.map(|v| v.support), want, "region {new} last, took facets: {took}");
        }
    }

    #[test]
    fn nothing_goes_where_both_fit_about_as_loosely() {
        let (got, open) = after(FLAT - 2, FLAT + 2, 2, [1e-3, 5e-3, 1e-3], false);
        assert_eq!(got, [strips(0, FLAT - 2), strips(FLAT - 2, FLAT + 2), strips(FLAT + 2, FLAT + ROUND)]);
        assert_eq!(open, vec![]);
    }
}
