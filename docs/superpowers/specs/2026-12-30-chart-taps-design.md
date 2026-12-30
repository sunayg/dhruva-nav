# Chart taps, hold and right click

Approved by Sunay on 2026-12-30 from the clickable version
(`2026-12-30-chart-taps-mocks.html`). For 1.0.

## Problem
A tap almost anywhere draws a ring and opens a sheet, because any chart
cell, shown field or plugin place button is enough. A hold of half a second,
with the mouse too, saves a mark at once, so a slow click leaves marks
nobody asked for.

## What each gesture does
| Gesture | On something drawn | Elsewhere |
| --- | --- | --- |
| Tap or click | Its sheet, as today, with the ring on it | Nothing |
| Hold (touch, stylus) or right click | Saved mark: its sheet. Chart object: the menu, titled with it | The menu |
| Hold with the mouse | Nothing | Nothing |

- "Something drawn" is what the engine ranks as an object (buoy, beacon,
  light, wreck, bridge, other point objects), a saved mark, a tide station, a
  MOB mark or a plugin's pick. Land, depth areas, soundings and chart
  metadata are not. The engine decides, not Dart.
- Modes keep their taps: drawing a route, drawing an area, picking a place
  for a plugin, placing a MOB mark. Hold and right click do nothing in them.
- Everything a tap on open water told is under Info.

## The menu
Title: the object's name, else the depth, else the position. Under it: how
far and which way from the boat, or "Distance needs GPS". Then, if there is
any, the chart's own warning (cancelled, out of date) and "Also here: ..."
(wreck, rock, obstruction, restricted or caution area), so that nobody has to
open Info to see them.

1. Add mark: saves the mark, with today's "Mark 4 dropped" and Undo.
2. Go to: as Go to on a mark.
3. New route: starts drawing with this place as point 1.
4. Info: today's sheet for the place, without the plugin buttons.

Then what plugins offer for the place, whatever they are: their place
buttons and their "outside" chart buttons. The app names no plugin, and the
menu is complete without any.

- Opened by touch on a narrow window: a sheet at the bottom, actions two by
  two, the place kept in view above it, a short vibration when it opens.
- Otherwise: a small menu at the pointer, kept inside the chart.
- The ring marks the place while the menu or Info is open, and goes with it.
- The menu at the pointer is not modal: man overboard and every other
  control work at the first press while it is open. It closes on a press
  elsewhere, Escape, Back, a hand pan or zoom, an alarm or MOB, or when a
  mode takes the chart. The boat moving does not close it: following pauses
  while it is open and goes on after.

## First time
The first tap on open water says "Hold for more" (touch) or "Right click for
more" (mouse). Once per device, never during an alarm or MOB.
