# GRIB files in Routing: plan

Design: `../specs/2027-01-01-grib-files-in-routing-design.md`. Approved by
Sunay 2027-01-01, one file at a time. Failing test first in each task. Sonnet writes the code;
Opus reviews each task.

Waits for, in this order: nav PR 404 and routing PR 24 (the "no forecast"
block), the removal of Routing's hidden forecast copies, and the app part of
"Show the route's own weather". G1, G3 and G4 can start at once.

## App repository (one PR)

- **G1 Library.** Move `grib` from dhruva-weather to `libs/dhruva-grib` with
  its fixtures, fuzz target and README, and the grid conversion from
  `grids.rs`. Own CI step: tests and a `wasm32-wasip2` build. Tests: the
  moved ones pass unchanged.
- **G2** Dropped: no `pick-files`.

## dhruva-weather (one PR)

- **G3** Use the library and delete its own copy. Nothing a person sees
  changes. Tests: the existing ones.

## dhruva-routing (one PR)

- **G4 Files kept.** Read, keep, list, remove, let go when ended, no room,
  same file twice, damaged copy, stop half way through a write.
- **G5 Publish.** At opening, at start and before a run; remove on Remove.
  Tests: store emptied, field dropped for room, over the limits, plugin
  restarted with its fields still there.
- **G6 Job and messages.** Every row of the design's table, cancel, a run in progress.
- **G7 Panel.** Open file on the plan and the Wind page, Your files, file
  names in the Wind row, the list and "Wind used". Tests: both sizes' row
  limits (6 cells), long file names, no weather plugin, with offers, a used
  file removed, every new text in the catalogue.

## Checks before merging

- Real files: NOAA GFS (GRIB2), a Saildocs reply, an ECMWF open-data file, a
  GRIB1 file, a currents file, each opened with no weather plugin and routed.
- The same file opened in Weather and in Routing gives the same route.
- Linux app and the Android emulator: pick one, then another, from Downloads
  and from a cloud folder, restart, remove, update the plugin. Before and
  after pictures of phone and laptop.
- Time and memory to open a 20 MB file on the emulator.
