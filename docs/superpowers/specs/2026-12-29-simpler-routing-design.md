<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Simpler routing: design

Status: the prototype was approved for 1.0 on 2026-12-29 ("Yes, build it").
Prototype: `2026-12-29-simpler-routing-mocks.html`; where this text says
nothing, it decides look and wording. This replaces §8 (UI) of
`2026-12-22-routing-plugin-design.md`. The search itself does not change.

## 0. Intent

Today a new user must own a polar file, fill a long form and read a dense
result. After this: tap a place, Find route, Save. Three more needs, in the
user's words: leave on any day and to the minute; "should not depend on
weather plugin being open at the same time"; "able to compare multiple
computed routes".

Goals: a first route with no file and no settings; one panel; the result
says at once when you arrive and whether the way was checked.

Not goals: fuel, cyclones, routing round weather other than wind, waves and
current, AI, following a route by itself.

A failure even if it works: a route that looks checked when it was not; the
word "Weather" as another plugin's name anywhere in Routing; a button in the
app that is about routing.

## 1. Rules

- The app gets general blocks any plugin can use. No app code or text knows
  about routing. Routing names no other plugin.
- **The plugin API's shapes do not change** (stays 0.2.0). New are one
  reserved press name and some display hints. With every hint ignored the
  panel still makes sense.
- Routing never follows a route or changes the active one. It proposes a
  draft; a person approves it, then follows it from Routes.
- "Not for primary navigation" is said with every result.
- Both sizes, Day, Dusk and Night, 360 px wide and up. No safety strip hides.

## 2. The flow

1. Tap a place (or a mark) on the chart. The sheet has **Route here**.
2. The Routing panel opens with To filled in, From "The boat".
3. **Find route**. The panel stays, short: "Finding route 50%", Cancel. The
   search lines grow on the chart and go when it ends.
4. The result, in the same panel. **Save as route**.
5. The app's draft sheet opens at once. Approve, and "Route saved" offers Open.

## 3. The panel

**Plan.** One list: From, stops, To, "Add a stop", Leave, Boat, Wind, Limits.
Pinned: Find route. When it can't run it is greyed out with one reason: "Pick
where to go", "Pick a place on the water", "<stop> is on land", "Pick the
second place", "Pick your boat", "Needs wind", "That time has passed", "No
wind at that time", "6 routes is the most. Remove one first".

**When to leave.** Now, or Pick a time: a day (today to the end of the wind,
at most 10), a time to the minute, or any date. Picking starts at tomorrow
06:00. The app draws this and works out the days (§6.4). Below it, how long until then and where the wind ends, or the reason it
can't be used. Now means the moment Find route is pressed.

**Your boat.** Typical boats: Sailing boat 30, 35 and 40 ft, Catamaran 40 ft,
Motor boat with its speed. Then the person's polar files and "Open a polar
file". The page says the sailing boats use typical speeds. No boat is chosen
for the person the first time; after that the last one is kept.

**Wind.** The forecasts on this device, each with age and end, and "Set by
hand" (speed, from). A motor boat can also go without. With no wind at all the
plan says so on top: "No wind forecast here. Get one from a weather plugin,
and it shows up here by itself.", and offers to set it by hand.

**Limits.** Keep off land (0.1 nm), Least depth ("Chart's", or deeper, never
shallower), Avoid unknown depth, Use currents, Use waves. They are kept by the
plugin; its settings page goes.

**A stop.** Pass here, Stop here (hours), Leave it to port, Leave it to
starboard (keep off, nm), Go between two places. Move it, Remove.

**One result.** Arrive, Time, Distance, large. Then the check line (§5), then
what else matters: wind by hand, wind not looked at, arrives in the dark. Then
"Compare leaving times", the stops, strongest wind, the wind used and its age
when the route was found, hour by hour. Arrivals are rounded to 5 minutes.
Pinned: Save as route, Change. Clear is quiet.

**Not a whole result.**

| Case | Says | Main button |
|---|---|---|
| The wind ends first | "Forecast ends <time>", "Stops N nm short of X" | Change; quiet "Save this part" |
| Newer wind came | "There is a newer wind forecast. This route used the older one." | Find again; quiet Save |
| No way through | "No way through to X. Every way in is closer than 0.1 nm to land, or too shallow." | Pick another place; Limits |

**Several results.** Up to 6 routes of one trip, A to F: other leaving times,
boats or wind. The list has Leave, Arrive, Time, Top wind in columns, and under
each the tag (Quickest, Arrives first, Least wind), distance, check, and boat
or wind where they differ. Pinned: "Save B as route", Details. "Compare
leaving times" finds up to 4 more, 1, 3, 6, 12 or 24 h apart, never past the
end of the wind. Progress is "Finding route 2 of 4"; Cancel keeps the finished
ones. A route can be removed. Changing From or To or a stop starts a new trip,
and the plan says so before Find route: "New trip. This clears the N routes
you found." Letters do not move when a route is removed.

**On the chart.** The picked route is bold, the others thin, each with its
letter. Tap a line to pick that route. Unchecked legs are dashed in the
caution colour. A boat moves along the picked route with the time bar. One
chart button, "Arrive Wed 08:00" or "4 routes, A arrives Wed 08:00", opens the
panel.

## 4. Wind without another plugin running

What a publisher puts in the app's field store is gone when that plugin is
switched off, updated or removed, and until it publishes again after a start.
Closing its panel or hiding its wind does not matter. So Routing keeps **its
own copy** in its data folder:

- It copies when it hears that fields changed, when its panel opens, and
  whatever a run reads. Newest first, one forecast at a time, inside the time a
  call may take.
- At most 4 forecasts and 32 MB together, 8 MB each. A bigger one is not
  copied whole: the run keeps the part it read. A newer run of the same model
  and area replaces the older. One that has ended goes.
- A list shows a forecast once, whether it comes from the store or the copy.
- The choice is made by the trip, not by what the chart shows: of the winds
  that cover From at the leaving time, the newest run, then the one reaching
  furthest. The person's own pick wins; if it is gone, the plan says so and
  never switches quietly.
- Currents and waves are read from the store only. When they are missing, the
  result says so, as now.

## 5. The check line

The first thing after the figures, from the last check of the route against
the charts:

| When | Says |
|---|---|
| Every leg checked on a detailed chart | "Clear of land and shallow water. On the charts on this device. Not for primary navigation." |
| Some legs without known depth | "Depth not known for N nm. The dashed part. No detailed chart there, so check it yourself. Not for primary navigation." |
| Only the world map, or no leg checked | "Not checked for land or depth. No detailed chart covers this route. Check every leg yourself. Not for primary navigation." |

Unsure means the weaker line. N is rounded up. If the charts could not be read,
or the last check met land or shallow water, there is no route at all (as now).
The draft's note carries the same words, so they are seen again at Approve.

## 6. What the app gains, for every plugin

1. **A plugin's button in the tapped-place sheet.** A command with
   `takes-position` that is not a job is a button there, named by its title.
   The press arrives as `on-ui("chart-place", <command>, set-position)` with
   the place and the mark's name. It is a press like any other: it may open a
   panel or start a job. The sheet now also opens on empty water when a plugin
   has such a button. At most 2 a plugin.
2. **A draft made by a press opens at once.** Not over an alarm, man
   overboard, a pick or a route edit: then it waits in the strip, as now.
   After Approve, "Route saved" has Open.
3. **No dimming** of the chart behind a plugin's panel.
4. **Hints** (all optional):

| Hint | On | What the app does |
|---|---|---|
| `look` = `big` | `Rows` | Rows side by side as figures: title small, value large |
| `columns` = `1` to `3` | `Rows` | That many first detail cells in aligned columns, the value last; the rest on a second line |
| `heads` = words split by `\|` | `Rows` with `columns` | Column headings |
| `look` = `row` | `Position`, `DateTime` | Drawn as a list row; the whole row picks |
| `look` = `chips` | `Choice` | Chips that wrap, for any number of options |
| `look` = `time` | `DateTime` | Asks only the time; the day stays |
| `look` = `when` | `DateTime` | The whole choice of a time, in the user's zone: days, time, any date (below) |
| `now` = `yes` or `no` | with `look` = `when` | Adds "Now" and "Pick a time" above; `yes`: Now is picked |
| `first` = `HH:MM` | with `now` | "Pick a time" starts at this time tomorrow |
| `until` = UTC ms | with `look` = `when` | No day chip after this moment's day |
| `chart` = a layer's id | `Rows` | A tap on a feature of that layer with a row's id picks that row, also with the panel closed (it opens) |

   **Times are the app's job (added 2026-12-30).** A plugin cannot know the
   user's zone, so it must never work out "tomorrow", a day or a clock time. It
   sends a moment and gets a moment back. Rules for every `DateTime` control:
   - It reads and writes the zone the user's times are shown in: the device's,
     or UTC if they chose that, and then it says UTC. Never one zone in the
     picker and another beside it.
   - Days are calendar days in that zone, not steps of 24 hours. Another day
     keeps the clock time, also over a change to or from summer time. A clock
     time that day does not have moves on by the hour that was skipped.
   - With `now`, a press on Now sends the present moment. The plugin takes a
     moment within 60 seconds of its own clock as Now.
5. **Any file name a plugin asks for** can be picked on Android (#220).

## 7. Failure

- The copy is unreadable or cut short: it is dropped, and the list goes on.
- The disk is full: the run goes on; the forecast is just not kept.
- Routing stops during a run: no result; the plan and finished routes stay.
- GPS lost: From "The boat" says so and Find route is off, as now.
- A leaving time that passed while the panel was open is caught at the press.
- A search that would pass the memory limit says so for that route; the rest
  of a comparison goes on.

## 8. Approaches

- *Wind:* the app could keep fields of stopped plugins. Refused: it changes
  what switching a plugin off means, for everyone. The plugin's own copy costs
  disk, bounded above.
- *Route here:* a routing button in the app. Refused by the first rule.
- *A new press or panel shape in the API:* cleaner names, but a change days
  before the freeze. The reserved name does as `chart-buttons` already does.
- *Several routes:* one job for each. The engine runs one job a plugin, so a
  comparison is one job that makes several routes.

## 9. Calls made while writing this

Not in the prototype: Use waves is under Limits, since the setting exists
today. Column letters stay fixed after a removal. The typical boats are written
for this project (GPL), not copied from a maker.
