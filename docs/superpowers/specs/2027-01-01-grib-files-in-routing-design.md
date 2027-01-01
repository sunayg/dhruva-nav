# GRIB files in Routing: design

Status: **waiting for Sunay's yes.** Nothing is built.
Prototype: https://claude.ai/artifact/LDV2Jcq1qoL3pTSNwkJr5F

## 1. What and why

Sunay, 2027-01-01, for 1.0: "The idea behind it being independent was that
it can load a [GRIB] file directly from a file picker even when there is no
weather plugin and then run its computations."

A sailor picks one or more GRIB files inside Routing, and Routing finds
routes with them, with or without a weather plugin. They see which forecast
a route uses and can remove the files. This replaces §4.2 of the routing
design of 2026-12-22 ("no GRIB reader of its own").

Not goals: downloading in Routing; a forecast browser in Routing; joining
several files into one longer forecast; changing the weather plugin's
screens; typing a path; opening a file from another app.

## 2. What the person sees

**Open file** is in two places:

- **On the plan**, in the block that shows when the wind does not do for the
  trip. With no weather plugin it is the main button, beside Set by hand.
  With offers from a weather plugin, Download stays the main button and
  Open file comes under it.
- **On the Wind page**, always.

It opens the system's own file window. One or many files can be picked.

After that:

- The plan uses the file at once. The Wind row names the model and the file:
  "GFS / gfs-rhode-island.grb2, 5 h old, ends Sun 3 Jan 12:00". If the file
  names no model, its file name is the title.
- The Wind page lists files with the other forecasts. Any of them can be
  picked.
- Under that, **Your files** opens a page with each file, what is in it,
  when it ends, and Remove.
- A route's details say the same under "Wind used".
- The file's wind is drawn on the chart as any route's forecast is (thread
  "Show the route's own weather").

Routing does not start the search by itself.

### Which forecast is used

- Just opened: that file, because the person chose it. Of several, the one
  that does most of the trip; a tie goes to the newest run.
- Otherwise the rule of today: the person's pick, else the newest run that
  covers the start at the leaving time. Files count like any forecast.
- Waves and currents come from the wind's own file if it has them, else from
  the newest forecast that covers the trip, file or not (as today).

### When a file is not what was needed

| File | What happens | Text |
|---|---|---|
| Ends before arrival, or covers part | Used; the plan's warning names it | "gfs-tonight.grb2 ends Fri 1 Jan 18:00, before you arrive" |
| Does not cover the start | Kept, for another trip | "biscay.grb2 does not cover your start" |
| Only waves or only currents | Kept, and used with any wind | "waves.grb2 has only waves. Open one with wind too." With a wind: "… Used with the wind you picked." |
| None of the three, or wind at other heights only | Not opened | "rain.grb2 has no wind at 10 m, waves or currents. Not opened." |
| Already ended | Not opened | "last-week.grb2 ended Tue 29 Dec. Not opened." |
| Damaged, or not GRIB | Not opened | "damaged.grb2 is damaged, or not a GRIB file. Not opened." |
| Some of it cannot be read | Opened with the rest | "3 of 40 parts of gfs.grb2 can't be read." |
| Too big | Not opened | "world.grb2 is too big. 48 MB is the most." |
| No room left | Not opened | "No room for gfs.grb2. Remove a file first." |

With several files, each that failed gets its line and the others open. The
same file picked twice is opened once. Opening runs as a job with progress;
while a route is being found, Open file is off with the reason.

### Keeping and removing

- Routing keeps its own copy of what it needs (wind at 10 m, waves,
  currents), so the file may be moved or deleted afterwards. It survives a
  restart of the app and an update of the plugin.
- Remove takes the copy out of Routing, the chart and the lists at once. The
  sailor's own file stays, so there is no question first. Routes already
  found stay; they say their forecast is gone. If the plan used it, the plan
  goes back to the rule above, or says there is no wind.
- A file that has ended is let go by itself: no trip can leave in the past.
- Deleting a forecast in a weather plugin never touches these files, and the
  other way round.

## 3. Ways considered

**Where the reader lives.** A GRIB reader (GRIB1 and 2, six packings,
fuzzed, no panics, bounded memory) exists in the dhruva-weather repository.

| Way | For | Against |
|---|---|---|
| **A. Move it to dhruva-nav as a library, built into each plugin (recommended)** | One reader, one set of fixes; both plugins already build against dhruva-nav; neither needs the other | The weather plugin must move to it too |
| B. Routing builds against the weather repository | Least work | Ties one plugin's source to another's |
| C. Copy it into Routing | No moves | Two copies to keep fixed |
| D. The app reads GRIB for plugins | No reader in plugins | A large API part just before the freeze; the app would know about forecasts |

A is a library at build time only. Each plugin carries its own compiled
copy, so either can be updated, stopped or missing. It goes in
`libs/dhruva-grib`, its own workspace, GPL-3.0-or-later. The engine and app
never link it, so `check-plugin-independence.sh` stays as it is. It takes
the `grib` crate and the part of the weather plugin's `grids.rs` that turns
a file into even grids (the 180° seam, world grids).

**Keeping it private or publishing it.** Routing publishes each opened file
to the field store as its own field. Then the chart draws it, and the code
that lists, picks and reads forecasts works as it is. Reading straight from
Routing's folder would need a second path for everything and could not be
drawn.

## 4. Plugin API

One addition, before the freeze, to `interface files`:

```wit
/// Asks the user to pick one or more files, at most `most` (1 to 8).
/// Empty if the user cancels.
pick-files: func(title: string, extensions: list<string>, most: u32)
    -> result<list<picked-file>, host-error>;
```

- Same permission (`files`), same rules as `pick-file`: only after a press or
  through the strip, one picker at a time, none while an alarm sounds.
- A plugin may hold 8 picked files open instead of 4.
- More picked than `most`: nothing is opened, and the app says "Pick at most
  8 files." A file with another ending is named and left out; the rest go on.
- `pick-file` stays.

Plugins built before it still load. It should go into the same alpha as the
`supply` addition (nav PR 404), so plugins are rebuilt once. Without it
everything here still works, one file for each press.

Manifest of Routing: `fields_publish` ("Draws the files you open"),
`files = "Your boat's polar file and GRIB files"`, `storage_mib` 64 to 256.
The person is asked about the new permission when updating.

## 5. Safety and limits

- No internet and no AI. Nothing here touches alarms, the chart's own
  drawing or route following. "Not for primary navigation" stays.
- A file is untrusted input: the reader's bounds hold (48 MB a file, 64 MB
  once unpacked, the point limits), and a crash cannot take the app with it.
- Published data stays under the store's limits (64 MiB a plugin on Android,
  128 MiB elsewhere). The store may drop a field that is not shown, and it is
  empty after an app start: Routing publishes again from its copy at start
  and before a run.
- A write is made under a new name and then listed, so a stop half way
  leaves what was there.

## 6. Left to the builder

File names and format of the copies, hints for row layout, the wording of
progress. If the "too big" figures turn out lower on a phone, the text gives
the true one.
