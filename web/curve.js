// Curves fitted through vertices of the mesh (RFC 0008), for a border or a guide that runs along no edges of it. No
// page, no three.js, no imports: the mesh as seam.js reads it (readMesh) in, plain data out, so that Node tests it.
//
// A curve is a list of the mesh's vertices in order (`fitCurve`). It passes exactly through the first and the last, and
// within the tolerance of those between: the smoothest cubic spline that does (a smoothing spline: the least bending,
// its knots at the points), so that vertices scattered about the border meant do not make it wave. Closed, it is
// periodic and passes within the tolerance of all.
//
// It also follows the mesh. Its foot is walked over the facets from the first point on (`follow`), across no crease, so
// it stays on the smooth face it begins on and never jumps to another one nearby. Where the curve lies farther from its
// foot than the tolerance (and the facets' own sag there: a smooth curve through the vertices of a coarse mesh rightly
// leaves its facets by that much), the foot is made a point of the curve too, and it is fitted again. What cannot be
// brought onto the mesh so is given back with `ok` false, how far it strays and where.
//
// The mesh is not cut. As a barrier (`partedBy`) a curve parts facets by the side of it their centroid lies on: the
// edges shut are those between two facets of unlike sides, a zigzag of mesh edges along the curve.

// the rounds of points added on the mesh, and the most points a curve may come to
export const ROUNDS = 16, MOST_POINTS = 240;
// the share of the tolerance a point added on the mesh is held within (one clicked: the whole)
const ADDED_SLACK = 0.5;
// samples: at least this many a span between two points, one at least every so many mean edge lengths, at most so many
// a curve; and how often the way between two is halved until their facets touch
const SPAN_SAMPLES = 8, SAMPLE_STEP = 0.5, MOST_SAMPLES = 20000, HALVINGS = 14;
// the smoothing's search: its range in powers of ten about (length³ / tolerance²), and its steps
const SMOOTH_LO = -14, SMOOTH_HI = 6, SMOOTH_STEPS = 40;

const sub = (a, b) => [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
const len = (a) => Math.hypot(a[0], a[1], a[2]);
const at3 = (M, v) => [M.vx[3 * v], M.vx[3 * v + 1], M.vx[3 * v + 2]];

// ── the spline ──────────────────────────────────────────────────────────────
// The smoothing spline through points `P` (at least two, no two in a row alike), each to be met within its `slack`
// (0: exactly): the smoothest that does. { t (the points' parameters, by chord length; closed: one more, the end), f
// (its places there), g (its second derivatives there), closed }
export function smooth(P, slack, closed = false) {
  const n = P.length, t = [0];
  for (let i = 1; i < n + (closed ? 1 : 0); i++) t.push(t[i - 1] + len(sub(P[i % n], P[i - 1])));
  const h = t.slice(1).map((x, i) => x - t[i]);
  // the unknowns: the second derivative at each inner point (open: none at the two ends), at every point (closed)
  const rows = closed ? n : n - 2, knot = (i) => (closed ? i : i + 1);
  const zero = () => P.map(() => [0, 0, 0]);
  const end = (f, g) => ({ t, f: closed ? [...f, f[0]] : f, g: closed ? [...g, g[0]] : g, closed });
  if (rows < 1) return end(P.map((p) => [...p]), zero());
  // Q: the second differences, a column an unknown, as [point, factor]; R: the bending's matrix (Reinsch)
  const Q = [], R = Array.from({ length: rows }, () => new Float64Array(rows));
  for (let i = 0; i < rows; i++) {
    const k = knot(i), a = h[(k - 1 + h.length) % h.length], b = h[k];
    Q.push([[(k - 1 + n) % n, 1 / a], [k, -1 / a - 1 / b], [(k + 1) % n, 1 / b]]);
    R[i][i] += (a + b) / 3;
    const j = closed ? (i + 1) % rows : i + 1;
    if (j < rows) { R[i][j] += b / 6; R[j][i] += b / 6; }
  }
  // S = Q' W Q, W each point's slack squared: a point of none is met exactly
  const S = Array.from({ length: rows }, () => new Float64Array(rows)), of = P.map(() => []);
  Q.forEach((q, i) => q.forEach(([p, c]) => of[p].push([i, c])));
  of.forEach((list, p) => { for (const [i, c] of list) for (const [j, d] of list) S[i][j] += c * d * slack[p] * slack[p]; });
  const rhs = Q.map((q) => [0, 1, 2].map((k) => q.reduce((s, [p, c]) => s + c * P[p][k], 0)));
  const solved = (lambda) => {
    const g = cholesky(R, S, lambda, rhs);
    if (!g) return null;
    const f = P.map((p) => [...p]);
    let over = 0;
    Q.forEach((q, i) => q.forEach(([p, c]) => { for (let k = 0; k < 3; k++) f[p][k] -= lambda * slack[p] * slack[p] * c * g[i][k]; }));
    P.forEach((p, i) => { if (slack[i] > 0) over = Math.max(over, len(sub(f[i], p)) / slack[i]); });
    const G = zero();
    g.forEach((x, i) => { G[knot(i)] = x; });
    return { f, g: G, over };
  };
  const most = Math.max(...slack), whole = t[t.length - 1];
  let best = solved(0);
  if (!best) return end(P.map((p) => [...p]), zero());
  if (most > 0) {
    // the most smoothing that holds every point within its slack
    const unit = whole ** 3 / (most * most), by = (e) => solved(unit * 10 ** e);
    let lo = SMOOTH_LO, hi = SMOOTH_HI;
    const top = by(hi);
    if (top && top.over <= 1) best = top;
    else for (let i = 0; i < SMOOTH_STEPS; i++) {
      const mid = (lo + hi) / 2, s = by(mid);
      if (s && s.over <= 1) { best = s; lo = mid; } else hi = mid;
    }
  }
  return end(best.f, best.g);
}
// (R + lambda S) x = rhs (three right sides), symmetric and positive; null: it is not, by rounding
function cholesky(R, S, lambda, rhs) {
  const n = R.length, L = R.map((r, i) => r.map((x, j) => x + lambda * S[i][j]));
  for (let j = 0; j < n; j++) {
    let d = L[j][j];
    for (let k = 0; k < j; k++) d -= L[j][k] * L[j][k];
    if (!(d > 0) || !Number.isFinite(d)) return null;
    d = Math.sqrt(d);
    L[j][j] = d;
    for (let i = j + 1; i < n; i++) {
      let s = L[i][j];
      for (let k = 0; k < j; k++) s -= L[i][k] * L[j][k];
      L[i][j] = s / d;
    }
  }
  const x = rhs.map((r) => [...r]);
  for (let c = 0; c < 3; c++) {
    for (let i = 0; i < n; i++) { let s = x[i][c]; for (let k = 0; k < i; k++) s -= L[i][k] * x[k][c]; x[i][c] = s / L[i][i]; }
    for (let i = n - 1; i >= 0; i--) { let s = x[i][c]; for (let k = i + 1; k < n; k++) s -= L[k][i] * x[k][c]; x[i][c] = s / L[i][i]; }
  }
  return x;
}
// spline `s` in span `i` (between its points i and i + 1), a share `u` of it along: { p (the place), d (the way on) }
export function splineAt(s, i, u) {
  const h = s.t[i + 1] - s.t[i], v = 1 - u, p = [0, 0, 0], d = [0, 0, 0];
  for (let k = 0; k < 3; k++) {
    const a = s.f[i][k], b = s.f[i + 1][k], ga = s.g[i][k], gb = s.g[i + 1][k];
    p[k] = v * a + u * b + h * h / 6 * ((v ** 3 - v) * ga + (u ** 3 - u) * gb);
    d[k] = (b - a) / h + h / 6 * ((3 * u * u - 1) * gb - (3 * v * v - 1) * ga);
  }
  return { p, d };
}

// ── the mesh under it ───────────────────────────────────────────────────────
// the point of facet f nearest p: { d, q, on (0 inside it, 1 on its side `k`, 2 at its corner `k`), k }
export function footOn(M, f, p) {
  const c = [0, 1, 2].map((k) => at3(M, M.corner[3 * f + k]));
  if (M.fok[f]) {
    const n = [M.fn[3 * f], M.fn[3 * f + 1], M.fn[3 * f + 2]], h = dot(sub(p, c[0]), n), q = p.map((x, k) => x - h * n[k]);
    if ([0, 1, 2].every((k) => dot(cross(sub(c[(k + 1) % 3], c[k]), sub(q, c[k])), n) > 0)) return { d: Math.abs(h), q, on: 0, k: -1 };
  }
  let best = null;
  for (let k = 0; k < 3; k++) {
    const a = c[k], e = sub(c[(k + 1) % 3], a), l2 = dot(e, e), u = l2 > 0 ? Math.max(0, Math.min(1, dot(sub(p, a), e) / l2)) : 0;
    const q = a.map((x, i) => x + u * e[i]), d = len(sub(p, q));
    if (!best || d < best.d) best = { d, q, on: u > 0 && u < 1 ? 1 : 2, k: u >= 1 ? (k + 1) % 3 : k };
  }
  return best;
}
// the facet across side k of facet f, where the two meet smoothly (-1: a crease, or none)
function across(M, f, k) {
  const e = M.fedge[3 * f + k];
  if (e < 0 || M.crease[e] || M.ecount[e] !== 2) return -1;
  return M.ef[2 * e] === f ? M.ef[2 * e + 1] : M.ef[2 * e];
}
const holds = (M, f, v) => M.corner[3 * f] === v || M.corner[3 * f + 1] === v || M.corner[3 * f + 2] === v;
// the facets about vertex v joined to facet f over smooth edges at v
function fan(M, f, v) {
  const out = [f], seen = new Set(out);
  for (let i = 0; i < out.length; i++) for (let k = 0; k < 3; k++) {
    const g = across(M, out[i], k);
    if (g >= 0 && !seen.has(g) && holds(M, g, v)) { seen.add(g); out.push(g); }
  }
  return out;
}
// the facets about vertex v, by the smooth sheets they make there (one where no crease comes to it)
export function sheets(M, v) {
  const out = [], seen = new Set();
  for (let i = M.vstart[v]; i < M.vstart[v + 1]; i++) for (let k = 0; k < 2; k++) {
    const f = M.ef[2 * M.vedge[i] + k];
    if (f < 0 || seen.has(f)) continue;
    const s = fan(M, f, v);
    s.forEach((g) => seen.add(g));
    out.push(s);
  }
  return out;
}
// the foot of p walked to from facet f, downhill over smooth edges: { f, d, q }
function walk(M, f, p) {
  let at = footOn(M, f, p);
  // each step comes nearer, so none is taken twice; the bound is the facets there are
  for (let step = 0; step < M.n && at.on > 0; step++) {
    const next = at.on === 1 ? [across(M, f, at.k)] : fan(M, f, M.corner[3 * f + at.k]);
    let to = null;
    for (const g of next) {
      if (g < 0 || g === f) continue;
      const x = footOn(M, g, p);
      if (x.d < (to ?? at).d * (1 - 1e-12)) { to = x; f = g; }
    }
    if (!to) break;
    at = to;
  }
  return { f, d: at.d, q: at.q };
}
// how far a smooth surface through facet f's corners may rise over it: a chord as long as the facet is wide across a
// side, turning there by the side's fold, has a sag of an eighth of their product
function sag(M, f) {
  let s = 0;
  for (let k = 0; k < 3; k++) {
    if (across(M, f, k) < 0) continue;
    const e = M.fedge[3 * f + k], a = at3(M, M.corner[3 * f + k]), b = at3(M, M.corner[3 * f + (k + 1) % 3]), c = at3(M, M.corner[3 * f + (k + 2) % 3]);
    const l = len(sub(b, a));
    if (l > 0 && M.fold[e] > 0) s = Math.max(s, len(cross(sub(b, a), sub(c, a))) / l * M.fold[e] * Math.PI / 180 / 8);
  }
  return s;
}
const touch = (M, f, g) => f === g || [0, 1, 2].some((k) => holds(M, g, M.corner[3 * f + k]));
// spline `s` followed over the mesh from facet f: its samples in order, each { i, u (its span and place in it), p, d
// (as splineAt), f, q (the facet its foot lies on, and the foot), off (how far), may (how far its facet's sag lets it) };
// two in a row lie on facets that touch
function follow(M, s, f) {
  const out = [], spans = s.t.length - 1, whole = s.t[spans], step = Math.max(SAMPLE_STEP * M.meanLen, whole / MOST_SAMPLES);
  const take = (i, u) => {
    const x = splineAt(s, i, u), w = walk(M, out.length ? out[out.length - 1].f : f, x.p);
    return { i, u, p: x.p, d: x.d, f: w.f, q: w.q, off: w.d, may: sag(M, w.f) };
  };
  const reach = (i, u, deep) => {
    const x = take(i, u), last = out[out.length - 1], from = last && last.i === i ? last.u : 0;
    if (last && deep < HALVINGS && !touch(M, last.f, x.f)) { reach(i, (from + u) / 2, deep + 1); reach(i, u, deep + 1); } else out.push(x);
  };
  out.push(take(0, 0));
  for (let i = 0; i < spans; i++) {
    const n = Math.max(SPAN_SAMPLES, Math.ceil((s.t[i + 1] - s.t[i]) / step));
    for (let j = 1; j <= n; j++) reach(i, j / n, 0);
  }
  return out;
}

// ── the curve ───────────────────────────────────────────────────────────────
// The curve through the mesh's vertices `verts` in order (see the head), `tol` how far (mm) it may pass from those
// between its ends and from the mesh. { ok, why (not ok: in words), worst (its farthest from the mesh past what the
// facets' sag explains), at (where), closed, tol, spline, samples (follow's), marks (each vertex's place among the
// spline's points), added (how many points were added on the mesh), length }, or { ok: false, why } alone where there is
// no curve at all
export function fitCurve(M, verts, tol, closed = false) {
  if (!(tol > 0) || !Number.isFinite(tol)) return { ok: false, why: 'the tolerance is no positive number' };
  if (verts.length < (closed ? 3 : 2)) return { ok: false, why: closed ? 'a closed curve needs three points or more' : 'a curve needs two points or more' };
  if (new Set(verts).size !== verts.length) return { ok: false, why: 'a vertex is among its points twice' };
  if (verts.length > MOST_POINTS) return { ok: false, why: `more than ${MOST_POINTS} points` };
  // a first point on a crease lies on several smooth faces: the curve is the one of the face it follows best
  let best = null;
  for (const s of sheets(M, verts[0])) {
    const c = fitFrom(M, verts, tol, closed, s[0]);
    if (!best || (c.ok && !best.ok) || (c.ok === best.ok && c.worst < best.worst)) best = c;
  }
  return best ?? { ok: false, why: 'its first point is on no facet' };
}
function fitFrom(M, verts, tol, closed, f) {
  const pts = verts.map((v, i) => ({ p: at3(M, v), slack: !closed && (i === 0 || i === verts.length - 1) ? 0 : tol, mark: i }));
  let out = null;
  for (let round = 0; round <= ROUNDS; round++) {
    const spline = smooth(pts.map((x) => x.p), pts.map((x) => x.slack), closed), samples = follow(M, spline, f);
    // each span's sample farthest past what it may
    const far = new Map();
    let worst = 0, at = samples[0].p, length = 0;
    samples.forEach((x, k) => {
      if (k) length += len(sub(x.p, samples[k - 1].p));
      const over = Math.max(0, x.off - x.may);
      if (over > worst) { worst = over; at = x.p; }
      if (over > tol && over > (far.get(x.i)?.over ?? 0)) far.set(x.i, { over, x });
    });
    const now = { ok: !far.size, why: null, worst, at, closed, tol, spline, samples, marks: pts.flatMap((x, i) => (x.mark < 0 ? [] : [i])), added: pts.length - verts.length, length };
    if (!out || now.ok || now.worst < out.worst) out = now;
    if (now.ok || round === ROUNDS || pts.length + far.size > MOST_POINTS) break;
    let put = 0;
    for (const [i, { x }] of [...far].sort((a, b) => b[0] - a[0])) {
      // a foot on a point the curve has already brings it no nearer
      const near = Math.min(len(sub(x.q, pts[i].p)), len(sub(x.q, pts[(i + 1) % pts.length].p)));
      if (!(near > tol)) continue;
      pts.splice(i + 1, 0, { p: x.q, slack: ADDED_SLACK * tol + x.may, mark: -1 });
      put++;
    }
    if (!put) break;
  }
  if (!out.ok) out.why = `it leaves the mesh by ${out.worst.toPrecision(3)} mm (${tol.toPrecision(3)} allowed): add points between, or end it before the crease it crosses`;
  return out;
}
// where vertex v goes among curve `c`'s points (`verts`' order): by where on the curve it lies nearest. 0: before the
// first; their count: after the last
export function placeOn(M, c, v) {
  const p = at3(M, v);
  let near = Infinity, k = 0;
  c.samples.forEach((x, i) => { const d = len(sub(x.p, p)); if (d < near) { near = d; k = i; } });
  if (!c.closed && k === 0) return 0;
  if (!c.closed && k === c.samples.length - 1) return c.marks.length;
  const x = c.samples[k];
  // among the marks: those at or before the span it lies in; at a point itself, on the side of it v lies
  const behind = x.u === 1 && dot(sub(p, x.p), x.d) >= 0 ? x.i + 1 : x.i;
  return c.marks.filter((m) => m <= behind).length;
}

// Facets told a side but cut off from the rest of it, every facet they join over a smooth edge being on the other: no
// walk would reach them. They go to the other side (`side`, each facet's, is changed); of a side that lies beside the
// curve alone, joined to nothing past it, the largest piece stays
function pocketsTurned(M, side) {
  const seen = new Set(), pieces = [];
  for (const [first, s] of side) {
    if (seen.has(first)) continue;
    const piece = { s, facets: [first], free: false };
    seen.add(first);
    for (let i = 0; i < piece.facets.length; i++) for (let k = 0; k < 3; k++) {
      const g = across(M, piece.facets[i], k);
      if (g < 0) continue;
      if (!side.has(g)) piece.free = true;
      else if (side.get(g) === s && !seen.has(g)) { seen.add(g); piece.facets.push(g); }
    }
    pieces.push(piece);
  }
  for (const s of [1, -1]) {
    const of = pieces.filter((x) => x.s === s);
    if (of.length && !of.some((x) => x.free)) of.reduce((a, b) => (b.facets.length > a.facets.length ? b : a)).free = true;
  }
  for (const x of pieces) if (!x.free) for (const f of x.facets) side.set(f, -x.s);
}

// ── as a barrier ────────────────────────────────────────────────────────────
// The mesh edges curve `c` shuts (see the head), each { edge, facets: [f, g] }. Facets beside it are told by their
// centroid's side; past an end inside a face they have none, so a walk goes round that end; about an end on a crease
// the curve goes on straight for the facets there, so that it closes up to the crease
export function partedBy(M, c) {
  const S = c.samples, band = new Set(), last = S.length - 1;
  for (const f of new Set(S.map((x) => x.f))) for (let k = 0; k < 3; k++) for (const g of fan(M, f, M.corner[3 * f + k])) band.add(g);
  // the facets about an end that is on a crease
  const shutEnd = [0, last].map((k) => {
    if (c.closed) return null;
    const f = S[k].f, v = [0, 1, 2].map((j) => M.corner[3 * f + j]).find((w) => len(sub(at3(M, w), S[k].p)) <= M.noise);
    return v !== undefined && M.creaseV[v] ? new Set(fan(M, f, v)) : null;
  });
  const side = new Map();
  for (const f of band) {
    if (!M.fok[f]) continue;
    const m = [0, 1, 2].map((k) => (M.vx[3 * M.corner[3 * f] + k] + M.vx[3 * M.corner[3 * f + 1] + k] + M.vx[3 * M.corner[3 * f + 2] + k]) / 3);
    let near = Infinity, k = 0, u = 0;
    for (let i = 0; i < last; i++) {
      const e = sub(S[i + 1].p, S[i].p), l2 = dot(e, e), w = l2 > 0 ? dot(sub(m, S[i].p), e) / l2 : 0, v = Math.max(0, Math.min(1, w));
      const d = len(sub(m, S[i].p.map((x, j) => x + v * e[j])));
      if (d < near) { near = d; k = i; u = w; }
    }
    // past an end: told only about one on a crease
    if (!c.closed && ((k === 0 && u < 0 && !shutEnd[0]?.has(f)) || (k === last - 1 && u > 1 && !shutEnd[1]?.has(f)))) continue;
    const v = Math.max(0, Math.min(1, u)), foot = S[k].p.map((x, j) => x + v * (S[k + 1].p[j] - x)), g = S[v < 0.5 ? k : k + 1].f;
    const way = S[k].d.map((x, j) => (1 - v) * x + v * S[k + 1].d[j]), n = M.fok[g] ? g : f;
    side.set(f, dot(sub(m, foot), cross([M.fn[3 * n], M.fn[3 * n + 1], M.fn[3 * n + 2]], way)) >= 0 ? 1 : -1);
  }
  pocketsTurned(M, side);
  const out = [];
  for (const [f, s] of side) for (let k = 0; k < 3; k++) {
    const g = across(M, f, k);
    if (g > f && side.get(g) === -s) out.push({ edge: M.fedge[3 * f + k], facets: [f, g] });
  }
  return out;
}

// ── as a patch's guide ──────────────────────────────────────────────────────
// Where curve `c` crosses the mesh's edges, in order along it from its first point to its last, each { f, k (side k of
// facet f, from its corner k to the next), t (the share of the way along it; 0: that corner), p (the smooth curve's own
// place there) }; two in a row lie on one facet. The ends are the vertices it ends at. An edge crossed and at once
// crossed back is not crossed: the curve ran along it within its feet's noise. null: it jumps between facets that do
// not meet (over a crease)
export function crossings(M, c) {
  const S = c.samples, out = [];
  // a crossing of a vertex `v` (at facet f's corner k) or, with v < 0, of an edge `e`
  const holdsE = (e, v) => M.ea[e] === v || M.eb[e] === v;
  const push = (x) => {
    const top = out[out.length - 1];
    if (top && x.v < 0 && top.v < 0 && x.e === top.e) { out.pop(); return; }
    if (top && x.v >= 0 && x.v === top.v) return;
    // beside a vertex it passes over, an edge from that vertex is met there, not crossed
    if (top && x.v < 0 && top.v >= 0 && holdsE(x.e, top.v)) return;
    if (x.v >= 0) while (out.length && out[out.length - 1].v < 0 && holdsE(out[out.length - 1].e, x.v)) out.pop();
    if (x.v >= 0 && out.length && out[out.length - 1].v === x.v) return;
    out.push(x);
  };
  const atVertex = (f, k, p) => ({ v: M.corner[3 * f + k], e: -1, f, k, t: 0, p });
  // how far q lies from side k of facet f, and the share of the way along it of its foot there
  const beside = (f, k, q) => {
    const a = at3(M, M.corner[3 * f + k]), e = sub(at3(M, M.corner[3 * f + (k + 1) % 3]), a), l2 = dot(e, e), t = l2 > 0 ? dot(sub(q, a), e) / l2 : 0;
    return { d: len(sub(q, a.map((x, i) => x + t * e[i]))), t };
  };
  const between = (x, y, deep) => {
    if (x.f === y.f) return true;
    const k = [0, 1, 2].find((i) => across(M, x.f, i) === y.f);
    const i = y.i, u0 = x.i === y.i ? x.u : 0;
    if (k !== undefined) {
      // the two facets laid flat: the straight way from foot to foot meets the edge between them
      const a = beside(x.f, k, x.q), b = beside(x.f, k, y.q), s = a.d + b.d > 0 ? a.d / (a.d + b.d) : 0.5;
      push({ v: -1, e: M.fedge[3 * x.f + k], f: x.f, k, t: Math.max(0, Math.min(1, a.t + s * (b.t - a.t))), p: splineAt(c.spline, i, u0 + s * (y.u - u0)).p });
      return true;
    }
    if (deep < HALVINGS) {
      const u = (u0 + y.u) / 2, p = splineAt(c.spline, i, u).p, w = walk(M, x.f, p), m = { i, u, f: w.f, q: w.q };
      return between(x, m, deep + 1) && between(m, y, deep + 1);
    }
    const j = [0, 1, 2].find((q) => holds(M, y.f, M.corner[3 * x.f + q]));
    if (j === undefined) return false;
    push(atVertex(x.f, j, splineAt(c.spline, i, y.u).p));
    return true;
  };
  // the corner of its facet an end lies on
  const end = (x) => { const d = [0, 1, 2].map((k) => len(sub(at3(M, M.corner[3 * x.f + k]), x.p))); return atVertex(x.f, d.indexOf(Math.min(...d)), x.p); };
  push(end(S[0]));
  for (let i = 1; i < S.length; i++) if (!between(S[i - 1], S[i], 0)) return null;
  push(end(S[S.length - 1]));
  return out.map(({ f, k, t, p }) => ({ f, k, t, p }));
}
