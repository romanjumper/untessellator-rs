// Untessellator in the browser: open an STL (or OpenCTM), preview it, paint it with the core crate built for
// WebAssembly (worker.js, pkg/untessellator_web.wasm) at the tolerances given or read from the mesh, and show the
// painting by group, type, fit verdict, deviation and face distance, as the command line's report viewer does.
import * as THREE from 'three';
import { OrbitControls } from 'three/addons/controls/OrbitControls.js';
import { GLTFLoader } from 'three/addons/loaders/GLTFLoader.js';
import { STLLoader } from 'three/addons/loaders/STLLoader.js';
import { LineSegments2 } from 'three/addons/lines/LineSegments2.js';
import { LineSegmentsGeometry } from 'three/addons/lines/LineSegmentsGeometry.js';
import { LineMaterial } from 'three/addons/lines/LineMaterial.js';

const $ = (id) => document.getElementById(id);
window.untessellatorReady = true;

// ── the scene ───────────────────────────────────────────────────────────────
const view = $('view');
const renderer = new THREE.WebGLRenderer({ antialias: true });
renderer.setPixelRatio(window.devicePixelRatio);
view.append(renderer.domElement);
const scene = new THREE.Scene();
// the preview's background: the theme's (--bg), again each time the theme changes
const themeBackground = () => { scene.background = new THREE.Color(getComputedStyle(document.documentElement).getPropertyValue('--bg').trim()); };
themeBackground();
document.getElementById('theme').addEventListener('click', () => {
  const next = document.documentElement.dataset.theme === 'dark' ? 'light' : 'dark';
  document.documentElement.dataset.theme = next;
  try { localStorage.setItem('untessellator-theme', next); } catch { /* not remembered */ }
  themeBackground();
});
const camera = new THREE.PerspectiveCamera(40, 1, 0.01, 1e7);
const controls = new OrbitControls(camera, renderer.domElement);
scene.add(new THREE.HemisphereLight(0xffffff, 0x404050, 1.6));
const sun = new THREE.DirectionalLight(0xffffff, 1.6);
camera.add(sun); sun.position.set(1, 1, 2); scene.add(camera);
const root = new THREE.Group();
scene.add(root);
// the wide lines' materials (their width is in pixels: they need the canvas's size)
const wideLines = new Set();
function resize() {
  const w = view.clientWidth, h = view.clientHeight;
  renderer.setSize(w, h, false);
  for (const m of wideLines) m.resolution.set(w, h);
  camera.aspect = w / Math.max(1, h);
  camera.updateProjectionMatrix();
}
new ResizeObserver(resize).observe(view);
resize();
renderer.setAnimationLoop(() => { controls.update(); renderer.render(scene, camera); });

// the camera on the part: looking at its middle from a little above, the whole of it in view
// the part's size (its box's diagonal), for the camera's near plane and the closest zoom
let partSize = 1;
// the part's box's centre: the empty-space zoom aims at the cursor on the plane through it, facing the camera
const partMid = new THREE.Vector3();
function frame(obj) {
  const box = new THREE.Box3().setFromObject(obj), size = box.getSize(new THREE.Vector3()).length() || 1;
  const mid = box.getCenter(new THREE.Vector3());
  partSize = size; partMid.copy(mid);
  camera.near = size / 1000; camera.far = size * 100; camera.updateProjectionMatrix();
  camera.position.copy(mid).add(new THREE.Vector3(0.6, -0.9, 0.7).normalize().multiplyScalar(size * 1.4));
  camera.up.set(0, 0, 1);
  controls.target.copy(mid);
  controls.update();
}
// the whole part framed again, looking from where the camera is now (Escape or Home)
function frameAgain() {
  const box = new THREE.Box3().setFromObject(root);
  if (box.isEmpty()) return;
  const c = box.getCenter(new THREE.Vector3()), r = Math.max(box.getSize(new THREE.Vector3()).length(), 1e-9) / 2;
  const dir = camera.position.clone().sub(controls.target).normalize();
  controls.target.copy(c);
  camera.position.copy(c).addScaledVector(dir, 1.2 * r / Math.sin(THREE.MathUtils.degToRad(camera.fov / 2)));
  camera.near = partSize / 1000; camera.updateProjectionMatrix();
  controls.update();
}
addEventListener('keydown', (e) => {
  if (e.target.closest?.('input, textarea')) return;
  if (e.key === 'Escape' || e.key === 'Home') { frameAgain(); e.preventDefault(); }
});

// ── navigation, the report viewer's ─────────────────────────────────────────
// Orbit (free, trackball-like) about the point of the part under the cursor (the nearest one the ray meets), or about the view's centre over
// empty space. OrbitControls keeps pan (the right button); its own rotation, always about its target, is off. Camera
// and target turn together about the pivot, so the target stays in front of the camera and the view does not jump.
controls.enableRotate = false;
const pivotMark = new THREE.Mesh(new THREE.SphereGeometry(1, 16, 12),
  new THREE.MeshBasicMaterial({ color: 0xffc685, depthTest: false, transparent: true, opacity: 0.85 }));
pivotMark.renderOrder = 999;
pivotMark.visible = false;
scene.add(pivotMark);
const navRay = new THREE.Raycaster(), navPtr = new THREE.Vector2();
let orbit = null, pressed = null;
function pickPoint(e) {
  const r = renderer.domElement.getBoundingClientRect();
  navPtr.set(((e.clientX - r.left) / r.width) * 2 - 1, -((e.clientY - r.top) / r.height) * 2 + 1);
  navRay.setFromCamera(navPtr, camera);
  return navRay.intersectObject(root, true).find((h) => h.object.isMesh)?.point;
}
renderer.domElement.addEventListener('pointerdown', (e) => {
  if (e.button !== 0 || e.ctrlKey || e.metaKey || e.shiftKey) return;
  pressed = [e.clientX, e.clientY];
  const pivot = pickPoint(e) ?? controls.target.clone();
  orbit = { x: e.clientX, y: e.clientY, pivot };
  pivotMark.position.copy(pivot);
  pivotMark.scale.setScalar(camera.position.distanceTo(pivot) * 0.006);
  // the drag followed outside the canvas too (a pointer the browser does not know cannot be captured: no matter)
  try { renderer.domElement.setPointerCapture(e.pointerId); } catch { /* none */ }
});
renderer.domElement.addEventListener('pointermove', (e) => {
  if (!orbit) return;
  const h = renderer.domElement.clientHeight || 1;
  const yaw = -2 * Math.PI * (e.clientX - orbit.x) / h, pitch = -2 * Math.PI * (e.clientY - orbit.y) / h;
  orbit.x = e.clientX; orbit.y = e.clientY;
  if (Math.abs(e.clientX - pressed[0]) + Math.abs(e.clientY - pressed[1]) > 4) pivotMark.visible = true;
  // free rotation: about the screen's own axes (its up for a sideways drag, its right for an up-down one), no axis
  // kept vertical and no stop at the poles; the camera's up turns with it, so the view never flips
  const right = new THREE.Vector3().setFromMatrixColumn(camera.matrixWorld, 0);
  const up = new THREE.Vector3().setFromMatrixColumn(camera.matrixWorld, 1);
  const q = new THREE.Quaternion().setFromAxisAngle(up, yaw).multiply(new THREE.Quaternion().setFromAxisAngle(right, pitch));
  for (const p of [camera.position, controls.target]) p.sub(orbit.pivot).applyQuaternion(q).add(orbit.pivot);
  camera.up.applyQuaternion(q).normalize();
  camera.lookAt(controls.target);
});
const endOrbit = () => { orbit = null; pivotMark.visible = false; };
renderer.domElement.addEventListener('pointerup', endOrbit);
renderer.domElement.addEventListener('pointercancel', endOrbit);
// Zoom about the point of the part under the cursor (over empty space, the point under it at the part's
// middle depth): camera and target move toward the point together, a wheel notch to their distance / ZOOM_STEP or back out to
// x ZOOM_STEP, so the point stays under the cursor. OrbitControls' own zoom, about its target, is off. It never goes through
// a body: in, it stops ZOOM_CLOSEST x the part's size short of the point, the near plane drawn in with it (ZOOM_NEAR
// of the distance) so the surface is not cut open; out, it backs off no further than the first body behind the camera.
controls.enableZoom = false;
// a notch: the distance to the point under the cursor divided (in) or multiplied (out) by ZOOM_STEP
const ZOOM_STEP = 1.3, ZOOM_NOTCH = 100, ZOOM_CLOSEST = 1e-6, ZOOM_NEAR = 0.05;
const behind = new THREE.Raycaster();
renderer.domElement.addEventListener('wheel', (e) => {
  e.preventDefault();
  // a notch: 100 pixels, or 3 lines; a trackpad's smaller steps zoom as much less
  const delta = e.deltaY * (e.deltaMode === 1 ? ZOOM_NOTCH / 3 : e.deltaMode === 2 ? ZOOM_NOTCH * 10 : 1);
  if (!delta) return;
  const f = Math.min(ZOOM_STEP, Math.max(1 / ZOOM_STEP, Math.pow(ZOOM_STEP, delta / ZOOM_NOTCH)));
  let at = pickPoint(e);
  if (!at) {
    // over empty space: the point under the cursor at the part's middle depth (the plane facing the camera through
    // its box's centre, halfway between its nearest and farthest points along the view), so it stays under the
    // cursor as a point of the part does; that plane behind the camera or along the ray: the target's depth instead
    const view = camera.getWorldDirection(new THREE.Vector3());
    const plane = new THREE.Plane().setFromNormalAndCoplanarPoint(view, partMid);
    const hit = partMid.clone().sub(camera.position).dot(view) > 0 ? navRay.ray.intersectPlane(plane, new THREE.Vector3()) : null;
    at = hit ?? navRay.ray.origin.clone().addScaledVector(navRay.ray.direction, camera.position.distanceTo(controls.target));
  }
  const dist = camera.position.distanceTo(at);
  let to = dist * f;
  if (f < 1) to = Math.max(to, partSize * ZOOM_CLOSEST);
  else {
    // the first body behind the camera, on the line from the point through it
    behind.set(camera.position, camera.position.clone().sub(at).normalize());
    behind.near = 0; behind.far = to - dist;
    const hit = behind.intersectObject(root, true).find((h) => h.object.isMesh);
    if (hit) to = dist + hit.distance * 0.9;
  }
  if (!(dist > 0) || Math.abs(to - dist) <= 1e-12 * partSize) return;
  const g = to / dist;
  for (const p of [camera.position, controls.target]) p.sub(at).multiplyScalar(g).add(at);
  camera.near = Math.min(partSize / 1000, Math.max(partSize * 1e-8, to * ZOOM_NEAR));
  camera.updateProjectionMatrix();
  camera.lookAt(controls.target);
  controls.update();
}, { passive: false });
function clearRoot() {
  root.traverse((o) => { o.geometry?.dispose(); if (o.material) [].concat(o.material).forEach((m) => m.dispose()); });
  root.clear();
}

// ── colours (the report viewer's) ───────────────────────────────────────────
// a type's colour (export::report::type_rgb)
const TYPE_RGB = { plane: [0.25, 0.50, 0.93], cylinder: [0.11, 0.67, 0.58], cone: [0.62, 0.35, 0.85], sphere: [0.98, 0.76, 0.20], torus: [0.95, 0.35, 0.48], freeform: [0.55, 0.38, 0.27], unpainted: [0.6, 0.6, 0.62] };
const typeColor = (t) => new THREE.Color().setRGB(...(TYPE_RGB[t ?? 'freeform'] ?? TYPE_RGB.freeform), THREE.SRGBColorSpace);
const VERDICTS = { on: ['#0ca30c', 'On its surface'], maybe: ['#fab219', 'Doubtful'], off: ['#d03b3b', 'Likely wrong'], none: ['#6b6b6b', 'No surface'] };
// the heat ramp: one stop a decade; the deviation from 1e-7 of the diagonal, the face distance from 1e-6 mm
const HEAT_STOPS = ['#2c5fd6', '#22a6c9', '#3fbf5a', '#f2d43a', '#f0612e', '#b3141b'];
const HEAT_RGB = HEAT_STOPS.map((h) => new THREE.Color(h));
const NO_SURFACE = new THREE.Color('#6b6b6b');
const HEAT = { deviation: -7, face: -6 };
function heatAt(log10, from, out) {
  const x = Math.min(HEAT_RGB.length - 1, Math.max(0, log10 - from));
  const i = Math.min(HEAT_RGB.length - 2, Math.floor(x));
  return out.copy(HEAT_RGB[i]).lerp(HEAT_RGB[i + 1], x - i);
}
const PREVIEW = new THREE.Color(0xc9c3d1);

// ── the state ───────────────────────────────────────────────────────────────
const S = { file: null, bytes: null, report: null, info: null, secs: 0, mode: 'mesh', meshes: [], preview: null, worker: null, picked: null };

function status(text, kind = '') {
  const el = $('status');
  el.textContent = text;
  el.className = 'small ' + kind;
}

// ── opening a file ──────────────────────────────────────────────────────────
async function open(file) {
  if (!file) { status('No file was given (the file chooser returned none).', 'error'); return; }
  status(`Reading ${file.name} (${(file.size / 1048576).toFixed(2)} MB)…`, 'busy');
  stopWorker();
  let bytes;
  try {
    bytes = new Uint8Array(await file.arrayBuffer());
  } catch (err) {
    status(`${file.name}: the browser could not read the file (${err.name ?? 'error'}: ${err.message ?? err}). A browser installed as a snap or flatpak may reach only some folders: try a copy of the file in your home folder or Downloads.`, 'error');
    return;
  }
  if (!bytes.length) { status(`${file.name}: the file is empty (0 bytes read).`, 'error'); return; }
  S.file = file; S.bytes = bytes; S.corners = null; S.clouds = null; $('clouds').disabled = true; S.report = null; S.info = null; S.meshes = []; S.picked = null;
  $('fileName').textContent = `${file.name} (${(file.size / 1048576).toFixed(2)} MB)`;
  $('fileName').title = file.name;
  $('hint').hidden = true;
  $('paint').disabled = false;
  labOpened();
  $('used').textContent = ''; $('summary').innerHTML = ''; $('picked').innerHTML = '';
  setModes(false);
  clearRoot();
  // the preview, grey: an STL read here; an OpenCTM (compressed) read by the module, its facets in the painting's order
  if (/\.ctm$/i.test(file.name)) {
    status(`${file.name}: reading the OpenCTM file…`, 'busy');
    let out;
    try { out = await labRun('triangles', {}); } catch (err) { out = { error: err.message ?? String(err) }; }
    if (S.file !== file) return;
    if (out.error) { status(`${file.name}: no preview, it cannot be read as OpenCTM (${out.error}). Painting may still read it.`, 'error'); return; }
    S.corners = new Float32Array(out.triangles);
  }
  try {
    const geo = facetsGeometry();
    if (!geo.getAttribute('position')?.count) throw new Error('no triangles found in it');
    const mesh = new THREE.Mesh(geo, new THREE.MeshStandardMaterial({ color: PREVIEW, flatShading: true, side: THREE.DoubleSide, roughness: 0.7 }));
    root.add(mesh);
    S.preview = mesh;
    addEdges();
    frame(root);
    status(`${file.name}: ${geo.getAttribute('position').count / 3} triangles. Set the tolerances (or leave them empty: auto) and paint.`);
  } catch (err) {
    status(`${file.name}: no preview, it cannot be read as an STL (${err.message ?? err}). Painting may still read it.`, 'error');
  }
}
// the open file's facets as a fresh geometry (each its own three corners, in the painting's order): an OpenCTM's as
// the module read them, an STL's read here
function facetsGeometry() {
  if (!S.corners) return new STLLoader().parse(S.bytes.buffer.slice(0));
  const geo = new THREE.BufferGeometry();
  geo.setAttribute('position', new THREE.BufferAttribute(S.corners, 3));
  geo.computeVertexNormals();
  return geo;
}
// any failure while opening is said in the status line, never swallowed
const opening = (file) => open(file).catch((err) => status(`Opening failed: ${err.name ?? 'error'}: ${err.message ?? err}`, 'error'));
// the file box: what it does said at each step (a file chooser that answers nothing shows as "Choosing a file…")
const fileBox = $('file');
let taken = null;
const fromBox = () => {
  const f = fileBox.files?.[0];
  if (!f || f === taken) return;
  taken = f;
  opening(f);
  // the same file chosen again opens again
  fileBox.value = '';
};
fileBox.addEventListener('click', () => { taken = null; status('Choosing a file… (the browser\'s file chooser should open)', 'busy'); });
fileBox.addEventListener('change', fromBox);
fileBox.addEventListener('input', fromBox);
fileBox.addEventListener('cancel', () => status('No file chosen (the file chooser was closed).'));
$('choose').addEventListener('click', () => fileBox.click());
const drop = $('drop');
for (const t of ['dragenter', 'dragover']) drop.addEventListener(t, (e) => { e.preventDefault(); drop.classList.add('over'); });
for (const t of ['dragleave', 'drop']) drop.addEventListener(t, () => drop.classList.remove('over'));
drop.addEventListener('drop', (e) => { e.preventDefault(); e.stopPropagation(); opening(e.dataTransfer.files[0]); });
addEventListener('dragover', (e) => e.preventDefault());
addEventListener('drop', (e) => { e.preventDefault(); opening(e.dataTransfer.files[0]); });

// ── painting (in the worker) ────────────────────────────────────────────────
function stopWorker() {
  S.worker?.terminate();
  S.worker = null;
  $('cancel').disabled = true;
  $('paint').disabled = !S.bytes;
}
$('cancel').addEventListener('click', () => { stopWorker(); liveEnd(true); status('Cancelled.'); });
// the one-file page (web/build.sh's dist/untessellator.html) carries the module and the worker inside it
// (window.UNTESSELLATOR: the module in base64, the worker's source); served, the worker is worker.js beside the page
const ONE = window.UNTESSELLATOR ?? null;
let compiled = null;
function wasmModule() {
  if (!ONE) return Promise.resolve(null);
  compiled ??= WebAssembly.compile(Uint8Array.from(atob(ONE.wasm), (c) => c.charCodeAt(0)));
  return compiled;
}
function newWorker() {
  if (!ONE) return new Worker(new URL('worker.js', import.meta.url));
  return new Worker(URL.createObjectURL(new Blob([ONE.worker], { type: 'text/javascript' })));
}
// the painting on the page's own thread, when no worker can start (the page is still while it runs)
async function paintHere(module, bytes, tol, face) {
  if (!self.untessellatorPaint) {
    if (!ONE) throw new Error('no worker could start');
    (0, eval)(ONE.worker);
  }
  return self.untessellatorPaint(module, bytes, tol, face, told);
}
// ── what the painting is doing, as the module tells it (env.tell) ───────────
const live = { name: '', running: [], started: 0, file: '' };
function liveStart(file) {
  Object.assign(live, { running: [], started: performance.now(), file });
  $('live-log').innerHTML = ''; $('live-now').textContent = 'Starting…'; liveBar(null);
  $('live').hidden = false;
}
function liveEnd(keep) { if (!keep) $('live').hidden = true; }
// the bar: how far a stage that counts its work is (the facets explored), hidden when none is counting
function liveBar(share) {
  $('live-bar').parentElement.hidden = share == null;
  $('live-bar').style.width = `${(100 * (share ?? 0)).toFixed(1)}%`;
}
function liveLine(cls, html) {
  const log = $('live-log'), li = document.createElement('li');
  li.className = cls; li.innerHTML = html;
  const atEnd = log.scrollTop + log.clientHeight >= log.scrollHeight - 4;
  log.append(li);
  if (atEnd) log.scrollTop = log.scrollHeight;
}
const escHtml = (t) => String(t).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);
function liveNow() {
  const top = live.running.at(-1);
  const secs = ((performance.now() - live.started) / 1000).toFixed(0);
  $('live-now').textContent = top ? `Step ${top.n} ${top.name}…` : 'Starting…';
  status(`Painting ${live.file}… ${secs} s`, 'busy');
}
function told(e) {
  if (e.t === 'begun') {
    live.running.push(e);
  } else if (e.t === 'step') {
    live.running = live.running.filter((r) => r.n !== e.n);
    liveBar(null);
    const depth = e.n.split('.').length - 1;
    liveLine('step', `<span style="padding-left:${depth * 10}px">✓ ${escHtml(e.n)} ${escHtml(e.name)}</span>` +
      `<span class="said" title="${escHtml(e.said)}">${escHtml(e.said)}</span><span class="t">${e.s == null ? '' : e.s.toFixed(2) + ' s'}</span>`);
  } else if (e.t === 'done' && e.total > 0) {
    liveBar(e.done < e.total ? e.done / e.total : null);
  }
  // the notes (what each pass did to each region) are many: the log keeps to the steps
  liveNow();
}
async function finish(out) {
  const { error, glb, report, info, secs } = out;
  liveEnd(!!error);
  if (error) { status(`Painting failed: ${error}`, 'error'); return; }
  S.report = report; S.info = info; S.secs = secs; S.clouds = out.clouds ? new DataView(out.clouds) : null;
  await showPainting(glb);
  status(`Painted in ${secs.toFixed(1)} s.`);
}
$('paint').addEventListener('click', async () => {
  if (!S.bytes) return;
  // debug mode (the experimental bar shown): the debugger paints instead
  if ($('labDebug').checked && !$('lab').hidden && !ONE) { debug(); return; }
  const num = (id) => { const v = parseFloat($(id).value); return Number.isFinite(v) && v > 0 ? v : 0; };
  const tol = num('tol'), face = num('face');
  stopWorker();
  $('paint').disabled = true;
  status(`Painting ${S.file.name}…`, 'busy');
  liveStart(S.file.name);
  let module;
  try { module = await wasmModule(); } catch (err) { stopWorker(); status(`The WebAssembly module did not load: ${err.message ?? err}`, 'error'); return; }
  const onThread = async () => {
    clearInterval(tick);
    stopWorker();
    $('paint').disabled = true;
    status(`Painting ${S.file.name} on the page's thread (no worker could start; the page is still until it ends)…`, 'busy');
    await new Promise((r) => setTimeout(r, 50));
    try { await finish(await paintHere(module, S.bytes.slice(), tol, face)); } catch (err) { liveEnd(true); status(`Painting failed: ${err.message ?? err}`, 'error'); }
    $('paint').disabled = false;
  };
  let worker;
  try { worker = newWorker(); } catch { onThread(); return; }
  S.worker = worker;
  $('cancel').disabled = false;
  var tick = setInterval(() => { if (S.worker === worker) liveNow(); }, 1000);
  let answered = false;
  worker.onmessage = async (e) => {
    answered = true;
    // what the painting is doing, while it runs
    if (e.data.event) { if (S.worker === worker) told(e.data.event); return; }
    clearInterval(tick);
    if (S.worker !== worker) return;
    stopWorker();
    await finish(e.data);
  };
  // a worker that fails before it answers (refused on a page opened from disk): the page's own thread instead
  worker.onerror = (e) => { if (S.worker !== worker) return; if (!answered) { e.preventDefault?.(); onThread(); return; } clearInterval(tick); stopWorker(); liveEnd(true); status(`Painting failed: ${e.message}`, 'error'); };
  // a copy: the bytes stay here for the next painting
  worker.postMessage({ bytes: S.bytes.slice(), tol, face, module });
});

// ── the painting shown ──────────────────────────────────────────────────────
async function showPainting(glb) {
  const gltf = await new GLTFLoader().parseAsync(glb, '');
  clearRoot();
  S.preview = null; S.meshes = []; S.picked = null;
  const verdict = new Map(S.report.groups.map((g) => [g.id, g.deviation?.verdict ?? 'none']));
  gltf.scene.updateMatrixWorld(true);
  gltf.scene.traverse((o) => {
    if (!o.isMesh) return;
    const node = o.userData.group !== undefined ? o : o.parent;
    const data = { ...node.userData };
    const geo = o.geometry.clone().applyMatrix4(o.matrixWorld);
    const group = data.group ?? null;
    const mesh = new THREE.Mesh(geo, new THREE.MeshStandardMaterial({ flatShading: true, side: THREE.DoubleSide, roughness: 0.7, vertexColors: false }));
    mesh.userData = { group, type: data.type ?? 'unpainted', groupColor: o.material.color.clone(), verdict: group === null ? 'none' : verdict.get(group) ?? 'none', base: geo };
    // each corner's deviation colour, from its level (log10 of its distance x the diagonal; -100 off any surface)
    const lv = geo.getAttribute('_level');
    if (lv) {
      const col = new Float32Array(lv.count * 3), c = new THREE.Color();
      for (let i = 0; i < lv.count; i++) { (lv.getX(i) <= -99 ? c.copy(NO_SURFACE) : heatAt(lv.getX(i), HEAT.deviation, c)).toArray(col, 3 * i); }
      geo.setAttribute('color', new THREE.BufferAttribute(col, 3));
    }
    mesh.userData.faceGeo = faceGeometry(geo);
    root.add(mesh);
    S.meshes.push(mesh);
  });
  addEdges();
  addClouds();
  frame(root);
  setModes(true);
  setMode(S.mode === 'mesh' ? 'group' : S.mode);
  summarize();
}

// the face-distance view's geometry: each facet split in four through its edges' midpoints, every corner and midpoint
// coloured by its distance from its group's surface (_face: the corner's, and the midpoint's of the edge to the next)
function faceGeometry(geo) {
  const pos = geo.getAttribute('position'), fd = geo.getAttribute('_face');
  if (!fd) return null;
  const nf = pos.count / 3, P = new Float32Array(nf * 4 * 9), C = new Float32Array(nf * 4 * 9);
  const v = (i) => new THREE.Vector3().fromBufferAttribute(pos, i), c = new THREE.Color();
  const color = (d) => (d < 0 ? c.copy(NO_SURFACE) : heatAt(Math.log10(Math.max(d, 1e-30)), HEAT.face, c));
  let w = 0;
  const put = (p, d) => { p.toArray(P, w); color(d).toArray(C, w); w += 3; };
  for (let f = 0; f < nf; f++) {
    const a = v(3 * f), b = v(3 * f + 1), e = v(3 * f + 2);
    const ab = a.clone().lerp(b, 0.5), be = b.clone().lerp(e, 0.5), ea = e.clone().lerp(a, 0.5);
    const [da, dab] = [fd.getX(3 * f), fd.getY(3 * f)], [db, dbe] = [fd.getX(3 * f + 1), fd.getY(3 * f + 1)], [de, dea] = [fd.getX(3 * f + 2), fd.getY(3 * f + 2)];
    put(a, da); put(ab, dab); put(ea, dea);
    put(ab, dab); put(b, db); put(be, dbe);
    put(ea, dea); put(be, dbe); put(e, de);
    put(ab, dab); put(be, dbe); put(ea, dea);
  }
  const g = new THREE.BufferGeometry();
  g.setAttribute('position', new THREE.BufferAttribute(P, 3));
  g.setAttribute('color', new THREE.BufferAttribute(C, 3));
  g.computeVertexNormals();
  return g;
}

// the mesh's edges, drawn over it when asked
function addEdges() {
  const shown = $('edges').checked;
  const mat = new THREE.LineBasicMaterial({ color: 0x000000, transparent: true, opacity: 0.35 });
  for (const m of [...root.children]) {
    if (!m.isMesh) continue;
    const lines = new THREE.LineSegments(new THREE.WireframeGeometry(m.userData.base ?? m.geometry), mat);
    lines.visible = shown; lines.raycast = () => {}; lines.userData.edges = true;
    root.add(lines);
  }
  for (const m of root.children) if (m.isMesh) { m.material.polygonOffset = true; m.material.polygonOffsetFactor = 1; m.material.polygonOffsetUnits = 1; }
}
// round dots: a disc as each point's texture, the corners cut away
const DISC = (() => {
  const disc = document.createElement('canvas'); disc.width = disc.height = 32;
  const g = disc.getContext('2d'); g.fillStyle = '#fff'; g.beginPath(); g.arc(16, 16, 15, 0, 2 * Math.PI); g.fill();
  return new THREE.CanvasTexture(disc);
})();
// clouds' points as round dots with a dark halo (the painting's and the debugger's), shown as the Points toggle says:
// { objects (to add to the scene), set(positions, colours) }
function cloudPoints() {
  const geo = new THREE.BufferGeometry();
  const halo = new THREE.Points(geo, new THREE.PointsMaterial({ size: 10, sizeAttenuation: false, color: 0x000000, map: DISC, alphaTest: 0.5 }));
  const dots = new THREE.Points(geo, new THREE.PointsMaterial({ size: 7, sizeAttenuation: false, vertexColors: true, map: DISC, alphaTest: 0.5 }));
  for (const p of [halo, dots]) {
    // drawn nearer the eye than the surface they lie on by about a dot's width on screen (scale: half the view's
    // height in pixels; projectionMatrix[1][1]: 1 / tan of half the field of view), so a tilted surface does not cut
    // them in half, the dot in front of its halo; a point behind a wall stays hidden
    const px = p === dots ? 16 : 15;
    p.material.onBeforeCompile = (sh) => { sh.vertexShader = sh.vertexShader.replace('#include <project_vertex>', `#include <project_vertex>\n  gl_Position = projectionMatrix * vec4(mvPosition.xyz * (1.0 - ${px}.0 / (projectionMatrix[1][1] * scale)), 1.0);`); };
    p.material.customProgramCacheKey = () => `cloud-${px}`;
    p.raycast = () => {}; p.userData.clouds = true; p.visible = $('clouds').checked;
  }
  return {
    objects: [halo, dots],
    set(pos, col) {
      geo.setAttribute('position', new THREE.BufferAttribute(pos, 3));
      geo.setAttribute('color', new THREE.BufferAttribute(col, 3));
      geo.computeBoundingSphere();
    },
  };
}
// the regions' sparse clouds (S.clouds: 20 bytes a point, its centroid then its region and group) as points, each
// region its own colour, shown as the Points toggle says
function addClouds() {
  const d = S.clouds, n = d ? Math.floor(d.byteLength / 20) : 0;
  $('clouds').disabled = !n;
  if (!n) return;
  const pos = new Float32Array(n * 3), col = new Float32Array(n * 3);
  const regions = new Set();
  for (let k = 0; k < n; k++) {
    for (let a = 0; a < 3; a++) pos[3 * k + a] = d.getFloat32(20 * k + 4 * a, true);
    const r = d.getUint32(20 * k + 12, true);
    regions.add(r);
    planeColor(r).toArray(col, 3 * k);
  }
  const pts = cloudPoints();
  pts.set(pos, col);
  for (const p of pts.objects) root.add(p);
  $('clouds').closest('label').title = `Each region's sparse cloud: ${n} points on ${regions.size} regions (at most 32 a region of up to 512 facets, 64 a larger one), coloured by region`;
}
$('clouds').addEventListener('change', (e) => { for (const o of [...root.children, ...labRoot.children]) if (o.userData.clouds) o.visible = e.target.checked; lab.cloudsShown?.(); });
$('edges').addEventListener('change', (e) => { for (const o of [...root.children, ...labRoot.children]) if (o.userData.edges) o.visible = e.target.checked; });

// ── the views ───────────────────────────────────────────────────────────────
function setModes(painted) {
  for (const b of modeButtons) b.disabled = b.dataset.mode !== 'mesh' && !painted;
  if (!painted) setMode('mesh');
}
// the mode bar over the preview: a mode chosen shows its panel (its key, the summary) on the left; the mode already
// chosen, clicked again, hides or shows that panel
const modeButtons = [...document.querySelectorAll('#modes button[data-mode]')];
function sidePanel(shown) {
  $('side').hidden = !shown;
  $('sideToggle').setAttribute('aria-pressed', String(shown));
}
for (const b of modeButtons) b.addEventListener('click', () => {
  // out of an experiment's view first: back to the mode's
  // the debugger: its view at the decision selected
  if (lab.view === 'debug' && lab.setView) { sidePanel(true); pressMode(b.dataset.mode); lab.setView(b.dataset.mode); return; }
  if (lab.view) { labClear(); sidePanel(true); setMode(b.dataset.mode); return; }
  if (b.dataset.mode === S.mode) { sidePanel($('side').hidden); return; }
  sidePanel(true);
  setMode(b.dataset.mode);
});
$('sideToggle').addEventListener('click', () => sidePanel($('side').hidden));
const pressMode = (mode) => { for (const b of modeButtons) b.setAttribute('aria-pressed', String(b.dataset.mode === mode)); };
function setMode(mode) {
  S.mode = mode;
  for (const b of modeButtons) b.setAttribute('aria-pressed', String(b.dataset.mode === mode));
  $('side-title').textContent = modeButtons.find((b) => b.dataset.mode === mode)?.textContent.trim() ?? '';
  $('side-empty').hidden = !!S.report;
  for (const m of S.meshes) {
    const u = m.userData, hi = S.picked !== null && u.group === S.picked;
    m.geometry = mode === 'face' && u.faceGeo ? u.faceGeo : u.base;
    const vc = mode === 'deviation' || mode === 'face';
    m.material.vertexColors = vc;
    m.material.color = vc ? new THREE.Color(0xffffff)
      : mode === 'type' ? typeColor(u.type)
      : mode === 'fit' ? new THREE.Color(VERDICTS[u.verdict]?.[0] ?? VERDICTS.none[0])
      : mode === 'mesh' ? PREVIEW.clone()
      : u.groupColor.clone();
    m.material.emissive = new THREE.Color(hi ? 0x333333 : 0x000000);
    m.material.needsUpdate = true;
  }
  legend();
}

function legend() {
  const el = $('legend'), r = S.report;
  if (!r || S.mode === 'mesh') { el.innerHTML = ''; return; }
  const sw = (c) => `<span class="sw" style="background:${c}"></span>`;
  const ramp = (from, unit, what) => `<div class="small">${what}</div><div class="ramp" style="background:linear-gradient(90deg,${HEAT_STOPS.join(',')})"></div>
    <div class="ramp-labels">${HEAT_STOPS.map((_, i) => `<span>1e${from + i}${unit}</span>`).join('')}</div>
    <div class="key">${sw('#6b6b6b')}<span>No surface</span><span></span></div>`;
  if (S.mode === 'group') el.innerHTML = `<div class="small">${r.groups.length} groups, each in a colour of its own. Click one for its surface.</div>`;
  else if (S.mode === 'type') {
    const n = { ...r.types, unpainted: r.unpainted };
    el.innerHTML = `<div class="key">${Object.keys(TYPE_RGB).map((t) => `${sw('#' + typeColor(t).getHexString(THREE.SRGBColorSpace))}<span>${t}</span><span>${n[t] ?? 0}</span>`).join('')}</div>`;
  } else if (S.mode === 'fit') {
    const count = {};
    for (const g of r.groups) count[g.deviation?.verdict ?? 'none'] = (count[g.deviation?.verdict ?? 'none'] ?? 0) + 1;
    el.innerHTML = `<div class="small">Each group by its farthest corner from its surface, against the bars (on: within ${fmt(r.deviation.onBar)} of the diagonal, doubtful: within ${fmt(r.deviation.offBar)}).</div>
      <div class="key">${Object.entries(VERDICTS).map(([k, [c, label]]) => `${sw(c)}<span>${label}</span><span>${count[k] ?? 0} groups</span>`).join('')}</div>`;
  } else if (S.mode === 'deviation') el.innerHTML = ramp(HEAT.deviation, '', "Each corner's distance from its group's surface, by the part's diagonal");
  else if (S.mode === 'face') el.innerHTML = ramp(HEAT.face, ' mm', "Distance from its group's surface at each facet's corners and edge midpoints (the facet split in four), in mm");
}

const fmt = (x) => (x === null || x === undefined || !Number.isFinite(+x) ? '–' : +x === 0 ? '0' : Math.abs(x) < 1e-3 || Math.abs(x) >= 1e5 ? (+x).toExponential(2) : (+x).toPrecision(4));
const pct = (x) => `${(100 * x).toFixed(1)}%`;

function summarize() {
  const r = S.report, i = S.info, d = r.deviation;
  const types = Object.entries(r.types).filter(([, n]) => n).map(([t, n]) => `${n} ${t}`).join(', ');
  $('used').innerHTML = `Used: point ${fmt(i.tol)} mm (${fmt(i.tolRel)} of the diagonal${i.tolGiven ? ', as given' : ', auto'}),
    face ${i.faceTol ? fmt(i.faceTol) + ' mm' : `each chord's sag${i.faceFloor ? ', at least ' + fmt(i.faceFloor) + ' mm' : ''}`}`;
  $('summary').innerHTML = `<table>
    <tr><td>Triangles</td><td>${r.triangles}</td></tr>
    <tr><td>Groups</td><td>${r.groups.length}${types ? ` (${types})` : ''}, ${r.unpainted} unpainted</td></tr>
    <tr><td>Outline</td><td>${fmt(r.outline.turns)} turns, perimeter ${fmt(r.outline.perimeter)}</td></tr>
    <tr><td>On surface</td><td>${pct(d.on)} of the area, doubtful ${pct(d.maybe)}, likely wrong ${pct(d.off)}, none ${pct(d.none)}</td></tr>
    <tr><td>Deviation</td><td>worst ${fmt(d.worstRel)}, RMS ${fmt(d.rmsRel)} of the diagonal (${fmt(r.diagonal)} mm)</td></tr>
    <tr><td>Time</td><td>${S.secs.toFixed(1)} s</td></tr></table>${stepsList(i.steps ?? [])}`;
}
// the flow's steps as the core told them (pipeline.rs), each with its time by the page's clock, nested by number
function stepsList(steps) {
  if (!steps.length) return '';
  const esc = (t) => String(t).replace(/[&<>]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;' })[c]);
  const rows = steps.map((s) => {
    const depth = s.n.split('.').length - 1;
    const took = s.s == null ? '' : `${s.s.toFixed(2)} s`;
    return `<tr><td style="padding-left:${depth * 10}px;white-space:nowrap">${esc(s.n)} ${esc(s.name)}</td><td class="num">${took}</td></tr>
      <tr><td colspan="2" class="said" style="padding-left:${depth * 10 + 10}px">${esc(s.said)}</td></tr>`;
  });
  return `<details class="steps"><summary>Steps (${steps.length}), as the core ran them</summary><table>${rows.join('')}</table></details>`;
}

// ── picking a group ─────────────────────────────────────────────────────────
const ray = new THREE.Raycaster(), ptr = new THREE.Vector2();
let down = null;
renderer.domElement.addEventListener('pointerdown', (e) => { down = [e.clientX, e.clientY]; });
renderer.domElement.addEventListener('pointerup', (e) => {
  if (!down || Math.hypot(e.clientX - down[0], e.clientY - down[1]) > 4 || !S.report) return;
  const r = renderer.domElement.getBoundingClientRect();
  ptr.set(((e.clientX - r.left) / r.width) * 2 - 1, -((e.clientY - r.top) / r.height) * 2 + 1);
  ray.setFromCamera(ptr, camera);
  const hit = ray.intersectObjects(S.meshes, false)[0];
  const g = hit?.object.userData.group ?? null;
  S.picked = g === S.picked ? null : g;
  setMode(S.mode);
  showPicked();
});
function showPicked() {
  const el = $('picked');
  const g = S.picked === null ? null : S.report.groups.find((x) => x.id === S.picked);
  if (!g) { el.innerHTML = ''; return; }
  const surf = g.surface ? Object.entries(g.surface).filter(([k]) => k !== 'type').map(([k, v]) => `${k} ${Array.isArray(v) ? `(${v.map(fmt).join(', ')})` : fmt(v)}`).join('<br>') : 'none';
  const d = g.deviation ?? {};
  el.innerHTML = `<b>${g.name}</b> · ${g.type ?? 'no surface'} · ${g.triangles} triangles, area ${fmt(g.area)}<br>
    ${surf}<br>deviation: ${VERDICTS[d.verdict]?.[1] ?? '–'}, worst ${fmt(d.max)}, RMS ${fmt(d.rms)}${d.tol ? `, its tolerance ${fmt(d.tol)}` : ''}`;
}

// what was built: under the title, the release (or the version and the commit) linked to it on GitHub; its full
// description (commit, dates) as the tooltip
async function showBuild() {
  let b = ONE?.build;
  if (!b) {
    try { const r = await fetch(new URL('pkg/build.json', import.meta.url)); if (r.ok) b = await r.json(); } catch { /* none */ }
  }
  if (!b) return;
  const el = $('build'), short = (b.commit ?? '').slice(0, 7), day = (b.date ?? '').slice(0, 10);
  const gh = b.repo ? `https://github.com/${b.repo}` : '';
  // the bar's GitHub link: the repository the page was built from
  if (gh) $('github').href = gh;
  const link = (text, href) => { if (!href) return document.createTextNode(text); const a = document.createElement('a'); a.href = href; a.target = '_blank'; a.rel = 'noopener'; a.textContent = text; return a; };
  el.replaceChildren();
  if (b.tag) el.append(link(b.tag, gh && `${gh}/releases/tag/${b.tag}`), ' · ');
  else if (b.version) el.append(`${b.version} (unreleased) · `);
  if (short) el.append(link(short + (b.dirty ? '+changes' : ''), gh && `${gh}/commit/${b.commit}`));
  if (day) el.append(` · ${day}`);
  el.title = `version ${b.version || '?'}${b.tag ? `, release ${b.tag}` : ', no release tag'}\ncommit ${b.commit || '?'}${b.dirty ? ' (with uncommitted changes)' : ''}, ${b.date || '?'}\nbuilt ${b.built || '?'}`;
}
showBuild();

// ── experimental features (the bar under the top bar) ──────────────────────
// shown with the flask button, remembered; each experiment shows its result in a view of its own (the painting
// hidden, not lost) and its side panel; Clear, or any mode, goes back
const lab = { view: null, worker: null };
const labRoot = new THREE.Group();
scene.add(labRoot);
function labShown(on) {
  $('lab').hidden = !on;
  $('labToggle').setAttribute('aria-pressed', String(on));
  try { localStorage.setItem('untessellator-lab', on ? '1' : ''); } catch { /* not remembered */ }
}
try { labShown(!!localStorage.getItem('untessellator-lab')); } catch { labShown(false); }
$('labToggle').addEventListener('click', () => labShown($('lab').hidden));
function labStatus(text, kind = '') { const el = $('labStatus'); el.textContent = text; el.className = 'small ' + kind; }
function labStop() { lab.worker?.terminate(); lab.worker = null; }
function labClear() {
  labStop();
  lab.cleanup?.();
  labRoot.traverse((o) => { if (o.userData.wide) wideLines.delete(o.userData.wide); o.geometry?.dispose(); if (o.material) [].concat(o.material).forEach((m) => m.dispose()); });
  labRoot.clear();
  root.visible = true;
  lab.view = null;
  $('labClear').disabled = true;
  $('side').classList.remove('lab-on');
  $('labPanel').hidden = true;
  $('clouds').disabled = !(S.clouds && S.clouds.byteLength >= 20);
  // the views the debugger opened go with it when nothing is painted
  for (const b of modeButtons) b.disabled = b.dataset.mode !== 'mesh' && !S.meshes.length;
  setMode(S.mode);
}
// a new file: no experiment's view left from the last
function labOpened() {
  if (lab.view) labClear();
  labStop();
  $('labPlanes').disabled = false;
  $('labEdges').disabled = false;
  $('labFields').disabled = false;
  // the debugger's module is not in the one-file page
  $('labDebug').disabled = !!ONE;
  labStatus('');
}
// runs `kind` in a worker (the page's own thread when none can start) with `args`: its answer
async function labRun(kind, args) {
  const module = await wasmModule();
  const here = async () => {
    if (!self.untessellatorLab) { if (!ONE) throw new Error('no worker could start'); (0, eval)(ONE.worker); }
    return self.untessellatorLab(kind, module, S.bytes.slice(), args);
  };
  let worker;
  try { worker = newWorker(); } catch { return here(); }
  lab.worker = worker;
  return new Promise((done, fail) => {
    worker.onmessage = (e) => { if (lab.worker === worker) labStop(); done(e.data); };
    worker.onerror = (e) => { e.preventDefault?.(); labStop(); here().then(done, fail); };
    worker.postMessage({ kind, bytes: S.bytes.slice(), module, ...args });
  });
}

// Planes (PD): the plane detection alone, each plane found its own colour, the facets on none grey
$('labPlanes').addEventListener('click', async () => {
  if (!S.bytes) return;
  const v = parseFloat($('tol').value), tol = Number.isFinite(v) && v > 0 ? v : 0;
  $('labPlanes').disabled = true;
  labStatus(`Detecting planes (PD) on ${S.file.name}…`, 'busy');
  let out;
  try { out = await labRun('planes', { tol }); } catch (err) { out = { error: err.message ?? String(err) }; }
  $('labPlanes').disabled = false;
  if (out.error) { labStatus(`Planes (PD) failed: ${out.error}`, 'error'); return; }
  showPlanes(new Uint32Array(out.owner), out.info, out.secs);
});
// Debug mode's Paint: the painting decision by decision (debugger.js; served pages only: the debug module is not in the
// one-file page)
async function debug() {
  $('paint').disabled = true;
  try {
    const { start } = await import('./debugger.js');
    // the mode bar's views, each at the decision selected (Groups when the Mesh is shown)
    const view = S.mode === 'mesh' ? 'group' : S.mode;
    const views = { typeColor, VERDICTS, heatAt, HEAT, HEAT_STOPS, NO_SURFACE };
    const opened = () => { for (const b of modeButtons) b.disabled = false; pressMode(view); };
    await start({ THREE, $, S, labRun, labMesh, labPanel, labStatus, labRoot, renderer, camera, controls, planeColor, PREVIEW, lab, views, view, opened, cloudPoints, wideSegments, stage: $('drop') });
    lab.view = 'debug';
  } catch (err) { labStatus(`Debugger failed: ${err.message ?? err}`, 'error'); }
  $('paint').disabled = !S.bytes;
}
// a colour for plane `i`: hues apart by the golden angle
const planeColor = (i) => new THREE.Color().setHSL((i * 0.618033988749895) % 1, 0.62, 0.55, THREE.SRGBColorSpace);
// an experiment's view of the mesh: each facet coloured by its plane (`owner`; none: all grey), the mesh's edges as the
// Edges toggle says; in place of the last experiment's view, the painting hidden. False (and said) when the preview's
// facets are not the detection's
function labMesh(owner, what) {
  const geo = facetsGeometry();
  const n = geo.getAttribute('position').count / 3;
  if (owner && n !== owner.length) { labStatus(`${what}: the preview has ${n} facets, the detection ${owner.length}: not shown.`, 'error'); return false; }
  const colors = new Float32Array(n * 9), c = new THREE.Color();
  for (let f = 0; f < n; f++) {
    c.copy(!owner || owner[f] === 0xffffffff ? PREVIEW : planeColor(owner[f]));
    for (let k = 0; k < 3; k++) colors.set([c.r, c.g, c.b], f * 9 + k * 3);
  }
  geo.setAttribute('color', new THREE.BufferAttribute(colors, 3));
  if (lab.view) labClear();
  const mesh = new THREE.Mesh(geo, new THREE.MeshStandardMaterial({ vertexColors: true, flatShading: true, side: THREE.DoubleSide, roughness: 0.7 }));
  mesh.material.polygonOffset = true; mesh.material.polygonOffsetFactor = 2; mesh.material.polygonOffsetUnits = 4;
  labRoot.add(mesh);
  const lines = new THREE.LineSegments(new THREE.WireframeGeometry(geo), new THREE.LineBasicMaterial({ color: 0x000000, transparent: true, opacity: 0.35 }));
  lines.raycast = () => {}; lines.userData.edges = true; lines.visible = $('edges').checked;
  labRoot.add(lines);
  if (!root.children.length) frame(labRoot);
  root.visible = false;
  $('labClear').disabled = false;
  for (const b of modeButtons) b.setAttribute('aria-pressed', 'false');
  return true;
}
function labPanel(title, html) {
  $('labPanel').innerHTML = html + '<div class="small" style="margin-top:8px">Experimental. Clear, or any view above, goes back.</div>';
  $('labPanel').hidden = false;
  $('side').classList.add('lab-on');
  $('side-title').textContent = title;
  sidePanel(true);
}
const swatch = (col) => `<span class="sw" style="background:${typeof col === 'string' ? col : '#' + col.getHexString(THREE.SRGBColorSpace)}"></span>`;
function showPlanes(owner, info, secs) {
  if (!labMesh(owner, 'Planes (PD)')) return;
  lab.view = 'planes';
  // the side panel: what was found, the largest planes first
  const pct = (a, b) => `${(100 * a / Math.max(1, b)).toFixed(1)}%`;
  const num = (x) => (x == null ? '–' : Number(x).toPrecision(3));
  const top = info.list.slice(0, 15).map((p, i) => `${swatch(planeColor(i))}<span>plane ${i + 1} <span class="small">(${p.normal.map((x) => x.toFixed(2)).join(', ')})</span></span><span>${p.facets}</span>`).join('');
  labPanel('Planes (PD)', `<div class="small">${info.planes} planes holding ${info.held} of ${info.free} facets (${pct(info.held, info.free)}); the rest grey.
    Point tolerance ${num(info.tol)} mm (${num(info.tolRel)} of the diagonal, ${info.tolGiven ? 'as given' : info.fromBends ? "the bends'" : 'the default'}).
    Detection ${info.seconds == null ? '' : info.seconds.toFixed(2) + ' s'}${info.tolSeconds ? `, the tolerance ${info.tolSeconds.toFixed(2)} s` : ''}; ${secs.toFixed(2)} s in all.</div>
    <div class="key">${top}</div>${info.list.length > 15 ? `<div class="small">and ${info.list.length - 15} more</div>` : ''}`);
  labStatus(`Planes (PD): ${info.planes} planes, ${pct(info.held, info.free)} of the facets, in ${secs.toFixed(2)} s.`);
}
$('labClear').addEventListener('click', labClear);

// Fields (PF): the potential fields from the edges (ED) as walls: each facet coloured by its jumps to the nearest wall
// or its distance to one (the panel switches), on the heat ramp from the walls (blue) to the farthest (red)
$('labFields').addEventListener('click', async () => {
  if (!S.bytes) return;
  const args = edgeArgs();
  $('labFields').disabled = true;
  labStatus(`Making the potential fields (PF) from the edges (ED)${args.withPlanes ? ' and planes (PD)' : ''} of ${S.file.name}…`, 'busy');
  let out;
  try { out = await labRun('fields', args); } catch (err) { out = { error: err.message ?? String(err) }; }
  $('labFields').disabled = false;
  if (out.error) { labStatus(`Fields (PF) failed: ${out.error}`, 'error'); return; }
  lab.fields = { fields: new DataView(out.fields), edges: out.edges, owner: args.withPlanes ? new Uint32Array(out.owner) : null, info: out.info, secs: out.secs, which: lab.fields?.which ?? 'jumps', walls: lab.fields?.walls ?? true };
  showFields();
});
// a plane's facets, left out of the fields: near white
const ON_PLANE = new THREE.Color(0xf4f3f7);
// the heat ramp at `x` in 0..1
function rampAt(x, out) {
  const t = Math.min(HEAT_RGB.length - 1, Math.max(0, x * (HEAT_RGB.length - 1)));
  const i = Math.min(HEAT_RGB.length - 2, Math.floor(t));
  return out.copy(HEAT_RGB[i]).lerp(HEAT_RGB[i + 1], t - i);
}
function showFields() {
  const F = lab.fields, info = F.info, n = F.fields.byteLength / 8;
  if (!labMesh(null, 'Fields (PF)')) return;
  lab.view = 'fields';
  // each facet's colour: its field over the largest; grey where no wall is reached
  const mesh = labRoot.children.find((o) => o.isMesh);
  if (mesh.geometry.getAttribute('position').count / 3 !== n) { labStatus(`Fields (PF): the preview has ${mesh.geometry.getAttribute('position').count / 3} facets, the fields ${n}: not shown.`, 'error'); return; }
  const jumps = F.which === 'jumps', top = jumps ? Math.max(1, info.maxJumps) : Math.max(1e-12, info.maxDistance);
  const colors = mesh.geometry.getAttribute('color'), c = new THREE.Color();
  for (let f = 0; f < n; f++) {
    const j = F.fields.getUint32(f * 8, true), d = F.fields.getFloat32(f * 8 + 4, true);
    if (F.owner && F.owner[f] !== 0xffffffff) c.copy(ON_PLANE);
    else if (j === 0xffffffff || !Number.isFinite(d)) c.copy(PREVIEW);
    else rampAt((jumps ? j : d) / top, c);
    for (let k = 0; k < 3; k++) colors.setXYZ(f * 3 + k, c.r, c.g, c.b);
  }
  colors.needsUpdate = true;
  // the colours lit partly by themselves, so a field reads the same on a facet turned from the light (the shading
  // still shows the shape)
  mesh.material.onBeforeCompile = (shader) => {
    shader.fragmentShader = shader.fragmentShader.replace('#include <emissivemap_fragment>', '#include <emissivemap_fragment>\n\ttotalEmissiveRadiance += 0.6 * vColor;');
  };
  mesh.material.customProgramCacheKey = () => 'field-glow';
  mesh.material.needsUpdate = true;
  // the walls, bold, as the edge detection found them
  if (F.walls) {
    const { pos, col } = edgeSegments(F.edges);
    labRoot.add(wideSegments(pos, new THREE.Color(0x111114), EDGE_HALO, 1));
    labRoot.add(wideSegments(pos, col, EDGE_WIDTH, 2));
  }
  const e = info.edges, p = e.planes;
  const fmt = (x) => Number(x).toPrecision(3);
  const stops = HEAT_STOPS.map((h, i) => `<span>${jumps ? Math.round(top * i / (HEAT_STOPS.length - 1)) : fmt(top * i / (HEAT_STOPS.length - 1))}</span>`).join('');
  labPanel('Fields (PF)', `<div class="seg lab-seg"><button data-field="jumps" aria-pressed="${jumps}">Jumps</button><button data-field="distance" aria-pressed="${!jumps}">Distance</button>
      <label class="small"><input type="checkbox" id="labWalls" ${F.walls ? 'checked' : ''}> walls</label></div>
    <div class="small">${jumps ? 'Jumps: the fewest steps from facet to neighbouring facet to a facet a wall bounds (0 on one).' : "Distance (mm): the shortest way along the surface to a wall, from the facet's centroid, centroid to centroid."}</div>
    <div class="ramp" style="background:linear-gradient(90deg,${HEAT_STOPS.join(',')})"></div><div class="ramp-labels">${stops}</div>
    <div class="key">${swatch('#' + PREVIEW.getHexString(THREE.SRGBColorSpace))}<span>No wall reached</span><span>${info.triangles - info.reached - info.onPlanes}</span>
      ${F.owner ? `${swatch('#' + ON_PLANE.getHexString(THREE.SRGBColorSpace))}<span>On a plane (PD): left out</span><span>${info.onPlanes}</span>` : ''}</div>
    <div class="small" style="margin-top:8px">${info.walls} walls: the edges (ED) whose facets turn apart by ${e.minAngle}° or more, the open edges${p ? `, and the outlines of ${p.planes} planes (PD)` : ''}.
    The largest: ${info.maxJumps} jumps, ${fmt(info.maxDistance)} mm (${fmt(info.maxDistance / info.diagonal)} of the diagonal).
    The fields ${info.seconds == null ? '' : info.seconds.toFixed(2) + ' s'}, the edges ${e.seconds == null ? '' : e.seconds.toFixed(2) + ' s'}${p?.seconds != null ? `, the planes ${p.seconds.toFixed(2)} s` : ''}; ${F.secs.toFixed(2)} s in all.</div>`);
  for (const b of document.querySelectorAll('#labPanel [data-field]')) b.addEventListener('click', () => { F.which = b.dataset.field; showFields(); });
  $('labWalls').addEventListener('change', (ev) => { F.walls = ev.target.checked; showFields(); });
  labStatus(`Fields (PF): ${info.reached} of ${info.triangles} facets reached from ${info.walls} walls${F.owner ? `, ${info.onPlanes} on planes left out` : ''}; at most ${info.maxJumps} jumps, ${fmt(info.maxDistance)} mm; in ${F.secs.toFixed(2)} s.`);
}

// Edges (ED): the edge detection, with the planes (PD) first or not: the edges drawn over the mesh by what they are
const EDGE_KINDS = [
  { bits: 1, test: (k) => (k & 3) === 1, color: '#ff2a1f', name: 'Crease (facets turn apart by the angle or more)' },
  { bits: 2, test: (k) => (k & 3) === 2, color: '#00b7ff', name: "A plane's outline, no crease" },
  { bits: 3, test: (k) => (k & 3) === 3, color: '#ffe100', name: "Both: a crease on a plane's outline" },
  { bits: 4, test: (k) => (k & 4) !== 0 && (k & 3) === 0, color: '#ff8c00', name: 'Open: one facet alone (the mesh ends)' },
];
// the edges' widths (pixels): each drawn bold in its colour over a dark halo, so it stands out on any facet's colour
const EDGE_WIDTH = 3.5, EDGE_HALO = 7;
// segments `pos` (six numbers each), coloured `col` (one colour: a THREE.Color; else six numbers a segment), `width`
// pixels wide, drawn after the mesh
function wideSegments(pos, col, width, order) {
  const geo = new LineSegmentsGeometry().setPositions(pos);
  if (!(col instanceof THREE.Color)) geo.setColors(col);
  const mat = new LineMaterial({ linewidth: width, vertexColors: !(col instanceof THREE.Color), color: col instanceof THREE.Color ? col : 0xffffff, worldUnits: false });
  mat.resolution.set(view.clientWidth, view.clientHeight);
  // a halo (one colour, drawn first) writes no depth: the coloured lines drawn after it are never hidden by it
  if (col instanceof THREE.Color) mat.depthWrite = false;
  wideLines.add(mat);
  const lines = new LineSegments2(geo, mat);
  lines.raycast = () => {};
  lines.renderOrder = order;
  lines.userData.wide = mat;
  return lines;
}
// the edge detection's arguments, from the bar: the point tolerance (0: the bends'), with the planes, the crease angle
function edgeArgs() {
  const v = parseFloat($('tol').value), tol = Number.isFinite(v) && v > 0 ? v : 0;
  const a = parseFloat($('labAngle').value), minAngle = Number.isFinite(a) && a > 0 ? a : 30;
  return { tol, withPlanes: $('labWithPlanes').checked, minAngle };
}
$('labEdges').addEventListener('click', async () => {
  if (!S.bytes) return;
  const { tol, withPlanes, minAngle } = edgeArgs();
  $('labEdges').disabled = true;
  labStatus(`Detecting edges (ED)${withPlanes ? ', the planes (PD) first' : ''} on ${S.file.name}…`, 'busy');
  let out;
  try { out = await labRun('edges', { tol, withPlanes, minAngle }); } catch (err) { out = { error: err.message ?? String(err) }; }
  $('labEdges').disabled = false;
  if (out.error) { labStatus(`Edges (ED) failed: ${out.error}`, 'error'); return; }
  showEdges(out.edges, withPlanes ? new Uint32Array(out.owner) : null, out.info, out.secs);
});
// the edges (28 bytes each: their ends, six f32, then what they are) as wide segments: their ends, and a colour each by
// its kind; with the count of each kind
function edgeSegments(buffer) {
  const dv = new DataView(buffer), n = buffer.byteLength / 28;
  const pos = new Float32Array(n * 6), col = new Float32Array(n * 6), c = new THREE.Color(), counts = EDGE_KINDS.map(() => 0);
  for (let i = 0; i < n; i++) {
    for (let j = 0; j < 6; j++) pos[i * 6 + j] = dv.getFloat32(i * 28 + j * 4, true);
    const at = Math.max(0, EDGE_KINDS.findIndex((k) => k.test(dv.getUint32(i * 28 + 24, true))));
    counts[at]++;
    c.set(EDGE_KINDS[at].color);
    col.set([c.r, c.g, c.b, c.r, c.g, c.b], i * 6);
  }
  return { pos, col, counts };
}
function showEdges(buffer, owner, info, secs) {
  if (!labMesh(owner, 'Edges (ED)')) return;
  lab.view = 'edges';
  // each edge's ends and its colour by what it is
  const { pos, col, counts } = edgeSegments(buffer);
  // the halo first, then the colours over it
  labRoot.add(wideSegments(pos, new THREE.Color(0x111114), EDGE_HALO, 1));
  labRoot.add(wideSegments(pos, col, EDGE_WIDTH, 2));
  const p = info.planes;
  const key = EDGE_KINDS.map((k, i) => `${swatch(k.color)}<span>${k.name}</span><span>${counts[i]}</span>`).join('');
  labPanel('Edges (ED)', `<div class="small">${info.edges} edges of ${info.triangles} facets: every edge whose facets turn apart by ${info.minAngle}° or more,
    every open edge${p ? `, and the outlines of ${p.planes} planes (PD, point tolerance ${Number(p.tol).toPrecision(3)} mm, ${p.tolGiven ? 'as given' : p.fromBends ? "the bends'" : 'the default'})` : ' (no planes: tick “with planes” for their outlines)'}.
    Detection ${info.seconds == null ? '' : info.seconds.toFixed(2) + ' s'}${p?.seconds != null ? `, the planes ${p.seconds.toFixed(2)} s` : ''}; ${secs.toFixed(2)} s in all.</div>
    <div class="key">${key}</div>${p ? '<div class="small" style="margin-top:6px">The facets coloured by their plane; on none, grey.</div>' : ''}`);
  labStatus(`Edges (ED): ${info.edges} edges (${info.creases} creases${p ? `, ${info.outlines} on planes' outlines` : ''}, ${info.open} open), in ${secs.toFixed(2)} s.`);
}

// started: the status says so (until now it read "Starting…", from the page)
status('Ready: open an STL or OpenCTM file.');
