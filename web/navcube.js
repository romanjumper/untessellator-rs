// The navigation cube: a small cube at the bottom left of the preview, turned with the camera so it shows how the part
// lies, and a way to look along the axes. Each face is a 3 x 3 grid: its middle the face, its sides the edges, its
// corners the cube's corners; a cell looks along the sum of its face's normal and those of the faces it touches, so
// the cells of two or three faces that look the same way are one zone (26 of them), lit together under the cursor. A
// click turns the camera to look along its zone, about the point it looks at and from as far (a short, eased turn); a
// drag on the cube orbits about that point as a drag on the view does. Beside it, a button frames the part as a file
// opened. Drawn with CSS 3D transforms over the canvas (no drawing of its own in the scene). Labels for a part with Z
// up: Front looks from -Y, Right from +X, Top from +Z. Taken from app.js as brep.js is: `navCube(deps)` gives it, app
// calls its tick() each frame before drawing and stop() when the user moves the view.
import * as THREE from 'three';

// the cube's edge and its box, in pixels
const EDGE = 80, BOX = 124;
// a turn's length in milliseconds
const TURN_MS = 300;
// a press that moves more than this (pixels, across plus down) is a drag
const DRAG = 4;
// each face: its outward normal `n`, and the world directions of its label's right `u` and down `d` (the label upright
// seen from outside with Z up; Top upright seen from above with Front at the bottom, Bottom with Front at the top)
const FACES = [
  { name: 'Front', n: [0, -1, 0], u: [1, 0, 0], d: [0, 0, -1] },
  { name: 'Right', n: [1, 0, 0], u: [0, 1, 0], d: [0, 0, -1] },
  { name: 'Back', n: [0, 1, 0], u: [-1, 0, 0], d: [0, 0, -1] },
  { name: 'Left', n: [-1, 0, 0], u: [0, -1, 0], d: [0, 0, -1] },
  { name: 'Top', n: [0, 0, 1], u: [1, 0, 0], d: [0, -1, 0] },
  { name: 'Bottom', n: [0, 0, -1], u: [1, 0, 0], d: [0, 1, 0] },
];
// a zone's name: front or back, then right or left, then top or bottom ("Front, right and top")
const WORDS = { 1: ['front', 'back'], 0: ['left', 'right'], 2: ['bottom', 'top'] };
function zoneName(k) {
  const w = [1, 0, 2].filter((a) => k[a]).map((a) => WORDS[a][k[a] > 0 ? 1 : 0]);
  const s = w.length === 3 ? `${w[0]}, ${w[1]} and ${w[2]}` : w.join(' and ');
  return s[0].toUpperCase() + s.slice(1);
}
// world to the page's 3D space (x right, y down, z toward the eye): y turned over
const css = (v) => [v[0], -v[1], v[2]];
const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
// an element's transform: its x along `x`, its y along `y` (world directions), its middle at `at` (world, pixels); its
// z is x cross y in the page's space, so the transform is a rotation (no mirror)
function place(x, y, at) {
  const a = css(x), b = css(y), c = cross(a, b), t = css(at);
  return `matrix3d(${[...a, 0, ...b, 0, ...c, 0, ...t, 1].join(',')})`;
}

export function navCube(d) {
  const { $, camera, controls, renderer, turn, home } = d;
  const viewport = $('viewport');
  const box = document.createElement('div');
  box.className = 'navcube';
  box.style.setProperty('--nc-edge', `${EDGE}px`);
  box.style.setProperty('--nc-box', `${BOX}px`);
  const scene = document.createElement('div');
  scene.className = 'nc-scene';
  const cube = document.createElement('div');
  cube.className = 'nc-cube';
  scene.append(cube);
  // the zones by their key ("1,-1,0"): the direction, the name, the cells
  const zones = new Map();
  const h = EDGE / 2;
  for (const f of FACES) {
    const face = document.createElement('div');
    face.className = 'nc-face';
    face.dataset.face = f.name.toLowerCase();
    face.style.transform = place(f.u, f.d, f.n.map((c) => c * h));
    for (let j = -1; j <= 1; j++) {
      for (let i = -1; i <= 1; i++) {
        const k = [0, 1, 2].map((a) => f.n[a] + i * f.u[a] + j * f.d[a]), key = k.join(',');
        if (!zones.has(key)) zones.set(key, { key, k, dir: new THREE.Vector3(...k).normalize(), name: zoneName(k), cells: [] });
        const z = zones.get(key);
        const cell = document.createElement('button');
        cell.type = 'button';
        // not a stop of the Tab key: 54 cells, most of them turned away
        cell.tabIndex = -1;
        cell.className = i || j ? 'nc-cell' : 'nc-cell nc-mid';
        cell.dataset.zone = key;
        cell.title = z.name;
        cell.setAttribute('aria-label', `View: ${z.name}`);
        if (!i && !j) cell.textContent = f.name;
        z.cells.push(cell);
        face.append(cell);
      }
    }
    cube.append(face);
  }
  // the axes: from just outside the cube's (-X, -Y, -Z) corner along its edges, each a pair of crossed strips (one
  // seen edge-on is still the other), and its letter at the axis's end, turned back to face the eye (so the cube
  // hides it when it is behind)
  const AXIS = EDGE * 0.7, GAP = 4;
  const corner = [-h - GAP, -h - GAP, -h - GAP];
  const letters = [];
  for (let a = 0; a < 3; a++) {
    const e = [0, 0, 0];
    e[a] = 1;
    const mid = corner.map((c, i) => c + e[i] * AXIS / 2);
    for (const o of [1, 2]) {
      const w = [0, 0, 0];
      w[(a + o) % 3] = 1;
      const strip = document.createElement('div');
      strip.className = `nc-axis nc-${'xyz'[a]}`;
      strip.style.width = `${AXIS}px`;
      strip.style.transform = place(e, w, mid);
      cube.append(strip);
    }
    const letter = document.createElement('span');
    letter.className = `nc-letter nc-${'xyz'[a]}`;
    letter.textContent = 'XYZ'[a];
    cube.append(letter);
    letters.push({ el: letter, at: css(corner.map((c, i) => c + e[i] * (AXIS + 9))) });
  }
  const homeButton = document.createElement('button');
  homeButton.type = 'button';
  homeButton.className = 'nc-home';
  homeButton.title = 'The opening view: the whole part, from the front, the right and above (as a file opened)';
  homeButton.setAttribute('aria-label', 'Opening view');
  homeButton.innerHTML = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M4 11l8-7 8 7"/><path d="M6 9.5V20h4.5v-6h3v6H18V9.5"/></svg>';
  box.append(scene, homeButton);
  viewport.append(box);

  // the cube turned as the camera is, the other way round: the view's rotation (world to camera), in the page's space
  const shown = new THREE.Quaternion(NaN, NaN, NaN, NaN);
  const m = new THREE.Matrix4();
  // the matrix S A S (S = diag(1, -1, 1): world to the page's space) of A's 3 x 3 rotation, moved by `t`
  const conj = (a, t = [0, 0, 0]) => {
    const s = [1, -1, 1], out = [];
    for (let c = 0; c < 4; c++) for (let r = 0; r < 4; r++) out.push(c < 3 && r < 3 ? a[c * 4 + r] * s[c] * s[r] : c === 3 ? (r < 3 ? t[r] : 1) : 0);
    return `matrix3d(${out.join(',')})`;
  };
  function show() {
    if (shown.equals(camera.quaternion)) return;
    shown.copy(camera.quaternion);
    m.makeRotationFromQuaternion(camera.quaternion);
    // each letter turned as the camera is: inside the cube's turn, it faces the eye
    for (const l of letters) l.el.style.transform = `${conj(m.elements, l.at)} translate(-50%, -50%)`;
    // the cube: the camera's rotation the other way round (world to camera)
    cube.style.transform = conj(m.transpose().elements);
  }

  // ── the turn ──────────────────────────────────────────────────────────────
  // `anim`: the turn under way: its start and end orientations, the target and distance, the end's position and up,
  // and the camera as its last step left it (moved since by anything else: the turn ends where it is)
  let anim = null;
  const N = { moving: false };
  const Z = new THREE.Vector3(0, 0, 1), Y = new THREE.Vector3(0, 1, 0);
  const AXES = [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0]].map((v) => new THREE.Vector3(...v));
  function stop() { anim = null; N.moving = false; }
  // the zone looked along now (the camera from the target along it, within 1e-9), or null
  function faced() {
    const off = camera.position.clone().sub(controls.target);
    const len = off.length();
    if (!(len > 0)) return null;
    off.divideScalar(len);
    for (const z of zones.values()) if (off.distanceTo(z.dir) <= 1e-9) return z;
    return null;
  }
  function go(key) {
    const z = zones.get(key);
    if (!z) return;
    stop();
    const target = controls.target.clone();
    const off = camera.position.clone().sub(target), dist = off.length();
    if (!(dist > 0) || faced() === z) return;
    off.divideScalar(dist);
    let up = new THREE.Vector3(0, 0, 1);
    if (!z.k[0] && !z.k[1]) {
      // looking along Z: the one of +-X, +-Y nearest the camera's up now (the view turns least); a tie (the camera's
      // up along Z, or halfway between two) is broken by its up carried along the shortest turn from the view now to
      // the new one, and a tie of both by the order +X, -X, +Y, -Y
      const now = Y.clone().applyQuaternion(camera.quaternion);
      const carried = now.clone().applyQuaternion(new THREE.Quaternion().setFromUnitVectors(off, z.dir));
      const by = (a, b) => (Math.abs(b - a) > 1e-9 ? b - a : 0);
      const ranked = AXES.map((v) => ({ v, a: v.dot(now), b: v.dot(carried) })).sort((p, r) => by(p.a, r.a) || by(p.b, r.b));
      up = ranked[0].v.clone();
    }
    const end = target.clone().addScaledVector(z.dir, dist);
    const q1 = new THREE.Quaternion().setFromRotationMatrix(new THREE.Matrix4().lookAt(end, target, up));
    anim = { q0: camera.quaternion.clone(), q1, target, dist, end, up, t0: performance.now(), pos: camera.position.clone(), q: camera.quaternion.clone() };
    N.moving = true;
  }
  const ease = (t) => (t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2);
  const q = new THREE.Quaternion();
  function step() {
    if (!anim) return;
    if (!camera.position.equals(anim.pos) || !camera.quaternion.equals(anim.q) || !controls.target.equals(anim.target)) { stop(); return; }
    const t = Math.min(1, (performance.now() - anim.t0) / TURN_MS);
    if (t >= 1) {
      // the end exactly: set, not interpolated
      camera.position.copy(anim.end);
      camera.up.copy(anim.up);
      camera.lookAt(anim.target);
      stop();
      return;
    }
    q.slerpQuaternions(anim.q0, anim.q1, ease(t));
    camera.position.copy(anim.target).addScaledVector(Z.clone().applyQuaternion(q), anim.dist);
    camera.up.copy(Y).applyQuaternion(q);
    camera.lookAt(anim.target);
    anim.pos.copy(camera.position);
    anim.q.copy(camera.quaternion);
  }
  function tick() { step(); show(); }

  // ── the pointer ──────────────────────────────────────────────────────────
  // a press on a cell: a click (its zone) unless it moves more than DRAG, then a drag orbiting about the target
  let press = null, hot = null;
  const light = (key) => {
    if (key === hot) return;
    if (hot) for (const c of zones.get(hot).cells) c.classList.remove('hot');
    hot = key;
    if (hot) for (const c of zones.get(hot).cells) c.classList.add('hot');
  };
  cube.addEventListener('pointerover', (e) => { if (!press) light(e.target.closest?.('.nc-cell')?.dataset.zone ?? null); });
  cube.addEventListener('pointerout', (e) => { if (!press && !e.relatedTarget?.closest?.('.nc-cell')) light(null); });
  cube.addEventListener('pointerdown', (e) => {
    const cell = e.target.closest?.('.nc-cell');
    if (!cell || e.button !== 0 || press) return;
    e.preventDefault();
    stop();
    press = { id: e.pointerId, x: e.clientX, y: e.clientY, zone: cell.dataset.zone, drag: false };
    try { cell.setPointerCapture(e.pointerId); } catch { /* none */ }
  });
  cube.addEventListener('pointermove', (e) => {
    if (!press || e.pointerId !== press.id) return;
    if (!press.drag && Math.abs(e.clientX - press.x) + Math.abs(e.clientY - press.y) <= DRAG) return;
    if (!press.drag) { press.drag = true; light(null); }
    const hgt = renderer.domElement.clientHeight || 1;
    turn(controls.target, -2 * Math.PI * (e.clientX - press.x) / hgt, -2 * Math.PI * (e.clientY - press.y) / hgt);
    press.x = e.clientX; press.y = e.clientY;
  });
  cube.addEventListener('pointerup', (e) => {
    if (!press || e.pointerId !== press.id) return;
    const was = press;
    press = null;
    if (!was.drag) go(was.zone);
    light(document.elementFromPoint(e.clientX, e.clientY)?.closest?.('.nc-cell')?.dataset.zone ?? null);
  });
  cube.addEventListener('pointercancel', () => { press = null; light(null); });
  // a click from the keyboard (Enter or Space on a cell: a pointer's click is its pointerup's, above)
  cube.addEventListener('click', (e) => { if (e.detail === 0) { const cell = e.target.closest?.('.nc-cell'); if (cell) go(cell.dataset.zone); } });
  box.addEventListener('contextmenu', (e) => { if (e.target.closest?.('.nc-cell, .nc-home')) e.preventDefault(); });
  homeButton.addEventListener('click', () => { stop(); home(); });

  // hidden where it would cover another of the preview's floats: too narrow or too low for it beside the dashboards
  // and the bar, or (with the painting's progress shown) beside that
  new ResizeObserver(() => {
    const w = viewport.clientWidth, hh = viewport.clientHeight;
    box.classList.toggle('nc-narrow', w < 480 || hh < 260);
    box.classList.toggle('nc-tight', w < 590);
  }).observe(viewport);

  // the state, for the page's walk-throughs
  Object.assign(N, {
    tick, stop, go,
    zones: () => [...zones.values()].map((z) => ({ key: z.key, name: z.name, dir: z.dir.toArray() })),
    faced: () => faced()?.key ?? null,
    camera: () => ({ position: camera.position.toArray(), target: controls.target.toArray(), up: camera.up.toArray(), quaternion: camera.quaternion.toArray() }),
  });
  window.untessellatorNav = N;
  show();
  return N;
}
