# Waiting at anchor in Routing: design

Status: approved by Sunay, 2027-01-01 12:57 UTC.

## Why
In light wind a foul tide can carry a sailing boat back. Stopping at anchor
until the tide or the wind changes then gets there sooner. Asked by Sunay,
2027-01-01, for 1.0, as an option beside the motor.

## What a sailor sees
- On the boat's page, a switch "Use anchor", off at first, and "Deepest to
  anchor", 15 m at first. Both are kept for each boat.
- On the route, a mark where to anchor, and how long.
- In the result, "At anchor" with the whole time, and for each wait: from
  when to when, and to check the depth, the bottom and no-anchoring areas
  on the chart.

## Rules
- It anchors only where that arrives sooner than sailing on, and for 30
  minutes or more.
- With the motor on too, whichever arrives sooner is used.
- The place is at least the safe depth, in a depth area that begins
  shallower than "Deepest to anchor", and the distance off land set in Limits is kept all round it, with room
  to swing (5 times the deepest depth).
- Only where vector charts give depths. Never on the built-in world map or
  on unknown depth.
- Never in wind or waves over the boat's limits, and never past the
  forecast's end.
- Nowhere to anchor: the route is found as it is today.
- Trying waits takes at most about twice the work of the first search. Then
  the route found without them stands.
- It is a plan only. It does not arm the anchor watch.

## What it cannot know
How deep a depth area goes. The plugin system gives only where it begins, so
an area of 10 to 20 m counts as 10 m and the place may be deeper than set
(found in review, 2027-01-01). The result therefore names no depth and says
to check it. Giving plugins the deeper end is an addition for later.

The plugin system tells Routing if water is deep enough, not what the bottom
is, where cables lie or where anchoring is forbidden. The result says to
check that. Reading those from the charts needs an addition to the plugin
system and is a later step.

## Ways considered
1. **A wait as a move in the search (chosen).** The search may stay at a
   place while time passes. It finds by itself when and where to wait.
2. Find the route first, then put waits into it. Simpler, but a route that
   the tide makes impossible is never found, and that is the main case.
3. The sailor picks the place, as a stop with a stay. This works today and
   stays as it is.

## How
- Shallow enough: one exact chart check with "Deepest to anchor" as the
  least depth has to answer "shallow", and one with the safe depth "clear".
  The swing circle is checked at the safe depth. No plugin API change.
- The sketch may wait anywhere on its map, as a hint. The fine search waits
  only in cells that pass the check.
- The proof holds each wait to the same rules again before the route is
  shown. A wait that fails is closed and the search runs again.
- A wait is a stay in the route's draft, as a stop's is today.

## Tests
- Foul tide in light wind: waits, arrives sooner than without, and every
  rule holds at the place.
- Water too deep, unknown depth, a rock in the swing circle, a gale during
  the wait: no anchoring there.
- Good wind: the route is the same with the switch on and off.
- The forecast ends during a wait: says so, no arrival.
