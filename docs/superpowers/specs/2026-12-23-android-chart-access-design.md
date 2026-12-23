<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Charts on Android without All files access: design

Status: approved 2026-12-23, with the decisions below. Plan:
`docs/superpowers/plans/2026-12-23-android-chart-access.md`. Issue #81.

## Decisions

1. **One storage path for every Android build** (GitHub, Play, F-Droid):
   the app's Charts folder, filled by Import or a USB copy. No build keeps
   All files access. v0.1.0 users import their charts once; the chart list
   names any folder it can no longer read and offers Import.
2. **Uninstalling deletes imported charts.** This is accepted. The user
   guide says so and suggests keeping the originals.
3. **Importing never deletes the user's files.** Before copying, Dhruva
   shows the size and the free space.

Sources were read on 2026-12-23. Where a line is our own reading and not
the page's words, it says "our reading".

## The problem

Google Play allows `MANAGE_EXTERNAL_STORAGE` (All files access) only for
file managers, backup tools, antivirus and a few more. A chart plotter is
not one of them, so a Play build that asks for it will be refused
(publishing plan, "All files access").

## How charts open on Android today

- **Adding a folder.** `settings_screen.dart` first asks for All files
  access (`MANAGE_EXTERNAL_STORAGE` on API 30+, `READ_EXTERNAL_STORAGE`
  on API 26–29, with `requestLegacyExternalStorage` for API 29). Then
  `settings_platform.dart` calls the deprecated
  `FilePicker.getDirectoryPath`, which turns the picked tree into a plain
  path. It returns null for an SD card or USB drive; the user must then
  type the path.
- **Reading.** The engine stores the path and reads everything through
  `std::fs` by path:
  - `catalog.rs`: `read_dir`, `metadata` (the folder walk);
  - `bsb.rs`: `File::open` through a pool of 48 open files;
  - `mbtiles.rs`: `File::open`, then SQLite `open_with_flags` on the path;
  - `dhruva-s57`: `fs::read` of each cell, `read_dir` for update files;
  - `dhruva-cm93`: `read_dir` for the dictionaries, `File::open` per cell;
  - `basemap_shp.rs`, `basemap_gshhs.rs`: `File::open`.
  No reader uses mmap.
- **Without the permission.** Since Android 11 an app cannot read
  non-media files in shared storage by path, and cannot read another
  app's `Android/data` folder at all.
  [Android 11 storage](https://developer.android.com/about/versions/11/privacy/storage),
  [use cases](https://developer.android.com/training/data-storage/use-cases)
  The engine's `storage_limited` flag already treats a chart folder that
  reads empty as "unreadable" for chart groups.
- **Other pickers do not need the permission.** Tide files are copied
  into app storage (`tides.rs`, `copy_in`). GPX and the magnetic model go
  through `file_picker`, which hands back a cached copy (our reading of
  the plugin; check in the spike). Only chart folders depend on All files
  access.

## Real chart sets

| Set | Files | Size |
|---|---|---|
| MBTiles pack | 1 | 100 MB – 2 GB |
| KAP set (one country or coast) | hundreds to a few thousand | 0.5 – 5 GB |
| S-57 ENC set | hundreds to thousands of cells, plus updates | 0.1 – 2 GB |
| CM93 set | about 30,000 | about 2 GB |

The CM93 figure is the test set named in the CM93 design. The others are
rough ranges of public sets, to be checked in the spike.

## What other apps do

- **OpenCPN Android** reads charts only from its own folder,
  `Android/data/org.opencpn.opencpn/files/Charts`. A "Migrate charts"
  button copies a folder picked with the system picker into it. Users
  report that the picker cannot open `Android/data`, and that folders
  copied there from a PC were sometimes not seen.
  [OpenCPN chart installation](https://opencpn.org/wiki/dokuwiki/doku.php?id=opencpn%3Amanual_basic%3Aquick_start_guide%3Achart_installation),
  [Android 14 thread](https://github.com/OpenCPN/OpenCPN/discussions/4209),
  [Android 11 thread](https://www.cruisersforum.com/forums/f134/opencpn-on-android-11-chart-directories-267572.html),
  [FS#2830](https://opencpn.org/flyspray/index.php?do=details&task_id=2830)
- **Locus Map** moved all data to its own `Android/data` folder for
  Android 11, with a one-time transfer tool. It tells users to put map
  files in `Android/media/<package>`, because file managers struggle with
  `Android/data`.
  [Locus: Android 11](https://www.locusmap.app/android-11-brings-a-major-change-to-locus-directories/),
  [Locus FAQ](https://docs.locusmap.app/doku.php/manual:faq:android_11_filesystem)
- **OsmAnd** keeps maps in its own app folder and offers "Internal app
  memory" or a manually chosen folder.
  [OsmAnd maps data](https://docs.osmand.net/docs/user/troubleshooting/maps-data/)

None of these big offline-map apps reads a large set in place through the
system picker. They all copy into their own folder.

## Android facts that shape the choice

- The folder picker (`ACTION_OPEN_DOCUMENT_TREE`) cannot pick the root of
  internal storage, the Download folder itself, or anything under
  `Android/data`. It can pick a sub-folder of Download, and folders on SD
  cards and USB drives.
  [Documents and files](https://developer.android.com/training/data-storage/shared/documents-files)
- A persisted folder grant survives reboots and app updates, not an
  uninstall. An app may hold 128 grants (512 from Android 11).
  [CommonsWare](https://commonsware.com/blog/2020/06/13/count-your-saf-uri-permission-grants.html),
  [issue 149315521](https://issuetracker.google.com/149315521)
- Listing a picked folder costs one call to another process per folder
  (with `DocumentsContract`), or one per file (with `DocumentFile`, much
  slower). Reports range up to 10 s for 700 files with the slow way.
  [DocumentFile](https://developer.android.com/reference/androidx/documentfile/provider/DocumentFile),
  [CommonsWare: listFiles](https://commonsware.com/blog/2019/12/14/scoped-storage-stories-listfiles-woe.html)
- SQLite opens a database by name. Reading MBTiles through a picked file
  needs either a `/proc/self/fd/N` path, which may be refused on
  Android 11+ storage (unverified), or our own read-only SQLite VFS.
  [SQLite forum](https://sqlite.org/forum/info/57aaaf20cf703d301fed5aeaef59e70723f1d9454fb3a4e6383b2bfac6897e5a)
- App-specific storage (`getExternalFilesDir`, `Android/data/<pkg>/files`)
  needs no permission, is read by plain path, survives updates and
  reboots, and is deleted on uninstall. `android:hasFragileUserData`
  lets the user keep it when uninstalling from system settings (not from
  the Play store).
  [App-specific files](https://developer.android.com/training/data-storage/app-specific),
  [application element](https://developer.android.com/guide/topics/manifest/application-element)
- Since Android 13 most file managers cannot open `Android/data`; a PC
  over USB still can (our reading of the Locus and file-manager reports).
  [Total Commander](https://ghisler.com/androidspecialfolders.htm)

## Approaches

1. **Read in place through the picker.** Keep a folder grant; Kotlin
   lists folders and opens files, the engine reads from file descriptors.
   Uses no extra disk and works on SD cards. But every reader above (three
   crates) must move to a new file-system layer, MBTiles
   needs a SQLite VFS, and a 30,000-file CM93 scan crosses into another
   process thousands of times at every start. The biggest change, and the
   riskiest for "a bad chart never stops the others".
2. **Copy into app storage.** Dhruva gets its own chart library folder,
   read by path as today. "Import charts" copies a picked folder into it.
   No engine reader changes. Costs a copy and, until the user deletes the
   original, double the disk.
3. **Hybrid.** Approach 2, plus files dropped into the library folder
   over USB, plus (later, only if disk use is a real complaint) MBTiles
   read in place through a VFS.

## Chosen: approach 2, with USB drop-in (the core of 3)

**One library folder.** On each storage volume Android gives us
(`getExternalFilesDirs`, so an SD card too), Dhruva has
`<app files>/Charts`. It is always a chart folder on Android, scanned as
today. Nothing in the readers changes.

**Three ways in.**
- **Import a folder** (Settings → Charts). The user picks a folder with
  the system picker. Dhruva copies it to `Charts/<folder name>` with a
  progress bar and a Cancel button. Before it starts, it shows the size
  and the free space, and refuses if there is not enough.
- **Import files.** The user picks one or more files
  (`ACTION_OPEN_DOCUMENT`, several at once), for example an `.mbtiles`
  pack a browser saved in Download, which the folder picker cannot open.
  Same copy path, into `Charts/Imported files`.
- **Copy over USB.** The settings screen shows the library path and says
  a PC can copy charts there. Dhruva rescans on "Rescan charts" and at
  start.

**Who does what.** The copy logic lives in Rust; Kotlin only lists and
opens:
- Kotlin: `listTree(uri)` returns `(relative path, size, modified, is
  folder)` using one `DocumentsContract` query per folder; `openFd(uri)`
  returns a detached file descriptor.
- Rust: plans the copy (skips a file whose size and time match the copy
  already there), checks free space (keeps a margin of 5% or 200 MB,
  whichever is bigger), and copies every file into a staging folder,
  `Charts/.importing-<id>/`, syncing each file. Only when every file is
  done does it rename the staging folder into place (same volume, so the
  rename is atomic). It sends progress events.
- On Cancel, a kill, a full disk or a lost source, the staging folder is
  deleted (at once, or at the next start). The catalog never walks a
  folder whose name starts with `.importing`. So a half-done import shows
  nothing: an S-57 cell can never appear without the update files that
  came with it.
- Dart: shows the picker, the plan, the progress and the result.

**After an import** the catalog reloads, so no chart holds an old file
handle into a replaced file.

**Update from source.** Dhruva keeps the folder grant (persisted) and
writes the source in `Charts/<folder>/.dhruva-import`. "Update" stages
only new or changed files the same way, then moves them in with one
rename per file while the catalog is paused, and reloads it. That move
takes well under a second; if the app dies inside it, the next start
finishes or rolls back the move from the staging folder's list before
the scan. The charts never depend
on the grant: if it is lost, only Update stops working, with a message
naming the folder.

**Remove.** "Remove from Dhruva" deletes the copy in the Charts folder,
after a confirm that says how much space it frees. Dhruva never deletes,
moves or changes the user's own files: it only reads them.

**Uninstall.** Uninstalling deletes the Charts folder with everything
imported into it (decision 2). The import screen says so in one line, and
the user guide says it and suggests keeping the originals. No
`hasFragileUserData`: "Keep app data" is not offered from the Play
store, and one report says it can break uninstall on some devices.

**Expected speed** (our estimate, measured in the spike): phone storage
copies at roughly 50–150 MB/s through the picker, so a 2 GB MBTiles pack
takes 15–40 s. A 30,000-file CM93 set pays a few ms per file on top, so
a few minutes. An SD card is slower. Import is a one-time cost; start-up
then reads plain paths, as fast as today.

**Disk use.** Import doubles the disk use until the user deletes the
original. Copy over USB does not.

## One Android build

Every Android build drops `MANAGE_EXTERNAL_STORAGE`,
`READ_EXTERNAL_STORAGE` and `requestLegacyExternalStorage`. The app no
longer asks for All files access, and "Type a path instead" goes away on
Android (a typed path outside the Charts folder could not be read). Linux
is unchanged: chart folders are still picked or typed there.

## Users already on v0.1.0

The update drops All files access. Each saved folder outside the Charts
folder then reads as unreadable. The chart list names it: "No access to
<folder>. Import it to keep using these charts." Its Import button opens
the picker at that folder where Android allows it (`EXTRA_INITIAL_URI`).
The saved folder stays in the list until the user removes it, so nothing
is lost silently. Every other chart, the anchor watch, routes and tracks
work as before.

## Where it fails safe

| What goes wrong | What the user sees | What keeps working |
|---|---|---|
| Library folder missing (SD card out) | That folder named as unreadable | All other folders |
| Saved v0.1.0 folder unreadable | Folder named, with Import | Everything else |
| A bad chart inside an import | Copied; reported by name at scan, skipped | All other charts |
| Source permission revoked or source deleted during import | Import stops; the file and folder named | Charts already in the library |
| Disk full during import | Import stops; space needed is shown | Charts already in the library |
| App killed during import | Staging folder removed at next start; nothing from it shown | All charts; Import can run again |
| Grant lost before Update | "Cannot reach <folder> to update" | The imported charts |

No alarm, route following or the anchor watch depends on any of this.

## Test plan

Write each failing test first.

Rust (`dhruva-charts` or a new `import` module in `dhruva-engine`):
- Plan: skips files with the same size and time; copies new and changed
  ones; total bytes are right.
- Free space below need plus margin: refused before any copy.
- Copy from file descriptors into the staging folder, then one rename;
  contents match.
- A read error mid-file (a descriptor closed under it): import stops,
  that file named, staging folder removed, library unchanged.
- Write error mid-file (disk full, simulated with a writer that
  fails after N bytes): same.
- Cancel halfway: staging folder removed; nothing from that import is
  catalogued.
- An ENC set cancelled between a cell's `.000` and its `.001`: that cell
  does not show.
- Leftover `.importing-*` folder at start: removed before the scan.
- Catalog skips folders named `.importing-*`.
- Update killed inside the move: the next start leaves the folder either
  all old or all new.
- Import files: two `.mbtiles` picked together land in
  `Charts/Imported files` and load.
- Import a folder holding a corrupt KAP and a junk `.mbtiles`: both
  copied, both reported by name, the good charts load.
- `storage_limited` with a saved folder that cannot be read: named as
  unreadable, other folders' charts load (extend the existing tests).

Dart (widget tests, Compact and Comfortable, Day/Dusk/Night):
- Import screen: size and free space shown; refusal message when short.
- Progress and Cancel; result lists failed files by name.
- Unreadable v0.1.0 folder shows the "Import it" line and button.
- Remove asks first and says how much space it frees.

Android (by hand on a device, then on the internal Play test track):
- Spike first: 2 GB MBTiles and a 30,000-file CM93 set through the picker;
  record copy times on phone storage and an SD card; confirm
  `file_picker` returns cached copies for GPX and WMM.
- Copy files over USB into the library; rescan finds them (OpenCPN users
  reported this failing; check on Android 13–15).
- Revoke the folder grant in system settings; Update reports it, charts
  still draw.
- Remove the SD card holding a library; that folder is named, the rest
  load, no crash.
- Kill the app mid-import; restart cleans up and charts load.
- Install the play build over v0.1.0 with saved folders; each is named,
  nothing else breaks.
- Uninstall: the Charts folder is gone; the user's originals are untouched.

## Open questions for the spike

- Real copy speed through the picker for big sets.
- Whether `Android/media/<pkg>` would be easier for users to fill from
  on-phone file managers than `Android/data/<pkg>`, and whether Dhruva
  can then read files other apps wrote there.
- Whether a USB copy into `Android/data` is seen at once or needs a
  media rescan.

## Not in this design

- Reading in place through the picker (approach 1). Reconsider only if
  users report the copy and disk use as a real problem; MBTiles would come
  first, through a read-only SQLite VFS.
- Deleting the user's originals after import.
- Linux: unchanged.
