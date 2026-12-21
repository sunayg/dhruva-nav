<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Vector charts: HPGL line styles and patterns, and cells across 180°

Date: 2026-12-21. Status: approved 2026-12-21 (the user approved decision 1, "yes, plain lines"). Issues #8 and #9. This follows
`2026-12-20-vector-chart-drawing-design.md` (approved) and ruling R13 in
`../plans/2026-12-20-vector-charts-s57-decisions.md`.

OpenCPN is read at commit `6994b847`
(`https://github.com/OpenCPN/OpenCPN/blob/6994b847/<path>#L<n>`). Citations
below are `file:line` at that commit.

## Why

**#8.** S-52 defines all 57 complex line styles (`LC`) and 25 of the 30 area
patterns (`AP`) as vector drawings in HPGL. Part 1 draws an `LC` as a plain
solid line and fills an `AP` only when a symbol of the same name exists.
The result:

- A cable, a pipeline and a restricted-area edge all look the same.
- The eight patterns that OpenCPN draws from bitmaps draw nothing, because
  none of them has a same-named symbol. These are FOULAR01/02, CROSSX01/02,
  NODATA04, FSHFAC04, FSHHAV02 and MARSHES1. FOULAR01 is the foul-ground
  fill of obstructions (`csp/obstrn.rs`).
- Part 1's repeat lengths and pattern spacing differ from OpenCPN's.

**#9.** A cell whose coverage crosses 180° is read, but several places
assume longitudes do not wrap:

- The cell-bounds fallback takes the min and max of the longitudes.
- Point-in-ring tests use raw longitudes.
- The raster mask under ENC coverage projects each point on its own, so a
  ring crossing 180° turns into a band across the whole world.
- The builder's `Frame::world_of` brings each point within half a world of
  the tile. That fails on tiles 180° or wider (zoom 0).
- A tap's longitude is not normalised.

## Decisions

### HPGL (#8)

1. **The builder expands HPGL into ordinary draw-list items.** Each repeat
   of a line style and each tile of a pattern becomes `Line` items (solid)
   and, for HPGL polygon fills, `Triangles` items. The work is done in tile
   units at the tile's zoom and `px_per_mm`, with colours as S-52 tokens.
   - No draw-list format change, no Dart change, no bridge change. The two
     painters draw these items alike, except that the app draws bitmap
     pattern marks (`Symbol` items) in its label pass, over lines, where the
     engine painter keeps them in the pattern rank. The two differ in that
     draw order until a follow-up fixes the app (ruling R37).
   - Lines stay sharp at any density, and Day, Dusk and Night come from the
     colour tables as for every other item. Night therefore follows S-52
     with no white.
   - *This departs from the approved design's "the symbol and pattern
     library is sent to the app once".* Draw lists grow where there are
     patterns. The app already rasterises a tile's geometry once (R36).
     The user approved this exception on 2026-12-21.
2. **HPGL is parsed once**, when the library loads, into strokes, fills and
   circles in HPGL units (0.01 mm):
   - Commands: `SP`, `SW`, `ST`, `PU`, `PD` (with no arguments: a dot one
     pixel long, `s52plib.cpp:12265-12267`), `CI`, `PM`, `FP`.
     `RenderFromHPGL::Render` is at `s52plib.cpp:12213-12339`.
   - The pen letter picks a colour from the colour reference, which is
     groups of six characters (letter + token). An unknown letter takes the
     first colour (`findColorNameInRef`, `s52plib.cpp:11928-11934`). The
     letter may be `\` (DIAMOND1).
   - A bad command is logged and skipped. The parser never panics, and no
     buffer is fixed in size.
   - Line width is `SW n` S-52 units, drawn as `n` logical px, as other
     lines are (R30; OpenCPN `SetPen`, `s52plib.cpp:11944-11953`). With no
     `SW` the width is 1 (`s52plib.cpp:12226`).
   - `ST` sets fill opacity (`(4 − n) × 64`, capped at 255,
     `s52plib.cpp:12249-12251`). Draw-list lines have no alpha, so lines
     ignore it. Only PLNRTE03 (a mariner's route) uses it.
   - A circle outline is a polyline of at most 10° steps. A circle inside
     `PM` is filled.
3. **Complex lines (`LC`) follow OpenCPN's `RenderLC` and `draw_lc_poly`**
   (`s52plib.cpp:5540-5760`, `6547-6835`):
   - The repeat length is `width + origin.x − pivot.x`
     (`s52plib.cpp:5562-5565`, with the mapping in `chartsymbols.cpp:530-540`
     and `s52s57.h:160-176`). For ACHARE51 that is 32.28 mm, not 30.30 mm.
   - Each path is first reduced by Douglas-Peucker at 2 px
     (`s52plib.cpp:5575-5579`, `reduceLOD` 5891-5906). The whole path is
     reduced in world units at the tile's zoom, so neighbouring tiles agree.
   - Per segment:
     - A segment under 1 px is skipped (`s52plib.cpp:6606`).
     - A segment no longer than one repeat is drawn as a plain line.
     - Otherwise the HPGL is drawn from the segment's start, turned to the
       segment's direction about the style's pivot, every repeat while
       `s + repeat < length` (`s52plib.cpp:6623-6643`). Then a plain line
       runs from the last repeat to the segment's end (`6645`).
   - Plain lines use the first colour, 1 unit wide
     (`s52plib.cpp:5569-5571`).
   - There is **no solid line under the repeats**, and no same-named symbol.
   - A tile emits every repeat whose drawing reaches into the tile or its
     64-unit margin. The painters clip it at the tile edge.
4. **Which side is inside.** HPGL `+y`, turned with the line, lies to the
   right of travel on screen. S-57 area rings in Dhruva run with the area on
   the right: exterior clockwise, holes anticlockwise
   (`dhruva-s57 geometry.rs`). So the tick side of a symbolised edge (the
   T of ENTRES51, ADMARE01) falls inside the area. OpenCPN assumes one fixed
   winding (`s52plib.cpp:5554-5558`, `6554`). A test pins this, on a ring
   and on the reader's edge strokes.
5. **Vector patterns (`AP`) follow OpenCPN's `CreatePatternBufferSpec`**
   (`s52plib.cpp:10188-10330`):
   - The pattern cell is the box from origin to origin + size, grown to
     hold the pivot, plus the minimum distance on both axes
     (`s52plib.cpp:10209-10225`).
   - The drawing sits at `hpgl − box.min` within its cell
     (`s52plib.cpp:10311-10316`).
   - Rows alternate half a cell only for fill type `S`, as OpenCPN's
     non-GL fill does (`s52plib.cpp:8669`). OpenCPN's GL shader staggers
     every pattern: the compiled AP fragment shader
     (`s52shaders.cpp:310-329`; the variant at 287-307 is `#if 0`) shifts
     alternate rows by half a cell at 324-325 and never reads its
     `staggerFactor` uniform, which `s52plib.cpp:10002-10005` sets only for
     staggered patterns. Following S-52 here is a ruling.
   - The grid is fixed to the world, not the screen, so tiles line up and
     the fill does not slide while panning.
   - Pattern lines are clipped to the area (OpenCPN clips its texture to
     the polygon). A pattern fill polygon is drawn only when it lies wholly
     inside; no ENC pattern has one.
   - Spacing type `V` (scale-dependent) is drawn as constant. OpenCPN never
     reads it (`PASP` is unused in `s52plib.cpp`).
6. **Bitmap patterns.** OpenCPN prefers the bitmap whenever a pattern has
   one (`chartsymbols.cpp:322`, `572`). These eight patterns become
   entries in the symbol table, drawn as `Symbol` items on the same world
   grid:
   - The step is the bitmap size, as OpenCPN does (`chartsymbols.cpp:572–578`,
     `s52plib.cpp:10224–10225`); the minimum distance applies only to vector
     patterns.
   - Only grid points inside the area are drawn, and each bitmap is drawn
     whole. A bitmap can overhang the area's edge by up to its own size.
     OpenCPN clips exactly; a `Symbol` cannot be clipped to an area.
7. **Bounded.** The existing caps stay:
   - at most 4096 pattern cells and 4096 line repeats per feature per tile;
   - repeats and cells under 1 mm are not drawn.

### Cells across 180° (#9)

8. **Paths are unwrapped, then copied.**
   - A ring or path is made continuous in longitude: each point is moved
     by whole turns to within 180° of the one before, as
     `geometry::unwrap_lon` already does.
   - It is then drawn at whichever of the offsets −1, 0, +1 world wraps
     its box meets on the tile and its margin.
   - This replaces the per-point fix in `Frame::world_of`, and is used:
     - for features, coverage and raster clip rings in the builder;
     - for the pick;
     - for the raster mask in `render.rs`.
   - OpenCPN does the same in spirit: it projects each cell about its own
     centre longitude (`s57chart.cpp:2546`), and moves a longitude into
     the view's phase (`viewport.cpp:137-151`).
9. **Point-in-area tests** (DEPARE context in `portray.rs`, `in_rings` and
   `inner_point` in `cell.rs`) unwrap the ring. They then test the point at
   its longitude ±360 against the ring's longitude range.
10. **Bounds.** The fallback cell bounds (a cell with no M_COVR) are the
    wrap-aware union of the feature bounds. `Bounds` gains `union`.
    `Bounds` already allows `west > east`. OpenCPN lets a chart's east run
    past 180 and also tests a position at `lon + 360` (`chartdb.cpp:468-470`,
    `537-547`).
11. **What counts as bad.** OpenCPN refuses safety geometry whose
    longitude range exceeds 180° (`s57chart.cpp:4898`, `4943`). Dhruva
    treats these as bad:
    - A cell whose unwrapped coverage spans 180° of longitude or more, or
      whose coverage ring does not close after unwrapping (it wraps the
      world). *Amended during the build (ruling R42):* it is not refused.
      It opens with full-width bounds and empty coverage, flagged
      `covers_nothing`: it cuts nothing, but is still drawn and picked.
    - A single feature with that shape. It is dropped, with a warning
      naming the cell and the feature's class, and the cell still opens.
    - Neither ever panics.
12. **The app.** Tile x already wraps (`vector_layer.dart`, `x % n`).
    `objects_at` normalises the tap's longitude to −180..180 in the engine
    before it finds the tile.
13. **The test cell.** It is built with the test writer
    (`crates/dhruva-s57/tests/support/s57_writer.rs`) around 179.9°E to
    179.9°W. It holds M_COVR, a DEPARE area, a coastline and a point, and
    is drawn and picked from tiles on both sides at zooms 0, 4 and 12. A
    second, bad cell spans more than 180°.

## Asked

- *Expand HPGL in the draw list (decision 1) instead of a vector-symbol
  table sent once.* The user said "yes, plain lines" (2026-12-21). The
  bitmap patterns (decision 6) and OpenCPN's complex-line rule with no
  solid line under it (decision 3) stand too.

## Not in this work

- Vector-only sounding symbols (SOUNDG*), still drawn as text.
- Drawing `prefer-bitmap=no` symbols from their HPGL (about 30, e.g. light
  flares, current arrows). Today they are drawn from their bitmaps.
- Exact clipping of bitmap patterns at the area edge.
