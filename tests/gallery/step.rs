//! Just enough of an ISO 10303-21 (STEP) reader for the gallery's original parts: every ADVANCED_FACE with its
//! analytic surface (plane, cylinder, cone, sphere, torus). No trims: the faces' boundaries come from the mesh
//! (see main.rs).

use std::collections::HashMap;
use untessellator::geom::*;
use untessellator::surface::Surface;

#[derive(Clone, Debug)]
enum Arg {
    Ref(usize),
    Num(f64),
    List(Vec<Arg>),
    /// Strings, enums, `$`, `*` and typed values: not needed here.
    Other,
}

struct Entity {
    name: String,
    args: Vec<Arg>,
}

pub struct Step {
    /// One per ADVANCED_FACE, in file order: its surface, or None when it is not analytic (a B-spline, say).
    pub faces: Vec<Option<Surface>>,
    /// The same faces' surface types as the file names them, readably ("plane", "B-spline surface", ...).
    pub face_types: Vec<String>,
    /// How many of them are triangles: a plane bounded by one loop of three straight edges.
    pub triangles: usize,
}

impl Step {
    /// Whether the file is a triangle mesh saved as a solid (at least 90% of its faces triangles): then it has no
    /// design faces to compare a painting with (00008046_007: 1624 triangles).
    pub fn is_mesh(&self) -> bool {
        self.triangles * 10 >= self.faces.len() * 9
    }
}

/// A surface entity's type, readably: "B_SPLINE_SURFACE_WITH_KNOTS" is a "B-spline surface", a complex entity
/// ("BOUNDED_SURFACE+B_SPLINE_SURFACE+...+RATIONAL_B_SPLINE_SURFACE+...") a "rational B-spline surface".
fn type_name(name: &str) -> String {
    if name.contains("B_SPLINE_SURFACE") {
        return if name.contains("RATIONAL_B_SPLINE_SURFACE") { "rational B-spline surface" } else { "B-spline surface" }.into();
    }
    match name {
        "PLANE" => "plane".into(),
        "CYLINDRICAL_SURFACE" => "cylinder".into(),
        "CONICAL_SURFACE" => "cone".into(),
        "SPHERICAL_SURFACE" => "sphere".into(),
        "TOROIDAL_SURFACE" => "torus".into(),
        "" => "unknown surface".into(),
        n => n.to_lowercase().replace('_', " "),
    }
}

/// The DATA section's entities, split at `;` outside strings.
fn records(text: &str) -> Vec<&str> {
    let data = match text.find("DATA;") {
        Some(i) => &text[i + 5..],
        None => text,
    };
    let mut out = Vec::new();
    let (mut start, mut quoted) = (0, false);
    for (i, c) in data.char_indices() {
        match c {
            '\'' => quoted = !quoted,
            ';' if !quoted => {
                out.push(data[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    out
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn ws(&mut self) {
        while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }

    fn args(&mut self) -> Vec<Arg> {
        // at '('
        self.i += 1;
        let mut out = Vec::new();
        loop {
            self.ws();
            if self.i >= self.s.len() {
                return out;
            }
            match self.s[self.i] {
                b')' => {
                    self.i += 1;
                    return out;
                }
                b',' => self.i += 1,
                _ => out.push(self.arg()),
            }
        }
    }

    fn arg(&mut self) -> Arg {
        let c = self.s[self.i];
        match c {
            b'(' => Arg::List(self.args()),
            b'#' => {
                self.i += 1;
                let a = self.i;
                while self.i < self.s.len() && self.s[self.i].is_ascii_digit() {
                    self.i += 1;
                }
                std::str::from_utf8(&self.s[a..self.i]).ok().and_then(|v| v.parse().ok()).map_or(Arg::Other, Arg::Ref)
            }
            b'\'' => {
                self.i += 1;
                while self.i < self.s.len() {
                    if self.s[self.i] == b'\'' {
                        if self.s.get(self.i + 1) == Some(&b'\'') {
                            self.i += 2;
                            continue;
                        }
                        break;
                    }
                    self.i += 1;
                }
                self.i += 1;
                Arg::Other
            }
            b'-' | b'+' | b'.' | b'0'..=b'9' if c != b'.' || self.s.get(self.i + 1).is_some_and(|d| d.is_ascii_digit()) => {
                let a = self.i;
                while self.i < self.s.len() && matches!(self.s[self.i], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9') {
                    self.i += 1;
                }
                std::str::from_utf8(&self.s[a..self.i]).ok().and_then(|v| v.parse().ok()).map_or(Arg::Other, Arg::Num)
            }
            b'A'..=b'Z' | b'a'..=b'z' | b'_' => {
                // a typed value, e.g. LENGTH_MEASURE(1.0)
                while self.i < self.s.len() && (self.s[self.i].is_ascii_alphanumeric() || self.s[self.i] == b'_') {
                    self.i += 1;
                }
                self.ws();
                if self.s.get(self.i) == Some(&b'(') {
                    self.args();
                }
                Arg::Other
            }
            _ => {
                // .ENUM., $, *
                self.i += 1;
                while self.i < self.s.len() && !matches!(self.s[self.i], b',' | b')') {
                    self.i += 1;
                }
                Arg::Other
            }
        }
    }
}

fn entities(text: &str) -> HashMap<usize, Entity> {
    let mut out = HashMap::new();
    for r in records(text) {
        let Some(rest) = r.strip_prefix('#') else {
            continue;
        };
        let Some(eq) = rest.find('=') else { continue };
        let Ok(id) = rest[..eq].trim().parse::<usize>() else {
            continue;
        };
        let body = rest[eq + 1..].trim();
        let Some(open) = body.find('(') else { continue };
        let name = body[..open].trim();
        // a complex entity ("( A() B(..) )": units, rational B-splines): its parts' names, joined by '+', no arguments
        if name.is_empty() {
            let mut names = Vec::new();
            let (mut depth, mut word) = (0, String::new());
            for c in body.chars() {
                match c {
                    '(' => {
                        if depth == 1 && !word.is_empty() {
                            names.push(std::mem::take(&mut word));
                        }
                        depth += 1;
                    }
                    ')' => depth -= 1,
                    c if depth == 1 && (c.is_ascii_alphanumeric() || c == '_') => word.push(c),
                    _ => word.clear(),
                }
            }
            out.insert(id, Entity { name: names.join("+"), args: Vec::new() });
            continue;
        }
        let mut p = Parser { s: body.as_bytes(), i: open };
        out.insert(id, Entity { name: name.to_string(), args: p.args() });
    }
    out
}

pub fn parse(text: &str) -> Result<Step, String> {
    let e = entities(text);
    // angles are radians unless the file converts them from degrees
    let angle = if text.contains("'DEGREE'") { std::f64::consts::PI / 180.0 } else { 1.0 };
    let get = |id: &Arg, name: &str| -> Option<&Entity> {
        match id {
            Arg::Ref(r) => e.get(r).filter(|x| x.name == name),
            _ => None,
        }
    };
    let num = |a: &Arg| match a {
        Arg::Num(v) => Some(*v),
        _ => None,
    };
    let triple = |a: &Arg| -> Option<V3> {
        match a {
            Arg::List(v) if v.len() == 3 => Some([num(&v[0])?, num(&v[1])?, num(&v[2])?]),
            _ => None,
        }
    };
    let point = |a: &Arg| triple(&get(a, "CARTESIAN_POINT")?.args.get(1)?.clone());
    let direction = |a: &Arg| Some(normalize(triple(get(a, "DIRECTION")?.args.get(1)?)?));
    // (location, axis)
    let placement = |a: &Arg| -> Option<(V3, V3)> {
        let p = get(a, "AXIS2_PLACEMENT_3D")?;
        Some((point(p.args.get(1)?)?, direction(p.args.get(2)?)?))
    };
    let surface = |a: &Arg| -> Option<Surface> {
        let Arg::Ref(r) = a else { return None };
        let s = e.get(r)?;
        let (o, z) = placement(s.args.get(1)?)?;
        let p = |i: usize| s.args.get(i).and_then(num);
        Some(match s.name.as_str() {
            "PLANE" => Surface::Plane { origin: o, normal: z },
            "CYLINDRICAL_SURFACE" => Surface::Cylinder { axis: z, point: o, radius: p(2)? },
            "CONICAL_SURFACE" => {
                // radius at the placement, widening along +axis
                let (r, a) = (p(2)?, p(3)? * angle);
                if a.is_nan() || a <= 0.0 {
                    return None;
                }
                Surface::Cone { axis: z, apex: sub(o, scale(z, r / a.tan())), half_angle: a }
            }
            "SPHERICAL_SURFACE" => Surface::Sphere { center: o, radius: p(2)? },
            "TOROIDAL_SURFACE" => Surface::Torus { axis: z, center: o, major: p(2)?, minor: p(3)? },
            _ => return None,
        })
    };
    let mut ids: Vec<&usize> = e.keys().collect();
    ids.sort_unstable();
    // a face that is a plane bounded by one loop of three ORIENTED_EDGEs on LINEs
    let refs = |a: Option<&Arg>| -> Vec<usize> {
        match a {
            Some(Arg::List(v)) => v.iter().filter_map(|x| if let Arg::Ref(r) = x { Some(*r) } else { None }).collect(),
            _ => Vec::new(),
        }
    };
    let arg_ref = |x: &Entity, i: usize| match x.args.get(i) {
        Some(Arg::Ref(r)) => e.get(r),
        _ => None,
    };
    let is_triangle = |face: &Entity| -> bool {
        let bounds = refs(face.args.get(1));
        let [b] = bounds[..] else { return false };
        let Some(lp) = e.get(&b).and_then(|b| arg_ref(b, 1)).filter(|l| l.name == "EDGE_LOOP") else { return false };
        let edges = refs(lp.args.get(1));
        arg_ref(face, 2).is_some_and(|s| s.name == "PLANE")
            && edges.len() == 3
            && edges.iter().all(|oe| e.get(oe).and_then(|oe| arg_ref(oe, 3)).and_then(|ec| arg_ref(ec, 3)).is_some_and(|c| c.name == "LINE"))
    };
    let mut faces = Vec::new();
    let mut face_types = Vec::new();
    let mut triangles = 0;
    for id in ids {
        let x = &e[id];
        if x.name == "ADVANCED_FACE" {
            triangles += usize::from(is_triangle(x));
            faces.push(x.args.get(2).and_then(surface));
            let name = match x.args.get(2) {
                Some(Arg::Ref(r)) => e.get(r).map_or("", |s| s.name.as_str()),
                _ => "",
            };
            face_types.push(type_name(name));
        }
    }
    if faces.is_empty() {
        return Err("no ADVANCED_FACE".into());
    }
    Ok(Step { faces, face_types, triangles })
}

/// The surface scaled by `k` about the origin (unit conversion).
pub fn scaled(s: Surface, k: f64) -> Surface {
    match s {
        Surface::Plane { origin, normal } => Surface::Plane { origin: scale(origin, k), normal },
        Surface::Cylinder { axis, point, radius } => Surface::Cylinder { axis, point: scale(point, k), radius: radius * k },
        Surface::Cone { axis, apex, half_angle } => Surface::Cone { axis, apex: scale(apex, k), half_angle },
        Surface::Sphere { center, radius } => Surface::Sphere { center: scale(center, k), radius: radius * k },
        Surface::Torus { axis, center, major, minor } => Surface::Torus { axis, center: scale(center, k), major: major * k, minor: minor * k },
    }
}
