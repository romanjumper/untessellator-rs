//! A hole closed for the map (`Shape::weights`) where a vertex at its middle does not close it: from inside a hole bent
//! round, as a chevron, the middle does not see all of the outline (it may lie outside it), and the facets from it to the
//! outline's edges lie over one another. The mean-value weights of a vertex are right only where the facets round it
//! lie side by side: with some over others the map is drawn aside about the hole, and the surface with it. Such a hole
//! is closed by triangles between its own vertices, side by side: ears cut one after another, then the diagonals
//! swapped until every two triangles are the better shaped pair of their four corners (Delaunay), so that none is flat
//! where the outline runs straight through several vertices.

use super::super::geom::*;
use super::super::hashing::HashMap;
use super::super::watch::{Watch, map_bytes, vec_bytes};
use super::key;

/// How much past a half turn the two angles across a diagonal must be for it to be swapped: rounding's worth, so that
/// four corners on one circle are left as they are.
const SWAP: f64 = 1e-9;

/// The triangles that close the hole with the outline `p`, as places in it, turned as it runs; none where a vertex at
/// its middle `middle` closes it well (all of the outline seen from there), or where none were found (an outline that
/// crosses itself seen along its mean normal). Once stopped the answer means nothing.
pub(super) fn filled(p: &[V3], middle: V3, watch: &Watch) -> Option<Vec<[u32; 3]>> {
    let n = p.len();
    let up = (0..n).fold([0.0; 3], |s, i| add(s, cross(sub(p[i], middle), sub(p[(i + 1) % n], middle))));
    let up = normalize(up);
    let turn = |a: V3, b: V3, c: V3| dot(up, cross(sub(b, a), sub(c, a)));
    if n < 4 || !finite3(up) || watch.indices(n).all(|i| turn(middle, p[i], p[(i + 1) % n]) > 0.0) {
        return None;
    }
    let mut held = watch.charge("a patch's hole closed");
    let mut left: Vec<u32> = (0..n as u32).collect();
    let mut out: Vec<[u32; 3]> = Vec::with_capacity(n);
    if held.set(vec_bytes(&left) + n * size_of::<[u32; 3]>()) {
        return None;
    }
    let at = |i: u32| p[i as usize];
    let mut from = 0;
    while left.len() > 3 {
        let m = left.len();
        // the next ear on from the last: a corner turned inward, no vertex of the outline within its triangle
        let ear = (0..m).map(|k| (from + k) % m).find(|&i| {
            let [a, b, c] = [left[(i + m - 1) % m], left[i], left[(i + 1) % m]];
            let sides = [[a, b], [b, c], [c, a]].map(|e| e.map(at));
            turn(at(a), at(b), at(c)) > 0.0
                && !watch.ticks(m)
                && !left.iter().any(|q| ![a, b, c].contains(q) && sides.iter().all(|e| turn(e[0], e[1], at(*q)) >= 0.0))
        });
        if watch.ticks(m) {
            return None;
        }
        let i = ear?;
        out.push([left[(i + m - 1) % m], left[i], left[(i + 1) % m]]);
        left.remove(i);
        from = i;
    }
    out.push([left[0], left[1], left[2]]);
    swapped(p, &mut out, watch);
    Some(out)
}

/// Triangle `t`'s angle at its corner `k`.
fn angle(p: &[V3], t: [u32; 3], k: usize) -> f64 {
    let [a, b, c] = [k, (k + 1) % 3, (k + 2) % 3].map(|k| p[t[k] as usize]);
    let (u, v) = (sub(b, a), sub(c, a));
    norm(cross(u, v)).atan2(dot(u, v))
}

/// The diagonals of the triangles `tris` swapped while the two angles across one come to more than a half turn (each
/// swap widens the least angle of the two, so it ends).
fn swapped(p: &[V3], tris: &mut [[u32; 3]], watch: &Watch) {
    let mut held = watch.charge("a patch's hole closed, its sides");
    // each side's triangles, by their places
    let mut sides: HashMap<(u32, u32), [usize; 2]> = HashMap::default();
    for (t, tri) in watch.watched(tris.iter().enumerate()) {
        for k in 0..3 {
            sides.entry(key(tri[k], tri[(k + 1) % 3])).and_modify(|s| s[1] = t).or_insert([t, usize::MAX]);
        }
    }
    let mut todo: Vec<(u32, u32)> = watch.watched(&sides).filter(|(_, s)| s[1] != usize::MAX).map(|(e, _)| *e).collect();
    todo.sort_unstable();
    if held.set(map_bytes(&sides) + 5 * vec_bytes(&todo)) {
        return;
    }
    while let Some(e) = todo.pop() {
        if watch.ticks(1) {
            return;
        }
        let Some(&[s, t]) = sides.get(&e) else { continue };
        let (Some(&a), Some(&b)) = (tris.get(s), tris.get(t)) else { continue };
        // each one's corner across the side
        let across = |t: [u32; 3]| (0..3).find(|&k| t[k] != e.0 && t[k] != e.1);
        let (Some(i), Some(j)) = (across(a), across(b)) else { continue };
        if angle(p, a, i) + angle(p, b, j) <= std::f64::consts::PI + SWAP {
            continue;
        }
        let (q, r, x, y) = (a[i], b[j], a[(i + 1) % 3], a[(i + 2) % 3]);
        (tris[s], tris[t]) = ([q, x, r], [q, r, y]);
        sides.remove(&e);
        sides.insert(key(q, r), [s, t]);
        for (side, was, now) in [(key(x, r), t, s), (key(y, q), s, t)] {
            if let Some(two) = sides.get_mut(&side)
                && let Some(one) = two.iter_mut().find(|k| **k == was)
            {
                *one = now;
            }
        }
        todo.extend([key(q, x), key(x, r), key(r, y), key(y, q)]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn middle(p: &[V3]) -> V3 {
        scale(p.iter().fold([0.0; 3], |s, q| add(s, *q)), 1.0 / p.len() as f64)
    }

    /// A chevron, each side in `n` steps, on a plane or a bend: closed by triangles side by side, as large together as it
    /// is, none turned over and none flat; a round hole is left to its middle.
    #[test]
    fn a_hole_bent_round_is_closed_side_by_side() {
        let w = Watch::none();
        let corners = [[0.0, 0.0], [2.2, -2.2], [3.2, -2.2], [1.0, 0.0], [3.2, 2.2], [2.2, 2.2]];
        for (n, bend) in [(1, 0.0), (1, 0.05), (7, 0.0), (7, 0.05), (40, 0.0), (40, 0.05)] {
            let along = |k: usize, i: usize| {
                let (a, b): ([f64; 2], [f64; 2]) = (corners[k], corners[(k + 1) % 6]);
                let f = i as f64 / n as f64;
                let q = [a[0] + f * (b[0] - a[0]), a[1] + f * (b[1] - a[1])];
                [q[0], q[1], -bend * q[0] * q[0]]
            };
            for back in [false, true] {
                let mut p: Vec<V3> = (0..6).flat_map(|k| (0..n).map(move |i| (k, i))).map(|(k, i)| along(k, i)).collect();
                if back {
                    p.reverse();
                }
                let t = filled(&p, middle(&p), &w).expect("closed");
                assert_eq!(t.len(), p.len() - 2);
                let turned: Vec<f64> = t.iter().map(|t| t.map(|i| p[i as usize])).map(|[a, b, c]| 0.5 * cross(sub(b, a), sub(c, a))[2]).collect();
                let sign = if back { -1.0 } else { 1.0 };
                assert!(turned.iter().all(|a| sign * a > 1e-4 / (n * n) as f64), "{n} {bend} {back}: {turned:?}");
                assert!((sign * turned.iter().sum::<f64>() - 4.4).abs() < 1e-9, "{n} {bend} {back}");
                let widest = t.iter().flat_map(|t| [0, 1, 2].map(|k| angle(&p, *t, k))).fold(0.0, f64::max);
                assert!(widest < 3.1, "{n} {bend} {back}: an angle of {widest}");
            }
        }
        let round: Vec<V3> = (0..24).map(|k| (std::f64::consts::TAU * f64::from(k) / 24.0).sin_cos()).map(|(s, c)| [c, s, 0.1 * c * c]).collect();
        assert_eq!(filled(&round, middle(&round), &w), None);
    }
}
