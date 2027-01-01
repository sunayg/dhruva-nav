<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Tides and currents

Tide and current times and heights are **predictions**, worked out on the
device from harmonic data. They are not observations, and wind and
pressure change the real water. Predictions, not for primary navigation.

## On the chart

Open **Menu → Settings → Tides** and turn on **Tides on the chart**, the
first row. Stations appear on the chart:

- a **tide** station is a small bar filled to the current level, with an
  up or down mark for rising or falling;
- a **current** station is an arrow along the flow, longer when faster.
  A dot means slack water, or no direction known. Zoom in to see the
  speed under the arrow.

Tap a station to open its sheet.

Tides and currents follow the time bar: move it, and the markers and the
station sheet show that time. The sheet then says **not now**.

## The station sheet

From the top:

- the station's name, with its distance and bearing from the boat. These
  stay in view, with **MOB** and **Close**, while the rest scrolls;
- what it does **now**: the height, **Rising** or **Falling**. For a
  current: the speed, **Flood** or **Ebb** with its direction, or
  **Slack**. Under it the next **High** or **Low** (**Slack** for a
  current), its time and how long until then. This is now, also when
  another day is shown, and is updated every minute. With the time bar
  moved, it is for the time chosen there;
- the day, with arrows to go to other days. **Today** shows when you are
  on another day;
- the day's curve with a height (or speed) scale, and a dot at **Now** (or
  at the chosen time);
- the day's events: **High** and **Low** with heights, or **Max flood**,
  **Max ebb** and **Slack** with speeds. Past ones are greyed;
- **Time and units** (**Time** for a current), folded. It says the present
  choice; open it to change the time zone or metres and feet;
- the source file, for a secondary station its reference station, and the
  warning that these are predictions.

If a station can't be predicted, the sheet says `No prediction` and shows
no number. If a station's time zone is unknown, times are shown in UTC and
the sheet says so.

## Tide data settings

**Menu → Settings → Tides**:

- **Tides on the chart**: shows or hides the stations.
- **Tide files.** Two sets are built in, XTide and TICON, each with a
  switch.
- **Add files** opens the file picker (if your system has none, Dhruva asks
  for the path). Use it to add your own XTide data: a `.tcd` file, or an `.IDX` file with its
  `HARMONIC` file. Dhruva keeps its own copy. Your
  files come before the built-in sets; **Move up** and **Move down** set
  their order. Where two sources have the same station, the first one is
  used. To remove a file again, tap **⋯**, then **Remove**.
- **Height**: **Metres** or **Feet**.
- **Time zone**: **Station**, **Device** or **UTC**. If a
  station's time zone is unknown, its times are shown in UTC and the
  station sheet says so.
- **Credits**: where the built-in data comes from, and its licences.

If every set is off and no file is added, the page says there is no tide
data.
