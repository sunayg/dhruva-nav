# Routing: a new way to find routes

Status: approved by Sunay, 2027-01-01. For 1.0.
Builds on `2026-12-22-routing-plugin-design.md` (called "routing design")
and `2026-12-29-simpler-routing-design.md`. Replaces the search in routing
design §5; the port of the classic isochrone search stays in the
repository as a test reference and is no longer shipped.

## 1. In short

Today Routing grows a front in every direction, one time step at a time,
and checks each small leg against the charts. On long trips it spends its
time on water the boat will never sail. The new method:

1. **Sketches** the whole trip from the wind and a small world land map.
2. **Reads the charts only along the sketch.** If the charts close the
   way, it draws another sketch.
3. **Finds the best route in that strip**, straightens it, and puts in the
   tacks and gybes.
4. **Checks every leg** exactly against the charts before showing it.

Decided by Sunay:
- 2026-12-31: look at the method as a whole; the new method goes in 1.0;
  tacks are drawn and checked too ("Yes build it too").
- 2026-12-31: the best route is the fastest one the boat's polar allows
  that stays under wind and wave limits **set for each boat**. If none
  does, say so and show where it goes over.
- Cyclone tracks: not now (issue #382).

## 2. What it must do

- One method for a harbour hop and an ocean crossing.
- **No leg is shown that the exact chart check did not pass.** The sketch
  and the land map are hints and never answer a safety question.
- **No leg is shown that the boat cannot sail as drawn** (§5).
- Works offline, without AI, and without any other plugin.
- Same inputs give the same route.

Not in this design: what to do past the end of the forecast (§9), shipping
lanes, several forecasts at once, cyclone tracks. No change to the plugin
API, the app, or other plugins.

## 3. What was measured

A throwaway program on Sunay's desktop, with the real CM93 set and made-up
wind. All legs passed the exact check.

| Trip | Today | New | Next leaving time |
|---|---|---|---|
| Harbour, 12 nm | 17 s | 1.2 s | 0.7 s |
| Mumbai coast, 142 nm | 200 s | 3.3 s | 0.5 s |
| Greek islands, 219 nm | not run | 24.5 s | 7.0 s |
| Mumbai to Muscat, 843 nm | not run | 14.7 s | 3.2 s |
| Mumbai to the Gulf, 1,131 nm | not run | 37.2 s | 3.2 s |
| Mumbai to Chennai, 1,457 nm | not run | 65.9 s | 13.8 s |

Peak memory 82.5 MiB. Some chart files may have been in the computer's
memory already. No phone has been timed; the guess is about 20 s for the
Mumbai coast and 7 min for Chennai.

On test charts with today's method: Muscat, Chennai and Hormuz gave up
after 15 minutes. Arrivals were within 0.4 % of today's where both found
a route, on both sides (worst: 8 minutes later in 36 hours).

## 4. The search

**Points in place and time.** A point is a place, an arrival time and
where it came from. The most promising point is always taken next: time so
far plus the least time still needed (distance over water at the boat's
top speed). From it the boat sails each heading it can hold.

**Each point has its own step length**, long at sea and short near land,
shoals and the two ends. Today one point near a rock makes the whole front
take short steps.

**One best point per small cell.** The cell is about half a step wide. A
later arrival at the same cell is dropped, because arriving sooner is
better. That is not true with strong tide, so where the current reaches
1 kn, one point is kept for each hour as well.

**Sketch.** Runs on a land map of 0.1° cells, finer on short trips, made
from Natural Earth's public-domain coast. The file ships in Routing and is
at most 2 MB.

**Can it be followed?** Before the fine search, the chart's safety mask is
read along the sketch only. Where water does not connect, those cells are
closed and a new sketch is drawn. This is what sent the Chennai trip round
Sri Lanka. If closing cells leaves no way at all, they open again and the
fine search decides, so a coarse cell cannot hide a real channel.

**Fine search.** The same search in a strip round the sketch. Chart blocks
are read when a leg first touches them, and kept for the next leaving
times and stops of the same job. If the best route runs along the edge of
the strip, or arrives clearly later than the sketch, the strip is widened.

More than 12 nm from land on the hint map, blocks are not read in
advance; the exact check still covers every leg there, and a failure
reads the charts round it and searches again.

**Straighten.** Corners that gain nothing are cut and points moved
sideways, only when the boat arrives sooner and the leg passes the same
checks.

## 5. Every leg can be sailed as drawn

The test program judged each leg by the wind at its start. If the wind
turned partway, the rest could point too close to the wind. The time
counted tacking, but the line stayed straight and the water to each side
was not checked. That was about 2 of 163 hours on the trip to the Gulf.

- A leg **ends where the wind stops allowing its heading**. The search
  goes on from there with headings the boat can hold.
- Where a stretch still has to go straight upwind or straight downwind,
  such as the last miles to a harbour, it becomes tacks or gybes: real
  legs, each inside the polar's range, each costing the boat's tacking or
  gybing time.
- The number of tacks follows the room there is. Wide water takes few long
  ones, a channel takes more short ones.
- **Each tack goes through the exact chart check.** If no set of tacks
  fits, that stretch is closed and the search goes again.
- **Each tack and gybe costs time in the search itself**, 1 minute unless
  the boat says otherwise. Without that the search tacks every few hundred
  metres, because turning looks free.
- A last pass sails the finished route in 5-minute slices with the same
  wind, current and boat model. Any slice outside the polar's range fails
  the route like a chart failure does.

Tried in the test program on test charts: Hormuz went from 17 slices the
boat could not sail to none, with the arrival half an hour sooner. A
strong tide trip went from 16 to none, arriving 9 minutes later in 13.5
hours. A straight line put up a 3 nm channel full of shoals became 16
checked tacks, all clear. Two things came out of it:
- In a steady beat it tacked about every 0.3 nm. With the turning cost, a
  25 nm beat went from 123 legs to 22.
- Ending legs at wind shifts filled the memory in strong tide. There the
  test program kept the old steps and put the tacks in afterwards. Step 4
  has to settle this.

Then on the real charts, with a steady 15 kn dead ahead and dead astern, in
Mumbai harbour, a Greek strait and the Dardanelles: all six searches gave
routes with 1 to 6 turns, every leg clear and sailable.

As a harder test the tacking step alone was handed one straight line from
start to end. Five of six came out clear, some with tacks cut short by the
chart. In the Greek strait the line crossed land, no tacks fitted, and the
test program **handed the bad line back**. The search itself never makes a
line across land, but a stretch where no tacks fit can happen. The real
version must then search again or say "no route" and why (§8, §11).

Motor boats have no such range and skip this. A sailing boat set to use
its motor may motor straight there, and that leg says so.

## 6. Limits for each boat

On the **Your boat** page, under the boat:

| Row | Starts at | Range |
|---|---|---|
| Most wind | 30 kn | 10 to 60 kn |
| Highest waves | 4 m | 0.5 to 15 m |

They belong to the chosen boat: change the boat and its own limits come
back. They stay in Routing's panel and storage. True wind is meant, from
the forecast, without gusts. The starting wave height is my proposal.

- The search first treats the limits as walls. Leaving later or going
  round are both found this way.
- **If no route stays under them**, it searches again, counting each hour
  over a limit as six. The result opens with, for example, "Over your
  limits for 4 h, up to 38 kn", and those legs look different on the
  chart. It is never shown as an ordinary route.
- Waves are held to the limit when the forecast has them. If it has none,
  the result says the wave limit was not checked. "Use waves" keeps
  its meaning: whether waves slow the boat.
- A limit is only as good as the forecast. The result carries the
  forecast's time, as today.

## 7. What the person sees

The flow, results, saving and stops stay as they are. Differences:

- Routes come much sooner, and long trips work.
- Two rows on Your boat, and the over-limit line (§6).
- **The isochrones cover less.** They are drawn from the arrival times the
  search has, which lie mostly toward the end point. They are still lines
  of equal time and are drawn live, but not a full fan round the start.
- "No route" names the reason: closed by the charts, forecast too short
  (and by how far), or it could not finish.

## 8. Fail safe

| When | Then |
|---|---|
| Charts are busy | Wait and ask again; never skip a check |
| A check gives no answer, or too few answers | Those legs count as closed |
| The exact check fails a leg | Close it and search again, at most 8 rounds, then "no route" with the place |
| No tacks fit a stretch | Close it and search again, as above; never hand back the line it could not sail |
| Charts change while it runs | Drop the kept blocks and check the whole route again |
| Memory limit reached | Stop and say so; an unchecked route is never offered |
| Cancel | Answers within a second, as today |
| Water with no depths | As the "Avoid unknown depth" switch says; the result marks it |

## 9. Asked separately

**After the forecast ends.** This design keeps today's rule: stop, and say
how far short. Average winds, drawn differently, can be added to the same
search without changing it. That question goes to Sunay next.

## 10. How it is built

All in dhruva-routing, in Rust.

- **New crate `crates/passage`**: land map, search, chart strip, straighten,
  tacks, last pass. It takes the same request, weather, hazards and control
  as `isochrone::run::route` and gives the same outcome, so `crates/trip`,
  stops, gates, leaving times, saving and the panel stay as they are.
- **Reused from `crates/isochrone`**: boat speed, sail changes, motor,
  currents, waves, efficiencies, weather interpolation, geodesy. A second
  model of the boat would drift from the first.
- **The classic search** stays for the golden tests and as a yardstick. It
  is not linked into the shipped plugin.
- **PR 6** (batching for the classic search) is closed unmerged.
- The test program `scratch-search` is not merged. Code is written fresh,
  test first; the program is a guide.

Steps, each its own review:
1. Crate, land map, points and cells; sketch on open water.
2. Chart strip, "can it be followed?", fine search, exact check.
3. Leg ends at wind shifts, tacks and gybes, last pass, straighten.
4. Tide, waiting at stops, gates, power boats, motor.
5. Limits per boat and the over-limit result.
6. Isochrones, progress, cancel, memory limit.
7. Switch `crates/trip` over; real charts, emulator, both UI sizes.

## 11. Must pass before release

- **Safety:** on 200 random trips on test charts with made-up rocks, no
  route touches a danger when re-checked by separate code. The same for
  the six real-chart trips.
- **Sailable:** in every one of those routes, every 5-minute slice is
  inside the polar's range. Hormuz, a beat up a channel and a run straight
  downwind are named tests, with a limit on the number of tacks.
- **Never a bad line:** the tacking step, given a line across land or a
  channel too narrow to tack in, gives no route and the reason. Nothing
  leaves the search unless the exact check and the last pass both passed
  on the very legs shown.
- **Time is honest:** the arrival is within 1 % of the last pass's.
- **As good as today:** never more than 1 % later than the classic search
  where both find a route.
- **Failure paths:** busy charts, short answers, charts changing, memory
  limit, cancel and a closed strait each have a test.
- **Limits:** the storm goes round under 30 kn; a trip with no way under
  the limit says so and shows where.
- **Speed:** on the desktop, no slower than §3 by more than half. On the
  Android emulator, the Mumbai coast within 30 s and Chennai within
  10 min.
- **Short trips stay short:** off Newport to 41°15.14′ N 071°18.46′ W, and
  the same with a stop at 41°10.00′ N 071°16.10′ W, on the Android
  emulator, from a clean start and again after other searches. The classic
  search in alpha.9 took 45 s and 41 s from a clean start, but once ran
  over 5 minutes without finishing. The cause is not known; the computer
  was busier then.
- **Memory:** inside the plugin's 256 MiB, weather included.

## 12. Known risks

- **Strong tide** is the least settled part. Hourly points cost memory;
  step 4 has its own tests in a tidal strait.
- **Phone speed** is a guess until step 7. If it misses, the search first
  uses fewer headings, never fewer checks.
- **The method finds a very good route, not a proven best one.** The same
  is true of the classic search.

## Added on 1 January 2027: the downwind limit (#293)

Asked for by the owner: each boat has a limit downwind, and where the route
must go beyond it, that section is motored.

- **Downwind limit** is on the boat's page, 120° to 180°, 160° at first.
- Where the first search under sail finds no way, a motor boat's way is
  looked for. None: "no way" at once. One: the boat sails, tacks or gybes
  each part of it that it can and motors the rest. All of it is proved again.
- With **Use motor** off the boat never motors, as not every boat has one. If
  only the motor gets through, the result says so, where, and what to change.
- Between two tacks or gybes a boat sails at least half as far as it would in
  the time a turn takes, and never under 46 m.

Numbers and reasons are in dhruva-routing, `docs/DECISIONS.md`.
