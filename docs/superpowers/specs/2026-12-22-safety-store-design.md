<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Storage: a small safety store beside the main store

Date: 2026-12-22. Status: approved 2026-12-22, with the user's answers to Q1, Q2 and Q4–Q6
and a coordinator ruling on Q3 (§9). Issue #34.
Built 2026-12-22 (tasks 1–12). Where the build differs from the text below, a
**Built:** line says so.

## 1. The problem

Dhruva keeps everything in one SQLite file, `dhruva.sqlite` (WAL, `synchronous=FULL`).
SQLite allows one writer per file. So bulk writes and safety writes wait for the
same lock:

- **Bulk:** GPX import and export clean-up, track delete, the track-length backfill,
  large track appends.
- **Safety:** MOB save and clear, anchor watch arm and disarm, the Boat GPS choice.

After PR #32, main's CI failed: imports held the lock for 230–355 ms against the
250 ms MOB save timeout. The in-flight branch `claude/ci-main-fixes` adds stopgaps:
time-sliced import batches, a MOB that starts in memory when its save is blocked,
and a MOB sidecar file (`mob.json`, written by temp file, fsync and rename) so a MOB
survives an app kill even when the database was busy.

It is worse than the MOB timeout. `arm_anchor`, `disarm_anchor` and `set_boat_gps`
write under the engine's `core` lock with the store's normal 5 s busy timeout. While
an import holds the lock, they can hold `core` for up to 5 s. The tick, the GPS-loss
timers and the anchor alarm all wait under `core` with them.

**Goal:** no bulk operation can ever delay a safety write, by design rather than by
careful batching. The MOB sidecar can then go.

## 2. Approaches considered

| Approach | For | Against | Verdict |
|---|---|---|---|
| **A. Two SQLite files, each with its own connections.** A small safety store beside the main store. | Each file has its own write lock, so a bulk write can never hold the safety lock. Reuses `Store` code: migrations, the per-key "unreadable copy" rules, the tests. A broken main store no longer stops the engine from opening. | No transaction across the two files. Every cross-store step needs a set order and a safe crash outcome (§4). Two files to back up. | **Chosen** |
| **B. One connection, the safety file `ATTACH`ed.** | One connection, and SQL can join both files. | The connection sits behind one Rust `Mutex`, so a bulk job on it still blocks safety writes. With separate connections that each attach, it is just A with extra traps. In WAL mode a commit that touches both files is atomic per file, not across both (sqlite.org, "ATTACH DATABASE"), so it gives no real cross-store transaction. And if the main file cannot open, the attach fails too. | Rejected |
| **C. One file, a separate connection for safety writes, with "priority".** | No migration. | SQLite has no writer priority. The busy handler polls and is not a fair queue. A bulk commit's fsync with `synchronous=FULL` can take hundreds of ms on slow flash, and a WAL checkpoint can stall writers. Batching can make the waits shorter, never zero. This is the stopgap we already have. | Rejected as the long-term fix |
| **D. Safety state in one JSON file** (the sidecar, generalised: temp file, fsync, rename, fsync the folder). | Tiny, no lock, no SQLite. | New durability code to own on every platform (folder fsync, rename on Android storage). One bad byte loses all safety state at once, where SQLite keeps it per key. A second copy of the per-key unreadable and never-overwrite rules. | Runner-up, if A turns out too heavy |

## 3. What goes where

**Rule:** a value goes in the safety store only if an alarm or route following needs it
to come back correctly after an app kill, with no help from the main store. Everything
else stays in main. If main is unreadable, those other values fall back to their
defaults, as they do today for an unreadable value.

| State | Today | Goes to | Why |
|---|---|---|---|
| `anchor` (armed watch config) | setting | **Safety** | An armed watch must survive a kill (CLAUDE.md). Arm saves first and refuses on failure, so the save must never wait on an import. |
| `boat_gps` | setting | **Safety** | Arming is refused without it. It is a choice about this device, not data to share or restore elsewhere (§7). |
| `mob` | setting | **Safety** | An active MOB must survive a kill. The reason for this issue. |
| `mob_unreadable`, `mob_unreadable_N` | settings | **Safety** | They keep the never-overwrite rule next to the `mob` value they guard. |
| Active route copy and follow state | **memory only** | **Safety** (new) | See §4.1. |
| Route suspended by a MOB | **memory only** | **Safety** (new) | So "Resume route?" after a Clear also works after a restart. |
| Store id and migration marker | — | **Safety** (new) | §5. |
| Marks, routes, tracks, track points, imports | tables | Main | Bulk data. |
| `recording_track` (the track being recorded, MOB track too) | setting | Main | It points at a row in `tracks`, so it lives with it. See §4.3. |
| `variation` | setting | Main | Display only. CLAUDE.md: no alarm or route logic uses magnetic values. |
| `chart_dirs`, `chart_detail`, `hidden_charts`, `chart_group_active`, `s52` | settings | Main | Display. `chart_group_active` points at `chart_groups`. |
| `tide_files`, `tides_builtin_off` | settings | Main | Display and planning, not alarms. |
| `chart_groups` | table | Main | Display. |

**Safety store schema** (version 1 in `PRAGMA user_version`), file `dhruva-safety.sqlite`
in the data folder, WAL mode, `synchronous=FULL`:

- `state (key TEXT PRIMARY KEY, value TEXT NOT NULL)`: same shape as `settings`, so the
  existing get/set and unreadable-copy code carries over. Keys: `anchor`, `boat_gps`,
  `mob`, `mob_unreadable*`, `follow`, `follow_suspended`.
- `meta (key TEXT PRIMARY KEY, value TEXT NOT NULL)`: `store_id` (a UUID made when the
  file is created) and `migrated` (when the keys were copied from main, or `fresh`).

  **Built:** `migrated` holds the time of the split as an RFC 3339 string, also for a
  fresh install (never the word `fresh`). Only whether it is set matters.

It stays a few kilobytes. Its writes take milliseconds and nothing bulk ever writes it.

**Main store** keeps `dhruva.sqlite` and its name (a big file should not be moved).
Schema version 5: no new tables; a `safety_store_id` setting is added and the safety
keys are gone.

## 4. Cross-store references and ordering

There is no transaction across the two files. Each step that touches both has a fixed
order, chosen so that a crash between the two writes leaves a safe state, and a retry
gives the same result.

**Lock rule (new):** `core` holds only the safety store's connection. The main store's
connections are outside `core`. Code holding `core` never waits on the main store's lock.
Where an action needs both, it reads or writes main with `core` released, then takes
`core` for the safety part. This removes the 5 s waits under `core` from §1.

### 4.1 Active route and follow state

Today following is not saved: `active_route_id` "survives no restart", and the follower
holds its own clone of the route. Editing a route while following it does not change the
legs being followed.

Decided (Q1, the user):

- `follow` holds a **self-contained copy**: route id, name, the points (name and
  position), the next index, the leg start and the arrival radius. A route has at most a
  few hundred points, so this stays small.
- **Activate:** read the route from main with `core` released, then take `core`, write
  `follow` and set the follower. If the main read fails, activation fails and nothing
  changes.
- **Next waypoint changes:** update `follow` with the new index (a tiny write, at most
  once per arrival).
- **Following never reads main.** If main is busy or broken, following goes on from the
  copy.
- **Deactivate:** delete `follow`.
- **Delete the route being followed:** first delete `follow` and stop following (safety
  store, under `core`), then delete the route from main. A crash in between leaves the
  route and no follow, which is safe. If the main delete fails, the route stays, following
  has stopped, and the error is returned.
- **After a restart:** following resumes from the copy, even if main is broken, with an
  event so the app can say "Following <route> (restored)". If the route is no longer in
  main, the copy is still followed and the app says so ("route deleted; following saved
  copy"). The user can stop it.
- **MOB:** the first press moves `follow` to `follow_suspended` in one safety
  transaction. Resume moves it back. Discard deletes it.
- **Built:** a failed follow write is tried again every 10 s. A route deleted while the
  safety file is locked stays deleted, also across a locked start. The notes are
  "Following <route> (restored)" and "Route deleted; following the saved copy".

### 4.2 MOB clear

Today one transaction writes each mark as a waypoint and deletes `mob`. After the split
there are two steps:

1. Under `core`, take a copy of the marks and the MOB's change counter. Release `core`.
2. Upsert the waypoints into main (keyed by mark id, so a retry adds no duplicates),
   using the normal busy timeout, with `core` not held.
3. Take `core`. If the MOB changed meanwhile (a new press or a moved mark), go back to
   step 1 (at most three times, then return an error and leave the MOB active). Otherwise
   delete `mob` (and write the unreadable copy, if one is still due) in one safety
   transaction.

A crash between 2 and 3 leaves the MOB active and its waypoints saved. After restart
the MOB is restored and Clear writes the same ids again. If step 2 fails (main busy past
its timeout, or broken), Clear fails, the MOB stays active and the error is returned:
today's rule (decided, Q2).

**Built:** in step 3, a **new mark** pressed while Clear waited on main stops the clear
with "The MOB changed during Clear; try again". The MOB stays active and sounding.
Other changes (a moved mark, a new target, a silence) restart the clear, at most three
tries. (Coordinator safety ruling.)

### 4.3 Track recording and the MOB track

Tracks are bulk data and stay in main. Today points are appended under `core` with a
250 ms wait, and are dropped when the file is busy. After the split, `core` must not wait
on main at all:

- Under `core`, a due point goes into a **bounded queue** (my call: 20,000 points; a
  full queue drops new points, counts them, and logs at most once in 10 s).
- A writer thread drains the queue into main in short transactions, with `core` not held.
  It keeps the order. While main is busy or broken, points wait in the queue.
- **MOB track start:** the engine makes the track id under `core` and puts "start track
  id X, name N" on the queue ahead of the points. The writer creates the row and sets
  `recording_track` in one main transaction. The MOB never waits for it.
- **Built:** Start and Stop ops ignore the 20,000 cap, so they are never dropped. A
  queued Start or Stop lost on a kill leaves the old `recording_track` (best effort, Q3).
  A restored MOB goes on with its track: the safety store keeps which track records
  during a MOB, and whether man overboard started it (the `mob_track` key, #336). With
  no usable key it starts a new MOB track. Clear stops the track man overboard started,
  in the same safety write that deletes the MOB.
- After a kill, points still in the queue are lost (at most a few seconds' worth, unless
  main was stuck). That is no worse than today's dropped points. Decided (Q3, coordinator
  ruling): the MOB track is best effort; the MOB position itself never is, since the marks
  are saved in the safety store.

### 4.4 Other cross references

- `boat_gps` and `anchor` refer to nothing in main.
- MOB marks refer to nothing in main until Clear.
- `recording_track` and `tracks` are both in main.

## 5. Migration from one file

It runs in `Engine::open`. It moves only a few small keys, so it is quick.

**Steps:**

1. **Open or create the safety store.** Its schema is created in one IMMEDIATE
   transaction, like `Store::migrate` today. An empty file (a crash during creation)
   counts as new.
2. **If `meta.migrated` is set, skip to step 5.** From then on the safety store is the
   only truth for safety state. Leftover safety keys in main are never read again.
   This stops a second engine, or a main file restored from an old backup, from
   bringing back an anchor watch the user has since disarmed.
3. **Open main and read the safety keys** (`anchor`, `boat_gps`, `mob`,
   `mob_unreadable*`), and read `mob.json` (the sidecar from `claude/ci-main-fixes`) if
   it is there.
4. **In one IMMEDIATE safety transaction:** write the keys as they are (an unreadable
   `mob` is copied unchanged, so the restore still gives STATE LOST), write `store_id`,
   and set `migrated`.
   - **Sidecar rule** (same as the stopgap's restore): while the sidecar exists it is the
     newest MOB, so it wins over main's `mob`.
   - A sidecar that cannot be read keeps the stopgap rule: STATE LOST, and a `.bad` copy
     of the file is kept.
   - Commit, which is on disk because of `synchronous=FULL`.
5. **Tidy main.** In one main transaction: delete the safety keys, set
   `safety_store_id`, set `user_version` to 5. Then delete `mob.json` (and fsync the
   folder). Each part can be repeated safely, so a crash anywhere here is finished on
   the next open.
6. **Restore** the anchor watch, the MOB and following from the safety store only.

**Crash at each point:**

| Crash | Next open |
|---|---|
| During step 1 or 4 | The safety transaction rolls back, `migrated` is not set, and the copy runs again from main (and the sidecar), which are unchanged. |
| After step 4, before or during step 5 | `migrated` is set, so there is no second copy. Step 5 runs again. The armed watch or active MOB comes from the safety store. |
| After step 5 | Normal open. |

**Two engines at once** (the "two engines" note at the end of `store.rs`: the app swiped
away while its engine still runs). Both may run the migration together. Step 4 is
IMMEDIATE and checks `migrated` again inside the transaction, so only one copy happens.
Step 5 can run twice harmlessly. The existing test, eight opens of a new file at once,
gets a twin for an old v4 file with an armed watch and an active MOB.

**Downgrade:** after step 5, main is version 5. An older app refuses it ("newer than
this app supports", already built and tested), so an old app can never read stale safety
keys or miss live ones. Between steps 4 and 5 an older app would still see main as
version 4 with the old keys; that gap is milliseconds and needs a downgrade mid-crash to
matter.

**Fresh install:** no main file and no safety file. Create both, set `migrated = fresh`,
pair the ids.

**Built:** `migrated` is set to the time (RFC 3339), not the word `fresh`; the code only
asks whether it is set.

**Built:** an engine takes up what the split copied (`restore_late`) whenever its own open
found the safety file new, not when its split saw it new: another engine may have
migrated in between. A v4 `mob` that the split cannot copy because a MOB was pressed
first is kept in the next free `mob_unreadable*` key, and its marks are merged into the
live MOB (no duplicates, oldest press first).

**Built:** `mob.json` is not deleted by the split (a difference from step 5). A leftover
sidecar is read at restore and removed after the first successful safety save, so it goes
only once the safety file holds that MOB. (Approved deviation.) `mob_sidecar.rs` keeps
only `read`, `keep_bad` and `remove`, for this.

## 6. Startup and failure

Order in `open`:

1. Safety store.
2. Restore the watches and following.
3. Start the tick.
4. Open main.

So a broken or busy main never delays the alarms. This also closes the gap noted in the
navigation-basics design §1.2: today `Engine::open` fails as a whole if the store cannot
open. **API change:** `open` succeeds without main, and a new `data_store_error()` plus
an event tell the app (a Flutter strip, both UI sizes). Decided (Q4, the user).

| Case | What happens |
|---|---|
| **Main missing, never paired** | Fresh main (first run, or data cleared). |
| **Main missing, safety paired with a main** | Create a new main. The app shows "Marks, routes and tracks file was missing; a new one was started." Safety state is unaffected. |
| **Main corrupt** (open fails with not-a-database or corrupt, or `quick_check` fails) | The engine runs without main: anchor, MOB and following work. Lists are empty, and saving a mark or route is refused with the reason. The strip says "Marks, routes and tracks could not be opened: <reason>. The file has not been changed." Dhruva never moves, deletes or rewrites it by itself. The strip has a button "Start a new data file": on the user's tap, the old file and its `-wal` and `-shm` are renamed to `.bad-<UTC time>` and a fresh main is made and paired (decided, Q5). |
| **Main locked at open** (another engine is migrating or importing) | Wait up to the normal 5 s on a background thread, not in `open`, then retry every 10 s, with the strip shown meanwhile. |
| **Safety missing, main is version 4** | Migration (§5). |
| **Safety missing, main is version 5 or paired** | The safety state is gone, and we cannot know whether a watch was armed or a MOB active. Fail safe: create a fresh safety store, raise the MOB `StateLost` alarm (it sounds), and set the anchor restore-error strip ("Anchor watch state was lost. Arm again if needed."). Boat GPS is asked again. Decided (Q6, the user). |
| **Safety corrupt** (open fails, or `quick_check` fails; the file is tiny, so the check is quick) | Rename it and its `-wal` and `-shm` to `dhruva-safety.sqlite.bad-<UTC time>`, never overwriting an older `.bad`. Then as "safety missing". Never re-copy from main's leftover keys: they may be older than what was lost. |
| **One unreadable key in a healthy safety store** | Today's per-key rules, unchanged: anchor gets the restore-error strip and is kept; MOB gets STATE LOST with a never-overwritten copy. |
| **Safety locked at open** (only another engine can hold it, for milliseconds) | Wait the normal 5 s. If still locked, treat it like unreadable for this run (STATE LOST, strip) but **do not** rename the file, and retry in the background. |
| **Safety write fails while running** (disk full, I/O error, another engine) | Today's rules, unchanged. Arm and disarm save first and refuse on failure. A MOB press sounds at once, shows "MOB NOT SAVED", and retries every 10 s. Safety writes keep the 250 ms busy timeout, since nothing should ever hold the lock longer. |
| **Store ids differ** (one file restored from a backup or copied from another device) | The safety store wins for safety state. Main gets the new `safety_store_id`. Note it in the log. Nothing sounds, since no state is lost. |

**Built (open with a locked or lost safety file):**

- **Locked at open, MOB pressed meanwhile.** When the file opens, the stored MOB marks
  are merged into the live MOB (no duplicates, oldest press first, each mark keeps its
  own press time). It keeps sounding, and both are saved. The stored JSON is also copied
  to the next free `mob_unreadable*` key. This replaces "copy aside". (Coordinator
  safety ruling.)
- **A `lost` marker** in the safety file's `meta` is written in the same transaction
  that records a lost safety state. Every open that finds it sounds StateLost until the
  StateLost MOB is cleared. So a second engine, or a restart, never goes quiet.
- **Safety missing and main damaged:** it sounds at once. A v4 upgrade with a damaged
  main also sounds StateLost: the engine cannot tell whether that file held state, so it
  fails safe.
- **A tick or a MOB press on a locked safety file** tries the file at most once (issue
  #47). The MOB save goes first; the follow save waits for the next tick.

**The sidecar goes.** A MOB save is now a tiny write on a lock no bulk job takes, so a
kill after the press loses the MOB only if the save itself failed. That is shown as "MOB
NOT SAVED", as today. The sidecar is only read and removed, for old files (see the
**Built** note in §5).

**A limit worth stating:** two files on one disk have separate locks, not separate
disks. On some file systems (ext4's journal, slow SD cards) a tiny fsync can still wait
behind a large one. The design removes lock waits. It cannot promise flash latency, so
the 250 ms timeout, the in-memory MOB and the "NOT SAVED" strip stay.

## 7. Backups, export and two engines

- **GPX export** reads main only. No change.
- **The safety store is never exported.** It holds state of this boat at this moment.
- **Android Auto Backup** is on by default: the manifest sets no `allowBackup`, and the
  data folder is backed up. Restoring an old safety store on a new or reset phone could
  bring back an armed anchor watch, an old MOB, or "this device is the Boat GPS" on a
  phone that is not. Decided (Q6): exclude `dhruva-safety.sqlite*` from backup, using both
  `dataExtractionRules` (Android 12 and later) and `fullBackupContent` (older), and keep
  main backed up. After a restore, Boat GPS is asked again. A restored main with no
  safety store is "paired, safety missing" (§6) and sounds once.
- **Copying the data folder** while Dhruva runs can catch either file mid-write (WAL).
  A later "Back up my data" feature should use `VACUUM INTO` or SQLite's backup API on
  main. Not part of this work.
- **Two engines on one data folder** (store.rs test note): this is the same as today, as
  both open both files. Last write wins on each key. The migration is race-safe (§5).
  Making one engine own the folder (a lock file) is a separate question, and out of scope
  here.

## 8. Tests

Write each failing test first. Failure paths come first. "On time" means the call
returns in under 250 ms and the change is on disk: a second engine opened on the same
folder reads it.

**Built:** the 250 ms figure is checked only by the hand-run `--release` perf tests
(`#[ignore]`, names starting `perf_`). The CI tests check by counting, so a loaded runner
cannot fail them: a safety call takes no way to main (neither the `data` lock nor the
second connection, `aux`; both are counted per thread), `core` is not held while a call
waits for main, and writes and waits are
counted (`safety_write_attempts`). A clock decides only where nothing else can (a drop or
an open that waits on a locked main), as a hang guard of several seconds.

**Lock and failure paths:**

1. **Main write lock held 5 s.** A second connection holds `BEGIN IMMEDIATE` on main for
   5 s. Meanwhile, each of these is on time: MOB press, move mark, silence, set target;
   anchor arm and disarm; `set_boat_gps`; follow activate (route read before the lock)
   and next-waypoint update; deactivate. The tick runs every second (no gap over 1.2 s),
   and GPS-loss timers fire on time.
2. **The same with a real 2,000,000-point GPX import** running, plus a track recording.
   No safety write misses its 250 ms. Track points queue up and all reach main after.
3. **MOB press, then a kill (drop with no clean close), while main is locked.** After
   reopen the MOB is active, with no sidecar file present.
4. **Clear while main is locked:** Clear fails, the MOB stays active and `mob` is
   unchanged. Crash between the waypoint upsert and the `mob` delete: after reopen the
   MOB is active, and Clear again gives no duplicate waypoints.
5. **Main corrupt** (random bytes): `open` succeeds, the armed watch and active MOB are
   restored, following resumes from the copy, the data error is reported, and the main
   file is byte-for-byte unchanged.
6. **Main missing after pairing:** a new main is made and reported. Safety state is intact.
7. **Main locked at open for 5 s:** the watches are restored and the tick runs before
   main opens. Main opens later.
8. **Safety corrupt:** the `.bad` copy is kept, a fresh store is made, StateLost sounds,
   the anchor strip shows, and main's leftover keys are not used.
9. **Safety missing while paired:** the same, with no `.bad`.
10. **Safety locked at open:** StateLost and strip, the file is not renamed, and the
    background retry restores the state once it is free.
11. **Safety write fails while running** (injected): arm refused and the watch
    unchanged; disarm refused and the watch stays armed; MOB sounds, shows NOT SAVED and
    retries.
12. **Delete the followed route:** a crash between the two steps leaves no follow and
    the route present. A failed main delete leaves following stopped and the route there.

**Migration:**

13. **v4 file with an armed watch, an active MOB, `boat_gps`, and two `mob_unreadable`
    copies:** after open all are in safety, gone from main, and main is version 5.
14. **A crash injected after each migration step** (hooks like `import_hooks`): every
    reopen restores the same watch and MOB, and running it ten times changes nothing more.
15. **Unreadable `mob` in v4:** it is copied unchanged, StateLost is raised, and no copy
    is overwritten.
16. **Sidecar present with a newer MOB than main's `mob`:** the sidecar wins. It is
    deleted only after the safety commit. A crash before the delete gives the same result.
    An unreadable sidecar gives StateLost and a `.bad` copy.
17. **Eight engines open the same v4 file at once:** all succeed, the copy happens once,
    and the watch is armed in each.
18. **Main restored from an older backup** (v4 keys with an anchor) after migration: its
    keys are ignored and deleted, and the safety state wins.
19. **Downgrade:** a version 4 build refuses version 5 main (`rejects_newer_schema`
    pattern).

**Routine:**

20. A fresh install makes both files and pairs them.
21. Each key round-trips in its own store. No safety key is ever in main after open, and
    no main key is ever in safety.
22. Following survives a restart. The suspended route survives a restart and resumes
    after Clear.
23. The track queue keeps order and stays bounded: when full, points are dropped and
    counted, and `core` never waits.
24. Android: the backup rules files exclude the safety store (a check on the XML in CI).
25. **Lock-rule guard:** a test that fails if any code path under `core` touches main's
    connection. For example, main held locked plus a fix and a tick must not block: run
    it as a mutant check that moves one safety write back to main.

## 9. Decisions (2026-12-22)

The user answered Q1, Q2 and Q4–Q6. The coordinator session ruled on Q3. They are
written into the sections above.

- **Q1. Following across a restart:** yes. Following resumes from the saved copy after a
  kill or reboot, and a route suspended by a MOB comes back suspended (the user).
- **Q2. Clear while the data file is busy:** Clear fails and the MOB stays active, as
  today (the user).
- **Q3. MOB track:** best effort. Queued points lost on a kill are acceptable; the MOB
  position itself is never best effort (coordinator ruling, not decided by the user).
- **Q4. Opening without the data file:** yes. `Engine::open` succeeds without it, and a
  Flutter strip says so (the user).
- **Q5. A corrupt data file:** a button "Start a new data file" keeps the old one as
  `.bad`. Dhruva never does this on its own (the user).
- **Q6. Lost safety state:** a missing or corrupt safety file sounds the loud StateLost
  alarm, and the safety file is left out of Android Auto Backup (the user).

Next: the final whole-branch review, then the PR.
