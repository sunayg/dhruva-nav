<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Weather and routing plugins: research notes

Date: 2026-12-22. For `2026-12-22-weather-and-routing-plugins-design.md`. Gathered by research helpers; facts carry their sources. "Tested" means a live request was made on 2026-12-22.

# W1. Free GRIB sources


"TESTED" = I made live requests from this machine on 2026-12-22. Everything else is from a cited page.

### 1. NOAA NOMADS (best fit)
- Host: `nomads.ncep.noaa.gov`, HTTPS only needed (HTTP/2, port 443). TESTED.
- Auth: none.
- Subsetting: yes, server-side, by variable, level and lat/lon box. TESTED:
  `https://nomads.ncep.noaa.gov/cgi-bin/filter_gfs_0p25.pl?dir=%2Fgfs.YYYYMMDD%2FHH%2Fatmos&file=gfs.tHHz.pgrb2.0p25.fNNN&var_UGRD=on&var_VGRD=on&var_PRMSL=on&lev_10_m_above_ground=on&lev_mean_sea_level=on&subregion=&leftlon=-10&rightlon=0&toplat=50&bottomlat=40`
  - Reply: 200, GRIB2, 7,893 bytes for 3 fields in a 10°x10° box (~2.6 KB/field). One forecast step per request (one file = one step), so a 5-day track = many small requests.
  - Bad file names give an HTML error body with HTTP 200 ("Filename does not match legal pattern") — check the first 4 bytes are `GRIB`.
  - Form page (variables, levels, 4 subregion fields): https://nomads.ncep.noaa.gov/gribfilter.php?ds=gfs_0p25
- GFS 0.25°: 00/06/12/18 UTC cycles (form page showed 00/06/12 as complete when fetched). Hourly f000–f120, then 3-hourly f123–f384 (16 days). GRIB2. Full file ~530 MB.
  - Params present in `.idx` (TESTED): UGRD/VGRD `10 m above ground`, PRMSL, GUST (surface), TMP `2 m above ground`, APCP (surface), CAPE (surface and layers). Filter var names are the same short names.
- GFS-Wave (global 0.25°): filter `filter_gfswave.pl`, TESTED:
  `...filter_gfswave.pl?dir=%2Fgfs.YYYYMMDD%2FHH%2Fwave%2Fgridded&file=gfswave.tHHz.global.0p25.fNNN.grib2&var_HTSGW=on&var_PERPW=on&var_DIRPW=on&var_WIND=on&var_UGRD=on&var_VGRD=on&subregion=&leftlon=-10&rightlon=0&toplat=50&bottomlat=40`
  → 200, 10,179 bytes, GRIB. HTSGW = sig. wave height, PERPW = peak period, DIRPW = peak direction. (Wind-wave/swell partitions not checked.)
  - Dataset listed on NOMADS front page: "GFS Wave" https://nomads.ncep.noaa.gov/
- RTOFS (currents): listed on NOMADS front page ("RTOFS Global/Atlantic"). `gribfilter.php?ds=rtofs_global` is "not a valid data set", so I found NO grib-filter for RTOFS. Format/grid (RTOFS uses a curvilinear grid, mostly NetCDF/binary) NOT confirmed. Treat surface currents from NOAA as unconfirmed.
- Range requests: TESTED, 206 Partial Content on `.idx` files and even on filter output. The raw `.grib2` + `.idx` route (`/pub/data/nccf/com/gfs/prod/gfs.YYYYMMDD/HH/atmos/gfs.tHHz.pgrb2.0p25.fNNN{,.idx}`) supports byte ranges per field (NOAA doc: https://nomads.ncep.noaa.gov/info.php?page=fastdownload) but gives whole-globe fields (~1 MB+ each), so the filter is far better for the 1.9 MB cap.
- Rate limit / policy: NWS notice, effective 2021-04-20: usage policy restricts users to **120 hits/minute per IP**, summed across listed NWS sites incl. nomads.ncep.noaa.gov (https://www.weather.gov/media/notification/pdf2/scn21-32nomad_changes.pdf; also https://luckgrib.com/blog/2021/04/19/throttling.html). A 2020 notice floated 60/min; I did not find that adopted. Blocked IPs: https://www.weather.gov/abusive-user-block (contact sdm@noaa.gov). The filter page asks users to pause between requests. NOT confirmed current in 2026 (the info page itself would not show it).
- Terms: US Government work. I did not retrieve an explicit NOMADS licence page; "public domain" is NOT confirmed from a source here (check https://www.weather.gov/disclaimer).

### 2. Open-Meteo
- API is JSON by default; docs mention csv and xlsx (`format=`). No GRIB mentioned anywhere I looked (https://open-meteo.com/en/docs). Not confirmed absent, but no evidence of GRIB. Not usable as a GRIB source.
- Terms (https://open-meteo.com/en/terms): free for non-commercial use, "Less than 10'000 API calls per day, 5'000 per hour and 600 per minute"; data CC BY 4.0, attribution required. Commercial use needs paid plan. Note: an open-source GPL app with many users could be argued either way; each user is a separate IP, but the terms say non-commercial only.
- Open-Meteo re-serves ECMWF open data (ECMWF page below).

### 3. ECMWF open data
- Host: `data.ecmwf.int`, HTTPS (HSTS). Path TESTED: `https://data.ecmwf.int/forecasts/YYYYMMDD/HHz/ifs/0p25/oper/YYYYMMDDHH0000-24h-oper-fc.grib2` and `.index` (note `0p25`, not `0.25`). Waves: `.../ifs/0p25/wave/YYYYMMDDHH0000-24h-wave-fc.{grib2,index}`. Run list is a plain HTML page.
- Auth: none. Format: GRIB2. Data kept ~4 days on the portal; mirrors on AWS, Azure (needs SAS token), Google Cloud, kept longer. (https://confluence.ecmwf.int/display/DAC/ECMWF+open+data%3A+real-time+forecasts+from+IFS+and+AIFS)
- Subsetting: NO server-side area subsetting (whole-globe files). Per-field byte ranges via the `.index` file (JSON lines with `_offset`, `_length`). Range TESTED: 206 with `Accept-Ranges: bytes`; whole file 101 MB.
- Global single-field sizes at step 24 (TESTED, 0.25°): 10u 738 KB, 10v 736 KB, msl 521 KB, 10fg 647 KB, tp 385 KB, 2t 318 KB. Waves: swh 399 KB, mwd 495 KB, mwp 428 KB, pp1d 469 KB. All under 1.9 MB, so one field = one request, but a 5-day track at 3 h is ~41 steps × 4 fields × ~0.6 MB ≈ 100 MB, with no way to crop. Heavy for a bandwidth-limited sailor.
- CAPE: not in the oper index (no `cape` record). Currents: not offered.
- Steps: oper/wave at 00/12: 0–144 h by 3 h, then 150–360 h by 6 h; at 06/18: 0–90 h by 3 h. AIFS: 6-hourly to 360 h. Cycles 00/06/12/18. 0.25° (and 0.1° from 2026-10-20).
- Licence: CC BY 4.0 plus ECMWF Terms of Use; commercial use OK with credit (https://www.ecmwf.int/en/about/media-centre/news/2022/ecmwf-makes-wide-range-data-openly-available). Exact attribution wording not retrieved. Portal "limits simultaneous connections" (500–2000); no per-IP rate figure found.

### 4. DWD ICON
- Host: `opendata.dwd.de`, HTTPS (HTTP/2, HSTS). No auth. Directory listing (nginx autoindex). Range TESTED: 206.
- New layout (the old `/weather/nwp/icon/grib/` returns 404): `/weather/nwp/v1/m/<model>/p/<PARAM>/r/<YYYY-MM-DDTHH:00>/s/PT003H00M.grib2`. Models: icon, icon-eu, icon-d2, aicon, ensembles. One file per parameter per step (e.g. `U_10M`, `V_10M`, `PMSL`, `VMAX_10M`, `TOT_PREC`, `T_2M`, `CAPE_ML`). Global `icon` U_10M file TESTED: 3.9 MB (over the 1.9 MB cap unless byte-ranged, and a range cannot crop by area).
- Grid: global ICON is icosahedral (the whole grid in one file; needs `CLAT/CLON` grid files). Whether regular lat-lon versions exist under v1 NOT confirmed. No area subsetting.
- No wave parameters seen in the `icon` param list (DWD wave models EWAM/GWAM not checked).
- Licence: DWD CDC area states CC BY 4.0 (https://opendata.dwd.de:443/climate_environment/CDC/Terms_of_use.pdf); attribution "Quelle: Deutscher Wetterdienst" / "Datenbasis: Deutscher Wetterdienst, eigene Bearbeitung" per secondary sources. Terms for ICON specifically NOT confirmed; check https://www.dwd.de/copyright.

### 5. Saildocs, XyGrib, OpenCPN
- Saildocs: email only (query to query@saildocs.com); not usable over HTTPS. OpenCPN grib_pi "Request" composes an email to Saildocs (res 0.5/1/2°; 0.25° by editing the mail) or zyGrib (needs user+code, max 4 MB per file, 16 mails/day, GFS only). It does NOT download over the internet itself. (https://opencpn-manuals.github.io/main/grib/index.html)
- XyGrib: GPLv3; downloader talks to "OpenGribs's Grib server"; OpenGribs-derived datasets are **CC BY-NC-SA 4.0** (https://opengribs.org/). Hostname not confirmed (forum mentions grbsrv.opengribs.org). NC-SA makes it a poor fit as a default source for a GPL app; the OpenGribs forum itself advises going to NOAA/DWD for bulk data.

### 6. Copernicus Marine (CMEMS)
- Free but needs registration/account and acceptance of the licence. Formats mostly NetCDF and Zarr, not GRIB; access via its own toolbox (https://help.marine.copernicus.eu/llms.txt). Global waves product (Météo-France, 1/12°, 3-hourly, 10-day) https://data.marine.copernicus.eu/product/GLOBAL_ANALYSISFORECAST_WAV_001_027 (page marked archived in one record; current ID unconfirmed). Not usable with the plugin's no-auth, GRIB, fixed-host model.

### 7. Range support summary
NOMADS: yes (TESTED, incl. filter output). ECMWF: yes + index. DWD: yes (no index; per-parameter files).

### 8. Size estimate (NOMADS GFS 0.25°, 10°x10° box)
Measured ~2.6 KB/field/step for UGRD, VGRD, PRMSL at one step. Wind + pressure + gust + precip ≈ 5 fields ≈ 13 KB/step. 5 days at 3 h = 41 steps ≈ **~0.5 MB total** (rough, extrapolated), in 41 requests of ~13 KB each; or one request per step with all fields. GFS-Wave: 6 fields ≈ 10 KB/step, same scaling. Single-field requests stay far under 1.9 MB; area up to ~50°x50° at ~25× would still be ~65 KB per field.
Rate: 41 requests (+41 wave) is within 120/min if paced.

### Gaps
- NOMADS explicit licence wording and current rate limit (only 2021 notice).
- RTOFS surface currents access method/format.
- DWD ICON regular-lat-lon option; ICON-specific licence.
- ECMWF attribution wording; any per-IP limits.
- XyGrib server host and terms.

# W2. weather_routing_pi and grib_pi


Source read: `rgleason/weather_routing_pi` master @ 4f05004 (2026-12-19), cloned depth 50; `OpenCPN/OpenCPN` plugins/grib_pi (sparse). Paths below are relative to those repos. Clones deleted afterwards.

### Key finding: "1.x" is not one thing
- `seandepagnier/weather_routing_pi` is dead (tags v1.2, v1.10.1 only). The live project is `rgleason/weather_routing_pi` (OpenCPN catalogue). Its tags run v1.13.x ... v1.15.46.2, v1.18.5.0–v1.18.11.0, v2.0.0.0, v12.0b ("year" tag too).
- Master (CMakeLists.txt:97-100) is **1.52.4** (19 Dec 2026), merged from `pob220/weather_routing_pi`. It is huge: ~76k lines in src/, 188 commits of history visible, 846 test cases. The classic isochrone code is only a part of it.
- The README says production 1.x is paired with a **2.x "xWeatherRouting"** line (`pob220/xweather_routing_pi`, 2.13.0 dev preview): new UI, built-in GRIB loader, bundled climatology. Not in this repo.
- master adds six engines beside the classic one: Main, Quick, Quick2, Atlas, Meridian, Corridor, Wayfinder (src/engine/*, vendor/*). Not in the classic plugin: do not port them.
- The classic algorithm survives as a standalone library: `vendor/original-routing-engine/` ("port of catalogue v1.15.45.7 contour intersection, skip-list and merging", upstream commit ed07e567). Contour.cpp 1420 + Engine.cpp 2457 lines, GPL-3.0. **Best reference for a Rust port**, since it has no wx/OpenCPN dependency. The plugin sources with the original code: src/Position.cpp, src/IsoRoute.cpp, src/RouteMap.cpp.
- Recommendation: pin the port to catalogue tag **v1.15.45.7** (or v1.18.11.0) and name that in the design.

### 1. Licences
- Plugin: `LICENSE` is GPLv3; source headers say "version 3 or later" (RouteMap.cpp, GribRecord.cpp, zuFile.cpp...). Some files are GPLv2+ (georef.cpp, cutil.cpp, navobj_util.cpp, several chart-safety files). Combined work = GPLv3, so fine for Dhruva (GPL-3.0-or-later).
- `GribRecord.cpp`, `zuFile.cpp`: Jacques Zaninetti (zyGrib), GPLv3+.
- `third_party/supercpn-weather-routing` and `vendor/weather-routing-engine`: **Apache-2.0** (SuperCPN), retained notices, combined into the GPLv3 work. Keep the notice if ported.
- `vendor/original-routing-engine`: GPLv3.
- jsoncpp (`json/json.h`) and tinyxml (`TiXmlElement`) come from the OpenCPN plugin API/libs (MIT / zlib licence). zlib/bzip2 are used for `.gz/.bz2` via zuFile (no libtess in this plugin).
- Shoreline: `data/shoreline/` GSHHG 2.3.7 polygon files (c, l, i, h, f), data licence **LGPL-3** (`LICENSE.LGPL-3`).
- Polars: `data/polars/README.MD` credits Bill Freeman for cleaning up; **no licence stated** for the ~700 polar files (user-contributed, various origins). Do not bundle without clearing this.
- grib_pi: GPLv2+ in CMake header, files "version 3 or later"; libs/libaec BSD-2-clause; libs/jasper = JasPer 2.0 licence (permissive, MIT-like); bundled bzip2 (BSD-like).

### 2. Layout and sizes (lines)
Core (classic engine):
- `src/RouteMap.cpp` 1545 / `include/RouteMap.h` 1499: `RouteMapConfiguration` (all settings), `RouteMap::Propagate()` (one time step), `DetermineDeltaTime()`, `ReduceList()` (merge).
- `src/Position.cpp` 676 / `include/Position.h` 199: `Position::Propagate()` (fan out headings, apply constraints), Runge-Kutta step.
- `src/IsoRoute.cpp` 1563 / `include/IsoRoute.h` 441: isochrone polygon, `SkipPosition` skip lists, `Merge()`, `Normalize()`, point reduction, `IsoChron::PropagateIntoList`.
- `src/RoutePoint.cpp` 586: boat speed over water/ground, penalties, motor, efficiency, `CrossesLand`.
- `src/ConstraintChecker.cpp` 1027, `src/WeatherDataProvider.cpp` 724: constraints, wind/current/wave sampling.
- `src/Polar.cpp` 1261 / `include/Polar.h` 613: polar file, interpolation, VMG angles, crossover contours.
- `src/Boat.cpp` 452 / `include/Boat.h` 203: boat XML, polar choice.
- `src/GribRecord.cpp` 1472, `src/zuFile.cpp`: plugin's own GRIB record copy.
- GUI/config (do not port): `RouteMapOverlay.cpp` 4357 (thread, plotting, route extraction), `ConfigurationDialog.cpp` 2923, `WeatherRouting.cpp` 15397, `WeatherRoutingUI*.cpp`.
- Added later, mostly GUI/process, not classic: ChartSafety*, Shoreline*, Quick*, headless, Departure scheduler, cyclone tracks.

### 3. Algorithm (classic engine)
- Isochrone = closed polygon of `Position`s (doubly linked ring) plus a skip list for fast intersection tests. State: a list of `IsoRoute`s per `IsoChron` (one per time), each with child routes for holes (`InvertedRegions`).
- Each step (`RouteMap::Propagate`): for every not-yet-propagated Position, `Position::Propagate` tries each heading in `DegreeSteps` (true wind angle from `FromDegree` to `ToDegree` by `ByDegrees`, mirrored to both tacks; optionally `UseOptimalAngles` replaces them with the polar's best-VMG angles).
- Per candidate: pick best polar for conditions (`FindBestPolarForCondition`), speed through water from polar (interpolated TWA x TWS), efficiency factors, current vector added (`TransformToGroundFrame`), distance = SOG * dt. Newton: great-circle move (`ll_gc_ll`). Runge-Kutta (`rk_step`): 4-point blend with wind re-sampled at mid/end time.
- Rejections: wind data failed, max swell, max latitude, max true wind, max apparent wind, wind-vs-current, outside `MaxCourseAngle` (from start-end bearing), `MaxDivertedCourse` (angle at point between start and end; relaxed near end by `term`), outside `MaxSearchAngle` of parent bearing (a point 5% back toward parent is kept so merges stay connected), land, boundary (OpenDND/ocpn_draw), cyclone tracks. Rejection counts are tracked per reason.
- A Position yielding fewer than 3 children is dropped (`PROPAGATION_ANGLE_ERROR`).
- Merge: new child rings go to `ReduceList`, which pairs them with `Merge()` (polygon union, intersection by skip list, `Normalize` finds crossings); inner loops are discarded unless `InvertedRegions`. `ReduceClosePoints()` thins dense points.
- Time step: `DetermineDeltaTime()` shrinks dt to 10% near start or end (within 40 nm), min 60 s. First step is 0.1*dt.
- Penalties (RoutePoint.cpp:320-332): `TackingTime`, `JibingTime`, `SailPlanChangeTime` seconds are subtracted from the step when the heading crosses the wind or the polar changes.
- Motor (`UseMotor`): if polar speed < `MotorSpeedThreshold` use `MotorSpeed`. `UpwindEfficiency`/`DownwindEfficiency` multiply STW (|TWA| <=90 or >90); `NightCumulativeEfficiency` at night (sun calc).
- `Anchoring`: positions can be propagated again (stay put); `OptimizeTacking`: polar chosen/interpolated so tacking angle uses best VMG; `Currents`: GRIB or climatology current; `WindVSCurrent`: reject if wind·(-current)+value < 0.
- Defaults for a new route (WeatherRouting.cpp:15340-15390, RoutingEngineSettings.h:15-19): dt 3600 s; Integrator Newton; MaxDivertedCourse 120; MaxCourseAngle 180; MaxSearchAngle 120; MaxTrueWind 50 kn; MaxApparentWind 50 kn; MaxSwell 20 m; MaxLatitude 90; Tacking/Jibing/SailPlanChange 0 s; WindVSCurrent 0; UseGrib true; Climatology MOST_LIKELY; WindStrength 1; DetectLand true; SafetyMarginLand 0; DetectBoundary/Currents/OptimizeTacking/InvertedRegions/Anchoring/UseMotor false; From 40, To 160, By 10 deg (older default XML: 0..180 by 5); MotorSpeedThreshold 2, MotorSpeed 5; Up/Downwind/Night efficiency 1; cyclone avoidance off.
- Newer-only settings (skip): MinimumDepthMeters, ChartSafety, reverse-reachability recovery, passage duration limit, arrival-time routing, departure-time optimisation, comfort routes.

### 4. Land / depth
- Classic `DetectLand`: `RoutePoint::CrossesLand` -> `PlugIn_GSHHS_CrossesLand(lat, lon, dlat, dlon)` (RoutePoint.cpp:575), OpenCPN's GSHHS crude base map. Master replaces this with its own `ShorelineDataset` (GSHHG c/l/i/h/f, `GshhsSegmentSafetyHitsLand`) with `SafetyMarginLand` (nm). Segment checked is truncated at destination.
- Depth: **no depth check in classic/stock**. Master has `MinimumDepthMeters` but only through a non-stock "chart-safety host" API (`PlugInSegmentSafetyOptions`, needs a hardened OpenCPN); on stock it is GSHHS only (README line 38). Dhruva would have to define its own depth check from ENC/CM93.

### 5. Polars and boats
- `Polar::Open` (Polar.cpp:214): text, optional description lines, then header row starting `TWA/TWS`, `TWA\TWS` or `TWA`; delimiters space, `;`, `,`, tab; wind speeds (kn) must increase; rows are TWA 0-180 (deg) with boat speed (kn). `.gz`/`.bz2` accepted via zuFile. Extension is not checked, so .pol/.csv/.txt all work. Save writes `;`-separated; the shipped files use tabs. Missing cells are estimated (flag `POLAR_WIND_ESTIMATED`).
- `data/polars/`: **714 .pol files** (README says ~700), in `Example/` and `Not Polar/` too.
- Boat XML (Boat.cpp:40-130): `<OpenCPNWeatherRoutingBoat version="1.10" creator=...>` with one or more `<Polar FileName="..." CrossOverPercentage="0" CrossOverContours="..." LowWindPolicy="..." HighWindPolicy="..."/>`. Several polars switch by TWS/TWA (cross-over contours); relative `FileName` resolves under `<plugin data>/polars/`. Five sample boats in `data/boats/`.

### 6. Weather input
- Through plugin messages, not files: grib_pi `GRIB_TIMELINE` (JSON time), `GRIB_TIMELINE_RECORD` (JSON with pointer `TimelineSetPtr` and `GribVersionMajor/Minor`, memcpy'd from the other plugin's memory), `GRIB_VALUES_REQUEST`/`GRIB_VALUES`; climatology_pi `CLIMATOLOGY`. Master adds `WR_READ_ONLY_GRIB_REPLY` (struct sizes checked). These are same-process pointer hand-offs: Dhruva cannot reuse them, only the data model.
- Fields used (`include/GribRecordSet.h` `Idx_*`): wind U/V 10 m (`Idx_WIND_VX/VY`, m/s), gust, pressure, `HTSIGW` swell height, wave dir/period, sea current U/V (`Idx_SEACURRENT_VX/VY`), plus cloud, rain, air/sea temp, CAPE, humidity, reflectivity for display only. Routing proper needs wind, optional current, wave height. Spatial and time interpolation (bilinear + between two sets).
- Climatology types: Disabled, Currents only, Cumulative map, Cumulative minus calms, Most likely, Average. Wind data may fall back to climatology after GRIB ends (`AllowDataDeficient`).

### 7. Tests and data
- `test/`: ~70 GoogleTest files, 846 `TEST` cases (Polar_tests, IsoRoute_tests, Position_tests, RoutePoint_tests, OriginalEngine_tests, ConstraintTime_tests, PolarRoutingPolicy...). They use a mock OpenCPN plugin API (`test/mock_plugin_api.*`). Small polar fixtures in `test/testdata/polars/` (5 files).
- `testdata/scenarios/*.json` (14 files): routing *inputs* only (start, end, time, safety mode); keys: schemaVersion, name, start, end, startTime, departureOptimization, environment, safety. **No expected outputs.** `testdata/meridian-*-qualification-*.json` hold qualification numbers for the Meridian engine only; `testdata/host/issue75/`: two scenarios + README.
- `ci/testdata/irish-sea-uniform-wind.grb`: the only GRIB, synthetic GRIB1, 10 m U 6 m/s V 0, 41x31 grid, 0.2 deg, 0-24 h in 3 h steps.
- Headless runner: `src/headless/HeadlessRouteRunner.*`, `docs/headless_scenarios.md` (needs OpenCPN built).
- **No golden output for the classic engine** (the unit tests check pieces, not whole routes). The design must produce references itself: build `vendor/original-routing-engine` (CMake, no wx; "ctest" targets) or the plugin headless, run on fixed inputs (the synthetic GRIB, constant wind, a shipped polar, a GSHHG fixture), store results as golden files, and compare in Rust with tolerance (positions to ~0.1 nm, times to seconds) because iso-merge ordering is not stable.

### 8. Versions
- Classic stable: catalogue v1.15.45.7 to v1.18.11.0; "v2.0.0.0" tag exists in rgleason. Master 1.52.4; production line per README 1.45.1; separate xWeatherRouting 2.13.0 (pob220). The classic algorithm itself (RouteMap/Position/IsoRoute) is old Sean D'Epagnier code (2016) with later fixes (apparent-wind check, Runge-Kutta, adaptive dt). Newer engines are separate algorithms.

### 9. Performance
- Calculation runs in a worker thread per route (`RouteMapOverlay` thread; `DeleteThread`), with a settings option for concurrent routes (`m_sConcurrentThreads`). GRIB for the next step is requested from the GUI thread while the current one computes (m_bNeedsGrib), so the core is entangled with the GUI.
- Number of headings per point: (ToDegree-FromDegree)/ByDegrees *2 (default 24, old default 74). Isochrone sizes are not documented; points are bounded by merging and `ReduceClosePoints`. Master adds memory/budget guards (`AddressSpaceMonitor`, `RoutingResourcePolicy`, bounded GRIB frame cache in MiB), so the legacy engine can be memory-hungry on long passages. No benchmark numbers in docs for the classic engine; docs/o_charts_benchmark_20260829.md covers chart queries.
- Rust-port hint: avoid linked rings and global state; the skip-list merge is the hard part (IsoRoute.cpp:908-1563).

### 10. grib_pi reader (plugins/grib_pi, src/)
- Own reader, not eccodes/g2clib. `grib_reader.cpp` 723 lines, `grib_v1_record.cpp` 961, `grib_v2_record.cpp` 2036 (adapted from NCAR/NOAA g2 unpack code).
- **GRIB1 and GRIB2.** GRIB2 grid templates: 3.0 lat/lon, 3.40 Gaussian, 3.10 Mercator, 3.30 Lambert. Product templates 4.0, 1, 2, 8, 11, 12, 15.
- Data representation: 5.0 simple, 5.2 complex, 5.3 complex + spatial differencing, 5.4 (IEEE float), **5.40 / 5.40000 JPEG2000 (needs bundled JasPer; `#ifdef JASPER`)**, **5.42 CCSDS (libaec)**. **5.41 PNG is not supported.** Bitmaps 0, 254, 255.
- Also handles `.bz2` and `.gz` (zu_file.cpp, bundled bzip2), NOAA/ECMWF/ARPEGE/AROME style parameters. Rust port needs: GRIB1, GRIB2 templates 5.0/5.2/5.3/5.40(JPEG2000)/5.42 (CCSDS/AEC). Check for pure-Rust JPEG2000 and AEC crates; otherwise 5.40/5.42 may need their own decoders.

# W3. Packing the sources really use (measured 2026-12-22)

Downloaded one small sample of each and read GRIB2 sections 3, 4 and 5
(grid template, parameter, data representation template):

| Sample | Grid | Data representation |
|---|---|---|
| NOMADS `filter_gfs_0p25.pl`, f024, 10°×10° box: PRMSL, GUST, UGRD/VGRD 10 m, APCP | 3.0 lat/lon | **5.0 simple packing** (the filter repacks) |
| NOMADS `filter_gfswave.pl`, f024: HTSGW, DIRPW, PERPW | 3.0 | **5.0** |
| ECMWF open data IFS 0p25 oper, step 24, `10u` (one byte range from the `.index`) | 3.0 | **5.42 CCSDS**, 735,409 bytes for the global field |

So the NOMADS path needs only simple packing; ECMWF open data needs a
CCSDS (libaec) decoder. JPEG2000 (5.40) and complex packing (5.2, 5.3)
are needed only for files users bring from elsewhere (raw NOMADS files,
other providers).

# W4. What OpenCPN's GRIB plugin downloads from (checked 2026-12-22)

Prompted by the user: OpenCPN gets ECMWF cut to an area. Read from
`OpenCPN/OpenCPN` master, `plugins/grib_pi`:

- `src/grib_request_dlg.cpp` `OnWorldDownload`: the "OpenCPN world
  forecast" tab builds
  `https://grib.bosun.io/grib?model=<name>&latmin=&latmax=&lonmin=&lonmax=&length=<h>&encoding=ccsds`
  for the area of the main chart view and downloads it with
  `OCPN_downloadFileBackground`. Its help text: a free service run by a
  volunteer, best effort, no guarantees; sources ECMWF (CC BY 4.0), DWD,
  NOAA, ECCC, Météo-France; SMOC currents from Copernicus Marine.
- `data/models.json` (last changed 2026-10-23, "Update the ECMWF model
  for new resolution and length available"): ecmwf0p25, ecmwf0p1,
  ecmwfaifs0p25, dwdicon0p25, dwdicon0p125, gfs0p25, gdps0p15,
  arpege0p25, rtofs0p25, rtofs0p1, smoc0p083, each with resolution and
  maximum length.
- `data/sources.json`: fixed regional files: MET.NO (`api.met.no`
  gribfiles: weather, current, waves for Norwegian areas), HARMONIE
  (`euroszeilen.utwente.nl`, Dutch waters), BSH currents
  (`filebox.bsh.de`), Copernicus Baltic currents (`marcelrv.github.io`).
- The XyGrib tab uses `http://grbsrv.opengribs.org/getmygribs2.php`
  (plain HTTP).

The server itself (`https://grib.bosun.io/`, `/api`, read 2026-12-22):
- "please first let me know at info_at_bosun_io as everything may and
  probably will change around here"; the API page repeats it.
- `GET /grib`: model, latmin, latmax, lonmin, lonmax (−180…180; date line
  by lonmin > lonmax), length (h; 999 = longest), encoding `jpeg`
  (default) or `ccsds`. Native model resolution. 400 answers carry a
  plain-text reason to show the user.
- Limits: 72 h or more limited to 20,000 square degrees; ECMWF 0.1° and
  SMOC have their own area × hours limits.
- `GET /models`: JSON with name, title, resolution, maxlength, lastrun,
  processed, status (`ok` or `outdated`).
- Fair use: only the area and length needed, no polling (check `lastrun`
  and download again only when it changes), allow up to a minute for a
  large file.
- Licences listed per provider: ECMWF CC BY 4.0; DWD CC BY 4.0 (ICON
  regridded to lat/lon); NOAA public domain (RTOFS regridded); ECCC
  Data Server End-use Licence; Météo-France Etalab Open Licence 2.0;
  Copernicus Marine licence (SMOC).
- Test: `model=ecmwf0p25`, 40–50°N, 10°W–0°, `length=120`,
  `encoding=ccsds` → HTTP 200, 580,440 bytes, starts with `GRIB`.
