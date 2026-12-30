<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Chart downloader: design

Status: approved 2026-12-23, with the decisions below. Issue #36, milestone Release 0.

## Decisions (user, 2026-12-23)

1. **Update checks only on tap** ("Check for updates"). Nothing checks on
   its own, not even when "Get charts" opens.
2. **Source list from this repo's main branch over HTTPS, not signed**,
   with a bundled copy.
3. **Release 0 presets:** OpenSeaMap as KAP 7z bundles *and* as MBTiles
   files, NOAA ENC state and district zips, and a finer world base map.
4. **Android background:** Rust downloads and unpacks inside a
   foreground service (`dataSync`), option 1 below.

Sources were read on 2026-12-23. Where a line is our own reading and not
the source's words, it says "our reading".

## Goal

A sailor with no charts gets free charts for their waters in a few taps:
open "Get charts", pick a region on the map or in a list, see the size,
tap Download. Dhruva fetches, checks and unpacks the charts into its own
Charts folder (the one #81 made), and they show on the chart at once.
Everything works offline once downloaded.

## The network rule

`CLAUDE.md` forbids network access at runtime unless a design allows it.
This design allows it, for this feature only, under these rules:

1. **One crate talks to the network:** a new `dhruva-download` crate holds
   the only HTTP client in the workspace. No other crate depends on an
   HTTP client; CI checks this with `cargo tree -i ureq`.
2. **Only a person starts it.** Every request follows a tap: Refresh the
   list, open a region's Download screen (one size check), Download,
   Resume, Check for updates. Nothing runs at app start, on a timer or in
   the background on its own (decision 1).
3. **Nothing safe depends on it.** Alarms, the anchor watch, MOB, route
   following and chart drawing never call `dhruva-download` and never wait
   for it. With no network, or with the download crate failing, they work
   exactly as today.
4. **Offline is normal.** With no network the "Get charts" screen still
   opens, from the bundled source list; network buttons say "No internet"
   and do nothing else.
5. **Fixed hosts.** Requests go only to hosts named in the source list,
   over HTTPS. The list itself comes from one fixed host (see below).
6. **Polite.** One download at a time, one connection, a `User-Agent` of
   `Dhruva/<version> (+<project URL>)`. No parallel range requests.
7. **No data about the user is sent.** No account, no analytics, no
   position. The chart servers see the device's IP address, as any
   download does.

Packaging follows from this (publishing plan):
- Android gains the `INTERNET` permission. The Play data safety form
  stays "no data collected"; the privacy policy says Dhruva contacts chart
  servers only when the user taps a download button.
- Snap gains the `network` plug; Flatpak `--share=network`.
- F-Droid: the sources are free data, so our reading is that no
  anti-feature applies.

## Sources

### The source list is data

The list is one JSON file, `data/chart-sources.json` in this repo.

- **Bundled copy.** The build embeds it in `dhruva-download`
  (`include_str!`), so a fresh install with no network shows every source.
- **Newer copy.** "Refresh list" fetches the same file from the repo's
  main branch over HTTPS. Dhruva keeps it in its data folder and uses it
  only if `schema` is one it knows and `list_version` is higher than the
  copy it has. A list that fails to parse is ignored and named in the
  Refresh result; the old list stays (decision 2).
- **What a list can do.** It names files to fetch and how to unpack them.
  It never names code to run. Every URL must be `https://`. A downloaded
  file only ever becomes chart files in the Charts folder.

Shape (one source, one pack; the hint values are made up for the example):

```json
{
  "schema": 1,
  "list_version": 3,
  "sources": [{
    "id": "openseamap-kap",
    "name": "OpenSeaMap",
    "publisher": "OpenSeaMap project",
    "home": "https://www.openseamap.org",
    "format": "kap",
    "archive": "7z",
    "official": false,
    "planning_only": true,
    "licence": "Tiles CC BY-SA 2.0, data ODbL",
    "licence_url": "https://www.openstreetmap.org/copyright",
    "attribution": "© OpenStreetMap contributors, © OpenSeaMap",
    "keep": ["*.kap", "info.txt"],
    "packs": [{
      "id": "baltic",
      "name": "Baltic",
      "url": "https://ftp.gwdg.de/pub/misc/openstreetmap/openseamap/charts/kap/OSM-OpenCPN2-KAP-Baltic.7z",
      "bytes": 814842565,
      "unpacked_bytes": 1600000000,
      "edition": "2026-05-25",
      "bbox_deg": [9.0, 53.0, 30.5, 66.0]
    }]
  }]
}
```

`bytes`, `unpacked_bytes`, `edition` and `bbox_deg` are hints for the
list screen. Before any download Dhruva asks the server for the real size
(see "Size first"). A maintainer script, `tools/chart-sources/`, refreshes
the hints: it reads sizes and dates with HEAD requests and the unpacked
size from the 7z header with range requests (no full download). Bounding
boxes come from the `PLY` lines of the KAP files and are measured once per
new pack. The app never runs this script.

### Presets

| Source | Format | Archive | Labels | Release 0 |
|---|---|---|---|---|
| OpenSeaMap KAP bundles | KAP | 7z | Not official · Planning only · CC BY-SA 2.0 / ODbL | Yes |
| OpenSeaMap MBTiles | MBTiles | none | same as above | Yes |
| NOAA ENC (US waters) | S-57 | zip | Official (NOAA) · Public domain | Yes |
| Finer world base map (GSHHG or Natural Earth 10m) | shapefile | zip | Not official · LGPL or public domain | Yes |
| Open Waters Seamap | vector PMTiles | none | Not official · Planning only · CC BY 4.0 / ODbL | No: needs a PMTiles reader |

**OpenSeaMap KAP bundles.** 25 region bundles at
`https://ftp.gwdg.de/pub/misc/openstreetmap/openseamap/charts/kap/`,
from 31 MB (Bodensee) to 2.2 GB (Europa1), most 100–900 MB. Facts from the
server and two bundles (2026-12-23):
- nginx serves them with `Accept-Ranges: bytes`, `ETag` and
  `Last-Modified`, so downloads can resume and editions can be compared.
  There are no checksum files; the 7z CRCs check the content.
- Each is a solid 7z, LZMA2, one top folder named with the edition, for
  example `OSM-OpenCPN2-KAP-Baltic-20260525-xxxx/`, holding `.kap` files
  (one per zoom tile, `L<zoom>-…`) and `info.txt`.
- Dictionary 12 MB (test bundle) and 16 MB (Europa1). Europa1 unpacks
  2.19 GB to 4.27 GB in 418 KAP files, so unpacked is about twice the
  download.
- `info.txt` says the charts "may contain errors and are not always
  up-to-date" and that OpenSeaMap "cannot replace official charts". The
  tiles are CC BY-SA 2.0 and the data ODbL; OpenStreetMap must be
  credited.
- The list leaves out `OSM-OpenCPN2-KAP-test.7z`. `Bodensee` and
  `LakeConstance` are the same lake (a 2026 and a 2025 file); the list
  keeps only the newer one.
- The same server has an `mbtiles/` folder with the same regions as
  single `.mbtiles` files, about 2.2 × the 7z size (Baltic: 1.83 GB
  against 815 MB). Dhruva reads MBTiles too.

**One region, two forms.** The list has both forms of each OpenSeaMap
region; the app shows one row per region and the Download screen offers
the choice: "Smaller download" (KAP, 815 MB, 1.6 GB after unpacking) or
"Single file" (MBTiles, 1.8 GB, nothing to unpack). Smaller download is
preselected. An MBTiles file needs no archive step: after the download it
is opened read-only with SQLite, its `metadata` and one tile are read, and
it is committed with the same rename. A region keeps one form in its
folder: downloading the other form replaces the first, after a confirm,
with the same swap as an update, so the two never draw over each other.

**NOAA ENC.** NOAA offers pre-made zips per state (for example 50 MB for
California), per Coast Guard district (42–196 MB) and per region, each with
a product catalog XML, plus single cells and `All_ENCs.zip` (761 MB).
NOAA's agreement: "NOAA ENCs are an official product of NOAA"; anyone may
"download, use, and redistribute them without restriction"; copies from
anyone but NOAA or a certified distributor are not official. Dhruva
downloads straight from NOAA, so the label "Official (NOAA)" is a fact
about the source. The app still says "Not for primary navigation";
both show. Release 0 would offer the state and district zips as packs;
picking single cells comes later. The plan checks that a zip unpacks to
the `<CELL>/ENC_ROOT/<CELL>/<CELL>.000` layout the S-57 reader expects.
[NOAA ENCs](https://charts.noaa.gov/ENCs/ENCs.shtml),
[agreement](https://charts.noaa.gov/ENCs/ENC_Agreement.shtml)

**Finer world base map.** The built-in base map is Natural Earth 1:110m
and 1:50m. GSHHG 2.3.7 (LGPL, `gshhg-shp-2.3.7.zip`) holds land polygons
at five resolutions as shapefiles, which the shapefile base-map reader
already takes. The pack keeps only one resolution's level-1 land files
(`GSHHS_<res>_L1.*`), so the user downloads the zip once and gets one
layer. Natural Earth 1:10m (public domain) is the other candidate; the
plan picks whichever the existing reader handles with no change.
[GSHHG](https://www.soest.hawaii.edu/pwessel/gshhg/)

**Open Waters Seamap** (OSM seamarks, land and global depths) is vector
PMTiles; the whole planet is about 31 GB, so it needs a region cut. It
appears in the list greyed out, "Needs a newer Dhruva", until a PMTiles
reader exists. That reader and region cuts are a separate design.

**Later sources** go in the list as data once checked (licence, terms,
official or not): NOAA single cells, LINZ, Kartverket, Finland, the
Netherlands, Brazil, Inland ENC. Each gets one row with its labels.

## Picking an area

Release 0 picks **whole packs**, not drawn boxes. Every source above comes
as fixed region files, so a box would only select packs anyway.

- **Map view** (the default): the built-in base map with each pack's
  outline. The user pans to their waters; packs under the screen centre
  are listed below the map, smallest first, with size and labels. Tapping
  an outline selects that pack. Where packs overlap (Europa1 covers
  Baltic and North Sea), the list shows both with their sizes.
- **List view:** all packs by source, then name, with a search field.
- A pack already in the Charts folder shows "Downloaded · <edition>".

Drawing a box comes with sources that are cut on request (PMTiles) or
picked per cell (NOAA cells).

## Size first

Opening a pack's Download screen makes one check (a person tapped):

1. A HEAD request gets the real length, `ETag` and `Last-Modified`.
2. For a 7z, two small range requests read its header from the end of the
   file: entry count, names, unpacked sizes, codecs and dictionary size.
   (Europa1's whole header sat in the last 4 MB of its 2.2 GB, our measurement.) Zips
   use the central directory the same way.
3. Dhruva checks the header against the limits in "Safe unpacking" and
   refuses a pack that breaks them before a byte of it is downloaded.
4. It shows: download size, size on the device after unpacking, free
   space, and whether it fits. Need = bytes left to download + unpacked
   bytes + the #81 margin (5% or 200 MB, whichever is bigger), all on the
   Charts volume. Short of space: the Download button is off and the
   screen says how much to free.

The archive is deleted after a good unpack, so the lasting cost is the
unpacked size.

## Downloading, pausing, resuming, cancelling

**Folders.** All work happens inside the Charts folder, so renames stay on
one volume:

```
Charts/
  .download-<id>/          partial and finished archive + job record
    job.json               url, ETag, Last-Modified, length, bytes done, pack
    pack.7z.part
  .importing-<id>/         unpack target (#81's staging, same rules)
  OpenSeaMap Baltic/       the committed pack
    .dhruva-import         record: source, pack, url, ETag, edition, date
```

- The catalog skips `.download-*` as it skips `.importing-*`.
- #81's start-up clean-up removes stale `.importing-*` folders, as now.
  It **never** touches `.download-*`: those are paused downloads the user
  can resume. They show in "Get charts → Downloads" with their size and a
  Discard button, and their bytes count in the free-space check.

**Download.** `dhruva-download` streams into `pack.7z.part`, syncing and
writing `job.json` every 8 MB. Progress events go to the app every 250 ms
(as imports do): bytes, total, speed, time left.

**Pause and resume.** Pause stops the transfer and keeps the part file.
Resume sends `Range: bytes=<done>-` with `If-Range: <ETag>`. If the server
answers 206, it carries on. If it answers 200 (the file changed on the
server), Dhruva says "This pack changed on the server. Starting again."
and starts from zero after a new size check. A lost connection pauses the
job with "Connection lost"; the user taps Resume. After an app restart, a
paused job waits for the user's tap; it never resumes on its own.

**Cancel.** Cancel asks once, then deletes `.download-<id>` and any
`.importing-<id>`. Nothing from the pack is catalogued.

**One at a time.** One download job runs at a time; a second Download tap
queues it, shown in the Downloads list, and it starts when the first
finishes (the user started both). The job holds #81's single import slot
only while it unpacks and commits; a folder import during a long
download is not blocked.

## Safe unpacking

After the last byte, the job unpacks into `.importing-<id>/`, then uses
#81's commit (one rename into `Charts/<pack folder>`), then deletes the
archive and reloads the catalog.

Rules (all in Rust, `dhruva-download`):
- **Names.** Every entry name goes through #81's name rules (`rel_ok`,
  `part_ok`): no absolute paths, no `..`, no names Dhruva uses itself.
  The bundle's single top folder is dropped. Symlinks, hard links and
  device entries are refused. A name that breaks a rule fails the whole
  pack, naming the entry.
- **Keep list.** Only files matching the source's `keep` patterns are
  written (`*.kap` and `info.txt` for OpenSeaMap; the cell files and
  `CATALOG.031` for ENC). Other entries are skipped and counted in the
  result.
- **Size limits.** Total unpacked bytes may not exceed what the header
  declared, nor the source's `max_ratio` × the archive size (default
  10; KAP bundles unpack to about 2 ×), nor the free space less the margin.
  Each entry is read through a counting reader and stopped at its
  declared size. At most 100,000 entries. Breaking a limit fails the pack.
- **Memory.** The LZMA2 dictionary may be at most 64 MB (OpenSeaMap uses
  12–16 MB). The 7z reader's memory limit is set to match, so a hostile
  header cannot make it allocate more.
- **Integrity.** 7z and zip store a CRC per entry. A CRC mismatch means
  the download is damaged: the pack fails, the archive is deleted, and the
  screen offers "Download again".
- **No panic escapes.** The decoder runs under `catch_unwind` on the job
  thread; a panic becomes "Bad archive: <file name>".
- **Bad charts inside a good archive** are written, then reported by name
  at the scan and skipped, as for any chart folder. Every other chart
  loads.

Any failure deletes `.importing-<id>`; the archive stays only when it
passed its CRCs (so a full-disk failure can retry the unpack without
downloading again).

### The 7z decoder

`sevenz-rust2` 0.30.0 (2026-12-22) is the maintained fork of
`sevenz-rust`, whose last release was 0.6.1 in 2024. Fit for this:
- **Licence** Apache-2.0: fine inside a GPL-3.0 program.
- **Pure Rust.** It depends on `lzma-rust2` 0.27, which the workspace
  already uses for CM93, so the LZMA code is shared. With
  `default-features = false` (no AES, bzip2, PPMd, compression) the added
  size on Android should be small; the plan measures it.
- **Limits.** It has `ExtractLimits` (total size, entry count),
  memory-limited readers (`new_with_memory_limit`), per-entry reading
  with a callback, and a `safe_join` helper. It bounds each entry by its
  declared size.
- **Against.** Pre-1.0 and fast-moving (ten minor versions in 2026), with
  security fixes as recent as mid-2026 (a path escape, panics on bad
  input) and no fuzzing in the repo.

Verdict: fit, with care. Pin the exact version, turn off default
features, apply our own name rules and limits on top of its own, run it
under `catch_unwind`, and add a fuzz target for the unpack path (a
follow-up issue, like the tides fuzz crate).

Zips (NOAA, GSHHG) use the `zip` crate (MIT), deflate only, with the same
rules.

HTTP is `ureq` 3 (MIT or Apache-2.0) with `rustls` and the `ring`
provider, pure Rust apart from `ring`'s assembly, which builds for Android
as CM93's dependencies do. Certificates come from the system through
`rustls-platform-verifier` (MIT or Apache-2.0), so Dhruva bundles no root
list and honours the phone's trust store.

## Editions and updates

- **What "new edition" means.** NOAA zips and OpenSeaMap bundles have no
  edition number Dhruva can ask for. A pack is "newer on the server" when
  a HEAD request shows a different `ETag`, `Last-Modified` or length from
  the one in the pack's `.dhruva-import` record. OpenSeaMap's edition date
  is in the bundle's folder name and is shown.
- **When Dhruva checks.** Only when the user taps "Check for updates" in
  Get charts (decision 1). One HEAD per downloaded pack, nothing more.
- **Mobile data.** An update never downloads over a metered network. On
  mobile data the Update button reads "Update on Wi-Fi" and is off. A
  first download over mobile data is allowed after a warning that names
  the size ("Uses 815 MB of mobile data"). If the network turns metered
  during an update, the job pauses with "Waiting for Wi-Fi"; during a
  first download it pauses and asks.
- **Metered state.** Android: `ConnectivityManager.isActiveNetworkMetered`
  through the platform channel. Linux: NetworkManager's metered flag when
  available, else unknown, which counts as metered for updates.
- **Replacing a pack.** The new edition downloads and unpacks beside the
  old one, then swaps in with #81's update commit (journal, then renames
  while the catalog is paused; a kill inside the swap is finished or
  rolled back at the next start). Files that the new edition dropped are
  removed. Until the swap the old edition stays in use.

## Licence and labels

- Every source row and every Download screen shows: licence, "Official"
  or "Not official", and "Planning only" where the source says so
  (OpenSeaMap, Open Waters Seamap).
- The Download screen of a "Planning only" source shows the publisher's
  own warning in one line ("OpenSeaMap cannot replace official charts")
  with a link to the full text. No accept button: these are open licences
  with no terms to accept.
- **Credit while charts show.** CC BY-SA and ODbL need credit where the
  charts are used. The pack's `attribution` line is written into its
  `.dhruva-import` record. When a chart from such a pack comes on screen,
  the chart screen shows it as one small line (for example
  "© OpenStreetMap contributors, © OpenSeaMap") for five seconds or until
  the chart is panned (the wide sidebar keeps it). The Layers sheet and
  About keep the credits and the licence address
  ([OSMF guideline](https://osmfoundation.org/wiki/Attribution)). The
  chart sheet's folder row shows the licence too.
- `info.txt` is kept in the pack folder and opens from the folder's
  details in the chart sheet.

## Android: surviving the background

A 2 GB download takes minutes to hours; the user will switch apps or lock
the phone. Two ways; option 1 is chosen (decision 4):

1. **Rust download inside a foreground service** (chosen). The Rust
   engine downloads and unpacks; a small Kotlin service of type
   `dataSync` (`ChartDownloadService`, with the
   `FOREGROUND_SERVICE_DATA_SYNC` permission) keeps the process alive
   while any job is queued, downloading, unpacking or committing. It is
   its own service, not an extra type on the anchor watch's
   `flutter_foreground_task` service, so download code stays away from
   alarm code (see "Changes made while building"). Its notification
   reads "Downloading OpenSeaMap Baltic · 42%", with Pause and Cancel.
   It is started only by a tap (Download, Resume) and stopped when no
   job is left. One code path on Linux and Android; all logic and tests
   in Rust. Limits: Android 15 caps `dataSync` services at 6 hours in
   24. On that timeout the jobs pause and the service stops at once,
   which also takes its notification down; the Downloads row says
   "Paused by Android after 6 hours. Tap Resume." Play asks for a short
   declaration of the `dataSync` use (user-started download).
2. **Android's DownloadManager.** The system fetches the file into the
   app's storage, survives the app being killed, resumes on its own and
   can be told "Wi-Fi only". Rust then checks and unpacks it. But the
   unpack (a minute or more for a big pack) still needs a foreground
   service or must wait until the app is open, Linux needs the Rust
   downloader anyway, and the size check, If-Range rule and progress
   events are split across two codes.

If Android kills the process anyway, the job is paused, not lost: the part
file and `job.json` are on disk, and the Downloads list offers Resume.

**Android refuses the service.** Android 12 and later can refuse to start
a foreground service (`ForegroundServiceStartNotAllowedException`, or a
`SecurityException`). The service catches the refusal instead of letting
it crash the process, which would also end an armed anchor watch. The
jobs pause with their own reason (`PauseWhy::ServiceRefused`); the row
says "Android stopped the download in the background. Tap Resume." The
service then stops cleanly: it tries `startForeground` once more (Android
crashes an app whose service started with `startForegroundService`
stops before any `startForeground` call), ignores a second refusal,
removes the notification and stops. A device test on Firebase Test Lab
checks this (`ChartDownloadServiceTest`).

**Back.** While a download runs, Back on the chart screen sends Dhruva
to the background (`moveTaskToBack`) instead of closing it, so the
download goes on. With no download, Back works as before.

## Screens

All in the existing settings style, no new toolbar, the chart stays the
home screen. Entry points: Settings → Charts → "Get charts", and the
empty-map help from #83 ("No charts here. Get free charts").

1. **Get charts.** Map with pack outlines and the list of packs under the
   centre (or the list view). Each row: name, size, labels, "Downloaded"
   or "Newer on server". Buttons: Refresh list, Check for updates.
   Offline: a line "Offline: showing the saved list".
2. **Download <pack>.** Source, licence, labels, the publisher's warning,
   download size, size on device, free space, mobile-data warning,
   "Uninstalling Dhruva deletes downloaded charts" (#81's line). Download.
3. **Downloads.** Running, queued and paused jobs: progress bar, bytes,
   time left, Pause / Resume / Cancel; then "Checking", "Unpacking",
   "Done: 418 charts added". Failed: reason in one line, the file named.
4. **Result.** Charts added, files skipped, bad charts named, "Show on
   chart" (jumps to the pack's area).

Every screen works in Compact and Comfortable (sizes from
`DhruvaSizes.of(context)`, new fields where needed, e.g. the pack
outline's line width and the map preview's height) and in Day, Dusk and
Night (red on black, no white, the pack outlines in the night palette).
Safety strips (anchor watch, MOB, GPS off and the others) and the
SIMULATOR banner stay above these screens as on every screen. Mocks:
sent separately for approval.

## Where it fails safe

| What goes wrong | What the user sees | What keeps working |
|---|---|---|
| No internet | "No internet" on the button; saved list shown | Everything, all charts |
| Server down or 404 | "Server not reachable: <host>" | Everything |
| Newer list is broken | "Could not read the new list"; old list kept | Everything |
| Connection lost mid-download | Job paused, Resume | Everything |
| File changed on server mid-download | "Pack changed on the server. Starting again." | Everything |
| Disk full while downloading or unpacking | Job stops; space needed shown; archive kept if whole | All charts already there |
| Archive damaged (CRC) | "Download damaged: <file>"; Download again | All charts |
| Header breaks a limit (bomb, bad name) | Refused before download, entry named | Everything |
| Decoder panics | "Bad archive: <file>"; staging removed | Everything |
| App killed mid-download | Paused job in Downloads at next start | Everything |
| App killed mid-unpack | Staging removed at start (#81); archive kept; Unpack again | Everything |
| App killed mid-update swap | Next start finishes or rolls back the swap | Old or new edition, never a mix |
| Bad chart file inside a pack | Named at scan, skipped | Other charts |

No alarm, route following, MOB or the anchor watch touches any of this.

## Engine and bridge shape

- New crate `crates/dhruva-download`: source list (parse, bundled copy,
  merge), HTTP (HEAD, range GET, If-Range), 7z and zip readers with the
  limits, job record. No dependency on the engine.
- `dhruva-engine` gains a `downloads` module: one job thread, the queue,
  events, and the call into `import::commit` and the catalog reload.
- Bridge (`api.rs`): `chart_sources()`, `refresh_chart_sources()`,
  `check_pack(id)`, `download_pack(id, allow_metered)`,
  `pause_download(job)`, `resume_download(job, allow_metered)`,
  `cancel_download(job)`, `downloads()`, `check_updates()`; events
  `DownloadProgress`, `DownloadDone`, `DownloadFailed`; error kinds
  `NoInternet`, `ServerError`, `NoRoom`, `BadArchive`, `Busy`.
- Dart: screens only, through `EngineApi` / `FakeEngineApi`. Kotlin: the
  metered flag and the foreground service type.
- Linux has no app Charts folder today. The first download creates
  `<data dir>/Charts` and adds it as a chart folder; the Download screen
  on Linux shows the target folder with "Change".

## Test plan

Write each failing test first. Network tests use a local HTTP server in
the test (no internet in CI).

Rust, `dhruva-download`:
- Source list: bundled copy parses; a newer valid list wins; an older,
  broken or unknown-schema list is ignored; a non-https URL is refused.
- Size check: HEAD length used over the list hint; need = left + unpacked
  + margin; refused when short.
- Header limits: too many entries, unpacked over `max_ratio` × archive, a dictionary
  over 64 MB, `../x`, an absolute name, a symlink entry: each refused
  before download, entry named.
- Resume: server returns 206 → bytes appended, CRC good. Server returns
  200 to If-Range → restarts from zero and says so.
- Connection dropped at N bytes → job paused, part file and `job.json`
  match.
- Entry larger than declared → stopped, pack fails, staging removed.
- CRC mismatch → pack fails, archive deleted.
- Fuzz-ish: truncated and random archives never panic out of `unpack`.
- Keep list: entries not in `keep` are skipped and counted.
- A real OpenSeaMap test bundle (built by a test helper as a small 7z
  with the same layout; no download) unpacks to KAP files that the catalog
  loads.

Rust, `dhruva-engine`:
- Start-up clean-up leaves `.download-*` alone and removes
  `.importing-*`.
- Catalog skips `.download-*`.
- Commit makes `Charts/<pack>` with a `.dhruva-import` record holding
  source, ETag and attribution; catalog reloads.
- Update swap killed half-way → next start gives all old or all new.
- A folder import runs while a download job is fetching; refused only
  while the job unpacks.
- Anchor watch, MOB and route following keep running while a job fails
  in every way above (safety path test).

Dart (Compact and Comfortable, Day, Dusk and Night, also as Linux):
- Get charts offline shows the saved list and "No internet" buttons.
- Download screen: sizes, free space, labels, the refusal when short,
  the mobile-data warning.
- Downloads list: progress, Pause/Resume/Cancel, failed job names its
  file.
- Updates: "Update on Wi-Fi" when metered.
- Attribution line shows when a pack's chart is on screen.
- Night: no white on any of these screens.

By hand (Android device, then the Play test track): a 300 MB pack over
Wi-Fi with the phone locked; kill the app mid-download and resume; switch
Wi-Fi off mid-update; fill the disk during unpack.

## Changes made while building

The plan (`docs/superpowers/plans/2026-12-23-chart-downloader.md`) and
the build changed these points of the design:

- **Own download service.** The Android service is a small `dataSync`
  service of its own, not an extra type on the anchor watch's
  `flutter_foreground_task` service: download code stays away from alarm
  code. See "Android: surviving the background".
- **No "Paused: tap to resume" notification.** On Android's 6-hour
  timeout the service stops, which removes its notification; the
  Downloads row says why instead.
- **Refused service and Back.** New pause reason `ServiceRefused`, and
  Back sends the app to the background while a download runs (same
  section).
- **Linux has no "Change" target folder** in Release 0:
  `<data dir>/Charts` is always one of its library folders.
- **Linux metered state.** The plan said Linux counts as unmetered; the
  build kept this design's rule instead: NetworkManager's flag when it
  answers (`nmcli`, with a time limit), else unknown, and unknown counts
  as metered for updates (the Updates screen says why). A first download
  is not held up by an unknown network.
- **TLS roots are bundled** (`webpki-roots`, CDLA-Permissive-2.0, a
  permissive data licence) instead of read from the system store: no
  Android JNI set-up. Its notice is on the app's licences page.
- **GSHHG files are renamed** on unpack to the OpenCPN base-map names the
  shapefile reader already knows.
- **Name rules moved** to `dhruva-core::names`, shared by the download
  crate and #81's import.
- **Paused downloads that wait for Wi-Fi** stay paused for Wi-Fi, also
  across a restart, and never start by themselves (that would use the
  network with no tap). The row says "Tap Resume when you are on Wi-Fi."
- **A pause for space says how much more is needed** ("Needs 1.6 GB
  more. The download is kept."), from the engine's `need_bytes`.
- **An import during a download's commit waits** for that one rename,
  instead of being refused with "busy".
- **Pack folders are named "<publisher> <region>"** ("OpenSeaMap
  Baltic"), and Downloads rows use the same name.
- **Refresh list stays beside Check for updates** in the Get charts
  header (this design's screens section wins over mock B).
- **Done rows count the charts added**; the "Full text" warning link and
  `info.txt` links are left out of Release 0 (no link opener in the app).

## Not in this design

- A PMTiles or vector-tile reader (Open Waters Seamap).
- Drawing a box to cut a region; NOAA single-cell picking.
- Automatic downloads of any kind.
- Non-free or encrypted chart sources.
