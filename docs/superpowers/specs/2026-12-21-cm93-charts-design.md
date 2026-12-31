<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Vector charts part 3: CM93 charts — design

Date: 2026-12-21. Status: approved by the user 2026-12-21. All questions answered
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
file name built at 4321-4327). OpenCPN takes a folder as a root when the
first eight-digit folder in it holds a one-letter `A`–`G` folder
(`chartdbs.cpp:2114-2178`; `Z` is not tested). A full set is large: the
test set on the author's machine has about 22,000 distinct cells (30,000
files with a stray nested copy) and 1.9 GB.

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

Cells run from 80° S to 80° N (whole-set extent 4029-4033;
`GetVPCellArray` clips the north edge at 79.99999°, 2135-2138).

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
   byte, a byte count (which counts the object's own 4 header bytes),
   then the geometry (edge references for lines and areas, a point index,
   or a 3-D record index), related objects, and an attribute block whose
   length is what the byte count has left (1619-1634).

**Geometry byte.** The low four bits give the kind: 1 point, 2 line,
4 area, 8 soundings (1477-1568). `0x10` means related objects (a list of
object indices), `0x20` one extra `u16`, `0x80` an attribute block
(1570-1626); `0x40` carries no data (1616). An edge reference is a
`u16`: the low 13 bits are the edge index and bit 15 (`0x8000`) means
"use the edge backwards" (1500-1510, 2654-2690). Bit 13 marks an edge
another feature owns, as the S-57 MASK flag does (see "Area outlines"
below); bit 14 has no known meaning and is ignored, as OpenCPN ignores it. On the test set bit 13 is set on
almost every edge lying on a cell border, and on many others too.

**Coordinates.** Points are `u16` steps across the cell's box in a
spherical Mercator on a sphere of radius 6,378,388 m (the International
1924 semi-major axis, `cm93.h:104`); `Transform` turns them into lat/lon
(2913-2927). OpenCPN treats the result as WGS 84.

**Soundings.** `z ≥ 12000` means `z − 12000` metres, else `z / 10` metres
(2874-2878).

**Attributes.** Value types from the dictionary: byte, word (÷ 10), long,
float, string, "complex" string (skip 3 bytes), list of bytes, and an
`I` type OpenCPN marks "never seen" (`cm93_attr_block::GetNextAttr`,
2935-3006; decoding 3245-3342). OpenCPN never sets SCAMIN on CM93
objects, so CM93 is thinned only by its levels.

**Mapping to S-57.** CM93 classes and attributes are mostly S-57 acronyms
already. OpenCPN changes a few (`CreateS57Obj`, 3180-3866):
- classes: `ITDARE`→`DEPARE`, `_m_sor`→`M_COVR`, `SPOGRD`→`DMPGRD`,
  `FSHHAV`→`FSHFAC`, `OFSPRD`→`CTNARE` (3214-3222);
- `COLMAR` becomes `COLOUR` through a colour table (`translate_colmar`,
  3106-3178; used at 3345);
- `QUASOU` and `CATLIT` integers become text lists (3352-3360);
- on `$AREAS`, `$SCODE` `II25` becomes `BACKGROUND` (3362-3368);
- an aid to navigation with `INFORM` but no `OBJNAM` gets `INFORM` as its
  name (3419-3447). For CM93, aids are classes starting `LIT`, `BCN`,
  `BOY`, plus `LIGHTS`, `TOWERS`, `_slgto`, `_boygn`, `_bcngn`, `_extgn`
  (3421-3428, also 2300-2316);
- `RECDAT`/`_dgdat` of `M_COVR` is the cell's edition date (3371-3388).
The CM93-only classes (`$AREAS`, `$LINES`, `$CSYMB`, `$TEXTS`, `_texto`,
`_slgto`, `_boygn`, `_bcngn`, `_extgn` …) have S-52 look-ups in OpenCPN's
`chartsymbols.xml`, which Dhruva already ships unchanged.

**Coverage.** Each cell's `M_COVR` areas (`_m_sor`) are where it has
data; their outer rings are joined (union) into the level's coverage
(3463-3566, `ProcessMCOVRObjects` 4060-4183). About a third of the test
set's cells have two or more. In almost every cell the `M_COVR` objects
come after the other features. A few cells have none.

**How OpenCPN picks a level.** From `3000 / view_scale_ppm` (the
metres across 3,000 screen pixels) against fixed breaks (`scale_breaks`,
4731-4740; `GetCMScaleFromVP`, 4746-4790), adjusted by a "CM93 detail"
setting (4755-4777), then one level finer if that level's *break*
divided by the view's scale is over 4 (4782-4787). If the chosen level has no cell
at the view centre, or its coverage does not hold the centre, it steps to
coarser levels (`PrepareChartScale`, 4808-5005). When drawing, the parts
of the screen the chosen level does not cover are filled from the next
coarser levels in turn, stopping once the screen is full
(`DoRenderRegionViewOnDC`, 5513-5799, loop at 5604-5630). Cells load as
base cell `0` and then subcells `A`, `B` … until a letter is missing; a
missing `0` does not stop the subcells (2050-2080).

**How OpenCPN quilts CM93 with other charts.** The whole set is one
"composite chart" covering 80° S to 80° N (`quilt.cpp:104-110`). It is
added to the quilt last, "so that it would not displace possible raster
or ENCs of larger scale" (`quilt.cpp:2137-2170`, `2229-2236`): CM93 fills
only what no other chart covers.

**CM93 drawing rules in OpenCPN's S-52 code.** No text for `BUAARE`,
`SEAARE`, `LNDRGN` and `LNDARE` on CM93 charts (CM93 has `_texto`
objects for those names) (`libs/s52plib/src/s52plib.cpp:2397-2414`).
Light sector arcs of any light with no SCAMIN are shrunk to about
1,000 m on the chart (`s52plib.cpp:7196-7215`); written for CM93, the
rule applies to every chart.

**Offsets.** Each `M_COVR` may carry `_wgsox` and `_wgsoy`: a shift to
WGS 84 in Mercator metres, subtracted from the position like a user
offset (`Transform`, 2913-2927). OpenCPN reads and shows the raw values
but does not apply them (the subtractions are commented out,
`cm93.cpp:232-235`, 5444-5447). It
applies only *user* offsets: the "CM93 Offset Dialog" (context menu,
`canvas_menu.cpp:572-574`, `1435-1450`; dialog `cm93.cpp:6400-6705`) lists
the `M_COVR` areas in view and lets the user set an X and Y offset in
metres, −10,000 to 10,000 (6477-6495). The value is stored per area,
keyed by cell index, subcell and object number, in Mercator metres
(ground metres ÷ cos(latitude), `OnOffSetSet` 6565-6572,
`ReadWKB`/`WriteWKB` 139-215), in a cache file under OpenCPN's data
folder (`covr_set::Init`, 312-417). The offset is subtracted from every
object of that area (3591, 3650, 3786, 3860), so a positive X moves the
chart west and a positive Y moves it south. Which area an object belongs to: with one `M_COVR` in the
cell, all objects (3870-3877); else lines and areas by the centre of
their raw box (3580-3593, 3780-3790), points by the point (3645-3652),
soundings one by one (3716-3727); first area that holds it wins, none
means no offset. The area's own outline is not moved (3497-3500). The
dialog is opened from the right-click menu only in single-chart mode
(`canvas_menu.cpp:571-575`).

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
- The attribute block length is a subtraction from an unsigned byte count
  and can wrap round on a bad count (1625-1628).
- `GetNextAttr` moves 2 bytes for type `I` while `CreateS57Obj` reads 4
  (2948 and 3263). Every geometry byte on the test set is one `BuildGeom`
  lists, so the low-four-bits rule changes nothing on real data.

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

- CM93 hides another chart: an ENC, raster chart or tile pack the user
  has is covered by CM93 where both have data.
- CM93 data looks official. A user tapping a CM93 object must be able to
  see it came from CM93.
- One bad cell stops the set, or the app, from opening.
- Opening a set makes the app read all its cells, at scan or at first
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

- While walking chart folders, a folder is a **CM93 root** when it holds
  an eight-digit folder that holds a one-letter `Z` or `A`–`G` folder (any
  case; any such folder, not only the first), **and** the dictionaries
  are found (below). The walk does not go into a root: the set becomes
  **one** catalog entry, `ChartKind::Cm93`, named after the root folder. A
  root inside another root is not added again. *(my call)*
- Dictionaries (`CM93OBJ.DIC`, and `CM93ATTR.DIC` or `ATTRLUT.DIC`) are
  looked for in the root, then in each folder above it up to the chart
  folder, by case-insensitive name. OpenCPN's whole-tree search is not
  copied. *(my call)*
- A folder that looks like a root but has no usable dictionary is **not**
  a root: the walk goes on into it as into any folder, so KAPs or other
  charts kept in a folder such as `20261221/A/` still load. If that folder
  also holds files named like CM93 cells (`[0A-Z]NNNNNNN.[ZA-G]`, any
  case), one error names the folder: "CM93 set without its dictionary
  files". *(my call)*
- At scan only the dictionaries are read, never a cell. The entry's
  bounds are 80° S to 80° N, all longitudes. Its `ChartInfo.scale` is
  `u32::MAX - 1` (just finer than the base map's `u32::MAX`); since the
  quilt leaves it out of its range sums (§5), the number decides nothing
  else. The set takes part in chart groups and "hide this chart" as one
  chart.

### 2. Reading a cell (`dhruva-cm93`, a new crate)

A new crate `crates/dhruva-cm93`, depending on `dhruva-core` and
`dhruva-s57` (for `S57Cell`, `Feature`, `Geometry`). The ported file keeps
OpenCPN's copyright notice (`cm93.cpp:1-16`, David S. Register, GPLv2 or
later) beside Dhruva's SPDX line.

- The whole file is read into memory (size cap, §9), decoded with the
  table, then parsed from the buffer. Every count and index is checked
  against what is left in the buffer and against the table it points into
  **before** anything is allocated or read. A failed check makes the cell
  `Corrupt` with a short reason.
- Numbers are little-endian. Strings are bytes up to a zero, read as
  Latin-1. *(my call: CM93 text is 8-bit; Latin-1 never fails)*
- **Two passes.** Pass 1 reads the tables and every object's raw record,
  and builds the cell's `M_COVR` areas (needed first because they usually
  come last, and offsets depend on them). Pass 2 builds the features.
- Edges are built once per cell. A line is its edges in order, each
  turned if bit 15 says backwards; an area's rings close when the end
  point meets the ring's start (`BuildGeom`, 2543-2911). An area ring that
  never closes is dropped and the rest of the area kept. Rings are wound
  as the S-57 reader winds them (outer clockwise, holes counter-clockwise),
  the first ring taken as the outer one, as OpenCPN takes it for `M_COVR`
  (3483).
- **Area outlines (`Feature.strokes`).** Bit 13 of an edge reference
  marks an edge another feature owns, the same as the S-57 MASK flag.
  Area outlines skip those edges: `strokes` holds only the edges with bit
  13 clear, consecutive kept edges joined into one run and a skipped edge
  breaking the run. This gives OpenCPN's visible result (a coast edge
  shared by LNDARE, MIPARE and CTNARE shows once, as the coast). OpenCPN's
  own route is per-edge display priority. When no edge is skipped,
  `strokes` is `None` (the whole ring). Rings, fill and coverage are
  unchanged; bit 14 stays ignored. Strokes take the area's offset like the
  ring. ENC equivalent: #30. *(my call: use bit 13 as MASK)*
- Soundings follow the `z` rule. Points and soundings take their geometry
  from the 2-D and 3-D tables.
- The geometry kind is the low four bits of the geometry byte. An object
  with no geometry is dropped. Related-object lists are read (to stay in
  step) and not kept: no S-52 rule Dhruva runs needs them. *(my call)*
- Attributes are decoded by the dictionary's types and turned into the
  text values `Feature.attrs` holds, with OpenCPN's mapping (renames,
  `COLMAR`, `QUASOU`/`CATLIT`, `II25`, `INFORM`→`OBJNAM` with the CM93
  aid classes). Type `I` moves 2 bytes, as `GetNextAttr`. An attribute of
  unknown type ends the object's attribute list (its length is unknown);
  the object keeps what was read. A byte count too small for what it must
  hold makes the cell `Corrupt`. *(my call; OpenCPN reads on at a wrong
  place)*
- An unknown class number drops that object, as OpenCPN does (3202-3211).
- **SCAMIN is not set** on CM93 features (`Feature.scamin = None`), as in
  OpenCPN: CM93 is thinned by its levels. *(my call)*
- Every point goes through the Mercator transform, with its area's offset
  (§7), then to lat/lon in −180..180. A cell crossing 180° is handled as
  S-57 cells are since PR #21 (`2026-12-21-vector-hpgl-and-180-design.md`).
- **Result:** an `S57Cell` with name `<level><cell index><subcell>`,
  scale the level's scale, edition year from `M_COVR`'s `RECDAT`,
  features, `bounds` from the header, and `coverage`:
  - the `M_COVR` outer rings, offset as §7, **joined into one set of
    non-overlapping rings** before being stored, because Dhruva reads
    coverage even-odd and two overlapping rings would otherwise leave a
    hole where a coarser level paints through *(my call)*;
  - a cell with no `M_COVR` covers its cell square. The same ring serves
    drawing and pick. *(my call: one rule)*
  A new `source` field on `CellMeta` (S-57 or CM93) marks the cell; §5,
  §6 and §8 use it.
- **Area keys.** Each `M_COVR` area is keyed (set, level, cell index,
  subcell, object number), where the object number is its position in the
  file's feature table counting every object, dropped ones included, as
  OpenCPN numbers them.
- `.xz` cells are opened with a pure-Rust decoder (e.g. `lzma-rs`, MIT),
  in memory, refusing more than the cap of §9. *(my call: no C library,
  so Android builds stay simple)*

**Rulings on OpenCPN's code** (each with a test on a written cell):
R-a 3-D records are read end to end; R-b every index is `<` its table
size; R-c point and 3-D indices are checked; R-d nothing is allocated from
a header count until the bytes are there; R-e geometry kind is the low
four bits; R-f feature bounds come from the points, not edge boxes; R-g
the attribute length never wraps round.

### 3. Loading and memory

- A CM93 cell is decoded straight from its file each time it is loaded;
  no `.dpc` is written. The largest cell of the test set is 1.2 MB and
  decoding is a table look-up and a parse. The plan adds a timing test
  (release build, the largest cell of a real set); if one cell takes more
  than 100 ms on the desktop, CM93 cells get `.dpc` files like ENCs, under
  a byte cap. *(my call)*
- Loaded cells go into the existing `PreparedCache` (memory, by bytes),
  shared with ENC cells, keyed by the cell's path. The cache learns to load
  through a reader other than `open_prepared`.
- **Offsets and caches.** Offsets are baked into a decoded cell, so two
  things happen when one is saved:
  - the set's **offset version** goes up, and CM93 cells are keyed in
    `PreparedCache` by (path, offset version), so the old cell is never
    used again (it ages out of the LRU);
  - the engine's chart generation goes up (`drawing_changed`,
    `engine.rs:335`), which drops the draw-list and tile caches, as a
    group or hide change does today.
  No stale picture or pick can show. *(my call)*
- "Does this cell file exist?" answers (OpenCPN's `m_noFindArray`,
  4332-4440) are kept in a bounded map per set, at most 4,096 entries,
  oldest dropped. *(my call)*

### 4. Levels and cells per tile

Tiles are drawn on their own, so the level depends on the tile's zoom
only, not on what lies at a view centre; otherwise neighbouring tiles
would choose differently and show seams. *(my call)*

- **Level for zoom `z`.** OpenCPN's `GetCMScaleFromVP`, fed the tile's
  view: `3000 / view_scale_ppm` becomes 3,000 × the Web Mercator metres
  per tile pixel at `z` (both are projected metres, so neither depends on
  latitude). Then the `scale_breaks` test, the detail setting's
  adjustment, and the overzoom step (that level's break ÷ `view_scale(z)`
  over 4: one level finer). The plan fixes the constants with a table test
  (zoom → level). The chart detail setting (`QuiltSettings::detail`,
  −5..+5) feeds OpenCPN's CM93 adjustment (4769). *(my call: one detail
  setting, not two)*
- **Cells, fine to coarse, stopping when covered.** Start at the chosen
  level: every cell square of that level that meets the tile, each as its
  base cell `0` (if present) and its subcells `A`, `B` … up to the first
  missing letter, as OpenCPN (so a gap drops later letters, as in
  OpenCPN). If the union of their coverage holds the whole tile, stop.
  Otherwise add the next coarser level's cells the same way, and so on
  down to `Z`. Finer levels than the chosen one are never loaded. The
  cells go to the builder coarse to fine; its coverage `ClipOut` hides a
  coarser cell only where a finer one has data. This is OpenCPN's fill
  loop (5604-5630) per tile.
- **Bound.** The level for a zoom is chosen so a tile is no larger than a
  few of that level's cells. A hard cap of 64 cell files per tile stops
  the walk (the coarsest are left out; a note goes to the log once per
  set). The real-set test logs the most cells and the most
  `estimated_bytes` any tile needed, per zoom. *(my call)*
- Overlapping cells of one level are drawn base first, then subcells in
  letter order. *(my call)*

### 5. Quilting with S-57 and raster charts

*Decided by the user 2026-12-21: the official chart wins and CM93 only
fills the gaps (Q-a).*

The rule: **CM93 is the lowest chart above the base map.** Every other
chart (KAP, ENC, tile pack) hides it where that chart has data, whatever the scales.
Today several places order charts by scale alone; each gets the CM93 rule
through one ordering key, (tier, scale), with CM93 in the lowest tier.
S-57-only and raster-only drawing must not change (tests below).

1. **Quilt (`quilt.rs`).** `Quilt::new` leaves `Cm93` entries out of its
   range work, as it leaves out base maps, so no other chart's range
   changes. `Quilt::select` always returns an active, visible CM93 set
   (in the group, not hidden) for every tile between 80° S and 80° N,
   after the base maps and before every other chart. It is never the
   reference chart.
2. **Raster tiles (`render.rs`, `render_png`).** CM93 is not among the
   vector charts that mask raster charts: a raster tile is the same with
   and without a CM93 set.
3. **Vector cells (`render.rs`, `vector_cells_for`; `build.rs`).** CM93
   cells come first (coarsest) in the list. Every KAP selected for the
   tile is in `clip_out` and cuts every CM93 cell; every ENC cell's
   coverage cuts every CM93 cell. The builder's "a raster cuts cells
   coarser than it" and "a label under a finer cell's coverage is left
   out" compare by (tier, scale), so a KAP or ENC also removes CM93
   labels under it.
4. **Pick (`pick.rs`).** Choosing the finest cell at the tap, and testing
   rasters, use the same (tier, scale): a tap on an ENC or KAP over CM93
   never returns CM93 objects.

**Tile packs (MBTiles): decided by the user 2026-12-21.** The layer
order, top to bottom; where two layers both have data, the higher one
shows:
1. official charts: ENCs and KAPs (more detailed wins; at equal scale
   the vector chart wins, as today);
2. tile packs (satellite, converted charts);
3. CM93, filling what is left;
4. the base map.

So a selected tile pack cuts CM93 cells, and only CM93 cells, the way a
KAP does: by the pack's coverage (its bounds), in `clip_out` in step 3
and in the raster test of step 4 (pick). ENCs keep ruling R22: a pack
never cuts an ENC. Where a pack's bounds hold no tiles, the base map
shows there instead of CM93. Users switch layers with the existing
"hide this chart" and chart groups (a CM93 set is one chart), so this
order is only the default.

### 6. Drawing: changes inside the S-52 pipeline

All in `dhruva-s52`, small and named:

1. **`$` attributes match.** `condition_holds` (`portray.rs:118-126`)
   returns false for `$` acronyms. It is changed to match them like any
   other attribute. S-57 features have no `$` attributes, so S-57 drawing
   cannot change; the CM93 look-ups (`$SCODEBACKGROUND` …) start working.
2. **CM93 text rule.** For cells whose source is CM93: no text for
   `BUAARE`, `SEAARE`, `LNDRGN`, `LNDARE`, as `s52plib.cpp:2397-2414`.
3. **Light arcs without SCAMIN.** OpenCPN shrinks the sector arcs of any
   light with no SCAMIN (`s52plib.cpp:7196-7215`). The plan checks
   whether `dhruva-s52` already does; if not, it is ported **for CM93
   cells only**, so S-57 drawing does not move in this part. Whether S-57
   lights without SCAMIN should get it too is left for a later change.
   *(my call; a deliberate difference from OpenCPN)*
4. **Aids to navigation.** `build.rs`'s `aton()` (779-791) knows `LIT`,
   `BCN`, `BOY`. For CM93 cells it also counts `TOWERS`, `_slgto`,
   `_boygn`, `_bcngn`, `_extgn`, as `cm93.cpp:2300-2316` does.
5. **Lower-case classes.** CM93 classes such as `_texto` and `_slgto`
   have look-ups in `chartsymbols.xml`; the plan checks the look-up
   search finds them as written and adds a test per CM93-only class found
   in a real set.

Labels: CM93 text and symbols take part in the same label placement as
S-57 labels. *(my call: one rule for all vector labels)*

**Dangers and gaps** (issues 359, 362 and 369, added 2026-12-31):
- CM93 cuts obstruction, wreck and rock areas out of the depth area round
  them. Dhruva draws and fills these areas at every detail: by their
  charted depth, else as shallow water. S-52 and OpenCPN hide most of them
  at Standard.
- Any other gap in a cell is the grey of "no data". It never shows a
  coarser cell's water, which would hide that something is missing.
- `ITDARE` areas have the drying colour.
- The dotted edge of a danger area is drawn whole, also where CM93 flags a
  stretch as another object's, except along a coast, a shore construction,
  the zero metre contour (`ZEMCNT`) or another danger's edge. At Night it
  has the colour of the danger mark.
- **A danger the finer cell leaves out is not shown there.** The user chose
  this for 1.0 on 2026-12-31. Of 1,449 comparisons of dangers of 3 m or
  less in a full set, 201 show water of 3 m or more and no danger in the
  finer cell. In 159 of them the finer cell has some danger within 250 m,
  probably the same one placed better; in 16 it has none within 1 km. The
  charts' dates do not tell which to trust. Outlining the lone ones is
  issue 373, for later.

### 7. Offsets

*Decided by the user 2026-12-21: build the offset screen in this part. It
opens from the tap-for-details sheet and works in the quilted view;
offsets are saved per area; it works in Compact and Comfortable and in
Day, Dusk and Night.*

**What OpenCPN does.** A "CM93 Offset Dialog…" item in the chart's
right-click menu, shown only in single-chart mode with the CM93 set as the
chart (`canvas_menu.cpp:571-575`, opened at 1435-1452). It lists the CM93
areas in view and sets an X and Y offset in metres, −10,000 to 10,000,
for the chosen one (`cm93.cpp:6400-6532`, 6565-6592). Offsets are saved in
OpenCPN's CM93 cache file, per set and level, and loaded at start
(287-417, 139-215). Dhruva's screen differs in being reachable while
quilting, from the tap-for-details sheet.

**Rules.**
- An offset belongs to one area (the key of §2). It is stored as ground
  metres east and north in the engine store (`settings`-like table), so
  it survives restarts and works offline. *(my call)*
- **Direction is plain:** "move this area 30 m east". The engine turns it
  into Mercator metres (÷ cos of the area's middle latitude, as OpenCPN).
  OpenCPN's sign is the opposite (positive X moves west); Dhruva's screen
  says "east"/"north" and stores those. *(my call)*
- **Which objects move** follows OpenCPN exactly: one area in the cell,
  every object; else lines and areas by the centre of their raw box,
  points by the point, soundings one by one; first area holding it wins;
  none, no offset. A whole line or area moves by one offset.
- **The list of areas is built first.** Dhruva reads the whole cell for
  its `M_COVR` areas before it assigns any object to one. OpenCPN builds
  the list as it reads, so an object stored before a later `M_COVR` sees
  fewer areas there. Dhruva's result does not depend on file order.
  *(my call; a deliberate difference from OpenCPN)*
- An `M_COVR` whose outline is not a closed ring of 4 or more points gives
  no data area.
- **The area's coverage ring moves with it** (OpenCPN leaves it in
  place). Otherwise a moved area's data would be cut by its own unmoved
  coverage. Where two moved areas part, a coarser level shows in the gap;
  where they meet, the finer subcell draws last. *(my call; a deliberate
  difference)*
- Range ±10,000 m each way, as OpenCPN.
- `_wgsox`/`_wgsoy` are not applied, as OpenCPN; the screen shows them as
  "chart's own WGS 84 shift" so a user can copy them by hand. It shows
  them as the East and North to type in for the same effect: the sign is
  flipped (OpenCPN subtracts them) and Mercator metres become ground
  metres (× cos of the area's middle latitude). So `_wgsox = 12` at 50° N
  shows as "8 m W".
- An offset is a setting: an AI assistant (stage 6) may only propose one,
  as a draft a person approves.

**Engine interface** (names left to the builder):
- Each object a tap returns carries, for CM93, its area key and area name
  (`<level> <cell index><subcell>`, scale, year) and the area's current
  offset.
- A call returning an area's outline (lat/lon ring) for a *trial* offset,
  without saving or decoding cells again (the outline is kept from the
  loaded cell), for the live preview.
- Save and reset calls; saving bumps the set's offset version and the
  chart generation (§3).

**Screen.** In the tap-for-details sheet (`chart_objects_sheet.dart`),
CM93 objects are grouped under their area's header, which has an
**Adjust position** button. It opens a sheet over the chart with: the
area name and scale; an East and a North value in metres, each a field
plus −100, −10, −1, +1, +10, +100 buttons; the area's outline drawn on
the chart, moving live with the values (from the trial-outline call); and
**Save**, **Reset to 0** and **Cancel**. The chart stays visible and can
be panned behind it, in the quilted view.

```
┌───────────────────────────────────────────┐
│ CM93 area E 03900840A · 1:50,000          │
│ East   [  30 ] m                          │
│  [−100][−10][−1]   [+1][+10][+100]        │
│ North  [   0 ] m                          │
│  [−100][−10][−1]   [+1][+10][+100]        │
│ Chart's own WGS 84 shift: 12 m E, 4 m S   │
│       [ Reset to 0 ] [ Cancel ] [ Save ]  │
└───────────────────────────────────────────┘
```

The button row is a wrapping row: where six buttons do not fit (a phone in
Comfortable), the "−" group and the "+" group each take a line. Sizes come
from `DhruvaSizes.of(context)`; tap targets meet the 40 px (Compact) and
48 px (Comfortable) floors; colours follow Day, Dusk and Night like every
sheet, with no white at Night. Widget tests in Compact and Comfortable,
as Linux and as Android, and at a 360 dp width. *(my call)*

An area with an offset shows "Position adjusted by you: 30 m E" in its
object details, and the charts list shows "CM93: <folder> — 2 areas
adjusted". Nothing is drawn on the chart itself. *(my call)*

### 8. Telling the user it is CM93

- The charts list shows the set as one chart: "CM93: <folder name>".
- Every CM93 object's details show its source as "CM93 (not official),
  <level> <cell>, <year>". *(my call)*

### 9. Bad input and limits

The ENC path for cells that fail at draw time does not fit CM93: it
records the *chart's* path, which for CM93 is the whole set, and then
hides that chart (`engine.rs:290-330`), and a tile with a failed cell is
never cached (around 917). So CM93 gets its own path:

- The CM93 source keeps a bounded set of bad cell files (at most 1,024
  per set). A cell that fails (corrupt, unreadable, too big, bad `.xz`, a
  reader panic caught by `catch_panic`) is added there and **skipped from
  then on**, so it is not read again and the tile without it can be
  cached.
- Each bad cell is reported once, by its file path, in
  `Engine::chart_errors`, through a path that does **not** add it to the
  failed or hidden charts; the set stays in the quilt. After 200 entries
  for one set, one line "and N more CM93 cells" replaces the rest.
  *(my call)*
- File size cap: 16 MiB per cell, also after `.xz` decompression (the
  test set's largest is 1.2 MB). *(my call)*
- A missing dictionary: §1.
- Every other chart loads whatever happens to CM93.

### 10. Safety

- No safety logic changes. Anchor watch, route following and the Boat GPS
  rule do not read chart data.
- For later stages: any future check that reads chart depths (the routing
  safety check of stage 5) can tell CM93 features by the cell's `source`
  (§2). OpenCPN keeps CM93 out of its chart-safety "atlas"
  (`chart_safety_facade.cpp:1828-1832`). Noted here; nothing built now.
- An offset moves charted dangers. It is only ever set by a person, is
  shown in object details and in the charts list, and an AI may only
  propose one.

### 11. Licence and what Dhruva may ship

- The reader is a port of OpenCPN's code, which is "GPL version 2 or (at
  your option) any later version" (`cm93.cpp:1-16`), used under
  GPL-3.0-or-later; the ported file keeps the notice. Debian ships
  OpenCPN's source, `cm93.cpp` included, in its main archive under GPL-2+:
  it is not among the files Debian removes (`Files-Excluded` in
  https://metadata.ftp-master.debian.org/changelogs/main/o/opencpn/stable_copyright,
  read 2026-12-21).
- The obfuscation is a fixed table with no key, published in OpenCPN's
  source since at least 2010 (the file's copyright year). Dhruva does
  nothing OpenCPN does not.
- **Dhruva ships no CM93 data, no `.DIC` files and no links to CM93
  downloads**, in the app, docs or tests. Whether a user may use a given
  CM93 set is between them and its owner; the app's "Not for primary
  navigation" stands.
- Test cells are made by a test writer that encodes with the table
  (`tests/support/cm93_writer.rs`), with a small made-up dictionary in the
  test folder. Real cells are never committed.
- CM93/3 and every keyed or encrypted format stay out of scope. The iOS
  note in main design §3 (borrowed GPL code kept out of a store build)
  now also covers this crate.

### 12. Tests

- **Reader**, with written cells: prolog check; each table; rulings
  R-a … R-g; a file cut at every table boundary → `Corrupt`, no panic;
  4 KiB of random bytes → `Corrupt`; a header claiming 65,535 records in
  a 100-byte file → `Corrupt` with no large allocation; backwards edges;
  area with a hole; ring that never closes; soundings both sides of
  12000; every attribute type; every OpenCPN rename and the `INFORM` rule
  for each CM93 aid class; unknown class dropped; `M_COVR` after the
  features; two overlapping `M_COVR` rings → one ring, no hole; a cell
  with no `M_COVR`; `.xz` cell; `.xz` over the cap refused; a cell
  across 180°.
- **Catalog:** a written set is one entry; a nested root is not added
  twice; a root-like folder with no dictionary and KAPs inside: the KAPs
  load; with cell-named files: one error names the folder.
- **Quilt:** quilt ranges and `select` for KAPs and ENCs are identical
  with and without a CM93 set; a tile pack hides CM93 inside its bounds
  and never cuts an ENC; a KAP and an ENC over a CM93 area each
  hide CM93 (area and labels) where they cover and only there; a raster
  tile is identical with and without CM93; an S-57-only tile's draw list
  is byte-identical before and after this change; a tap on an ENC over
  CM93 returns only ENC objects.
- **Levels:** zoom → level table; subcells with no `0` load; a letter gap
  stops later letters; a tile where the chosen level lacks coverage is
  filled from the next coarser level with no gap; a fully covered tile
  loads no coarser level; the 64-cell cap.
- **Bad cells:** one corrupt cell in a set: the set still draws, the
  error names the cell once, the tile is cached, and the cell is not read
  again.
- **Offsets:** a 100 m east offset moves features, coverage and pick by
  100 m ± 1 m; after a save the very next draw list of a tile already
  drawn shows the feature in its new place; membership by OpenCPN's rule (two areas, a line whose box
  centre is in the second); the generation bump drops cached tiles; the
  offset survives an engine restart; the sheet in Compact and
  Comfortable, Linux and Android densities, at 360 dp; no white at Night.
- **Night:** a CM93 tile has no white pixel.
- **Real sets:** `#[ignore]`d unless `DHRUVA_TEST_CM93` points at a CM93
  root (the plan adds this variable to `CLAUDE.md` beside
  `DHRUVA_TEST_ENC`). They open every cell of every level (no panic; no
  failures on a good set), draw one tile per level, log the most cells
  and bytes per tile, draw a cell corner to an image, and time the
  largest cell in `--release`.

## Questions for the user

1. *Answered 2026-12-21:* where CM93 and an official chart (ENC or
   raster) cover the same water, the official chart wins and CM93 only
   fills gaps (§5).
2. *Answered 2026-12-21:* build the offset screen in this part (§7).

3. *Answered 2026-12-21:* the layer order is official charts, tile
   packs, CM93, base map (§5).

## Left to the builder

- Crate layout inside `dhruva-cm93`, and how `ChartSource` hands a tile's
  cells to the engine (today `as_vector` returns one `EncChart`).
- Exact zoom → level constants, within the table test of §4.
- Names of the engine calls of §7 and the store table for offsets.
- Where exactly in the object sheet the area header sits, within §7.
