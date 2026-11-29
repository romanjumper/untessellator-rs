//! Giving boundary facets back (not in the studio).
//!
//! Painting can end a group a strip too far: on gear40mm, 4 of 80 identical tooth flanks took one facet strip of
//! the neighbouring face along with them, and no surface fitted them any more. A group without an exact surface
//! (none within EXACT_GROUP x the diagonal) gives back the facets on its boundary that a neighbour's surface holds
//! as closely as its own facets (every vertex within that, or the bar; the facet facing along it), up to LAYERS
//! deep; when what is left then fits one surface exactly, the facets go to that neighbour and the group takes the
//! surface. A group its exact neighbours' surfaces cover entirely is given away to them (on gallery part
//! 00006241_002, two pieces of a cylinder with a few facets of their fillet's edge, painted as spheres).

use crate::fit::fit_region_as;
use crate::mesh::Mesh;
use crate::paint::{Group, EXACT_GROUP};
use crate::par::par_map;
use crate::supergroup::{faces_along, fit_on, worst_distance};
use crate::surface::{Kind, Surface};
use std::collections::BTreeMap;

/// How many facets deep a group gives back from its boundary.
const LAYERS: usize = 2;
/// A group gives back at most this share of its facets: more is a different group, not a boundary fix.
const AT_MOST: f64 = 0.25;

/// The simplest surface holding `tris` within `tol`, every facet facing along it.
fn holding(tris: &[usize], mesh: &Mesh, tol: f64) -> Option<Surface> {
    Kind::ALL.into_iter().find_map(|k| {
        let s = fit_region_as(k, tris, mesh)?.surface;
        (worst_distance(tris, mesh, &s, tol) <= tol && faces_along(tris, mesh, &s)).then_some(s)
    })
}

/// The facets of group `gi` its neighbours' surfaces spread over from its boundary, up to `layers` deep, each with
/// the neighbour taking it: a facet on a neighbour's surface (every vertex within that neighbour's own deviation, or
/// the exact bar; facing along it), next to that neighbour or to a facet already going to it. With `exact_only`,
/// only neighbours on an exact surface spread.
fn spread(
    mesh: &Mesh,
    groups: &[Group],
    owner: &[i64],
    gi: usize,
    layers: usize,
    exact_only: bool,
) -> BTreeMap<usize, usize> {
    let tol = EXACT_GROUP * mesh.diagonal;
    let mut give: BTreeMap<usize, usize> = BTreeMap::new();
    for _ in 0..layers {
        let mut next: Vec<(usize, usize)> = Vec::new();
        for &t in &groups[gi].tris {
            if give.contains_key(&t) {
                continue;
            }
            for e in &mesh.adjacency[t] {
                let n = e.neighbor;
                let h = if owner[n] == gi as i64 {
                    match give.get(&n) {
                        Some(&h) => h,
                        None => continue,
                    }
                } else if owner[n] >= 0 {
                    owner[n] as usize
                } else {
                    continue;
                };
                let hg = &groups[h];
                let Some(fit) = hg.fit else { continue };
                if exact_only && !(hg.max_deviation <= tol) {
                    continue;
                }
                // as close as the neighbour's own facets (at least the exact bar)
                let near = tol.max(hg.max_deviation);
                if worst_distance(&[t], mesh, &fit.surface, near) <= near
                    && faces_along(&[t], mesh, &fit.surface)
                {
                    next.push((t, h));
                    break;
                }
            }
        }
        if next.is_empty() {
            break;
        }
        give.extend(next);
    }
    give
}

/// Moves facets to the neighbours taking them, refitting each neighbour's deviation on its own surface.
fn hand_over(mesh: &Mesh, groups: &mut [Group], owner: &mut [i64], give: &BTreeMap<usize, usize>) {
    let mut touched: Vec<usize> = Vec::new();
    for (&t, &h) in give {
        groups[h].tris.push(t);
        owner[t] = h as i64;
        touched.push(h);
    }
    touched.sort_unstable();
    touched.dedup();
    for h in touched {
        let hg = &mut groups[h];
        hg.tris.sort_unstable();
        let s = hg.fit.expect("a fitted neighbour").surface;
        let (fit, max_deviation) = fit_on(&hg.tris, mesh, &s);
        hg.fit = Some(fit);
        hg.max_deviation = max_deviation;
    }
}

/// Gives facets of groups without an exact surface back to the neighbours they lie on: all of a group when its
/// exact neighbours' surfaces spread over the whole of it (a piece of a cylinder and its fillet's edge, painted as
/// a sphere), or its boundary facets up to LAYERS deep when what is left then fits one surface exactly. Returns the
/// groups (a group given away entirely gone, the rest renumbered) and how many groups were refined. `owner` follows.
pub fn give_back(mesh: &Mesh, mut groups: Vec<Group>, owner: &mut [i64]) -> (Vec<Group>, usize) {
    let tol = EXACT_GROUP * mesh.diagonal;
    let exact = |g: &Group| g.fit.is_some() && g.max_deviation <= tol;
    let mut refined = 0;
    for gi in 0..groups.len() {
        if exact(&groups[gi]) || groups[gi].tris.is_empty() {
            continue;
        }
        let all = spread(mesh, &groups, owner, gi, usize::MAX, true);
        if all.len() == groups[gi].tris.len() {
            hand_over(mesh, &mut groups, owner, &all);
            groups[gi].tris.clear();
            refined += 1;
            continue;
        }
        if groups[gi].tris.len() < 4 {
            continue;
        }
        let give = spread(mesh, &groups, owner, gi, LAYERS, false);
        if give.is_empty() || give.len() as f64 > AT_MOST * groups[gi].tris.len() as f64 {
            continue;
        }
        let rest: Vec<usize> = groups[gi]
            .tris
            .iter()
            .copied()
            .filter(|t| !give.contains_key(t))
            .collect();
        let Some(surface) = holding(&rest, mesh, tol) else {
            continue;
        };
        let (fit, max_deviation) = fit_on(&rest, mesh, &surface);
        let g = &mut groups[gi];
        g.tris = rest;
        g.kind = Some(surface.kind());
        g.fit = Some(fit);
        g.max_deviation = max_deviation;
        g.typed_by = "refined: boundary facets given to the neighbours they lie on";
        hand_over(mesh, &mut groups, owner, &give);
        refined += 1;
    }
    groups.retain(|g| !g.tris.is_empty());
    for (id, g) in groups.iter_mut().enumerate() {
        g.id = id;
        for &t in &g.tris {
            owner[t] = id as i64;
        }
    }
    (groups, refined)
}

/// Every group takes the simplest type holding it exactly (every vertex within EXACT_GROUP x the diagonal, every
/// facet facing along it), when that is simpler than its own: a piece of a cylinder painted on its own can fit a
/// torus closely too, and then never joins the rest of its cylinder. Returns how many groups changed type.
pub fn simplest_types(mesh: &Mesh, groups: &mut [Group]) -> usize {
    let tol = EXACT_GROUP * mesh.diagonal;
    let found = par_map(groups.len(), |i| {
        let g = &groups[i];
        let own = g.kind?.rank();
        if own == 0 || g.tris.len() < 3 {
            return None;
        }
        Kind::ALL[..own].iter().find_map(|&k| {
            let s = fit_region_as(k, &g.tris, mesh)?.surface;
            (worst_distance(&g.tris, mesh, &s, tol) <= tol && faces_along(&g.tris, mesh, &s))
                .then_some(s)
        })
    });
    let mut changed = 0;
    for (g, s) in groups.iter_mut().zip(found) {
        let Some(s) = s else { continue };
        let (fit, max_deviation) = fit_on(&g.tris, mesh, &s);
        g.kind = Some(s.kind());
        g.fit = Some(fit);
        g.max_deviation = max_deviation;
        g.typed_by = "simplest: the simplest type holding it exactly";
        changed += 1;
    }
    changed
}
