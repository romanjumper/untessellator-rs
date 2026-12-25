// The model kept on the user's computer, across versions of the page (web/store.js): node --test web/store.test.mjs (the
// gate's web step runs it). The browser's storage is a Map here, its transactions all or nothing.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { FORMATS, all, buildName, cornersHash, forget, inspect, isPacked, keeper, opened, pack, tale, unpack, write } from './store.js';

function memory() {
  let kept = new Map(), queue = Promise.resolve();
  return {
    get records() { return kept; },
    fail: null,
    run(mode, fn) {
      const mine = queue.then(async () => {
        const next = new Map(kept);
        const out = await fn({ get: async (k) => next.get(k), put: async (k, v) => { if (this.fail) throw this.fail; next.set(k, structuredClone(v)); }, delete: async (k) => { next.delete(k); }, keys: async () => [...next.keys()] });
        if (mode === 'readwrite') kept = next;
        return out;
      });
      queue = mine.catch(() => {});
      return mine;
    },
  };
}
const old = { version: '0.7.0', kind: 'release', tag: 'v0.7.0' }, late = { version: '0.8.0', kind: 'release', tag: 'v0.8.0' };
const list = async (s) => (await inspect(s)).map((x) => x.model);
const first = async (s) => (await list(s))[0];
const keys = (s, id) => [...s.records.keys()].filter((k) => k.startsWith(`${id}/`)).map((k) => k.slice(id.length + 1)).sort();
const rec = async (s, k) => s.records.get(`${(await first(s)).id}/${k}`);
const kept = async (s, id) => all(s, id ?? (await first(s)).id);
const bytes = (...x) => Uint8Array.from(x);
// a page of build `by`, its model `now`, saving at once
function page(store, by, now) {
  const p = { now, said: [], painting: { format: 1, asked: { tol: 0, face: 0, flow: 1 }, data: bytes(1) }, barriers: { format: 1, lines: [] } };
  p.keep = keeper({ store, build: () => by, current: () => p.now, painting: async () => p.painting, barriers: () => p.barriers, say: (t) => p.said.push(t), shown() {} }, 1e6);
  p.save = (...what) => { what.forEach((w) => p.keep.touched(w)); return p.keep.flush(); };
  p.reopen = async (id) => { const o = opened(await kept(store, id)); p.keep.open(o, true); return o; };
  p.keep.open();
  return p;
}
const part = (more = {}) => ({ name: 'part.stl', bytes: bytes(9, 9), edited: false, seams: 0, ...more });
// a painting a later version saved, in a format not read here
async function later(store, saved = Date.now() + 1000) {
  const model = await first(store), id = model.id;
  await store.run('readwrite', async (t) => { await t.put(`${id}/painting/7`, { format: 7, saved, by: late, data: bytes(7) }); await t.put(`${id}/model`, { ...model, by: late, saved }); });
}

test('a file only looked at is not kept, the first edit keeps all of it', async () => {
  const s = memory(), p = page(s, old, part());
  await p.save('painting');
  assert.equal(s.records.size, 0);
  p.now = part({ seams: 1 });
  await p.save('barriers');
  assert.deepEqual(keys(s, (await first(s)).id), ['barriers/1', 'file', 'model', 'painting/1']);
  assert.equal((await rec(s, 'painting/1')).edited, false);
  assert.equal(p.keep.state.kept, true);
  const o = opened(await kept(s));
  assert.deepEqual([o.data, o.painting.data, o.painting.asked.flow], [bytes(9, 9), bytes(1), 1]);
});

test('several models are kept side by side, each deleted alone', async () => {
  const s = memory(), a = page(s, old, part({ edited: true }));
  await a.save('painting');
  // the same file opened anew, and another
  await page(s, old, part({ edited: true })).save('painting');
  const c = page(s, old, part({ name: 'other.stl', edited: true }));
  c.painting = { ...c.painting, data: bytes(3) };
  await c.save('painting');
  const there = await list(s);
  assert.deepEqual(there.map((m) => m.name).sort(), ['other.stl', 'part.stl', 'part.stl']);
  assert.ok(there.every((m, i) => i === 0 || m.saved <= there[i - 1].saved));
  const other = there.find((m) => m.name === 'other.stl').id, rest = there.filter((m) => m.id !== other);
  await forget(s, rest[0].id);
  assert.deepEqual((await list(s)).map((m) => m.id).sort(), [other, rest[1].id].sort());
  assert.deepEqual(opened(await kept(s, other)).painting.data, bytes(3));
  assert.deepEqual(keys(s, rest[0].id), []);
  // one restored and edited: itself again, not another
  const p = page(s, old, part({ name: 'other.stl', edited: true }));
  await p.reopen(other);
  await p.save('painting');
  assert.equal((await list(s)).length, 2);
});

test('what is kept is told without opening it', async () => {
  const s = memory(), a = page(s, old, part({ edited: true, seams: 2 }));
  a.barriers = { format: 1, lines: [{}, {}] };
  await a.save('painting');
  let [it] = await inspect(s);
  assert.deepEqual([it.painting, it.seams, it.size, it.newer, it.refused], ['hand', 2, 3, null, null]);
  await later(s);
  [it] = await inspect(s);
  assert.deepEqual([it.painting, it.size, it.newer.format], ['hand', 4, 7]);
  await s.run('readwrite', (t) => t.put(`${it.model.id}/model`, { ...it.model, format: 2 }));
  assert.match((await inspect(s))[0].refused, /newer format/);
});

test('the model open, deleted, is kept anew with its next edit, and nobody else is blamed', async () => {
  const s = memory(), p = page(s, old, part({ edited: true }));
  await p.save('painting');
  const { id } = await first(s);
  await p.keep.drop(id);
  assert.deepEqual([s.records.size, p.keep.state.kept, p.keep.state.stopped], [0, false, null]);
  await p.save('painting');
  assert.equal((await list(s)).length, 1);
  assert.notEqual((await first(s)).id, id);
  assert.deepEqual([keys(s, (await first(s)).id), p.said], [['file', 'model', 'painting/1'], []]);
});

test('a format not known is not read, not removed by edits, and said', async () => {
  const s = memory();
  await page(s, late, part({ edited: true, seams: 2 })).save('painting');
  await later(s);
  const p = page(s, old, part()), o = await p.reopen();
  assert.equal(o.painting.format, 1);
  assert.deepEqual([o.unread.painting.format, o.newer.painting], [7, true]);
  const said = tale(o, old, { n: 2, lost: 0, moved: 0 });
  assert.ok(said.warn && /v0\.8\.0, is in a newer format: not read, still kept/.test(said.text) && /older one/.test(said.text), said.text);
  // painted here by the page alone: the later version's painting is still the newest
  await p.save('painting');
  assert.ok(opened(await kept(s)).newer.painting);
  // edited by hand here: both there, this one the newest
  p.now = part({ edited: true });
  await new Promise((r) => { setTimeout(r, 5); });
  const id = (await first(s)).id;
  await s.run('readwrite', async (t) => t.put(`${id}/painting/7`, { ...(await t.get(`${id}/painting/7`)), saved: Date.now() - 1 }));
  await p.save('painting');
  assert.deepEqual(keys(s, (await first(s)).id), ['barriers/1', 'file', 'model', 'painting/1', 'painting/7']);
  assert.deepEqual((await rec(s, 'painting/7')).data, bytes(7));
  assert.equal(opened(await kept(s)).newer.painting, false);
  // back in the later version: the newest it reads, whichever format; its save drops the older of the two
  const back = opened(await kept(s), { ...FORMATS, painting: 7 });
  assert.equal(back.painting.format, 1);
  assert.deepEqual(back.carried, []);
  await write(s, { model: { ...back.model, stamp: 'x' }, records: [['painting/7', { format: 7, saved: 1 }]], was: back.model.stamp }, { ...FORMATS, painting: 7 });
  assert.ok(!keys(s, id).includes('painting/1'));
});

test('a painting not made again stays until the part is edited', async () => {
  const s = memory(), p = page(s, old, part({ edited: true }));
  await p.save('painting');
  await p.reopen();
  p.keep.hold();
  p.painting = { ...p.painting, data: bytes(2) };
  p.now = part();
  await p.save('painting');
  assert.deepEqual((await rec(s, 'painting/1')).data, bytes(1));
  p.now = part({ edited: true });
  await p.save('painting');
  assert.deepEqual((await rec(s, 'painting/1')).data, bytes(2));
});

test('a model in a newer format is refused and left there', async () => {
  const s = memory();
  await page(s, late, part({ edited: true })).save('painting');
  const m = await first(s);
  await s.run('readwrite', async (t) => t.put(`${m.id}/model`, { ...m, format: 2, by: late }));
  await assert.rejects(async () => opened(await kept(s)), /v0\.8\.0 in a newer format/);
  assert.equal(s.records.size, 3);
});

test('a kind of record not known here is carried along', async () => {
  const s = memory();
  await page(s, late, part({ edited: true })).save('painting');
  const { id } = await first(s);
  await s.run('readwrite', (t) => t.put(`${id}/notes/1`, { text: 'x' }));
  const p = page(s, old, part({ edited: true }));
  await p.reopen();
  await p.save('painting');
  assert.ok(keys(s, id).includes('notes/1'));
  assert.ok(unpack(await p.keep.packed()).has('notes/1'));
});

test('two tabs: the one behind stops, and writes nothing', async () => {
  const s = memory(), a = page(s, old, part({ edited: true })), b = page(s, old, part({ edited: true }));
  await a.save('painting');
  await b.reopen();
  await a.save('painting');
  const stamp = (await first(s)).stamp;
  await b.save('painting');
  assert.equal((await first(s)).stamp, stamp);
  assert.match(b.said[0], /another tab/);
  assert.ok(b.keep.state.stopped);
  // removed in another tab: not brought back
  await forget(s, (await first(s)).id);
  await a.save('painting');
  assert.equal(s.records.size, 0);
  assert.ok(a.keep.state.stopped);
});

test('no room: said once, what was kept stays', async () => {
  const s = memory(), p = page(s, old, part({ edited: true }));
  await p.save('painting');
  s.fail = Object.assign(new Error('full'), { name: 'QuotaExceededError' });
  p.painting = { ...p.painting, data: bytes(2) };
  await p.save('painting');
  await p.save('painting');
  assert.equal(p.said.length, 1);
  assert.match(p.said[0], /no room left/);
  assert.deepEqual((await rec(s, 'painting/1')).data, bytes(1));
});

test('a painting that cannot be saved now is saved with the next change', async () => {
  const s = memory(), p = page(s, old, part({ edited: true })), good = p.painting;
  p.painting = { error: 'a brush stroke is open' };
  await p.save('painting');
  assert.equal(s.records.size, 0);
  p.painting = good;
  await p.save('barriers');
  assert.ok(await rec(s, 'painting/1'));
});

test('a .untess file: all of it back, what is not read here too; damaged, refused', async () => {
  const s = memory(), p = page(s, late, part({ edited: true, seams: 1, name: 'pièce.stl' }));
  await p.save('painting');
  await later(s);
  const file = await p.keep.packed(), there = unpack(file);
  assert.ok(isPacked(file) && !isPacked(bytes(1, 2, 3)));
  assert.deepEqual([...there.keys()].sort(), ['barriers/1', 'file', 'model', 'painting/1', 'painting/7']);
  const o = opened(there);
  assert.deepEqual([o.model.name, o.data, o.painting.data], ['pièce.stl', bytes(9, 9), bytes(1)]);
  assert.deepEqual(unpack(pack(there)), there);
  for (let n = 0; n < file.length; n++) assert.throws(() => unpack(file.slice(0, n)), undefined, `cut at ${n}`);
  const newer = file.slice(); newer[8] = 2;
  assert.throws(() => unpack(newer), /newer kind/);
  // opened from the file and edited, in a browser keeping nothing: the record not read here is kept too
  const other = memory(), q = page(other, old, part({ edited: true }));
  q.keep.open(o);
  await q.save('painting');
  assert.ok(await rec(other, 'painting/7'));
  assert.notEqual((await first(other)).id, o.model.id);
});

test('what is said: the version, the seams, a painting not made again', () => {
  const o = { model: { name: 'a.stl', by: old }, painting: { by: old }, barriers: null, unread: {}, newer: {} };
  assert.deepEqual(tale(o, old), { text: 'a.stl opened as it was kept, with its painting.', warn: false });
  assert.match(tale(o, late).text, /Saved by v0\.7\.0; this is v0\.8\.0\./);
  assert.ok(!tale(o, late).warn);
  assert.ok(tale(o, old, { n: 3, lost: 1, moved: 2 }).warn);
  assert.match(tale(o, old, null, 'other facets').text, /could not be made again \(other facets\)/);
  assert.equal(buildName({ version: '0.6.0', kind: 'master', commit: '0123456789' }), '0.6.0 (master 0123456)');
});

test('the corners\' hash: -0 as 0, their order counts, and it never changes', () => {
  assert.equal(cornersHash([0, 1, 2]), cornersHash([-0, 1, 2]));
  assert.notEqual(cornersHash([0, 1, 2]), cornersHash([1, 0, 2]));
  assert.equal(cornersHash([0, 1, 2.5, -3]), 'e3ca7e28f412a88d');
});

test('seams with a fitted curve among them are of format 2: an older version leaves them and says so', () => {
  const all = new Map([['model', { format: 1, name: 'a.stl' }], ['file', { data: [0] }], ['barriers/2', { format: 2, saved: 5, lines: [{ id: 1, points: [[0, 1], [4, 2]], closed: false, tol: 0.01, edges: 3 }] }]]);
  assert.equal(opened(all).barriers.lines.length, 1);
  const old = opened(all, { model: 1, painting: 1, barriers: 1 });
  assert.ok(old.barriers === null && old.newer.barriers && old.carried.some(([k]) => k === 'barriers/2'));
});
