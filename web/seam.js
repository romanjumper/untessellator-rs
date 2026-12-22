// The mesh as the Barriers state (barriers.js) reads it, and the seam lines drawn on it. No page, no three.js: plain
// typed arrays in, plain data out, so that Node imports it too.
//
// The facets' corners (three a facet, in the painting's order) are welded into vertices by their exact coordinates;
// each pair of welded corners along a facet's side is an edge, with its facets (one, two, or more) and its fold, the
// angle between its two facets' normals. A crease is an edge folding CREASE_DEG or more, or one without exactly two
// facets: the painter sees those. A seam line is a border the user draws where two surfaces meet smoothly, which the
// painter cannot see as a crease: a chain of mesh edges, from welded vertex to welded vertex, so that it can be handed
// to the painter later as a barrier between facets.
//
// A seam line is a list of base edges (mesh edges the user clicked: the line takes each of them, not one beside it),
// each perhaps flagged as a stop. One base edge is a line already. Between two base edges one after the other it takes
// the cheapest way over the mesh's edges (route: length, turning and edges folding unlike the line cost more),
// whatever a curve would say: that is what the base edges are for. Past its last base edge it is tracked forward and
// past its first backward (extend): one vertex at a
// time, a curve fitted to the line's last vertices (a straight line, or the circle through them; where the line left
// such a piece at its last vertex, the circle going on from the piece's end with its tangent) and extended past the
// end, the edge whose far vertex lies nearest the curve's way on taken, near ties broken by the edge folding most like
// the line. A tracked end stops at a crease, at a vertex of its own line (it met itself), where no edge continues the
// curve, or where two do alike; a flagged first or last base edge is an end, not tracked past. Another seam line stops
// nothing: lines cross.

// an edge folding this much or more (degrees) is a crease
export const CREASE_DEG = 30;

// ── tracking ────────────────────────────────────────────────────────────────
// A candidate edge's deviation: the angle (degrees) between it and the nearest way on the fitted curve allows from the
// end vertex: the chord the curve would take over the edge's length, or any chord turning less in the curve's plane,
// down to its tangent (the curve may straighten at any vertex: an arc into a line; its edges may then be of any
// length). On a border the tessellation follows, the next edge lies on the curve (its deviation is the coordinates'
// rounding, far under a degree); the edges inside a face leave it at a triangle's angles.
// No edge within this of the curve's way on: the line stops ("no edge continues the line"). A smooth border's chords
// turn by what the fit predicts; past 15° an edge is no continuation of a curve fitted to the last few vertices.
export const DEV_MAX_DEG = 15;
// the first step from a seed edge has no curve yet, only the edge's direction: a coarse arc's chord may turn up to this
// (a circle in 12 chords turns 30° a chord)
export const DEV_FIRST_DEG = 35;
// two candidates are near-tied when the second deviates less than TIE_RATIO x the first + TIE_DEG: neither the curve
// says which (a 1° margin for the fit's own error on a curve that is no circle)
export const TIE_RATIO = 2, TIE_DEG = 1;
// near ties go to the edge folding most like the line, when its fold is nearer the line's by at least a quarter of the
// line's fold (and FOLD_NOISE_DEG): a seam's edges fold alike, the edges inside a plane not at all, those across a
// curved face's strips by a whole strip's angle
export const FOLD_TIE_FRAC = 0.25, FOLD_NOISE_DEG = 0.1;
// a candidate within this of the curve lies on it: of two such, the shorter is the next vertex along the curve (a
// border passes every vertex on it; the longer one skips one, as a chord across a face does)
export const ON_CURVE_DEG = 0.5;
// the curve is fitted to at most this many of the line's last vertices, within this many times its last edge's length
// (back along the line); fewer when they do not lie on one circle or line (the curve changed: a line into an arc)
export const FIT_COUNT = 6, FIT_SPAN = 12;
// the line's fold: the mean of its last this many edges' folds
export const FOLD_COUNT = 6;

// ── routing between base edges ────────────────────────────────────────────
// A route's cost: each edge's length x (1 + FOLD_COST x how unlike the line's it folds, 0 to 1: the difference over the
// line's fold, at least FOLD_FLOOR_DEG), + TURN_COST mean edge lengths for each radian it turns at a vertex. An edge
// folding unlike the seam costs four times its length: a border is followed rather than cut across a face.
export const FOLD_COST = 3, TURN_COST = 1, FOLD_FLOOR_DEG = 1;
// a route explores only vertices whose distances to its two ends add up to at most ROUTE_REACH x the ends' distance +
// ROUTE_SLACK mean edge lengths (an ellipse about them), and at most ROUTE_STATES directed edges: it cannot wander over
// the whole mesh
export const ROUTE_REACH = 2.5, ROUTE_SLACK = 4, ROUTE_STATES = 400000;

// why an end stopped, in words
export const REASONS = {
  crease: 'reached a crease',
  stop: 'stop edge',
  closed: 'met its other end (a loop)',
  self: 'met itself',
  none: 'no edge continues the line',
  ambiguous: 'two ways on',
  guard: 'length guard (a bug: as long as the mesh has edges)',
};

const now = () => (typeof performance !== 'undefined' ? performance.now() : Date.now());
const DEG = 180 / Math.PI;

// ── reading the mesh ────────────────────────────────────────────────────────
// `pos`: the facets' corners, nine numbers a facet. Returns the mesh as read: `n` facets, `V` vertices (`vx`, three
// float64 a vertex), `corner` (each corner's vertex), `E` edges (`ea` < `eb` their vertices; `ef`, `es`: two facets an
// edge and which side of each it is, side k running from corner k to corner k+1; -1 where none; `ecount` its facets,
// `extra` the facets past two of an edge of more), `fedge` (each facet side's edge, -1 for a side whose two corners
// are one vertex), `fold` (degrees; -1 where not known: a facet with no normal), `crease`, `creaseV` (the vertices on a
// crease), `vstart`/`vedge` (each vertex's edges), `meanLen`, `noise` (the coordinates' rounding), the counts, `secs`.
export function readMesh(pos) {
  const t0 = now();
  const n = Math.floor(pos.length / 9), nc = 3 * n;
  // the corners' coordinates as float32 bits, -0 as 0
  const cf = new Float32Array(3 * nc), bits = new Uint32Array(cf.buffer);
  let big = 0;
  for (let i = 0; i < 3 * nc; i++) {
    const x = pos[i];
    cf[i] = x === 0 ? 0 : x;
    const a = Math.abs(cf[i]);
    if (a > big && a < Infinity) big = a;
  }
  // welding: an open-addressing table of vertices by their three coordinates' bits
  let size = 2;
  while (size < 2 * nc) size *= 2;
  const mask = size - 1, table = new Int32Array(size).fill(-1);
  const corner = new Int32Array(nc), first = new Int32Array(nc);
  let V = 0;
  for (let c = 0; c < nc; c++) {
    const x = bits[3 * c], y = bits[3 * c + 1], z = bits[3 * c + 2];
    let h = (Math.imul(x, 0x9e3779b1) ^ Math.imul(y, 0x85ebca77) ^ Math.imul(z, 0xc2b2ae3d)) >>> 0;
    h = (h ^ (h >>> 15)) & mask;
    for (;;) {
      const t = table[h];
      if (t < 0) { table[h] = V; first[V] = c; corner[c] = V++; break; }
      const o = 3 * first[t];
      if (bits[o] === x && bits[o + 1] === y && bits[o + 2] === z) { corner[c] = t; break; }
      h = (h + 1) & mask;
    }
  }
  const vx = new Float64Array(3 * V);
  for (let v = 0; v < V; v++) for (let k = 0; k < 3; k++) vx[3 * v + k] = cf[3 * first[v] + k];

  // the edges: an open-addressing table by their two vertices
  const ea0 = new Int32Array(nc), eb0 = new Int32Array(nc), ef0 = new Int32Array(2 * nc).fill(-1), es0 = new Uint8Array(2 * nc), ec0 = new Uint16Array(nc);
  const fedge = new Int32Array(nc).fill(-1), extra = new Map();
  table.fill(-1);
  let E = 0;
  for (let f = 0; f < n; f++) {
    for (let k = 0; k < 3; k++) {
      const p = corner[3 * f + k], q = corner[3 * f + (k + 1) % 3];
      if (p === q) continue;
      const a = p < q ? p : q, b = p < q ? q : p;
      let h = (Math.imul(a, 0x9e3779b1) ^ Math.imul(b, 0x85ebca77)) >>> 0;
      h = (h ^ (h >>> 15)) & mask;
      let e;
      for (;;) {
        const t = table[h];
        if (t < 0) { e = E++; table[h] = e; ea0[e] = a; eb0[e] = b; break; }
        if (ea0[t] === a && eb0[t] === b) { e = t; break; }
        h = (h + 1) & mask;
      }
      const cnt = ec0[e];
      if (cnt < 2) { ef0[2 * e + cnt] = f; es0[2 * e + cnt] = k; } else {
        if (!extra.has(e)) extra.set(e, []);
        extra.get(e).push([f, k]);
      }
      if (cnt < 65535) ec0[e] = cnt + 1;
      fedge[3 * f + k] = e;
    }
  }
  const ea = ea0.slice(0, E), eb = eb0.slice(0, E), ef = ef0.slice(0, 2 * E), es = es0.slice(0, 2 * E), ecount = ec0.slice(0, E);

  // the facets' normals (a facet too thin for one: none)
  const fn = new Float64Array(3 * n), fok = new Uint8Array(n);
  let degenerate = 0;
  for (let f = 0; f < n; f++) {
    const a = 3 * corner[3 * f], b = 3 * corner[3 * f + 1], c = 3 * corner[3 * f + 2];
    const ux = vx[b] - vx[a], uy = vx[b + 1] - vx[a + 1], uz = vx[b + 2] - vx[a + 2];
    const wx = vx[c] - vx[a], wy = vx[c + 1] - vx[a + 1], wz = vx[c + 2] - vx[a + 2];
    const nx = uy * wz - uz * wy, ny = uz * wx - ux * wz, nz = ux * wy - uy * wx;
    const l = Math.hypot(nx, ny, nz), side = Math.max(ux * ux + uy * uy + uz * uz, wx * wx + wy * wy + wz * wz);
    // twice the area against the longest side's square: under 1e-10, the normal is the coordinates' rounding
    if (!(l > 1e-10 * side) || !(l < Infinity)) { degenerate++; continue; }
    fn[3 * f] = nx / l; fn[3 * f + 1] = ny / l; fn[3 * f + 2] = nz / l; fok[f] = 1;
  }
  // the folds and the creases
  const fold = new Float32Array(E).fill(-1), crease = new Uint8Array(E), creaseV = new Uint8Array(V);
  let creases = 0, open = 0, over = 0, unknown = 0, lenSum = 0;
  for (let e = 0; e < E; e++) {
    const f0 = ef[2 * e], f1 = ef[2 * e + 1];
    if (ecount[e] === 2 && fok[f0] && fok[f1]) {
      const a = 3 * f0, b = 3 * f1;
      const cx = fn[a + 1] * fn[b + 2] - fn[a + 2] * fn[b + 1], cy = fn[a + 2] * fn[b] - fn[a] * fn[b + 2], cz = fn[a] * fn[b + 1] - fn[a + 1] * fn[b];
      fold[e] = Math.atan2(Math.hypot(cx, cy, cz), fn[a] * fn[b] + fn[a + 1] * fn[b + 1] + fn[a + 2] * fn[b + 2]) * DEG;
    } else if (ecount[e] === 2) unknown++;
    if (ecount[e] === 1) open++;
    if (ecount[e] > 2) over++;
    if (ecount[e] !== 2 || fold[e] >= CREASE_DEG) { crease[e] = 1; creaseV[ea[e]] = 1; creaseV[eb[e]] = 1; creases++; }
    lenSum += Math.hypot(vx[3 * eb[e]] - vx[3 * ea[e]], vx[3 * eb[e] + 1] - vx[3 * ea[e] + 1], vx[3 * eb[e] + 2] - vx[3 * ea[e] + 2]);
  }
  // each vertex's edges
  const vstart = new Int32Array(V + 1);
  for (let e = 0; e < E; e++) { vstart[ea[e] + 1]++; vstart[eb[e] + 1]++; }
  for (let v = 0; v < V; v++) vstart[v + 1] += vstart[v];
  const vedge = new Int32Array(2 * E), fill = vstart.slice(0, V);
  for (let e = 0; e < E; e++) { vedge[fill[ea[e]]++] = e; vedge[fill[eb[e]]++] = e; }
  // the coordinates' rounding: two float32 steps at the largest coordinate
  const noise = 2 * big * Math.pow(2, -23);
  return {
    n, V, E, vx, corner, ea, eb, ef, es, ecount, extra, fedge, fn, fok, fold, crease, creaseV, vstart, vedge,
    meanLen: E ? lenSum / E : 1, noise,
    counts: { facets: n, vertices: V, edges: E, creases, open, over, degenerate, unknown },
    // scratch for the router and the tracker, made once a mesh
    work: null,
    secs: (now() - t0) / 1000,
  };
}

// the edge between vertices a and b (-1: none)
export function edgeBetween(M, a, b) {
  for (let i = M.vstart[a]; i < M.vstart[a + 1]; i++) {
    const e = M.vedge[i];
    if ((M.ea[e] === b && M.eb[e] === a) || (M.eb[e] === b && M.ea[e] === a)) return e;
  }
  return -1;
}
const other = (M, e, v) => (M.ea[e] === v ? M.eb[e] : M.ea[e]);
const dist = (M, a, b) => Math.hypot(M.vx[3 * b] - M.vx[3 * a], M.vx[3 * b + 1] - M.vx[3 * a + 1], M.vx[3 * b + 2] - M.vx[3 * a + 2]);
const distTo = (M, a, p) => Math.hypot(M.vx[3 * a] - p[0], M.vx[3 * a + 1] - p[1], M.vx[3 * a + 2] - p[2]);

// facet f's side nearest point p (an edge; -1 for a facet with no sides)
export function nearestSide(M, f, p) {
  let best = -1, near = Infinity;
  for (let k = 0; k < 3; k++) {
    const e = M.fedge[3 * f + k];
    if (e < 0) continue;
    const a = 3 * M.ea[e], b = 3 * M.eb[e];
    const dx = M.vx[b] - M.vx[a], dy = M.vx[b + 1] - M.vx[a + 1], dz = M.vx[b + 2] - M.vx[a + 2];
    const l2 = dx * dx + dy * dy + dz * dz;
    let t = l2 > 0 ? ((p[0] - M.vx[a]) * dx + (p[1] - M.vx[a + 1]) * dy + (p[2] - M.vx[a + 2]) * dz) / l2 : 0;
    t = Math.max(0, Math.min(1, t));
    const d = Math.hypot(M.vx[a] + t * dx - p[0], M.vx[a + 1] + t * dy - p[1], M.vx[a + 2] + t * dz - p[2]);
    if (d < near) { near = d; best = e; }
  }
  return best;
}

// the scratch arrays of a mesh: stamps over vertices (the line's own, the route's ellipse) and
// over directed edges (the route's costs)
function work(M) {
  if (M.work) return M.work;
  M.work = {
    stamp: 0,
    line: new Int32Array(M.V), block: new Int32Array(M.V),
    cost: new Float64Array(2 * M.E).fill(Infinity), prev: new Int32Array(2 * M.E), seen: new Int32Array(2 * M.E),
  };
  return M.work;
}

// ── the curve fitted to a line's last vertices ──────────────────────────────
// `line`: vertices, its end last. What the line's end is known to run along, or null with fewer than two vertices:
//   { d }                a straight line (unit direction of travel): through three vertices or more, or (`first`) the
//                        two there are
//   { c, nrm, r }        a circle (centre, unit normal, radius): through four vertices or more, or (`joined`) through
//                        the last one from the end of the piece before it, with that piece's tangent there
//   { t, side, turn, k } three vertices on no line, nothing known before them (`open`): the last edge's direction, the
//                        unit vector across it the line turned to, by `turn` radians, and sin(turn) / the last edge
// Exported for ci/seam-check.mjs (which fit a failing end had).
export function fitEnd(M, line) {
  const m = line.length;
  if (m < 2) return null;
  const vx = M.vx, end = line[m - 1];
  const fit = pieceAt(M, line, m - 1);
  if (fit) return fit;
  const P = (v) => [vx[3 * v], vx[3 * v + 1], vx[3 * v + 2]];
  const b = P(line[m - 2]), c = P(end), bc = sub(c, b), lbc = Math.hypot(...bc);
  if (m >= 3 && lbc > 0) {
    const t = bc.map((x) => x / lbc);
    // the piece that ended one vertex back (the last vertex left it: a line into an arc, an arc into another): the
    // curve goes on from its end with its tangent there, so the circle with that tangent through the last vertex
    const before = pieceAt(M, line, m - 2);
    const ab = sub(b, P(line[m - 3])), lab = Math.hypot(...ab);
    const tb = before ? tangentAt(before, b, ab) : lab > 0 ? ab.map((x) => x / lab) : null;
    if (tb) {
      const across = sub(t, tb.map((x) => x * dot(t, tb))), sin = Math.hypot(...across), cos = dot(t, tb);
      // the last edge along that tangent (an arc into a line), or back on itself: its own direction
      if (!(sin > 1e-9) || !(cos > 0)) return { d: t, first: !before };
      const inward = across.map((x) => x / sin);
      if (before) {
        const r = lbc / (2 * sin);
        return { c: [0, 1, 2].map((i) => b[i] + r * inward[i]), nrm: unit(cross(tb, inward)), r, joined: true };
      }
      // nothing known before the three: the line may be an arc through them, an arc begun at the middle one, or a line
      // begun there
      const side = unit(sub(t.map((x) => x * cos), tb));
      return { t, side, turn: Math.atan2(sin, cos), k: sin / lbc, open: true };
    }
  }
  const a = 3 * line[m - 2], e = 3 * end;
  const d = [vx[e] - vx[a], vx[e + 1] - vx[a + 1], vx[e + 2] - vx[a + 2]], l = Math.hypot(...d) || 1;
  return { d: d.map((x) => x / l), first: true };
}
// the piece line[..j] ends on, when its last vertices tell: a straight line through three or more of them, a circle
// through four or more (three lie on a circle always); else null. The window: back from j while within FIT_COUNT
// vertices and FIT_SPAN x the last edge
function pieceAt(M, line, j) {
  if (j < 2) return null;
  let from = j - 1, along = dist(M, line[j - 1], line[j]);
  const last = along;
  while (from > 0 && j + 1 - from < FIT_COUNT) {
    const step = dist(M, line[from - 1], line[from]);
    if (along + step > FIT_SPAN * last) break;
    along += step; from--;
  }
  for (; from <= j - 2; from++) {
    const fit = fitThrough(M, line, from, j);
    if (fit && (fit.d || j - from >= 3)) return fit;
  }
  return null;
}
// a piece's unit tangent at its point p, the way of `along`
function tangentAt(fit, p, along) {
  if (fit.d) return fit.d;
  const t = unit(cross(fit.nrm, sub(p, fit.c)));
  return dot(t, along) < 0 ? t.map((x) => -x) : t;
}
// the line or circle through line[i..j]'s first, middle and last vertices, when all of them lie on it within the
// coordinates' rounding (and a millionth of the window's length); else null
function fitThrough(M, line, i, j) {
  const vx = M.vx, P = (k) => [vx[3 * line[k]], vx[3 * line[k] + 1], vx[3 * line[k] + 2]];
  const a = P(i), b = P((i + j) >> 1), c = P(j);
  const ac = sub(c, a), span = Math.hypot(...ac);
  if (!(span > 0)) return null;
  const tol = Math.max(16 * M.noise, 1e-6 * span);
  const d = ac.map((x) => x / span);
  // straight: every vertex within tol of the line through the first and the last
  let straight = true;
  for (let k = i; k <= j && straight; k++) { const p = sub(P(k), a), t = dot(p, d); if (Math.hypot(p[0] - t * d[0], p[1] - t * d[1], p[2] - t * d[2]) > tol) straight = false; }
  if (straight) return { d };
  const ab = sub(b, a), n = cross(ab, ac), nn = dot(n, n);
  if (!(nn > 0)) return null;
  // the circle through a, b, c: its centre a + (|ab|^2 (ac x n) + |ac|^2 (n x ab)) / (2 |n|^2)
  const u = cross(ac, n), w = cross(n, ab), s1 = dot(ab, ab), s2 = dot(ac, ac);
  const ctr = [a[0] + (s1 * u[0] + s2 * w[0]) / (2 * nn), a[1] + (s1 * u[1] + s2 * w[1]) / (2 * nn), a[2] + (s1 * u[2] + s2 * w[2]) / (2 * nn)];
  const r = Math.hypot(...sub(a, ctr)), nl = Math.sqrt(nn), nrm = n.map((x) => x / nl);
  if (!(r > 0) || !(r < Infinity)) return null;
  for (let k = i; k <= j; k++) {
    const p = sub(P(k), ctr), h = dot(p, nrm), q = [p[0] - h * nrm[0], p[1] - h * nrm[1], p[2] - h * nrm[2]];
    if (Math.abs(h) > tol || Math.abs(Math.hypot(...q) - r) > tol) return null;
  }
  return { c: ctr, nrm, r };
}
const sub = (a, b) => [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
const angle = (a, b) => Math.atan2(Math.hypot(...cross(a, b)), dot(a, b)) * DEG;

// How far (degrees) an edge from the end vertex v (the line coming from u) in direction `dir`, of length L, lies from
// the ways on the fit allows. A straight line: its direction. A circle: any chord from its tangent at v (the curve
// straightens there: an arc into a line) to its own chord of length L (it goes on), all in its plane. Three vertices
// with nothing known before them: from straight on along the last edge (a line begun at the middle one) to the chord
// of the arc begun there with the edge before as its tangent (the circle through the three lies between).
function deviation(M, fit, u, v, dir, L) {
  if (fit.d) return angle(dir, fit.d);
  let t, side, most;
  if (fit.open) { t = fit.t; side = fit.side; most = fit.turn + Math.asin(Math.min(1, L * fit.k)); } else {
    const p = [M.vx[3 * v], M.vx[3 * v + 1], M.vx[3 * v + 2]], rv = sub(p, fit.c);
    t = tangentAt(fit, p, sub(p, [M.vx[3 * u], M.vx[3 * u + 1], M.vx[3 * u + 2]]));
    side = unit(rv.map((x) => -x));
    // a chord of length L turns from the tangent by half the angle it spans
    most = Math.asin(Math.min(1, L / (2 * fit.r)));
  }
  const q = Math.min(Math.max(Math.atan2(dot(dir, side), dot(dir, t)), 0), most);
  return angle(dir, [0, 1, 2].map((i) => Math.cos(q) * t[i] + Math.sin(q) * side[i]));
}

// the line's fold: the mean of its last FOLD_COUNT known folds (-1: none known)
function lineFold(M, edges) {
  let s = 0, k = 0;
  for (let i = edges.length - 1; i >= 0 && k < FOLD_COUNT; i--) { const f = edges[i] >= 0 ? M.fold[edges[i]] : -1; if (f >= 0) { s += f; k++; } }
  return k ? s / k : -1;
}

// ── tracking ────────────────────────────────────────────────────────────────
// One step's choice at the end of `line` (its edges `edges`): { e, w } the edge taken and its far vertex, or { stop }
// with the reason. Exported for the tests (`why` the candidates weighed).
export function choose(M, line, edges) {
  const m = line.length, v = line[m - 1], u = line[m - 2];
  const fit = fitEnd(M, line);
  const limit = fit.first ? DEV_FIRST_DEG : DEV_MAX_DEG;
  const lf = lineFold(M, edges);
  const cands = [];
  for (let i = M.vstart[v]; i < M.vstart[v + 1]; i++) {
    const e = M.vedge[i], w = other(M, e, v);
    if (w === u) continue;
    const L = dist(M, v, w);
    if (!(L > 0)) continue;
    const dir = [M.vx[3 * w] - M.vx[3 * v], M.vx[3 * w + 1] - M.vx[3 * v + 1], M.vx[3 * w + 2] - M.vx[3 * v + 2]];
    const dev = deviation(M, fit, u, v, dir, L);
    const f = M.fold[e];
    cands.push({ e, w, L, dev, fd: f >= 0 && lf >= 0 ? Math.abs(f - lf) : null });
  }
  cands.sort((a, b) => a.dev - b.dev);
  if (!cands.length || cands[0].dev > limit) return { stop: 'none', cands };
  const best = cands[0];
  // the candidates the curve does not tell apart: within the limit and near the best one
  const near = cands.filter((c) => c.dev <= limit && c.dev <= TIE_RATIO * best.dev + TIE_DEG);
  if (near.length === 1) return { e: best.e, w: best.w, cands };
  // near ties: the edge folding most like the line, when that is clear
  const foldTie = Math.max(FOLD_NOISE_DEG, FOLD_TIE_FRAC * Math.max(lf, 0));
  let tied = near;
  if (near.every((c) => c.fd !== null)) {
    const byFold = [...near].sort((a, b) => a.fd - b.fd);
    if (byFold[1].fd - byFold[0].fd >= foldTie) return { e: byFold[0].e, w: byFold[0].w, cands, by: 'fold' };
    tied = byFold.filter((c) => c.fd - byFold[0].fd < foldTie);
    if (tied.length === 1) return { e: tied[0].e, w: tied[0].w, cands, by: 'fold' };
  }
  // still tied: on the curve, the nearest vertex along it; one on it and the others off, that one
  const on = tied.filter((c) => c.dev <= ON_CURVE_DEG);
  if (on.length >= 1 && (on.length === tied.length || on.length === 1)) {
    const pick = on.reduce((a, b) => (b.L < a.L ? b : a));
    return { e: pick.e, w: pick.w, cands, by: 'on the curve' };
  }
  return { stop: 'ambiguous', cands };
}

// `line` (vertices, its end last) and `edges` (between them) extended in place from its end until it stops; `stopAt(v)`
// says why it stops at vertex v (a crease; null: it does not). The line's vertices are stamped in
// `W.line` with `mark`. Returns the reason.
function extend(M, line, edges, stopAt, mark) {
  const W = work(M);
  for (let steps = 0; ; steps++) {
    const v = line[line.length - 1];
    const why = stopAt(v);
    if (why) return why;
    if (line.length > 2 && v === line[0]) return 'closed';
    if (steps > M.E) return 'guard';
    const c = choose(M, line, edges);
    if (c.stop) return c.stop;
    // a vertex of its own line: the end stops there (its other end: a loop)
    if (W.line[c.w] === mark && c.w !== line[0]) { line.push(c.w); edges.push(c.e); return 'self'; }
    line.push(c.w); edges.push(c.e);
    W.line[c.w] = mark;
  }
}

// ── routing ─────────────────────────────────────────────────────────────────
// The cheapest way from vertex a to vertex b over the mesh's edges ({ verts: a..b, cost }), or null: a shortest-path search over
// directed edges, the cost as said at FOLD_COST; `ref` the line's fold (-1: not known, no fold cost), `inDir` the
// direction the line arrives at a in (null: none, no turning cost for the first edge), `blocked(v)` a vertex the route
// may not pass through (it may start or end on one).
export function route(M, a, b, ref, inDir, blocked) {
  if (a === b) return { verts: [a], cost: 0 };
  const W = work(M), vx = M.vx;
  const reach = ROUTE_REACH * dist(M, a, b) + ROUTE_SLACK * M.meanLen;
  W.stamp++;
  const st = W.stamp;
  // within the ellipse: stamped as tested (block = st: in, -st: out)
  const inside = (v) => {
    if (W.block[v] === st) return true;
    if (W.block[v] === -st) return false;
    const ok = dist(M, v, a) + dist(M, v, b) <= reach;
    W.block[v] = ok ? st : -st;
    return ok;
  };
  const floor = Math.max(ref, FOLD_FLOOR_DEG);
  const edgeCost = (e, L) => {
    if (ref < 0) return L;
    const f = M.fold[e];
    const unlike = f < 0 ? 0.5 : Math.min(1, Math.abs(f - ref) / floor);
    return L * (1 + FOLD_COST * unlike);
  };
  const turn = (d0, d1) => (d0 ? TURN_COST * M.meanLen * angle(d0, d1) / DEG : 0);
  const dirOf = (p, q) => { const d = [vx[3 * q] - vx[3 * p], vx[3 * q + 1] - vx[3 * p + 1], vx[3 * q + 2] - vx[3 * p + 2]], l = Math.hypot(...d) || 1; return d.map((x) => x / l); };
  // directed edge s = 2e + (0: ea to eb, 1: eb to ea); a binary heap of [cost, s]
  const heapC = [], heapS = [], touched = [];
  const push = (c, s) => {
    let i = heapC.length; heapC.push(c); heapS.push(s);
    while (i > 0) { const p = (i - 1) >> 1; if (heapC[p] <= c) break; heapC[i] = heapC[p]; heapS[i] = heapS[p]; i = p; }
    heapC[i] = c; heapS[i] = s;
  };
  const pop = () => {
    const c = heapC[0], s = heapS[0], lc = heapC.pop(), ls = heapS.pop();
    if (heapC.length) {
      let i = 0;
      for (;;) {
        const l = 2 * i + 1, r = l + 1;
        let m = i, mc = lc;
        if (l < heapC.length && heapC[l] < mc) { m = l; mc = heapC[l]; }
        if (r < heapC.length && heapC[r] < mc) { m = r; mc = heapC[r]; }
        if (m === i) break;
        heapC[i] = heapC[m]; heapS[i] = heapS[m]; i = m;
      }
      heapC[i] = lc; heapS[i] = ls;
    }
    return [c, s];
  };
  const head = (s) => (s & 1 ? M.ea[s >> 1] : M.eb[s >> 1]);
  const tail = (s) => (s & 1 ? M.eb[s >> 1] : M.ea[s >> 1]);
  const relax = (s, c, from) => {
    if (W.seen[s] !== st) { W.seen[s] = st; W.cost[s] = Infinity; touched.push(s); }
    if (c < W.cost[s]) { W.cost[s] = c; W.prev[s] = from; push(c, s); }
  };
  for (let i = M.vstart[a]; i < M.vstart[a + 1]; i++) {
    const e = M.vedge[i], w = other(M, e, a);
    if (!inside(w)) continue;
    const s = 2 * e + (M.ea[e] === a ? 0 : 1), L = dist(M, a, w);
    relax(s, edgeCost(e, L) + turn(inDir, dirOf(a, w)), -1);
  }
  let found = -1, states = 0;
  while (heapC.length) {
    const [c, s] = pop();
    if (c > W.cost[s]) continue;
    const v = head(s);
    if (v === b) { found = s; break; }
    if (++states > ROUTE_STATES) break;
    if (blocked(v)) continue;
    const d0 = dirOf(tail(s), v);
    for (let i = M.vstart[v]; i < M.vstart[v + 1]; i++) {
      const e = M.vedge[i];
      if (e === s >> 1) continue;
      const w = other(M, e, v);
      if (w === a || !inside(w)) continue;
      const L = dist(M, v, w);
      relax(2 * e + (M.ea[e] === v ? 0 : 1), c + edgeCost(e, L) + turn(d0, dirOf(v, w)), s);
    }
  }
  if (found < 0) return null;
  const out = [];
  for (let s = found; s >= 0; s = W.prev[s]) out.push(head(s));
  out.push(a);
  return { verts: out.reverse(), cost: W.cost[found] };
}

// ── the lines ───────────────────────────────────────────────────────────────
// A line runs through its base edges in order, each of them an edge of the line itself (not a vertex it passes: the
// line takes that very edge), routed from the end of one to the start of the next, and is tracked on past its last
// base edge (forward) and back past its first (backward), each end until its own stop. One base edge is a line already:
// it is tracked both ways from it. A stop flag makes a base edge an end: the line is not tracked back past a flagged
// first one, nor on past a flagged last one; a flag on a base edge between two others has no effect (said: `idle`).
// An end that comes to a vertex of its own line stops there ('closed' at the line's other end, 'self' elsewhere); a
// route never passes a vertex of its line twice (`crossing`: where the base edges would force it).
// Which way a base edge is run: the first two, the way round of each that makes the route between them cheapest (the
// turn into the second counted); each one after, the cheaper end to come to it at.
// Every line of `model` ({ lines: [{ id, bases: [{ e, stop }] }] }) as it runs on mesh M: its routes (each avoiding the
// creases and its own line), then its tracked ends (each stopping at a crease or its own line). The lines do not know
// of each other: one crosses another and runs along it freely. A pure function of the model: the same model, the same
// lines.
// Each line: { id, verts, edges (-1 where two base edges could not be joined), bases (each base edge's index in
// edges), ends ([the backward end, the forward end]: { reason, at }; 'stop' at a flagged base edge), length, idle (the
// flagged base edges between two others), broken (the base edges not joined to the next one: their index), crossing
// (the base edges the next one could not be come to without crossing the line) }.
export function solve(M, model) {
  const W = work(M);
  const out = [];
  const stopAt = (v) => (M.creaseV[v] === 1 ? 'crease' : null);
  const dir = (p, q) => unit(sub(vp(M, q), vp(M, p)));
  for (const l of model.lines ?? []) {
    W.stamp++;
    const own = W.stamp;
    const all = l.bases, line = [], edges = [], bases = [], broken = [], crossing = [];
    // the way from the line's end `from` (arriving in direction `inDir`) to base edge e entered at its end `tail`:
    // { verts, cost } with the turn into the edge counted, or null
    const way = (from, inDir, e, tail, ref) => {
      const head = other(M, e, tail);
      if (W.line[head] === own || (tail !== from && W.line[tail] === own)) return null;
      const r = route(M, from, tail, ref, inDir, (v) => M.creaseV[v] === 1 || W.line[v] === own || v === head);
      if (!r) return null;
      const n = r.verts.length, last = n >= 2 ? dir(r.verts[n - 2], r.verts[n - 1]) : inDir;
      return { verts: r.verts, cost: r.cost + TURN_COST * M.meanLen * angle(last, dir(tail, head)) / DEG, head };
    };
    const take = (w, e) => {
      for (let q = 1; q < w.verts.length; q++) { edges.push(edgeBetween(M, w.verts[q - 1], w.verts[q])); line.push(w.verts[q]); W.line[w.verts[q]] = own; }
      bases.push(edges.length); edges.push(e); line.push(w.head); W.line[w.head] = own;
    };
    // the first base edge: from its first vertex to its second, unless the second base edge is nearer the other way
    const e0 = all[0].e;
    let a0 = M.ea[e0], b0 = M.eb[e0], first = null;
    if (all.length > 1) {
      const e1 = all[1].e, ref = lineFold(M, [e0]);
      W.line[a0] = W.line[b0] = own;
      for (const [t0, h0] of [[a0, b0], [b0, a0]]) for (const t1 of [M.ea[e1], M.eb[e1]]) {
        const w = way(h0, dir(t0, h0), e1, t1, ref);
        if (w && (!first || w.cost < first.w.cost)) first = { t0, h0, w };
      }
      if (first) { a0 = first.t0; b0 = first.h0; }
    }
    line.push(a0, b0); edges.push(e0); bases.push(0);
    W.line[a0] = W.line[b0] = own;
    for (let k = 1; k < all.length; k++) {
      const e = all[k].e, m = line.length, from = line[m - 1];
      let best = k === 1 ? first?.w ?? null : null;
      if (k > 1) {
        const ref = lineFold(M, edges), inDir = dir(line[m - 2], from);
        for (const t of [M.ea[e], M.eb[e]]) { const w = way(from, inDir, e, t, ref); if (w && (!best || w.cost < best.cost)) best = w; }
      }
      if (best) { take(best, e); continue; }
      // not joined: the edge put after a gap, as it lies (a vertex of it on the line already: it would cross it)
      const ea = M.ea[e], eb = M.eb[e];
      ((W.line[ea] === own && ea !== from) || (W.line[eb] === own && eb !== from) ? crossing : broken).push(k - 1);
      edges.push(-1); line.push(ea); bases.push(edges.length); edges.push(e); line.push(eb);
      W.line[ea] = W.line[eb] = own;
    }
    const idle = [];
    all.forEach((p, k) => { if (p.stop && k > 0 && k < all.length - 1) idle.push(k); });
    const stopFirst = all[0].stop, stopLast = all[all.length - 1].stop;
    // a base edge alone: the edges either side of it that lie with it on one line or circle, when just one pair does
    if (line.length === 2 && !stopFirst && !stopLast) {
      const pair = seedPair(M, line[0], line[1]);
      if (pair) {
        line.unshift(pair.p); edges.unshift(pair.ep); bases[0] = 1;
        line.push(pair.q); edges.push(pair.eq);
        W.line[pair.p] = W.line[pair.q] = own;
      }
    }
    // the tracked ends: first the one with the straighter way on (a base edge alone says nothing of the curve: the end
    // tracked second has the first one's vertices to fit it to), whichever way round the edge lies
    const flip = () => { line.reverse(); edges.reverse(); };
    const ahead = (stop) => { if (stop) return Infinity; const c = choose(M, line, edges); return c.stop ? Infinity : c.cands.find((x) => x.e === c.e).dev; };
    const devFwd = ahead(stopLast);
    flip();
    const backFirst = ahead(stopFirst) < devFwd;
    let fwd, back, shift;
    if (backFirst) {
      const n = line.length;
      back = stopFirst ? 'stop' : extend(M, line, edges, stopAt, own);
      shift = line.length - n;
      flip();
      fwd = stopLast ? 'stop' : extend(M, line, edges, stopAt, own);
    } else {
      flip();
      fwd = stopLast ? 'stop' : extend(M, line, edges, stopAt, own);
      const n = line.length;
      flip();
      back = stopFirst ? 'stop' : extend(M, line, edges, stopAt, own);
      shift = line.length - n;
      flip();
    }
    // (shift: the backward end's edges come before the first base edge)
    let length = 0;
    for (let k = 1; k < line.length; k++) length += dist(M, line[k - 1], line[k]);
    out.push({ id: l.id, verts: line, edges, bases: bases.map((p) => p + shift), ends: [{ reason: back, at: line[0] }, { reason: fwd, at: line[line.length - 1] }], length, idle, broken, crossing });
  }
  return out;
}
// The one way on from both ends of edge a-b at once: the vertices p before a and q after b (each within DEV_FIRST_DEG
// of the edge's direction, neither end at a crease) such that p, a, b, q lie on one straight line or one circle; null
// when no pair does, or more than one (the edge alone then, an end at a time)
function seedPair(M, a, b) {
  if (M.creaseV[a] === 1 || M.creaseV[b] === 1) return null;
  const d = unit(sub(vp(M, b), vp(M, a)));
  const round = (v, from, sign) => {
    const out = [];
    for (let i = M.vstart[v]; i < M.vstart[v + 1]; i++) {
      const e = M.vedge[i], w = other(M, e, v);
      if (w !== from && angle(sub(vp(M, w), vp(M, v)).map((x) => sign * x), d) <= DEV_FIRST_DEG) out.push([w, e]);
    }
    return out;
  };
  let found = null;
  for (const [p, ep] of round(a, b, -1)) for (const [q, eq] of round(b, a, 1)) {
    if (p === q || !fitThrough(M, [p, a, b, q], 0, 3)) continue;
    if (found) return null;
    found = { p, ep, q, eq };
  }
  return found;
}
const vp = (M, v) => [M.vx[3 * v], M.vx[3 * v + 1], M.vx[3 * v + 2]];
const unit = (a) => { const l = Math.hypot(...a) || 1; return a.map((x) => x / l); };

// where a new base edge e goes among a line's base edges (`res`: the line as solve gave it): where it lies along the
// line as it runs now. An edge of the line: among the base edges either side of it. Any other: where the line's vertex
// nearest its middle lies. Its index in the base edges (0: before the first; bases.length: after the last)
export function placeOf(M, res, e) {
  const { verts, edges, bases } = res;
  let at = edges.indexOf(e);
  if (at < 0) {
    const mid = vp(M, M.ea[e]).map((x, i) => (x + M.vx[3 * M.eb[e] + i]) / 2);
    let near = Infinity, v = 0;
    for (let i = 0; i < verts.length; i++) { const d = distTo(M, verts[i], mid); if (d < near) { near = d; v = i; } }
    // vertex v lies after the edges before it: edge i runs from vertex i to vertex i + 1
    at = v - 0.5;
  }
  let k = 0;
  while (k < bases.length && bases[k] < at) k++;
  return k;
}

// the line's edges as barriers between facets: each { edge, facets: [f0, f1, ...], sides: [s0, s1, ...] } (a facet's side
// k runs from its corner k to corner k+1)
export function edgeFacets(M, e) {
  const facets = [], sides = [];
  for (let k = 0; k < Math.min(2, M.ecount[e]); k++) { facets.push(M.ef[2 * e + k]); sides.push(M.es[2 * e + k]); }
  for (const [f, s] of M.extra.get(e) ?? []) { facets.push(f); sides.push(s); }
  return { edge: e, facets, sides };
}
