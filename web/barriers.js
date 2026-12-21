// The Barriers state: border lines drawn by hand on the mesh, with a dashboard of its own beside the Surfaces, B-rep
// and Edit ones. The mesh's creases (its edges folding 30° or more, or of one facet) are found on entering and drawn,
// fixed; the user draws seam lines where two surfaces meet smoothly, which the painter cannot see. Add seam, then a
// click on an edge of the mesh (the side of the facet under the pointer nearest it): that edge is the seam's first
// base edge, and the line is tracked from it both ways along the curve its edges follow, each end until it reaches a
// crease, its own line, or no edge (or two alike) continues it; another seam stops nothing, lines cross (seam.js: the
// reading and the tracking, no page in it). Add seam stays pressed: a right click ends the seam being drawn and the
// next click begins another; with none begun it lets Add seam go. One seam is active at a time (the one being drawn,
// a row, or a click on a line with none active; Done or Escape: none): a click on the part adds the edge there to its
// base edges, and the line then runs along that very edge (routed between its base edges in order, tracked on past
// the outer ones); a click on one of its base edges again takes it away (the only one: the seam goes). With Add seam
// not pressed, a right click on a base edge or on another edge of the active seam's line opens a menu: a stop flag on its first or last base edge (that end
// stops with it), a base edge added or removed, the line removed. The other seams are drawn quieter, without their
// base edges, and take no clicks. The lines are kept while the file stays open (leaving the state, a repaint), and
// are barriers to the NG pipeline's walks: `pairs()` gives their edges, each as the two facets it lies between, and
// Paint, the debugger's recording and the Edit state's bucket send them along (app.js, seamPairs; the walks cross none:
// painting::Barriers in the core). `edges()` gives them and the creases with their facets' sides. Taken
// from app.js as brep.js is: `barrierState(deps)` gives the state, app.js calls it where the page changes.
import * as THREE from 'three';

// the help line: Add seam pressed (no seam begun, one being drawn), a line chosen, none
const HELP = {
  first: 'Click an edge of the seam: the line is tracked from it both ways. A right click or Escape ends Add seam.',
  drawing: 'Click more edges the seam must run along; a click on one of them again takes it away. A right click: this seam done, the next click begins another.',
  chosen: 'A click on an edge adds it to the active seam, which then runs along it (on one of its base edges again: takes it away); a right click on its line for the menu. Done or Escape: no seam active.',
  none: 'Add seam, then click an edge on a smooth border. A seam\'s row, or a click on its line, makes it active.',
};
// the end's reason in short, for the list
const SHORT = { crease: 'crease', stop: 'stop edge', closed: 'loop', self: 'met itself', none: 'no way on', ambiguous: 'two ways on', guard: 'guard' };
// how near (pixels) the pointer must be to a line to take it
const NEAR_LINE = 6;
// the drawing: creases thin and light, seams pink, the line chosen yellow and wider, each on a dark halo so that it
// reads over any colouring and in both themes
const LOOK = {
  crease: { halo: 3.4, core: 1.6, color: '#f2f2f2' },
  seam: { halo: 6, core: 3.4, color: '#ff3dbb' },
  chosen: { halo: 8, core: 5, color: '#ffe14d' },
  // the seams not active: thinner, on a fainter halo
  quiet: { halo: 4, core: 2.2, color: '#ff8fd6' },
  // the active seam's base edges over it: white; one with a stop red; a stop with no effect grey
  base: { halo: 9, core: 5, color: '#ffffff' },
  stop: { halo: 9, core: 5, color: '#ff3b30' },
  idle: { halo: 9, core: 5, color: '#9a9aa4' },
  // the edge a click would take
  hover: { halo: 7, core: 4, color: '#2ee6ff' },
};
const STOP = 0xff3b30, INACTIVE = 0x9a9aa4;

export function barrierState(d) {
  const { $, S, scene, camera, renderer, status, escHtml, lab, facetsGeometry, wideSegments, wideLines, DISC, seam, meetLeave, brep, editOf, partSize } = d;
  const group = new THREE.Group();
  group.visible = false;
  scene.add(group);
  // `on`: the state entered; `M`: the mesh read (seam.readMesh) for `file`; `model`: the lines (each its id and its base
  // edges: a mesh edge `e`, a stop flag `stop`), `next` the next line's id; `res`: the lines as they run
  // (seam.solve); `chosen`: the line chosen (its id, or null); `arm`: Add seam pressed (with `chosen`: that seam is
  // being drawn; without: the next click on an edge begins one); `undo`/`redo`: the models before and after; `said`: the last thing said; `menu`: the right click's menu
  // open (what it is on)
  const B = { on: false, file: null, M: null, reading: false, readSecs: 0, pick: null, model: { lines: [], next: 1 }, res: [], chosen: null, arm: false,
    creases: true, undo: [], redo: [], said: '', error: false, hover: null, menu: null, drawn: { creases: [], lines: [], hover: [] } };
  window.untessellatorBarriers = B;
  const panel = $('barriersPanel'), menuEl = $('barriersMenu');
  const name = (id) => `Seam ${id}`;
  const lineOf = (id) => B.res.find((r) => r.id === id) ?? null;
  const modelOf = (id) => B.model.lines.find((l) => l.id === id) ?? null;
  const v3 = (v) => new THREE.Vector3(B.M.vx[3 * v], B.M.vx[3 * v + 1], B.M.vx[3 * v + 2]);

  // ── the model ────────────────────────────────────────────────────────────
  const copy = (m) => ({ lines: m.lines.map((l) => ({ id: l.id, bases: l.bases.map((p) => ({ e: p.e, stop: p.stop })) })), next: m.next });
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
  // `model` solved aside, line `id` of it: a change that leaves two base edges unjoined is refused
  const trial = (model, id) => seam.solve(B.M, model).find((x) => x.id === id);

  // what a line is, in words: its edges, its length, why each end stopped, its flags with no effect, its gaps
  function lineText(r) {
    const l = modelOf(r.id), edges = r.edges.filter((e) => e >= 0).length, n = l?.bases.length ?? 0;
    const [a, b] = r.ends.map((e) => seam.REASONS[e.reason] ?? e.reason);
    const ends = a === b ? `both ends: ${a}` : `back: ${a}; on: ${b}`;
    const help = r.ends.some((e) => e.reason === 'none' || e.reason === 'ambiguous') ? ' — click the edge it should take' : '';
    const idle = r.idle.length ? `; the stop on base edge ${r.idle.map((k) => k + 1).join(', ')} has no effect (one between two others is no end)` : '';
    const broken = r.broken.length ? `; no way over the edges from base edge ${r.broken.map((k) => `${k + 1} to ${k + 2}`).join(', ')}` : '';
    const crossing = r.crossing.length ? `; base edge ${r.crossing.map((k) => k + 2).join(', ')} would make it cross itself: not joined` : '';
    return `${name(r.id)}: ${edges} edges, ${r.length.toFixed(1)} mm, ${n} base edge${n === 1 ? '' : 's'}; ${ends}${help}${idle}${broken}${crossing}`;
  }

  // ── the operations ───────────────────────────────────────────────────────
  // Add seam pressed: seams are drawn one after the other until it is let go (pressed again, Escape, Done, or a right
  // click with no seam begun). A click on an edge begins a seam, more clicks add its base edges, a right click ends
  // it and the next click begins another
  function arm(on) {
    const drawing = B.arm && B.chosen !== null;
    B.arm = on;
    B.chosen = null;
    closeMenu();
    draw();
    say(on ? HELP.first : drawing ? 'Add seam ended; the seam is kept.' : 'Add seam ended.', false);
  }
  // a right click while Add seam is pressed: the seam being drawn is done and the next click begins another; with no
  // seam begun, Add seam is let go
  function next() {
    if (B.chosen === null) { arm(false); return; }
    const id = B.chosen;
    B.chosen = null;
    draw();
    say(`${name(id)} done. Click an edge of the next seam; a right click again ends Add seam.`, false);
  }
  // a crease is a barrier already: no seam on it
  const crease = (e) => { if (!B.M.crease[e]) return false; say('That edge is a crease: the painter sees it already. Click an edge that is not drawn as one.', true); return true; };
  function armClick(e) {
    if (crease(e)) return;
    const m = copy(B.model), id = m.next++;
    m.lines.push({ id, bases: [{ e, stop: false }] });
    B.chosen = id;
    commit(m, () => lineText(lineOf(id)));
  }
  // edge e added to line `id`'s base edges (a stop flag on it: `stop`), where it lies along the line as it runs now; a
  // click on one of its base edges again takes that one away (its only one: the seam goes)
  function addBase(id, e, stop = false) {
    const r = lineOf(id), l = modelOf(id);
    if (!r || !l) return;
    const had = l.bases.findIndex((p) => p.e === e);
    if (had >= 0) {
      if (!stop) removeBase(id, had);
      else if (!l.bases[had].stop) flag(id, had);
      return;
    }
    if (crease(e)) return;
    const at = seam.placeOf(B.M, r, e), m = copy(B.model), ml = m.lines.find((x) => x.id === id);
    ml.bases.splice(at, 0, { e, stop });
    const t = trial(m, id);
    if (t.broken.length || t.crossing.length) { say(`Not added: no way over the edges to that edge from its neighbours along ${name(id)} without crossing a crease or the line itself.`, true); return; }
    B.chosen = id;
    commit(m, () => `${stop ? 'Stop edge' : 'Base edge'} ${at + 1} of ${ml.bases.length} added. ${lineText(lineOf(id))}`);
  }
  // base edge k of line `id` removed (none left: the line goes)
  function removeBase(id, k) {
    const l = modelOf(id);
    if (!l) return;
    if (l.bases.length <= 1) { removeLine(id, `${name(id)} removed: its only base edge taken away.${B.arm ? ' Click an edge to begin another.' : ''}`); return; }
    const m = copy(B.model);
    m.lines.find((x) => x.id === id).bases.splice(k, 1);
    const t = trial(m, id);
    if (t.broken.length || t.crossing.length) { say('Not removed: without it there is no way over the edges between its neighbours that crosses no crease and not the line itself.', true); return; }
    commit(m, () => `Base edge ${k + 1} removed. ${lineText(lineOf(id))}`);
  }
  // the stop flag of line `id`'s base edge k set or taken away
  function flag(id, k) {
    const m = copy(B.model), p = m.lines.find((x) => x.id === id).bases[k];
    p.stop = !p.stop;
    commit(m, () => `${p.stop ? 'Stop set on' : 'Stop taken from'} base edge ${k + 1}. ${lineText(lineOf(id))}`);
  }
  function removeLine(id, said = `${name(id)} removed.`) {
    const m = copy(B.model);
    m.lines = m.lines.filter((x) => x.id !== id);
    if (B.chosen === id) B.chosen = null;
    commit(m, () => said);
  }
  function clearAll() {
    if (!B.model.lines.length) return;
    if (!confirm(`Clear all? ${B.model.lines.length} seam line${B.model.lines.length === 1 ? '' : 's'} and their base edges go (Undo brings them back).`)) return;
    B.chosen = null;
    commit({ lines: [], next: B.model.next }, () => 'Cleared.');
  }
  // seam `id` made the active one
  function choose(id) {
    B.chosen = id;
    B.arm = false;
    closeMenu();
    draw();
    const r = lineOf(id);
    say(r ? `Active: ${lineText(r)}` : '', false);
  }
  // no seam active (Done, Escape, a click beside the part)
  function done() {
    if (B.chosen === null) return;
    B.arm = false;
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
  // round dots (`round`) or squares at the middles of edges `es`, on a dark halo, seen through the part
  function dots(list, es, color, size, round, order) {
    if (!es.length) return;
    const M = B.M, pos = new Float32Array(3 * es.length);
    es.forEach((e, i) => { for (let k = 0; k < 3; k++) pos[3 * i + k] = (M.vx[3 * M.ea[e] + k] + M.vx[3 * M.eb[e] + k]) / 2; });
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
  // the seam lines: the active one strong, with its base edges over it (white; one with a stop red, with a square at
  // its middle so that a short one is seen; a stop with no effect grey), the others quieter and without theirs
  function draw() {
    drop3(B.drawn.lines);
    if (!B.M) return;
    const plain = [], chosen = [];
    for (const r of B.res) for (const e of r.edges) if (e >= 0) (r.id === B.chosen ? chosen : plain).push(e);
    wide(B.drawn.lines, segs(plain), B.chosen === null ? LOOK.seam : LOOK.quiet, 12);
    wide(B.drawn.lines, segs(chosen), LOOK.chosen, 14);
    const l = modelOf(B.chosen), r = lineOf(B.chosen);
    if (l && r) {
      const idle = new Set(r.idle), of = (keep) => l.bases.filter(keep).map((p) => p.e);
      const base = of((p) => !p.stop), stop = of((p, k) => p.stop && !idle.has(k)), off = of((p, k) => idle.has(k));
      wide(B.drawn.lines, segs(base), LOOK.base, 16);
      wide(B.drawn.lines, segs(stop), LOOK.stop, 18);
      wide(B.drawn.lines, segs(off), LOOK.idle, 18);
      dots(B.drawn.lines, base, 0xffffff, 7, true, 20);
      dots(B.drawn.lines, stop, STOP, 11, false, 24);
      dots(B.drawn.lines, off, INACTIVE, 11, false, 24);
    }
    render();
  }
  // under the pointer: the edge a click would take (a new seam's, or one more base edge of the active seam)
  function drawHover() {
    drop3(B.drawn.hover);
    const h = B.hover;
    if (!h || !B.on || h.edge === undefined || h.edge < 0) return;
    wide(B.drawn.hover, segs([h.edge]), LOOK.hover, 32);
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
  // how far (pixels) (x, y) lies from edge a-b on the screen, and where along it (0 at a, 1 at b); null: behind the camera
  function toEdge(x, y, va, vb) {
    const a = screen(va), b = screen(vb);
    if (!a || !b) return null;
    const dx = b[0] - a[0], dy = b[1] - a[1], l2 = dx * dx + dy * dy;
    const t = l2 > 0 ? Math.max(0, Math.min(1, ((x - a[0]) * dx + (y - a[1]) * dy) / l2)) : 0;
    return { d: Math.hypot(a[0] + t * dx - x, a[1] + t * dy - y), t };
  }
  // the line nearest (x, y) on the screen within NEAR_LINE pixels, not behind the part there (`hit`): its id and its
  // edge there, or null
  function nearLine(x, y, hit, only = null) {
    let best = null, near = NEAR_LINE;
    // a line farther than the facet hit by a hundredth of the part is behind it
    const cam = camera.position, slack = 0.01 * partSize();
    for (const r of B.res) {
      if (only !== null && r.id !== only) continue;
      for (let i = 1; i < r.verts.length; i++) {
        if (r.edges[i - 1] < 0) continue;
        const s = toEdge(x, y, r.verts[i - 1], r.verts[i]);
        if (!s || s.d >= near) continue;
        if (hit && v3(r.verts[i - 1]).lerp(v3(r.verts[i]), s.t).distanceTo(cam) > hit.dist + slack) continue;
        near = s.d;
        best = { id: r.id, edge: r.edges[i - 1] };
      }
    }
    return best;
  }
  // what a left click at (x, y) would do: { kind, ... } (null: nothing). The edge it takes is the side of the facet
  // under the pointer nearest it. With a seam active a click on the part only ever adds a base edge to it or takes one
  // of its own away (never makes another seam active: no conflicts); with none, a click on a line activates it, or
  // while Add seam is pressed begins a seam
  function intent(x, y) {
    if (!B.M) return null;
    const hit = hitAt(x, y);
    const side = () => seam.nearestSide(B.M, hit.facet, hit.point.toArray());
    if (B.arm && B.chosen === null) return hit ? { kind: 'arm', edge: side() } : null;
    // beside the part: the active seam let go, but not while seams are being drawn (a right click ends one)
    if (B.chosen !== null) return hit ? { kind: 'base', id: B.chosen, edge: side() } : B.arm ? null : { kind: 'unchoose' };
    const l = nearLine(x, y, hit);
    return l ? { kind: 'choose', id: l.id } : null;
  }
  // what a right click at (x, y) is on: an edge of the active seam's line, a base edge of it or not (null: neither;
  // while Add seam is pressed a right click ends the seam instead: no menu)
  function menuTarget(x, y) {
    if (!B.M || B.arm || B.chosen === null) return null;
    const l = nearLine(x, y, hitAt(x, y), B.chosen);
    if (!l) return null;
    const index = modelOf(l.id)?.bases.findIndex((p) => p.e === l.edge) ?? -1;
    return index >= 0 ? { kind: 'base', id: l.id, index, edge: l.edge } : { kind: 'edge', ...l };
  }
  function act(it) {
    if (!it) { if (!B.arm && B.chosen === null) say(HELP.none, false); return; }
    if (it.kind === 'unchoose') { done(); return; }
    if (it.kind === 'choose') { choose(it.id); return; }
    if (it.edge < 0) return;
    if (it.kind === 'arm') armClick(it.edge);
    else if (it.kind === 'base') addBase(it.id, it.edge);
  }

  // ── the right click's menu (as the Edit state's region menu) ─────────────
  // a stop flag is offered on the line's first and last base edges only (each is an end; one between two others is
  // none), and taken away anywhere; "Add stop here" only on an edge of a tracked end (it becomes the outer base edge)
  function openMenu(t, x, y) {
    B.menu = t;
    const l = modelOf(t.id), r = lineOf(t.id);
    if (!l || !r) return;
    if (t.kind === 'base') {
      const p = l.bases[t.index], outer = t.index === 0 || t.index === l.bases.length - 1;
      const stop = p.stop ? '<button data-m="flag">Remove stop</button>' : outer ? '<button data-m="flag">Stop here</button>' : '<button disabled title="A base edge between two others is no end of the line: a stop there would do nothing">Stop here</button>';
      menuEl.innerHTML = `<div class="edit-menu-head"><b>${name(t.id)}</b>, base edge ${t.index + 1} of ${l.bases.length}${p.stop ? ' (stop)' : ''}</div>
        ${stop}<button data-m="unbase">Remove base edge</button><button data-m="unline">Remove seam</button>`;
    } else {
      const i = r.edges.indexOf(t.edge), tail = i < r.bases[0] || i > r.bases[r.bases.length - 1];
      menuEl.innerHTML = `<div class="edit-menu-head"><b>${name(t.id)}</b>, an edge of it</div>
        <button data-m="stop"${tail ? '' : ' disabled title="Between two of its base edges: a stop there would do nothing (only a tracked end can stop)"'}>Add stop here</button><button data-m="base">Add base edge here</button><button data-m="unline">Remove seam</button>`;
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
    else if (what === 'unbase') removeBase(t.id, t.index);
    else if (what === 'unline') removeLine(t.id);
    else if (what === 'stop' || what === 'base') addBase(t.id, t.edge, what === 'stop');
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
    else if (e.button === 2) { if (B.arm) next(); else { const t = menuTarget(e.clientX, e.clientY); if (t) openMenu(t, e.clientX, e.clientY); } }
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
    } else if ((e.key === 'Delete' || e.key === 'Backspace') && B.chosen !== null) {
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
      const l = modelOf(r.id), edges = r.edges.filter((e) => e >= 0).length, n = l?.bases.length ?? 0;
      const note = [r.idle.length ? `a stop between two base edges does nothing (base edge ${r.idle.map((k) => k + 1).join(', ')})` : '', r.broken.length ? 'a gap: no way between two base edges' : '', r.crossing.length ? 'a base edge would make it cross itself: not joined' : ''].filter(Boolean).join('; ');
      const why = r.ends.map((e) => seam.REASONS[e.reason] ?? e.reason);
      return `<div class="barp-line${r.id === B.chosen ? ' chosen' : ''}" data-line="${r.id}" title="${escHtml(lineText(r))}"><span class="chip">${r.id}</span>
        <span class="txt"><span class="n">${r.length.toFixed(1)} mm, ${edges} edges (${n} base)</span><br><span class="ends">${r.ends.map((e, i) => `<span title="${escHtml(why[i])}">${escHtml(SHORT[e.reason] ?? why[i])}</span>`).join(' · ')}</span>${note ? `<br><span class="note">${escHtml(note)}</span>` : ''}</span>
        <button data-remove="${r.id}" title="Remove ${name(r.id)}">×</button></div>`;
    }).join('');
    const lines = B.model.lines.length;
    const help = B.arm ? (B.chosen === null ? HELP.first : HELP.drawing) : B.chosen !== null ? HELP.chosen : HELP.none;
    panel.innerHTML = `<div class="dash-title"><b>Barriers</b><span class="count">${B.reading ? '' : `${lines} seam${lines === 1 ? '' : 's'}`}</span><button class="close" data-close title="Leave Barriers (the lines are kept while the file is open)">×</button></div>
      <div class="dash-row"><label title="The mesh's edges folding ${seam.CREASE_DEG}° or more, or with not two facets: the painter sees them; seam lines stop at them"><input type="checkbox" data-creases${B.creases ? ' checked' : ''}> Creases</label><span class="n">${c ? `${c.creases} edges, ${seam.CREASE_DEG}° or more${more ? ` (${more})` : ''}` : B.reading ? 'reading…' : ''}</span></div>
      <div class="dash-row edit-tools"><button data-arm aria-pressed="${!!B.arm}" title="Add seam: click an edge of the seam; the line is tracked both ways from it. More clicks add the edges it must run along, a click on one of them again takes it away. A right click: the seam done, the next click begins another; with no seam begun it ends Add seam, as Escape or the button again do"${B.M ? '' : ' disabled'}>Add seam</button><button data-done title="Done: no seam active (Escape too)"${B.chosen === null ? ' disabled' : ''}>Done</button></div>
      <div class="edit-hint">${help}</div>
      <div class="barp-lines">${rows || '<div class="edit-hint">No seam lines yet.</div>'}</div>
      <div class="edit-hint" data-use>${lines ? 'The NG pipeline\'s walks cross no seam: Paint again, or fill with the Edit state\'s bucket, to use them.' : 'Seams are barriers to the NG pipeline: Paint and the Edit state\'s bucket stop at them.'}</div>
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
    b.title = w === null ? `Barriers: draw seam lines by hand where surfaces meet smoothly; the mesh's creases (${seam.CREASE_DEG}° or more) shown. The NG pipeline's walks (Paint, the Edit state's bucket) cross no seam` : `Barriers: ${w}`;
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
    B.arm = false;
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
  // Escape: the menu closed, else Add seam let go (its seam kept), else no seam active (true); with none, the page's
  // own (false)
  function escape() {
    if (!B.on) return false;
    if (B.menu) { closeMenu(); return true; }
    if (B.arm) { arm(false); return true; }
    if (B.chosen === null) return false;
    done();
    return true;
  }
  // the barriers as mesh edges, each its facets (the painting's order) and which side of each it is (side k from corner
  // k to corner k + 1): { creases: [...], seams: [{ line, edge, facets, sides }] } (the painter takes the seams as `pairs` gives them)
  function edges() {
    if (!B.M) return { creases: [], seams: [] };
    const creases = [];
    for (let e = 0; e < B.M.E; e++) if (B.M.crease[e]) creases.push(seam.edgeFacets(B.M, e));
    const seams = [];
    for (const r of B.res) for (const e of new Set(r.edges)) if (e >= 0) seams.push({ line: r.id, ...seam.edgeFacets(B.M, e) });
    return { creases, seams };
  }
  B.edges = edges;
  // the seams' edges as the painter takes them (web/wasm/src/lib.rs, seams): each edge once, as the two facets it lies
  // between (the painting's facet numbers), pair after pair. An edge of one facet (the mesh's border) parts nothing
  // and is left out; one of more than two gives each two of them
  function pairs() {
    if (!B.M || B.file !== S.file) return new Uint32Array(0);
    const out = [], seen = new Set();
    for (const r of B.res) for (const e of r.edges) {
      if (e < 0 || seen.has(e)) continue;
      seen.add(e);
      const f = seam.edgeFacets(B.M, e).facets;
      for (let i = 0; i < f.length; i++) for (let j = i + 1; j < f.length; j++) out.push(f[i], f[j]);
    }
    return Uint32Array.from(out);
  }
  B.pairs = pairs;
  // for the page's walk-throughs: a vertex, an edge's middle or a point on the screen and the facet seen there; the
  // model and the lines as a hash; what a click would do
  B.screenOf = (v) => { const s = screen(v); if (!s) return null; const h = hitAt(s[0], s[1]); return [s[0], s[1], h?.facet ?? -1]; };
  B.screenOfEdge = (e) => B.project([0, 1, 2].map((k) => (B.M.vx[3 * B.M.ea[e] + k] + B.M.vx[3 * B.M.eb[e] + k]) / 2));
  B.project = (p) => { const q = new THREE.Vector3(...p).project(camera), r = canvas.getBoundingClientRect(); const x = (q.x + 1) / 2 * r.width + r.left, y = (1 - q.y) / 2 * r.height + r.top; return [x, y, q.z <= 1 ? hitAt(x, y)?.facet ?? -1 : -1]; };
  B.hash = () => { const s = JSON.stringify({ m: B.model, l: B.res.map((r) => [r.verts, r.ends.map((e) => e.reason)]) }); let h = 7; for (let i = 0; i < s.length; i++) h = (Math.imul(h, 31) + s.charCodeAt(i)) | 0; return `${h >>> 0}:${s.length}`; };
  B.intent = intent;
  B.menuTarget = menuTarget;
  // the other states entered from here: this one left first
  for (const id of ['brep', 'edit']) $(id).addEventListener('click', () => { if (B.on) leave(); }, true);
  $('barriers').addEventListener('click', () => (B.on ? leave() : enter()));
  return { button, enter, leave, drop, escape, edges, pairs, get on() { return B.on; } };
}
