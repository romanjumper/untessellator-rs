//! The edge detection (ED): the mesh's edges where its surface creases or ends, read from the facets alone.
//!
//! Every edge two facets share whose normals turn apart by [`Settings::min_angle`] or more (a crease: where two faces
//! of the part meet), every edge one facet has alone (the mesh ends there: an open border), and, when planes are given
//! (the plane detection, PD: plane_detection.rs), every edge of a plane's outline (between one of its facets and a
//! facet of another plane or of none), however gently it bends: where a plane meets a fillet tangent to it, its edge
//! does not crease. Each edge once, with its two ends, its facets, its angle and what it is.
//!
//! Experimental: the web page's experimental bar shows it; nothing else calls it yet.

use super::geom::*;
use super::mesh::{Mesh, pair_edges, welded};
use super::plane_detection::Plane;
use super::watch::{Error, Watch, vec_bytes};

/// What the edge detection reads by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// Two facets whose normals turn apart by this much or more (degrees) crease the edge between them.
    pub min_angle: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { min_angle: 30.0 }
    }
}

/// An edge found: its two ends (welded corners), the facet on each side (`across` none on an open border), the angle
/// its facets' normals turn by (degrees; none on an open border), and what it is (one or more of the three).
#[derive(Clone, Debug, PartialEq)]
pub struct FoundEdge {
    pub ends: [V3; 2],
    pub facet: usize,
    pub across: Option<usize>,
    pub angle: Option<f64>,
    /// Its facets turn apart by the settings' angle or more.
    pub crease: bool,
    /// On a plane's outline: one side on a plane given, the other on another plane or on none.
    pub plane_outline: bool,
    /// One facet alone has it: the mesh ends there.
    pub open: bool,
}

/// The edges of `mesh` that crease (by `settings`), end the mesh, or (with `planes`) outline a plane, each once:
/// in the order of their first facet, then of its corners. Degenerate facets have no edges: an edge beside one only is
/// read as open. Stopped by `watch`: an error.
pub fn edges(mesh: &Mesh, planes: Option<&[Plane]>, settings: &Settings, watch: &Watch) -> Result<Vec<FoundEdge>, Error> {
    let (idx, verts) = welded(mesh, watch);
    watch.check()?;
    let across = pair_edges(&idx, &verts, watch);
    watch.check()?;
    // each facet's plane, when planes are given (usize::MAX: none)
    let mut owner = Vec::new();
    if let Some(planes) = planes {
        owner = vec![usize::MAX; mesh.count];
        for (i, p) in watch.watched(planes.iter().enumerate()) {
            for &f in watch.watched(&p.facets) {
                if let Some(o) = owner.get_mut(f) {
                    *o = i;
                }
            }
        }
    }
    let plane_of = |t: usize| owner.get(t).copied().filter(|&o| o != usize::MAX);
    let mut held = watch.charge("the edges found");
    let mut found = Vec::new();
    for t in watch.indices(mesh.count) {
        held.at(t, || vec_bytes(&idx) + vec_bytes(&verts) + vec_bytes(&across) + vec_bytes(&owner) + vec_bytes(&found));
        if mesh.degenerate.get(t).copied().unwrap_or(true) {
            continue;
        }
        for k in 0..3 {
            let (Some(&u), Some(&w), Some(&b)) = (idx.get(t * 3 + k), idx.get(t * 3 + (k + 1) % 3), across.get(t * 3 + k)) else {
                continue;
            };
            let (Some(&pu), Some(&pw)) = (verts.get(u as usize), verts.get(w as usize)) else { continue };
            let other = usize::try_from(b).ok();
            // a shared edge once: from the lower facet
            if other.is_some_and(|b| b < t) {
                continue;
            }
            let angle = other.and_then(|b| mesh.normals.get(b)).map(|&nb| dot(mesh.normals[t], nb).clamp(-1.0, 1.0).acos().to_degrees());
            let crease = angle.is_some_and(|a| a >= settings.min_angle);
            let open = other.is_none();
            let plane_outline = !owner.is_empty() && {
                let (here, there) = (plane_of(t), other.and_then(plane_of));
                (here.is_some() || there.is_some()) && here != there
            };
            if crease || open || plane_outline {
                found.push(FoundEdge { ends: [pu, pw], facet: t, across: other, angle, crease, plane_outline, open });
            }
        }
    }
    watch.check()?;
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::super::mesh::Mesh;
    use super::super::plane_detection::Plane;
    use super::super::watch::Watch;
    use super::{Settings, edges};

    /// A unit cube, two facets a face, wound outward.
    fn cube() -> Mesh {
        let c = |i: usize| [(i & 1) as f64, ((i >> 1) & 1) as f64, ((i >> 2) & 1) as f64];
        let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
        let mut v = Vec::new();
        for q in quads {
            for t in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
                for i in t {
                    v.extend(c(i));
                }
            }
        }
        Mesh::new(v).unwrap()
    }

    #[test]
    fn a_cube_has_its_twelve_creases_and_no_more() {
        let found = edges(&cube(), None, &Settings::default(), &Watch::none()).unwrap();
        assert_eq!(found.len(), 12);
        assert!(found.iter().all(|e| e.crease && !e.open && !e.plane_outline && e.angle.is_some_and(|a| (a - 90.0).abs() < 1e-9)));
    }

    #[test]
    fn a_square_sheet_has_four_open_edges_and_its_diagonal_none() {
        let v = vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0];
        let found = edges(&Mesh::new(v).unwrap(), None, &Settings::default(), &Watch::none()).unwrap();
        assert_eq!(found.len(), 4);
        assert!(found.iter().all(|e| e.open && !e.crease && e.across.is_none()));
    }

    #[test]
    fn a_planes_outline_is_found_however_gently_it_bends() {
        // two facets bending 10 degrees: no crease, but an outline between two planes given
        let tilt = 10f64.to_radians();
        // the two share the edge (1,0,0)-(1,1,0), wound alike
        let v = vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 0.0, 0.0, 1.0 + tilt.cos(), 0.5, tilt.sin()];
        let mesh = Mesh::new(v).unwrap();
        let shared = |e: &super::FoundEdge| e.across.is_some();
        let alone = edges(&mesh, None, &Settings::default(), &Watch::none()).unwrap();
        assert!(!alone.iter().any(shared), "no crease");
        let planes = [
            Plane { facets: vec![0], normal: [0.0, 0.0, 1.0], point: [0.0; 3] },
            Plane { facets: vec![1], normal: [0.0, 0.0, 1.0], point: [0.0; 3] },
        ];
        let with = edges(&mesh, Some(&planes), &Settings::default(), &Watch::none()).unwrap();
        let outline: Vec<_> = with.iter().filter(|e| shared(e)).collect();
        assert_eq!(outline.len(), 1);
        assert!(outline[0].plane_outline && !outline[0].crease);
        // the open edges of a plane's facets outline it too
        assert!(with.iter().filter(|e| e.open).all(|e| e.plane_outline));
    }

    #[test]
    fn stopped_it_answers_an_error() {
        let stop = || true;
        let progress = |_: super::super::watch::Progress<'_>| {};
        assert!(edges(&cube(), None, &Settings::default(), &Watch::new(&stop, &progress)).is_err());
    }
}
