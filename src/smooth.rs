//! How smooth the groups' outlines are (not in the studio).
//!
//! A group's outline should be as smooth as its tolerance allows: a face's true edge is a smooth curve, and a
//! jagged outline (a staircase of facets along a tangent edge) is a worse face for an export than one a little
//! further from its surface. The measure is the boundary's turning: every mesh edge between two groups is boundary,
//! and at each vertex where a boundary curve just continues (two boundary edges meet) it turns by the angle between
//! them. Vertices where three or more boundary edges meet are corners, where faces meet, and do not count. The
//! total, in turns (2 pi), is 1 for a circular edge and grows with every zig-zag; lower is better. The outline's
//! length, the perimeter (each edge between two groups once: half the sum of the groups' perimeters), is the other
//! measure: shorter is better.

use crate::geom::*;
use crate::mesh::{exact_key, Mesh};
use std::collections::HashMap;

/// The boundary between the groups `owner` paints (facets < 0 belong to none, and border nothing): its vertices'
/// positions and, for each vertex, the vertices it is joined to by boundary edges.
fn boundary(mesh: &Mesh, owner: &[i64]) -> (Vec<V3>, Vec<Vec<usize>>) {
    let mut id: HashMap<[u64; 3], usize> = HashMap::new();
    let mut pos: Vec<V3> = Vec::new();
    let mut links: Vec<Vec<usize>> = Vec::new();
    let mut vertex = |q: V3, pos: &mut Vec<V3>, links: &mut Vec<Vec<usize>>| -> usize {
        *id.entry(exact_key(q)).or_insert_with(|| {
            pos.push(q);
            links.push(Vec::new());
            pos.len() - 1
        })
    };
    for t in 0..mesh.count {
        for e in &mesh.adjacency[t] {
            let n = e.neighbor;
            if n <= t || owner[t] < 0 || owner[n] < 0 || owner[t] == owner[n] {
                continue;
            }
            let theirs: Vec<[u64; 3]> = (0..3).map(|k| exact_key(mesh.corner(n, k))).collect();
            let shared: Vec<V3> = (0..3)
                .map(|k| mesh.corner(t, k))
                .filter(|q| theirs.contains(&exact_key(*q)))
                .collect();
            if shared.len() != 2 {
                continue;
            }
            let a = vertex(shared[0], &mut pos, &mut links);
            let b = vertex(shared[1], &mut pos, &mut links);
            if a != b && !links[a].contains(&b) {
                links[a].push(b);
                links[b].push(a);
            }
        }
    }
    (pos, links)
}

/// The turning (radians) at a boundary vertex `v` joined to `a` and `b`: pi less the angle between the two edges.
pub fn turning_at(v: V3, a: V3, b: V3) -> f64 {
    let (x, y) = (sub(a, v), sub(b, v));
    let (nx, ny) = (norm(x), norm(y));
    if !(nx > 0.0 && ny > 0.0) {
        return 0.0;
    }
    std::f64::consts::PI - (dot(x, y) / (nx * ny)).clamp(-1.0, 1.0).acos()
}

/// The groups' outlines: their total turning (in turns) and length.
#[derive(Clone, Copy, Debug)]
pub struct Outline {
    pub turns: f64,
    pub length: f64,
}

/// The total turning and length of the boundary between the groups `owner` paints.
pub fn outline(mesh: &Mesh, owner: &[i64]) -> Outline {
    let (pos, links) = boundary(mesh, owner);
    let mut turning = 0.0;
    let mut length = 0.0;
    for (v, l) in links.iter().enumerate() {
        for &w in l {
            if w > v {
                length += norm(sub(pos[w], pos[v]));
            }
        }
        if l.len() == 2 {
            turning += turning_at(pos[v], pos[l[0]], pos[l[1]]);
        }
    }
    Outline {
        turns: turning / std::f64::consts::TAU,
        length,
    }
}
