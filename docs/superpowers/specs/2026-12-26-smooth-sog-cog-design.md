# Smooth speed and course on screen — design

Date: 2026-12-26. Status: draft, waiting for the user. Issue #151
(Sev 2, Release 0).

## The problem

On the water with a phone GPS, SOG and COG on screen jump around. The
engine shows each fix's raw `sog_kn` and `cog_deg`
(`crates/dhruva-engine/src/position.rs`); nothing smooths them. Phone
speed and course are Doppler values from the GPS chip. They are noisy from
fix to fix, and the course is close to random at low speed. The app drops
the course below 0.3 kn per fix (`app/lib/gps/device_gps.dart:47,158`),
but the course still flickers at 0.3 to 1 kn, and SOG is never smoothed.

## How often the phone sends a fix

Kinetic Skipper gets 1 fix a second on the watch. Dhruva gets far fewer
today. The app asks for fixes with a plain `LocationSettings`
(`app/lib/gps/device_gps.dart:82–88`), which sends no interval. The
Android plugin then uses 5000 ms (`geolocator_android` 5.3.1,
`LocationOptions.java:66`):
- Android 13 and up: at most 1 fix every 5 s
  (`FusedLocationClient.java:106–107`, interval and minimum both 5 s);
- older Android: every 5 s, sometimes every 2.5 s (`:125–126`).

So on screen speed and course jump once every few seconds, and a 4 s
average would have almost nothing to average. The average works on time,
not fix count (below), so it gives the same lag at any rate. The rate to
ask for is **open** (user, 2026-12-26: balance battery against real need;
no need for 1 s when only looking at the chart). What is known so far:
- No device reports its top rate to an app. Android's
  `GnssCapabilities` only says yes/no to features; gpsd reports
  `cycle`/`mincycle`, but that is for NMEA later. The way to know is to
  ask and time the fixes that arrive.
- Google's Navigation SDK guide says the screen is the main battery
  cost of a navigation app, location updates less so.
- The GNSS chip already duty-cycles within each second, so 5 s may save
  less than it seems. No measured 1 s vs 5 s figure was found.
- 5 s at 6 kn moves the boat icon about 15 m per jump.

Options:
1. 1 s always while the app runs.
2. 1 s while moving (smoothed SOG over 0.5 kn), following a route or in
   a MOB; 5 s at rest. The rule would live in the engine, which tells
   the app the rate to ask for.
3. A setting.

Before choosing: measure on a real phone, screen on, one hour at 1 s and
one at 5 s, and compare the battery used.

## What others do

**Kinetic Skipper** (the Zepp watch app, `sensors/motion-calculator.js`,
`utils/smoothing.js`):
- Zepp gives positions only, with no Doppler speed. So SOG and COG come
  from a 5 s chord: the distance and bearing from the fix 5 s back to the
  newest one. Then a per-fix EMA with weight 0.5 (lines 29–35, 100–105).
  The total lag is about 4 s.
- Course uses a circular EMA: it averages cos and sin, so 359° and 1°
  give 0° (`utils/smoothing.js:23–50`).
- Below 0.8 kn chord speed the course is held: the last value stays and
  is not updated (line 36, 102–105).
- The history restarts after a gap over 120 s, or a fix-to-fix jump over
  80 kt (a GNSS jump at start-up, commit 04ed582).
- The 20 s time constant in `common/shift-engine.js` (`SMOOTH_MS`) smooths
  the lift/header *shift*, not the speed and course on screen. Its tack
  detector compares the course with the course 20 s ago and needs 3
  readings in a row to reject GPS spikes. That idea is used below.
- What worked (commit 9f71da0): measuring over a few seconds instead of
  per fix fixed the noise. Gates fixed tactics, not display.

**OpenCPN** (OpenCPN/OpenCPN at commit `107c4b28`):
- "Filter NMEA course and speed data. Filter period: N"
  (`gui/src/connections_dlg.cpp:815–848`). It is **off** by default
  (`model/src/config_vars.cpp:52`). The period defaults to 1
  (`config_vars.cpp:159`) and is held to 1–60
  (`gui/src/navutil.cpp:322–324`, `gui/include/gui/navutil.h:63`).
- `MyFrame::FilterCogSog` (`gui/src/ocpn_frame.cpp:6429–6491`, called at
  `:5169`) is a plain mean over the last N **samples**, not seconds: one
  per message, so it assumes 1 Hz.
- Course wrap: each old value is moved ±360° to sit within 180° of the
  newest one, then the mean is taken (`:6443–6461`). It is not a vector
  mean. SOG is a plain mean.
- Low speed: COG is dropped when SOG ≤ 0.05 kn
  (`model/src/comm_decoder.cpp:90`, `model/src/comm_bridge.cpp:1111`) and
  is not shown in the status bar under the same rule
  (`ocpn_frame.cpp:5227`).
- A separate 15 s course average serves course-up only
  (`config_vars.cpp:158`, `ocpn_frame.cpp:4990–5020`).
- The filter overwrites the global `gCog` and `gSog`, so everything
  downstream uses the filtered values. Dhruva does not do that.

## Proposal

### Method

A time-based exponential average in a new engine module,
`crates/dhruva-engine/src/motion.rs`. For each fix, with `dt` the time
since the last one:

    k = 1 - exp(-dt / tau)

- **SOG:** `sog = sog + k * (raw_sog - sog)`.
- **COG:** average the velocity vector, not the angle:
  `vx += k * (raw_sog * sin(cog) - vx)`, and the same for `vy` with cos.
  The course shown is `atan2(vx, vy)`, from 0 to 360. This handles 359/1
  (the vectors average to north). Slow, noisy courses count for less than
  fast ones. If a fix has a course but no speed, it counts as 1 kn.
- The weight comes from time, not from a fix count, so 1 Hz, 5 Hz or
  uneven phone fixes all give the same lag. This fixes OpenCPN's weak
  point.

### Time constant

`tau = 4 s` by default. At 1 Hz it cuts fix-to-fix noise by about 2.8×:
a course that jumps ±20° shows about ±7°. It is close to Kinetic Skipper's
display lag, which worked on the water. 20 s would lag badly on a tack.

### Fast turns (lag against noise)

On a turn at rate r, the average runs about `r × tau` behind: a tack at
9°/s shows about 36° behind mid-turn. Afterwards it closes the gap by
63% every 4 s. To cut that tail, borrow Kinetic Skipper's 3-reading rule:

- If the raw course is more than 30° from the shown course on **3 fixes
  in a row**, the boat is turning. Use `tau = 1 s` until the shown course
  is within 10° of the raw course, then go back to 4 s.
- One wild fix never triggers it, so ±20° noise does not.

### Low speed

Rule on the **smoothed** SOG, with a gap so it does not flicker:
- below 0.5 kn: COG is `None` (shown as "--");
- it comes back above 0.8 kn;
- in between it keeps its last state.

The vector average keeps running while blank, so the course is right when
it comes back. SOG is always shown.

The boat icon rotates by `cog ?? 0` (`app/lib/map/overlays.dart:46`), so a
blank course turns the icon to north. Keep the icon at its last course
instead (a small app change; the engine sends the last course it showed).

### Restarts

The average starts fresh (from the next fix's raw values) when:
- the gap since the last fix is over 10 s, or `dt` is zero or negative;
- the simulator starts or stops (`Engine::set_simulator`), so simulator
  and device values never mix.

Simulator fixes go through the same average as device fixes (CLAUDE.md).
Its values do not change, so the average equals them.

### What uses which values

| Use | Values |
|---|---|
| Instrument strip SOG and COG, magnetic COG, boat icon | smoothed |
| Anchor watch | raw fixes (position only) |
| MOB mark and MOB track | raw fixes |
| Route following (next point, arrival, XTE, BTW, DTW) | raw fixes (position only) |
| Track recording | raw fixes |
| Route ETA | raw today; see decision 1 |
| MOB guidance (course relative to the target) | raw today; see decision 2 |

`PositionFix` is not changed. The state of the average lives in `Core`
and is updated in the display branch of `handle_fix`
(`crates/dhruva-engine/src/engine.rs:7301–7306`). `EngineEvent::Fix`
gains a small `Motion { sog_kn: Option<f64>, cog_deg: Option<f64> }`
next to the raw fix; the bridge (`app/rust/src/api.rs`) passes it to Dart,
and the app shows it. The magnetic course is worked out from the smoothed
true course. No safety logic reads `Motion`.

The Dart rule in `device_gps.dart` (no course below 0.3 kn, because
Android reports heading 0 when it has no bearing) stays: it cleans the
input. The display rule lives in the engine.

### Setting

Not a setting in Release 0. `tau` is a field of the average, so a setting
can be added later if testers ask (Off / Light 2 s / Normal 4 s /
Heavy 8 s). This keeps the GPS settings page as it is.

## Comparison

| | Kinetic Skipper | OpenCPN | Proposal |
|---|---|---|---|
| Input | positions (no Doppler) | device SOG/COG | device SOG/COG |
| SOG | 5 s chord, EMA 0.5 per fix | mean of N samples | EMA, tau 4 s |
| COG | circular EMA (cos/sin) | mean after ±360 unwrap | EMA of the velocity vector |
| Window | ≈4 s lag, fixed | off; N = 1–60 samples, user set | 4 s, fixed |
| Uneven fix rate | chord uses time | assumes 1 Hz | weight from time |
| Low speed | hold course < 0.8 kn | drop COG ≤ 0.05 kn | "--" < 0.5 kn, back > 0.8 kn |
| Fast turn | lag accepted on display | lag accepted | 1 s catch-up after 3 fixes > 30° off |
| Who uses it | everything | everything (global) | display only |
| Setting | no | yes | no (later, if asked) |

## Tests (written first, in `motion.rs` and `tests/engine.rs`)

Seeded noise, 1 Hz unless said:
1. **Noisy steady course:** 6 kn on 090° with ±20° course noise and
   ±0.5 kn speed noise for 5 min. After the first 10 s the shown course
   stays within 10° of 090°, and its fix-to-fix change is under a third
   of the raw one. SOG stays within 0.3 kn of 6.
2. **359/1 wrap:** raw courses alternate 358°, 2°, 359°, 1°. The shown
   course stays within 3° of 0°, never near 180°.
3. **A stop:** 5 kn, then down to 0 over 10 s, then 2 min at rest with
   random courses. COG goes to `None` once smoothed SOG is under 0.5 kn
   and stays `None`; SOG goes to about 0. Speeding up again: COG comes
   back only above 0.8 kn.
4. **A tack:** 6 kn on 045°, turn to 315° at 9°/s, with ±10° noise. The
   shown course is within 10° of 315° no later than 5 s after the turn
   ends. On a steady course with noise the catch-up never triggers.
5. **Uneven rate:** the same run at 1 Hz and at 5 Hz gives the same shown
   course within 2° at each second.
6. **Gap and source:** a 15 s gap starts fresh from the next fix. Starting
   or stopping the simulator starts fresh. A simulator run shows exactly
   its set SOG and COG.
7. **Raw stays raw:** with noisy fixes, the anchor watch, MOB marks, the
   follower and the track get the same raw fixes as before (the existing
   tests stay green; one new check that `EngineEvent::Fix.fix` is the raw
   fix).
8. Bad input: NaN or out-of-range values do not feed the average; it
   never panics.

App: a widget test that the instrument strip shows `Motion` values, in
Compact and Comfortable, and a unit test that the Android position stream
asks for the chosen interval.

## For the user to decide

1. **Route ETA** uses the raw SOG (`crates/dhruva-engine/src/follow.rs:178`),
   so it will keep jumping. It is a display number. Proposal: use the
   smoothed SOG for ETA; route following itself does not change.
2. **MOB guidance** shows the target's bearing relative to the course
   (`app/lib/mob/mob_text.dart:91–93`, from raw values in
   `crates/dhruva-engine/src/mob.rs:374–375`). That number will stay
   twitchy when it matters most. Proposal: the MOB mark and track stay
   raw; guidance shows the smoothed course, which the 1 s catch-up keeps
   close on a turn back. Or keep it raw, as the issue says.
3. **Low speed:** "--" (proposed) or the last course greyed out.
4. **Setting:** none for Release 0 (proposed), or a smoothing choice in
   GPS settings now.
5. **Fix rate:** see "How often the phone sends a fix"; measure first.
6. **Time constant:** 4 s (proposed). Shorter is livelier, longer is
   calmer.

Out of scope: speed and course worked out from positions for sources
that send none (some Linux GPS). That would use Kinetic Skipper's chord
and can follow later.
