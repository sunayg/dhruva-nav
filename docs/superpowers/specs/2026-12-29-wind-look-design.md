# How wind, waves and current look on the chart

Date: 2026-12-29. Sunay picked the look "Colour and barbs" from the mocks in
`2026-12-29-wind-look-mocks.html` the same day. This doc turns it into rules.
It builds on the weather flow (PR #232) and replaces the wind part of the
look table and colours in `2026-12-22-weather-plugin-design.md` §5.2.

## 1. Why

On a phone the barbs are far too big, they vanish over satellite sea, and the
colours look unpolished. In the code:

- Barbs are sized in millimetres (staff 8 mm, 16 mm apart). That gives 50 px
  and 101 px on a phone: right in millimetres, but only four fit across.
- Glyphs are part of the tile, so between whole zooms they are drawn at 0.71
  to 1.41 times their size.
- One blue for all backgrounds: about 1.7 to 1 contrast on dark satellite sea.
- The colour scale is darkest at calm and palest at 50 kn, the wrong way
  round on a light chart, and it is drawn in hard-edged blocks.

## 2. What the person sees

- **Colours** for wind: a wash in clear steps, barbs on top, and a thin line labelled
  "Gale" at 34 kn.
- **Barbs** for wind: the same barbs, with no wash and no line.
- Waves and current: the same wash scaled to their units, with outlined
  arrows of the same family. No gale line.

## 3. Rules

**Plugins.** No API change. A plugin still asks for a look. The engine draws
the barbs (wind) over `shading`, and the wash under a current's `arrows`,
which is the look the weather plugin asks for. Nothing depends on a plugin's name. The wave
height wash and the wave direction arrows stay two fields, as today.

**Size**, in logical pixels, the same at every zoom. These are theme values
(`DhruvaSizes`), not constants in the painter.

| | Comfortable | Compact |
|---|---|---|
| Staff | 26 | 24 |
| Full barb (a half is half) | 10.5 | 9.5 |
| Gap between barbs | 4.2 | 3.8 |
| Pennant width | 5 | 4.6 |
| Calm ring radius | 4 | 3.5 |
| Line | 1.7 | 1.5 |
| Spacing (at a whole zoom) | 54 | 56 |

**Meaning.** WMO barbs as now: 5, 10 and 50 kn, a ring under 2.5 kn, mirrored
south of the equator. From 34 kn the line is 1.35 times as thick.

**Outline.** Each barb, arrow, number and the gale line has an outline 1.3 px
wide on each side. It does not adapt to what lies beneath: one barb often lies
half on land and half on sea, and reading the map back is slow.

| | Ink | Outline |
|---|---|---|
| Day | `#0E1826` | `#FFFFFF` |
| Dusk | `#E0C48A` | `#07070A` |
| Night | `#C80000` | `#000000` |

By day either ink or outline has at least 4.2 to 1 against any colour.

**Wash.** Sunset colours in steps, picked by Sunay on 2026-12-29 after trying
the first build, whose colours blended in with the chart's blues and greens.
One flat colour per step, with a visible edge and no blend. A value on an edge
has the colour of the step above it. Clear below 5 kn. Never over 40 % opacity
by day, 30 % at dusk and 21 % at night (see The chart under the wash).

| From, kn | Day | Dusk | Night | What changes for a sailor |
|---|---|---|---|---|
| 0 | clear | clear | clear | too little to sail |
| 5 | 255,195,70 at .32 | 255,210,90 at .2 | 40,0,0 at .21 | sailing starts |
| 10 | 255,125,0 at .38 | 255,125,15 at .23 | 75,0,0 at .21 | good sailing, first whitecaps |
| 15 | 250,55,60 at .4 | 230,45,40 at .25 | 110,0,0 at .21 | many boats think of a first reef |
| 20 | 235,0,135 at .4 | 215,15,130 at .28 | 150,0,0 at .21 | small-craft advisories start in parts of the US |
| 25 | 160,0,185 at .4 | 150,15,180 at .3 | 185,0,0 at .21 | second reef, or head in |
| 34 | 75,0,225 at .4 | 100,20,255 at .3 | 220,0,0 at .21 | gale warning |
| 48 | 30,0,140 at .4 | 35,0,170 at .3 | 255,0,0 at .21 | storm warning |

There is no step at 30 kn: no common decision starts there, and leaving it out
gives the other steps more colour.

Waves and current use the same colours, from these values (my choice, easy to
change): waves 0.5, 1, 1.5, 2, 3, 4 and 6 m; current 0.25, 0.5, 1, 1.5, 2, 3
and 4 kn. Rain and pressure keep their scales.

The edges must look like smooth curves. Blend the wind between the forecast's
grid points first, then pick the step. Blocks of 2 by 2 pixels give a ragged
edge on a phone, so soften or refine the edge, but by a pixel or so only.

**Weak spots of these colours.** To red-blind people the steps from 20 to
34 kn are close, and at night all steps are. By day 5 to 10 kn is close to the
base map's land colour. The storm colour is faint on satellite sea. So the
barbs, the thicker barb, the gale line and the coastline must not be dropped:
they do not depend on colour. The gale line lies on the 34 kn edge.

**Key.** One slim bar, about 190 px wide, drawn over the deep-water colour of
the mode: the seven coloured steps as blocks of equal width, with no blend,
and the numbers 5, 10, 15, 20, 25, 34 and 48 at their left edges, and the
unit. It replaces the row of boxes, and shows only while a wash does. It
follows the person's units: the edges stay where they are and the numbers are
converted.

**The chart under the wash.** Colours must never make land or dangers hard to
read, in any mode. Two things ensure it.

1. *A lighter wash.* Whatever lies beneath keeps at least the part of its
   colour difference that the wash lets through: 60 % by day, 70 % at dusk,
   79 % at night. That covers every kind of chart: coast, dangers, depths and
   satellite pictures. Black chart marks on deep water keep 5.6 to 1 by day
   under every step (4 to 1 before the caps).
2. *A coastline in the base map.* It has none today, and by day its land and
   sea are almost equally bright, so a wash hides the coast. The line belongs
   to the base map itself: under the charts and the wash, there with or
   without weather.

| | Day | Dusk | Night |
|---|---|---|---|
| Coastline | `#1E282E` | `#0A0E10` | `#960000` |

The line is 1.25 px wide at zoom 6 and up and 0.75 px below, at every zoom, so
small islands do not turn into blots. Under every step it keeps at least 4.4
to 1 against sea and land by day, 2.2 at dusk and 1.7 at night.

No line is drawn over the wash, and none is added to charts. Vector charts,
raster charts and satellite pictures show their own coast. The base map's
coast is coarser than a chart's, so drawing it on top of one would show a
second, false coast. For the same reason the wash is not cut out over land:
a bay that the base map lacks would look calm.

**Dangers are left clear (#259, #260, #262).** A lighter wash is not enough for
a small dim mark: at dusk a rock all but vanished under it, and at night a
dotted danger line did. The draw list now marks, for every rock, wreck and
obstruction, each of its symbols and lines as not to be covered. On vector
charts the wash, and any area a plugin fills, is cut away there, so the mark
and the water right round it look as they do with nothing over them. A
plugin's own lines and symbols are not cut. Raster charts have their marks in
the picture and cannot do this (#261).

Buoys, beacons, lights and their topmarks are left clear in the same way.
Over water shallower than the safety depth the wash is at half its opacity,
so shallow blue still reads as shallow (2026-12-30, from the 1.0 review).

Builder: base map polygons are cut into cells (1 degree in GSHHG, 10 degrees
in the crude shapefile). Stroking them whole would show the cell edges as
lines at sea, so a stretch that runs along a whole degree is left out. That
keeps the line a sharp vector stroke at both widths, with no mask to filter.

**Settled with the builder.** Barbs and arrows keep their size at every zoom;
their spacing is fixed on the map for each whole zoom, so on screen it varies
between 0.71 and 1.41 times. Wind drawn as `arrows` has no wash, so arrow
length follows speed there; a current's arrows are all 18 px, as the wash
shows speed. Gusts use the wind wash with no barbs and no gale line. Rain and
pressure keep their row of boxes as key.

**Default.** The picked look must be what a person sees first. The weather
plugin starts with `barbs`, so its default changes to `shading`. That is a
change in the plugin's own choice, not in the API.

## 4. For the builder

- Suggested: draw barbs as sprites from a small atlas per mode, size and
  hemisphere (one per 5 kn), outline included, placed and turned like chart
  symbols. Symbols already keep their size at every zoom. A barb crosses tile
  edges, so it must not be cut there.
- The gale line can reuse the isoline code. Its label must not cover a barb.
- Drawing speed is an estimate so far. Measure panning and Play on a phone
  before and after; it must not get slower.
- The headless renderer must draw the same look.

## 5. Tests

- Barb parts and side at 0, 2, 5, 15, 34, 50 and 65 kn, both hemispheres.
- Same barb size at zoom 8.0, 8.49 and 8.51, in both sizes.
- Wash: just below, on and above each edge; one colour within a step; clear
  below 5 kn; opacity caps.
- The gale line and the 34 kn colour edge lie on top of each other.
- Night: green and blue are zero in everything drawn.
- Wind `shading` draws barbs and the line; `barbs` draws neither wash nor
  line; missing data draws nothing at all, never a calm ring.
- The key matches the wash in all three modes, in both sizes.

- Coast, dangers and depths: under the strongest wash in each mode, land and
  sea, a danger symbol, a sounding and two depth areas keep at least the part
  of their colour difference given in §3, on vector, raster and satellite.
- Base map coastline: there in each mode, no line on a cell edge at sea or
  inland, none on top of a chart, unbroken across tiles; at night no green or
  blue.

## 6. Not now

Moving wind streaks: an idea for later, not planned.
