// The release picker on GitHub Pages, beside the page's title. It belongs to the site, not to a release:
// web/versions/assemble.py puts one copy at the site's root and its script tag into every release's page (so a page
// released before the picker has it too), with the release's tag (or `master`) in `data-version`. The list
// is versions.json beside this file. A page served or opened any other way (web/dev.sh, the one-file page) has no picker.
(() => {
  const script = document.currentScript;
  const root = new URL('./', script.src), current = script.dataset.version;

  function show({ latest, versions, offline }) {
    const title = document.getElementById('build');
    if (!title || !versions.some((v) => v.tag === current)) return;
    const pick = document.createElement('select');
    pick.id = 'version';
    pick.autocomplete = 'off';
    pick.setAttribute('aria-label', 'Release');
    pick.title = current === latest ? 'The release of this page: choose another to open its page'
      : `${current === 'master' ? "This page is master's, not a release" : 'The release of this page'} (the latest is ${latest || 'not kept here'}): choose another to open its page`;
    if (offline) pick.title += '. No network: only the releases kept in this browser are listed (each opened online once)';
    pick.style.cssText = 'font: inherit; padding: 2px 4px; border: 1px solid var(--line); border-radius: 5px; background: var(--panel); color: var(--text);';
    // the releases, then master's build, named by its commit
    const name = (v) => (v.kind === 'master' ? `master · ${v.commit.slice(0, 7)}` : v.tag);
    for (const [label, kind] of [['Releases', 'release'], ['Not released', 'master']]) {
      const group = Object.assign(document.createElement('optgroup'), { label });
      for (const v of versions.filter((x) => x.kind === kind)) {
        group.append(new Option(name(v) + (v.tag === latest ? ' (latest)' : v.prerelease ? ' (pre-release)' : ''), v.tag));
      }
      if (group.children.length) pick.append(group);
    }
    pick.value = current;
    pick.addEventListener('change', () => {
      const to = versions.find((v) => v.tag === pick.value);
      // each release is a page of its own: what is open in this one does not go along; a model edited does, through the
      // browser's storage (store.js), to a page that has it
      const open = !document.body.classList.contains('empty');
      if (!to || (open && !confirm(`Open the page of ${name(to)}? ${window.untessellatorKeep?.state.kept && !window.untessellatorKeep.state.stopped
        ? 'The model open here is kept in this browser: Restore on that page\'s start card opens it, unless that release is from before models were kept.'
        : 'The part open here, its painting and its edits are not carried over.'}`))) {
        pick.value = current;
        return;
      }
      // the latest is the site's root, the address to keep
      location.assign(to.tag === latest ? root : new URL(to.path, root));
    });
    // back from another release, the page kept by the browser: the picker names this one again
    addEventListener('pageshow', () => { pick.value = current; });
    // in place of the page's own label (a page from before the label has none)
    document.getElementById('buildKind')?.remove();
    title.after(pick);
  }

  // the page kept for use without a network (offline.js, the site's service worker), once it has loaded
  const worker = navigator.serviceWorker, folder = new URL('./', location.href).href.slice(root.href.length);
  if (worker && script.dataset.build && !navigator.connection?.saveData) {
    worker.addEventListener('message', (e) => {
      const title = document.getElementById('build');
      if (e.data?.kept === folder && title && !/without a network/.test(title.title)) title.title += '\nkept in this browser: opens without a network too';
    });
    const ask = () => worker.register(new URL('offline.js', root), { scope: root.href, updateViaCache: 'none' }).then(() => worker.ready)
      .then((r) => r.active.postMessage({ keep: folder, build: script.dataset.build })).catch((e) => console.warn('not kept for use without a network:', e));
    if (document.readyState === 'complete') ask(); else addEventListener('load', ask);
  }

  fetch(new URL('versions.json', root), { cache: 'no-cache' })
    .then((r) => (r.ok ? r.json() : Promise.reject(new Error(`versions.json: ${r.status}`))))
    .then(show)
    .catch((e) => console.warn('no release picker:', e));
})();
