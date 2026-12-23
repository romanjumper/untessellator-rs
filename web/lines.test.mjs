// A patch's curves as the Edit state's Patch mode hands them to the module (web/lines.js, with the seam tracker
// web/seam.js): node --test web/lines.test.mjs (the gate's web step runs it). Synthetic meshes only, built here.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import * as seam from './seam.js';
import { regionFacets, edgePair, curveWords, curvesModel, tolAsked } from './lines.js';

// a gently curved sheet of n x n cells, two facets a cell, in the painting's order (nine numbers a facet), and a
// strip of walls round it (other facets, another region)
function sheet(n) {
  const at = (i, j) => [i, j, 0.02 * (i - n / 2) ** 2 - 0.01 * (j - n / 2) ** 2];
  const pos = [], owner = [];
  for (let i = 0; i < n; i++) for (let j = 0; j < n; j++) {
    for (const t of [[at(i, j), at(i + 1, j), at(i + 1, j + 1)], [at(i, j), at(i + 1, j + 1), at(i, j + 1)]]) { pos.push(...t.flat()); owner.push(0); }
  }
  // a wall along j = 0, folded down from the sheet: region 1
  for (let i = 0; i < n; i++) {
    const a = at(i, 0), b = at(i + 1, 0), c = [b[0], b[1], b[2] - 3], d = [a[0], a[1], a[2] - 3];
    for (const t of [[a, d, c], [a, c, b]]) { pos.push(...t.flat()); owner.push(1); }
  }
  return { pos: Float32Array.from(pos), owner: Uint32Array.from(owner), n };
}
// the sheet's edge on grid line i = c between rows j and j + 1, as the region's mesh numbers it
function gridEdge(M, c, j) {
  for (let e = 0; e < M.E; e++) {
    const a = M.ea[e], b = M.eb[e];
    const [xa, ya] = [M.vx[3 * a], M.vx[3 * a + 1]], [xb, yb] = [M.vx[3 * b], M.vx[3 * b + 1]];
    if (xa === c && xb === c && Math.min(ya, yb) === j && Math.max(ya, yb) === j + 1) return e;
  }
  return -1;
}
// the module's words read back (as web/wasm/src/edit.rs's curves_read reads them)
function read(w) {
  let at = 0;
  const next = () => w[at++], out = [];
  for (let n = next(), k = 0; k < n; k++) {
    const w0 = next(), way = w0 & 1 ? 'v' : 'u', jump = !!(w0 & 2), b = next(), e = next(), bases = [], edges = [];
    for (let q = 0; q < b; q++) bases.push([next(), next(), next()]);
    for (let q = 0; q < e; q++) edges.push([next(), next()]);
    assert.ok(w0 < 4, 'a way word 0 to 3');
    out.push({ way, jump, bases, edges });
  }
  assert.equal(at, w.length, 'no words after the curves');
  return out;
}

test('a region read alone: its facets in order, its border the mesh border, so a curve stops there', () => {
  const s = sheet(12), R = regionFacets(s.pos, s.owner, 0);
  assert.equal(R.of.length, 2 * 12 * 12);
  assert.deepEqual([...R.of.slice(0, 3)], [0, 1, 2]);
  const M = seam.readMesh(R.pos);
  // a line on i = 6, from one base edge in the middle: tracked to both borders
  const e = gridEdge(M, 6, 5);
  assert.ok(e >= 0);
  const [r] = seam.solve(M, { lines: [{ id: 1, way: 'u', bases: [{ e, stop: false }] }], next: 2 });
  assert.equal(r.edges.filter((x) => x >= 0).length, 12);
  assert.deepEqual(r.ends.map((x) => x.reason), ['crease', 'crease']);
  // its border edges have one facet there: no pair
  const border = gridEdge(M, 0, 3);
  assert.equal(edgePair(M, R.of, seam, border), null);
  assert.deepEqual(edgePair(M, R.of, seam, e).length, 2);
});

test('curves to words and back: the module reads what the page drew, and the page draws again what the module keeps', () => {
  const s = sheet(12), R = regionFacets(s.pos, s.owner, 0), M = seam.readMesh(R.pos);
  const model = { lines: [
    { id: 1, way: 'u', jump: false, bases: [{ e: gridEdge(M, 6, 5), stop: false }] },
    { id: 2, way: 'v', jump: true, bases: [{ e: gridEdge(M, 3, 2), stop: false }, { e: gridEdge(M, 3, 8), stop: true }] },
  ], next: 3 };
  const res = seam.solve(M, model), w = curveWords(M, R.of, seam, model, res), got = read(w);
  assert.equal(got.length, 2);
  assert.deepEqual(got.map((c) => c.way), ['u', 'v']);
  // the second marked a curvature break: its way word 1 + 2
  assert.deepEqual(got.map((c) => c.jump), [false, true]);
  assert.equal(w[1], 0);
  assert.equal(got[0].edges.length, 12);
  assert.deepEqual(got[1].bases.map((b) => b[2]), [0, 1]);
  // each edge's two facets the painting's, of the region, side by side
  for (const c of got) for (const [a, b] of c.edges) { assert.ok(a < b && s.owner[a] === 0 && s.owner[b] === 0); }
  // the stop holds the second's far end: it ends at its base edge on row 8
  assert.equal(res[1].ends[1].reason, 'stop');
  // the module's info (its guides: way and base edges) gives the same lines, solved the same
  const back = curvesModel(M, R.of, seam, got.map((c, k) => ({ way: c.way, jump: c.jump, bases: c.bases, use: k ? 'loose' : 'used', why: k ? 'not followed' : 'used' })));
  assert.deepEqual(back, { lines: model.lines.map((l, k) => ({ ...l, use: k ? 'loose' : 'used', why: k ? 'not followed' : 'used' })), next: 3 });
  assert.deepEqual(seam.solve(M, back).map((r) => r.edges), res.map((r) => r.edges));
});

test('a curve whose base edges left the region is dropped; none: no words but the count', () => {
  const s = sheet(8), R = regionFacets(s.pos, s.owner, 0), M = seam.readMesh(R.pos);
  // facets of the wall (region 1) are not the region's
  const wall = s.owner.indexOf(1);
  assert.deepEqual(curvesModel(M, R.of, seam, [{ way: 'u', bases: [[wall, wall + 1, 0]] }]), { lines: [], next: 1 });
  assert.deepEqual([...curveWords(M, R.of, seam, { lines: [], next: 1 }, [])], [0]);
});

test('a patch tolerance typed: a positive number taken, empty the painting\'s, anything else refused with why', () => {
  assert.deepEqual(tolAsked('0.012'), { tol: 0.012 });
  assert.deepEqual(tolAsked(' 1e-3 '), { tol: 0.001 });
  assert.deepEqual(tolAsked(''), { tol: null });
  assert.deepEqual(tolAsked(undefined), { tol: null });
  for (const bad of ['0', '-0.5', 'abc', 'Infinity', 'NaN']) {
    const t = tolAsked(bad);
    assert.equal(t.tol, null);
    assert.match(t.bad, /is no positive number$/);
  }
});
