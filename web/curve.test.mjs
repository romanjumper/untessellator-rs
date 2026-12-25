// Curves fitted through vertices (web/curve.js): node --test web/curve.test.mjs (the gate's web step runs it).
// Synthetic meshes only, built here: grids whose inner vertices are moved at random and whose cells are cut either way
// at random, so that no line of edges runs along the curves drawn on them.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readMesh } from './seam.js';
import { crossings, fitCurve, partedBy, placeOn, smooth, splineAt, sheets } from './curve.js';

const random = (seed) => () => ((seed = (seed * 16807) % 2147483647) / 2147483647);
const len = (a) => Math.hypot(...a);
const sub = (a, b) => a.map((x, i) => x - b[i]);
// a grid of n x m cells over [0, 1]², its inner vertices moved by up to `mess` of a cell, laid on `g`
function grid(g, n, m, seed = 5, mess = 0.38) {
  const rnd = random(seed), P = [], U = [];
  for (let j = 0; j <= m; j++) for (let i = 0; i <= n; i++) {
    const a = i > 0 && i < n ? mess * (2 * rnd() - 1) : 0, b = j > 0 && j < m ? mess * (2 * rnd() - 1) : 0;
    U.push([i + a, j + b]);
    P.push(g((i + a) / n, (j + b) / m));
  }
  const pos = [], at = (i, j) => j * (n + 1) + i;
  // a cell cut either way, but never so that a facet of it is turned over (its corners moved, it may be no convex one)
  const up = ([a, b, c]) => (U[b][0] - U[a][0]) * (U[c][1] - U[a][1]) - (U[b][1] - U[a][1]) * (U[c][0] - U[a][0]) > 0.02;
  for (let j = 0; j < m; j++) for (let i = 0; i < n; i++) {
    const [a, b, c, d] = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
    const ways = [[[a, b, c], [a, c, d]], [[a, b, d], [b, c, d]]].filter((w) => w.every(up));
    for (const t of (ways.length > 1 && rnd() < 0.5 ? ways[1] : ways[0])) for (const v of t) pos.push(...P[v]);
  }
  return readMesh(Float32Array.from(pos));
}
const flat = (u, v) => [20 * u, 20 * v, 0];
const roll = (u, v) => [10 * Math.cos(2 * u), 10 * Math.sin(2 * u), 20 * v];
const P = (M, v) => [M.vx[3 * v], M.vx[3 * v + 1], M.vx[3 * v + 2]];
function nearest(M, p) {
  let best = 0, near = Infinity;
  for (let v = 0; v < M.V; v++) { const d = len(sub(P(M, v), p)); if (d < near) { near = d; best = v; } }
  return best;
}
const facetAt = (M, p) => {
  let best = 0, near = Infinity;
  for (let f = 0; f < M.n; f++) {
    const m = [0, 1, 2].map((k) => (P(M, M.corner[3 * f])[k] + P(M, M.corner[3 * f + 1])[k] + P(M, M.corner[3 * f + 2])[k]) / 3), d = len(sub(m, p));
    if (d < near) { near = d; best = f; }
  }
  return best;
};
// the facets reached from facet f over smooth edges not shut
function flood(M, f, parted) {
  const shut = new Set(parted.map((x) => x.edge)), seen = new Set([f]), todo = [f];
  while (todo.length) {
    const t = todo.pop();
    for (let k = 0; k < 3; k++) {
      const e = M.fedge[3 * t + k];
      if (e < 0 || M.crease[e] || shut.has(e)) continue;
      for (const g of [M.ef[2 * e], M.ef[2 * e + 1]]) if (!seen.has(g)) { seen.add(g); todo.push(g); }
    }
  }
  return seen;
}

test('two points: a straight line; no slack: every point met', () => {
  const s = smooth([[0, 0, 0], [3, 4, 0]], [0, 0]);
  assert.deepEqual(splineAt(s, 0, 0.5).p, [1.5, 2, 0]);
  const Q = [0, 1, 2, 3, 4].map((i) => [i, Math.sin(i), i * i / 9]), t = smooth(Q, Q.map(() => 0));
  Q.slice(1).forEach((q, i) => assert.ok(len(sub(splineAt(t, i, 1).p, q)) < 1e-12));
  // its way on is one from span to span
  for (let i = 0; i < 3; i++) assert.ok(len(sub(splineAt(t, i, 1).d, splineAt(t, i + 1, 0).d)) < 1e-9);
});
test('scattered points within the slack do not make it wave; its ends are met exactly', () => {
  const rnd = random(3), Q = Array.from({ length: 21 }, (_, i) => [i, i % 20 ? 0.02 * (2 * rnd() - 1) : 0, 0]);
  const turn = (s) => { let a = 0; for (let i = 0; i < 20; i++) { const [x, y] = [splineAt(s, i, 0).d, splineAt(s, i, 1).d]; a += Math.abs(Math.atan2(y[1], y[0]) - Math.atan2(x[1], x[0])); } return a; };
  const tight = smooth(Q, Q.map(() => 0)), loose = smooth(Q, Q.map((_, i) => (i % 20 ? 0.02 : 0)));
  assert.ok(turn(loose) < 0.05 * turn(tight), `${turn(loose)} ${turn(tight)}`);
  assert.deepEqual([loose.f[0], loose.f[20]], [Q[0], Q[20]]);
  Q.forEach((q, i) => assert.ok(len(sub(loose.f[i], q)) <= 0.02 * (1 + 1e-9)));
});
test('closed: one smooth loop, met within the slack', () => {
  const Q = Array.from({ length: 9 }, (_, i) => [5 * Math.cos(i * 2 * Math.PI / 9), 5 * Math.sin(i * 2 * Math.PI / 9), 0]), s = smooth(Q, Q.map(() => 1e-3), true);
  const a = splineAt(s, 0, 0), b = splineAt(s, 8, 1);
  assert.ok(len(sub(a.p, b.p)) < 1e-12 && len(sub(a.d, b.d)) < 1e-9);
  for (let i = 0; i < 9; i++) assert.ok(Math.abs(len(splineAt(s, i, 0.5).p) - 5) < 0.02);
});
test('two points on a cylinder: the curve is brought onto the mesh between them', () => {
  for (const seed of [2, 5, 9]) {
    const M = grid(roll, 24, 16, seed), a = nearest(M, roll(0, 0.3)), b = nearest(M, roll(1, 0.6)), c = fitCurve(M, [a, b], 0.02);
    assert.ok(c.ok, c.why);
    assert.ok(c.added > 0);
    assert.ok(len(sub(c.samples[0].p, P(M, a))) < 1e-9 && len(sub(c.samples[c.samples.length - 1].p, P(M, b))) < 1e-9);
    for (const x of c.samples) assert.ok(Math.abs(Math.hypot(x.p[0], x.p[1]) - 10) < 0.06, `${Math.hypot(x.p[0], x.p[1])}`);
  }
});
test('from border to border it parts the face in two, whatever the mesh', () => {
  // the last seed: one where a facet's centroid alone would leave it cut off from both sides
  for (const [name, g] of [['flat', flat], ['roll', roll]]) for (const seed of [...Array.from({ length: 25 }, (_, i) => i + 1), 285]) {
    // the facets a crease does not cut off already (thin ones on the roll fold past its angle)
    const M = grid(g, 22, 18, seed), all = flood(M, facetAt(M, g(0.05, 0.5)), []).size, way = (v) => 0.5 + 0.12 * Math.sin(5 * v + seed);
    const c = fitCurve(M, [0, 0.2, 0.4, 0.6, 0.8, 1].map((v) => nearest(M, g(way(v), v))), 0.05);
    assert.ok(c.ok, `${name} ${seed}: ${c.why}`);
    const cut = partedBy(M, c), left = facetAt(M, g(0.05, 0.5)), right = facetAt(M, g(0.95, 0.5)), a = flood(M, left, cut), b = flood(M, right, cut);
    assert.ok(!a.has(right), `${name} ${seed}: it leaks`);
    assert.equal(a.size + b.size, all, `${name} ${seed}: facets on neither side`);
  }
});
test('along a line of edges it shuts those edges', () => {
  const M = grid(flat, 10, 10, 4, 0), c = fitCurve(M, [nearest(M, [10, 0, 0]), nearest(M, [10, 20, 0])], 0.01), cut = partedBy(M, c);
  assert.equal(cut.length, 10);
  for (const { edge } of cut) assert.ok(P(M, M.ea[edge])[0] === 10 && P(M, M.eb[edge])[0] === 10);
});
test('ending inside the face it leaves a way round its end', () => {
  const M = grid(flat, 20, 20, 8), c = fitCurve(M, [nearest(M, [10, 0, 0]), nearest(M, [10, 10, 0])], 0.05), cut = partedBy(M, c);
  assert.ok(c.ok && cut.length > 5);
  assert.equal(flood(M, 0, cut).size, M.n);
});
test('closed it parts what is inside', () => {
  for (let seed = 1; seed <= 10; seed++) {
    const M = grid(flat, 20, 20, seed), ring = Array.from({ length: 8 }, (_, i) => nearest(M, [10 + 5 * Math.cos(i * Math.PI / 4), 10 + 5 * Math.sin(i * Math.PI / 4), 0]));
    const c = fitCurve(M, ring, 0.05, true);
    assert.ok(c.ok, c.why);
    const inside = flood(M, facetAt(M, [10, 10, 0]), partedBy(M, c));
    assert.ok(inside.size > 0.1 * M.n && inside.size < 0.3 * M.n, `${seed}: ${inside.size} of ${M.n}`);
  }
});
test('it crosses no crease, and from a point on one takes the face it runs over', () => {
  // two walls at a right angle, meeting along x = 10
  const M = grid((u, v) => (u <= 0.5 ? [20 * u, 20 * v, 0] : [10, 20 * v, 20 * u - 10]), 20, 20, 6, 0);
  const edge = nearest(M, [10, 6, 0]), a = nearest(M, [2, 6, 0]), b = nearest(M, [10, 6, 8]);
  assert.equal(sheets(M, edge).length, 2);
  for (const v of [a, b]) { const c = fitCurve(M, [edge, v], 0.01); assert.ok(c.ok, c.why); assert.equal(c.added, 0); }
  const over = fitCurve(M, [a, b], 0.01);
  assert.ok(!over.ok && over.worst > 0.01 && /leaves the mesh/.test(over.why));
});
test('a point goes in where it lies along the curve', () => {
  const M = grid(flat, 20, 20, 3), at = (x) => nearest(M, [x, 10, 0]), c = fitCurve(M, [at(4), at(10), at(16)], 0.5);
  assert.deepEqual([1, 7, 13, 19].map((x) => placeOn(M, c, at(x))), [0, 1, 2, 3]);
});
test('as a guide it is a chain of crossings, each two in a row on one facet, near the curve', () => {
  let most = 0;
  for (let seed = 1; seed <= 60; seed++) for (const g of [flat, roll]) {
    const M = grid(g, 14, 14, seed), tol = 0.05;
    const verts = [[0, 0.3], [0.35, 0.45], [0.7, 0.4], [1, 0.7]].map(([u, v]) => nearest(M, g(u, v)));
    const c = fitCurve(M, verts, tol);
    if (!c.ok) continue;
    const X = crossings(M, c);
    assert.ok(X.length > 14, `seed ${seed}: ${X.length}`);
    const at = (x) => { const a = P(M, M.corner[3 * x.f + x.k]), b = P(M, M.corner[3 * x.f + (x.k + 1) % 3]); return a.map((y, i) => y + x.t * (b[i] - y)); };
    // the facets a crossing is on: a vertex's, or an edge's two
    const on = (x) => { const v = M.corner[3 * x.f + x.k], w = M.corner[3 * x.f + (x.k + 1) % 3], out = new Set(); for (let f = 0; f < M.n; f++) { const t = [0, 1, 2].map((k) => M.corner[3 * f + k]); if (t.includes(v) && (x.t === 0 || t.includes(w))) out.add(f); } return out; };
    X.forEach((x, i) => {
      most = Math.max(most, len(sub(at(x), x.p)));
      if (i) { const before = on(X[i - 1]); assert.ok([...on(x)].some((f) => before.has(f)), `seed ${seed}: a gap at ${i}`); }
    });
    assert.deepEqual([X[0], X[X.length - 1]].map((x) => [M.corner[3 * x.f + x.k], x.t]), [[verts[0], 0], [verts[3], 0]]);
    // no edge crossed twice in a row
    X.forEach((x, i) => { if (i && x.t > 0 && X[i - 1].t > 0) assert.notEqual(M.fedge[3 * x.f + x.k], M.fedge[3 * X[i - 1].f + X[i - 1].k]); });
  }
  // the crossing lies off the smooth curve by no more than the curve lies off the facets
  assert.ok(most < 0.4, `${most}`);
});

test('what is no curve says why', () => {
  const M = grid(flat, 4, 4);
  for (const [v, tol, closed, why] of [[[1], 1, false, /two points/], [[1, 2], 1, true, /three points/], [[1, 2, 1], 1, false, /twice/], [[1, 2], 0, false, /tolerance/]]) {
    const c = fitCurve(M, v, tol, closed);
    assert.ok(!c.ok && why.test(c.why), c.why);
  }
});
