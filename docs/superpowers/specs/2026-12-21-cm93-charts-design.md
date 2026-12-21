<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Vector charts part 3: CM93 charts — design

Date: 2026-12-21. Status: draft for approval. Both questions answered by the user
2026-12-21. Issue #27. Stage 2 of the main design
(`2026-12-19-dhruva-nav-design.md` §8: "CM93 via OpenCPN's GPL reader").

OpenCPN references are to commit `bf400eb05242c8f67dd28d99ad17cd5a25032e47`
(2026-12-20) of `github.com/OpenCPN/OpenCPN`. `cm93.cpp` is
`gui/src/cm93.cpp`, `cm93.h` is `gui/include/gui/cm93.h`.

## Why

CM93 (version 2) is C-Map's older worldwide vector chart set. Many OpenCPN
users have one and use it where they have no official ENC, often as the
only vector chart for a whole passage. Dhruva means to do what OpenCPN
does, so it should open a CM93 set the way OpenCPN does and draw it with
the same S-52 look as its S-57 charts.

## What CM93 is (from OpenCPN's reader)

**A set is a folder tree, not one file.** The root holds folders named by
eight digits (`03900840`), each a 20° × 20° block, and in each one folder
per scale level (`Z`, `A` … `G`, either case). The files in a level folder
are cells named `0LLLOOOO.L` for the base cell and `ALLLOOOO.L`,
`BLLLOOOO.L` … for its subcells (`loadsubcell`, `cm93.cpp:4297-4477`;
file name built at 4321-4327). OpenCPN recognises a root by an
eight-digit folder holding a one-letter A–G folder
(`chartdbs.cpp:2114-2178`). A full set is large: the test set on the
author's machine has about 30,000 cell files and 1.9 GB.

**Dictionary files come with the set.** `CM93OBJ.DIC` maps class numbers
to S-57-style acronyms; `CM93ATTR.DIC` (or `ATTRLUT.DIC`) maps attribute
numbers to acronyms and value types (`cm93_dictionary::LoadDictionary`,
`cm93.cpp:573-909`). OpenCPN looks for them in the root and up the path
(`FindAndLoadDictFromDir`, 6207-6291). OpenCPN does not ship them.

**Scale levels.** Eight levels, each a fixed scale and cell size
(`Get_CM93_CellIndex`, 1046-1099; `cm93chart::Init`, 2428-2541):

| Level | Scale | Cell size |
|---|---|---|
| Z | 1:20,000,000 | 40° |
| A | 1:3,000,000 | 20° |
| B | 1:1,000,000 | 10° |
| C | 1:200,000 | 4° |
| D | 1:100,000 | 1° |
| E | 1:50,000 | 20′ |
| F | 1:20,000 | 20′ |
| G | 1:7,500 | 20′ |

Cells run from 80° S to 80° N (`GetVPCellArray` clips at 79.99999°,
2135-2138; whole-set extent 4029-4033).

**The byte obfuscation.** Every byte of a cell file is passed through one
fixed 256-entry substitution table: `Table_0` (507-531), XORed with 8 to
make the encode table, and inverted to make the decode table
(`CreateDecodeTable`, 942-952; `read_and_decode_*`, 954-1044). There is no
key, no per-user or per-set secret and no licence check: the same table
decodes every CM93 v2 file. After decoding, numbers are little-endian
(OpenCPN reads them raw on little-endian machines). A check of 300 cells
of the test set: every one decodes and passes the length check below.

**A cell file** (`Ingest_CM93_Cell`, 1653-1727):
1. A prolog: a `u16` and two `i32` whose sum must equal the file length,
   else the cell is corrupt (1676-1685).
2. A 128-byte header (`read_header_and_populate_cib`, 1235-1334): the
   cell's lat/lon box, its box in Mercator metres, and the counts of every
   table that follows.
3. The edge table: per edge a point count and that many `(u16 x, u16 y)`
   points (1336-1397).
4. The 3-D point table (soundings): per record a count and that many
   `(x, y, z)` (1399-1431).
5. The 2-D point table (point objects) (1433-1447).
6. The feature table (1449-1651): per object a class number, a geometry
   byte, a byte count, then the geometry (edge references for lines and
   areas, a point index, or a 3-D record index), related objects, and an
   attribute block.

**Geometry byte.** The low four bits give the kind: 1 point, 2 line,
4 area, 8 soundings (1477-1568). `0x10` means related objects (a list of
object indices), `0x20` one extra `u16`, `0x80` an attribute block
(1570-1626). An edge reference is a `u16`: the low 13 bits are the edge
index, bit 2 of the top three means "use the edge backwards" (1500-1510,
2654-2690).

**Coordinates.** Points are `u16` steps across the cell's box in a
spherical Mercator on a sphere of radius 6,378,388 m (the International
1924 semi-major axis, `cm93.h:104`); `Transform` turns them into lat/lon
(2913-2927). OpenCPN treats the result as WGS 84.

**Soundings.** `z ≥ 12000` means `z − 12000` metres, else `z / 10` metres
(2874-2878).

**Attributes.** Value types from the dictionary: byte, word (÷ 10), long,
float, string, "complex" string (skip 3 bytes), and list of bytes
(`cm93_attr_block::GetNextAttr`, 2935-3006; decoding 3245-3342).

**Mapping to S-57.** CM93 classes and attributes are mostly S-57 acronyms
already. OpenCPN changes a few (`CreateS57Obj`, 3180-3866):
- classes: `ITDARE`→`DEPARE`, `_m_sor`→`M_COVR`, `SPOGRD`→`DMPGRD`,
  `FSHHAV`→`FSHFAC`, `OFSPRD`→`CTNARE` (3214-3222);
- `COLMAR` becomes `COLOUR` through a colour table (`translate_colmar`,
  3106-3178; used at 3345);
- `QUASOU` and `CATLIT` integers become text lists (3352-3360);
- on `$AREAS`, `$SCODE` `II25` becomes `BACKGROUND` (3362-3368);
- an aid to navigation with `INFORM` but no `OBJNAM` gets `INFORM` as its
  name (3419-3447);
- `RECDAT`/`_dgdat` of `M_COVR` is the cell's edition date (3371-3388).
The CM93-only classes (`$AREAS`, `$LINES`, `$CSYMB`, `$TEXTS`, `_texto`,
`_slgto`, `_boygn`, `_bcngn`, `_extgn` …) have S-52 look-ups in OpenCPN's
`chartsymbols.xml`, which Dhruva already ships unchanged.

**Coverage.** Each cell's `M_COVR` areas (`_m_sor`) are where it has
data; their outer rings join into the level's coverage (3463-3566,
`ProcessMCOVRObjects` 4060-4183).

**How OpenCPN picks a level.** From the view's scale and fixed breaks
(`scale_breaks`, 4731-4740; `GetCMScaleFromVP`, 4746-4790), adjusted by a
"CM93 detail" setting (4755-4777), then one level finer if the view would
be more than 4× overzoomed (4782-4787). If the chosen level has no cell
at the view centre, or its coverage does not hold the centre, it steps to
coarser levels (`PrepareChartScale`, 4808-5005). When drawing, the parts
of the screen the chosen level does not cover are filled from the next
coarser levels in turn (`DoRenderRegionViewOnDC`, 5513-5799, loop at
5604-5630).

**How OpenCPN quilts CM93 with other charts.** The whole set is one
"composite chart" covering 80° S to 80° N (`quilt.cpp:104-110`). It is
added to the quilt last, "so that it would not displace possible raster
or ENCs of larger scale" (`quilt.cpp:2137-2170`, `2229-2236`): CM93 fills
only what no other chart covers.

**CM93-only drawing rules in OpenCPN's S-52 code.** No text for
`BUAARE`, `SEAARE`, `LNDRGN` and `LNDARE` (CM93 has `_texto` objects for
those names) (`libs/s52plib/src/s52plib.cpp:2397-2414`); light symbols
limited in size because CM93 lights lack SCAMIN (`s52plib.cpp:7190-7210`).

**Offsets.** Each `M_COVR` may carry `_wgsox` and `_wgsoy`: a shift to
WGS 84 in metres. OpenCPN reads and shows them but does not apply them
(the subtractions are commented out, `cm93.cpp:232-235`, 5444-5447). It
applies only *user* offsets: the "CM93 Offset Dialog" (context menu,
`canvas_menu.cpp:572-574`, `1435-1450`; dialog `cm93.cpp:6400-6705`) lists
the `M_COVR` areas in view and lets the user set an X and Y offset in
metres, −10,000 to 10,000 (6477-6495). The value is stored per area,
keyed by cell index, subcell and object number, in Mercator metres
(ground metres ÷ cos(latitude), `OnOffSetSet` 6565-6572,
`ReadWKB`/`WriteWKB` 139-215), in a cache file under OpenCPN's data
folder (`covr_set::Init`, 312-417). The offset is subtracted from every
object of that area (3591, 3650, 3786, 3860), so a positive X moves the
chart west.

**Compressed cells.** OpenCPN also opens `<cell>.xz` (4367-4460).

**Things in OpenCPN's reader not to copy.** Reading the code against the
format:
- `read_3dpoint_table` moves to the next record by one point, not by the
  record's point count (1427), so a second record would overwrite the
  first. In the test set every cell has at most one 3-D record, so it
  does no harm there; Dhruva reads records end to end.
- Edge and related-object indices are checked with `>` where `>=` is
  needed (1500, 1536, 1595); point and 3-D record indices are not
  checked at all (1553-1575).
- Table sizes from the header go straight to `malloc` (1302-1332).
- An edge's `y_min` is compared against `y_max` (1384).
- `BuildGeom` switches on the whole geometry byte (2555-2587) while the
  reader uses its low four bits, so an unlisted flag mix gets no
  geometry.
- Objects with no geometry (geometry byte `16`, a parent of related
  objects) get a placeholder primitive and no drawing (2899-2901,
  3813-3817).

## Goals

- A CM93 v2 set in a chart folder opens and draws, at every zoom, with
  S-52 symbology, through the same pipeline as S-57 cells.
- Level choice and filling match OpenCPN closely enough that a CM93 user
  sees the same detail at the same zoom.
- A damaged cell is reported by its file name and skipped; the rest of
  the set draws. Nothing in the reader panics on any input.
- Tap-for-details works on CM93 objects as on S-57 objects.
- Users can correct a misplaced CM93 area with an offset, as in OpenCPN
  (decided: the offset screen is built in this part).

## Non-goals

- CM93 version 3, C-Map's newer encrypted formats, oeSENC, or anything
  that needs a key, a licence file or a dongle. Out of scope for good.
- Writing CM93, or converting CM93 to S-57 files.
- Applying the `_wgsox`/`_wgsoy` values automatically (OpenCPN does not).
- Importing OpenCPN's saved CM93 offsets.
- A separate "CM93 detail" slider: the existing chart detail setting is
  used (my call, below).

## Anti-goals (failure even if it works)

- CM93 hides a better chart: an official ENC or raster chart the user has
  is covered by CM93 where both have data.
- CM93 data looks official. A user tapping a CM93 object must be able to
  see it came from CM93.
- One bad cell stops the set, or the app, from opening.
- Opening a set makes the app read all 30,000 cells, at scan or at first
  draw.
- Dhruva ships CM93 data, dictionary files, or tells people where to get
  them.

## Constraints

- `CLAUDE.md` in full: logic in Rust; bad cells reported by name and
  skipped; bounded caches; Day, Dusk and Night; Compact and Comfortable;
  safety rules untouched; tests first; real-chart tests `#[ignore]`d.
- Reuse the S-52 pipeline (`dhruva-s52`): the same `Feature`,
  `PreparedCell`, `build_draw_list`, `pick`, draw lists and painters. No
  second S-52 path.
- GPL-3.0-or-later; the port keeps OpenCPN's notice.
- Offline. Linux and Android.

## Approaches considered

| Approach | Trade-off | Decision |
|---|---|---|
| A. **Port the reader to Rust; it turns each CM93 cell file into the existing S-57 feature types**, so everything after reading is shared | One reader to write and test (about 1,500 lines of OpenCPN's are format code); no C++; every later S-52 fix helps CM93 too. | **Chosen** (my call) |
| B. Wrap OpenCPN's C++ reader through FFI | Reuses tested code, but it is tied to wxWidgets and OpenCPN's `s57chart`, brings C++ builds to Android, and carries the memory bugs listed above into the engine. | Rejected |
| C. Convert CM93 to S-57 `.000` files on disk, then open those | Needs an S-57 writer and doubles disk use, for no gain over A. | Rejected |

This closes main design §10's "CM93: port or wrap": port.

For how CM93 sits in the quilt there are two ways:

| Approach | Trade-off | Decision |
|---|---|---|
| Q-a. **CM93 is an underlay**: it fills only where no other chart covers, whatever the scales (OpenCPN's rule) | Official charts always show where the user has them. CM93 never needs its coverage worked out before drawing raster tiles, so no scan of the set. | **Chosen** (user, 2026-12-21) |
| Q-b. CM93 competes by scale like an ENC | A CM93 G cell (1:7,500) would beat a 1:20,000 ENC. Raster tiles would need CM93 coverage to clip themselves, which means reading CM93 cells to draw any raster tile. | Rejected |

## How

### 1. Finding a set (catalog)

- While walking chart folders, a folder that holds an eight-digit folder
  which holds a one-letter `Z`/`A`–`G` folder (any case) is a CM93 root,
  as `chartdbs.cpp:2114-2178`. The walk does not go into a root: the set
  becomes **one** catalog entry, `ChartKind::Cm93`, named after the root
  folder. A root found inside another root is not added again. *(my call)*
- At scan the entry reads only the dictionary. Dictionary files are looked
  for in the root, then in each folder above it up to the chart folder,
  case-insensitively. A root with no usable `CM93OBJ.DIC` and attribute
  dictionary is reported by its folder name and skipped. *(my call;
  OpenCPN's whole-tree search is not copied)*
- No cell is read at scan. The entry's bounds are 80° S to 80° N, all
  longitudes. The CM93 cells also take part in chart groups and "hide this
  chart" as one chart.

### 2. Reading a cell (`dhruva-cm93`, a new crate)

A new crate `crates/dhruva-cm93`, depending on `dhruva-core` and
`dhruva-s57` (for `S57Cell`, `Feature`, `Geometry`). The ported file keeps
OpenCPN's copyright notice (`cm93.cpp:1-16`, David S. Register, GPLv2+)
beside Dhruva's SPDX line.

- The whole file is read into memory (with a size cap, see §9), decoded
  with the table, then parsed from the buffer. Every count and index is
  checked against what is left in the buffer and against the table it
  points into **before** anything is allocated or read. A failed check
  makes the cell `Corrupt` with a short reason. *(rulings below)*
- Numbers are little-endian. Strings are bytes up to a zero, read as
  Latin-1. *(my call: CM93 text is 8-bit; Latin-1 never fails)*
- Edges are built once per cell. A line is its edges in order, each turned
  if marked backwards; an area's rings close when the end point meets the
  ring's start (`BuildGeom`, 2543-2911). The first ring is the outer one,
  as OpenCPN takes it for `M_COVR` (3483); rings are then wound as the
  S-57 reader winds them (outer clockwise, holes counter-clockwise). An
  area ring that never closes is dropped, with the rest of the area kept.
- Soundings follow the `z` rule above. Points and soundings get their
  geometry from the 2-D and 3-D tables.
- The geometry kind is the low four bits of the geometry byte everywhere.
  An object with no geometry is dropped, as OpenCPN draws nothing for it.
  Related-object lists are read (to stay in step) and not kept: no S-52
  rule Dhruva runs needs them. *(my call)*
- Attributes are decoded by the dictionary's types and turned into the
  text values `Feature.attrs` holds, with OpenCPN's mapping above
  (renames, `COLMAR`, `QUASOU`/`CATLIT`, `II25`, `INFORM`→`OBJNAM`). An
  attribute of unknown type ends the object's attribute list (its length
  is unknown) and the object keeps what was read. *(my call; OpenCPN
  carries on reading at a wrong place)*
- An unknown class number drops that object, as OpenCPN does (3202-3211).
- Every point goes through the Mercator transform with that area's offset
  (§7) and then to lat/lon in −180..180. A cell crossing 180° is handled
  as S-57 cells are since PR #21 (`2026-12-21-vector-hpgl-and-180-design.md`).
- The result is an `S57Cell`: name `<level><cell index><subcell>`, scale
  the level's scale, edition from `M_COVR`'s `RECDAT` (year), features,
  `coverage` = every `M_COVR` outer ring, `bounds` from the header. A new
  field (or the `CellMeta`) marks the cell as CM93 (§6).
- `.xz` cells are opened with a pure-Rust decoder (e.g. `lzma-rs`, MIT),
  in memory, refusing more than the cap of §9. *(my call: no C library,
  so Android builds stay simple)*

**Rulings on OpenCPN's code** (each gets a test with a hand-made cell):
R-a 3-D records are read end to end; R-b every index uses `<` its table
size; R-c point and 3-D indices are checked; R-d no allocation from a
header count until the bytes are there; R-e geometry kind is the low four
bits; R-f edge boxes are worked out correctly (or not at all: Dhruva
computes feature bounds from points).

### 3. Prepared form and memory

- A CM93 cell is decoded straight from its file each time it is loaded;
  no `.dpc` is written. Cells are small (the test set's largest is 1.2 MB)
  and decoding is a table look-up and a parse. The plan adds a timing test
  (release build, the largest cell of a real set); if one cell takes more
  than 100 ms on the desktop, CM93 cells get `.dpc` files like ENCs, kept
  under a byte cap. *(my call)*
- Loaded cells go into the existing `PreparedCache` (memory, by bytes),
  shared with ENC cells, keyed by the cell's path **and** its offset
  version, so changing an offset never shows a stale cell. The cache
  learns to load through a reader other than `open_prepared`. *(my call)*
- "Does this cell exist?" answers (OpenCPN's `m_noFindArray`, 4332-4440)
  are kept in a bounded map per set (at most 4,096 entries, oldest
  dropped). *(my call)*

### 4. Levels and cells per tile

Tiles are drawn on their own, so the level must depend on the tile's zoom
only, not on what is at the view centre, or neighbouring tiles would
choose differently and show seams. *(my call)*

- **Level for zoom `z`:** OpenCPN's `GetCMScaleFromVP` with the tile's
  view scale in place of the screen's: the finest level whose break in
  `scale_breaks` is above the view's metres-per-pixel figure, the detail
  setting's adjustment, and the "more than 4× overzoomed: one level finer"
  step. The plan fixes the constants with a table test (zoom → level) that
  matches OpenCPN on a 96 dpi screen. The chart detail setting
  (`QuiltSettings::detail`, −5..+5) feeds OpenCPN's CM93 adjustment
  (4769). *(my call: one detail setting, not two)*
- **Cells:** every cell of that level whose square meets the tile, with
  its subcells (`0`, then `A`, `B` … until one is missing, as
  2050-2080), plus the cells of every coarser level that meet the tile.
  They go to the builder coarse to fine. The builder's coverage `ClipOut`
  already makes a finer cell hide a coarser one only where the finer one
  has data, and already skips a cell the tile lies wholly inside a finer
  cell's coverage. That is OpenCPN's "fill from coarser levels"
  (5604-5630) without new code. Finer levels than the chosen one are not
  loaded.
- Cells of one level that overlap are drawn finest subcell last, in file
  order. *(my call)*

### 5. Quilting with S-57 and raster charts

*Decided by the user 2026-12-21: the official chart wins; CM93 only fills
the gaps (Q-a).*

- A CM93 set is drawn under every other chart, whatever the scales: base
  map, then CM93, then KAPs, ENCs and tile packs as today. It is never
  the quilt's reference chart and needs no usable-scale range: an active
  set is included in every tile, at every zoom, between 80° S and 80° N.
- Raster tiles are never clipped by CM93: rasters draw over the sea and
  base map as now, and the vector layer above them must leave out what a
  KAP covers. So every KAP selected for the tile cuts every CM93 cell
  (`clip_out`), and every ENC cell's coverage cuts every CM93 cell. In the
  builder this is one rule: cells are ordered by (kind tier, scale), CM93
  coarsest of all, and a raster cuts any cell of a lower tier or coarser
  scale. `TileRenderer::vector_cells_for` and the ordering in
  `build_draw_list` change to that rule; S-57-only tiles draw exactly as
  before (a test proves it). *(my call)*
- Tile packs (MBTiles) and base maps stay an underlay (ruling R22): CM93
  draws over a tile pack where CM93 has data. Users who want the pack use
  a chart group without CM93. *(my call; same rule as for ENCs)*

### 6. Drawing: changes inside the S-52 pipeline

All in `dhruva-s52`, small and named:

1. **`$` attributes match.** `condition_holds` (`portray.rs:118-126`)
   returns false for `$` acronyms. It is changed to match them like any
   other attribute. S-57 features have no `$` attributes, so S-57 drawing
   cannot change; the CM93 look-ups (`$SCODEBACKGROUND` …) start working.
2. **CM93-only text rule.** For cells marked CM93: no text for `BUAARE`,
   `SEAARE`, `LNDRGN`, `LNDARE`, as `s52plib.cpp:2397-2414`.
3. **Light size limit.** OpenCPN caps light symbol size on the chart
   because CM93 lights lack SCAMIN (`s52plib.cpp:7190-7210`). Ported for
   CM93 cells only. *(my call: S-57 drawing must not move)*
4. **Lower-case classes.** CM93 classes such as `_texto` and `_slgto`
   already have look-ups in `chartsymbols.xml`; the plan checks the
   look-up search is case-sensitive and finds them, and adds a test per
   CM93-only class found in a real set.

Labels: CM93 text and symbols take part in the same label placement as
S-57 labels, and a CM93 label under a finer chart's coverage is left out
like any coarse cell's. *(my call: one rule for all vector labels)*

### 7. Offsets

*Decided by the user 2026-12-21: build the offset screen in this part.
It opens from the tap-for-details sheet and works in the quilted view;
offsets are saved per area; it works in Compact and Comfortable and in
Day, Dusk and Night.*

What OpenCPN offers: a "CM93 Offset Dialog…" item in the chart's
right-click menu, shown only in single-chart mode (not quilting) with the
CM93 composite as the chart, and not with basic menus
(`canvas_menu.cpp:571-575`, opened at 1435-1452). It lists the CM93 areas
in view and sets an X and Y offset in metres, −10,000 to 10,000, for the
selected one (`cm93.cpp:6400-6532`, 6565-6592). Offsets are saved in
OpenCPN's CM93 cache file, per set and level, and reloaded at start
(`covr_set::~covr_set` 287-310, `covr_set::Init` 312-417,
`WriteWKB`/`ReadWKB` 139-215). Dhruva's screen differs in being reachable
while quilting, from the tap-for-details sheet.

- An offset belongs to one CM93 area: set, level, cell index, subcell and
  the `M_COVR` object's number (OpenCPN's key). It is stored as ground
  metres east and north in the engine store, so it survives restarts and
  works offline. *(my call)*
- **Direction is plain:** "move this area 30 m east". The engine turns it
  into Mercator metres (÷ cos of the area's middle latitude, as OpenCPN)
  and applies it to every point of every object whose position falls in
  that area, plus the area's coverage ring, while reading the cell. So
  drawing, coverage, quilt clipping and tap-for-details all agree.
  OpenCPN's sign is the opposite (positive X moves west); Dhruva's
  screen says "east"/"north" and stores those. *(my call)*
- Range ±10,000 m each way, as OpenCPN.
- Changing an offset bumps that set's offset version: cached cells and
  draw lists of that set are rebuilt.
- An offset is a setting: an AI assistant (stage 6) may only propose one
  as a draft for a person to approve.
- `_wgsox`/`_wgsoy` are not applied, as OpenCPN; the offset screen shows
  them as "chart's own WGS 84 shift" so a user can copy them by hand.

**Screen.** Tapping a CM93 chart shows the object list as for S-57
(`chart_objects_sheet.dart`). Its header names the CM93 area under the
tap and has an **Adjust position** button. That opens a sheet over the
chart with: the area name and scale; East/West and North/South values in
metres, each with − and + buttons (steps 1, 10, 100 m) and a field; the
area's outline drawn on the chart and moving live as values change; and
**Save**, **Reset to 0** and **Cancel**. The chart stays visible and
pannable behind it. Sizes come from `DhruvaSizes.of(context)`; tap
targets meet the 40 / 48 px floors; Day, Dusk and Night colours as every
sheet. Tested in Compact and Comfortable. *(my call)*

```
┌───────────────────────────────────────────┐
│ CM93 area E 03900840 · 1:50,000           │
│ East  [ −100 ][ −10 ][ −1 ]  30 m [ +1 ][ +10 ][ +100 ] │
│ North [ −100 ][ −10 ][ −1 ]   0 m [ +1 ][ +10 ][ +100 ] │
│ Chart's own WGS 84 shift: 12 m E, 4 m S   │
│        [ Reset to 0 ] [ Cancel ] [ Save ] │
└───────────────────────────────────────────┘
```

Any area with an offset shows "Position adjusted by you: 30 m E" in its
object details.

### 8. Telling the user it is CM93

- The charts list shows the set as one chart: "CM93: <folder name>".
- Every CM93 object's details show its source as "CM93 (not official),
  <level> <cell>, <year>". *(my call)*
- Nothing else changes in the chart screen: no badge, no banner.

### 9. Bad input and limits

- Reading never panics: the reader works on a checked buffer, and every
  call into it is wrapped in the existing `catch_panic`.
- A cell that fails (corrupt, unreadable, too big, bad `.xz`) is left out
  of that tile and named in `Engine::chart_errors` the first time, by its
  file path, exactly as an ENC that fails at draw time (`engine.rs`
  around 873-1001). The list is already per generation; CM93 entries are
  capped at 200 per set, then one line "and N more CM93 cells". *(my call)*
- File size cap: 16 MiB for a cell, after `.xz` decompression too (the
  test set's largest is 1.2 MB). *(my call)*
- A missing or bad dictionary: the whole set is reported by folder name
  and skipped (§1).
- Every other chart loads whatever happens to CM93.

### 10. Safety

- No safety logic changes. Anchor watch, route following and the Boat GPS
  rule do not read chart data.
- For later stages: any future check that reads chart depths (the routing
  safety check of stage 5) must know a feature came from CM93 (the cell
  mark of §2). OpenCPN keeps CM93 out of its chart-safety "atlas" for the
  same reason (`chart_safety_facade.cpp:1828-1832`). Noted here; nothing
  built now.

### 11. Licence and what Dhruva may ship

- The reader is a port of OpenCPN's GPLv2-or-later code, used under
  GPL-3.0-or-later; the ported file keeps OpenCPN's notice. Debian ships
  OpenCPN's source with `cm93.cpp` in its main archive under GPL-2+ (it is
  not among the files Debian strips: Debian's `copyright` file for
  `opencpn`, `Files-Excluded`).
- The obfuscation is a fixed public table with no key; OpenCPN has
  published it for over 15 years. Dhruva does nothing OpenCPN does not.
- **Dhruva ships no CM93 data, no `.DIC` files and no links to CM93
  downloads**, in the app, docs or tests. Whether a user may use a given
  CM93 set is between them and its owner; the app's existing "Not for
  primary navigation" stands.
- Test cells are made by a test writer that encodes with the table
  (`tests/support/cm93_writer.rs`), with a small made-up dictionary in the
  test folder. Real cells are never committed.
- CM93/3 and every keyed or encrypted format stay out of scope. The
  iOS note in main design §3 (borrowed GPL code kept out of a store build)
  now also covers this crate.

### 12. Tests

- Unit tests with written cells: prolog check; each table; every ruling
  R-a … R-f; truncated file at every table boundary → `Corrupt`, no panic;
  4 KiB of random bytes → `Corrupt`; a header claiming 65,535 records in a
  100-byte file → `Corrupt` without a large allocation; backwards edges;
  area with a hole; soundings both sides of 12000; every attribute type;
  every OpenCPN rename; unknown class dropped; `.xz` cell; `.xz` bomb
  refused; a cell across 180°.
- Catalog: a written set is one entry; a nested root is not added twice;
  a root with no dictionary is reported by name and the rest loads.
- Quilt (Q-a): a KAP and an ENC over a CM93 area each hide CM93 where they
  cover and only there; a raster tile is identical with and without CM93;
  an S-57-only tile's draw list is byte-identical before and after this
  change.
- Levels: zoom → level table; a tile where the chosen level lacks
  coverage is filled from the next coarser level with no gap.
- Offsets: a 100 m east offset moves features, coverage and pick by 100 m
  ± 1 m; cache key changes; offset survives an engine restart; the
  offset sheet in Compact and Comfortable, Linux and Android densities.
- Night: a CM93 tile has no white pixel.
- Real sets: `#[ignore]`d unless `DHRUVA_TEST_CM93` points at a CM93
  root. They open every cell of every level (no panic; the share that
  fail must be 0 on a good set), draw one tile per level, and time the
  largest cell in `--release`, as the S-57 tests do with
  `DHRUVA_TEST_ENC`.

## Questions for the user

1. *Answered 2026-12-21:* where CM93 and an official chart (ENC or
   raster) cover the same water, the official chart wins and CM93 only
   fills gaps (§5).
2. *Answered 2026-12-21:* build the offset screen in this part (§7).

## Left to the builder

- Crate layout inside `dhruva-cm93` and how `ChartSource` hands a tile's
  cells to the engine (today `as_vector` returns one `EncChart`).
- Exact zoom → level constants, within the table test of §4.
- How the offset version reaches the cache keys and draw-list cache.
- Where in the object sheet the offset button sits, within §7.
