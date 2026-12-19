//! THE CLOSED PERIMETERS OF FACETS, AND HOW ROUGH THEY ARE: any facets, of whatever surface. A side is on a perimeter where the facet
//! across is none of theirs; from a side's end the next is found round that corner, through their own facets ([`walk`]), so every
//! perimeter closes, and two that touch in a corner stay two.
//!
//! The roughness ([`roughness`]) is of how far the perimeters turn at each corner as their facets lie: a straight angle less the angles of
//! the facets there. So a rim running straight along a curved face turns nowhere, however it bends in space, and no surface need be
//! known. The turns' squares are summed: one sharp corner weighs more than the same turn over many small ones, a smooth curve's.

use super::super::watch::vec_bytes;
use super::likeness_ng::across_facet;
use super::*;

/// The side (3 x a facet + which of its sides) after side `i` in its facet.
pub(super) fn next_side(i: usize) -> usize {
    if i % 3 == 2 { i - 2 } else { i + 1 }
}

/// One perimeter, from its side `first` on round to it again: `side` is told each of its sides in order, `corner` after each the corners of
/// the facets that meet at its end, round it (3 x the facet + which). `inner`: the same side in the facet across, where that is one of
/// theirs. Cut short once `watch` stops.
pub(super) fn walk(first: usize, inner: &impl Fn(usize) -> Option<usize>, watch: &Watch, mut side: impl FnMut(usize), mut corner: impl FnMut(usize)) {
    let mut i = first;
    loop {
        side(i);
        i = next_side(i);
        corner(i);
        while let Some(j) = inner(i) {
            i = next_side(j);
            corner(i);
            if watch.ticks(1) {
                return;
            }
        }
        if i == first || watch.ticks(1) {
            return;
        }
    }
}

/// The roughness of some facets' perimeters.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Roughness {
    /// The root of the sum of the squares of their turns at every corner (degrees): of one corner alone, its turn.
    pub degrees: f64,
    /// How many perimeters there are: none round a closed body.
    pub perimeters: usize,
}

/// The angle of facet `c / 3` at its corner `c % 3` (radians).
fn angle_at(mesh: &Mesh, c: usize) -> f64 {
    let (t, k) = (c / 3, c % 3);
    let v = mesh.corner(t, k);
    let (a, b) = (sub(mesh.corner(t, (k + 1) % 3), v), sub(mesh.corner(t, (k + 2) % 3), v));
    norm(cross(a, b)).atan2(dot(a, b))
}

/// How rough the perimeters of the facets `tris` (each once) are. Nothing once `watch` stops.
pub(super) fn roughness(mesh: &Mesh, tris: &[usize], watch: &Watch) -> Roughness {
    let mut charge = watch.charge("a region's perimeters");
    charge.set(tris.len() * (std::mem::size_of::<(usize, [Option<usize>; 3])>() + 3 * std::mem::size_of::<usize>()));
    let sides: HashMap<usize, [Option<usize>; 3]> = watch.watched(tris).map(|&t| (t, across_facet(mesh, t).map(|a| a.map(|a| a.side)))).collect();
    let facing = |i: usize| sides.get(&(i / 3)).and_then(|s| s[i % 3]);
    // each the other's, else neither's (more than two facets on an edge)
    let inner = |i: usize| facing(i).filter(|&j| facing(j) == Some(i));
    let mut seen: HashSet<usize> = HashSet::default();
    let (mut perimeters, mut squares) = (0, 0.0);
    // a perimeter's sides, each with the sum of the facets' angles at its end
    let mut round: Vec<(usize, f64)> = Vec::new();
    for first in watch.watched(tris).flat_map(|&t| 3 * t..3 * t + 3) {
        if seen.contains(&first) || inner(first).is_some() {
            continue;
        }
        round.clear();
        let round_now = std::cell::RefCell::new(&mut round);
        walk(
            first,
            &inner,
            watch,
            |i| round_now.borrow_mut().push((i, 0.0)),
            |c| {
                if let Some(last) = round_now.borrow_mut().last_mut() {
                    last.1 += angle_at(mesh, c);
                }
            },
        );
        seen.extend(watch.watched(&round).map(|s| s.0));
        charge.at(perimeters, || tris.len() * std::mem::size_of::<[usize; 8]>() + vec_bytes(&round));
        // a side of no length ends where it begins: the two corners are one
        let long = |i: usize| norm(sub(mesh.corner(i / 3, (i + 1) % 3), mesh.corner(i / 3, i % 3))) > 0.0;
        let turn = |angles: f64| (std::f64::consts::PI - angles).to_degrees();
        let (mut before, mut open) = (0.0, None);
        for &(i, angles) in watch.watched(&round) {
            if long(i) {
                squares += open.replace(angles).map_or(0.0, |a: f64| turn(a).powi(2));
            } else if let Some(a) = open.as_mut() {
                *a += angles;
            } else {
                before += angles;
            }
        }
        squares += open.map_or(0.0, |a| turn(a + before).powi(2));
        perimeters += 1;
    }
    if watch.stopped() { Roughness::default() } else { Roughness { degrees: squares.sqrt(), perimeters } }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A strip of `x` by `y` squares, each cut in two, its points placed by `at`.
    fn sheet(x: usize, y: usize, at: impl Fn(f64, f64) -> V3) -> Mesh {
        let mut v = Vec::new();
        for j in 0..y {
            for i in 0..x {
                for (a, b) in [(0, 0), (1, 0), (1, 1), (0, 0), (1, 1), (0, 1)] {
                    v.extend(at((i + a) as f64, (j + b) as f64));
                }
            }
        }
        Mesh::new(v).unwrap()
    }

    /// The roughness, to a hundredth of a degree, of those facets of `m` that `take` picks, and how many perimeters.
    fn of(m: &Mesh, take: impl Fn(usize) -> bool) -> (f64, usize) {
        let tris: Vec<usize> = (0..m.count).filter(|&t| take(t)).collect();
        let r = roughness(m, &tris, &Watch::none());
        ((r.degrees * 100.0).round() / 100.0, r.perimeters)
    }

    fn near(got: (f64, usize), want: f64, perimeters: usize) {
        assert!((got.0 - want).abs() < 0.02 && got.1 == perimeters, "{got:?}, not {want} on {perimeters}");
    }

    /// Round `steps` of them a full circle of radius `r`, `rise` up for each row.
    fn round(steps: f64, r: f64, rise: f64) -> impl Fn(f64, f64) -> V3 {
        move |x, y| {
            let a = (x % steps) / steps * std::f64::consts::TAU;
            [r * a.cos(), r * a.sin(), rise * y]
        }
    }

    #[test]
    fn a_closed_tube_turns_nowhere_and_one_cut_open_at_its_corners() {
        for (steps, rows) in [(12usize, 1), (12, 5), (40, 3)] {
            let m = sheet(steps, rows, round(steps as f64, 3.0, 0.7));
            near(of(&m, |_| true), 0.0, 2);
            // half of it, and a fifth or so: four square corners, however fine it is cut
            for part in [steps / 2, steps / 5] {
                near(of(&m, |t| t / 2 % steps < part), 180.0, 1);
            }
        }
    }

    #[test]
    fn every_corner_counts_whatever_its_angle() {
        for deg in [7.0f64, 33.0, 60.0, 90.0, 118.0, 171.0] {
            let (s, c) = deg.to_radians().sin_cos();
            let want = (2.0 * deg * deg + 2.0 * (180.0 - deg) * (180.0 - deg)).sqrt();
            // a slanted sheet, cut finely or not, one way or unevenly
            for (x, y, bent) in [(1, 1, 1.0), (4, 3, 1.0), (3, 5, 1.6)] {
                let m = sheet(x, y, |u, v| [u.powf(bent) + c * v, s * v, 0.0]);
                near(of(&m, |_| true), want, 1);
            }
        }
        // a lone facet: its three
        let m = Mesh::new(vec![0., 0., 0., 4., 0., 0., 0., 3., 0.]).unwrap();
        let sharp = (4.0f64 / 3.0).atan().to_degrees();
        near(of(&m, |_| true), [90.0, 180.0 - sharp, 90.0 + sharp].iter().map(|a| a * a).sum::<f64>().sqrt(), 1);
    }

    #[test]
    fn a_curve_counts_the_less_the_finer_it_is_cut() {
        for n in [8usize, 24, 90] {
            let at = |k: usize| {
                let a = k as f64 / n as f64 * std::f64::consts::TAU;
                [2.0 * a.cos(), 2.0 * a.sin(), 0.0]
            };
            let m = Mesh::new((0..n).flat_map(|k| [[0.0; 3], at(k), at(k + 1)]).flatten().collect()).unwrap();
            near(of(&m, |_| true), 360.0 / (n as f64).sqrt(), 1);
        }
    }

    #[test]
    fn holes_and_parts_that_touch_have_perimeters_of_their_own() {
        let tube = sheet(20, 7, round(20.0, 3.0, 0.9));
        let hole = |t: usize| (3..6).contains(&(t / 2 % 20)) && (2..4).contains(&(t / 40));
        // a window in a closed tube: four corners turning the other way
        near(of(&tube, |t| !hole(t)), 180.0, 3);
        // two squares that touch in a corner only
        let m = sheet(8, 8, |x, y| [x, y, 0.0]);
        let two = |t: usize| [(2, 2), (3, 3)].contains(&(t / 2 % 8, t / 16));
        near(of(&m, two), 360.0 / 2f64.sqrt(), 2);
        // a step's sides turn both ways: each counts
        near(of(&m, |t| t / 2 % 8 < 4 || t / 16 < 4), (6.0 * 8100.0f64).sqrt(), 1);
    }

    #[test]
    fn it_is_the_same_turned_moved_and_scaled_and_none_for_a_closed_body() {
        let make = |size: f64, deg: f64, by: f64| {
            let (s, c) = deg.to_radians().sin_cos();
            sheet(9, 4, move |x, y| {
                let [a, b, z] = round(26.0, 5.0, 1.1)(x + 0.4 * y, y);
                [size * (c * a - s * z) + by, size * b, size * (s * a + c * z) - by]
            })
        };
        let want = of(&make(1.0, 0.0, 0.0), |_| true);
        assert!(want.0 > 100.0 && want.1 == 1);
        for (size, deg, by) in [(1.0, 37.0, 0.0), (250.0, 0.0, 12.0), (0.01, 81.0, 0.3)] {
            near(of(&make(size, deg, by), |_| true), want.0, want.1);
        }
        let p = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
        let body = Mesh::new([[0, 2, 1], [0, 1, 3], [1, 2, 3], [0, 3, 2]].concat().into_iter().flat_map(|k: usize| p[k]).collect()).unwrap();
        near(of(&body, |_| true), 0.0, 0);
    }
}
