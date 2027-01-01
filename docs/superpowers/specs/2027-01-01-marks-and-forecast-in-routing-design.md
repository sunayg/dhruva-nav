# Marks and forecast in Routing: design

Status: **approved by Sunay 2027-01-01** ("Yes, build both").
Prototype: https://claude.ai/artifact/BdSvkKv6jmA3CsUAyPJzN4

## 1. What and why

Sunay, 2027-01-01, for 1.0:

1. When choosing the start, a stop or the finish, also pick from the marks
   saved in the app, with search.
2. When the forecast is missing for a route, download it there instead of
   going to the Weather plugin.

Not goals: editing marks from the list; updating a forecast that is fine;
downloading without a press; Routing reading GRIB files.

## 2. Marks

Today a position field of any plugin is set by a tap on the chart or on a
mark. The app draws the field and runs the pick, so the list belongs in the
app. **The plugin API does not change**, and every plugin's position field
gets it.

- While a place is picked, the bar (laptop) or low panel (phone) has a
  second button, **Marks**, beside Cancel. Tapping the chart works as now.
- Marks opens a page in the panel: title "To: marks", a search field, then
  the marks with distance and true bearing from the boat. Nearest first;
  with no position, by name and with no distance. Loaded a page at a time.
- A press on a mark answers the pick exactly as a tap on it does: position
  and name, a copy. Back returns to picking on the chart.
- No marks saved: no Marks button. Marks unreadable: the page says so.
- An alarm, MOB or the plugin stopping ends the pick, as now.
- The plugin gets only the mark that was picked, never the list.
  `routes_read` plays no part (it gives at most 300 marks in a box).

## 3. Forecast

### 3.1 What the person sees

At the top of the plan, only when the wind does not do for the trip:

| Case | Line |
|---|---|
| None over the start | No wind forecast for this trip |
| Ends before leaving | GFS ends Fri 8 Jan, before you leave |
| Ends before arrival | GFS ends Fri 8 Jan, before you arrive |
| A place outside its area | GFS covers only part of this trip |

Under it the offer: name, length, end, size ("0.1 MB", on a metered network
"0.1 MB mobile data"), then **Download** and **Set by hand**. The size is in
view before the press, so the press is the consent. The offer's row opens the
other offers. While it runs: a progress bar and Cancel. Then the block goes,
the Wind row names the forecast, and Find route can be pressed. Routing
does not start the search by itself.

- No internet: "No internet. Nothing was downloaded." and Try again.
- No plugin can supply one: "Add or switch on a weather plugin to download
  one." and Set by hand.
- An offer that ends before arrival says so.
- Find route is greyed only where it is today (no wind at the start or
  leaving time). With a part forecast it can be pressed.
- A motor boat with no wind chosen, and wind set by hand, show no block.
- The Wind page gets a Get forecast button that leads to the same offers.

### 3.2 Ways considered

| Way | For | Against |
|---|---|---|
| **A. Ask through the app (recommended)** | Fewest taps; no plugin names another; any weather plugin can answer | New API part before the freeze |
| B. Open the other plugin's page, filled in | Less to build | The person leaves Routing; each plugin's page differs; still new API |
| C. Routing downloads | No API change | A second downloader and GRIB reader; network permission for Routing; two copies; the chart and Routing may use different winds |

### 3.3 The new API part

The API is named `supply`, in general words, because the app names no plugin
(`check-plugin-independence.sh`).

A host interface `supply` and an **optional** guest export
`supply-guest` (found by name, as `time-guest` is, so a plugin without it
still loads). One new `event-kind`, `supply-asked`: a plugin that lists it
in `wants` can supply forecasts.

```wit
interface supply {                       // host
  record want { area: bbox, from-ms: s64, to-ms: s64,
                quantities: list<field-quantity> }
  record offer { id: string, title: string, about: string,
                 ends-ms: s64, size-bytes: u64,
                 job: string, args: list<arg> }   // from the supplier
  /// Permission fields-read. Takes the place of the plugin's last ask.
  ask: func(w: want) -> result<u64, host-error>;
  /// Supplier's answer, at most 8 offers, best first. Empty: none.
  answer: func(ask: u64, offers: list<offer>) -> result<_, host-error>;
  /// Only after a person's press (as jobs.start).
  get: func(ask: u64, offer: string) -> result<_, host-error>;
  cancel: func(ask: u64) -> result<_, host-error>;
}
interface supply-guest {                  // optional export
  variant supply-event {
    asked(tuple<u64, want>),                // to suppliers
    offers(offers-info),                    // to the asker
    progress(tuple<option<f32>, string>),
    done,
    stopped,                                // a person cancelled it
    failed(string),                         // one plain line, to show, never to match on
  }
  on-supply-event: func(e: supply-event);
}
```

Names may change while it is built; the rules may not:

- The asker never learns the supplier's job or arguments. It sees title,
  about, end, size, the supplier's display name (stamped by the engine) and
  whether the network is metered.
- The engine sends `offers` when all suppliers have answered or after 2 s;
  at once, and empty, when there is none. Late answers are dropped.
- `get` starts the supplier's own job through the existing job code: same
  argument checks, one job per plugin (`busy`), same chip and Cancel. The
  supplier uses its own network permission and hosts. No press, no download.
- `cancel` stops only a job that this ask started.
- The supplier stopping, crashing or being switched off is `failed("Stopped")`.
- A supplier's job that returns an error is `failed` with its text, cleaned
  and cut like a job chip's. So a supplier's job must return an error, not a
  result, when it did not get the forecast.
- The field store carries the data, as today. `done` carries none.
- Every list, text and number is bounded and checked like the rest.
- Nothing here touches alarms, the chart or route following. With no
  supplier, no internet or no answer, Routing works as it does today.

### 3.4 What each plugin does

- **Weather** answers from its catalogue: the model last used first if it
  can do the trip, else GFS; then the other wind models that reach. Length is
  the shortest it offers that reaches `to-ms`. Size is its own estimate. A
  request its planner refuses is not offered. No internet is needed to answer.
- **Routing** asks when the plan has a start and a finish and its wind does
  not do. Area: the box of the places, grown by a quarter of the trip's
  length, 1° to 10°. Time: from leaving to an estimated arrival with half as
  much again, at least 24 h. Quantities: wind, and waves or currents only when
  the limits or Use currents need them. It asks again when a place, the
  leaving time or the boat changes, at most once a second.

## 4. Left to the builder

Row layout hints, where the offers are kept in Routing's state, and file
names. Not in this work: the result page's "Forecast ends" (owned by the
routing method work); it can use the same call later.
