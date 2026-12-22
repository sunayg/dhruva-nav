<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Safety store (issue #34) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Put the anchor watch, MOB, Boat GPS and route-following state in their own small
SQLite file. Then no tick, fix, alarm or safety save ever waits on the main data file.

**Architecture:**
- A new `SafetyStore` (`dhruva-safety.sqlite`) is the only database connection `core` holds.
- The main `Store` (`dhruva.sqlite`) moves out of `core` into a `data` slot, which can be
  open or unavailable.
- Track points reach main through a bounded queue and a writer thread.
- `Engine::open` opens the safety store first and restores the watches, then starts the
  tick, then opens main. A broken main file no longer stops the engine.

**Tech Stack:** Rust (rusqlite, chrono, serde_json, uuid), flutter_rust_bridge, Flutter,
Android backup XML.

**Spec:** `docs/superpowers/specs/2026-12-22-safety-store-design.md` (approved
2026-12-22; §9 lists the answers). Read it first. Section numbers below (§4.2 etc.)
point into it.

## Before you start

- **#40 is merged (#44, 4e6b5e6).** What it changed, and what this plan keeps:
  - The GPX import's own connection uses `synchronous = NORMAL` and syncs the WAL itself
    after each commit. Every other connection stays `FULL`: the safety store, the `data`
    slot's `Store`, and the track writer's `Store` (Task 5). Don't change the import.
  - `Engine::store_synchronous()` (test hook) reads the connection that saves the anchor
    and the MOB. From Task 3 on that is the safety connection, so point the hook at
    `core.safety`. `import_syncs_its_commits_outside_the_lock_and_the_watch_stays_full`
    in `tests/gpx.rs` must keep passing.
  - The timing helpers now live in `tests/common/timing.rs`: `real_clock_engine`,
    `write_big_track`, `timed`, `Ticker`, `watched_import_locked`. Use them; don't move
    or copy them.
  - The strict lock-hold tests are in `tests/gpx_speed.rs` (`#[ignore]`, `--release`).
    Keep them compiling (`dhruva-build cargo test -p dhruva-engine --test gpx_speed --no-run`).
    The `timed("arm_anchor" | "mark_mob" | "push_fix")` checks in
    `watched_import_locked` must keep passing; after Task 4 they hold by design.
- **Do not change the GPX import's batching, its own connection, or its timing tests.**
- **Commands.** Run every local build and test through `dhruva-build`, which is in
  `~/.local/bin`. For example:
  - `dhruva-build cargo test -p dhruva-engine --test safety`
  - `cd app && dhruva-build flutter test -j 1 test/data_store_strip_test.dart`
- **Scratch.** Build output and scratch files go in `~/.cache/dhruva-scratch/safety-store/`
  (set `CARGO_TARGET_DIR` there if a separate target is needed). Never in `/tmp`. Delete
  it at the end.
- **Checks.** While working, run only the tests a task touches. CI runs the full gate on
  the PR. Before each commit also run:
  - `dhruva-build cargo fmt --check`
  - `dhruva-build cargo clippy -p dhruva-engine -- -D warnings`
- **Reviews.**
  - Opus does each task's first review, the final whole-branch review, and every review of
    anchor or MOB code (Tasks 3, 6, 9).
  - Sonnet re-reviews small fixes.
- **Git.** Commit after each task. Don't push or open a PR until the coordinator says so.

## Global Constraints

- Safety logic stays in Rust. The app only shows and asks.
- Every source file starts with `SPDX-License-Identifier: GPL-3.0-or-later`.
- Safety file name: `dhruva-safety.sqlite`, in the data folder, next to `dhruva.sqlite`.
  The main file keeps its name.
- Safety store: WAL, `synchronous=FULL`, `PRAGMA user_version = 1`.
  - Tables: `state (key TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL)` and
    `meta (key TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL)`.
  - `meta` keys: `store_id` (UUID) and `migrated` (UTC time, RFC 3339).
- Safety keys:
  - from main: `anchor`, `boat_gps`, `mob`, `mob_unreadable`, `mob_unreadable_N`;
  - new: `follow`, `follow_suspended`.
  - No other key ever goes in safety, and no safety key stays in main after open.
- Busy timeouts:
  - safety writes wait 250 ms (`MOB_BUSY_TIMEOUT`, renamed `SAFETY_BUSY_TIMEOUT`);
  - safety open waits 5 s;
  - main keeps 5 s (`BUSY_TIMEOUT`).
- Main schema: tables stay at version 4. Version 5 means "safety keys moved out", and the
  `safety_store_id` setting is set. Version 5 is set only by the split (Task 2), never by
  `Store::migrate`. A build that knows only version 4 refuses version 5.
- **Lock rule:**
  - `core` holds only the safety connection.
  - Code holding `core` never takes `data`, `aux` or any main connection.
  - The allowed order is `data` then `core`.
  - `data` and `aux` are never held together.
- Track queue: at most 20,000 ops. When full, new points are dropped, counted, and logged
  at most once in 10 s.
- Retries: every 10 s (`MOB_SAVE_RETRY`) for a failed safety save, the main file when
  locked, and the track writer while main is unavailable.
- Text, copied exactly:
  - `Marks, routes and tracks could not be opened: <reason>. The file has not been changed.`
  - `Marks, routes and tracks file was missing; a new one was started.`
  - `Anchor watch state was lost. Arm again if needed.`
  - `Start a new data file` (the button)
  - `Following <route> (restored)`
  - `Route deleted; following the saved copy`
- Test sizes: a realistic number times 5, e.g. 10,000 marks or a 100,000-point track.
  Larger cases are `#[ignore]` speed tests, run by hand with `--release`.
- Every UI change works in Compact and Comfortable, Day, Dusk and Night. No white at
  Night. Sizes come from `DhruvaSizes.of(context)`. Tap targets are 40 px or more (48 px
  in Comfortable). The strip never folds or hides.

## Review Focus

1. **A second engine on the same folder** (the app swiped away while its engine runs).
   Both open both files. The migration must copy once, and neither engine may bring back
   an anchor watch the other disarmed. Pinned by `two_engines_migrate_once` (Task 2) and
   `second_engine_sees_disarm` (Task 3).
2. **Main file restored from an old backup over a live safety file.** Old v4 keys must be
   ignored and deleted, never restored. Pinned by `old_main_keys_ignored_after_split`
   (Task 2).
3. **The app killed while track points wait in the queue, and main locked for minutes.**
   The MOB itself must come back; only queued points are lost. Pinned by
   `mob_survives_kill_with_main_locked_and_full_queue` (Task 5).
4. **Clock steps while following is saved and restored.** The restored follower must not
   jump legs or emit a finished route. Pinned by
   `restored_follow_keeps_leg_after_clock_step` (Task 7).
5. **A corrupt main file plus a user action that writes main** (save a mark, import GPX,
   start a track). Each must return a clear `DataUnavailable` error, never panic, never
   touch the file. Pinned by `writes_refused_while_main_corrupt` (Task 8).

---

## File structure

| File | Role |
|---|---|
| `crates/dhruva-engine/src/safety_store.rs` (new) | `SafetyStore`: open, schema, get/set/delete, one-transaction writes, `meta`, quick check, `keep_bad`. The safety key names. |
| `crates/dhruva-engine/src/safety_split.rs` (new) | The migration and pairing between the two files (§5, §6 pairing rows). |
| `crates/dhruva-engine/src/data_slot.rs` (new) | `DataSlot` (open or unavailable main), `DataStoreError`, the retry, `start_new_data_file`. |
| `crates/dhruva-engine/src/track_writer.rs` (new) | Bounded track queue and its writer thread. |
| `crates/dhruva-engine/src/store.rs` | Version 5 rules, `safety_keys`, `finish_safety_split`, `safety_store_id`. The MOB quick writes go. |
| `crates/dhruva-engine/src/engine.rs` | `core` holds `SafetyStore`; `data` slot; open order; clear and route ordering; follow save and restore; new API. |
| `crates/dhruva-engine/src/follow.rs` | `SavedFollow`, `RouteFollower::saved` / `from_saved`. |
| `crates/dhruva-engine/src/error.rs` | `EngineError::DataUnavailable(String)`. |
| `crates/dhruva-engine/src/mob_sidecar.rs` | Keeps only `read`, `keep_bad` and `remove`, for one-off restores of old sidecars. |
| `crates/dhruva-engine/tests/safety.rs` (new) | Engine-level failure and migration tests. |
| `app/rust/src/api.rs` | Bridge: `data_store_error`, `start_new_data_file`, `take_data_notice`, `follow_note`, event. |
| `app/lib/engine/engine_api.dart`, `app/test/fakes/fake_engine_api.dart` | The same on the Dart side. |
| `app/lib/widgets/data_store_strip.dart` (new) | The strip and its button. |
| `app/lib/map/chart_screen.dart` | Shows the strip under the simulator banner. |
| `app/android/app/src/main/res/xml/data_extraction_rules.xml`, `backup_rules.xml` (new), `AndroidManifest.xml` | Leave the safety file out of backup. |

---

### Task 1: `SafetyStore`

**Files:**
- Create: `crates/dhruva-engine/src/safety_store.rs`
- Modify: `crates/dhruva-engine/src/lib.rs` (add `mod safety_store;` and re-export
  `SAFETY_FILE`)
- Test: unit tests in `safety_store.rs`

**Interfaces:**
- Produces:
  - `pub const SAFETY_FILE: &str = "dhruva-safety.sqlite";`
  - `pub(crate) const SAFETY_BUSY_TIMEOUT: Duration = Duration::from_millis(250);`
  - `pub(crate) const KEY_ANCHOR, KEY_BOAT_GPS, KEY_MOB, KEY_MOB_UNREADABLE, KEY_FOLLOW = "follow", KEY_FOLLOW_SUSPENDED = "follow_suspended"`. Move the first four out of `engine.rs`.
  - `pub(crate) fn is_safety_key(key: &str) -> bool`. True for the six names and for
    `mob_unreadable_N` (N from 2 to 99).
  - `pub(crate) enum SafetyOpenError { Corrupt(String), Locked(String), Other(EngineError) }`
  - `pub(crate) struct SafetyStore`, which is `Send` and not `Sync`, with:
    - `pub fn open(path: &Path) -> Result<SafetyStore, SafetyOpenError>`. Creates the
      file if missing, with an IMMEDIATE schema transaction like `Store::migrate`. Runs
      `PRAGMA quick_check`. Afterwards the busy timeout is 250 ms.
    - `pub fn is_new(&self) -> bool`: `meta.migrated` is unset.
    - `pub fn get(&self, key: &str) -> Result<Option<String>>`
    - `pub fn set(&self, key: &str, value: &str) -> Result<()>`
    - `pub fn delete(&self, key: &str) -> Result<()>`
    - `pub fn write(&mut self, set: &[(&str, &str)], delete: &[&str]) -> Result<()>`: one
      IMMEDIATE transaction.
    - `pub fn meta(&self, key: &str) -> Result<Option<String>>`
    - `pub(crate) fn tx(&mut self) -> Result<rusqlite::Transaction<'_>>`: IMMEDIATE, for
      the split.
    - `pub fn fail_writes(&self, on: bool)`: test hook, like `Store::fail_store_writes`.
  - `pub(crate) fn keep_bad(path: &Path, now: DateTime<Utc>) -> std::io::Result<PathBuf>`.
    Renames the file, `-wal` and `-shm` to `<name>.bad-<YYYYMMDDTHHMMSSZ>` (and `-wal` /
    `-shm` beside it). If that name exists it adds `-2`, `-3` and so on; it never
    overwrites.

- [ ] **Step 1: Write the failing tests** in `safety_store.rs`:
  - `open_creates_wal_full_v1` (`journal_mode` = `wal`, `synchronous` = 2,
    `user_version` = 1, `is_new()`);
  - `round_trip_and_reopen`;
  - `write_is_all_or_nothing`: a trigger refuses one row, and neither the set nor the
    delete happens;
  - `writes_wait_250ms_not_5s`: another connection holds `BEGIN IMMEDIATE`;
    `set` returns `Err` within 600 ms;
  - `garbage_file_is_corrupt`: 4 KiB of random bytes gives `Err(Corrupt(_))`;
  - `newer_version_refused`: `user_version` 2 gives `Err(Other(_))`;
  - `eight_opens_of_a_new_file_all_succeed`: copy the barrier pattern of
    `store.rs::concurrent_opens_of_a_new_database_all_succeed`;
  - `keep_bad_never_overwrites`: two calls at the same `now` give two different paths,
    and both exist;
  - `is_safety_key_cases`: true for `anchor`, `boat_gps`, `mob`, `mob_unreadable`,
    `mob_unreadable_7`, `follow`, `follow_suspended`; false for `mob_unreadable_x`,
    `variation`, `s52`, `recording_track`.
- [ ] **Step 2:** `dhruva-build cargo test -p dhruva-engine safety_store` fails to compile.
- [ ] **Step 3:** Implement. Reuse `enable_wal` from `store.rs`: make it `pub(crate)` and
  give it a timeout argument. A `quick_check` result other than `ok`, or SQLite
  `NotADatabase` / `DatabaseCorrupt` at open, gives `Corrupt`. `DatabaseBusy` after the
  5 s open wait gives `Locked`.
- [ ] **Step 4:** Run the same command. All pass.
- [ ] **Step 5:** Commit: `Safety store: a small SQLite file for safety state`.

### Task 2: Split and pairing between the two files

**Files:**
- Create: `crates/dhruva-engine/src/safety_split.rs`
- Modify: `crates/dhruva-engine/src/store.rs`
- Test: unit tests in `safety_split.rs`, plus `store.rs` tests

**Interfaces:**
- Consumes: Task 1.
- Produces:
  - In `store.rs`:
    - `const SCHEMA_VERSION: i64 = 5` (the newest accepted) and `const TABLES_VERSION: i64 = 4`
      (the newest `migrate` builds). `migrate` never writes 5.
    - `pub fn schema_version(&self) -> Result<i64>`
    - `pub(crate) fn safety_keys(&self) -> Result<Vec<(String, String)>>`: every settings
      row where `is_safety_key` is true.
    - `pub(crate) fn safety_store_id(&self) -> Result<Option<Uuid>>`: the
      `safety_store_id` setting.
    - `pub(crate) fn finish_safety_split(&mut self, store_id: Uuid) -> Result<()>`: one
      IMMEDIATE transaction. It deletes every safety key, sets `safety_store_id`, and
      sets `user_version` to 5. Running it twice changes nothing.
  - In `safety_split.rs`:
    - `#[doc(hidden)] pub enum SplitStep { KeysCopied, MainTidied }`
    - `pub(crate) struct SplitOutcome { pub safety_lost: bool, pub ids_differed: bool }`
    - `pub(crate) fn split(safety: &mut SafetyStore, main: Option<&mut Store>, now: DateTime<Utc>, stop_after: Option<SplitStep>) -> Result<SplitOutcome>`
    - `stop_after` returns `Err(EngineError::Store("stopped for a test".into()))` right
      after that step.

**Rules for `split`**, from the spec §5 and the pairing rows of §6:

| Safety store | Main | Action |
|---|---|---|
| `is_new()` | open, version ≤ 4 | One safety transaction: re-check `is_new` inside it, copy `safety_keys()` unchanged, set `store_id` and `migrated`. Then `finish_safety_split`. |
| `is_new()` | open, version 5 or `safety_store_id` set | Set `store_id` and `migrated`, then `finish_safety_split`. Return `safety_lost: true`. |
| `is_new()` | `None` (unavailable) | Write nothing and return `safety_lost: true`. `migrated` stays unset, so the next open tries again. |
| migrated | open | `finish_safety_split(store_id)`. `ids_differed` is true if main had a different id. Log it. Nothing sounds. |
| migrated | `None` | Nothing. |

- [ ] **Step 1: Write the failing tests.** Build v4 files with the `store.rs` helper style
  (`v3_file`).
  - `v4_keys_move_to_safety`: a v4 main holds an armed `anchor`, `boat_gps=true`, a `mob`,
    `mob_unreadable`, `mob_unreadable_2`, plus `s52` and `variation`. After `split`, the
    five safety keys are in safety with byte-equal values and gone from main. `s52` and
    `variation` stay in main. Main is version 5, and `safety_store_id` equals
    `meta.store_id`.
  - `unreadable_mob_copied_unchanged`: `mob` = `"{not json"` comes out byte-equal.
  - `stop_after_keys_copied_then_rerun`: the first call stops after `KeysCopied`. Main
    still holds the keys and is version 4. A second `split` copies nothing new (count the
    rows), tidies main, and the values are unchanged.
  - `rerun_ten_times_is_stable`: run `split` ten times. Dump both files each time; the
    dumps match after the first run.
  - `two_engines_migrate_once`: eight threads, each opening its own `SafetyStore` and
    `Store` on one v4 folder, call `split` at once. All return `Ok`, `meta.migrated` is
    written once (check that its value never changes), and the keys are present.
  - `old_main_keys_ignored_after_split`: split, then set `anchor` to another config
    directly in main and set main `user_version` back to 4. `split` again: safety keeps
    its anchor, and main's key is deleted.
  - `paired_main_with_new_safety_is_lost`: split, delete the safety files, open a new
    safety store, `split`. Gives `safety_lost: true`, and main is paired to the new id.
  - `unavailable_main_leaves_safety_new`
  - `store.rs`: `migrate_never_writes_5`, `version_5_opens`, `version_6_refused` (rename
    the old `rejects_newer_schema` to use 6).
- [ ] **Step 2:** `dhruva-build cargo test -p dhruva-engine split` fails.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** The same command passes, and so do `dhruva-build cargo test -p dhruva-engine store::`.
- [ ] **Step 5:** Commit: `Safety store: move safety keys out of the main file, crash-safe`.

### Task 3: Engine reads and writes safety state through the safety store

`core` gains the safety store. Main stays in `core` for now; Task 4 moves it out. The MOB
sidecar's writing goes.

**Files:**
- Modify: `crates/dhruva-engine/src/engine.rs`, `crates/dhruva-engine/src/mob_sidecar.rs`,
  `crates/dhruva-engine/src/store.rs`
- Test: `crates/dhruva-engine/tests/safety.rs` (new); adjust `tests/mob.rs` sidecar tests

**Interfaces:**
- Consumes: Tasks 1–2.
- Produces:
  - `Core.safety: SafetyStore`
  - `#[doc(hidden)] pub struct OpenHooks { pub stop_after: Option<SplitStep> }`, with
    `Default`
  - `#[doc(hidden)] pub fn Engine::open_with_hooks(cfg: EngineConfig, hooks: OpenHooks) -> Result<Engine>`.
    `Engine::open(cfg)` calls it with `OpenHooks::default()`.
  - `#[doc(hidden)] pub fn Engine::fail_safety_writes(&self, on: bool)`.
    `fail_store_writes` keeps its meaning for main.

**Changes:**
- **Open:** open the safety store first, then main as today, then `split`. Read `anchor`,
  `boat_gps` and `mob` / `mob_unreadable*` from safety.
- **Writes:** `set_boat_gps`, `arm_anchor`, `disarm_anchor`, `save_mob`, the unreadable
  copy, and `find_unreadable_key` all use safety.
- **Sidecar:** `restore_mob(&SafetyStore, sidecar, now)` keeps today's merge rules
  unchanged: the sidecar is newest; a bad sidecar gets a `.bad` copy and never hides the
  stored MOB.
  - After a restore from the sidecar, the first successful safety save removes the file.
  - No code writes the sidecar any more. Delete `mob_sidecar::write`.
- **Store cleanup:** `Store::set_setting_quick` and the `mob` / anchor paths in `store.rs`
  go if unused. `start_recording_quick` and `append_track_point_quick` stay until Task 5.
- **`clear_mob`:** for this task it upserts the waypoints in main (existing
  `Store::clear_mob` without the setting delete), then deletes `mob` in safety. Task 6
  replaces this with the ordered two-step.

- [ ] **Step 1: Write the failing tests** in `tests/safety.rs`, using the
  `tests/common` helpers:
  - `fresh_open_makes_both_files_and_pairs_them`
  - `arm_survives_reopen_from_safety_file`: drop the engine; open the safety file with
    rusqlite; `anchor` is there and main has no `anchor` row.
  - `mob_press_with_main_locked_survives_kill`: a second connection holds
    `BEGIN IMMEDIATE` on `dhruva.sqlite`. `mark_mob()` returns `Active` within 250 ms with
    `save_error == None`. Drop the engine with the lock still held. No `mob.json` exists.
    Release the lock and reopen: the MOB is active with the same mark ids.
  - `arm_and_boat_gps_on_time_with_main_locked`: under the same lock, `set_boat_gps(true)`,
    `arm_anchor`, `disarm_anchor` each return `Ok` in under 250 ms.
  - `safety_write_failure_keeps_old_rules`: with `fail_safety_writes(true)`:
    - `arm_anchor` returns `Err` and the watch is unchanged;
    - `disarm_anchor` returns `Err` and the watch stays armed;
    - `mark_mob` returns `Active`, `save_error` is set, and after
      `fail_safety_writes(false)` plus 10 s of fake clock and a `tick()`, the MOB is saved.
  - `migrates_v4_with_armed_watch_and_mob`: build a v4 folder (helper in
    `tests/common`: `v4_folder(dir, anchor, mob_json)`). Open: the watch is armed and the
    MOB is active.
  - `crash_at_each_split_step_keeps_watch_and_mob`: for each `SplitStep`, call
    `open_with_hooks` (expect `Err`), then `Engine::open`. The watch is armed and the MOB
    is active, with no duplicate marks.
  - `old_sidecar_is_restored_then_removed`: a v4 folder with an older `mob` in main and a
    newer `mob.json`. The open shows the sidecar's marks. After the next save, `mob.json`
    is gone.
  - `bad_old_sidecar_keeps_bad_copy`: copy today's `tests/mob.rs` case with the folder in
    v4 form.
  - `second_engine_sees_disarm`: engine A is armed. Open engine B on the same folder;
    B is armed. A disarms. Drop both, reopen: disarmed.
- [ ] **Step 2:** `dhruva-build cargo test -p dhruva-engine --test safety` fails.
- [ ] **Step 3:** Implement the changes above.
- [ ] **Step 4:** Run these, which must pass:
  - `dhruva-build cargo test -p dhruva-engine --test safety --test mob --test engine`
  - the anchor unit tests (`dhruva-build cargo test -p dhruva-engine anchor`).

  Sidecar tests in `tests/mob.rs` that check the sidecar is *written* are deleted. The
  ones that check it is *read* stay.
- [ ] **Step 5:** Commit: `Safety store: anchor, Boat GPS and MOB saved in the safety file; MOB sidecar no longer written`.

### Task 4: Main store out of `core`

**Files:**
- Create: `crates/dhruva-engine/src/data_slot.rs`
- Modify: `crates/dhruva-engine/src/engine.rs` (and `tides.rs` if it names `CoreSettings`),
  `crates/dhruva-engine/src/error.rs`
- Test: `tests/safety.rs`

**Interfaces:**
- Consumes: Task 3.
- Produces:
  - `pub(crate) enum DataSlot { Open(Store), Unavailable(DataStoreError) }`
  - `pub(crate) fn DataSlot::store(&mut self) -> Result<&mut Store>`: `Unavailable` gives
    `Err(EngineError::DataUnavailable(msg))`.
  - `#[derive(Debug, Clone, PartialEq)] pub struct DataStoreError { pub message: String, pub can_start_new: bool }`
  - `EngineError::DataUnavailable(String)`, with the message shown as it is: `#[error("{0}")]`.
  - `Inner.data: Mutex<DataSlot>`. `Core` no longer has `store`.
  - `DataSettings<'a>(&'a Mutex<DataSlot>)` replaces `CoreSettings` for tides.

**Changes:** every remaining `core.store.*` call moves to `data`, following the lock
order `data` then `core`:
- chart groups, active group, detail, hidden, S-52, CM93 offsets, `chart_dirs`,
  `variation`, tide settings;
- `save_waypoint`, `delete_waypoint`, `save_route`, `activate_route` (read under `data`,
  release it, then take `core`);
- `start_track` and `stop_track` (write under `data`, then take `core` to set or clear
  `recording`);
- `settle_after_install`.

Where a setter changes both the stored value and in-memory state, hold `data` across both
so that two setters cannot interleave. Track point appends and the MOB track start stay on
`core` with the quick timeout for now, through a temporary main connection in `Core`
named `track_store`. Task 5 removes it.

Update the lock section of the `engine.rs` module docs for the new rule.

- [ ] **Step 1: Write the failing tests** in `tests/safety.rs`:
  - `safety_calls_on_time_while_main_locked_5s`: open with the tick thread
    (`real_clock_engine` from `tests/common/timing.rs`) and no track recording. A second
    connection holds `BEGIN IMMEDIATE` on main for 5 s. Meanwhile each of these returns
    in under 250 ms:
    - `mark_mob`, `move_mob_mark`, `silence_mob`, `set_mob_target`;
    - `arm_anchor`, `disarm_anchor`, `set_boat_gps`;
    - `push_fix`;
    - `deactivate_route`.

    The `Anchor` events show no gap between ticks longer than 1.2 s.
  - `chart_setting_while_main_locked_does_not_block_tick`: `set_chart_detail` on another
    thread blocks up to 5 s. The tick gaps stay under 1.2 s.
- [ ] **Step 2:** `dhruva-build cargo test -p dhruva-engine --test safety` fails (gaps of
  about 5 s).
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run `dhruva-build cargo test -p dhruva-engine --test safety --test engine --test tides --test cm93` and `--test gpx`; all pass.
- [ ] **Step 5:** Commit: `Engine: main data file out of the core lock`.

### Task 5: Track writer queue

**Files:**
- Create: `crates/dhruva-engine/src/track_writer.rs`
- Modify: `crates/dhruva-engine/src/engine.rs`, `crates/dhruva-engine/src/store.rs`
- Test: unit tests in `track_writer.rs`; `tests/safety.rs`; one `#[ignore]` speed test

**Interfaces:**
- Consumes: Task 4 (`DataSlot`, which the writer waits on while main is unavailable).
- Produces:
  - `pub(crate) enum TrackOp { Start { id: Uuid, name: String, started: DateTime<Utc> }, Point { id: Uuid, p: TrackPoint } }`
  - `pub(crate) const TRACK_QUEUE_MAX: usize = 20_000;`
  - `pub(crate) struct TrackQueue`. Its methods:
    - `fn push(&self, op: TrackOp) -> bool` (false when full; counts the drop);
    - `fn dropped(&self) -> u64`;
    - `fn take_gone(&self) -> Option<Uuid>`.
  - `pub(crate) fn spawn_writer(q: Arc<TrackQueue>, db_path: PathBuf, stop: Receiver<()>) -> JoinHandle<()>`.
    It opens its own `Store`, writes up to 500 ops per transaction in order, and retries
    every 10 s while it cannot open or write.
    - `Start` inserts the track row and sets `recording_track` in one transaction.
    - A `Point` for a deleted track is skipped and that id is reported by `take_gone`.
  - `#[doc(hidden)] pub fn Engine::track_points_dropped(&self) -> u64`

**Changes:**
- `record_track_point` pushes a `Point`.
- The MOB track start makes the id under `core` and pushes `Start` before the points.
  `mob_track_pending` and its retry go.
- `core` checks `take_gone` and stops recording.
- Remove `Core.track_store`, `start_recording_quick` and `append_track_point_quick`.
- On engine drop, the writer drains what it can in at most 1 s, then stops.

- [ ] **Step 1: Write the failing tests:**
  - unit `keeps_order_across_batches` (1,200 ops);
  - unit `full_queue_drops_new_and_counts`;
  - unit `deleted_track_reported_by_take_gone`;
  - `mob_track_points_reach_main_after_lock`: while main is locked for 5 s, press MOB and
    push 30 fixes 15 m apart, one a second (fake clock). The calls stay under 250 ms.
    After the lock is released, `get_track` shows 30 points in order.
  - `mob_survives_kill_with_main_locked_and_full_queue`: set the queue to its maximum
    (`#[doc(hidden)] pub fn Engine::set_track_queue_max(&self, n: usize)`, set to 50).
    Lock main, press MOB, push 100 fixes, drop the engine, reopen. The MOB is active, and
    `track_points_dropped` was at least 50 before the drop.
  - `realistic_import_with_recording_keeps_safety_on_time`: import a 100,000-point GPX
    track (write the file with `write_big_track` from `tests/common/timing.rs`) while recording and with the
    tick running. Every safety call from Task 4's list stays under 250 ms. Afterwards the
    recorded points are all in main.
  - `#[ignore] perf_two_million_point_import_safety_on_time`: the same with 2,000,000
    points. Run it with `dhruva-build cargo test --release -p dhruva-engine --test safety -- --ignored perf_`.
  - `core_never_waits_on_main` (guards the lock rule): with main locked by a second
    connection for 3 s, a recording track, an active MOB and following, run 60 ticks and
    fixes on the fake clock. No call takes 250 ms or more. Prove it is a real guard: once,
    by hand, make `record_track_point` write to main directly, see the test fail, and
    revert. Note that in the commit body.
- [ ] **Step 2:** The tests fail.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run `dhruva-build cargo test -p dhruva-engine track_writer` and
  `--test safety --test mob --test engine`; all pass.
- [ ] **Step 5:** Commit: `Tracks: points reach the main file through a bounded queue, off the core lock`.

### Task 6: MOB clear and route delete across the two files

**Files:** `crates/dhruva-engine/src/engine.rs`, `crates/dhruva-engine/src/store.rs`;
tests in `tests/safety.rs`.

**Interfaces:**
- Consumes: Tasks 3–5.
- Produces:
  - `Core.mob_gen: u64`, raised on every MOB change (press, move, target, silence, a
    restore, a clear).
  - `#[doc(hidden)] pub fn Engine::pause_clear_after_waypoints(&self, f: Option<Arc<dyn Fn() + Send + Sync>>)`
    (test hook).
  - `#[doc(hidden)] pub fn Engine::stop_route_delete_after_follow(&self, on: bool)` (test
    hook: the main delete returns `Err` as a crash would).

**Order** (spec §4.2):
1. Under `core`, copy the marks, `mob_gen` and the due unreadable copy. Release `core`.
2. Under `data`, upsert the waypoints (`Store::save_waypoints(&mut self, &[Waypoint])`,
   one transaction, 5 s timeout). This replaces `Store::clear_mob`.
3. Under `core`: if `mob_gen` moved, go back to step 1, at most three tries, then
   `Err(EngineError::InvalidInput("The MOB changed during Clear; try again"))`. Otherwise
   delete `mob` and write the unreadable copy in one safety `write`. A failed step 2 or 3
   returns `Err` and the MOB stays active.

**Route delete** (spec §4.1): under `core`, if this route is being followed, delete
`follow` in safety and stop following, then release `core`. Then, under `data`, delete the
route.

- [ ] **Step 1: Write the failing tests:**
  - `clear_with_main_locked_fails_and_mob_stays`
  - `crash_between_waypoints_and_mob_delete_no_duplicates`: the pause hook drops the
    engine at that point (run the clear on a thread and drop from the hook). Reopen: the
    MOB is active. `clear_mob` → `Ok`, and `list_waypoints` has each mark id once.
  - `press_during_clear_restarts_it`: the hook calls `mark_mob` once. The result holds
    both marks' waypoints, and the MOB is cleared.
  - `delete_followed_route_crash_leaves_route_and_no_follow`: `stop_route_delete_after_follow(true)`.
    The delete returns `Err`. After reopen the route exists and nothing is followed.
- [ ] **Step 2:** The tests fail. **Step 3:** Implement. **Step 4:**
  `dhruva-build cargo test -p dhruva-engine --test safety --test mob` passes.
- [ ] **Step 5:** Commit: `MOB clear and route delete: a set order across the two files`.

### Task 7: Following survives a restart

**Files:** `crates/dhruva-engine/src/follow.rs`, `crates/dhruva-engine/src/engine.rs`;
tests in `follow.rs` and `tests/safety.rs`.

**Interfaces:**
- Consumes: Tasks 3, 6.
- Produces:
  - `#[derive(Serialize, Deserialize)] pub(crate) struct SavedFollow { pub version: u32 /* 1 */, pub route: Route, pub arrival_radius_nm: f64, pub next: usize, pub leg_start: Option<LatLon>, pub finished: bool }`
  - `RouteFollower::saved(&self) -> SavedFollow`
  - `RouteFollower::from_saved(s: SavedFollow) -> Option<RouteFollower>`: `None` unless
    the version is 1, every position is valid, `next <= points.len()` and the radius is
    finite and positive.
  - `pub fn Engine::follow_note(&self) -> Option<String>`: one of the two restored texts
    from Global Constraints, until `deactivate_route` or a new `activate_route`.

**Saving:**
- `follow` is written on `activate_route`, and whenever `next`, `leg_start` or `finished`
  changes after `update`. Compare with the last saved value so that it is written at most
  once per change.
- The MOB's first press moves `follow` to `follow_suspended` in one `write`. Resume moves
  it back; discard deletes it.
- A failed save is logged and retried on the next change. Following itself never stops
  because a save failed.

**Restore on open:**
- `follow` resumes following, with the note `Following <route> (restored)`.
- `follow_suspended` restores `core.suspended`, so the MOB screen shows the suspended
  route and `clear_mob` offers it.
- After main opens, if `get_route(id)` is `NotFound`, the note becomes
  `Route deleted; following the saved copy`. A main read error changes nothing.
- An unreadable `follow` is kept as it is, nothing is followed, and the note is
  `Saved route following could not be restored`.

- [ ] **Step 1: Write the failing tests:**
  - unit: `saved_round_trip_mid_route`, `from_saved_rejects_bad`;
  - `follow_resumes_after_reopen_at_same_leg`;
  - `restored_follow_keeps_leg_after_clock_step`: restore, then step the fake clock back
    1 h and forward 2 h, with fixes. `next_index` is unchanged until the boat reaches the
    arrival radius, and `finished` stays false;
  - `suspended_route_survives_restart_and_resumes_after_clear`;
  - `deleted_route_followed_from_copy_with_note`: delete the route's rows directly in
    main with rusqlite, then reopen;
  - `follow_works_with_main_corrupt`: after Task 8 is in, move this test there if
    ordering needs it;
  - `editing_route_does_not_change_followed_legs`.
- [ ] **Steps 2–4:** fail, implement, then pass with
  `dhruva-build cargo test -p dhruva-engine follow --test safety`.
- [ ] **Step 5:** Commit: `Route following: survives a restart, from a copy in the safety file`.

### Task 8: Startup when the main file is missing, corrupt or locked

**Files:** `crates/dhruva-engine/src/data_slot.rs`, `crates/dhruva-engine/src/engine.rs`;
tests in `tests/safety.rs`.

**Interfaces:**
- Consumes: Tasks 2, 4.
- Produces:
  - `EngineEvent::DataStore(Option<DataStoreError>)`
  - `pub fn Engine::data_store_error(&self) -> Option<DataStoreError>`
  - `pub fn Engine::take_data_notice(&self) -> Option<String>`: returns
    `Marks, routes and tracks file was missing; a new one was started.` once.
  - `pub fn Engine::start_new_data_file(&self) -> Result<()>`:
    - only while `can_start_new` is true, otherwise `InvalidInput`;
    - renames main with `safety_store::keep_bad`, opens a fresh main, and runs
      `finish_safety_split(store_id)`;
    - sends `DataStore(None)` and `DataChanged`.

**Open order** (spec §6):
1. Safety store.
2. Restore anchor, MOB and follow.
3. Start the tick.
4. Open main on the thread `dhruva-data-open`, then `split` and the rest of today's
   main-dependent setup (charts settings, recording, import cleanup).

Until main is open, `data` is `Unavailable` with `can_start_new: false`, and setters
return `DataUnavailable`. The chart settings use defaults until main opens; then they
apply them and send `ChartsChanged`. This changes when `ChartsChanged` arrives, so check
`wait_for_first_chart_scan` still covers it.

| Main at open | Result |
|---|---|
| Missing, and safety's `migrated` older than this open | Create it. The notice is set. |
| Corrupt (`NotADatabase` / `DatabaseCorrupt`, or `quick_check` not `ok`) | `Unavailable { message: "Marks, routes and tracks could not be opened: <reason>. The file has not been changed.", can_start_new: true }`. Never retried, never touched. |
| Locked past 5 s | `Unavailable { can_start_new: false }` with the same message, retried every 10 s. Cleared when it opens. |

- [ ] **Step 1: Write the failing tests:**
  - `main_corrupt_engine_opens_and_watches_restore`: arm and MOB, drop, fill main with
    random bytes (keep a hash), open. `open` is `Ok`, the watch is armed, the MOB is
    active, following resumes, `data_store_error().unwrap().can_start_new` is true, and
    the file hash is unchanged.
  - `writes_refused_while_main_corrupt`: `save_waypoint`, `save_route`, `start_track`,
    `gpx_import` and `set_chart_detail` each return `Err(DataUnavailable(_))`, with no
    panic and the hash unchanged.
  - `start_new_data_file_keeps_bad_and_pairs`
  - `main_missing_after_pairing_makes_new_with_notice`
  - `main_locked_at_open_watches_first`: a second connection holds main's write lock for
    6 s across `open`. `open` returns in under 1 s, the anchor is armed, ticks run, and
    `data_store_error` is `Some`. After the release and at most 10 s more, it is `None`
    and `list_waypoints` works.
  - `follow_works_with_main_corrupt` (from Task 7)
- [ ] **Steps 2–4:** fail, implement, then pass with
  `dhruva-build cargo test -p dhruva-engine --test safety --test engine`.
- [ ] **Step 5:** Commit: `Engine: opens and runs its alarms when the main data file is broken`.

### Task 9: Startup when the safety file is missing, corrupt or locked

**Files:** `crates/dhruva-engine/src/engine.rs`; tests in `tests/safety.rs`.

**Interfaces:**
- Consumes: Tasks 1–3, 8.
- Produces: nothing new in the public API. It reuses `MobWatch::state_lost`,
  `mob_restore_error` and `anchor_restore_error`.

**Rules** (spec §6):
- **Safety corrupt:** `keep_bad` it, open a new one, and `split` (which gives
  `safety_lost`).
- **Safety missing while main is paired:** `split` gives `safety_lost`.
- **`safety_lost`:**
  - The MOB is `StateLost` and sounds.
  - `mob_restore_error` is `MOB STATE LOST ON RESTART — mark again if still needed (the safety file could not be read<; a copy is in PATH>)`.
  - `anchor_restore_error` is `Anchor watch state was lost. Arm again if needed.`
  - `boat_gps` is `None`.
  - Main's leftover keys are never used.
- **Safety locked past 5 s at open:**
  - Same as lost, but the file is not renamed. Core runs with a placeholder that fails
    every write, so arm is refused and a MOB stays in memory with "NOT SAVED".
  - The thread `dhruva-safety-open` retries every 10 s. When it opens:
    - a stored anchor is armed if the watch is still disarmed;
    - a stored MOB is restored if the in-memory MOB has no marks;
    - if the in-memory MOB has marks, the stored `mob` JSON is first copied to the next
      free `mob_unreadable*` key (never overwritten), then the in-memory MOB is saved;
    - `boat_gps` is read if still `None`;
    - the strips clear.

  Implement the placeholder as `Core.safety: SafetySlot`, where
  `enum SafetySlot { Open(SafetyStore), Waiting }`.

- [ ] **Step 1: Write the failing tests:**
  - `safety_corrupt_sounds_state_lost_and_keeps_bad`: armed and a MOB, drop, corrupt the
    safety file, open. The MOB cause is `StateLost` and sounding, `anchor_restore_error`
    has the text, `boat_gps` is `None`, a `.bad-` file exists, and the main keys (planted
    as v4 leftovers) are not restored.
  - `safety_missing_while_paired_sounds_state_lost`
  - `safety_locked_at_open_then_restored`: another connection holds safety's write lock
    across `open` and for 7 s. `StateLost` sounds, and `arm_anchor` returns `Err`. After
    the release and a tick 10 s later, the stored watch is armed.
  - `safety_locked_mob_pressed_meanwhile_keeps_both`: the stored MOB's JSON ends up in
    `mob_unreadable` (or `_N`), and the in-memory MOB is saved as `mob`.
  - `fresh_install_does_not_sound`: a guard.
- [ ] **Steps 2–4:** fail, implement, then pass with
  `dhruva-build cargo test -p dhruva-engine --test safety --test mob`.
- [ ] **Step 5:** Commit: `Safety store: a lost or locked safety file sounds, never starts silent`.

### Task 10: Bridge and app: the data-file strip and the restored-follow note

**Files:**
- Modify:
  - `app/rust/src/api.rs` (regenerate with `flutter_rust_bridge_codegen generate` in
    `app/`; never edit the generated files);
  - `app/lib/engine/engine_api.dart`;
  - `app/test/fakes/fake_engine_api.dart`;
  - `app/lib/map/chart_screen.dart`;
  - `app/lib/theme.dart`, if a new size is needed.
- Create: `app/lib/widgets/data_store_strip.dart`, `app/test/data_store_strip_test.dart`

**Interfaces:**
- Consumes: Tasks 7–8.
- Produces:
  - Bridge: `data_store_error() -> Option<DataStoreErrorDto { message: String, can_start_new: bool }>`,
    `start_new_data_file() -> Result<(), BridgeError>`, `take_data_notice() -> Option<String>`,
    `follow_note() -> Option<String>`, and the event `DataStore(Option<DataStoreErrorDto>)`.
  - Dart `EngineApi`: `DataStoreErrorDto? dataStoreError()`, `Future<void> startNewDataFile()`,
    `String? takeDataNotice()`, `String? followNote()`.
  - `class DataStoreStrip extends StatelessWidget { const DataStoreStrip({required this.error, required this.onStartNew}); }`

**Behaviour:**
- **Strip:** placed under the simulator banner, built like `SimulatorBanner` with the
  theme's banner colours. It shows `error.message`. The `Start a new data file` button
  appears only when `canStartNew`.
- **Button:** opens a confirm dialog ("Start a new data file? The old one is kept as a
  .bad copy."), and only after Yes calls `startNewDataFile`.
- **Notices:** `takeDataNotice()` and `followNote()` show once as a SnackBar after the
  first frame.

- [ ] **Step 1: Write the failing widget tests** (`FakeEngineApi`):
  - `strip_shows_message_and_button_when_can_start_new`
  - `no_button_when_locked`
  - `button_asks_before_starting`: Cancel calls nothing; Yes calls once.
  - `strip_in_compact_and_comfortable`: the button is at least 40 × 40 (48 × 48 in
    Comfortable), no overflow, under the Linux override as well.
  - `night_mode_has_no_white`
  - `follow_note_shown_once`
  - Rust bridge test: `data_store_error_none_on_fresh_open`.
- [ ] **Step 2:** `cd app && dhruva-build flutter test -j 1 test/data_store_strip_test.dart` fails.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run these; all pass:
  - the same test;
  - `dhruva-build flutter test -j 1 test/chart_screen_test.dart`;
  - `dhruva-build flutter analyze`;
  - `dart format --set-exit-if-changed lib test`;
  - `dhruva-build cargo test -p dhruva_bridge`.
- [ ] **Step 5:** Commit: `App: strip for a broken data file, with a button to start a new one`.

### Task 11: Android backup leaves the safety file out

**Files:**
- Create:
  - `app/android/app/src/main/res/xml/data_extraction_rules.xml`, for Android 12 and later
    (`<cloud-backup>` and `<device-transfer>`);
  - `app/android/app/src/main/res/xml/backup_rules.xml`, for older versions
    (`<full-backup-content>`).

  Each holds `<exclude domain="file" path="dhruva-safety.sqlite"/>`, plus the `-wal` and
  `-shm` paths.
- Modify: `AndroidManifest.xml`. In `<application>` add
  `android:dataExtractionRules="@xml/data_extraction_rules"` and
  `android:fullBackupContent="@xml/backup_rules"`.
- Test: `app/test/android_backup_rules_test.dart`. It reads the three files as text and
  checks that each rules file excludes the three names, that the manifest names both
  files, and that neither file excludes `dhruva.sqlite`.

Check where `getApplicationSupportDirectory()` points on Android: it is the `files`
domain. If it is not, use the domain that matches, and say so in the commit.

- [ ] **Steps 1–4:** write the test, see it fail, add the files, see it pass with
  `cd app && dhruva-build flutter test -j 1 test/android_backup_rules_test.dart`.
  Do not run a local APK build; CI builds `flutter build apk --debug`.
- [ ] **Step 5:** Commit: `Android: leave the safety file out of backup`.

### Task 12: Docs and wrap-up

**Files:**
- `docs/superpowers/specs/2026-12-22-safety-store-design.md`: mark "Built" lines where
  the build differs.
- `docs/superpowers/specs/2026-12-21-navigation-basics-design.md`: §1.2 gap closed, a one
  line note.
- `crates/dhruva-engine/src/engine.rs`: module docs, "Threads and locks", final check.

**Note the one deliberate difference from the spec.** The spec (§5 step 5) deletes
`mob.json` during the split. The plan keeps today's reviewed restore rules instead: a
leftover sidecar is read at restore and removed after the first safety save (Task 3). The
outcome is the same: the sidecar is deleted only once the safety file holds that MOB.

- [ ] **Step 1:** Update the docs.
- [ ] **Step 2:** Run the final local check:
  - `dhruva-build cargo test -p dhruva-engine`
  - `dhruva-build cargo clippy --workspace -- -D warnings`
  - `dhruva-build cargo fmt --check`

  The full suite is CI's job on the PR.
- [ ] **Step 3:** Delete `~/.cache/dhruva-scratch/safety-store/`.
- [ ] **Step 4:** Commit: `Safety store: docs`. Then ask Opus for the final whole-branch
  review.
