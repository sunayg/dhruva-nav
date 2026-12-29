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

- **Colours** for wind: a smooth wash, barbs on top, and a thin line labelled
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

**Wash.** Straight-line blend between these steps, colour and opacity both.
Clear below 5 kn. Never over 40 % opacity by day, 30 % at dusk and 21 % at night (see The
chart under the wash).

| kn | Day | Dusk | Night |
|---|---|---|---|
| 5 | clear | clear | clear |
| 10 | 30,135,100 at .18 | 40,125,100 at .15 | 80,0,0 at .21 |
| 15 | 10,130,95 at .29 | 40,140,110 at .2 | |
| 20 | 80,110,140 at .35 | 85,120,160 at .25 | 115,0,0 at .21 |
| 25 | 110,85,190 at .38 | 125,105,215 at .28 | |
| 30 | 130,60,225 at .4 | 165,95,225 at .3 | 160,0,0 at .21 |
| 35 | 165,35,240 at .4 | 205,85,195 at .3 | |
| 40 | 215,35,235 at .4 | 240,90,150 at .3 | 205,0,0 at .21 |
| 50 and over | 250,50,210 at .4 | 255,140,150 at .3 | 230,0,0 at .21 |

"Clear" at 5 kn has the hue of the next step, so the blend has no grey edge.
Waves and current use the same ten steps at 0, 5, 10 ... 50 kn with their own
values: waves 0, 0.5, 1, 1.5, 2, 3, 4, 5, 6, 8 m; current 0, 0.25, 0.5, 1,
1.5, 2, 2.5, 3, 3.5, 4 kn. Rain and pressure keep their scales.

**Why the top is bright pink.** A scale that ends dark or crimson almost
disappears on satellite sea for red-blind people. This one stays clear of the
sea colour on a pale chart and on satellite, for all three kinds of colour
blindness (simulated). Strong wind looks bluish to red- and green-blind
people, and steps above 30 kn are close, so the gale line and the thicker barb
must not be dropped: they are what does not depend on colour.

**Key.** One slim bar, about 190 px wide, drawn over the deep-water colour of
the mode, with 10, 20, 30, 40 and 50+ and the unit. It replaces the row of
boxes, and shows only while a wash does. It follows the person's units.

**The chart under the wash.** Colours must never make land or dangers hard to
read, in any mode. Two things ensure it.

1. *A lighter wash.* Whatever lies beneath keeps at least the part of its
   colour difference that the wash lets through: 60 % by day, 70 % at dusk,
   79 % at night. That covers every kind of chart: coast, dangers, depths and
   satellite pictures. Black chart marks on deep water keep 5.6 to 1 by day
   even at 50 kn (4 to 1 before).
2. *A coastline in the base map.* It has none today, and by day its land and
   sea are almost equally bright, so a wash hides the coast. The line belongs
   to the base map itself: under the charts and the wash, there with or
   without weather.

| | Day | Dusk | Night |
|---|---|---|---|
| Coastline | `#1E282E` | `#0A0E10` | `#960000` |

The line is 1.25 px wide at zoom 6 and up and 0.75 px below, at every zoom, so
small islands do not turn into blots. At 50 kn it keeps 4.4 to 1 against sea
and land by day, 2.6 at dusk and 1.9 at night.

No line is drawn over the wash, and none is added to charts. Vector charts,
raster charts and satellite pictures show their own coast. The base map's
coast is coarser than a chart's, so drawing it on top of one would show a
second, false coast. For the same reason the wash is not cut out over land:
a bay that the base map lacks would look calm.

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
- The wash may be sampled as now and blended, not stepped.
- Drawing speed is an estimate so far. Measure panning and Play on a phone
  before and after; it must not get slower.
- The headless renderer must draw the same look.

## 5. Tests

- Barb parts and side at 0, 2, 5, 15, 34, 50 and 65 kn, both hemispheres.
- Same barb size at zoom 8.0, 8.49 and 8.51, in both sizes.
- Wash: values at each step and half-way, clear below 5 kn, opacity caps.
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
