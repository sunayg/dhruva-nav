# Navigation basics (stage 3): design

Date: 2026-12-21.
Status: draft for approval. Written while the user was away; nothing is built yet.
Builds on: `2026-12-19-dhruva-nav-design.md`, §8 stage 3.
Research, with sources: `2026-12-21-navigation-basics-research-notes.md`.

This covers three features: **man overboard (MOB)**, **GPX import and export**, and
**magnetic variation**.

Decisions marked **(my call)** were made by the designer without the user and can be
changed at review. Everything else follows from CLAUDE.md, the main design, or the code
as it stands.

## Open questions for the user

1. **How MOB starts: one tap or a short hold?**
   - The main design says "one tap". OpenCPN starts MOB on a single key or button press.
   - Commercial plotters ask for a hold: Garmin 1 s, the Raymarine remote 2 s, B&G 3 s.
   - US Sailing tells the navigator to "push it and hold it for the required time".
   - Cruisers Forum users report pressing OpenCPN's MOB by accident (research §1.1–1.3).
   - *My view:* **hold for 1 second on touch screens**, with a ring that fills while you
     hold. Keep **Ctrl+Space as a single press on desktop**, where a two-key chord is
     already deliberate and matches OpenCPN. Do you want a hold, and if so, how long?
2. **May any device mark MOB, or only the Boat GPS?**
   - The anchor alarm refuses every device but the Boat GPS. A drifting deck phone would
     cause false drag alarms.
   - MOB is different. The person who sees the fall marks it on whatever device is in
     their hand, and a refusal would be the worst possible answer.
   - *My view:* **any device may mark MOB, and the engine never refuses the press.**
   - Today every device runs its own engine. Once clients connect to the Boat GPS engine,
     a client's MOB press goes to that engine. The mark then uses the client's own fix if
     it is fresh, and the boat's fix if not.
   - Agree?
3. **Should Dhruva show bearings true or magnetic out of the box?**
   - *My view:* **default true.** This matches charts, OpenCPN, and every bearing the
     engine computes. Magnetic is one setting away, with "Both" as an option.
   - Small-boat sailors who steer by a hand-bearing compass may prefer magnetic as the
     default.
4. **Should MOB start a track?**
   - The French OpenCPN MOB guide advises recording a track during a MOB.
   - *My view:* **yes.** If no track is recording, MOB starts one named
     "MOB 2026-12-21 14:03Z", which helps the search pattern and any later report. It is
     an ordinary track afterwards.
   - Say no if you would rather tracks only start by hand.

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

- **The press is never refused.** Any device, with or without a fix, with or without a
  working database.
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
- `source` (`Device` / `Simulator`).

**Where the mark comes from** (my call):

| Case | What happens |
|---|---|
| A device fix arrived in the last 30 s | Use it. Device fixes are always preferred, also while the simulator runs: the anchor rule that "a forgotten simulator never hides the real boat". |
| Else, the simulator runs and no device fix has arrived since it started (land testing) | Use the simulator fix. The mark is shown as SIMULATED. |
| Else | `pos` is **pending** and filled from the next usable fix. The last known fix, if any, is kept as `last_known` with its age. The app shows it as "last known position, 6 min old", never as the mark. |

OpenCPN silently drops the mark at the stale position (research §1.1); this replaces
that.

**Fixes for guidance** follow the anchor-watch path. Every device fix reaches the MOB
watch. Simulator fixes reach it only until the first device fix since the MOB. Guidance
gives:
- `distance_nm` and `bearing_deg` (true) from the boat to the target;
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
- `Active { marks, target, guidance: Option<Guidance>, alarm: MobAlarm, silenced: bool, save_error }`
- `MobAlarm` is one of:
  - `Sounding` (the press);
  - `GpsLost { since }`;
  - `PoorAccuracy { accuracy_m }`;
  - `None`, once silenced and the GPS is fine.

**Silence** (`silence_mob`):
- stops the press alarm;
- `GpsLost` and `PoorAccuracy` raised **after** the silence sound again, then can be
  silenced again;
- holds the GPS alarm until a good fix, as the anchor watch does.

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
- **The press is never held back by the save.** The watch goes active in memory first.
  If the save fails, `save_error` is set; the app shows it in the MOB strip ("MOB NOT
  SAVED — will be lost if Dhruva closes") and the engine retries on each tick.
- This is the reverse of `arm_anchor`, which saves first and refuses on failure. The
  break is deliberate: refusing a MOB is never safer.

**Restore on `open`:**
- The MOB is active again with the same marks, `pressed_at` and silence state.
- **Kill before Silence:** the alarm sounds again.
- **Kill after Silence:** the MOB screen comes back without sound, with a note
  "Restored after restart".
- The GPS timers start from `open`.
- **Unreadable setting** (my call, fail safe):
  - The setting is kept, as with the anchor.
  - The engine goes to `Active` with no marks and the alarm `Sounding`.
  - `mob_restore_error` is set and the strip says "MOB STATE LOST ON RESTART — mark again
    if still needed".
  - An unreadable MOB must never come back as silence.

**Clear** (`clear_mob`):
- deletes the setting first. If that fails, the MOB stays active (same rule as
  `disarm_anchor`) and the error is returned;
- saves each mark as an ordinary waypoint "MOB 1 14:03Z" (sym `mob`; see §2 for `sym`),
  so the positions are kept for the log (my call);
- after the clear, a route that was active before the MOB is offered again (below).

**Track:** see open question 4. If on, `mark_mob` starts a track when none is recording.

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
    anchor as today.
- **Boat GPS rule:** see open question 2. Today MOB needs no Boat GPS.
- **AI and MCP (stage 6):** read only. No tool to mark, silence, move or clear. Marking
  from AI is ruled out too: a false MOB at sea is dangerous.

#### App side

**MOB button.**
- A round red button with the international MOB symbol, always on the chart screen, in
  `MapButtons`.
- Sizes come from `DhruvaSizes`; add `mobButton` for both densities: at least 48 px
  Comfortable and 40 px Compact.
- It never folds into a menu.
- Press-and-hold (open question 1) with a filling ring.
- Desktop: Ctrl+Space.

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
- `AlarmService` (the location foreground service) runs while a MOB is active, as while
  the anchor is armed. So the screen-off alarm and GPS keep going.
- The notification says "Man overboard — tap to open".

**Linux.**
- As for the anchor, the alarm only sounds while the app is open.
- The MOB strip shows this once.

**Both sizes.**
- Every element reads its size from the theme.
- Widget tests run the MOB screen and strip in Compact and Comfortable, also as Linux.

**Night mode.**
- The MOB screen is red on black, with no white, as the anchor alarm screen is.
- Day and dusk use white on red.

#### Failure and safety: tests needed (failure paths first)

- Press with no fix: pending, then filled from the next good fix. A poor first fix
  (> 100 m) does not fill it.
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
- A tick panic does not stop MOB ticks (the existing `catch_unwind`).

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
  complete items are offered, with a problem "file ends early after track 2".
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
| File | 256 MiB |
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
| `rte` name, `rtept`s | `Route` | Points as above |
| `trk` name, `trkseg`, `trkpt` lat/lon, time | `Track` | See below |
| `ele`, `magvar`, `hdop`, fix fields, `link`, `gpxx:*`, `gpxtpx:*` | – | |

**Store changes** (schema v3, a migration):
- `waypoints`: add `sym TEXT`, `note TEXT`, `created TEXT` (nullable).
- `track_points.time` becomes **nullable** (my call). GPX times are optional and Dhruva
  must not make them up. `TrackPoint.time` becomes `Option<DateTime<Utc>>`. The track
  recorder always sets it.
- `track_points`: add `segment INTEGER NOT NULL DEFAULT 0`, so a `trkseg` break is not
  drawn as a straight line across the gap. A recorded track resumed after a restart
  could use it too.
- `tracks.started`: the first point's time, or the import time when none has a time.

**Duplicates** (as OpenCPN, research §2.2):
- The same id at the same position (1e-6°) is skipped and counted.
- The same id at another position gets a new id. With the same name it is named
  "<name> (import 2026-12-21)".
- A route or track with a known id gets a new id.

**Import API.**
1. `gpx_preview(file_name, bytes) -> GpxPreview` lists:
   - the counts;
   - the names, with a duplicate flag per item;
   - the problems;
   - whole-file errors.
2. `gpx_import(file_name, bytes, selection) -> GpxImportReport` writes the selected
   items in **one transaction**. It reports what was imported, skipped and why.
- The app passes **bytes**, not a path. Android's file picker returns content URIs.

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
  - Rows carry an `import_id` and stay hidden from lists and the chart until the last
    chunk marks the import complete.
  - If the import fails or the app dies part way, the hidden rows are deleted. This
    happens at once on failure, or on the next `open`.
  - The user still sees an all-or-nothing import.
- `core` is taken only to send a `DataChanged` event at the end.
- **Test:** a 2,000,000-point import runs while a simulated MOB and an anchor watch
  tick, and no tick is delayed by more than 1 s.

**Export API.**
- `gpx_export(selection) -> bytes` writes GPX 1.1:
  - `creator="Dhruva <version>"`;
  - namespaces for GPX 1.1 and `xmlns:opencpn="http://www.opencpn.org"`, with that exact
    prefix, because OpenCPN matches the literal name;
  - `opencpn:guid` from the Dhruva id, and `sym`, `desc` and `time` when set;
  - times in UTC with `Z`;
  - coordinates with 8 decimals;
  - route points as `rtept` with their own guid;
  - each track segment as a `trkseg`.
- Writing is streamed into a buffer.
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
  - a 200 MB synthetic track (`#[ignore]`d, run on demand).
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
  mode, so add a `warning` field to `DhruvaColors`, with no white in Night.
- **Android "Open with" Dhruva** for `.gpx` files: an intent filter, so a file from email
  or chat opens the same preview (my call; small and expected).

---

## 3. Magnetic variation

### 3.1 Intent

Sailors steer by a magnetic compass, and pilot books and radio instructions give
magnetic bearings. Dhruva computes everything true. It should show bearings and courses
magnetic too, worked out offline from the World Magnetic Model.

### 3.2 Goals

- **A WMM in the engine.** Variation (declination) at any position and date, offline.
- **Display:** Bearings **True / Magnetic / Both** (open question 3).
  - It applies to COG, bearing to waypoint, route leg bearings, the cursor's range and
    bearing, and the MOB bearing.
  - Magnetic values are marked °M and true °T whenever "Both" is on or the setting is
    Magnetic.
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
- Computes the spherical-harmonic field from geodetic lat/lon, height 0 (sea level) and a
  decimal year. It is f64 throughout. It returns:
  - `var_deg`, with **east positive**, as NOAA writes it;
  - the annual change;
  - the horizontal intensity `h_nt`;
  - `zone`: `Normal`, `Caution` (2000 ≤ H < 6000 nT) or `Blackout` (H < 2000 nT);
  - `uncertainty_deg` from NOAA's error model,
    σD = √(0.26² + (5417/H)²).

**Bundled file and drop-in file.**
- The bundled file is `WMM.COF` (WMM2025, from NOAA, public domain). It goes in at build
  time with `include_str!`, with a note that names its source.
- A user may put a newer `WMM.COF` in the data folder.
- It is used if it parses and has degree 12 and finite values.
  - Do not compare epochs. An out-of-cycle fix such as WMM2015v2 kept its epoch (2015.0),
    and an epoch check would reject exactly that case.
  - Settings shows the file's model name and its coefficient date (the header's third
    field), so the user can see which model is in use.
  - The user can remove the file to go back to the bundled model.
- A bad file is reported by name in Settings, and the bundled model is used.

**Date** (my call):
- The date is the engine clock, the same receive clock the alarms use, as a decimal
  year.
- GPS time is not used. Variation changes by about 0.1° a year, so clock skew does not
  matter here. One clock in the engine keeps it simple.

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
- `Fix` events and `FollowStatus` carry `var_deg` at the boat, so magnetic values are
  computed in Rust. The `api.rs` DTOs add the `*_mag_deg` fields; Dart only shows them.

**Naming rule** (my call; add to CLAUDE.md "Units and names" when approved):
- `_deg` stays **degrees true**.
- Magnetic bearings end in `_mag_deg`.
- Variation is `var_deg`, east positive.
- Nothing magnetic is ever stored. Routes, marks and tracks stay true.

**Tests.**
- All 12 rows of NOAA's `WMM2025_TEST_VALUES.txt` (declination to 0.01°, H to 1 nT).
- Cross-check: a grid of points against `world_magnetic_model`, as a dev-dependency.
- The expiry flag on 2030-01-01.
- The blackout zone at a point near the north magnetic pole.
- Bad `.COF` files: truncated, wrong degree, NaN, older epoch. Each is reported, and the
  bundled model is used.
- Wrap-around: a magnetic bearing is always in 0–360.

### 3.6 App side

**Settings → Display.**
- **Bearings: True / Magnetic / Both.**
- The variation source (Automatic / Manual).
- A model line: "WMM-2025, valid to 31 Dec 2029", plus any error or expiry note.

**Labels.**
- Every bearing label carries °T or °M.
- With "Both", the instrument strip shows two lines in Comfortable, e.g. "247°T / 251°M".
- In Compact the strip shows the chosen one, and the other appears on tap. The
  instrument number stays at least 40 px in both sizes.

**Variation readout.**
- Long-press on the chart shows "Var 1°12′ W (2026)" with the cursor's range and
  bearing.

**Night mode.**
- Notes and the ⚠ are red-amber on black, with no white.

---

## 4. Order of work (for the plan)

My call. Each step ends usable and tested.

1. **Magnetic variation.** Small and pure, and MOB and route screens then show magnetic
   from the start.
2. **Man overboard.** The schema v3 waypoint columns (`sym`, `note`, `created`) land
   here, because MOB saves its marks as waypoints with `sym` `mob`. Then the
   `SignalWatch` refactor, `mob.rs`, persistence and the app screens. This is the safety
   work, so it gets review before merge.
3. **GPX.** The rest of the store changes (nullable track time, `segment`, `import_id`),
   the `dhruva-gpx` crate, then the import and export screens.

## 5. Left to the builder

- Exact DTO shapes, event fields and widget layout within the rules above.
- The international MOB symbol artwork: SVG, drawn for both sizes and all three colour
  modes.
- How Garmin and OpenCPN `sym` names map to Dhruva icons. A table in code; unknown names
  keep their text and draw as a circle.
- Whether `SignalWatch` is a struct inside each watch or a shared field in `Core`.
