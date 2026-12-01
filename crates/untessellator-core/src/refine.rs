//! Giving boundary facets back (not in the studio).
//!
//! Painting can end a group a strip too far: on gear40mm, 4 of 80 identical tooth flanks took one facet strip of
//! the neighbouring face along with them, and no surface fitted them any more. A group without an exact surface
//! (none within the tolerance (Mesh::exact)) gives back the facets on its boundary that a neighbour's surface holds
//! as closely as its own facets (every vertex within that, or the bar; the facet facing along it), up to LAYERS
//! deep; when what is left then fits one surface exactly, the facets go to that neighbour and the group takes the
//! surface. A group its exact neighbours' surfaces cover entirely is given away to them (on gallery part
//! 00006241_002, two pieces of a cylinder with a few facets of their fillet's edge, painted as spheres).

use crate::fit::fit_region_as;
use crate::geom::*;
use crate::mesh::Mesh;
use crate::paint::Group;
use crate::par::par_map;
use crate::supergroup::{fit_on, holds, worst_distance};
use crate::surface::{Kind, Surface};
use std::collections::BTreeMap;

/// How many facets deep a group gives back from its boundary.
const LAYERS: usize = 2;
/// A group gives back at most this share of its facets: more is a different group, not a boundary fix.
const AT_MOST: f64 = 0.25;

/// The simplest surface of `kinds` holding `tris` within `tol`, every facet facing along it.
fn holding(tris: &[usize], mesh: &Mesh, tol: f64, kinds: &[Kind]) -> Option<Surface> {
    kinds.iter().find_map(|&k| {
        let s = fit_region_as(k, tris, mesh)?.surface;
        holds(tris, mesh, &s, tol).then_some(s)
    })
}

/// A group's surface holds facet t: every vertex within `near`, the facet facing along it. The surface is its
/// analytic fit or, without one, its fitted freeform surface (an extrusion); a group with neither holds nothing.
fn holds_facet(g: &Group, t: usize, mesh: &Mesh, near: f64) -> bool {
    if let Some(fit) = g.fit {
        return holds(&[t], mesh, &fit.surface, near);
    }
    let Some(s) = g.freeform.as_ref().and_then(|f| f.surface.as_ref()) else {
        return false;
    };
    let cos = crate::grow::tolerances(mesh).1;
    let sin = (1.0 - cos * cos).max(0.0).sqrt();
    (mesh.degenerate[t] || s.faces_along(mesh.normals[t], sin)) && (0..3).all(|k| s.distance(mesh.corner(t, k)) <= near)
}

/// The groups but the empty ones, numbered in order, with `owner` following.
fn renumber(groups: &mut Vec<Group>, owner: &mut [i64]) {
    groups.retain(|g| !g.tris.is_empty());
    for (id, g) in groups.iter_mut().enumerate() {
        g.id = id;
        for &t in &g.tris {
            owner[t] = id as i64;
        }
    }
}

/// A group has a surface: an analytic fit, or a fitted freeform surface.
fn has_surface(g: &Group) -> bool {
    g.fit.is_some() || g.freeform.as_ref().is_some_and(|f| f.surface.is_some())
}

/// The facets of group `gi` its neighbours' surfaces spread over from its boundary, up to `layers` deep, each with
/// the neighbour taking it: a facet on a neighbour's surface (every vertex within that neighbour's own deviation, or
/// the exact bar; facing along it), next to that neighbour or to a facet already going to it. With `exact_only`,
/// only neighbours on an exact surface spread.
fn spread(mesh: &Mesh, groups: &[Group], owner: &[i64], gi: usize, layers: usize, exact_only: bool) -> BTreeMap<usize, usize> {
    let tol = mesh.exact();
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
            hg.max_deviation =
                hg.tris.iter().flat_map(|&t| (0..3).map(move |k| (t, k))).map(|(t, k)| s.distance(mesh.corner(t, k))).fold(0.0, f64::max);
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
pub fn give_back(mesh: &Mesh, mut groups: Vec<Group>, owner: &mut [i64], dissolve: bool) -> (Vec<Group>, usize) {
    let tol = mesh.exact();
    let exact = |g: &Group| has_surface(g) && g.max_deviation <= tol;
    let mut refined = 0;
    for gi in 0..groups.len() {
        if exact(&groups[gi]) || groups[gi].tris.is_empty() || (!dissolve && groups[gi].supergroup.is_some()) {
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
        let rest: Vec<usize> = groups[gi].tris.iter().copied().filter(|t| !give.contains_key(t)).collect();
        let Some(surface) = holding(&rest, mesh, tol, &Kind::ALL) else {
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
    renumber(&mut groups, owner);
    (groups, refined)
}

/// A sliver (at most validate::SLIVER facets) whose every vertex lies on a larger neighbour's exact analytic
/// surface joins that neighbour, when its facets face along that surface within twice growth's angle tolerance. A
/// coarse mesh's chord facet at a cylinder's end (00009988_002: a 30 degree chord, its corners on the cylinder, its
/// normal 15.0 degrees off it) misses the usual facing check by a hair and stays a one-facet plane; a flat cap facet
/// with its corners on the rim faces 90 degrees off and stays out. Returns the groups (renumbered) and how many
/// slivers joined a neighbour. `owner` follows.
pub fn adopt_slivers(mesh: &Mesh, mut groups: Vec<Group>, owner: &mut [i64]) -> (Vec<Group>, usize) {
    use crate::supergroup::worst_distance;
    let tol = mesh.exact();
    let cos = (2.0 * crate::grow::tolerances(mesh).1.acos()).cos();
    let mut adopted = 0;
    for gi in 0..groups.len() {
        let n = groups[gi].tris.len();
        if n == 0 || n > crate::validate::SLIVER {
            continue;
        }
        let near = next_to(mesh, owner, &groups[gi].tris, gi);
        let tris = &groups[gi].tris;
        let best = near
            .into_iter()
            .filter_map(|h| {
                let hg = &groups[h];
                let fit = hg.fit?;
                if hg.tris.len() <= n || !(hg.max_deviation <= tol) {
                    return None;
                }
                let d = worst_distance(tris, mesh, &fit.surface, tol);
                let facing = tris.iter().all(|&t| mesh.degenerate[t] || dot(mesh.normals[t], fit.surface.normal(mesh.centroids[t])).abs() >= cos);
                (d <= tol && facing).then_some((d, h))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let Some((_, h)) = best else { continue };
        let Some(surface) = groups[h].fit.map(|f| f.surface) else { continue };
        let moved = std::mem::take(&mut groups[gi].tris);
        let hg = &mut groups[h];
        hg.tris.extend(&moved);
        hg.tris.sort_unstable();
        let (fit, max_deviation) = fit_on(&hg.tris, mesh, &surface);
        hg.fit = Some(fit);
        hg.max_deviation = max_deviation;
        for &t in &moved {
            owner[t] = h as i64;
        }
        adopted += 1;
    }
    renumber(&mut groups, owner);
    (groups, adopted)
}

/// Every group takes the simplest type holding it exactly (every vertex within the tolerance (Mesh::exact), every
/// facet facing along it), of a plausible size when its own is, when that is simpler than its own: a piece of a
/// cylinder painted on its own can fit a torus closely too, and then never joins the rest of its cylinder. Returns
/// how many groups changed type.
pub fn simplest_types(mesh: &Mesh, groups: &mut [Group]) -> usize {
    let tol = mesh.exact();
    let found = par_map(groups.len(), |i| {
        let g = &groups[i];
        let own = g.kind?.rank();
        // a supergroup's members keep its surface's type
        if own == 0 || g.tris.len() < 3 || g.supergroup.is_some() {
            return None;
        }
        // of a plausible size (implausible) when its own is: a narrow strip of a surface is held by a simpler one
        // wider than the part too, tilted and further off. A group already on a surface that large (a real arc wider
        // than the part) may still take a simpler one
        let at = mesh.centroids[g.tris[0]];
        let plausible_own = g.fit.is_some_and(|f| !implausible(&f.surface, at, mesh.diagonal));
        Kind::ALL[..own].iter().find_map(|&k| {
            let s = fit_region_as(k, &g.tris, mesh)?.surface;
            (holds(&g.tris, mesh, &s, tol) && !(plausible_own && implausible(&s, at, mesh.diagonal))).then_some(s)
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

/// A surface no CAD face of the part is likely on: a radius past the part's diagonal (a cylinder, a sphere, either
/// radius of a torus) or a cone's apex further than that from `at`. Fitted to a few facets or to a coarse mesh, a
/// torus or cone can bend that little and hold them closely: 00002498_000's octagonal holes of radius 6.35, painted
/// as tori of radii 1360 and 1354.
fn implausible(s: &Surface, at: V3, diagonal: f64) -> bool {
    match *s {
        Surface::Plane { .. } => false,
        Surface::Cylinder { radius, .. } | Surface::Sphere { radius, .. } => radius > diagonal,
        Surface::Torus { major, minor, .. } => major > diagonal || minor > diagonal,
        Surface::Cone { apex, .. } => norm(sub(apex, at)) > diagonal,
    }
}

/// Every group on an implausible surface takes the simplest plausible type, simpler than its own, holding it within the tolerance
/// (Mesh::exact), its facets facing along it as a coarse mesh of it does, though the implausible one held it
/// closer: a cylinder of the hole's radius rather than a torus of a thousand. Only types change, no facet moves.
/// Groups in a supergroup keep its surface. Returns how many groups changed type.
pub fn plausible_types(mesh: &Mesh, groups: &mut [Group]) -> usize {
    use crate::supergroup::{faces_along_coarse, worst_distance};
    let tol = mesh.exact();
    let found = par_map(groups.len(), |i| {
        let g = &groups[i];
        let fit = g.fit?;
        if g.supergroup.is_some() || g.tris.len() < 3 {
            return None;
        }
        let at = mesh.centroids[g.tris[0]];
        if !implausible(&fit.surface, at, mesh.diagonal) {
            return None;
        }
        // only a simpler type: a real arc may be wider than the part (00008022_013: cylinders of radius 228 on a
        // diagonal of 211), and no torus is a better account of it
        Kind::ALL[..fit.surface.kind().rank()].iter().find_map(|&k| {
            let s = fit_region_as(k, &g.tris, mesh)?.surface;
            (!implausible(&s, at, mesh.diagonal) && worst_distance(&g.tris, mesh, &s, tol) <= tol && faces_along_coarse(&g.tris, mesh, &s))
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
        g.typed_by = "plausible: the simplest type of a plausible size holding it";
        changed += 1;
    }
    changed
}

/// The simplest analytic surface holding all of `tris` but a few facets exactly (fitted to all, then again without
/// the facets that stick out), and those facets: at most AT_MOST of them, and at least one.
fn all_but_a_few(tris: &[usize], mesh: &Mesh, tol: f64) -> Option<(Surface, Vec<usize>)> {
    let off = |s: &Surface| -> Vec<usize> { tris.iter().copied().filter(|&t| !holds(&[t], mesh, s, tol)).collect() };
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
    use crate::freeform::{FreeformKind, extrusion};
    let tol = mesh.exact();
    let mut refined = 0;
    for gi in 0..groups.len() {
        let g = &groups[gi];
        if (has_surface(g) && g.max_deviation <= tol) || g.supergroup.is_some() || g.tris.len() < 4 {
            continue;
        }
        // only an extrusion next to it can take facets: without one, nothing to fit
        let next_to_one = g.tris.iter().any(|&t| {
            mesh.adjacency[t].iter().any(|e| {
                let h = owner[e.neighbor];
                h >= 0 && h as usize != gi && groups[h as usize].freeform.as_ref().is_some_and(|f| f.kind == FreeformKind::Extrusion)
            })
        });
        if !next_to_one {
            continue;
        }
        let Some((surface, out)) = all_but_a_few(&g.tris, mesh, tol) else {
            continue;
        };
        // neighbouring extrusions next to those facets
        let near =
            next_to(mesh, owner, &out, gi).into_iter().filter(|&h| groups[h].freeform.as_ref().is_some_and(|f| f.kind == FreeformKind::Extrusion));
        for h in near {
            let mut tris = groups[h].tris.clone();
            tris.extend(&out);
            tris.sort_unstable();
            let Some((f, worst)) = extrusion(&tris, mesh) else {
                continue;
            };
            if !(worst <= tol) {
                continue;
            }
            let rest: Vec<usize> = groups[gi].tris.iter().copied().filter(|t| !out.contains(t)).collect();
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

/// A region is regrown into at most this many pieces, each at least PIECE_SHARE of its area and PIECE_MIN facets,
/// together at least REGROWN of it; anything else is a freeform face, left alone.
const MAX_PIECES: usize = 3;
const PIECE_SHARE: f64 = 0.03;
const PIECE_MIN: usize = 8;
const REGROWN: f64 = 0.95;
/// The patches (facets round a seed) a piece's candidate surfaces are fitted to.
const PATCHES: [usize; 3] = [4, 8, 16];
/// Refit-and-grow rounds of a piece.
const GROW_ROUNDS: usize = 4;
/// Seeds whose patches give no piece a region may have before it is left as it is.
const MISSES: usize = 2;
/// Directions round an axis closer than this (degrees) are one.
const ANGLE_STEP: f64 = 0.2;
/// A cylinder, cone or torus piece needs vertices in this many directions round its axis (determined).
const MIN_DIRECTIONS: usize = 6;
/// The directions a cylinder of a radius the part already has needs (determined): four lines, one more than a circle
/// needs, so the fit is checked.
const KNOWN_DIRECTIONS: usize = 4;

/// `n` facets of `free` round `seed`, grown smoothest edge first: the facet across the gentlest edge from the patch
/// joins next, so on a coarse cylinder the patch runs along its strips before it crosses into a chamfer.
fn patch(mesh: &Mesh, seed: usize, free: &[bool], n: usize) -> Vec<usize> {
    let mut out = vec![seed];
    while out.len() < n {
        let next = out
            .iter()
            .flat_map(|&t| mesh.adjacency[t].iter())
            .filter(|e| free[e.neighbor] && !out.contains(&e.neighbor))
            .min_by(|a, b| a.angle.total_cmp(&b.angle).then(a.neighbor.cmp(&b.neighbor)));
        match next {
            Some(e) => out.push(e.neighbor),
            None => break,
        }
    }
    out
}

/// How many distinct directions round the axis of `s` (cylinder, cone, torus) the vertices of `piece` lie in, to
/// ANGLE_STEP; None for a surface with no axis.
fn around_axis(mesh: &Mesh, piece: &[usize], s: &Surface) -> Option<usize> {
    let (axis, at) = match *s {
        Surface::Cylinder { axis, point, .. } => (axis, point),
        Surface::Cone { axis, apex, .. } => (axis, apex),
        Surface::Torus { axis, center, .. } => (axis, center),
        _ => return None,
    };
    let (u, v) = (perp(axis), cross(axis, perp(axis)));
    let mut ang: Vec<f64> = piece
        .iter()
        .flat_map(|&t| (0..3).map(move |k| mesh.corner(t, k)))
        .map(|q| {
            let d = sub(q, at);
            dot(d, v).atan2(dot(d, u))
        })
        .collect();
    ang.sort_by(f64::total_cmp);
    let step = ANGLE_STEP.to_radians();
    let mut n = 0;
    let mut last = f64::NEG_INFINITY;
    for &a in &ang {
        if a - last > step {
            n += 1;
        }
        last = a;
    }
    // round the circle: the first and last directions one where they meet across the atan2 seam at ±180°
    if n > 1 && ang[0] + std::f64::consts::TAU - last <= step {
        n -= 1;
    }
    Some(n)
}

/// A piece pins its surface down: a cylinder, cone or torus needs vertices in at least MIN_DIRECTIONS directions
/// round its axis. A gear's flank a few facets wide has three to five, and a circle through them fits exactly
/// whatever the flank's shape; a coarse hole has one per facet strip. A cylinder of a radius the part's own pinned
/// cylinders have (`radii`, known_radii) needs only KNOWN_DIRECTIONS: a short arc of a radius used elsewhere on the
/// part is that radius again, not a circle that happens to fit.
fn determined(mesh: &Mesh, piece: &[usize], s: &Surface, radii: &[f64], tol: f64) -> bool {
    around_axis(mesh, piece, s).is_none_or(|n| {
        n >= MIN_DIRECTIONS
            || (n >= KNOWN_DIRECTIONS && matches!(*s, Surface::Cylinder { radius, .. } if radii.iter().any(|r| (r - radius).abs() <= tol)))
    })
}

/// The radii of the exact cylinders the part has, each pinned down by its own facets (MIN_DIRECTIONS round its axis).
fn known_radii(mesh: &Mesh, groups: &[Group], tol: f64) -> Vec<f64> {
    groups
        .iter()
        .filter(|g| g.max_deviation <= tol)
        .filter_map(|g| match g.fit?.surface {
            s @ Surface::Cylinder { radius, .. } if around_axis(mesh, &g.tris, &s).is_some_and(|n| n >= MIN_DIRECTIONS) => Some(radius),
            _ => None,
        })
        .collect()
}

/// The facets of `free` joined to `seed` through facets `s` holds exactly.
fn held_piece(mesh: &Mesh, s: &Surface, seed: usize, free: &[bool], tol: f64) -> Vec<usize> {
    let mut piece = vec![seed];
    let mut seen = std::collections::HashSet::from([seed]);
    let mut i = 0;
    while i < piece.len() {
        for e in &mesh.adjacency[piece[i]] {
            let n = e.neighbor;
            if free[n] && seen.insert(n) && holds(&[n], mesh, s, tol) {
                piece.push(n);
            }
        }
        i += 1;
    }
    piece.sort_unstable();
    piece
}

/// Splits a region into a few exact pieces, or None. From the largest facet not yet placed, every type is fitted to
/// the patches round it; the fit holding the largest connected piece through the seed takes it, refitted to it and
/// grown again while that holds it and grows (GROW_ROUNDS). A seed whose best piece is too small (PIECE_SHARE, PIECE_MIN) is passed over, and more
/// than MISSES of them, or too many pieces, end the attempt, so a freeform face costs a few fits. Returns the
/// pieces and the facets left.
fn split_exact(
    mesh: &Mesh,
    region: &[usize],
    around: &[Surface],
    radii: &[f64],
    tol: f64,
    cover: f64,
    max_misses: usize,
) -> Option<(Vec<(Vec<usize>, Surface)>, Vec<usize>)> {
    let area = |p: &[usize]| p.iter().map(|&t| mesh.areas[t]).sum::<f64>();
    let total = area(region);
    let mut free = vec![false; mesh.count];
    for &t in region {
        free[t] = true;
    }
    let mut order = region.to_vec();
    order.sort_by(|&a, &b| mesh.areas[b].total_cmp(&mesh.areas[a]).then(a.cmp(&b)));
    let mut pieces: Vec<(Vec<usize>, Surface)> = Vec::new();
    let mut covered = 0.0;
    let mut misses = 0;
    for &seed in &order {
        if !free[seed] {
            continue;
        }
        // past REGROWN the region is settled: pieces still found are kept, the attempt no longer fails
        let settled = covered >= cover * total;
        if pieces.len() == MAX_PIECES {
            if settled {
                break;
            }
            return None;
        }
        let mut best: Option<(f64, Vec<usize>, Surface)> = None;
        // a neighbouring face's surface: a sliver of it painted with the region
        for s in around {
            if holds(&[seed], mesh, s, tol) {
                let piece = held_piece(mesh, s, seed, &free, tol);
                if !determined(mesh, &piece, s, radii, tol) {
                    continue;
                }
                let a = area(&piece);
                if best.as_ref().is_none_or(|(b, _, _)| a > b * (1.0 + 1e-9)) {
                    best = Some((a, piece, *s));
                }
            }
        }
        for n in PATCHES {
            let p = patch(mesh, seed, &free, n);
            if p.len() < n {
                continue;
            }
            // a torus only on the largest patch: fitted to a few facets it holds them whatever the face
            let kinds = if n == PATCHES[PATCHES.len() - 1] { &Kind::ALL[..] } else { &Kind::ALL[..4] };
            for &k in kinds {
                let Some(f) = fit_region_as(k, &p, mesh) else {
                    continue;
                };
                if !holds(&p, mesh, &f.surface, tol) {
                    continue;
                }
                let piece = held_piece(mesh, &f.surface, seed, &free, tol);
                if !determined(mesh, &piece, &f.surface, radii, tol) {
                    continue;
                }
                let a = area(&piece);
                if best.as_ref().is_none_or(|(b, _, _)| a > b * (1.0 + 1e-9)) {
                    best = Some((a, piece, f.surface));
                }
            }
        }
        let Some((a, piece, s)) = best.filter(|(a, p, _)| p.len() >= PIECE_MIN && (settled || *a >= PIECE_SHARE * total)) else {
            // the seed may sit where two faces meet: the next one, a few times
            misses += 1;
            if misses > max_misses {
                if settled {
                    break;
                }
                return None;
            }
            continue;
        };
        // refitted to the piece and grown again while it grows: a patch's fit reaches only so far
        let (mut a, mut piece, mut s) = (a, piece, s);
        for _ in 0..GROW_ROUNDS {
            let Some(r) = fit_region_as(s.kind(), &piece, mesh).map(|f| f.surface) else {
                break;
            };
            if !holds(&piece, mesh, &r, tol) {
                break;
            }
            let more = held_piece(mesh, &r, seed, &free, tol);
            s = r;
            if more.len() <= piece.len() {
                break;
            }
            a = area(&more);
            piece = more;
        }
        for &t in &piece {
            free[t] = false;
        }
        covered += a;
        pieces.push((piece, s));
    }
    if covered < cover * total {
        return None;
    }
    let left: Vec<usize> = region.iter().copied().filter(|&t| free[t]).collect();
    Some((pieces, left))
}

/// The groups with an exact analytic surface next to `tris` (of group `gi`).
fn exact_near(mesh: &Mesh, groups: &[Group], owner: &[i64], tris: &[usize], gi: usize) -> Vec<usize> {
    let tol = mesh.exact();
    let mut near = next_to(mesh, owner, tris, gi);
    near.retain(|&h| groups[h].fit.is_some() && groups[h].max_deviation <= tol);
    near
}

/// The groups owning a facet next to `tris`, but `gi`, in order.
fn next_to(mesh: &Mesh, owner: &[i64], tris: &[usize], gi: usize) -> Vec<usize> {
    let mut near: Vec<usize> = tris
        .iter()
        .flat_map(|&t| mesh.adjacency[t].iter().map(|e| owner[e.neighbor]))
        .filter(|&o| o >= 0 && o as usize != gi)
        .map(|o| o as usize)
        .collect();
    near.sort_unstable();
    near.dedup();
    near
}

/// Each facet of `part` (of group `gi`) on the surface of an exact analytic neighbour: the neighbour taking it, found
/// from the neighbours across the part (a facet next to a neighbour, or to a facet of the part already going to
/// it); None unless every facet has one. Where a ball joins two tubes, the facets round the corner lie one on each
/// of the three surfaces, and no one of them holds them all.
fn facet_by_facet(mesh: &Mesh, groups: &[Group], owner: &[i64], part: &[usize], gi: usize, tol: f64) -> Option<BTreeMap<usize, usize>> {
    let near = exact_near(mesh, groups, owner, part, gi);
    let mut taker: BTreeMap<usize, usize> = BTreeMap::new();
    loop {
        let before = taker.len();
        for &t in part {
            if taker.contains_key(&t) {
                continue;
            }
            let h = mesh.adjacency[t].iter().find_map(|e| {
                let n = e.neighbor;
                let h = match taker.get(&n) {
                    Some(&h) => h,
                    None if owner[n] >= 0 && near.contains(&(owner[n] as usize)) => owner[n] as usize,
                    None => return None,
                };
                groups[h].fit.is_some_and(|f| holds(&[t], mesh, &f.surface, tol)).then_some(h)
            });
            if let Some(h) = h {
                taker.insert(t, h);
            }
        }
        if taker.len() == part.len() {
            return Some(taker);
        }
        if taker.len() == before {
            return None;
        }
    }
}

/// Groups with no surface (no analytic fit, no fitted freeform surface) are painted again from their edges: each
/// facet on the surface of an exact analytic neighbour goes to it, growing inwards from the neighbours (a facet next
/// to a neighbour, or to a facet already going to it), and only the facets none takes stay with the group. A face
/// growth left with no surface is often its neighbours' facets and a little no surface holds. Groups in a
/// supergroup keep theirs; a group given away entirely is left empty, for the caller to drop. Returns how many
/// groups gave facets away.
pub fn repaint_patches(mesh: &Mesh, groups: &mut [Group], owner: &mut [i64]) -> usize {
    let tol = mesh.exact();
    let mut repainted = 0;
    for gi in 0..groups.len() {
        let g = &groups[gi];
        if g.fit.is_some() || g.freeform.as_ref().is_some_and(|f| f.surface.is_some()) || g.supergroup.is_some() || g.tris.is_empty() {
            continue;
        }
        let part = g.tris.clone();
        let near = exact_near(mesh, groups, owner, &part, gi);
        let mut taker: BTreeMap<usize, usize> = BTreeMap::new();
        loop {
            let before = taker.len();
            for &t in &part {
                if taker.contains_key(&t) {
                    continue;
                }
                let h = mesh.adjacency[t].iter().find_map(|e| {
                    let n = e.neighbor;
                    let h = match taker.get(&n) {
                        Some(&h) => h,
                        None if owner[n] >= 0 && near.contains(&(owner[n] as usize)) => owner[n] as usize,
                        None => return None,
                    };
                    groups[h].fit.is_some_and(|f| holds(&[t], mesh, &f.surface, tol)).then_some(h)
                });
                if let Some(h) = h {
                    taker.insert(t, h);
                }
            }
            if taker.len() == before {
                break;
            }
        }
        if taker.is_empty() {
            continue;
        }
        hand_over(mesh, groups, owner, &taker);
        groups[gi].tris.retain(|t| !taker.contains_key(t));
        // what stays may be one surface of its own, its neighbours' facets now gone: the simplest that holds it
        let rest = &groups[gi].tris;
        if let Some(&at) = rest.first() {
            let at = mesh.centroids[at];
            let fit = Kind::ALL.iter().find_map(|&k| {
                let f = fit_region_as(k, rest, mesh)?;
                (holds(rest, mesh, &f.surface, tol) && !implausible(&f.surface, at, mesh.diagonal) && determined(mesh, rest, &f.surface, &[], tol))
                    .then_some(f.surface)
            });
            if let Some(surface) = fit {
                let (fit, max_deviation) = fit_on(rest, mesh, &surface);
                let g = &mut groups[gi];
                (g.kind, g.fit, g.max_deviation, g.freeform) = (Some(surface.kind()), Some(fit), max_deviation, None);
                g.typed_by = "painted again: what its neighbours did not take is one surface";
            }
        }
        repainted += 1;
    }
    repainted
}

/// FILLETS. CAD meshes a fillet as a few equal chords of its arc, each a flat strip, and a fillet of one to three
/// chords pins no cylinder down by itself: three lines lie on some circle whatever their shape (determined). Its
/// neighbours do: the arc is tangent to the faces it joins, so the profile turns half a step from a face onto the
/// first chord, a whole step between chords, half a step off the last. A group with no surface made only of flat
/// strips parallel to one axis (a fillet's chords with the narrow faces beside it, painted as one) is split there:
/// each run of two or more chords turning so, between two faces the arc is tangent to (the strips beside it, or
/// exact planes round the group), becomes a cylinder, each other strip a plane. Returns how many groups were split.
pub fn fillet_patches(mesh: &Mesh, groups: &mut Vec<Group>, owner: &mut [i64]) -> usize {
    let tol = mesh.exact();
    let mut split = 0;
    for gi in 0..groups.len() {
        let g = &groups[gi];
        if g.fit.is_some() || g.freeform.as_ref().is_some_and(|f| f.surface.is_some()) || g.supergroup.is_some() || g.tris.len() < 4 {
            continue;
        }
        let Some(pieces) = fillet_pieces(mesh, groups, owner, gi, tol) else {
            continue;
        };
        let painted = groups[gi].painted;
        for (k, (tris, s)) in pieces.into_iter().enumerate() {
            let (fit, max_deviation) = fit_on(&tris, mesh, &s);
            let typed_by = match s {
                Surface::Cylinder { .. } => "fillet: chords of an arc tangent to the faces it joins",
                _ => "fillet: a flat strip beside a fillet",
            };
            let id = if k == 0 { gi } else { groups.len() };
            for &t in &tris {
                owner[t] = id as i64;
            }
            let group = Group { id, tris, painted, kind: Some(s.kind()), fit: Some(fit), max_deviation, typed_by, supergroup: None, freeform: None };
            if k == 0 {
                groups[gi] = group;
            } else {
                groups.push(group);
            }
        }
        split += 1;
    }
    split
}

/// Turns of a fillet's profile that agree (FILLET_TURN, radians), and the largest step a chord may turn.
const FILLET_TURN: f64 = 0.25 * std::f64::consts::PI / 180.0;
const FILLET_STEP: f64 = std::f64::consts::PI / 3.0;

/// fillet_patches' split of group `gi`: its strips (connected facets facing one way, each on one plane) in the order
/// of its profile, the runs of chords found, as pieces covering the group; None unless at least one fillet is found.
fn fillet_pieces(mesh: &Mesh, groups: &[Group], owner: &[i64], gi: usize, tol: f64) -> Option<Vec<(Vec<usize>, Surface)>> {
    let tris = &groups[gi].tris;
    let mut strip_of: BTreeMap<usize, usize> = BTreeMap::new();
    let mut strips: Vec<Vec<usize>> = Vec::new();
    let same = (0.1f64).to_radians().cos();
    for &t in tris {
        if strip_of.contains_key(&t) || mesh.degenerate[t] {
            continue;
        }
        let id = strips.len();
        let mut strip = vec![t];
        strip_of.insert(t, id);
        let mut i = 0;
        while i < strip.len() {
            for e in &mesh.adjacency[strip[i]] {
                let n = e.neighbor;
                if owner[n] == gi as i64 && !mesh.degenerate[n] && !strip_of.contains_key(&n) && dot(mesh.normals[n], mesh.normals[t]) >= same {
                    strip_of.insert(n, id);
                    strip.push(n);
                }
            }
            i += 1;
        }
        strips.push(strip);
    }
    if strips.len() < 2 {
        return None;
    }
    // each strip on its plane, its normal facing as its facets do
    let mut planes: Vec<Surface> = Vec::new();
    for strip in &strips {
        let s = fit_region_as(Kind::Plane, strip, mesh)?.surface;
        if worst_distance(strip, mesh, &s, tol) > tol {
            return None;
        }
        let Surface::Plane { origin, normal } = s else { return None };
        let facing = strip.iter().fold([0.0; 3], |a, &t| add(a, scale(mesh.normals[t], mesh.areas[t])));
        planes.push(Surface::Plane { origin, normal: if dot(normal, facing) < 0.0 { scale(normal, -1.0) } else { normal } });
    }
    // a degenerate facet goes with a strip next to it whose plane holds it
    for &t in tris {
        if strip_of.contains_key(&t) {
            continue;
        }
        let k = mesh.adjacency[t]
            .iter()
            .find_map(|e| strip_of.get(&e.neighbor).copied().filter(|&k| worst_distance(&[t], mesh, &planes[k], tol) <= tol))?;
        strip_of.insert(t, k);
        strips[k].push(t);
    }
    let normal = |s: &Surface| match *s {
        Surface::Plane { normal, .. } => normal,
        _ => [0.0; 3],
    };
    // every strip parallel to one axis
    let (mut axis, mut best) = ([0.0; 3], 0.0);
    for i in 0..planes.len() {
        for j in i + 1..planes.len() {
            let c = cross(normal(&planes[i]), normal(&planes[j]));
            if norm(c) > best {
                (axis, best) = (c, norm(c));
            }
        }
    }
    if best < 1e-3 {
        return None;
    }
    let axis = normalize(axis);
    let across = |n: V3| dot(n, axis).abs() <= 1e-3;
    if !planes.iter().all(|p| across(normal(p))) {
        return None;
    }
    // the strips' order along the profile: a path, each end on at most one exact plane round the group
    let mut links: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    let mut outer: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for (&t, &k) in &strip_of {
        for e in &mesh.adjacency[t] {
            let n = e.neighbor;
            if let Some(&j) = strip_of.get(&n) {
                if j != k {
                    *links.entry((k.min(j), k.max(j))).or_default() += 1;
                }
            } else if owner[n] >= 0 && owner[n] != gi as i64 {
                let h = owner[n] as usize;
                if let Some(f) = groups[h].fit
                    && matches!(f.surface, Surface::Plane { .. })
                    && groups[h].max_deviation <= tol
                    && across(normal(&f.surface))
                {
                    *outer.entry((k, h)).or_default() += 1;
                }
            }
        }
    }
    let m = strips.len();
    if links.len() != m - 1 {
        return None;
    }
    let mut next: Vec<Vec<usize>> = vec![Vec::new(); m];
    for &(a, b) in links.keys() {
        next[a].push(b);
        next[b].push(a);
    }
    let start = (0..m).find(|&k| next[k].len() == 1)?;
    let mut order = vec![start];
    while order.len() < m {
        let last = order[order.len() - 1];
        let prev = if order.len() > 1 { order[order.len() - 2] } else { usize::MAX };
        let &n = next[last].iter().find(|&&n| n != prev)?;
        order.push(n);
    }
    // the profile: [the plane round the first end], the strips, [the plane round the last end]
    // the exact plane round an end, facing as its facets do
    let end_plane = |k: usize| {
        let (&(_, h), _) = outer.iter().filter(|((s, _), _)| *s == k).max_by_key(|(_, c)| **c)?;
        let Surface::Plane { origin, normal } = groups[h].fit?.surface else { return None };
        let facing = groups[h].tris.iter().fold([0.0; 3], |a, &t| add(a, scale(mesh.normals[t], mesh.areas[t])));
        Some(Surface::Plane { origin, normal: if dot(normal, facing) < 0.0 { scale(normal, -1.0) } else { normal } })
    };
    let mut profile: Vec<(Option<usize>, Surface)> = Vec::new();
    if let Some(p) = end_plane(order[0]) {
        profile.push((None, p));
    }
    profile.extend(order.iter().map(|&k| (Some(k), planes[k])));
    if let Some(p) = end_plane(order[m - 1]) {
        profile.push((None, p));
    }
    let turn = |a: &Surface, b: &Surface| {
        let (na, nb) = (normal(a), normal(b));
        dot(cross(na, nb), axis).atan2(dot(na, nb))
    };
    let turns: Vec<f64> = profile.windows(2).map(|w| turn(&w[0].1, &w[1].1)).collect();
    // runs of chords: two or more strips turning one step between them and half a step off the faces either side
    let mut fillets: Vec<(Vec<usize>, Surface)> = Vec::new();
    let mut in_fillet = vec![false; m];
    let last = profile.len() - 1;
    let mut s = 1;
    while s + 2 <= last {
        // chords s..=e: turn k is between profile[k] and profile[k + 1]
        let step = turns[s];
        let mut e = s + 1;
        while e + 1 < last && (turns[e] - step).abs() <= FILLET_TURN {
            e += 1;
        }
        let chords = &profile[s..=e];
        let ok = step.abs() > 2.0 * FILLET_TURN
            && step.abs() <= FILLET_STEP
            && chords.iter().all(|c| c.0.is_some())
            && (turns[s - 1] - step / 2.0).abs() <= FILLET_TURN
            && (turns[e] - step / 2.0).abs() <= FILLET_TURN;
        if ok {
            let tris: Vec<usize> = chords.iter().filter_map(|c| c.0).flat_map(|k| strips[k].iter().copied()).collect();
            if let Some(f) = fit_region_as(Kind::Cylinder, &tris, mesh)
                && let Surface::Cylinder { axis: a, point, radius } = f.surface
                && dot(a, axis).abs() >= (0.5f64).to_radians().cos()
                && worst_distance(&tris, mesh, &f.surface, tol) <= tol
                // tangent to the faces either side: each as far from the axis as the radius
                && [&profile[s - 1].1, &profile[e + 1].1].iter().all(|w| {
                    let Surface::Plane { origin, normal } = **w else { return false };
                    (dot(sub(point, origin), normal).abs() - radius).abs() <= tol
                })
            {
                for c in chords {
                    if let Some(k) = c.0 {
                        in_fillet[k] = true;
                    }
                }
                let mut tris = tris;
                tris.sort_unstable();
                fillets.push((tris, f.surface));
                s = e + 1;
                continue;
            }
        }
        s += 1;
    }
    if fillets.is_empty() {
        return None;
    }
    let mut pieces = fillets;
    for k in 0..m {
        if !in_fillet[k] {
            let mut tris = strips[k].clone();
            tris.sort_unstable();
            pieces.push((tris, planes[k]));
        }
    }
    Some(pieces)
}

/// A group splits into at most this many groups (pieces and parts not joining a neighbour).
const SPLIT_GROUPS: usize = 3;
/// Seeds whose patches give no piece a split of a patch may have (split_patches) before it stops looking.
const SPLIT_MISSES: usize = 8;

/// Splits a freeform group with no surface (no B-spline form holds it), or an analytic group only doubtful on its
/// surface, into exact analytic pieces and a freeform rest: a gear tooth's flank painted with the cylinder at its
/// root is a patch; apart they are a cylinder and a ruled flank, as on the other teeth. Every facet is tried as a
/// seed (split_exact, no share of the area required, up to SPLIT_MISSES seeds without a piece). Each connected part of the rest goes to the first that holds
/// it: an exact analytic neighbour, as it is; a neighbouring ruled or extruded group, refitted with it; a piece,
/// refitted with it; smaller than a piece, the simplest analytic type (bevelgear: the small face between a root
/// and a flank, a 2 or 3 facet cone on the other teeth); a freeform face of its own (for a facet or two, any
/// extrusion: the last resort). Nothing holding a part, the group stays as it was. A piece on an exact neighbour's
/// surface joins that neighbour; the others are new groups, after the rest (ids stay as they are), at most
/// SPLIT_GROUPS of them with the group itself. Returns how many
/// groups were split. A group all of whose pieces joined neighbours is left empty, for the caller to drop.
pub fn split_patches(mesh: &Mesh, groups: &mut Vec<Group>, owner: &mut [i64]) -> usize {
    use crate::freeform::{Freeform, FreeformKind, describe};
    let tol = mesh.exact();
    let simple = |f: &Freeform, worst: f64| f.kind != FreeformKind::Patch && f.surface.is_some() && worst <= tol;
    // freeform groups with no surface, and analytic groups only doubtful on theirs
    let patches: Vec<usize> = (0..groups.len())
        .filter(|&g| {
            let g = &groups[g];
            let patch = g.freeform.as_ref().is_some_and(|f| f.surface.is_none());
            let doubtful = g.fit.is_some() && !(g.max_deviation <= tol);
            (patch || doubtful) && g.supergroup.is_none() && g.tris.len() >= 2 * PIECE_MIN
        })
        .collect();
    // each group's split, from its facets and its exact neighbours' surfaces: found in parallel, found again for a
    // group whose neighbours an earlier split changed
    let inputs = |groups: &[Group], owner: &[i64], gi: usize| {
        let around: Vec<Surface> =
            exact_near(mesh, groups, owner, &groups[gi].tris, gi).iter().filter_map(|&h| groups[h].fit.map(|f| f.surface)).collect();
        (groups[gi].tris.clone(), around)
    };
    let radii = known_radii(mesh, groups, tol);
    let mut found = par_map(patches.len(), |i| {
        let (tris, around) = inputs(groups, owner, patches[i]);
        let f = split_exact(mesh, &tris, &around, &radii, tol, 0.0, SPLIT_MISSES);
        (tris, around, f)
    });
    let mut split = 0;
    for (i, &gi) in patches.iter().enumerate() {
        let (tris, around) = inputs(groups, owner, gi);
        let f = if (&tris, &around) == (&found[i].0, &found[i].1) {
            found[i].2.take()
        } else {
            split_exact(mesh, &tris, &around, &radii, tol, 0.0, SPLIT_MISSES)
        };
        let Some((mut pieces, rest)) = f else {
            continue;
        };
        if pieces.is_empty() {
            continue;
        }
        // where each part of the rest goes: a neighbouring freeform group (refitted), a group of its own, a piece
        let mut joins: BTreeMap<usize, (Vec<usize>, Freeform, f64)> = BTreeMap::new();
        let mut own: Vec<(Vec<usize>, Freeform, f64)> = Vec::new();
        let mut ok = true;
        let mut give: BTreeMap<usize, usize> = BTreeMap::new();
        for part in mesh.parts(&rest) {
            // an exact analytic neighbour's surface holding it
            let on =
                exact_near(mesh, groups, owner, &part, gi).into_iter().find(|&h| groups[h].fit.is_some_and(|f| holds(&part, mesh, &f.surface, tol)));
            if let Some(h) = on {
                give.extend(part.iter().map(|&t| (t, h)));
                continue;
            }
            let mut next = next_to(mesh, owner, &part, gi);
            next.retain(|&h| groups[h].supergroup.is_none() && groups[h].freeform.as_ref().is_some_and(|f| simple(f, groups[h].max_deviation)));
            let joined = next.iter().find_map(|&h| {
                let mut tris = joins.get(&h).map_or_else(|| groups[h].tris.clone(), |j| j.0.clone());
                tris.extend(&part);
                tris.sort_unstable();
                let (f, worst) = describe(&tris, mesh);
                simple(&f, worst).then_some((h, (tris, f, worst)))
            });
            if let Some((h, j)) = joined {
                joins.insert(h, j);
                continue;
            }
            // a piece's surface, refitted with it, holding both
            let refit = pieces.iter().enumerate().find_map(|(k, p)| {
                let mut tris = p.0.clone();
                tris.extend(&part);
                let f = fit_region_as(p.1.kind(), &tris, mesh)?;
                holds(&tris, mesh, &f.surface, tol).then_some((k, tris, f.surface))
            });
            if let Some((k, tris, s)) = refit {
                pieces[k] = (tris, s);
                continue;
            }
            // each facet on an exact analytic neighbour's surface, though no one of them holds it all
            if let Some(each) = facet_by_facet(mesh, groups, owner, &part, gi, tol) {
                give.extend(each);
                continue;
            }
            // a face of its own: smaller than a piece, the simplest analytic type holding it; else freeform (a
            // facet or two fits any extrusion: only the last resort for a small part)
            if part.len() < PIECE_MIN
                && let Some(s) = holding(&part, mesh, tol, &Kind::ALL)
            {
                pieces.push((part, s));
                continue;
            }
            let (f, worst) = describe(&part, mesh);
            if simple(&f, worst) {
                own.push((part, f, worst));
                continue;
            }
            ok = false;
            break;
        }
        if !ok {
            continue;
        }
        // a few faces, or it stays as it was: a doubtful helicoid (wormgear) cut into many small pieces only makes
        // the outlines longer
        let held: Vec<bool> = pieces
            .iter()
            .map(|(tris, _)| {
                exact_near(mesh, groups, owner, tris, gi).iter().any(|&h| groups[h].fit.is_some_and(|f| holds(tris, mesh, &f.surface, tol)))
            })
            .collect();
        let alone = held.iter().filter(|h| !**h).count();
        // with no part of its own the group keeps its first piece, held by a neighbour or not: a group too
        let kept_held = own.is_empty() && held.first() == Some(&true);
        if alone + own.len() + usize::from(kept_held) > SPLIT_GROUPS {
            continue;
        }
        let painted = groups[gi].painted;
        hand_over(mesh, groups, owner, &give);
        for (h, (tris, f, worst)) in joins {
            for &t in &tris {
                owner[t] = h as i64;
            }
            let hg = &mut groups[h];
            hg.tris = tris;
            hg.max_deviation = worst;
            hg.typed_by = crate::freeform::typed_by(f.kind);
            hg.freeform = Some(f);
        }
        // the group keeps its largest part (or, with none, its largest piece)
        own.sort_by_key(|p| std::cmp::Reverse(p.0.len()));
        let mut kept = false;
        for (tris, f, worst) in own {
            let typed_by = crate::freeform::typed_by(f.kind);
            if !kept {
                let g = &mut groups[gi];
                g.tris = tris;
                g.max_deviation = worst;
                g.typed_by = typed_by;
                g.freeform = Some(f);
                g.kind = None;
                g.fit = None;
                kept = true;
                continue;
            }
            let id = groups.len();
            for &t in &tris {
                owner[t] = id as i64;
            }
            groups.push(Group { id, tris, painted, kind: None, fit: None, max_deviation: worst, typed_by, supergroup: None, freeform: Some(f) });
        }
        if !kept {
            groups[gi].tris.clear();
        }
        for (mut tris, s) in pieces {
            tris.sort_unstable();
            // on an exact neighbour's surface: that neighbour's, though it leaves the group empty (paint.rs drops it:
            // 00004361_022's patch, all of it on its cylinder, was a cone of its own)
            let near = exact_near(mesh, groups, owner, &tris, gi);
            let on = near.iter().find(|&&h| groups[h].fit.is_some_and(|f| holds(&tris, mesh, &f.surface, tol)));
            if let Some(&h) = on {
                let give: BTreeMap<usize, usize> = tris.iter().map(|&t| (t, h)).collect();
                hand_over(mesh, groups, owner, &give);
                continue;
            }
            let (fit, max_deviation) = fit_on(&tris, mesh, &s);
            let (kind, typed_by) = (Some(s.kind()), "split: an exact piece of a freeform patch");
            if groups[gi].tris.is_empty() {
                // the group itself becomes its first piece
                for &t in &tris {
                    owner[t] = gi as i64;
                }
                let g = &mut groups[gi];
                (g.tris, g.kind, g.fit, g.max_deviation, g.typed_by, g.freeform) = (tris, kind, Some(fit), max_deviation, typed_by, None);
                continue;
            }
            let id = groups.len();
            for &t in &tris {
                owner[t] = id as i64;
            }
            groups.push(Group { id, tris, painted, kind, fit: Some(fit), max_deviation, typed_by, supergroup: None, freeform: None });
        }
        split += 1;
    }
    split
}

/// Regrows the regions without a surface (connected facets of groups with no fit) as a few exact faces: a freeform
/// group is often simple faces painting merged (a hole's cylinder and the cones of its chamfers, coarsely
/// tessellated: no two neighbouring facets fit a plane, so growth found no surface). A region is replaced only when
/// split_exact finds it to be at most MAX_PIECES large exact pieces; the rest stays as it was. Returns the groups
/// (renumbered) and how many regions were regrown. `owner` follows.
pub fn regrow_freeform(mesh: &Mesh, groups: Vec<Group>, owner: &mut [i64]) -> (Vec<Group>, usize) {
    let tol = mesh.exact();
    let no_fit: Vec<bool> = groups.iter().map(|g| g.fit.is_none()).collect();
    let free_tri = |t: usize| owner[t] >= 0 && no_fit[owner[t] as usize];
    let radii = known_radii(mesh, &groups, tol);
    // connected regions of facets without a surface
    let free: Vec<usize> = (0..mesh.count).filter(|&t| free_tri(t)).collect();
    let regions = mesh.parts(&free);
    let found = par_map(regions.len(), |i| {
        let region = &regions[i];
        // the exact surfaces of the groups round it
        let around: Vec<Surface> = next_to(mesh, owner, region, usize::MAX)
            .into_iter()
            .filter(|&h| !no_fit[h] && groups[h].max_deviation <= tol)
            .filter_map(|h| groups[h].fit.map(|f| f.surface))
            .collect();
        split_exact(mesh, region, &around, &radii, tol, REGROWN, MISSES)
    });
    let regrown = found.iter().filter(|f| f.is_some()).count();
    if regrown == 0 {
        return (groups, 0);
    }
    // the regrown regions' facets leave their groups
    let mut out: Vec<Group> = groups;
    let mut new_groups: Vec<Group> = Vec::new();
    for (i, f) in found.into_iter().enumerate() {
        let Some((pieces, left)) = f else { continue };
        let painted = out[owner[regions[i][0]] as usize].painted;
        for t in &regions[i] {
            owner[*t] = -2;
        }
        for (tris, s) in pieces {
            let (fit, max_deviation) = fit_on(&tris, mesh, &s);
            new_groups.push(Group {
                id: 0,
                tris,
                painted,
                kind: Some(s.kind()),
                fit: Some(fit),
                max_deviation,
                typed_by: "regrown: an exact piece of a freeform region",
                supergroup: None,
                freeform: None,
            });
        }
        if !left.is_empty() {
            let mut tris = left;
            tris.sort_unstable();
            new_groups.push(Group {
                id: 0,
                tris,
                painted,
                kind: None,
                fit: None,
                max_deviation: f64::NAN,
                typed_by: "freeform (no surface fits it exactly)",
                supergroup: None,
                freeform: None,
            });
        }
    }
    for g in out.iter_mut() {
        g.tris.retain(|&t| owner[t] != -2);
    }
    out.extend(new_groups);
    renumber(&mut out, owner);
    (out, regrown)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Directions are counted round the circle: two 0.1° apart across ±180° are one, however the axis' frame
    /// falls.
    #[test]
    fn directions_across_the_seam_are_one() {
        let s = Surface::Cylinder { axis: [0.0, 0.0, 1.0], point: [0.0; 3], radius: 1.0 };
        // the frame's zero direction, to place the angles in it
        let (u, v) = (perp([0.0, 0.0, 1.0]), cross([0.0, 0.0, 1.0], perp([0.0, 0.0, 1.0])));
        let at = |deg: f64, z: f64| {
            let a = deg.to_radians();
            add(add(scale(u, a.cos()), scale(v, a.sin())), [0.0, 0.0, z])
        };
        let degs = [-179.95, 179.95, -90.0, 0.0, 90.0, 135.0];
        let mut p = Vec::new();
        for &d in &degs {
            for q in [at(d, 0.0), at(d + 0.01, 1.0), at(d, 1.0)] {
                p.extend(q);
            }
        }
        let mesh = Mesh::new(p).unwrap();
        let piece: Vec<usize> = (0..mesh.count).collect();
        assert_eq!(around_axis(&mesh, &piece, &s), Some(5));
    }
}
