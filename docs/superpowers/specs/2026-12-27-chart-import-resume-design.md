<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Chart import: resume, keep going in the background, faster (#173)

Status: draft for approval, 2026-12-27. Builds on the #81 import design
(`2026-12-23-android-chart-access-design.md`). Mocks:
`2026-12-27-chart-import-resume-mocks.html`.

## The problem

On a phone with v0.3.0-beta.1, importing a normal 2.86 GB chart folder
takes about 30 minutes. If the app closes during it (swiped away, killed
by Android, phone restarted), everything copied so far is thrown away.

## What we measured

On the emulator (`dhruva-hand`, Android 14, x86_64), with a release
build carrying timers. The set: CM93 2015, the OSM Arabian Sea KAP set,
CMAP and the pilot charts. 3.0 GB in 31,663 files and 1,674 folders,
close to the set in the issue. The emulator took about 10 minutes for
what took about 30 on the phone, so read the shares, not the seconds.

**Today (one file at a time, all driven from Dart):**

| Step | Time | Per file |
|---|---|---|
| List the picked folder (1,674 folder queries, one after another) | 70 s | |
| Open each file through the folder picker's provider | 349 s | 11.0 ms (10.2 ms inside Android's `openFileDescriptor`) |
| Copy the bytes (Rust) | 79 s | 2.5 ms |
| Sync each file to disk (Rust `sync_all`) | 79 s | 2.5 ms |
| Make folders and files, Dart and bridge calls | about 30 s | 1 ms |
| Move into place and rescan | 7 s | |
| **Total** | **615 s** | |

The disk is not the problem. The same files copied by a small native
program, without the picker, took 1 ms per file with a sync per file
and 0.16–0.24 ms per file on four threads. Most of the time goes to one
round trip to Android's document provider per file, waited for one at a
time. The buffer size made no difference (128 KB and 1 MB gave the same
speed).

**Changes tried (timers in a test build, not the design itself):**

| Run | Listing | Copy and commit | Total |
|---|---|---|---|
| Today | 70 s | 545 s | 615 s |
| Folders listed on 8 threads, 8 file opens kept in flight | 6.4 s | 293 s | 299 s |
| Same, and no sync per file (caches emptied first) | 7.3 s | 227 s | 234 s |

Once the opens overlap, the per-file sync becomes the biggest step (it
grew from 79 s to 151 s). The last row is a lower bound, not a safe
design: without the sync, a power cut can leave short files behind. The
design below keeps every file synced before it counts as done, and gets
the time back by copying on several threads.

**What happens when the app is swiped away today:**

- With no service running, Android ends the whole process. The import
  stops and its staging folder is deleted at the next start.
- In one run the process lived on, but the import, which had just
  finished copying, was thrown away at the moment of the swipe: the
  final move failed at once and the abort deleted 3 GB of copied files.
  The cause is not known yet; the build must reproduce and explain it.
- The #152 trip test shows the same for the MOB service: the service
  survives a swipe, but the app's Flutter engine does not.

So a foreground service alone is not enough. The copy loop must not live
in Dart, which dies with the screen.

### After the build (emulator, same 3.0 GB set, release build)

| Step | Before | After |
|---|---|---|
| Listing | 70 s | 9–10 s |
| Copy | about 540 s (with commit) | 80–100 s |
| Commit | 7 s | about 5 s |
| **Import tapped to done** | **615 s** | **92–119 s** |

The swipe loss did not come back in 5 swipe runs. The copy now lives in
the service's process, not in Dart. The old abort-on-error path in Dart
is gone, and start-up cleanup skips a folder a live import is using. The
first emulator run also found that `flock` fails on Android's storage
(ENOSYS), so the in-use guard is now the app's own list of live imports.

## CM93 is almost all of the cost

The user's own chart folder is 5.4 GB in 31,744 files and 1,690 folders.
CM93 is 1.9 GB of it, but 30,261 files (95%) and 1,670 folders (99%):
137 block folders, each with a few scale folders of about three files,
63 KB on average, 72% under 64 KB. Everything else is 3.5 GB in about
1,480 files (OSMSHP alone is 2.2 GB in 27 files). The cost per file and
per folder is therefore almost all CM93.

The emulator runs agree. In the run with 8 opens in flight and no sync
per file, the first 1,402 files (CMAP, the KAP set and the pilot charts,
1.07 GB) took about 11 s; the 30,261 CM93 files took about 205 s. CM93
was about 95% of the copy time, and is still most of it after the fixes
below: the document provider answers at most about 180 opens a second
on the emulator however many are in flight (each open took 19 ms with 8
waiting). For the user's 5.4 GB set, the estimate after this design is
about 40 s for the 3.5 GB of large files and 2.5–3.5 minutes for CM93:
CM93 stays about 80% of the time.

**A CM93 fast path, looked at:**

- **Import a set from one .zip or .7z.** One open instead of 30,261.
  Measured on the emulator: the CM93 set zipped (1.44 GB) unpacks to its
  30,261 files in 21 s, against about 200 s through the picker after
  this design and about 520 s today. The downloader already reads and unpacks
  zip and 7z with every safety check (names, links, sizes, counts,
  `dhruva-download/src/archive.rs`), so the new work is a plan made from
  the archive's list of files, the unpack into the same staging folder
  and journal (zip resumes per file; a solid 7z starts its unpack again),
  and "Import files" knowing an archive. About a day with tests, plus a
  line in the user guide. It also helps NOAA ENC zips and packs saved by
  a browser. The limit: the user must have the set as an archive; CM93
  is usually passed around zipped, but zipping a folder on a phone is
  awkward. **Worth it, as its own issue after this one** (not in this
  PR, to keep this change about resume and the background).
- **List CM93's fixed layout without a query per folder.** Not worth it:
  listing is about 7 s of the total after this design, and opening a file
  by a guessed name relies on one provider's document ids.
- There is no way around one provider open per file when a folder is
  picked: the system picker has no call that reads many files at once.

## Approaches for "keep going when the app closes"

1. **A Rust import runner, fed by a Kotlin service (chosen).** A small
   `dataSync` foreground service (like the download service) runs a few
   worker threads. Each asks the Rust runner for the next file, opens it
   through the provider, and hands the descriptor to Rust, which copies,
   syncs and records it. Rust decides everything: the order, what is
   done, the checks, the move into place. Kotlin only opens files and
   shows the notification. The calls go Kotlin to Rust through a few JNI
   functions in `dhruva_bridge`. The runner lives in the process, not in
   the engine that Dart holds, so it carries on when the screen and its
   engine go.
2. **Rust drives and calls Kotlin to open each file.** Same result, but
   Rust threads must call into Java (attaching threads, finding app
   classes from a native thread). More fragile; no gain.
3. **Kotlin copies the bytes; Rust only plans and commits.** Needs no
   JNI. But the copy, its checks and the resume rules move out of Rust,
   against the rule that all logic lives in the engine.
4. **Keep the Dart loop and keep a Flutter engine alive in the
   service.** Changes how the whole app starts and stops, including the
   MOB watchdog. Far too wide for this.

## Chosen design

### Resume

The staging folder (`Charts/.importing-<id>/`) is kept when an import
stops, and holds a record of the import:

- `JOB`: written and synced before the first file. The destination,
  whether it is a new set or an update, where it came from (the picked
  folder), and the list of files with size and time.
- `DONE`: the files copied so far, one per line, appended as each file
  finishes. A file goes in `DONE` only after its data is synced, so
  anything named there is whole on disk. A file in staging that is not
  named there is copied again. A line cut short by a crash is ignored.
- `LOCK`: an empty file. The runner's registry of live jobs (in this
  process) is what marks a folder as in use; Android's storage has no
  `flock`. `flock` on `LOCK` is only a best-effort extra and is skipped
  when the storage cannot do it.

At start, the engine treats staging folders like this:

| Found | Done |
|---|---|
| A complete `MOVES` list | Rolled forward, as today |
| A live job holds it (an import still running in this process) | Left alone |
| A readable `JOB` | Kept: a stopped import, offered for Resume |
| Anything else (or a `JOB` that cannot be read) | Deleted, as today |

The catalog never walks a staging folder, so a stopped import shows
nothing, as now. A half-copied chart can never appear: the set is moved
into place in one rename (or the update's move list) only when every
file is in `DONE`.

**Resume** lists the source again (about 7 s now) and plans it against
`JOB` and `DONE`: files already done with the same size and time are
kept, new or changed files are copied. The free-space check counts only
what is left to copy. Resume happens on a tap, never on its own, like a
paused download.

One import at a time, as today: a stopped import holds the slot until it
is resumed or discarded.

### Keep going in the background

`ChartImportService`, a foreground service of type `dataSync`, shares the
start and refusal handling of `ChartDownloadService` (a refused start
never crashes the app). It is started by the tap on Import or Resume and
stops when the import ends, stops or fails.

- The runner is one per process. An engine attaches to it when it opens:
  it then gets progress events and does the final move under its catalog
  lock, then rescans. With no engine attached (the app was swiped away),
  the runner does the move itself; no catalog runs then. The new engine
  of a reopened app attaches to the running import and shows its
  progress.
- The source access: the picker's permission is taken as persistable
  for the life of the import and given back when it is finished or
  discarded. That lets workers open files after the screen is gone and
  lets Resume list again after a restart. At start, any permission
  without a stopped import is given back. If the permission is gone
  anyway (revoked, folder moved), Resume opens the picker at that folder.
  Decision 1 below.
- Android 15 limits `dataSync` services to 6 hours a day. On that limit
  the import stops (resumable) and says so.
- A process killed by Android, a reboot or a crash leaves a stopped
  import. The next time the app opens, Charts shows it with Resume.

### Faster

1. **List folders on 8 threads** (Kotlin). Measured: 70 s to 7 s.
2. **Several opens in flight.** Four workers, each opening its next file
   while others copy. Measured with 8 in flight from Dart: the open wait
   fell from 349 s to 9 s.
3. **Copy on four threads, each file synced on its own thread**
   (`sync_data`) before it goes in `DONE`. The bench showed four threads
   with a sync per file about four times faster than one. One sync per
   batch (`syncfs`) is tried during the build too; it is used only if it
   is measured faster on the app's own folder and is shown to reach the
   disk there.
4. **No Dart and no platform channel per file.** About 1 ms per file
   today.
5. Small fixes: one copy buffer per worker instead of a new 1 MB buffer
   per file; the progress sum kept as a running total instead of
   recounted over every file for each file.

Expected on the emulator: about 2 minutes instead of 10. This is an
estimate; the build measures it before and after. The time on a real
phone comes from the user at the end.

## What the user sees

Mocks: `2026-12-27-chart-import-resume-mocks.html`. Kept to the screens
that exist:

1. **Copying screen:** unchanged except the last line: "You can leave
   Dhruva or lock the phone. The import goes on."
2. **Notification while copying:** "Importing set173" ·
   "42% · 1.3 of 3.0 GB · about 2 min left". Tap opens the import
   screen. No buttons (decision 3).
3. **Notification at the end** (only if the app is not on screen):
   "Charts imported: set173", or "Import stopped: <why>. Open Dhruva to
   resume."
4. **Stopped import, in Charts:** the existing progress line reads
   "Import of set173 stopped at 42%. Tap to resume."
5. **Stopped import, on the import screen:** "Import stopped" ·
   "1.3 GB of 3.0 GB copied. Resume carries on from there." with
   **Resume** and **Discard**. Discard asks first: "Discard the 1.3 GB
   copied so far? Your original files stay where they are."

Day, Dusk and Night; Compact and Comfortable, as every screen.

## Decisions for you

1. **Source access during an import.** (a) Keep the picker's permission
   until the import is finished or discarded, then give it back
   (recommended: needed for the background, and Resume needs no new
   pick). (b) Ask the user to pick the folder again on every Resume.
2. **Resume.** (a) Only on a tap, like downloads (recommended).
   (b) Carry on by itself when the app opens.
3. **Cancel.** (a) Cancel throws the copy away, as today; only an
   interrupted import is resumable; the notification has no buttons
   (recommended: fewest changes). (b) Cancel becomes Stop, which keeps
   the copy for Resume, with Discard as a separate step; the
   notification gets a Stop button.

Decided 2026-12-27: 1a and 2a as recommended; for 3 the user chose (a),
Cancel throws the copy away.

## Where it fails safe

| What goes wrong | What the user sees | What keeps working |
|---|---|---|
| App swiped away | Import goes on; notification at the end | Everything |
| App killed by Android, reboot, crash | "Import stopped at 42%. Tap to resume." | All charts already in the library |
| Android refuses the service | Import does not start; says why | Everything |
| A source file cannot be read | Import stops, file named; Resume tries again | Charts already in the library |
| Source changed since the stop | Resume copies changed files again | |
| Disk full | Import stops, space needed shown; Resume after freeing space | Charts already in the library |
| Permission revoked | Resume opens the picker at that folder | |
| `JOB` unreadable | Staging deleted at start, as today | Everything |
| App reopened during an import | Shows the running import's progress | Everything |
| Android's 6-hour limit | Import stops, resumable | Everything |

A stopped import shows no chart. No alarm, route following or the
anchor watch depends on any of this.

## Test plan

Write each failing test first.

Rust (`dhruva-engine`, a test driver standing in for the Kotlin
workers):
- `JOB` written and synced before the first file; `DONE` gets a file only
  after its sync.
- Kill simulation: runner dropped mid-copy; on resume, files not in
  `DONE` are copied again, files in `DONE` are not.
- Torn last line of `DONE` ignored; unreadable `JOB` means delete.
- Start-up: `JOB` kept, folder of a live job untouched, `MOVES` rolled
  forward, anything else deleted.
- Resume plan: free space counts only what is left; changed source files
  recopied; files gone from the source left out of the set.
- Four workers at once: every file copied once, the set whole, one
  rename.
- Stop and resume; discard deletes the staging folder.
- Final move with and without an engine attached; an engine opened
  during an import attaches and sees progress; it never deletes the live
  staging folder.
- A read error and a full disk stop the import with the file named and
  `DONE` intact.

Kotlin (JVM tests): the parallel listing gives the same list as the
serial one; the service's refusal path.

Dart (widget tests, Compact and Comfortable, Day, Dusk and Night): the
stopped screen, the Discard confirm, the Charts line, the copying line.

Emulator (by hand, recorded):
- Time the same 3.0 GB set before and after.
- Kill the process mid-import (`am kill`, force stop), reopen, Resume:
  the set ends complete, every file byte for byte the same as the source.
- Swipe away mid-import: it goes on and the set appears; reproduce and
  explain the lost finished import seen during profiling.
- Lock the screen mid-import: it goes on.
- Reboot mid-import, Resume.

Real phone (user): time the same import.

## Not in this design

- Pausing and resuming from the notification.
- Resuming by itself at boot (Android may refuse the service then).
- Reading charts in place through the picker (#81 approach 1).
- Imports to the SD card.
