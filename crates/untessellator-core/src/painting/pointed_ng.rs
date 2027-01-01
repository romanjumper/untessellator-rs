//! THE TORI THAT COME TO A POINT, in the NG loop (painting::surfaces_ng), once every facet has a region. A torus whose tube
//! is wider than the circle it is carried round runs through itself on its axis. Where a round wall runs on into a flat
//! one, the corners of both may lie on such a torus, and its axis then runs right through the flat wall's facets: no face
//! is smooth there. During the loop one may win a walk all the same, as another region often takes its facets later. One
//! that still has facets round its point at the end is no face.
//!
//! Where one cylinder or one sphere holds every facet of it, that is their surface. They are not walked again then: a walk
//! begun anew might take facets of the regions beside, which are right as they are. Only those that lie on it far closer
//! than on their own region's surface go to it, as to any region just added (retake_ng). Where none holds them all, they
//! are open again, and the walks from them let no such torus compete.

use super::super::geom::{cross, dot, perp, sub};
use super::super::measurements::{corner_dist, worst_distance};
use super::super::mesh::Mesh;
use super::super::steps::Event;
use super::super::surface::Surface;
use super::super::watch::{Error, Watch};
use super::claim_ng::told;
use super::explore_ng::ExplorerNg;
use super::loop_ng::tol_of;
use super::proof_ng::along_miss;
use super::retake_ng::{AS_CLOSE, retake};
use super::{BEND_MAX, FaceTol, Region};

/// What became of the tori that came to a point among their facets: how many there were, how many of them were read as
/// another surface, the facets that went to one of these from a region that fits looser, and the facets open again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Smoothed {
    pub found: usize,
    pub read: usize,
    pub went: usize,
    pub opened: usize,
}

/// Whether `s` comes to a point on one of the facets `tris`: a torus whose tube is wider than the circle it is carried
/// round runs through itself on its axis, and the axis runs through the facet. No face is smooth there: the facets are of
/// another surface, a sphere or a flat end, that the torus lies near all round the point.
pub(super) fn pointed(s: &Surface, tris: &[usize], mesh: &Mesh, watch: &Watch) -> bool {
    let Surface::Torus { axis, center, major, minor } = *s else { return false };
    if minor <= major {
        return false;
    }
    let x = perp(axis);
    let y = cross(axis, x);
    watch.watched(tris).any(|&t| {
        let [a, b, c] = [0, 1, 2].map(|k| {
            let d = sub(mesh.corner(t, k), center);
            [dot(d, x), dot(d, y)]
        });
        let turn = |p: [f64; 2], q: [f64; 2]| p[0] * q[1] - p[1] * q[0];
        let round = [turn(a, b), turn(b, c), turn(c, a)];
        // on a line through the axis as it is seen: it holds no point of the axis inside
        round.iter().any(|&v| v != 0.0) && (round.iter().all(|&v| v >= 0.0) || round.iter().all(|&v| v <= 0.0))
    })
}

/// The regions that are tori with a point among their own facets read as the surface that holds them, or opened again (the
/// top of this file). The supports, the owners, the tolerances and `fits` follow; a region left with no facet stays, empty.
/// `fits` and `opened`: as [`retake`] asks for them.
///
/// # Errors
/// Error::Cancelled once `watch` says so; Error::OverQuota past its memory quota.
#[allow(clippy::too_many_arguments, reason = "the loop's state, changed as it is")]
pub(super) fn smoothed(
    regions: &mut [Region],
    fits: &mut [f64],
    owner: &mut [usize],
    opened: &mut [bool],
    explorer: &ExplorerNg,
    mesh: &Mesh,
    face_tol: FaceTol,
    watch: &Watch,
) -> Result<Smoothed, Error> {
    let mut all = Smoothed::default();
    for r in 0..regions.len() {
        let Some(v) = regions.get_mut(r).filter(|v| pointed(&v.surface, &v.support, mesh, watch)) else { continue };
        all.found += 1;
        let Some(surface) = explorer.smooth_over(&v.support, mesh, owner, face_tol, watch) else {
            watch.check()?;
            all.opened += v.support.len();
            for t in watch.watched(std::mem::take(&mut v.support)) {
                owner[t] = usize::MAX;
                watch.record_step(|| Event::Released { region: r, facet: t });
            }
            continue;
        };
        all.read += 1;
        let worst = worst_distance(&v.support, mesh, &surface, f64::INFINITY, watch);
        (v.surface, v.tol) = (surface, tol_of(worst, mesh));
        super::surfaced(watch, Some(r), v, mesh);
        // nearer than the mesh's rounding nothing is known
        let fit = worst.max(mesh.rounding);
        if let Some(f) = fits.get_mut(r) {
            *f = fit;
        }
        if halved(r, regions, fit, owner, explorer, mesh, face_tol, watch) {
            continue;
        }
        let back = retake(r, regions, fits, owner, opened, explorer.barriers, mesh, face_tol, watch)?;
        all.went += back.went;
        all.opened += back.opened;
    }
    watch.check()?;
    Ok(all)
}

/// Whether a region beside region `r` has its very surface: of the same kind, its facets smoothly beside theirs, and holding
/// every one of them about as closely as their own surface does (`fit`, its farthest corner). The two are parts of one
/// face, and what one took of the other would only move the cut between them.
#[allow(clippy::too_many_arguments, reason = "the loop's state, as it is")]
fn halved(r: usize, regions: &[Region], fit: f64, owner: &[usize], explorer: &ExplorerNg, mesh: &Mesh, face_tol: FaceTol, watch: &Watch) -> bool {
    let Some(v) = regions.get(r) else { return false };
    let mut beside: Vec<usize> = Vec::new();
    for &f in watch.watched(&v.support) {
        for (k, e) in mesh.adjacency[f].iter().enumerate() {
            let Some(&n) = owner.get(e.neighbor) else { continue };
            let alike = || regions.get(n).is_some_and(|n| n.surface.kind() == v.surface.kind() && told(n));
            if n != r && e.angle <= BEND_MAX && alike() && !explorer.barriers.is_some_and(|b| b.shut(f, k)) {
                beside.push(n);
            }
        }
    }
    beside.sort_unstable();
    beside.dedup();
    let mut charge = watch.charge("the NG loop's tori with a point: the regions beside one");
    charge.set(beside.capacity() * size_of::<usize>());
    beside.into_iter().any(|n| {
        let s = &regions[n].surface;
        watch.watched(&v.support).all(|&t| corner_dist(t, mesh, s) <= AS_CLOSE * fit && along_miss(t, mesh, s, mesh.exact(), face_tol).is_none())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A torus whose tube is wider than its circle comes to a point where the axis runs through its facets, either way
    /// round, and where it meets a corner of theirs; not on facets beside the axis, and a ring never.
    #[test]
    fn a_torus_through_itself_is_pointed_on_its_axis() {
        // facets a little above the point, round the axis: one over it, one with a corner on it, one beside it
        let over = [[-1.0, -1.0, 3.0], [1.0, -1.0, 3.0], [0.0, 1.0, 3.0]];
        let at = [[0.0, 0.0, 3.0], [1.0, -1.0, 3.0], [1.0, 1.0, 3.0]];
        let beside = [[1.0, -1.0, 3.0], [3.0, 0.0, 3.0], [1.0, 1.0, 3.0]];
        let back = [over[0], over[2], over[1]];
        let mesh = Mesh::new([over, at, beside, back].as_flattened().as_flattened().to_vec()).expect("a mesh");
        let torus = |major: f64| Surface::Torus { axis: [0.0, 0.0, 1.0], center: [0.0; 3], major, minor: 3.0 };
        let on = |s: &Surface, tris: &[usize]| pointed(s, tris, &mesh, &Watch::none());
        for major in [0.1, 2.0] {
            for (tris, is) in [(vec![0], true), (vec![1], true), (vec![2], false), (vec![3], true), (vec![2, 0], true), (vec![], false)] {
                assert_eq!(on(&torus(major), &tris), is, "{major}, {tris:?}");
            }
        }
        assert!(!on(&torus(4.0), &[0, 1, 2, 3]));
        assert!(!on(&Surface::Sphere { center: [0.0; 3], radius: 3.0 }, &[0]));
    }

    /// The strips of a round wall of radius 10, two facets each and 3 degrees wide, and the flat one it runs on into.
    const ROUND: usize = 16;
    const FLAT: usize = 4;
    const WALL: Surface = Surface::Cylinder { point: [0.0; 3], axis: [0.0, 1.0, 0.0], radius: 10.0 };
    /// A wall beside it that fits looser: on the strips it holds, but for 0.01.
    const LOOSE: Surface = Surface::Cylinder { point: [0.0, 0.0, 0.01], axis: [0.0, 1.0, 0.0], radius: 10.0 };

    fn walls() -> Mesh {
        let at = |k: usize| {
            let a = (3.0 * k.min(ROUND) as f64).to_radians();
            let on = 10.0 * 3f64.to_radians() * k.saturating_sub(ROUND) as f64;
            (10.0 * a.sin() + on * a.cos(), 10.0 * a.cos() - on * a.sin())
        };
        let mut soup = Vec::new();
        for k in 0..ROUND + FLAT {
            let ((x, z), (u, w)) = (at(k), at(k + 1));
            let [a, b, c, d] = [[x, 0.0, z], [u, 0.0, w], [u, 4.0, w], [x, 4.0, z]];
            soup.extend([a, b, c, a, c, d]);
        }
        Mesh::new(soup.concat()).expect("a mesh")
    }

    /// What becomes of strips `from` to `to`, held by a torus whose axis runs through one of them, with the strips before
    /// them in a region of `beside` and no others in any: the two regions, and what was told.
    fn after(beside: Surface, from: usize, to: usize) -> ([Region; 2], Smoothed) {
        let mesh = walls();
        // the axis through the middle of a facet of the strip halfway
        let through = mesh.centroids[from + to];
        let out = [through[0], 0.0, through[2]];
        let axis = out.map(|v| v / out[0].hypot(out[2]));
        let torus = Surface::Torus { axis, center: [0.0, through[1], 0.0], major: 0.001, minor: 10.0 };
        let region = |surface, support: Vec<usize>| Region { surface, support, tol: 0.1, kept: false, cloud: Vec::new() };
        let mut regions = [region(beside, (0..2 * from).collect()), region(torus, (2 * from..2 * to).collect())];
        let mut owner = vec![usize::MAX; mesh.count];
        for (r, v) in regions.iter().enumerate() {
            v.support.iter().for_each(|&t| owner[t] = r);
        }
        let (mut fits, mut opened) = ([0.01, 0.01], vec![false; mesh.count]);
        let (explorer, chord, none) = (ExplorerNg::default(), FaceTol::Chord, Watch::none());
        let told = smoothed(&mut regions, &mut fits, &mut owner, &mut opened, &explorer, &mesh, chord, &none).expect("not stopped");
        for (r, v) in regions.iter().enumerate() {
            assert!(v.support.is_sorted() && v.support.iter().all(|&t| owner[t] == r), "region {r}");
        }
        let held: usize = regions.iter().map(|v| v.support.len()).sum();
        assert_eq!(owner.iter().filter(|&&r| r != usize::MAX).count(), held);
        (regions, told)
    }

    /// Facets all on one cylinder are read as that, and stay one region; the part of the same wall beside them loses
    /// none, however loosely its region fits.
    #[test]
    fn a_torus_on_a_round_wall_alone_is_the_wall() {
        let ([beside, wall], told) = after(WALL, 8, ROUND);
        assert_eq!(told, Smoothed { found: 1, read: 1, went: 0, opened: 0 });
        assert_eq!((beside.support.len(), wall.support.len()), (16, 16));
        let Surface::Cylinder { axis, radius, .. } = wall.surface else { panic!("{:?}", wall.surface) };
        assert!(axis[1].abs() > 1.0 - 1e-9 && (radius - 10.0).abs() < 1e-6, "{axis:?}, {radius}");
    }

    /// The wall found takes the facets that lie on it of a region beside that fits them looser.
    #[test]
    fn the_wall_found_takes_what_lies_on_it_from_a_looser_region() {
        let ([beside, wall], told) = after(LOOSE, 2, ROUND);
        assert_eq!(told, Smoothed { found: 1, read: 1, went: 4, opened: 0 });
        assert_eq!((beside.support.len(), wall.support.len()), (0, 2 * ROUND));
    }

    /// Facets of the round wall and of the flat one: no cylinder and no sphere holds them, so they are open again.
    #[test]
    fn a_torus_over_two_walls_gives_its_facets_back() {
        let ([beside, left], told) = after(WALL, 4, ROUND + FLAT);
        assert_eq!(told, Smoothed { found: 1, read: 0, went: 0, opened: 2 * (ROUND + FLAT - 4) });
        assert_eq!((beside.support.len(), left.support.len()), (8, 0));
    }
}
