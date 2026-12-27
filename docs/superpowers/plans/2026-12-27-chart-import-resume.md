<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Chart import: resume, background, speed — implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** An interrupted chart import resumes where it stopped, a running
import survives the app being swiped away or the screen locking, and a
large import is about 5× faster (#173).

**Architecture:** A process-wide Rust import job (`import_job.rs`) owns the
copy: it hands out files, copies a descriptor into the staging folder,
syncs it and records it in a `DONE` journal, and moves the set into place.
A Kotlin `dataSync` foreground service runs four worker threads that ask
the job for the next file, open it through the document provider, and give
the descriptor to Rust through JNI. The engine Dart holds attaches to the
job for progress and the final move; the job carries on when that engine
is gone. Folders are listed on 8 threads.

**Tech Stack:** Rust (dhruva-engine, dhruva_bridge, `jni` crate on
Android), flutter_rust_bridge 2.13, Kotlin (Android service), Flutter.

**Spec:** `docs/superpowers/specs/2026-12-27-chart-import-resume-design.md`
(read it first; the #81 design `2026-12-23-android-chart-access-design.md`
for background).

## Global Constraints

- Repo `CLAUDE.md` rules hold: SPDX header on every new file; all logic in
  Rust, Kotlin only opens files and shows; tests first; `cargo fmt --check`,
  `cargo clippy --workspace -- -D warnings`, `cargo test` for what changed;
  `flutter analyze`, `dart format`, `flutter test -j 1 <file>` for what
  changed. Builds through `dhruva-build`, never in /tmp, Gradle
  `--no-daemon`, one heavy build at a time.
- Never edit generated files (`app/lib/src/rust/`): run
  `flutter_rust_bridge_codegen generate` in `app/`.
- A half-copied set is never visible: the staging folder keeps its
  `.importing-<id>` name until one rename (or the update's `MOVES` list).
- A file is named in `DONE` only after `sync_all` on it returned.
- One import at a time; a running **or stopped** import holds the slot.
- The source permission is persisted for the life of an import and
  released when it is finished, cancelled or discarded (decision 1a).
- Resume only on a tap (decision 2a).
- Worker count 4; folder listing threads 8. Progress events at most every
  250 ms (existing `IMPORT_PROGRESS_EVERY`).
- Plain short English in every UI string, copied from the spec.
- Android min API 26: no `syncfs` from bionic (API 28); not used.

## Review Focus

1. Engine reopened while an import runs in the same process (swipe, then
   open): it must not delete, clean or resume the live staging folder, and
   must show its progress (Task 3 test `reopened_engine_attaches_to_running_job`).
2. Kill between a file's write and its `DONE` line, or with a torn last
   `DONE` line: that file is copied again, nothing else is (Task 1/2 tests).
3. Source changed between stop and Resume (file grown, file gone): the
   changed file is copied again, a gone file is left out of the set (Task 1
   `resume_plan_recopies_changed_and_drops_gone`).
4. Four workers racing on the last file and on `finish`: one commit, the
   set whole, no double count in progress (Task 2 `four_workers_copy_each_file_once`).
5. Disk fills or a source read fails mid-import: the import stops with the
   file named, staging and `DONE` intact, Resume works after (Task 2
   `read_error_stops_resumable`, `disk_full_stops_resumable`).

---

### Task 1: Journal, start-up rules and resume planning (`import.rs`)

**Files:**
- Modify: `crates/dhruva-engine/src/import.rs`
- Modify: `crates/dhruva-engine/tests/import.rs` (helper `entry()` gains `doc`)
- Create: `crates/dhruva-engine/tests/import_journal.rs`

**Interfaces:**
- Produces:
  - `SourceEntry { rel_path, size, modified_ms, doc: String }` — `doc` is
    the provider's document URI (empty in tests).
  - `ImportPlan` gains `done: Vec<bool>` (one per `copy`, true = already in
    staging and in `DONE`), `total_bytes: u64` (all of `copy`), and
    `bytes` becomes the bytes still to copy (space check uses `bytes`).
  - `pub const JOB_NAME: &str = "JOB"; DONE_NAME = "DONE"; LOCK_NAME = "LOCK";`
  - `pub fn write_job(plan: &ImportPlan) -> Result<(), ImportError>` —
    creates staging, writes `JOB.tmp` (line 1: header JSON
    `{"v":1,"id","dest","update","source","created_ms"}`; then one JSON
    object per `copy` entry `{"p","s","m","d"}`), `sync_all`, renames to
    `JOB`, syncs staging.
  - `pub fn read_job(staging: &Path) -> Option<JobFile>`; `pub struct JobFile { pub id: String, pub dest: PathBuf, pub update: bool, pub source: String, pub entries: Vec<SourceEntry> }`. `None` for anything malformed or a name failing `rel_ok`/`part_ok`.
  - `pub struct DoneLog` with `pub fn open(staging: &Path) -> io::Result<DoneLog>` (append mode) and `pub fn add(&mut self, e: &SourceEntry) -> io::Result<()>` (one JSON line `{"p","s","m"}`, no sync).
  - `pub fn read_done(staging: &Path) -> HashSet<(String, u64, i64)>` — malformed lines (a torn last line) ignored.
  - `pub fn stopped_import(root: &Path) -> Option<StoppedImport>`; `pub struct StoppedImport { pub id: String, pub staging: PathBuf, pub dest: PathBuf, pub update: bool, pub source: String, pub total_bytes: u64, pub done_bytes: u64, pub files: usize, pub files_done: usize }` — the staging folder with a readable `JOB` and no held `LOCK`.
  - `pub fn resume_plan(root: &Path, id: &str, entries: Vec<SourceEntry>, free: impl Fn(&Path) -> io::Result<u64>) -> Result<ImportPlan, ImportError>` — same `id` and `staging`; entries checked like `plan`; for an update, unchanged files in `dest` are skipped as in `build_plan`; `done[i]` true when `(rel,size,mtime)` is in `read_done` and the file exists in staging; `bytes` = sum of not-done; `fits` from `bytes`. An entry of the old `JOB` that is gone from `entries` is not an error (it is just not copied); but `ImportError::Io{file, NotFound}` if `entries` is empty.
  - `pub fn lock_staging(staging: &Path) -> io::Result<File>` — opens/creates `LOCK`, `flock(LOCK_EX|LOCK_NB)`; `Err(WouldBlock)` if held. `fn is_locked(staging) -> bool`.
  - `list_stale(root)` changes: skip folders whose `LOCK` is held; keep the newest folder holding a readable `JOB` (by `created_ms`) — not returned; every other staging folder returned as before (an older `JOB` folder too).
  - `copy_stream` reuses a thread-local 1 MB buffer instead of `vec!` per call.

- [ ] **Step 1: Write failing tests** in `tests/import_journal.rs`:
  `job_round_trips` (write_job then read_job gives the same dest, update, source, entries incl. `doc`);
  `job_is_atomic` (a `JOB.tmp` without `JOB` → `read_job` None);
  `done_ignores_torn_line` (two good lines then `{"p":"a` → set of two);
  `list_stale_keeps_newest_job_folder_and_skips_locked` (three staging folders: one with JOB, one with older JOB, one plain, plus one locked via `lock_staging` held in the test → returned set is exactly the older-JOB and plain ones);
  `stopped_import_reports_progress` (JOB of 3 files 10/20/30 bytes, DONE names the 20 → total 60, done 20, files 3, files_done 1);
  `resume_plan_skips_done` (done file not re-copied; `bytes` 40; `fits`);
  `resume_plan_recopies_changed_and_drops_gone` (DONE has `a` at size 10; new listing has `a` at size 11 → `a` not done; a file gone from the listing is not planned and its staged copy removed; empty listing → `Io{NotFound}`);
  `resume_plan_needs_file_in_staging` (DONE names `b` but `staging/b` missing → not done);
  `resume_plan_space_counts_only_remaining` (free = remaining + margin exactly → fits; one byte less → not).
- [ ] **Step 2: Run** `dhruva-build cargo test -p dhruva-engine --test import_journal` → FAIL (missing items).
- [ ] **Step 3: Implement** the interfaces above in `import.rs`. Update every `SourceEntry { .. }` literal in the crate and tests (`doc: String::new()`). `build_plan` fills `done` all false and `total_bytes == bytes`.
- [ ] **Step 4: Run** `dhruva-build cargo test -p dhruva-engine --test import_journal --test import` → PASS; `cargo clippy -p dhruva-engine --tests -- -D warnings`.
- [ ] **Step 5: Commit** `Chart import: journal, start-up rules and resume planning (#173)`.

### Task 2: The import job (`import_job.rs`)

**Files:**
- Create: `crates/dhruva-engine/src/import_job.rs` (add `pub mod import_job;` in `lib.rs`)
- Create: `crates/dhruva-engine/tests/import_job.rs`

**Interfaces:**
- Consumes: Task 1 (`write_job`, `DoneLog`, `lock_staging`, `copy_stream`, `commit`, `commit_update`, `abort`, `read_done`).
- Produces:
  - `pub trait JobObserver: Send + Sync { fn progress(&self, id: &str, bytes_done: u64, bytes_total: u64); fn commit(&self, plan: &ImportPlan) -> Result<PathBuf, ImportError>; fn ended(&self, id: &str, end: &JobEnd); }` — `commit` lets an attached engine do the move under its catalog lock and rescan.
  - `pub enum JobEnd { Done(PathBuf), Stopped(Option<String>), Cancelled, }` — `Stopped(Some(why))` for a failure (file named), `Stopped(None)` for a user stop or an Android stop.
  - `pub struct Job` (always `Arc<Job>`), process-wide registry `static JOBS: Mutex<HashMap<String, Arc<Job>>>`.
  - `pub fn start(plan: ImportPlan) -> Result<Arc<Job>, ImportError>` — refuses a plan that does not fit (`NoRoom`); takes `lock_staging`, calls `write_job` (skipped when `JOB` already matches on resume — always rewrite, it is cheap and atomic), opens `DoneLog`, registers. Refuses `ImportBusy`-like `ImportError::Folder{what:"import", AlreadyExists}` if a job with the same root is registered.
  - `pub fn get(id: &str) -> Option<Arc<Job>>`; `pub fn running_in(root: &Path) -> Option<Arc<Job>>` (compare normalised paths).
  - `impl Job`:
    - `pub fn id(&self) -> &str`, `pub fn plan(&self) -> &ImportPlan`
    - `pub fn attach(&self, o: Weak<dyn JobObserver>)` (replaces any earlier one)
    - `pub fn next(&self) -> Option<(usize, String)>` — the next file not done and not claimed, with its `doc`; `None` when none left or a stop/cancel/failure was asked.
    - `pub fn copy(&self, index: usize, src: impl Read) -> Result<(), ImportError>` — write to `staging/<rel>` (create dirs), size must equal the entry's, set mtime, `sync_all`, then `DoneLog::add` under the job mutex, update the running byte total (no per-file recount), throttled `observer.progress`. On error: the job records it (`Stopped(Some("<rel>: <err>"))`, NoRoom worded as the plan's need) and later `next()` returns `None`.
    - `pub fn fail(&self, index: usize, message: &str)` — Kotlin could not open the file: same as a copy error, message `"<rel>: <message>"`.
    - `pub fn stop(&self)`, `pub fn cancel(&self)` — set flags; a copy in progress stops at its next chunk (pass the cancel flag to `copy_stream`), its file is not added to `DONE`.
    - `pub fn finish(&self) -> JobEnd` — call once after every worker has returned. All done and no stop/cancel → commit (through the observer if attached and alive, else `import::commit`); success `Done(dest)`; a commit error → `Stopped(Some(..))` with staging kept. Cancel → `import::abort(plan)` (deletes staging) → `Cancelled`. Otherwise sync the `DONE` file, `Stopped(..)`. In every case: release the lock, unregister, call `observer.ended`.
    - `pub fn snapshot(&self) -> JobSnapshot`; `pub struct JobSnapshot { pub bytes_done: u64, pub bytes_total: u64, pub files_done: usize, pub files_total: usize, pub ending: bool }` (bytes count done-before-resume too).

- [ ] **Step 1: Write failing tests** in `tests/import_job.rs` (a `drive(job, workers)` helper runs N threads of `while let Some((i,_)) = job.next() { job.copy(i, Cursor::new(data_for(i))) }` then `job.finish()`):
  `one_worker_imports_set` (3 files → `Done(dest)`, files byte-identical, no staging left, `JOB`/`DONE`/`LOCK` not in dest);
  `four_workers_copy_each_file_once` (200 files of 1–50 KB, 4 workers → every file copied exactly once (count via a wrapped reader), `snapshot.bytes_done == total` exactly);
  `done_written_only_after_copy` (a reader that fails after half the bytes on file 2 → `DONE` lacks file 2, has the files finished before);
  `read_error_stops_resumable` (→ `Stopped(Some(msg))` with msg starting `"<rel of file 2>:"`; staging and `JOB` kept; `stopped_import(root)` is Some; `resume_plan` + `start` + drive → `Done`, all files right);
  `disk_full_stops_resumable` (a writer error of kind `StorageFull` via a test hook that makes `copy` use a failing writer for one index → `Stopped(Some)` naming the need; resumable);
  `stop_keeps_copy` (`stop()` after 2 of 5 → `Stopped(None)`, DONE has 2, `stopped_import` reports 2);
  `cancel_deletes_staging` (`cancel()` mid-way → `Cancelled`, staging gone);
  `observer_does_commit_and_gets_end` (a test observer records `commit` and `ended` calls; its `commit` delegates to `import::commit`);
  `dead_observer_commits_directly` (observer dropped before `finish` → still `Done`);
  `second_job_in_same_root_refused`;
  `kill_mid_copy_recopies_unfinished` (copy two files, simulate a kill: drop the job without `finish` after forcing the lock released via a test-only `Job::forget()`; a file written to staging but not in DONE → `resume_plan` marks it not done).
- [ ] **Step 2: Run** `dhruva-build cargo test -p dhruva-engine --test import_job` → FAIL.
- [ ] **Step 3: Implement** `import_job.rs`. State in one `Mutex<State { claimed: Vec<bool>, done: Vec<bool>, bytes_done, files_done, done_log, error: Option<String>, last_progress: Option<Instant> }>`; flags `stop`, `cancel` as `AtomicBool`; file copying runs outside the mutex. Test hook `#[doc(hidden)] pub fn fail_writes_for(&self, index: usize)`.
- [ ] **Step 4: Run** the job and journal tests → PASS; clippy.
- [ ] **Step 5: Commit** `Chart import: a job that copies on several threads and resumes (#173)`.

### Task 3: Engine facade (`engine.rs`)

**Files:**
- Modify: `crates/dhruva-engine/src/engine.rs`, `crates/dhruva-engine/src/downloads.rs` (only `with_library_locked` callers' meaning), `crates/dhruva-engine/src/error.rs` if a variant is needed
- Modify: `crates/dhruva-engine/tests/import.rs`, `crates/dhruva-engine/tests/library.rs` and any test calling `import_file`/`import_commit`/`import_abort_open`

**Interfaces:**
- Consumes: Task 2 `import_job::*`, Task 1 `stopped_import`, `resume_plan`.
- Produces (on `Engine`):
  - unchanged: `import_plan`, `import_update_plan`, `import_files_plan` (now refused with `ImportBusy` also while a job runs in the root or a stopped import exists there).
  - `pub fn import_start(&self, id: &str) -> Result<()>` — moves the open plan into `import_job::start`, attaches this engine (`Inner` implements `JobObserver`: `progress` → `EngineEvent::ImportProgress`; `commit` → wait first scan, hold `rescan`, `import::commit`, then after the lock `rescan_library()`; `ended` → `EngineEvent::ImportEnded { id, end }`).
  - `pub fn import_next(&self, id) -> Result<Option<(usize, String)>>`, `pub fn import_file(&self, id, index, fd: File) -> Result<()>` (→ `job.copy`), `pub fn import_fail(&self, id, index, msg)`, `pub fn import_finish(&self, id) -> Result<JobEnd>`, `pub fn import_stop(&self, id) -> Result<()>`, `pub fn import_cancel(&self, id) -> Result<()>` (job if running, else nothing: `NotFound`).
  - `pub fn import_state(&self) -> Option<ImportState>`; `pub enum ImportState { Running { id, dest, snapshot: JobSnapshot }, Stopped(StoppedImport) }` — running job in any library folder first, else `stopped_import` of each library folder.
  - `pub fn import_resume_plan(&self, id, entries) -> Result<ImportPlan>` — opens the slot with `import::resume_plan` for the stopped import `id`.
  - `pub fn import_discard(&self, id) -> Result<u64>` — deletes a stopped import's staging (off-thread like `delete_aborted`), returns bytes freed.
  - `import_abort(id)` stays for a plan never started; `import_commit` and `import_abort_open` are removed (the Dart caller goes in Task 6).
  - `Engine::open` attaches to `import_job::running_in(lib)` for each library folder.
  - `with_library_locked(|import_open|)`: true also while a job runs in a library folder. `remove_library_set` refuses `ImportBusy` while a job runs.
  - `EngineEvent::ImportEnded { id: String, end: JobEnd }`.

- [ ] **Step 1: Write failing tests** (new file `crates/dhruva-engine/tests/import_engine.rs`, using the engine test helpers already used by `tests/import.rs`):
  `start_drive_finish_adds_set_and_rescans` (plan, start, drive via `import_next`/`import_file` with real files, `import_finish` → `Done`, `ChartsChanged` and `ImportEnded` events, chart in catalog);
  `progress_events_are_throttled_and_end_at_total`;
  `plan_refused_while_running_or_stopped`;
  `stopped_import_survives_reopen` (stop, drop engine, reopen same dirs → `import_state()` is `Stopped` with right bytes; staging kept after the first scan's cleanup ran);
  `reopened_engine_attaches_to_running_job` (engine A starts and copies 2 of 6; drop A; open B on the same dirs while the job is still registered → B's first scan does not delete staging, `import_state()` is `Running`, B gets `ImportProgress` when the driver copies the rest, `finish` → B rescans and lists the set);
  `resume_after_reopen` (stopped → reopen → `import_resume_plan` → start → finish → set whole);
  `discard_frees_bytes_and_slot`;
  `download_commit_waits_while_job_runs` (`with_library_locked` sees `import_open` true while running — unit level through an existing downloads test helper, or assert via a public test hook if simpler);
  `remove_set_refused_while_running`.
  Port existing tests that used `import_file`+`import_commit` to `import_start`+drive+`import_finish`.
- [ ] **Step 2: Run** `dhruva-build cargo test -p dhruva-engine --test import_engine` → FAIL.
- [ ] **Step 3: Implement.** Drop `OpenImport::copied`, `copied_bytes`, `busy` (the job does that); `OpenImport` holds only the plan between plan and start.
- [ ] **Step 4: Run** `dhruva-build cargo test -p dhruva-engine` (whole crate once, `--test-threads=2` if the known #139 flake hits) → PASS; fmt; clippy.
- [ ] **Step 5: Commit** `Chart import: engine runs imports as jobs that outlive it (#173)`.

### Task 4: Bridge and JNI (`app/rust`)

**Files:**
- Modify: `app/rust/src/api.rs`, `app/rust/Cargo.toml`, `app/rust/src/lib.rs`
- Create: `app/rust/src/android_import.rs`
- Generated: `app/lib/src/rust/*` (codegen only)

**Interfaces:**
- Consumes: Task 3.
- Produces:
  - `SourceEntryDto.doc_uri: String`; `ImportPlanDto` gains `total_bytes: u64`, `done_files: u32` (`bytes` = still to copy).
  - `ImportStateDto { id: String, name: String, running: bool, bytes_done: u64, bytes_total: u64, files_done: u32, files_total: u32, source: String, update: bool }`; `pub fn import_state(&self) -> Option<ImportStateDto>`.
  - `pub fn import_start(&self, id)`, `import_stop(id)`, `import_cancel(id)`, `import_resume_plan(id, entries) -> ImportPlanDto`, `import_discard(id) -> u64`. `import_file`, `import_commit`, `import_abort_open` are removed from the bridge.
  - Event kind `ImportEnded` with `import_end: Option<ImportEndDto { id, done: bool, cancelled: bool, why: Option<String>, dest: Option<String> }>`.
  - JNI, class `org.dhruvanav.dhruva.ImportNative` (all `static`, `#[cfg(target_os = "android")]`, `jni = "0.21"` under `[target.'cfg(target_os = "android")'.dependencies]`):
    `next(id: String): String?` → `"<index>\t<docUri>"` or null;
    `copy(id: String, index: Int, fd: Int): String?` → null or the error text (Rust takes ownership of `fd`; a negative fd → error, never UB);
    `fail(id: String, index: Int, message: String)`;
    `finish(id: String): String` → `"done"`, `"cancelled"`, `"stopped"` or `"stopped\t<why>"`;
    `stop(id: String)`; `progress(id: String): LongArray?` → `[bytesDone, bytesTotal, filesDone, filesTotal]` or null when no such job.
    Each JNI function is a thin wrapper over a plain Rust fn in `android_import.rs` (`next_line`, `copy_fd`, `finish_word`, `progress_of`) that is unit-tested on Linux; JNI code catches panics (`catch_unwind`) and returns an error/none.
- [ ] **Step 1: Failing tests** in `api.rs` tests module: `import_state_dto_for_stopped_and_running`, `import_ended_reaches_event_dto`; in `android_import.rs` `#[cfg(test)]`: `next_line_format`, `copy_fd_refuses_negative_fd`, `finish_word_forms`.
- [ ] **Step 2: Run** `dhruva-build cargo test -p dhruva_bridge` → FAIL.
- [ ] **Step 3: Implement**, then `cd app && flutter_rust_bridge_codegen generate`. Check `cargo build -p dhruva_bridge --target x86_64-linux-android` links (NDK linker as in `~/.cache/dhruva-scratch/imp-173/bench` notes) or leave that to the Gradle build in Task 5.
- [ ] **Step 4: Run** bridge tests, clippy for the workspace → PASS.
- [ ] **Step 5: Commit** `Chart import: bridge calls and JNI entry for the import service (#173)`.

### Task 5: Android: parallel listing, the import service, source permission

**Files:**
- Modify: `app/android/app/src/main/kotlin/org/dhruvanav/dhruva/ChartImport.kt`, `MainActivity.kt`, `AndroidManifest.xml`
- Create: `.../ImportNative.kt`, `.../ChartImportService.kt`, `.../ParallelWalk.kt`
- Create: `app/android/app/src/test/kotlin/org/dhruvanav/dhruva/ParallelWalkTest.kt`, `ImportNotificationTextTest.kt`

**Interfaces:**
- Consumes: Task 4 JNI.
- Produces:
  - `ParallelWalk(threads = 8, maxDepth = 32, children: (folderId: String, prefix: String) -> List<Child>)` with `fun walk(rootId: String): List<Found>` sorted by `relPath`; `data class Child(val id: String, val name: String, val isDir: Boolean, val size: Long, val modifiedMs: Long)`; the first exception from any thread is rethrown; a folder id seen twice is walked once.
  - `ImportNative` object: `external fun` for each JNI call; `init { System.loadLibrary("dhruva_bridge") }`.
  - `ChartImportService` (`dataSync`, `exported=false`): `companion fun start(context, id: String, title: String)`; starts 4 worker threads (`while (next) { open fd via contentResolver.openFileDescriptor(uri,"r").detachFd(); copy }`, an open failure → `fail`), a controller that joins them and calls `finish`, a 1 s ticker updating the notification from `progress`. Uses `startForegroundGuarded` (refused start → `ImportNative.stop(id)`, Dart told through the listener `refused`). `onTimeout` → `ImportNative.stop(id)`. When the job ends: end notification (only if `MainActivity` is not resumed), `stopSelf`. Wake lock (`PARTIAL_WAKE_LOCK`) held while workers run, released at the end.
  - `internal fun importNotificationText(bytesDone: Long, bytesTotal: Long, secondsLeft: Long?): String` → `"42% · 1.3 of 3.0 GB · about 2 min left"` (time part left out when null; under a minute: `"less than a minute left"`; GB with one decimal, MB under 1 GB as Dart `formatBytes`).
  - Channel `chart_import` new methods: `startImport {id, title}`, `releaseGrants {keep: List<String>}` (releases every persisted read grant whose URI is not in `keep`). `pickTree`/`pickFiles` add `FLAG_GRANT_PERSISTABLE_URI_PERMISSION` and call `takePersistableUriPermission(uri, READ)` on the result (failure ignored: the temporary grant still works while the app is open).
  - `listTree` uses `ParallelWalk`.
  - Event to Dart through the channel: `importEnded {id, word}` and `refused {message}` (Dart also gets the engine's `ImportEnded` when its engine is attached).
- [ ] **Step 1: Failing JVM tests:** `ParallelWalkTest` (`sameListAsSerial` on a fake tree of 300 folders/2,000 files; `firstErrorIsRethrown`; `loopIsWalkedOnce`); `ImportNotificationTextTest` (`percentBytesAndTime`, `noTimeYet`, `underAMinute`, `megabytesUnderOneGigabyte`).
- [ ] **Step 2: Run** the Kotlin unit tests (`./gradlew -p app/android app:testDebugUnitTest --no-daemon` through `dhruva-build`) → FAIL.
- [ ] **Step 3: Implement**; manifest entry for `.ChartImportService` like `ChartDownloadService`.
- [ ] **Step 4: Run** the unit tests → PASS; one debug x86_64 build to be sure it links (`dhruva-build` Gradle `--no-daemon`, `-Ptarget-platform=android-x64`).
- [ ] **Step 5: Commit** `Chart import: Android service runs the import; folders listed on 8 threads (#173)`.

### Task 6: Dart controller and engine API (no new UI yet)

**Files:**
- Modify: `app/lib/engine/engine_api.dart`, `app/test/fakes/fake_engine_api.dart`, `app/lib/settings/chart_import_controller.dart`, `app/lib/settings/chart_import_platform.dart`, `app/test/fakes/fake_chart_import_platform.dart`, `app/test/chart_import_controller_test.dart`, callers of removed methods

**Interfaces:**
- Consumes: Tasks 4–5.
- Produces:
  - `EngineApi`: `importStart(id)`, `importStop(id)`, `importCancel(id)`, `importState() → Future<ImportStateDto?>`, `importResumePlan(id, entries)`, `importDiscard(id) → Future<int>`; `importFile`, `importCommit`, `importAbortOpen` gone.
  - `ChartImportPlatform`: `startImport(String id, String title)`, `releaseGrants(List<String> keep)`, `Stream<ImportPlatformEvent> events` (`importEnded`, `refused`).
  - `ChartImportState` gains `stopped`. Controller: `begin()` = `importStart` + `platform.startImport`; progress from `ImportProgress`, end from `ImportEnded` (done → `done`, cancelled → `cancelled`, stopped with why → `stopped` with `result.message`; stopped without why → `stopped`); `refused` → `failed` with the message. `Future<void> load()` called once at start (and on app resume): `importState()` → `copying` (running) or `stopped`. `prepare` no longer calls `importAbortOpen`; while `stopped` it returns `busy`. `Future<void> resume()`: list again (`listTree(source)`, on a permission error `pickTree(initialUri: source)` then `listTree`), `importResumePlan`, then `begin()` if it fits, else `checking` with the plan. `Future<void> discard Stopped()` named `discardStopped()`: `importDiscard`, `releaseGrants([])`, `idle`. After `done`/`cancelled`, `releaseGrants([])`. `stoppedBytesDone`, `stoppedBytesTotal`, `stopWhy` getters.
- [ ] **Step 1: Failing tests** in `chart_import_controller_test.dart`: `beginStartsServiceNotLoop`, `progressAndEndFromEvents`, `loadShowsRunningImportAfterRestart`, `loadShowsStoppedImport`, `resumeListsAgainAndStarts`, `resumeRepicksWhenPermissionGone`, `resumeShortOfSpaceGoesToCheck`, `discardStoppedFreesAndReleasesGrants`, `prepareRefusedWhileStopped`, `refusedServiceFails`. Remove tests of the per-file loop.
- [ ] **Step 2: Run** `flutter test -j 1 test/chart_import_controller_test.dart` → FAIL.
- [ ] **Step 3: Implement.** Keep the screens compiling (they may show `stopped` like `failed` until Task 7).
- [ ] **Step 4: Run** the controller, screen and settings tests touching import (`chart_import_screen_test.dart`, `settings_charts_android_test.dart`, `settings_charts_page_test.dart`) and `flutter analyze` → PASS.
- [ ] **Step 5: Commit** `Chart import: controller drives the import service, knows stopped imports (#173)`.

### Task 7: UI — WAITS for the user's answer on decision 3

Built only after the user answers (Cancel vs Stop; notification buttons).
With 3a: copying screen last line "You can leave Dhruva or lock the phone.
The import goes on."; stopped state on the import screen ("Import
stopped" · "<done> of <total> copied. Resume carries on from there." ·
the reason line · **Resume** · **Discard** · "Your original files stay
where they are."); Discard confirm ("Discard the <done> copied so far?" /
"Your original files stay where they are." / Keep · Discard); Charts line
"Import of <name> stopped at <n>%. Tap to resume."; end notifications as
in the spec. With 3b, Cancel becomes Stop and the notification gets Stop.

**Files:** `app/lib/settings/chart_import_screen.dart`,
`app/lib/settings/chart_settings_page.dart`, tests
`app/test/chart_import_screen_test.dart`,
`app/test/settings_charts_android_test.dart`, `docs/user/charts.md`.

- [ ] **Step 1: Failing widget tests**, each in Compact and Comfortable (and as Linux for size), Day/Dusk/Night: `stoppedScreenShowsResumeAndDiscard`, `discardAsksFirst`, `copyingLineSaysImportGoesOn`, `chartsLineOffersResume`, tap targets ≥ the theme's floors, no white in Night.
- [ ] **Step 2–4:** run → FAIL, implement with `DhruvaSizes.of(context)`, run → PASS, analyze, format.
- [ ] **Step 5: Commit** `Chart import: stopped imports can be resumed or discarded (#173)`; user guide updated in the same commit.

### Task 8: Emulator checks, timing, review, PR (coordinator session's own steps)

- [ ] Release x86_64 APK; time the 3.0 GB set (list, copy, commit) against the 615 s baseline.
- [ ] Kill mid-import (`am kill` in the background, force stop) → reopen → Charts line → Resume → done; compare every file with the source (`md5sum` over both trees through adb).
- [ ] Swipe away mid-import → process stays, import finishes, set appears on reopen; reproduce the profiling-time loss and explain it.
- [ ] Lock screen mid-import → continues. Reboot mid-import → Resume.
- [ ] Whole-branch review; fix Sev 1–2; file Sev 3 as issues.
- [ ] Push, PR "Closes #173", bind and watch CI.
