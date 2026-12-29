# SPDX-License-Identifier: GPL-3.0-or-later
"""Stand-in forecast servers for the weather end-to-end test: NOAA NOMADS
(the GFS and GFS-Wave filters) and grib.bosun.io (/models, /grib), over HTTPS
with a certificate made for the run. The weather is made up and always the
same for a place, a time and a model, so a test knows what must show:

    GFS      wind from the west, 12 kn        ECMWF    from the south, 24 kn
    others   from the north, 18 kn            currents set east, 1.5 kn

(a little more to the north and with each hour, so steps differ).

It misbehaves on request (`server.fault(...)`), as servers and links do.

Run alone, `python3 standin.py --port 8443`, it serves until stopped.
"""

import argparse
import datetime as dt
import json
import re
import socket
import ssl
import struct
import subprocess
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlsplit

import numpy as np

from grib2 import message

KN = 0.514444
UTC = dt.timezone.utc
RES = {
    "ecmwf0p25": 0.25, "ecmwf0p1": 0.1, "ecmwfaifs0p25": 0.25, "dwdicon0p25": 0.25,
    "dwdicon0p125": 0.125, "gdps0p15": 0.15, "arpege0p25": 0.25,
    "rtofs0p25": 0.25, "rtofs0p1": 0.1, "smoc0p083": 1 / 12,
}
LONGEST = {"arpege0p25": 102, "dwdicon0p25": 180, "dwdicon0p125": 180, "gdps0p15": 240,
           "rtofs0p25": 192, "rtofs0p1": 192, "smoc0p083": 239}
CURRENTS = ("rtofs", "smoc")


def certificate(folder):
    """A root the test app trusts and a server certificate under it."""
    d = Path(folder)
    d.mkdir(parents=True, exist_ok=True)

    def run(*a):
        subprocess.run(["openssl", *a], check=True, capture_output=True, cwd=d)

    ec = ["-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes"]
    run("req", "-x509", *ec, "-keyout", "ca.key", "-out", "ca.pem", "-days", "30",
        "-subj", "/CN=Dhruva e2e root", "-addext", "basicConstraints=critical,CA:TRUE",
        "-addext", "keyUsage=critical,keyCertSign")
    run("req", *ec, "-keyout", "srv.key", "-out", "srv.csr", "-subj", "/CN=stand-in")
    (d / "ext").write_text(
        "subjectAltName=DNS:grib.bosun.io,DNS:nomads.ncep.noaa.gov\n"
        "basicConstraints=CA:FALSE\nextendedKeyUsage=serverAuth\n")
    run("x509", "-req", "-in", "srv.csr", "-CA", "ca.pem", "-CAkey", "ca.key",
        "-CAcreateserial", "-days", "30", "-extfile", "ext", "-out", "srv.pem")
    run("x509", "-in", "ca.pem", "-outform", "DER", "-out", "ca.der")
    return d


def axis(low, high, res):
    """The grid's points inside [low, high]."""
    a, b = int(np.ceil(low / res - 1e-6)), int(np.floor(high / res + 1e-6))
    return np.arange(a, b + 1) * res


def wind(model, lats, lons, hour):
    """(u, v) in m/s."""
    la, lo = np.meshgrid(lats, lons, indexing="ij")
    more = 1 + 0.02 * (la - la.mean()) + 0.004 * hour + 0.03 * np.sin(lo)
    if model == "gfs":
        return 12 * KN * more, 0 * la
    if model.startswith("ecmwf"):
        return 0 * la, 24 * KN * more
    return 0 * la, -18 * KN * more


def fields(model, run, hour, lats, lons, want):
    """The GRIB messages of one step."""
    def m(disc, cat, num, level, values, since=None):
        return message(run, hour, disc, cat, num, level, lats, lons, values, since)

    la, lo = np.meshgrid(lats, lons, indexing="ij")
    out = b""
    if "current" in want:
        out += m(10, 1, 2, (1, 0), 0.8 + 0 * la) + m(10, 1, 3, (1, 0), 0.1 + 0 * la)
    u, v = wind(model, lats, lons, hour)
    if "wind" in want:
        out += m(0, 2, 2, (103, 10), u) + m(0, 2, 3, (103, 10), v)
    if "gust" in want:
        out += m(0, 2, 22, (1, 0), 1.4 * np.hypot(u, v))
    if "pressure" in want:
        out += m(0, 3, 1, (101, 0), (1012 + 0.8 * (la - la.mean()) - 0.05 * hour) * 100)
    if "rain" in want and hour > 0:
        since = (hour - 1) // 6 * 6
        out += m(0, 1, 8, (1, 0), (0.6 + 0.3 * np.sin(la)) * (hour - since) + 0 * lo, since)
    if "waves" in want:
        out += m(10, 0, 3, (1, 0), 1.8 + 0.05 * (la - la.mean()))
        out += m(10, 0, 11, (1, 0), 7 + 0 * la) + m(10, 0, 10, (1, 0), 260 + 0 * la)
    return out


class Fault:
    """What goes wrong with a request whose address holds `match`: after
    `after` of them went well, for the next `times` (None: until cleared)."""

    def __init__(self, kind, match="", after=0, times=None, **more):
        self.kind, self.match, self.after, self.times, self.more = kind, match, after, times, more
        self.hits = 0

    def takes(self, url):
        if self.match not in url:
            return False
        if self.after > 0:
            self.after -= 1
            return False
        if self.times is not None and self.hits >= self.times:
            return False
        self.hits += 1
        return True


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    server: "StandIn"

    def log_message(self, *a):
        pass

    def _send(self, status, body, kind="application/octet-stream", rate=None, cut=None):
        self.send_response(status)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Connection", "close")
        self.end_headers()
        self.close_connection = True
        if cut is not None:
            self.wfile.write(body[: int(len(body) * cut)])
            self.wfile.flush()
            # RST, as a link that goes away mid-reply.
            self.connection.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("ii", 1, 0))
            self.connection.close()
            return
        if rate:
            for i in range(0, len(body), max(1, rate // 4)):
                self.wfile.write(body[i : i + max(1, rate // 4)])
                self.wfile.flush()
                time.sleep(0.25)
            return
        self.wfile.write(body)

    def do_GET(self):
        s = self.server
        url = f"{self.headers.get('Host', '')}{self.path}"
        fault = next((f for f in s.faults if f.takes(url)), None)
        s.log.append((time.time(), url, fault.kind if fault else "ok"))
        time.sleep(s.delay_s)
        k = fault.kind if fault else None
        try:
            if k == "status":
                return self._send(fault.more["status"], fault.more.get("body", "").encode(), "text/plain")
            if k == "html":
                return self._send(200, b"<html><head><title>" + fault.more.get("title", "Error").encode()
                                  + b"</title></head><body>no</body></html>", "text/html")
            if k == "silent":
                time.sleep(fault.more.get("seconds", 60))
                self.close_connection = True
                return None
            if k == "drop":
                self.close_connection = True
                self.connection.close()
                return None
            status, body, kind = s.answer(self.headers.get("Host", ""), self.path)
            if k == "garbage":
                body = b"GRIB" + bytes(200)
            self._send(status, body, kind, rate=fault.more["rate"] if k == "slow" else None,
                       cut=fault.more.get("part", 0.5) if k == "cut" else None)
        except (OSError, ValueError):
            self.close_connection = True


class StandIn(ThreadingHTTPServer):
    daemon_threads = True
    allow_reuse_address = True

    def __init__(self, certs, port=0, posted_h=5):
        super().__init__(("127.0.0.1", port), Handler)
        ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        ctx.load_cert_chain(f"{certs}/srv.pem", f"{certs}/srv.key")
        self.ctx = ctx
        self.faults, self.log = [], []
        # Real servers take a moment.
        self.delay_s = 0.15
        # Hours after its start that a run is on the server.
        self.posted_h = posted_h
        # The servers' clock stands still, so no new run comes in mid-case.
        self.now = dt.datetime.now(UTC)
        # The last hour of a run that has wind; None: all have.
        self.wind_until = None

    def finish_request(self, request, client_address):
        # The handshake here, in the request's own thread.
        try:
            request = self.ctx.wrap_socket(request, server_side=True)
        except OSError:
            return
        super().finish_request(request, client_address)

    def handle_error(self, request, client_address):
        pass

    def fault(self, kind, **k):
        self.faults.append(Fault(kind, **k))

    def reset(self):
        self.faults, self.log, self.delay_s = [], [], 0.15

    def newest(self):
        t = self.now - dt.timedelta(hours=self.posted_h)
        return t.replace(hour=t.hour // 6 * 6, minute=0, second=0, microsecond=0)

    def answer(self, host, path):
        u = urlsplit(path)
        q = {k: v[0] for k, v in parse_qs(u.query, keep_blank_values=True).items()}
        if host.startswith("nomads") and "filter_gfs" in u.path:
            return self._noaa(u.path, q)
        if host.startswith("grib.bosun.io") and u.path == "/models":
            run = self.newest()
            return 200, json.dumps([
                {"name": n, "status": "ok", "resolution": r, "maxlength": LONGEST.get(n, 360),
                 "lastrun": run.strftime("%Y%m%d" if n.startswith("rtofs") else "%Y%m%d%H")}
                for n, r in RES.items()]).encode(), "application/json"
        if host.startswith("grib.bosun.io") and u.path == "/grib":
            return self._bosun(q)
        return 404, b"not found", "text/plain"

    def _noaa(self, path, q):
        m = re.search(r"gfs\.(\d{8})/(\d\d)/", q["dir"])
        run = dt.datetime.strptime(m[1] + m[2], "%Y%m%d%H").replace(tzinfo=UTC)
        if run > self.newest():
            return 404, b"<html><title>404 Not Found</title></html>", "text/html"
        hour = int(re.search(r"\.f(\d{3})", q["file"])[1])
        lats = axis(float(q["bottomlat"]), float(q["toplat"]), 0.25)
        lons = axis(float(q["leftlon"]), float(q["rightlon"]), 0.25)
        if not len(lats) or not len(lons):
            # NOMADS answers a box without a grid point with the whole world.
            lats, lons = axis(-90, 90, 0.25), axis(0, 359.75, 0.25)
        if "gfswave" in path:
            want = {"waves"}
        else:
            want = {"wind"} | {w for w, k in (("gust", "var_GUST"), ("pressure", "var_PRMSL"),
                                              ("rain", "var_APCP")) if k in q}
        if self.wind_until is not None and hour > self.wind_until:
            want -= {"wind", "gust"}
        return 200, fields("gfs", run, hour, lats, lons, want), "application/octet-stream"

    def _bosun(self, q):
        model = q["model"]
        res = RES[model]
        west, east = float(q["lonmin"]), float(q["lonmax"])
        lats = axis(float(q["latmin"]), float(q["latmax"]), res)
        lons = axis(west, east if east >= west else east + 360, res)
        if len(lats) * len(lons) * int(q["length"]) > 40_000_000:
            return 400, b"area times length too large", "text/plain"
        # As the real server: one point when the box has none.
        lats = lats if len(lats) else np.array([round(float(q["latmin"]) / res) * res])
        lons = lons if len(lons) else np.array([round(west / res) * res])
        cur = model.startswith(CURRENTS)
        want = {"current"} if cur else {"wind", "gust", "pressure", "rain", "waves"}
        run = self.newest()
        if model.startswith("rtofs"):
            run = run.replace(hour=0)
        body = b"".join(fields(model, run, h, lats, lons, want)
                        for h in range(0, int(q["length"]) + 1, 3))
        return 200, body, "application/octet-stream"


def start(folder, port=0):
    s = StandIn(certificate(folder), port)
    threading.Thread(target=s.serve_forever, daemon=True).start()
    return s


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--port", type=int, default=8443)
    p.add_argument("--certs", default="/tmp/dhruva-standin")
    a = p.parse_args()
    s = StandIn(certificate(a.certs), a.port)
    print(f"listening on 127.0.0.1:{s.server_port}", flush=True)
    s.serve_forever()
