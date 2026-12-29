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
Clear below 5 kn. Never over 50 % opacity, 35 % at night (the present caps).

| kn | Day | Dusk | Night |
|---|---|---|---|
| 5 | clear | clear | clear |
| 10 | 30,135,100 at .22 | 40,125,100 at .25 | 80,0,0 at .35 |
| 15 | 10,130,95 at .36 | 40,140,110 at .34 | |
| 20 | 80,110,140 at .44 | 85,120,160 at .42 | 115,0,0 at .35 |
| 25 | 110,85,190 at .48 | 125,105,215 at .46 | |
| 30 | 130,60,225 at .5 | 165,95,225 at .5 | 160,0,0 at .35 |
| 35 | 165,35,240 at .5 | 205,85,195 at .5 | |
| 40 | 215,35,235 at .5 | 240,90,150 at .5 | 205,0,0 at .35 |
| 50 and over | 250,50,210 at .5 | 255,140,150 at .5 | 230,0,0 at .35 |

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

## 6. Not now

Moving wind streaks: an idea for later, not planned.
