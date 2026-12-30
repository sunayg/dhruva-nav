<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Simpler chart settings Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Get charts, see what is on the device and set the safety depth from
one short Charts page, as in the approved prototype.

**Architecture:** The engine gains a problem kind for each chart error, a
folder's shown name, and pack titles and boxes in the source list. The app
gets one small file per page; the old combined pages and lists go. Engine
calls for scanning, downloading and saving stay as they are.

**Tech Stack:** Rust 2024, `flutter_rust_bridge` 2.13.0, Flutter, `flutter_map`.

**Spec:** `docs/superpowers/specs/2026-12-30-simpler-chart-settings-design.md`
and the prototype next to it (`…-mocks.html`, plain HTML and JS: its `PG`
object holds each page's layout and words). Read both.

**Changed while building:** Get charts lists what covers the area in view, not
what is under a cross, and the NOAA boxes come from NOAA's catalogue. Where a
task below says otherwise, the spec wins.

## Global Constraints

- Words come from the spec, then the prototype. Button labels are one or two
  words. "Open source", never "free" for the product. Plain short English.
- Sizes only from `DhruvaSizes.of(context)`; new fields get a Comfortable and
  a Compact value. Tap targets at least 40 px, 48 in Comfortable.
- Colours only from the theme or `DhruvaColors`. No white at night.
- Every page is a `DhruvaPage` (MOB and strips stay). No page hides them.
- Dart never reads the words of an engine message to decide something.
- Network only on a tap, as the spec lists.
- Keep each `Key` that still names the same control; new ones are listed.
- Test first. Each page is tested in both sizes, on Linux and Android, in the
  three colour modes, and with text at 200% on 360 × 640 for no overflow.
- Run only the tests of the files you touch, with `flutter test -j 1`.
- Delete code and tests that nothing uses any more; move, don't drop, the
  checks that still apply.

## Review Focus

- A library of thousands of charts, one folder with all of them: the folder
  page stays smooth (lazy list) and search works. (Task 4)
- A download finishes, fails or is cancelled while its page is open, or was
  started elsewhere: the page follows it, never two running buttons. (Task 6)
- A depth typed with a comma, left empty, or out of order: nothing is saved
  silently, and the page says what is in force. (Task 3)
- The scan on opening meets a running import or scan, or the page closes
  before it ends: no error, no lost folder, no setState after dispose. (Task 5)
- A cross near 180° (Fiji, the Aleutians): packs over the date line are found
  and drawn. (Task 6)

## Order

1 and 2 first (engine and data). Then 3 and 4. Then 5 and 6. 7 last. 8 is the
whole-branch review.

---

### Task 1: Engine and bridge

**Files:**
- Create: `crates/dhruva-engine/src/chart_problem.rs`
- Modify: `crates/dhruva-engine/src/{lib,engine,downloads}.rs`,
  `crates/dhruva-download/src/sources.rs`, `app/rust/src/api.rs`,
  `app/lib/engine/engine_api.dart`,
  `app/packages/dhruva_fakes/lib/fake_engine_api.dart`, generated code
- Test: beside each

**Interfaces, produces:**
- `pub enum ChartProblem { PartlyDamaged, Unreadable, Unsupported, Cancelled,
  UpdateIgnored, Missing, NoAccess, Other }` and
  `pub fn chart_problem(message: &str) -> ChartProblem`
- `ChartErrorDto.kind: ChartProblemDto` (same names); Dart
  `ChartProblemDto.partlyDamaged` and so on
- `Engine::chart_folder_name(&self, folder: &Path) -> String`; bridge
  `#[frb(sync)] fn chart_folder_name(folder: String) -> String`; Dart
  `String chartFolderName(String folder)`
- `Pack.title: Option<String>`; `PackDto.name` and the job's name are
  `title` or, without one, `name`

- [ ] **Step 1: Failing tests.** `chart_problem`: build each `ChartError`
  variant and classify its `to_string()`, bare and inside the three wrappers
  ("vector chart could not be loaded: ", "chart could not be opened: ",
  "CM93 cell skipped: "): `Io`, `Corrupt`, `Panicked` → `Unreadable`;
  `UnsupportedProjection`, `Unsupported` → `Unsupported`; `PartlyDamaged(..)`
  → `PartlyDamaged` whatever is inside; `UpdateIgnored` and `Cancelled` →
  theirs. "No access to /x" → `NoAccess`; "Cannot find /x. If it is …" →
  `Missing`; "and 3 more CM93 cells" → `Unreadable`; "could not save chart
  folders: x" and "" → `Other`. Text that only mentions a prefix later on
  ("could not save chart folders: corrupt chart: x") → `Other`. The
  "Cannot find" text becomes a constant beside `NO_ACCESS_PREFIX`.
- [ ] **Step 2:** `chart_folder_name`: own name, a given name, back to its own
  after a blank rename, trailing slash is the same folder, unknown folder is
  its last part.
- [ ] **Step 3:** Downloads: with `title` set, `PackDto.name` and the job name
  are the title, `dest_name` is still from `name`; after the commit
  `chart_folder_name(dest)` is the title (or `name` without one); a name the
  user gave before is kept; a failed save of the name does not fail the
  download.
- [ ] **Step 4:** Implement, run `flutter_rust_bridge_codegen generate` in
  `app/`, add both to `EngineApi`, the real class and `FakeEngineApi`
  (`folderNames` map, set by `renameChartFolder`; default the last part).
  `ChartErrorDto` in tests gets `kind`.
- [ ] **Step 5:** `cargo test -p dhruva-engine -p dhruva-download` and the
  bridge crate's tests for what changed, `cargo clippy --workspace -- -D
  warnings`, `cargo fmt --check`, `flutter analyze`. Commit
  "Chart errors: a kind for each problem" and "Downloads: name the folder
  after the pack".

### Task 2: Boxes and titles for the US packs

**Files:** `data/chart-sources.json`, `tools/chart-sources/README.md`,
`crates/dhruva-download/tests/sources.rs`

- [ ] **Step 1: Failing tests** `every_pack_but_the_world_has_a_box` (only
  `gshhg` packs have none), `noaa_boxes_hold_their_ports` (Boston in
  `state-ma`, `cgd-01`; Miami `state-fl`, `cgd-07`; Galveston `state-tx`,
  `cgd-08`; Chicago `state-il`, `cgd-09`; San Diego `state-ca`, `cgd-11`;
  Seattle `state-wa`, `cgd-13`; Honolulu `state-hi`, `cgd-14`; Guam `cgd-14`;
  Attu 172.9 E and Juneau `state-ak`, `cgd-17`; Boston not in `state-nv`),
  `district_packs_have_titles`, `list_version` 2.
- [ ] **Step 2:** Edit the JSON by script (keep its format), README: how the
  boxes were made and why `name` never changes. Commit.

### Task 3: Depths and Detail pages

**Files:**
- Create: `app/lib/settings/{depths_page,detail_page,s52_settings_store,depth_picture}.dart`
- Delete: `vector_charts_page.dart`, `vector_settings_section.dart`
- Modify: `chart_screen.dart` (`_openVectorCharts` → `DepthsPage`),
  `chart_settings_page.dart` (rows), `settings_summary.dart`
- Test: `depths_page_test.dart`, `detail_page_test.dart` (from
  `vector_settings_test.dart`)

**Interfaces, produces:** `DepthsPage({required SettingsDeps deps})`,
`DetailPage({required SettingsDeps deps})`,
`String depthsLine(S52SettingsDto s)` ("Safety depth 3 m"),
`String detailLine(DisplayCategoryDto c)` ("Least. Buoys and lights are
hidden.", "Standard", "All").
Shared saving (one queue, `saveS52Depths` for depths, `setS52Settings` for
the rest, restore error) moves as it is to `S52SettingsStore`, a
`ChangeNotifier`.

Keys: `depthsPage`, `detailPage`, `depthShallow|Safety|Deep` with `…Minus`,
`…Plus`, `…Field`, `depthError`, `s52RestoreNotice`; `vectorCategory_*`,
`vectorTextSwitch`, `vectorNamesSwitch`, `vectorLightsSwitch`,
`chartDetailSlider` stay.

- [ ] **Step 1: Failing tests:** the restore notice and that saving any depth
  clears it, also unchanged ones; + and − step 0.5 below 10 m and 1 above and
  never below 0; a step or a typed value that breaks the order is not saved,
  `depthError` says why and "Still 3 m."; a comma works; quick taps save one
  after the other and end at the last value; another device's change shows;
  the names and lights switches are off and disabled while Text is off, and
  come back as they were; Least shows its warning; the slider saves −5 to 5.
- [ ] **Step 2:** Implement; the picture reads the engine's S-52 colours if
  the bridge gives them, else a table by colour mode in `DhruvaColors` with
  the values of `crates/dhruva-s52/data/chartsymbols.xml` (LANDA, DEPVS,
  DEPMS, DEPMD, DEPDW, DEPSC). Commit.

### Task 4: Folder page and Problem files

**Files:**
- Create: `app/lib/settings/{chart_set,chart_folder_page,problem_files_page,rename_dialog}.dart`
- Delete: `charts_list_screen.dart`
- Modify: `chart_sheet.dart` (uses `rename_dialog.dart`)
- Test: `chart_folder_page_test.dart`, `problem_files_test.dart`

**Interfaces, produces:**
- `class ChartSet { String path; String name; bool isLibrary; BigInt? bytes;
  LibrarySetDto? library; String? sourceId; String? packId; String from;
  List<ChartInfoDto> charts; int hidden; }` and
  `List<ChartSet> chartSetsOf(EngineApi api, {required List<LibrarySetDto>
  sets, required List<SourceDto> sources})`. `from` is "Official, NOAA",
  "OpenSeaMap" or "Your files". A chart counts in the deepest folder that
  holds it. `String sourceLine(SourceDto s)` gives the same words.
- `ChartFolderPage({required SettingsDeps deps, required String path})`
- `ProblemFilesPage({required SettingsDeps deps})`,
  `List<ChartErrorDto> problemsOf(EngineApi api, {required bool android})`
- `Future<String?> askFolderName(BuildContext, String name)`

- [ ] **Step 1: Failing tests:** switches call `setChartHidden`; a refused
  save shows why and the switch goes back; search from 13 charts; 5,000 charts
  build only what is on screen; Show moves the chart to the box of the set;
  Rename, blank included; Remove asks and tells the two cases apart (deletes
  the copy / only leaves the list); the page closes when its folder goes.
  Problem files: one group per kind in the table's order, the words of the
  spec, no path outside Details, Try again calls `rebuildChartList` once and
  is off meanwhile, an empty list says so.
- [ ] **Step 2:** Implement. Commit.

### Task 5: The Charts page and Add files

**Files:**
- Rewrite: `app/lib/settings/chart_settings_page.dart`
- Create: `app/lib/settings/{add_files_dialog,updates_section}.dart`
- Delete: `chart_folder_row.dart` if unused, `downloads/updates_list.dart`
- Modify: `settings_screen.dart` (its Charts line), `chart_groups_screen.dart`
- Test: `settings_charts_page_test.dart`, `settings_charts_android_test.dart`,
  `updates_section_test.dart`

**Interfaces, consumes:** Tasks 1, 3, 4; `DownloadPage` from Task 6 through
`openDownloadPage(...)`.

- [ ] **Step 1: Failing tests:** the order of the page with and without
  charts; row lines ("1 chart", "5 charts, 1 hidden · Official, NOAA"); one
  scan on opening, none while an import runs, none again on a rebuild of the
  widget; a failed scan is said and the list stays; Reload asks first; old
  no-access folders have Import and Remove; the import line for running,
  finished, stopped and failed; USB line with the folder; Linux Add files:
  Folder, Type path, "Already in the list"; job cards follow the controller.
  Updates: nothing is asked before the tap; one, several and no updates; a
  pack that failed is named; on mobile data Update is off and says "Updates
  wait for Wi-Fi."; unknown network asks first and passes `metered: false`
  only after the yes; leaving the page drops the answer.
- [ ] **Step 2:** Implement, with Groups' words and Create. Commit.

### Task 6: Get charts and the Download page

**Files:**
- Rewrite: `app/lib/downloads/{get_charts_screen,download_screen}.dart`
- Modify: `downloads_controller.dart` (`ChartRegion.areaSqDeg`,
  `regionsAt` smallest area first, `searchRegions`), `downloads_list.dart`
  (`JobCard`: small card for lists), `pack_map.dart`
- Delete: `download_result.dart`
- Test: `get_charts_test.dart`, `download_screen_test.dart`,
  `downloads_list_test.dart`, `downloads_controller_test.dart`

**Interfaces, produces:** `double ChartRegion.areaSqDeg` (a box over 180° is
measured across it; no box is infinity), `const biggerAreaSqDeg = 100.0`,
`List<ChartRegion> searchRegions(List<ChartRegion> all, String query)` (name
holds the query, case ignored; earlier in the name first, then smaller area),
`DownloadPage` (keeps the class name `DownloadScreen`),
`Future<void> openDownloadPage(BuildContext context, {required EngineApi api,
required DownloadsController downloads, required NetworkState network,
required ChartRegion region, …})`.

- [ ] **Step 1: Failing tests:** at Newport the first row is Rhode Island and
  Nevada is not listed; headings "At the cross", "Bigger areas", "Whole
  world"; a pack over 180° found from both sides; search with no result; rows
  have no button and no format; the foot's date and Refresh; offline. Page:
  the size check, Busy, replace, no-room and offline cases of today's tests
  still hold; the page follows its job through every phase, also when it was
  already there or ends elsewhere; Pause/Cancel, Resume/Discard, Show/Remove;
  mobile data Download / Wait; an update never offers mobile data; unreadable
  files and the credit show when done; formats switch under Details and are
  fixed once a job runs; the box says it is rough.
- [ ] **Step 2:** Implement. Commit.

### Task 7: The chart sheet

**Files:** `app/lib/map/chart_sheet.dart`, `chart_screen.dart`,
`crates/dhruva-engine/src/engine.rs` (auto group of the library root),
tests `chart_sheet_test.dart`, `chart_groups_test.dart`, `wide_layout_test.dart`

**Interfaces:** `showChartSheet` pops as today plus `chartSettingsChoice`;
`ChartsPanel` gains `onChartSettings`.

- [ ] **Step 1: Failing tests:** Showing opens the choice, one tap switches
  and returns; number keys on the chart still work; no-charts text and Get
  charts; the only-charts line; the last row opens Chart settings, sheet and
  sidebar; sheet title "On the chart"; the library root's own group is left
  out when equal to all charts and a saved active group of that kind falls
  back to all charts with nothing hidden.
- [ ] **Step 2:** Implement. Commit.

### Task 8: Review and pictures

- [ ] Drive the real app (Linux build, phone and laptop size, both densities,
  Day, Dusk, Night) through the prototype's walk-throughs; compare.
- [ ] Fresh review of the whole branch. Fix Sev 1 and 2; file Sev 3.
- [ ] Full checks once in CI, on the pull request.
