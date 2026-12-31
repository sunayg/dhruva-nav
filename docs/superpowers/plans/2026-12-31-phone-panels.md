<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Phone panels over a live chart: design and plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** On a phone the chart pans and zooms behind every panel, and a panel has three heights.

**Architecture:** On a narrow window, everything about the chart that is a modal bottom sheet today opens in one `ChartPanel` inside the chart page's own Stack, with its own Navigator, as the sidebar already does on a wide window. One pure function works out the heights and the free part of the chart; everything that must stay clear of the panel reads that.

**Tech stack:** Flutter (`app/`), `flutter_map`; one new engine call in Rust.

**Spec:** this file. Approved by Sunay on 2026-12-31 from a clickable version ("Build it": upright and on its side). It covers points P1, P7, P19, P28 and P29 of the phone review.

**Starts after** PR 376 is merged: it changes the same headers and `chart_screen.dart`.

## What changes for a sailor

Only on a narrow window (`isWide` is false). The laptop stays as it is.

- The chart pans, pinches, takes taps and holds behind every panel. It is never dimmed.
- A panel has a handle and three heights:

| Height | Shows |
|---|---|
| Low | Title with one line of figures, the main button. The time bar and the boat's figures stay in view under it |
| Half | Half of the page, or less when the content is short |
| Full | Up to 44 px under the safety strips, or less when the content is short |

- Drag the handle or the title. A tap on the handle goes low to half, half to full, full to half. A screen reader gets the same as "Larger" and "Smaller".
- A tap on the chart no longer closes the panel. × and Back do.
- A panel opened over another has a back arrow, and Back goes to the first one.
- Picking a place on the chart drops the panel to low and brings it back to where it was.
- A found route is fitted into the free part of the chart, once, unless the person has moved the chart since they asked for it.
- On its side the panel takes the right part from top to bottom, the chart the left part. Low is a small card above the figures, at the right.
- The panel ends before Android's buttons and any cut-out, on every side.
- Turning the phone keeps the panel, its page and its height. Closed stays closed.
- The answer's figures are never cut, at any height. A list that goes on fades out at its lower edge.

**Unchanged:** the Menu, pages such as Settings and Routes, dialogs, the alarm and man overboard screens. An alarm or a man overboard closes the panel, as it does today for the short sheet. Drawing a route, moving a mark or a man overboard position, and choosing a box for an area close it too, as today.

**The time bar.** At half and full the panel covers the boat's figures. The time bar must stay in use with a forecast open, so it moves up and sits on the panel's top edge while it is shown. On its side it stays under the chart.

## Global constraints

- The laptop layout does not change: every existing test that pumps a wide window passes unedited.
- Tap targets at least 40 × 40 px, 48 or more in Comfortable. No hard-coded sizes: new ones go in `DhruvaSizes`, with both values.
- Safety strips and the SIMULATOR banner are never covered. The man overboard button is in view at every height: in the panel's header while a panel is open.
- Night: no white anywhere in the panel, its handle or its fade.
- Every widget test runs in Compact and Comfortable, and size tests also as Linux.
- No safety logic moves to Dart. No plugin is named in app code.
- The plugin API's shape (WIT) does not change. New behaviour is a display hint that an older app ignores.
- Opening or dragging a panel never resizes the map: the camera's centre and zoom stay the same to the last digit.
- Tests first. `flutter test -j 1`, only the affected files while working.

## Decisions

- **One way to be narrow.** `_pluginSide` (a panel beside the chart) is used only when `isWide`. A phone on its side is 840 px or wider at times and used to get the laptop's side panel; turning it left the panel open but unseen. That is P19.
- **Own Navigator, as the sidebar.** The sheets' bodies call `Navigator.of(sheet).pop()`, so they need no change.
- **Summary line.** For a plugin panel it is made from the first `Rows` with `look` = `big`: the values joined with " · ". Without one, only the title shows. No new hint.
- **Fitting a route.** New hint `fit` = a layer's id, on a `Rows` with `look` = `big`. When a node with that hint and a new node id appears, the app fits the layer's bounds into the free part. Routing sets it on its answer.

## Files

| File | What |
|---|---|
| `app/lib/layout/chart_panel_size.dart` (new) | Pure sizes: heights, side width, free rectangle, snapping |
| `app/lib/layout/chart_panel.dart` (new) | `ChartPanelController`, `ChartPanel`, `ChartPanelRoute`, `openInChartPanel` |
| `app/lib/widgets/fade_edge.dart` (new) | `FadeEdge`: the soft end of a list |
| `app/lib/widgets/dhruva_sheet.dart` | `showDhruvaSheet` tries the sidebar, then the chart panel, then a modal sheet |
| `app/lib/plugins/panel_view.dart` | Header as the drag area, summary line, low state, fade; `showPluginPanelSheet` goes |
| `app/lib/plugins/view_area.dart` | Frame worked out from the free rectangle |
| `app/lib/tides/tide_panel.dart` | Opens in the chart panel; no `DraggableScrollableSheet` |
| `app/lib/map/chart_screen.dart` | Hosts the panel; `_short`, `_shortSheet`, `_viewAreaSheet`, `_removeSheet` and `_takeTapBehindSheet` go |
| `crates/dhruva-engine/src/plugins/layers.rs`, `app/rust/src/api.rs` | `plugin_layer_bounds` |
| `docs/plugins/writing-a-plugin.md`, `crates/dhruva-plugin-testkit/src/checks.rs` | The `fit` hint |

## Tasks

### Task 1: Sizes

**Files:** create `app/lib/layout/chart_panel_size.dart`, `app/test/layout/chart_panel_size_test.dart`; modify `app/lib/theme.dart`.

**Produces:**
```dart
enum PanelHeight { low, half, full }

class ChartPanelSize {
  const ChartPanelSize({required this.side, required this.width, required this.low, required this.half, required this.full, required this.page, required this.safe});
  /// [page]: the chart page without the strips. [safe]: system bars and cut-outs.
  /// [bars]: the time bar and the figures. [chrome]: header, handle and pinned button.
  /// [content]: the body's natural height; null for a list that scrolls by itself.
  factory ChartPanelSize.of({required Size page, required EdgeInsets safe, required double bars, required double chrome, double? content, required DhruvaSizes sizes});
  double heightOf(PanelHeight h);
  PanelHeight snap(double height, double velocity);
  /// The part of the page the panel leaves, for the camera and the buttons.
  Rect free(PanelHeight h);
}
```
New in `DhruvaSizes`: `chartPanelMinWidth` 320 / 300, `chartPanelTopGap` 44 / 32 (Comfortable / Compact).

Rules: `side` is `page.width > page.height`. Upright `low = chrome + bars + safe.bottom`; `half = max(low, min(natural, page.height / 2))`; `full = max(half, min(natural, page.height - chartPanelTopGap))`, where `natural = chrome + content + safe.bottom`, or no limit when `content` is null. Side width is `max(0.46 * w, chartPanelMinWidth)`, at most `0.6 * w`, where `w = page.width - safe.right`. `snap` goes one step in the direction of a fling over 300 px/s, else to the nearest.

- [x] **Step 1: failing tests** in `chart_panel_size_test.dart`, for both densities:
  - `upright_half_is_half_the_page`: page 411 × 731, bars 84, chrome 140, content null: half 365.5, full 731 − top gap.
  - `short_content_stops_short`: content 60: half and full are both 200 + safe.bottom, and never under low.
  - `side_width`: page 731 × 411: 336.26. Page 592 × 320 Comfortable: 320. Page 480 × 300: 288.
  - `three_buttons`: `safe` right 48 on its side: `free(half).right` is the panel's left edge and the panel ends at `page.width - 48`; `safe` bottom 48 upright: low grows by 48.
  - `heights_never_cross`: over pages 300 to 1400 by 280 to 1400 in steps of 60, with chrome 120 to 400 (200 % text): low ≤ half ≤ full ≤ page height, and `free` is never negative.
  - `snap`: 40 % of the way without a fling goes back; the same with a fling up goes on.
- [x] **Step 2:** `flutter test test/layout/chart_panel_size_test.dart` fails: no such file.
- [x] **Step 3:** write `ChartPanelSize`. `low` is capped at the page height.
- [x] **Step 4:** the tests pass.
- [x] **Step 5:** commit "Phone panels: heights and width".

### Task 2: The panel and its controller

**Files:** create `app/lib/layout/chart_panel.dart`, `app/lib/widgets/fade_edge.dart`, `app/test/layout/chart_panel_test.dart`.

**Consumes:** `ChartPanelSize`, `PanelHeight`.
**Produces:**
```dart
class ChartPanelController extends ChangeNotifier {
  bool get isOpen;
  PanelHeight get height;
  set height(PanelHeight h);
  bool get canGoBack;
  /// Replaces what is open, or goes on top of it with [over].
  Future<T?> open<T>(ChartPanelEntry<T> entry, {bool over = false});
  /// One page back; false when there was none.
  bool back();
  void close();
  /// Low while a pick runs; [release] gives the height back.
  void holdLow();
  void release();
}
class ChartPanelEntry<T> {
  const ChartPanelEntry({required this.builder, this.title, this.summary, this.pinned, this.ownHeader = false, this.bodyScrolls = false, this.start = PanelHeight.half, this.lowest = PanelHeight.low, this.onCovers});
}
class ChartPanel extends StatefulWidget { const ChartPanel({required this.controller, required this.bars, required this.onSize}); }
/// The header's drag area, for entries with [ChartPanelEntry.ownHeader].
class ChartPanelHandle extends StatelessWidget { const ChartPanelHandle({required this.child}); }
```
`open` completes when the entry goes, however it goes. A replaced entry completes with null.

- [x] **Step 1: failing tests:**
  - `pan_behind`: a drag above the panel moves a counter-widget behind it at low, half and full.
  - `drag_handle`: the handle drags to low, half and full; a drag on the header does the same; a drag on the body scrolls the body.
  - `tap_handle`: low, half, full, half.
  - `low_hides_the_body`: at low the title, the summary and the pinned button are on screen, and the body is neither hit-testable nor read out.
  - `replace_completes`: opening B over A without `over` completes A's future once with null; with `over`, `back()` returns to A with its scroll position and A's future is still open.
  - `pop_from_inside`: `Navigator.of(sheet).pop(3)` in a body completes the future with 3 and closes the panel.
  - `turned`: from 411 × 731 to 731 × 411 and back: the same `State` of the body, the same height.
  - `sizes`: at 360 × 592 and 592 × 320, 100 % and 200 % text, both densities, with `safe` 0 and 48: no overflow, header buttons at least `tapFloor`, title not under the man overboard button.
  - `night`: `expectNoWhite`.
  - `reduced_motion`: with `disableAnimations` a height change is there in one frame.
- [x] **Step 2:** they fail.
- [x] **Step 3:** write it. The panel is a `Positioned` in the caller's Stack; the body's `Navigator` keeps a `GlobalKey` so that turning keeps its state; the fade is a `ShaderMask` on the panel's own colour only while more is below.
- [x] **Step 4:** they pass.
- [x] **Step 5:** commit "Phone panels: a panel over the live chart".

### Task 3: The chart page hosts it, for marks, places and Info

**Files:** modify `app/lib/widgets/dhruva_sheet.dart`, `app/lib/layout/places.dart`, `app/lib/map/chart_screen.dart`; test `app/test/phone_panels_test.dart` (new), and the tests that look for `BottomSheet` in `chart_taps_test.dart`, `chart_objects_test.dart`, `sheet_fixes_test.dart`, `mob_over_dialogs_narrow_test.dart`.

**Produces:** `ChartPanelScope` (an `InheritedWidget` around the chart page, like `SidebarMobLinkScope`), and `openSheetInChartPanel<T>(context, builder, …)` with the parameters of `openSheetInSidebar`. It answers null when the chart page is not the current route or the window is wide. `showDhruvaSheet` gains `bool modal = false`, which skips it; the Menu passes true.

Goes in the panel: a mark, a man overboard mark, the menu of a place, Info, Position, Charts on screen, the CM93 shift.

- [x] **Step 1: failing tests:**
  - `map_never_resizes`: camera centre and zoom are equal before and after open, low, full, close.
  - `chart_moves_with_a_mark_open`: a drag pans the map by the same pixels, and the mark stays open.
  - `tap_keeps_it`: a tap on open water leaves the panel; a tap on another mark replaces it.
  - `spot_stays_clear`: a mark that the panel would cover ends inside `free(half)`, also on its side, where it moves left and not up.
  - `buttons_clear`: layers and centre buttons, messages and the plugins' chart buttons lie inside `free` at every height, or are hidden when `free` has no room; never over the panel.
  - `strips_win`: GPS off, SIMULATOR, anchor strip: the panel at full starts under them, and one that comes up while it is full pushes it down.
  - `mob_closes_it` and `alarm_closes_it`: each closes the panel before its own screen shows, and it is not back afterwards. Failure path: with `close` throwing in the entry's `onCovers`, the alarm screen still shows.
  - `back_order`: Back goes from place menu page to its opener, then closes, then does what it does today with no panel.
  - `keyboard`: Rename from a mark at 411 × 731 keeps the field above the keyboard, and the panel comes back to its height.
- [x] **Step 2:** they fail.
- [x] **Step 3:** place `ChartPanel` in a Stack around the chart column and the bottom figures, under the strips. `_uncover` takes the free `Rect` and moves the camera left or up, whichever is less. `_onBack` asks `controller.back()`, then `close()`, at the place where `_short` was. `_checkViewArea` closes it for an alarm, man overboard, route drawing and placing.
- [x] **Step 4:** they pass, and so do the wide tests, unedited.
- [x] **Step 5:** commit "Phone panels: marks, places and Info over a live chart".

### Task 4: Plugin panels

**Files:** modify `app/lib/plugins/panel_view.dart`, `app/lib/map/chart_screen.dart`; test `app/test/plugin_panel_test.dart`, `app/test/chart_buttons_test.dart`, `app/test/plugins/place_pick_test.dart`, `app/test/phone_panels_test.dart`.

**Produces:** `String? panelSummary(UiNodeDto tree, String Function(UiCellDto) text)` in `panel_view.dart`. One field `({String plugin, String panel})? _panelPlugin` replaces `_short`, `_sheetPlugin` and `_sheetPanel`.

- [x] **Step 1: failing tests:**
  - `summary`: a tree with a `look` = `big` rows of three gives "Thu 18:23 · 2 h 36 min · 16.6 nm"; without one, null.
  - `turned_and_closed` (P19): open on its side, turn upright: it is there. Close, turn: it is not, and `setOpenPluginPanel(null)` was the last call.
  - `told_while_low`: at low and while a place is picked, the engine is still told that the plugin's panel is open, so its drawing stays.
  - `pick_keeps_the_page`: picking a place drops to low, the picked place comes back in the same `PluginPanelView` state (scroll position kept), and the height is what it was. Cancel does the same.
  - `chart_row_pick`: a tap on a drawn feature picks its row, and the panel stays at its height.
  - `swap`: `open-panel` from another plugin replaces it; `close-panel` closes it; one closed by the person is not opened again within the existing two seconds rule.
  - `pinned_whole`: at 411 × 731, 360 × 592, 731 × 411 and with 200 % text, no figure of the `big` rows and no pinned button is cut at half (P29).
  - `time_bar_rides`: with a timed plugin, the time bar is just above the panel at half and full upright, its slider works, and it is under the panel at low.
- [x] **Step 2:** they fail.
- [x] **Step 3:** `_openPluginPanel` and `_openButtonPanel` open one entry with `ownHeader`; `_panelHasRoom` starts with `isWide(context) &&`. The time bar keeps its `GlobalKey` and leaves an empty box of its height in the column, so the map keeps its size. Delete `showPluginPanelSheet`, `_shortSheet`, `_removeSheet`, `_takeTapBehindSheet` and, if nothing else uses it, `_TapSheetRoute`.
- [x] **Step 4:** they pass.
- [x] **Step 5:** commit "Phone panels: plugin panels, one state whichever way the phone is held".

### Task 5: Choosing an area, and tides

**Files:** modify `app/lib/plugins/view_area.dart`, `app/lib/tides/tide_panel.dart`, `app/lib/map/chart_screen.dart`; test `app/test/view_area_test.dart`, `app/test/tide_panel_test.dart`.

**Produces:** `frameView({required Size chart, required Rect free, required MapCamera before, required double margin})`, instead of `coveredBottom`.

- [x] **Step 1: failing tests:**
  - `frame_beside`: on its side the dashed frame lies inside `free(half)`, left of the panel.
  - `frame_follows`: raising or lowering the panel moves the frame and sends one new box after the drag ends, none during it.
  - `not_low`: an area panel can't go to low, because the frame and its button belong together.
  - `closing_restores_the_camera`: as today.
  - `tide_opens_and_scrubs`: the station opens at half, a drag on the curve moves the time and not the panel, a drag on the chart pans.
  - `tide_side`: at 731 × 411 the panel is on the right in Comfortable and Compact alike; `_tidePanelId` is used only when wide.
- [x] **Step 2:** they fail.
- [x] **Step 3:** give the area panel an entry with a lowest height of half (`lowest`).
- [x] **Step 4:** they pass.
- [x] **Step 5:** commit "Phone panels: choosing an area and tides".

### Task 6: Fit a found route

**Files:** modify `crates/dhruva-engine/src/plugins/layers.rs` and its tests, `app/rust/src/api.rs`, `app/lib/engine/engine_api.dart`, `app/packages/dhruva_fakes/lib/fake_engine_api.dart`, `app/lib/map/chart_screen.dart`, `docs/plugins/writing-a-plugin.md`, `crates/dhruva-plugin-testkit/src/checks.rs`. Regenerate the bridge; never edit generated files by hand.

**Produces:** `Engine::plugin_layer_bounds(&self, plugin: &str, layer: &str) -> Option<Bounds>`, and `BoundsDto? pluginLayerBounds(String plugin, String layer)` in `EngineApi`.

- [x] **Step 1: failing tests.** Rust: bounds of lines, points and polygons together; a layer across 180° gives west > east and the narrow span; an empty, unknown or hidden layer gives `None`; a position that is not a number is left out. Dart: `fits_once` (into `free(half)`, with a margin of `sizes.gapLarge`); `same_node_id_does_not`; `hand_moved_since_the_press_does_not`; `not_on_a_laptop`; `unknown_layer_does_nothing`. Test kit: `fit` on anything but a `look` = `big` `Rows` is a warning.
- [x] **Step 2:** they fail.
- [x] **Step 3:** write it. Add the hint to the table in the guide.
- [x] **Step 4:** they pass.
- [x] **Step 5:** commit "Plugins: fit what was found into the free part of the chart".

In `sunayg/dhruva-routing`, after this is merged: put `fit` on the answer's `big` rows, with an id that is new for each found route, and pin the new nav revision.

### Task 7: Whole-page checks and the guide

**Files:** modify the user guide pages that say a tap on the chart closes a sheet; Widgetbook: a `ChartPanel` use case at the three heights.

- [ ] **Step 1:** `git grep -n -i "tap the chart to close\|swipe down" docs app/lib`, and correct what is no longer true.
- [ ] **Step 2:** once, in `app/`: `dart format`, `flutter analyze`, `flutter test -j 1`; and the Rust checks of CLAUDE.md. Save the output to a file.
- [ ] **Step 3:** pictures from the real Android app on the emulator, before and after: 412 × 915 and 411 × 731, upright and on its side, gesture and three-button navigation, 100 % and 200 % text, Day and Night: Routing with an answer, a mark, Get forecast, a tide station, Info. And the laptop at 1366 × 768, to show that nothing changed there.
- [ ] **Step 4:** open the pull request with those pictures. It names P1, P7, P19, P28 and P29.

## Review focus

1. **A strip comes up while the panel is full** (GPS lost): the panel gives way and the strip is whole. Task 3, `strips_win`.
2. **A man overboard press while a finger drags the panel:** the press counts, the drag ends, the panel closes. Task 3: add `mob_during_drag`.
3. **A plugin stops or is switched off while its panel is low or while a place is picked:** the panel says so or closes, and the chart takes taps again. Task 4: add `stopped_while_picking`.
4. **The keyboard with the phone on its side:** the field being typed in is in view. Task 4: add `side_keyboard` at 731 × 411 with 250 px of keyboard.
5. **A window dragged across the wide limit with a panel open** (Linux): it moves to the other place once, not twice, and its future completes once. Task 4: add `crosses_wide`.

## As built

Extras beyond the plan above:

- The time bar rides on the panel's top edge at half and full.
- A full Get forecast panel leaves a third of the page to the chart.
- After pictures from a real phone: the handle's strip is half as high and a
  tap or drag on the header does the same; on its side the handle goes only
  between low and open, and the instruments are laid out beside an open panel
  (not in less than `stripBesideMin`); MOB is at the right edge of every
  panel header, with × left of it; the time bar stays under the status bar.
- A found route is fitted into the free part of the chart (plugin hint `fit`).
- Back goes a page back in the panel, then closes it, then says "Press again to leave".

## With other work at the same time

"Fix the app's phone screens" changes route drawing (P3), Back on the chart (P4), the small forecast button (P23) and the GPS wait (P36) in the same file. Whoever merges second merges `main` in. Back keeps this order: a page back in the panel, the panel closes, then "Press again to leave".
