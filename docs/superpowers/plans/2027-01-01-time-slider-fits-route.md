<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# The time slider fits the open route: design and plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** with a 15-day forecast and a 2-day route, the time bar runs along the route, so the boat can be followed along it in small steps.

**Spec:** this file. Approved by Sunay on 2027-01-01 ("Your idea", plus "If i click on the route it should move the sync to that location") from a clickable version: https://claude.ai/artifact/B7qnB2ot15Cq27NWGzRzCa

## What changes for a sailor

1. **Range.** While a panel with a route is open, the bar runs from leaving to arriving of the picked route. With no panel, or another plugin's, it is the whole forecast as today. The chart has one time: wind, tides, currents and the boat always follow it together.
2. **Opening a route.** If the chart shows a time outside the route, it goes to its start, and the bar says "Showing Thu 7 Jan 06:00, not now" with Now beside it. A time inside the route stays. The same when another route is picked. This happens when the range changes, never again by itself: after a press on Now the chart stays at now, and the slider has no knob if now is outside.
3. **Closing it.** If only the app had moved the time (2), the chart goes back to now. A time the person chose stays.
   The app's own move also stands only while the time bar is on the page: with no room for the bar (a phone on its side under a strip) the chart shows now, moves to the range again when the bar is back, and a tap does not move the time.
   Each new man overboard press brings the chart to now, also a time the person chose, and stops Play and a drag: arrows for another time mislead. A time chosen during the MOB stays.
4. **Steps.** With a range, Previous and Next go to whole clock steps: the smallest of 5, 10, 15, 30 min, 1, 2, 3, 6, 12, 24 h that makes at most 60 steps; the two ends are steps too. Play goes one step every 0.3 s. Without a range both are as today.
5. **Dragging.** The chart follows the knob, in every range. Today it changes on lift.
6. **A click on the route** (on the boat's places or on the way between two that follow on) moves the time to when the boat is there. A click on another route picks it, as today, and then moves the time. Laptop and phone.
7. **Names on the bar.** A time that is not now has its date ("Thu 7 Jan 14:00"): in 15 days each weekday comes twice. A short range has ticks and names by the hour.
8. **Past the forecast.** The line is dotted after the last shown forecast step. The warning above the bar stays as it is, with the date.

**Unchanged:** following a route (the folded bar keeps its fold), the whole forecast's range and steps, the boat's own position, track, alarms and route following, which are always at now.

## Ways considered

| Way | For | Against |
|---|---|---|
| **A. Hints on the panel's root (chosen)** | No WIT type changes; older apps ignore them; goes away with the panel by itself | Only for a plugin with a panel |
| B. A new host call `set-time-range` | Works without a panel | New API before the freeze; a range could be left behind |
| C. The app guesses from the layer's times | Nothing for a plugin to do | Guesses wrong for other plugins' timed layers |

An All days button beside Now was tried and left out: Weather, or closing Routing, shows all days.

## The hints

On a panel's root only, all plain text:

| Hint | Value | What the app does |
|---|---|---|
| `time-from`, `time-to` | UTC milliseconds | While this panel is open the time bar runs between them. Both, or neither |
| `time-at` | a timed layer's id | A tap near a **point** of that layer moves the chart time to the start of that point's range. The straight way between two points counts too where the second's range follows on the first's (no moment between them) and only one point starts then; it gives the nearer point's time. Not where a row of the panel's `chart` list is drawn more than 4 px nearer to the tap and does not run through the point or both ends of the way: that tap picks the row |

Ignored unless both times are numbers from 1970 to 9999 and `time-from` < `time-to`. A range says nothing about alarms or following.

## Global constraints

- No plugin named in app code. Logic that reads hints or finds a place is in Rust; Dart shows and asks.
- No existing WIT type, record, enum or protocol message changes.
- During an alarm or a MOB the app never moves the chart time by itself, except back to now when the panel closes or the time bar leaves the page, and back to now at each MOB press, and a tap never does (as picks today).
- Every new widget test in Compact and Comfortable; size tests also as Linux. No hard-coded sizes. No white at Night.
- Tests first. While working run only affected tests; `flutter test -j 1`.
- Tap targets as today. Text: exactly as above.

## Tasks

### Task 1: Engine and bridge

**Files:** `crates/dhruva-engine/src/plugins/{panels,layers,engine_api}.rs`, `crates/dhruva-engine/tests/plugin_layers.rs`, `app/rust/src/api.rs`, generated Dart, `app/lib/engine/engine_api.dart`, `app/packages/dhruva_fakes/lib/fake_engine_api.dart`.

- `Engine::plugin_time_span(&self, plugin: &str, panel: &str) -> Option<(i64, i64)>`: from the root's hints, by the rules above. None if the plugin does not run.
- `Engine::plugin_time_near(&self, plugin: &str, panel: &str, at: LatLon, zoom: f64, radius_px: f64) -> Option<i64>`: the `from` time of the point of the `time-at` layer nearest to `at` within the radius, whatever the chart time is. Points of a layer that is not timed, is off or is not drawn do not count, nor do lines, areas and texts. The way between two points that follow on counts (see the hints). Distances as in `nearest` (world copies, 180°). Of the points at most 4 px further than the nearest, the one whose time is closest to the chart time: a route out and back along one line stays on the leg shown. Kept inside the span if there is one. Bad numbers give None.
- Bridge: `plugin_time_span` (sync, `TimeSpanDto { from_ms, to_ms }`) and `plugin_time_near` (async), then `EngineApi` and the fake.

- [ ] Failing tests: span read, one hint missing, not a number, reversed, hint below the root, plugin stopped; near: found at another chart time, outside the radius, letters and lines ignored, layer off, over 180°, out-and-back, NaN.
- [ ] Code, tests, commit "Time bar: the engine reads a panel's range and the time at a place".

### Task 2: The bar

**Files:** `app/lib/plugins/time_bar.dart`, `app/lib/plugins/field_format.dart`, `app/lib/theme.dart`, `app/test/plugins/time_bar_test.dart`.

`ChartTimeController.setSpan(({int from, int to})? span, {bool mayMove = true})` does points 1 to 3. `first`, `last`, `steps`, `previousStep`, `nextStep`, `seek`, `togglePlay` go by the span. Only a span that differs from the last moves the time. Everything that moves the time by hand (seek, step, Play, Now) clears the "moved by the app" mark. `drag(ms)` sets the time at most every 100 ms with no `refresh`; the lift seeks. `dataEnd`: the last step of the shown fields, null without any.

Clock steps are whole in the user's zone (the zone's offset from `PanelUnits`), also in zones of half hours.

- [ ] Failing tests for 1 to 5, 7 and 8, including: the minute's refresh never moves the time again; a span while nothing is visible; now pressed outside the span; drag cancelled; names never touch at 320 wide; a one-hour and a 20-day route; +05:30.
- [ ] Code, tests, commit "Time bar: runs along the open route".

### Task 3: The chart page

**Files:** `app/lib/map/chart_screen.dart`, `app/lib/plugins/panel_time.dart` (new), `app/test/plugins/panel_time_test.dart` (new), `app/test/plugins/time_bar_test.dart`.

The open panel (`_panelPlugin ?? _pluginSide`) gives the span: read when it opens, closes, changes page, or on `panelChanged`, `stateChanged`, `hostRestarted`. `mayMove` is false during an alarm or MOB.

A tap, before `_pickAt` asks for rows: `pluginTimeNear` of the open panel; a hit seeks and ends the tap. Else the pick as today; if it picked a row of the open panel, `PanelTime` waits for that layer to be written (the engine may hold a write for a second; give up after 3 s) and then asks `pluginTimeNear` once for the same place. Another press, tap, panel or a moved time calls it off. Modes that own the tap (drawing, placing, areas, picks, alarm, MOB) come first, as today.

- [ ] Failing tests: laptop and phone; span on open and gone on close; back to now or not; other plugin's panel; tap on the picked route, on another route, away from both; tap during MOB; the late layer; the plugin stopping.
- [ ] Code, tests, commit "Chart: a click on a route moves the time there".

### Task 4: Test kit and guide

**Files:** `crates/dhruva-plugin-testkit/src/checks.rs`, `docs/plugins/writing-a-plugin.md`. Permissive licence: no GPL code.

- [ ] `unknown_hints`: the three hints are known on a root only, the times as a pair in order. Failing tests first.
- [ ] Guide: the three rows in the hint table, and a short paragraph by "Drawing that goes with your panel". Commit "Plugin guide: the time a panel is about".

### Task 5: Routing (dhruva-routing)

After the app part is on `main`: pin it. `Model::tree` adds the hints on the pages where routes are drawn: from the picked route's leaving to its last time (the real times, not rounded), `time-at` = the routes' layer. None while a search runs, with no route, or on the plan page with no route.

- [ ] Failing tests: list, details, a route that stops where the forecast ends, after picking another, after clearing, while running; the kit gives no warnings.
- [ ] Code, tests, changelog, commit "The time slider runs along the picked route".

### Task 6: Seen in the app

- [ ] Linux app with both plugins: before and after pictures, laptop and phone size. Android through the coordinator: list in the thread.
