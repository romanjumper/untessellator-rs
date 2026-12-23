//! Boxes gridded by lines given along each axis, as solids made in the tests: lines closer than the solid's
//! tolerance give facet vertices that close (brep.rs merges them).

use untessellator::{mesh::Mesh, painting};

/// A box whose sides lie at the first and last of `lines[k]` along axis k, each side gridded by the lines of its two
/// axes (two facets a cell), every facet outward.
pub fn gridded_box(lines: [&[f64]; 3]) -> Vec<f64> {
    let mut out = Vec::new();
    for k in 0..3 {
        let (u, v) = ((k + 1) % 3, (k + 2) % 3);
        for high in [false, true] {
            let at = if high { *lines[k].last().unwrap() } else { lines[k][0] };
            let p = |i: usize, j: usize| {
                let mut q = [0.0; 3];
                q[k] = at;
                q[u] = lines[u][i];
                q[v] = lines[v][j];
                q
            };
            for i in 0..lines[u].len() - 1 {
                for j in 0..lines[v].len() - 1 {
                    for t in [[p(i, j), p(i + 1, j), p(i + 1, j + 1)], [p(i, j), p(i + 1, j + 1), p(i, j + 1)]] {
                        // e_u x e_v is e_k: outward on the high side, turned on the low one
                        let t = if high { t } else { [t[0], t[2], t[1]] };
                        out.extend(t.iter().flatten());
                    }
                }
            }
        }
    }
    out
}

/// 0, 1, .., n, with `extra` put among them.
pub fn lines(n: usize, extra: &[f64]) -> Vec<f64> {
    let mut l: Vec<f64> = (0..=n).map(|i| i as f64).chain(extra.iter().copied()).collect();
    l.sort_by(f64::total_cmp);
    l
}

/// The mesh with no facet painted.
pub fn unpainted(mesh: &Mesh) -> painting::Painted {
    painting::Painted { owner: vec![-1; mesh.count], unpainted: mesh.count, ..Default::default() }
}

/// A box of `n` x `n` x `n` unit cells with a strip of cells `share` x its tolerance wide after each `every`-th line of
/// each axis: unpainted, a mesh of many facet vertices that close.
pub fn strips(n: usize, every: usize, share: f64) -> Mesh {
    let plain = lines(n, &[]);
    let width = share * Mesh::new(gridded_box([&plain, &plain, &plain])).unwrap().exact();
    let extra: Vec<f64> = (1..n).filter(|i| i % every == 0).map(|i| i as f64 + width).collect();
    let l = lines(n, &extra);
    Mesh::new(gridded_box([&l, &l, &l])).unwrap()
}

/// A box mesh's sides painted each a group on its plane, but the top's facets (the highest along z), left unpainted.
pub fn all_but_the_top(mesh: &Mesh) -> painting::Painted {
    sides(mesh, false)
}

/// A box mesh's six sides painted each a group on its plane (the groups: -x, +x, -y, +y, -z, +z).
pub fn all_sides(mesh: &Mesh) -> painting::Painted {
    sides(mesh, true)
}

/// A box mesh's sides painted each a group on its plane, the top too where `top`.
fn sides(mesh: &Mesh, top: bool) -> painting::Painted {
    let lo =
        (0..3).map(|k| (0..mesh.count).flat_map(|t| (0..3).map(move |c| (t, c))).map(|(t, c)| mesh.corner(t, c)[k]).fold(f64::INFINITY, f64::min));
    let lo: Vec<f64> = lo.collect();
    let hi: Vec<f64> = (0..3)
        .map(|k| (0..mesh.count).flat_map(|t| (0..3).map(move |c| (t, c))).map(|(t, c)| mesh.corner(t, c)[k]).fold(f64::NEG_INFINITY, f64::max))
        .collect();
    let mut owner = vec![-1i64; mesh.count];
    let mut groups = Vec::new();
    for k in 0..3 {
        for high in [false, true] {
            if k == 2 && high && !top {
                continue;
            }
            let at = if high { hi[k] } else { lo[k] };
            let tris: Vec<usize> = (0..mesh.count).filter(|&t| (0..3).all(|c| mesh.corner(t, c)[k] == at)).collect();
            let mut normal = [0.0; 3];
            normal[k] = if high { 1.0 } else { -1.0 };
            let mut origin = [0.0; 3];
            origin[k] = at;
            for &t in &tris {
                owner[t] = groups.len() as i64;
            }
            let surface = Some(untessellator::surface::Surface::Plane { origin, normal });
            groups.push(painting::Group { id: groups.len(), tris, surface, patch: None, max_deviation: 0.0, tol: None });
        }
    }
    let unpainted = owner.iter().filter(|&&o| o < 0).count();
    painting::Painted { owner, groups, unpainted, ..Default::default() }
}
