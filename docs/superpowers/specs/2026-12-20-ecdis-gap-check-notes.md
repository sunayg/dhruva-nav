# ECDIS gap check (notes, 2026-12-20)

Not a plan. Dhruva's design lists ECDIS certification as a non-goal
(design §3). This is a record of how far the code is from the IMO ECDIS
performance standard, in case someone later wants to build toward it.

## What this covers, and what it does not

- Checked: the text of IMO resolution MSC.530(106) (adopted 7 Nov 2022):
  https://wwwcdn.imo.org/localresources/en/KnowledgeCentre/IndexofIMOResolutions/MSCResolutions/MSC.530(106).pdf
- Code checked: branch `chart-groups-quilting` (`ea6aed5`), by reading source
  and grepping. Nothing was run. The S-57 and S-52 crates on the
  `vector-chart-drawing` branch are not counted.
- **Not checked:** IEC 61174 test clauses (paid standard, not read), IEC 62288,
  IEC 60945, IEC 62923 (alerts), IEC 61162, and the IHO standards S-52, S-57,
  S-63, S-64, S-98, S-100/S-101. A passing row here does not mean it passes the
  type-approval test.
- Dates: MSC.530(106) applies to ECDIS installed on or after 1 Jan 2029. From
  1 Jan 2026 to 1 Jan 2029 either it or MSC.232(82) may be used (resolution
  text, para 2). The EU test list (Reg. (EU) 2026/1434, item MED/4.30) still
  tests against MSC.232(82) and IEC 61174 Ed.4:2015. IEC 61174 Ed.5 is not yet
  published (Sperry Marine whitepaper forecasts July 2027).
- Type approval covers one hardware and software build together. See the
  research summary; no software-only or open-source approval was found.

Status key: **Met** = in the code and looks equivalent. **Part** = something
exists but the standard asks for more. **No** = not in the code.
**Unknown** = I did not look closely enough to say.

## Checklist (MSC.530(106) annex)

### §4 Provision and updating of chart data
| Clause | Requirement | Status | Note |
|---|---|---|---|
| 4.1 | Official ENDS (ENC) from a hydrographic office, to IHO standards | No | Raster charts only on this branch |
| 4.3 | Chart contents cannot be altered by the user | Unknown | |
| 4.4 | Accept official updates, apply them automatically | No | |
| 4.5 | Manual updates, shown differently from official data | No | |
| 4.6, 4.7 | Keep and show a record of updates | No | |
| 4.8 | Accept data under the IHO data protection scheme (S-63) | No | |

### §5 Display of chart data
| Clause | Requirement | Status | Note |
|---|---|---|---|
| 5.1 | Convert ENC and updates to the system database | No | |
| 5.3 | Standard display with one action | No | S-52 display categories not present |
| 5.4 | Return to the same state after power loss or restart | Part | Anchor watch survives a restart; chart view state not checked |
| 5.5 | Add or remove information from the display | Part | Chart groups and hide-chart exist; no S-52 categories |
| 5.6 | Show chart info for a picked position | No | |
| 5.7 | Change display scale in steps | Unknown | |
| 5.8, 5.9 | Mariner selects safety contour and safety depth | No | |
| 5.10 | Dynamic water level adjustment | No | |
| 5.11–5.13 | No loss of chart data; show data origin; tell ENC apart from other data | No | |

### §6–8 Indications, other data, display mode
| Clause | Requirement | Status | Note |
|---|---|---|---|
| 6.1 | Indicate overscale, larger scale available, not displayed due to scale | No | |
| 7.1–7.4 | Radar and AIS overlays; common reference system | No | AIS and radar are on hold in the design |
| 8.1 | North-up display always available | Met | Charts are north-up Web Mercator tiles |
| 8.2, 8.3 | True motion with reset | Unknown | |
| 8.4 | Change displayed area and own-ship position manually | Unknown | |
| 8.5 | Indicate "no ENC available" for an area | No | |

### §9–10 Colours, symbols, display
| Clause | Requirement | Status | Note |
|---|---|---|---|
| 9.1, 9.2 | IHO colours and symbols (S-52) | No | Day, dusk and night modes exist; not S-52 palettes |
| 9.3 | Own ship in true scale or as a symbol | Unknown | |
| 10.2 | Chart area at least 270 mm × 270 mm for route monitoring | No | Hardware dependent; phone and laptop screens are smaller |
| 10.3 | Colour and resolution recommendations | Unknown | |
| 10.5 | Indication when a non-standard display is used | No | |

### §11 Route planning, monitoring, voyage recording
| Clause | Requirement | Status | Note |
|---|---|---|---|
| 11.3.1 | Plan routes with straight and curved legs | Part | Straight legs only |
| 11.3.2 | Add, delete, move waypoints; edit by numbers and graphically | Part | Route editing exists; I did not check numeric edit |
| 11.3.3 | Alternative routes | No | |
| 11.3.4–11.3.7 | Warn when a planned route is near the safety contour or danger; full route check | No | Needs ENC data |
| 11.3.8 | Set a cross-track limit | No | `xte_nm` is calculated; no limit is set |
| 11.4.1 | Show route and own ship together | Met | |
| 11.4.3 | Alarm when the route will cross the safety contour | No | |
| 11.4.4, 11.4.6 | Warning when passing near areas or dangers | No | |
| 11.4.5 | Alarm when the cross-track limit is exceeded | No | |
| 11.4.10 | Position from a continuous positioning system | Part | One source via `push_fix`; accuracy checked only by the anchor watch |
| 11.4.11 | Warning when position, heading or speed input fails | Part | Only the anchor watch raises `GpsLost` (30 s). Nothing for route following |
| 11.4.12 | Warning on approach to a critical point | No | |
| 11.4.13 | Same geodetic datum for position and chart; warn if different | No | Everything is WGS84; no datum check |
| 11.4.15–11.4.19 | Position entry, manual position adjust, manual bearings, position discrepancy | No | |
| 11.5.1–11.5.5 | Voyage recording: minimum elements, VDR output, full track, no tampering, 12 h record | Part | Tracks are recorded; no tamper protection, no VDR output |

### §12–16 Calculations, tests, backup, interfaces, power
| Clause | Requirement | Status | Note |
|---|---|---|---|
| 12.1, 12.2 | Calculation accuracy independent of the display | Unknown | Calculations are in Rust, so independent of the UI |
| 12.3 | Distance and azimuth; position from distance and azimuth; rhumb line and great circle | Part | Distance, bearing, destination, cross-track exist; rhumb line not checked |
| 13.1 | Onboard self-test, says which module failed | No | |
| 13.2 | Malfunction warning | Part | Chart load errors and restore errors are reported by name |
| 14 | Backup arrangements and safe takeover | No | No backup concept in the design |
| 15.1–15.2 | Connect to position, gyro or heading, speed log | No | On hold (NMEA, IEC 61162) |
| 15.3 | May supply chart data to other equipment | No | |
| 16.1, 16.2 | Run on emergency power; survive a 45 s power break without re-initialising | No | Hardware dependent; software recovery after a break not tested |

### Appendix 5 (alerts and indications)
Needs alert handling in the sense of MSC.302(87): priorities, acknowledgement,
and escalation. Dhruva has none of that except the anchor alarm.

| Alert | Level | Status |
|---|---|---|
| 11.4.3 Pass closer than set distance from safety contour | Alarm | No |
| 11.4.4 Pass closer than set distance from a special-conditions area | Warning, caution or indication | No |
| 11.4.5 Deviation from route | Alarm | No |
| 11.4.6 Pass closer than set distance from a danger | Warning, caution or indication | No |
| 11.4.11 Positioning system failure | Warning | Part (anchor watch only) |
| 11.4.12 Approach to critical point | Warning | No |
| 11.4.13 Different geodetic datum | Warning | No |
| 13.2 Malfunction of ECDIS | Warning or indication | Part |
| 5.8.3, 6.1.x, 7.3, 8.5, 10.5, 11.3.x, 11.4.7–8, 13.1 | Indications | No |

## Biggest gaps, in order

1. Official vector chart data and updates (§4–5): S-57 reading and S-52
   drawing, then S-63 and the update log. Partly started on the
   `vector-chart-drawing` branch.
2. Alert management (Appendix 5, §11.4): a general alert system in the engine,
   not only the anchor watch, with safe-contour, cross-track, and sensor-failure alerts.
3. Sensor inputs (§15): heading, speed log, IEC 61162. On hold until there is
   a boat with NMEA.
4. Backup, self-test and voyage recording (§11.5, §13, §14).
5. Test data: the IHO S-64 datasets, or its S-100 successor S-164 (listed on
   the IHO ENC and ECDIS page with entry into force "TBA").

## Sources
- MSC.530(106): link above.
- EU test list: https://eur-lex.europa.eu/legal-content/EN/TXT/?uri=CELEX%3A32026R1434
- IHO ENC and ECDIS page: https://iho.int/en/enc-ecdis
- Sperry Marine S-100 whitepaper: https://www.sperrymarine.com/media/50rj2dfv/358244-sperry-marine-s-100-whitepaper_300dpi-38.pdf
