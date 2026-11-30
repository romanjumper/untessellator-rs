//! Output: a glTF binary (one node per face group, coloured), a JSON report of every group's surface, and a
//! self-contained HTML viewer embedding both (three.js from a CDN).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use untessellator_core::deviation::Deviation;
use untessellator_core::freeform::{Freeform, FreeformKind, FreeformSurface};
use untessellator_core::geom::*;
use untessellator_core::mesh::Mesh;
use untessellator_core::paint::{Group, Painted};
use untessellator_core::surface::{Kind, Surface};

/// Colour of a group: hues spread by the golden angle, so neighbours differ.
pub fn group_rgb(id: usize) -> [f64; 3] {
    let h = (id as f64 * 137.508).rem_euclid(360.0);
    hsl(h, 0.62, 0.58)
}

/// Colour of a type (the studio's filament palette, roughly).
pub fn type_rgb(kind: Option<Kind>) -> [f64; 3] {
    match kind {
        Some(Kind::Plane) => [0.25, 0.50, 0.93],
        Some(Kind::Cylinder) => [0.11, 0.67, 0.58],
        Some(Kind::Cone) => [0.62, 0.35, 0.85],
        Some(Kind::Sphere) => [0.98, 0.76, 0.20],
        Some(Kind::Torus) => [0.95, 0.35, 0.48],
        None => [0.55, 0.38, 0.27],
    }
}

/// Colour of a freeform form (a patch: the freeform colour).
pub fn freeform_rgb(kind: FreeformKind) -> [f64; 3] {
    match kind {
        FreeformKind::Extrusion => [0.55, 0.72, 0.18],
        FreeformKind::Revolution => [0.35, 0.42, 0.52],
        FreeformKind::Ruled => [0.72, 0.18, 0.20],
        FreeformKind::Patch => type_rgb(None),
    }
}

fn hsl(h: f64, s: f64, l: f64) -> [f64; 3] {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (h / 60.0) as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [r + m, g + m, b + m]
}

pub fn group_name(g: &Group) -> String {
    let free = g.freeform.as_ref().map_or("Freeform", |f| f.kind.title());
    let t = g.kind.map_or(free, |k| match k {
        Kind::Plane => "Plane",
        Kind::Cylinder => "Cylinder",
        Kind::Cone => "Cone",
        Kind::Sphere => "Sphere",
        Kind::Torus => "Torus",
    });
    format!("{t} {}", g.id + 1)
}

// ── JSON ────────────────────────────────────────────────────────────────────

fn num(x: f64) -> String {
    if x.is_finite() {
        // 10 significant digits, written as briefly as they allow
        format!("{:.9e}", x)
            .parse::<f64>()
            .map(|v| format!("{v}"))
            .unwrap_or_else(|_| format!("{x}"))
    } else {
        "null".into()
    }
}
fn v3(a: V3) -> String {
    format!("[{},{},{}]", num(a[0]), num(a[1]), num(a[2]))
}
fn esc(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn surface_json(s: &Surface) -> String {
    match *s {
        Surface::Plane { origin, normal } => {
            format!("{{\"origin\":{},\"normal\":{}}}", v3(origin), v3(normal))
        }
        Surface::Cylinder {
            axis,
            point,
            radius,
        } => format!(
            "{{\"axis\":{},\"point\":{},\"radius\":{}}}",
            v3(axis),
            v3(point),
            num(radius)
        ),
        Surface::Cone {
            axis,
            apex,
            half_angle,
        } => format!(
            "{{\"axis\":{},\"apex\":{},\"halfAngleDeg\":{}}}",
            v3(axis),
            v3(apex),
            num(half_angle.to_degrees())
        ),
        Surface::Sphere { center, radius } => {
            format!("{{\"center\":{},\"radius\":{}}}", v3(center), num(radius))
        }
        Surface::Torus {
            axis,
            center,
            major,
            minor,
        } => format!(
            "{{\"axis\":{},\"center\":{},\"majorRadius\":{},\"minorRadius\":{}}}",
            v3(axis),
            v3(center),
            num(major),
            num(minor)
        ),
    }
}

/// A freeform group's form and B-spline surface (an extrusion: its direction and length, and its profile's degree,
/// knots and control points on its start plane, as STEP's SURFACE_OF_LINEAR_EXTRUSION over a
/// B_SPLINE_CURVE_WITH_KNOTS; a patch: its degree, knots and grid of control points, as B_SPLINE_SURFACE_WITH_KNOTS);
/// a stub form has no surface.
fn freeform_json(f: &Freeform) -> String {
    match &f.surface {
        None => format!("{{\"kind\":\"{}\",\"surface\":null}}", f.kind.name()),
        Some(FreeformSurface::Extrusion(e)) => {
            let knots: Vec<String> = e.profile.knots.iter().map(|&k| num(k)).collect();
            let points: Vec<String> = (0..e.profile.points.len())
                .map(|i| v3(e.control_point(i)))
                .collect();
            format!(
                "{{\"kind\":\"extrusion\",\"surface\":{{\"direction\":{},\"length\":{},\"degree\":{},\"knots\":[{}],\"controlPoints\":[{}]}}}}",
                v3(e.direction),
                num(e.to - e.from),
                e.profile.degree,
                knots.join(","),
                points.join(",")
            )
        }
        Some(FreeformSurface::Ruled(r)) => {
            let knots: Vec<String> = r.first.knots.iter().map(|&k| num(k)).collect();
            let rows: Vec<String> = (0..r.first.points.len())
                .map(|i| format!("[{},{}]", v3(r.first.points[i]), v3(r.second.points[i])))
                .collect();
            format!(
                "{{\"kind\":\"ruled\",\"surface\":{{\"degree\":{},\"knotsU\":[{}],\"knotsV\":[0,0,1,1],\"controlPoints\":[{}]}}}}",
                r.first.degree,
                knots.join(","),
                rows.join(",")
            )
        }
        Some(FreeformSurface::Patch(p)) => {
            let k = |v: &[f64]| v.iter().map(|&x| num(x)).collect::<Vec<_>>().join(",");
            let rows: Vec<String> = (0..p.nu)
                .map(|i| {
                    let row: Vec<String> = (0..p.nv).map(|j| v3(p.control_point(i, j))).collect();
                    format!("[{}]", row.join(","))
                })
                .collect();
            format!(
                "{{\"kind\":\"patch\",\"surface\":{{\"degree\":{},\"knotsU\":[{}],\"knotsV\":[{}],\"controlPoints\":[{}]}}}}",
                p.degree,
                k(&p.knots_u),
                k(&p.knots_v),
                rows.join(",")
            )
        }
    }
}

pub fn report_json(
    name: &str,
    mesh: &Mesh,
    painted: &Painted,
    dev: &Deviation,
    secs: f64,
) -> String {
    let mut counts = [0usize; 6];
    for g in &painted.groups {
        counts[g.kind.map_or(5, |k| k.rank())] += 1;
    }
    let mut s = String::new();
    let _ = write!(
        s,
        "{{\n  \"input\": \"{}\",\n  \"triangles\": {},\n  \"diagonal\": {},\n  \"seconds\": {},\n  \"fills\": {},\n  \"secondOpinions\": {},\n  \"absorbed\": {},\n  \"joined\": {},\n  \"unpainted\": {},\n",
        esc(name),
        mesh.count,
        num(mesh.diagonal),
        num((secs * 1000.0).round() / 1000.0),
        painted.fills,
        painted.second_opinions,
        painted.absorbed,
        painted.joined,
        painted.unpainted
    );
    let _ = write!(
        s,
        "  \"types\": {{\"plane\":{},\"cylinder\":{},\"cone\":{},\"sphere\":{},\"torus\":{},\"freeform\":{}}},\n",
        counts[0], counts[1], counts[2], counts[3], counts[4], counts[5]
    );
    // how smooth the groups' outlines are: total turning, in turns, and their length (the perimeter)
    let o = untessellator_core::smooth::outline(mesh, &painted.owner);
    let _ = writeln!(
        s,
        "  \"outline\": {{\"turns\":{},\"perimeter\":{}}},",
        num(o.turns),
        num(o.length)
    );
    let free = untessellator_core::freeform::kind_counts(&painted.groups);
    let _ = writeln!(
        s,
        "  \"freeformKinds\": {{\"extrusion\":{},\"revolution\":{},\"ruled\":{},\"patch\":{}}},",
        free[0], free[1], free[2], free[3]
    );
    // the part's deviation: area shares by verdict, its farthest corner and RMS, x the diagonal, and the bars
    let _ = write!(
        s,
        "  \"deviation\": {{\"on\":{},\"maybe\":{},\"off\":{},\"none\":{},\"worstRel\":{},\"rmsRel\":{},\"onBar\":{},\"offBar\":{}}},\n  \"groups\": [\n",
        num(dev.share[0]),
        num(dev.share[1]),
        num(dev.share[2]),
        num(dev.share[3]),
        num(dev.worst_rel),
        num(dev.rms_rel),
        mesh.on_rel,
        untessellator_core::deviation::doubt_rel(mesh.on_rel)
    );
    for (i, g) in painted.groups.iter().enumerate() {
        let area: f64 = g.tris.iter().map(|&t| mesh.areas[t]).sum();
        let _ = write!(
            s,
            "    {{\"id\":{},\"name\":\"{}\",\"type\":{},\"typedBy\":\"{}\",\"triangles\":{},\"area\":{},\"surface\":{},\"rms\":{},\"deviation\":{},\"supergroup\":{},\"freeform\":{}}}{}\n",
            g.id,
            esc(&group_name(g)),
            g.kind.map_or("null".to_string(), |k| format!("\"{}\"", k.name())),
            g.typed_by,
            g.tris.len(),
            num(area),
            g.fit.map_or("null".to_string(), |f| surface_json(&f.surface)),
            g.fit.map_or("null".to_string(), |f| num(f.residual)),
            group_deviation_json(&dev.groups[i]),
            g.supergroup.map_or("null".to_string(), |id| id.to_string()),
            g.freeform.as_ref().map_or("null".to_string(), freeform_json),
            if i + 1 < painted.groups.len() { "," } else { "" }
        );
    }
    // groups on one surface, which an export would write once
    s.push_str("  ],\n  \"supergroups\": [\n");
    for (i, sg) in painted.supergroups.iter().enumerate() {
        let members: Vec<String> = sg.members.iter().map(|m| m.to_string()).collect();
        let _ = writeln!(
            s,
            "    {{\"id\":{},\"type\":\"{}\",\"surface\":{},\"maxDeviation\":{},\"members\":[{}]}}{}",
            sg.id,
            sg.kind().name(),
            surface_json(&sg.surface),
            num(sg.max_deviation),
            members.join(","),
            if i + 1 < painted.supergroups.len() { "," } else { "" }
        );
    }
    s.push_str("  ]\n}\n");
    s
}

fn group_deviation_json(d: &untessellator_core::deviation::GroupDeviation) -> String {
    format!(
        "{{\"verdict\":\"{}\",\"max\":{},\"rms\":{},\"p95\":{},\"mean\":{},\"maxRel\":{}}}",
        d.verdict.name(),
        num(d.max),
        num(d.rms),
        num(d.p95),
        num(d.mean),
        num(d.max_rel)
    )
}

// ── glTF binary ─────────────────────────────────────────────────────────────

/// One node per group (named, with its type and id in `extras`), flat-shaded, coloured by group; unpainted facets
/// in a grey node of their own. Each corner carries `_LEVEL`: log10 of its distance from its group's surface, x the
/// diagonal (deviation::measure; -100 off any surface), for a deviation heat map.
pub fn glb(mesh: &Mesh, painted: &Painted, dev: &Deviation) -> Vec<u8> {
    let mut parts: Vec<(String, String, [f64; 3], Vec<usize>)> = painted
        .groups
        .iter()
        .map(|g| {
            let extras = format!(
                "{{\"group\":{},\"type\":{},\"triangles\":{}}}",
                g.id,
                match (g.kind, &g.freeform) {
                    (Some(k), _) => format!("\"{}\"", k.name()),
                    (None, Some(f)) => format!("\"{}\"", f.kind.name()),
                    (None, None) => "null".into(),
                },
                g.tris.len()
            );
            (group_name(g), extras, group_rgb(g.id), g.tris.clone())
        })
        .collect();
    let left: Vec<usize> = (0..mesh.count).filter(|&t| painted.owner[t] < 0).collect();
    if !left.is_empty() {
        parts.push((
            "Unpainted".into(),
            "{\"group\":null,\"type\":\"unpainted\"}".into(),
            [0.6, 0.6, 0.62],
            left,
        ));
    }

    let mut bin: Vec<u8> = Vec::new();
    let (mut views, mut accessors, mut meshes, mut nodes, mut materials) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (i, (name, extras, rgb, tris)) in parts.iter().enumerate() {
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        let pos_offset = bin.len();
        for &t in tris {
            for k in 0..3 {
                let p = mesh.corner(t, k);
                for a in 0..3 {
                    let v = p[a] as f32;
                    lo[a] = lo[a].min(v as f64);
                    hi[a] = hi[a].max(v as f64);
                    bin.extend_from_slice(&v.to_le_bytes());
                }
            }
        }
        let pos_len = bin.len() - pos_offset;
        let nrm_offset = bin.len();
        for &t in tris {
            let n = if mesh.degenerate[t] {
                [0.0, 0.0, 1.0]
            } else {
                mesh.normals[t]
            };
            for _ in 0..3 {
                for a in 0..3 {
                    bin.extend_from_slice(&(n[a] as f32).to_le_bytes());
                }
            }
        }
        let nrm_len = bin.len() - nrm_offset;
        let lvl_offset = bin.len();
        for &t in tris {
            for k in 0..3 {
                bin.extend_from_slice(&dev.levels[t * 3 + k].to_le_bytes());
            }
        }
        let lvl_len = bin.len() - lvl_offset;
        let count = tris.len() * 3;
        views.push(format!("{{\"buffer\":0,\"byteOffset\":{pos_offset},\"byteLength\":{pos_len},\"target\":34962}}"));
        views.push(format!("{{\"buffer\":0,\"byteOffset\":{nrm_offset},\"byteLength\":{nrm_len},\"target\":34962}}"));
        views.push(format!("{{\"buffer\":0,\"byteOffset\":{lvl_offset},\"byteLength\":{lvl_len},\"target\":34962}}"));
        accessors.push(format!(
            "{{\"bufferView\":{},\"componentType\":5126,\"count\":{count},\"type\":\"VEC3\",\"min\":[{},{},{}],\"max\":[{},{},{}]}}",
            3 * i,
            lo[0] as f32,
            lo[1] as f32,
            lo[2] as f32,
            hi[0] as f32,
            hi[1] as f32,
            hi[2] as f32
        ));
        accessors.push(format!(
            "{{\"bufferView\":{},\"componentType\":5126,\"count\":{count},\"type\":\"VEC3\"}}",
            3 * i + 1
        ));
        accessors.push(format!(
            "{{\"bufferView\":{},\"componentType\":5126,\"count\":{count},\"type\":\"SCALAR\"}}",
            3 * i + 2
        ));
        materials.push(format!(
            "{{\"name\":\"{}\",\"pbrMetallicRoughness\":{{\"baseColorFactor\":[{},{},{},1],\"metallicFactor\":0.0,\"roughnessFactor\":0.7}},\"doubleSided\":true}}",
            esc(name),
            srgb_to_linear(rgb[0]),
            srgb_to_linear(rgb[1]),
            srgb_to_linear(rgb[2])
        ));
        meshes.push(format!(
            "{{\"name\":\"{}\",\"primitives\":[{{\"attributes\":{{\"POSITION\":{},\"NORMAL\":{},\"_LEVEL\":{}}},\"material\":{i},\"mode\":4}}]}}",
            esc(name),
            3 * i,
            3 * i + 1,
            3 * i + 2
        ));
        nodes.push(format!(
            "{{\"name\":\"{}\",\"mesh\":{i},\"extras\":{extras}}}",
            esc(name)
        ));
    }
    let node_ids: Vec<String> = (0..nodes.len()).map(|i| i.to_string()).collect();
    let json = format!(
        "{{\"asset\":{{\"version\":\"2.0\",\"generator\":\"untessellator-rs\"}},\"scene\":0,\"scenes\":[{{\"nodes\":[{}]}}],\"nodes\":[{}],\"meshes\":[{}],\"materials\":[{}],\"accessors\":[{}],\"bufferViews\":[{}],\"buffers\":[{{\"byteLength\":{}}}]}}",
        node_ids.join(","),
        nodes.join(","),
        meshes.join(","),
        materials.join(","),
        accessors.join(","),
        views.join(","),
        bin.len()
    );
    let mut json = json.into_bytes();
    while json.len() % 4 != 0 {
        json.push(b' ');
    }
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let total = 12 + 8 + json.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&bin);
    out
}

fn srgb_to_linear(c: f64) -> String {
    let v = if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    };
    format!("{:.4}", v)
}

// ── HTML viewer ─────────────────────────────────────────────────────────────

pub fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity((data.len() + 2) / 3 * 4);
    for c in data.chunks(3) {
        let b = [c[0], *c.get(1).unwrap_or(&0), *c.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        s.push(T[(n >> 18) as usize & 63] as char);
        s.push(T[(n >> 12) as usize & 63] as char);
        s.push(if c.len() > 1 {
            T[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        s.push(if c.len() > 2 {
            T[n as usize & 63] as char
        } else {
            '='
        });
    }
    s
}

/// A page that shows the part, its groups coloured by group, type, fit, deviation or supergroup, and the group (or
/// supergroup) list with each surface.
/// The original CAD's faces, to compare a painting with: each face's type, and each facet's face (usize::MAX on none).
pub struct Reference {
    pub kinds: Vec<Kind>,
    pub label: Vec<usize>,
}

/// A face counts as found whole when one group covers this share of it (tests/truth.rs).
const WHOLE: f64 = 0.9;

/// The reference against the painting, for the viewer's CAD view: every face (type, area share, the group that covers
/// most of it and how much, whole or missing), the groups that are no face's best ("extra"), and each facet's status
/// per group, in the GLB's facet order, one letter each: `m` its face's best group (the face found whole), `x` its
/// face not found whole (missing), `t` its face found whole by a group of another type, `s` its face found whole by
/// another group (strayed), `e` in an extra group, `n` on no CAD face and off its group's surface (on it within the
/// part's tolerance, `m`: part of its group's face).
/// The facets on no CAD face are also listed in pieces sharing edges (`loose`), to step through and zoom to.
pub fn reference_json(mesh: &Mesh, painted: &Painted, r: &Reference) -> String {
    let faces = r.kinds.len();
    let mut area = vec![0.0; faces];
    let total: f64 = mesh.areas.iter().sum();
    let mut cover: Vec<BTreeMap<i64, f64>> = vec![BTreeMap::new(); faces];
    for t in 0..mesh.count {
        if r.label[t] != usize::MAX {
            area[r.label[t]] += mesh.areas[t];
            *cover[r.label[t]].entry(painted.owner[t]).or_default() += mesh.areas[t];
        }
    }
    // each face's best group (-1: unpainted), how much of the face it covers, and whether that makes it whole
    let best: Vec<(i64, f64)> = (0..faces)
        .map(|f| {
            cover[f]
                .iter()
                .max_by(|a, b| a.1.total_cmp(b.1).then(b.0.cmp(a.0)))
                .map_or((-1, 0.0), |(&g, &a)| (g, a / area[f]))
        })
        .collect();
    let whole = |f: usize| best[f].0 >= 0 && best[f].1 >= WHOLE;
    let is_best: BTreeSet<i64> = (0..faces)
        .filter(|&f| best[f].0 >= 0)
        .map(|f| best[f].0)
        .collect();
    let extra: Vec<usize> = painted
        .groups
        .iter()
        .filter(|g| !is_best.contains(&(g.id as i64)))
        .map(|g| g.id)
        .collect();
    // a facet on no CAD face is only worth a look when it is off its own group's surface too: one the CAD's face
    // misses by a hair but its group's surface holds within the part's tolerance (00005511_003: seam facets 0.46 um
    // off its cylinder, painted at tol=0.0005) is part of that face
    let tol = mesh.exact();
    let loose_facet = |t: usize| {
        r.label[t] == usize::MAX
            && !(painted.owner[t] >= 0
                && painted.groups[painted.owner[t] as usize]
                    .fit
                    .is_some_and(|f| {
                        (0..3).all(|k| f.surface.distance(mesh.corner(t, k)).abs() <= tol)
                    }))
    };
    let status = |t: usize| -> char {
        let f = r.label[t];
        let g = painted.owner[t];
        if g >= 0 && !is_best.contains(&g) {
            'e'
        } else if f == usize::MAX && loose_facet(t) {
            'n'
        } else if f == usize::MAX {
            'm'
        } else if !whole(f) {
            'x'
        } else if best[f].0 == g && painted.groups[g as usize].kind != Some(r.kinds[f]) {
            't'
        } else if best[f].0 == g {
            'm'
        } else {
            's'
        }
    };
    let mut groups: Vec<String> = painted
        .groups
        .iter()
        .map(|g| {
            format!(
                "\"{}\":\"{}\"",
                g.id,
                g.tris.iter().map(|&t| status(t)).collect::<String>()
            )
        })
        .collect();
    let left: String = (0..mesh.count)
        .filter(|&t| painted.owner[t] < 0)
        .map(status)
        .collect();
    if !left.is_empty() {
        groups.push(format!("\"unpainted\":\"{left}\""));
    }
    let face_rows: Vec<String> = (0..faces)
        .map(|f| {
            let mut by: Vec<(i64, f64)> =
                cover[f].iter().map(|(&g, &a)| (g, a / area[f])).collect();
            by.sort_by(|a, b| b.1.total_cmp(&a.1));
            format!(
                "{{\"id\":{f},\"type\":\"{}\",\"area\":{},\"whole\":{},\"typed\":{},\"groups\":[{}]}}",
                r.kinds[f].name(),
                num(area[f] / total),
                whole(f),
                best[f].0 >= 0 && painted.groups[best[f].0 as usize].kind == Some(r.kinds[f]),
                by.iter()
                    .take(4)
                    .map(|(g, c)| format!("[{g},{}]", num(*c)))
                    .collect::<Vec<_>>()
                    .join(",")
            )
        })
        .collect();
    // where each face and each group is, to zoom to: their facets' bounding boxes
    let mut face_box = vec![[[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]]; faces];
    let mut group_box = vec![[[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]]; painted.groups.len()];
    let grow = |b: &mut [[f64; 3]; 2], t: usize| {
        for k in 0..3 {
            let p = mesh.corner(t, k);
            for a in 0..3 {
                b[0][a] = b[0][a].min(p[a]);
                b[1][a] = b[1][a].max(p[a]);
            }
        }
    };
    for t in 0..mesh.count {
        if r.label[t] != usize::MAX {
            grow(&mut face_box[r.label[t]], t);
        }
        if painted.owner[t] >= 0 {
            grow(&mut group_box[painted.owner[t] as usize], t);
        }
    }
    let boxes = |b: &[[[f64; 3]; 2]]| -> String {
        b.iter()
            .map(|b| format!("[{},{}]", v3(b[0]), v3(b[1])))
            .collect::<Vec<_>>()
            .join(",")
    };
    // the facets on no CAD face, in pieces sharing edges: each piece's size, groups and box
    let mut seen = vec![false; mesh.count];
    let mut loose = Vec::new();
    for s in 0..mesh.count {
        if !loose_facet(s) || seen[s] {
            continue;
        }
        seen[s] = true;
        let (mut stack, mut piece) = (vec![s], Vec::new());
        while let Some(t) = stack.pop() {
            piece.push(t);
            for e in &mesh.adjacency[t] {
                let u = e.neighbor;
                if loose_facet(u) && !seen[u] {
                    seen[u] = true;
                    stack.push(u);
                }
            }
        }
        let mut b = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
        let mut owners: Vec<i64> = Vec::new();
        for &t in &piece {
            grow(&mut b, t);
            owners.push(painted.owner[t]);
        }
        owners.sort_unstable();
        owners.dedup();
        let area: f64 = piece.iter().map(|&t| mesh.areas[t]).sum();
        loose.push(format!(
            "{{\"facets\":{},\"area\":{},\"groups\":[{}],\"box\":[{},{}]}}",
            piece.len(),
            num(area / total),
            owners
                .iter()
                .map(|g| g.to_string())
                .collect::<Vec<_>>()
                .join(","),
            v3(b[0]),
            v3(b[1])
        ));
    }
    let unlabelled: f64 = (0..mesh.count)
        .filter(|&t| r.label[t] == usize::MAX)
        .map(|t| mesh.areas[t])
        .sum();
    format!(
        "{{\"faces\":[{}],\"faceBox\":[{}],\"groupBox\":[{}],\"extra\":[{}],\"loose\":[{}],\"unlabelled\":{},\"status\":{{{}}}}}",
        face_rows.join(","),
        boxes(&face_box),
        boxes(&group_box),
        extra
            .iter()
            .map(|g| g.to_string())
            .collect::<Vec<_>>()
            .join(","),
        loose.join(","),
        num(unlabelled / total),
        groups.join(",")
    )
}

pub fn viewer_html(title: &str, glb: &[u8], report: &str, painted: &Painted) -> String {
    viewer_html_with(title, glb, report, painted, None)
}

/// The viewer, with the CAD view when a reference (reference_json) is given.
pub fn viewer_html_with(
    title: &str,
    glb: &[u8],
    report: &str,
    painted: &Painted,
    reference: Option<&str>,
) -> String {
    let mut type_colors: Vec<String> = [
        Some(Kind::Plane),
        Some(Kind::Cylinder),
        Some(Kind::Cone),
        Some(Kind::Sphere),
        Some(Kind::Torus),
        None,
    ]
    .iter()
    .map(|k| {
        let c = type_rgb(*k);
        format!(
            "\"{}\":[{:.3},{:.3},{:.3}]",
            k.map_or("freeform", |k| k.name()),
            c[0],
            c[1],
            c[2]
        )
    })
    .collect();
    for k in FreeformKind::ALL {
        let c = freeform_rgb(k);
        type_colors.push(format!(
            "\"{}\":[{:.3},{:.3},{:.3}]",
            k.name(),
            c[0],
            c[1],
            c[2]
        ));
    }
    let _ = painted;
    VIEWER
        .replace("__TITLE__", &esc_html(title))
        .replace("__GLB__", &base64(glb))
        .replace("__REPORT__", &report.replace("</", "<\\/"))
        .replace("__TYPECOLORS__", &format!("{{{}}}", type_colors.join(",")))
        .replace(
            "__REFERENCE__",
            &reference.unwrap_or("null").replace("</", "<\\/"),
        )
}

fn esc_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

const VIEWER: &str = r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>__TITLE__ · face groups</title>
<style>
  :root { --bg: #1c1626; --panel: #261e33; --line: #3a3048; --text: #ece6f5; --dim: #a79cb8; --hi: #ffc685; }
  @media (prefers-color-scheme: light) { :root { --bg: #f4f1f8; --panel: #ffffff; --line: #ddd5e8; --text: #241b31; --dim: #6c6080; --hi: #c2410c; } }
  * { box-sizing: border-box; }
  html, body { margin: 0; height: 100%; background: var(--bg); color: var(--text); font: 13px/1.4 system-ui, sans-serif; }
  .app { display: grid; grid-template-columns: 1fr 360px; height: 100%; }
  #view { position: relative; min-height: 0; }
  canvas { display: block; width: 100%; height: 100%; }
  aside { min-width: 0; background: var(--panel); border-left: 1px solid var(--line); display: flex; flex-direction: column; min-height: 0; }
  header { padding: 14px 16px 10px; border-bottom: 1px solid var(--line); }
  h1 { font-size: 16px; margin: 0 0 4px; }
  .meta { color: var(--dim); }
  .seg { display: inline-flex; flex-wrap: wrap; max-width: 100%; margin-top: 10px; border: 1px solid var(--line); border-radius: 6px; overflow: hidden; }
  .seg button { background: none; border: 0; color: var(--text); padding: 5px 9px; cursor: pointer; font: inherit; }
  .seg button[aria-pressed="true"] { background: var(--line); }
  ul { list-style: none; margin: 0; padding: 0; overflow: auto; flex: 1; }
  li { padding: 7px 16px; border-bottom: 1px solid var(--line); cursor: pointer; display: grid; grid-template-columns: 14px 1fr auto; gap: 8px; align-items: center; }
  li:hover, li.on { background: color-mix(in srgb, var(--hi) 14%, transparent); }
  .sw { width: 12px; height: 12px; border-radius: 3px; }
  .num { color: var(--dim); font-variant-numeric: tabular-nums; }
  .detail { grid-column: 2 / 4; color: var(--dim); font-size: 12px; display: none; white-space: pre-wrap; }
  li.on .detail { display: block; }
  .legend { margin-top: 10px; color: var(--dim); font-size: 12px; }
  .ramp { height: 10px; border-radius: 3px; margin: 4px 0 2px; }
  .ticks { display: flex; justify-content: space-between; font-variant-numeric: tabular-nums; }
  .key { display: grid; grid-template-columns: 12px 1fr auto; gap: 6px 8px; align-items: center; margin-top: 4px; }
  .v { font-weight: 600; }
  .pick { cursor: pointer; text-decoration: underline dotted; padding: 1px 0; }
  .pick.cur { color: var(--hi); font-weight: 600; text-decoration: none; }
  .nav { display: flex; flex-wrap: wrap; gap: 6px; align-items: center; margin-top: 10px; }
  .nav button { background: var(--line); color: var(--text); border: 0; border-radius: 5px; padding: 4px 8px; cursor: pointer; font: inherit; }
  .nav button:disabled { opacity: 0.4; cursor: default; }
  .now { margin-top: 6px; color: var(--text); min-height: 1em; }
  .legend { max-height: 45vh; overflow: auto; }
  .hint { position: absolute; left: 12px; bottom: 10px; color: var(--dim); font-size: 12px; }
  @media (max-width: 760px) { .app { grid-template-columns: 1fr; grid-template-rows: 60vh auto; } aside { border-left: 0; border-top: 1px solid var(--line); } }
</style>
<script type="importmap">{ "imports": { "three": "https://cdn.jsdelivr.net/npm/three@0.160.0/build/three.module.js", "three/addons/": "https://cdn.jsdelivr.net/npm/three@0.160.0/examples/jsm/" } }</script>
</head>
<body>
<div class="app">
  <div id="view"><div class="hint">Drag: orbit about the point under the cursor · Right-drag: pan · Wheel: zoom · Click a face: select its group (its supergroup in that view)</div></div>
  <aside>
    <header>
      <h1>__TITLE__</h1>
      <div class="meta" id="meta"></div>
      <div class="seg"><button data-by="group" aria-pressed="true">Groups</button><button data-by="type" aria-pressed="false">Type</button><button data-by="fit" aria-pressed="false">Fit</button><button data-by="deviation" aria-pressed="false">Deviation</button><button data-by="super" aria-pressed="false">Supergroups</button><button data-by="cad" aria-pressed="false" hidden>CAD</button></div>
      <div class="legend" id="legend" hidden></div>
    </header>
    <ul id="list"></ul>
  </aside>
</div>
<script type="application/json" id="report">__REPORT__</script>
<script type="application/json" id="reference">__REFERENCE__</script>
<script type="module">
import * as THREE from 'three';
import { OrbitControls } from 'three/addons/controls/OrbitControls.js';
import { GLTFLoader } from 'three/addons/loaders/GLTFLoader.js';

const report = JSON.parse(document.getElementById('report').textContent);
// the original CAD's faces, when the page was made with them (the gallery): the CAD view
const reference = JSON.parse(document.getElementById('reference').textContent);
if (reference) document.querySelector('.seg button[data-by="cad"]').hidden = false;
const CAD = { m: ['#c9c3d1', 'Face found whole, in its group'], x: ['#ff6a1a', 'Face not found whole (missing)'],
  t: ['#3b8bd6', 'Face found whole, its group of another type'], s: ['#f2d43a', 'Face found whole, this bit in another group'], e: ['#d23bd6', 'Extra group: no face\'s best'],
  n: ['#19d3e0', 'On no CAD face'] };
const CAD_RGB = Object.fromEntries(Object.entries(CAD).map(([k, v]) => [k, new THREE.Color(v[0])]));
const TYPE_COLORS = __TYPECOLORS__;
const glb = Uint8Array.from(atob('__GLB__'), (c) => c.charCodeAt(0)).buffer;

const view = document.getElementById('view');
const renderer = new THREE.WebGLRenderer({ antialias: true });
renderer.setPixelRatio(window.devicePixelRatio);
view.prepend(renderer.domElement);
const scene = new THREE.Scene();
scene.background = new THREE.Color(getComputedStyle(document.documentElement).getPropertyValue('--bg').trim());
const camera = new THREE.PerspectiveCamera(40, 1, 0.01, 1e7);
const controls = new OrbitControls(camera, renderer.domElement);
scene.add(new THREE.HemisphereLight(0xffffff, 0x404050, 1.6));
const sun = new THREE.DirectionalLight(0xffffff, 1.6);
camera.add(sun); sun.position.set(1, 1, 2); scene.add(camera);

// The studio's deviation views: a corner's level is log10(distance / diagonal); the heat ramp puts one stop per
// decade from 1e-7 (js/studio/renderer.js HEAT); a group's verdict is its farthest corner's against the export bars.
const HEAT = { from: -7, stops: ['#2c5fd6', '#22a6c9', '#3fbf5a', '#f2d43a', '#f0612e', '#b3141b'] };
const HEAT_RGB = HEAT.stops.map((h) => new THREE.Color(h));
const NO_SURFACE = new THREE.Color('#6b6b6b');
const VERDICTS = { on: ['#0ca30c', 'On its surface'], maybe: ['#fab219', 'Doubtful'], off: ['#d03b3b', 'Likely wrong'], none: ['#6b6b6b', 'No surface'] };
const heat = (level, out) => {
  if (level <= -99) return out.copy(NO_SURFACE);
  const x = Math.min(HEAT_RGB.length - 1, Math.max(0, level - HEAT.from));
  const i = Math.min(HEAT_RGB.length - 2, Math.floor(x));
  return out.copy(HEAT_RGB[i]).lerp(HEAT_RGB[i + 1], x - i);
};
const verdictOf = new Map(report.groups.map((g) => [g.id, g.deviation.verdict]));
// supergroups: groups lying on one surface, which an export would write once
const supers = report.supergroups ?? [];
const superOf = new Map();
for (const s of supers) for (const m of s.members) superOf.set(m, s);
const superColor = (id) => new THREE.Color().setHSL((id * 0.618034 + 0.08) % 1, 0.7, 0.55, THREE.SRGBColorSpace);
const NOT_SUPER = new THREE.Color('#5a5560');
const PLURAL = { plane: 'planes', cylinder: 'cylinders', cone: 'cones', sphere: 'spheres', torus: 'tori' };
const superName = (s) => `One ${s.type} · ${s.members.length} groups`;

const byGroup = new Map();
// the selection: a group, or a supergroup ({ super: id }) in the supergroup view
let selected = null, colorBy = 'group';
const isSuperSel = () => selected !== null && typeof selected === 'object';
const highlighted = () => colorBy === 'cad' && cadHi ? cadHi : selected === null ? new Set()
  : isSuperSel() ? new Set(supers[selected.super].members) : new Set([selected]);
const gltf = await new GLTFLoader().parseAsync(glb, '');
const root = gltf.scene;
root.traverse((o) => {
  if (!o.isMesh) return;
  const node = o.userData.group !== undefined ? o : o.parent;
  o.userData = { ...node.userData };
  o.userData.groupColor = o.material.color.clone();
  o.material = o.material.clone();
  o.material.flatShading = true;
  // each corner's heat color, from its level
  const lv = o.geometry.getAttribute('_level');
  if (lv) {
    const col = new Float32Array(lv.count * 3), c = new THREE.Color();
    for (let i = 0; i < lv.count; i++) { heat(lv.getX(i), c); col[i * 3] = c.r; col[i * 3 + 1] = c.g; col[i * 3 + 2] = c.b; }
    o.userData.heat = new THREE.BufferAttribute(col, 3);
    o.geometry.setAttribute('color', o.userData.heat);
  }
  // each facet's colour against the CAD (the GLB's facets are in the reference's order, three corners each)
  const st = reference?.status[o.userData.group ?? 'unpainted'];
  if (st) {
    const col = new Float32Array(st.length * 9);
    for (let t = 0; t < st.length; t++) {
      const c = CAD_RGB[st[t]];
      for (let k = 0; k < 3; k++) { col[t * 9 + k * 3] = c.r; col[t * 9 + k * 3 + 1] = c.g; col[t * 9 + k * 3 + 2] = c.b; }
    }
    o.userData.cad = new THREE.BufferAttribute(col, 3);
  }
  if (o.userData.group !== null && o.userData.group !== undefined) byGroup.set(o.userData.group, o);
  // creases and the group's own boundary only: every tessellation line would stripe the curved faces
  const edges = new THREE.LineSegments(new THREE.EdgesGeometry(o.geometry, 25), new THREE.LineBasicMaterial({ color: 0x000000, transparent: true, opacity: 0.6 }));
  o.add(edges);
});
scene.add(root);

const box = new THREE.Box3().setFromObject(root);
const size = box.getSize(new THREE.Vector3()).length() || 1;
const centre = box.getCenter(new THREE.Vector3());
controls.target.copy(centre);
camera.position.copy(centre).add(new THREE.Vector3(0.6, -0.9, 0.7).multiplyScalar(size));
camera.up.set(0, 0, 1);
camera.near = size / 1000; camera.far = size * 100; camera.updateProjectionMatrix();

// a group's colour in the current view (by type: one colour per type, the same in the list as on the part)
const typeColor = (t) => new THREE.Color().setRGB(...(TYPE_COLORS[t ?? 'freeform']), THREE.SRGBColorSpace);
function colorOf(o) {
  const t = o.userData.type;
  const g = o.userData.group;
  return colorBy === 'type' && t !== 'unpainted' ? typeColor(t)
    : colorBy === 'fit' ? new THREE.Color(VERDICTS[g === null || g === undefined ? 'none' : verdictOf.get(g)][0])
    : colorBy === 'deviation' || colorBy === 'cad' ? new THREE.Color(0xffffff)
    : colorBy === 'super' ? (superOf.has(g) ? superColor(superOf.get(g).id) : NOT_SUPER)
    : o.userData.groupColor;
}
function paint() {
  const hi = highlighted();
  root.traverse((o) => {
    if (!o.isMesh) return;
    const base = colorOf(o);
    const vc = colorBy === 'deviation' || colorBy === 'cad';
    const attr = colorBy === 'cad' ? o.userData.cad : o.userData.heat;
    if (vc && attr && o.geometry.getAttribute('color') !== attr) o.geometry.setAttribute('color', attr);
    if (o.material.vertexColors !== vc) { o.material.vertexColors = vc; o.material.needsUpdate = true; }
    o.material.color.copy(base);
    o.material.emissive.setHex(hi.has(o.userData.group) ? 0x553311 : 0x000000);
    // a selected supergroup shows through the rest of the part, which fades to a ghost
    const ghost = ((colorBy === 'super' && isSuperSel()) || (colorBy === 'cad' && cadHi !== null)) && !hi.has(o.userData.group);
    if (o.material.transparent !== ghost) { o.material.transparent = ghost; o.material.needsUpdate = true; }
    o.material.opacity = ghost ? 0.12 : 1;
    o.material.depthWrite = !ghost;
    for (const c of o.children) if (c.isLineSegments) c.material.opacity = ghost ? 0.08 : 0.6;
  });
  // the list's swatches follow the view (in the deviation view, the group's own colour)
  for (const li of list.children) {
    if (li.dataset.group === undefined) continue;
    const o = byGroup.get(Number(li.dataset.group));
    const c = o && colorBy !== 'deviation' && colorBy !== 'cad' ? colorOf(o) : o?.userData.groupColor;
    li.querySelector('.sw').style.background = '#' + (c ? c.getHexString(THREE.SRGBColorSpace) : '888');
  }
}

const legend = document.getElementById('legend');
// the CAD view's objects to look at, in order: missing faces, faces of the wrong type, extra groups; each with the
// groups to highlight and the box to zoom to
const cadName = (g) => (g < 0 ? 'unpainted' : groupById.get(g)?.name ?? `group ${g}`);
let cadItems = [];
const buildCadItems = () => { cadItems = !reference ? [] : [
  ...reference.faces.filter((f) => !f.whole).map((f) => ({ kind: 'missing', box: reference.faceBox[f.id],
    groups: f.groups.map(([g]) => g).filter((g) => g >= 0),
    label: `face ${f.id}, ${f.type}, ${pct(f.area)} of the area: ` + f.groups.map(([g, c]) => `${cadName(g)} ${pct(c)}`).join(', ') })),
  ...reference.faces.filter((f) => f.whole && !f.typed).map((f) => ({ kind: 'type', box: reference.faceBox[f.id],
    groups: [f.groups[0][0]],
    label: `face ${f.id}, a ${f.type}: ${cadName(f.groups[0][0])}, a ${groupById.get(f.groups[0][0]).type ?? 'freeform'}` })),
  ...reference.extra.map((g) => ({ kind: 'extra', box: reference.groupBox[g], groups: [g],
    label: `${cadName(g)}: ${groupById.get(g).triangles} facets, ${groupById.get(g).type ?? 'freeform'}` })),
  ...(reference.loose ?? []).map((l) => ({ kind: 'loose', box: l.box, groups: l.groups.filter((g) => g >= 0),
    label: `${l.facets} facet${l.facets === 1 ? '' : 's'}, ${pct(l.area)} of the area, in ${l.groups.map(cadName).join(', ')}` })),
]; };
const CAD_KIND = { missing: 'Missing face', type: 'Wrong type', extra: 'Extra group', loose: 'On no CAD face' };
let cadIndex = -1, cadHi = null;
function cadMark() {
  const pos = document.getElementById('cadPos'), now = document.getElementById('cadNow');
  if (!pos) return;
  pos.textContent = cadItems.length ? `${cadIndex >= 0 ? cadIndex + 1 : '–'} / ${cadItems.length}` : 'nothing to look at';
  now.textContent = cadIndex >= 0 ? `${CAD_KIND[cadItems[cadIndex].kind]}: ${cadItems[cadIndex].label}` : '';
  for (const d of legend.querySelectorAll('.pick')) d.classList.toggle('cur', Number(d.dataset.item) === cadIndex);
  for (const id of ['cadPrev', 'cadNext', 'cadZoom']) document.getElementById(id).disabled = !cadItems.length || (id === 'cadZoom' && cadIndex < 0);
}
// go to an object: highlight its groups (the rest of the part a ghost) and zoom to it
function cadGo(i) {
  select(null);
  cadIndex = i;
  cadHi = new Set(cadItems[i].groups);
  zoomTo(cadItems[i].box);
  cadMark();
  paint();
}
const cadStep = (d) => cadItems.length && cadGo(cadIndex < 0 ? (d > 0 ? 0 : cadItems.length - 1) : (cadIndex + d + cadItems.length) % cadItems.length);
// frame a box ([min, max]; null: the whole part), looking from where the camera is now
function zoomTo(b) {
  const lo = b ? new THREE.Vector3(...b[0]) : box.min, hi = b ? new THREE.Vector3(...b[1]) : box.max;
  const c = lo.clone().add(hi).multiplyScalar(0.5);
  const r = Math.max(lo.distanceTo(hi), size * 0.02) / 2;
  const dir = camera.position.clone().sub(controls.target).normalize();
  const dist = (b ? 1.6 : 1.2) * r / Math.sin(THREE.MathUtils.degToRad(camera.fov / 2));
  controls.target.copy(c);
  camera.position.copy(c).addScaledVector(dir, dist);
  controls.update();
}
addEventListener('keydown', (e) => {
  if (colorBy !== 'cad' || e.target.closest?.('input, textarea')) return;
  if (e.key === 'ArrowRight' || e.key === 'n') cadStep(1);
  else if (e.key === 'ArrowLeft' || e.key === 'p') cadStep(-1);
  else if ((e.key === 'z' || e.key === 'Z') && cadIndex >= 0) zoomTo(cadItems[cadIndex].box);
  else if (e.key === 'Escape') document.getElementById('cadAll')?.click();
  else return;
  e.preventDefault();
});
const pct = (x) => (x > 0 && x < 0.001 ? '<0.1' : (100 * x).toFixed(1)) + '%';
function drawLegend() {
  const d = report.deviation;
  legend.hidden = colorBy === 'group';
  if (colorBy === 'type') {
    const fk = report.freeformKinds;
    const row = (k) => `<span class="sw" style="background:#${typeColor(k).getHexString(THREE.SRGBColorSpace)}"></span><span>${k}</span><span class="num">${report.types[k] ?? fk[k]}</span>`;
    legend.innerHTML = `Each group in its type's colour; number of groups` +
      `<div class="key">${['plane', 'cylinder', 'cone', 'sphere', 'torus'].map(row).join('')}</div>` +
      `<div style="margin-top:6px">Freeform, as B-spline surfaces (revolution not fitted yet)</div>` +
      `<div class="key">${['extrusion', 'revolution', 'ruled', 'patch'].map(row).join('')}</div>`;
  } else if (colorBy === 'super') {
    const members = supers.reduce((n, s) => n + s.members.length, 0);
    legend.innerHTML = supers.length
      ? `${members} groups lie on ${supers.length} shared surfaces: an export would write each surface once. ` +
        `Each in its own colour, grey: on a surface of its own. Select one to see its surface and members.`
      : 'No supergroups: every group has a surface of its own.';
  } else if (colorBy === 'deviation') {
    const stops = HEAT.stops.map((h, i) => `${h} ${(100 * i / (HEAT.stops.length - 1)).toFixed(0)}%`).join(', ');
    const ticks = HEAT.stops.map((_, i) => `<span>1e${HEAT.from + i}</span>`).join('');
    legend.innerHTML = `Distance of each corner from its group's surface, × the diagonal (${fmt(report.diagonal)})` +
      `<div class="ramp" style="background:linear-gradient(90deg, ${stops})"></div><div class="ticks">${ticks}</div>` +
      `<div style="margin-top:6px">Worst <span class="v">${d.worstRel.toExponential(1)}</span> · RMS <span class="v">${d.rmsRel === null ? '–' : d.rmsRel.toExponential(1)}</span> × diagonal · grey: no surface</div>`;
  } else if (colorBy === 'cad') {
    const share = (k) => { let n = 0, all = 0; for (const s of Object.values(reference.status)) for (const c of s) { all++; if (c === k) n++; } return all ? n / all : 0; };
    const row = (k) => `<span class="sw" style="background:${CAD[k][0]}"></span><span>${CAD[k][1]}</span><span class="num">${pct(share(k))}</span>`;
    const faces = reference.faces, missing = faces.filter((f) => !f.whole), mistyped = faces.filter((f) => f.whole && !f.typed);
    const item = (i) => `<div class="pick" data-item="${i}">${esc(cadItems[i].label)}</div>`;
    const section = (title, kind) => {
      const ids = cadItems.map((_, i) => i).filter((i) => cadItems[i].kind === kind);
      return `<div style="margin-top:8px"><b>${title}</b> (${ids.length})${ids.length ? '' : ': none'}</div>` + ids.map(item).join('');
    };
    legend.innerHTML = `Against the original CAD's ${faces.length} faces: ${faces.length - missing.length} found whole (one group covers 90%+), ` +
      `${report.groups.length} groups. Share of the facets` +
      `<div class="key">${['m', 'x', 't', 's', 'e', 'n'].map(row).join('')}</div>` +
      `<div class="nav"><button id="cadPrev" title="Previous (←)">◀ Prev</button><span id="cadPos" class="num"></span>` +
      `<button id="cadNext" title="Next (→)">Next ▶</button><button id="cadZoom" title="Zoom to it (Z)">Zoom to</button><button id="cadAll" title="The whole part (Esc)">Whole part</button></div>` +
      `<div id="cadNow" class="now"></div>` +
      section('Missing faces', 'missing') + (mistyped.length ? section('Wrong type', 'type') : '') + section('Extra groups', 'extra') +
      (cadItems.some((x) => x.kind === 'loose') ? section('On no CAD face', 'loose') : '');
    for (const d of legend.querySelectorAll('.pick')) d.addEventListener('click', () => cadGo(Number(d.dataset.item)));
    document.getElementById('cadPrev').addEventListener('click', () => cadStep(-1));
    document.getElementById('cadNext').addEventListener('click', () => cadStep(1));
    document.getElementById('cadZoom').addEventListener('click', () => cadIndex >= 0 && zoomTo(cadItems[cadIndex].box));
    document.getElementById('cadAll').addEventListener('click', () => { cadIndex = -1; cadHi = null; zoomTo(null); cadMark(); paint(); });
    cadMark();
  } else if (colorBy === 'fit') {
    const row = (k) => `<span class="sw" style="background:${VERDICTS[k][0]}"></span><span>${VERDICTS[k][1]}</span><span class="num">${pct(d[k])}</span>`;
    legend.innerHTML = `Each group by its farthest corner: on its surface up to ${d.onBar.toExponential(0)} × the diagonal, likely wrong past ${d.offBar.toExponential(0)}; share of the area` +
      `<div class="key">${['on', 'maybe', 'off', 'none'].map(row).join('')}</div>`;
  }
}

const esc = (s) => String(s).replace(/[&<>]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;' })[c]);
const fmt = (v) => (Math.abs(v) >= 100 ? v.toFixed(2) : Number(v.toPrecision(4)).toString());
// a surface's parameters as shown: lengths to 0.001 mm, angles to 0.001 degree, directions to 1e-6 (no trailing
// zeros, no -0); the report keeps them in full
const round = (x, step) => { const r = Math.round(x / step) * step; return Object.is(r, -0) || Math.abs(r) < step / 2 ? '0' : Number(r.toFixed(Math.max(0, -Math.floor(Math.log10(step))))).toString(); };
const mm = (x) => round(x, 0.001);
const describe = (g) => {
  const v = (a) => '(' + a.map(mm).join(', ') + ')';
  const dir = (a) => '(' + a.map((x) => round(x, 1e-6)).join(', ') + ')';
  if (!g.surface) {
    const f = g.freeform, d = g.deviation;
    if (!f || !f.surface) return `${f ? f.kind : 'freeform'}: no B-spline fitted yet (a stub)`;
    const e = f.surface;
    if (f.kind === 'ruled') {
      return `Ruled B-spline surface: lines between two curves of ${e.controlPoints.length} control points (degree ${e.degree})` +
        (d && d.verdict !== 'none' ? `\n${VERDICTS[d.verdict][1]}: worst ${d.max.toExponential(1)} (${d.maxRel.toExponential(1)} × diagonal)\nRMS ${d.rms.toExponential(1)} · typed by ${g.typedBy}` : '');
    }
    if (f.kind === 'patch') {
      return `B-spline surface: ${e.controlPoints.length} × ${e.controlPoints[0].length} control points (degree ${e.degree})` +
        (d && d.verdict !== 'none' ? `\n${VERDICTS[d.verdict][1]}: worst ${d.max.toExponential(1)} (${d.maxRel.toExponential(1)} × diagonal)\nRMS ${d.rms.toExponential(1)} · typed by ${g.typedBy}` : '');
    }
    return `B-spline extrusion: a profile of ${e.controlPoints.length} control points (degree ${e.degree})\nswept along ${dir(e.direction)} over ${mm(e.length)}` +
      (d && d.verdict !== 'none' ? `\n${VERDICTS[d.verdict][1]}: worst ${d.max.toExponential(1)} (${d.maxRel.toExponential(1)} × diagonal)\nRMS ${d.rms.toExponential(1)} · typed by ${g.typedBy}` : '');
  }
  const s = g.surface;
  const lines = { plane: () => `normal ${dir(s.normal)}\norigin ${v(s.origin)}`,
    cylinder: () => `radius ${mm(s.radius)}\naxis ${dir(s.axis)} through ${v(s.point)}`,
    cone: () => `half-angle ${round(s.halfAngleDeg, 0.001)}°\napex ${v(s.apex)}, axis ${dir(s.axis)}`,
    sphere: () => `radius ${mm(s.radius)}\ncentre ${v(s.center)}`,
    torus: () => `radii ${mm(s.majorRadius)} / ${mm(s.minorRadius)}\ncentre ${v(s.center)}, axis ${dir(s.axis)}` };
  const d = g.deviation;
  if (!d) return lines[g.type]();
  const sg = superOf.get(g.id);
  return lines[g.type]() + `\n${VERDICTS[d.verdict][1]}: worst ${d.max.toExponential(1)} (${d.maxRel.toExponential(1)} × diagonal)` +
    `\nRMS ${d.rms.toExponential(1)} · p95 ${d.p95.toExponential(1)} · mean ${d.mean.toExponential(1)} · typed by ${g.typedBy}` +
    (sg ? `\nsupergroup ${sg.id}: on one ${sg.type} with ${sg.members.length - 1} other group${sg.members.length > 2 ? 's' : ''}` : '');
};
const groupById = new Map(report.groups.map((g) => [g.id, g]));
const describeSuper = (s) => {
  const tris = s.members.reduce((n, m) => n + groupById.get(m).triangles, 0);
  const types = {};
  for (const m of s.members) { const t = groupById.get(m).type ?? 'freeform'; types[t] = (types[t] ?? 0) + 1; }
  const painted = Object.entries(types).map(([t, n]) => `${n} ${n === 1 ? t : PLURAL[t] ?? t}`).join(', ');
  const names = s.members.map((m) => groupById.get(m).name);
  const surface = describe({ surface: s.surface, type: s.type, deviation: null }).split('\n').slice(0, 2).join('\n');
  return `${surface}\nevery member within ${s.maxDeviation.toExponential(1)} (${(s.maxDeviation / report.diagonal).toExponential(1)} × diagonal)` +
    `\n${tris.toLocaleString()} triangles; painted as ${painted}` +
    `\nmembers: ${names.length > 12 ? names.slice(0, 12).join(', ') + `, … (${names.length})` : names.join(', ')}`;
};

const list = document.getElementById('list');
const t = report.types;
document.getElementById('meta').textContent =
  `${report.triangles.toLocaleString()} triangles · ${report.groups.length} groups · ${t.plane} planes, ${t.cylinder} cylinders, ${t.cone} cones, ${t.sphere} spheres, ${t.torus} tori, ${t.freeform} freeform` +
  (t.freeform ? ` (${report.freeformKinds.extrusion} extrusions, ${report.freeformKinds.patch} patches)` : '') +
  (report.unpainted ? ` · ${report.unpainted} unpainted` : '');
function groupRows() {
  for (const g of report.groups) {
    const li = document.createElement('li');
    li.dataset.group = g.id;
    const c = byGroup.get(g.id)?.userData.groupColor;
    li.innerHTML = `<span class="sw" style="background:#${c ? c.getHexString() : '888'}"></span><span>${g.name}</span><span class="num">${g.triangles}</span><span class="detail"></span>`;
    li.querySelector('.detail').textContent = describe(g);
    li.addEventListener('click', () => select(selected === g.id ? null : g.id));
    list.append(li);
  }
}
function superRows() {
  for (const s of supers) {
    const li = document.createElement('li');
    li.dataset.super = s.id;
    li.innerHTML = `<span class="sw" style="background:#${superColor(s.id).getHexString(THREE.SRGBColorSpace)}"></span><span>${superName(s)}</span><span class="num">${s.members.length}</span><span class="detail"></span>`;
    li.querySelector('.detail').textContent = describeSuper(s);
    li.addEventListener('click', () => select(isSuperSel() && selected.super === s.id ? null : { super: s.id }));
    list.append(li);
  }
}
let listOf = null;
function buildList() {
  const want = colorBy === 'super' ? 'super' : 'group';
  if (listOf === want) return;
  listOf = want;
  list.replaceChildren();
  (want === 'super' ? superRows : groupRows)();
}
buildList();
buildCadItems();
function select(id) {
  selected = id;
  // a group picked on the part or in the list leaves the CAD object being looked at
  if (id !== null) { cadHi = null; cadIndex = -1; cadMark(); }
  for (const li of list.children) {
    li.classList.toggle('on', isSuperSel() ? Number(li.dataset.super) === selected.super : li.dataset.group !== undefined && Number(li.dataset.group) === id);
  }
  list.querySelector('li.on')?.scrollIntoView({ block: 'nearest' });
  paint();
}
for (const b of document.querySelectorAll('.seg button')) {
  b.addEventListener('click', () => {
    const was = colorBy;
    colorBy = b.dataset.by;
    for (const o of document.querySelectorAll('.seg button')) o.setAttribute('aria-pressed', String(o === b));
    drawLegend();
    buildList();
    // a group selection becomes its supergroup's in the supergroup view, and back
    if ((was === 'super') !== (colorBy === 'super')) {
      if (colorBy === 'super') select(selected !== null && superOf.has(selected) ? { super: superOf.get(selected).id } : null);
      else select(isSuperSel() ? supers[selected.super].members[0] : selected);
    }
    paint();
  });
}
const ray = new THREE.Raycaster(), ptr = new THREE.Vector2();
let down = null;
renderer.domElement.addEventListener('pointerdown', (e) => { down = [e.clientX, e.clientY]; });

// Orbit about the point of the part under the cursor (the nearest one the ray meets; a ghosted group only when
// nothing solid is there), or about the view's centre over empty space. OrbitControls keeps pan and zoom; its own
// rotation, always about its target, is off. Camera and target turn together about the pivot, so the target stays
// in front of the camera and the view does not jump.
controls.enableRotate = false;
const pivotMark = new THREE.Mesh(new THREE.SphereGeometry(1, 16, 12),
  new THREE.MeshBasicMaterial({ color: 0xffc685, depthTest: false, transparent: true, opacity: 0.85 }));
pivotMark.renderOrder = 999;
pivotMark.visible = false;
scene.add(pivotMark);
const UP = new THREE.Vector3(0, 0, 1);
let orbit = null;
function pickPoint(e) {
  const r = renderer.domElement.getBoundingClientRect();
  ptr.set(((e.clientX - r.left) / r.width) * 2 - 1, -((e.clientY - r.top) / r.height) * 2 + 1);
  ray.setFromCamera(ptr, camera);
  const hits = ray.intersectObject(root, true).filter((h) => h.object.isMesh);
  return (hits.find((h) => !h.object.material.transparent) ?? hits[0])?.point;
}
renderer.domElement.addEventListener('pointerdown', (e) => {
  if (e.button !== 0 || e.ctrlKey || e.metaKey || e.shiftKey) return;
  const pivot = pickPoint(e) ?? controls.target.clone();
  orbit = { x: e.clientX, y: e.clientY, pivot };
  pivotMark.position.copy(pivot);
  pivotMark.scale.setScalar(camera.position.distanceTo(pivot) * 0.006);
  renderer.domElement.setPointerCapture(e.pointerId);
});
renderer.domElement.addEventListener('pointermove', (e) => {
  if (!orbit) return;
  const h = renderer.domElement.clientHeight || 1;
  const yaw = -2 * Math.PI * (e.clientX - orbit.x) / h, pitch = -2 * Math.PI * (e.clientY - orbit.y) / h;
  orbit.x = e.clientX; orbit.y = e.clientY;
  if (Math.abs(e.clientX - down[0]) + Math.abs(e.clientY - down[1]) > 4) pivotMark.visible = true;
  const right = new THREE.Vector3().setFromMatrixColumn(camera.matrixWorld, 0);
  const q = new THREE.Quaternion().setFromAxisAngle(UP, yaw);
  // no pitch past straight up or down: lookAt would flip the view there
  const pitched = new THREE.Quaternion().setFromAxisAngle(right, pitch);
  const fwd = controls.target.clone().sub(camera.position).applyQuaternion(pitched).normalize();
  if (Math.abs(fwd.dot(UP)) < 0.995) q.multiply(pitched);
  for (const p of [camera.position, controls.target]) p.sub(orbit.pivot).applyQuaternion(q).add(orbit.pivot);
  camera.lookAt(controls.target);
});
const endOrbit = () => { orbit = null; pivotMark.visible = false; };
renderer.domElement.addEventListener('pointerup', endOrbit);
renderer.domElement.addEventListener('pointercancel', endOrbit);
renderer.domElement.addEventListener('pointerup', (e) => {
  if (!down || Math.hypot(e.clientX - down[0], e.clientY - down[1]) > 4) return;
  const r = renderer.domElement.getBoundingClientRect();
  ptr.set(((e.clientX - r.left) / r.width) * 2 - 1, -((e.clientY - r.top) / r.height) * 2 + 1);
  ray.setFromCamera(ptr, camera);
  const hit = ray.intersectObject(root, true).find((h) => h.object.isMesh);
  const id = hit?.object.userData.group;
  if (colorBy === 'super') {
    const sg = id === undefined || id === null ? null : superOf.get(id);
    select(!sg || (isSuperSel() && selected.super === sg.id) ? null : { super: sg.id });
  } else {
    select(id === undefined || id === null || id === selected ? null : id);
  }
});
function resize() {
  const w = view.clientWidth, h = view.clientHeight;
  renderer.setSize(w, h, false);
  camera.aspect = w / Math.max(1, h);
  camera.updateProjectionMatrix();
}
// open in a mode by URL: viewer.html#deviation, #fit, #type, #super, #cad
document.querySelector(`.seg button[data-by="${location.hash.slice(1)}"]`)?.click();
new ResizeObserver(resize).observe(view);
resize();
paint();
renderer.setAnimationLoop(() => { controls.update(); renderer.render(scene, camera); });
</script>
</body>
</html>
"##;
