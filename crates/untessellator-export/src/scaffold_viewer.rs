//! The scaffold painter's viewer (untessellator-core's scaffold.rs): the viewer of report.rs with the quick coarse
//! paint as a view of its own ("Coarse"), and the helper geometry drawn over the part, coloured by certainty (red
//! uncertain, green certain; faint below the clean pass's threshold), with a list of the helpers and the evidence each
//! gathered.

use super::report::{ViewerExtra, esc, num, surface_json, v3, viewer_html_extra};
use std::fmt::Write as _;
use untessellator_core::geom::*;
use untessellator_core::mesh::Mesh;
use untessellator_core::paint::Painted;
use untessellator_core::scaffold::{Helper, Scaffold, Shape};
use untessellator_core::surface::Surface;
use untessellator_core::vote::Vote;

/// Points round a circle.
const CIRCLE_STEPS: usize = 48;

/// A circle as points.
fn circle(center: V3, normal: V3, radius: f64) -> Vec<V3> {
    let u = perp(normal);
    let w = normalize(cross(normal, u));
    (0..CIRCLE_STEPS)
        .map(|i| {
            let a = i as f64 / CIRCLE_STEPS as f64 * std::f64::consts::TAU;
            add(center, add(scale(u, radius * a.cos()), scale(w, radius * a.sin())))
        })
        .collect()
}

/// The range of `f` over the corners of `tris`.
fn extent(mesh: &Mesh, tris: &[usize], f: impl Fn(V3) -> f64) -> (f64, f64) {
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for &t in tris {
        for k in 0..3 {
            let x = f(mesh.corner(t, k));
            lo = lo.min(x);
            hi = hi.max(x);
        }
    }
    (lo, hi)
}

/// A helper drawn as lines (each with whether it closes) and a disk (centre, normal, radius), over its facets.
fn drawing(mesh: &Mesh, h: &Helper) -> (Vec<(Vec<V3>, bool)>, Option<(V3, V3, f64)>) {
    let mut lines = Vec::new();
    let mut disk = None;
    match &h.shape {
        Shape::Surface(s) => match *s {
            Surface::Plane { origin, normal } => {
                let u = perp(normal);
                let w = normalize(cross(normal, u));
                let (u0, u1) = extent(mesh, &h.support, |q| dot(sub(q, origin), u));
                let (w0, w1) = extent(mesh, &h.support, |q| dot(sub(q, origin), w));
                if u0.is_finite() && w0.is_finite() {
                    let at = |a: f64, b: f64| add(origin, add(scale(u, a), scale(w, b)));
                    lines.push((vec![at(u0, w0), at(u1, w0), at(u1, w1), at(u0, w1)], true));
                }
            }
            Surface::Cylinder { axis, point, radius } => {
                let (a, b) = extent(mesh, &h.support, |q| dot(sub(q, point), axis));
                if a.is_finite() {
                    let ends = [add(point, scale(axis, a)), add(point, scale(axis, b))];
                    for c in ends {
                        lines.push((circle(c, axis, radius), true));
                    }
                    let u = perp(axis);
                    let w = normalize(cross(axis, u));
                    for d in [u, w, neg(u), neg(w)] {
                        lines.push((ends.map(|c| add(c, scale(d, radius))).to_vec(), false));
                    }
                }
            }
            Surface::Cone { axis, apex, half_angle } => {
                let (a, b) = extent(mesh, &h.support, |q| dot(sub(q, apex), axis));
                if a.is_finite() {
                    let ends = [a, b].map(|x| (add(apex, scale(axis, x)), (x * half_angle.tan()).abs()));
                    for (c, r) in ends {
                        lines.push((circle(c, axis, r), true));
                    }
                    let u = perp(axis);
                    let w = normalize(cross(axis, u));
                    for d in [u, w, neg(u), neg(w)] {
                        lines.push((ends.map(|(c, r)| add(c, scale(d, r))).to_vec(), false));
                    }
                }
            }
            Surface::Sphere { center, radius } => {
                for n in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]] {
                    lines.push((circle(center, n, radius), true));
                }
            }
            Surface::Torus { axis, center, major, minor } => {
                lines.push((circle(center, axis, major), true));
                let u = perp(axis);
                let w = normalize(cross(axis, u));
                for d in [u, w, neg(u), neg(w)] {
                    lines.push((circle(add(center, scale(d, major)), normalize(cross(axis, d)), minor), true));
                }
            }
        },
        Shape::Axis { point, direction, from, to } => {
            let pad = 0.1 * (to - from).abs().max(1e-3 * mesh.diagonal);
            lines.push((vec![add(*point, scale(*direction, from - pad)), add(*point, scale(*direction, to + pad))], false));
        }
        Shape::Circle { center, normal, radius } => lines.push((circle(*center, *normal, *radius), true)),
        Shape::Joint { center, normal, radius } => {
            lines.push((circle(*center, *normal, *radius), true));
            disk = Some((*center, *normal, *radius));
        }
        Shape::Spine { points, closed, .. } => lines.push((points.clone(), *closed)),
    }
    (lines, disk)
}

/// The scaffold as the viewer reads it: the coarse paint (each final group's facets' coarse groups, in the GLB's
/// order) and the helpers with what to draw.
pub fn scaffold_json(mesh: &Mesh, painted: &Painted, scaffold: &Scaffold) -> String {
    let coarse = &scaffold.coarse;
    let owner = |t: usize| coarse.owner.get(t).copied().unwrap_or(-1);
    let mut by_group: Vec<String> = painted
        .groups
        .iter()
        .map(|g| format!("\"{}\":[{}]", g.id, g.tris.iter().map(|&t| owner(t).to_string()).collect::<Vec<_>>().join(",")))
        .collect();
    let left: Vec<String> = (0..mesh.count).filter(|&t| painted.owner[t] < 0).map(|t| owner(t).to_string()).collect();
    if !left.is_empty() {
        by_group.push(format!("\"unpainted\":[{}]", left.join(",")));
    }
    let fitted: Vec<String> = coarse.groups.iter().map(|g| g.fit.map_or("null".into(), |f| format!("\"{}\"", f.kind().name()))).collect();
    let mut helpers = Vec::with_capacity(scaffold.helpers.len());
    for h in &scaffold.helpers {
        let (lines, disk) = drawing(mesh, h);
        let mut s = String::new();
        let _ = write!(
            s,
            "{{\"id\":{},\"kind\":\"{}\",\"type\":{},\"certainty\":{},\"evidence\":{},\"area\":{},\"support\":{},",
            h.id,
            h.shape.name(),
            h.surface().map_or("null".into(), |s| format!("\"{}\"", s.kind().name())),
            num(h.certainty),
            num(h.evidence),
            num(h.area),
            h.support.len()
        );
        let ids = |v: &[usize]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",");
        let _ = write!(s, "\"groups\":[{}],\"links\":[{}],\"painted\":[{}],", ids(&h.groups), ids(&h.links), ids(&h.painted));
        let _ = write!(s, "\"log\":[{}],", h.log.iter().map(|(why, e)| format!("[\"{}\",{}]", esc(why), num(*e))).collect::<Vec<_>>().join(","));
        let geometry = match &h.shape {
            Shape::Surface(surface) => surface_json(surface),
            Shape::Axis { point, direction, .. } => format!("{{\"point\":{},\"axis\":{}}}", v3(*point), v3(*direction)),
            Shape::Circle { center, normal, radius } | Shape::Joint { center, normal, radius } => {
                format!("{{\"center\":{},\"normal\":{},\"radius\":{}}}", v3(*center), v3(*normal), num(*radius))
            }
            Shape::Spine { points, closed, radius } => format!("{{\"points\":{},\"closed\":{closed},\"radius\":{}}}", points.len(), num(*radius)),
        };
        let _ = write!(s, "\"geometry\":{geometry},");
        let line_json: Vec<String> = lines
            .iter()
            .map(|(pts, closed)| format!("{{\"closed\":{closed},\"points\":[{}]}}", pts.iter().map(|p| v3(*p)).collect::<Vec<_>>().join(",")))
            .collect();
        let _ = write!(s, "\"lines\":[{}],", line_json.join(","));
        let _ = write!(s, "\"disk\":{}}}", disk.map_or("null".into(), |(c, n, r)| format!("[{},{},{}]", v3(c), v3(n), num(r))));
        helpers.push(s);
    }
    format!(
        "{{\"threshold\":{},\"coarse\":{{\"groups\":{},\"fitted\":[{}],\"byGroup\":{{{}}}}},\"helpers\":[{}]}}",
        num(scaffold.threshold),
        coarse.groups.len(),
        fitted.join(","),
        by_group.join(","),
        helpers.join(",")
    )
}

/// The votes (untessellator-core's vote.rs) as a scaffold, to show in this viewer: each vote a surface helper, its
/// evidence and `notes` (one list per vote, say which true face it recalls) its log, the groups of `painted` (the
/// votes' painting, vote::painted) it painted; no coarse paint.
pub fn votes_scaffold(mesh: &Mesh, painted: &Painted, votes: &[Vote], notes: &[Vec<String>]) -> Scaffold {
    let helpers = votes
        .iter()
        .enumerate()
        .map(|(id, v)| {
            let mut log = vec![
                (format!("{} facets: corners beyond its degrees of freedom", v.support.len()), v.evidence),
                (format!("holds them within {:.3e} (its own tolerance)", v.tol), 0.0),
            ];
            log.extend(notes.get(id).into_iter().flatten().map(|n| (n.clone(), 0.0)));
            let groups: Vec<usize> = v
                .support
                .iter()
                .filter_map(|&t| usize::try_from(painted.owner.get(t).copied().unwrap_or(-1)).ok())
                .collect::<std::collections::BTreeSet<usize>>()
                .into_iter()
                .collect();
            Helper {
                id,
                shape: Shape::Surface(v.surface),
                evidence: v.evidence,
                certainty: v.certainty(),
                log,
                groups: Vec::new(),
                support: v.support.clone(),
                area: v.support.iter().map(|&t| mesh.areas[t]).sum(),
                links: Vec::new(),
                painted: groups,
            }
        })
        .collect();
    Scaffold { coarse: Default::default(), helpers, threshold: untessellator_core::scaffold::THRESHOLD }
}

/// The scaffold viewer: report.rs's viewer (with the CAD view when a reference is given) and the scaffold
/// (scaffold_json).
pub fn scaffold_html(title: &str, glb: &[u8], report: &str, reference: Option<&str>, scaffold: &str) -> String {
    let panel = PANEL.replace("__SCAFFOLD__", &scaffold.replace("</", "<\\/"));
    let extra = ViewerExtra {
        buttons: r#"<button data-by="coarse" aria-pressed="false">Coarse</button>"#,
        panel: &panel,
        vertex_views: " || colorBy === 'coarse'",
        attr: "colorBy === 'coarse' ? o.userData.coarse : ",
        legend: LEGEND,
        script: SCRIPT,
    };
    viewer_html_extra(title, glb, report, reference, &extra)
}

const PANEL: &str = r##"      <script type="application/json" id="scaffold">__SCAFFOLD__</script>
      <div class="guidebox" id="scaffoldBox">
        <label class="guide"><input type="checkbox" id="scShow" checked> Helper geometry <span class="num" id="scCount"></span></label>
        <div class="nav" id="scKinds"></div>
        <label class="guide">Certainty at least <input type="range" id="scMin" min="0" max="1" step="0.05" value="0"> <span class="num" id="scMinV">0</span></label>
        <details class="runs"><summary>Helpers, most certain first</summary><div id="scList"></div></details>
        <div class="now" id="scNow"></div>
      </div>
"##;

const LEGEND: &str = r##"  if (colorBy === 'coarse') {
    const n = scaffold.coarse.groups, fitted = scaffold.coarse.fitted.filter((k) => k !== null).length;
    const kinds = {};
    for (const k of scaffold.coarse.fitted) if (k !== null) kinds[k] = (kinds[k] ?? 0) + 1;
    legend.innerHTML = `The quick coarse paint, before the clean pass: ${n} groups, each in its own colour; ${fitted} fitted (` +
      Object.entries(kinds).map(([k, c]) => `${c} ${c === 1 ? k : PLURAL[k] ?? k}`).join(', ') + `), grey: none.`;
    return;
  }
"##;

const SCRIPT: &str = r##"// ── the scaffold (scaffold.rs): the coarse paint as a view, the helpers drawn over the part ──
const scaffold = JSON.parse(document.getElementById('scaffold').textContent);
const coarseColor = (id) => new THREE.Color().setHSL((id * 0.618034 + 0.31) % 1, 0.62, 0.55, THREE.SRGBColorSpace);
root.traverse((o) => {
  if (!o.isMesh) return;
  const ids = scaffold.coarse.byGroup[o.userData.group ?? 'unpainted'];
  if (!ids) return;
  const col = new Float32Array(ids.length * 9);
  for (let t = 0; t < ids.length; t++) {
    const c = ids[t] < 0 || scaffold.coarse.fitted[ids[t]] === null ? NO_SURFACE : coarseColor(ids[t]);
    for (let k = 0; k < 3; k++) { col[t * 9 + k * 3] = c.r; col[t * 9 + k * 3 + 1] = c.g; col[t * 9 + k * 3 + 2] = c.b; }
  }
  o.userData.coarse = new THREE.BufferAttribute(col, 3);
});
// certainty from red (0) to green (1)
const certColor = (c) => new THREE.Color().setHSL(0.33 * Math.max(0, Math.min(1, c)), 0.85, 0.5, THREE.SRGBColorSpace);
const scRoot = new THREE.Group();
scene.add(scRoot);
const noPick = (o) => { o.raycast = () => {}; o.renderOrder = 10; return o; };
const scObjects = scaffold.helpers.map((h) => {
  const g = new THREE.Group();
  const own = certColor(h.certainty);
  const sure = h.certainty >= scaffold.threshold;
  const mat = new THREE.LineBasicMaterial({ color: own, depthTest: false, transparent: true, opacity: sure ? 0.95 : 0.4 });
  for (const l of h.lines) {
    const pts = l.points.map((p) => new THREE.Vector3(...p));
    g.add(noPick(new (l.closed ? THREE.LineLoop : THREE.Line)(new THREE.BufferGeometry().setFromPoints(pts), mat)));
  }
  let diskMat = null;
  if (h.disk) {
    const [c, n, r] = h.disk;
    diskMat = new THREE.MeshBasicMaterial({ color: own, transparent: true, opacity: 0.22, side: THREE.DoubleSide, depthWrite: false, depthTest: false });
    const m = noPick(new THREE.Mesh(new THREE.CircleGeometry(r, 48), diskMat));
    m.position.set(...c);
    m.lookAt(new THREE.Vector3(...c).add(new THREE.Vector3(...n)));
    g.add(m);
  }
  scRoot.add(g);
  return { h, g, mat, diskMat, own, sure };
});
const KINDS = ['surface', 'axis', 'circle', 'joint', 'spine'];
const KIND_NAME = { surface: 'surfaces', axis: 'axes', circle: 'rims', joint: 'joints', spine: 'spines' };
const shownKinds = new Set(['axis', 'circle', 'joint', 'spine']);
// only surfaces (the votes): those shown, and no coarse paint to view
if (!scaffold.helpers.some((h) => h.kind !== 'surface')) shownKinds.add('surface');
if (scaffold.coarse.groups === 0) document.querySelector('button[data-by="coarse"]')?.remove();
let scMin = 0, scPicked = null;
const scFmt = (x) => x === 0 ? '0' : Math.abs(x) < 1e-3 ? x.toExponential(1) : x.toPrecision(3);
const scName = (h) => `${h.type ?? h.kind} ${h.id}`;
function scVisible() {
  for (const o of scObjects) {
    o.g.visible = shownKinds.has(o.h.kind) && o.h.certainty >= scMin && (scPicked === null || scPicked === o.h.id || o.h.links.includes(scPicked) || scObjects[scPicked].h.links.includes(o.h.id));
    const pick = scPicked === o.h.id;
    o.mat.color.copy(pick ? pickColor : o.own);
    o.mat.opacity = pick ? 1 : o.sure ? 0.95 : 0.4;
  }
}
{
  const counts = {};
  for (const h of scaffold.helpers) counts[h.kind] = (counts[h.kind] ?? 0) + 1;
  const sure = scaffold.helpers.filter((h) => h.kind === 'surface' && h.certainty >= scaffold.threshold).length;
  document.getElementById('scCount').textContent = `· ${scaffold.helpers.length}; ${sure} of ${counts.surface ?? 0} surfaces at least ${scaffold.threshold} certain`;
  const kinds = document.getElementById('scKinds');
  kinds.innerHTML = KINDS.map((k) => `<label><input type="checkbox" data-kind="${k}"${shownKinds.has(k) ? ' checked' : ''}> ${KIND_NAME[k]} ${counts[k] ?? 0}</label>`).join(' ');
  for (const c of kinds.querySelectorAll('input')) c.addEventListener('change', () => { c.checked ? shownKinds.add(c.dataset.kind) : shownKinds.delete(c.dataset.kind); scVisible(); });
  document.getElementById('scShow').addEventListener('change', (e) => { scRoot.visible = e.target.checked; });
  const min = document.getElementById('scMin');
  min.addEventListener('input', () => { scMin = Number(min.value); document.getElementById('scMinV').textContent = min.value; scVisible(); });
  const rows = document.getElementById('scList'), now = document.getElementById('scNow');
  const order = scaffold.helpers.map((h) => h.id).sort((a, b) => scaffold.helpers[b].certainty - scaffold.helpers[a].certainty || a - b);
  for (const id of order) {
    const h = scaffold.helpers[id];
    const div = document.createElement('div');
    div.className = 'run';
    div.innerHTML = `<span style="color:#${certColor(h.certainty).getHexString(THREE.SRGBColorSpace)}">●</span> ${esc(scName(h))} · ${h.certainty.toFixed(2)}` +
      (h.kind === 'surface' ? ` · ${h.support} facets` + (h.painted.length ? ` · painted ${h.painted.length} group${h.painted.length === 1 ? '' : 's'}` : ' · painted nothing') : '');
    div.title = h.log.map(([why, e]) => `+${scFmt(e)} ${why}`).join('\n');
    div.addEventListener('click', () => {
      scPicked = scPicked === id ? null : id;
      rows.querySelectorAll('.run').forEach((r) => r.classList.toggle('on', r === div && scPicked === id));
      if (scPicked !== null && !shownKinds.has(h.kind)) { shownKinds.add(h.kind); kinds.querySelector(`input[data-kind="${h.kind}"]`).checked = true; }
      scVisible();
      now.textContent = scPicked === null ? '' : `${scName(h)}: certainty ${h.certainty.toFixed(3)}, evidence ${scFmt(h.evidence)}` +
        (h.links.length ? `; with ${h.links.map((l) => scName(scaffold.helpers[l])).join(', ')}` : '') +
        (h.groups.length ? `; coarse groups ${h.groups.join(', ')}` : '') + '\n' + h.log.map(([why, e]) => `+${scFmt(e)} ${why}`).join('\n');
      now.style.whiteSpace = 'pre-line';
      if (scPicked !== null && h.painted.length) select(h.painted[0]);
    });
    rows.append(div);
  }
  scVisible();
}
"##;
