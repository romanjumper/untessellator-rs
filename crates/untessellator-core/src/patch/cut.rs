//! A guide drawn as a curve over the facets, where the mesh has no line of edges for it to run along ([`Guide::on`]):
//! the region cut along it. The fit's steps (guides.rs) take a guide as a chain of the region's vertices joined by its
//! edges, so in a copy of the region each edge the curve crosses gets a vertex there and the facets between are split
//! along it: the chain is then there as any other, and two curves crossing within a facet share a vertex.
//!
//! The copy is for the map alone. The vertices added lie on the facets, off the surface the facets stand for by their
//! sag, so they are no points for the surface to pass by: the fit holds them on their line along the surface only
//! ([`super::Points`]), and measures the region's own vertices as ever.

use super::super::geom::*;
use super::super::hashing::HashMap;
use super::super::mesh::Mesh;
use super::super::watch::{Watch, map_bytes, vec_bytes};
use super::guides::{Guide, weld_of};
use super::{NONE, Refused, Region, key, stopped};

/// Nearer a vertex than this share of the tolerance, a curve takes that vertex: a guide's vertices are held within the
/// tolerance of its line, so what the line is moved by must be well under it.
const SNAP: f64 = 0.25;

/// Where a guide's curve crosses the mesh: a point of an edge, `share` of the way from its first end to its second (0
/// or 1: the vertex there).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Crossing {
    pub ends: [V3; 2],
    pub share: f64,
}

/// A region cut along its guides' curves: its own vertices first, numbered as they were, then those added.
pub(super) struct Cut {
    pub(super) region: Region,
    /// Each guide's chain of vertices (NONE where it leaves the region).
    pub(super) chains: Vec<Vec<u32>>,
    /// Each added vertex's place on its curve (the smooth curve's own point, off the facets by their sag).
    pub(super) places: Vec<V3>,
}

impl Cut {
    pub(super) fn bytes(&self) -> usize {
        vec_bytes(&self.region.points) + vec_bytes(&self.region.tris) + vec_bytes(&self.places) + self.chains.iter().map(vec_bytes).sum::<usize>()
    }
}

/// The region being cut.
struct Cutter<'a> {
    /// Its facets before any cut: a piece's plane and neighbours are its facet's.
    whole: &'a [[u32; 3]],
    points: Vec<V3>,
    places: Vec<V3>,
    tris: Vec<[u32; 3]>,
    /// The pieces (places in `tris`) of each facet cut.
    parts: HashMap<u32, Vec<u32>>,
    /// Each whole edge's one or two facets.
    edges: HashMap<(u32, u32), [u32; 2]>,
    /// Each edge cut (whole, or a piece of one, or one between pieces): the vertex put on it.
    halves: HashMap<(u32, u32), u32>,
    snap: f64,
}

impl Cutter<'_> {
    fn at(&self, v: u32) -> V3 {
        self.points.get(v as usize).copied().unwrap_or_default()
    }

    fn pieces(&self, f: u32) -> Vec<u32> {
        self.parts.get(&f).cloned().unwrap_or_else(|| vec![f])
    }

    /// A vertex put at `p` on the edge x-y of a piece of facet `f`: every piece with that edge split in two.
    fn split(&mut self, f: u32, x: u32, y: u32, p: V3, place: V3) -> u32 {
        let new = self.points.len() as u32;
        self.points.push(p);
        self.places.push(place);
        self.halves.insert(key(x, y), new);
        // the facet and those beside it: a piece's edge may lie along its facet's
        let mut about = vec![f];
        if let Some(t) = self.whole.get(f as usize) {
            for k in 0..3 {
                for g in self.edges.get(&key(t[k], t[(k + 1) % 3])).copied().unwrap_or([NONE; 2]) {
                    if g != NONE && !about.contains(&g) {
                        about.push(g);
                    }
                }
            }
        }
        for g in about {
            let mut pieces = self.pieces(g);
            let mut cut = false;
            for i in 0..pieces.len() {
                let Some(t) = self.tris.get(pieces[i] as usize).copied() else { continue };
                let Some(k) = (0..3).find(|&k| key(t[k], t[(k + 1) % 3]) == key(x, y)) else { continue };
                let (a, b, c) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
                self.tris[pieces[i] as usize] = [a, new, c];
                pieces.push(self.tris.len() as u32);
                self.tris.push([new, b, c]);
                cut = true;
            }
            if cut {
                self.parts.insert(g, pieces);
            }
        }
        new
    }

    /// The vertex `share` of the way along the whole edge a-b, put there unless one is within the snap.
    fn on_edge(&mut self, a: u32, b: u32, share: f64, place: V3, watch: &Watch) -> u32 {
        let Some(&[f, _]) = self.edges.get(&key(a, b)) else { return NONE };
        let (pa, along) = (self.at(a), sub(self.at(b), self.at(a)));
        let long = norm(along);
        let (mut x, mut y, mut lo, mut hi) = (a, b, 0.0, 1.0);
        while !watch.ticks(1) {
            if (share - lo) * long <= self.snap {
                return x;
            }
            if (hi - share) * long <= self.snap {
                return y;
            }
            match self.halves.get(&key(x, y)) {
                Some(&m) => {
                    let at = dot(sub(self.at(m), pa), along) / (long * long);
                    if share < at { (y, hi) = (m, at) } else { (x, lo) = (m, at) }
                }
                None => return self.split(f, x, y, add(pa, scale(along, share)), place),
            }
        }
        NONE
    }

    /// From vertex `p` straight to vertex `q` over facet `f`, both on it: the pieces between split, each vertex come by
    /// put on `chain`, `q` last. Not reached (numbers that tell nothing): a gap before it.
    fn across(&mut self, f: u32, p: u32, q: u32, chain: &mut Vec<u32>, watch: &Watch) {
        let Some(corners) = self.whole.get(f as usize).map(|t| t.map(|v| self.at(v))) else { return };
        let u = normalize(sub(corners[1], corners[0]));
        let v = cross(normalize(cross(sub(corners[1], corners[0]), sub(corners[2], corners[0]))), u);
        let flat = |a: V3, b: V3| [dot(sub(b, a), u), dot(sub(b, a), v)];
        let turn = |a: [f64; 2], b: [f64; 2]| a[0] * b[1] - a[1] * b[0];
        let mut here = p;
        // each step takes an edge between pieces, or comes to its end: no more steps than there are of them, twice
        let most = 2 * self.pieces(f).len() + 8;
        for _ in 0..most {
            if here == q || watch.ticks(1) {
                return;
            }
            let about: Vec<[u32; 3]> =
                self.pieces(f).iter().filter_map(|&t| self.tris.get(t as usize).copied()).filter(|t| t.contains(&here)).collect();
            if about.iter().any(|t| t.contains(&q)) {
                chain.push(q);
                return;
            }
            let to = flat(self.at(here), self.at(q));
            let next = about.iter().find_map(|t| {
                let k = t.iter().position(|&c| c == here)?;
                let (x, y) = (t[(k + 1) % 3], t[(k + 2) % 3]);
                let (a, b) = (turn(flat(self.at(here), self.at(x)), to), turn(to, flat(self.at(here), self.at(y))));
                (a >= 0.0 && b >= 0.0 && a + b > 0.0).then(|| (x, y, a / (a + b)))
            });
            let Some((x, y, share)) = next else { break };
            let (px, along) = (self.at(x), sub(self.at(y), self.at(x)));
            here = if share * norm(along) <= self.snap {
                x
            } else if (1.0 - share) * norm(along) <= self.snap {
                y
            } else {
                let s = add(px, scale(along, share));
                self.split(f, x, y, s, s)
            };
            if chain.contains(&here) {
                break;
            }
            chain.push(here);
        }
        chain.push(NONE);
        chain.push(q);
    }
}

/// The region `r` cut along the curves of `guides` (each guide's chain given, those along edges too: a curve may cross
/// one of their edges); None where no guide is a curve. `tol`: the fit's tolerance.
pub(super) fn cut(mesh: &Mesh, r: &Region, guides: &[Guide], tol: f64, watch: &Watch) -> Result<Option<Cut>, Refused> {
    if guides.iter().all(|g| g.on.is_empty()) {
        return Ok(None);
    }
    let mut held = watch.charge("a patch cut along its curves");
    let weld = weld_of(mesh);
    let mut ids: HashMap<[i64; 3], u32> = HashMap::default();
    for (i, &p) in watch.watched(r.points.iter().enumerate()) {
        if held.at(i, || map_bytes(&ids)) {
            break;
        }
        ids.entry(weld(p)).or_insert(i as u32);
    }
    watch.check()?;
    let mut edges: HashMap<(u32, u32), [u32; 2]> = HashMap::default();
    for (t, tri) in watch.watched(r.tris.iter().enumerate()) {
        if held.at(t, || map_bytes(&ids) + map_bytes(&edges)) {
            break;
        }
        for k in 0..3 {
            let e = edges.entry(key(tri[k], tri[(k + 1) % 3])).or_insert([NONE; 2]);
            if e[0] == NONE { e[0] = t as u32 } else { e[1] = t as u32 }
        }
    }
    watch.check()?;
    let id = |p: V3| if finite3(p) { ids.get(&weld(p)).copied().unwrap_or(NONE) } else { NONE };
    let mut c = Cutter {
        whole: &r.tris,
        points: r.points.clone(),
        places: Vec::new(),
        tris: r.tris.clone(),
        parts: HashMap::default(),
        edges,
        halves: HashMap::default(),
        snap: SNAP * tol,
    };
    let fixed = map_bytes(&ids) + map_bytes(&c.edges);
    let mut chains: Vec<Vec<u32>> = Vec::with_capacity(guides.len());
    for g in watch.watched(guides) {
        if g.on.is_empty() {
            chains.push(watch.map(&g.points, |&p| id(p)));
            continue;
        }
        let mut chain: Vec<u32> = Vec::with_capacity(g.on.len());
        // the edge or vertex (twice the same) come by last, and the vertex put there
        let mut last: Option<([u32; 2], u32)> = None;
        for (i, x) in watch.watched(g.on.iter().enumerate()) {
            if held.at(i, || {
                let pieces = 2 * map_bytes(&c.parts) + vec_bytes(&c.points) + vec_bytes(&c.places) + vec_bytes(&c.tris);
                fixed + pieces + map_bytes(&c.halves) + vec_bytes(&chain) + chains.iter().map(vec_bytes).sum::<usize>()
            }) {
                break;
            }
            let share = x.share.clamp(0.0, 1.0);
            let ends = match x.ends.map(id) {
                [a, _] if share == 0.0 => [a; 2],
                [_, b] if share == 1.0 => [b; 2],
                e => e,
            };
            let known = ends[0] != NONE && ends[1] != NONE && share.is_finite();
            let v = match ends {
                _ if !known => NONE,
                [a, b] if a == b => a,
                [a, b] => c.on_edge(a, b, share, g.points.get(i).copied().unwrap_or_default(), watch),
            };
            if v == NONE {
                chain.push(NONE);
                last = None;
                continue;
            }
            match last {
                None => chain.push(v),
                Some((_, p)) if p == v => {}
                Some((before, p)) => match shared(&c, before, ends) {
                    Some(f) => c.across(f, p, v, &mut chain, watch),
                    None => chain.extend([NONE, v]),
                },
            }
            last = Some((ends, v));
        }
        watch.check()?;
        chains.push(chain);
    }
    watch.check()?;
    // an edge of a chain cut after it (by a curve crossing it): its pieces in its place
    for chain in &mut chains {
        let mut out: Vec<u32> = Vec::with_capacity(chain.len());
        for &v in watch.watched(chain.iter()) {
            let from = out.last().copied().unwrap_or(NONE);
            let mut to = vec![v];
            let mut at = from;
            while let Some(&w) = to.last() {
                if watch.ticks(1) {
                    return Err(stopped(watch));
                }
                match c.halves.get(&key(at, w)) {
                    Some(&m) if at != NONE && w != NONE => to.push(m),
                    _ => {
                        out.push(w);
                        at = w;
                        to.pop();
                    }
                }
            }
        }
        *chain = out;
    }
    watch.check()?;
    Ok(Some(Cut { region: Region { points: c.points, tris: c.tris }, chains, places: c.places }))
}

/// A whole facet that holds both `a` and `b`, each the two ends of an edge or one vertex twice.
fn shared(c: &Cutter, a: [u32; 2], b: [u32; 2]) -> Option<u32> {
    let of = |e: [u32; 2]| c.edges.get(&key(e[0], e[1])).copied().unwrap_or([NONE; 2]);
    let holds = |f: u32, e: [u32; 2]| c.whole.get(f as usize).is_some_and(|t| e.iter().all(|v| t.contains(v)));
    // two vertices: the edge between them
    let near = if a[0] == a[1] && b[0] == b[1] {
        of([a[0], b[0]])
    } else if a[0] == a[1] {
        of(b)
    } else {
        of(a)
    };
    near.into_iter().find(|&f| f != NONE && holds(f, a) && holds(f, b))
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::super::hashing::HashSet;
    use super::super::guides::{Use, Way, on_line};
    use super::super::*;
    use super::*;

    /// A sheet of `n` x `n` cells over `side` squared on the surface `g`, its inner vertices moved by up to 0.36 of a
    /// cell and its cells cut either way, both by chance: no line of its edges runs along anything. With it each facet's
    /// corners' parameters.
    fn messy(g: &dyn Fn(f64, f64) -> V3, n: usize, side: f64, seed: u64, keep: &dyn Fn(f64, f64) -> bool) -> (Mesh, Vec<[[f64; 2]; 3]>) {
        let mut s = seed;
        let mut chance = || {
            s = s * 16_807 % 2_147_483_647;
            s as f64 / 2_147_483_647.0
        };
        let cell = side / n as f64;
        let mut at = Vec::new();
        for j in 0..=n {
            for i in 0..=n {
                let mut off = |k: usize| if k > 0 && k < n { 0.36 * (2.0 * chance() - 1.0) } else { 0.0 };
                let (a, b) = (off(i), off(j));
                at.push([(i as f64 + a) * cell, (j as f64 + b) * cell]);
            }
        }
        let up = |t: &[[f64; 2]; 3]| (t[1][0] - t[0][0]) * (t[2][1] - t[0][1]) - (t[1][1] - t[0][1]) * (t[2][0] - t[0][0]) > 0.02 * cell * cell;
        let mut tris: Vec<[[f64; 2]; 3]> = Vec::new();
        for j in 0..n {
            for i in 0..n {
                let p = |i: usize, j: usize| at[j * (n + 1) + i];
                let (a, b, c, d) = (p(i, j), p(i + 1, j), p(i + 1, j + 1), p(i, j + 1));
                let mut ways = vec![[[a, b, c], [a, c, d]], [[a, b, d], [b, c, d]]];
                ways.retain(|w| w.iter().all(up));
                let way = ways[if chance() < 0.5 { 0 } else { ways.len() - 1 }];
                tris.extend(way.iter().filter(|t| keep((t[0][0] + t[1][0] + t[2][0]) / 3.0, (t[0][1] + t[1][1] + t[2][1]) / 3.0)));
            }
        }
        (Mesh::new(tris.iter().flatten().flat_map(|p| g(p[0], p[1])).collect()).unwrap(), tris)
    }

    /// The curve of the surface `g` over the parameters' path `path`, as the page gives one: where it crosses the edges.
    /// `turn`: turned off the vertices it would run by exactly.
    fn drawn(g: &dyn Fn(f64, f64) -> V3, tris: &[[[f64; 2]; 3]], way: Way, path: &[[f64; 2]], jump: bool) -> Guide {
        let mut met: Vec<(f64, [[f64; 2]; 2], f64)> = Vec::new();
        for (i, w) in path.windows(2).enumerate() {
            let d = [w[1][0] - w[0][0], w[1][1] - w[0][1]];
            for t in tris {
                for k in 0..3 {
                    // each edge once, whichever facet it is met in
                    let (a, b) = (t[k], t[(k + 1) % 3]);
                    let (a, b) = if a < b { (a, b) } else { (b, a) };
                    let e = [b[0] - a[0], b[1] - a[1]];
                    let det = d[0] * e[1] - d[1] * e[0];
                    let r = [a[0] - w[0][0], a[1] - w[0][1]];
                    let (s, u) = ((r[0] * e[1] - r[1] * e[0]) / det, (r[0] * d[1] - r[1] * d[0]) / det);
                    if (-1e-9..1.0 - 1e-9).contains(&s) && (-1e-9..=1.0 + 1e-9).contains(&u) {
                        met.push((i as f64 + s, [a, b], u.clamp(0.0, 1.0)));
                    }
                }
            }
        }
        met.sort_by(|a, b| a.0.total_cmp(&b.0));
        met.dedup_by(|a, b| a.1 == b.1);
        let on_path = |s: f64| {
            let i = (s.max(0.0) as usize).min(path.len() - 2);
            [0, 1].map(|k| path[i][k] + (s - i as f64) * (path[i + 1][k] - path[i][k]))
        };
        Guide {
            way,
            jump,
            points: met.iter().map(|m| on_path(m.0)).map(|p| g(p[0], p[1])).collect(),
            on: met.iter().map(|m| Crossing { ends: m.1.map(|p| g(p[0], p[1])), share: m.2 }).collect(),
        }
    }

    fn all(m: &Mesh) -> Vec<usize> {
        (0..m.count).collect()
    }

    fn saddle(a: f64, b: f64) -> V3 {
        [a, b, ((a - 5.0).powi(2) - (b - 5.0).powi(2)) / 10.0]
    }

    /// A curve of `n` steps from `a` to `b` in the parameters, bowed by `bow` across.
    fn bowed(a: [f64; 2], b: [f64; 2], bow: f64) -> Vec<[f64; 2]> {
        let d = [b[0] - a[0], b[1] - a[1]];
        (0..=40)
            .map(|i| i as f64 / 40.0)
            .map(|t| {
                let h = bow * (std::f64::consts::PI * t).sin();
                [a[0] + t * d[0] - h * d[1] / d[0].hypot(d[1]), a[1] + t * d[1] + h * d[0] / d[0].hypot(d[1])]
            })
            .collect()
    }

    /// Two curves crossing, and one along the mesh's edges both cross: each chain whole, over edges of the cut region;
    /// the region the same surface still (its area, its border's turn: `shape` takes it), its own vertices as they were.
    #[test]
    fn a_region_cut_is_the_same_surface_with_the_curves_edges() {
        let w = Watch::none();
        for seed in 1..=40 {
            let (m, tris) = messy(&saddle, 14, 10.0, seed, &|_, _| true);
            let guides = [
                drawn(&saddle, &tris, Way::U, &bowed([0.0, 4.1], [10.0, 5.3], 0.6), false),
                drawn(&saddle, &tris, Way::V, &bowed([6.2, 0.0], [4.4, 10.0], -0.5), false),
            ];
            let r = region(&m, &all(&m), &w).unwrap();
            let c = cut(&m, &r, &guides, 1e-3, &w).unwrap().expect("curves");
            assert!(c.region.points.starts_with(&r.points) && c.region.points.len() == r.points.len() + c.places.len());
            let area = |r: &Region| -> f64 {
                r.tris
                    .iter()
                    .map(|t| t.map(|v| r.points[v as usize]))
                    .map(|p| norm(cross(sub(p[1], p[0]), sub(p[2], p[0]))))
                    .inspect(|a| assert!(*a > 0.0, "seed {seed}: a piece of no area"))
                    .sum()
            };
            assert!((area(&c.region) / area(&r) - 1.0).abs() < 1e-9, "seed {seed}: {} for {}", area(&c.region), area(&r));
            shape(&c.region, &w).unwrap_or_else(|e| panic!("seed {seed}: {}", e.why()));
            let edges: HashSet<(u32, u32)> = c.region.tris.iter().flat_map(|t| [key(t[0], t[1]), key(t[1], t[2]), key(t[2], t[0])]).collect();
            for (k, chain) in c.chains.iter().enumerate() {
                assert!(chain.len() > 14, "seed {seed}: curve {k} of {} vertices", chain.len());
                for e in chain.windows(2) {
                    assert!(edges.contains(&key(e[0], e[1])), "seed {seed}: curve {k} has a gap at {e:?}");
                }
            }
            assert_eq!(c.chains[0].iter().filter(|v| c.chains[1].contains(v)).count(), 1, "seed {seed}: they cross once");
        }
        let (m, _) = messy(&saddle, 6, 10.0, 1, &|_, _| true);
        let r = region(&m, &all(&m), &w).unwrap();
        assert!(cut(&m, &r, &[], 1e-3, &w).unwrap().is_none());
    }

    /// How far the curve's own places lie from the iso-parameter line of `s` at `level`.
    fn off(s: &Nurbs, g: &Guide, level: f64) -> f64 {
        let k = usize::from(g.way == Way::V);
        let dom = s.domain()[k];
        let at = |t: f64| if k == 0 { [t, level] } else { [level, t] };
        let held = if k == 0 { [f64::NAN, level] } else { [level, f64::NAN] };
        let far = |&q: &V3| {
            let near = (0..=500).map(|i| dom[0] + (dom[1] - dom[0]) * f64::from(i) / 500.0);
            let t = near.min_by(|x, y| norm(sub(s.point(at(*x)), q)).total_cmp(&norm(sub(s.point(at(*y)), q)))).unwrap();
            on_line(s, q, at(t), held).0
        };
        g.points.iter().map(far).fold(0.0, f64::max)
    }

    /// Curves drawn over a mesh with no edges along them are iso-parameter lines, every vertex held; the patch's numbers
    /// are its vertices', not the curves' points'.
    #[test]
    fn curves_over_the_facets_are_iso_parameter_lines() {
        for seed in [3, 8] {
            let (m, tris) = messy(&saddle, 24, 10.0, seed, &|_, _| true);
            let tol = 0.02;
            let plain = fit(&m, &all(&m), tol, &Watch::none()).unwrap();
            let guides = [
                drawn(&saddle, &tris, Way::U, &bowed([0.0, 4.1], [10.0, 5.3], 0.6), false),
                drawn(&saddle, &tris, Way::V, &bowed([6.2, 0.0], [4.4, 10.0], -0.5), false),
            ];
            for guides in [&guides[..1], &guides[..]] {
                let got = fit_guided(&m, &all(&m), tol, guides, &Watch::none()).unwrap_or_else(|e| panic!("{}", e.why()));
                let s = &got.patch.surface;
                let lines: Vec<f64> = guides.iter().zip(&got.levels).map(|(g, l)| l.map_or(f64::NAN, |l| off(s, g, l) / tol)).collect();
                println!(
                    "seed {seed}: {:?} for {:?}, worst {:.2} tol, lines off {lines:.2?} tol",
                    s.count(),
                    plain.surface.count(),
                    got.patch.worst / tol
                );
                assert!(got.uses.iter().all(|u| *u == Use::Used), "{:?}", got.uses);
                assert_eq!(got.patch.vertices, plain.vertices);
                let far = (0..m.count).flat_map(|t| [0, 1, 2].map(|k| s.distance(m.corner(t, k)).abs())).fold(0.0, f64::max);
                assert!(far <= tol * (1.0 + 1e-6) && got.patch.worst <= tol, "{far}");
                // the line holds the curve's points on the facets; its own places are off those by their sag
                assert!(lines.iter().all(|&l| l <= 2.0), "{lines:?}");
            }
        }
    }

    /// A curve that turns back on itself is no line of one parameter: refused, and the fit the plain one.
    #[test]
    fn a_curve_turning_back_is_not_followed() {
        let (m, tris) = messy(&saddle, 24, 10.0, 3, &|_, _| true);
        let back: Vec<[f64; 2]> =
            (0..=60).map(|i| f64::from(i) / 60.0 * std::f64::consts::PI).map(|t| [2.0 + 6.0 * t.sin(), 5.0 - 2.0 * t.cos()]).collect();
        let got = fit_guided(&m, &all(&m), 0.02, &[drawn(&saddle, &tris, Way::U, &back, false)], &Watch::none()).unwrap();
        assert!(matches!(got.uses[..], [Use::Folds | Use::Loose]), "{:?}", got.uses);
        assert_eq!(got.patch, fit(&m, &all(&m), 0.02, &Watch::none()).unwrap());
    }

    /// A disc of a cylinder, its axis skew to everything: a curve drawn along the axis makes the net smaller, as a line
    /// of edges does (RFC 0006, section 8). One off the mesh is not used, and the fit is the plain one.
    #[test]
    fn a_curve_lays_the_axes_where_no_edge_can() {
        let roll = |a: f64, b: f64| {
            let (x, y) = ((a + b - 10.0) / 2f64.sqrt(), (a - b) / 2f64.sqrt());
            [8.0 * (x / 8.0).sin(), y, 8.0 * (x / 8.0).cos()]
        };
        let (m, tris) = messy(&roll, 28, 10.0, 5, &|a, b| (a - 5.0).hypot(b - 5.0) < 4.6);
        let tol = 0.004;
        let plain = fit(&m, &all(&m), tol, &Watch::none()).unwrap();
        // along the axis: a - b runs, a + b stays
        let axis = drawn(&roll, &tris, Way::U, &[[1.0, 9.0], [9.0, 1.0]], false);
        let got = fit_guided(&m, &all(&m), tol, std::slice::from_ref(&axis), &Watch::none()).unwrap();
        println!("{:?} for {:?}: {:?}", got.patch.surface.count(), plain.surface.count(), got.uses);
        assert_eq!(got.uses, [Use::Used]);
        let size = |p: &Patch| p.surface.count()[0] * p.surface.count()[1];
        assert!(size(&got.patch) < size(&plain));
        let far = |p: V3| add(p, [0.0, 0.0, 5.0]);
        let on = axis.on.iter().map(|c| Crossing { ends: c.ends.map(far), ..*c }).collect();
        let none = fit_guided(&m, &all(&m), tol, &[Guide { on, ..axis }], &Watch::none()).unwrap();
        assert_eq!((none.uses, none.patch), (vec![Use::Outside], plain));
    }

    /// A flat running tangent into an arc, its cells cut by chance: the line between them, drawn over the facets, fixes
    /// the sweep, and marked a break is a double knot of the profile at its place.
    #[test]
    fn a_sweep_line_over_the_facets() {
        let at = |s: f64, h: f64| {
            let a = (s - 5.0).max(0.0) / 6.0;
            [s.min(5.0) + 6.0 * a.sin(), h, 6.0 * (1.0 - a.cos())]
        };
        let (m, tris) = messy(&at, 26, 10.0, 7, &|_, _| true);
        let tol = 1e-3;
        let plain = fit_extruded(&m, &all(&m), tol, &Watch::none()).unwrap();
        for jump in [false, true] {
            let line = drawn(&at, &tris, Way::V, &[[5.0, 0.0], [5.0, 10.0]], jump);
            let got = fit_extruded_along(&m, &all(&m), tol, &[line], &Watch::none()).unwrap_or_else(|e| panic!("{}", e.why()));
            println!("break {jump}: {:?} for {:?}, worst {:.2e}", got.patch.surface.count(), plain.surface.count(), got.patch.worst);
            assert_eq!(got.uses, [Use::Used]);
            let dir = normalize(got.patch.surface.extrusion().expect("an extrusion"));
            assert!(norm(cross(dir, [0.0, 1.0, 0.0])) < 1e-6, "{dir:?}");
            let level = got.levels[0].expect("its place");
            assert!((got.patch.surface.point([level, 0.0])[0] - 5.0).abs() < 0.05, "{:?}", got.patch.surface.point([level, 0.0]));
            if jump {
                assert_eq!(got.patch.surface.knots()[0].iter().filter(|&&k| (k - level).abs() < 0.05).count(), 2);
                assert!(got.patch.surface.count()[0] < plain.surface.count()[0]);
            }
        }
    }
}
