# Navigation basics: research notes

Date: 2026-12-21. Research behind `2026-12-21-navigation-basics-design.md`
(man overboard, GPX, magnetic variation).

OpenCPN source was read on GitHub at master commit
`6994b84716637769cdb9b2640cb3fffcefb07a63` (called `SHA` below). Every
fact has a source. "Not confirmed" means the source could not be reached or
only a search summary was seen.

## 1. Man overboard

### 1.1 OpenCPN

- **Triggers.** All are a single press, with no confirmation and no
  press-and-hold:
  - Ctrl+Space and the Pause key (`gui/src/chcanv.cpp`, key handler);
  - the toolbar button "Drop MOB Marker (Ctrl-Space)" and the Tools menu
    item (`gui/src/ocpn_frame.cpp`);
  - an Android action (`android/androidUTIL.cpp`).
  - https://github.com/OpenCPN/OpenCPN/blob/6994b84716637769cdb9b2640cb3fffcefb07a63/gui/src/chcanv.cpp#L3198-L3201
- **`MyFrame::ActivateMOB()`**
  (https://github.com/OpenCPN/OpenCPN/blob/6994b84716637769cdb9b2640cb3fffcefb07a63/gui/src/ocpn_frame.cpp#L3085-L3155):
  - The mark is a waypoint with icon `mob` at the last known position. It
    is labelled "MAN OVERBOARD on <time>", with the time from the
    **system clock**, not the GPS.
  - It never "arrives" (arrival radius −1), and it is saved to the
    database.
  - **With a valid fix and COG/SOG:** OpenCPN builds a "Temporary MOB
    Route". It runs from a point 1 nm ahead on COG to the mark. OpenCPN
    deactivates any active route, activates the MOB route and sends the
    plugin message `OCPN_MAN_OVERBOARD`.
  - **Without a valid fix:** the mark is dropped at the stale last
    position, with no route and **no warning**.
  - There is **no sound or alarm**, and no NMEA output.
- **Clearing.**
  - "Delete" is hidden for `mob` marks on the chart, and "delete all
    waypoints" skips them
    (https://github.com/OpenCPN/OpenCPN/blob/6994b84716637769cdb9b2640cb3fffcefb07a63/model/src/routeman.cpp#L1477).
  - They are removed in the Route & Mark Manager
    (https://opencpn-manuals.github.io/quickstart/manuals/en/waypoints/waypoints.html).
- **Complaints.**
  - A French cruising guide says "nous avons jamais trouvé les alarmes MOB
    d'OpenCPN satisfaisantes" ("we never found OpenCPN's MOB alarms good
    enough") (https://www.plaisance-pratique.com/IMG/pdf/MOB.pdf).
  - Cruisers Forum threads ask how to delete a MOB mark, and one user hits
    MOB "accidentally all the time". Search summaries only, because the
    forum returned 403, e.g.
    https://www.cruisersforum.com/forums/f134/removing-mob-marker-54324.html.
  - There is a request for an automatic alarm
    (https://forum.openmarine.net/printthread.php?tid=399).
  - OpenCPN does not parse NMEA `MOB` sentences
    (https://github.com/OpenCPN/OpenCPN/issues/2816).
- **AIS MOB.** OpenCPN treats MMSIs that start with 97 as SART/MOB
  devices
  (https://github.com/OpenCPN/OpenCPN/blob/6994b84716637769cdb9b2640cb3fffcefb07a63/model/src/ais_decoder.cpp#L376-L380).

### 1.2 Commercial plotters

- **Garmin.**
  - Touch models: "Hold SOS for one second", then "Yes" to navigate
    (https://www8.garmin.com/manuals/webhelp/GUID-413FE004-9D7D-474E-8423-3B787BC4A5BF/EN-US/GUID-41B02630-5A6D-4DCD-9F40-8AA4B6185D13.html).
  - Older models set "a direct course back to the marked location"
    (https://www8.garmin.com/manuals/webhelp/gpsmap800-1000/EN-US/GUID-430B8515-2B77-48CE-95D1-866DD980A422.html).
- **Raymarine Axiom.** Press-and-hold the MOB icon. An alarm repeats
  "every 30 seconds until the alarm is cancelled". A MOB data bar shows
  bearing, range and elapsed time over every app. A valid GNSS fix is
  required
  (https://docs.raymarine.com/81406/en-US/latest/ManOverboardMOB-56EEF769.html).
  - It offers "Position" or "Dead Reckoning" (wind and tide) modes
    (https://docs.raymarine.com/81406/en-US/latest/MOBMode-A44E805B.html).
  - The remote needs a 2 s hold
    (https://docs.raymarine.com/86156/en-US/latest/ManOverboard-EFA8F892.html).
  - a/c/e Series: a 3 s hold to start. "OK" silences the alarm but MOB
    stays active, and a 4 s hold cancels it (search summary of
    https://www.manualslib.com/manual/815985/Raymarine-A65.html?page=102).
- **B&G Zeus.** Hold for 3 s, then the chart zooms on the boat and
  navigates to the MOB "until you select to stop this navigation"
  (https://www.manualsdir.com/manuals/599978/bg-zeus-12-zeus-8.html?page=12).
- **Pattern.**
  - Starting MOB takes a hold of 1–5 s or a two-key chord.
  - Navigation to the mark starts by itself or after one prompt.
  - **Silencing is separate from cancelling.**
- **Navionics app:** no source found.

### 1.3 Seamanship

- US Sailing, "Current Thinking regarding the Rescue of Crew Overboard"
  (https://www.ussailing.org/wp-content/uploads/2025/02/SAS-Current-Thinking-regarding-the-Rescue-of-Crew-Overboard.pdf):
  - A MOB button marks "only where the MOB was when they went over, and
    any search requires accounting for drift".
  - The navigator should "push it and hold it for the required time".
  - One crew member at the plotter calls range and bearing to the helm.
  - Personal AIS shows the person even with drift.
- Recovery manoeuvres:
  - quick-stop (https://www.ussailing.org/news/quick-stop-rescue/);
  - Williamson turn
    (https://en.wikipedia.org/wiki/Man_overboard_rescue_turn, summary).
- **Distress.** A MOB is a Mayday case per the RYA
  (https://www.rya.org.uk/blog/maydays-and-pan-pan, summary). DSC sends
  position only if the VHF has GPS
  (https://navcen.uscg.gov/dsc-distress, summary). A plotter cannot send
  distress itself.

### 1.4 Standards (for later, boat data is on hold)

- **NMEA 0183 `MOB` sentence** (IEC 61162-1:2016). Its existence is
  confirmed, e.g. the sentence table in
  https://raw.githubusercontent.com/adrianmo/go-nmea/master/README.md and
  the example in OpenCPN issue #2816. The version that added it and its
  official field list are not confirmed.
- **NMEA 2000 PGN 127233 "Man Overboard Notification".** Fields include
  MOB emitter id, status, activation time, position, COG/SOG and the MMSI
  of the vessel of origin
  (https://canboat.github.io/ts-pgns/interfaces/PGN_127233Fields.html).
- **AIS MOB devices** use the prefix 972. They transmit their own,
  drifting position
  (https://www.itu.int/dms_pubrec/itu-r/rec/m/R-REC-M.585-10-202604-I!!PDF-E.pdf).

## 2. GPX

### 2.1 GPX 1.1 schema

Source: https://www.topografix.com/GPX/1/1/gpx.xsd

- **Root.** `<gpx version="1.1" creator="…">`, namespace
  `http://www.topografix.com/GPX/1/1`. Children in order: `metadata?`,
  `wpt*`, `rte*`, `trk*`, `extensions?`.
- **`wptType`** is used for `wpt`, `rtept` and `trkpt`.
  - `lat` and `lon` are required.
  - Children in order: ele, time, magvar, geoidheight, name, cmt, desc,
    src, link*, sym, type, fix, sat, hdop, vdop, pdop, ageofdgpsdata,
    dgpsid, extensions.
- **Ranges.** Latitude −90…90. Longitude −180 ≤ lon **< 180**. magvar
  0 ≤ x < 360.
- **Time.** `xsd:dateTime`, in UTC. It is **optional** everywhere.
- **`extensions`.** Holds only elements from other namespaces
  (`##other`, lax).
- **Status.** Topografix calls GPX "an open standard", and its page text
  is public domain (https://www.topografix.com/gpx.asp). No formal
  licence for the XSD was found.
- **GPX 1.0** (https://www.topografix.com/GPX/1/0/gpx.xsd):
  - It has flat root fields instead of `metadata`, and `url`/`urlname`
    instead of `link`.
  - `course` and `speed` exist only in `trkpt`.
  - It has no `<extensions>` element: foreign elements sit directly in
    `wpt`, `rte`, `trk` and the root.

### 2.2 OpenCPN GPX

Source:
https://github.com/OpenCPN/OpenCPN/blob/6994b84716637769cdb9b2640cb3fffcefb07a63/model/src/nav_object_database.cpp

- **Writing.** OpenCPN writes `creator="OpenCPN"`, with
  `xmlns:opencpn="http://www.opencpn.org"` and Garmin
  `xmlns:gpxx="http://www.garmin.com/xmlschemas/GpxExtensions/v3"`.
- **Reading.** OpenCPN matches extensions by the literal prefixed name
  (`"opencpn:guid"`), not by namespace URI. Writers must use the
  `opencpn:` prefix.
- **Waypoint and route point extensions:**
  - `opencpn:guid`, `opencpn:viz`, `opencpn:viz_name`, `opencpn:shared`;
  - `opencpn:arrival_radius` (nm by convention);
  - `opencpn:waypoint_range_rings`, `opencpn:scale_min_max`;
  - `opencpn:tidestation` (that spelling);
  - `opencpn:rte_properties` with `planned_speed` and `etd` (no Z,
    read as UTC).
- **Route extensions:**
  - `opencpn:guid`, `viz`, `sharedWPviz`, `start`, `end`;
  - `planned_speed`, `planned_departure`, `time_display`;
  - `opencpn:style` (`width` and `style`, where `style` is a wxPenStyle
    integer);
  - colour in `gpxx:RouteExtension/gpxx:DisplayColor`.
- **Track extensions.** `guid`, `viz`, `start`, `end` and `style`, with
  colour in `gpxx:TrackExtension/gpxx:DisplayColor`. For a track point
  only `time` is read.
- **Default `sym`.** "circle" for a mark and "square" for a route point.
  The built-in icon keys include anchor, anchorage, circle, diamond, mob,
  square, triangle, xmred and others
  (https://github.com/OpenCPN/OpenCPN/blob/6994b84716637769cdb9b2640cb3fffcefb07a63/gui/src/waypointman_gui.cpp).
- **Duplicates on import.**
  - A known GUID at the same position (within 1e-6°) is skipped as a
    duplicate.
  - A known GUID at another position gets a new GUID, and the name gets
    "-Dup-YYYY-MM-DD" if the names are equal.
  - A route with a known GUID gets a new GUID.
- **Layers.** A GPX file can be loaded as a temporary or persistent
  read-only layer that can be shown or hidden
  (https://github.com/OpenCPN/OpenCPN/blob/6994b84716637769cdb9b2640cb3fffcefb07a63/gui/src/routemanagerdialog.cpp).

### 2.3 Other extensions

- **Garmin GpxExtensions v3**
  (https://www8.garmin.com/xmlschemas/GpxExtensionsv3.xsd):
  - `DisplayColor` takes 17 named colours. OpenCPN reads and writes it.
  - `RoutePointExtension/rpt` holds the auto-routed shape points.
  - `WaypointExtension` has Proximity, Depth and Temperature.
- **Garmin TrackPointExtension v2**
  (https://www8.garmin.com/xmlschemas/TrackPointExtensionv2.xsd):
  speed (m/s), course (° true), depth and water temperature. This is the
  usual GPX 1.1 home for SOG and COG.
- **Garmin symbol names** (GPSBabel table,
  https://github.com/GPSBabel/gpsbabel/blob/master/garmin_icon_tables.h):
  "Anchor", "Man Overboard", "Marina", "Waypoint", "Flag, Red",
  "Shipwreck", "Danger Area" and others.
- **Navionics, Orca, iNavX and qtVlm** all import and export GPX. Which
  extensions they write is not confirmed. Orca had a 300-point limit per
  imported route
  (https://help.getorca.com/en/articles/9065249-how-do-i-import-or-export-gpx-files-in-orca).

### 2.4 Safety and libraries

- **OWASP: "Disable DTDs whenever possible"**
  (https://cheatsheetseries.owasp.org/cheatsheets/XML_External_Entity_Prevention_Cheat_Sheet.html).
  GPX never needs a DTD.
- **`gpx` crate (georust).** Version 0.10.0, MIT
  (https://crates.io/crates/gpx).
  - **It drops all extensions**: `src/parser/extensions.rs` says "TODO:
    extensions are not implemented". Checked 2026-12-21.
  - It fails a whole file on one point at `lon="180"`.
  - It does not stream.
- **`quick-xml`.** MIT, v0.43.0 (2026-12-20, checked on crates.io 2026-12-21)
  (https://github.com/tafia/quick-xml).
  - It is a streaming pull reader and writer.
  - DOCTYPE comes through as a raw event and is not processed, and only
    the 5 predefined entities and numeric character references (`&#65;`) are
    resolved. Neither can expand into more text than it replaces.

## 3. Magnetic variation

### 3.1 WMM2025

- **Release.** Released 17 Dec 2024 by NOAA NCEI and BGS
  (https://www.ncei.noaa.gov/news/world-magnetic-model-2025-released).
  "The current model expires on December 31, 2029"
  (https://www.ncei.noaa.gov/products/world-magnetic-model, checked
  2026-12-21).
- **Licence.** "The WMM source code is in the public domain and not
  licensed or under copyright" (same page, checked 2026-12-21). BGS's
  own terms are not confirmed, so take the files from NOAA.
- **Coefficient file.** `WMM.COF` comes in
  https://www.ncei.noaa.gov/sites/default/files/2024-12/WMM2025COF.zip.
  - It has a header line `2025.0 WMM-2025 11/13/2024` and 90 rows
    `n m g h gdot hdot` for degrees 1–12, then two lines of 9s.
  - Main field is in nT; secular variation is in nT/yr.
  - The format is documented at
    https://ngdc.noaa.gov/geomag/WMM/wmmformat.shtml.
- **Accuracy.** Declination error is σD = √(0.26² + (5417/H)²)°, about
  0.4° as a global average. The military limit is 1° RMS
  (https://library.oarcloud.noaa.gov/noaa_documents.lib/NESDIS/NCEI/WWM_Report_2025.pdf,
  §3.4). Local crustal anomalies can exceed 10°.
- **Blackout zone.** H < 2000 nT, where "compasses cannot be trusted".
  Caution zone: 2000 ≤ H < 6000 nT (report §1.8).
- **WMMHR2025.** Degree 133, about 300 km resolution, and barely better
  globally (0.39° against 0.41°). Not worth it for a plotter now.
- **Test values.** 12 rows (2025.0 and 2027.5, at 80°N, the equator and
  80°S) with D and its rate
  (https://www.ncei.noaa.gov/sites/default/files/2025-02/WMM2025_TEST_VALUES.txt).
  The README inside the zip lists old 2020 values; don't use them.

### 3.2 Expiry

- **NOAA's C library** warns "TIME EXTENDS BEYOND INTENDED USAGE RANGE"
  and asks the user whether to go on (`GeomagnetismLibrary.c`, copy in
  https://github.com/OpenCPN/OpenCPN/blob/master/plugins/wmm_pi/src/GeomagnetismLibrary.c).
- **`world_magnetic_model` crate** returns an error after expiry.
- **OpenCPN wmm_pi** goes on extrapolating with no check. Users drop in
  a new `WMM.COF`.
- **The next model** comes every 5 years. No date is announced for
  WMM2030; about Dec 2029 is inferred.
- **Out-of-cycle release.** WMM2015v2 came out early in 2019
  (https://www.ngdc.noaa.gov/geomag/WMM/data/WMM2015/WMM2015v2_TechnicalNote.pdf).
- **Current outlook.** The Dec 2026 status report expects WMM2025 to stay
  within spec to 2030
  (https://www.ncei.noaa.gov/sites/default/files/2026-12/WMM_SoGF_2026_Final.pdf).

### 3.3 OpenCPN

Sources: `plugins/wmm_pi/src/wmm_pi.cpp`, `model/src/comm_decoder.cpp`,
`model/src/comm_bridge.cpp`, `model/src/navutil_base.cpp` and
`gui/src/options.cpp` in https://github.com/OpenCPN/OpenCPN.

- **wmm_pi.** It ships WMM2025 (`plugins/wmm_pi/data/WMM.COF`, header
  checked 2026-12-21).
  - It sends the JSON messages `WMM_VARIATION_BOAT` and
    `WMM_VARIATION_CURSOR`.
  - It feeds core a synthetic `$WMHVD` sentence, which competes with
    RMC/HDG variation.
- **Priority** (manual,
  https://opencpn.org/wiki/dokuwiki/doku.php?id=opencpn%3Amanual_basic%3Aset_options%3Adisplay):
  HDG variation, then RMC, then the WMM plugin, then a user-set
  variation (default 0).
- **Settings.**
  - "Show magnetic bearings and headings" (`g_bShowMag`) can show true
    and magnetic side by side, with "(M)".
  - The user-set variation (`g_UserVar`) is disabled while wmm_pi runs.
  - `g_bMagneticAPB` controls autopilot output.
- **Deviation.** "OpenCPN knows nothing about deviation!" (manual).

### 3.4 Rust crates (crates.io, 2026-12-21)

| Crate | Version | Licence | Model | Notes |
|---|---|---|---|---|
| `world_magnetic_model` | 1.2025.0 (2026-09) | MIT OR Apache-2.0 | WMM2020 + WMM2025 compiled in | `no_std`. Blackout and caution zones, σD. Errors after expiry. No runtime `.COF`. https://github.com/budzejko/world_magnetic_model |
| `wmm` | 0.2.3 (2022) | MIT OR Apache-2.0 | WMM2020 only | Expired, repo gone |
| `geomag-wmm` | 0.1.0 (2024) | MIT | WMM2020 era | |

### 3.5 Variation on charts

- **Paper charts** print the variation, its year and the annual change on
  the compass rose
  (https://oceanservice.noaa.gov/education/tutorial_nautical_charts/nautical_charts02_information_2a.html).
- **S-57 `MAGVAR`** (object 81) carries three attributes:
  - `VALMAG`: degrees, negative means west;
  - `VALACM`: annual change in minutes, negative means west;
  - `RYRMGV`: reference year.
  - Sources: https://docs.teledynecaris.com/s-57/object/magvar.htm and
    https://docs.teledynecaris.com/s-57/attribut/valacm.htm.
