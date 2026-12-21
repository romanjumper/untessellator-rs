// The Barriers state: border lines drawn by hand on the mesh, with a dashboard of its own beside the Surfaces, B-rep
// and Edit ones. The mesh's creases (its edges folding 30° or more, or of one facet) are found on entering and drawn,
// fixed; the user draws seam lines where two surfaces meet smoothly, which the painter cannot see. Add seam, then two
// clicks: two vertices along the seam, the first to the second giving its direction; from there the line is tracked
// both ways along the curve its edges follow, each end until it reaches a crease, another seam, its own line, or no
// edge (or two alike) continues it (seam.js: the reading and the tracking, no page in it). One seam is active at a
// time (Add seam, its row, or a click on a line with none active; Done or Escape: none): a click on the part adds a
// base point to it, which it then passes through (routed between its points in order, tracked on past the outer
// ones); a right click on its point or its line opens a menu: a stop flag on its first or last point (that end stops
// there), a point added or removed, the line removed. The other seams are drawn quieter, without their points, and
// take no clicks. Nothing goes to the painter yet: the lines are kept while the file stays open (leaving the state, a
// repaint), and `edges()` gives them as mesh edges between facets for the day they do. Taken from app.js as brep.js
// is: `barrierState(deps)` gives the state, app.js calls it where the page changes.
import * as THREE from 'three';

// the help line: arming a new line (its first click, its second), a line chosen, none
const HELP = {
  first: 'Click the seam\'s first vertex (Escape cancels).',
  second: 'Click the second vertex: it gives the direction the line is tracked in.',
  chosen: 'A click on the part adds a base point the active seam passes through; a right click on its point or its line for the menu. Done or Escape: no seam active.',
  none: 'Add seam, then click two vertices along a smooth border. A seam\'s row, or a click on its line, makes it active.',
};
// the end's reason in short, for the list
const SHORT = { crease: 'crease', seam: 'another seam', stop: 'stop point', closed: 'loop', self: 'met itself', none: 'no way on', ambiguous: 'two ways on', guard: 'guard' };
// how near (pixels) the pointer must be to a line or a point to take it
const NEAR_LINE = 6, NEAR_DOT = 9;
// the drawing: creases thin and light, seams pink, the line chosen yellow and wider, each on a dark halo so that it
// reads over any colouring and in both themes
const LOOK = {
  crease: { halo: 3.4, core: 1.6, color: '#f2f2f2' },
  seam: { halo: 6, core: 3.4, color: '#ff3dbb' },
  chosen: { halo: 8, core: 5, color: '#ffe14d' },
  // the seams not active: thinner, on a fainter halo
  quiet: { halo: 4, core: 2.2, color: '#ff8fd6' },
};
const HOVER = 0x2ee6ff, STOP = 0xff3b30, INACTIVE = 0x9a9aa4;

export function barrierState(d) {
  const { $, S, scene, camera, renderer, status, escHtml, lab, facetsGeometry, wideSegments, wideLines, DISC, seam, meetLeave, brep, editOf, partSize } = d;
  const group = new THREE.Group();
  group.visible = false;
  scene.add(group);
  // `on`: the state entered; `M`: the mesh read (seam.readMesh) for `file`; `model`: the lines (each its id and its base
  // points: a mesh vertex `v`, a stop flag `stop`), `next` the next line's id; `res`: the lines as they run
  // (seam.solve); `chosen`: the line chosen (its id, or null); `arm`: Add seam pressed (null: not; { first }: the first
  // vertex once clicked); `undo`/`redo`: the models before and after; `said`: the last thing said; `menu`: the right
  // click's menu open (what it is on)
  const B = { on: false, file: null, M: null, reading: false, readSecs: 0, pick: null, model: { lines: [], next: 1 }, res: [], chosen: null, arm: null,
    creases: true, undo: [], redo: [], said: '', error: false, hover: null, menu: null, drawn: { creases: [], lines: [], hover: [] } };
  window.untessellatorBarriers = B;
  const panel = $('barriersPanel'), menuEl = $('barriersMenu');
  const name = (id) => `Seam ${id}`;
  const lineOf = (id) => B.res.find((r) => r.id === id) ?? null;
  const modelOf = (id) => B.model.lines.find((l) => l.id === id) ?? null;
  const v3 = (v) => new THREE.Vector3(B.M.vx[3 * v], B.M.vx[3 * v + 1], B.M.vx[3 * v + 2]);

  // ── the model ────────────────────────────────────────────────────────────
  const copy = (m) => ({ lines: m.lines.map((l) => ({ id: l.id, points: l.points.map((p) => ({ v: p.v, stop: p.stop })) })), next: m.next });
  function solve() {
    B.res = B.M ? seam.solve(B.M, B.model) : [];
    if (B.chosen !== null && !lineOf(B.chosen)) B.chosen = null;
  }
  // a change: the model before it kept for Undo, the lines solved again, drawn, and `said` said
  function commit(model, said) {
    B.undo.push(copy(B.model));
    B.redo = [];
    B.model = model;
    solve();
    draw();
    say(said(), false);
  }
  function step(from, to) {
    if (!from.length) return;
    to.push(copy(B.model));
    B.model = from.pop();
    solve();
    draw();
    say(from === B.undo ? 'Undone.' : 'Redone.', false);
  }
  // `model` solved aside, line `id` of it: a change that leaves two points unjoined is refused
  const trial = (model, id) => seam.solve(B.M, model).find((x) => x.id === id);

  // what a line is, in words: its edges, its length, why each end stopped, its flags with no effect, its gaps
  function lineText(r) {
    const l = modelOf(r.id), edges = r.edges.filter((e) => e >= 0).length, n = l?.points.length ?? 0;
    const [a, b] = r.ends.map((e) => seam.REASONS[e.reason] ?? e.reason);
    const ends = a === b ? `both ends: ${a}` : `back: ${a}; on: ${b}`;
    const help = r.ends.some((e) => e.reason === 'none' || e.reason === 'ambiguous') ? ' — click where it should go' : '';
    const idle = r.idle.length ? `; the stop on point ${r.idle.map((k) => k + 1).join(', ')} has no effect (a point between two others is no end)` : '';
    const broken = r.broken.length ? `; no way over the edges from point ${r.broken.map((k) => `${k + 1} to ${k + 2}`).join(', ')}` : '';
    const crossing = r.crossing.length ? `; point ${r.crossing.map((k) => k + 2).join(', ')} would make it cross itself: not joined` : '';
    return `${name(r.id)}: ${edges} edges, ${r.length.toFixed(1)} mm, ${n} points; ${ends}${help}${idle}${broken}${crossing}`;
  }

  // ── the operations ───────────────────────────────────────────────────────
  // Add seam pressed: the next two clicks on the part make a line (pressed again, or Escape: cancelled)
  function arm(on) {
    B.arm = on ? { first: null } : null;
    if (on) B.chosen = null;
    closeMenu();
    draw();
    say(on ? HELP.first : 'Add seam cancelled.', false);
  }
  function armClick(v) {
    if (B.arm.first === null) { B.arm.first = v; draw(); say(HELP.second, false); return; }
    if (v === B.arm.first) { say('That is the first vertex: click another one along the seam.', false); return; }
    const first = B.arm.first, m = copy(B.model), id = m.next++;
    m.lines.push({ id, points: [{ v: first, stop: false }, { v, stop: false }] });
    const t = trial(m, id);
    if (t.broken.length || t.crossing.length) { say('No way over the edges from the first vertex to that one without crossing a crease or another seam: click another.', true); return; }
    B.arm = null;
    B.chosen = id;
    commit(m, () => lineText(lineOf(id)));
  }
  // vertex q added to line `id`'s base points (a stop flag on it: `stop`), where it lies along the line as it runs now
  function addPoint(id, q, stop = false) {
    const r = lineOf(id), l = modelOf(id);
    if (!r || !l) return;
    const had = l.points.findIndex((p) => p.v === q);
    if (had >= 0) {
      if (stop && !l.points[had].stop) { flag(id, had); return; }
      say(`That vertex is ${name(id)}'s point ${had + 1} already.`, false);
      return;
    }
    // a vertex of another seam's line: not taken (that seam would change under the active one's edit)
    const other = B.res.find((x) => x.id !== id && x.verts.includes(q));
    if (other) { say(`That vertex is on ${name(other.id)}: a point of ${name(id)} cannot be there. ${name(other.id)}'s row makes it the active seam.`, true); return; }
    const at = seam.placeOf(B.M, r, q), m = copy(B.model), ml = m.lines.find((x) => x.id === id);
    ml.points.splice(at, 0, { v: q, stop });
    const t = trial(m, id);
    if (t.broken.length || t.crossing.length) { say(`Not added: no way over the edges to that vertex from its neighbours along ${name(id)} without crossing a crease, another seam or the line itself.`, true); return; }
    B.chosen = id;
    commit(m, () => `${stop ? 'Stop point' : 'Point'} ${at + 1} of ${ml.points.length} added. ${lineText(lineOf(id))}`);
  }
  // base point k of line `id` removed (fewer than two left: the line goes)
  function removePoint(id, k) {
    const l = modelOf(id);
    if (!l) return;
    if (l.points.length <= 2) { removeLine(id, `${name(id)} removed: a line needs two points.`); return; }
    const m = copy(B.model);
    m.lines.find((x) => x.id === id).points.splice(k, 1);
    const t = trial(m, id);
    if (t.broken.length || t.crossing.length) { say('Not removed: without it there is no way over the edges between its neighbours that crosses no crease, no other seam and not the line itself.', true); return; }
    commit(m, () => `Point ${k + 1} removed. ${lineText(lineOf(id))}`);
  }
  // the stop flag of line `id`'s point k set or taken away
  function flag(id, k) {
    const m = copy(B.model), p = m.lines.find((x) => x.id === id).points[k];
    p.stop = !p.stop;
    commit(m, () => `${p.stop ? 'Stop set on' : 'Stop taken from'} point ${k + 1}. ${lineText(lineOf(id))}`);
  }
  function removeLine(id, said = `${name(id)} removed.`) {
    const m = copy(B.model);
    m.lines = m.lines.filter((x) => x.id !== id);
    if (B.chosen === id) B.chosen = null;
    commit(m, () => said);
  }
  function clearAll() {
    if (!B.model.lines.length) return;
    if (!confirm(`Clear all? ${B.model.lines.length} seam line${B.model.lines.length === 1 ? '' : 's'} and their points go (Undo brings them back).`)) return;
    B.chosen = null;
    commit({ lines: [], next: B.model.next }, () => 'Cleared.');
  }
  // seam `id` made the active one
  function choose(id) {
    B.chosen = id;
    B.arm = null;
    closeMenu();
    draw();
    const r = lineOf(id);
    say(r ? `Active: ${lineText(r)}` : '', false);
  }
  // no seam active (Done, Escape, a click beside the part)
  function done() {
    if (B.chosen === null) return;
    B.chosen = null;
    closeMenu();
    draw();
    say('No seam active.', false);
  }
  function say(text, error) { B.said = text; B.error = error; render(); }

  // ── drawing ──────────────────────────────────────────────────────────────
  function drop3(list) {
    for (const o of list) { group.remove(o); if (o.userData.wide) wideLines.delete(o.userData.wide); o.geometry?.dispose(); o.material?.dispose(); }
    list.length = 0;
  }
  // edges `es` as segments (six numbers an edge)
  function segs(es) {
    const M = B.M, out = new Float32Array(6 * es.length);
    es.forEach((e, i) => { for (let k = 0; k < 3; k++) { out[6 * i + k] = M.vx[3 * M.ea[e] + k]; out[6 * i + 3 + k] = M.vx[3 * M.eb[e] + k]; } });
    return out;
  }
  // a set of lines on a halo, into `list`
  function wide(list, pos, look, order) {
    if (!pos.length) return;
    const halo = wideSegments(pos, new THREE.Color(0x000000), look.halo, order), core = wideSegments(pos, new THREE.Color(look.color), look.core, order + 1);
    group.add(halo, core);
    list.push(halo, core);
  }
  // round dots (`round`) or squares at vertices, on a dark halo, seen through the part
  function dots(list, verts, color, size, round, order) {
    if (!verts.length) return;
    const M = B.M, pos = new Float32Array(3 * verts.length);
    verts.forEach((v, i) => { for (let k = 0; k < 3; k++) pos[3 * i + k] = M.vx[3 * v + k]; });
    const geo = new THREE.BufferGeometry();
    geo.setAttribute('position', new THREE.BufferAttribute(pos, 3));
    for (const [c, s, o] of [[0x000000, size + 4, order], [color, size, order + 1]]) {
      const p = new THREE.Points(o === order ? geo : geo.clone(), new THREE.PointsMaterial({ color: c, size: s, sizeAttenuation: false, depthTest: false, transparent: true, ...(round ? { map: DISC, alphaTest: 0.5 } : {}) }));
      p.renderOrder = o; p.raycast = () => {};
      group.add(p); list.push(p);
    }
  }
  function drawCreases() {
    drop3(B.drawn.creases);
    if (!B.M || !B.creases) return;
    const es = [];
    for (let e = 0; e < B.M.E; e++) if (B.M.crease[e]) es.push(e);
    wide(B.drawn.creases, segs(es), LOOK.crease, 10);
  }
  // the seam lines: the active one strong, with its base points (white dots; a stop point a red square; a stop with no
  // effect grey), the others quieter and without their points; Add seam's first vertex
  function draw() {
    drop3(B.drawn.lines);
    if (!B.M) return;
    const plain = [], chosen = [];
    for (const r of B.res) for (const e of r.edges) if (e >= 0) (r.id === B.chosen ? chosen : plain).push(e);
    wide(B.drawn.lines, segs(plain), B.chosen === null ? LOOK.seam : LOOK.quiet, 12);
    wide(B.drawn.lines, segs(chosen), LOOK.chosen, 14);
    const l = modelOf(B.chosen), r = lineOf(B.chosen);
    if (l && r) {
      const idle = new Set(r.idle);
      dots(B.drawn.lines, l.points.filter((p) => !p.stop).map((p) => p.v), 0xffffff, 10, true, 20);
      dots(B.drawn.lines, l.points.filter((p, k) => p.stop && !idle.has(k)).map((p) => p.v), STOP, 12, false, 24);
      dots(B.drawn.lines, l.points.filter((p, k) => idle.has(k)).map((p) => p.v), INACTIVE, 12, false, 24);
    }
    if (B.arm?.first != null) dots(B.drawn.lines, [B.arm.first], HOVER, 10, true, 30);
    render();
  }
  // under the pointer: the vertex a click would take (arming, or adding a point), the line or the point it would choose
  function drawHover() {
    drop3(B.drawn.hover);
    const h = B.hover;
    if (!h || !B.on || h.vertex === undefined) return;
    dots(B.drawn.hover, [h.vertex], HOVER, 10, true, 32);
  }

  // ── where the pointer is ─────────────────────────────────────────────────
  const ray = new THREE.Raycaster(), ptr = new THREE.Vector2();
  function hitAt(x, y) {
    if (!B.pick) return null;
    const r = renderer.domElement.getBoundingClientRect();
    ptr.set(((x - r.left) / r.width) * 2 - 1, -((y - r.top) / r.height) * 2 + 1);
    ray.setFromCamera(ptr, camera);
    const h = ray.intersectObject(B.pick, false)[0];
    return h && h.faceIndex != null ? { facet: h.faceIndex, point: h.point, dist: h.distance } : null;
  }
  // a vertex on the screen: [x, y] client pixels, null behind the camera
  function screen(v) {
    const p = v3(v).project(camera);
    if (p.z > 1) return null;
    const r = renderer.domElement.getBoundingClientRect();
    return [(p.x + 1) / 2 * r.width + r.left, (1 - p.y) / 2 * r.height + r.top];
  }
  // the active line's base point nearest (x, y) on the screen within NEAR_DOT pixels: { id, index } or null
  function nearPoint(x, y) {
    const l = modelOf(B.chosen);
    if (!l) return null;
    let best = null, near = NEAR_DOT;
    l.points.forEach((p, k) => { const s = screen(p.v); if (!s) return; const dd = Math.hypot(s[0] - x, s[1] - y); if (dd < near) { near = dd; best = { id: l.id, index: k }; } });
    return best;
  }
  // the line nearest (x, y) on the screen within NEAR_LINE pixels, not behind the part there (`hit`): its id and the
  // line's vertex nearest the pointer, or null
  function nearLine(x, y, hit, only = null) {
    let best = null, near = NEAR_LINE;
    // a line farther than the facet hit by a hundredth of the part is behind it
    const cam = camera.position, slack = 0.01 * partSize();
    for (const r of B.res) {
      if (only !== null && r.id !== only) continue;
      for (let i = 1; i < r.verts.length; i++) {
        const a = screen(r.verts[i - 1]), b = screen(r.verts[i]);
        if (!a || !b) continue;
        const dx = b[0] - a[0], dy = b[1] - a[1], l2 = dx * dx + dy * dy;
        const t = l2 > 0 ? Math.max(0, Math.min(1, ((x - a[0]) * dx + (y - a[1]) * dy) / l2)) : 0;
        const dd = Math.hypot(a[0] + t * dx - x, a[1] + t * dy - y);
        if (dd >= near) continue;
        if (hit && v3(r.verts[i - 1]).lerp(v3(r.verts[i]), t).distanceTo(cam) > hit.dist + slack) continue;
        near = dd;
        best = { id: r.id, vertex: t < 0.5 ? r.verts[i - 1] : r.verts[i] };
      }
    }
    return best;
  }
  // what a left click at (x, y) would do: { kind, ... } (null: nothing). With a seam active a click on the part only
  // ever adds a point to it (never makes another seam active: no conflicts); with none, a click on a line activates it
  function intent(x, y) {
    if (!B.M) return null;
    const hit = hitAt(x, y);
    const corner = () => seam.nearestCorner(B.M, hit.facet, hit.point.toArray());
    if (B.arm) return hit ? { kind: 'arm', vertex: corner() } : null;
    if (B.chosen !== null) return hit ? { kind: 'point', id: B.chosen, vertex: corner() } : { kind: 'unchoose' };
    const l = nearLine(x, y, hit);
    return l ? { kind: 'choose', id: l.id } : null;
  }
  // what a right click at (x, y) is on: a base point of the active seam, else a vertex of its line (null: neither)
  function menuTarget(x, y) {
    if (!B.M || B.arm || B.chosen === null) return null;
    const p = nearPoint(x, y);
    if (p) return { kind: 'point', ...p };
    const l = nearLine(x, y, hitAt(x, y), B.chosen);
    return l ? { kind: 'vertex', ...l } : null;
  }
  function act(it) {
    if (!it) { if (!B.arm && B.chosen === null) say(HELP.none, false); return; }
    if (it.kind === 'unchoose') { done(); return; }
    if (it.kind === 'arm') armClick(it.vertex);
    else if (it.kind === 'choose') choose(it.id);
    else if (it.kind === 'point') addPoint(it.id, it.vertex);
  }

  // ── the right click's menu (as the Edit state's region menu) ─────────────
  // a stop flag is offered on the line's first and last points only (each is an end; a point between two others is
  // none), and taken away anywhere; "Add stop here" only on a tracked end's vertex (it becomes the outer point there)
  function openMenu(t, x, y) {
    B.menu = t;
    const l = modelOf(t.id), r = lineOf(t.id);
    if (!l || !r) return;
    if (t.kind === 'point') {
      const p = l.points[t.index], outer = t.index === 0 || t.index === l.points.length - 1;
      const stop = p.stop ? '<button data-m="flag">Remove stop</button>' : outer ? '<button data-m="flag">Stop here</button>' : '<button disabled title="A point between two others is no end of the line: a stop there would do nothing">Stop here</button>';
      menuEl.innerHTML = `<div class="edit-menu-head"><b>${name(t.id)}</b>, point ${t.index + 1} of ${l.points.length}${p.stop ? ' (stop)' : ''}</div>
        ${stop}<button data-m="unpoint">Remove point</button><button data-m="unline">Remove seam</button>`;
    } else {
      const i = r.verts.indexOf(t.vertex), tail = i < r.points[0] || i > r.points[r.points.length - 1];
      menuEl.innerHTML = `<div class="edit-menu-head"><b>${name(t.id)}</b>, a vertex of it</div>
        <button data-m="stop"${tail ? '' : ' disabled title="Between two of its points: a stop there would do nothing (only a tracked end can stop)"'}>Add stop here</button><button data-m="point">Add point here</button><button data-m="unline">Remove seam</button>`;
    }
    const box = menuEl.parentElement.getBoundingClientRect();
    menuEl.hidden = false;
    const w = menuEl.offsetWidth, h = menuEl.offsetHeight;
    menuEl.style.left = `${Math.min(x - box.left, box.width - w - 4)}px`;
    menuEl.style.top = `${Math.min(y - box.top, box.height - h - 4)}px`;
  }
  function closeMenu() { B.menu = null; menuEl.hidden = true; }
  menuEl.addEventListener('click', (e) => {
    const b = e.target.closest('button'), t = B.menu;
    if (!b || !t) return;
    closeMenu();
    const what = b.dataset.m;
    if (what === 'flag') flag(t.id, t.index);
    else if (what === 'unpoint') removePoint(t.id, t.index);
    else if (what === 'unline') removeLine(t.id);
    else if (what === 'stop' || what === 'point') addPoint(t.id, t.vertex, what === 'stop');
  });

  // ── the pointer ──────────────────────────────────────────────────────────
  // only a press and release that moved 4 pixels or less acts: a left drag orbits, a right drag pans, as ever
  let down = null, moved = null, frame = 0;
  const canvas = renderer.domElement;
  canvas.addEventListener('pointerdown', (e) => { if (!B.on) return; down = { x: e.clientX, y: e.clientY, button: e.button }; closeMenu(); });
  canvas.addEventListener('pointerup', (e) => {
    if (!B.on) return;
    const was = down;
    down = null;
    if (!was || was.button !== e.button || Math.hypot(e.clientX - was.x, e.clientY - was.y) > 4 || B.reading) return;
    if (e.button === 0) act(intent(e.clientX, e.clientY));
    else if (e.button === 2) { const t = menuTarget(e.clientX, e.clientY); if (t) openMenu(t, e.clientX, e.clientY); }
    hover(e.clientX, e.clientY);
  });
  // the browser's own menu: none over the part while the state is on
  canvas.addEventListener('contextmenu', (e) => { if (B.on) e.preventDefault(); });
  // the pointer moved: what a click would take shown, once a frame, not while a button is held (orbiting, panning)
  canvas.addEventListener('pointermove', (e) => {
    if (!B.on) return;
    if (e.buttons) { if (B.hover) { B.hover = null; drawHover(); } return; }
    moved = [e.clientX, e.clientY];
    if (!frame) frame = requestAnimationFrame(() => { frame = 0; if (moved) hover(...moved); });
  });
  canvas.addEventListener('pointerleave', () => { moved = null; B.hover = null; drawHover(); });
  function hover(x, y) {
    if (!B.on || B.reading) return;
    B.hover = intent(x, y);
    canvas.style.cursor = B.hover?.kind === 'choose' ? 'pointer' : 'crosshair';
    drawHover();
  }
  addEventListener('keydown', (e) => {
    if (!B.on || e.target.closest?.('input, textarea, select')) return;
    const key = e.key.toLowerCase();
    if ((e.ctrlKey || e.metaKey) && (key === 'z' || key === 'y')) {
      e.preventDefault();
      if (key === 'y' || e.shiftKey) step(B.redo, B.undo); else step(B.undo, B.redo);
    } else if ((e.key === 'Delete' || e.key === 'Backspace') && B.chosen !== null && !B.arm) {
      e.preventDefault();
      removeLine(B.chosen);
    }
  });
  // a press anywhere else closes the menu
  addEventListener('pointerdown', (e) => { if (B.menu && !menuEl.contains(e.target)) closeMenu(); }, true);

  // ── the dashboard ────────────────────────────────────────────────────────
  function render() {
    if (!B.on) { panel.hidden = true; return; }
    panel.hidden = false;
    const M = B.M, c = M?.counts;
    const more = c ? [c.open ? `${c.open} open` : '', c.over ? `${c.over} of more than two facets` : ''].filter(Boolean).join(', ') : '';
    const rows = B.res.map((r) => {
      const l = modelOf(r.id), edges = r.edges.filter((e) => e >= 0).length, n = l?.points.length ?? 0;
      const note = [r.idle.length ? `a stop between two points does nothing (point ${r.idle.map((k) => k + 1).join(', ')})` : '', r.broken.length ? 'a gap: no way between two points' : '', r.crossing.length ? 'a point would make it cross itself: not joined' : ''].filter(Boolean).join('; ');
      const why = r.ends.map((e) => seam.REASONS[e.reason] ?? e.reason);
      return `<div class="barp-line${r.id === B.chosen ? ' chosen' : ''}" data-line="${r.id}" title="${escHtml(lineText(r))}"><span class="chip">${r.id}</span>
        <span class="txt"><span class="n">${r.length.toFixed(1)} mm, ${edges} edges, ${n} points</span><br><span class="ends">${r.ends.map((e, i) => `<span title="${escHtml(why[i])}">${escHtml(SHORT[e.reason] ?? why[i])}</span>`).join(' · ')}</span>${note ? `<br><span class="note">${escHtml(note)}</span>` : ''}</span>
        <button data-remove="${r.id}" title="Remove ${name(r.id)}">×</button></div>`;
    }).join('');
    const lines = B.model.lines.length;
    const help = B.arm ? (B.arm.first === null ? HELP.first : HELP.second) : B.chosen !== null ? HELP.chosen : HELP.none;
    panel.innerHTML = `<div class="dash-title"><b>Barriers</b><span class="count">${B.reading ? '' : `${lines} seam${lines === 1 ? '' : 's'}`}</span><button class="close" data-close title="Leave Barriers (the lines are kept while the file is open)">×</button></div>
      <div class="dash-row"><label title="The mesh's edges folding ${seam.CREASE_DEG}° or more, or with not two facets: the painter sees them; seam lines stop at them"><input type="checkbox" data-creases${B.creases ? ' checked' : ''}> Creases</label><span class="n">${c ? `${c.creases} edges, ${seam.CREASE_DEG}° or more${more ? ` (${more})` : ''}` : B.reading ? 'reading…' : ''}</span></div>
      <div class="dash-row edit-tools"><button data-arm aria-pressed="${!!B.arm}" title="Add seam: click a vertex of the seam, then a second one along it (the direction); the line is tracked both ways from there, and is the active seam. Pressed again or Escape: cancelled"${B.M ? '' : ' disabled'}>Add seam</button><button data-done title="Done: no seam active (Escape too)"${B.chosen === null ? ' disabled' : ''}>Done</button></div>
      <div class="edit-hint">${help}</div>
      <div class="barp-lines">${rows || '<div class="edit-hint">No seam lines yet.</div>'}</div>
      <div class="dash-row"><button data-undo title="Undo (Ctrl+Z)"${B.undo.length ? '' : ' disabled'}>Undo</button><button data-redo title="Redo (Ctrl+Shift+Z)"${B.redo.length ? '' : ' disabled'}>Redo</button><span class="grow"></span><button data-clear title="Remove every seam line (undoable)"${lines ? '' : ' disabled'}>Clear all</button></div>
      <div class="edit-said${B.error ? ' error' : ''}">${escHtml(B.reading ? 'Reading the mesh\'s edges…' : B.said || 'Nothing drawn yet.')}</div>`;
  }
  panel.addEventListener('click', (e) => {
    const b = e.target.closest('button');
    const row = e.target.closest('[data-line]');
    if (b?.disabled) return;
    const v = b?.dataset ?? {};
    if (v.close !== undefined) { leave(); return; }
    if (v.arm !== undefined) { arm(!B.arm); return; }
    if (v.done !== undefined) { done(); return; }
    if (v.undo !== undefined) { step(B.undo, B.redo); return; }
    if (v.redo !== undefined) { step(B.redo, B.undo); return; }
    if (v.clear !== undefined) { clearAll(); return; }
    if (v.remove !== undefined) { removeLine(+v.remove); return; }
    if (row) choose(+row.dataset.line);
  });
  panel.addEventListener('change', (e) => { if (e.target.dataset.creases !== undefined) { B.creases = e.target.checked; drawCreases(); } });

  // ── reading the mesh, once a file ────────────────────────────────────────
  async function read() {
    B.reading = true;
    render();
    // the status strip kept at its height while it says what it does
    const el = $('status');
    el.style.minHeight = `${el.offsetHeight}px`;
    status('Barriers: reading the mesh\'s edges and creases…', 'busy');
    // the strip drawn before the reading holds the page
    await new Promise((r) => requestAnimationFrame(() => setTimeout(r, 0)));
    const file = S.file;
    let geo, M, err = null;
    try {
      geo = facetsGeometry();
      M = seam.readMesh(geo.getAttribute('position').array);
    } catch (e) { err = e; }
    el.style.minHeight = '';
    B.reading = false;
    if (S.file !== file) return false;
    if (err) { status(`Barriers: the mesh could not be read (${err.message ?? err}).`, 'error'); return false; }
    B.M = M; B.file = file; B.readSecs = M.secs;
    B.pick?.geometry.dispose();
    B.pick = new THREE.Mesh(geo);
    const c = M.counts;
    status(`Barriers: ${c.edges} edges, ${c.creases} creases (${seam.CREASE_DEG}° or more), read in ${M.secs.toFixed(2)} s.`);
    return true;
  }

  // ── entering and leaving ─────────────────────────────────────────────────
  function why() {
    return !S.bytes ? 'once a file is open'
      : lab.view ? 'in the painting only (← Back to it)'
      : !(S.preview || S.meshes.length) ? (S.previewError ? 'the file has no preview' : 'once the part is shown')
      : null;
  }
  function button() {
    const b = $('barriers'), w = why();
    b.disabled = w !== null;
    b.title = w === null ? `Barriers: draw seam lines by hand where surfaces meet smoothly; the mesh's creases (${seam.CREASE_DEG}° or more) shown. Not passed to the painter yet` : `Barriers: ${w}`;
    if (B.on && w !== null) leave();
  }
  async function enter() {
    if (B.on || why() !== null) return;
    const edit = editOf();
    if (edit?.on && !(await edit.leave())) return;
    meetLeave();
    if (brep.on) brep.leave();
    B.on = true;
    $('barriers').setAttribute('aria-pressed', 'true');
    group.visible = true;
    canvas.style.cursor = 'crosshair';
    if (B.file !== S.file || !B.M) {
      drop3(B.drawn.creases); drop3(B.drawn.lines);
      if (!(await read())) { if (B.on) leave(); return; }
      if (!B.on) return;
      solve();
    }
    drawCreases();
    draw();
    if (!B.said) say(B.model.lines.length ? 'The lines kept from before.' : HELP.none, false);
    render();
  }
  function leave() {
    if (!B.on) return;
    B.on = false;
    B.arm = null;
    closeMenu();
    B.hover = null; drawHover();
    group.visible = false;
    canvas.style.cursor = '';
    $('barriers').setAttribute('aria-pressed', 'false');
    panel.hidden = true;
  }
  // a new file: the lines, the mesh read and the history go
  function drop() {
    leave();
    drop3(B.drawn.creases); drop3(B.drawn.lines);
    B.pick?.geometry.dispose();
    Object.assign(B, { M: null, file: null, pick: null, model: { lines: [], next: 1 }, res: [], chosen: null, undo: [], redo: [], said: '', error: false });
  }
  // Escape: the menu closed, else Add seam cancelled, else no seam active (true); with none, the page's own (false)
  function escape() {
    if (!B.on) return false;
    if (B.menu) { closeMenu(); return true; }
    if (B.arm) { arm(false); return true; }
    if (B.chosen === null) return false;
    done();
    return true;
  }
  // the barriers as mesh edges, each its facets (the painting's order) and which side of each it is (side k from corner
  // k to corner k + 1): { creases: [...], seams: [{ line, edge, facets, sides }] }. For the painter, later
  function edges() {
    if (!B.M) return { creases: [], seams: [] };
    const creases = [];
    for (let e = 0; e < B.M.E; e++) if (B.M.crease[e]) creases.push(seam.edgeFacets(B.M, e));
    const seams = [];
    for (const r of B.res) for (const e of new Set(r.edges)) if (e >= 0) seams.push({ line: r.id, ...seam.edgeFacets(B.M, e) });
    return { creases, seams };
  }
  B.edges = edges;
  // for the page's walk-throughs: a vertex or a point on the screen and the facet seen there; the model and the lines
  // as a hash; what a click would do
  B.screenOf = (v) => { const s = screen(v); if (!s) return null; const h = hitAt(s[0], s[1]); return [s[0], s[1], h?.facet ?? -1]; };
  B.project = (p) => { const q = new THREE.Vector3(...p).project(camera), r = canvas.getBoundingClientRect(); const x = (q.x + 1) / 2 * r.width + r.left, y = (1 - q.y) / 2 * r.height + r.top; return [x, y, q.z <= 1 ? hitAt(x, y)?.facet ?? -1 : -1]; };
  B.hash = () => { const s = JSON.stringify({ m: B.model, l: B.res.map((r) => [r.verts, r.ends.map((e) => e.reason)]) }); let h = 7; for (let i = 0; i < s.length; i++) h = (Math.imul(h, 31) + s.charCodeAt(i)) | 0; return `${h >>> 0}:${s.length}`; };
  B.intent = intent;
  B.menuTarget = menuTarget;
  // the other states entered from here: this one left first
  for (const id of ['brep', 'edit']) $(id).addEventListener('click', () => { if (B.on) leave(); }, true);
  $('barriers').addEventListener('click', () => (B.on ? leave() : enter()));
  return { button, enter, leave, drop, escape, edges, get on() { return B.on; } };
}
