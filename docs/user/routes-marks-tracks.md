<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Marks, routes, tracks and GPX

## Marks

A mark is a single point you save, such as a mooring or a waypoint.

- **Drop a mark**: press and hold on the chart (with a mouse, right click),
  then **Add mark**. A mark named `Mark 1`, `Mark 2`, … is placed there.
  **Undo** on the message takes it away again.
- **Tap a mark** on the chart to see its distance and bearing from the boat
  (`Distance needs GPS` without a current position), and:
  - **Go to**: follow a one-point route from the boat to the mark (see
    [Following a route](following.md));
  - **Rename**;
  - **Delete**.
- **Menu → Marks** lists every mark, with **Search by name**.

When many marks are close together on the chart, they are shown as one
round badge with the count. Tap it to zoom in.

## The menu of a place

Press and hold a place on the chart, or right click it, for a small menu. Its
title is what is drawn there, else the depth, else the position, with how far
and which way it is from the boat.

- **Add mark**: saves a mark there.
- **Go to**: follow a one-point route from the boat to the place.
- **New route**: start drawing a route with this place as point 1.
- **Info**: what the chart and the plugins' colours and arrows say there.

Plugins may add their own buttons below. Press elsewhere, **Esc** or Back
closes the menu. On a saved mark, holding opens the mark's sheet instead.
While you draw a route or an area, pick a place or place a MOB mark, there is
no menu.

## Routes

### Drawing a route

1. Open **Menu → New route**. The chart says `Tap the chart to add
   points`.
2. Tap the chart for each point. The bar at the bottom shows the total
   length, the number of points and the last leg.
3. Drag a point to move it. Tap a point to pick it, then **Delete**.
4. **Undo** takes back the last change: a point added, moved or deleted.
5. Tap **Done** to save, or **Cancel** to leave. Dhruva asks before it
   throws away a change.

On a laptop the same is in the sidebar, with the list of points and their
legs. After **Done** the saved route is shown on the chart.

A new route is named "Route" with the date. Route points are copies of
positions: moving or deleting a mark never changes a route.

### The Routes page

**Menu → Routes** lists your routes with their length and number of
points. Tap a route to see its legs, each with distance and bearing, and:

- **Follow**: start following it (see [Following a route](following.md));
- **Show** (on a phone): draw it on the chart, dashed, with **Close** and
  **Follow** under it. On a laptop the route you tap is drawn at once;
- **Edit**: change it on the chart;
- **Export**: save it as a GPX file;
- **Delete**.

## Tracks

A track records where the boat went.

- **Menu → Start track** starts a track named "Track" with the date.
  A point is kept each time the boat has moved 10 m or 10 seconds have
  passed, whichever comes first, and only from positions better than
  100 m accuracy.
- While it records, the chart shows **Recording** at the top left and the
  path behind the boat as a dotted line. Tap **Recording** to open Tracks.
- **Menu → Stop track** ends it.
- A MOB press starts a track if none is recording.

**Menu → Tracks** lists the tracks. For each: **Show on chart** (or
**Hide on chart**), **Export** and **Delete**.

## GPX: import and export

GPX is the common file format for marks, routes and tracks. The Marks,
Routes and Tracks pages each have **Import GPX** and **Export** buttons.
**Export** on a page saves all its marks, all its routes or all its
tracks in one file; **Export** on a single route or track saves only that
one.

### Import

1. Tap **Import GPX** and pick a file. On Android you can also open a GPX
   file from another app with Dhruva.
2. Dhruva reads the file and lists what it holds under **Marks**,
   **Routes** and **Tracks**, each with a check box. Problems in the file
   are listed too, under `Problems in` and the file name.
3. Tap **Import**. Items that are already in Dhruva are skipped, with the
   reason "already in Dhruva".
4. Tap **Show on chart** to see the imported items, or **Done**.

### Export

Tap **Export** and choose where to save the file. A very large export
(many track points) asks first: **Export anyway** or **Cancel**.

The marks, routes and tracks live in one data file on the device. If that
file can't be opened, a strip on the chart says so: see
[Troubleshooting](troubleshooting.md#the-data-file-strip). Export your
data now and then as a backup.
