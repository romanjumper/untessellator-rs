//! THE FACETS GROUPED BY LIKENESS, the NG flow's first stage ([`likeness`]): facets side by side more alike than LIKE_LEAST
//! (similarity::score) are of one group, so the rows of a faceted curve come together and an uneven mesh falls apart. Each
//! group has a value, the higher the surer a surface shows in it ([`LikeGroup::value`]): the average likeness of its facets
//! side by side x their number / the roughness of its outline. The walks are seeded from the best group down
//! ([`best_first`]). No surface is fitted, and how far two facets bend apart is not asked: a group is where to begin, no
//! region.

use super::super::measurements::turning_at;
use super::super::similarity::score;
use super::super::watch::vec_bytes;
use super::outline_ng::{next_side, walk};
use super::*;

/// Two facets side by side are of one group when more alike than this (similarity::score, 0 to 1).
pub const LIKE_LEAST: f64 = 0.5;
/// The least roughness that counts (degrees a corner): a circle or a rectangle has none, and nothing is infinitely good.
pub const ROUGH_LEAST: f64 = 1.0;

/// What lies across a facet's side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Across {
    /// How alike the two facets are (similarity::score).
    pub alike: f64,
    /// The same side in the facet across: 3 x that facet + which of its sides (from corner 0 to 1, 1 to 2, 2 to 0).
    pub side: usize,
}

/// A group of facets alike.
#[derive(Clone, Copy, Debug, Default)]
pub struct LikeGroup {
    pub facets: usize,
    /// How alike its facets side by side are, on average over every two of them (0 for a facet alone).
    pub alike: f64,
    /// Its longest perimeter's roughness ([`Perimeter::rough`]); 0 for a closed body, which has none.
    pub rough: f64,
}

impl LikeGroup {
    /// The group's value were `rough` its outline's roughness.
    pub fn value_at(&self, rough: f64) -> f64 {
        self.alike * self.facets as f64 / rough.max(ROUGH_LEAST)
    }

    /// Its value: many facets, alike, within a smooth outline, the surest place to begin.
    pub fn value(&self) -> f64 {
        self.value_at(self.rough)
    }
}

/// A closed line round a group: its outline, or a hole's in it.
#[derive(Clone, Copy, Debug)]
pub struct Perimeter {
    pub group: usize,
    /// How many of [`Likeness::outlines`] are its sides, after those of the perimeters before it.
    pub sides: usize,
    pub length: f64,
    /// How far it turns beyond the one full turn any closed line makes, in degrees a corner: 0 for a circle or a
    /// rectangle, high for a zigzag however long.
    pub rough: f64,
}

/// The facets grouped by likeness.
#[derive(Clone, Debug, Default)]
pub struct Likeness {
    /// Each facet's group.
    pub owner: Vec<usize>,
    /// The groups, the best first.
    pub groups: Vec<LikeGroup>,
    /// The groups' perimeters, and their sides (3 x the facet + which of its sides) one perimeter's after the other, in order
    /// round it.
    pub perimeters: Vec<Perimeter>,
    pub outlines: Vec<usize>,
}

/// What lies across each side of facet `t` (the most alike, where several do); None: nothing.
pub(super) fn across_facet(mesh: &Mesh, t: usize) -> [Option<Across>; 3] {
    let near = 1e-6 * mesh.diagonal;
    let same = |p: &V3, q: &V3| norm(sub(*p, *q)) <= near;
    let mut sides = [None::<Across>; 3];
    let own = [0, 1, 2].map(|k| mesh.corner(t, k));
    for e in mesh.adjacency.get(t).into_iter().flatten() {
        let alike = score(mesh, t, e.neighbor);
        let other = [0, 1, 2].map(|k| mesh.corner(e.neighbor, k));
        for (k, side) in sides.iter_mut().enumerate() {
            let (a, b) = (&own[k], &own[(k + 1) % 3]);
            let shared = (0..3).find(|&j| {
                let (c, d) = (&other[j], &other[(j + 1) % 3]);
                (same(a, d) && same(b, c)) || (same(a, c) && same(b, d))
            });
            if let Some(j) = shared
                && side.is_none_or(|s| alike > s.alike)
            {
                *side = Some(Across { alike, side: 3 * e.neighbor + j });
            }
        }
    }
    sides
}

/// What lies across each side of each facet ([`across_facet`]). Stopped by `watch`, short.
pub fn across(mesh: &Mesh, watch: &Watch) -> Vec<[Option<Across>; 3]> {
    watch.map_indices(mesh.count, |t| across_facet(mesh, t))
}

/// The facets of `mesh` grouped by likeness (see the module).
///
/// # Errors
/// Error::Cancelled once `watch` says so; Error::OverQuota past its memory quota.
pub fn likeness(mesh: &Mesh, watch: &Watch) -> Result<Likeness, Error> {
    let mut charge = watch.charge("the facets' likeness");
    // what lies across the sides, each facet's group and the groups' own numbers, set before they are made
    let per_facet = std::mem::size_of::<[Option<Across>; 3]>() + 3 * std::mem::size_of::<usize>();
    charge.set(mesh.count * per_facet);
    watch.check()?;
    let sides = across(mesh, watch);
    watch.check()?;

    // the facets joined, the smaller set under the larger, so no chain is longer than the count's logarithm
    let mut up: Vec<usize> = (0..mesh.count).collect();
    let mut size = vec![1usize; mesh.count];
    let top = |up: &[usize], mut t: usize| {
        while up[t] != t {
            t = up[t];
        }
        t
    };
    for (t, s) in watch.watched(sides.iter().enumerate()) {
        for a in s.iter().flatten().filter(|a| a.alike > LIKE_LEAST) {
            let (x, y) = (top(&up, t), top(&up, a.side / 3));
            if x != y {
                let (small, large) = if size[x] < size[y] { (x, y) } else { (y, x) };
                up[small] = large;
                size[large] += size[small];
            }
        }
    }
    watch.check()?;
    // the groups numbered as their first facets come
    let mut number = size;
    number.fill(usize::MAX);
    let mut owner = vec![0usize; mesh.count];
    let mut groups: Vec<LikeGroup> = Vec::new();
    for t in watch.indices(mesh.count) {
        let r = top(&up, t);
        if number[r] == usize::MAX {
            number[r] = groups.len();
            groups.push(LikeGroup::default());
        }
        owner[t] = number[r];
        groups[number[r]].facets += 1;
    }
    watch.check()?;
    drop((up, number));
    charge.set(mesh.count * per_facet + vec_bytes(&groups));
    watch.check()?;

    // how alike the facets side by side within each are
    let mut pairs = vec![0usize; groups.len()];
    for (t, s) in watch.watched(sides.iter().enumerate()) {
        for a in s.iter().flatten().filter(|a| owner[a.side / 3] == owner[t]) {
            groups[owner[t]].alike += a.alike;
            pairs[owner[t]] += 1;
        }
    }
    for (g, n) in watch.watched(groups.iter_mut().zip(&pairs)) {
        g.alike /= (*n).max(1) as f64;
    }
    drop(pairs);

    let (mut perimeters, outlines) = perimeters(mesh, &owner, &sides, watch)?;
    drop(sides);
    let mut longest = vec![0.0f64; groups.len()];
    for p in watch.watched(&perimeters) {
        if p.length > longest[p.group] {
            longest[p.group] = p.length;
            groups[p.group].rough = p.rough;
        }
    }
    watch.check()?;

    // the best first; of two as good, the one whose first facet comes first
    let mut order: Vec<usize> = (0..groups.len()).collect();
    order.sort_by(|&a, &b| groups[b].value().total_cmp(&groups[a].value()).then(a.cmp(&b)));
    let mut rank = vec![0usize; groups.len()];
    for (i, &g) in watch.watched(order.iter().enumerate()) {
        rank[g] = i;
    }
    let sorted: Vec<LikeGroup> = watch.map(&order, |&g| groups[g]);
    for o in watch.watched(&mut owner) {
        *o = rank[*o];
    }
    for p in watch.watched(&mut perimeters) {
        p.group = rank[p.group];
    }
    watch.check()?;
    Ok(Likeness { owner, groups: sorted, perimeters, outlines })
}

/// The closed perimeters of the groups `owner` gives the facets, and their sides. A side is on one where the facet across
/// (`sides`) is another group's, or none is (outline_ng::walk).
fn perimeters(mesh: &Mesh, owner: &[usize], sides: &[[Option<Across>; 3]], watch: &Watch) -> Result<(Vec<Perimeter>, Vec<usize>), Error> {
    let mut charge = watch.charge("the groups' perimeters");
    let n = 3 * sides.len();
    let start = |i: usize| mesh.corner(i / 3, i % 3);
    let facing = |i: usize| sides[i / 3][i % 3].map(|a| a.side);
    // the side across, where it is the group's own; each the other's, else neither's (more than two facets on an edge)
    let inner = |i: usize| facing(i).filter(|&j| owner[j / 3] == owner[i / 3] && facing(j) == Some(i));
    let mut seen = vec![false; n];
    let (mut found, mut outlines): (Vec<Perimeter>, Vec<usize>) = (Vec::new(), Vec::new());
    let mut corners: Vec<V3> = Vec::new();
    for first in watch.indices(n) {
        if seen[first] || inner(first).is_some() {
            continue;
        }
        let from = outlines.len();
        corners.clear();
        let on_side = |i: usize| {
            seen[i] = true;
            outlines.push(i);
            // a side of no length turns nowhere
            if norm(sub(start(next_side(i)), start(i))) > 0.0 {
                corners.push(start(i));
            }
        };
        walk(first, &inner, watch, on_side, |_| {});
        watch.check()?;
        let (mut turned, mut length) = (0.0, 0.0);
        let m = corners.len();
        for k in watch.indices(m) {
            let (a, v, b) = (corners[(k + m - 1) % m], corners[k], corners[(k + 1) % m]);
            length += norm(sub(b, v));
            turned += turning_at(v, a, b);
        }
        let rough = (turned - std::f64::consts::TAU).max(0.0).to_degrees() / m.max(1) as f64;
        found.push(Perimeter { group: owner[first / 3], sides: outlines.len() - from, length, rough });
        charge.at(found.len(), || n + vec_bytes(&found) + vec_bytes(&outlines) + vec_bytes(&corners));
    }
    charge.set(n + vec_bytes(&found) + vec_bytes(&outlines) + vec_bytes(&corners));
    watch.check()?;
    Ok((found, outlines))
}

/// `order` (facets) by the groups `like` gives them, the best group's first, each group's in the order they were.
///
/// # Errors
/// Error::Cancelled once `watch` says so; Error::OverQuota past its memory quota.
pub(super) fn best_first(order: &[usize], like: &Likeness, watch: &Watch) -> Result<Vec<usize>, Error> {
    let mut charge = watch.charge("the seeds by group");
    charge.set((order.len() + like.groups.len()) * std::mem::size_of::<usize>());
    watch.check()?;
    // where each group's facets begin
    let mut at = vec![0usize; like.groups.len() + 1];
    for &t in watch.watched(order) {
        at[like.owner[t] + 1] += 1;
    }
    for g in watch.indices(like.groups.len()) {
        at[g + 1] += at[g];
    }
    watch.check()?;
    let mut out = vec![0usize; order.len()];
    for &t in watch.watched(order) {
        let place = &mut at[like.owner[t]];
        out[*place] = t;
        *place += 1;
    }
    watch.check()?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A rectangle of unit squares, `x` by `y`, two facets each (a square's first below its diagonal).
    fn grid(x: usize, y: usize) -> Mesh {
        let mut v = Vec::new();
        for j in 0..y {
            for i in 0..x {
                for (a, b) in [(0, 0), (1, 0), (1, 1), (0, 0), (1, 1), (0, 1)] {
                    v.extend([(i + a) as f64, (j + b) as f64, 0.0]);
                }
            }
        }
        Mesh::new(v).unwrap()
    }

    /// The perimeters of 8 x 8 squares, each facet's group by its square and which half it is: the group, its sides' count,
    /// its length, its roughness.
    fn round(group: impl Fn(usize, usize, usize) -> usize) -> Vec<(usize, usize, f64, f64)> {
        let m = grid(8, 8);
        let owner: Vec<usize> = (0..m.count).map(|t| group(t / 2 % 8, t / 16, t % 2)).collect();
        let watch = Watch::none();
        let (found, sides) = perimeters(&m, &owner, &across(&m, &watch), &watch).unwrap();
        assert_eq!(found.iter().map(|p| p.sides).sum::<usize>(), sides.len());
        // each closes: a side ends where the next begins, the last where the first does
        let mut from = 0;
        for p in &found {
            let own = &sides[from..from + p.sides];
            from += p.sides;
            for (k, &i) in own.iter().enumerate() {
                let then = own[(k + 1) % own.len()];
                assert_eq!(m.corner(i / 3, (i + 1) % 3), m.corner(then / 3, then % 3));
                assert_eq!(owner[i / 3], p.group);
            }
        }
        found.iter().map(|p| (p.group, p.sides, p.length, (p.rough * 10.0).round() / 10.0)).collect()
    }

    #[test]
    fn the_perimeters_close_and_turn_no_more_than_once_unless_rough() {
        assert_eq!(round(|_, _, _| 0), [(0, 32, 32.0, 0.0)]);
        // a hole has its own
        let hole = round(|x, y, _| usize::from((3..5).contains(&x) && (3..5).contains(&y)));
        assert_eq!(hole, [(0, 32, 32.0, 0.0), (0, 8, 8.0, 0.0), (1, 8, 8.0, 0.0)]);
        // two squares that touch in a corner: two perimeters, the hole round both one, turning back at the corner
        let touching = round(|x, y, _| usize::from((x, y) == (2, 2) || (x, y) == (3, 3)));
        assert_eq!(touching, [(0, 32, 32.0, 0.0), (0, 8, 8.0, 45.0), (1, 4, 4.0, 0.0), (1, 4, 4.0, 0.0)]);
        // a sawtooth: rough on both its sides
        let saw = round(|_, y, half| usize::from(y > 3 || (y == 3 && half == 1)));
        assert!(saw.iter().all(|p| p.3 > 50.0), "{saw:?}");
    }

    #[test]
    fn the_seeds_begin_in_the_best_group() {
        // a row of squares, then one facet pair ten times as long: no likeness between them
        let mut v = grid(6, 1).positions;
        v.extend([6., 0., 0., 66., 0., 0., 66., 1., 0., 6., 0., 0., 66., 1., 0., 6., 1., 0.]);
        // the long ones first in the file
        v.rotate_right(18);
        let m = Mesh::new(v).unwrap();
        let like = likeness(&m, &Watch::none()).unwrap();
        assert_eq!(like.groups.iter().map(|g| g.facets).collect::<Vec<_>>(), [12, 2]);
        assert!(like.groups[0].value() > like.groups[1].value());
        assert_eq!((like.owner[0], like.owner[2]), (1, 0));
        assert!(like.groups.iter().all(|g| g.alike > 0.99 && g.rough < 1e-6));
        // within a group the order given stays
        let order: Vec<usize> = (0..m.count).rev().collect();
        let seeds = best_first(&order, &like, &Watch::none()).unwrap();
        assert_eq!(seeds, (2..m.count).rev().chain([1, 0]).collect::<Vec<_>>());
    }
}
