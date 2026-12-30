#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Make crates/dhruva-engine/data/places.tsv.z, the offline list that "Search a
place" uses. See README.md for the inputs and their licences.

    python3 -I tools/places/places.py CITIES500 COUNTRIES ADMIN1 LAND OUT
"""

import csv
import json
import math
import os
import sys
import unicodedata
import zlib

COAST_KM = 8  # "near the coast"
COAST_POP = 1_000
INLAND_POP = 15_000
ALIAS_POP = 100_000  # other names are kept for towns this large
CELL = 20  # coast grid: cells per degree

SPECIAL = str.maketrans(
    {"ø": "o", "đ": "d", "ð": "d", "ł": "l", "ı": "i", "ß": "ss", "æ": "ae", "œ": "oe", "þ": "th"}
)


def fold(s):
    """Lower case, no accents, letters and digits only: as places.rs does."""
    s = unicodedata.normalize("NFKD", s.lower().translate(SPECIAL))
    return "".join(c for c in s if c.isalnum())


def clean(s):
    return " ".join(s.replace("\t", " ").replace(";", " ").split())


def coast_cells(path):
    topo = json.load(open(path, encoding="utf8"))
    (sx, sy), (tx, ty) = topo["transform"]["scale"], topo["transform"]["translate"]
    cells = set()
    for arc in topo["arcs"]:
        x = y = 0
        last = None
        for dx, dy in arc:
            x, y = x + dx, y + dy
            lon, lat = x * sx + tx, y * sy + ty
            if last and not (abs(lon) > 179.99 and abs(last[0]) > 179.99):
                n = max(1, int(max(abs(lon - last[0]), abs(lat - last[1])) * CELL * 1.7))
                for i in range(n + 1):
                    cells.add(
                        (
                            math.floor((last[0] + (lon - last[0]) * i / n) * CELL),
                            math.floor((last[1] + (lat - last[1]) * i / n) * CELL),
                        )
                    )
            last = (lon, lat)
    return cells


def near_coast(cells, lon, lat):
    dy = COAST_KM / 111.2
    dx = dy / max(0.05, math.cos(math.radians(lat)))
    return any(
        (i, j) in cells
        for i in range(math.floor((lon - dx) * CELL), math.floor((lon + dx) * CELL) + 1)
        for j in range(math.floor((lat - dy) * CELL), math.floor((lat + dy) * CELL) + 1)
    )


def box_of(points):
    """The smallest box round the points; west > east crosses 180 degrees."""
    lons = sorted(p[0] for p in points)
    gaps = [(b - a, i) for i, (a, b) in enumerate(zip(lons, lons[1:]))]
    widest, i = max(gaps, default=(0, 0))
    if widest > lons[0] + 360 - lons[-1]:
        west, east = lons[i + 1], lons[i]
    else:
        west, east = lons[0], lons[-1]
    lats = [p[1] for p in points]
    return west, min(lats), east, max(lats)


def num(v):
    return f"{v:.3f}".rstrip("0").rstrip(".")


def boxed(b):
    return "\t".join(num(v) for v in b)


def read_waters(path):
    rows = []
    for line in open(path, encoding="utf8"):
        if line.strip() and not line.startswith("#"):
            name, other, w, s, e, n, lake = next(csv.reader([line]))
            rows.append((name, other, tuple(map(float, (w, s, e, n))), lake == "1"))
    return rows


def latin(s):
    return all(unicodedata.name(c, "").startswith("LATIN") for c in s if c.isalpha())


def main():
    cities_p, countries_p, admin_p, land_p, out_p = sys.argv[1:]
    here = os.path.dirname(os.path.abspath(__file__))
    waters = read_waters(os.path.join(here, "waters.csv"))
    # The whole Rhine and Danube are "lakes" only near the water; their boxes
    # hold half of Europe, so only small ones and the listed lakes count.
    lakes = [b for _, _, b, lake in waters if lake and (b[2] - b[0]) * (b[3] - b[1]) < 60]
    cells = coast_cells(land_p)
    towns = list(json.load(open(cities_p, encoding="utf8")).values())
    countries = {c["iso"]: c["name"] for c in json.load(open(countries_p, encoding="utf8")).values()}
    regions = {a["code"]: a["name"] for a in json.load(open(admin_p, encoding="utf8"))}

    by_country, by_region, kept, sea_regions = {}, {}, [], set()
    for t in towns:
        lon, lat, pop = t["longitude"], t["latitude"], t["population"]
        iso = t["countrycode"]
        code = f"{iso}.{t['admin1code']}"
        # A town with no known region may be a base abroad (GB in Cyprus).
        if code in regions:
            by_country.setdefault(iso, []).append((lon, lat))
        by_region.setdefault(code, []).append((lon, lat))
        if pop < COAST_POP:
            continue
        near = near_coast(cells, lon, lat) or any(
            b[0] <= lon <= b[2] and b[1] <= lat <= b[3] for b in lakes
        )
        if near:
            sea_regions.add(code)
        if near or pop >= INLAND_POP:
            kept.append((t, code, near))

    lines = []
    for iso in {t["countrycode"] for t in towns} - by_country.keys():
        by_country[iso] = [(t["longitude"], t["latitude"]) for t in towns if t["countrycode"] == iso]
    for iso, pts in sorted(by_country.items()):
        if iso in countries:
            lines.append(f"C\t{iso}\t{clean(countries[iso])}\t{boxed(box_of(pts))}")
    town_names = {(code, fold(t["name"])) for t, code, _ in kept}
    for code, pts in sorted(by_region.items()):
        if code not in regions:
            continue
        # "-" : only for "within"; not found itself (inland, or a town of
        # the same name is in it).
        find = code in sea_regions and (code, fold(regions[code])) not in town_names
        lines.append(f"R\t{code}\t{clean(regions[code])}\t{boxed(box_of(pts)) if find else '-'}")
    for name, other, box, _ in waters:
        lines.append(f"W\t{name}\t{other}\t{boxed(box)}")
    n = 0
    for t, code, near in sorted(kept, key=lambda k: (-k[0]["population"], k[0]["geonameid"])):
        iso = t["countrycode"]
        if iso in countries and fold(countries[iso]) == fold(t["name"]):
            continue  # Singapore, Monaco: the country is found.
        other, seen = [], {fold(t["name"])}
        if t["population"] >= ALIAS_POP and near:
            for a in t["alternatenames"]:
                a, f = clean(a), fold(a)
                if a[:1].isupper() and not a.isupper() and latin(a) and f not in seen:
                    seen.add(f)
                    other.append(a)
        place = code if code in regions else iso
        lines.append(
            f"T\t{clean(t['name'])}\t{';'.join(other)}\t{place}\t{num(t['longitude'])}\t{num(t['latitude'])}"
        )
        n += 1
    text = "\n".join(lines) + "\n"
    data = zlib.compress(text.encode("utf8"), 9)
    os.makedirs(os.path.dirname(os.path.abspath(out_p)), exist_ok=True)
    with open(out_p, "wb") as f:
        f.write(data)
    print(f"{n} towns, {len(lines)} lines, {len(text.encode())} bytes, {len(data)} compressed")


if __name__ == "__main__":
    main()
