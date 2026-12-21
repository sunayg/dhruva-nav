# Automatic chart groups, one per chart folder — design

Date: 2026-12-21. Status: draft, waiting for the user's answers. Issue #20.
Builds on chart groups and quilting
(`2026-12-20-chart-groups-and-quilting-design.md`, PR #5).

## Why

Today every chart group is made by hand. Most people already keep their
charts in one folder per source or area (KAPs, MBTiles packs, satellite
tiles) and then rebuild the same split by hand as groups. Dhruva should
make a group for each chart folder on its own, so switching sources works
with no setup. The user chose "by folder" as the basis.

Goals: groups appear with no setup; they follow the folders as those
change; hand-made groups keep working as today.
Non-goals: grouping by chart kind, scale or area; editing auto groups.
Anti-goals: hundreds of groups from one ENC download; a blank chart when a
folder goes away; anything near alarms or route following changing.

## What OpenCPN does (read from source)

OpenCPN commit `bf400eb` (2026-12-20). OpenCPN has no automatic groups:

- A group is only ever made by hand ("New Chart Group",
  `gui/src/options.cpp:9253-9269`), copied in the options dialog
  (`gui/src/options.cpp:8968-8973`) or loaded from the config file
  (`gui/src/navutil.cpp:1576-1616`). A search of the whole repository for
  `m_group_name =` and `GroupArray->Add` finds nothing else.
- After a chart scan, `ScrubGroupArray` drops group *elements* that no
  longer match any chart, but keeps the group, even if empty
  (`gui/src/ocpn_frame.cpp:4382-4425`).
- Switching to an empty group falls back to "All Active Charts" with a
  message (`gui/src/chcanv.cpp:1329-1332`, `1396-1402`).
- Keys 0-9 pick group 0-9 (`gui/src/chcanv.cpp:3030-3031`); a number past
  the last group means "All" (`gui/src/chcanv.cpp:1324`). Dhruva ignores
  such a key instead; this design keeps that.
- The canvas menu lists every group, with no limit
  (`gui/src/canvas_menu.cpp:604-616`).

So this is new ground for Dhruva, not a port.

## Approaches considered

1. **Derive auto groups from the folders and the chart scan, never store
   them.** Each scan rebuilds them. A folder that goes away takes its group
   with it, with nothing to clean up. **Chosen** (my call).
2. **Store them as ordinary groups and sync on each scan.** Rejected: the
   sync can go wrong (renamed folders, user edits overwritten), and group
   names are unique in the store, so an auto name could clash with a
   hand-made one.
3. **A one-off "Make groups from folders" button.** Rejected: the groups
   would not follow later folder changes, which the issue asks for.

## Design

### Which folders get a group
**[QUESTION 1 — see below]** Proposed:
- Each chart folder added in Settings gets a group.
- Each folder directly inside a chart folder that holds charts (at any
  depth below it) gets a group too. Never deeper than one level.
- If a chart folder has more than 10 such subfolders, it gets only its
  own group (my call). This stops a NOAA ENC download
  (`<CELL>/ENC_ROOT/<CELL>/<CELL>.000`, one folder per cell) or a
  `BSB_ROOT` of RNCs (one folder per chart) from making hundreds of groups.
- Only charts count; base maps do not. A folder that holds only base maps
  gets no group (base maps stay outside groups, as today).
- A group whose charts are exactly those of All charts, or of an auto
  group listed before it, is not made (my call). So one chart folder with
  no subfolders makes no group, and a folder whose charts all sit in one
  subfolder does not make two equal groups.

Each auto group is a group with one element: the folder path, no
exclusions. It uses the same membership rule as hand-made groups
(`quilt::in_group`, by path components).

### How auto groups update
- They are rebuilt every time a chart scan is installed: the first scan
  after start, `set_chart_dirs`, and any later rescan. Nothing about them
  is stored.
- A group's id is `auto:` plus the folder's normalised path (my call). It
  stays the same across restarts, so the active auto group can be saved
  like any other.
- At start, before the first scan ends, a saved active auto group is
  rebuilt from its id alone (it is just a folder path), so the right
  charts draw from the first tile.
- After a scan, if the active auto group is no longer made (folder
  removed, renamed, empty, unreadable, or now equal to All charts), the
  engine switches to All charts, saves that, and sends `ChartsChanged`.
  The chart screen says "Group KAP is gone: showing all charts" (my call).
  Never a blank chart.

### Next to hand-made groups
**[QUESTION 3 — see below]** Proposed:
- The group sheet and Settings → Chart groups show All charts, then the
  hand-made groups, then a section "From chart folders" with the auto
  groups.
- Auto groups cannot be renamed, edited or deleted one by one.
- One switch on the Chart groups screen, "Make a group for each chart
  folder", default on, turns them all off and on. It is a setting key
  (`chart_groups_auto`), not a new table (my call). Turning it off while
  an auto group is active switches to All charts.
- Each auto group has "Copy to my groups" (my call): it makes a hand-made
  group with the same folder, which can then be renamed and edited.
- A hand-made group may have the same name as an auto group; the section
  tells them apart (my call).

### The 0-9 keys
**[QUESTION 2 — see below]** Proposed: 0 is All charts; 1-9 go through
hand-made groups first, then auto groups, in list order. Groups past the
ninth are reached from the sheet only. Hand-made groups go first because
the user chose them and their keys then never shift when folders change.
On desktop (Compact), the sheet shows each group's key next to its name
(my call).

### Naming
- An auto group is named after its folder (last path part), e.g. `KAP`.
- If two auto groups would get the same name, each takes its parent's name
  in front, `Bahamas/KAP` and `Maine/KAP`, adding more parts until they
  differ (my call).
- A folder name that is not valid UTF-8 is shown with the usual
  replacement character (my call).

### Order
Auto groups follow the order of the chart folders in Settings; under each
chart folder, its own group comes first, then its subfolders by name
(my call).

### Failure cases
| Case | What happens |
|---|---|
| Chart folder missing or unreadable | Its scan error is shown as today; it makes no group; others still do. |
| Active auto group's folder gone | Switch to All charts, saved, with a message. |
| Folder renamed | A new group with a new id; the old one is gone (as above). |
| More than 10 subfolders with charts | Only the chart folder's own group. |
| Folder with only base maps | No group. |
| Same folder added twice, or one chart folder inside another | The scan already visits each real folder once; equal groups are dropped. |
| All charts of a group hidden | The group stays (same as hand-made groups); "No charts in X cover this area" shows when switching. |
| Unknown `auto:` id given to the engine | `InvalidInput`, as for an unknown hand-made id. |
| Save or delete called with an `auto:` id | `InvalidInput`. |

Auto groups only change which charts are drawn. Alarms, route following
and the Boat GPS rule do not look at groups and are not touched.

### Where the code goes (left mostly to the builder)
- `dhruva-charts`: a pure function that takes the chart folders and the
  scanned charts and returns the auto groups, with names and ids
  (my call: pure, so it is easy to test).
- `dhruva-engine`: keep the auto groups next to the catalog and rebuild on
  install. `set_active_chart_group`, `group_covers` and the restore at
  start must accept `auto:` ids; today they look ids up only in the store.
  New calls to list auto groups and to read or set the on/off switch.
- No change to the store schema or to `settings_screen.dart` (the
  navigation-basics build is changing both).
- Bridge shape, DTO fields and widget layout: the builder's choice.

## Tests

Rust, `dhruva-charts` (the pure function):
- one chart folder with KAP, MBTiles and satellite subfolders gives three
  subfolder groups;
- NOAA ENC layout and `BSB_ROOT` RNC layout with more than 10 subfolders
  give no subfolder groups;
- base-map-only folder gives no group;
- one folder, no subfolders, gives no group; folder with one subfolder
  gives one group;
- nested and duplicate chart folders give no equal groups;
- name clashes get the parent's name; order is stable.

Rust, `dhruva-engine`:
- the active auto group is saved and restored across a restart, and draws
  the right charts before the first scan ends;
- removing its folder (`set_chart_dirs`) switches to All charts, saves it
  and sends `ChartsChanged` (the failure path);
- turning the switch off while an auto group is active does the same;
- `save_chart_group` / `delete_chart_group` refuse `auto:` ids;
- `group_covers` works with `auto:` ids.

Flutter (both Compact and Comfortable, size tests also as Linux):
- the sheet lists hand-made groups, then "From chart folders";
- keys 1-9 follow that order; a key past the last group does nothing;
- the Chart groups screen shows auto groups with no Rename or Delete, the
  switch, and "Copy to my groups";
- the "group is gone" message.

## Questions for the user

1. Which folders?
2. Key order?
3. Renamable or not; one switch?

(Answers to be written in.)
