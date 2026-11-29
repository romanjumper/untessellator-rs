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

/// A group's surface holds facet t: every vertex within `near`, the facet facing along it. The surface is its
/// analytic fit or, without one, its fitted freeform surface (an extrusion); a group with neither holds nothing.
fn holds_facet(g: &Group, t: usize, mesh: &Mesh, near: f64) -> bool {
    if let Some(fit) = g.fit {
        return worst_distance(&[t], mesh, &fit.surface, near) <= near
            && faces_along(&[t], mesh, &fit.surface);
    }
    let Some(s) = g.freeform.as_ref().and_then(|f| f.surface.as_ref()) else {
        return false;
    };
    let cos = crate::grow::tolerances(mesh).1;
    let sin = (1.0 - cos * cos).max(0.0).sqrt();
    (mesh.degenerate[t] || s.faces_along(mesh.normals[t], sin))
        && (0..3).all(|k| s.distance(mesh.corner(t, k)) <= near)
}

/// A group has a surface: an analytic fit, or a fitted freeform surface.
fn has_surface(g: &Group) -> bool {
    g.fit.is_some() || g.freeform.as_ref().is_some_and(|f| f.surface.is_some())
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
                if !has_surface(hg) || (exact_only && !(hg.max_deviation <= tol)) {
                    continue;
                }
                // as close as the neighbour's own facets (at least the exact bar)
                let near = tol.max(hg.max_deviation);
                if holds_facet(hg, t, mesh, near) {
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
        if let Some(f) = hg.fit {
            let (fit, max_deviation) = fit_on(&hg.tris, mesh, &f.surface);
            hg.fit = Some(fit);
            hg.max_deviation = max_deviation;
        } else if let Some(s) = hg.freeform.as_ref().and_then(|f| f.surface.as_ref()) {
            hg.max_deviation = hg
                .tris
                .iter()
                .flat_map(|&t| (0..3).map(move |k| (t, k)))
                .map(|(t, k)| s.distance(mesh.corner(t, k)))
                .fold(0.0, f64::max);
        }
    }
}

/// Gives facets of groups without an exact surface back to the neighbours they lie on: all of a group when its
/// exact neighbours' surfaces spread over the whole of it (a piece of a cylinder and its fillet's edge, painted as
/// a sphere), or its boundary facets up to LAYERS deep when what is left then fits one surface exactly. A
/// neighbour's surface is its analytic fit or its fitted freeform surface (run again once the freeform forms are
/// fitted, an extrusion takes back what a flank took of it). Without `dissolve`, no group is given away entirely,
/// and groups in a supergroup keep their facets: ids stay as they are. Returns the groups (a group given away
/// entirely gone, the rest renumbered) and how many groups were refined. `owner` follows.
pub fn give_back(
    mesh: &Mesh,
    mut groups: Vec<Group>,
    owner: &mut [i64],
    dissolve: bool,
) -> (Vec<Group>, usize) {
    let tol = EXACT_GROUP * mesh.diagonal;
    let exact = |g: &Group| has_surface(g) && g.max_deviation <= tol;
    let mut refined = 0;
    for gi in 0..groups.len() {
        if exact(&groups[gi])
            || groups[gi].tris.is_empty()
            || (!dissolve && groups[gi].supergroup.is_some())
        {
            continue;
        }
        let all = spread(mesh, &groups, owner, gi, usize::MAX, true);
        if dissolve && all.len() == groups[gi].tris.len() {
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
        g.freeform = None;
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

/// The simplest analytic surface holding all of `tris` but a few facets exactly (fitted to all, then again without
/// the facets that stick out), and those facets: at most AT_MOST of them, and at least one.
fn all_but_a_few(tris: &[usize], mesh: &Mesh, tol: f64) -> Option<(Surface, Vec<usize>)> {
    let off = |s: &Surface| -> Vec<usize> {
        tris.iter()
            .copied()
            .filter(|&t| worst_distance(&[t], mesh, s, tol) > tol || !faces_along(&[t], mesh, s))
            .collect()
    };
    let most = (AT_MOST * tris.len() as f64) as usize;
    Kind::ALL.into_iter().find_map(|k| {
        let first = fit_region_as(k, tris, mesh)?.surface;
        let out = off(&first);
        if out.is_empty() || out.len() > most {
            return None;
        }
        let rest: Vec<usize> = tris.iter().copied().filter(|t| !out.contains(t)).collect();
        let s = fit_region_as(k, &rest, mesh)?.surface;
        let out = off(&s);
        (!out.is_empty() && out.len() <= most).then_some((s, out))
    })
}

/// A group without an exact surface that is one exact surface but for a few facets, which belong to a neighbouring
/// extrusion (gear50mm: a flank that took a strip of the root face past the end of the root's profile), gives them
/// to it: the neighbour, refitted with them, is still an extrusion holding every vertex exactly, and the group takes
/// its surface. Groups in a supergroup are left alone; ids do not change. Returns how many groups were refined.
pub fn give_to_extrusions(mesh: &Mesh, groups: &mut [Group], owner: &mut [i64]) -> usize {
    use crate::freeform::{describe, FreeformKind};
    let tol = EXACT_GROUP * mesh.diagonal;
    let mut refined = 0;
    for gi in 0..groups.len() {
        let g = &groups[gi];
        if (has_surface(g) && g.max_deviation <= tol) || g.supergroup.is_some() || g.tris.len() < 4
        {
            continue;
        }
        // only an extrusion next to it can take facets: without one, nothing to fit
        let next_to_one = g.tris.iter().any(|&t| {
            mesh.adjacency[t].iter().any(|e| {
                let h = owner[e.neighbor];
                h >= 0
                    && h as usize != gi
                    && groups[h as usize]
                        .freeform
                        .as_ref()
                        .is_some_and(|f| f.kind == FreeformKind::Extrusion)
            })
        });
        if !next_to_one {
            continue;
        }
        let Some((surface, out)) = all_but_a_few(&g.tris, mesh, tol) else {
            continue;
        };
        // neighbouring extrusions next to those facets
        let mut near: Vec<usize> = out
            .iter()
            .flat_map(|&t| mesh.adjacency[t].iter().map(|e| owner[e.neighbor]))
            .filter(|&o| o >= 0 && o as usize != gi)
            .map(|o| o as usize)
            .filter(|&h| {
                groups[h]
                    .freeform
                    .as_ref()
                    .is_some_and(|f| f.kind == FreeformKind::Extrusion)
            })
            .collect();
        near.sort_unstable();
        near.dedup();
        for h in near {
            let mut tris = groups[h].tris.clone();
            tris.extend(&out);
            tris.sort_unstable();
            let (f, worst) = describe(&tris, mesh);
            if f.kind != FreeformKind::Extrusion || !(worst <= tol) {
                continue;
            }
            let rest: Vec<usize> = groups[gi]
                .tris
                .iter()
                .copied()
                .filter(|t| !out.contains(t))
                .collect();
            let (fit, max_deviation) = fit_on(&rest, mesh, &surface);
            let g = &mut groups[gi];
            g.tris = rest;
            g.kind = Some(surface.kind());
            g.fit = Some(fit);
            g.max_deviation = max_deviation;
            g.freeform = None;
            g.typed_by = "refined: facets given to the extrusion they belong to";
            for &t in &out {
                owner[t] = h as i64;
            }
            let hg = &mut groups[h];
            hg.tris = tris;
            hg.freeform = Some(f);
            hg.max_deviation = worst;
            refined += 1;
            break;
        }
    }
    refined
}
