<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Test data

Each fixture, where it came from, and its licence.

| File | Source | Licence |
|---|---|---|
| `nomads_gfs_f024_10x10.grb2` | NOAA NOMADS GFS 0.25° filter, run 2026-12-21 00z, forecast hour 24, 10°×10° box (40–50°N, 10°W–0°). Five GRIB2 messages with simple packing (template 5.0): PRMSL, UGRD and VGRD at 10 m, and APCP for 18–24 h and 0–24 h. 12 KB. | NOAA, US government work |
| `nomads_gfs_f024_prmsl_global_complex.grb2` | NOAA NOMADS GFS 0.25° raw file `gfs.t00z.pgrb2.0p25.f024`, run 2026-12-21 00z, forecast hour 24: just the PRMSL message (bytes 0–883239, found with the `.idx` file). Global 1440×721 grid, complex packing with spatial differencing of order 2 (template 5.3). 883,240 bytes. Same run and step as the 10°×10° fixture. | NOAA, US government work |
| `nomads_gfswave_f024_htsgw_biscay.grb2` | NOAA NOMADS GFS-Wave 0.25° filter (`filter_gfswave.pl`), run 2026-12-21 00z, forecast hour 24, HTSGW (significant wave height), box 40–50°N, 10°W–0°. One message, simple packing (template 5.0) **with a bitmap**: 936 of 1681 points at sea, the rest land. 1,560 bytes. | NOAA, US government work |
| `bosun_ecmwf0p25_ccsds_small.grb2` | ECMWF open data via grib.bosun.io (a community server), model `ecmwf0p25`, 44–46°N, 6–4°W, first 6 hours, `encoding=ccsds`. 36 messages of 8×8 points, CCSDS packing (template 5.42): 2 m temperature, surface and MSL pressure, 10 m wind U and V, gust, CAPE, wave height, and others. 8,518 bytes. | CC BY 4.0, © ECMWF |
| `bosun_ecmwf0p25_jpeg_small.grb2` | The same request with `encoding=jpeg`: the same 36 messages with JPEG 2000 packing (template 5.40). 14,923 bytes. | CC BY 4.0, © ECMWF |
| `irish-sea-uniform-wind.grb` | `ci/testdata/irish-sea-uniform-wind.grb` from [rgleason/weather_routing_pi](https://github.com/rgleason/weather_routing_pi), branch master at commit `4f05004808a60b71f629e6d92fe688f7700011b7` (the file was last changed in `3da500b8f3ea55525ffb74b2ae33f815ab818938`). Fetched once from `https://raw.githubusercontent.com/rgleason/weather_routing_pi/master/ci/testdata/irish-sea-uniform-wind.grb`. 18 GRIB1 messages (U and V wind at 10 m, NCEP table 2, 9 steps 3 h apart from 2026-09-28 00:00 UTC), 41×31 points at 0.2° (51–57°N, 9°W–1°W), 0 bits per value (constant fields: U 6 m/s, V 0). 1,512 bytes, SHA-256 `f125afaa7474335b6498f0de8f21cd36d22de9cbb1bdd85c5d0b2f7776f6f6e8`. | GPL test data from weather_routing_pi (GPL-3.0-or-later project; the upstream repository's licence applies to this file) |


## How `nomads_gfs_f024_10x10.grb2` was fetched

One request, no repeats:

```
https://nomads.ncep.noaa.gov/cgi-bin/filter_gfs_0p25.pl
  ?dir=%2Fgfs.YYYYMMDD%2F00%2Fatmos&file=gfs.t00z.pgrb2.0p25.f024
  &var_UGRD=on&var_VGRD=on&var_PRMSL=on&var_APCP=on
  &lev_10_m_above_ground=on&lev_mean_sea_level=on&lev_surface=on
  &subregion=&leftlon=-10&rightlon=0&toplat=50&bottomlat=40
```

with `YYYYMMDD` = 20261221. The reply starts with `GRIB`.

## How the other two were fetched

The complex-packing file is a byte range of the raw GFS file, because the
NOMADS filter always writes simple packing. The `.idx` file gives each
message's start byte; PRMSL is message 1, bytes 0 to 883239:

```
https://nomads.ncep.noaa.gov/pub/data/nccf/com/gfs/prod/gfs.20261221/00/atmos/gfs.t00z.pgrb2.0p25.f024.idx
curl -r 0-883239 https://nomads.ncep.noaa.gov/pub/data/nccf/com/gfs/prod/gfs.20261221/00/atmos/gfs.t00z.pgrb2.0p25.f024
```

The wave file is one filter request:

```
https://nomads.ncep.noaa.gov/cgi-bin/filter_gfswave.pl
  ?dir=%2Fgfs.20261221%2F00%2Fwave%2Fgridded&file=gfswave.t00z.global.0p25.f024.grib2
  &var_HTSGW=on&subregion=&leftlon=-10&rightlon=0&toplat=50&bottomlat=40
```

Both replies start with `GRIB`.

## How the two bosun files were fetched

Two requests, one each, no repeats (the server is run by volunteers):

```
https://grib.bosun.io/grib?model=ecmwf0p25&latmin=44&latmax=46&lonmin=-6&lonmax=-4&length=6&encoding=ccsds
https://grib.bosun.io/grib?model=ecmwf0p25&latmin=44&latmax=46&lonmin=-6&lonmax=-4&length=6&encoding=jpeg
```

Both replies start with `GRIB`. The grid is 8×8 at 0.25° (44.0–45.75°N,
6.0–4.25°W). The reference values in `tests/grib2_codecs.rs`
come from GDAL 3.12 reading these files.
