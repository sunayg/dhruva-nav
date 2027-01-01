<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Following a route, and the first start: design and plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** On a phone the chart keeps most of the screen while a route is followed, and the first start asks one thing at a time.

**Spec:** this file. Approved by Sunay on 2027-01-01 from a clickable version ("Build it", twice). Points P14 and P18 of the phone review.

## What changes for a sailor

### Following a route (narrow windows only, `isWide` is false)

- **Time bar.** While a route is followed it is one line: the time, and a chevron. A tap on the line opens the slider as it is today; a tap again folds it. It starts folded each time a route is followed. If the chart shows another time, the line says "Showing Thu 21:32, not now" in the caution colour, with Now beside it, folded or not. Lines that say a plugin has no data for that time ("no wind data after …") are never folded away.
- **Figures.** Equal columns, three where they fit: SOG, COG, XTE, then DTW, BTW, POS. So COG is above BTW. Units move into the label ("SOG kn", "XTE nm"); the side stays beside the number ("0.02 R"). With large text POS gets a row of its own, on one line if it fits. Where three columns can't hold the widest figure there are two, then one: a figure is never cut or made smaller than `DhruvaSizes.numeral`. Without a route: SOG, COG, POS in the same columns.
- **On its side** the time line, the route line and the figures are a column at the right, as high as the window, and the chart has all the height at its left. The slider, when open, is under the chart. The safety strips go across the top of the chart's part, as they do beside an open panel. The column scrolls if it is too high; the first row of figures is reached without scrolling.
- With a panel open on its side, while a place is picked or a mark placed, or while a route is drawn, the layout is as it is today.
- After Stop everything is as it is today without a route, with the open time bar.

**Unchanged:** the laptop, and every figure's meaning.

### First start (every window)

"First start" here: the engine's card is `noCharts`, and it was not closed.

1. **GPS, alone.** While the GPS strip has a button and the person has not answered, the card about charts waits. The strip says under its title "It shows where you are." and has two buttons: "Not now" and the one it has today. Any answer counts: Not now, or coming back from Android's question whatever was chosen.
2. **Looking.** GPS is on and there has never been a position: a strip "Looking for GPS. The first position can take a minute." After 20 s the card "Where do you sail?" comes too; the strip stays.
3. **Found.** At the first position the chart goes to the boat at `ChartScreen.fixZoom`, unless the person has moved the chart by hand or picked a place. Then the card says "No charts yet", the area's name, and its source and size, with "Download" and "All areas".
4. **No GPS.** After Not now or a refusal: the card "Where do you sail? Charts are offered for that place." with the field "Town, sea or country". It opens a page with the offline place search. A chosen place moves the chart there, and the card from 3 comes for that place. The GPS strip stays, as today, with Turn on only.
5. **Download** starts in the card: a bar, "3 of 6 MB", and Cancel. When it is done the chart zooms to where the new charts draw, and the card goes as today. No internet: "No internet. You need it only to get charts, not to use them." with "Try again" and "Add files". On mobile data, too little space, or any other answer from the server, Download opens the download page for that area, which has the words and choices for it.
6. **Which area:** of the areas whose box holds the place: not the world, not planning only; official first, then the smallest. None: "No charts to download here." with "Add files" and "All areas". An area that is not official says so as the Get charts list does.

Nothing goes to the network before Download is pressed: the list of areas comes with the app.

**Unchanged:** the card "No chart here" and its Get charts; the card gives way to a MOB, an alarm, a drawn route and so on, as today; × puts it away until the next start. A MOB press may ask for location as today.

## Global constraints

- Wide windows: every existing test that pumps one passes unedited, except for the first start.
- No safety strip folds, hides or is covered. MOB is whole and in view in every state, at 200 % text, on 640 × 360 on its side and 360 × 640 upright, with the GPS strip up. With the MOB strip up too, at 200 % text on 640 × 360, as good as today.
- Tap targets at least 40 × 40 px, 48 or more in Comfortable. No hard-coded sizes: new ones in `DhruvaSizes`, with both values.
- Numbers at least 40 px. No white at Night.
- Every new widget test runs in Compact and Comfortable; size tests also as Linux.
- No safety logic in Dart. No plugin named in app code.
- Buttons are one or two words. Use the texts above as they stand.
- Tests first. `flutter test -j 1`, only the affected files while working.

## Tasks

### Task 1: Figures in columns

**Files:** `app/lib/widgets/instrument_strip.dart`, `app/lib/theme.dart`, `app/test/instrument_strip_test.dart`; `app/lib/map/chart_screen.dart` only to pass the flag.

`InstrumentStrip` gets `columns` (bool, default false); the chart page passes `!isWide(context)`. With it, the cells stay children of one `Wrap` (the strips' layout measures the first row from it), each in a `SizedBox` of the column's width, worked out in a `LayoutBuilder` from the widest label and number (`TextPainter`, with the text scaler). The order is the one above, so SOG and COG stay the first two. Compact's fold button and the magnetic note stay. In `BearingMode.both` the same rule gives fewer columns where needed.

- [ ] Failing tests: left edges equal by column at 360, 411 and 800 wide; COG above BTW; unit in the label and R/L beside the number; POS on its own row at 200 %; no overflow and no number under 40 px over widths 240 to 860 in steps of 20, text 100 to 200 %, all three bearing modes, both sizes; wide unchanged.
- [ ] Code, tests pass, commit "Following: the figures stand in columns on a phone".

### Task 2: The time bar folds

**Files:** `app/lib/plugins/time_bar.dart`, `app/test/plugins/time_bar_test.dart`.

`TimeBar` gets `folded` (bool, default false) and `onFold` (`ValueChanged<bool>?`). Without `onFold` it is as today. With it, the first line is a button for the whole width with a chevron (key `timeBarFold`, tooltips "Change time" and "Hide slider", `expanded` for screen readers), and the slider's row shows only when not folded. Now stays its own button. Also `part` (`TimeBarPart.all`, `.line`, `.slider`), for the column on its side: `.line` is the gap lines and the time; `.slider` the slider's row.

- [ ] Failing tests: folded shows the time and no slider; a tap opens and folds; another time shows in the caution colour with Now while folded, and Now works without opening; gap lines show while folded; at 200 % on 360 nothing is cut; default unchanged; the two parts.
- [ ] Code, tests pass, commit "Time bar: it can fold to one line".

### Task 3: Following on the chart page

**Files:** `app/lib/map/chart_screen.dart`, `app/lib/theme.dart`, new `app/test/following_phone_test.dart`.

- `_timeBarOpen`, false whenever a route starts to be followed. Narrow and `_activeRoute != null`: the bar gets `folded`/`onFold`, in the page and as the panel's rider alike.
- `_figuresAtSide(context)`: `isOnItsSide`-like, as `panelTakesSide`, and a route is followed, no panel open, not placing, no edit, no area, no place pick, and the width leaves the chart `sideStripWidth` beside the column. Then `_SafetyStrips` gets `bottom` as a column at the right: new width `followColumnWidth` 358 / 300 (358 is the least that holds three figures across in Comfortable; the column also takes no padding from a cut-out at the left), and the strips go over the chart's part through the way that is there for a side panel (`besidePanel`, `stripsWidth`), with the MOB strip with them (`PageStrips.overChart` must answer true then too, see `_stripsOverChart` in `app.dart`). The page takes the width that is left and all the height under the strips; its buttons, messages and the lift follow by themselves. Keep the page's element when the layout changes: the chart's camera must survive turning the phone and opening a panel.
- The column: the time line (`TimeBarPart.line`), the route line, the figures, in one scroll view with the cue; the system's bar and cut-out at the right and foot kept clear. The slider part is under the chart where the time bar is today.
- [ ] Failing tests: shares of the chart at 411 × 914 and 914 × 411 (upright at least 64 %, on its side at least 52 % of the window's area (first 55 %; lowered so that all six figures show without scrolling: 52.3 % measured), 200 % upright at least 50 %); MOB whole and clear of every strip in all the states of the constraints; strips whole over the chart; opening and closing a panel and turning the phone keep centre and zoom; the slider under the chart; Stop brings back today's layout; MOB placing, edit, pick and area as today; the failure path: position lost while following on its side shows the strip and dashes, and the column stays.
- [ ] The tests `phone_panels_*`, `mob_*`, `safety_strips_over_pages`, `strips_small_window`, `large_text_chart`, `wide_layout`, `ui_size_screens` pass. A test whose expectation the design above changes is edited, with the reason in the commit.
- [ ] Commit "Following: more chart on a phone".

### Task 4: The area for a place, and its card

**Files:** new `app/lib/downloads/area_offer.dart`, new `app/lib/map/first_charts_card.dart`, new `app/lib/downloads/find_place_screen.dart`, tests for each; `app/packages/dhruva_fakes/` where a fake lacks something.

```dart
/// The area to offer at [p]; null when none.
ChartRegion? areaFor(List<ChartRegion> all, LatLng p);

/// What the card shows.
sealed class FirstCharts { }
class AskPlace extends FirstCharts { }               // Where do you sail?
class OfferArea extends FirstCharts { region; job; offline; }
class NoArea extends FirstCharts { }

class FirstChartsCard extends StatelessWidget { ... }  // look and sizes as NoChartCard
class AreaOfferController extends ChangeNotifier { ... } // loads the list, starts, follows and cancels the job
Future<PlaceDto?> findPlace(BuildContext context, EngineApi api); // the page, with MOB in its header
```

- [ ] Failing tests: official before smaller; smallest of the official; world and planning only never; crossing the date line; each card state at 320 to 860 wide and 200 % text, in both sizes; Download calls the engine once for two quick taps; offline and Try again; mobile data and other errors ask for the page; Cancel; a job that was already running for that area shows; a failure while it runs is said in the card; the newest search answer wins; nothing found.
- [ ] Code, tests pass, commit "First start: a card that offers the charts for a place".

### Task 5: First start on the chart page

**Files:** `app/lib/map/chart_screen.dart`, `app/lib/app.dart` if the strip needs it, `app/test/chart_card_test.dart`, `app/test/gps_start_test.dart`, new `app/test/first_start_test.dart`.

- [ ] Failing tests for every step 1 to 6 above, the 20 s with a fake clock, a position after a place was chosen (the chart stays, the card stays), a position after the chart was moved by hand, MOB in each state, the strip on a page over the chart, both window shapes, Linux.
- [ ] Code, tests pass, commit "First start: one question at a time, and the charts where you are".

### Task 6: Pictures and the guide

- [ ] The user guide's words about the first start and following, if it has any.
- [ ] Before and after from the Linux app at laptop size, and from the Android app on the emulator.
