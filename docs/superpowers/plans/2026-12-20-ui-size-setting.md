# UI Size Setting Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add a Size setting (Auto / Comfortable / Compact). Compact makes controls smaller, turns the map buttons into a slim toolbar and lets the instrument strip fold, so the chart gets more room on laptops.

**Architecture:** A `UiSize` choice, kept in a file like the colour mode, is resolved by platform into a `UiDensity`. `DhruvaTheme.of` puts a `DhruvaSizes` theme extension with the right set of sizes into the theme. Widgets read sizes from `DhruvaSizes.of(context)` in place of hard-coded numbers. `DhruvaApp` owns the size choice and the instrument-strip fold state, like it owns the colour mode.

**Tech Stack:** Flutter (Material 3 via `material_ui`), `flutter_test`. Rust engine untouched.

**Spec:** `docs/superpowers/specs/2026-12-20-ui-size-setting-design.md`

## Global Constraints

- Comfortable must look exactly as the app does today: every Comfortable value equals today's hard-coded number.
- Auto resolves to Compact on Linux desktop and Comfortable on Android.
- The anchor-watch strip, GPS-off banner, restore-error and monitor-lost strips, alarm screen and SIMULATOR banner never fold, in any size. Their text keeps the same weight.
- Instrument numerals: 44 px in Comfortable, 40 px in Compact, never below 40 (`numeralSize` rule stays).
- The smallest tap target in Compact is 40 px.
- Night stays red on black, with no white: new widgets take colours from the theme only.
- Existing widget keys (`menuButton`, `colourModeButton`, `centreButton`, `backButton`, `sogValue`, `cogValue`, …) and tooltips keep working in both sizes.
- Every new file starts with `// SPDX-License-Identifier: GPL-3.0-or-later`.
- CI runs `flutter analyze` and `flutter test -j 1` in `app/`; both must pass after each task. Run `dart format` before each commit.

## Review Focus

1. **A touchscreen Linux laptop on Auto** gets Compact. Every Compact control must still be at least 40×40 px (Task 3, `compact_targets_are_at_least_40`).
2. **A corrupt or unknown `ui_size` file** must open as Auto, not crash (Task 1, `ui_size_file_round_trip`).
3. **The strip folded while following a route** must show the "Following route" hint so the user knows numbers are hidden (Task 6, `folded_strip_shows_following_hint`).
4. **The strip folded, then the size switched to Comfortable** must show the full strip (Task 6, `comfortable_ignores_fold`).
5. **Compact in Night mode** must use no white in the new toolbar and the folded bar (Task 5, `compact_toolbar_night_has_no_white`; Task 6 reuses the check).

---

### Task 1: Size choice, resolution and storage

**Files:**
- Create: `app/lib/settings/ui_prefs.dart`
- Test: `app/test/ui_prefs_test.dart`

**Interfaces:**
- Produces:
  - `enum UiSize { auto, comfortable, compact }`: the user's choice.
  - `enum UiDensity { comfortable, compact }`: what is drawn.
  - `UiDensity resolveUiSize(UiSize choice, TargetPlatform platform)`: Auto gives `compact` for `linux`, `windows` and `macOS`, and `comfortable` otherwise.
  - `abstract class UiPrefsStore { Future<void> saveSize(UiSize s); Future<void> saveInstrumentsFolded(bool folded); }`
  - `class FileUiPrefsStore implements UiPrefsStore` with `FileUiPrefsStore(Directory dataDir)`. It writes the files `ui_size` (the enum name) and `instruments_folded` (`true` or `false`) in `dataDir`, through a `.tmp` file and a rename, as `FileColourModeStore.save` does.
  - `static Future<({UiSize size, bool instrumentsFolded})> load(Directory dataDir)`: a missing, unreadable or unknown value gives `UiSize.auto` and `false`, and never throws.

- [ ] **Step 1: Write the failing tests** in `app/test/ui_prefs_test.dart`:
  - `auto_resolves_by_platform`: `resolveUiSize(UiSize.auto, TargetPlatform.linux) == UiDensity.compact`, `resolveUiSize(UiSize.auto, TargetPlatform.android) == UiDensity.comfortable`, and `comfortable`/`compact` resolve to themselves on both platforms.
  - `ui_size_file_round_trip`: on an empty temp dir, `load` gives `(size: UiSize.auto, instrumentsFolded: false)`. After `saveSize(UiSize.compact)` and `saveInstrumentsFolded(true)`, `load` gives `compact` and `true`. Writing `purple` into `ui_size` and `maybe` into `instruments_folded` gives `auto` and `false`.
- [ ] **Step 2: Run** `cd app && flutter test test/ui_prefs_test.dart`. Expected: FAIL, `ui_prefs.dart` not found.
- [ ] **Step 3: Implement `app/lib/settings/ui_prefs.dart`** with the interfaces above. Use one private atomic-write helper for both files.
- [ ] **Step 4: Run** `cd app && flutter test test/ui_prefs_test.dart`. Expected: PASS.
- [ ] **Step 5: Commit** `git add app/lib/settings/ui_prefs.dart app/test/ui_prefs_test.dart && git commit -m "Size setting: choice, platform default and storage"`

---

### Task 2: Size set in the theme; app owns the choice

**Files:**
- Modify: `app/lib/theme.dart`, `app/lib/app.dart`, `app/lib/main.dart`
- Test: `app/test/ui_size_theme_test.dart`

**Interfaces:**
- Consumes: `UiSize`, `UiDensity`, `resolveUiSize`, `UiPrefsStore`, `FileUiPrefsStore.load` (Task 1).
- Produces:
  - `class DhruvaSizes extends ThemeExtension<DhruvaSizes>` in `theme.dart`, with `static DhruvaSizes of(BuildContext context)` and two consts, `DhruvaSizes.comfortable` and `DhruvaSizes.compact`. `lerp` returns `this` or `other` (no animation). Fields (Comfortable / Compact):

    | field | comfortable | compact | replaces today |
    |---|---|---|---|
    | `density` | `UiDensity.comfortable` | `UiDensity.compact` | — |
    | `icon` | 32 | 24 | `iconTheme.size` |
    | `fab` | 64 | 40 | FAB `sizeConstraints` |
    | `fabIcon` | 34 | 24 | FAB `iconSize` |
    | `tile` | 64 | 48 | `listTileTheme.minTileHeight`, settings row `minHeight: 64` |
    | `button` | 56 | 40 | every `56` button/back-button height, `Size(96, 56)` |
    | `buttonMinWidth` | 96 | 64 | the `96` in `Size(96, …)` |
    | `smallButton` | 48 | 40 | the `48` in routes/tracks `Size(…, 48)` |
    | `bigButton` | 64 | 48 | route edit bar `Size(140, 64)` |
    | `stripMin` | 56 | 40 | `AnchorStrip` `minHeight` |
    | `bannerMin` | 48 | 40 | `GpsOffBanner` `minHeight` |
    | `numeral` | 44 | 40 | `InstrumentStrip.numeralSize` |
    | `instrumentLabel` | 18 | 14 | `_Cell` small text |
    | `instrumentPadV` | 6 | 2 | strip vertical padding |
    | `instrumentSpacing` | 24 | 16 | strip `Wrap.spacing` |

    `TextStyle? pageTitle(TextTheme t)` gives `t.headlineMedium` in Comfortable and `t.titleLarge` in Compact.
  - `DhruvaTheme.of(ColourModeDto mode, {UiDensity density = UiDensity.comfortable})`. The theme-level values (`iconTheme`, FAB theme, `listTileTheme.minTileHeight`) read from the chosen `DhruvaSizes`, which is added to `extensions`.
  - `DhruvaApp` gains `UiSize initialSize = UiSize.auto`, `bool initialInstrumentsFolded = false` and `UiPrefsStore? uiPrefsStore`. The state keeps `ValueNotifier<UiSize> sizeNotifier` and `ValueNotifier<bool> foldedNotifier`, plus `void _setSize(UiSize)` and `void _setFolded(bool)`. Each sets the value and saves it, logging a save error with `debugPrint` as `_setMode` does. The theme uses `resolveUiSize(size, defaultTargetPlatform)`. `ChartScreen` gets the two notifiers and setters as `sizeListenable`, `onSetSize`, `foldedListenable` and `onSetFolded` (passed on to Settings in Task 4).
  - `main.dart` loads `FileUiPrefsStore.load(Directory(dataDir))` next to the colour mode, before the first frame, and passes the values and `FileUiPrefsStore(Directory(dataDir))` to `DhruvaApp`.

- [ ] **Step 1: Write the failing tests** in `app/test/ui_size_theme_test.dart`:
  - `comfortable_theme_matches_today`: `DhruvaTheme.of(ColourModeDto.day)` has `iconTheme.size == 32`, FAB `sizeConstraints` 64×64, `iconSize == 34`, `listTileTheme.minTileHeight == 64`, and `extension<DhruvaSizes>() == DhruvaSizes.comfortable`.
  - `compact_theme_values`: `DhruvaTheme.of(ColourModeDto.day, density: UiDensity.compact)` has icon 24, FAB 40×40, tile 48, numeral 40.
  - `numerals_never_below_40`: both consts have `numeral >= 40`.
  - `app_uses_saved_size`: with `debugDefaultTargetPlatformOverride = TargetPlatform.android`, pump `DhruvaApp(api: api, initialSize: UiSize.compact)`. `DhruvaSizes.of` at the `menuButton` element is `DhruvaSizes.compact`. Reset the override in `addTearDown`.
  - `auto_on_linux_is_compact`: the same with `TargetPlatform.linux` and the default `initialSize`, which gives `DhruvaSizes.compact`.
- [ ] **Step 2: Run** `cd app && flutter test test/ui_size_theme_test.dart`. Expected: FAIL (`DhruvaSizes` undefined).
- [ ] **Step 3: Implement** the interfaces above in `theme.dart`, `app.dart` and `main.dart`.
- [ ] **Step 4: Run** `cd app && flutter test -j 1 && flutter analyze`. Expected: all tests PASS (existing ones unchanged), no analyzer issues.
- [ ] **Step 5: Commit** `git add app/lib/theme.dart app/lib/app.dart app/lib/main.dart app/test/ui_size_theme_test.dart && git commit -m "Size setting: sizes in the theme, owned by the app"`

---

### Task 3: Screens read sizes from the theme

**Files:**
- Modify: `app/lib/widgets/dhruva_page.dart`, `app/lib/settings/settings_screen.dart`, `app/lib/routes/routes_screen.dart`, `app/lib/tracks/tracks_screen.dart`, `app/lib/routes/route_edit_mode.dart` (the `RouteEditBar` buttons only), `app/lib/anchor/anchor_sheet.dart` (its `56` buttons and `Size(96, 56)` only), `app/lib/map/chart_screen.dart` (`AnchorStrip`, `GpsOffBanner`, the menu sheet's tiles)
- Test: `app/test/ui_size_screens_test.dart`

**Interfaces:**
- Consumes: `DhruvaSizes.of(context)` and its fields (Task 2).
- Produces: nothing new. Each hard-coded size listed in Task 2's table now reads `DhruvaSizes.of(context).<field>`, and `DhruvaPage`'s title uses `pageTitle`.

Left unchanged on purpose: `alarm_screen.dart`, `simulator_banner.dart`, the anchor sheet's 72 px main button and text sizes, the map overlays (`overlays.dart`, the route-edit point handles), and `main.dart`'s boot screen.

- [ ] **Step 1: Write the failing tests** in `app/test/ui_size_screens_test.dart`. Build a `MaterialApp(theme: DhruvaTheme.of(day, density: …))` around each widget, using `FakeEngineApi` as the other tests do.
  - `compact_page_back_button_is_40`: a `DhruvaPage` back button (`backButton`) measures 40×40 in Compact and 56×56 in Comfortable.
  - `compact_dialog_buttons_are_40_high`: in `confirmDelete`, `cancelButton` and `confirmDeleteButton` are 40 high in Compact.
  - `compact_targets_are_at_least_40`: in Compact on the Settings screen and the Routes screen (with one route in the fake), every `find.byType(ButtonStyleButton)` and `IconButton` is at least 40×40.
  - `warning_strips_shown_in_compact`: with `DhruvaApp(initialSize: UiSize.compact)`, a `gpsOff` value and an armed watch, the `gpsOffBanner` and `anchorStrip` keys are found, and `GpsOffBanner`'s text weight is `FontWeight.w800`.
- [ ] **Step 2: Run** `cd app && flutter test test/ui_size_screens_test.dart`. Expected: FAIL (Compact back button is 56).
- [ ] **Step 3: Replace the hard-coded sizes** in the files above with `DhruvaSizes` fields, using the "replaces today" column of the Task 2 table.
- [ ] **Step 4: Run** `cd app && flutter test -j 1 && flutter analyze`. Expected: all PASS.
- [ ] **Step 5: Commit** `git add app/lib/widgets/dhruva_page.dart app/lib/settings/settings_screen.dart app/lib/routes/routes_screen.dart app/lib/tracks/tracks_screen.dart app/lib/routes/route_edit_mode.dart app/lib/anchor/anchor_sheet.dart app/lib/map/chart_screen.dart app/test/ui_size_screens_test.dart && git commit -m "Size setting: screens take their sizes from the theme"`

---

### Task 4: Size section in Settings

**Files:**
- Modify: `app/lib/settings/settings_screen.dart`, `app/lib/map/chart_screen.dart` (passes the size listenable and setter to `SettingsScreen`)
- Test: `app/test/settings_test.dart`

**Interfaces:**
- Consumes: `UiSize`, `resolveUiSize` (Task 1); `ChartScreen.sizeListenable` and `onSetSize` (Task 2).
- Produces: `SettingsScreen` gains `required ValueListenable<UiSize> size` and `required ValueChanged<UiSize> onSizeChanged`. A "Size" section comes right after "Colour mode", built like `_modes()`: three buttons with the keys `size_auto`, `size_comfortable` and `size_compact`, labelled `Auto (Compact)` or `Auto (Comfortable)` (resolved with `defaultTargetPlatform`), `Comfortable` and `Compact`. The chosen one is a `FilledButton`.

- [ ] **Step 1: Write the failing tests** in `settings_test.dart`, updating `pumpSettings` to pass a `ValueNotifier<UiSize>` and record changes:
  - `size_section_sets_size`: tapping `size_compact` records `[UiSize.compact]`, and the `size_compact` button becomes a `FilledButton`.
  - `auto_label_shows_resolution`: on the Android default, the `size_auto` button's text is `Auto (Comfortable)`.
  - `changing_size_saves_it` (in `ui_size_theme_test.dart`): pump `DhruvaApp` with a fake `UiPrefsStore`, open Menu, then Settings, then tap `size_compact`. The store's saved sizes are `[UiSize.compact]`, and `DhruvaSizes.of` at `menuButton` is now `compact`.
- [ ] **Step 2: Run** `cd app && flutter test test/settings_test.dart test/ui_size_theme_test.dart`. Expected: FAIL.
- [ ] **Step 3: Implement** the Size section and the wiring through `ChartScreen._openSettings` (or wherever `SettingsScreen` is built).
- [ ] **Step 4: Run** `cd app && flutter test -j 1 && flutter analyze`. Expected: all PASS.
- [ ] **Step 5: Commit** `git add app/lib/settings/settings_screen.dart app/lib/map/chart_screen.dart app/test/settings_test.dart app/test/ui_size_theme_test.dart && git commit -m "Size setting: choose it in Settings"`

---

### Task 5: Compact map toolbar

**Files:**
- Create: `app/lib/map/map_buttons.dart`
- Modify: `app/lib/map/chart_screen.dart` (the `Positioned` column of three FABs)
- Test: `app/test/chart_screen_test.dart`

**Interfaces:**
- Consumes: `DhruvaSizes.of(context).density` and `.fab` (Task 2).
- Produces: `class MapButtons extends StatelessWidget` with `MapButtons({required ColourModeDto mode, required bool following, required VoidCallback onMenu, required VoidCallback onCycleMode, required VoidCallback onCentre})`. In Comfortable it is today's three FABs with 16 px gaps, moved here unchanged. In Compact it is one `Material` with `DhruvaColors.panel` colour, a 2 px `onSurface` border and an 8 px radius, holding a column of three 40×40 `IconButton`s with the same keys, icons and tooltips. It sits 8 px from the right and bottom edges, not 16 px.

- [ ] **Step 1: Write the failing tests** in `chart_screen_test.dart`:
  - `compact_toolbar_buttons_are_40`: with `DhruvaApp(initialSize: UiSize.compact)`, the `menuButton`, `colourModeButton` and `centreButton` each measure 40×40, and tapping `colourModeButton` still cycles the mode (Scaffold background turns Dusk).
  - `comfortable_buttons_unchanged`: with the default size on Android, `menuButton` is a `FloatingActionButton` measuring 64×64.
  - `compact_toolbar_night_has_no_white`: in Compact and Night, every `Icon` under `MapButtons` and the toolbar `Material` colour have no colour equal to `Color(0xFFFFFFFF)`.
- [ ] **Step 2: Run** `cd app && flutter test test/chart_screen_test.dart`. Expected: FAIL.
- [ ] **Step 3: Implement `MapButtons`** and use it in `ChartScreen.build`.
- [ ] **Step 4: Run** `cd app && flutter test -j 1 && flutter analyze`. Expected: all PASS.
- [ ] **Step 5: Commit** `git add app/lib/map/map_buttons.dart app/lib/map/chart_screen.dart app/test/chart_screen_test.dart && git commit -m "Size setting: slim map toolbar in Compact"`

---

### Task 6: Instrument strip sizes and folding

**Files:**
- Modify: `app/lib/widgets/instrument_strip.dart`, `app/lib/map/chart_screen.dart` (passes the fold state)
- Test: `app/test/instrument_strip_test.dart` (create)

**Interfaces:**
- Consumes: `DhruvaSizes` fields `numeral`, `instrumentLabel`, `instrumentPadV`, `instrumentSpacing`, `density` (Task 2); `ChartScreen.foldedListenable` and `onSetFolded` (Task 2).
- Produces: `InstrumentStrip({PositionFixDto? fix, FollowStatusDto? follow, bool folded = false, ValueChanged<bool>? onFoldChanged})`. `InstrumentStrip.numeralSize` stays as the Comfortable value (44) for existing callers. Behaviour:
  - **Comfortable:** today's strip. There is no fold control, and `folded` is ignored.
  - **Compact, unfolded:** a 40×40 `IconButton` with the key `instrumentsFoldButton`, tooltip `Hide instruments` and icon `Icons.expand_more`, at the strip's right end. It calls `onFoldChanged(true)`.
  - **Compact, folded:** one `InkWell` row with the key `instrumentsFolded`, at least 40 px high, in `DhruvaColors.panel`. It shows `Icons.expand_less`, plus the text `Following route` when `follow != null && !follow.finished`, with tooltip `Show instruments`. Tapping it calls `onFoldChanged(false)`.

- [ ] **Step 1: Write the failing tests** in `instrument_strip_test.dart`. Pump `InstrumentStrip` in a `MaterialApp` with the chosen density.
  - `compact_numerals_are_40`: the `sogValue` text style `fontSize == 40` in Compact and 44 in Comfortable.
  - `fold_and_unfold`: in Compact, tapping `instrumentsFoldButton` reports `true`. Rebuilt with `folded: true`, `sogValue` is gone and `instrumentsFolded` is shown. Tapping it reports `false`.
  - `folded_strip_shows_following_hint`: Compact, `folded: true`, and a `follow` with `finished: false` shows the text `Following route`. With `follow: null` the text is absent.
  - `comfortable_ignores_fold`: Comfortable with `folded: true` still shows `sogValue`, and no `instrumentsFoldButton` exists.
  - `fold_is_saved` (in `ui_size_theme_test.dart`): `DhruvaApp(initialSize: UiSize.compact, uiPrefsStore: fake)`. Tapping `instrumentsFoldButton` makes the fake record `saveInstrumentsFolded(true)`.
  - `folded_bar_night_has_no_white`: Compact, Night, folded; no `Icon` or `Text` colour under `instrumentsFolded` is `Color(0xFFFFFFFF)`.
- [ ] **Step 2: Run** `cd app && flutter test test/instrument_strip_test.dart test/ui_size_theme_test.dart`. Expected: FAIL.
- [ ] **Step 3: Implement** the strip behaviour above and pass `folded` and `onFoldChanged` from `ChartScreen`, through a `ValueListenableBuilder` on `foldedListenable`.
- [ ] **Step 4: Run** `cd app && flutter test -j 1 && flutter analyze`. Expected: all PASS.
- [ ] **Step 5: Commit** `git add app/lib/widgets/instrument_strip.dart app/lib/map/chart_screen.dart app/test/instrument_strip_test.dart app/test/ui_size_theme_test.dart && git commit -m "Size setting: compact instrument strip that can fold"`

---

### Task 7: Check on Linux desktop

- [ ] **Step 1:** `cd app && flutter run -d linux` with a 1366×768 window. On Auto (Compact), check that the toolbar, strip fold, Settings Size section and back buttons look right in Day, Dusk and Night. Switch to Comfortable and check that the app looks as it does on `main`.
- [ ] **Step 2:** Take a screenshot of each size and attach them to the PR description.
