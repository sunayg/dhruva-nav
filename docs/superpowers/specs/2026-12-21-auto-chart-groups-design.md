# Automatic chart groups, one per chart folder — design

Date: 2026-12-21. Status: the user's answers (2026-12-21) are written in; reviewed once. Issue #20.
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
Decided by the user:
- Each chart folder gets a group: every folder in `chart_dirs()`, whether
  added in Settings or a default from `EngineConfig`.
- Each folder directly inside a chart folder that holds charts (at any
  depth below it) gets a group too. Never deeper than one level.
- If a chart folder has more than 10 such subfolders, it gets only its
  own group. This stops a NOAA ENC download
  (`<CELL>/ENC_ROOT/<CELL>/<CELL>.000`, one folder per cell) or a
  `BSB_ROOT` of RNCs (one folder per chart) from making hundreds of groups.

Rules that go with it (my calls):
- Only scanned charts count, hidden or not; base maps do not. A folder
  with no such chart (only base maps, empty, or reached only through a
  symlink, below) gets no group.
- Groups are not merged or dropped for showing the same charts as another
  group or as All charts. With one chart folder, the user gets one group
  equal to All charts. That is harmless, and it keeps "each chart folder
  gets a group" exactly as decided. Only the same path twice makes one
  group.
- Symlinks: the scan visits each real folder once (`walk` in
  `catalog.rs`, by `fs::canonicalize`), and a chart keeps the path of the
  chart folder that reached it first, in `chart_dirs()` order. Membership
  is by path (`quilt::in_group`, by path components, not resolving links).
  So a chart belongs to the first folder that reaches it. A later folder
  that reaches the same charts only through a link gets fewer charts, or
  none and so no group.

Each auto group is a group with one element: the folder path, no
exclusions, so it uses the same membership rule as hand-made groups.

### How auto groups update
- They are rebuilt every time a chart scan is installed: the first scan
  after start, `set_chart_dirs`, and any later rescan. The rebuild and the
  check of the active group (below) happen in the same `install`, so
  tiles never draw with a stale group. Nothing about them is stored.
- A group's id is `auto:` plus the folder's normalised path (my call). It
  stays the same across restarts, so the active auto group is saved under
  the existing `chart_group_active` key like any other. A path that is not
  valid UTF-8 is carried lossily, as paths already are over the bridge.
- At start the chart set is empty until the first scan ends, so nothing
  draws either way. Meanwhile the engine keeps a saved `auto:` id as the
  active group, with the folder's last part as its name, so the group
  button shows the right name from the start (today `_readGroups` in
  `chart_screen.dart` shows any id not in the list as All charts). If the
  switch is off, a saved `auto:` id is ignored and All charts is active.
- After a scan, the engine checks the active auto group:
  - **Gone for good**: the folder left `chart_dirs()`, or it scanned
    with no error and holds no chart, or it is a subfolder now cut by the
    more-than-10 rule. The engine switches to All charts, saves that, and
    sends `ChartsChanged`.
  - **Not readable just now**: the scan reported an error for that folder
    or a folder above it (an unmounted card, Android before all-files
    access). The engine shows All charts but keeps the saved id, and
    tells the app which group is waiting (a new call; shape left to the
    builder). When a later scan finds the folder again, the group comes
    back.
  - Either way the chart is never blank because of a group.
- Locks: `install` runs under `charts` only (in `first_scan`, on its own
  thread). Like the other group calls, saving the fallback takes `core`
  (the store) before `charts`, or happens after `charts` is let go. If the
  save fails, the switch to All charts still happens in memory and the
  error goes into `chart_errors()` (my call).
- The app learns of it from `ChartsChanged` (no payload). The chart
  screen compares the active id before and after. If an auto group went
  away, it says "Group KAP is gone: showing all charts" (my call). If the
  folder is only unreadable, it says "Group KAP can't be read: showing all
  charts".

### Next to hand-made groups
Decided by the user:
- The group sheet and Settings → Chart groups show All charts, then the
  hand-made groups, then a section "From chart folders" with the auto
  groups.
- Auto groups cannot be renamed, edited or deleted one by one.
- One switch on the Chart groups screen, "Make a group for each chart
  folder", default on, turns them all off and on. It is a setting key
  (`chart_groups_auto`), not a new table (my call). Turning it off while
  an auto group is active switches to All charts and saves that (my call).
- Each auto group has "Copy to my groups": it makes a hand-made group with
  the same folder, which can then be renamed and edited. Hand-made names
  are unique ignoring case (`store.rs`), so if the name is taken the copy
  is called "KAP 2", "KAP 3" and so on (my call).
- A hand-made group may have the same name as an auto group; the section
  tells them apart (my call).

### The 0-9 keys
Decided by the user: 0 is All charts; 1-9 go through hand-made groups
first, then auto groups, in list order. Groups past the ninth are reached
from the sheet only. A key past the last group does nothing, as today.
Hand-made groups go first because the user chose them, and their keys
never shift when folders change.
On Linux, where the keys work, the sheet shows each group's key next to
its name, in both Compact and Comfortable (my call).

### Groups with no chart in view — open: user deciding
This applies to all groups, hand-made and automatic. OpenCPN lists every
group in its "Chart Groups" menu, with no check of the view
(`gui/src/canvas_menu.cpp:604-616`), and keys 0-9 switch with no view
check either (`gui/src/chcanv.cpp:3030-3031`). Only its chart bar
(the "piano") follows the view, and that lists charts, not groups.
The two choices:
- **Hide** groups with no chart at the view centre from the group sheet
  (All charts always shows).
- **Show them greyed** with "No charts here", still pickable.
  Recommended: key numbers stay fixed while panning, and a group can be
  picked before panning to its area.
Either way the 0-9 keys keep their fixed order, and the active group never
changes on its own because of the view; "No charts in X cover this area"
stays as today. The check reuses `group_covers` at the view centre.

### Naming
- An auto group is named after its folder (last path part), e.g. `KAP`.
  A folder with no last part (a drive root, `/`) is named by its full
  path (my call).
- If two auto groups would get the same name, each takes its parent's name
  in front, `Bahamas/KAP` and `Maine/KAP`, adding more parts until they
  differ (my call).
- A folder name that is not valid UTF-8 is shown with the usual
  replacement character (my call).

### Order
Auto groups follow the order of the chart folders in `chart_dirs()`;
under each chart folder, its own group comes first, then its subfolders
by name (my call).

### Failure cases
| Case | What happens |
|---|---|
| Chart folder missing or unreadable | Its scan error is shown as today; it makes no group; others still do. |
| Active auto group's folder removed from the chart folders, or empty | Switch to All charts, saved, with a message. |
| Active auto group's folder unreadable just now | Show All charts, keep the saved choice, with a message; the group returns when the folder can be read. |
| Saving the fallback fails | All charts is still shown; the error shows with the chart errors. |
| Folder renamed | A new group with a new id; the old one is gone (as above). |
| More than 10 subfolders with charts | Only the chart folder's own group. |
| Folder with only base maps | No group. |
| Same folder added twice | One group. |
| A chart folder reached again through a symlink | Its charts belong to the first folder; the later one gets fewer or no charts, and no group if none. |
| All charts of a group hidden | The group stays (same as hand-made groups); "No charts in X cover this area" shows when switching. |
| "Copy to my groups" when the name is taken | The copy gets "KAP 2" and so on. |
| Unknown `auto:` id given to the engine | `InvalidInput`, as for an unknown hand-made id. |
| Save or delete called with an `auto:` id | `InvalidInput`. |

Auto groups only change which charts are drawn. Alarms, route following
and the Boat GPS rule do not look at groups and are not touched.

### Where the code goes (left mostly to the builder)
- `dhruva-charts`: a pure function that takes the chart folders and the
  scanned charts (with the scan's folder errors) and returns the auto
  groups, with names and ids (my call: pure, so it is easy to test).
- `dhruva-engine`: keep the auto groups next to the catalog and rebuild on
  install. `set_active_chart_group`, `group_covers` and the restore in
  `open` must accept `auto:` ids; today they look ids up only in the
  store. New calls to list auto groups and to read or set the switch.
- No change to the store schema or to `settings_screen.dart` (the
  navigation-basics build is changing both).
- Bridge shape, DTO fields and widget layout: the builder's choice.

## Tests

Rust, `dhruva-charts` (the pure function):
- one chart folder with KAP, MBTiles and satellite subfolders gives the
  folder's group plus three subfolder groups;
- NOAA ENC layout and `BSB_ROOT` RNC layout with more than 10 subfolders
  give only the chart folder's group; exactly 10 give all of them;
- base-map-only folder and empty folder give no group;
- one folder with no subfolders gives one group;
- the same folder twice gives one group; a folder reached again through a
  symlink gets no group;
- name clashes get the parent's name; a root folder gets its full path;
  order is stable.

Rust, `dhruva-engine`:
- the active auto group is saved and restored across a restart: its name
  is known before the first scan ends, and the first scan draws its
  charts only;
- removing its folder (`set_chart_dirs`) switches to All charts, saves it
  and sends `ChartsChanged`;
- an unreadable folder shows All charts but keeps the saved id; a later
  scan that reads it brings the group back;
- a failing store save during the fallback still shows All charts and
  reports the error;
- turning the switch off while an auto group is active switches to All
  charts; with the switch off, a saved `auto:` id is ignored at start;
- `save_chart_group` / `delete_chart_group` refuse `auto:` ids;
- "Copy to my groups" with a taken name gets "KAP 2";
- `group_covers` works with `auto:` ids.

Flutter (both Compact and Comfortable, size tests also as Linux):
- the sheet lists hand-made groups, then "From chart folders";
- keys 1-9 follow that order; a key past the last group does nothing;
- key hints show on Linux in both sizes;
- the Chart groups screen shows auto groups with no Rename or Delete, the
  switch, and "Copy to my groups";
- the "group is gone" and "can't be read" messages, from a
  `ChartsChanged` that changes the active id.

## Decided by the user (2026-12-21)

1. Folders: each chart folder in Settings, plus each folder directly
   inside it that holds charts; more than 10 such subfolders means only
   the chart folder's own group.
2. Keys: 0 is All charts, 1-9 hand-made groups first, then auto groups;
   the rest from the list.
3. Auto groups in their own section, "From chart folders"; not renamed or
   deleted one by one; one switch, on by default; "Copy to my groups"
   makes an editable copy.
