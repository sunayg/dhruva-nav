# New wording and the emergency pages of the guide

Sunay picked "wording" (tick box W) and item 9 of the review of 2026-12-30.
"Wording" is the review's table plus the table in issue #289, all lines.
Nothing outside those lines is reworded. "Stop alarm" and "Not for primary
navigation" stay.

**Order.** The edits come last, once the other review fixes are in `main`.
Where a fix has already given a line other words, those words stay and are
reported. Find each old text again with `grep`; the places below are from
`main` 70cea3d, dhruva-weather ac3db24 and dhruva-routing 33f3811.

**How.** Change the test that names the text first, see it fail, then change
the text. Both sizes, and Day, Dusk and Night where a line got longer. Never
edit generated files by hand.

## 1. Safety text (its own commit)

| Old | New | Where | Tests |
|---|---|---|---|
| GPS LOST — numbers are from the last fix | GPS LOST. Old position. | `mob/mob_text.dart` `mobGpsLostText` | mob_screen, mob_alarm_block |
| The same line, above "No position yet." | NO GPS. No position yet. (one message, not two) | `mob_text.dart` `mobUrgentNotices`, `mobNoPositionReason` | mob_text, mob_screen, mob_alarm_block, mob_emergency_screen |
| No device GPS, location permission unknown | NO GPS, with "Can't get location" under it | `gps/gps_off.dart`, `unavailable` only. The old strip is gone; this kind now says "GPS is off", which #289 says is wrong for it | gps_off, gps_start |
| Turn the anchor watch off (button) | Turn off | `anchor/anchor_sheet.dart`; item 10 may have done it. The question "Turn the anchor watch off?" stays | anchor |
| Drop anchor here | Drop anchor | same | anchor |
| Needs a boat GPS (Settings › GPS) | Needs a fixed boat GPS. Set in Settings, GPS. | `map/main_menu.dart` | main_menu |
| MOB 1 14:29Z | MOB 1 14:29, in **local** time | `engine.rs` `clear_mob` | mob.rs, place_by_hand |
| No internet. This is the saved list. … | No internet. Your charts and alarms still work. | `downloads/get_charts_screen.dart` `offlineLine` | get_charts |
| Not enough space. Free up … Unpacking needs … | Not enough space. Free up 200 MB first. | `downloads/download_screen.dart` | download_screen |
| Skipped; every other chart loads. | Skipped. Your other charts still work. | same | download_job_page |

- **MOB time.** The name is made in the engine from UTC. Taking off the "Z"
  alone would show a wrong time, so the time must become local: the app
  passes its offset to `clear_mob`. Test a zone that is not whole hours
  (India, +5:30) and one that moves the date. Names already saved stay.
- "GPS LOST. Old position." shows only when there is an old position. With
  a "Last known position" on screen it is still that line. Test both.

## 2. The rest of the app

| Old | New | Where |
|---|---|---|
| No fixes yet / A fix every 1.0 s | No position yet / A position every 1.0 s | `settings/gps_settings_page.dart` |
| Routing proposes: New route "…", 3 legs, 1.5 nm · Show | New route from Routing: 3 legs, 1.5 nm | `plugins/drafts_strip.dart`, `drafts.rs` `summarise` (also marks and tracks). The name stays in the sheet |
| Approve / Dismiss | Save / Discard | `plugins/draft_sheet.dart` |
| Nobody vouches for this file | Not signed. Maker unknown. | `plugins/install_screen.dart`. The title also covers an update signed by someone else: that one is signed, so there it says only "Maker unknown." |
| Turned off. Turn on again? | Off after a fault. Turn on? | `plugins/plugin_widgets.dart`, only with no reason. "Turned off: crashed 3 times." already gives one and stays |
| Fold the sidebar | Hide | `layout/sidebar.dart`, label and tooltip |
| Load WMM file | Update | `settings/magnetic_section.dart`; "…, valid to …" is already above it, keep it beside the button |
| Automatic (WMM) | Automatic | same |
| engine error: … | Something went wrong. Try again. The kind goes under Details | `anchor_watch.dart`, `mob_watch.dart`, `chart_import_controller.dart`, `dhruva_page.dart`. Some callers put it after "Could not …: "; read each whole sentence. Use the Details of items 6 and 7 if they add one |
| Storage: 1 MiB of 64 MiB | 1 of 64 MB | `plugins/plugin_settings_page.dart`; also memory there and both limits in `install_screen.dart`, so there is one unit. Convert, don't only rename: 64 MiB is 67 MB |
| Following boat | Centred on boat | `layout/sidebar.dart` `centreLook`; `integration_test/e2e/helpers.dart` |
| Move the chart to choose the area | Move the chart to set the area | `plugins/panel_widgets.dart` |
| Remove, Delete, Discard, Dismiss | Delete: own things. Remove: charts and plugins. Discard: unsaved work. Dismiss: close a message | Changes only: Discard to Remove for a chart download (#289) and a stopped chart import. The others already fit |

## 3. Get charts (#289)

All in `downloads/get_charts_screen.dart` unless named.

| Old | New |
|---|---|
| In this area, with coordinates | This area (no coordinates) |
| No official charts to download for this area. | No official charts to download. |
| Bigger areas / Whole world | Bigger areas, one list |
| World coastline, all levels | World coastline (`data/chart-sources.json`) |
| SOEST, University of Hawaii · for planning only | Planning only in the list; the maker's name on the pack's page (`downloads_controller.dart` `sourceLine`, three callers) |
| List from 25 Dec 2026 | Updated 25 Dec 2026 |
| Needs a newer Dhruva (Open Waters Seamap) | Not shown |
| No charts to download for this area. Move the … | No charts to download here. Move the map or add your own files. ("chart" on a laptop, as now) |
| Nothing named "…". Try a sea, a coast or a state. | Nothing found. Try a sea, coast or state. (item 8 may change this) |
| NOAA electronic navigational charts | NOAA, official |
| OpenSeaMap raster charts (KAP) | OpenSeaMap |
| The list is up to date now. / No newer list. | List updated. / Already up to date. |
| Checking the size with the server… | Checking size… (`download_screen.dart`, and the next six) |
| Size checked with the server just now. | Gone |
| You're on mobile data. This uses … | 396 MB on mobile data. Wait for Wi-Fi? |
| Tap Resume when you are back online. … | Tap Resume when online. |
| 12 charts leave the chart, and 1.1 GB is freed. … | Frees 1.1 GB. You can download it again. |
| A newer file is on the server. … | Update available in Charts. |
| It is unpacked after the download. | Gone |
| Download damaged: … | Download damaged. Try again. (`downloads.rs`) |
| Could not move the charts into place: … | Could not save the charts. Try again. (`downloads.rs`) |

- The technical reason of a failed download goes under Details, so the engine
  sends it apart from the sentence.
- `chart-sources.json` is read by apps already out there from `main`. The two
  headings are therefore made in the app, and only the pack's name changes in
  the file, with a new `list_version`.

## 4. dhruva-weather

| Old | New | Where |
|---|---|---|
| Good first choice. American, 16 days. Detail 15 nm | Good first choice. 16 days, 15 nm detail | `crates/sources/catalogue.toml` (only this model; the others are not in the table) |
| Around route | Along route | `panel.rs` `AROUND_ROUTE`, `AREA_ROUTE`; user guide |
| Not shown: air temp, humidity, CAPE | Not shown: air temperature, humidity, storm energy | `panel.rs` `plain_name`; user guide |

## 5. dhruva-routing

All in `crates/plugin/src/text.rs`, and `docs/ui-strings.md` made again.

| Old | New |
|---|---|
| In drafts | Waiting for your yes (item 24 may remove it) |
| Isochrones | Search lines (item 20 may fold it into one switch) |
| Marks and gates | Stops |
| Too big: larger step or area | Trip too long. Try a shorter one. |
| Missed a via mark | Could not pass one of your stops |
| Bad request / grids differ / times and grids differ / grid invalid | Could not find a route. Try again. The reason goes under Details |
| No wind forecast here. Get one from a weather plugin, … | No wind forecast here. Get one from a weather plugin. |
| Clear of land and shallow water. On the charts on this device. … | Clear of land and shallow water on your charts. Not for primary navigation. |

"Bad area" is not in routing. It is in dhruva-weather (`download.rs`
`refusal_phrase`), where "Could not find a route" would be wrong. It stays,
and Sunay is told.

## 6. The guide (item 9)

Written from the app as it is then, not from this list.

- `docs/user/mob.md`: one tap on **Place mark** with a 10 s Undo, no confirm;
  the arrow's "Your course" / "North"; no arrow within 10 m; the names of the
  alarm lines; saved names in local time.
- `docs/user/anchor-watch.md`: **Drop anchor**, **Turn off**, and after
  **Stop alarm** the buttons **Same spot**, **New spot** (off without GPS)
  and **Leave off**; the alarm's drawing, distance and limit.
- `docs/user/troubleshooting.md`: "Re-arm".
- Pages that name a changed text: `display.md` (Fold the sidebar, WMM),
  `first-start.md` (Following boat), `charts.md` (In this area, Whole world).

## 7. Done when

- `grep` finds none of the old texts outside `docs/superpowers/`.
- Tests and CI pass in the three repos; weather and routing work with and
  without each other.
- Every shortened warning is read against the old one: no fact a sailor needs
  is lost.
- #289 is closed by the PR.

## Different from the table (list these in the PR, for Sunay)

1. No wind forecast: "Get one from a weather plugin.", not "in Weather". No
   plugin relies on another by name. The coordinator's call, 2026-12-30, not
   Sunay's.
2. MOB names change to local time, not only lose the "Z".
3. "Maker unknown." alone for an update signed by someone else.
4. "Bad area" in dhruva-weather stays.

## Done by other threads, leave alone

"Fix charts list, search and settings" (2026-12-30) changes these, wording
included:

- Failure texts in `dhruva-engine/src/downloads.rs` and
  `dhruva-download/src/http.rs`, and a failure's Details on the Download page.
- "Nothing named …" on Get charts: "Nothing found. Try a town, a sea or a
  country.", because search finds places too.
- The title "Charts" of the sheet and sidebar page, and the box by the pointer.
- `magnetic_section.dart`: the buttons become `Segments`. "Automatic (WMM)" and
  "Load WMM file" are still ours.

"Fix routing results and saving" (dhruva-nav PR 324, dhruva-routing PR 9):

- One press on a route's save button saves at once, with Undo. The engine
  allows that only when the label is "Save" or starts with "Save ", so
  routing's save buttons keep that first word.
- "Arrive" becomes "Arrive about" / "arrives about", with the list heading,
  and saved route names are new. Leave these alone.
- Start the edits only after both PRs are in `main`, then check whether
  "In drafts" is still shown anywhere.

"Improve routes, tracks and message bars" (dhruva-nav PR 325): the rename
fields' button is "Save", not "OK", and chart messages say "Zoom" and "Switch
on". PR 324 also changes route names and messages. Keep the text of both.

"Fix anchor and man overboard faults" (PR 319, and a second PR for items 5, 6,
10, 17, 18 and 31):

- Theirs: the Anchor page buttons "Drop anchor" and "Turn off", "NO ALARM
  SOUND. Stay on watch.", and the short computer line in the MOB strip. The
  guide still has to name the new buttons.
- Ours: the GPS LOST and "No position yet" lines in `mob_text.dart`. PR 319
  also shows them in the red strip, so check the new words fit there.
