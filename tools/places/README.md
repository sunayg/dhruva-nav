# The places that "Search a place" finds

`places.py` makes `crates/dhruva-engine/data/places.tsv.z`, a zlib-packed text
file built into the engine. The search works offline.

## Inputs

| Input | What | Licence |
|---|---|---|
| `geonamescache` 3.0.2 (PyPI): `cities500.json`, `countries.json` | towns and countries from [GeoNames](https://www.geonames.org/) | data CC BY 4.0 |
| `cities.json` 1.1.67 (npm): `admin1.json` | names of regions, from GeoNames | data CC BY 4.0 |
| `world-atlas` 2.0.2 (npm): `land-10m.json` | the coast, from [Natural Earth](https://www.naturalearthdata.com/); only used to pick towns, not kept | public domain |
| `waters.csv` | seas, straits, bays, islands and lakes, made by hand for Dhruva | GPL-3.0-or-later |

The GeoNames credit is on the app's licences page (`app/lib/licences.dart`).

## Run

```bash
pip download geonamescache==3.0.2 --no-deps && unzip geonamescache-*.whl
npm pack cities.json@1.1.67 && npm pack world-atlas@2.0.2   # then unpack each
python3 -I tools/places/places.py cities500.json countries.json admin1.json \
  land-10m.json crates/dhruva-engine/data/places.tsv.z
```

## The file

One place a line, fields split by tabs, boxes as west, south, east, north in
degrees (west > east crosses 180°):

- `C iso name box`: a country.
- `R iso.code name box`: a region of it. `-` for the box: only used to say
  where a town is, and not found itself.
- `W name other-names box`: a sea, strait, bay, island or lake of `waters.csv`.
- `T name other-names region-or-country lon lat`: a town, the largest first.

Other names are split by `;`.
