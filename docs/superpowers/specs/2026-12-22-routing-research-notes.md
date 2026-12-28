<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Routing plugin: research notes

Date: 2026-12-22. For `2026-12-22-routing-plugin-design.md` (R-numbers).
Gathered by research helpers; facts carry their sources. Marks in R2:
[S] read at the source, [S-search] seen in a search result only, [mem]
not verified, [calc] arithmetic.

# R1. The reference engine in weather_routing_pi


Repo: https://github.com/rgleason/weather_routing_pi (shallow blobless clone, read only, nothing built).

### 1. Versions
- master HEAD 4f05004808a60b71f629e6d92fe688f7700011b7, 2026-12-19 ("Merge pull request #786 from pob220/release/1.52.4"). CMakeLists.txt:97-100 = 1.52.4.0.
- Tag v1.15.45.7 = ed07e567c22e5c65d1711f7a4ded654101912043 (git ls-remote --tags). Tag v1.18.11.0 = 0df20ab9bf55137e7cb1757f45cb80fd8e41eda8. Both exist.
- At the 1.15.45.7 tag: src/RouteMap.cpp 852 lines, Position.cpp 533, IsoRoute.cpp 1458. Position.cpp:159-163 has the 4th-order Runge-Kutta step. ConfigurationDialog.cpp:422 has InvertedRegions.

### 2. vendor/original-routing-engine/ (at 4f05004)
Files (lines): CMakeLists.txt 22; LICENSE 674 (GPLv3); README.md 95; include/original_routing/{Engine.h 64, GshhgProvider.h 22, Offshore.h 37, VisualizationSampler.h 38}; src/{Contour.cpp 1420, Contour.h 152, Engine.cpp 2457, GshhgProvider.cpp 34, OffshoreField.h 168, shoreline/Dataset.cpp 628, shoreline/Dataset.h 62}; tests/contracts.cpp 400. Total 6273.
- Build: CMake 3.20, C++20. Not standalone: CMakeLists.txt:3-8 adds sibling `../weather-routing-engine` (vendor/weather-routing-engine, ~8.4k lines in src/, namespace supercpn::weather_routing) for ALL types, providers, polar model, RouteValidator, MotionKernel.h, RoutingInternal.h. Only external dep: ZLIB (line 9). No wx, no OpenCPN (README "No display, wxWidgets, OpenCPN callbacks..."). Static lib `hardened_original_engine`.
- Tests: tests/contracts.cpp -> ctest `original-contracts` (CMakeLists.txt:17-20); has its own `main` (contracts.cpp:201). No CLI/example main. Also test/OriginalEngine_tests.cpp (661 lines, gtest) in the plugin test build (test/CMakeLists.txt:129-133).
- Not the classic code verbatim. Contour.cpp:19-23 says "Geometry port of catalogue v1.15.45.7 ... Host/UI/weather dependencies removed; per-request ownership and bounded cancellation added. Contour intersection/merging algorithms retained." README calls it "Hardened Original": the search is cheap Euler contour expansion, then each candidate route is repaired into timed fixed-heading legs, midpoint-integrated (<=5 min slices) and replayed by a RouteValidator; "Complete" needs that validator to pass (README "Acceptance"). Engine.cpp:352 sets solverPath AdaptiveIsochrone. It is shipped as "Quick" in 1.17.4 (README last para). So output will NOT match classic RouteMap numbers.
- Wind/current/waves: caller supplies `wr::RoutingEnvironment` with virtual `WeatherProvider::wind/current/waves(GeoPoint, TimePoint)` (vendor/weather-routing-engine/include/supercpn/weather_routing/Providers.h:14-27), plus ClimatologyProvider, CurrentPredictionProvider. No GRIB reader in the engine ("does not load GRIBs", README). Wind must be water-relative. Test provider: UniformWeatherProvider.
- Polars: not src/Polar.cpp. Uses `wr::VesselPerformanceModel` (virtual evaluate/candidates); `PolarPerformanceModel` in weather-routing-engine (Providers.h:285, src/Polar.cpp). The plugin's test build also compiles src/Polar.cpp (test/CMakeLists.txt).
- Land: `LandAndBoundaryProvider` (pointForbidden/segmentForbidden/distanceToForbiddenNm). Own `GshhgProvider` reads OpenCPN GSHHG polygon file directly (GshhgProvider.h), bounded tile cache, margin 0-100 nm. Not a callback to OpenCPN.
- Features present: tack/gybe penalties (Engine.cpp:625), motor and motor-sail profiles and limits (Types.h:127-169), max TWS / apparent wind / wave height / min depth / opposing wind-current / min-max TWA / max latitude (Types.h:232-243), midpoint integration for candidates only, time/geometry/query limits, cancellation. Adaptive time step flag exists in shared options (Types.h:256) but README says only the contour search is kept.
- Absent / different: no 4th-order Runge-Kutta option (grep of Engine.cpp finds none; classic had it); no InvertedRegions (no hit in Engine.cpp or Types.h); no max-swell/course-angle constraints as in classic config (not found in Types.h); no ensembles, stationary waiting, reverse/frontier recovery (README "Scope"); only fastest-route objective; `maximumSearchAngleDegrees` = turn from parent heading, set 180 for comparable trials. I did not diff every RouteMapConfiguration field; treat the list as "not found by grep".
- Licence headers: SPDX GPL-3.0-or-later on new files; Contour.cpp keeps the OpenCPN "Copyright (C) 2015 by OpenCPN development team ... GPL v3 or later" block. LICENSE = GPLv3.

### 3. Use in master and tests with whole-route numbers
- Used: root CMakeLists.txt:348-349 compiles Engine.cpp, Contour.cpp into the plugin; test/CMakeLists.txt:129-133 builds OriginalEngine_tests.cpp.
- No golden numbers from the C++ classic engine. Tests use a constant-speed boat in uniform wind and check properties. Example, tests/contracts.cpp:379-382: `std::abs(result.metrics.distanceNm * 3600 / result.metrics.elapsed.count() - speed++) < .1` ("concurrent boat speed contaminated"). Also contracts.cpp:193 `distanceNm(legs.back().end, destination) < .003`; OriginalEngine_tests.cpp:185 `EXPECT_EQ(a.metrics.elapsed, b.metrics.elapsed)` (display on/off).
- Only absolute figures found are docs, not tests: docs/MERIDIAN-EVALUATION-20261123.md:50-62 and testdata/host/issue75/README.md (Tel Aviv-Gibraltar Quick2 2,690.21 NM, 17d 00h 54m 38s; St Lucia-Provincetown Wayfinder 1,897.52 NM, 9d 20h 09m 32s; these are from other engines). testdata/scenarios/*.json are inputs.
- => For Dhruva, CI parity has to be built by us: run vendor engine or the tag v1.15.45.7 classic code on our own scenario and store golden output. The vendor engine is a hardened relative, not a bit-exact classic.

### 4. Data licences
- ci/testdata/README.md:1-12: irish-sea-uniform-wind.grb is "a synthetic GRIB1 fixture created with ECMWF ecCodes grib_set and its regular_ll_sfc_grib1.tmpl sample"; U=6 m/s, V=0, 41x31 grid, "contains no operational forecast data". No licence statement. Added by Paul OBrien (commit 3da500b, 2026-09-28 is the earliest log shown).
- test/testdata/polars/*.pol (6 files, not 5): BlankAndZero_test, Hallberg-Rassy_40_test, LowWindMotor_test, WindPolicy_fractional_test, WindPolicy_test, ZeroWindPowered_test. No licence or README. Hallberg-Rassy_40_test.pol first committed by Quinton Hoole (c6f6a16, 2025-03-29, "Use test polar file for unit tests"); the small ones by Paul OBrien (2026-09/10). Provenance of the HR40 numbers is unstated. Repo-wide LICENSE is GPLv3 (LICENSE:1-3) but no per-file statement. Safe path: write our own synthetic polars and GRIB.

### 5. Performance
- Only measured numbers in repo: docs/MERIDIAN-EVALUATION-20261123.md:59-60: "Cowboy 1.15.45.9" (a variant of the classic) Gibraltar-Souda: 12 h step 1.285 s / 2.534 s (both failed on land); 15 min step still running at 600.568 s guard. No hardware named in those rows ("Controlled Linux 64-bit"); I grepped the doc for CPU names and found none.
- Classic manual (v1.15.45.7 manual/modules/ROOT/attachments/information.html:60-61): RK4 "much more accurate ... but a lot slower"; Detect Land "quite slow".
- Web: no timing with hardware found. Results: Cruisers Forum thread "weather routing" says WR is slow (no numbers) https://www.cruisersforum.com/forums/f134/weather-routing-100060-140.html; manual says default time step 12 h for speed https://opencpn-manuals.github.io/main/weather_routing/configuration_defaults.html. Nothing Pi-specific for the OpenCPN plugin. We must benchmark ourselves.

### 6. Other open-source routing
- Rust: `bywind` (https://github.com/Anvoker/bywind, docs.rs/crate/bywind): particle-swarm sailing route optimiser on GRIB2; MIT or Apache-2.0 (from search result; I did not open the repo). Not isochrone. No Rust isochrone sailing crate found. `hrdf-routing-engine` is transit only.
- Non-Rust: GWeatherRouting (Python, isochrones + polars) https://community.linuxmint.com/software/view/org.gweatherrouting.gweatherrouting ; licence not checked here. Rosetta Code "Weather Routing" has polar CSV examples. Not checked further: qtVlm.

### 7. Check of the classic files at tag v1.15.45.7 (2026-12-22)

Read with `curl` from
`https://raw.githubusercontent.com/rgleason/weather_routing_pi/ed07e567c22e5c65d1711f7a4ded654101912043/`
and the GitHub tree API for that commit; nothing built.
- Present: `src/RouteMap.cpp`, `src/Position.cpp`, `src/IsoRoute.cpp`,
  `src/RoutePoint.cpp`, `src/ConstraintChecker.cpp`,
  `src/WeatherDataProvider.cpp`, `src/GribRecord.cpp`, `src/zuFile.cpp`,
  `src/Polar.cpp`, `src/Boat.cpp`, `src/georef.cpp`, and headers under
  `include/` (`RouteMap.h`, `GribRecord.h`, `GribRecordSet.h`,
  `weather_routing_pi.h`, `georef.h`, …).
- wx use in `RouteMap.cpp`, `Position.cpp`, `IsoRoute.cpp`, `Polar.cpp`,
  `Boat.cpp`: `wxString`, `wxFileName`, `wxDateTime`, `wxFile`,
  `wxTimeSpan`, `wxMutex`, `wxWeakRef`, `wxLogMessage` (non-GUI);
  OpenCPN: `PlugIn_Waypoint`.
- But `include/weather_routing_pi.h` includes `ocpn_plugin.h`, `ODAPI.h`
  and `qtstylesheet.h`, and the headers also pull `json/json.h`,
  `SunCalculator.h`, `AddressSpaceMonitor.h`. So a standalone build needs
  OpenCPN's plugin header and stubs: to be proved in the spike.
- `RouteMap.cpp:260` merges with `configuration.InvertedRegions`;
  `RouteMap.cpp:421` `DetermineDeltaTime`; `Position.cpp:180` `rk_step`.

# R2. Speed and memory on a budget Android tablet


Status key: [S] = read at the source URL; [S-search] = seen only in a search snippet; [mem] = my own knowledge, NOT verified, check before use; [calc] = my arithmetic.

### 1. The budget tablet
- Galaxy Tab A9+: Snapdragon 695 (6 nm), base 4 GB RAM / 64 GB, 8 GB/128 GB option, shipped Android 13, upgradable. [S-search] https://www.gsmarena.com/samsung_galaxy_tab_a9+-12617.php , https://sammobile.com/news/galaxy-tab-a9-plus-snapdragon-processor
- Redmi Pad SE: Snapdragon 680. Redmi Pad 2 also Snapdragon 680. [S-search] https://www.notebookcheck.net/Xiaomi-Redmi-Pad-2-Geekbench-confirms-Snapdragon-680-usage-and-worse-performance-than-predecessor.729223.0.html
- Core layouts [mem, not verified]: SD695 2xA78 + 6xA55; Helio G99 2xA76 + 6xA55; Unisoc T606 2xA75 + 6xA55; SD680 4xA73-class + 4xA53. All are 2 big cores or less on fast cores, the rest are slow little cores.
- Suggested low end for design: Unisoc T606 / SD680 class, 3-4 GB RAM, Android 13+ (not sourced; judgement). Plan for 4 GB, so a 512 MiB plugin cap is about 1/8 of RAM.

### 2. Speed vs a laptop (Geekbench 6, single / multi)
- Helio G99: 727 / 2047. [S-search] https://nanoreview.net/ru/soc-compare/unisoc-t606-vs-mediatek-helio-g99
- Unisoc T606: ~370 / 1364. [S-search] https://www.notebookcheck.net/Helio-G99-vs-T606_14649_14018.247596.0.html
- Snapdragon 680 (Redmi Pad SE): ~413-416 / ~1440-1466. [S-search] https://duelvs.com/tablet/xiaomi-redmi-pad-se , https://www.gsmarena.com/xiaomi_redmi_pad_seaa-review-2639p4.php
- Laptop, i5-1235U: one run 2131 / 5192; averages 5600-6450 multi. [S-search] https://browser.geekbench.com/v6/cpu/14266674 , https://www.cpu-monkey.com/en/benchmark-intel_core_i5_1235u-geekbench_6_multi_core . Older i5-1135G7: ~1400-1900 / 3900-6100 (https://browser.geekbench.com/processors/intel-core-i5-1135g7). I could not open the Geekbench pages (403), so laptop numbers are single runs and aggregates, not clean averages.
- Ratio vs i5-1235U (2131 / ~5200) [calc]: G99 about 1/3 single, 2/5 multi. SD680 about 1/5 single, 1/4 multi. T606 about 1/6 single, 1/4 multi.
- Isochrone search is mostly single-thread: expect the budget tablet to be 3x (G99) to 6x (T606/SD680) slower than the laptop before any Wasm cost. Geekbench is short-burst; phones and tablets throttle in long runs (not sourced).

### 3. Wasmtime/Cranelift vs native
- Paper "Not So Fast" (USENIX ATC 2019), browsers not Wasmtime, x86-64: Wasm 45% slower (Firefox) and 55% slower (Chrome) than native on SPEC CPU; peaks 2.08x and 2.5x. [S-search] https://www.usenix.org/conference/atc19/presentation/jangda , https://arxiv.org/abs/1901.09056
- Wasmtime/Cranelift on ARM, 2021 blog: about 54% of native speed (~1.85x slower). [S-search] https://www.00f.net/2021/02/22/webassembly-runtimes-benchmarks/
- A Hacker News comment (anecdote, not a published result): Cranelift ~1.5x slower than LLVM native on SPEC 2017 on x86-64, ~1.9x on AArch64. [S-search] https://hn.nuxt.dev/item/49521031
- Wasmtime issue 6159: on AArch64 Cranelift lacked instruction scheduling; 10-20% slower than node. [S-search] https://github.com/bytecodealliance/wasmtime/issues/6159
- A 2024-era paper reports near-native on many benchmarks across architectures, sometimes faster on aarch64. [S-search] https://orbilu.uni.lu/bitstream/10993/62285/1/A%20Cross-Architecture%20Evaluation%20of%20WebAssembly.pdf
- I did not find a current first-party Sightglass aarch64 number. Plan range: 1.2x-2x slower than native; use 2x for budgeting. Cranelift compile time on device is extra (one-off; can cache the compiled module, not measured here).
- Combined with section 2 [calc]: a 2x Wasm cost on a 3-6x slower SoC is roughly 6-12x slower than native on the laptop. Needs a real measurement.

### 4. Float determinism
- Wasm spec: only the NaN bits are nondeterministic (a NaN from non-NaN input has nondeterministic sign; payload bits vary). [S] https://github.com/WebAssembly/design/blob/master/Nondeterminism.md . The page implies other float results are fully specified; it does not list ops.
- Wasmtime page lists only two float sources: NaN values (fix: cranelift_nan_canonicalization, with a cost) and relaxed SIMD (fix: relaxed_simd_deterministic, or disable). It says nothing else about f64 maths. [S] https://docs.wasmtime.dev/examples-deterministic-wasm-execution.html
- So f64 add/sub/mul/div/sqrt are IEEE round-to-nearest in Wasm; my claim they match native bit-for-bit is from the IEEE standard [mem], not from a source I fetched. Wasm has no fused f64 op in the core spec; I did not find a source that says Cranelift fuses separate f64.mul + f64.add (searched, no answer). Treat "no fusion" as likely but UNVERIFIED; test it.
- sin/cos/atan2: Rust core declares them as extern "C" "provided by the system libm or by the libm crate, exposed via compiler-builtins". [S] https://doc.rust-lang.org/nightly/src/core/num/imp/libm.rs.html . That page says nothing on wasm/wasi. Which libm wasm32-wasip2 links (wasi-libc's musl-derived libm vs the Rust libm crate) is NOT confirmed [mem: wasi-libc]. The libm crate is a port of musl libm. [S-search] https://github.com/rust-lang/libm . Either way it is not glibc, so last-bit differences vs glibc are expected for transcendental functions (musl and glibc are not both correctly rounded; not sourced).
- C++ side: GCC defaults to -ffp-contract=fast in GNU modes (fuses a*b+c to FMA where the target has it; baseline on AArch64); off in -std=c++NN strict mode. Clang 14+ defaults to "on" (fuses only within one expression). [S-search] https://discourse.llvm.org/t/fp-contraction-fma-on-by-default/64975 , https://inbox.sourceware.org/gcc-patches/ZBNJlxyrvv9nfswE@tucnak/T/ . Rust never fuses unless you call mul_add [mem].
- Advice for the doc: compare Rust-Wasm vs C++ with a tolerance (not bit-exact) unless C++ is built with -ffp-contract=off and its own libm is the same as Wasm's. Pure +,-,*,/,sqrt paths can be tested tight; trig paths need a relative tolerance (suggest ~1e-12 on positions, but that figure is my guess, not sourced). Set NaN canonicalization on if outputs are hashed or replayed.

### 5. Android memory and background
- Heap numbers (getMemoryClass, largeHeap) govern the Java/ART heap only. Wasm linear memory is native memory and is not capped by them. [S-search] https://developer.android.com/topic/performance/memory-overview . Typical values for 3-4 GB devices: NOT found. Do not rely on them for the plugin cap.
- lmkd (Android 10+) kills by memory pressure (PSI), not a fixed per-app size. Low-RAM devices default to a 200 ms partial-stall trigger; medium level kills oom_adj >= 800 (cached/nonessential services). [S] https://source.android.com/docs/core/perf/lmkd . No per-app byte limit is given; a 512 MiB service on a 4 GB tablet is a real kill risk when other apps are loaded. An isolated process that is not foreground is an early victim [calc/judgement].
- Cached apps freezer (Android 11+ option; on from Android 14 "frozen 10 seconds after entering the cached state"). Not frozen: processes holding a file lock others need; processes bound with BIND_WAIVE_PRIORITY until clients are cached. AOSP says to move work out of the cached state, for example a bound foreground service or foreground state. A synchronous binder call into a frozen process gets it killed; oneway calls are buffered. [S] https://source.android.com/docs/core/perf/cached-apps-freezer
- Meaning: a long routing job in a service must be bound to a foreground app or run in a foreground service, with a visible notification, or it can be frozen about 10 s after the app leaves the screen. Not tested; I did not find rules for plain bound services beyond the above. Also use async calls, not blocking binder calls, to the plugin process.

### 6. GSHHG levels
- Levels c, l, i, h, f; each is ~80% smaller than the next (about 20% of its size), made with Douglas-Peucker. [S] https://www.soest.hawaii.edu/pwessel/gshhg/ , https://docs.generic-mapping-tools.org/6.2/datasets/gshhg.html
- GMT docs table (coastlines + rivers + borders together, not coastline alone): c 283 kB, l 907 kB, i >3.35 MB, h 12.3 MB, f 55.9 MB. [S] GMT URL above. Smallest features kept: c >500 km2, l >100 km2, i >20 km2, h >1 km2 per GMT table; f all.
- Nominal km resolution per level: NOT stated on the GSHHG page, README.TXT or GMT page. The "25/5/1 km, 200 m, 40 m" figures sometimes quoted are from my memory only; unverified. Use the feature-size cutoffs above instead.
- Meaning for a land check: "low" drops islands under 100 km2 and smooths the coast; it is not safe for deciding a route avoids land near shore. Use it for a rough check only, with a safety margin, and warn that it is not for primary navigation.

# R3. qtVlm and other routing software


Date: 2026-12-23. Method: web search + page fetches. Vendor pages are marketing; forum posts are anecdotes. "Unclear" means I could not find it. I could NOT open the full qtVlm PDF manual (too big for the fetch tool), so qtVlm facts come from a mirror of the manual (silo.tips), a forum, Burch's blog and the Starpath sheet.

### 1. qtVlm (Meltemus) — most depth
- Algorithm: isochrones. Uses polar (optionally scaled by a performance coefficient) plus GRIB wind, currents, waves. Internal step ("vacation/crank") default 5 min, set in Configuration > Advanced; isochrone duration is configurable and can differ for the first and last 24 h. https://silo.tips/download/qtvlm-documentation-version
- Land: "avoid coasts and barriers", only sees coastlines that are displayed; can be switched off for speed; minimum distance to coast added in v5.3.12; a "circumvent angle" helps when the target is blocked near the start. Same source.
- Depth / ENC: needs three things together: "Dangers/obstacles by S57" on, S57 coverage at that place, and "avoid land and barriers" on. The admin says the *shallow contour* is the obstacle, the *safety contour* is only a danger and is crossable. https://meltemus.com/index.php/en/forum/qtvlm-application/613-routing-through-safety-contour
- Known holes (admin/users, same thread): routing does not avoid wrecks, ATONs, buoys (points without geometry); it ignores fairway/narrow channel/traffic-lane rules; "not designed" for close approaches, use a route or a safety-check corridor. Without S57 at the place, nothing to avoid with. A Cruisers Forum post says weather routing used only GSHHS: https://www.cruisersforum.com/forums/f134/weather-routing-100060-140.html
- What it says when charts lack depth: not documented. Behaviour implied: no S57 = no depth avoidance, silently (unclear if it warns).
- Inputs: polars .pol or ;-separated .csv, editor and analysis tool (Burch: http://davidburchnavigation.blogspot.com/2021/02/qtVlm-routing.html). Multiple sails: "mixes sails and engine" per manual mirror. Engine: speed threshold to start engine + engine speed. Limits: avoid wind above X, avoid waves above X, TWA limits, wave polar + cross-sea correction, gust-based polar reduction, night polar reduction, up/downwind % factors, min time between tacks + time penalty; polar tack/gybe speed loss and duration. (Burch blog + manual mirror.)
- Output/UI: routing -> "convert to route" (simplify: optimum or maximum) -> route list -> GPX export; logbook/roadbook table with chosen columns, histogram, stats (Burch). Pivot points, "pathways"/gateways, boundaries, inverse isochrones, alternative routes, what-if on GRIB data. Multi-routing makes routings at fixed intervals into a Route Comparator (ETA, duration, distance, wind stats, tacks/gybes, engine time, night time, rain, max wave), CSV export. (manual mirror)
- Ensembles: not found in qtVlm docs. Re-route from boat position: not confirmed (a "simulation mode" exists per https://firstshiftsailing.substack.com/p/offshore-racing-routing-software).
- Platforms: Windows, macOS, Linux, Raspberry Pi, Android, iOS (same Substack). Free basic version on Android/iOS/Windows tablet, unlocked by in-app purchase; iOS $39.99–€59.99 by store; Windows key €39. https://meltemus.com/index.php/en/our-products , https://apps.apple.com/us/app/qtvlm/id999110023 . Android €49.99 per Substack. Run-time numbers: none found.
- Licence: closed source, free/paid (above). Dev says routing for long passages only.

### 2. OpenCPN weather_routing_pi (classic) and the 1.45 / 2.x forks
- Classic manual: isochrones; time step (manual: ~total time/10; 12 h long, 1 h short; interpolates GRIB to 10 min); degree step (5° faster than 1°); max diverted course 100° default, 140–160 for coastal; "Detect Land" needs hi-res GSHHS; "Detect Boundary" uses Ocpn_Draw boundaries; currents from a current GRIB; comfort levels from wind, apparent angle, waves; cross-over chart between polars. No tack/gybe penalty documented. https://opencpn-manuals.github.io/main/weather_routing/index.html
- Known problems (2019 forums): routes cross land near shore; GSHHS "does not necessarily coincide with charts"; a poster says only the first GSHHS level is used in the crossing test. https://www.cruisersforum.com/forums/f134/opencpn-weather-routing-plugin-error-213957.html
- rgleason fork 1.45.1 (GPL-3.0-or-later): "deterministic adaptive forward isochrones", reverse recovery, time-dependent graph fallback, keeps suboptimal lineages on coastal routes, "corridor" mode with reverse shoreline map for blocked approaches, departure-time optimisation and planned-arrival routing, threshold motoring, wave checks, UTC internally, Android support, ctest suite, headless real-GRIB smoke tests. Chart depth/hazard checks are optional and need a "chart-safety host"; stock Android OpenCPN has none. No benchmark figures in README. https://github.com/rgleason/weather_routing_pi
- 2.x (xweather_routing_pi, "developer test release", 2.11–2.13): planner UI, built-in GRIB loader, readiness checks, departure display, read-only "Check this route" (land crossings, drying areas, hazards, land clearance, min depth at chart datum; depth 0 = off and the report says so; ignores traffic rules, tide height). https://github.com/pob220/xweather_routing_pi . Points to docs/modern_native_engine.md for validation (not read).

### 3. Expedition (Windows, closed)
- Vendor page: several routing algorithms, wave correction/avoidance, ensemble routing, multiple optimum routes, fleet routing, route sensitivity, reverse isochrones, asymmetric polars, tides/currents from NOAA/SHOM/Copernicus/Tidetech. Land/depth: not stated. Windows 10/11 only. https://expeditionmarine.com/
- Price €1,250 (Substack, above) ; ~US$1,295 in 2016 review https://www.yachtingworld.com/yachts-and-gear/tested-pip-hare-tries-out-five-of-the-latest-weather-routeing-packages-70692 . PredictWind's own test said land avoidance was a major problem in Expedition (vendor-biased): https://predictwind.com/weather-routing-technical-report

### 4. LuckGrib (iPhone/iPad/Mac; closed)
- Isochrones, solved on the device; example step 1 h (docs don't say if fixed). https://routing.luckgrib.com/intro/isochrones/
- Land: every candidate segment is tested against land; segments crossing land are rejected; optional "land clearance" distance (docs example 2/5/10 nm) also rejects close passes; relaxed near start/target; little speed cost. Land data source and depth: not stated. https://routing.luckgrib.com/manual/settings/land.html
- Has constraint points (leave to port/starboard), boundaries, heave-to, motoring and rowing polars, polar import/export, ensembles/probability winds, "picking a departure"/departure planning, with/without motor variants. https://routing.luckgrib.com/site_index.html , https://apps.apple.com/us/app/luckgrib/id1318450117
- UI: solution table (one row per departure/ensemble/motor variant, sortable), "cursor fleet" showing why headings are rejected (upwind/downwind/wind-limit), timeline of sail/motor/heave-to, meteogram. https://routing.luckgrib.com/manual/eval/index.html
- Price: routing is an in-app purchase, ~US$59.99, 14-day trial. Not for navigation.

### 5. PredictWind (web + Offshore app)
- Cloud routing; router rewritten 2020 as a grid-based method, not isochrones. Avoids "rough seas, strong winds, land and shallow water"; depth method not stated. Compare route per 6 models; ECMWF ensemble for long routes; pro accounts show roll/acceleration/slamming; departure planning listed; "in seconds"; needs Standard/Pro subscription. Online-calculated, sent to boat (so not an offline engine). https://predictwind.com/features/weather-routing , https://predictwind.com/news/blogs/introducing-weather-routing
- Price: US$249/yr Standard, $499 Pro (Substack). Free tier exists.

### 6. SailGrib WR (Android, iOS later; closed)
- Isochrones tuned for phones/tablets; runs on the device offline. Uses a coastline file for land (worldwide/regional/local/Great Lakes/auto); finer = slower; worldwide file misses some islands; land check can be switched off for ocean passages. No depth found. https://sailgrib.com/en/apps/sailgrib-wr/aide/routing-parameters/land-avoidance-and-coastline-file-choice/
- Polars: 400+ built in, MaxSea .pol format. Parameters: wind limits up/down, min upwind angle, night efficiency loss, mixed routing with engine. https://marine.copernicus.eu/usecases/sailgrib-ship-routing-application/ (and review above: £35 lifetime in 2016, one routing shown at a time).

### 7. Squid / SquidX (Windows, Linux, macOS, mobile)
- Isochrone method (Copernicus page https://www.copernicus.eu/en/node/8782). Mobile: polar library, custom polar import since 4.0.14, roadbook, cloud routing with multi-route comparison. App Store review: routing failed because land was in the way; dev promised a fix. Land/depth method: not found. https://apps.apple.com/app/id999783032
- Price: free software + paid data plans (Yachting World review above).

### 8. Adrena (France; Windows; closed)
- Isochrones; steers around coasts and low/high wind areas; current in routing; sail+motor "dual routing" with fuel estimate; inverse isochrones and "isoroutes" for risk/delay; pivots to force passages; Pro: multiple polars, micro-routing on laylines. V23 added auto GRIB download and a variable isochrone time step. https://www.nauticexpo.com/prod/adrena/product-22548-423753.html , https://www.boatnews.com/news/51084/adrena-v23-what-the-new-version-of-the-navigation-software-changes
- Land source / depth: not stated. Price €815–2,537 ex VAT (Substack).

### 9. TimeZero (TZ Navigator/Professional; Windows, closed; routing module extra, ~US$300)
- Isochrone-based (Substack table). Option "Avoid Land and Shallow Waters" with Minimal Depth; default 0; guide says set draft + margin. Isochron interval set automatically from distance, can be reduced. Motoring threshold + motor speed; polar % scaling; waves, tidal currents, ocean currents; max up/downwind wind, min wind, max wave; keeps several routings to compare. No night option found. https://userguide.mytimezero.com/tz-navigator/Options_Routing.htm
- Review: wizard hides detail; risk shading along the route. Yachting World review above (6/10).

### 10. Orca (iOS/Android + Core/Display hardware; closed)
- Sail routing from forecast + polars; generic polar by boat size or one of "8000 polar profiles"; engine-on threshold in settings; ECMWF wind/waves; currents from Mercator model; "a few seconds" across the Channel; needs Orca Premium subscription and Core. Depth/land method not documented; a review says it accounts for draught. https://getorca.com/blog/orca_sail_routing/ , https://www.yacht.de/en/sailing-knowledge/navigation/navigation-orca-put-to-the-test-clear-map-display-and-powerful-weather-routing/ (price figures conflict between sources).

### 11. Open source routers
- GWeatherRouting (dakk, Python/GTK4, GPL-3.0): multi-point routing, polar DB, GRIB1/2, GSHHS + KAP/GeoTIFF charts; how routing treats land not stated on README. https://github.com/dakk/gweatherrouting . Its library "weatherrouting" (PyPI 0.1.9, "libweatherrouting", 44 stars) has no description I could read; licence/algorithm unclear. https://pypi.org/project/weatherrouting/ , https://relatedrepos.com/gh/dakk/libweatherrouting
- 52North WeatherRoutingTool (Python, MIT, ship fuel routing, netCDF; has tests/pytest, QGIS plugin; algorithm not on the README). https://github.com/52North/WeatherRoutingTool
- hrosailing (Python polar library with an isochrone helper; licence not checked) https://pypi.org/project/hrosailing/ ; FasTack (reinforcement learning, 21 stars). OpenSkiron: only seen as a GRIB source for GWeatherRouting; its own router not found.

### Answers to the closing questions
(a) Nearly all have (a 1.0 should not lack):
- Isochrone (or grid) router from GRIB wind + polar; polar import (.pol/.csv); several polars or a library.
- Land avoidance with user switch and coast clearance; start/end near land handled. Land is the most common failure.
- Motoring below a speed threshold with a motor speed; wind max/min limits; max wave limit; polar % scaling.
- Tack/gybe penalty; current input when a current GRIB is loaded.
- Route becomes a normal route (GPX), roadbook table, isochrone display, several routings kept for comparison.
- Depth: only qtVlm (S57), TimeZero (min depth), PredictWind (claim) and the OpenCPN fork (optional, chart-host) do it. Dhruva has depth data from its charts, so a min-depth check is a differentiator but is clearly "safety, not best effort".
(b) Sold as advanced, fine for later: ensemble/probability routing; multi-departure optimisation and planned-arrival; inverse isochrones; micro-routing on laylines; fleet routing; sensitivity analysis; constraint points/heave-to; roll/slamming comfort; AI polars; live-boat-wind feedback; wave polars; time-dependent graph fallbacks.
(c) Correctness checks and comparisons found:
- PredictWind: 15 courses, same polar and wind field, run each router's output through a sailing simulator; claims faster 70–90% and zero failures/land crossings (vendor-run, so biased). Start/finish placed well off land. https://predictwind.com/weather-routing-technical-report (summary via search), https://www.sail-world.com/news/233529/PredictWinds-new-weather-routing-algorithm
- LuckGrib: no benchmark; user inspects solution table, cursor fleet, meteogram.
- OpenCPN fork: ctest + headless real-GRIB smoke tests + a read-only independent "Check this route" validator ("dense independent route validation"). Useful pattern: validate the output with a different, denser land test than the one the router used.
- Cambridge paper: isochrones only handle static constraints; Dijkstra/grid methods exist; no correctness method for them. https://www.cambridge.org/core/product/EB9AFE56EA5D431688E565F965F088E4/core-reader
- Not found anywhere: published run-time limits for tablets, or an open benchmark suite.
