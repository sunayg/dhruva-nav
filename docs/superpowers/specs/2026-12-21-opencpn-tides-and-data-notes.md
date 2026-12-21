<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Tides and currents: how OpenCPN does it, and which data is free

Date: 2026-12-21. Status: research note, not a design. Input to
`2026-12-21-tides-and-currents-design.md`.

Sources:
- OpenCPN `master` at commit `6994b84716637769cdb9b2640cb3fffcefb07a63`
  (2026-12-20). File and line numbers below refer to that commit.
- The OpenCPN 5.14.2 Debian packages installed on the dev machine
  (`/usr/share/opencpn/tcdata`, `/usr/share/doc/opencpn-data/copyright`).
- Web pages, each linked where it is used.

Marked "unverified" where we read the code but did not run it.

## 1. Which files OpenCPN reads

- **Two formats, picked by file extension only** (`gui/src/tc_data_source.cpp:57-66`):
  - `.IDX` / `.idx`: the old ASCII pair from wxTide/XTide 1. The harmonics
    file is the same path without the extension (`HARMONIC.IDX` → `HARMONIC`)
    (`tcds_ascii_harmonic.cpp:87-90`).
  - `.tcd` / `.TCD`: XTide's binary Tide Constituent Database, read with
    libtcd.
  - Anything else, or a missing file, gives `TC_FILE_NOT_FOUND` (`:56, :88`).
- **libtcd is pasted into `gui/src/tcmgr.cpp`** (from about line 1122). It is
  public domain (Jan C. Depner, `tcmgr.cpp:1122-1135`). It keeps one global
  open file. It calls `exit()` on errors; there are 81 `exit(` calls in the
  file.
- **Several sources load at once.** `TCMgr::LoadDataSources` adds all
  stations into one list. A source that fails is logged and skipped; the
  rest still load (`tcmgr.cpp:646-691`). With no stations at all, the user
  gets "It seems you have no tide/current harmonic data installed." (`:682-685`).
- **Default sources**, when the user has none set (`gui/src/ocpn_app.cpp:1236-1255`):
  1. `harmonics-dwf-20210110-free.tcd` (XTide free set, 8184 records);
  2. `HARMONICS_NO_US.IDX` (old non-US XTide data, tweaked by OpenCPN);
  3. `ticon-europe-global.tcd` (1690 records, built from TICON).
- **Settings:** Options has "Add Dataset…" (`*.IDX;*.TCD`) and "Remove
  Selected" (`gui/src/options.cpp:3818-3860, 9425-9445`). Data reloads only
  when the set changes (`gui/src/ocpn_frame.cpp:6492-6529`).
- **Loading cost:** a TCD is read fully into memory at load
  (`tcds_binary_harmonic.cpp:325-546`). An IDX index is read fully; each
  station's constants are read the first time they are needed
  (`tcds_ascii_harmonic.cpp:410-533`).

### Faults found in the code (Dhruva should not copy them)

- An IDX line that fails to parse is still added to the station list; the
  error is ignored (`tcds_ascii_harmonic.cpp:177-180`).
- An IDX file that cannot be opened returns "no error" with zero stations
  (`:126, 212-216`).
- A truncated TCD record is read outside the `try` block
  (`tcds_binary_harmonic.cpp:388`) and would probably throw uncaught
  (unverified).
- With two TCD files open in turn, a subordinate station's reference station
  may be looked up in the wrong file, because libtcd has one global file
  (`tcds_binary_harmonic.cpp:557`, `tcmgr.cpp:5320-5335`) (unverified).
- Every drawing loop starts at index 1, while the list starts at 0, so the
  first station may never be drawn (`chcanv.cpp:13469`, `gui/include/gui/tcmgr.h:118`)
  (unverified).
- The graph's "LMT" time is the station's standard offset plus one hour when
  *the computer's* clock is in summer time. Hard-coded US zone labels (AST,
  EST, CST) appear north of 20° (`tc_win.cpp:750-783, 902-905`).
- The graph has hard-coded colours (`wxColour(0,100,255)`, red
  `wxColor(230,54,54)`), later re-coloured (`tc_win.cpp:247-253, 440-445`).
- A leftover debug `printf` in `blend_tide` (`tcmgr.cpp:489`).
- A station is a current station if its name contains "CURRENT"
  (`tcds_binary_harmonic.cpp:428-433`).

## 2. How OpenCPN predicts

- **Height** (`tcmgr.cpp:387-405`, ported from XTide):

  h(t) = Z₀ + Σₙ Aₙ · fₙ(year) · cos(ωₙ · (t − t_year + meridian) + V₀ₙ+uₙ(year) − κₙ)

  - meridian: the time zone the phases refer to. libtcd defines the TCD
    `zone_offset` as "time zone offset from GMT0 (meridian, integer
    +/-HHMM)" (`tcmgr.cpp:2203`). OpenCPN sets the meridian from the zone
    name's standard offset instead (`tcds_binary_harmonic.cpp:455-457`) and
    uses `zone_offset` only for subordinate stations (`:573-574`). In the
    2021 XTide file all tide stations have `zone_offset` 0 but all 2626
    current stations are −0400 to −1000 (independent review, decoding the
    file).

  - Aₙ amplitude, κₙ phase (epoch) of constituent n, ωₙ its speed;
  - fₙ node factor and V₀+u equilibrium argument for the year, taken from
    **tables in the data file** (`tcds_binary_harmonic.cpp:358-382`; ASCII
    `tcds_ascii_harmonic.cpp:362-398`). OpenCPN does no astronomy.
    The shipped TCD files hold these tables for 1700–2100 (401 years; seen in
    their headers);
  - t_year is 1 January 00:00 UTC of the year (`tcmgr.cpp:618-625`);
  - Z₀ is the datum offset (TCD `datum_offset`, or the IDX `DATUM` line).
- Within one hour of New Year the two years' results are blended with a
  smooth weight (`tcmgr.cpp:423-525`; `TIDE_BLEND_TIME`, `tcmgr.h:64`).
- **Units:** values are in the station's units: feet, metres, knots, or
  "knots^2" for hydraulic current stations (`gui/src/tc_data_factory.cpp:27-32`).
  Knots² stations return ±√|v| (`tcmgr.cpp:67-78`).
- **Currents:** a signed speed. Positive uses the flood direction, negative
  the ebb direction. No direction in between (`tcmgr.cpp:776-783`). For
  current stations at several depths only the shallowest is kept
  (`tcmgr.cpp:693-737`).
- **Subordinate stations** (offsets from a reference station):
  `time2asecondary` (`tcmgr.cpp:185-339`), "Algorithm by Jean-Pierre
  Lapointe … implemented by DWF" (XTide). Time and height offsets for high
  and low water, blended by where the tide sits between high and low.
- **High and low water:** step forward until the slope changes (60 s or
  10 min steps), then step back by 1 min. Result to 1 minute
  (`tcmgr.cpp:93-155, 913-980`).

### 2.1 Datums

- OpenCPN adds the station's datum offset to every height and nothing more.
  It reads the offset at `tcds_binary_harmonic.cpp:491` (TCD) and
  `tcds_ascii_harmonic.cpp:489` (IDX) and adds it at `tcmgr.cpp:82`.
- It never shows the datum name, warns or converts. The name is read only in
  libtcd's debug dump (`tcmgr.cpp:2391`). No mention of the datum in
  `tc_win.cpp` or in the station drawing in `chcanv.cpp` (searched).
  TICON stations take the same path as any other.
- What the shipped files hold. We read every record of the two TCD files
  with a small script following libtcd's record layout
  (`tcmgr.cpp:4686-4720, 6401-6620`), on the files in OpenCPN 5.14.2:
  - `ticon-europe-global.tcd`: 1690 records, 1682 reference and 8
    subordinate. Datums: 1605 LAT, 77 MLLW. Sources: 1635 "TICON-4", 47 "US
    National Oceanic and Atmospheric Administration" (all MLLW); the other
    30 MLLW stations are TICON-4. Datum offsets 0.02 to 7.25 m, none zero. So this file is on
    chart datums, not mean sea level, though raw TICON constants are about
    mean sea level.
  - Each TICON-4 station has a quality note in the notes field: 1394 "No
    obvious issues", 184 "Possible quality control issues", 42 "Possible
    datum and quality control issues", 15 "Possible datum issues".
  - `harmonics-dwf-20210110-free.tcd` (the 2021 file OpenCPN ships, not
    the 2025 one Dhruva plans to ship): 8184 records, 3731 reference. Of the
    1105 reference tide stations (name without "current"), 1055 are on
    "Mean Lower Low Water" and 50 on "Approximate Level of Mean Lower Low
    Water". Current stations have datum "Unknown".
  - Where the TICON file's LAT values came from (TICON-4's datum
    information or a computation by OpenCPN) is not confirmed.

### 2.2 The 2025 XTide file (checked before shipping)

Checked 2026-12-21 the same way as §2.1 (a dev-only script reading every
record by libtcd's layout), on `harmonics-dwf-20251228-free.tcd`
(sha256 `33f97cb7…b6a2`), against the 2021 file:

| | 2021 file | 2025 file |
|---|---|---|
| Records | 8184 | 8064 |
| Reference tide stations | 1105 | 1293 |
| Reference current stations | 2626 | 2792 |
| Subordinate tide / current | 2486 / 1967 | 2056 / 1923 |
| Tide datums (reference) | 1055 MLLW, 50 approx. MLLW | 1242 MLLW, 51 approx. MLLW |
| Current datums | "Unknown" | "Unknown" |
| Units | tides feet, currents knots | tides feet, currents knots |
| Knots² stations | none | none |
| Tide stations with datum offset 0 | 0 | 0 |
| Current stations with no flood/ebb direction | 589 | 631 |
| Subordinate with a bad reference | 0 | 0 |
| Years in the tables | 1700–2100 | 1700–2100 |
| **Current stations with non-zero meridian** | **all 2626 (−0400 to −1000)** | **none** |

- All reference stations' source is "CO-OPS Metadata API".
- **Change that matters for tests:** in the 2025 file every station has
  meridian (`zone_offset`) 0; the current constants are now referred to
  UTC. So the shipped data cannot catch a wrong meridian sign. The meridian
  test uses one current station taken from the 2021 file (Golden Gate
  Bridge 0.88 nmi NE, depth 21 ft, `SFB1202_17`, meridian −0800), and the
  2021 file itself in a test that runs when `DHRUVA_TEST_TIDES` points at
  it.
- Conclusion: the 2025 file is fit to ship; on chart datums like the 2021
  file. OpenCPN's TICON file: 1690 records (1682 reference, 8 subordinate),
  all metres, all meridian 0, no current stations.

## 3. How OpenCPN shows them

- Tides and currents each have an on/off switch (`chcanv.cpp:13006-13014`).
- **Tide stations:** at scales smaller than 1:500 000 a small bitmap. Closer
  in, a bar showing today's level between low and high water, with an arrow
  for rising or falling and the height as text (`chcanv.cpp:13594-13756`).
- Icons of stations within 0.005° of each other are drawn once
  (`chcanv.cpp:13575-13590`); both stay loaded.
- **Current stations:** an orange diamond; arrows only at scales larger than
  1:1 000 000. Arrow length grows with log₁₀ of the speed; under 0.1 kn no
  arrow (`chcanv.cpp:13875-14010`). Speed label when zoomed in. Values step
  every 15 minutes (`tcmgr.cpp:811-878`).
- **Opening the graph:** right-click or double-click a station
  (`chcanv.cpp:8385-8397, 8580-8652`). One graph window at a time.
- **The graph** (`gui/src/tc_win.cpp`): 25 hours from midnight, a smooth
  curve through hourly values, a red line for now, a list of high and low
  times (tides) or hourly speed and direction (currents), flood and ebb
  directions, reference station, data source. Previous / next day buttons.
  Time as "LMT@Station" or UTC.
- **Colour schemes:** dusk and night dim the tide bitmap to 0.5 and 0.2
  (`chcanv.cpp:504-511`). Other colours come from the scheme.

## 4. Licences of OpenCPN's tide code

- OpenCPN's tide files: "Copyright (C) 2010/2013 David S. Register", GPL v2
  or later (`tcmgr.cpp:1-16`). Portable into GPL-3.0-or-later with the notice
  kept.
- The embedded XTide/WXTide32 time code: GPL v2 or later
  (`tcds_binary_harmonic.cpp:41-67`).
- libtcd: public domain (`tcmgr.cpp:1122-1135`; Debian:
  https://metadata.ftp-master.debian.org/changelogs/main/libt/libtcd/stable_copyright).

## 5. Data sources and their licences

### XTide harmonics (David Flater)
- Latest: `harmonics-dwf-20251228-free`, 873 KB compressed, "All data for
  the US and associated locales available from the National Ocean Service
  web site as of 2025-12-21". About one release a year.
  https://flaterco.com/xtide/files.html
- There is no non-free set any more. UKHO threatened legal action in January
  2001; later non-US data were "for non-commercial use only"; Flater ended
  the non-free set in 2012. https://flaterco.com/xtide/faq.html
- Licence text: US data are public domain; "NOS requests that attribution be
  given"; "WHOEVER CHOOSES TO REDISTRIBUTE THESE DATA ASSUMES ALL LIABILITY".
  https://flaterco.com/xtide/harmonics_boilerplate.txt (also quoted in full
  in `/usr/share/doc/opencpn-data/copyright`, "License: Harmonics").
- Debian and Fedora ship this set.
  https://metadata.ftp-master.debian.org/changelogs/main/x/xtide-data/stable_copyright

### OpenCPN's `HARMONICS_NO_US`
- About 2800 reference and 540 subordinate stations. By our count of the
  IDX file: 1423 lines for Canada, 715 Japan, 320 Australia, 29 England,
  40 Netherlands.
- Its own history says UK data were removed after the UKHO letter
  (`data/tcdata/HARMONICS_NO_US:91-96`), but English stations remain.
- **Debian's copyright file has no entry for it**, while it lists the other
  two files (`/usr/share/doc/opencpn-data/copyright:135-141`).
- The old Canadian, Dutch, German and UK grants were non-commercial only
  (harmonics boilerplate above). Canada's current terms forbid giving the
  data to third parties and using it for navigation:
  https://www.tides.gc.ca/en/licence-agreement
- **Conclusion: its licence is unclear and probably not free.**

### NOAA CO-OPS
- Public domain "unless specifically annotated otherwise"; attribution
  requested; modified data must not be shown as official.
  https://tidesandcurrents.noaa.gov/disclaimers.html
- Harmonic constants: `…/mdapi/prod/webapi/stations/{id}/harcon.json`
  (tested on 9414290 San Francisco: 37 constituents, M2 0.576 m).
  Current stations too, by depth bin; flood and ebb directions are in other
  resources. https://api.tidesandcurrents.noaa.gov/mdapi/prod/
- Predictions: `datagetter?product=predictions&datum=MLLW&time_zone=gmt&interval=h&units=metric`
  (tested: 9414290, 2026-01-01 00:00 → −0.227 m). High/low up to 10 years per
  request, other intervals 1 year. https://api.tidesandcurrents.noaa.gov/api/prod/

### TICON (DGFI-TUM)
- TICON-4 (2025): CC BY 4.0, 4383 tide gauges worldwide, 50 constituents,
  with gauge name, country, quality and datum information. About 45 MB CSV.
  https://www.seanoe.org/data/00980/109129/
- TICON-3: CC BY 4.0. https://doi.pangaea.de/10.1594/PANGAEA.946889
- Caveat: built from GESLA sea-level records, some of which are
  non-commercial; GESLA does not say whether derived constants inherit that.
  https://gesla787883612.wordpress.com/license/ Flater calls these licences
  "not fully spelled out" (https://flaterco.com/xtide/files.html).
- OpenCPN's `ticon-europe-global.tcd` is listed by Debian as CC-BY-SA-4.0,
  DGFI-TUM. https://metadata.ftp-master.debian.org/changelogs/main/o/opencpn/unstable_copyright
- CC BY-SA 4.0 can go into GPLv3 (one way only):
  https://creativecommons.org/share-your-work/licensing-considerations/compatible-licenses/

### slackwater / tide-database (openwatersio)
- A world station database from NOAA, TICON-4, LINZ, Kartverket, JMA, JHOD,
  DMI. TCD (tides only), JSON. Code MIT; data CC BY 4.0 unless noted; "a few
  stations are CC BY-NC 4.0", flagged `"commercial_use": false`; some
  metadata ODbL. https://github.com/openwatersio/tide-database

### Others
| Source | What | Licence | Fit for shipping |
|---|---|---|---|
| EOT20 (DGFI-TUM) | Global grid, 1/8°, 17 constituents, ~2 GB | CC BY 4.0 (https://seanoe.org/data/00683/79489) | Yes, if cut down; open ocean only |
| FES2022 (AVISO) | Global grid | Heights for any use; raw files not on mass-distribution platforms without consent; currents non-commercial (https://www.aviso.altimetry.fr/fileadmin/documents/data/License_Aviso.pdf) | Unclear |
| TPXO (Oregon State) | Global grid | Copyrighted, licence not retrieved | No |
| GOT4.10c / GOT5 (NASA) | Global grid | No licence stated (https://earth.gsfc.nasa.gov/geo/data/ocean-tide-models) | Unconfirmed |
| Canada CHS | Stations | No third parties, not for navigation | No |
| UK UKHO | Stations | Licence needed; no constants published (https://developer.admiralty.co.uk/faqs) | No |
| Australia BOM / AHO | Predictions | Constants reserved (https://www.hydro.gov.au/sites/default/files/2026-06/AusTidesManual.pdf) | No |

- **Tidal currents:** open current constants exist almost only for US waters.
- F-Droid marks apps with non-free assets "NonFreeAssets":
  https://f-droid.org/docs/Anti-Features/

### Not confirmed
- Why OpenCPN's TICON file is BY-SA, not CC BY.
- The TICON file includes UK stations (for example Aberdeen). They come via
  TICON-4 (CC BY), with the same GESLA caveat; the UKHO objected to UK data
  in XTide in 2001.
- Whether GESLA's non-commercial sources carry over to TICON constants.
- GOT and TPXO licence texts.
- Whether an app store counts as an AVISO "operational platform".
- NOAA's datums endpoint (not fetched).
- IHO's current position.
