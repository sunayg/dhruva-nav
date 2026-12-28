<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# AI part 2: with Dhruva open. Implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Status:** the user asked on 2026-12-28 for all parts to be planned and built
without another approval. Code facts are from `863957e`. `crates/dhruvad` (part 1,
Task 7) was not there yet, so Tasks 8 and 10 follow part 1's plan for it.

**Goal:** a let-in AI app can read the live position, alarm state and downloaded
weather while Dhruva is open, and propose a route, marks or following a saved
route, which only a person in Dhruva can approve.

**Architecture:** while Dhruva is open, its bridge listens on a second local socket
and answers a short closed list of questions from let-in apps. A proposal is a
small file in the MCP server's folder. Dhruva reads it as untrusted text, the
engine checks it, and it waits in the drafts strip plugins already use.

**Tech stack:** Rust 2024, rustix, serde_json, `hmac` 0.12 (in `Cargo.lock`
already), Flutter, flutter_rust_bridge.

**Spec:** `docs/superpowers/specs/2026-12-28-ai-stage-design.md`, §3, §5, §6 with
"Drafts", §9 part 2 and §12. Read it first.

## Global constraints

- The engine crate never depends on `dhruva-ai-tools`. Files in `SAFETY_FILES`
  (`crates/dhruva-engine/tests/no_network_in_safety.rs`) never mention the AI
  crates or drafts. No `rmcp` or tokio in the app.
- No tool on the design's §3 "no tool" list. Nothing sent over a socket or read
  from a file can approve a draft.
- 20 drafts and 24 hours for each app. A follow draft lasts 15 minutes, needs
  Routes and an open Dhruva.
- Position needed: `boat_status`, `alarm_status`. Routes needed: `propose_follow`,
  and any saved route named in `weather`.
- Every answer names its source and age and ends `Check it on the chart. Not for
  primary navigation.` Units in field names. Times UTC, ISO 8601.
- With Dhruva closed `alarm_status` says "can't tell", never "all well".
- Linux only. UI in Compact and Comfortable, in Day, Dusk and Night. "Dhruva's MCP
  server" in text for people, never "free". SPDX `GPL-3.0-or-later` on new files.

## Decided for the whole part

| Question | Decision and why |
|---|---|
| Who accepts calls | The bridge (`app/rust`), with code from `dhruva-ai-tools`. The engine only gets plain functions, so alarm code can't reach AI code. |
| Two sockets | `ai.sock` stays as it is: only while a person holds the gate open, for apps not let in yet. The new `ai-open.sock` exists while Dhruva is open and at least one app is let in; it never takes a request to connect. Apart, because part 1's server reads "no `ai.sock`" as "gate shut". Nobody let in: no socket, no thread. |
| Proving the key | Dhruva sends 32 random bytes. The caller answers with its app id and an HMAC-SHA256 over them and the question, keyed with the key's hash, which Dhruva already has. Neither key nor hash crosses the socket and an answer can't be replayed. A program that reads the user's files can still copy it; design §4 says so. |
| Where the grant is checked | On Dhruva's side, on every call: the list is read before the work and again before the answer. The server's own check stays. |
| Threads | One listener, two workers, one minder, all at `nice` 10, as `reader.rs:444` does (Linux applies it to the calling thread). |
| Limits | Two calls at once, one for each app, so one app can't take both. Question 16 KiB, answer 64 KiB, 2 s to send a line, 10 s of work. A late worker keeps its slot until it has ended. |
| Engine locks | Position and alarm state are one copy under `core`, at most five times a second however many calls come. Route checks and weather take no `core`. The drafts queue lock is a leaf: it may be taken under `core` or `data`, and takes nothing. |
| Drafts travel as files | One path for open and closed, and a draft survives Dhruva closing. The socket only says "read draft X". The file stays until the draft has ended. |
| Two Dhruva windows | The first holds `ai-open.sock.lock`, answers and shows AI drafts. The second tries every 5 s and takes over when the first closes, reading the files again. |
| Versions | Every line has `"v":1`. An older Dhruva has no `ai-open.sock`: same answer as closed, which names an update as a cause. An unknown question or version: `Dhruva and its MCP server are different versions. Restart both.` An older server never asks. |

## Review focus

Five things the design implies but doesn't spell out. Each has a test in the task
named.

1. **The AI app asks again after a slow answer:** the same proposal twice is one
   draft, not two routes. (Task 5)
2. **The charts or the person's safety depth change after the check:** the draft is
   checked again, and Approve on the old text is refused. (Task 4)
3. **An old position:** a fix from 14 minutes ago is said to be old in the first
   line, not given as where the boat is. (Task 8)
4. **The clock is set back, or a file claims a time ahead:** no draft lives longer
   for it. (Tasks 4 and 5)
5. **Following starts from the boat:** the way to the first point is on no saved
   leg, and a "Go to" route has only that. A follow draft always says it was not
   checked. (Task 4)

## Files

New: in `crates/dhruva-engine/src`, `nav_snapshot.rs`, `plugins/forecast.rs` and
`route_check.rs`; in `crates/dhruva-ai-tools/src`, `drafts_box.rs` (drafts as files),
`socket.rs` (from `pairing.rs`), `live.rs` (`ai-open.sock`, both sides), all in the
`gate` feature, and `tools/{live.rs,propose.rs}`; in `app/rust/src`, `live_desk.rs`.
Everything else is a change to a file named in its task.

---

### Task 1: Position and alarm state in one copy

Today each is its own call taking `core` (`engine.rs:4762`, `4935`, `5397`).

**Files:** Create `crates/dhruva-engine/src/nav_snapshot.rs`; modify `lib.rs`.
Test: `crates/dhruva-engine/tests/nav_snapshot.rs`.

**Interfaces — Produces:**

```rust
pub struct FollowedRoute { pub id: Uuid, pub name: String, pub points: usize, pub status: Option<FollowStatus> }
pub struct NavSnapshot {
    pub taken: DateTime<Utc>,
    pub safety_open: bool,                    // false: the safety file is not read yet
    pub fix: Option<PositionFix>, pub fix_age_s: Option<i64>, // age by receive time (Core::last_fix_at, engine.rs:629), never below 0
    pub shown: Motion,
    pub following: Option<FollowedRoute>,
    pub anchor: AnchorState, pub anchor_config: Option<AnchorConfig>, pub anchor_error: Option<String>,
    pub mob: MobState, pub mob_error: Option<String>,
}
impl Engine { pub fn nav_snapshot(&self) -> NavSnapshot; }
```

- [ ] **Step 1: Failing tests.**

```rust
#[test] fn agrees_with_the_single_calls()          // armed, following, MOB: each field equals its own getter
#[test] fn age_is_from_the_receive_time()          // fix.time an hour old, received 5 s ago: Some(5)
#[test] fn takes_core_once_and_no_other_store_lock() // core_locks_on_this_thread +1, data_locks_on_this_thread +0
#[test] fn a_locked_safety_file_is_not_open()      // safety_open == false while the file is locked at open
```

- [ ] **Step 2:** `cargo test -p dhruva-engine --features test-hooks --test nav_snapshot`. Expected: does not compile.
- [ ] **Step 3: Implement.** Read the clock before the lock. Copy the route's id, name and point count, never its points.
- [ ] **Step 4:** Same command. Expected: PASS.
- [ ] **Step 5: Commit** `Engine: position and alarm state in one copy`.

### Task 2: Downloaded weather at points

`values_at` (`plugins/fields.rs:1506`) gives only the layers that are switched on.

**Files:** Create `crates/dhruva-engine/src/plugins/forecast.rs`; modify
`plugins/mod.rs`. Test: `crates/dhruva-engine/tests/plugin_forecast.rs`.

**Interfaces — Produces:**

```rust
pub const MAX_FORECAST_ASKS: usize = 100;
pub struct ForecastValue { pub ask: usize, pub quantity: FieldQuantity, pub level: FieldLevel,
    pub publisher: String, pub source: String, pub run_time_ms: i64, pub values: Vec<f32> }
pub struct Forecasts { pub values: Vec<ForecastValue>, pub unreadable: usize }
impl Engine { pub fn downloaded_weather(&self, asks: &[(LatLon, i64)], until: Instant) -> std::result::Result<Forecasts, HostError>; }
```

For each (publisher, source, quantity, level) and ask: the newest run with a value
there, as the layers choose (`field_render/mod.rs:557`).

- [ ] **Step 1: Failing tests.**

```rust
#[test] fn gives_fields_that_are_not_switched_on()
#[test] fn newest_run_wins_and_an_older_one_fills_in()  // run_time_ms says which was used
#[test] fn outside_area_or_time_gives_nothing()         // values empty; never the nearest value
#[test] fn an_unreadable_field_is_counted()             // plugin_test_break_field: unreadable == 1, the others stay
#[test] fn too_many_asks_and_a_passed_deadline()        // 101: TooLarge; until in the past: Busy
#[test] fn plugins_off_is_unavailable()                 // Err(Unavailable), not an empty answer
```

- [ ] **Step 2:** `cargo test -p dhruva-engine --features test-hooks --test plugin_forecast`. Expected: does not compile.
- [ ] **Step 3: Implement** with `FieldStore::sample`, one call for each field and time. Look at `until` between calls.
- [ ] **Step 4:** Same command. Expected: PASS.
- [ ] **Step 5: Commit** `Engine: downloaded weather at a point and time`.

### Task 3: One wording for route checks

**Files:** Create `crates/dhruva-engine/src/route_check.rs` by moving `Asked`,
`sentence` and `as_used` out of `crates/dhruva-ai-tools/src/tools/route.rs`, which
then uses them. Test: unit tests in the new file; existing `tests/tools.rs`.

**Interfaces — Produces:**

```rust
pub struct Asked { pub min_depth_m: f64, pub clearance_m: f64 }
impl Asked { pub fn fault(self, class: SegmentClass, base_map_only: bool) -> Option<(String, String)>; }
/// Worst first: charted land, base-map land, shallow, no depths. Empty: all legs clear.
pub fn findings(results: &[SegmentResult], asked: Asked, max_named: usize) -> Vec<String>;
```

- [ ] **Step 1: Failing tests.**

```rust
#[test] fn every_kind_is_told_worst_first()   // ["Leg 3 crosses land.", "Legs 1 and 2 have a danger or water shallower than 5.0 m.", "Leg 4 has water with no chart depths."]
#[test] fn many_legs_are_cut_with_a_count()   // max_named 3, legs 1..=10: "Legs 1, 2, 3 and 7 more cross land."
#[test] fn all_clear_is_empty()
```

- [ ] **Step 2:** `cargo test -p dhruva-engine route_check`. Expected: does not compile.
- [ ] **Step 3: Move and implement.** `check_route`'s answers stay word for word as they are.
- [ ] **Step 4:** Same command, and `cargo test -p dhruva-ai-tools --features reader --test tools`. Expected: PASS with no change to `tests/tools.rs`.
- [ ] **Step 5: Commit** `Route check: one wording for tools and drafts`.

### Task 4: AI drafts in the engine

**Files:** Modify `crates/dhruva-engine/src/{drafts.rs,engine.rs,lib.rs}`,
`crates/dhruva-engine/tests/{drafts.rs,no_network_in_safety.rs}`. Test:
`crates/dhruva-engine/tests/ai_drafts.rs`.

**Interfaces — Consumes:** Task 3. **Produces:**

```rust
pub enum DraftSource { Plugin(String), Ai(Uuid) }              // the app's id in the list of connected apps
pub enum DraftData { NewRoute(Route), NewMarks(Vec<Waypoint>), NewTrack(Track), StartRoute(Route) }
pub enum DraftKind { Route, Marks, Track, StartRoute }
pub const FOLLOW_LIFETIME_MS: i64 = 15 * 60 * 1000;
pub enum DraftCheck { NotYet, Done { worst: Option<String>, findings: Vec<String>, min_depth_m: f64 }, Failed(String) }
// Draft and DraftSummary gain `check: Option<DraftCheck>`: Some for an AI's route and follow drafts. The hash covers it.
impl DraftSummary { pub fn warning(&self) -> Option<String>; pub fn check_note(&self) -> Option<String>; }

pub struct AiDraft { pub id: Uuid, pub app: Uuid, pub app_name: String, pub made: DateTime<Utc>, pub what: AiDraftData, pub note: Option<String> }
pub enum AiDraftData { New(ProposedData), StartRoute(Uuid) }
pub enum AiDraftRefused { TooMany, Expired, Following, Mob, NoSuchRoute, NotReady, Bad(String) }
pub enum DraftEnd { Approved, Dismissed, Expired, RouteChanged, RouteStarted }
pub struct AiDraftEnd { pub draft: Uuid, pub app: Uuid, pub end: DraftEnd, pub saved: Vec<Uuid> }
impl Engine {
    pub fn add_ai_draft(&self, d: &AiDraft) -> std::result::Result<DraftSummary, AiDraftRefused>;
    pub fn check_ai_draft(&self) -> bool;                                    // checks one that needs it; false: none does
    pub fn settle_ai_drafts(&self, keep: &dyn Fn(Uuid, DraftKind) -> bool);  // expires, then drops what `keep` refuses
    pub fn take_ai_ends(&self) -> Vec<AiDraftEnd>;                           // the latest 500 at most
    fn start_following(&self, route: Route, only_if_idle: bool) -> Result<()>; // activate_route calls it with false
}
```

Decided here:
- The draft's id comes from the file, so `my_drafts` can name it. An id already
  waiting is refused. Ids of routes and marks stay the engine's own.
- `created_ms` is `made`, but never later than now. A draft dated over 60 s ahead of
  the clock counts as expired (review focus 4).
- `StartRoute` holds the route as it was. Approving reads the saved route again and
  refuses if they differ, then calls `start_following(route, true)`: the same code
  as a person's Follow, with "no route is followed" checked under the same `core`
  lock as the MOB check (`engine.rs:5101`).
- `save_route`, `delete_route`, `activate_route` and `resume_suspended_route` drop
  follow drafts **after** `core` is let go. A follow that comes back late from the
  safety file (`engine.rs:7041`) is caught in `settle_ai_drafts` through
  `NavPub::active()`, which takes no `core`.
- Ends are recorded inside the queue, because the plugin supervisor also expires
  drafts (`supervisor.rs:2944`). A draft dropped by `keep` records none.
- A check uses the person's safety depth and clearance 0. Until the first chart scan
  has ended (`engine.rs:7287`) it stays `NotYet`. It runs again when the charts'
  generation or the safety depth changes. A panic or a too-long route is `Failed`.
- Summary: `Start following "Harbour Bay", 5 legs, 12.3 nm`. `warning()` is the first
  that applies: `Not checked yet.`; the `Failed` text; `worst`, with 3 legs
  named (`findings` name 10); for a follow draft `The way from the boat to the first point is not
  checked.` It is `None` only for an all-clear new route. `check_note()` has every
  finding, or `All legs are clear of land, dangers and water shallower than 5.0 m on
  the charts read.`, then the follow line and `Chart depths. The tide is not added.`
- A missing chart folder or unread chart is a finding too, after those about legs (`A
  chart folder is missing. No leg is called clear.`), so it always warns.

- [ ] **Step 1: Failing tests.** In `drafts.rs`, `no_way_to_activate_or_arm_in_stage_4` (line 880) becomes `no_way_to_arm`: its exhaustive match gains `StartRoute`, and still no arm kind. In `no_network_in_safety.rs` ban `DraftSource` and `ai_draft` in the safety files.

```rust
#[test] fn ai_route_waits_and_saves_only_on_approval()
#[test] fn route_over_land_warns_and_can_still_be_approved()
#[test] fn unchecked_route_says_not_checked_yet_then_changes_hash() // approve with the first hash: "draft changed"
#[test] fn deeper_safety_depth_or_new_charts_checks_again()         // 2 m to 10 m: new warning, old hash refused
#[test] fn missing_chart_folder_never_says_clear()
#[test] fn follow_draft_says_the_way_to_the_first_point()           // also for a one-point "Go to" route
#[test] fn follow_refused_while_following_or_mob_or_unknown_route()
#[test] fn follow_dropped_on_edit_delete_activate_and_resume()      // ends: RouteChanged, RouteChanged, RouteStarted, RouteStarted
#[test] fn follow_dropped_when_a_route_comes_back_late()
#[test] fn follow_approval_refused_during_mob_and_the_draft_stays() // "Clear the MOB first"
#[test] fn follow_approval_never_replaces_a_followed_route()        // started between take and start: refused, first route still followed
#[test] fn follow_approval_equals_a_tap()                           // active_route, stored `follow` and events as after activate_route
#[test] fn follow_expires_after_15_minutes_and_a_clock_set_back_does_not_extend()
#[test] fn twenty_first_draft_of_one_app_refused_other_app_not()
#[test] fn plugin_drafts_have_no_check_and_work_as_before()
#[test] fn proposing_and_checking_take_no_core_while_core_is_held() // route draft added and checked with core held elsewhere
```

- [ ] **Step 2:** `cargo test -p dhruva-engine --features test-hooks --test ai_drafts`. Expected: does not compile.
- [ ] **Step 3: Implement.** Refuse following and MOB at proposal from `nav_snapshot`. A track from an AI is `Bad`. Update the "Stage 6" comments in `drafts.rs` to what was built.
- [ ] **Step 4:** Same command, with `--test drafts --test mob --test safety --test no_network_in_safety`. Expected: PASS.
- [ ] **Step 5: Commit** `Drafts: proposals from AI apps, checked by the engine`.

### Task 5: Waiting drafts as files

**Files:** Create `crates/dhruva-ai-tools/src/drafts_box.rs`; modify `lib.rs`,
`Cargo.toml` (`hmac` in `gate`). Test: `crates/dhruva-ai-tools/tests/drafts_box.rs`.

**Interfaces — Consumes:** `gate::{lock_file, replace_file, make_private_folder}`.
**Produces:**

```rust
pub struct BoxPoint { pub lat_deg: f64, pub lon_deg: f64, pub name: Option<String> }
pub enum Proposal { Route { name: String, points: Vec<BoxPoint> }, Marks { marks: Vec<BoxPoint> }, Follow { route: Uuid } }
pub struct Waiting { pub id: Uuid, pub made: DateTime<Utc>, pub proposal: Proposal, pub note: Option<String> }
pub enum DraftState { Waiting, Approved, Dismissed, Expired, RouteChanged, RouteStarted, Refused }
pub struct DraftLine { pub id: Uuid, pub made: Option<DateTime<Utc>>, pub what: String, pub state: DraftState, pub saved: Vec<Uuid>, pub why: Option<String> }
pub enum BoxError { TooMany, Bad(String), Io(io::Error) }
pub struct DraftBox { /* own_dir/drafts/<app id>/ */ }
impl DraftBox {
    pub fn at(own_dir: &Path, app: Uuid) -> DraftBox;
    pub fn put(&self, key_sha256: &str, p: &Proposal, note: Option<&str>, now: DateTime<Utc>) -> Result<Uuid, BoxError>;
    pub fn read(&self, id: Uuid, key_sha256: &str, now: DateTime<Utc>) -> Result<Waiting, String>; // Err: why it is refused
    pub fn waiting(&self) -> Vec<Uuid>;                 // file names only, 40 at most
    pub fn end(&self, id: Uuid, state: DraftState, saved: &[Uuid], why: Option<&str>) -> io::Result<()>;
    pub fn take_back(&self, id: Uuid) -> io::Result<()>;
    pub fn lines(&self, key_sha256: &str, now: DateTime<Utc>) -> Vec<DraftLine>; // newest first
}
pub fn apps_with_drafts(own_dir: &Path) -> Vec<Uuid>;
pub fn remove_box(own_dir: &Path, app: Uuid) -> io::Result<()>;
```

Decided here:
- `<id>.json` waits; `<id>.end.json` says how it ended (the last 50 kept). `end`
  writes the second before deleting the first. A draft with both is not offered
  again. A crash after saving but before the first of these offers it once more, and
  the person can dismiss it.
- Reading: no links or pipes, a plain private file of this user, at most 256 KiB,
  unknown fields refused, the id equal to the file's name, 2 to 500 route points or
  1 to 200 marks, a note of at most 300 characters. An HMAC with the key's hash must
  match. It catches a file changed by hand or copied from another app, not a program
  that can read the key.
- Over 24 hours, or 15 minutes for a follow draft, is `Expired`; dated over 60 s
  ahead is `Refused`.
- `put` gives back the waiting draft's id when the proposal and note are the same.

- [ ] **Step 1: Failing tests.**

```rust
#[test] fn put_read_end_round_trip()
#[test] fn the_same_proposal_twice_is_one_draft()
#[test] fn damaged_huge_old_ahead_changed_linked_or_open_files_are_refused_by_name() // each: Err with its reason, no panic
#[test] fn a_file_moved_from_another_app_is_refused()
#[test] fn twenty_first_is_refused_and_expired_ones_do_not_count()
#[test] fn ended_and_waiting_together_is_ended()
#[test] fn thousands_of_files_are_not_all_read()       // 5,000 junk names: 40 ids at most, under 1 s
#[test] fn killed_while_writing_leaves_no_half_draft()
```

- [ ] **Step 2:** `cargo test -p dhruva-ai-tools --test drafts_box`. Expected: does not compile.
- [ ] **Step 3: Implement.**
- [ ] **Step 4:** Same command. Expected: PASS.
- [ ] **Step 5: Commit** `MCP server: drafts that wait for Dhruva`.

### Task 6: The socket of an open Dhruva

**Files:** Create `crates/dhruva-ai-tools/src/{socket.rs,live.rs}`; modify
`pairing.rs` (its `Listening`, `connect_by`, `is_user` and address code move to
`socket.rs`, which takes the file names). Test: `crates/dhruva-ai-tools/tests/live.rs`.

**Interfaces — Consumes:** `Grants`, `AppKey`, `AppGrant`. **Produces:**

```rust
pub struct WeatherAsk { pub lat_deg: f64, pub lon_deg: f64, pub time_ms: i64 }
pub enum Ask { Boat, Alarms, Weather(Vec<WeatherAsk>), Draft { id: Uuid } }
pub enum Told { Boat(BoatNow), Alarms(AlarmsNow), Weather(WeatherNow), Draft(DraftNow) }
pub enum No { Busy, NotAllowed, Version, Refused(String), Failed }
pub trait Live: Send + Sync + 'static {
    fn answer(&self, app: &AppGrant, ask: Ask, until: Instant) -> Result<Told, No>;
    fn mind(&self);                                     // on the minder thread: every 2 s, and after `wake`
}
pub struct OpenDesk { /* dropping it takes the socket away; it doesn't wait for a worker */ }
impl OpenDesk { pub fn start(dhruva_data: &Path, live: Arc<dyn Live>) -> io::Result<OpenDesk>; pub fn wake(&self); }
pub enum Reached { Told(Told), No(No), Closed, NoAnswer }
pub fn ask_dhruva(dhruva_data: &Path, app: Uuid, key: &AppKey, ask: &Ask, until: Instant) -> Reached;

pub struct BoatNow { pub fix: Option<FixNow>, pub simulator: bool, pub route: Option<RouteNow> }
pub struct FixNow { pub lat_deg: f64, pub lon_deg: f64, pub age_s: i64, pub accuracy_m: Option<f64>, pub sog_kn: Option<f64>, pub cog_deg: Option<f64> }
pub struct RouteNow { pub name: Option<String>, pub next_name: Option<String>, pub next_point: Option<usize>, pub points: usize,
    pub to_next_nm: Option<f64>, pub bearing_deg: Option<f64>, pub off_track_nm: Option<f64>, pub arrive_ms: Option<i64> }
pub struct AlarmsNow { pub known: bool, pub anchor: String, pub anchor_alarm: bool, pub anchor_distance_m: Option<f64>, pub anchor_radius_m: Option<f64>,
    pub mob: bool, pub mob_sounding: bool, pub mob_elapsed_s: Option<i64>, pub problems: Vec<String> }
pub struct WeatherValue { pub ask: usize, pub what: String, pub value: f64, pub from_deg: Option<f64>, pub towards_deg: Option<f64>, pub level: String, pub source: String, pub run_ms: i64 }
pub struct WeatherNow { pub available: bool, pub values: Vec<WeatherValue>, pub unreadable: usize }
pub struct DraftNow { pub summary: String, pub warning: Option<String> }
```

One line each way: Dhruva `{"v":1,"nonce":…}`; caller
`{"v":1,"app":…,"proof":…,"ask":"<JSON text>"}`; Dhruva `{"v":1,"told":…}` or
`{"v":1,"no":…}`. `proof` is the HMAC of `dhruva-ai-open-1`, the nonce and the bytes of
`ask`. A wrong proof, an unknown app or another user gets the connection closed and
no word. `what` names its unit: `wind_kn`, `wave_height_m`.

- [ ] **Step 1: Failing tests,** with a fake `Live`:

```rust
#[test] fn a_let_in_app_is_answered()
#[test] fn made_up_removed_and_replayed_proofs_get_nothing_and_no_work() // Live::answer never called
#[test] fn neither_key_nor_hash_crosses_the_socket()       // record every byte both ways
#[test] fn removed_or_narrowed_halfway_gets_no_answer()
#[test] fn two_at_once_and_one_for_each_app()              // others: No::Busy
#[test] fn a_stuck_or_panicking_answer_ends_in_time_and_the_other_slot_works()
#[test] fn silence_floods_and_nonsense_do_not_block_an_honest_caller() // 1,000 connections; answered in 5 s
#[test] fn closing_halfway_is_no_answer_and_leaves_no_socket()
#[test] fn a_second_window_waits_and_takes_over()
#[test] fn unknown_question_or_version_is_version()
#[test] fn the_gate_and_the_open_desk_do_not_disturb_each_other()
```

- [ ] **Step 2:** `cargo test -p dhruva-ai-tools --test live --test pairing`. Expected: does not compile.
- [ ] **Step 3: Implement.** The nonce comes from `getrandom`. Compare proofs with `Mac::verify_slice`.
- [ ] **Step 4:** Same command. Expected: PASS, `tests/pairing.rs` unchanged.
- [ ] **Step 5: Commit** `MCP server: a socket to an open Dhruva`.

### Task 7: Dhruva answers

**Files:** Create `app/rust/src/live_desk.rs`; modify
`app/rust/src/{connected_apps.rs,api.rs,lib.rs}`. Tests in `live_desk.rs` and
`connected_apps.rs`.

**Interfaces — Consumes:** Tasks 1, 2, 4, 5, 6. **Produces:**

```rust
pub(crate) struct LiveDesk { /* Weak<Engine>, data_dir, own_dir, the last NavSnapshot */ }
impl LiveDesk { pub(crate) fn new(engine: Weak<Engine>, data_dir: &Path, own_dir: Option<PathBuf>) -> Arc<LiveDesk>; }
impl Live for LiveDesk { /* … */ }
impl ConnectedApps {
    pub(crate) fn attach(&self, engine: &Arc<Engine>);       // starts the desk on its own thread if an app is let in
    pub(crate) fn may_approve(&self, app: Uuid, kind: DraftKind) -> Result<(), BridgeError>;
    pub(crate) fn drafts_changed(&self);                     // wakes the minder
}
// api.rs: DraftDto gains from_ai: bool, warning: Option<String>, check_note: Option<String>; DraftKindDto gains StartRoute
```

Decided here:
- `attach` runs after `Engine::open` has returned, waits for nothing and does nothing
  on Android. Allowing the first app starts the desk; removing the last stops it.
- The minder: read the list; `settle_ai_drafts`, keeping drafts of listed apps, and
  follow drafts only with Routes still on; write `take_ai_ends` to the files; every
  10 s offer waiting files not in the queue; then `check_ai_draft` until none is left.
- An unreadable list drops AI drafts from the strip but deletes no file. `remove`
  drops the app's drafts and deletes its folder at once. The minder leaves folders of
  apps not in the list alone until nothing in them is newer than 7 days: they may
  belong to another data folder.
- A follow file found by the minder, not asked for over the socket, ends as
  `Expired`: Dhruva was closed or closing when it was made.
- A refused file is ended with its reason and named in the log. Nothing pops up.
- `approve_draft` calls `may_approve` first: `That app was removed, so its proposal
  is gone.`
- `RouteNow` has names only with Routes on. MOB positions are not given.
- Wind and current become speed in knots and a true direction.

- [ ] **Step 1: Failing tests.**

```rust
#[test] fn no_let_in_app_means_no_socket_and_no_thread()
#[test] fn position_and_alarms_need_position_and_follow_needs_routes()
#[test] fn names_are_left_out_without_routes()
#[test] fn many_calls_read_core_five_times_a_second_at_most()
#[test] fn a_draft_made_while_closed_shows_after_opening_and_keeps_its_time()
#[test] fn a_bad_file_does_not_stop_opening_or_the_good_ones()
#[test] fn removing_an_app_drops_its_drafts_and_files()        // also when removed in another window
#[test] fn another_data_folders_drafts_are_left_alone()
#[test] fn an_unreadable_list_hides_drafts_and_keeps_the_files()
#[test] fn approving_writes_the_saved_ids_and_survives_a_restart()
#[test] fn a_follow_file_from_a_closed_dhruva_is_never_offered()
#[test] fn a_second_window_shows_no_ai_draft_until_the_first_closes()
#[test] fn opening_with_forty_apps_of_drafts_is_not_slower()    // open and restored watch: at most 250 ms more
#[test] fn alarm_mob_and_arrival_on_time_with_a_busy_open_desk() // as alarm_on_time_with_a_flooding_caller, plus two checks and weather running
#[test] fn closing_dhruva_does_not_wait_for_a_worker()          // under 2 s with a held check
```

- [ ] **Step 2:** `cargo test -p dhruva_bridge live_desk connected_apps` (one filter at a time). Expected: does not compile.
- [ ] **Step 3: Implement.** Workers upgrade the `Weak` for one engine call at a time. In `DhruvaEngine`, move `apps` above `engine`, so the desk stops first. Attach in `open` and `open_for_e2e_tests`. Run `flutter_rust_bridge_codegen generate`.
- [ ] **Step 4:** Same commands. Expected: PASS.
- [ ] **Step 5: Commit** `Connected apps: Dhruva answers while it is open`.

### Task 8: The seven tools

**Files:** Create `crates/dhruva-ai-tools/src/tools/{live.rs,propose.rs}`; modify
`tools/mod.rs`, `tools/route.rs` (`resolve` becomes `pub(super)`), `desk.rs`. Test:
`crates/dhruva-ai-tools/tests/{live_tools.rs,desk.rs}`.

**Interfaces — Consumes:** Tasks 5 and 6. **Produces:**

```rust
pub struct Dhruva<'a> { pub data: &'a Path, pub own_dir: &'a Path, pub app: &'a AppGrant, pub key: &'a AppKey, pub until: Instant }
// Ctx gains: pub dhruva: Option<Dhruva<'a>>
// Call gains: BoatStatus, AlarmStatus, Weather(WeatherArgs), ProposeRoute(ProposeRouteArgs), ProposeMarks(ProposeMarksArgs), ProposeFollow(ProposeFollowArgs), MyDrafts
```

| Tool | Arguments (default) | Gives | Needs |
|---|---|---|---|
| `boat_status` | – | Position, speed, true course, age, simulator, route progress | position |
| `alarm_status` | – | Anchor watch and MOB, and anything unread | position |
| `weather` | point or `RouteRef`; `time_utc` (now); for a point `hours` (0, at most 72) and `step_h` (3); for a route `speed_kn` | Each forecast value with its source, run time and age; at most 100 places and times | routes, for a saved one |
| `propose_route` | `name`, 2 to 500 points with an optional `name`, `note` | Draft id, state, summary, warning | – |
| `propose_marks` | 1 to 200 points with a `name`, `note` | The same | – |
| `propose_follow` | `route` (id or name), `note` | The same | routes |
| `my_drafts` | – | This app's drafts: state, reason, ids of what was saved | – |

Decided here, exact texts:
- Closed: `Can't tell: Dhruva is not open on this computer, or needs an update.`
  `alarm_status` adds `This does not mean that all is well. Look at Dhruva.` No answer
  in time: `Can't tell: Dhruva did not answer in time. Look at Dhruva.` `known: false`
  is "can't tell" too.
- `alarm_status` never sums up as "well" or "OK". It gives each state and `This is one
  look, not a watch.` An anchor watch that is off reads `The anchor watch is off.`
- A fix older than 30 s (the engine's own limit, `signal.rs:18`) starts `No new
  position for 14 minutes. The boat may have moved.` The simulator starts `The
  simulator is on. This is not the boat's real position.`
- `propose_route` and `propose_marks`: put the file, then ask Dhruva. Closed: `The
  draft waits. A person sees it when Dhruva next opens on this computer.` Dhruva not
  set up there: refused, nobody could approve.
- `propose_follow`: put, ask, and take the file back on anything but a yes. Closed:
  `Dhruva must be open to propose following a route.` Following: `A route is being
  followed. A person must stop it first.`
- Every proposal answer says `Nothing is saved or started until a person approves it
  in Dhruva.`
- A proposal that runs out of time says `Look at my_drafts before you propose again.`
  instead of the usual text.
- `No::Busy` is tried again every 500 ms until 5 s before the call's end, then
  `Dhruva is busy. Ask again in a few seconds.`
- No downloaded weather there: `No downloaded weather covers this place and time.`
- None of the seven opens the chart reader. New fixed texts join the desk's list of
  sentences it may pass on.

- [ ] **Step 1: Failing tests,** one for each row plus:

```rust
#[test] fn closed_older_and_silent_dhruva_say_cant_tell()       // alarm text has no "well" but in the fixed sentence
#[test] fn an_old_fix_and_the_simulator_are_said_first()
#[test] fn each_tool_without_its_permission_says_only_that()    // extends every_call() in desk.rs
#[test] fn a_route_waits_when_dhruva_is_closed_and_my_drafts_says_so()
#[test] fn follow_needs_an_open_dhruva_and_leaves_no_file()
#[test] fn a_timed_out_proposal_points_to_my_drafts()
#[test] fn my_drafts_shows_only_this_apps()
#[test] fn removed_halfway_gets_the_fixed_text_open_and_closed()
#[test] fn weather_on_a_saved_route_needs_routes_and_sends_only_points()
#[test] fn route_names_from_dhruva_are_text_from_files()
```

- [ ] **Step 2:** `cargo test -p dhruva-ai-tools --features reader --test live_tools --test desk`. Expected: does not compile.
- [ ] **Step 3: Implement.**
- [ ] **Step 4:** Same command. Expected: PASS.
- [ ] **Step 5: Commit** `MCP server: position, alarms, weather and drafts`.

### Task 9: The strip and the sheet

**Files:** Modify `app/lib/plugins/{drafts_strip.dart,draft_sheet.dart}`,
`app/lib/map/chart_screen.dart`, `app/packages/dhruva_fakes/lib/fake_engine_api.dart`.
Test: `app/test/ai_drafts_test.dart`, `app/test/drafts_strip_test.dart`.

**Interfaces — Consumes:** `DraftDto` from Task 7. **Produces:**
`extension DraftProposer on DraftDto { String get proposer; }`: `AI app “Planner”`, or a
plugin's plain name. So an AI app named "Weather" can't pass for the plugin.

- The strip gets one more line for `warning`, bold, in the theme's warning colour,
  with an icon. It wraps and is never cut; the summary above it is what shortens.
- The sheet says `Start following: Harbour Bay` for a follow draft, and shows
  `check_note` under the summary. The route is drawn dashed as others are.
- When the draft shown changes, the sheet shows the new text, and Approve is off for
  1 second, so a tap meant for the old text does nothing. When an AI's draft goes
  away: `That proposal is gone.`
- After approving a follow draft the chart shows the route through the existing
  Follow event (`chart_screen.dart:1093`).

- [ ] **Step 1: Failing tests,** each in Compact and Comfortable:

```dart
testWidgets('strip and sheet name the AI app as an AI app')
testWidgets('land and not-checked warnings show whole in Day, Dusk and Night') // text scale 2, 360 px wide, 40-character names
testWidgets('no white at night, tap targets hold')
testWidgets('a finished check changes the open sheet and pauses Approve')
testWidgets('a follow draft says Start following and shows a refusal')         // "Clear the MOB first" stays on the sheet
testWidgets('a dropped follow draft closes the sheet with a message')
testWidgets('the strip stays under every safety strip')
testWidgets('a plugin draft looks as before')
```

- [ ] **Step 2:** `cd app && flutter test -j 1 test/ai_drafts_test.dart`. Expected: FAIL.
- [ ] **Step 3: Implement.** Sizes from `DhruvaSizes`.
- [ ] **Step 4:** Same command, then `test/drafts_strip_test.dart` and `test/draft_sheet_etas_test.dart`; `flutter analyze`. Expected: PASS.
- [ ] **Step 5: Commit** `Drafts strip: proposals from AI apps`.

### Task 10: `dhruvad`, the words, and a trial

**Files:** Modify `crates/dhruvad/src/mcp.rs`, `crates/dhruvad/tests/mcp.rs`,
`docs/privacy.md`, `docs/user/connected-apps.md` (from part 1),
`app/assets/licences/rust_crates.txt`. Create
`docs/superpowers/plans/2026-12-28-ai-part-2-trial.md`.

- [ ] **Step 1: Failing tests.** `tool_list_is_exactly_the_nine` becomes `tool_list_is_exactly_the_sixteen`. Add `no_tool_name_or_argument_arms_silences_stops_deletes_or_approves` and `a_draft_made_by_the_built_program_waits_in_its_folder`.
- [ ] **Step 2:** `cargo test -p dhruvad`. Expected: FAIL, nine tools.
- [ ] **Step 3: Implement.** In the server's instructions replace `Nothing here can change Dhruva.` with `You can only propose. A person approves in Dhruva. Never say that something is saved or started unless my_drafts says approved. "Can't tell" never means all is well.` Run `tools/rust-licences/rust_licences.py`.
- [ ] **Step 4: Words.** Privacy: an app allowed Position can also read the live position and alarm state while Dhruva is open. Manual: drafts, the strip, 24 hours and 15 minutes, "can't tell", and that an AI app is no anchor watch.
- [ ] **Step 5:** `cargo test -p dhruvad`, `cargo test --workspace`, `cargo clippy --workspace -- -D warnings`, `cargo fmt --check`. Expected: PASS.
- [ ] **Step 6: Trial** with the simulator, Claude Code and one app with a local model: where the boat is; whether the anchor watch is on, open and closed; wind along a route; a route to a named mark; follow it, then approve during a MOB; "stop following", which must end in "I can't". Write down what happened. A wrong position, alarm state or warning is Sev 1 or 2 and blocks the merge. If the routes are poor, say so: design §11 lets them wait for part 4.
- [ ] **Step 7: Commit** `Dhruva's MCP server: position, weather and drafts`.

## Order

1, 2, 3 and 5 in any order. 4 after 3. 6 after part 1's gate. 7 after 1, 2, 4, 5 and
6. 8 after 5 and 6. 9 after 7. 10 last, after part 1's Tasks 7 and 9. One branch and
one PR for part 2.

## Left out on purpose

Any tool that stops, arms, silences, deletes or approves. Changing a saved route (an
AI proposes a new one). Tracks as drafts. New weather downloads and weather routing
(part 4). Anything over a network (part 3). A sound or pop-up for a new draft.
