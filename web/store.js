// The models edited, kept on the user's computer: in the browser's storage (IndexedDB) until the user deletes them, and
// in files (.untess) where the user saves them. A model is its file's bytes, its painting (the module's `save`, web/wasm/src/edit/save.rs) and its
// seams (barriers.js), each a record of its own with a format of its own, so that any release of the page opens what it
// can of what any other wrote. Every release on GitHub Pages is on one origin: they share this storage.
//
// THE RULES, which every later version keeps:
// - the database's version stays 1 for ever (a page asking for a lower version than the one there cannot open it at
//   all): what changes is a record's format, never the database;
// - a record's key names its kind and its format (`painting/1`); its format goes up only when a reader of the one before
//   would read it wrong, and it is written in the lowest format that holds it;
// - a record of a format not known here is never read or changed, and goes only with its model, when the user deletes that;
// - of the formats known the newest saved is opened; what was not read is said (`tale`).
//
// The keys in the browser's storage begin with the model's id and a slash; in a file, of one model, and in what is below
// but the storage they do not: `model` { format, id, stamp, name, size, saved, by }, `file` { data }, `painting/N` { format, saved, by,
// edited, asked, data }, `barriers/N` { format, saved, by, facets, hash, next, lines }. `by`: the build that wrote it
// (pkg/build.json's version, tag, kind, commit); `stamp`: which save, so that a tab never writes over another's.

// the formats read here, each the newest written
// (barriers 2, painting 2: seams, a patch's curves, fitted through vertices among them; without any, 1 is written)
export const FORMATS = { model: 1, painting: 2, barriers: 2 };
const KINDS = ['painting', 'barriers'];
// the milliseconds without a change before it is saved
export const WAIT = 1000;

const formatOf = (key) => { const m = /^([a-z]+)\/([1-9][0-9]*)$/.exec(key); return m && { kind: m[1], format: +m[2] }; };

// ── reading what is kept ────────────────────────────────────────────────────
// the records `all` (a Map by key) as this version opens them: { model, data (the file's bytes), painting, barriers (each
// the newest record it reads, or null), unread (by kind: the newest record it cannot read, or null), newer (by kind:
// whether that one was saved after the one read), carried (every record not read here, [key, record], kept as it is) };
// throws when the model itself is not for this version
export function opened(all, known = FORMATS) {
  const model = all.get('model'), data = all.get('file')?.data;
  if (!model) throw new Error('no model in it');
  if (!(model.format <= known.model)) throw new Error(`it was saved by ${buildName(model.by)} in a newer format (${model.format}) than this version reads (${known.model})`);
  if (!data?.length) throw new Error('its mesh file is missing');
  const out = { model, data, painting: null, barriers: null, unread: { painting: null, barriers: null }, newer: { painting: false, barriers: false }, carried: [] };
  for (const [key, rec] of all) {
    if (key === 'model' || key === 'file') continue;
    const f = formatOf(key), here = f && KINDS.includes(f.kind);
    if (!here || f.format > known[f.kind]) out.carried.push([key, rec]);
    if (!here) continue;
    const into = f.format > known[f.kind] ? out.unread : out;
    if (!into[f.kind] || rec.saved > into[f.kind].saved) into[f.kind] = rec;
  }
  for (const k of KINDS) out.newer[k] = !!out.unread[k] && !(out[k]?.saved >= out.unread[k].saved);
  return out;
}

// a build as the page names it: a release's tag, else the version and its commit
export const buildName = (by) => (!by?.version ? 'an unknown version' : by.kind === 'release' && by.tag ? by.tag
  : `${by.version} (${by.kind ?? 'local'}${by.commit ? ` ${by.commit.slice(0, 7)}` : ''})`);

// what is said once a model is open (`o`, opened's): { text, warn }; `here`: this build; `seams`: how barriers.js took the
// seams ({ n, lost, moved } or { error }; null: none); `failed`: why the painting was not made again (null: it was)
export function tale(o, here, seams = null, failed = null) {
  const s = [], plural = (n, w) => `${n} ${w}${n === 1 ? '' : 's'}`;
  let warn = false;
  const got = [o.painting && !failed ? 'its painting' : '', seams?.n ? plural(seams.n, 'seam') : ''].filter(Boolean);
  s.push(`${o.model.name} opened as it was kept${got.length ? `, with ${got.join(' and ')}` : ''}.`);
  for (const [k, what] of [['painting', 'painting'], ['barriers', 'seams']]) {
    if (!o.newer[k]) continue;
    warn = true;
    const by = buildName(o.unread[k].by);
    s.push(k === 'painting'
      ? `The ${what} last saved, by ${by}, is in a newer format: not read, still kept for that version.${o.painting && !failed ? ` Shown is an older one, saved by ${buildName(o.painting.by)}.` : ''}`
      : `The ${what} last saved, by ${by}, are in a newer format: not read, still kept for that version.${seams?.n ? ` Shown are older ones, saved by ${buildName(o.barriers.by)}.` : ''}`);
  }
  if (failed) { warn = true; s.push(`Its painting could not be made again (${failed}): it stays kept until the part is edited.`); }
  if (seams?.error) { warn = true; s.push(`Its seams could not be read (${seams.error}): they stay kept until seams are drawn.`); }
  if (seams?.lost) { warn = true; s.push(`${plural(seams.lost, 'seam')} could not be placed on the mesh.`); }
  if (seams?.moved) { warn = true; s.push(`${plural(seams.moved, 'seam')} run${seams.moved === 1 ? 's' : ''} another way in this version than when saved: check ${seams.moved === 1 ? 'it' : 'them'} in Barriers.`); }
  if (!warn && buildName(o.model.by) !== buildName(here)) s.push(`Saved by ${buildName(o.model.by)}; this is ${buildName(here)}.`);
  if (!o.painting && !o.newer.painting) s.push('No painting was kept with it: press Paint.');
  else if (!o.painting || failed) s.push('Press Paint to paint it here.');
  return { text: s.join(' '), warn };
}

// ── the file (.untess) ──────────────────────────────────────────────────────
// the mark, a version (u32, little-endian), the head's length (u32), the head (JSON: { records: [{ key, record, length }] },
// `length` its data's bytes, null: no data), then the records' data one after the other
const MARK = [0x55, 0x54, 0x45, 0x53, 0x53, 0x0d, 0x0a, 0x1a];
const FILE = 1;
export const isPacked = (bytes) => bytes.length >= 16 && MARK.every((b, i) => bytes[i] === b);
export function pack(all) {
  const records = [...all].map(([key, { data, ...record }]) => ({ key, record, length: data ? data.length : null }));
  const head = new TextEncoder().encode(JSON.stringify({ records }));
  const out = new Uint8Array(16 + head.length + records.reduce((n, r) => n + (r.length ?? 0), 0)), view = new DataView(out.buffer);
  out.set(MARK);
  view.setUint32(8, FILE, true); view.setUint32(12, head.length, true);
  out.set(head, 16);
  let at = 16 + head.length;
  for (const { data } of all.values()) if (data) { out.set(data, at); at += data.length; }
  return out;
}
export function unpack(bytes) {
  if (!isPacked(bytes)) throw new Error('not a .untess file');
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength), version = view.getUint32(8, true), long = view.getUint32(12, true);
  if (version !== FILE) throw new Error(`the file is of a newer kind (${version}) than this version reads (${FILE})`);
  if (16 + long > bytes.length) throw new Error('the file is cut short');
  let records;
  try { ({ records } = JSON.parse(new TextDecoder('utf-8', { fatal: true }).decode(bytes.subarray(16, 16 + long)))); } catch { /* said below */ }
  if (!Array.isArray(records)) throw new Error('the file is damaged');
  const all = new Map();
  let at = 16 + long;
  for (const { key, record, length } of records) {
    if (typeof key !== 'string' || !record || typeof record !== 'object' || !(length === null || (Number.isInteger(length) && length >= 0))) throw new Error('the file is damaged');
    if (at + (length ?? 0) > bytes.length) throw new Error('the file is cut short');
    all.set(key, length === null ? { ...record } : { ...record, data: bytes.slice(at, at + length) });
    at += length ?? 0;
  }
  return all;
}

// the facets' corners `pos` (nine float32 a facet), hashed: seams are of these facets in this order
export function cornersHash(pos) {
  const f = new Float32Array(1), u = new Uint32Array(f.buffer);
  let a = 0x811c9dc5, b = 0x9e3779b9;
  for (let i = 0; i < pos.length; i++) {
    f[0] = pos[i] === 0 ? 0 : pos[i];
    a = Math.imul(a ^ u[0], 0x01000193); a ^= a >>> 15;
    b = Math.imul(b ^ u[0], 0x85ebca6b); b ^= b >>> 13;
  }
  return [a, b].map((x) => (x >>> 0).toString(16).padStart(8, '0')).join('');
}

// ── the browser's storage ───────────────────────────────────────────────────
// `run(mode, fn)`: `fn` given { get, put, delete, keys } (each a promise) in one transaction: all of it kept or none. Null
// where the browser gives none
export function browserStore(idb = globalThis.indexedDB) {
  if (!idb) return null;
  const asked = (r) => new Promise((ok, no) => { r.onsuccess = () => ok(r.result); r.onerror = () => no(r.error); });
  let db = null;
  const open = () => (db ??= new Promise((ok, no) => {
    // version 1, for ever (see the rules)
    const r = idb.open('untessellator', 1);
    r.onupgradeneeded = () => r.result.createObjectStore('kept');
    r.onsuccess = () => { r.result.onversionchange = r.result.onclose = () => { r.result.close(); db = null; }; ok(r.result); };
    r.onerror = () => no(r.error);
  }).catch((err) => { db = null; throw err; }));
  return {
    async run(mode, fn) {
      const tx = (await open()).transaction('kept', mode), s = tx.objectStore('kept');
      const ended = new Promise((ok, no) => { tx.oncomplete = ok; tx.onabort = tx.onerror = () => no(tx.error ?? new Error('the browser stopped the saving')); });
      ended.catch(() => {});
      let out;
      try {
        out = await fn({ get: (k) => asked(s.get(k)), put: (k, v) => asked(s.put(v, k)), delete: (k) => asked(s.delete(k)), keys: () => asked(s.getAllKeys()) });
      } catch (err) { try { tx.abort(); } catch { /* ended already */ } throw err; }
      await ended;
      return out;
    },
  };
}

// the keys of model `id`, without it
const keysOf = async (t, id) => (await t.keys()).filter((k) => k.startsWith(`${id}/`)).map((k) => k.slice(id.length + 1));
// every record of model `id`, by key
export const all = (store, id) => store.run('readonly', async (t) => {
  const out = new Map();
  for (const k of await keysOf(t, id)) out.set(k, await t.get(`${id}/${k}`));
  return out;
});
// what is kept, the last saved first, without a mesh file read: each { model (its record), size (the bytes of all of
// it), painting ('hand': edited by hand, 'plain', or null: none read here), seams (how many read here), newer (the
// record of a later version's that is not read here though the newest, or null), refused (why this version cannot open it,
// or null) }
export const inspect = (store, known = FORMATS) => store.run('readonly', async (t) => {
  const out = [];
  for (const key of await t.keys()) {
    if (!/^[^/]+\/model$/.test(key)) continue;
    const model = await t.get(key), id = key.slice(0, -'/model'.length), it = { model, size: model.size ?? 0, painting: null, seams: 0, newer: null, refused: null };
    // (the file's bytes are the big part: not read, `model.size` says how many)
    const recs = new Map([['model', model], ['file', { data: [0] }]]);
    for (const k of await keysOf(t, id)) if (!recs.has(k)) { const r = await t.get(`${id}/${k}`); recs.set(k, r); it.size += r.data?.length ?? 0; }
    try {
      const o = opened(recs, known);
      it.painting = o.painting && (o.painting.edited ? 'hand' : 'plain');
      it.seams = o.barriers?.lines.length ?? 0;
      it.newer = KINDS.map((k) => o.newer[k] && o.unread[k]).find(Boolean) || null;
    } catch (err) { it.refused = err.message; }
    out.push(it);
  }
  return out.sort((a, b) => b.model.saved - a.model.saved);
});
export const forget = (store, id) => store.run('readwrite', async (t) => { for (const k of await keysOf(t, id)) await t.delete(`${id}/${k}`); });

// one save: `model` (its record, `stamp` this save's), `records` ([key, record]: what changed). `was`: the stamp of the
// save this page made or opened (null: this model is not kept yet: all of it is written, `file` its bytes and `carried`
// the records it came with that are not read here). False and nothing written when what is kept is no more what this
// page last knew: another tab saved it, or deleted it. The other models are not touched
export const write = (store, { model, file, records, carried = [], was }, known = FORMATS) => store.run('readwrite', async (t) => {
  const put = (key, rec) => t.put(`${model.id}/${key}`, rec);
  if (was !== null) {
    if ((await t.get(`${model.id}/model`))?.stamp !== was) return false;
  } else {
    await put('file', { data: file });
    for (const [k, rec] of carried) await put(k, rec);
  }
  await put('model', model);
  for (const [key, rec] of records) {
    // the same kind in another format read here is the older one of the two; one not read here stays
    const { kind } = formatOf(key);
    for (const k of await keysOf(t, model.id)) { const f = formatOf(k); if (k !== key && f?.kind === kind && f.format <= known[kind]) await t.delete(`${model.id}/${k}`); }
    await put(key, rec);
  }
  return true;
});

// ── keeping the model open as it is edited ──────────────────────────────────
const fresh = () => [...crypto.getRandomValues(new Uint8Array(12))].map((b) => b.toString(16).padStart(2, '0')).join('');

// `d`: `store` (browserStore's, or null), `build()` this build, `current()` the page's model now ({ name, bytes, edited
// (by hand, applied or not), seams (their count) }, or null), `painting()` a promise of its painting ({ format, data,
// asked }, { error }, or null: none) and `barriers()` its seams ({ format, … }, or null: never read), `say(text)` a
// warning, `shown()` when what is kept changed (`state`)
export function keeper(d, wait = WAIT) {
  // `id`: the model open; `stamp`: the save kept of it (null: not kept); `carried`: its records not read here;
  // `shadow`: whether the newest painting is one not read here, or not made again (a painting nobody edited then does not take its place);
  // `stopped`: why it is not kept any more; `dirty`: what changed since the last save
  const K = { id: null, stamp: null, carried: [], shadow: false, stopped: null, dirty: new Set(), timer: 0, saving: null };
  const stop = (why) => { K.stopped = why; K.dirty.clear(); d.say(why); d.shown(); };
  // a file opened: `o` what it was kept as (opened's), `stored` whether it is one the browser keeps. Any other is a model
  // of its own, whatever its name: kept beside those there once edited, never in their place
  function open(o = null, stored = false) {
    clearTimeout(K.timer);
    Object.assign(K, { id: stored ? o.model.id : fresh(), stamp: stored ? o.model.stamp : null, carried: o?.carried ?? [], shadow: !!o?.newer.painting, stopped: null, dirty: new Set(), timer: 0 });
    d.shown();
  }
  const record = (x, more = {}) => ({ ...x, ...more, saved: Date.now(), by: d.build() });
  const modelOf = (now, stamp) => record({ format: 1, id: K.id, stamp, name: now.name, size: now.bytes.length });
  // the painting and the seams there are, as records
  async function records(want, now) {
    const out = [];
    if (want.has('painting')) {
      const p = await d.painting();
      if (p?.error) throw new Error(p.error);
      if (p) out.push([`painting/${p.format}`, record(p, { edited: now.edited })]);
    }
    if (want.has('barriers')) { const b = d.barriers(); if (b) out.push([`barriers/${b.format}`, record(b)]); }
    return out;
  }
  // `what` ('painting', 'barriers') changed: saved after a while without another change
  function touched(what) {
    if (!d.store || K.stopped || K.id === null) return;
    K.dirty.add(what);
    clearTimeout(K.timer);
    K.timer = setTimeout(flush, wait);
  }
  // what changed saved now, one save after the other
  function flush() {
    clearTimeout(K.timer); K.timer = 0;
    const id = K.id;
    // an instance let go with its painting asked for never answers: the next save does not wait for it for ever
    const before = !K.saving ? Promise.resolve() : new Promise((r) => { const t = setTimeout(r, 10 * wait); K.saving.finally(() => { clearTimeout(t); r(); }); });
    const mine = before.then(() => (K.id === id ? save() : null)).finally(() => { if (K.saving === mine) K.saving = null; });
    K.saving = mine;
    return mine;
  }
  async function save() {
    const now = d.current(), id = K.id, first = K.stamp === null;
    if (!d.store || K.stopped || !now || !K.dirty.size) return;
    // only a model edited is kept; from then on whatever becomes of it is kept
    if (first && !now.edited && !now.seams) { K.dirty.clear(); return; }
    const want = new Set(first ? KINDS : K.dirty);
    if (first && !now.seams) want.delete('barriers');
    if (K.shadow && !now.edited) want.delete('painting');
    K.dirty.clear();
    let recs;
    // (a stroke open, a painting not kept any more: tried again with the next change)
    try { recs = await records(want, now); } catch { if (K.id === id) want.forEach((w) => K.dirty.add(w)); return; }
    if (K.id !== id || K.stopped || (!first && !recs.length)) return;
    const stamp = fresh();
    let out;
    try { out = await write(d.store, { model: modelOf(now, stamp), file: now.bytes, records: recs, carried: K.carried, was: K.stamp }); } catch (err) {
      if (K.id === id) stop(`Not kept in this browser (${err?.name === 'QuotaExceededError' ? 'no room left: delete models in Storage' : err?.message ?? err}): use Save to keep the edits in a file.`);
      return;
    }
    if (K.id !== id) return;
    if (!out) { stop('This model was changed or deleted in this browser\'s storage by another tab: this tab\'s edits are not kept there any more. Use Save to keep them in a file.'); return; }
    K.stamp = stamp;
    if (recs.some(([k]) => k.startsWith('painting/'))) K.shadow = false;
    // (a browser asked may keep it when room runs low; it says no without harm)
    if (first) { try { globalThis.navigator?.storage?.persist?.()?.catch?.(() => {}); } catch { /* not asked */ } }
    d.shown();
  }
  // the model as it is now, as a file's bytes, with the records of it not read here
  async function packed() {
    const now = d.current();
    let carried = K.carried;
    if (K.stamp !== null) { try { const o = opened(await all(d.store, K.id)); carried = o.carried; } catch { /* those it came with */ } }
    const recs = await records(new Set(KINDS), now);
    return pack(new Map([['model', modelOf(now, fresh())], ['file', { data: now.bytes }], ...carried, ...recs]));
  }
  // model `id` deleted from what the browser keeps: the one open, edited again, is kept as a new one
  async function drop(id) {
    await forget(d.store, id);
    if (id !== K.id) return;
    clearTimeout(K.timer);
    Object.assign(K, { id: fresh(), stamp: null, timer: 0 });
    K.dirty.clear();
    d.shown();
  }
  // the painting kept could not be made again here: one nobody edited does not take its place
  const hold = () => { K.shadow = true; };
  return { open, hold, drop, touched, flush, packed, get pending() { return K.dirty.size > 0 || !!K.saving; }, get state() { return { id: K.id, kept: K.stamp !== null, stopped: K.stopped }; } };
}
