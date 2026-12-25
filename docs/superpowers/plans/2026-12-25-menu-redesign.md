# Menu Redesign Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Simpler menus on every device, and on a wide window a sidebar that holds the menu and every place, so the chart is never covered.

**Architecture:** Four parts, each its own branch from `main` and its own PR, merged in order: (1) the menu splits into action buttons, a Day | Dusk | Night choice and place rows, and the chart loses its Colour button; (2) Settings becomes a list of five pages; (3) a wide layout adds a sidebar with its own navigator, into which pages and sheets open; (4) Marks, Routes and Tracks get quiet rows that open to show their buttons. All Dart, in `app/`, except one engine query (marks newest first) in Part 4.

**Tech Stack:** Flutter (`flutter_map`, Material 3), Rust (`dhruva-engine` store, `app/rust` bridge) for Part 4 only.

**Spec:** `docs/superpowers/specs/2026-12-25-menu-redesign-design.md`, with mocks `docs/superpowers/specs/2026-12-25-menu-redesign-mocks.html` (ids below). Issues: #114, #115, #116, #117.

## Global Constraints

- Every source file starts with `SPDX-License-Identifier: GPL-3.0-or-later`.
- Safety logic stays in Rust; Dart only shows and asks. Never edit `app/lib/src/rust/`; run `flutter_rust_bridge_codegen generate` in `app/` after a bridge change.
- Sizes only from `DhruvaSizes.of(context)`; every new size is a field with a Comfortable and a Compact value. Tap targets ≥ `tapFloor` (48 / 40). MOB stays `mobButton` size everywhere.
- Every widget test that checks size or layout runs in both densities (`DhruvaTheme.of(mode, density: …)`), and as Linux (`debugDefaultTargetPlatformOverride = TargetPlatform.linux`).
- Night: no white anywhere; use theme colours. Filled red is for MOB only.
- Safety strips, the alarm and MOB screens and the SIMULATOR banner never fold or hide. Exactly one MOB button is visible and reachable at any time.
- No toolbar of small icons; nothing floats over the chart on wide except the readout box and the chart's own marks.
- UI text exactly as the spec gives it: "Mark here", "Start track", "Stop track · recording", "New route", "Drop anchor", "Anchor watch on", "Needs a boat GPS (Settings › GPS)", "Day", "Dusk", "Night", "Charts", "Marks", "Routes", "Tracks", "Settings", "GPS", "Display", "Tides", "About", "Saved", "Fold the sidebar". No headings that describe the UI's logic. Never call Dhruva "free".
- Keep existing widget keys when a widget moves; tests find things by key.
- Write the failing test first. While working run only the touched tests (`flutter test -j 1 test/<file>.dart`); before the PR run `flutter analyze`, `dart format --set-exit-if-changed .`, and for Part 4 the Rust gates (`cargo fmt --check`, `cargo clippy --workspace -- -D warnings`, `cargo test -p dhruva-engine`). The full suites run in CI on the PR.
- Each part: branch from up-to-date `main`, one PR into `main` whose body says "Closes #N". Commit messages: short subject with a feature prefix ("Menu: …", "Settings: …", "Sidebar: …", "Lists: …"), why in the body.

## Review Focus

1. **A dialog over the wide layout** (e.g. "Delete route?"): exactly one MOB shows, and it works. The sidebar's MOB hides while its route is covered, as `MapButtons` does today. Test in Task 3.2.
2. **The window crosses the width cut-off with a place open** (Settings › Charts open, then the window narrows): the same place opens as a full page, nothing throws, MOB stays visible; and back again. Test in Task 3.3.
3. **A short, wide screen with the strips beside the chart** (`stripsBeside`): the sidebar folds by itself before the chart would go under `sideChartFloor`; no strip folds. Test in Task 3.2.
4. **A bad value left behind in an auto-saving box** (safety depth deeper than deep, then back): the old value stays saved and a message says so; typing "5" then "0" makes one save of 50 on leave, not two. Test in Task 2.3.
5. **Mark here with no fix, or with the GPS-off strip showing:** the button is disabled with its reason; Undo after a good Mark here deletes exactly that mark. Test in Task 1.3.

---

## Part 1 — Menu split, Day | Dusk | Night, layers icon (#114)

Mocks `c1` (wide, for later), `c2` (narrow).

### Task 1.1: Map buttons without Colour; layers icon only

**Files:**
- Modify: `app/lib/map/map_buttons.dart`, `app/lib/map/group_button.dart`, `app/lib/map/chart_screen.dart`, `app/lib/app.dart`
- Test: `app/test/chart_screen_test.dart`, `app/test/ui_size_screens_test.dart`, and every test that taps `colourModeButton` (`colour_mode_test`, `pack_credit_test`, `group_switch_test`, `anchor_test`, `mob_strip_beside_test`, `chart_sheet_test`)

**Interfaces:**
- Produces: `MapButtons({required bool following, required String groupName, required VoidCallback onGroup, bool groupMarked, required VoidCallback onMenu, required VoidCallback onCentre, required VoidCallback onMob})`; no `mode`, no `onCycleMode`. `MapButtons.widthFor` plans for two buttons in the Compact strip. `GroupButton` always icon-only; tooltip "Charts" (plus today's marked tail). `ChartScreen` loses `onCycleMode`.

- [ ] **Step 1: Tests:** `map_has_no_colour_button` (no `colourModeButton` key, both densities, Linux); `group_button_is_icon_only` (no text "All charts" on the chart, tooltip "Charts", `groupMarked` mark still shown); Compact strip holds exactly `menuButton` and `centreButton`. Tests that used `colourModeButton` switch mode through `api`/the app's mode setter instead (Task 1.2 adds the menu path).
- [ ] **Step 2:** Run those test files; they fail.
- [ ] **Step 3:** Remove the Colour button and `iconOnly` logic from `MapButtons`/`_Plan` (toolbar of 2); make `GroupButton` icon-only; drop `onCycleMode` from `ChartScreen` and `app.dart`.
- [ ] **Step 4:** The test files pass.
- [ ] **Step 5: Commit** "Menu: chart keeps MOB, Charts, Menu and Centre only (#114)".

### Task 1.2: The menu: actions, Day | Dusk | Night, places

**Files:**
- Create: `app/lib/map/main_menu.dart`, `app/lib/widgets/segments.dart` (move `Segments<T>` here from `downloads/download_widgets.dart`, update imports)
- Modify: `app/lib/map/chart_screen.dart` (`_openMenu`), `app/lib/settings/settings_screen.dart` (remove the Colour mode section and the `mode`/`onModeChanged` parameters; update callers)
- Test: Create `app/test/main_menu_test.dart`; modify `app/test/settings_test.dart`, tests that tap 'Start recording' or 'Anchor' in the menu (`tap_size_linux_test`, `anchor_test`, others found by grep)

**Interfaces:**
- Produces:
  - `enum MenuPlace { charts, marks, routes, tracks, settings }`
  - `enum AnchorButton { hidden, needsBoatGps, ready, armed }` and `AnchorButton anchorButtonFor({required bool allowedHere, required bool? boatGps, required bool armed})`: not allowed → hidden; armed → armed; `boatGps != true` → needsBoatGps; else ready.
  - `MainMenu({required ColourModeDto mode, required ValueChanged<ColourModeDto> onSetMode, required bool recording, required VoidCallback onMarkHere, String? markHereBlocked, required VoidCallback onToggleTrack, required VoidCallback onNewRoute, required AnchorButton anchor, required VoidCallback onAnchor, required bool showCharts, required ValueChanged<MenuPlace> onPlace})`. Layout: a 2-column grid of large outlined buttons (icon + label, height `sizes.bigButton`), then a full-width `Segments<ColourModeDto>` (Day, Dusk, Night), then list rows with › (Charts only when `showCharts`; the Tracks row carries a red dot while recording). No headings.
  - Keys: `menuMarkHere`, `menuTrack`, `menuNewRoute`, `menuAnchor`, `colourChoice_day|dusk|night`, `menuPlace_<name>`.
  - Labels: "Mark here"; "Start track" / "Stop track · recording" with a red dot (outlined, not filled); "New route"; anchor: hidden / "Drop anchor" disabled with grey line "Needs a boat GPS (Settings › GPS)" / "Drop anchor" / "Anchor watch on". `markHereBlocked` non-null: Mark here disabled, its text as the grey line.

- [ ] **Step 1: Tests** in `main_menu_test.dart`: `anchor_button_for_table` (all four cases); `colour_choice_sets_mode_in_one_tap` (tap `colourChoice_night` from Day → `onSetMode(night)` once; never passes through Day); `track_button_shows_recording` (recording → text "Stop track · recording", not a filled red button); `anchor_hidden_when_not_allowed`; `anchor_needs_boat_gps_is_disabled_with_reason`; `charts_row_only_when_asked`; `tracks_row_red_dot_while_recording`; `menu_targets_meet_floor` (every button ≥ `tapFloor`, both densities, Linux); `menu_night_has_no_white`. In `settings_test.dart`: Settings has no "Colour mode".
- [ ] **Step 2:** Run; fail.
- [ ] **Step 3:** Build `MainMenu`; `_openMenu` shows it in the existing sheet with `showCharts: false`; places call today's `_openMarks`, `_openRoutes`, `_openTracks`, `_openSettings`; anchor calls `_openAnchor`; Mark here calls Task 1.3's `_markHere`. Remove the old "Anchor", "New route", "Start recording" list items.
- [ ] **Step 4:** Pass; update the grep-found menu tests to the new labels and keys.
- [ ] **Step 5: Commit** "Menu: actions, a Day | Dusk | Night choice and places (#114)".

### Task 1.3: Mark here

**Files:**
- Create: `app/lib/marks/mark_here.dart`
- Modify: `app/lib/map/chart_screen.dart`
- Test: Create `app/test/mark_here_test.dart`

**Interfaces:**
- Produces: `String markHereName(DateTime local)` → `"Mark 25 Dec 14:32"` (day without leading zero, English month abbreviation, 24 h). `String? markHereBlockedReason({required PositionFixDto? fix, required String? gpsOff})` → `"No GPS position"` when `fix == null`; `"GPS position is out of date"` when `gpsOff != null`; else null. `ChartScreen._markHere()`.

- [ ] **Step 1: Tests:** `mark_here_name_formats` (2026-12-25 14:32 → "Mark 25 Dec 14:32"; 2027-01-05 09:07 → "Mark 5 Jan 09:07"); `blocked_reason_table`; widget tests via `DhruvaApp` + `FakeEngineApi`: `mark_here_saves_at_fix` (emit a fix, Menu → Mark here: one `saveWaypoint` at the fix position with that name, sheet closed, message with "Undo" shown); `mark_here_undo_deletes_it` (tap Undo → `deleteWaypoint` with that id only); `mark_here_disabled_without_fix` and `…_when_gps_off` (button disabled, reason shown, no save).
- [ ] **Step 2:** Run; fail.
- [ ] **Step 3:** Implement; `_markHere` closes the sheet, saves, `_reloadMarks()`, then `_say('<name> dropped', duration: Duration(seconds: 8), action: (label: 'Undo', onPressed: …))`. Long press on the chart stays as today.
- [ ] **Step 4:** Pass.
- [ ] **Step 5: Commit** "Menu: Mark here drops a mark at the boat, with Undo (#114)".

### Task 1.4: Group keys say the group; open the PR

**Files:**
- Modify: `app/lib/map/chart_screen.dart` (`_onKey` / `_switchGroup`)
- Test: `app/test/group_switch_test.dart`

- [ ] **Step 1: Test** `group_key_says_group_name`: press `1` with groups [Coast] → message "Group: Coast"; press `0` → "Group: All charts".
- [ ] **Step 2:** Fail. **Step 3:** After a key switch succeeds, `_say('Group: $name')`. **Step 4:** Pass.
- [ ] **Step 5:** Commit "Menu: keys 0–9 say which group is on (#114)". Run the PR gates; push and open the PR "Menu: split actions and places, Day | Dusk | Night (Closes #114)" only when the user asks.

---

## Part 2 — Settings pages (#115)

Mocks `e1`/`e2` (list), `f1`/`f2` (Charts), `g1`/`g2` (Vector charts), `h1`/`h2` (GPS, Display, Tides, About).

### Task 2.1: The Settings list and shared deps

**Files:**
- Create: `app/lib/settings/settings_deps.dart`, `app/lib/settings/settings_summary.dart`
- Modify: `app/lib/settings/settings_screen.dart` (becomes the list)
- Test: Create `app/test/settings_list_test.dart`; add `settingsDeps(...)` helper to `app/test/fakes/`

**Interfaces:**
- Produces: `class SettingsDeps` holding today's `SettingsScreen` fields (api, watch, size, onSizeChanged, bearings, onBearingsChanged, mapCentre, platform, tidePrefs, chartImport, downloads, network, onShowOnChart). `SettingsScreen` keeps its constructor and builds `SettingsDeps` for the pages. Rows keyed `settingsRow_charts|gps|display|tides|about`, each a title and one grey line from:
  - `String chartsSummary({required int folders, required int groups})` → "3 folders · 2 groups" ("1 folder", "No folders").
  - `String gpsSummary({required bool simulating, required bool boatGps})` → "Simulator on" / "Boat GPS" / "Device GPS".
  - `String displaySummary({required UiDensity density, required BearingMode bearings})` → "Compact · True bearings" ("Magnetic bearings", "True and magnetic").
  - `String tidesSummary({required int files, required bool feet})` → "2 tide files · metres" (built-in set counts as a file when on).
  - About: "Version <x>".

- [ ] **Step 1: Tests:** summary tables; `settings_list_has_five_rows` (titles in order Charts, GPS, Display, Tides, About; each opens its page by key `chartSettingsPage`, `gpsSettingsPage`, `displaySettingsPage`, `tideSettingsPage`, `aboutPage`); rows ≥ `tapFloor`, both densities, Linux; night no white.
- [ ] **Step 2:** Fail. **Step 3:** Implement; pages may start as the old sections moved verbatim (Tasks 2.2–2.5 reshape them). **Step 4:** Pass.
- [ ] **Step 5:** Move each existing Settings test to open its page first (helper `openSettingsRow(tester, 'charts')`) or pump the page widget directly; keys unchanged. Commit "Settings: a short list of pages (#115)".

### Task 2.2: Charts page

**Files:**
- Create: `app/lib/settings/chart_settings_page.dart` (the folder, Android import, Get charts and rebuild logic moves here from `settings_screen.dart`)
- Test: `app/test/settings_test.dart`, `app/test/settings_charts_android_test.dart`

**Interfaces:**
- Produces: `ChartSettingsPage({required SettingsDeps deps})`. Order: Get charts row (grey "Download chart packs"); "Folders" heading; one row per folder (name, "N charts"), `⋯` with Remove, Update (when today's Update applies), Import (Android, no access); `+ Add folder` (Linux) / `+ Add charts` (Android); Chart groups ›; Show or hide charts ›; Vector charts › (grey "Safety depth 5 m · Standard"); Chart detail slider; "Rebuild chart list" text button. "Type a path instead" appears inside the add step (the picker's fallback dialog), not on the page.

- [ ] **Step 1: Tests:** `charts_page_order` (by keys, top to bottom); `folder_menu_has_remove_and_update` (a downloaded set shows Update); `type_path_only_in_add_step`; Android: `add_charts_offers_folder_or_files`, no-access notice still shown; Remove still asks.
- [ ] **Step 2:** Fail. **Step 3:** Implement. **Step 4:** Pass. **Step 5:** Commit "Settings: Charts page (#115)".

### Task 2.3: Auto-saving boxes; Vector charts page

**Files:**
- Create: `app/lib/widgets/auto_save_field.dart`, `app/lib/settings/vector_charts_page.dart`
- Modify: `app/lib/settings/vector_settings_section.dart` (depth fields use `AutoSaveField`; Save button, "Not saved" and the explanation line go)
- Test: Create `app/test/auto_save_field_test.dart`; modify `app/test/vector_settings_test.dart`

**Interfaces:**
- Produces: `AutoSaveField({required Key key, required String label, String? unit, required String initial, required String? Function(String text) validate, required Future<void> Function(String text) save, ValueChanged<String>? onLeftInvalid})`. Saves on focus loss or Enter, only if the text changed and `validate` returns null; shows a "Saved" tick for 2 s; a non-null `validate` result shows red with that message and saves nothing; disposing while invalid calls `onLeftInvalid(message)`. Field height ≥ `tapFloor`.
- `VectorChartsPage({required SettingsDeps deps})`: Depths (Shallow, Safety in accent colour, Deep; unit "m"), Display category (`Segments`: Base, Standard, All), three switches with no heading; the S-52 restore notice at the top when present. Order message: "Safety must be between shallow and deep" (and "Shallow must be less than safety", "Deep must be more than safety"). Leaving with a bad value shows "Not saved: <message>".

- [ ] **Step 1: Tests:** `saves_once_on_leave` (type "5", "0", unfocus → one save "50"); `enter_saves`; `invalid_shows_message_and_does_not_save`; `saved_tick_shows_then_goes`; `left_invalid_reports`; vector: `safety_deeper_than_deep_is_refused`, `no_save_button`, `leaving_with_bad_depth_keeps_old_and_says_so`.
- [ ] **Step 2:** Fail. **Step 3:** Implement. **Step 4:** Pass. **Step 5:** Commit "Settings: depths save on their own; Vector charts page (#115)".

### Task 2.4: GPS and Display pages

**Files:**
- Create: `app/lib/settings/gps_settings_page.dart`, `app/lib/settings/display_settings_page.dart`
- Modify: `app/lib/settings/magnetic_section.dart` (Variation only when bearings ≠ True; manual variation uses `AutoSaveField`, its "Set" button goes)
- Test: `app/test/settings_test.dart`, `app/test/magnetic_settings_test.dart`, `app/test/ui_size_screens_test.dart`

**Interfaces:**
- `GpsSettingsPage({required SettingsDeps deps})`: "This device is the boat GPS" switch with today's question, only when `watch.allowedHere`; Simulator switch, grey "A pretend boat at the chart's centre. Off again after a restart."; when on, Speed (kn) and Course (°T) as `AutoSaveField`s. Turning Boat GPS off still asks.
- `DisplaySettingsPage({required SettingsDeps deps})`: Size `Segments` (Auto, Comfortable, Compact) with grey "Auto picks <Compact|Comfortable> here."; Bearings (True, Magnetic, Both); Variation section as above.

- [ ] **Step 1: Tests:** `gps_page_hides_boat_gps_on_android`; `simulator_fields_only_when_on`; `simulator_speed_saves_on_leave`; `variation_hidden_for_true_bearings`; `manual_variation_saves_on_leave`; size choice still persists.
- [ ] **Step 2:** Fail. **Step 3:** Implement. **Step 4:** Pass. **Step 5:** Commit "Settings: GPS and Display pages (#115)".

### Task 2.5: Tides and About pages; open the PR

**Files:**
- Create: `app/lib/settings/about_page.dart`
- Modify: `app/lib/tides/tide_settings_screen.dart`
- Test: `app/test/tide_settings_test.dart`, `app/test/settings_test.dart`

**Interfaces:**
- Tides page title "Tides": "Tide files" (built-in switch, added files with `⋯` Remove, `+ Add tide files` with "Type a path instead" inside the add step, "No tide data" notice kept), "Height" (Metres, Feet), "Time zone" (Device, Station, UTC), "Credits" text button.
- `AboutPage()`: name, "Version <x>", licence line, the "Not for primary navigation" box, and the map data credits (`PackCredits` text for installed packs, or the default OSM/OpenSeaMap line).

- [ ] **Step 1: Tests:** `tides_page_headings_and_order`; `type_path_inside_add_step`; `about_has_version_licence_and_not_for_navigation`.
- [ ] **Step 2:** Fail. **Step 3:** Implement. **Step 4:** Pass.
- [ ] **Step 5:** Commit "Settings: Tides and About pages (#115)". Run gates; PR "Settings: five short pages (Closes #115)" when the user asks.

---

## Part 3 — Laptop sidebar (#116)

Mocks `c1`, `b2`, `j1`–`j4`.

### Task 3.1: Wide or narrow

**Files:**
- Create: `app/lib/layout/wide.dart`
- Modify: `app/lib/theme.dart` (fields)
- Test: Create `app/test/wide_layout_test.dart`

**Interfaces:**
- Produces: `const wideFromWidth = 900.0; const narrowBelowWidth = 860.0;` (logical px; builder may tune, keep the gap). `class WideScope extends StatefulWidget` (wraps the app's pages; keeps `wide` with that hysteresis from `MediaQuery.sizeOf(context).width`) and `bool isWide(BuildContext context)`. New `DhruvaSizes` fields: `sidebarWidth` (Comfortable 360, Compact 300), `sidebarFoldedWidth` (Comfortable 96, Compact 76).

- [ ] **Step 1: Tests:** `wide_at_900_narrow_at_859`; `no_flip_between_860_and_899` (grow to 880 from narrow stays narrow; shrink to 880 from wide stays wide); sizes exist in both densities.
- [ ] **Step 2:** Fail. **Step 3:** Implement. **Step 4:** Pass. **Step 5:** Commit "Sidebar: wide or narrow by window width (#116)".

### Task 3.2: Sidebar shell on the chart screen

**Files:**
- Create: `app/lib/layout/sidebar.dart`
- Modify: `app/lib/map/chart_screen.dart`, `app/lib/map/main_menu.dart` (sidebar form: `showCharts: true`)
- Test: Create `app/test/sidebar_test.dart`

**Interfaces:**
- Produces: `Sidebar({required VoidCallback onMob, required VoidCallback onCentre, required bool following, required Widget menu, required bool folded, required ValueChanged<bool> onFolded, String? credit})` with its own nested `Navigator` (key `sidebarNavigator`), whose first route is `menu`. Top: `MobButton` (full size) and "Centre on boat"; bottom: "Fold the sidebar" and the credit line. Folded: `sidebarFoldedWidth` strip with MOB, Centre, open button (key `sidebarOpen`). The MOB hides (keeping its space) while the chart route is not current, as `MapButtons` does. `class SidebarScope extends InheritedWidget { NavigatorState navigator; }` for Task 3.3.
- Wide `ChartScreen`: `Row(chart, Sidebar)` inside the strips' page; no `MapButtons`. Fold state saved like `foldedListenable` (new `UiPrefs` key `sidebarFolded`). Auto-fold (not saved) when `width - stripColumn - sidebarWidth < sideChartFloor`. Esc (not while a text field has focus): pop the sidebar navigator if it can, else fold.

- [ ] **Step 1: Tests** (Linux, both densities, window 1280×800 via `test_view.dart`): `wide_has_sidebar_and_no_floating_buttons`; `one_mob_with_dialog_open` (open a confirm dialog → exactly one visible `MobButton`, and pressing it raises MOB); `folded_strip_keeps_mob_and_centre`; `fold_state_survives_restart`; `short_wide_screen_folds_sidebar_not_strips` (GPS-off and anchor strips beside, height 500 → sidebar folded, strips shown, chart ≥ `sideChartFloor`); `esc_goes_back_then_folds`; `sidebar_night_no_white`; at 800 wide: today's floating buttons.
- [ ] **Step 2:** Fail. **Step 3:** Implement. **Step 4:** Pass. **Step 5:** Commit "Sidebar: MOB, Centre and the menu beside the chart (#116)".

### Task 3.3: Places open in the sidebar

**Files:**
- Create: `app/lib/layout/places.dart`
- Modify: `app/lib/widgets/dhruva_page.dart`, `app/lib/widgets/dhruva_sheet.dart`, `app/lib/map/chart_screen.dart` (every `Navigator.of(context).push` of a place becomes `openPlace`)
- Test: Create `app/test/places_test.dart`

**Interfaces:**
- Produces: `Future<T?> openPlace<T>(BuildContext context, WidgetBuilder builder)`: inside a `SidebarScope`, push on its navigator; else `MaterialPageRoute` on the root navigator. `DhruvaPage` inside a `SidebarScope` draws a sidebar header (‹, title, `actions`) and its child, with no scaffold chrome. `showDhruvaSheet` inside a `SidebarScope` pushes the builder's content as a sidebar route with a ‹ header (no title) instead of a bottom sheet; `Navigator.of(sheet).pop(value)` returns the value as today. Today's chart sheets (objects at a point, mark, MOB mark, position, tide panel, CM93 offset, GPX import preview, route point) and pushed sub-pages (Download, chart import, group edit, tide credits) therefore open in the sidebar on wide with no change of their own. The tide panel may ask for a wider sidebar while open (builder's call).
- Crossing the cut-off: the sidebar records the top place's builder; on narrowing it re-opens it with `openPlace` on the root navigator, and on widening re-opens the root's top place in the sidebar. Sheets close instead. Form state may reset.

- [ ] **Step 1: Tests:** `settings_opens_in_sidebar_on_wide` (chart still visible, ‹ returns to the menu); `sheet_opens_in_sidebar_and_returns_value` (a `showDhruvaSheet<bool>` popped with true returns true); `objects_at_point_open_in_sidebar`; `narrow_still_pushes_pages`; `crossing_cutoff_keeps_place` (open Settings › Charts wide, resize to 700 → full page `chartSettingsPage` shown, one MOB; resize to 1280 → in sidebar).
- [ ] **Step 2:** Fail. **Step 3:** Implement. **Step 4:** Pass. **Step 5:** Commit "Sidebar: pages and sheets open beside the chart (#116)".

### Task 3.4: Charts place and route editing in the sidebar

**Files:**
- Modify: `app/lib/map/chart_sheet.dart` (extract `ChartsPanel`), `app/lib/map/chart_screen.dart`, `app/lib/routes/route_edit_mode.dart`
- Test: `app/test/chart_sheet_test.dart`, `app/test/routes_test.dart`

**Interfaces:**
- Produces: `ChartsPanel({required EngineApi api, required String? active, required ValueListenable<MapCamera> camera, required TidePrefsController tidePrefs, required ValueChanged<String?> onGroup, VoidCallback? onGetCharts})`. "Charts here" re-reads when the camera has been still for 300 ms. Heading "Charts here" (drop "· top draws over bottom"). `showChartSheet` keeps its behaviour on narrow by hosting `ChartsPanel`.
- `RouteEditBar` gains `onUndoPoint` ("Undo point", removes the last added point; disabled with no points). On wide the bar shows in the sidebar (route name, points with legs, Undo point, Done, Cancel); MOB and Centre stay at the sidebar top; on narrow, today's bar under the chart.

- [ ] **Step 1: Tests:** `charts_place_refreshes_after_pan` (fake camera move → new "Charts here" read after 300 ms, not before); `charts_place_switches_group`; `no_charts_here_offers_get_charts`; `undo_point_removes_last`; `route_edit_bar_in_sidebar_on_wide`.
- [ ] **Step 2:** Fail. **Step 3:** Implement. **Step 4:** Pass. **Step 5:** Commit "Sidebar: Charts and route editing beside the chart (#116)".

### Task 3.5: Anchor radius preview

**Files:**
- Modify: `app/lib/anchor/anchor_sheet.dart`, `app/lib/map/chart_screen.dart`
- Test: `app/test/anchor_test.dart`

**Interfaces:**
- `AnchorSheet` gains `ValueChanged<double?>? onPreviewRadius`: the slider's radius in metres while not armed and open; null on close or arm. `ChartScreen` draws a dashed circle of that radius around the boat (theme accent; Night red) when non-null.

- [ ] **Step 1: Tests:** `preview_follows_slider`; `preview_gone_after_arming` and `…_after_closing`; the failure path: `arming_refused_shows_error_and_keeps_preview_off` (fake refuses arm on a non-Boat GPS source → error notice, no armed circle, no preview left behind).
- [ ] **Step 2:** Fail. **Step 3:** Implement. **Step 4:** Pass. **Step 5:** Commit "Anchor: show the radius on the chart while setting it (#116)".

### Task 3.6: Get charts without tabs; outlines on the main chart

**Files:**
- Modify: `app/lib/downloads/get_charts_screen.dart`, `app/lib/downloads/downloads_list.dart`, `app/lib/map/chart_screen.dart`
- Test: `app/test/get_charts_test.dart`, `app/test/downloads_list_test.dart`

**Interfaces:**
- `GetChartsScreen` drops `GetChartsTab` and its tabs. One list of packs over the view, smallest first; each row: name, format chip, size, and Download / progress + "Downloading" / "Downloaded". A region with several sources opens in place to its sources' choices (replacing the separate Download screen's choice step). "Check for updates" and "Refresh list" go in the page's `⋯`. Offline notice and errors at the top.
- Narrow: today's `PackMap` above the list. Wide (in the sidebar): no `PackMap`; it takes `ValueListenable<LatLngBounds> view` from the chart and a `ValueChanged<List<PackBoxDto>> onOutlines`; `ChartScreen` draws the outlines (dashed not downloaded, solid downloaded, `packOutline` widths) until the place closes. Tapping a row's name fits the chart to it.

- [ ] **Step 1: Tests:** `no_tabs`; `downloading_row_shows_progress`; `refresh_and_updates_in_menu`; `multi_source_region_opens_in_place`; `wide_draws_outlines_and_lists_view` (pan → list follows); `outlines_cleared_on_close`; offline notice kept.
- [ ] **Step 2:** Fail. **Step 3:** Implement. **Step 4:** Pass. **Step 5:** Commit "Get charts: one list, outlines on the chart when wide (#116)".

### Task 3.7: Map data credit; open the PR

**Files:**
- Modify: `app/lib/downloads/pack_credit.dart` (`CreditLine`), `app/lib/map/chart_screen.dart`, `app/lib/layout/sidebar.dart`
- Test: `app/test/pack_credit_test.dart`

**Interfaces:**
- Narrow: `FadingCredit({required String? text, required Stream<void> mapMoved})` shows on first build and whenever `text` changes, fades after 5 s or on the first `mapMoved` event; an (i) `IconButton` (≥ `tapFloor`, key `creditInfo`) stays in the corner and shows it again. Wide: the text sits at the sidebar's bottom and never fades; folded uses the narrow rule. "Not for primary navigation" stays in the text, as today.

- [ ] **Step 1: Tests:** `credit_fades_after_5s`; `credit_fades_on_pan`; `info_brings_credit_back`; `credit_shows_again_when_text_changes`; `wide_credit_in_sidebar_never_fades`.
- [ ] **Step 2:** Fail. **Step 3:** Implement. **Step 4:** Pass.
- [ ] **Step 5:** Commit "Charts: credit fades on phones, sits in the sidebar on laptops (#116)". Before the PR, note in its body that OpenSeaMap's licence terms must be checked before release (spec §9). Run gates; PR "Sidebar on wide windows (Closes #116)" when the user asks.

---

## Part 4 — Quiet rows in Marks, Routes, Tracks (#117)

Mocks `i1` (wide), `i2` (narrow).

### Task 4.1: Marks newest first (engine)

**Files:**
- Modify: `crates/dhruva-engine/src/store.rs` (`list_marks_page` ORDER BY)
- Test: the store's tests in `crates/dhruva-engine/tests/` (the file that covers `list_marks_page`)

- [ ] **Step 1: Test** `marks_page_lists_newest_first`: save A, B, C → page `[C, B, A]`; with a query, matching marks newest first; paging stays stable.
- [ ] **Step 2:** `cargo test -p dhruva-engine marks_page` fails. **Step 3:** Order by `rowid DESC` (keep the query filter). **Step 4:** Pass; fix any Dart test that assumed name order.
- [ ] **Step 5:** Commit "Marks: newest first (#117)".

### Task 4.2: `QuietRow` and the list pattern

**Files:**
- Create: `app/lib/widgets/quiet_row.dart`
- Test: Create `app/test/quiet_row_test.dart`

**Interfaces:**
- Produces: `class QuietAction { const QuietAction({required Key key, required String label, required VoidCallback onPressed}); }` and `QuietRow({required Key key, Widget? leading, required String title, Widget? tag, required String detail, required bool open, required VoidCallback onTap, Widget? body, List<QuietAction> actions = const [], List<QuietAction> more = const []})`. Closed: title, tag, grey detail. Open: `body`, then `actions` (first filled, rest outlined), then a `⋯` menu of `more`; each button ≥ `tapFloor` tall. Tags are outlined text (never filled red).

- [ ] **Step 1: Tests:** `closed_row_shows_no_buttons`; `open_row_shows_actions_and_more`; `first_action_is_filled`; `buttons_meet_floor` (both densities, Linux); `night_no_white`.
- [ ] **Step 2:** Fail. **Step 3:** Implement. **Step 4:** Pass. **Step 5:** Commit "Lists: quiet rows that open to their buttons (#117)".

### Task 4.3: Marks page

**Files:**
- Modify: `app/lib/marks/marks_screen.dart`, `app/lib/map/chart_screen.dart` (`_openMarks` passes `onGoTo`, `onPreview`)
- Test: `app/test/marks_screen_test.dart`

**Interfaces:**
- `MarksScreen` gains `ValueChanged<WaypointDto> onGoTo` (today's `_goTo`) and `ValueChanged<BoundsDto>? onPreview` (wide: move the chart without closing the place). Top: search with count; header `⋯`: "Import GPX", "Export all". Rows `QuietRow` (symbol, name, position). Open: wide → Go to, Rename; narrow → Show on chart, Rename. More: Delete (asks); narrow also Go to. Wide: tapping a row also calls `onPreview`. Rename uses today's `askText` "Rename mark" and `saveWaypoint`.

- [ ] **Step 1: Tests:** `rows_closed_until_tapped`; `wide_tap_previews_and_keeps_list`; `narrow_show_on_chart_closes_page`; `rename_saves_new_name`; `delete_asks`; `import_export_in_header_menu`; `go_to_in_more_on_narrow`.
- [ ] **Step 2:** Fail. **Step 3:** Implement. **Step 4:** Pass. **Step 5:** Commit "Lists: Marks page with quiet rows (#117)".

### Task 4.4: Routes page

**Files:**
- Modify: `app/lib/routes/routes_screen.dart`, `app/lib/map/chart_screen.dart`
- Test: `app/test/routes_test.dart`

**Interfaces:**
- `RoutesScreen` gains `onPreview` (as Marks). Top: "+ New route". The active route sorts first with an outlined "FOLLOWING" tag and is open when the page opens. Open body: legs ("Leg n: …" as today). Actions: Follow / Stop following, Edit. More: Export, Delete. Deleting the active route first asks "Stop following and delete <name>?" and stops following before deleting. Today's top "Stop following" button goes.

- [ ] **Step 1: Tests:** `active_route_first_and_open`; `follow_from_open_row` (4 taps from the chart on narrow: Menu, Routes, row, Follow); `stop_following_from_row`; `delete_active_asks_to_stop_first` (and cancelling leaves it followed); `wide_tap_previews`.
- [ ] **Step 2:** Fail. **Step 3:** Implement. **Step 4:** Pass. **Step 5:** Commit "Lists: Routes page with quiet rows (#117)".

### Task 4.5: Tracks page; open the PR

**Files:**
- Modify: `app/lib/tracks/tracks_screen.dart`, `app/lib/map/chart_screen.dart`
- Test: Create `app/test/tracks_screen_test.dart` (or extend the existing tracks tests)

**Interfaces:**
- `TracksScreen` gains `recording` state and `onToggleTrack` (the menu's start/stop), and `onPreview`. Top: "Start track" / "Stop track · recording" (outlined, red dot). The recording track sorts first with an outlined "RECORDING" tag. Open: Show on chart (narrow) or Hide/Show (wide), Export. More: Delete; deleting the recording track first asks "Stop recording and delete <name>?".

- [ ] **Step 1: Tests:** `start_stop_from_top_button`; `recording_track_first_with_tag`; `delete_recording_asks_to_stop_first`; `wide_tap_previews`.
- [ ] **Step 2:** Fail. **Step 3:** Implement. **Step 4:** Pass.
- [ ] **Step 5:** Commit "Lists: Tracks page with quiet rows (#117)". Run gates (Rust too); PR "Lists: quiet rows for Marks, Routes and Tracks (Closes #117)" when the user asks.
