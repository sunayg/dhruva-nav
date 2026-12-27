# SPDX-License-Identifier: GPL-3.0-or-later
"""Read facts about the OpenSeaMap KAP bundles without downloading them.

For each bundle URL given on the command line (or every bundle in the
server's listing), fetch only the 7z start header and the packed header at
the end of the file with HTTP range requests, list it with `7z l -slt` on a
sparse copy, and print one JSON object per bundle:

  name, bytes, unpacked_bytes, files, top_folder, edition (YYYY-MM-DD),
  dict, bbox_deg [west, south, east, north] from the KAP names
  (`L<zoom>-<y>-<x>-<h>-<w>_<zoom>.kap`, Web Mercator tiles).

Maintainer tool only; the app never runs it. Needs curl and 7z.
Usage: python3 -I osm_kap_facts.py [URL ...]
"""

import json
import math
import os
import re
import struct
import subprocess
import sys
import tempfile

BASE = "https://ftp.gwdg.de/pub/misc/openstreetmap/openseamap/charts/kap/"


def curl(args):
    return subprocess.run(["curl", "-sfL"] + args, check=True, capture_output=True).stdout


def length(url):
    head = curl(["-I", url]).decode("latin-1")
    for line in head.splitlines():
        if line.lower().startswith("content-length:"):
            return int(line.split(":")[1])
    raise SystemExit(f"no length for {url}")


def varint(b, i):
    """7z variable-length number at b[i]; returns (value, next index)."""
    first = b[i]
    i += 1
    mask = 0x80
    value = 0
    for n in range(8):
        if first & mask == 0:
            high = first & (mask - 1)
            return value | (high << (8 * n)), i
        value |= b[i] << (8 * n)
        i += 1
        mask >>= 1
    return value, i


def tile_lon(x, z):
    return x / 2**z * 360.0 - 180.0


def tile_lat(y, z):
    n = math.pi - 2.0 * math.pi * y / 2**z
    return math.degrees(math.atan(math.sinh(n)))


def facts(url):
    total = length(url)
    start = curl(["-r", "0-31", url])
    off, size, _crc = struct.unpack("<QQI", start[12:32])
    nh_at = 32 + off
    nh = curl(["-r", f"{nh_at}-{nh_at + size - 1}", url])
    lo = nh_at
    if nh[0] == 0x17:  # encoded header: fetch its packed stream too
        i = 2  # 0x17, 0x06 (PackInfo)
        pack_pos, i = varint(nh, i)
        lo = 32 + pack_pos
    with tempfile.TemporaryDirectory(dir=os.path.expanduser("~/.cache")) as d:
        path = os.path.join(d, "s.7z")
        tail = curl(["-r", f"{lo}-{total - 1}", url])
        with open(path, "wb") as f:
            f.truncate(total)
            f.write(start)
            f.seek(lo)
            f.write(tail)
        out = subprocess.run(["7z", "l", "-slt", path], capture_output=True, text=True).stdout
        if os.environ.get("SHOW"):
            print(out, file=sys.stderr)
    paths = re.findall(r"^Path = (.+)$", out, re.M)[1:]
    sizes = [int(s) for s in re.findall(r"^Size = (\d+)$", out, re.M)]
    dicts = sorted(set(re.findall(r"^Method = (\S+)$", out, re.M)))
    top = paths[0].split("/")[0] if paths else None
    w = s = math.inf
    e = n = -math.inf
    for p in paths:
        m = re.search(r"L(\d+)-(\d+)-(\d+)-(\d+)-(\d+)_\d+\.kap$", p)
        if not m:
            continue
        z, y, x, h, wd = map(int, m.groups())
        w, e = min(w, tile_lon(x, z)), max(e, tile_lon(x + wd, z))
        n, s = max(n, tile_lat(y, z)), min(s, tile_lat(y + h, z))
    ed = re.search(r"-(\d{4})(\d{2})(\d{2})-\d{4}$", top or "")
    return {
        "name": url.rsplit("/", 1)[1],
        "bytes": total,
        "unpacked_bytes": sum(sizes),
        "files": len(paths),
        "top_folder": top,
        "edition": "-".join(ed.groups()) if ed else None,
        "dict": dicts,
        "bbox_deg": [round(v, 4) for v in (w, s, e, n)] if w != math.inf else None,
    }


def main():
    urls = sys.argv[1:]
    if not urls:
        listing = curl([BASE]).decode()
        urls = [BASE + f for f in sorted(set(re.findall(r'href="([^"]+\.7z)"', listing)))]
    for u in urls:
        try:
            print(json.dumps(facts(u)), flush=True)
        except Exception as ex:  # one bad bundle must not stop the rest
            print(json.dumps({"name": u, "error": str(ex)}), flush=True)


if __name__ == "__main__":
    main()
