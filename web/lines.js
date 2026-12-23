// Lines drawn by hand on the mesh, edge by edge: the Barriers state's seams (barriers.js) and the Edit state's U and V
// curves of a patch (edit.js, its Patch mode) are both made with these tools, and behave alike. A line is a list of
// base edges (mesh edges clicked, each perhaps flagged as a stop), tracked between and past them along the curve its
// edges follow (seam.js: the reading and the tracking). An Add button pressed (`arm`): a click on an edge begins a
// line, more clicks add its base edges, a right click ends it and the next click begins another (with none begun it
// lets the button go). One line is active at a time: a click on the part adds the edge there to its base edges (on
// one of them again: takes it away; its only one: the line goes), a right click on its line opens a menu (a stop flag
// on its first or last base edge, a base edge added or removed, the line removed). The others are drawn quieter and
// take no clicks; with none active a click on a line makes it the active one.
// `lineTools(B, o)` gives the tools over a state `B` ({ M: the mesh read (seam.readMesh), pick: the mesh to pick on
// (its facets M's), model: { lines: [{ id, bases: [{ e, stop }], ...its own }], next }, res: the lines as they run
// (seam.solve), chosen, arm, hover, menu, undo, redo, drawn: { lines: [], hover: [] } }) and the page's parts `o`:
// { THREE, group (where the lines are drawn), camera, renderer, wideSegments, wideLines, DISC, seam, partSize, menuEl,
// on() and busy() (whether clicks are taken), say(text, error), render(), name(id), word ('seam'), add() (the Add
// button's name), look(r, active) (a line's look: { halo, core, color, edge (the halo's colour, black by default) };
// active: the one chosen), crease (said of a click on an edge no line may take), newLine() (a new line's own fields),
// commit(model, said) (a change: by default kept here, the model before it kept for Undo), over (the lines drawn over
// what is half transparent: a patch's surface drawn over the part), menu(l) (more of the right click's menu for line
// `l`, of the model: [{ key, label, title }]) and menuAct(key, id) (one of them clicked on line `id`) }.
export function lineTools(B, o) {
  const { THREE, group, camera, renderer, wideSegments, wideLines, DISC, seam, partSize, menuEl, say, name } = o;
  // the active line's base edges over it: white; one with a stop red; a stop with no effect grey; the edge a click
  // would take
  const LOOK = {
    base: { halo: 9, core: 5, color: '#ffffff' },
    stop: { halo: 9, core: 5, color: '#ff3b30' },
    idle: { halo: 9, core: 5, color: '#9a9aa4' },
    hover: { halo: 7, core: 4, color: '#2ee6ff' },
  };
  const STOP = 0xff3b30, INACTIVE = 0x9a9aa4, NEAR_LINE = 6;
  const lineOf = (id) => B.res.find((r) => r.id === id) ?? null;
  const modelOf = (id) => B.model.lines.find((l) => l.id === id) ?? null;
  const v3 = (v) => new THREE.Vector3(B.M.vx[3 * v], B.M.vx[3 * v + 1], B.M.vx[3 * v + 2]);

  // ── the model ────────────────────────────────────────────────────────────
  const copy = (m) => ({ lines: m.lines.map((l) => ({ ...l, bases: l.bases.map((p) => ({ e: p.e, stop: p.stop })) })), next: m.next });
  function solve() {
    B.res = B.M ? seam.solve(B.M, B.model) : [];
    if (B.chosen !== null && !lineOf(B.chosen)) B.chosen = null;
  }
  // a change: the model before it kept for Undo, the lines solved again, drawn, and `said` said (or the page's own)
  function commit(model, said) {
    if (o.commit) { o.commit(model, said); return; }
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
  // the Add button pressed or let go: lines are drawn one after the other until it is let go
  function arm(on, first) {
    const drawing = B.arm && B.chosen !== null;
    B.arm = on;
    B.chosen = null;
    closeMenu();
    draw();
    say(on ? first : drawing ? `${o.add()} ended; the ${o.word} is kept.` : `${o.add()} ended.`, false);
  }
  // a right click while Add is pressed: the line being drawn is done and the next click begins another; with no line
  // begun, Add is let go
  function next() {
    if (B.chosen === null) { arm(false); return; }
    const id = B.chosen;
    B.chosen = null;
    draw();
    say(`${name(id)} done. Click an edge of the next ${o.word}; a right click again ends ${o.add()}.`, false);
  }
  // an edge no line takes (a crease, the barrier the line stops at)
  const crease = (e) => { if (!B.M.crease[e]) return false; say(o.crease, true); return true; };
  function armClick(e) {
    if (crease(e)) return;
    const m = copy(B.model), id = m.next++;
    m.lines.push({ id, ...(o.newLine?.() ?? {}), bases: [{ e, stop: false }] });
    B.chosen = id;
    commit(m, () => lineText(lineOf(id)));
  }
  // edge e added to line `id`'s base edges (a stop flag on it: `stop`), where it lies along the line as it runs now; a
  // click on one of its base edges again takes that one away (its only one: the line goes)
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
  // line `id`'s own fields (those newLine gives) changed to `fields`
  function change(id, fields, said) {
    const m = copy(B.model), l = m.lines.find((x) => x.id === id);
    if (!l) return;
    Object.assign(l, fields);
    commit(m, said);
  }
  function removeLine(id, said = `${name(id)} removed.`) {
    const m = copy(B.model);
    m.lines = m.lines.filter((x) => x.id !== id);
    if (B.chosen === id) B.chosen = null;
    commit(m, () => said);
  }
  // line `id` made the active one
  function choose(id) {
    B.chosen = id;
    B.arm = false;
    closeMenu();
    draw();
    const r = lineOf(id);
    say(r ? `Active: ${lineText(r)}` : '', false);
  }
  // no line active (Done, Escape, a click beside the part)
  function done() {
    if (B.chosen === null) return;
    B.arm = false;
    B.chosen = null;
    closeMenu();
    draw();
    say(`No ${o.word} active.`, false);
  }

  // ── drawing ──────────────────────────────────────────────────────────────
  function drop3(list) {
    for (const x of list) { group.remove(x); if (x.userData.wide) wideLines.delete(x.userData.wide); x.geometry?.dispose(); x.material?.dispose(); }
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
    const halo = wideSegments(pos, new THREE.Color(look.edge ?? 0x000000), look.halo, order), core = wideSegments(pos, new THREE.Color(look.color), look.core, order + 1);
    // drawn with what is half transparent (after what is not), so by their order after it, not dimmed under it
    if (o.over) halo.material.transparent = core.material.transparent = true;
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
    for (const [c, s, order2] of [[0x000000, size + 4, order], [color, size, order + 1]]) {
      const p = new THREE.Points(order2 === order ? geo : geo.clone(), new THREE.PointsMaterial({ color: c, size: s, sizeAttenuation: false, depthTest: false, transparent: true, ...(round ? { map: DISC, alphaTest: 0.5 } : {}) }));
      p.renderOrder = order2; p.raycast = () => {};
      group.add(p); list.push(p);
    }
  }
  // the lines: the active one strong, with its base edges over it (white; one with a stop red, with a square at its
  // middle so that a short one is seen; a stop with no effect grey), the others quieter and without theirs; lines of
  // one look drawn together
  function draw() {
    drop3(B.drawn.lines);
    if (!B.M) return;
    const by = new Map();
    for (const r of B.res) {
      const active = r.id === B.chosen, look = o.look(r, active), key = `${active}|${look.halo}|${look.core}|${look.color}|${look.edge}`;
      if (!by.has(key)) by.set(key, { look, active, es: [] });
      for (const e of r.edges) if (e >= 0) by.get(key).es.push(e);
    }
    for (const { look, active, es } of by.values()) wide(B.drawn.lines, segs(es), look, active ? 14 : 12);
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
    o.render();
  }
  // under the pointer: the edge a click would take (a new line's, or one more base edge of the active line)
  function drawHover() {
    drop3(B.drawn.hover);
    const h = B.hover;
    if (!h || !o.on() || h.edge === undefined || h.edge < 0) return;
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
  // under the pointer nearest it. With a line active a click on the part only ever adds a base edge to it or takes one
  // of its own away (never makes another line active: no conflicts); with none, a click on a line activates it, or
  // while Add is pressed begins a line
  function intent(x, y) {
    if (!B.M) return null;
    const hit = hitAt(x, y);
    const side = () => seam.nearestSide(B.M, hit.facet, hit.point.toArray());
    if (B.arm && B.chosen === null) return hit ? { kind: 'arm', edge: side() } : null;
    // beside the part: the active line let go, but not while lines are being drawn (a right click ends one)
    if (B.chosen !== null) return hit ? { kind: 'base', id: B.chosen, edge: side() } : B.arm ? null : { kind: 'unchoose' };
    const l = nearLine(x, y, hit);
    return l ? { kind: 'choose', id: l.id } : null;
  }
  // what a right click at (x, y) is on: an edge of the active line, a base edge of it or not (null: neither; while Add
  // is pressed a right click ends the line instead: no menu)
  function menuTarget(x, y) {
    if (!B.M || B.arm || B.chosen === null) return null;
    const l = nearLine(x, y, hitAt(x, y), B.chosen);
    if (!l) return null;
    const index = modelOf(l.id)?.bases.findIndex((p) => p.e === l.edge) ?? -1;
    return index >= 0 ? { kind: 'base', id: l.id, index, edge: l.edge } : { kind: 'edge', ...l };
  }
  function act(it, none) {
    if (!it) { if (!B.arm && B.chosen === null) say(none, false); return; }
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
    const more = (o.menu?.(l) ?? []).map((x) => `<button data-mx="${x.key}" title="${x.title}">${x.label}</button>`).join('');
    if (t.kind === 'base') {
      const p = l.bases[t.index], outer = t.index === 0 || t.index === l.bases.length - 1;
      const stop = p.stop ? '<button data-m="flag">Remove stop</button>' : outer ? '<button data-m="flag">Stop here</button>' : '<button disabled title="A base edge between two others is no end of the line: a stop there would do nothing">Stop here</button>';
      menuEl.innerHTML = `<div class="edit-menu-head"><b>${name(t.id)}</b>, base edge ${t.index + 1} of ${l.bases.length}${p.stop ? ' (stop)' : ''}</div>
        ${stop}<button data-m="unbase">Remove base edge</button>${more}<button data-m="unline">Remove ${o.word}</button>`;
    } else {
      const i = r.edges.indexOf(t.edge), tail = i < r.bases[0] || i > r.bases[r.bases.length - 1];
      menuEl.innerHTML = `<div class="edit-menu-head"><b>${name(t.id)}</b>, an edge of it</div>
        <button data-m="stop"${tail ? '' : ' disabled title="Between two of its base edges: a stop there would do nothing (only a tracked end can stop)"'}>Add stop here</button><button data-m="base">Add base edge here</button>${more}<button data-m="unline">Remove ${o.word}</button>`;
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
    if (b.dataset.mx !== undefined) o.menuAct?.(b.dataset.mx, t.id);
    else if (what === 'flag') flag(t.id, t.index);
    else if (what === 'unbase') removeBase(t.id, t.index);
    else if (what === 'unline') removeLine(t.id);
    else if (what === 'stop' || what === 'base') addBase(t.id, t.edge, what === 'stop');
  });

  // ── the pointer ──────────────────────────────────────────────────────────
  // only a press and release that moved 4 pixels or less acts: a left drag orbits, a right drag pans, as ever.
  // `none`: what a click on nothing says
  function listen(none) {
    let down = null, moved = null, frame = 0;
    const canvas = renderer.domElement;
    canvas.addEventListener('pointerdown', (e) => { if (!o.on()) return; down = { x: e.clientX, y: e.clientY, button: e.button }; closeMenu(); });
    canvas.addEventListener('pointerup', (e) => {
      if (!o.on()) return;
      const was = down;
      down = null;
      if (!was || was.button !== e.button || Math.hypot(e.clientX - was.x, e.clientY - was.y) > 4 || o.busy()) return;
      if (e.button === 0) act(intent(e.clientX, e.clientY), none());
      else if (e.button === 2) { if (B.arm) next(); else { const t = menuTarget(e.clientX, e.clientY); if (t) openMenu(t, e.clientX, e.clientY); } }
      hover(e.clientX, e.clientY);
    });
    // the browser's own menu: none over the part while the lines take clicks
    canvas.addEventListener('contextmenu', (e) => { if (o.on()) e.preventDefault(); });
    // the pointer moved: what a click would take shown, once a frame, not while a button is held (orbiting, panning)
    canvas.addEventListener('pointermove', (e) => {
      if (!o.on()) return;
      if (e.buttons) { if (B.hover) { B.hover = null; drawHover(); } return; }
      moved = [e.clientX, e.clientY];
      if (!frame) frame = requestAnimationFrame(() => { frame = 0; if (moved) hover(...moved); });
    });
    canvas.addEventListener('pointerleave', () => { moved = null; B.hover = null; drawHover(); });
    // a press anywhere else closes the menu
    addEventListener('pointerdown', (e) => { if (B.menu && !menuEl.contains(e.target)) closeMenu(); }, true);
  }
  function hover(x, y) {
    if (!o.on() || o.busy()) return;
    B.hover = intent(x, y);
    renderer.domElement.style.cursor = B.hover?.kind === 'choose' ? 'pointer' : 'crosshair';
    drawHover();
  }

  return { copy, solve, commit, step, lineText, arm, next, armClick, addBase, removeBase, flag, change, removeLine, choose, done, drop3, segs, wide, draw, drawHover, hitAt, screen, nearLine, intent, menuTarget, act, openMenu, closeMenu, listen, hover, lineOf, modelOf };
}

// a patch's tolerance as typed (mm): { tol } (null: left empty, the painting's), or { tol: null, bad: why } when it is
// no positive number (zero, less, or not a number), so the painting's is taken and the page says why
export function tolAsked(text) {
  const t = String(text ?? '').trim();
  if (t === '') return { tol: null };
  const x = Number(t);
  return Number.isFinite(x) && x > 0 ? { tol: x } : { tol: null, bad: `${t} is no positive number` };
}

// ── a patch's curves as the module takes them (edit.js's Patch mode; web/wasm/src/edit.rs, edit_patch_guides) ──
// The facets of region `region` (`owner`: each facet's region) out of the facets' corners `pos` (nine numbers a facet,
// the painting's order): { pos (theirs, as seam.readMesh reads them), of (each one's number in the painting) }. Read
// alone, the patch's border is the mesh's border, so a curve tracked on them stops there as at a crease
export function regionFacets(pos, owner, region) {
  const of = [];
  for (let f = 0; f < owner.length; f++) if (owner[f] === region) of.push(f);
  const out = new Float32Array(9 * of.length);
  of.forEach((f, i) => { for (let q = 0; q < 9; q++) out[9 * i + q] = pos[9 * f + q]; });
  return { pos: out, of: Uint32Array.from(of) };
}
// an edge of `M` (the region's facets read, `of` their numbers in the painting) as the two facets it lies between, in
// the painting's numbers (the smaller first); null for an edge of one facet (the patch's border)
export function edgePair(M, of, seam, e) {
  const f = seam.edgeFacets(M, e).facets;
  if (f.length !== 2) return null;
  const [a, b] = [of[f[0]], of[f[1]]];
  return a < b ? [a, b] : [b, a];
}
// the lines `model` (each { id, way: 'u' or 'v', jump, bases }) as they run (`res`, seam.solve's) on `M`, as the
// module reads them: the curves' count, then each one's way (0 U, 1 V; plus 2 for one marked a curvature break,
// `jump`), its base edges' count and its edges' count, its base edges (each its two facets and its stop flag) and its
// edges in order (each its two facets); an edge of one facet left out
export function curveWords(M, of, seam, model, res) {
  const w = [0];
  for (const l of model.lines) {
    const r = res.find((x) => x.id === l.id);
    if (!r) continue;
    const bases = l.bases.map((p) => [edgePair(M, of, seam, p.e), p.stop]).filter(([q]) => q);
    const edges = r.edges.filter((e) => e >= 0).map((e) => edgePair(M, of, seam, e)).filter(Boolean);
    if (!bases.length) continue;
    w[0]++;
    w.push((l.way === 'v' ? 1 : 0) + (l.jump ? 2 : 0), bases.length, edges.length);
    for (const [[a, b], stop] of bases) w.push(a, b, stop ? 1 : 0);
    for (const [a, b] of edges) w.push(a, b);
  }
  return Uint32Array.from(w);
}
// the lines again from the module's `guides` (each { way, jump, bases: [[a, b, stop]], use, why }, a region's info),
// on `M` (`of` the facets' numbers in the painting): { lines: [{ id, way, jump, bases, use, why }], next } (`use`,
// `why`: what the fit made of it); a base edge no more between two of its facets left out, a curve with none left too
export function curvesModel(M, of, seam, guides) {
  const at = new Map();
  of.forEach((f, i) => at.set(f, i));
  const edgeOf = (a, b) => {
    const fa = at.get(a), fb = at.get(b);
    if (fa === undefined || fb === undefined) return -1;
    for (let k = 0; k < 3; k++) {
      const e = M.fedge[3 * fa + k];
      if (e >= 0 && seam.edgeFacets(M, e).facets.includes(fb)) return e;
    }
    return -1;
  };
  const lines = [];
  for (const g of guides ?? []) {
    const bases = g.bases.map(([a, b, stop]) => ({ e: edgeOf(a, b), stop: !!stop })).filter((p) => p.e >= 0);
    if (bases.length) lines.push({ id: lines.length + 1, way: g.way === 'v' ? 'v' : 'u', jump: !!g.jump, bases, use: g.use ?? null, why: g.why ?? null });
  }
  return { lines, next: lines.length + 1 };
}
