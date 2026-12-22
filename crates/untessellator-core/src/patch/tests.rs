use super::*;
use std::f64::consts::PI;

/// A triangulated sheet: the points `g(a, b)` over a grid of `n` cells on [a0, a1] x [b0, b1], each cell two facets
/// (its lower one (i, j) (i + 1, j) (i, j + 1), its upper one (i + 1, j) (i + 1, j + 1) (i, j + 1)), those whose
/// parameters' centroid `keep` refuses left out. With each facet, the true surface's point at that centroid: a
/// point between the vertices.
struct Sheet {
    mesh: Mesh,
    between: Vec<V3>,
    /// The chord sag: the farthest of the facets' centroids and edge midpoints from the true surface's point at the
    /// same parameters.
    sag: f64,
}

fn sheet(g: &dyn Fn(f64, f64) -> V3, a: [f64; 2], b: [f64; 2], n: [usize; 2], keep: &dyn Fn(f64, f64) -> bool) -> Sheet {
    let at = |i: usize, j: usize| [a[0] + (a[1] - a[0]) * i as f64 / n[0] as f64, b[0] + (b[1] - b[0]) * j as f64 / n[1] as f64];
    let mut flat = Vec::new();
    let mut between = Vec::new();
    let mut sag: f64 = 0.0;
    for i in 0..n[0] {
        for j in 0..n[1] {
            for tri in [[at(i, j), at(i + 1, j), at(i, j + 1)], [at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)]] {
                let c = [(tri[0][0] + tri[1][0] + tri[2][0]) / 3.0, (tri[0][1] + tri[1][1] + tri[2][1]) / 3.0];
                if !keep(c[0], c[1]) {
                    continue;
                }
                for p in tri {
                    flat.extend(g(p[0], p[1]));
                }
                between.push(g(c[0], c[1]));
                for w in [[1.0 / 3.0; 3], [0.5, 0.5, 0.0], [0.0, 0.5, 0.5], [0.5, 0.0, 0.5]] {
                    let on = (0..3).fold([0.0; 3], |acc, k| add(acc, scale(g(tri[k][0], tri[k][1]), w[k])));
                    let ab = (0..3).fold([0.0; 2], |acc, k| [acc[0] + w[k] * tri[k][0], acc[1] + w[k] * tri[k][1]]);
                    sag = sag.max(norm(sub(on, g(ab[0], ab[1]))));
                }
            }
        }
    }
    Sheet { mesh: Mesh::new(flat).unwrap(), between, sag }
}

fn all(mesh: &Mesh) -> Vec<usize> {
    (0..mesh.count).collect()
}

/// The farthest of the mesh's corners from the surface, and of the points between them.
fn distances(s: &Sheet, p: &Patch) -> (f64, f64) {
    let corners = (0..s.mesh.count * 3).map(|c| s.mesh.corner(c / 3, c % 3));
    let on = corners.map(|q| p.surface.distance(q).abs()).fold(0.0, f64::max);
    let off = s.between.iter().map(|&q| p.surface.distance(q).abs()).fold(0.0, f64::max);
    (on, off)
}

/// Between the vertices the fitted surface lies within this many tolerances of the true one. Each vertex is within one
/// tolerance; a smooth surface through them that does not wave between them strays from the true one there by about
/// as much again (the two smooth surfaces' difference, bounded at the vertices, varies smoothly between them), so
/// twice the tolerance holds for a fair fit and a wave of any size beside the tolerance fails.
const BETWEEN: f64 = 2.0;

/// The saddle, the half turn, the plate with a hole, the L and the three-sided cap: each fitted within the
/// tolerance at every vertex, within BETWEEN tolerances between them, with at most the net given, its normal the way
/// the facets face.
/// The five test surfaces: a saddle over a square, a half turn, a plate with a hole, an L and a three-sided cap.
fn five() -> Vec<(&'static str, Sheet)> {
    let curved = |a: f64, b: f64| [a, b, 0.05 * (a * a + a * b) + (b / 3.0).sin()];
    vec![
        ("a saddle over a square", sheet(&|a, b| [a, b, (a * a - b * b) / 10.0], [-5.0, 5.0], [-5.0, 5.0], [40, 40], &|_, _| true)),
        ("a half turn", sheet(&|a, b| [5.0 * a.cos(), b, 5.0 * a.sin()], [0.0, PI], [0.0, 20.0], [60, 40], &|_, _| true)),
        ("a plate with a hole", sheet(&curved, [-5.0, 5.0], [-5.0, 5.0], [40, 40], &|a, b| a.abs() > 2.0 || b.abs() > 2.0)),
        ("an L", sheet(&|a, b| [a, b, 2.0 * (a / 4.0).sin() * (b / 5.0).cos()], [0.0, 10.0], [0.0, 10.0], [40, 40], &|a, b| a < 5.0 || b < 5.0)),
        ("a three-sided cap", sheet(&|a, b| [a, b, (144.0 - a * a - b * b).sqrt()], [0.0, 8.0], [0.0, 8.0], [32, 32], &|a, b| a + b < 8.0)),
    ]
}

/// Each surface fitted at `tol`: within it at every vertex, within BETWEEN of it between them, with at most the net
/// `most` (either way round: which way is u follows the polygon's longest side), its normal the way the facets face.
fn fits_within(name: &str, s: &Sheet, tol: f64, most: [usize; 2]) {
    let p = fit(&s.mesh, &all(&s.mesh), tol, &Watch::none()).unwrap_or_else(|e| panic!("{name}: {}", e.why()));
    let (on, off) = distances(s, &p);
    let net = p.surface.count();
    println!("{name} at {tol:.3e}: net {net:?}, worst {:.3} tol, between {:.3} tol, rms {:.3} tol", on / tol, off / tol, p.rms / tol);
    assert!(on <= tol * (1.0 + 1e-6) && p.worst <= tol, "{name}: a vertex {on} off, tol {tol}");
    assert!(off <= BETWEEN * tol, "{name}: {off} off between the vertices, tol {tol}");
    let (mut n2, mut m2) = (net, most);
    n2.sort_unstable();
    m2.sort_unstable();
    assert!(n2[0] <= m2[0] && n2[1] <= m2[1], "{name}: a net of {net:?}, past {most:?}");
    let facing: f64 = (0..s.mesh.count).map(|t| dot(s.mesh.normals[t], p.surface.normal(s.mesh.centroids[t]))).sum();
    assert!(facing > 0.0, "{name}: turned away");
}

/// The five surfaces at the mesh's tolerance (1e-5 of its diagonal), each with at most the net it reached.
#[test]
fn patches_fit_their_surfaces_within_the_tolerance() {
    let most = [[11, 11], [4, 19], [23, 24], [18, 19], [10, 15]];
    for ((name, s), most) in five().iter().zip(most) {
        fits_within(name, s, s.mesh.exact(), most);
    }
}

/// The five surfaces at their meshes' own chord sag (Sheet::sag): the tolerance a mesh of that fineness is good to,
/// and so the net a person meets on a real file; each with at most the net it reached.
#[test]
fn patches_fit_their_surfaces_within_their_sag() {
    let most = [[7, 7], [4, 11], [13, 13], [10, 11], [5, 7]];
    for ((name, s), most) in five().iter().zip(most) {
        fits_within(name, s, s.sag, most);
    }
}

/// The most unknowns is the lesser of half the vertices (16 at least) and MAX_UNKNOWNS; a fit stopped by the latter
/// says so.
#[test]
fn the_net_has_a_cap_whatever_the_vertices() {
    assert_eq!(cap(10, MAX_UNKNOWNS), (16, false));
    assert_eq!(cap(1000, MAX_UNKNOWNS), (500, false));
    assert_eq!(cap(50_000, MAX_UNKNOWNS), (MAX_UNKNOWNS, true));
    let s = sheet(&|a, b| [a, b, (a * a - b * b) / 10.0], [-5.0, 5.0], [-5.0, 5.0], [20, 20], &|_, _| true);
    match fit_stepped(&s.mesh, &all(&s.mesh), s.mesh.exact(), SOLVER_STEPS, 25, &Watch::none()) {
        Err(e @ Refused::Loose { whole: true, net, .. }) => {
            assert!(net[0] * net[1] <= 25, "{e:?}");
            assert!(e.why().contains("the most a patch may have"), "{}", e.why());
        }
        other => panic!("{other:?}"),
    }
}

/// The same facets twice give the same surface, bit for bit, whatever order they come in.
#[test]
fn the_same_input_gives_the_same_surface() {
    let s = sheet(&|a, b| [a, b, (a * a - b * b) / 10.0], [-5.0, 5.0], [-5.0, 5.0], [20, 20], &|_, _| true);
    let tol = s.mesh.exact();
    let one = fit(&s.mesh, &all(&s.mesh), tol, &Watch::none()).unwrap();
    let mut back = all(&s.mesh);
    back.reverse();
    back.extend(0..10);
    let two = fit(&s.mesh, &back, tol, &Watch::none()).unwrap();
    assert_eq!(one, two);
}

/// A sheet of 10 x 10 cells over [0, 10]^2, folded along a = 5 by `fold` degrees.
fn folded(fold: f64) -> Sheet {
    let (s, c) = fold.to_radians().sin_cos();
    sheet(&|a, b| if a <= 5.0 { [a, b, 0.0] } else { [5.0 + (a - 5.0) * c, b, (a - 5.0) * s] }, [0.0, 10.0], [0.0, 10.0], [10, 10], &|_, _| true)
}

/// The space stops at a crease of the crease angle or more, and crosses a gentler fold.
#[test]
fn the_space_stops_at_creases() {
    let w = Watch::none();
    let sharp = folded(90.0);
    let got = space(&sharp.mesh, 0, None, &w).unwrap();
    assert_eq!(got.len(), 100);
    assert!(got.iter().all(|&t| sharp.mesh.centroids[t][0] < 5.0));
    assert!(got.windows(2).all(|p| p[0] < p[1]), "sorted");
    let gentle = folded(BEND_MAX * 0.5);
    assert_eq!(space(&gentle.mesh, 0, None, &w).unwrap().len(), 200);
    assert!(space(&gentle.mesh, 10_000, None, &w).unwrap().is_empty());
}

/// Barriers along a = 5 all the way across part the sheet; stopping short of its border, the space goes round their
/// end.
#[test]
fn the_space_stops_at_barriers_and_goes_round_their_end() {
    let w = Watch::none();
    let s = folded(0.0);
    // the facets either side of a = 5 in row j: the upper one of cell (4, j), the lower one of cell (5, j)
    let across = |j: usize| ((4 * 10 + j) * 2 + 1, (5 * 10 + j) * 2);
    let whole: Vec<(usize, usize)> = (0..10).map(across).collect();
    let short: Vec<(usize, usize)> = (0..8).map(across).collect();
    let b = Barriers::new(&s.mesh, &whole, &w).unwrap();
    assert_eq!(b.edges(), 10);
    let got = space(&s.mesh, 0, Some(&b), &w).unwrap();
    assert_eq!(got.len(), 100);
    assert!(got.iter().all(|&t| s.mesh.centroids[t][0] < 5.0));
    let b = Barriers::new(&s.mesh, &short, &w).unwrap();
    assert_eq!(space(&s.mesh, 0, Some(&b), &w).unwrap().len(), 200);
}

/// Three facets on one edge: two in a plane, one standing up from their edge.
fn fin() -> Mesh {
    let p: [[V3; 3]; 3] = [
        [[-1.0, 0.0, 0.0], [0.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        [[0.0, 0.0, 0.0], [1.0, 0.5, 0.0], [0.0, 1.0, 0.0]],
        [[0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.5, 1.0]],
    ];
    Mesh::new(p.iter().flatten().flatten().copied().collect()).unwrap()
}

/// The space does not cross an edge of more than two facets, even to a facet flat with its own.
#[test]
fn the_space_stops_at_an_edge_of_three_facets() {
    assert_eq!(space(&fin(), 0, None, &Watch::none()).unwrap(), vec![0]);
}

/// A tube of 24 x 10 cells, open at both ends, all round its axis.
fn tube() -> Sheet {
    sheet(&|a, b| [5.0 * a.cos(), 5.0 * a.sin(), b], [0.0, 2.0 * PI], [0.0, 10.0], [24, 10], &|_, _| true)
}

/// What is refused, each with its reason.
#[test]
fn refusals_say_why() {
    let w = Watch::none();
    let saddle = sheet(&|a, b| [a, b, (a * a - b * b) / 10.0], [-5.0, 5.0], [-5.0, 5.0], [20, 20], &|_, _| true);
    let tol = saddle.mesh.exact();
    let refused = |m: &Mesh, f: &[usize], tol: f64| fit(m, f, tol, &w).err();
    assert_eq!(refused(&saddle.mesh, &[], tol), Some(Refused::Empty));
    assert_eq!(refused(&saddle.mesh, &[1_000_000], tol), Some(Refused::Empty));
    assert_eq!(refused(&saddle.mesh, &[0], 0.0), Some(Refused::NoTolerance));
    assert_eq!(refused(&saddle.mesh, &[0], f64::NAN), Some(Refused::NoTolerance));
    // two corners of the square, apart
    assert_eq!(refused(&saddle.mesh, &[0, 1, saddle.mesh.count - 1], tol), Some(Refused::Apart));
    // closed all round: an octahedron
    let o = |x: f64, y: f64, z: f64| [x, y, z];
    let mut flat = Vec::new();
    for (sx, sy, sz) in [
        (1.0, 1.0, 1.0),
        (-1.0, 1.0, 1.0),
        (1.0, -1.0, 1.0),
        (-1.0, -1.0, 1.0),
        (1.0, 1.0, -1.0),
        (-1.0, 1.0, -1.0),
        (1.0, -1.0, -1.0),
        (-1.0, -1.0, -1.0),
    ] {
        let (a, b, c) = (o(sx, 0.0, 0.0), o(0.0, sy, 0.0), o(0.0, 0.0, sz));
        // outward: turned by the octant's sign
        let tri = if sx * sy * sz > 0.0 { [a, b, c] } else { [a, c, b] };
        flat.extend(tri.iter().flatten());
    }
    let octahedron = Mesh::new(flat).unwrap();
    let closed = refused(&octahedron, &all(&octahedron), 1e-3).unwrap();
    assert_eq!(closed, Refused::Closed);
    assert!(closed.why().contains("seam"));
    // all round a tube
    let t = tube();
    let round = refused(&t.mesh, &all(&t.mesh), t.mesh.exact()).unwrap();
    assert_eq!(round, Refused::Round);
    assert!(round.why().contains("seam"));
    // an edge of three facets
    let f = fin();
    assert_eq!(refused(&f, &all(&f), 1e-3), Some(Refused::Tangled));
    // the parameterisation not converged in its steps
    assert_eq!(fit_stepped(&saddle.mesh, &all(&saddle.mesh), tol, 1, MAX_UNKNOWNS, &w).err(), Some(Refused::Unsolved));
    // a cap too small: 3 x 3 cells of a sphere (16 vertices: 4 x 4 control points at most) held to a nanometre
    let cap = sheet(&|a, b| [a, b, (144.0 - a * a - b * b).sqrt()], [0.0, 6.0], [0.0, 6.0], [3, 3], &|_, _| true);
    match refused(&cap.mesh, &all(&cap.mesh), 1e-9) {
        Some(e @ Refused::Loose { worst, net, whole, .. }) => {
            assert!(worst > 1e-9 && net == [4, 4] && !whole, "{e:?}");
            assert!(e.why().contains("the most these facets allow"), "{}", e.why());
            assert!(e.why().contains("4 x 4") && e.why().contains("seams"), "{}", e.why());
        }
        other => panic!("a cap too small: {other:?}"),
    }
}

/// Stopped at once, the space and the fit say so and give nothing.
#[test]
fn stopped_they_give_nothing() {
    let s = sheet(&|a, b| [a, b, (a * a - b * b) / 10.0], [-5.0, 5.0], [-5.0, 5.0], [20, 20], &|_, _| true);
    let stop = || true;
    let progress = |_: super::super::watch::Progress<'_>| {};
    let w = Watch::new(&stop, &progress);
    assert_eq!(space(&s.mesh, 0, None, &w).err(), Some(Error::Cancelled));
    assert_eq!(fit(&s.mesh, &all(&s.mesh), s.mesh.exact(), &w).err(), Some(Refused::Stopped(Error::Cancelled)));
}

/// The check between the vertices catches a surface that holds every vertex but waves between them: one fitted to the
/// saddle's vertices and to its facets' centroids lifted 5 tolerances (a fine net, the true parameters) holds the
/// vertices within the tolerance and fails BETWEEN.
#[test]
fn a_surface_waving_between_the_vertices_fails_the_check() {
    let f = |a: f64, b: f64| [a, b, (a * a - b * b) / 10.0];
    let s = sheet(&f, [-5.0, 5.0], [-5.0, 5.0], [10, 10], &|_, _| true);
    let tol = s.mesh.exact();
    let w = Watch::none();
    let (mut uv, mut x) = (Vec::new(), Vec::new());
    for i in 0..=10 {
        for j in 0..=10 {
            let (a, b) = (-5.0 + i as f64, -5.0 + j as f64);
            uv.push([a, b]);
            x.push(f(a, b));
        }
    }
    for q in &s.between {
        uv.push([q[0], q[1]]);
        x.push(add(*q, [0.0, 0.0, 5.0 * tol]));
    }
    let inner: Vec<f64> = (1..60).map(|k| -5.5 + 11.0 * k as f64 / 60.0).collect();
    let knots = [clamped(-5.5, 5.5, &inner), clamped(-5.5, 5.5, &inner)];
    let control = fit_net(&knots, &uv, &x, &w).unwrap();
    let surface = Nurbs::new([3, 3], [63, 63], control, knots, &w).unwrap();
    let wave = Patch { surface, worst: 0.0, at: [0.0; 3], rms: 0.0, vertices: 121 };
    let (on, off) = distances(&s, &wave);
    assert!(on <= tol, "the vertices held: {on} against {tol}");
    assert!(off > BETWEEN * tol, "the wave seen: {off} against {}", BETWEEN * tol);
}
