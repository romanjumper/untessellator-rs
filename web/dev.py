"""The page's development server (web/dev.sh): serves web/, watches the page and the Rust, rebuilds the module when
the Rust changes, and tells the open pages to reload (server-sent events at /__reload, a script added to index.html)."""
import functools, http.server, json, os, subprocess, sys, threading, time

from build_info import info

WEB = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(WEB)
PORT = int(sys.argv[1]) if len(sys.argv) > 1 else 8080
RELOAD = b"<script>new EventSource('/__reload').onmessage = () => location.reload();</script>\n"

changed = threading.Condition()
generation = 0


def files():
    """Each watched file's modification time: the page's own files, and the Rust the module is built from."""
    seen = {}
    for name in os.listdir(WEB):
        if name.endswith(('.js', '.html', '.css')):
            seen[os.path.join(WEB, name)] = 'page'
    for top in (os.path.join(ROOT, 'crates'), os.path.join(WEB, 'wasm')):
        for d, dirs, names in os.walk(top):
            dirs[:] = [x for x in dirs if x != 'target']
            for name in names:
                if name.endswith('.rs') or name == 'Cargo.toml':
                    seen[os.path.join(d, name)] = 'rust'
    out = {}
    for path, kind in seen.items():
        try:
            out[path] = (os.stat(path).st_mtime_ns, kind)
        except OSError:
            pass
    return out


def build():
    started = time.monotonic()
    print('building the module (web/build.sh --dev) ...', flush=True)
    r = subprocess.run([os.path.join(WEB, 'build.sh'), '--dev'], capture_output=True, text=True)
    if r.returncode != 0:
        print(r.stdout[-4000:] + r.stderr[-8000:], flush=True)
        print('\x1b[31mbuild failed: the page not reloaded\x1b[0m', flush=True)
        return False
    print(f'built in {time.monotonic() - started:.1f} s', flush=True)
    return True


def reload(why):
    global generation
    with changed:
        generation += 1
        changed.notify_all()
    print(f'{time.strftime("%H:%M:%S")} reload: {why}', flush=True)


def watch():
    last = files()
    while True:
        time.sleep(0.4)
        now = files()
        if now == last:
            continue
        # let a save of several files settle
        time.sleep(0.3)
        now = files()
        moved = [p for p in set(now) | set(last) if now.get(p) != last.get(p)]
        last = now
        rust = any(p.endswith(('.rs', 'Cargo.toml')) for p in moved)
        names = ', '.join(os.path.relpath(p, ROOT) for p in sorted(moved)[:4]) + (' ..' if len(moved) > 4 else '')
        if rust and not build():
            last = files()
            continue
        last = files()
        reload(names)


class Handler(http.server.SimpleHTTPRequestHandler):
    def end_headers(self):
        self.send_header('Cache-Control', 'no-store')
        super().end_headers()

    def log_message(self, *args):
        pass

    def do_GET(self):
        path = self.path.split('?')[0]
        if path == '/__reload':
            return self.events()
        if path in ('/', '/index.html'):
            body = open(os.path.join(WEB, 'index.html'), 'rb').read().replace(b'</body>', RELOAD + b'</body>', 1)
            self.send_response(200)
            self.send_header('Content-Type', 'text/html; charset=utf-8')
            self.send_header('Content-Length', str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        if path == '/pkg/build.json':
            return self.build_info()
        return super().do_GET()

    def build_info(self):
        """The commit and the changes as they are now (a change to the page, or a commit, builds nothing); when the
        module was built stays as build.sh wrote it."""
        b = info()
        try:
            with open(os.path.join(WEB, 'pkg', 'build.json'), encoding='utf-8') as f:
                b['built'] = json.load(f)['built']
        except (OSError, ValueError, KeyError):
            pass
        body = json.dumps(b).encode()
        self.send_response(200)
        self.send_header('Content-Type', 'application/json')
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def events(self):
        self.send_response(200)
        self.send_header('Content-Type', 'text/event-stream')
        self.end_headers()
        with changed:
            seen = generation
        try:
            while True:
                with changed:
                    changed.wait_for(lambda: generation != seen, timeout=15)
                    now = generation
                if now != seen:
                    self.wfile.write(b'data: reload\n\n')
                    self.wfile.flush()
                    return
                self.wfile.write(b': still here\n\n')
                self.wfile.flush()
        except (BrokenPipeError, ConnectionResetError):
            pass


def main():
    if not os.path.exists(os.path.join(WEB, 'pkg', 'untessellator_web.wasm')) and not build():
        sys.exit(1)
    threading.Thread(target=watch, daemon=True).start()
    server = http.server.ThreadingHTTPServer(('127.0.0.1', PORT), functools.partial(Handler, directory=WEB))
    server.daemon_threads = True
    print(f'serving web/ at http://localhost:{PORT} (reloads on every change; Ctrl+C stops)', flush=True)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass


main()
