# Vector chart drawing — design

Date: 2026-12-20. Status: draft for approval (builder check done). Settles open item §9 ("Vector
chart drawing") of `2026-12-19-dhruva-nav-design.md`, which must be decided
before stage 2.

## Why

Stage 2 adds official vector charts: S-57 ENCs drawn with S-52 symbology, and
CM93. Stage 1 draws every chart in the engine as north-up 256 px Web Mercator
PNG tiles, which the app shows through `flutter_map`. That suits raster
charts, which are pictures anyway. For vector charts it does not:

- Text and symbols are baked into the tile, so in a rotated view (course-up
  or head-up) they turn sideways, and when a tile is scaled between zoom
  levels they blur.
- Much of S-52 depends on the viewer, not the chart: the safety depth and
  safety contour, which object categories are shown, text on or off, and the
  on-screen scale. With baked tiles every change of those settings means
  redrawing and re-caching tiles.

OpenCPN avoids this by drawing vector charts straight onto the screen for the
current view, with text and symbols kept upright.

## Goals

- S-57 and CM93 charts drawn with S-52 symbology, as clearly as OpenCPN draws
  them.
- Text and point symbols stay upright and sharp at any rotation and zoom.
- Smooth pan and zoom on an Android tablet and a Linux laptop.
- A change of a display setting (safety depth, categories shown, text on/off)
  shows at once, without a long redraw.
- A chart image made headless (for AI assistants, through `dhruvad` and MCP)
  shows the same chart content the app shows for the same view and settings.

## Non-goals

- A course-up or head-up view itself. The map stays north-up in stage 2; that
  view is its own later feature. This design only makes sure vector charts
  will draw correctly when it comes.
- Areas beyond about 85° latitude. Web Mercator stays.
- S-101 and other newer formats.
- Changing how raster charts (BSB/KAP, MBTiles, base maps) are drawn.

## Anti-goals (failure even if it works)

- The app and a headless chart image disagree about what the chart shows, for
  example a danger drawn in one and not the other.
- A safety colour (safety contour, shallow water, isolated danger) is wrong
  or stale after a setting changes.
- S-52 rules written in Dart. Safety-related chart logic lives in Rust, like
  all other safety logic.
- Panning a vector chart stutters on the target tablet (see Performance).

## Constraints

- All logic lives in the Rust engine (main design §7). The app only shows.
- Offline at runtime.
- Linux desktop and Android only.
- GPL-3.0-or-later. OpenCPN's S-52 code and symbol assets (GPLv2+) may be
  ported, keeping their notices.
- Quilting chooses charts per tile (`2026-12-20-chart-groups-and-quilting-design.md`,
  approach 2). Vector charts take part in the same quilt as raster charts.
- Both Compact and Comfortable UI sizes, and Day, Dusk and Night, apply.
- Builds on the chart groups and quilting work, merged in #5.

## Approaches considered

| Approach | Trade-off | Decision |
|---|---|---|
| A. Engine draws vector charts into PNG tiles, as raster today | Simplest, reuses the tile cache and headless images. Text turns sideways when rotated and blurs between zooms; every setting change redraws tiles. | Rejected |
| B. Engine draws the whole visible view into one image on every change | Text upright, one renderer. The engine draws on the CPU (`tiny-skia`); a full tablet screen is about 16 MB per frame, too slow to redraw and copy during a drag. | Rejected |
| C. **Engine decides what to draw (a draw list); the app paints it on the GPU, and the engine paints the same list for headless images** | S-52 rules once, in Rust; smooth GPU drawing; upright text; app and headless images cannot disagree. Costs a draw-list format both sides share and a vector layer in the app. | **Chosen** (2026-12-20) |
| D. App applies S-52 itself in Dart from raw chart features | Fast drawing, but puts safety-related rules in Dart and needs a second copy in Rust for headless images. | Rejected (anti-goal) |

## How (decided)

**Two jobs, split between engine and app.**

1. **Deciding what to draw (engine, Rust).** The engine reads S-57 and CM93
   charts, applies the S-52 rules with the current display settings, and
   produces a *draw list*: plain drawing instructions with no S-52 logic left
   in them. For example: fill this polygon with this colour, stroke this line
   with this pattern, place this symbol at this point, write this text at this
   point. Colours are named S-52 colour tokens, resolved per colour mode by
   the painter from a table the engine supplies, so Day/Dusk/Night switches
   without new lists.
2. **Painting (two painters).**
   - The **app** paints draw lists on the GPU in its own vector layer on the
     chart screen. The layer sits above raster tiles and the sea fill, and
     below the boat, routes, tracks and anchor overlays.
   - The **engine** paints the same draw lists with `tiny-skia` for headless
     chart images and its own tests.
   The painters follow instructions only. They make no choices about what is
   shown.

**Points and text stay upright.** Geometry in a draw list is in map
coordinates. Point symbols and text are anchored at a map point and drawn in
screen space, so they stay upright and the same size whatever the rotation or
zoom.

**Prepared once, then fast.** Like OpenCPN's SENC, the engine converts each
vector chart once into a prepared on-disk form when it is first found, and
reuses it afterwards. A chart that fails to convert is reported by name and
skipped, as for raster charts.

**Settings change → new lists, not new pixels.** A change of an S-52 display
setting makes the engine rebuild the affected draw lists. Painters never
re-interpret settings.

**Quilt: raster and vector together.** Vector charts join the same quilt as
raster charts, chosen per tile with the quilting rules. Where a raster and a
vector chart cover the same water, the more detailed one wins, whatever its
kind. At equal scale the vector chart wins: it is official, sharp and stays
readable when rotated. Users who want a different set use chart groups. In
each area only the winner draws: the raster renderer leaves out areas a
vector chart won, and the draw lists leave out areas a raster chart won, so
the two layers never overlap. (Decided 2026-12-20.)

**Night colours.** Vector charts use the official S-52 night colour table,
not the app's red-on-black, because forcing every colour to red would make
shallow water, the safety contour and dangers look alike. The rule that
holds for vector charts is no white anywhere: any S-52 night colour close to
white is dimmed. Screens stay red on black. `CLAUDE.md` says the same.
(Decided 2026-12-20.)

*Changed 2026-12-30.* The official Dusk and Night colours for buoys, lights,
wrecks, dangers and warnings give only about 1.2 to 1.7 contrast with the
water at Night, and 2 to 3 at Dusk, so they nearly vanish. Chart areas (water, land) keep their S-52
colours. Marks, lines and text are brightened when the library loads them:
each colour is multiplied by a gain for its hue family, so they reach about
3:1 against water. Area boundaries get a smaller gain, so they stay quieter
than dangers. At Night nothing becomes white (greys stop at 120). The raster
symbol atlas is brightened the same way, in memory; the files are unchanged.
Day is never changed. This departs from the official S-52 night table, on
purpose. The code is `crates/dhruva-s52/src/lift.rs`.

*Changed 2026-12-30.* At Night, chart areas no longer all keep their S-52
colours. The S-52 night table makes deep and medium deep water one near
black, medium and very shallow water another, and land nearly as dark, so
they cannot be told apart on a dimmed screen. Dhruva has its own Night
colours for the four depths, drying areas, land, built-up areas and land
features: water from near black (deep) to dark blue (shallow), drying dark
green, land dark brown. Areas with no depth data are a neutral dark grey, so
unknown does not look like deep water. Day and Dusk keep the S-52 colours, and
`chartsymbols.xml` is unchanged. The lighter shallows lower the contrast of
marks, so the Night gains went up by 1.25 times, within the same limits;
area boundaries and the depth contour stay as bright as before. Marks reach
3:1 on the water, drying areas and land. The colours are in
`crates/dhruva-s52/src/colours.rs`.

**Display settings: one set, in the engine.** The S-52 display settings
(safety depth, shallow and deep contours, display category, text on or off)
are held by the engine and shared by every device and every headless image,
like chart groups. Two devices aboard never show different safety contours.
Stage 2 adds a "Vector charts" section in Settings for them. Defaults are
OpenCPN's: shallow 2 m, safety 3 m, deep 6 m, standard display. *(Builder
check: my call.)*

**Updates and object details.** S-57 update files (`.001`, `.002`, …) and new
editions are applied in stage 2, because showing a chart without its updates
is showing a stale chart. The prepared form is rebuilt when a cell's updates
or edition change. Tapping a vector chart shows the objects under the finger
with their details, so the prepared form keeps feature attributes and the
engine offers a query beside the draw lists. *(Builder check: my call.)*

**Symbol size and labels.** S-52 gives symbol and text sizes in millimetres.
They are drawn at that physical size using the screen's pixel density; the
Compact/Comfortable setting does not change them. The engine removes
overlapping labels when it builds a draw list, with the pixel density as an
input (headless images take a density parameter, default 1), so the painters
still make no choices about what is shown. *(Builder check: my call.)*

**Performance.** The target is any budget Android tablet costing about
₹10,000–15,000, such as a Lenovo Tab M10: typically 3–4 GB of memory, an
entry-level chip and a modest GPU. Test on the slowest such tablet at hand. On it, with a dense harbour ENC:
- panning and zooming hold at least 30 frames a second, aiming at 60;
- a display-setting change shows within 1 second;
- a chart already prepared opens within 2 seconds.
To get there, the engine sends areas already cut into triangles, so the app
draws them in one GPU call per colour without working out shapes itself.
*(Builder check: tablet class from the user; numbers and triangles my call.)*

**Symbols.** The S-52 symbol and pattern library is sent to the app once (for
example as an image atlas plus a table), not inside every draw list.
*Exception (approved 2026-12-21):* HPGL line styles and vector area
patterns are expanded by the engine into plain lines and shapes inside
the draw list. See `2026-12-21-vector-hpgl-and-180-design.md`.

## Left to the builder

- The draw-list format and how it crosses the bridge (`flutter_rust_bridge`
  types or a compact binary), within the triangles rule above.
- The prepared-chart format and where it is cached.
- The draw-list cache: size of an area, which zooms, eviction (must be
  bounded).
- How the Flutter vector layer is built (a custom `flutter_map` layer or
  painter) and how it batches drawing.
- Text placement within S-52's rules (text groups, priorities), done in the engine.
- Which OpenCPN S-52 code and assets to port and which to rewrite.
- The order S-57 and CM93 are built in within stage 2.
