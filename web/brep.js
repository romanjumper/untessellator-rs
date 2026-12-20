// The B-rep state: what the painted part's solid (the B-rep) is made of and where its making goes wrong, drawn over the
// painting with a dashboard of its own beside the Surfaces one. Three sources, each the module's (web/wasm/src/lib.rs):
// the borders against the surfaces (`faults()`: brep::conflicts_located, no shell built, so an open mesh too), the solid
// as built (`solid()`, the build the STEP button downloads: its edges by curve, its vertices, its faces left as facets),
// and, when the mesh is no solid, where (`solid()` refused: brep::defects_located). Taken from app.js as the debugger
// takes what it needs: `brepState(deps)` gives the state, app.js calls it where the painting changes.
import * as THREE from 'three';

// one colour a class, told apart by colour-blind viewers (Okabe and Ito's palette), each on a black casing so it reads
// over any colouring and either theme: the faults as dots and thick lines, the solid's edges as thin ones (white the
// lines and the vertices, the solid's skeleton), the faces left as facets filled
const C = {
  off: '#d55e00', unmet: '#cc79a7', corner: '#f0e442', pair: '#56b4e9', tangent: '#9a9a9a',
  line: '#ffffff', circle: '#e69f00', bspline: '#009e73', vertex: '#ffffff', demoted: '#d55e00', none: '#8d8d8d',
  open: '#d55e00', crowded: '#cc79a7', sameWay: '#f0e442', stacked: '#56b4e9',
};
const KINDS = ['line', 'circle', 'B-spline'];

export function brepState(d) {
  const { $, S, scene, camera, controls, wideSegments, cloudPoints, DISC, groupOf, borderOf, keptRun, solidBuild, status, escHtml, fmt, showSurfaces, lab, partSize, wideLines } = d;
  const group = new THREE.Group();
  scene.add(group);
  // `on`: the state entered; `k`: the painting kept it was filled for; `faults`, `solid`: the module's answers (null
  // while asked); `rows`: the dashboard's rows, each with its items and drawn objects; `at`: each row's item framed;
  // `said`: the marker clicked
  const B = { on: false, k: null, meshes: null, faults: null, solid: null, rows: [], shown: {}, at: {}, said: null, mark: null, times: {} };
  // the state, for the page's walk-throughs
  window.untessellatorBrep = B;
  // which rows are drawn, by their ids (what is off by default)
  const OFF = new Set(['tangent', 'vertices', 'none']);
  const shownRow = (id) => B.shown[id] ?? !OFF.has(id);
  const panel = $('brepPanel');

  // ── reading the module's records ─────────────────────────────────────────
  const f32 = (dv, o) => dv.getFloat32(o, true), u32 = (dv, o) => dv.getUint32(o, true);
  const v3 = (dv, o) => [f32(dv, o), f32(dv, o + 4), f32(dv, o + 8)];
  const records = (buf, size) => { const dv = new DataView(buf ?? new ArrayBuffer(0)); return { dv, n: Math.floor(dv.byteLength / size) }; };
  const NONE_ID = 0xffffffff;
  const name = (id) => groupOf(id)?.name ?? `group ${id}`;
  const names = (ids) => (ids.length <= 2 ? ids.map(name).join(' and ') : `${ids.slice(0, -1).map(name).join(', ')} and ${name(ids.at(-1))}`);

  function readFaults(out) {
    const vs = records(out.points, 40), cs = records(out.corners, 32), ps = records(out.pairs, 12);
    const vertices = [], corners = [], pairs = [];
    for (let i = 0; i < vs.n; i++) {
      const o = 40 * i;
      vertices.push({ cls: u32(vs.dv, o), groups: [u32(vs.dv, o + 4), u32(vs.dv, o + 8)], at: v3(vs.dv, o + 12), meet: v3(vs.dv, o + 24), by: f32(vs.dv, o + 36) });
    }
    for (let i = 0; i < cs.n; i++) {
      const o = 32 * i, n = u32(cs.dv, o + 12);
      const ids = [0, 1, 2, 3].map((k) => u32(cs.dv, o + 16 + 4 * k)).filter((g) => g !== NONE_ID);
      corners.push({ at: v3(cs.dv, o), count: n, groups: ids });
    }
    for (let i = 0; i < ps.n; i++) {
      const o = 12 * i, flags = u32(ps.dv, o + 8);
      pairs.push({ groups: [u32(ps.dv, o), u32(ps.dv, o + 4)], sameKind: !!(flags & 1), within: !!(flags & 2), facing: !!(flags & 4) });
    }
    return { info: out.info, vertices, corners, pairs };
  }
  function readSolid(out) {
    if (out.error) {
      const ds = records(out.defects, 40), defects = [];
      for (let i = 0; i < ds.n; i++) {
        const o = 40 * i, p = [v3(ds.dv, o + 4), v3(ds.dv, o + 16), v3(ds.dv, o + 28)];
        defects.push({ cls: u32(ds.dv, o), points: Number.isNaN(p[2][0]) ? p.slice(0, 2) : p });
      }
      return { error: out.error, defects };
    }
    const es = records(out.edges, 32), vs = records(out.vertices, 12), fs = records(out.facets, 44), ms = records(out.demotions, 16);
    // each edge's segments, by its kind
    const edges = new Map();
    for (let i = 0; i < es.n; i++) {
      const o = 32 * i, e = u32(es.dv, o + 28);
      if (!edges.has(e)) edges.set(e, { kind: u32(es.dv, o + 24), seg: [] });
      edges.get(e).seg.push(...v3(es.dv, o), ...v3(es.dv, o + 12));
    }
    const vertices = [];
    for (let i = 0; i < vs.n; i++) vertices.push(v3(vs.dv, 12 * i));
    const demotions = [];
    for (let i = 0; i < ms.n; i++) {
      const at = v3(ms.dv, 16 * i);
      demotions.push({ at: Number.isNaN(at[0]) ? null : at, faces: u32(ms.dv, 16 * i + 12), tris: [] });
    }
    const loose = [];
    for (let i = 0; i < fs.n; i++) {
      const o = 44 * i, tri = [v3(fs.dv, o), v3(fs.dv, o + 12), v3(fs.dv, o + 24)];
      if (u32(fs.dv, o + 36) === 0) demotions[u32(fs.dv, o + 40)]?.tris.push(tri);
      else loose.push(tri);
    }
    return { info: out.info, edges: [...edges.entries()].map(([id, e]) => ({ id, ...e })), vertices, demotions, loose };
  }
  // the facets with no surface in patches, the facets of each sharing a corner, the largest first
  function patches(tris) {
    const parent = tris.map((_, i) => i), root = (i) => { while (parent[i] !== i) i = parent[i] = parent[parent[i]]; return i; };
    const first = new Map();
    tris.forEach((t, i) => { for (const p of t) { const k = p.join(); if (first.has(k)) parent[root(i)] = root(first.get(k)); else first.set(k, i); } });
    const of = new Map();
    tris.forEach((t, i) => { const r = root(i); if (!of.has(r)) of.set(r, []); of.get(r).push(t); });
    return [...of.values()].sort((a, b) => b.length - a.length);
  }

  // ── drawing ──────────────────────────────────────────────────────────────
  function clear() {
    group.traverse((o) => { if (o.userData.wide) wideLines.delete(o.userData.wide); o.geometry?.dispose(); if (o.material && o.material.map !== DISC) o.material.dispose?.(); });
    group.clear();
    B.mark = null;
  }
  const colour = (c) => new THREE.Color(c);
  // dots `size` pixels wide on a dark halo, through the part (few, drawn last)
  function dots(points, col, size = 9) {
    const geo = new THREE.BufferGeometry();
    geo.setAttribute('position', new THREE.Float32BufferAttribute(points.flat(), 3));
    const halo = new THREE.Points(geo, new THREE.PointsMaterial({ size: size + 4, sizeAttenuation: false, color: 0x000000, map: DISC, alphaTest: 0.5, depthTest: false, transparent: true }));
    const dot = new THREE.Points(geo, new THREE.PointsMaterial({ size, sizeAttenuation: false, color: colour(col), map: DISC, alphaTest: 0.5, depthTest: false, transparent: true }));
    halo.renderOrder = 30; dot.renderOrder = 31;
    for (const p of [halo, dot]) p.raycast = () => {};
    return [halo, dot];
  }
  // lines through the part, on a dark halo
  function throughLines(seg, col, width) {
    const out = [wideSegments(seg, new THREE.Color(0x000000), width + 3, 26), wideSegments(seg, colour(col), width, 27)];
    for (const l of out) { l.material.depthTest = false; l.material.transparent = true; }
    return out;
  }
  // the solid's edges as the part's outline: in front of the part as drawn, behind it faint. Each drawn pulled toward
  // the eye by a little of its distance, so an edge on a curved face (between its facets' chords) is not hidden by them
  function outline(seg, col) {
    const casing = wideSegments(seg, new THREE.Color(0x000000), 4.5, 20), front = wideSegments(seg, colour(col), 2.2, 21), back = wideSegments(seg, colour(col), 1.5, 19);
    for (const [l, key] of [[casing, 'casing'], [front, 'front']]) {
      l.material.onBeforeCompile = (sh) => { sh.vertexShader = sh.vertexShader.replace('vec4 end = modelViewMatrix * vec4( instanceEnd, 1.0 );', 'vec4 end = modelViewMatrix * vec4( instanceEnd, 1.0 );\n\t\t\tstart.xyz *= 0.998; end.xyz *= 0.998;'); };
      l.material.customProgramCacheKey = () => `brep-edge-${key}`;
    }
    Object.assign(back.material, { depthTest: false, transparent: true, opacity: 0.3 });
    return [back, casing, front];
  }
  // facets filled half transparent over the part's own
  function fill(tris, col, opacity) {
    const geo = new THREE.BufferGeometry();
    geo.setAttribute('position', new THREE.Float32BufferAttribute(tris.flat(2), 3));
    const m = new THREE.Mesh(geo, new THREE.MeshBasicMaterial({ color: colour(col), transparent: true, opacity, side: THREE.DoubleSide, depthWrite: false, polygonOffset: true, polygonOffsetFactor: -2, polygonOffsetUnits: -4 }));
    m.renderOrder = 8; m.raycast = () => {};
    return [m];
  }
  // a ring round the item framed or clicked
  const RING = (() => {
    const c = document.createElement('canvas'); c.width = c.height = 64;
    const g = c.getContext('2d');
    g.lineWidth = 10; g.strokeStyle = '#000'; g.beginPath(); g.arc(32, 32, 25, 0, 2 * Math.PI); g.stroke();
    g.lineWidth = 5; g.strokeStyle = '#fff'; g.beginPath(); g.arc(32, 32, 25, 0, 2 * Math.PI); g.stroke();
    return new THREE.CanvasTexture(c);
  })();
  function markAt(p) {
    if (B.mark) { group.remove(B.mark); B.mark.geometry.dispose(); B.mark.material.dispose(); B.mark = null; }
    if (!p) return;
    const geo = new THREE.BufferGeometry();
    geo.setAttribute('position', new THREE.Float32BufferAttribute(p, 3));
    B.mark = new THREE.Points(geo, new THREE.PointsMaterial({ size: 30, sizeAttenuation: false, map: RING, transparent: true, depthTest: false }));
    B.mark.renderOrder = 40; B.mark.raycast = () => {};
    group.add(B.mark);
  }

  // ── the rows: what each class is, its items (worst first where measured) and how it is drawn ──
  const boxOf = (pts) => new THREE.Box3().setFromPoints(pts.map((p) => new THREE.Vector3(...p)));
  const mid = (pts) => { const b = boxOf(pts); return b.getCenter(new THREE.Vector3()).toArray(); };
  // the point halfway along a polyline's vertices (between the middle two of an even count)
  const halfway = (p) => (p.length % 2 ? p[(p.length - 1) / 2] : p[p.length / 2 - 1].map((x, k) => (x + p[p.length / 2][k]) / 2));
  function rows() {
    const out = [], F = B.faults && !B.faults.error ? B.faults : null, Z = B.solid;
    const row = (section, id, label, col, items, draw, more = {}) => out.push({ section, id, label, col, items, draw, ...more });
    if (F) {
      const i = F.info, of = (cls) => F.vertices.filter((v) => v.cls === cls);
      const vItem = (v, what) => ({ at: v.at, pts: v.cls === 1 ? [v.at, v.meet] : [v.at], groups: v.groups, text: what(v) });
      const off = of(1).sort((a, b) => b.by - a.by).map((v) => vItem(v, (x) => `Vertex off the intersection of ${name(x.groups[0])} and ${name(x.groups[1])} by ${fmt(x.by)} mm`));
      row('borders', 'off', 'off the intersection', C.off, off,
        (items) => [...throughLines(items.flatMap((x) => [...x.pts[0], ...x.pts[1]]), C.off, 2), ...dots(items.map((x) => x.at), C.off)],
        { title: 'Border vertices off a surface where the two surfaces meet within a facet of them: the border runs off their intersection. Each drawn with a line to where the two meet; the farthest first', shape: 'dot' });
      row('borders', 'unmet', 'surfaces do not meet', C.unmet, of(2).map((v) => vItem(v, (x) => `Vertex where the surfaces of ${name(x.groups[0])} and ${name(x.groups[1])} do not meet near it`)),
        (items) => dots(items.map((x) => x.at), C.unmet), { title: 'Border vertices off a surface, the two surfaces meeting nowhere near: the edge there does not close', shape: 'dot' });
      row('borders', 'corners', 'corners not closing', C.corner,
        F.corners.map((k) => ({ at: k.at, pts: [k.at], groups: k.groups, text: `Corner where the surfaces of ${names(k.groups)}${k.count > k.groups.length ? ` and ${k.count - k.groups.length} more` : ''} do not meet near it` })),
        (items) => dots(items.map((x) => x.at), C.corner, 11), { title: 'Corners (three groups or more) whose surfaces meet nowhere near them', shape: 'dot' });
      const pairs = F.pairs.filter((p) => p.facing).map((p) => {
        const chains = borderOf(p.groups[0], p.groups[1]), pts = chains.flat();
        const c = chains[0] ?? [];
        return { at: c[Math.floor(c.length / 2)] ?? (pts.length ? mid(pts) : [0, 0, 0]), pts: pts.length ? pts : [[0, 0, 0]], chains, groups: p.groups,
          text: `One face painted as two: ${name(p.groups[0])} and ${name(p.groups[1])} (one's surface holds the other whole, facing along)` };
      });
      row('borders', 'pairs', 'one face painted as two', C.pair, pairs,
        (items) => { const seg = []; for (const x of items) for (const ch of x.chains) for (let k = 1; k < ch.length; k++) seg.push(...ch[k - 1], ...ch[k]); return seg.length ? throughLines(seg, C.pair, 5) : []; },
        { title: 'Neighbouring groups one of whose surfaces holds the other whole, facing along too (the painter\'s own merge test): their shared border drawn thick', shape: 'line' });
      row('borders', 'tangent', 'near tangent, not judged', C.tangent, of(0).map((v) => vItem(v, (x) => `Vertex where the surfaces of ${name(x.groups[0])} and ${name(x.groups[1])} are near tangent: not judged`)),
        (items) => dots(items.map((x) => x.at), C.tangent, 7), { title: 'Border vertices off a surface where the two surfaces are so near tangent that their intersection is unsure past a facet: not judged', shape: 'dot' });
    }
    if (Z && !Z.error) {
      for (let k = 0; k < 3; k++) {
        const edges = Z.edges.filter((e) => e.kind === k), col = [C.line, C.circle, C.bspline][k];
        const pts = (e) => { const p = []; for (let i = 0; i < e.seg.length; i += 3) p.push(e.seg.slice(i, i + 3)); return p; };
        row('solid', ['lines', 'circles', 'bsplines'][k], `edges as ${['lines', 'circles', 'B-splines'][k]}`, col,
          edges.map((e) => { const p = pts(e); return { at: halfway(p), pts: p, text: `Edge ${e.id + 1} of the solid: a ${KINDS[k]}` }; }),
          () => (edges.length ? outline(edges.flatMap((e) => e.seg), col) : []), { title: `The solid's edges whose curve is a ${KINDS[k]}: bright where the part does not hide them, faint behind it`, shape: 'line' });
      }
      row('solid', 'vertices', 'vertices', C.vertex, Z.vertices.map((p, i) => ({ at: p, pts: [p], text: `Vertex ${i + 1} of the solid` })),
        (items) => { if (!items.length) return []; const c = cloudPoints(); const col = new Float32Array(3 * items.length); const w = colour('#ffffff'); for (let i = 0; i < items.length; i++) w.toArray(col, 3 * i); c.set(new Float32Array(items.flatMap((x) => x.at)), col); for (const o of c.objects) { o.visible = true; o.userData.clouds = false; } return c.objects; },
        { title: 'The solid\'s vertices, where its edges end (hidden behind the part)', shape: 'dot' });
      const dem = Z.demotions.map((m) => ({ ...m, n: m.tris.length })).sort((a, b) => b.n - a.n);
      row('solid', 'demoted', 'faces demoted to facets', C.demoted,
        dem.map((m) => ({ at: m.at ?? mid(m.tris.flat()), pts: m.tris.flat(), text: `A face on a surface left as ${m.n} facets: the surfaces of the faces round it do not meet near the mesh${m.at ? ' here' : ''}` })),
        (items) => (dem.length ? [...fill(dem.flatMap((m) => m.tris), C.demoted, 0.5), ...dots(items.map((x) => x.at), C.demoted)] : []),
        { title: 'Faces on a surface in the painting that the solid leaves as facets, because the surfaces round them do not meet near the mesh: a fault. The dot is where they missed; the largest first', shape: 'fill' });
      const loose = patches(Z.loose);
      row('solid', 'none', 'facets with no surface', C.none,
        loose.map((p) => ({ at: mid(p.flat()), pts: p.flat(), text: `${p.length} facets with no trusted surface, each a planar face of the solid` })),
        () => (Z.loose.length ? fill(Z.loose, C.none, 0.55) : []), { title: 'Facets on no trusted surface (freeform, unpainted or likely wrong), each a planar face of the solid: stepped through by patch, the largest first', count: Z.loose.length, shape: 'fill' });
    }
    if (Z?.error && Z.defects.length) {
      const cls = [['open', 'open edges (one facet)', C.open], ['crowded', 'edges of more than two facets', C.crowded], ['sameWay', 'edges two facets run the same way', C.sameWay], ['stacked', 'facets lying on another', C.stacked]];
      cls.forEach(([id, label, col], k) => {
        const items = Z.defects.filter((x) => (k === 3 ? x.cls >= 3 : x.cls === k)).map((x) => ({ at: mid(x.points), pts: x.points, text: k === 3 ? `A facet lying on another${x.cls === 4 ? ', the same way round' : ''}` : `An edge ${label.replace(/^edges /, '').replace(/^open edges \(one facet\)/, 'of one facet only')}`.replace('An edge of one facet only', 'An open edge: one facet only') }));
        row('mesh', id, label, col, items, (its) => {
          if (!its.length) return [];
          const seg = [];
          for (const x of its) { const p = x.pts; for (let i = 0; i < p.length; i++) if (p.length > 2 || i === 0) seg.push(...p[i], ...p[(i + 1) % p.length]); }
          return [...throughLines(seg, col, 3), ...dots(its.map((x) => x.at), col, 8)];
        }, { title: `Where the mesh is no solid: ${label}`, shape: k === 3 ? 'fill' : 'line' });
      });
    }
    return out;
  }
  function redraw() {
    clear();
    B.rows = rows();
    for (const r of B.rows) {
      r.objects = r.items.length ? r.draw(r.items) : [];
      for (const o of r.objects) { o.visible = shownRow(r.id); group.add(o); }
    }
    const at = B.said ?? B.rows.find((r) => r.id === B.framed?.row)?.items[B.at[B.framed?.row]];
    markAt(at?.at ?? null);
  }

  // ── the dashboard ────────────────────────────────────────────────────────
  // a swatch, outlined (a white one shows on the light theme)
  const sw = (c, shape = '') => `<span class="sw ${shape}" style="background:${c};box-shadow:inset 0 0 0 1px rgba(0,0,0,.45)"></span>`;
  const SECTIONS = { borders: 'Borders against the surfaces', solid: 'The solid', mesh: 'Why the mesh is no solid' };
  // the volumes to compare: the mesh's (as the builder closed it), the solid's (read back from its faces) and the
  // solid's less the mesh's, also in per cent of the mesh's
  function volumes(i) {
    const mesh = i.meshVolume, solid = i.volume, known = Number.isFinite(mesh), both = known && Number.isFinite(solid);
    const mm3 = (x) => `${Math.abs(x) >= 1 ? x.toFixed(3) : fmt(x)} mm³`;
    const signed = (x, said) => `${x > 0 ? '+' : x < 0 ? '−' : ''}${said(Math.abs(x))}`;
    const delta = both ? `${signed(solid - mesh, mm3)}${mesh ? ` (${signed((100 * (solid - mesh)) / mesh, (x) => (x === 0 ? '0' : x.toPrecision(3)))}%)` : ''}` : '–';
    return `<table class="brep-vol">
      <tr title="The volume the mesh encloses (its bodies' less their voids'), its facets as the solid's builder closed them"><td>Mesh volume</td><td>${known ? mm3(mesh) : '–'}</td></tr>
      <tr title="The solid's volume, measured from its faces as read back from the STEP text"><td>B-rep volume</td><td>${Number.isFinite(solid) ? mm3(solid) : 'not measured'}</td></tr>
      <tr title="The B-rep's volume less the mesh's: what the surfaces add to the facets (a round face bulges past its chords) or take from them, also in per cent of the mesh's volume"><td>Delta</td><td>${delta}</td></tr></table>`;
  }
  function render() {
    const k = B.k, F = B.faults, Z = B.solid;
    const head = !k ? '' : k.building && !Z ? 'Building the solid…'
      : Z?.error ? `No solid: ${escHtml(Z.error)}`
      : Z ? `${Z.info.demoted > 0 || Z.info.readBack == null || !Z.info.closed ? '<span class="warn-sign">⚠</span> ' : ''}${escHtml((Z.info.readBack ?? `not read back (${Z.info.readBackError})`).replace(/\s*\n\s*/g, '; '))}`
      : 'Building the solid…';
    let html = `<div class="dash-title"><b>B-rep</b><span class="count"></span><button class="close" data-close title="Leave B-rep">×</button></div><div class="brep-verdict">${head}</div>`;
    const sections = ['borders', 'solid', 'mesh'];
    for (const s of sections) {
      const rs = B.rows.filter((r) => r.section === s);
      const waiting = s === 'borders' ? !F : s === 'solid' ? !Z : false;
      if (!rs.length && !waiting && !(s === 'borders' && F?.error)) continue;
      if (s === 'solid' && Z?.error) continue;
      html += `<div class="dash-head"><b>${SECTIONS[s]}</b></div>`;
      if (s === 'borders' && F?.error) { html += `<div class="error">${escHtml(F.error)}</div>`; continue; }
      if (waiting) { html += '<div>…</div>'; continue; }
      if (s === 'borders') {
        const far = F.info.misplaced ? ` The farthest off the intersection by ${fmt(F.info.misplacedBy)} mm.` : '';
        const held = F.info.heldReach - F.info.heldFacing;
        html += `<div>${F.info.on} of ${F.info.vertices} border vertices lie on both surfaces; ${F.info.cornersUnclosed} of ${F.info.corners} corners do not close.${far}${held ? ` ${held} more ${held === 1 ? 'pair' : 'pairs'} of neighbours held at their corners only (not drawn).` : ''}</div>`;
      }
      if (s === 'solid') {
        const n = (r) => B.rows.find((x) => x.id === r)?.items.length ?? 0;
        html += `<div>${Z.info.bodies} ${Z.info.bodies === 1 ? 'body' : 'bodies'}, ${Z.info.surfaceFaces} faces on surfaces and ${Z.info.facetFaces} facets, ${Z.info.edges} edges.${Z.info.demoted ? ` ${Z.info.demoted} ${Z.info.demoted === 1 ? 'face' : 'faces'} demoted to ${Z.info.demotedFacets} facets.` : ''}${n('none') ? ` The facets with no surface in ${n('none')} ${n('none') === 1 ? 'patch' : 'patches'}.` : ''}</div>`;
        html += volumes(Z.info);
      }
      for (const r of rs) {
        const n = r.items.length, i = Math.min(B.at[r.id] ?? 0, Math.max(0, n - 1));
        const shown = r.count ?? n;
        const step = n ? `<span class="brep-step"><button data-prev="${r.id}" title="The one before (frame it)">‹</button><button data-go="${r.id}" title="Frame it">${i + 1} of ${n}</button><button data-next="${r.id}" title="The next (frame it)">›</button></span>` : '';
        html += `<div class="dash-row brep-row${n ? '' : ' zero'}" title="${escHtml(r.title ?? '')}"><input type="checkbox" data-show="${r.id}"${shownRow(r.id) ? ' checked' : ''}>${sw(r.col, r.shape)}<span>${escHtml(r.label)}</span><span class="n">${shown}</span>${step}</div>`;
      }
    }
    if (B.said) {
      const g = B.said.groups?.filter((id) => id !== NONE_ID) ?? [];
      html += `<div class="brep-said">${escHtml(B.said.text)}${g.length ? `<div class="dash-row"><button data-surfaces title="Choose these groups in Surfaces and turn Surfaces on: their whole surfaces drawn, and the curves they meet in">Show their surfaces</button></div>` : ''}</div>`;
    }
    const t = [B.times.faults != null ? `borders judged in ${B.times.faults.toFixed(2)} s` : '', B.times.solid != null ? `solid built in ${B.times.solid.toFixed(2)} s` : ''].filter(Boolean).join(', ');
    if (t) html += `<div class="brep-times">${t}</div>`;
    panel.innerHTML = html;
  }
  panel.addEventListener('change', (e) => {
    const id = e.target.dataset?.show;
    if (!id) return;
    B.shown[id] = e.target.checked;
    for (const o of B.rows.find((r) => r.id === id)?.objects ?? []) o.visible = e.target.checked;
  });
  panel.addEventListener('click', (e) => {
    const b = e.target.closest('button');
    if (!b) return;
    const d = b.dataset;
    if (d.close !== undefined) { leave(); return; }
    if (d.surfaces !== undefined && B.said?.groups) { showSurfaces(B.said.groups.filter((id) => id !== NONE_ID)); return; }
    const id = d.prev ?? d.next ?? d.go, r = B.rows.find((x) => x.id === id);
    if (!r?.items.length) return;
    const n = r.items.length;
    // the first press of a row not framed yet frames the one it shows
    const moved = B.framed?.row === id;
    B.at[id] = ((B.at[id] ?? 0) + (moved ? (d.prev ? n - 1 : d.next ? 1 : 0) : 0)) % n;
    // stepping shows the row
    if (!shownRow(id)) { B.shown[id] = true; for (const o of r.objects) o.visible = true; }
    const item = r.items[B.at[id]];
    B.framed = { row: id };
    B.said = item;
    frameOn(item.pts);
    markAt(item.at);
    render();
  });
  // the camera on `pts`, looking from where it is: the item and some of the part round it in view
  function frameOn(pts) {
    const box = boxOf(pts), c = box.getCenter(new THREE.Vector3());
    const r = Math.max(box.getSize(new THREE.Vector3()).length() / 2, 0.04 * partSize());
    const dir = camera.position.clone().sub(controls.target).normalize();
    const dist = 1.4 * r / Math.sin(THREE.MathUtils.degToRad(camera.fov / 2));
    controls.target.copy(c);
    camera.position.copy(c).addScaledVector(dir, dist);
    camera.near = Math.min(partSize() / 1000, Math.max(partSize() * 1e-8, dist * 0.05));
    camera.updateProjectionMatrix();
    controls.update();
  }

  // ── asking the module ────────────────────────────────────────────────────
  // the status strip kept at its height while the solid is built for the state (its text changes, its lines may not)
  function holdStrip(on) {
    const el = $('status');
    el.style.minHeight = on ? `${el.offsetHeight}px` : '';
  }
  async function ask(k) {
    const t0 = performance.now();
    const faults = await keptRun(k, { kind: 'faults' }).catch((err) => ({ error: String(err?.message ?? err) }));
    if (B.k !== k) return;
    B.faults = faults.error ? { error: faults.error } : readFaults(faults);
    B.times.faults = faults.secs ?? (performance.now() - t0) / 1000;
    B.times.faultsAt = (performance.now() - t0) / 1000;
    redraw(); render();
    // the solid as the STEP button builds it, once for both
    const before = { html: $('status').innerHTML, cls: $('status').className };
    const ours = !k.built && !k.refused && !k.building;
    if (ours) holdStrip(true);
    const out = await solidBuild(k);
    if (ours) holdStrip(false);
    if (B.k !== k) return;
    B.solid = readSolid(out);
    B.times.solid = out.secs ?? null;
    B.times.solidAt = (performance.now() - t0) / 1000;
    // built for the state alone: the painting's own status back (the dashboard says what was built, or why not; the
    // STEP button's tooltip too)
    if (ours) {
      const el = $('status');
      el.className = before.cls; el.innerHTML = before.html;
    }
    redraw(); render();
  }
  // the state as the painting kept allows: filled for it (asked once a painting), shown in the painting's view only
  function sync() {
    // the painting kept once it is the one shown
    const k = S.solid?.shown ? S.solid : null, show = B.on && !!k && !lab.view && !!S.report;
    panel.hidden = !show;
    group.visible = show;
    if (!B.on) return;
    if (k !== B.k) {
      B.k = k; B.faults = null; B.solid = null; B.said = null; B.at = {}; B.framed = null; B.times = {};
      B.meshes = S.meshes;
      clear(); B.rows = [];
      if (k) {
        // the solid the STEP button built already: drawn at once
        if (k.built?.out || k.refused) B.solid = readSolid(k.built?.out ?? { error: k.refused, defects: k.defects });
        ask(k);
      }
      render();
      return;
    }
    // a new painting shown for the same kept one (its meshes): the borders drawn on them again
    if (B.meshes !== S.meshes && S.meshes.length) { B.meshes = S.meshes; redraw(); render(); }
  }
  function enter() {
    if (!S.solid?.shown || lab.view) return;
    B.on = true;
    $('brep').setAttribute('aria-pressed', 'true');
    B.k = null;
    sync();
  }
  function leave() {
    B.on = false;
    $('brep').setAttribute('aria-pressed', 'false');
    B.k = null;
    clear(); B.rows = [];
    sync();
  }
  // the button: as the STEP button's painting allows (`why`: the STEP button's reason there is none, or null)
  function button(why) {
    const b = $('brep');
    b.disabled = why !== null;
    b.title = why === null ? 'B-rep: what the solid is made of and where its making goes wrong, over the part: borders off their surfaces\' intersections, the solid\'s edges and faces left as facets, and where a mesh is no solid' : `B-rep: ${why}`;
    sync();
  }
  // a click on the part: the marker nearest under it (within a few pixels) said in the dashboard; false when none
  function click(e) {
    if (!B.on || panel.hidden) return false;
    const r = d.renderer.domElement.getBoundingClientRect(), v = new THREE.Vector3();
    let best = null, bestD = 10;
    for (const row of B.rows) {
      if (!shownRow(row.id) || row.section === 'solid' && row.id !== 'demoted') continue;
      row.items.forEach((it, i) => {
        v.set(...it.at).project(camera);
        if (v.z > 1) return;
        const dx = (v.x + 1) / 2 * r.width + r.left - e.clientX, dy = (1 - v.y) / 2 * r.height + r.top - e.clientY, dd = Math.hypot(dx, dy);
        if (dd < bestD) { bestD = dd; best = { row: row.id, i, it }; }
      });
    }
    if (!best) return false;
    B.at[best.row] = best.i;
    B.framed = { row: best.row };
    B.said = best.it;
    markAt(best.it.at);
    render();
    return true;
  }
  // where on the screen a row's item framed is (client pixels; null when none): for the page's walk-throughs
  B.screenOf = (id) => {
    const row = B.rows.find((x) => x.id === id), it = row?.items[B.at[id] ?? 0];
    if (!it) return null;
    const r = d.renderer.domElement.getBoundingClientRect(), v = new THREE.Vector3(...it.at).project(camera);
    return [(v.x + 1) / 2 * r.width + r.left, (1 - v.y) / 2 * r.height + r.top];
  };
  $('brep').addEventListener('click', () => (B.on ? leave() : enter()));
  return { group, sync, button, click, enter, leave, get on() { return B.on; } };
}
