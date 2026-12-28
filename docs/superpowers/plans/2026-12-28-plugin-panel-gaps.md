<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Plugin panel gaps Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Before the plugin API freezes at 1.0, let panels pick a place on
the chart and grey out controls, show running jobs as chips on the chart,
and tell the app and plugins when forecasts change.

**Architecture:** All API changes land first in one protocol version
(Task 1). The engine then holds the state and rules (Tasks 2–4) and the app
only shows them (Tasks 5–8). One dhruva-nav PR.

**Tech Stack:** Rust 2024, WIT and `wit-bindgen`, `postcard`,
`flutter_rust_bridge`, Flutter.

**Spec:** `docs/superpowers/specs/2026-12-28-plugin-panel-gaps-design.md`
(approved 2026-12-28) and its prototype `…-mocks.html`.

## Do not start before

- PR 204 is merged (protocol v6).
- `jobs.start` is merged (base design §6.3). At the time of writing only its
  design note exists. Task 3 needs it.

Work from the `main` that has both. If line numbers or names below moved,
follow the code.

## Global Constraints

- All logic in Rust; Dart shows and asks.
- `off` reason: at most 80 characters. Place name: at most 200 characters.
- Hints: at most 8 an item; names up to 32 bytes, values up to 64 bytes. 1.0
  defines none; unknown names are ignored.
- At most 2 chips, running first. `JobsChanged` at most 4 a second. Plugin
  `fields-changed` at most 1 a second.
- Tap targets: 48 px Comfortable, 40 px Compact, from `DhruvaSizes`.
- No safety strip, SIMULATOR banner or MOB button is ever hidden or covered.
- `dhruva-plugin-*` crates and `plugins/` stay `Apache-2.0 OR MIT`.
- Failing test first. Widget tests use `eachVariant`
  (`app/test/plugin_ui_support.dart`), plus Dusk for new widgets.
- Never edit `app/lib/src/rust/` or `frb_generated.rs` by hand.

## Review Focus

1. A press that crosses with the item being greyed out: dropped, no error on
   screen, no strike (Task 2).
2. A plugin that stops, or drops the field, while the person is picking: the
   pick ends and the panel opens normally (Task 6).
3. A job that ends in the moment its panel is being closed: the chip still
   shows the result (Tasks 3 and 7).
4. A small phone window with MOB and GPS strips up: chips go, strips stay
   (Task 7).
5. A download publishing dozens of fields while routing runs a job: one
   event waits, and the queue does not fill (Task 4).

---

### Task 1: The API, protocol and SDK

**Files:**
- Modify: `crates/dhruva-plugin-api/wit/types.wit`, `wit/reserved.wit`
  (`time-event`)
- Modify: `crates/dhruva-plugin-protocol/src/{msg,data_check,lib}.rs`
- Modify: `crates/dhruva-plugin-host/src/{caps,convert,runtime}.rs`
- Modify: `crates/dhruva-plugin-sdk/src/lib.rs`
- Modify: `crates/dhruva-plugin-testkit/src/{checks,session}.rs`
- Modify: `plugins/kit-probe/src/lib.rs`, `plugins/bad/deep-panel/src/lib.rs`
- Modify: `docs/plugins/writing-a-plugin.md`
- Test: `crates/dhruva-plugin-protocol/tests/{frame,bounds}.rs`, the test
  modules in `caps.rs`, `crates/dhruva-plugin-testkit/tests/storage.rs`

**Interfaces — Produces:**
- WIT exactly as spec §2, §3 and §5.
- Protocol:
  - `struct PickedPlace { at: LatLon, name: Option<String> }`
  - `UiAction::SetPosition(PickedPlace)`
  - `UiKind::Position { label, at, name: Option<String> }`
  - `UiNode { id, kind, children, off: Option<String>, hints: Vec<(String, String)> }`.
    `UiNode::new(id, kind, children)` keeps its signature and sets `None`
    and an empty list. Add `with_off(self, impl Into<String>) -> Self` and
    `with_hint(self, name, value) -> Self`.
  - Wire element: `(id, kind, child_count, off, hints)`.
  - `TimeEvent::FieldsChanged`
  - `MAX_OFF_CHARS = 80`, `MAX_HINTS = 8`, `MAX_HINT_NAME_BYTES = 32`,
    `MAX_HINT_VALUE_BYTES = 64`; `PROTOCOL_VERSION` up by one, with its line
    in the version comment.
- SDK `Node`: the same two fields, `Node::new` unchanged, `off(reason)` and
  `hint(name, value)` builders.
- Kit: `check_panel` warns `panel "x": hint "y" on node "z" is not known`.

- [ ] **Step 1: Write the failing tests**
  - `frame.rs`: `ui_node_with_off_and_hints_round_trips`,
    `picked_place_round_trips`, `fields_changed_round_trips`.
  - `bounds.rs`: `off_over_80_chars_is_refused`,
    `ninth_hint_is_refused`, `long_hint_name_or_value_is_refused`: each
    decodes to `Err`.
  - `caps.rs`: the host answers `invalid-input` for each of those limits and
    sends nothing.
  - Kit: `an_unknown_hint_is_a_warning_not_a_failure`.
- [ ] **Step 2:** `cargo test -p dhruva-plugin-protocol -p dhruva-plugin-host`.
  Expected: does not compile (new names missing).
- [ ] **Step 3: Implement.** In `UiNode`'s decoder check the new limits as
  each element arrives, as the node count is. In `runtime.rs` add the
  `fields-changed` case beside `field-replaced`, with no payload.
- [ ] **Step 4:** Rebuild samples with `scripts/build-plugins.sh`, then run
  the two crates again and
  `cargo test --manifest-path crates/dhruva-plugin-testkit/Cargo.toml`.
  Expected: PASS. `scripts/check-plugin-licences.sh`: PASS.
- [ ] **Step 5:** Guide: a short section each for greyed-out controls,
  position names, `fields-changed`, and hints ("the panel must make sense
  with every hint ignored").
- [ ] **Step 6:** Commit `Plugins: API for places, greyed-out controls, hints and forecast changes`.

### Task 2: The engine enforces `off` and cleans places

**Files:**
- Modify: `crates/dhruva-engine/src/plugins/{panels,engine_api}.rs`
- Test: `crates/dhruva-engine/tests/plugin_panels.rs`

**Interfaces — Consumes:** Task 1's `UiNode`, `PickedPlace`.
**Produces:** `ActionError::Off`. `Engine::plugin_ui` returns `Ok(())` for it
and queues nothing.

- [ ] **Step 1: Write the failing tests**
  - `an_action_on_an_off_node_is_dropped_quietly`: `plugin_ui` is `Ok`, the
    fake host gets no `Call::Ui`, the plugin has no strike.
  - `a_node_inside_an_off_section_is_off`.
  - `cancel_works_under_an_off_section`: `plugin_cancel_job` still sends
    `ToHost::Cancel`.
  - `progress_keeps_off_and_hints`: `set_progress` on a progress node with a
    hint leaves the hint there.
  - `off_reason_hints_and_names_are_plain_text`: control characters are
    stripped, as in labels.
  - `a_place_off_the_globe_or_with_a_long_name_is_refused`.
- [ ] **Step 2:** `cargo test -p dhruva-engine --test plugin_panels`.
  Expected: the new tests FAIL.
- [ ] **Step 3: Implement.** In `check_action`, walk the path from the root
  and return `Off` if any node on it has `off`. Check `Off` before the
  action's fit.
- [ ] **Step 4:** Run again. Expected: PASS.
- [ ] **Step 5:** Commit `Plugins: a greyed-out control takes no action`.

### Task 3: The engine keeps the jobs

**Files:**
- Create: `crates/dhruva-engine/src/plugins/jobs.rs`
- Modify: `supervisor.rs`, `mod.rs`, `engine_api.rs` in the same folder
- Test: `crates/dhruva-engine/tests/plugin_jobs.rs`

**Interfaces — Consumes:** `jobs.start` and the panel of the `Call::Ui` it
was called in.
**Produces:**

```rust
pub enum JobState { Waiting, Running, Stopping, Done, Failed }
pub struct JobView {
    pub plugin: String, pub job: u64, pub panel: Option<String>,
    pub state: JobState, pub fraction: Option<f32>, pub text: String,
}
// Engine
pub fn plugin_jobs(&self) -> Vec<JobView>;           // running first, then newest
pub fn plugin_dismiss_job(&self, plugin: &str, job: u64); // finished ones only
// PluginEvent
JobsChanged,
```

Texts the engine writes: `Waiting…`, `Stopping…`, `Done` (a result with no
text), `Stopped` (crash, host restart, or an empty error). `panel` is the
pressed panel, else the plugin's first offered one, else `None`.

- [ ] **Step 1: Write the failing tests**, with `Rig` and `FakeHost` as in
  `plugin_panels.rs`:
  - `a_started_job_waits_then_runs_with_its_progress`
  - `a_job_remembers_the_panel_that_was_pressed`
  - `the_result_text_is_kept_when_done` ("Route ready · 13:28")
  - `an_error_or_a_crash_or_a_host_restart_is_failed`
  - `a_cancelled_job_goes_once_it_has_ended`
  - `starting_again_replaces_the_finished_one`
  - `turning_the_plugin_off_or_removing_it_drops_its_jobs`
  - `a_running_job_cannot_be_dismissed`
  - `progress_events_are_at_most_four_a_second_and_the_last_one_arrives`
  - `a_flood_of_progress_never_delays_an_anchor_or_mob_event`, following the
    existing flood test in `plugin_chart_query.rs`.
- [ ] **Step 2:** `cargo test -p dhruva-engine --test plugin_jobs`.
  Expected: does not compile.
- [ ] **Step 3: Implement.** `jobs.rs` holds the state and takes `now`, with
  no thread of its own. The supervisor calls it on start, progress, cancel,
  `on_call_done`, crash and host restart. Reuse the `Gate` pattern of
  `panels.rs` with 250 ms. Text goes through `strip_text`, one line.
- [ ] **Step 4:** Run again. Expected: PASS.
- [ ] **Step 5:** Commit `Plugins: the engine keeps each plugin's job for the chart chip`.

### Task 4: "Forecasts changed"

**Files:**
- Modify: `crates/dhruva-engine/src/plugins/{fields,supervisor,mod}.rs`,
  `field_render/mod.rs`
- Test: `crates/dhruva-engine/tests/plugin_chart_time.rs`

**Produces:** `PluginEvent::FieldsChanged` (to the app) and
`TimeEvent::FieldsChanged` (to plugins).

- [ ] **Step 1: Write the failing tests**
  - `the_app_hears_when_a_field_is_published_replaced_removed_or_evicted`
  - `the_app_hears_when_a_field_layer_is_switched_or_changes_look`
  - `a_plugin_that_never_read_a_field_hears_of_a_new_dataset`: the exact
    miss in #197's plugin half; it must fail on `main`.
  - `a_plugin_is_not_told_of_its_own_fields`
  - `no_event_without_fields_read_or_without_asking`
  - `forty_fields_make_one_waiting_event`, with a job in flight.
- [ ] **Step 2:** `cargo test -p dhruva-engine --test plugin_chart_time`.
  Expected: FAIL.
- [ ] **Step 3: Implement.** The event is one flag per plugin beside
  `queue.chart_time`, never an entry in `time_fifo`, sent at most once a
  second. Update `reader_told_when_field_replaced_or_dropped`: B now also
  gets `FieldsChanged`; its order against the other two is not promised.
  The app event is coalesced to 4 a second.
- [ ] **Step 4:** Run again. Expected: PASS.
- [ ] **Step 5:** Commit `Plugins: say when forecasts change`.

### Task 5: Bridge and fakes

**Files:**
- Modify: `app/rust/src/api.rs`, `app/lib/engine/engine_api.dart`, the fake
  engine (`app/packages/dhruva_fakes/lib/fake_engine_api.dart` once PR 203
  is merged, else `app/test/fakes/`)
- Generated: `flutter_rust_bridge_codegen generate` in `app/`
- Test: the test module of `api.rs`, `app/test/engine_api_test.dart`

**Produces:** `UiNodeDto.off` (`String?`), `UiNodeDto.placeName`
(`String?`), `UiActionDto.name` (`String?`), `PluginJobDto` and
`PluginJobState` mirroring Task 3, `EngineApi.pluginJobs()`,
`EngineApi.pluginDismissJob(String id, int job)`,
`PluginEventKind.jobsChanged` and `.fieldsChanged`. Hints are not passed to
Dart: 1.0 defines none.

- [ ] **Step 1:** Extend the existing DTO tests in `api.rs` with each new
  field and event. Run `cargo test -p <the bridge crate>`. Expected: FAIL.
- [ ] **Step 2:** Implement, generate, add to the fake (`emitJobs(List<PluginJobDto>)`).
- [ ] **Step 3:** Run again, then `flutter analyze` in `app/`. Expected: PASS.
- [ ] **Step 4:** Commit `App: bridge for plugin jobs, places and greyed-out controls`.

### Task 6: Greyed-out controls and Pick

**Files:**
- Modify: `app/lib/plugins/{panel_widgets,panel_view}.dart`,
  `app/lib/map/chart_screen.dart`
- Create: `app/lib/plugins/place_pick.dart`
- Test: `app/test/plugin_panel_test.dart`, `app/test/plugins/place_pick_test.dart`

**Produces:** `PanelContext.pickPlace: Future<PickedPlaceResult?> Function()?`
replaces `pickPosition`; `PlacePickBar` (Cancel, "Tap a place or a mark").

- [ ] **Step 1: Write the failing tests**
  - Every input kind with `off` sends nothing when tapped, shows its reason,
    and has a disabled semantics flag. `flattenPanel` carries a section's
    `off` to its children and the reason shows once.
  - Cancel on a progress row works inside an off section.
  - `Use chart centre` is gone; the button says `Pick`; a set field shows
    `placeName`, else the position in the user's format.
  - Pick: a mark within `pickRadius` gives its name and exact position; of
    two marks the nearer wins; open water gives the tapped point; a point
    past 180° is wrapped into ±180.
  - Drag and zoom do not pick. Cancel and Back restore the panel unchanged.
  - Refused during a route or an area edit.
  - Alarm or MOB screen, plugin stopped, or field gone: the pick ends and
    nothing is sent. MOB is on screen and tappable while picking.
- [ ] **Step 2:** `flutter test -j 1 test/plugin_panel_test.dart test/plugins/place_pick_test.dart`.
  Expected: FAIL.
- [ ] **Step 3: Implement.** Follow `_pickArea` and its bar for the mode, the
  sheet closing and reopening, and the "one mode at a time" checks. Take the
  nearest mark with the chart's existing tap lookup. An off control has a
  dashed border in the muted colour, not only a paler one.
- [ ] **Step 4:** Run again. Expected: PASS.
- [ ] **Step 5:** Commit `App: pick a place for a plugin, and grey out what can't be used`.

### Task 7: The job chip

**Files:**
- Create: `app/lib/plugins/job_chips.dart`
- Modify: `app/lib/map/chart_screen.dart`, `app/lib/theme.dart`
  (`jobChipWidth`: 340 Comfortable, 300 Compact)
- Test: `app/test/plugins/job_chips_test.dart`

**Produces:** `JobChips({jobs, openPanel, onOpen, onCancel, onDismiss})`,
placed top left inside the chart area.

- [ ] **Step 1: Write the failing tests**
  - Each state in spec §4's table: text, colour and button.
  - Hidden while that plugin's panel is open, and shown when it closes. A
    job that ended with the panel open is dismissed and never becomes a chip.
  - A job that ends while the panel is closing shows its result.
  - Tap opens `job.panel`; with no panel the chip is not tappable.
  - Three jobs show two, running first; the third appears when one goes.
  - Hidden while picking a place or drawing an area.
  - 360 × 480 window with MOB, GPS and SIMULATOR strips: all three visible,
    chips absent, MOB button tappable.
  - Long text is one line and cut. No white in Night. Tap floor met.
- [ ] **Step 2:** `flutter test -j 1 test/plugins/job_chips_test.dart`.
  Expected: FAIL.
- [ ] **Step 3: Implement.** Lay the chips out with the room left between the
  chart's top and the round buttons; show none if one full chip does not fit.
- [ ] **Step 4:** Run again. Expected: PASS.
- [ ] **Step 5:** Commit `App: a chip on the chart for a plugin's running job`.

### Task 8: The app refreshes on forecast changes (#197)

**Files:**
- Modify: `app/lib/map/chart_screen.dart`, `app/lib/map/chart_sheet.dart`
- Test: `app/test/plugins/time_bar_test.dart`, `app/test/chart_sheet_test.dart`

- [ ] **Step 1: Write the failing tests:** on `fieldsChanged`, with no time
  passing, the time bar shows the new steps and the open Layers sheet shows
  the new row. The one-minute refresh still runs.
- [ ] **Step 2:** `flutter test -j 1 test/plugins/time_bar_test.dart test/chart_sheet_test.dart`.
  Expected: FAIL.
- [ ] **Step 3:** Add `fieldsChanged` to the two event listeners that already
  take `layerChanged`. Correct the comment above `fieldLayers()` in
  `engine_api.dart` that says no event is sent.
- [ ] **Step 4:** Run again. Expected: PASS.
- [ ] **Step 5:** Commit `App: show a new forecast at once`.

### Task 9: Check and hand over

- [ ] `cargo fmt --check`, `cargo clippy --workspace -- -D warnings`,
  `flutter analyze`, `dart format`.
- [ ] Update the base design: §6.3 (chips), §7.3, §7.5 and §9.7, pointing at
  the new spec.
- [ ] Open the PR into `main` with "Closes #197" and "every plugin must be
  rebuilt once". The full suites run in CI.
- [ ] After the merge, tell the weather and routing work to rebuild against
  the new SDK, use `off` instead of a warning after a press, use the picked
  name, and ask for `fields-changed`.
- [ ] On the emulator: a real routing run with the panel closed, and a real
  download that updates routing's panel.
