//! Where two fitted surfaces meet (untessellator_core::brep::meeting), for the page's Surface view: the page writes both
//! surfaces and the points to follow into the input, the answer is in the info.

use super::{esc, state};
use untessellator_core::brep::{self, EdgeCurve, Unmet};
use untessellator_core::geom::V3;
use untessellator_core::surface::Surface;
use untessellator_core::watch::Watch;

/// The curve the two surfaces in the input meet in along its points: little-endian f64, each surface its kind (0 a plane, 1 a
/// cylinder, 2 a cone, 3 a sphere, 4 a torus) and eight numbers (manual::numbers' order), then each point's three. `tol` the
/// tolerance, `reach` how far a point may be moved onto both. 0 when they meet (info: the curve, the points on it, and the path
/// to draw it by, each flat), 1 when not (info: {"error": ...}).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn meet(tol: f64, reach: f64) -> u32 {
    let data = std::mem::take(&mut state().input);
    let (failed, info) = match met(&data, tol, reach) {
        Ok(info) => (0, info),
        Err(e) => (1, format!("{{\"error\":\"{}\"}}", esc(&e))),
    };
    state().info = info.into_bytes();
    failed
}

fn met(data: &[u8], tol: f64, reach: f64) -> Result<String, String> {
    let x: Vec<f64> = data.as_chunks::<8>().0.iter().map(|b| f64::from_le_bytes(*b)).collect();
    if !(tol > 0.0 && reach > 0.0) || x.iter().any(|v| !v.is_finite()) {
        return Err("a number that is none".into());
    }
    let (Some((a, rest)), true) = (x.split_at_checked(9), x.len() >= 18) else { return Err("two surfaces are needed".into()) };
    let (b, points) = rest.split_at(9);
    let points: Vec<V3> = points.as_chunks::<3>().0.to_vec();
    let watch = Watch::none();
    let m = brep::meeting(&surface(a)?, &surface(b)?, &points, tol, reach, &watch).map_err(|e| match e {
        Unmet::Apart(k) => format!("the surfaces do not meet near point {}", k + 1),
        Unmet::TooFew => "more points are needed".into(),
        Unmet::Strays => "the curve strays between the points: more are needed, in order along it".into(),
        Unmet::Same => "the two are one surface: they meet everywhere, in no curve".into(),
        Unmet::Stopped => "stopped".to_string(),
    })?;
    let curve = match &m.curve {
        EdgeCurve::Line { length, .. } => format!("\"curve\":\"line\",\"length\":{length}"),
        EdgeCurve::Circle { radius, .. } => format!("\"curve\":\"circle\",\"radius\":{radius}"),
        EdgeCurve::BSpline { degree, control, .. } => format!("\"curve\":\"spline\",\"degree\":{degree},\"control\":{}", control.len()),
    };
    let path = m.points.last().map_or(Vec::new(), |&end| m.curve.drawn(end, &watch));
    let flat = |p: &[V3]| p.iter().flatten().map(f64::to_string).collect::<Vec<_>>().join(",");
    Ok(format!("{{{curve},\"points\":[{}],\"path\":[{}]}}", flat(&m.points), flat(&path)))
}

fn surface(x: &[f64]) -> Result<Surface, String> {
    let &[kind, a, b, c, d, e, f, g, h] = x else { return Err("a surface is nine numbers".into()) };
    let (p, q) = ([a, b, c], [d, e, f]);
    Ok(match kind as i64 {
        0 => Surface::Plane { origin: p, normal: q },
        1 => Surface::Cylinder { axis: p, point: q, radius: g },
        2 => Surface::Cone { axis: p, apex: q, half_angle: g },
        3 => Surface::Sphere { center: p, radius: d },
        4 => Surface::Torus { axis: p, center: q, major: g, minor: h },
        _ => return Err(format!("no surface of kind {kind}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plane_and_a_cylinder_meet_in_a_circle_and_a_broken_request_is_an_error() {
        let bytes = |x: &[f64]| x.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
        let mut x = vec![0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 1.0, 0.0, 0.0];
        x.extend([1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 5.0, 0.0]);
        x.extend([5.0, 0.0, 2.0, 0.0, 5.0, 2.0]);
        let info = met(&bytes(&x), 1e-4, 0.1).unwrap();
        assert!(info.starts_with("{\"curve\":\"circle\",\"radius\":5"), "{info}");
        assert!(met(&bytes(&x[..18]), 1e-4, 0.1).is_err());
        assert!(met(&bytes(&x[..12]), 1e-4, 0.1).is_err());
        assert!(met(&[], 1e-4, 0.1).is_err());
        assert!(met(&bytes(&x), 0.0, 0.1).is_err());
        x[0] = 7.0;
        assert!(met(&bytes(&x), 1e-4, 0.1).is_err());
    }
}
