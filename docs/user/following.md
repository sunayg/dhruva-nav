<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Following a route

## Start and stop

- **Menu → Routes**, tap a route, then **Follow**. Dhruva follows it
  from its first point.
- Or tap a mark on the chart and choose **Go to**: Dhruva follows a
  one-point route from the boat to the mark.
- To stop, tap **Stop** next to the route's name, with the instruments.
  Dhruva asks first. The route stays in your routes.
- To leave out a point, tap the route's name and then **Skip**: Dhruva goes
  on to the next point, and the cross-track error is measured from the line
  between the two. **Undo** takes it back for 8 seconds.

The route being followed is drawn thick on the chart, with the next
waypoint picked out. With the instruments you see its name and the next
point, such as "To point 2 of 5", also when there is no GPS position.

## The numbers

While you follow a route, three numbers join SOG and COG along the
bottom of the chart:

| Label | Meaning |
|---|---|
| DTW | Distance to the next waypoint, in nm. |
| BTW | Bearing to the next waypoint, °T (or °M; see [Display](display.md#bearings-true-or-magnetic)). |
| XTE | Cross-track error: how far the boat is off the line of the leg, in nm, with `R` (right of the leg) or `L` (left). |

In Compact you can fold the instruments to a thin bar with **Hide
instruments**. The followed route's name and **Stop** stay.

## Waypoints and the end

Dhruva moves on to the next waypoint when the boat comes within 0.05 nm
(about 90 m) of it, or passes the end of the leg. After the last waypoint
the route is finished and following stops.

Dhruva has no arrival alarm and no cross-track alarm in this version.
Keep a watch on the numbers yourself.

Only positions better than 100 m accuracy are used for following.

If there is no position at all for 15 seconds while you follow a route,
for example after a restart, a strip says `NO GPS POSITION` (or why the
GPS is off).

## Restarts and MOB

Following survives a restart: Dhruva says `Following … (restored)`. If the
saved state can't be read, it says "Saved route following could not be
restored"; follow the route again.

A MOB press pauses following. When you clear the MOB, Dhruva offers to
resume the route. See [MOB](mob.md#clearing).
