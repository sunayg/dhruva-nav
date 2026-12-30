# Navigation basics (stage 3): design

Date: 2026-12-21.
Status: built, under review (2026-12-22). Open questions were answered by the user
2026-12-21 (passed on by the coordinator session). Lines marked "(built, 2026-12-22)"
record what the build did or changed.
Builds on: `2026-12-19-dhruva-nav-design.md`, §8 stage 3.
Research, with sources: `2026-12-21-navigation-basics-research-notes.md`.

This covers three features: **man overboard (MOB)**, **GPX import and export**, and
**magnetic variation**.

Decisions marked **(my call)** were made by the designer without the user and can be
changed at review. Everything else follows from CLAUDE.md, the main design, the code
as it stands, or the user's answers below.

## Decided by the user (2026-12-21)

1. **MOB starts with a 1-second hold on touch screens**, with a ring that fills while you
   hold. On desktop, a single press of **Ctrl+Space** (a two-key chord is already
   deliberate, and it matches OpenCPN). This replaces "one tap" in main design §8.
   - Why: Garmin, Raymarine and B&G all ask for a 1–3 s hold, US Sailing says "push it
     and hold it", and OpenCPN users report pressing MOB by accident (research §1.1–1.3).
2. **Any device may mark MOB, and the engine never refuses the press.** This is unlike the
   anchor alarm, which accepts only the Boat GPS. Today every device runs its own engine.
   Once clients connect to the Boat GPS engine, a client's press goes to that engine; the
   mark uses the client's own fix if it is fresh, and the boat's fix if not.
3. **Bearings show True by default.** Magnetic and Both are settings.
4. **If no track is recording, MOB starts one**, named "MOB 2026-12-21 14:03Z". Clear
   stops and saves it (#336); a track the person was recording or started goes on. It is
   an ordinary track afterwards.

---

## 1. Man overboard

### 1.1 Intent

Someone has gone into the water. The crew needs four things at once:
- the spot marked before it is lost;
- a loud alarm so the whole boat knows;
- a bearing and distance back to the spot;
- the time since the fall, for drift and for the distress call.

Dhruva must do this offline, with AI off, and through an app kill. Each of OpenCPN's
known gaps gets a fix in this design:

| OpenCPN gap | Fix here |
|---|---|
| No alarm at all | Alarm in §1.4 |
| A silent stale mark when there is no fix | Position pending, §1.4 |
| Marks that are hard to delete | Clear with a hold and a confirm, §1.4 |

### 1.2 Goals

- **The press is never refused.** Any device, with or without a fix, and even when the
  database cannot save. This holds once the engine is open: today `Engine::open` fails as
  a whole if the store cannot open, and then there is no engine to press MOB on. That is
  an existing gap for the anchor watch too, and is left as a follow-up.
  *(Closed by the safety store, 2026-12-22: `Engine::open` now succeeds without the
  main data file.)*
- **An engine-side alarm** sounds from the press until a person silences it.
  - **Silencing is not clearing.** The mark, the guidance and the elapsed time stay until
    a separate, confirmed Clear. Raymarine and B&G work the same way (research §1.2).
- **Guidance back:**
  - bearing (true, plus magnetic if chosen) and distance to the mark;
  - elapsed time;
  - the mark's lat/lon, to read out on the VHF.
  - **(my call)** Main design §8 says MOB "routes back to it". Here that means direct
    guidance (bearing and distance to the mark), not a stored route with legs and
    cross-track error. With one point and a boat that is turning hard there is no leg to
    follow, and it adds nothing a helm can use.
- **Fail safe.**
  - A lost or poor GPS during a MOB raises the alarm again, even after a silence.
  - A MOB survives an app kill, a crash and a restart.
- **AI can never clear a MOB.** In stage 6, MCP may read MOB state only.

### 1.3 Non-goals (this stage)

- **Drift and dead-reckoning estimates** of where the person is now. Raymarine offers a DR
  mode, but it needs wind and current data Dhruva does not have.
  - The mark is where the boat was at the press. The screen says so, as US Sailing
    warns.
  - This could return with tides (stage 2) as a "drift estimate" layer, never moving the
    mark itself.
- **NMEA 0183 `MOB` and N2K PGN 127233 in or out, AIS MOB/SART targets (MMSI 972…).**
  Boat data is on hold. `MobState` is shaped so these can feed or be fed later; each mark
  has an `origin` field (today only `Pressed`).
- **Sending a distress call.** A plotter cannot. The MOB screen shows the position in
  large type, in the form a VHF call needs.
- **A watch MOB button** (stage 7) and **MCP tools** (stage 6). The engine API leaves
  room for both.
- **Autopilot steering or a Williamson-turn prompt.**

### 1.4 Approaches

| Approach | For | Against | |
|---|---|---|---|
| A. As OpenCPN: a special waypoint plus a temporary route activated in the route follower | Reuses `RouteFollower` | The follower is not persisted, so no restart survival. No alarm or GPS-loss logic. Leaves route clutter. Replaces the user's active route for good. | Rejected |
| **B. A MOB watch in the engine, beside the anchor watch, with its own persisted state, timers and event** | Same proven pattern as the anchor watch: receive clock, GPS-loss timers, restore on open. Guidance needs no route. | A second state machine to test | **Chosen** |
| C. App-side MOB (Dart) that only saves a waypoint | Quick | Breaks "safety logic in Rust". No headless alarm. | Rejected |

#### Engine side (`crates/dhruva-engine/src/mob.rs`)

**State.** `MobWatch` holds a list of marks. The newest is the target, and the user may
pick another (two people overboard is rare but real). Each mark has:
- `id`, `number` (1, 2, …) and `origin` (`Pressed`);
- `pressed_at`, the receive clock: the system time of the press, like `AnchorWatch`;
- `pos: Option<LatLon>`. It is `None` while "position pending";
- `fix_time`, `fix_age_s` and `accuracy_m` of the fix used;
- `filled_at`: when a pending position was filled (equal to `pressed_at` when the fix was
  fresh at the press);
- `source` (`Device` / `Simulator`);
- `history`: earlier positions after a `move_mob_mark`, at most 10 kept.

**Fix bookkeeping.** `Core` keeps a `last_device_fix` with its **receive time**, apart
from `last_fix` (which holds the simulator fix while it runs and only GPS `fix.time`).

**Where the mark comes from** (my call):

| Case | What happens |
|---|---|
| A usable device fix (accuracy ≤ 100 m, finite) arrived in the last 30 s | Use it. Device fixes are always preferred, also while the simulator runs: the anchor rule that "a forgotten simulator never hides the real boat". |
| Else, the simulator runs and no device fix has arrived since it started (land testing) | Use the simulator fix. The mark is shown as SIMULATED. |
| Else | `pos` is **pending** and filled from the next usable fix (same accuracy rule) that arrives **within 10 minutes of the press** (my call). The screen then says "marked 2 min after the press". After 10 minutes it stays pending, with "No position — place the mark by hand" (`move_mob_mark`). The last known fix, if any, is kept as `last_known` with its age. The app shows it as "last known position, 6 min old", never as the mark. A restart does not restart the 10 minutes; they run from `pressed_at`. |

OpenCPN silently drops the mark at the stale position (research §1.1); this replaces
that.

**Fixes for the MOB path.**
- **Not gated on Boat GPS** (decision 2). Unlike the anchor path, which needs
  `boat_gps == Some(true)` (engine.rs `handle_fix`), every device fix reaches the MOB
  watch on any device. Otherwise a non-Boat-GPS device would sound GpsLost for ever.
- Every device fix reaches it, also while the simulator runs.
- Simulator fixes reach it only until the first device fix since the MOB. MOB has **its
  own latch** (`mob_sim_latched_out`). Arming the anchor or starting the simulator must
  not reset it while a MOB is active. The anchor's shared `sim_latched_out` is reset by
  both, and re-using it would let simulator fixes back in, and could cancel a GpsLost.
- The latch is also set at a press whose mark comes from a device fix (one received
  in the 30 s before the press). Once the real GPS has placed the person, a simulator
  must never stand in for it: if the GPS then dies, GpsLost sounds instead of the
  simulator hiding it. This is a safety exception to "a simulator fix is used exactly
  like a device fix" (CLAUDE.md); the simulator still enters only through the normal path.
- **One source for everything MOB shows.** `Guidance` carries the boat's position, COG
  and SOG from the same fix that gave the bearing, so the arrow, the boat-to-mark line
  and the numbers never mix a device fix with a simulator fix.
- **The MOB track** (decision 4) records the fixes on the MOB path, not the display path.
  While a MOB is active the track recorder takes MOB-path fixes only, so a running
  simulator can't put fake points in the search record.
- While the simulator runs and device fixes arrive, the MOB screen shows "SIMULATOR ON —
  MOB uses the device GPS".

`Guidance` gives:
- `distance_nm` and `bearing_deg` (true) from the boat to the target, plus `var_deg` and
  `bearing_mag_deg` at the boat (§3);
- the boat's `pos`, `cog_deg`, `sog_kn` and the fix's receive time;
- `elapsed`, from `pressed_at`.

**Alarm state**, re-using the anchor watch's rules:
- **GpsLost:** no fix for 30 s.
- **PoorAccuracy:** no fix better than 100 m (`MAX_NAV_ACCURACY_M`) for 30 s (my call:
  the navigation limit, because the MOB circle is far wider than an anchor circle).
- Both use the receive clock, with the same backward-clock-step handling.
- **Shared code** (my call): the timers move out of `anchor.rs` into a small
  `SignalWatch` that both watches use, so the two can't drift apart. The anchor tests
  must still pass unchanged.

`MobState`:
- `Inactive`
- `Active { marks, target, guidance: Option<Guidance>, causes, sounding: bool, save_error, restored }`

**Alarm causes.** Each cause is tracked on its own, with a `raised` and an `acknowledged`
flag:

| Cause | Raised when | Cleared when |
|---|---|---|
| `Press` | Each `mark_mob` (the first and every later one) | Never while active; only acknowledged |
| `GpsLost { since }` | No MOB-path fix for 30 s | A good fix arrives |
| `PoorAccuracy { accuracy_m }` | Fixes arrive but none ≤ 100 m for 30 s | A good fix arrives |
| `StateLost` | The saved MOB could not be read on open | Clear |

- **Sound rule:** `sounding` is true while any raised cause is not acknowledged.
- **Silence** (`silence_mob`) acknowledges every cause raised at that moment.
- A cause that is cleared and later raised again comes back **unacknowledged**, so it
  sounds. So does a second press.
- `GpsLost` and `PoorAccuracy` are not held after a good fix, unlike the anchor watch,
  which holds them until the boat is back inside the circle. MOB has no circle, and a
  good fix is all guidance needs.

**API on `Engine`**:

| Method | Behaviour |
|---|---|
| `mark_mob() -> MobState` | Never returns an error. |
| `silence_mob()` | |
| `set_mob_target(id)` | |
| `move_mob_mark(id, LatLon)` | For "we can see them, here". The app asks for a confirm first. The old position is kept in the mark's history. |
| `clear_mob() -> Result` | |
| `mob_state()` | |
| `mob_restore_error()` | |
| `EngineEvent::Mob(MobState)` | Sent on change and once a second while active, for the elapsed time. |

**Persistence** (settings key `mob`, JSON):
- The marks, the target and `silenced` are saved on every change.
- **The press is never held back by the save.** `mark_mob` builds the new `MobState` and
  sends `EngineEvent::Mob` **before** any store write, so the alarm starts at once even if
  the write then waits.
- MOB saves use a short busy timeout (250 ms, my call), not the store's 5 s. A save that
  waits longer fails at once rather than holding `core`.
- If the save fails, `save_error` is set. The app shows it in the MOB strip ("MOB NOT
  SAVED — will be lost if Dhruva closes"). The engine retries every 10 s, not on every
  tick, so a stuck database can't turn every 1 s tick into a long wait.
- **No silent loss (user decision, 2026-12-22):** a MOB survives an app kill even if the
  database save never succeeded. Before every database save the engine writes the same JSON
  to a backup file, `mob.json`, next to the database (temp file, fsync, rename, folder
  fsync). It takes no database lock. When the database save succeeds the file is removed, so
  it exists only while the database may be behind; while it exists it is the newest state.
  On `open` a readable backup file is restored in preference to the database, saved into
  the database at once (or at the tick's retry), and then removed; marks are never
  duplicated, because the whole state is replaced, not merged. `clear_mob` removes the file
  first; if that fails the clear fails and the MOB stays active. If the backup cannot be
  written, the MOB still starts and `save_error` is set ("NOT SAVED"). An unreadable backup
  file is renamed `mob.json.bad` and sounds `StateLost`, as an unreadable `mob` setting does.
- **Keep `core` short for everyone** (this also guards the anchor watch):
  - `mark_mob` has to take `core`, so `core` must never be held for seconds by reads.
  - Today `list_tracks` walks every point of every track and `get_track` parses every
    timestamp, both under `core` (store.rs `list_tracks`, `get_track`). After a large
    import these take seconds.
  - Store `length_nm` and the point count in `tracks`, updated as points are added.
  - Serve track reads, exports and deletes through a separate read or write connection
    that does not take `core`.
- This is the reverse of `arm_anchor`, which saves first and refuses on failure. The
  break is deliberate: refusing a MOB is never safer.

**Restore on `open`:**
- The MOB is active again with the same marks, `pressed_at` and silence state.
- **Kill before Silence:** the alarm sounds again.
- **Kill after Silence:** the MOB screen comes back without sound, with a note
  "Restored after restart".
- The GPS timers start from `open`.
- **Unreadable setting** (my call, fail safe):
  - The unreadable JSON is copied to a `mob_unreadable` key **before any MOB write**, so
    the first silence or retry can't overwrite it. A failed copy is reported in
    `mob_restore_error` too.
  - The engine goes to `Active` with no marks and the `StateLost` cause raised.
  - `mob_restore_error` is set and the strip says "MOB STATE LOST ON RESTART — mark again
    if still needed".
  - An unreadable MOB must never come back as silence.

**Clear** (`clear_mob`), my call to keep the marks:
- **In one transaction**, it upserts each mark as an ordinary waypoint "MOB 1 14:03Z"
  (sym `mob`, keyed by the mark id, so a retry does not duplicate them) and deletes the
  `mob` setting. If the transaction fails, nothing changes, the MOB stays active (same
  rule as `disarm_anchor`) and the error is returned.
- A mark whose position is still pending is saved at its `last_known` position with the
  note "MOB position never fixed; last known position, 6 min old". If there is no
  `last_known` either, it is skipped and the clear result says so.
- After the clear, a route that was active before the MOB is offered again (below).

**Track** (decision 4): `mark_mob` starts a track when none is recording.

**Interaction with other features:**
- **Active route.**
  - On the press the route follower is **suspended**, not dropped. It is kept in memory,
    gets no fixes, and its status is hidden.
  - On Clear the app asks "Resume route <name>?".
  - The follower is not persisted (`active_route_id` says so), so after a restart during
    a MOB there is nothing to resume, and the app says so.
- **Anchor watch.**
  - It keeps running; both are independent.
  - With both alarms up, the alarm screen shows MOB first. Silencing MOB leaves the
    anchor alarm screen if the anchor is still in alarm, and its Stop still disarms the
    anchor as today. (Built, 2026-12-22: Silence with the anchor still sounding closes the
    MOB full screen, so the anchor's Stop is not hidden. The MOB strip stays.)
- **Boat GPS rule** (decision 2): MOB needs no Boat GPS.
- **AI and MCP (stage 6):** read only. No tool to mark, silence, move or clear. Marking
  from AI is ruled out too: a false MOB at sea is dangerous.

#### App side

**MOB button.**
- A round red button with the international MOB symbol, always on the chart screen, in
  `MapButtons`.
- Sizes come from `DhruvaSizes`; add `mobButton` for both densities: at least 48 px
  Comfortable and 40 px Compact.
- It never folds into a menu.
- It is also reachable on every other screen without going back first (coordinator
  ruling during the build): in the header of every page and pop-up sheet, on the MOB
  screen (for a second mark, away from Silence) and on the anchor alarm screen. Each
  sits in its screen's own layout, so it never covers another control.
- Pop-up dialogs do not get the button (user decision, 2026-12-21): the user
  closes the dialog first. Ctrl+Space and Pause still work on desktop.
- A 1-second press-and-hold (decision 1) with a filling ring.
- Desktop: Ctrl+Space (decision 1), bound at the app root so it works while a text field
  or sheet has focus. Ctrl+Space is also the default input-method switch for fcitx and
  some IBus setups, which may swallow it. Also bind **Pause**, as OpenCPN does, and test
  both under IBus and fcitx.

**MOB screen.**
- Full screen, over every page, as the anchor alarm screen does.
- Content:
  - a large arrow to the target, relative to COG, or north-up when stopped;
  - **bearing**, **distance** and **elapsed time** as instrument numbers, never under
    40 px;
  - the mark's lat/lon in degrees and minutes;
  - "SIMULATED" or "position pending" when they apply;
  - the line "Marks where they went in — allow for drift".
- **Silence** is full size (56 px), like the anchor Stop.
- **Clear MOB** is small and away from Silence. It needs a hold plus a confirm dialog.
- **"Chart"** shrinks the screen to the MOB strip, so the chart can be used. The mark is
  drawn with a ring and a line from the boat.

**MOB strip.**
- Shows bearing, distance and elapsed time.
- Joins the safety strips that **never fold or hide**. Add it to that list in CLAUDE.md
  when this is approved.

**Android.**
- Today the foreground service, its heartbeat and watchdog, and the alarm sound all
  belong to the anchor watch:
  - they start and stop with anchor `armed` (`anchor_watch.dart`);
  - the watchdog says "ANCHOR WATCH STOPPED";
  - the channel is `anchor_alarm_v2` (`alarm_service.dart`).
  As they stand, disarming the anchor during a MOB would stop the service, and the
  anchor's Stop would silence a sounding MOB through the shared player.
- **One Dart owner** for the service, heartbeat and sound. It runs while *any* watch is
  active or sounding, and sounds while *any* engine state says so.
  - Stop on the anchor screen only acts on the anchor.
  - Silence on the MOB screen only acts on MOB.
- MOB gets its own watchdog text ("MOB WATCH STOPPED — open Dhruva") and its own
  notification channel.
- The notification says "Man overboard — tap to open".
- Widget/unit tests: anchor disarmed during a MOB keeps the service up; anchor Stop while
  MOB sounds leaves the MOB sound on; MOB Clear with the anchor armed keeps the service
  up.

**Linux.**
- As for the anchor, the alarm only sounds while the app is open.
- The MOB strip shows this once.

**Both sizes.**
- Every element reads its size from the theme.
- Widget tests run the MOB screen and strip in Compact and Comfortable, also as Linux.

**Night mode.**
- The MOB screen is red on black, with no white, as the anchor alarm screen is.
- Day and dusk use white on red. (Built, 2026-12-22: in dusk `onMob` is tan, not white.)

#### Failure and safety: tests needed (failure paths first)

- Press with no fix: pending, then filled from the next good fix. A poor first fix
  (> 100 m) does not fill it. A first good fix after 10 minutes does not fill it.
- Press on a device that is **not** the Boat GPS: fixes reach MOB, and there is no
  GpsLost.
- Arming the anchor or starting the simulator during a MOB does not let simulator fixes
  into MOB.
- A save that hits a locked database: the event is sent first, the tick is not delayed
  past 1 s, and the retry comes after 10 s.
- Unreadable setting, then silence: `mob_unreadable` still holds the original JSON.
- Clear with a pending mark: saved at `last_known` with the note, or skipped and
  reported.
- Clear whose transaction fails: no waypoints written, MOB still active.
- Press with a stale fix (> 30 s): pending, with the last known position kept apart.
- Press while the simulator runs but device fixes arrive: the device position is used.
- The store's save fails: still active, `save_error` set, retried on tick.
- Restore: active again. Silenced stays silenced. An unreadable setting gives the loud
  "state lost" alarm. The setting is kept.
- GPS lost and poor accuracy after a silence: the alarm sounds again.
- Clock steps backwards and forwards: no lost alarm (anchor test pattern).
- Clear fails to delete the setting: stays active.
- Clear during an active route: the route is offered back.
- Two marks: the target switches, and both are saved as waypoints on Clear.
- A tick panic in MOB code does not skip the anchor's tick, or the reverse. Today one
  `catch_unwind` wraps the whole tick (engine.rs `tick_loop`). Wrap each watch's tick on
  its own.

---

## 2. GPX import and export

### 2.1 Intent

Sailors move marks, routes and tracks between OpenCPN, Garmin, Navionics, Orca and
friends' boats as GPX files. Dhruva must:
- read what those apps write;
- write what OpenCPN reads back without loss of what Dhruva holds;
- never let a bad or hostile file crash or hang it.

### 2.2 Goals

- **Import** GPX 1.1 and 1.0: `wpt` becomes a mark, `rte` a route, `trk` a track.
- **Export** chosen marks, routes and tracks (or all) to GPX 1.1.
- **Round trip with OpenCPN.**
  - Ids travel as `opencpn:guid`. Duplicates are handled the way OpenCPN does.
  - `sym` names that match OpenCPN's are kept.
- **Bad items are skipped and reported by name and index.** The rest still import, as
  with charts.
- **Bad files are reported and never panic.** No DTDs, no entity expansion, bounded
  memory.
- **Preview before import:** counts, names, duplicates and problems. Then one confirm.

### 2.3 Non-goals (this stage)

- OpenCPN **layers** (read-only GPX overlays that show and hide). Room is left: an
  import could later go to a layer instead of the store.
- **Route and track colours and line styles.** `gpxx:DisplayColor` and `opencpn:style`
  are read and dropped for now; they come back when Dhruva draws colours.
- **Shared route points** (main design §9, still open). Route points stay copies, as
  today. A `rtept` whose guid matches a `wpt` in the same file is still copied into the
  route. When §9 is decided, the importer will link them instead.
- KML, KMZ, FIT and NMEA logs.
- An MCP import or export tool (stage 6). When it comes, an AI import is a draft that
  waits for approval.
- Keeping unknown extensions for re-export (my call). This is less code, and OpenCPN does
  not do it either.

### 2.4 Approaches

| Approach | For | Against | |
|---|---|---|---|
| A. The georust `gpx` crate (MIT, 0.10.0) | Ready-made | **Drops every extension** (`parser/extensions.rs`: "TODO"), so no `opencpn:guid` and no round trip. Fails the whole file on one point at `lon="180"`. Whole file in memory. | Rejected |
| **B. Own reader and writer on `quick-xml` (MIT), streaming** | Streams files of tens of MB. DOCTYPE is not processed and only the 5 predefined entities are resolved. Full control of per-item errors and of the OpenCPN extensions. | About 600–900 lines to write and test | **Chosen** |
| C. Port OpenCPN's pugixml-based C++ | Exact OpenCPN behaviour | C++ in the build, and pugixml is not a streaming reader | Rejected |

Crate layout is my call: **a new crate `crates/dhruva-gpx`**, pure (depends on
`dhruva-core` only). It is easy to fuzz and later usable by `dhruvad` and plugins.

### 2.5 Engine side

**Reader** (`dhruva_gpx::read(bytes, limits) -> Result<GpxDoc, GpxFileError>`):
- **Whole-file errors** import nothing and are reported with the file name:
  - not XML;
  - the root is not `gpx`;
  - a `<!DOCTYPE` (refused outright: "GPX files never need a DTD");
  - over the size limit;
  - malformed XML before any item ends.
- **Truncated file** (XML broken after some items, e.g. a cut-off download): the
  complete items are offered, with a problem "file ends early after track 2". (Built,
  2026-12-22: a truncated track keeps its points so far as a partial track, with a note.)
- **Per-item problems** skip the item, or the point, and are listed:
  - "route 3 "Bay run", point 12: longitude 200 out of range";
  - lat/lon missing, not a number, NaN, or out of range;
  - a time that won't parse. The time is dropped, the point is kept.
- `lon = 180` is taken as −180, not an error, because the XSD says `< 180`.
- **Namespaces:** elements are matched on local name. GPX and OpenCPN extensions are
  recognised by namespace URI **or** by the `opencpn:` prefix. Files with no namespace
  still read.
- **GPX 1.0:** flat root fields, `url`, and extension elements in place are accepted.
  `course` and `speed` are ignored.

**Limits** (my call; each makes a clear "too large" message):

| Limit | Value |
|---|---|
| File | 1 GiB (streamed from disk, so memory does not grow with it) |
| Track points per file | 2,000,000 |
| Marks per file | 100,000 |
| Routes per file | 10,000 |
| Points per route | 10,000 |
| Text field | 4 KiB, cut with a note |
| Element depth | 64 |

**What is read** (✓ = kept, – = ignored):

| GPX | Dhruva | Note |
|---|---|---|
| `wpt` lat/lon, `name` | `Waypoint` | Name empty → "Mark 1…" |
| `sym` | `Waypoint.sym` (new) | Kept as text. OpenCPN and Garmin names map to Dhruva's icons, unknown ones draw as a circle. |
| `desc`, `cmt` | `Waypoint.note` (new) | `desc`, then `cmt` |
| `time` (wpt) | `Waypoint.created` (new, optional) | |
| `opencpn:guid` | id | If it parses as a UUID, else a new one |
| `opencpn:arrival_radius` | – | Room for per-point arrival radius later |
| `rte` name, `rtept`s | `Route` | Points as above. (Built, 2026-12-22: only name and id are kept for route points, up to 4 MiB of text per route.) |
| `trk` name, `trkseg`, `trkpt` lat/lon, time | `Track` | See below |
| `ele`, `magvar`, `hdop`, fix fields, `link`, `gpxx:*`, `gpxtpx:*` | – | |

**Store changes.** Every migration must be quick: it runs in `Store::open`, before the
anchor watch is restored. No table rebuilds.
- **v3 (with MOB, §4):**
  - `waypoints`: add `sym TEXT`, `note TEXT`, `created TEXT` (nullable);
  - `tracks`: add `length_nm REAL` and `points INTEGER`, filled in lazily, not inside
    the migration.
- **v4 (with GPX):**
  - **Track times become optional** (my call). GPX times are optional and Dhruva must not
    make them up. `TrackPoint.time` becomes `Option<DateTime<Utc>>`, and the track
    recorder always sets it.
  - SQLite cannot drop `NOT NULL` without rebuilding `track_points`, which could take
    seconds on a large store. So add a new table instead: `track_points2 (seq,
    track_id, lat, lon, time NULL, segment INTEGER NOT NULL DEFAULT 0, import_id NULL)`.
  - All new points, recorded and imported, go there. Old points stay in `track_points`,
    and reads join both tables in `seq` order.
  - `segment` stops a `trkseg` break being drawn as a straight line across the gap.
  - `tracks.started`: the first point's time, or the import time when no point has a
    time.

**Ids.** An `opencpn:guid` that parses as a UUID is used as the id. Any other guid
string is turned into a UUIDv5 under a fixed Dhruva namespace, so importing the same file
twice gives the same ids and is caught as a duplicate. An item with no guid gets a fresh
UUIDv4.

**Duplicates** (my call; marks follow OpenCPN, research §2.2):
- **Mark:**
  - the same id at the same position (1e-6°) is skipped and counted;
  - the same id at another position gets a new id. With the same name it is renamed
    "<name>-Dup-2026-12-21", OpenCPN's form.
  - (Built, 2026-12-22: the moved-mark rule. A known id at a new position is skipped when
    a visible mark with that name, or with its `-Dup-` name, sits at the file's position.)
- **Route:** a known id gets a new id, as in OpenCPN. (Built, 2026-12-22: the same point
  count plus the same first and last point is skipped; otherwise it gets a new id.)
- **Track:**
  - a known id with the same point count and the same first and last point is skipped as
    a duplicate;
  - any other known id gets a new id. OpenCPN does not check tracks.
- A track with fewer than 2 points is skipped with a note, as OpenCPN does.
- Re-importing the same file adds nothing. (Built, 2026-12-22.)

**Import API.**
1. `gpx_preview(path) -> GpxPreview` lists:
   - the counts;
   - the names, with a duplicate flag per item;
   - the problems;
   - whole-file errors.
2. `gpx_import(path, selection) -> GpxImportReport` streams the file again and writes
   the selected items (see Locking). It reports what was imported, skipped and why.
   (Built, 2026-12-22: each skipped item has a `skip_reason`, also used for "no valid
   points" and "fewer than 2 points".)
- **Paths, not bytes.** Passing a 200 MB file as bytes would hold it in Dart and copy it
  into Rust twice. On a budget tablet that can OOM-kill the process that runs the alarms.
  - On Android the app copies the picker's content URI to a file in the app's cache
    folder and passes that path. Linux passes the chosen path.
  - The preview keeps only the summary, never the parsed items.
  - The cache copy is deleted after import or cancel, and on the next start.

**Locking** (my call, important):
- Parsing runs with no engine lock.
- A large track import must not hold `core` for seconds, because fixes and the anchor
  and MOB watches run under it.
- **A separate connection is not enough on its own.** SQLite in WAL mode allows only one
  writer at a time. While an import holds the write lock, writes made under `core` wait
  up to `BUSY_TIMEOUT` (5 s), and the tick and its GPS-loss timers wait with them. Those
  writes are track points, anchor arm and MOB saves.
- The rule, therefore:
  - The import writes through its own connection, in **chunks of at most 5,000 rows,
    each its own short transaction**, so the write lock is held for milliseconds at a
    time.
  - **Between chunks the import yields** for at least 50 ms (my call). SQLite's busy
    handler polls and is not a fair queue, so an import that re-takes the lock at once
    could starve a waiting write under `core` until its timeout. That write would be a
    track point, an anchor arm or a MOB save.
  - Rows carry an `import_id` and stay hidden from lists and the chart until the last
    chunk marks the import complete.
  - If the import fails, its hidden rows are deleted at once. If the app dies part way,
    they are deleted after the next start, **on a background thread, in chunks, after
    the anchor and MOB watches are restored and the tick runs**. They are never deleted
    inside `open`.
  - The user still sees an all-or-nothing import. (Built, 2026-12-22: an import of more
    than 5,000 parent rows is revealed in chunks, so a crash can leave part of an import
    visible; the rest is cleaned up at the next open.)
- `core` is taken only to send a `DataChanged` event at the end.
- **Test:** a 2,000,000-point import runs while a simulated MOB and an anchor watch
  tick:
  - no tick is delayed by more than 1 s;
  - an `arm_anchor` and a MOB save during the import both succeed;
  - listing, opening and deleting the imported track keep the same 1 s tick bound.

**Export API.**
- `gpx_export(selection, path)` writes GPX 1.1:
  - `creator="Dhruva <version>"`;
  - namespaces for GPX 1.1 and `xmlns:opencpn="http://www.opencpn.org"`, with that exact
    prefix, because OpenCPN matches the literal name;
  - `opencpn:guid` from the Dhruva id, and `sym`, `desc` and `time` when set;
  - times in UTC with `Z`;
  - coordinates with 8 decimals;
  - route points as `rtept` with their own guid;
  - each track segment as a `trkseg`;
  - children in the XSD's order (e.g. `time` before `name`, `sym` after `link`), since
    strict readers check it.
- Writing is streamed to a file (Linux: the chosen path; Android: a cache file handed
  to the share or save sheet). (Built, 2026-12-22: the engine writes a temp file in the
  cache. The app streams it (Android), or copies it to `<path>.part` and renames it
  over the chosen path (Linux). The part file has a unique name
  (`<path>.<random>.part`), so a user's own `.part` file is never touched. A failed copy
  removes the part file; an overwritten chosen file is then already empty, because the
  save dialog creates it empty.)
- (Built, 2026-12-22) The engine reads the marks for an export in pages of 1,000 by rowid,
  taking the second connection for one page at a time, so memory stays small however
  many marks there are (a test holds the peak under 12 MB for 100,000 marks). The pages
  run in rowid order (the order the marks were saved in), as before.
- An export of more than 2,000,000 track points warns that Dhruva itself would refuse
  the file, and offers to export track by track.
- The app saves it with the system file dialog (Linux) or the share/save sheet (Android).

**Never panic.**
- The reader returns errors only.
- A fuzz-style test feeds random bytes and cut-off files.
- Fixtures cover:
  - files written by OpenCPN, Garmin BaseCamp and OpenStreetMap;
  - GPX 1.0;
  - files with no namespace;
  - a billion-laughs file;
  - an XXE file;
  - a 200 MB synthetic track (`#[ignore]`d, run on demand);
  - a round trip: export, then import, gives the same items and ids.
- A file over a limit fails fast, without reading on.

### 2.6 App side

**Routes, Tracks and Marks pages.**
- An **Import GPX** button opens the file picker.
- **Export** works on a selection or on all.

**Import preview sheet.**
- Lists the counts, the names with check boxes, duplicates greyed with a reason, and
  problems, in plain words with the file name.
- Buttons: **Import** and **Cancel**.

**After import.**
- A short summary ("12 marks, 2 routes, 1 track imported; 3 points skipped — show").
- The chart offers "Show on chart", which zooms to the imported items.

**Sizes, colours and import from outside.**
- Both sizes: rows use `sheetRow`, buttons use `button`.
- Night mode: preview and report are red on black. Warnings need a warning colour per
  mode, so add a `warning` field to `DhruvaColors`. In Night it is a brighter red: red
  tones only, no white or amber.
- **Android "Open with" Dhruva** for `.gpx` files: an intent filter, so a file from email
  or chat opens the same preview (my call; small and expected).
- Android (built, 2026-12-22):
  - The filters sit on a no-display trampoline, `OpenFileActivity`. It hands the file to
    `MainActivity` with a one-time token, and a VIEW sent straight to `MainActivity` is
    ignored.
  - Only `content://` is accepted, never `file://`.
  - `MainActivity` opens the stream the moment the intent arrives, because the sender's
    read grant can lapse. The wait for it ends after 30 s, with an error that names the
    file, and a descriptor nobody took is closed in `onDestroy`.
  - A copy is refused above 1 GiB. Each copy goes in its own cache folder,
    `gpx-import/<uuid>/`.
- Past-MOB look (built, 2026-12-22): saved and imported `mob` / "Man Overboard" marks are
  an outlined pin in the warning colour, never the live MOB symbol.
- MOB heartbeat (built, 2026-12-22): the engine counts `tick_seq`. If the app sees no new
  tick for 10 s, it raises the MOB NOT MONITORED alarm, and sounds it again 2 minutes
  after a silence.
- Place by hand (built, 2026-12-22): pick the place on the chart. It is blocked while a
  dialog or the anchor alarm is up, and the strip says why.
- Marks on the chart (built, 2026-12-22, replaced the same day, see below): drawn only
  in view, at most 300, with labels from zoom 11.
- Marks, user decision (2026-12-22): only marks in view are loaded on the chart, and the
  Marks page pages and searches in the engine.
  - The chart asks `marks_in_view` for the view plus a small margin, once the view has
    rested for 250 ms and on `DataChanged`. An older reply is dropped. The app has no call
    for the full list.
  - The Marks page loads 100 at a time with a name search done in SQL. Routes page the
    same way, as summaries with no points; a route's points load when it is opened.
  - Export of "all marks" streams from the engine, not through Dart.
- The followed route is painted and tapped above the marks and their clusters (built,
  2026-12-22). Route points are never marks, so the engine does not pin them.
- Short screens (user decision, 2026-12-22): below 720 px of screen height every safety
  strip (MOB, anchor, monitor lost, GPS off, SIMULATOR) uses compact type and gaps, and
  the anchor Stop is its 56 px floor. The MOB strip's error, urgent lines and numbers
  never scroll. The smallest supported screen with every strip on is 360 × 640 portrait
  (user decision, 2026-12-22). Known limit: a phone in landscape (about 640 × 360)
  cannot fit every strip; a side-column layout is a separate issue.
- Clusters, user decision (2026-12-22): above 300 marks in view, the chart shows clusters,
  computed in the engine on a grid of screen cells (the cell size comes from the theme).
  A cell with one mark stays a mark. MOB marks are never clustered, and the followed
  route is drawn above the marks and their clusters. Tapping a cluster zooms to fit it. OpenCPN draws every mark with no cap and
  handles clutter with each mark's ScaMin; Dhruva clusters instead. Per-mark ScaMin is not
  in this PR (tracked as an issue).

---

## 3. Magnetic variation

### 3.1 Intent

Sailors steer by a magnetic compass, and pilot books and radio instructions give
magnetic bearings. Dhruva computes everything true. It should show bearings and courses
magnetic too, worked out offline from the World Magnetic Model.

### 3.2 Goals

- **A WMM in the engine.** Variation (declination) at any position and date, offline.
- **Display:** Bearings **True / Magnetic / Both** (decision 3: True by default).
  - It applies to COG, bearing to waypoint, route leg bearings, the cursor's range and
    bearing, and the MOB bearing.
  - Every bearing label carries °T or °M, whatever the setting (§3.6).
- **Show the variation itself:** at the boat (in the instrument strip, optional), at the
  cursor, and in Settings with the model name and its valid dates.
- **Safe at the edges:**
  - The model expires on 31 Dec 2029. In the polar blackout zone the model is not to be
    trusted.
  - Neither case may give a silent wrong number.
- **True stays the truth.** No alarm, route-following or arrival logic uses magnetic
  values. Magnetic is display only.

### 3.3 Non-goals (this stage)

- **Deviation** (the boat's own compass error). OpenCPN has none either.
- **Variation from NMEA** (RMC and HDG fields) and magnetic heading sensors. Boat data is
  on hold. When it comes, the order is OpenCPN's: sensor variation first, then WMM, then
  manual.
- **Comparing with the chart's `MAGVAR`** (S-57: `VALMAG`, `VALACM`, `RYRMGV`). It could
  warn of local anomalies or old charts, and is a later idea.
- **WMMHR** (degree 133). It is barely better globally (0.39° against 0.41°) and far
  larger. The reader is written so a later version could take it.
- **Magnetic output to an autopilot** (OpenCPN's `g_bMagneticAPB`). Boat data is on
  hold.

### 3.4 Approaches

| Approach | For | Against | |
|---|---|---|---|
| A. The `world_magnetic_model` crate (MIT/Apache, WMM2025, `no_std`) | Ready, has blackout zones and the error model | Coefficients are compiled in, so a new model means a new app release. Returns an **error** after expiry. f32 and `uom` types. | Rejected, but kept as a cross-check in tests |
| **B. Own small WMM in `dhruva-core` that reads NOAA's `WMM.COF`** | About 250 lines (degree 12, 90 rows). The bundled WMM2025 file is in the public domain. Users can drop in WMM2030 when NOAA publishes it, without an app update, as with OpenCPN's wmm_pi. We choose the expiry behaviour. | Ours to test, against NOAA's official test values | **Chosen** |
| C. Manual variation only, or the chart's compass rose | No model code | Wrong as soon as you sail off the chart's area or year | Rejected; manual kept as an override |

### 3.5 Engine side

**Model (`crates/dhruva-core/src/wmm.rs`).**
- Parses the `WMM.COF` format: header epoch and name, then `n m g h gdot hdot` rows, then
  the end lines. NOAA's format page and the zip are cited in the research notes.
- Computes the spherical-harmonic field from geodetic lat/lon, height (a parameter: the
  app always passes 0, sea level; NOAA's test rows also use 100 km) and a decimal year. It is f64 throughout. It returns:
  - `var_deg`, with **east positive**, as NOAA writes it;
  - the annual change;
  - the horizontal intensity `h_nt`;
  - `zone`: `Normal`, `Caution` (2000 ≤ H < 6000 nT) or `Blackout` (H < 2000 nT);
  - `uncertainty_deg` from NOAA's error model,
    σD = √(0.26² + (5417/H)²).

**Bundled file and drop-in file.**
- The bundled file is `WMM.COF` (WMM2025, from NOAA, public domain). It goes in at build
  time with `include_str!`, with a note that names its source.
- A user may add a newer `WMM.COF` with **Settings → Magnetic model → Load file**. It
  uses the file picker (Android users cannot reach the data folder), and Dhruva copies
  the file to its data folder.
- It is used if it parses, has degree 12 and finite values, and its epoch is **at or
  after** the bundled one. With an **equal** epoch the file wins. That covers an
  out-of-cycle fix such as WMM2015v2, which kept its epoch (2015.0). An older epoch is
  refused with a reason.
  - Settings shows the file's model name and its coefficient date (the header's third
    field), so the user can see which model is in use.
  - The user can remove the file to go back to the bundled model.
- A bad file is reported by name in Settings, and the bundled model is used.

**Date** (my call):
- The date is the engine clock, the same receive clock the alarms use, as a decimal
  year. Variation changes by about 0.1° a year, so ordinary clock skew does not matter.
- **A clock that is badly wrong does matter.** A tablet with no network may reset to
  1970 or 2000. So when the system date differs from the latest device fix's GPS date by
  more than 30 days, the GPS date is used.
- With no fix either, a date before the model's epoch is flagged like an expired model
  ("Device date looks wrong — magnetic values may be off"). It is never a silent wrong
  number.

**After expiry** (my call):
- Keep computing, extrapolating the secular variation as NOAA's own C code does when the
  user says "go on" (research §3.2).
- Set `expired: true`. The app shows a plain, non-alarm note wherever magnetic values
  show: "Magnetic model out of date (WMM-2025, valid to 31 Dec 2029). Add a newer
  WMM.COF in Settings."
- The `world_magnetic_model` crate's choice is to refuse. That would blank magnetic
  bearings mid-passage, which is worse for a sailor than a slowly degrading value with a
  warning.

**Blackout zone.**
- Magnetic values are shown as "—" with "Compass unreliable near the magnetic pole".
- In the caution zone the values show with a ⚠ and the note.

**Manual override.**
- Setting "Variation: Automatic (WMM) / Manual <value> E/W". The manual value is for a
  sailor who prefers the chart's compass rose.
- With manual set, the screen says "Manual variation" next to every magnetic value.

**API.**
- `Engine::variation_at(LatLon) -> Variation`.
- `Engine::magnetic_model() -> ModelInfo`: name, epoch, valid to, source (bundled /
  file), and the file error if any.
- `Fix` events, `FollowStatus` and MOB `Guidance` carry `var_deg` at the boat, so
  magnetic values are computed in Rust. The `api.rs` DTOs add the `*_mag_deg` fields;
  Dart only shows them.
- **Where variation is taken** (my call):
  - for bearings from the boat (COG, BTW, MOB bearing, pointer range and bearing): at the
    boat;
  - for route leg bearings in the route editor and route list: at each leg's start
    point.

**Naming rule** (my call, approved with the design; to be added to CLAUDE.md "Units and names"):
- `_deg` stays **degrees true**.
- Magnetic bearings end in `_mag_deg`.
- Variation is `var_deg`, east positive.
- Nothing magnetic is ever stored. Routes, marks and tracks stay true.

**Tests.**
- All 12 rows of NOAA's `WMM2025_TEST_VALUES.txt` (declination to 0.01°, H to 1 nT).
- Cross-check: a grid of points against `world_magnetic_model`, as a dev-dependency.
- The expiry flag on 2030-01-01.
- The blackout zone at a point near the north magnetic pole.
- Bad `.COF` files: truncated, wrong degree, NaN, an older epoch. Each is reported, and
  the bundled model is used. An equal-epoch file is used.
- Wrap-around: a magnetic bearing is always in 0–360.

### 3.6 App side

**Settings → Display.**
- **Bearings: True / Magnetic / Both.**
- The variation source (Automatic / Manual).
- A model line: "WMM-2025, valid to 31 Dec 2029", plus any error or expiry note.

**Labels.**
- Every bearing label carries °T or °M.
- With "Both", the instrument strip shows two lines in Comfortable, e.g. "247°T / 251°M".
- In Compact with "Both", the instrument number is the true value, and the magnetic
  value sits in the cell's small label line (e.g. "BTW °T · 251°M"). The instrument
  number stays at least 40 px in both sizes.

**Variation readout.**
- Long-press on the chart already drops a mark (`chart_screen.dart`), so it stays as it
  is.
- Desktop: the pointer readout (range and bearing from the boat) adds "Var 1°12′ W".
- Touch: tapping the position cell of the instrument strip opens the position panel,
  which shows the variation at the boat with the model's name.
- A mark's sheet also shows the variation at the mark.

**Night mode.**
- Notes and the ⚠ use the Night `warning` colour (red tones only) on black, with no
  white.

---

## 4. Order of work (for the plan)

My call. Each step ends usable and tested.

1. **Magnetic variation.** Small and pure, and MOB and route screens then show magnetic
   from the start.
2. **Man overboard.** Schema v3 lands here (waypoint `sym`, `note`, `created`;
   track `length_nm` and `points`), because MOB saves its marks as waypoints with `sym`
   `mob`, and `core` must stay short. Then the one Dart owner for the alarm service, the
   `SignalWatch` refactor, `mob.rs`, persistence and the app screens. This is the safety
   work, so it gets review before merge.
3. **GPX.** Schema v4 (`track_points2` with optional time, `segment` and `import_id`),
   the `dhruva-gpx` crate, then the import and export screens.

## 5. Left to the builder

- Exact DTO shapes, event fields and widget layout within the rules above.
- The international MOB symbol artwork: SVG, drawn for both sizes and all three colour
  modes.
- How Garmin and OpenCPN `sym` names map to Dhruva icons. A table in code; unknown names
  keep their text and draw as a circle.
- Whether `SignalWatch` is a struct inside each watch or a shared field in `Core`.
