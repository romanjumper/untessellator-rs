// The site without a network (web/versions/offline.js), its worker run here on a made-up site, with the browser's caches
// and clients made up too: node --test web/versions/offline.test.mjs (the gate's web step runs it).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createHash } from 'node:crypto';
import vm from 'node:vm';

const source = readFileSync(new URL('./offline.js', import.meta.url), 'utf8'), ROOT = 'https://site.test/app/';
const sha = (x) => createHash('sha256').update(x).digest('hex');

// a browser at the site: `files` what it serves (by path), `net` whether it answers; `start()` starts the worker anew,
// its caches and its clients kept
function browser() {
  const kept = new Map(), url = (r) => (typeof r === 'string' ? r : r.url);
  const cache = (m) => ({
    match: async (r, o) => m.get(o?.ignoreSearch ? url(r).replace(/\?.*/, '') : url(r))?.clone(),
    put: async (r, v) => { m.set(url(r), v); }, delete: async (r) => m.delete(url(r)), keys: async () => [...m.keys()].map((u) => ({ url: u })),
  });
  const b = { files: {}, net: true, clients: [], kept, removed: false, on: {}, said: [], now: null };
  const caches = { open: async (n) => { if (!kept.has(n)) kept.set(n, new Map()); return cache(kept.get(n)); }, keys: async () => [...kept.keys()], has: async (n) => kept.has(n), delete: async (n) => kept.delete(n) };
  const fetch = async (r) => {
    if (!b.net) throw new TypeError('no network');
    const path = url(r).slice(ROOT.length).replace(/\?.*/, ''), body = b.files[path === '' || path.endsWith('/') ? `${path}index.html` : path];
    return body === undefined ? new Response('', { status: 404 }) : new Response(body);
  };
  b.start = () => {
    const self = { registration: { scope: ROOT, unregister: async () => { b.removed = true; } }, addEventListener: (k, f) => { b.on[k] = f; }, skipWaiting() {},
      clients: { claim: async () => {}, get: async (id) => b.clients.find((c) => c.id === id), matchAll: async (o) => b.clients.filter((c) => !o?.type || c.type === o.type) } };
    // (its clock stands still at `now` where that is set; a page kept is not waited for five seconds here)
    vm.runInNewContext(source, { self, caches, fetch, Response, URL, crypto, Date: { now: () => b.now ?? Date.now() }, console: { warn: (...x) => b.said.push(x.join(' ')) }, setTimeout: (f, ms, x) => { const t = setTimeout(f, ms, x); t.unref(); } });
  };
  // a page open at `path`, or a worker of one
  b.client = (id, path, type = 'window') => { const c = { id, type, url: ROOT + path, got: [], postMessage(m) { this.got.push(m); } }; b.clients.push(c); return c; };
  b.close = (id) => { b.clients = b.clients.filter((c) => c.id !== id); };
  b.get = async (path, more = {}) => { let out; b.on.fetch({ clientId: '', resultingClientId: '', ...more, request: { url: ROOT + path, method: 'GET', mode: 'cors', ...more.request }, respondWith: (p) => { out = p; } }); return (await out).text(); };
  b.visit = (path, id) => b.get(path, { request: { mode: 'navigate' }, resultingClientId: id });
  b.keep = async (client, folder, build) => { let done; b.on.message({ data: { keep: folder, build }, source: client, waitUntil: (p) => { done = p; } }); await done; };
  // the site as assemble.py lays it out: each folder's page saying `text`
  b.serve = (pages) => {
    const list = JSON.stringify({ latest: 'v2', versions: Object.keys(pages).filter((f) => f).map((f) => ({ tag: f.slice(0, -1), path: f })) });
    b.files = { 'versions.js': 'picker', 'versions.json': list };
    const told = {};
    for (const [f, text] of Object.entries(pages)) {
      const own = { [`${f}index.html`]: `page ${text}`, [`${f}app.js`]: `app ${text}` };
      Object.assign(b.files, own);
      told[f] = { build: text, files: Object.fromEntries(Object.entries({ ...own, 'versions.js': 'picker', 'versions.json': list }).map(([k, v]) => [k, sha(v)])) };
    }
    b.files['offline.json'] = JSON.stringify({ pages: told });
  };
  b.start();
  return b;
}

test('a page opened online once opens whole without a network', async () => {
  const b = browser();
  b.serve({ '': 'two', 'v1/': 'one', 'v2/': 'two' });
  const a = b.client('a', 'v1/');
  assert.equal(await b.visit('v1/', 'a'), 'page one');
  await b.keep(a, 'v1/', 'one');
  assert.deepEqual(a.got.map((m) => m.kept), ['v1/']);
  b.close('a'); b.net = false; b.start();
  b.client('c', 'v1/');
  assert.equal(await b.visit('v1/', 'c'), 'page one');
  assert.equal(await b.get('v1/app.js', { clientId: 'c' }), 'app one');
  // a painting's worker, not told whose it is
  b.client('w', 'v1/worker.js', 'worker');
  assert.equal(await b.get('v1/app.js', { clientId: 'w' }), 'app one');
  // the picker lists that release alone
  const list = JSON.parse(await b.get('versions.json', { clientId: 'c' }));
  assert.deepEqual([list.offline, list.latest, list.versions.map((v) => v.tag)], [true, '', ['v1']]);
  await assert.rejects(b.visit('v2/', 'd'), /no network/);
  await assert.rejects(b.visit('', 'd'), /no network/);
});

test('files of two builds are never mixed', async () => {
  const b = browser();
  b.serve({ 'master/': 'old' });
  const a = b.client('a', 'master/');
  await b.visit('master/', 'a');
  await b.keep(a, 'master/', 'old');
  // the site changes while that page is open: what it loads later is still its own, also once the new one is kept
  b.serve({ 'master/': 'new' });
  assert.equal(await b.get('master/app.js', { clientId: 'a' }), 'app old');
  const c = b.client('c', 'master/');
  assert.equal(await b.visit('master/', 'c'), 'page new');
  await b.keep(c, 'master/', 'new');
  b.start();
  assert.equal(await b.get('master/app.js', { clientId: 'a' }), 'app old');
  assert.equal(await b.get('master/app.js', { clientId: 'c' }), 'app new');
  // opened without a network, then back on it with another build there
  b.net = false;
  b.client('d', 'master/');
  assert.equal(await b.visit('master/', 'd'), 'page new');
  b.net = true; b.serve({ 'master/': 'newer' });
  assert.equal(await b.get('master/app.js', { clientId: 'd' }), 'app new');
  // the old one goes once its page is closed
  assert.ok(b.kept.has('untessellator-page:master/@old'));
  b.close('a');
  await b.keep(c, 'master/', 'new');
  assert.ok(!b.kept.has('untessellator-page:master/@old') && b.kept.has('untessellator-page:master/@new'));
});

test('of two builds kept in one millisecond the later opens', async () => {
  const b = browser();
  b.now = 1000;
  for (const build of ['old', 'new']) {
    b.serve({ 'master/': build });
    // (the page of the old one stays open, so its cache stays too)
    const c = b.client(build, 'master/');
    await b.visit('master/', build);
    await b.keep(c, 'master/', build);
  }
  assert.ok(b.kept.has('untessellator-page:master/@old'));
  b.net = false;
  assert.equal(await b.visit('master/', 'd'), 'page new');
});

test('a page is kept complete or not at all', async () => {
  const b = browser();
  b.serve({ 'v1/': 'one' });
  const a = b.client('a', 'v1/');
  // a file served that is not the list's, a file missing, a page of another build than the site's now
  for (const spoil of [(f) => { f['v1/app.js'] = 'app of another build'; }, (f) => { delete f['v1/app.js']; }]) {
    b.serve({ 'v1/': 'one' }); spoil(b.files);
    await b.keep(a, 'v1/', 'one');
  }
  b.serve({ 'v1/': 'one' });
  await b.keep(a, 'v1/', 'older');
  assert.equal(b.said.length, 2);
  assert.deepEqual([a.got.length, [...b.kept.keys()].filter((k) => k.includes('page:'))], [0, []]);
  b.net = false;
  await assert.rejects(b.visit('v1/', 'c'), /no network/);
});

test('online, the site is what is served; with no list any more, the worker goes', async () => {
  const b = browser();
  b.serve({ '': 'two', 'v2/': 'two' });
  const a = b.client('a', '');
  await b.keep(a, '', 'two');
  b.serve({ '': 'three', 'v2/': 'three' });
  assert.equal(await b.visit('', 'c'), 'page three');
  assert.equal(await b.get('app.js', { clientId: 'c' }), 'app three');
  assert.equal(JSON.parse(await b.get('versions.json', { clientId: 'a' })).offline, undefined);
  delete b.files['offline.json'];
  await b.keep(a, '', 'three');
  assert.ok(b.removed && b.kept.size <= 1);
});
