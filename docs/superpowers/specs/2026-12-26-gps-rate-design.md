# GPS rate and running with the screen off — design

Date: 2026-12-26. Status: approved by the user (2026-12-26), every proposal as written.
Release 0 builds: the plain GPS source, the screen-off location service,
1 s on screen, 1 s on a MOB, 5 s otherwise, and the measured rate. The
modes (Racing / Coastal / Passage) follow as a 0.x feature. Issues #151
(speed and course), #152 (track and route following stop with the screen
off).

## Why

A sailor may run Dhruva on a phone all day, for days. Racing and close
quarters need a fix every second. A long passage needs far fewer: at
6 kn a boat moves 185 m a minute, and nothing nearby changes. On a
passage the screen is off most of the time, so the GPS becomes the main
battery cost, and a slower rate saves power. With the screen on, the
screen costs more than the GPS (Google's Navigation SDK guide).

Today:
- the app asks for no interval, so Android sends a fix every 2.5–5 s
  (`app/lib/gps/device_gps.dart:82–88`, plugin default 5000 ms);
- with the screen off or the app in the background, Android sends no
  fixes (or a few an hour on Android 8–9), except during a MOB, when the
  watch service runs (#152, not yet confirmed on a phone).

## What others do

| App | Screen off | Rate |
|---|---|---|
| OpenTracks (open source) | location service with a notification; no "all the time" permission | as fast as the GPS sends by default; user can pick 2 s – 15 min |
| OsmAnd | location service with a notification | 5 s by default; user picks 0 s – 5 min; keeps the GPS on up to 15 s |
| Strava, Komoot | keep recording, with a notification | not published |

None of them changes the rate by itself. All of them tell users to turn
off battery optimisation for the app, as phone makers' battery savers
kill these services.

## Proposal

### Who decides

The engine decides the rate it wants; the app only asks Android for it.
The engine gets the inputs it needs from the app (whether Dhruva is on screen) and
already knows the rest (MOB, route, speed). It sends the wanted interval
as an event; `DeviceGps` asks the location source for the new interval
when it changes (see "Which location source"). The rule is
safety logic (MOB), so it lives in Rust.

### Which location source (Android)

Use Android's plain GPS provider (`LocationManager.GPS_PROVIDER`), not a
fused one (user, 2026-12-26).

- Today the `geolocator` plugin uses Google's fused location service
  whenever Google Play services is on the phone
  (`geolocator_android` 5.3.1, `GeolocationManager.java:80`). In
  high-accuracy mode it mixes GPS, Wi-Fi, cell "along with various
  sensors" (Android battery guide). Google does not say how the
  accelerometer and gyroscope feed speed and bearing. That mixing is
  tuned for walking and driving, not a boat rolling in a seaway, and it
  may smooth on its own, under ours.
- The plain GPS provider gives the chip's own position, Doppler speed and
  course: one source, the same on every phone, with or without Play
  services (F-Droid phones), and no network. Our smoothing (#151) is then
  the only smoothing. OpenTracks does the same
  (`LOCATION_PROVIDER = LocationManager.GPS_PROVIDER`, `GpsManager.java:34`).
- The plugin cannot do this on Android 12 and up: its
  `forceLocationManager` option still picks Android's own fused provider
  first when there is one (`LocationManagerClient.java:78–96`). So
  Dhruva gets a small Kotlin location source of its own, next to the
  existing native code (`ChartDownloadService.kt`): `requestLocationUpdates`
  on `GPS_PROVIDER` with the interval the engine asks for, passing each
  fix's time, position, speed, bearing and accuracy to `DeviceGps`
  (`hasSpeed()`/`hasBearing()` false become unknown). `DeviceGps` keeps
  its job (permission, retry, the 0.3 kn course rule).
- Cost: a slower first fix (no Wi-Fi or cell help) and no fix indoors or
  below deck far from a window. Neither matters on deck. A first fix
  still comes from the GPS alone, offline.
- Linux keeps its current source.

### Where the modes apply

The mode applies on every device, on battery and on outside power:
phones, tablets, laptops and Linux or embedded boxes on the boat's 12 V
(user, 2026-12-26). A GPS that sets its own rate (a USB or NMEA receiver,
later) is not asked at all.

Later (not now): an advanced setting, "1 s on outside power", off by
default. When on, a device on a charger or on boat power asks for 1 s
whatever the mode. It needs the power source from the app (Android
`BatteryManager`, Linux `/sys/class/power_supply`; unknown counts as on
battery, so the mode's rate holds).

### Modes

One choice in GPS settings, in sailing words:

| Mode | Screen off | Meant for |
|---|---|---|
| Racing | 1 s | racing, harbour, close quarters |
| Coastal (default) | 5 s | day sailing along a coast |
| Passage | 20 s | long legs offshore |

Rules on top of the mode, in this order (the fastest one wins):
1. **MOB active:** 1 s, whatever the mode. On a press the engine asks
   for 1 s at once.
2. **Dhruva on screen** (the app is visible, not only the screen lit
   with another app): 1 s. The app tells the engine when it is shown or
   hidden; the engine decides. The screen costs more than the GPS, and the chart
   and instruments should update briskly (and #151's smoothing needs
   about one fix a second).
3. **Near the next waypoint** while following a route: 5 s when it is
   within 0.5 nm or 5 minutes at the current speed, so arrival and the
   turn to the next leg are on time.
4. Otherwise the mode's rate.

Android treats an interval as a wish. The engine measures the real time
between fixes and shows it on the GPS settings page ("a fix every 1.0 s"),
so a sailor can see what the phone does.

### Why 20 s for Passage, not minutes

- **MOB:** a press uses the last device fix if it is at most 30 s old
  (`MOB_FIX_MAX_AGE`, `crates/dhruva-engine/src/mob.rs:247–257`).
  Otherwise the mark waits, showing the last known position, until the
  next fix. Android treats the interval as a wish, so fixes asked for
  every 30 s can come 31–35 s apart, and a press just before the next fix
  would leave the mark waiting. 20 s keeps the last fix fresh with room
  for that. At 5 minutes the mark could be 0.5 nm off or arrive late.
- **GPS lost:** the MOB and anchor timers raise "GPS lost" after 30 s
  without a fix (`SIGNAL_TIMEOUT`, `crates/dhruva-engine/src/signal.rs:18`).
  The MOB forces 1 s, so this holds. If the phone ignored that and kept
  20 s, fixes would still come inside 30 s. Any watch running at a slower
  rate would need a timeout of at least 3 fixes.
- **Battery:** no test will give one number: every phone, chip and
  Android version differs, and screen, signal and temperature confound
  it (user, 2026-12-26). So the rate is chosen on what is known, not
  measured: fewer fixes never cost more, and OsmAnd keeps the GPS on up
  to 15 s, so real savings start above that. 20 s should save some on
  most phones; 1 or 5 minutes more, by an amount that varies by phone.

Slower Passage rates (1 min, 5 min) need a MOB rule for a stale fix
first (decision 2). The press already asks for 1 s at once, so the mark
waits only for the first fix after the press (seconds, not minutes);
the rule would move that fix back along the course by the speed times
the wait (dead reckoning), so the mark is where the press was.

### Running with the screen off (#152)

When a track records, a route is followed or a MOB is active, the app
runs a location service with a notification ("Dhruva is recording your
track"), the same kind the MOB watch uses (`app/lib/anchor/alarm_service.dart`).
The app starts it while open, so no "all the time" location permission
is needed. When none of these is on, nothing runs with the screen off,
and the GPS stops: no battery is used for a chart nobody looks at.

The service keeps its wake lock, never sets `stopWithTask` (the plugin
would stop the service at screen-off), and is not restarted by Android
when only a track or route needs it. If the app is swiped away, the
watchdog stops a GPS-only service, so no notification claims a recording
that no longer happens. A mode change (an alarm kind joins or leaves) is
one settings update, never a restart.

A short help line tells users to turn off battery optimisation for
Dhruva, as Strava, OsmAnd and others do.

### What does not change

- **Anchor watch:** runs only on a fixed Boat GPS, never the phone
  (CLAUDE.md); not affected.
- **Route following:** a waypoint also counts as reached when the boat
  passes it along the leg (`crates/dhruva-engine/src/follow.rs:156–157`),
  so a slow rate makes arrival late, never missed.
- **Track:** a point at most every 10 s or 10 m (`engine.rs:358–360`); at
  20 s the track is coarser, which is fine offshore.
- **Smoothing (#151):** works on time, so it is right at any rate.
- **Linux and embedded:** the mode applies, as on phones (see "Where
  the modes apply").

## Tests

Engine (Rust, written first):
1. Each mode with the screen off gives its rate; Dhruva on screen gives 1 s.
2. A MOB press gives 1 s at once, in every mode, and the rate stays 1 s
   until the MOB ends.
3. Near a waypoint (0.5 nm, or 5 minutes at the current speed) gives 5 s
   in Passage; leaving it goes back to 20 s.
4. Failure path: in Passage with the screen off, a MOB press with the
   last fix 19 s old places the mark at once; the GPS stops after the
   press, and "GPS lost" still sounds at 30 s.
5. Failure path: the phone sends Passage fixes 33 s apart (late). A MOB
   press just before the next fix leaves the mark waiting with the last
   known position, and the next fix fills it; the measured rate shows
   33 s.
6. The measured interval: uneven fixes give the median time between the
   last fixes; a gap does not break it.

App:
- The Kotlin GPS source: a unit test that it asks for `GPS_PROVIDER`
  (never a fused or network provider) at the engine's interval, and that
  a location without speed or bearing gives unknown values, not 0.
- `DeviceGps` asks for the new interval when the engine asks;
  a widget test for the mode choice and the measured rate, in Compact
  and Comfortable.
- The location service starts when a track records or a route is
  followed and stops when neither is on.

On a phone (by hand): the #152 check (track with the screen locked for
10 minutes), and that the measured rate follows the mode. No battery
test: the result would hold for one phone only.

## For the user to decide

1. **Modes:** Racing / Coastal / Passage with 1 s / 5 s / 20 s, Coastal
   the default? Or fewer (say, one "Save battery" switch)? The choice is
   new UI: design it with the ui-simplicity skill when it is built.
2. **Slower than 20 s:** 20 s stays under the 30 s MOB and GPS-lost
   limits with room for late fixes. Slower rates (1 min, 5 min) save
   more on most phones, but need the MOB dead-reckoning rule above and
   its failure-path tests. Proposed: 20 s now, slower rates with that
   rule as a later 0.x feature.
3. **Dhruva on screen = 1 s** in every mode (proposed), or the mode's
   rate.
4. **Release 0:** proposed to ship the location service (#152), screen
   on 1 s, MOB 1 s and the measured rate in Release 0, as #151 and #152
   are Sev 2, with 5 s (Coastal) whenever the screen is off. The modes would follow as a 0.x feature (a minor version).
5. **Notification text** for the location service.

Decided (user, 2026-12-26): the mode applies on every device, charger
or boat power included. A "1 s on outside power" switch can come later
as an advanced setting.

Decided (user, 2026-12-26): on Android, Dhruva reads the plain GPS
provider, not Google's fused location service.
