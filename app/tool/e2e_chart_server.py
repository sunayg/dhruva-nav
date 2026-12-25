#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""A tiny chart server for the end-to-end tests on an emulator (#109).

Makes one small MBTiles pack (solid magenta tiles at zoom 10 and 11 over
15-16 E, 43-44 N) and a chart source list that points at it, then serves
both on 127.0.0.1 (a free port unless --port says). The emulator reaches
it through `adb reverse tcp:<public port> tcp:<port>`, so the app sees it
as http://127.0.0.1:<public port>/ (8765). The tests never use the real
chart servers.

The pack is sent slowly (--rate bytes a second), so the app shows
Downloading for a few seconds. HEAD, Range (206) and Last-Modified work as
the app's download client expects.

Usage: e2e_chart_server.py <work dir> [--port 0] [--public-port 8765]
       [--rate 400000]
"""

import argparse
import email.utils
import http.server
import json
import math
import os
import sqlite3
import struct
import sys
import time
import zlib

PACK = "e2e-pack.mbtiles"
LIST = "list.json"
BBOX = [15.0, 43.0, 16.0, 44.0]  # west, south, east, north
ZOOMS = [10, 11]
MAGENTA = (255, 0, 255)
# Bytes that do not compress, so the download takes a few seconds.
PADDING = 2_000_000


def png(rgb, size=256):
    """A solid-colour RGB PNG."""
    row = b"\x00" + bytes(rgb) * size
    raw = row * size

    def chunk(kind, data):
        c = struct.pack(">I", len(data)) + kind + data
        return c + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)

    ihdr = struct.pack(">IIBBBBB", size, size, 8, 2, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", zlib.compress(raw, 9))
        + chunk(b"IEND", b"")
    )


def tile_x(lon, z):
    return int((lon + 180.0) / 360.0 * (1 << z))


def tile_y(lat, z):
    r = math.radians(lat)
    n = (1.0 - math.log(math.tan(r) + 1.0 / math.cos(r)) / math.pi) / 2.0
    return int(n * (1 << z))


def make_pack(path):
    if os.path.exists(path):
        os.remove(path)
    db = sqlite3.connect(path)
    db.executescript(
        """
        CREATE TABLE metadata (name TEXT, value TEXT);
        CREATE TABLE tiles (zoom_level INTEGER, tile_column INTEGER,
                            tile_row INTEGER, tile_data BLOB);
        CREATE UNIQUE INDEX tile_index ON tiles
            (zoom_level, tile_column, tile_row);
        CREATE TABLE e2e_padding (data BLOB);
        """
    )
    w, s, e, n = BBOX
    meta = {
        "name": "Dhruva e2e test pack",
        "format": "png",
        "minzoom": str(min(ZOOMS)),
        "maxzoom": str(max(ZOOMS)),
        "bounds": f"{w},{s},{e},{n}",
    }
    db.executemany("INSERT INTO metadata VALUES (?, ?)", meta.items())
    data = png(MAGENTA)
    count = 0
    for z in ZOOMS:
        for x in range(tile_x(w, z), tile_x(e, z) + 1):
            for y in range(tile_y(n, z), tile_y(s, z) + 1):
                tms = (1 << z) - 1 - y
                db.execute("INSERT INTO tiles VALUES (?, ?, ?, ?)", (z, x, tms, data))
                count += 1
    db.execute("INSERT INTO e2e_padding VALUES (?)", (os.urandom(PADDING),))
    db.commit()
    db.close()
    return count


def make_list(path, url, size):
    lst = {
        "schema": 1,
        "list_version": 1,
        "as_of": "2026-12-25",
        "sources": [
            {
                "id": "e2e",
                "name": "Dhruva test charts",
                "publisher": "Dhruva tests",
                "home": "https://github.com/sunayg/dhruva-nav",
                "format": "mbtiles",
                "archive": "none",
                "official": False,
                "planning_only": True,
                "licence": "GPL-3.0-or-later",
                "licence_url": "https://www.gnu.org/licenses/gpl-3.0.html",
                "attribution": "Dhruva tests",
                "keep": ["*.mbtiles"],
                "packs": [
                    {
                        "id": "e2e-pack",
                        "name": "Test pack",
                        "url": url,
                        "bytes": size,
                        "unpacked_bytes": size,
                        "edition": "2026-12-25",
                        "bbox_deg": BBOX,
                        "region": "e2e-test",
                    }
                ],
            }
        ],
    }
    with open(path, "w") as f:
        json.dump(lst, f, indent=1)


class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    root = "."
    rate = 400_000
    modified = email.utils.formatdate(time.time(), usegmt=True)

    def log_message(self, fmt, *args):
        sys.stderr.write("e2e-server: " + (fmt % args) + "\n")

    def _file(self):
        name = self.path.split("?", 1)[0].lstrip("/")
        if name not in (PACK, LIST):
            self.send_error(404)
            return None
        return os.path.join(self.root, name)

    def _head(self, status, length, total, start=None):
        self.send_response(status)
        self.send_header("Content-Length", str(length))
        self.send_header("Accept-Ranges", "bytes")
        self.send_header("Last-Modified", self.modified)
        if start is not None:
            end = start + length - 1
            self.send_header("Content-Range", f"bytes {start}-{end}/{total}")
        self.end_headers()

    def do_HEAD(self):
        path = self._file()
        if path:
            size = os.path.getsize(path)
            self._head(200, size, size)

    def do_GET(self):
        path = self._file()
        if not path:
            return
        size = os.path.getsize(path)
        start, end = 0, size - 1
        rng = self.headers.get("Range")
        partial = False
        if rng and rng.startswith("bytes="):
            a, _, b = rng[6:].partition("-")
            start = int(a) if a else 0
            end = min(int(b), size - 1) if b else size - 1
            if start >= size or start > end:
                self.send_response(416)
                self.send_header("Content-Range", f"bytes */{size}")
                self.send_header("Content-Length", "0")
                self.end_headers()
                return
            partial = True
        length = end - start + 1
        self._head(206 if partial else 200, length, size, start if partial else None)
        slow = os.path.basename(path) == PACK
        with open(path, "rb") as f:
            f.seek(start)
            left = length
            while left > 0:
                chunk = f.read(min(64 * 1024, left))
                if not chunk:
                    break
                try:
                    self.wfile.write(chunk)
                except (BrokenPipeError, ConnectionResetError):
                    return
                left -= len(chunk)
                if slow:
                    time.sleep(len(chunk) / self.rate)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("dir")
    ap.add_argument("--port", type=int, default=0)
    ap.add_argument("--public-port", type=int, default=8765)
    ap.add_argument("--rate", type=int, default=400_000)
    a = ap.parse_args()
    os.makedirs(a.dir, exist_ok=True)
    tiles = make_pack(os.path.join(a.dir, PACK))
    size = os.path.getsize(os.path.join(a.dir, PACK))
    url = f"http://127.0.0.1:{a.public_port}/{PACK}"
    make_list(os.path.join(a.dir, LIST), url, size)
    print(f"e2e-server: {PACK} {size} bytes, {tiles} tiles; list at /{LIST}", flush=True)
    Handler.root = a.dir
    Handler.rate = a.rate
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", a.port), Handler)
    port = srv.server_address[1]
    print(f"e2e-server: listening on 127.0.0.1:{port}", flush=True)
    srv.serve_forever()


if __name__ == "__main__":
    main()
