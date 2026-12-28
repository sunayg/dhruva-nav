# SPDX-License-Identifier: GPL-3.0-or-later
"""Serve build/web on one address, gzipped, for phones on slow links.

python3 tool/serve.py <bind-ip> [port]
"""
import gzip
import http.server
import os
import sys
from functools import lru_cache

ROOT = os.path.join(os.path.dirname(__file__), "..", "build", "web")
SQUEEZE = (".js", ".wasm", ".json", ".html", ".css", ".otf", ".ttf", ".frag")


@lru_cache(maxsize=64)
def squeezed(path, mtime):
    with open(path, "rb") as f:
        return gzip.compress(f.read(), 6)


class Handler(http.server.SimpleHTTPRequestHandler):
    def __init__(self, *a, **k):
        super().__init__(*a, directory=ROOT, **k)

    def end_headers(self):
        self.send_header("Cache-Control", "no-cache")
        super().end_headers()

    def do_GET(self):
        path = self.translate_path(self.path)
        if os.path.isdir(path):
            path = os.path.join(path, "index.html")
        if (
            "gzip" in self.headers.get("Accept-Encoding", "")
            and path.endswith(SQUEEZE)
            and os.path.isfile(path)
        ):
            body = squeezed(path, os.path.getmtime(path))
            self.send_response(200)
            self.send_header("Content-Type", self.guess_type(path))
            self.send_header("Content-Encoding", "gzip")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            try:
                self.wfile.write(body)
            except ConnectionError:
                pass
            return
        super().do_GET()


if __name__ == "__main__":
    bind = sys.argv[1]
    port = int(sys.argv[2]) if len(sys.argv) > 2 else 8765
    http.server.ThreadingHTTPServer((bind, port), Handler).serve_forever()
