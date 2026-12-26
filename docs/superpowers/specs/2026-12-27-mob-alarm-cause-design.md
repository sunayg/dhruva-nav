# MOB alarm: say why, make Silence plain — design

Date: 2026-12-27. Status: option B ("alarm block") picked by the user
(2026-12-27). Issue #164 (Sev 2, Release 0). Mocks:
`2026-12-27-mob-alarm-cause-mocks.html` (option B).

## Why

A phone test of a MOB found two problems. Silence gets lost, and the
alarm doesn't say what it is for. A first-time user in a real emergency
should not have to hunt for either.

Today:
- Silence and Chart share one style, side by side at the bottom. By day
  both are white; at night both are black with a red outline.
- The cause is a long suffix on the header (`mobReason`: "MAN OVERBOARD —
  POOR GPS ACCURACY"). On a 360 px phone it wraps beside the MOB button.
  A second press has no cause of its own and reads like the first. A lost
  monitor sounds, but the header still says "MAN OVERBOARD".
- The screen looks the same sounding and silenced. Silence stays after
  it has done its job.
- On 360×640 in Comfortable, bearing and distance are below the fold
  while the alarm sounds (header ~88 px, drift line ~56, arrow 200, then
  64 px figures one per row, under the pinned buttons).
- The notification ignores the reason (`alarmNotificationFor` uses the
  constant `mobAlarmBody`): always "MAN OVERBOARD" / "Man overboard — tap
  to open". Its button says Stop, the screen says Silence.

## The design

### While it sounds

From the top:
1. The header as now: "MAN OVERBOARD" and the hold-to-mark MOB button.
2. A smaller arrow (new `DhruvaSizes.mobArrowSounding`: Comfortable 112,
   Compact 96).
3. Bearing and distance on two rows, label left, number right, at
   `mobFigure` (new; Comfortable 48, Compact 40, never under 40). Dimmed
   while GPS is lost, as now.
4. The alarm block, pinned at the foot and never scrolled away: a
   bordered box with the cause title, one line on what it means, and
   Silence under it, full width, 56 px, filled.

Chart, Clear MOB, the drift line and target choice wait until it is
silenced. That leaves one button to tap and keeps Clear away from a
panicked hand. Hiding Chart also closes a gap: the strip on the chart
has no Silence.

Fit on 360×640 Comfortable: header ~88 + arrow 112 + two rows ~120 +
block ~170 ≈ 490 of ~540 px. Nothing scrolls.

### After Silence

The block goes. The screen is the guidance screen: header, notices
(GPS lost or poor still show as today's notice lines), arrow, the same two
rows, elapsed, target choice, drift line, then Clear MOB (1 s hold and
confirm) at the end of the scroll. Chart is pinned at the foot, full
width, outlined. No Silence button. On phones the arrow here is 140 px
(Compact's existing `mobArrow`; Comfortable's `mobArrow` drops from 200 to
140) so bearing and distance stay in view with a GPS notice showing.

A new unacknowledged cause brings the block back, as the full screen
comes back today.

### Short landscape (e.g. 640×360)

Two columns: guidance (header, arrow, rows) on the left; the MOB button
top right and the block (or Chart, once silenced) bottom right. Use the
existing short-screen test (`isShortScreen`) and width to pick it.

### Words per cause

| Cause | Block title | Block line | Notification title | Notification body |
| --- | --- | --- | --- | --- |
| Press | MOB MARKED | Keep pointing at them. | MAN OVERBOARD | MOB 1 marked. Tap to open. |
| Second mark | MOB 2 MARKED | The arrow now points to MOB 2. | MAN OVERBOARD — MOB 2 | Second mark made. Tap to open. |
| GPS lost | GPS LOST | Arrow and numbers are from the last fix. | MAN OVERBOARD — GPS LOST | Numbers are from the last fix. Tap to open. |
| Poor accuracy | GPS POOR | Numbers may be off by about N m. | MAN OVERBOARD — GPS POOR | Numbers may be off by about N m. Tap to open. |
| Saved state lost | SAVED MOB LOST | Mark again if still needed. | MAN OVERBOARD — SAVED MOB LOST | Mark again if still needed. Tap to open. |
| Monitor lost | MOB NOT MONITORED | Restart Dhruva. | MAN OVERBOARD — NOT MONITORED | Restart Dhruva. Tap to open. |

N is the cause's `accuracyM`, rounded. "Second mark" is Press unacknowledged
with more than one mark; the mark number is the target's.

If two causes sound at once, the block names the first in this order:
monitor lost, saved MOB lost, GPS lost, GPS poor, a mark. The others
still show as notices. The header no longer carries a suffix.

### Colours

Silence is filled: Day white with red text, Dusk sand with dark red,
Night `#FF2020` with black text. Chart and the block's border are
outlined in the text colour. No white at night. The notification is drawn
by Android in the phone's own theme; Dhruva can't colour it.

### Notification

`alarmNotificationFor` takes the title and body from the cause (the
reason already reaches it through `updateAlarm`). The MOB alarm
notification's action reads Silence; the anchor alarm keeps Stop. The
action id stays the same, and so does the channel, since sound and
vibration don't change. After Silence the alarm notification goes, as
today.

## What doesn't change

- No engine change. Causes, sounding and silence stay in Rust; Dart only
  picks words and layout from `MobStateDto`.
- The MOB button stays hold-to-mark at the top right; Silence stays at the
  bottom, far from it.
- Safety strips and the SIMULATOR banner as today.

## Files

- `app/lib/mob/mob_screen.dart`: the block, two-row figures, Chart after
  Silence, landscape columns.
- `app/lib/mob/mob_text.dart` / `mob_watch.dart`: cause title, line and
  order; `mobReason` becomes the notification title.
- `app/lib/anchor/alarm_service.dart`: MOB notification text and the
  Silence action.
- `app/lib/theme.dart`: `mobArrowSounding`, `mobFigure`, Comfortable
  `mobArrow` 140.

## Tests

- Each cause: block title and line while sounding; block gone and Chart
  shown after Silence; Silence absent after Silence.
- Two causes at once: the order above.
- Fit: at 360×640 Comfortable (Android) and 640×360 Compact (Linux),
  while sounding, the cause, Silence, bearing and distance are all on
  screen with no scroll; Silence is 56 px.
- Night: no white in the MOB screen.
- Notification: title and body per cause; the MOB action says Silence,
  the anchor action still says Stop; a Silence tap silences (failure path:
  a failed silence shows the error and the block stays).
