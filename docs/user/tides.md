<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Tides and currents

Tide and current times and heights are **predictions**, worked out on the
device from harmonic data. They are not observations, and wind and
pressure change the real water. Predictions, not for primary navigation.

## On the chart

Tap the chart group button and turn on **Tides** under **Layers**.
Stations appear on the chart:

- a **tide** station is a small bar filled to the current level, with an
  up or down mark for rising or falling;
- a **current** station is an arrow along the flow, longer when faster.
  A dot means slack water, or no direction known. Zoom in to see the
  speed under the arrow.

Tap a station to open its panel.

## The station panel

The panel shows the station's name and distance, the day's curve with a
line at now, and the day's events:

- tides: **High** and **Low**, with times and heights;
- currents: **Max flood**, **Max ebb** and **Slack**, with times and
  speeds, and the flood direction.

**Previous day**, **Today** and **Next day** move between days. The
panel also says which time zone the times are in, the source file, and
for a secondary station its reference station. **Close** closes it.

If a station can't be predicted, the panel says `No prediction` and why.

## Tide data settings

**Menu → Settings → Tides**:

- **Tide files.** Two sets are built in, XTide and TICON, each with a
  switch.
- **+ Add tide files** (then **Choose files** or **Type a path**) adds
  your own XTide data: a `.tcd` file, or an `.IDX` file with its
  `HARMONIC` file. Dhruva keeps its own copy. Your
  files come before the built-in sets; **Move up** and **Move down** set
  their order. Where two sources have the same station, the first one is
  used. To remove a file again, tap **⋯**, then **Remove**.
- **Height**: **Metres** or **Feet**.
- **Time zone**: **Station**, **Device** or **UTC**. If a
  station's time zone is unknown, its times are shown in UTC and the panel
  says so.
- **Credits**: where the built-in data comes from, and its licences.

If every set is off and no file is added, the page says there is no tide
data.
