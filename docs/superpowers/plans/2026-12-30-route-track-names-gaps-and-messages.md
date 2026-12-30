# Route and track names, recording gaps, slim messages

Sunay picked items 12, 15, 19, 29 and 30 of the full app review on
2026-12-30, for 1.0. This is the plan. It builds on
`2026-12-30-simpler-routes-tracks-design.md`; where the two differ, this one
wins.

## What the person sees

- **Rename** is the first item under ⋯ for a route and for a track. The
  dialog's button says "Save". A blank name changes nothing. Renaming the
  route being followed keeps following it, at the same point.
- **New names.** A new route is named after the marks at its ends: "Mark 1
  to Fuel dock", "From Mark 1", "To Fuel dock", or "Mark 1 round trip". A mark
  counts when it is within 0.25 nm; MOB marks never do. With no mark:
  "Route 30 Dec 14:32", like "Mark 30 Dec 14:32". A name already in use gets
  " (2)", " (3)" and so on. A new track is "Track 30 Dec 14:32". Old routes and
  tracks keep their names.
- **Messages** are one slim line with the button beside the words. A long
  message wraps; it is never cut. On a phone the line stops short of the map
  buttons. It sits above the time bar, the bars under the chart, and the
  buttons and credit at the chart's bottom left. On a laptop it is only as wide
  as it needs to be, up to a limit. Buttons are a word or two: "Zoom",
  "Switch on". Safety strips are not messages and do not change.
- **Recording** says when nothing is being recorded: "Recording paused, no
  GPS", or "Recording paused, poor GPS" when positions come but are too rough
  to record (worse than 100 m). The dot is then a grey ring. The Tracks page
  says the same in the track's grey line.
- A track has a **gap** where more than 30 seconds were not recorded, for
  whatever reason (GPS lost, app closed). The gap is drawn as a gap, is not
  counted in the length, and is a new `trkseg` in a GPX export. Imported
  tracks with several segments are drawn with their gaps too. Tracks recorded
  before this keep their straight lines.
- After a man overboard: **"Resume Mark 1 to Fuel dock?"**, with Resume filled
  and Not now outlined.
- On the Routes page only the leg being sailed is **bold**. On the way to
  point 1 the boat is on no leg, so none is.

## Engine (Rust)

- `Store::append_point_in` decides the segment of a recorded point: the
  previous point's, or one more when their times are more than
  `TRACK_GAP_AFTER` (30 s) apart. The rule is on the stored points, so it also
  covers a restart and points the full queue dropped. Length is not added
  across a segment, here and everywhere a length is worked out (GPX import, a
  saved track, the backfill, draft tracks).
- `Engine::recording_paused()`: a track records and no fix that could be
  recorded has come for `POSITION_OLD_AFTER` (15 s), or none at all.
- `Engine::rename_route`, `rename_track`: trimmed, blank refused, `NotFound`
  for an unknown id. The followed route's and the suspended route's copies take
  the name without losing their place.
- `Engine::suggest_route_name(from, to, fallback)`.
- `recording_path` returns points with their time and segment. The bridge's
  `TrackPointDto` gets `segment`.
- The plugin API does not change: `track_thinned` still gives points only.

## App (Dart)

- `LiveTrack` keeps the segment of each point and starts a new one with the
  same 30 s rule, measured from the last fix that could be recorded (a boat at
  rest adds no points to the drawing, but it is not a gap).
- `TrackLayer` and `LiveTrackLayer` draw one line for each segment.
- The chart asks `recordingPaused()` again on each fix, on `positionOld` and
  when the GPS goes off or on.

## Tasks

1. Engine and bridge, tests first.
2. Messages, the resume question, the bold leg (needs nothing from 1).
3. Names, rename, the chip and the gaps in the app (after 1).
4. User guide where it names any of this. Review. PR.
