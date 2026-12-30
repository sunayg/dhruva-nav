<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Refreshing `data/chart-sources.json`

The list is data, not code. A maintainer edits the JSON by hand, raises
`list_version`, and checks it with `cargo test -p dhruva-download --test sources`.
Only the NOAA boxes are written by a script (see Boxes).

## Sizes and dates

- `curl -sI <url>`: `Content-Length` is `bytes`, `Last-Modified` is the
  `edition` date. For the OpenSeaMap servers, one listing fetch gives all of
  them (`.../charts/kap/` and `.../charts/mbtiles/`).
- NOAA: the pack names and sizes (MB) are on
  https://charts.noaa.gov/ENCs/ENCs.shtml. Use MB × 1,000,000 as `bytes`.
  Check a pack with `curl -sI https://charts.noaa.gov/ENCs/<name>.zip`.
- Leave out packs of 0 MB, and OpenSeaMap's `test` file.

## Unpacked size

- KAP bundles: `osm_kap_facts.py` (next to this file) reads the 7z header
  with range requests and prints `bytes`, `unpacked_bytes`, `edition` and
  `bbox_deg` as one JSON line per bundle. Needs `curl` and `7z`.
- Otherwise download the bundle into a new empty folder and run
  `7z l -slt <file>`; add up the `Size` lines. For zip use `unzip -l`.
- MBTiles are not packed: `unpacked_bytes` = `bytes`.
- Where there is no measured value, use a hint: 3 × `bytes` for NOAA, 2 ×
  for GSHHG. The downloader only uses the hint for the free-space check.

## Boxes

- `bbox_deg` is `[west, south, east, north]`; `west > east` means the box
  crosses 180°.
- For KAP, `osm_kap_facts.py` takes the box from the `PLY/` lines of the
  charts. Where a bundle's file names are not tile names (Bodensee,
  Europa1, Lake_Balaton) there is no box, and where a region crosses 180°
  the min/max box is the whole world (SouthPacificIslands,
  NorthWestPassage). Draw those by hand and add `"bbox_approx": true`.
- The MBTiles pack of a region uses the same box and edition as its KAP pack.
- The NOAA boxes come from NOAA's product catalogue, which has the outline of
  every chart: save https://charts.noaa.gov/ENCs/ENCProdCat.xml and run
  `python3 noaa_boxes.py ENCProdCat.xml ../../data/chart-sources.json`. The
  boxes hold the charts of 1:600,000 or better; the script says what it
  leaves out and why. Last run with the catalogue of 2026-12-29.
- A world pack has the box `[-180, -90, 180, 90]`.

## Names

- `name` never changes once released: the folder on disk is made from it, and
  a new `name` would leave an installed pack behind at its next update.
- To show a better name, add `title`.

## Regions

The KAP and MBTiles packs of one OpenSeaMap region share `region`
(e.g. `osm-baltic`); the app shows one row per region.
