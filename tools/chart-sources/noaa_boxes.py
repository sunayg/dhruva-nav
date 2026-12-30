#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Sets the boxes of the NOAA packs in data/chart-sources.json.

Usage: python3 noaa_boxes.py ENCProdCat.xml ../../data/chart-sources.json

ENCProdCat.xml is NOAA's product catalogue
(https://charts.noaa.gov/ENCs/ENCProdCat.xml): every chart with its outline
and the states and Coast Guard districts it belongs to. A pack's box holds
the outlines of its active charts of 1:600,000 or better. The overview
charts are left out, because they cover whole oceans and are in many packs.
So are a few strays far from the rest: the Hawaii and Pacific packs also hold
some charts of Panama, Haiti and Antarctica, and a box round those too would
offer Hawaii to half the world.
"""

import json
import sys
import xml.etree.ElementTree as ET

OVERVIEW_SCALE = 600_000
# A group of charts this far (degrees of longitude) from the others, with a
# smaller share of the pack's charts than this, is left out of the box.
STRAY_GAP_DEG = 30.0
STRAY_SHARE = 0.1
# The same north and south, for a mere handful: two charts off San Diego are
# in the Northwest pack. American Samoa, far from Hawaii, stays in.
STRAY_LAT_GAP_DEG = 5.0
STRAY_LAT_SHARE = 0.01


def charts(path):
    for cell in ET.parse(path).getroot().iter("cell"):
        lats = [float(e.text) for e in cell.iter("lat")]
        lons = [float(e.text) for e in cell.iter("long")]
        if cell.findtext("status") != "Active" or not lats:
            continue
        if int(cell.findtext("cscale")) >= OVERVIEW_SCALE:
            continue
        # Longitudes run on past -180, so a chart across 180° stays whole.
        if max(lons) - min(lons) > 180:
            sys.exit(f"{cell.findtext('name')}: outline wider than 180°")
        yield {
            "cgd": {int(e.text) for e in cell.iter("coast_guard_district")},
            "state": {e.text for e in cell.iter("state")},
            "south": min(lats),
            "north": max(lats),
            "west": min(lons) % 360,
            "width": max(lons) - min(lons),
        }


def without_strays(found):
    found = sorted(found, key=lambda c: c["west"])
    groups, reach = [[]], None
    for c in found:
        if reach is not None and c["west"] - reach > STRAY_GAP_DEG:
            groups.append([])
        groups[-1].append(c)
        end = c["west"] + c["width"]
        reach = end if reach is None else max(reach, end)
    # The first and the last group may be one, across 0°.
    if len(groups) > 1 and found[0]["west"] + 360 - reach <= STRAY_GAP_DEG:
        groups[0] += groups.pop()
    near = [c for g in groups if len(g) >= STRAY_SHARE * len(found) for c in g]
    near.sort(key=lambda c: c["south"])
    groups, reach = [[]], None
    for c in near:
        if reach is not None and c["south"] - reach > STRAY_LAT_GAP_DEG:
            groups.append([])
        groups[-1].append(c)
        reach = c["north"] if reach is None else max(reach, c["north"])
    few = STRAY_LAT_SHARE * len(near)
    return [c for g in groups if len(g) >= few for c in g]


def box(found):
    """The smallest [west, south, east, north] that holds them all: the
    widest empty stretch of longitude is left out, so it may cross 180°."""
    spans = sorted((c["west"], c["west"] + c["width"]) for c in found)
    reach = max(e for _, e in spans)
    gap, west, east = spans[0][0] + 360 - reach, spans[0][0], reach
    at = spans[0][1]
    for w, e in spans[1:]:
        if w - at > gap:
            gap, west, east = w - at, w, at + 360
        at = max(at, e)

    def lon(v):
        return round((v + 180) % 360 - 180, 2)

    south = min(c["south"] for c in found)
    north = max(c["north"] for c in found)
    return [lon(west), round(south, 2), lon(east), round(north, 2)]


def main(catalogue, list_path):
    every = list(charts(catalogue))
    with open(list_path, encoding="utf-8") as f:
        text = f.read()
    data = json.loads(text)
    noaa = next(s for s in data["sources"] if s["id"] == "noaa-enc")
    for pack in noaa["packs"]:
        kind, code = pack["id"].split("-")
        want = int(code) if kind == "cgd" else code.upper()
        found = [c for c in every if want in c[kind]]
        if not found:
            sys.exit(f"{pack['id']}: no charts in the catalogue")
        near = without_strays(found)
        pack["bbox_deg"] = box(near)
        pack.pop("bbox_approx", None)
        print(pack["id"], len(near), "of", len(found), pack["bbox_deg"])
    with open(list_path, "w", encoding="utf-8") as f:
        f.write(json.dumps(data, indent=1, ensure_ascii=False) + "\n")


if __name__ == "__main__":
    main(*sys.argv[1:])
