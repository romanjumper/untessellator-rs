// The site on GitHub Pages without a network: its service worker, one copy at the site's root beside versions.js, which
// registers it from every release's page (a page released before it has it too). A page opened online once is kept
// whole in this browser, and opens from there when the network does not answer. What each page is made of is in
// offline.json, written with it by assemble.py: { pages: { '' (the root's) or '<tag>/': { build, files: { path in the
// site: its SHA-256 } } } }.
//
// Files of two builds are never mixed: a page is kept in a cache of its build's own, complete and every file checked, or
// not at all; and a page open is bound to one build's cache: the one it was opened from without a network, or the one
// just kept of the very build it runs. From then on all it loads comes from there, whatever the site serves meanwhile.
// A page not bound loads from the network as if this were not here.
//
// Page to worker: { keep: folder, build }; worker to page: { kept: folder } once it opens without a network.
const PAGE = 'untessellator-page:', BOUND = 'untessellator-bound';
const site = self.registration.scope;
const inSite = (path) => new URL(path, site).href;
const cacheOf = (folder, build) => `${PAGE}${folder}@${build}`;
const folderOf = (name) => name.slice(PAGE.length, name.lastIndexOf('@'));
// the mark put last in a page's cache: without it the cache is not complete
const WHOLE = inSite('.whole');

self.addEventListener('install', () => self.skipWaiting());
self.addEventListener('activate', (e) => e.waitUntil(self.clients.claim()));

// the caches complete, by folder: the one kept last (of two kept in one millisecond the one made later: `keys` lists
// them as they were made)
async function pages() {
  const out = new Map();
  for (const name of await caches.keys()) {
    if (!name.startsWith(PAGE)) continue;
    const mark = await (await caches.open(name)).match(WHOLE);
    if (!mark) continue;
    const at = Number(await mark.text()), folder = folderOf(name);
    if (!(out.get(folder)?.at > at)) out.set(folder, { name, at });
  }
  return out;
}

// ── which build a page open is bound to (kept in a cache: this worker is ended and started again at any time) ──
const boundAt = (id) => inSite(`.bound/${id}`);
const bind = async (id, name) => { if (id) await (await caches.open(BOUND)).put(boundAt(id), new Response(name)); };
async function bound(id) {
  if (!id) return null;
  const store = await caches.open(BOUND), own = await store.match(boundAt(id));
  if (own) return own.text();
  // a painting's worker: as the page of its folder that is bound
  const me = await self.clients.get(id);
  if (!me || me.type === 'window') return null;
  const folder = new URL('./', me.url).href;
  for (const c of await self.clients.matchAll({ type: 'window', includeUncontrolled: true })) {
    if (new URL('./', c.url).href !== folder) continue;
    const its = await store.match(boundAt(c.id));
    if (its) return its.text();
  }
  return null;
}
// the caches no longer of use let go: those not complete or not the last of their folder, unless a page open is bound to
// them or they are being filled; the bonds of pages closed too
const filling = new Set();
async function sweep() {
  const open = new Set((await self.clients.matchAll({ includeUncontrolled: true })).map((c) => boundAt(c.id)));
  const store = await caches.open(BOUND), used = new Set(filling);
  for (const r of await store.keys()) { if (open.has(r.url)) used.add(await (await store.match(r)).text()); else await store.delete(r); }
  for (const { name } of (await pages()).values()) used.add(name);
  for (const name of await caches.keys()) if (name.startsWith(PAGE) && !used.has(name)) await caches.delete(name);
}

// ── keeping a page ──────────────────────────────────────────────────────────
const hex = (buffer) => [...new Uint8Array(buffer)].map((b) => b.toString(16).padStart(2, '0')).join('');
// page `folder` of build `build` kept whole: true once it is; false when the site has another build by now (it is kept
// when that one is opened)
async function keep(folder, build) {
  const name = cacheOf(folder, build);
  if (await (await caches.open(name)).match(WHOLE)) return true;
  if (filling.has(name)) return false;
  filling.add(name);
  try {
    const r = await fetch(inSite('offline.json'), { cache: 'no-cache' });
    // the site has no such list any more: this worker takes itself away
    if (r.status === 404) {
      for (const n of await caches.keys()) if (n.startsWith(PAGE) || n === BOUND) await caches.delete(n);
      await self.registration.unregister();
      return false;
    }
    if (!r.ok) return false;
    const page = (await r.json()).pages[folder];
    if (page?.build !== build) return false;
    const cache = await caches.open(name);
    for (const [path, hash] of Object.entries(page.files)) {
      const got = await fetch(inSite(path), { cache: 'no-cache' });
      if (!got.ok) throw new Error(`${path}: ${got.status}`);
      const body = await got.arrayBuffer();
      if (hex(await crypto.subtle.digest('SHA-256', body)) !== hash) throw new Error(`${path}: not the file of this build`);
      await cache.put(inSite(path), new Response(body, { headers: { 'Content-Type': got.headers.get('Content-Type') ?? 'application/octet-stream' } }));
    }
    await cache.put(WHOLE, new Response(String(Date.now())));
    return true;
  } finally { filling.delete(name); }
}
self.addEventListener('message', (e) => {
  const { keep: folder, build } = e.data ?? {}, from = e.source;
  if (typeof folder !== 'string' || typeof build !== 'string') return;
  e.waitUntil((async () => {
    try {
      if (await keep(folder, build)) { await bind(from.id, cacheOf(folder, build)); from.postMessage({ kept: folder }); }
      await sweep();
    } catch (err) { console.warn('this page is not kept for use without a network:', err); await sweep().catch(() => {}); }
  })());
});

// ── answering ───────────────────────────────────────────────────────────────
// how long the network may take to answer a page kept before it is opened from here
const PATIENCE = 5000;
async function opened(e) {
  const url = new URL(e.request.url), path = url.href.slice(site.length).replace(/[?#].*$/, ''), all = await pages();
  const file = path === '' || path.endsWith('/') ? `${path}index.html` : path, folder = file.slice(0, file.lastIndexOf('/') + 1);
  const page = file.endsWith('index.html') ? all.get(folder) : null;
  const net = fetch(e.request);
  // a folder without its slash, as the server sends it on
  if (!page) return net.catch((err) => { if (all.has(`${path}/`)) return Response.redirect(inSite(`${path}/`)); throw err; });
  const slow = new Promise((r) => { setTimeout(r, PATIENCE, null); });
  const got = await Promise.race([net.catch(() => null), slow]);
  if (got) return got;
  const here = await (await caches.open(page.name)).match(inSite(file));
  if (!here) return net;
  await bind(e.resultingClientId, page.name);
  return here;
}
// the list of releases: the site's; without a network, those kept here
async function versions(request) {
  try { const r = await fetch(request); if (r.ok) return r; } catch { /* below */ }
  const all = await pages(), last = [...all.values()].sort((a, b) => b.at - a.at)[0];
  const listed = last && await (await caches.open(last.name)).match(inSite('versions.json'));
  if (!listed) return Response.error();
  const { latest, versions: list } = await listed.json(), root = all.has('');
  // (the latest is opened at the root)
  const there = list.filter((v) => (v.tag === latest && root) || all.has(v.path));
  return new Response(JSON.stringify({ latest: root ? latest : '', versions: there, offline: true }), { headers: { 'Content-Type': 'application/json' } });
}
async function loaded(e) {
  const name = await bound(e.clientId);
  const here = name && await caches.has(name) && await (await caches.open(name)).match(e.request, { ignoreSearch: true });
  if (!here) return fetch(e.request);
  // a painting's worker started by it is bound as it is
  if (e.resultingClientId) await bind(e.resultingClientId, name);
  return here;
}
self.addEventListener('fetch', (e) => {
  const { request } = e;
  if (request.method !== 'GET' || !request.url.startsWith(site)) return;
  e.respondWith(request.mode === 'navigate' ? opened(e) : request.url === inSite('versions.json') ? versions(request) : loaded(e));
});
