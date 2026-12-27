# GPS Rate and Smoothing Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Calm speed and course on screen (#151), read Android's plain GPS at a rate the engine picks, and keep GPS running with the screen off while a track records or a route is followed (#152).

**Architecture:** A new engine module `motion.rs` smooths SOG and COG for display only; raw fixes still feed the anchor watch, MOB marks, route following and the track. A second engine part picks the GPS interval (1 s on screen or in a MOB, 5 s otherwise) and says when the GPS must keep running; the app only applies it. On Android a small Kotlin source reads `LocationManager.GPS_PROVIDER` at that interval, and the existing location foreground service also runs while a track records or a route is followed.

**Tech Stack:** Rust (`dhruva-engine`, `app/rust` flutter_rust_bridge), Kotlin (`LocationManager`, EventChannel), Flutter (`geolocator` stays for permission and Linux, `flutter_foreground_task`).

**Spec:** `docs/superpowers/specs/2026-12-26-smooth-sog-cog-design.md` and `docs/superpowers/specs/2026-12-26-gps-rate-design.md` (both approved 2026-12-26). Release 0 scope only. Later, not here: the modes (#153), the near-waypoint rule (#154), Passage slower than 20 s with MOB dead reckoning (#155), "1 s on outside power" (#156), speed and course from positions (#157).

## Global Constraints

- All logic in Rust; Dart and Kotlin only apply what the engine says (CLAUDE.md).
- Units in names: `_kn`, `_deg` (true, 0–360), `_m`, `_s`, `_ms`.
- Every new source file starts with `// SPDX-License-Identifier: GPL-3.0-or-later`.
- Never edit `app/lib/src/rust/` or `frb_generated.rs` by hand; run `flutter_rust_bridge_codegen generate` in `app/`.
- No hard-coded sizes in Dart: `DhruvaSizes.of(context)`. Widget tests in Compact and Comfortable, size tests also as Linux.
- Night mode: no white.
- Rust: `cargo fmt --check`, `cargo clippy --workspace -- -D warnings`, `cargo test -p dhruva-engine` while working; Flutter: `flutter analyze`, `dart format`, `flutter test -j 1 <file>` per changed test file. Full suites run once, in CI on the PR.
- Builds and scratch copies go to `~/.cache/dhruva-scratch/`, never `/tmp`. No local `flutter build apk` unless a task needs it (CI builds it).
- No network at runtime. The GPS source works offline.
- Plain short English in UI text.
- Spec values: tau 4 s; catch-up tau 1 s after 3 fixes in a row more than 30° off, back to 4 s within 10°; COG hidden below 0.5 kn smoothed SOG, shown again above 0.8 kn; start fresh after a gap over 10 s; course without speed weighs 1 kn; interval 1000 ms on screen or MOB, 5000 ms otherwise; MOB and GPS-lost limits stay 30 s.

## Review Focus

1. A fix that has speed but no bearing at 3 kn: the shown course keeps its last value, never jumps to 0° or north. Test in Task 1.
2. The phone clock or GPS time steps back (fix time older than the last): the smoother starts fresh and never panics or shows NaN. Test in Task 1.
3. The interval changes while the GPS stream has just failed and is waiting to retry: one stream only after the retry, no doubled fixes. Test in Task 5.
4. The GPS-only service (track, no alarm) when the app is swiped away or killed: no "MOB watch" or "anchor watch" warning, and no service left claiming to record. Tests in Task 6.
5. The app is reopened after Android killed it while recording: the recording state comes back from the store and the engine asks for the service again on the first request. Test in Task 3.

---

### Task 1: Motion smoother

**Files:**
- Create: `crates/dhruva-engine/src/motion.rs`
- Modify: `crates/dhruva-engine/src/lib.rs` (add `pub mod motion;`)

**Interfaces:**
- Produces:
  ```rust
  #[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
  pub struct Motion {
      pub sog_kn: Option<f64>,      // smoothed speed
      pub cog_deg: Option<f64>,     // smoothed course, None below the speed gate
      pub last_cog_deg: Option<f64>,// last course shown (for the boat icon), kept while cog_deg is None
  }
  pub struct MotionSmoother { /* private */ }
  impl MotionSmoother {
      pub fn new() -> Self;
      pub fn update(&mut self, fix: &PositionFix) -> Motion;
      pub fn reset(&mut self);
      pub fn current(&self) -> Motion;
  }
  pub const TAU_S: f64 = 4.0;
  pub const FAST_TAU_S: f64 = 1.0;
  pub const TURN_OFF_DEG: f64 = 30.0;
  pub const TURN_FIXES: u32 = 3;
  pub const TURN_BACK_DEG: f64 = 10.0;
  pub const COG_HIDE_BELOW_KN: f64 = 0.5;
  pub const COG_SHOW_ABOVE_KN: f64 = 0.8;
  pub const GAP_S: f64 = 10.0;
  ```

Behaviour (the algorithm the tests pin):
- `dt` comes from `fix.time` minus the previous fix's time. `dt > GAP_S` or `dt < 0` → start fresh from this fix. `dt == 0` (duplicate) → ignore the fix, return `current()`. (This refines the spec's "dt zero or negative": a duplicate is not a new run.)
- `k = 1 - exp(-dt / tau)`, `tau = FAST_TAU_S` while turning, else `TAU_S`.
- SOG: `sog += k * (raw - sog)`. Missing or non-finite or negative raw SOG → SOG not updated.
- COG: velocity vector, `w = raw_sog` if known, else 1.0; `vx += k * (w * sin(cog) - vx)`, `vy` with cos. Shown course `atan2(vx, vy)` in 0–360. Missing, non-finite or out-of-range raw COG → vector not updated.
- Turning: count fixes in a row whose raw COG is more than `TURN_OFF_DEG` from the shown course; at `TURN_FIXES` set turning; clear it once within `TURN_BACK_DEG`.
- Gate on smoothed SOG with hysteresis: hidden below 0.5, shown above 0.8, else keep the last state. First fix: shown if SOG ≥ 0.8. Unknown SOG: shown. `last_cog_deg` = the last `Some` course shown.
- A fresh start sets SOG, the vector and the shown course straight from the fix.

- [ ] **Step 1: Write the failing tests** in `motion.rs` `#[cfg(test)]`, with noise from a small seeded LCG in the test module (the crate has no `rand`; don't add one), fixes at 1 Hz unless said:
  - `noisy_steady_course_is_calm`: 6 kn on 090°, COG noise uniform ±20°, SOG noise ±0.5 kn, 300 fixes. After fix 10: every shown COG within 10° of 90; mean fix-to-fix change of shown COG < one third of the raw one; every shown SOG within 0.3 of 6.
  - `wrap_359_1_stays_north`: raw 358, 2, 359, 1 repeated at 5 kn → shown COG within 3° of 0 (circular distance), never within 90° of 180.
  - `stop_blanks_course_with_hysteresis`: 5 kn on 045 for 20 s, SOG falls to 0 over 10 s, then 120 fixes at 0–0.2 kn with random COG → `cog_deg` is `None` from the first fix with smoothed SOG < 0.5 and stays `None`; `last_cog_deg` stays within 5° of 45; final SOG < 0.25. Then speeding up: `cog_deg` stays `None` until smoothed SOG > 0.8.
  - `tack_catches_up`: 6 kn on 045, turn to 315 at 9°/s (10 fixes), ±10° noise → shown COG within 10° of 315 no later than 5 fixes after the turn ends.
  - `noise_never_triggers_catch_up`: the noisy steady course above → turning is never set (expose `fn turning(&self) -> bool` as `pub(crate)` for the test).
  - `same_lag_at_1hz_and_5hz`: the same steady turn of 3°/s fed at 1 Hz and at 5 Hz → shown COG at each whole second within 2° between the two.
  - `gap_starts_fresh`: steady 090, then a fix 15 s later at 180 → shown COG is 180.
  - `clock_step_back_starts_fresh` (Review Focus 2): a fix with time 5 s before the last → shown values equal that fix's, all finite.
  - `duplicate_time_is_ignored`: the same fix twice → second call returns the first result.
  - `speed_without_bearing_keeps_course` (Review Focus 1): steady 090 at 3 kn, then 5 fixes with `cog_deg: None`, `sog_kn: Some(3.0)` → `cog_deg` stays within 1° of 90.
  - `bad_input_never_feeds`: NaN, infinite, negative SOG, COG 400 → no panic, `current()` unchanged and finite.
  - `simulator_values_pass_through`: 20 fixes of exactly 6 kn / 123° → shown 6 and 123 (within 1e-9 after the first).

- [ ] **Step 2: Run them, expect FAIL** (`motion` module does not exist).
  Run: `cargo test -p dhruva-engine motion::`

- [ ] **Step 3: Implement `MotionSmoother` in `crates/dhruva-engine/src/motion.rs`** as described above. Doc comment at the top says it is for display only and links #151.

- [ ] **Step 4: Run them, expect PASS.** Also `cargo clippy -p dhruva-engine -- -D warnings`.

- [ ] **Step 5: Commit** `Speed and course: smoother for display (#151)`.

### Task 2: Engine shows smoothed motion; ETA and MOB guidance use it

**Files:**
- Modify: `crates/dhruva-engine/src/engine.rs`, `crates/dhruva-engine/src/follow.rs`
- Test: `crates/dhruva-engine/tests/engine.rs`, `follow.rs` unit tests

**Interfaces:**
- Consumes: `MotionSmoother`, `Motion` (Task 1).
- Produces:
  - `EngineEvent::Fix { fix: PositionFix, var: Option<Variation>, shown: Motion }` (`fix` stays the raw fix).
  - `Engine::last_motion(&self) -> Motion`.
  - `RouteFollower::update(&mut self, fix: &PositionFix, eta_sog_kn: Option<f64>) -> FollowStatus` (ETA uses `eta_sog_kn`, same `> 0.1` rule; nothing else changes).

Wiring:
- `Core` gains `motion: MotionSmoother`. In `handle_fix`, after `core.rebase(now)`, if `core.sim.is_some() == simulated` (the fix will be displayed) call `core.motion.update(&fix)`, before the anchor and MOB paths, so `mob_view` sees it.
- `set_simulator` calls `core.motion.reset()` when the simulator goes on or off.
- `mob_view`: when guidance exists and `g.source` equals the source of the last displayed fix, set `g.cog_deg` and `g.sog_kn` from `core.motion.current()`. Guidance `boat`, `distance_nm`, `bearing_deg` stay raw. The MOB marks and the MOB track are untouched.
- The follower call passes `core.motion.current().sog_kn`.

- [ ] **Step 1: Write the failing tests** in `tests/engine.rs`:
  - `fix_event_carries_raw_fix_and_smoothed_motion`: push device fixes 090 then 110 at 6 kn → the second `Fix` event's `fix.cog_deg == Some(110.0)` and `shown.cog_deg` is between 90 and 110 exclusive.
  - `raw_fixes_still_feed_track_mob_and_follow`: with a track recording, push noisy fixes → the track points' positions equal the pushed positions; a MOB press with a fresh fix places the mark at that fix's position.
  - `mob_guidance_uses_smoothed_course`: MOB active, fixes alternating 080/100 at 5 kn → guidance `cog_deg` within 5° of 90; guidance `bearing_deg` equals the raw bearing from the last fix's position.
  - `simulator_start_resets_motion`: device fixes at 090, start the simulator at 270 → the first simulator `Fix` event's `shown.cog_deg == Some(270.0)`.
  - `last_motion_matches_last_event`.
  In `follow.rs`: change the existing ETA tests to pass the SOG as `eta_sog_kn`; add `eta_uses_given_speed_not_fix_speed` (fix SOG 2, `eta_sog_kn` Some(4) → ETA from 4 kn).

- [ ] **Step 2: Run, expect FAIL.** `cargo test -p dhruva-engine --test engine fix_event_carries_raw_fix_and_smoothed_motion` (and the others by name).

- [ ] **Step 3: Implement** the wiring above. Update every `EngineEvent::Fix` construction and match in the workspace (including `app/rust/src/api.rs` so the workspace builds; the DTO change itself is Task 4: for now map `shown` to nothing).

- [ ] **Step 4: Run, expect PASS**, plus the existing `cargo test -p dhruva-engine` MOB, anchor, follow and track tests unchanged.

- [ ] **Step 5: Commit** `Speed and course: engine sends smoothed motion; ETA and MOB guidance use it (#151)`.

### Task 3: Engine picks the GPS rate and says when GPS must keep running

**Files:**
- Create: `crates/dhruva-engine/src/gps_rate.rs` (pure rule + interval meter)
- Modify: `crates/dhruva-engine/src/engine.rs`, `lib.rs`
- Test: unit tests in `gps_rate.rs`; `crates/dhruva-engine/tests/engine.rs`

**Interfaces:**
- Produces:
  ```rust
  #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
  pub struct GpsRequest {
      pub interval_ms: u32,
      pub recording: bool,   // a track records
      pub following: bool,   // a route is followed
  }
  pub const ON_SCREEN_INTERVAL_MS: u32 = 1000;
  pub const MOB_INTERVAL_MS: u32 = 1000;
  pub const OFF_SCREEN_INTERVAL_MS: u32 = 5000;
  pub const ANCHOR_INTERVAL_MS: u32 = 1000;
  pub fn gps_request(app_visible: bool, mob_active: bool, anchor_armed: bool, recording: bool, following: bool) -> GpsRequest;
  pub struct FixIntervalMeter { /* last 11 receive times */ }
  impl FixIntervalMeter {
      pub fn on_fix(&mut self, received_at: DateTime<Utc>);
      pub fn median_s(&self) -> Option<f64>; // None with fewer than 2 gaps
      pub fn reset(&mut self);
  }
  // Engine
  pub fn set_app_visible(&self, visible: bool);
  pub fn gps_request(&self) -> GpsRequest;
  pub fn fix_interval_s(&self) -> Option<f64>;
  // EngineEvent::GpsRequest(GpsRequest), sent whenever the value changes
  ```
- The service must run when `recording || following`; the MOB keeps its own service (alarm hub), so it is not in this rule.

Wiring:
- `Core` gains `app_visible: bool` (starts `true`), `gps_sent: Option<GpsRequest>`, `fix_meter: FixIntervalMeter`.
- `fn send_gps_request(&self, core: &mut Core)`: compute from `core.app_visible`, `core.mob.is_active()`, whether the anchor watch is armed (`core.anchor` state not disarmed), `core.recording.is_some()`, `core.follower.is_some()`; emit `EngineEvent::GpsRequest` if it differs from `gps_sent`. Call it from `set_app_visible`, at the end of `send_mob` and `send_anchor`, and after every assignment to `core.recording` or `core.follower` (today at `engine.rs` lines near 4797, 4820, 5084, 5189, 5248, 5274, 5308, 6249, 7321, 7343, 8172; grep `core.recording =` and `core.follower =`), and once after the store is restored at start-up.
- The meter takes device fixes only (`!simulated`), with the engine's receive time `now`; a gap over 120 s resets it.

- [ ] **Step 1: Write the failing tests.**
  `gps_rate.rs`:
  - `on_screen_is_1s`, `mob_is_1s_off_screen`, `anchor_armed_is_1s_off_screen` (the anchor watch is hidden on Android today, but the rule must hold when it comes), `off_screen_is_5s`, `flags_pass_through`.
  - `median_of_uneven_gaps` (gaps 1, 1, 5, 1, 1 → 1.0), `two_gaps_needed`, `big_gap_resets` (gap 130 s → `None` until two new gaps).
  `tests/engine.rs`:
  - `hidden_app_asks_5s_and_shown_asks_1s`: `set_app_visible(false)` → event with 5000; `true` → 1000.
  - `mob_press_asks_1s_at_once_while_hidden`: hidden, press MOB → the next `GpsRequest` event (before any new fix) has 1000; ending the MOB → 5000.
  - `mob_hidden_gps_lost_still_sounds_at_30s` (failure path): hidden, MOB pressed with a fresh fix, no fixes after → the MOB state shows GPS lost at 30 s (advance the test clock).
  - `track_and_route_set_flags`: start a track → `recording: true`; follow a route → `following: true`; stop both → both false; each change sends one event.
  - `restored_recording_sets_flag_on_start` (Review Focus 5): open an engine on a store with a recording → `gps_request().recording` is true.
  - `fix_interval_from_device_fixes_only`: device fixes every 2 s and simulator fixes every 1 s → `fix_interval_s() == Some(2.0)`.

- [ ] **Step 2: Run, expect FAIL.**
- [ ] **Step 3: Implement** `gps_rate.rs` and the wiring.
- [ ] **Step 4: Run, expect PASS**, plus `cargo clippy --workspace -- -D warnings`.
- [ ] **Step 5: Commit** `GPS rate: engine picks the interval and when GPS keeps running (#152)`.

### Task 4: Bridge and EngineApi

**Files:**
- Modify: `app/rust/src/api.rs`; regenerate `app/lib/src/rust/`; `app/lib/engine/engine_api.dart`; `app/test/fakes/fake_engine_api.dart`
- Test: `app/rust/src/api.rs` tests; `app/test/engine_api_test.dart`

**Interfaces:**
- Produces (Rust DTOs, then generated Dart):
  - `MotionDto { sog_kn: Option<f64>, cog_deg: Option<f64>, last_cog_deg: Option<f64> }`
  - `EngineEventDto.shown: Option<MotionDto>` on `Fix` events; `cog_mag_deg` now from `shown.cog_deg` (the strip shows smoothed magnetic course).
  - `GpsRequestDto { interval_ms: u32, recording: bool, following: bool }`; `EngineEventKind::GpsRequest` with `EngineEventDto.gps_request: Option<GpsRequestDto>`.
  - Bridge methods (`#[frb(sync)]`): `last_motion() -> MotionDto`, `set_app_visible(visible: bool)`, `gps_request() -> GpsRequestDto`, `fix_interval_s() -> Option<f64>`.
  - `EngineApi` (Dart): `MotionDto lastMotion()`, `void setAppVisible(bool visible)`, `GpsRequestDto gpsRequest()`, `double? fixIntervalS()`. `FakeEngineApi`: fields `motion`, `gpsReq` (default 1000/false/false), `fixInterval`, `visibleCalls` list; `emit` helpers as for existing events.

- [ ] **Step 1: Write the failing tests**: in `api.rs` tests, `fix_event_dto_has_shown_motion_and_magnetic_from_it` (var 10° E, shown COG 100 → `cog_mag_deg == Some(90.0)`), `gps_request_event_dto`. In `engine_api_test.dart`, that the real `EngineApi` forwards the four calls.
- [ ] **Step 2: Run, expect FAIL.** `cargo test -p dhruva_bridge`.
- [ ] **Step 3: Implement**, then `flutter_rust_bridge_codegen generate` in `app/`.
- [ ] **Step 4: Run, expect PASS**; `flutter analyze`.
- [ ] **Step 5: Commit** `Bridge: smoothed motion and GPS requests (#151, #152)`.

### Task 5: Plain GPS source on Android; DeviceGps applies the interval

**Files:**
- Create: `app/android/app/src/main/kotlin/org/dhruvanav/dhruva/GpsSource.kt`
- Create: `app/android/app/src/test/kotlin/org/dhruvanav/dhruva/GpsSourceTest.kt`
- Modify: `app/android/app/src/main/kotlin/org/dhruvanav/dhruva/MainActivity.kt` (register it), `app/lib/gps/device_gps.dart`
- Test: `app/test/device_gps_test.dart`

**Interfaces:**
- Kotlin: EventChannel `org.dhruvanav.dhruva/gps`. `onListen(arguments = mapOf("intervalMs" to Int))` calls `LocationManagerCompat.requestLocationUpdates(lm, GpsSource.PROVIDER, LocationRequestCompat.Builder(intervalMs).setQuality(QUALITY_HIGH_ACCURACY).setMaxUpdateDelayMillis(0).build(), executor, listener)`; `onCancel` removes it. Errors: provider disabled → `events.error("disabled", …)`; `SecurityException` → `events.error("permission", …)`.
  ```kotlin
  object GpsSource {
      const val PROVIDER: String = LocationManager.GPS_PROVIDER
      /** Pure, for tests: unknown values become -1.0. */
      fun fixMap(timeMs: Long, lat: Double, lon: Double,
                 hasSpeed: Boolean, speedMs: Float,
                 hasBearing: Boolean, bearingDeg: Float,
                 hasAccuracy: Boolean, accuracyM: Float): Map<String, Any>
  }
  ```
  Map keys: `timeMs`, `lat`, `lon`, `speedMs`, `bearingDeg`, `accuracyM`.
- Dart: `DeviceGps.positions` becomes `Stream<Position> Function(Duration interval)?`. New `void setInterval(Duration interval)`: if different, cancel the current subscription and subscribe again with the new interval (through `_subscribe`, so the retry path is shared; a pending retry timer is cancelled and replaced, never doubled). Default source: Android → `_androidGpsPositions(interval)` mapping each map to a geolocator `Position` (`-1.0` stays `-1.0`, so `toFix` makes it unknown; `heading` = `bearingDeg`); Linux → today's geolocator stream (interval ignored). Errors `disabled` / `permission` map to today's off texts. Initial interval 1 s.

- [ ] **Step 1: Write the failing tests.**
  `GpsSourceTest.kt`: `providerIsPlainGps` (`assertEquals("gps", GpsSource.PROVIDER)`), `noSpeedOrBearingGivesMinusOne`, `knownValuesPassThrough`.
  `device_gps_test.dart`:
  - `set_interval_resubscribes_with_new_interval`: fake `positions` records each interval it is called with → `[1 s, 5 s]` after `setInterval(5 s)`; the first stream is cancelled.
  - `same_interval_does_nothing`.
  - `interval_change_during_retry_gives_one_stream` (Review Focus 3): first stream errors, `setInterval(5 s)` before the back-off fires, then advance fake time past the back-off → exactly one live stream, each later position pushes one fix.
  - `minus_one_speed_and_bearing_are_unknown`: a `Position` with speed −1, heading −1 → `sogKn == null`, `cogDeg == null`.
- [ ] **Step 2: Run, expect FAIL.** `cd app/android && ./gradlew :app:testDebugUnitTest --tests '*GpsSourceTest*'` (one Gradle run; stop the daemon after with `./gradlew --stop`); `flutter test -j 1 test/device_gps_test.dart`.
- [ ] **Step 3: Implement** `GpsSource.kt`, register in `MainActivity.configureFlutterEngine` next to `NetworkInfo`, and the Dart changes. Permission stays with geolocator (`Geolocator.checkPermission` / `requestPermission`).
- [ ] **Step 4: Run, expect PASS**; `flutter analyze`, `dart format`.
- [ ] **Step 5: Commit** `GPS: read Android's plain GPS provider at the engine's interval (#152)`.

### Task 6: Keep GPS running with the screen off

**Files:**
- Create: `app/lib/gps/gps_link.dart`
- Modify: `app/lib/alarm/alarm_hub.dart`, `app/lib/anchor/alarm_service.dart`, `app/lib/main.dart`, `app/lib/app.dart`
- Test: `app/test/gps_link_test.dart`, `app/test/alarm_hub_test.dart`, `app/test/alarm_service_test.dart`

**Interfaces:**
- Consumes: `EngineApi.gpsRequest()`, `setAppVisible`, `GpsRequest` events (Task 4); `DeviceGps.setInterval` (Task 5).
- Produces:
  - `AlarmHub.setKeepGps({required bool recording, required bool following})`. The service runs while `_active.isNotEmpty || _holds.isNotEmpty || recording || following`.
  - `AlarmService.setWatching(Set<AlarmKind> kinds, {bool recording = false, bool following = false})`; the notification text comes from `watchingTitle(kinds, recording:, following:)` and `watchingBody(...)`.
  - `GpsLink(EngineApi api, DeviceGps gps, AlarmHub hub)`: `start()` applies `api.gpsRequest()` once, then every `GpsRequest` event: `gps.setInterval(Duration(milliseconds: r.intervalMs))` and `hub.setKeepGps(recording: r.recording, following: r.following)`. `dispose()`.
  - `app.dart`: the existing `AppLifecycleListener` gains `onShow: () => api.setAppVisible(true)` and `onHide: () => api.setAppVisible(false)`.

Notification text (alarm kinds win; exact copy):
- recording only: title `Recording track`, body `Dhruva is recording your track. Tap to open.`
- following only: title `Following route`, body `Dhruva is following your route. Tap to open.`
- both: title `Recording track and following route`, body `Dhruva is recording your track and following your route. Tap to open.`
- with an alarm kind: today's titles and bodies, unchanged.

The watchdog warns only for alarm kinds: with no alarm kind watched (GPS only), the heartbeat carries no kinds and `_WatchdogHandler` stays silent; `WatchGuard.write` gets the empty set.

Service lifetime for GPS only (no alarm kind). The alarm service is set up with `allowWakeLock: true`, `allowAutoRestart: true`, `stopWithTask: false` so the MOB watchdog can sound after the app is swiped away. A track-only service must not claim a recording that no longer happens (wrong information, Sev 2).
- GPS-only options: wake lock kept (`allowWakeLock: true`), `allowAutoRestart: false`, `stopWithTask` never true: the plugin's TrackVisibilityUtils stops the service at screen-off when it is. Only `allowAutoRestart` differs from the alarm options.
- After a swipe the GPS-only service keeps running; the watchdog stops it when heartbeats stop and the last heartbeat had no alarm kind. A watchdog with no heartbeat yet (a restart) reads the guard copy: empty stops it, anything else warns.
- A mode change (an alarm kind joins, or the last one leaves) is one `updateService` with the new options and notification text. No `restartService()`: the last writer wins on the action, so a restart could become an update and skip the wake lock.
- Every `updateService` carries the options (the plugin drops `stopWithTask` from an update without it). A failed change is reported through the hub and tried again.
- `WatchGuard` (boot and restart path) never brings back a GPS-only service: it acts only on stored alarm kinds, which are empty here.
- The hub skips the sound check and the notification-permission ask when no alarm kind is watched.

- [ ] **Step 1: Write the failing tests.**
  - `gps_link_test.dart`: `applies_initial_request`, `event_sets_interval_and_keep_gps`, `dispose_stops_listening` (with `FakeEngineApi`, a fake `DeviceGps` positions source, `FakeAlarm` service).
  - `alarm_hub_test.dart`: `keep_gps_starts_and_stops_service`; `alarm_and_gps_share_one_service` (MOB active and recording, MOB ends → service still on; recording stops → off).
  - `alarm_service_test.dart`: the four notification texts above; `gps_only_watchdog_is_silent` (Review Focus 4: heartbeats stop with no alarm kind → no warning notification, no alarm); `gps_only_service_stops_when_app_gone` (heartbeats stop, no alarm kind → the service is stopped); `gps_only_keeps_wake_lock_and_never_stops_with_task` (the options passed to `init`); `mob_joins_gps_only_changes_options_without_restart`; `mode_change_never_restarts_the_service`.
  - a widget test that hiding and showing the app calls `setAppVisible(false)` then `(true)`.
- [ ] **Step 2: Run, expect FAIL** (`flutter test -j 1` per file).
- [ ] **Step 3: Implement**; wire `GpsLink` in `main.dart` after `DeviceGps` and the hub exist.
- [ ] **Step 4: Run, expect PASS**; `flutter analyze`, `dart format`. The manifest needs no change (location service type and permissions are already there; `android_manifest_test.dart` stays green).
- [ ] **Step 5: Commit** `GPS: keep running with the screen off while a track records or a route is followed (#152)`.

### Task 7: Show smoothed speed and course; measured rate

**Files:**
- Modify: `app/lib/map/chart_screen.dart`, `app/lib/widgets/instrument_strip.dart`, `app/lib/map/overlays.dart`, `app/lib/settings/gps_settings_page.dart`
- Test: `app/test/instrument_strip_test.dart`, `app/test/chart_screen_test.dart`, `app/test/ui_size_screens_test.dart` (already builds `GpsSettingsPage`) or a new `app/test/gps_settings_test.dart`

**Interfaces:**
- Consumes: `EngineEventDto.shown`, `EngineApi.lastMotion()`, `fixIntervalS()` (Task 4).
- Produces: `InstrumentStrip` takes `MotionDto? shown` and reads SOG/COG from it (not from `fix`); `BoatLayer({required PositionFixDto? fix, double? cogDeg})` rotates by `cogDeg ?? 0`, given `shown.lastCogDeg`.

- [ ] **Step 1: Write the failing tests.**
  - `instrument_strip_test.dart`: `shows_smoothed_values_not_raw` (fix 7.0 kn / 100°, shown 6.2 kn / 95° → `6.2` and `095`); `blank_course_shows_dashes` (shown `cogDeg` null → `--`). In Compact and Comfortable, and as Linux.
  - `chart_screen_test.dart`: `boat_keeps_last_course_when_course_blank` (shown `cogDeg` null, `lastCogDeg` 45 → the `boat` Transform angle is 45°).
  - GPS settings: `shows_measured_fix_interval` (`fixIntervalS` 1.0 → text `A fix every 1.0 s`; null → `No fixes yet`), in both sizes and in Night (no white).
  - GPS settings, Android only (`debugDefaultTargetPlatformOverride`): `shows_battery_line` → text `To keep tracks going with the screen off, turn off battery optimisation for Dhruva in Android settings.`; not shown on Linux.
- [ ] **Step 2: Run, expect FAIL.**
- [ ] **Step 3: Implement.** `chart_screen.dart` keeps `MotionDto? _shown` from `lastMotion()` at start and from each `Fix` event, passes it to the strip and `lastCogDeg` to `BoatLayer`. The GPS page reads `fixIntervalS()` when built and on each `Fix` event; one read-only line under the device GPS row, and on Android the battery line under it, styled like the page's other subtitles (no new sizes). Both are plain text, no new controls.
- [ ] **Step 4: Run, expect PASS**; `flutter analyze`, `dart format`.
- [ ] **Step 5: Commit** `Speed and course: the chart shows smoothed values; GPS page shows the fix rate (#151, #152)`.

### Task 8: Finish

- [ ] **Step 1:** `cargo fmt --check`, `cargo clippy --workspace -- -D warnings`, `cargo test -p dhruva-engine`, `flutter analyze`. The full Flutter suite and the APK build run in CI on the PR.
- [ ] **Step 2:** Update both specs' "What uses which values" if anything moved during the build (only if it did).
- [ ] **Step 3:** Push and open one PR into `main` closing #151 and #152 (when the user says to push). Bind it and set the CI monitor.
- [ ] **Step 4:** Hand the user the phone checks (not automatable): a 10-minute walk with a track recording and the screen locked (no gap, notification shown; if there is a gap, see Task 6's wake-lock note); swipe the app away while recording (the notification goes); the GPS page shows about 1 s with the app open and about 5 s after it was hidden; speed and course calm on the water.
