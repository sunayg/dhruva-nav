# MOB alarm: cause and Silence block — plan

Design: `docs/superpowers/specs/2026-12-27-mob-alarm-cause-design.md`
(option B, approved 2026-12-27). Issue #164. Mocks:
`docs/superpowers/specs/2026-12-27-mob-alarm-cause-mocks.html`.

Dart only. No engine or bridge change. Write each failing test first.
Run tests one file at a time: `flutter test -j 1 test/<file>` in `app/`.
Every UI test runs in Comfortable, Compact and Linux (Auto), and in Day,
Dusk and Night where colour matters.

## Task 1: sizes (`app/lib/theme.dart`)

- Add `mobArrowSounding` (Comfortable 112, Compact 96) and `mobFigure`
  (Comfortable 48, Compact 40) to `DhruvaSizes`, with `copyWith`/`lerp`
  /`==`/`hashCode` like the other fields.
- Comfortable `mobArrow` 200 → 140 (Compact stays 140).
- Test: the values, and `mobFigure >= 40` in both sizes.

## Task 2: words per cause (`app/lib/mob/mob_text.dart`, `mob_watch.dart`)

Pure functions, unit-tested in a new `app/test/mob_text_test.dart`.

- `enum MobAlarmCause { monitorLost, stateLost, gpsLost, poorAccuracy, secondMark, press }`
  in that order: the first that applies wins.
- `MobAlarmCause? mobAlarmCause(MobWatch mob)`: null when nothing sounds.
  It sounds when `mob.alarmSounding` (new getter on `MobWatch`:
  `state.active && (state.sounding || (monitorLost && !_lostAcked))`, the
  same test `_syncSound` uses; make `_syncSound` use it).
  - monitorLost: `mob.monitorLost && !_lostAcked`.
  - The others from unacknowledged causes in `state.causes`:
    stateLost, gpsLost, poorAccuracy; press with `marks.length > 1` is
    secondMark, else press.
- `({String title, String line}) mobCauseText(MobAlarmCause c, MobStateDto s)`:
  the block's words, from the design table. Poor accuracy uses the cause's
  `accuracyM` rounded ("Numbers may be off by about 85 m."); with no value,
  "Numbers may be wrong.". Second mark uses the target's number.
- `({String title, String body}) mobNotificationText(MobAlarmCause c, MobStateDto s)`:
  the notification words, from the design table ("MOB 1 marked" uses the
  target's number).
- `mobReason(s)` keeps its name but returns the notification text as one
  string, `'$title\n$body'`, for the hub (see Task 3). `_syncSound` passes
  `mobNotificationText` for `mobAlarmCause(this)`; monitor lost uses its row.
  Remove the "MAN OVERBOARD — …" header suffixes.
- Tests: every row of the table; two causes at once (press + GPS lost →
  GPS LOST; state lost + GPS lost → SAVED MOB LOST; monitor lost wins over
  all); acknowledged causes don't count; second mark vs first press; null
  when silenced.

## Task 3: notification (`app/lib/anchor/alarm_service.dart`)

- `alarmNotificationFor(AlarmKind.mob, reason)`: split `reason` at the
  first `\n` into title and body. No `\n`: title "MAN OVERBOARD", body
  the reason. Empty reason: today's text. Drop `mobAlarmBody` if nothing
  else uses it.
- A `_silenceAction` with the same `stopActionId` and label "Silence",
  used only by `_mobAlarmDetails`. Channel id unchanged. `stopTapKind`
  unchanged (it keys on the action id).
- Tests in `alarm_service_test.dart`: MOB title/body from the reason; the
  fallbacks; the MOB action label is Silence and the anchor's is Stop;
  the action ids match `stopActionId`.

## Task 4: the MOB screen (`app/lib/mob/mob_screen.dart`)

`MobScreen` picks one of two layouts from `mobAlarmCause(mob)`.

**Sounding** (cause not null):
- Header as now; title is always "MAN OVERBOARD".
- Body (not scrolling if it fits; a `ListView` if the window is too short,
  so nothing overflows): the error line if any, the arrow at
  `mobArrowSounding` (dimmed while GPS is lost), then bearing and
  distance as two rows (`_FigureRow`: label left, number right at
  `mobFigure`, dimmed while GPS is lost). Bearing shows every
  `mobBearingLines` line.
- Pinned at the foot: the alarm block, key `mobAlarmBlock`: a border of
  `noteBorder` in `alarmText`, radius `noticeRadius`, padding `gap`;
  title (key `mobAlarmCause`, `headlineSmall` w900), line (`titleMedium`),
  then Silence (key `mobSilenceButton`), full width, `alarmButton` high.
- Silence is filled: `_Look.silence`: background `alarmButtonBackground`
  by Day and Dusk; at Night (`alarmButtonBackground == alarmBackground`)
  background `alarmText` and text `alarmBackground`. Simplest: add
  `alarmSilenceBackground`/`alarmSilenceText` to `DhruvaColors` (Day white
  / `#B00000`, Dusk `#E0C48A` / `#8E1010`, Night `#FF2020` / black).
- No Chart, no Clear, no drift line, no target choice, no place-by-hand,
  no elapsed, no notices list in this layout (the cause is in the block;
  the error line stays).

**Silenced** (cause null): today's screen with these changes:
- Pinned at the foot: Chart only (key `mobChartButton`), full width,
  `alarmButton` high, outlined (background `alarmBackground`, text and
  border `alarmText`). No Silence button.
- Figures: bearing and distance as the same two rows, then elapsed as a
  third row (`mobFigure`). Arrow at `mobArrow`.
- Order: notices, error, arrow, "North up", rows, position, place by hand,
  target choice, drift line, Clear (hold + confirm) and the space after it,
  as today.

**Short and wide** (`MediaQuery` width > height and `isShortScreen`):
two columns in both layouts. Left: header title and the body. Right
(width `sideStripWidth`): the MOB button at the top, the block (sounding)
or Chart (silenced) at the bottom. The left column scrolls when needed.

The MOB button stays at the top right in every layout, far from Silence.

## Task 5: existing tests

Tests that tap `mobChartButton` while the alarm sounds must first tap
Silence (or raise a silenced state): `mob_screen_test.dart`,
`ui_size_screens_test.dart`, `data_store_strip_test.dart`,
`data_strip_top_test.dart`, `marks_screen_test.dart`,
`mob_strip_beside_test.dart`, `strips_small_window_test.dart`,
`helpers/strips_beside.dart`. Keep what each test checks; change only
how it gets to the chart. Tests that check the header text, the notices
list or Clear while sounding move to the silenced layout or check the
block instead. Don't drop a test's safety check.

## Task 6: new screen tests (`app/test/mob_alarm_block_test.dart`)

For Comfortable, Compact and Linux, and Day, Dusk and Night:
- Each cause: the block shows its title and line; Silence 56 px high and
  full width of the block; no Chart and no Clear while sounding.
- Silence: block gone, Chart shown, no Silence; a GPS-lost notice stays.
- A new cause after Silence brings the block back.
- A failed silence (fake throws): the error shows and the block stays.
- Fit: 360×640 Android Comfortable and 640×360 Linux Compact, sounding,
  each cause: block, Silence, bearing and distance all inside the screen
  with no scrolling (`tester.getRect` within the view); no overflow.
  Silenced at 360×640: bearing and distance in view with the GPS notice.
- Night: no `Color(0xFFFFFFFF)` in any `Text`, `DecoratedBox`, `Material`
  or button style under `mobScreen`.
- The MOB button stays at the top right; Silence's top is below the
  middle of the screen (portrait).

## Task 7: checks and review

- `flutter analyze`, `dart format --set-exit-if-changed lib test`, then
  the changed and new test files one at a time.
- A whole-branch review. Sev 1–2 findings get fixed; Sev 3 become issues.
- No Android build is needed (no build files change); CI covers it.
