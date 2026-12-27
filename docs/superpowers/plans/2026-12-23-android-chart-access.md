<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Android chart access without All files access: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Android reads charts only from Dhruva's own Charts folder. Charts get there by Import (folder or files, through the system picker) or by a USB copy. No build asks for All files access. Issue #81.

**Architecture:**
- The chart readers do not change: they still read by path, now from `<app files>/Charts` on each storage volume.
- A new Rust module, `dhruva-engine/src/import.rs`, owns the import: the plan, the free-space check, the copy into a staging folder, the atomic move into place, cancel, cleanup and recovery after a kill.
- Kotlin only lists a picked folder and opens files. It hands Rust a file descriptor per file. Dart drives the screens and the per-file loop.

**Tech stack:** Rust (`dhruva-engine`, `dhruva-charts`, `libc` for `statvfs`), flutter_rust_bridge, Flutter, Kotlin (`DocumentsContract`, `ACTION_OPEN_DOCUMENT_TREE`, `ACTION_OPEN_DOCUMENT`).

**Spec:** `docs/superpowers/specs/2026-12-23-android-chart-access-design.md` (approved, with its "Decisions" section).

## Global constraints

- SPDX header on every hand-written file. Generated frb files are exempt.
- Write the failing test first, then the code.
- Importing never deletes, moves or writes the user's own files. Only the Charts folder is ever written or deleted.
- Before any copy, the user sees the size and the free space; a copy that does not fit is refused before it starts.
- A half-done import shows nothing in the catalog.
- No new network access. No reader may panic on what an import brings in.
- Every new screen and control works in Compact and Comfortable, Day, Dusk and Night, using `DhruvaSizes.of(context)`; tap targets 40 px or more (48 px in Comfortable).
- Checks while working: only the tests of the crate or file changed (targeted checks). Full suite once, in CI on the PR.
  - Rust: `cargo fmt --check`, `cargo clippy --workspace -- -D warnings`, `cargo test -p <crate>`.
  - Flutter, in `app/`: `flutter analyze`, `dart format`, `flutter test -j 1 <file>`.
- Android builds: at most one local Gradle build at a time; stop the daemon after (`./gradlew --stop`). Prefer the CI APK.
- Target dirs and scratch copies go under `~/.cache/dhruva-scratch/`, never `/tmp`.
- Commit trailer: a blank line, then `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

## Review focus

1. **A cancelled, failed or killed import shows nothing.** Task 3 tests `cancel_leaves_library_unchanged`, `enc_cancelled_between_000_and_001_shows_no_cell`; Task 2 `catalog_skips_importing_folders`; Task 4 `update_killed_mid_move_is_all_old_or_all_new`.
2. **The user's files are never written.** Rust only ever gets read-only descriptors (Task 6 opens with mode `"r"`), and no Rust path outside the Charts folder is written (Task 3 `writes_only_under_library_root`).
3. **Names from the picker are untrusted.** `..`, absolute paths, NUL and `/` inside a name are refused by name (Task 3 `refuses_escaping_names`).
4. **v0.1.0 folders are named, not dropped.** Task 7 `old_folder_named_with_import`; Task 5 `saved_folder_outside_library_is_unreadable`.
5. **Real sizes.** A 2 GB MBTiles pack and a 30,000-file CM93 set import on a real phone, with times recorded (Task 1, Task 10).

---

### Task 1: Device spike (measure, then throw away)

On a scratch branch, never merged.

- [ ] A small Kotlin test screen: pick a tree, list it with `DocumentsContract.buildChildDocumentsUriUsingTree` (one query per folder), copy every file into `getExternalFilesDir(null)/Charts/spike` through `openFileDescriptor(uri, "r")`.
- [ ] Record on one phone (internal storage) and one SD card, if available: listing time and copy time for a 2 GB MBTiles pack, a KAP set of about 1,000 files and a CM93 set of about 30,000 files.
- [ ] Check: `file_picker` hands back cached copies for GPX and `WMM.COF` (so those stay working without the permission).
- [ ] Check on Android 13–15: files copied over USB into `Android/data/<pkg>/files/Charts` are seen by `std::fs::read_dir` at once.
- [ ] Check: can a stock file manager write into `Android/media/<pkg>`, and can Dhruva then read those files by path? If yes on all three versions, note it as a later option; this plan keeps `Android/data`.
- [ ] Write the numbers into the spec's "Expected speed" and close its "Open questions". If the copy of a 2 GB pack takes over 5 minutes, stop and report before Task 3.

### Task 2: Catalog skips staging folders (`dhruva-charts`)

**Files:** modify `crates/dhruva-charts/src/catalog.rs` (`walk`); test in its test module.

- [ ] Test `catalog_skips_importing_folders`: a chart folder holding `good.kap` and `.importing-abc/other.kap`; only `good.kap` loads and no error names the staging folder.
- [ ] Test `catalog_skips_import_record`: a `.dhruva-import` file is not reported as a bad chart.
- [ ] In `walk`, skip any entry whose name starts with `.importing-`, and the file `.dhruva-import`, next to the existing `._` rule.

### Task 3: Import plan and copy (`dhruva-engine/src/import.rs`)

**Files:** create `crates/dhruva-engine/src/import.rs`; modify `crates/dhruva-engine/src/lib.rs`, `Cargo.toml` (`libc`, Unix only, if not already there); tests in `crates/dhruva-engine/tests/import.rs`.

**Interfaces:**
```rust
pub struct SourceEntry { pub rel_path: String, pub size: u64, pub modified_ms: i64 }
pub struct ImportPlan {
    pub id: String,              // uuid v4
    pub dest: PathBuf,           // <root>/<name> (final place)
    pub staging: PathBuf,        // <root>/.importing-<id>
    pub copy: Vec<SourceEntry>,  // to copy
    pub skipped: usize,          // same size and time as the copy there
    pub bytes: u64,              // total to copy
    pub free_bytes: u64,
    pub fits: bool,              // bytes + margin <= free_bytes
}
pub fn plan(root: &Path, name: &str, entries: Vec<SourceEntry>, free: impl Fn(&Path) -> io::Result<u64>) -> Result<ImportPlan, ImportError>;
pub fn copy_file(plan: &ImportPlan, index: usize, src: impl Read, cancel: &AtomicBool, progress: &mut dyn FnMut(u64)) -> Result<(), ImportError>;
pub fn commit(plan: &ImportPlan) -> Result<PathBuf, ImportError>;
pub fn abort(plan: &ImportPlan);                 // removes staging; never fails loudly
pub fn clean_stale(root: &Path) -> Vec<PathBuf>; // at start, before the first scan
```
- Margin: the larger of 5% of the plan's bytes and 200 MB.
- `name` and every `rel_path` part are checked: no empty part, `.`, `..`, `/`, `\0`, no leading `/`. A bad name is an `ImportError::BadName(name)`.
- A new folder whose `dest` exists and came from another source gets ` (2)`, ` (3)` …
- `copy_file` reads in 1 MB chunks, checks `cancel` after each, calls `progress` at most every 250 ms, writes to `staging/<rel_path>`, then `sync_all`. On any error it leaves the staging folder for `abort`.
- `commit` (new folder): one `rename(staging, dest)`, then sync the root folder. Writes `dest/.dhruva-import` (`{"source": "<tree uri>", "imported_ms": …}`) inside the staging folder before the rename.

- [ ] Tests, each written first:
  - `plan_skips_same_size_and_time`, `plan_totals_bytes`
  - `plan_refuses_when_short_of_space` (fake `free`), `margin_is_max_of_5pc_and_200mb`
  - `refuses_escaping_names` (`..`, `/abs`, `a/../../b`, NUL, empty)
  - `name_clash_gets_suffix`
  - `copy_then_commit_matches_source`
  - `read_error_mid_file_names_file_and_abort_cleans` (a source that errors after N bytes)
  - `write_error_mid_file_names_file_and_abort_cleans` (a writer that fails after N bytes, standing in for a full disk)
  - `cancel_leaves_library_unchanged`
  - `enc_cancelled_between_000_and_001_shows_no_cell`: a cell folder with `X.000` and `X.001`; cancel after `.000`; abort; a catalog scan of the root has no cell
  - `clean_stale_removes_importing_folders`
  - `writes_only_under_library_root`: after a full import, nothing outside the temp root changed
  - `bad_chart_in_import_is_copied_and_reported`: a junk `.mbtiles` and a corrupt `.kap` among good charts; all copied; the scan names both and loads the rest
- [ ] Implement until green.

### Task 4: Update and file import (merge into an existing folder)

**Files:** `crates/dhruva-engine/src/import.rs`; tests in `tests/import.rs`.

- `plan_update(root, existing_folder, entries, free)`: same plan, `dest` is the existing folder; only new or changed files.
- `commit_update(plan)`: writes `staging/MOVES` (one line per file), syncs it, then renames each file into `dest`, then removes the staging folder. `clean_stale` sees a staging folder with a complete `MOVES` and finishes the moves first; without one it deletes the folder.
- File import uses `plan_update` into `Charts/Imported files` (made if missing).

- [ ] Tests: `update_copies_only_changed`, `update_killed_mid_move_is_all_old_or_all_new` (stop after half the renames, then `clean_stale`), `staging_without_moves_is_deleted`, `files_import_lands_in_imported_files`.
- [ ] Implement until green.

### Task 5: Engine facade and library roots

**Files:** `crates/dhruva-engine/src/engine.rs`, `src/error.rs`; tests in `tests/engine.rs`.

- `EngineConfig` gets `library_dirs: Vec<PathBuf>` (empty on Linux). These are always chart folders, cannot be removed with `set_chart_dirs`, and are made if missing.
- At open, before the first scan: `clean_stale` on each library dir.
- Engine methods: `import_plan(root, name, entries) -> ImportPlan`, `import_file(id, index, fd: File)`, `import_cancel(id)`, `import_commit(id)` (then a rescan, which sends `ChartsChanged`), `import_abort(id)`, `import_update_plan(folder, entries)`, `library_sets() -> Vec<(PathBuf, u64 bytes, Option<String> source)>`, `remove_library_set(path)` (refuses any path not directly under a library dir).
- Progress goes out as `EngineEvent::ImportProgress { id, bytes_done, bytes_total }`.
- Android sets `storage_limited` always. A saved chart folder outside every library dir that reads empty or denied is reported in the scan errors as "No access to <folder>".

- [ ] Tests: `library_dirs_always_scanned`, `library_dir_not_removable`, `missing_library_dir_is_named_others_load` (SD card out), `saved_folder_outside_library_is_unreadable`, `commit_rescans_and_sends_charts_changed`, `remove_refuses_paths_outside_library`, `stale_staging_cleaned_at_open`.
- [ ] Implement until green.

### Task 6: Bridge and Kotlin

**Files:** `app/rust/src/api.rs` (then `flutter_rust_bridge_codegen generate` in `app/`), `app/android/app/src/main/kotlin/org/dhruvanav/dhruva/ChartImport.kt` (new), `MainActivity.kt` (register the channel).

- Bridge: thin wrappers over Task 5. `import_file` takes an `i32` fd and does `File::from_raw_fd` (Unix only). DTOs for the plan, sets and progress.
- Kotlin channel `org.dhruvanav.dhruva/chart_import`:
  - `libraryDirs()`: `getExternalFilesDirs(null)` → `<dir>/Charts` for each mounted volume.
  - `pickTree(initialUri?)` → `{uri, name}`; takes a persistable read grant. If the grant limit is reached, the import still works and Update is marked unavailable.
  - `pickFiles()` → list of `{uri, name, size, modifiedMs}` (`ACTION_OPEN_DOCUMENT`, several).
  - `listTree(uri)` → list of `{relPath, docUri, size, modifiedMs}`, one `DocumentsContract` query per folder; waits while the provider reports it is still loading.
  - `openFd(docUri)` → `openFileDescriptor(uri, "r").detachFd()`; read-only always.
  - `releaseGrant(uri)` on Remove.
  - Errors come back with the file's name; nothing is decided here.

- [ ] Rust bridge test: `import_file_from_raw_fd` (open a temp file, pass its raw fd).
- [ ] Kotlin is checked by hand in Task 10.

### Task 7a: Dart import flow (screens B and C)

The user approved mocks for four screens (A–D). This task builds B and C and the controller behind them.

**Files:** `app/lib/engine/engine_api.dart`, `app/lib/engine/bridge_engine_api.dart` (or wherever `BridgeEngineApi` lives), `app/test/fakes/fake_engine_api.dart`, new `app/lib/settings/chart_import_platform.dart` (+ `app/test/fakes/fake_chart_import_platform.dart`), new `app/lib/settings/chart_import_controller.dart`, new `app/lib/settings/chart_import_screen.dart`.

- `ChartImportPlatform` (abstract, the Kotlin channel of Task 6): `libraryDirs()`, `pickTree({String? initialUri})`, `pickFiles()`, `listTree(uri)`, `openFd(docUri)`, `releaseGrant(uri)`.
- `ChartImportController` (a `ChangeNotifier` made once in `main.dart`, above the routes): runs the per-file loop (for each plan entry `openFd`, then `importFile`; stop on Cancel or the first error, then `importAbort`; else `importCommit`). It keeps running when the user leaves screen C. It holds: state (idle, checking, copying, done, failed, cancelled), current file name, bytes done and total, time left (from the bytes per second over the last 10 s), and the result (failed files by name). Only one import at a time.
- **Screen B, Import check:** the folder or files picked, the number of files, the size, the free space **after** the import, and the line "Your original files stay where they are." The start button reads "Import"; when space runs short it is disabled and reads "Needs <X> more" (X = size + margin − free space, as MB or GB).
- **Screen C, Progress:** a progress bar, the current file, time left and Cancel. Back leaves the screen; the import goes on, and Settings → Charts shows its progress line (Task 7b). At the end: done (count and size), or failed / cancelled with each failed file named and "Nothing from this import was added."

- [ ] Widget tests, each in Compact and Comfortable, Day and Night, and once with Linux density (`debugDefaultTargetPlatformOverride = TargetPlatform.linux`): `check_shows_files_size_and_free_after`, `check_says_originals_stay`, `short_space_button_reads_needs_more_and_is_disabled`, `progress_shows_bar_file_time_left_and_cancel`, `cancel_calls_abort_and_says_nothing_added`, `leaving_progress_keeps_import_running`, `failed_files_named_in_result`.
- [ ] Controller unit tests: `loop_commits_after_last_file`, `open_fd_error_aborts_and_names_file`, `time_left_from_recent_rate`, `second_import_refused_while_one_runs`.

### Task 7b: Dart Settings → Charts (screens A and D)

**Files:** `app/lib/settings/settings_screen.dart`, `app/lib/settings/settings_platform.dart`, `app/lib/settings/charts_list_screen.dart` if the list lives there, `app/lib/main.dart`, tests beside the existing settings tests.

- **Screen A, on Android:** an "Import a folder" button and an "Import files" button; then **one list of all chart folders**: each imported set (name, size, Update when it has a source, Remove) and each saved v0.1.0 folder (screen D); then the USB line with the Charts folder path and a "Rescan charts" button; then the line "Uninstalling Dhruva deletes imported charts. Keep your originals." While an import runs, a progress line with a link back to screen C.
- **Screen D, v0.1.0 folder:** "No access to <folder>" with Import (opens the picker at that folder where Android allows, then screen B) and Remove (drops it from the saved list; nothing is deleted).
- Remove of an imported set asks first, with the space it frees, and says the originals are not touched.
- "Add folder", "Type a path instead" and the All files access dialog go away on Android. Linux is unchanged.
- `main.dart`: on Android pass `library_dirs` (from `libraryDirs()`) and `storage_limited: true`; drop the All files access check.

- [ ] Widget tests, Compact and Comfortable, Day and Night, plus Linux density for the Linux layout: `android_shows_two_import_buttons_one_list_usb_and_uninstall_line`, `update_shown_only_with_source`, `old_folder_named_with_import_and_remove`, `remove_set_asks_first_with_space`, `rescan_calls_engine`, `no_all_files_dialog_on_android`, `linux_keeps_add_folder_and_typed_path`, `running_import_shows_progress_line`.
- [ ] Implement until green.

### Task 8: Manifest

**Files:** `app/android/app/src/main/AndroidManifest.xml`.

- [ ] Remove `MANAGE_EXTERNAL_STORAGE`, `READ_EXTERNAL_STORAGE` and `android:requestLegacyExternalStorage`, with their comments.
- [ ] Remove `permission_handler` use for storage (keep it if other permissions still need it).

### Task 9: User guide

**Files:** `docs/user/charts.md`.

- [ ] Replace the "On Android … All files access" paragraph: charts live in Dhruva's Charts folder; Import a folder, Import files, or copy over USB to the shown path; importing copies and never changes the originals; it needs as much free space as the charts.
- [ ] Say plainly: uninstalling Dhruva deletes imported charts, so keep the originals.
- [ ] For v0.1.0 users: after the update, each old folder is listed as "No access"; tap Import once.

### Task 10: Device check (by hand, on the CI APK)

- [ ] Install over v0.1.0 with two saved folders: both named with Import; anchor watch, routes and tracks unaffected.
- [ ] Import a 2 GB MBTiles pack, a KAP set and a 30,000-file CM93 set; record times; charts draw.
- [ ] Import files: an `.mbtiles` from Download.
- [ ] Cancel halfway; kill the app mid-import; fill the disk (a large dummy file) and import: library unchanged each time, nothing half-shown.
- [ ] Revoke the folder grant in system settings: Update says it cannot reach the folder; charts still draw.
- [ ] Remove an SD card holding a library: that folder named, others load, no crash.
- [ ] Copy charts over USB into the library; Rescan finds them.
- [ ] Uninstall: Charts folder gone, originals untouched.
- [ ] Compact and Comfortable, Day, Dusk and Night on the import and chart-list screens.

## Order

Task 1 first (it can stop the plan). Tasks 2, 3, 4, 5 in order (each needs the one before). Task 6 after 5. Task 7a after 6, then 7b. Tasks 8 and 9 after 7b. Task 10 last, on the PR's APK.
