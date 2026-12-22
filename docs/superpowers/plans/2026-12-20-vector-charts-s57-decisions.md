<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Vector charts part 1: decisions and deferred items

These are the decisions ("rulings") made while building
`2026-12-20-vector-charts-s57.md`, each with what it costs if it turns out
wrong, followed by the small items deferred to later work. They were copied
as written from the build ledger, so they use its shorthand: R numbers, task
numbers and code names.

## Rulings

- | 2↔4 | `Prim` (s57) → `Lookup.prim` (s52) | s52 must depend on dhruva-s57; T4 does not say so. Ruling R1. |
- | 7↔12 | fixture `.bin`/`.json` → Dart `DrawList.decode` | T7 test "fails if committed files differ" cannot pass before the files exist. Ruling R2. |
- | 10 (self) | `Catalog::scan` "keeps its signature by using a temp dir" | a fresh temp dir per scan would leak and never reuse. Ruling R3. |
- | 9 (self) | font "DejaVu Sans Mono via fontdue" | fine; DejaVu licence is free and GPL-compatible. Ruling R4. |
- Ruling R1: `dhruva-s52` depends on `dhruva-s57` and `dhruva-core` from Task 4 — the plan's Task 5 note says so — cost if wrong: none.
- Ruling R2: T7 `writes_dart_fixture` writes the files when they are missing or `UPDATE_FIXTURES=1` is set, else compares and fails on a difference — keeps the "always matches" intent — cost if wrong: one test tweak.
- Ruling R3: `Catalog::scan` uses a stable dir `std::env::temp_dir().join("dhruva-prepared")`; the engine always uses `scan_with_options` with `data_dir/prepared` — cost if wrong: tests' prepared files land in /tmp.
- Ruling R4: Task 9 may use DejaVu Sans (or Mono) from /usr/share/fonts, copied with its licence file — cost if wrong: swap a font.
- Task 1: Ruling (plan-mandated minor): add `repeating: bool` to DdrField from the '*' marker; non-repeating fields return exactly one repetition, extra data → Corrupt — spec: readers never misbehave on bad input; Task 2 relies on it — cost if wrong: one field.
- Task 1: Ruling: writer asserts record < 99,999 bytes (Task 2 builds larger cells) — cost: none.
- Ruling R5: Task 5 fallback = first lookup in file order with empty attr_match (not index 0); keep file order — matches plan's 'first lookup with no matches' and OpenCPN's default-entry behaviour as far as known — cost if wrong: different default symbol for a few classes, visible in Task 14 check. Task 4's lookup_for_depare test was adjusted by the implementer to match (carry to Task 5).
- Ruling R6: keep portray's category promotion (OBSTRN/WRECKS/DEPCNT shown when CSP promotes to base, e.g. isolated danger, safety contour) — matches OpenCPN and S-52; hiding isolated dangers is a safety defect — cost if wrong: a few extra items in Base view.
- Ruling R7 (carry to Task 8): (a) light sector arcs drawn at charted bearing + 180 (SECTR is from seaward); (b) SOUNDG02 output replaced per sounding by csp::sounding(); (c) SCAMIN never hides the safety contour. Each needs a Task 8 test.
- Ruling R8: real cells fall back to QUESMRK1 for 4226/8546 CS calls (SLCONS03 2988, QUAPOS01 1010, RESTRN01 149, RESARE02 73, DATCVR01 4, SYMINS01 2). Question marks along every shoreline would make Task 14 meaningless, so add Task 6b after Task 6's review: port SLCONS03, QUAPOS01, RESTRN01, RESARE02 from s52cnsy.cpp; DATCVR01 and SYMINS01 draw nothing (debug log). Plan deviation (plan said other CSPs → QUESMRK1) — cost if wrong: one small extra task.
- Ruling R9: follow S-52 DEPCNT02 ("default to the next deeper contour"), no cap at deep_m — a missing safety contour is a safety defect; spec says S-52 symbology — cost if wrong: our safety contour differs from OpenCPN's on some cells. Fix round 1 to the Task 6 implementer.
- Ruling R10: QUAPOS lives on S-57 edges and the reader does not copy it to features, so SLCONS/QUAPOS low-accuracy styles never fire on real data — defer (reader change) to part 2 with updates; ledger for final review — cost if wrong: low-accuracy coastline not shown dashed until part 2.
- Ruling R11: painter semantics left open by the format (dash/dot pattern lengths, vjust anchor meaning, ClipOut fill rule = even-odd, Text size_px = em size, px units) are defined by Task 9 (engine painter = reference) and written into drawlist.rs module docs there; Task 12 copies them — cost if wrong: app and engine images differ slightly.
- Ruling R13: AP/LC whose pattern/style has only a vector (HPGL) definition fall back to no fill / plain line in the style's colour in part 1 — drawing HPGL is not in the plan; colour and line still show the boundary — cost if wrong: patterned areas and complex lines look plainer than OpenCPN until a follow-up. Final review must list it as a known gap. **Resolved** by `2026-12-21-vector-hpgl-and-180.md`: HPGL line styles and patterns now draw as OpenCPN does (R37–R44).
- Ruling R14: SCAMIN uses the true screen scale at px_per_mm (S-52 defines SCAMIN against display scale; OpenCPN does the same from display DPI). Task 10 (quilt) must use the same scale definition as the builder so chart choice and SCAMIN agree — cost if wrong: soundings appear one zoom later than a user might expect.
- Ruling R15 (carry to Task 9 and Task 12): symbols and text are emitted only by the tile holding their anchor; painters must NOT clip Symbol/Text items to the tile bounds (triangles/lines may be clipped). Task 12's flutter layer must allow overflow beyond a tile.
- Ruling R15 amended: painters clip Triangles and Lines to the tile rect; Symbol and Text are drawn unclipped (only the anchor tile emits them). Builder clips lines to tile + BUFFER, areas exactly.
- Ruling R16: add draw-list kind 5 ClipReset (clears all clip-outs). List order: [raster ClipOut] → geometry (triangles+lines) fine→coarse with each finer cell's coverage ClipOut between → ClipReset → [raster ClipOut again] → all Symbol/Text from every section, placed by one placer in priority order, dropping coarse labels whose anchor lies in a finer cell's coverage. Exact, no skin-of-earth assumption; Dart decoder not yet written so the format change is cheap — cost if wrong: one more kind for both painters.
- Ruling R16 clarified: AP pattern symbols and LC repeat symbols are geometry (stay before ClipReset, clipped by finer coverage); only labels (point/area SY, TX/TE, light descriptions) go after. No ClipReset when no ClipOut precedes it.
- Ruling R17: de-overlap applies to Text only; no Symbol is ever dropped by placement (S-52 de-clutters text, not symbols; dropping a navaid or sounding is unsafe). Amends the plan's Task 8 label rule — cost if wrong: more clutter at small scales (SCAMIN still thins).
- Ruling R18: raster symbols follow OpenCPN's raster rendering for rotation and size (fetch s52plib.cpp; flares must point 135° as charted, size from the bitmap as OpenCPN draws it). Applies to builder (rotation/size data) and painters.
- Ruling R19: dash/dot use OpenCPN's drawn values (dash 1.98/1.02 mm, dot 0.5/0.5 mm; s52plib.cpp 5208–5216) rather than S-52's 3.6/1.8 — matches the OpenCPN look users know; cost if wrong: dashes shorter than S-52 specifies.
- Ruling R18 (final): drawn rotation = instruction angle (fixed or ORIENT) − the bitmap's built-in angle, for symbols OpenCPN marks V (rotated vectors). Built-in angle is 135° for LIGHTS11/12/13 and LIGHTDEF (verify by bitmap pixels), 0 otherwise. Symbols marked R are drawn upright, as OpenCPN does (only NMKINF40/NMKPRH14 carry ORIENT). Raster size = bitmap px × 0.32 mm (existing RASTER_MM_PER_PX; OpenCPN has no mm factor, ratio supported by vector/bitmap data). Format unchanged — cost if wrong: a few inland notice marks upright; symbol sizes ~same as today's raster estimate.
- Ruling R20: clip_out carries a scale per raster ring. Builder applies a raster's ClipOut only to ENC sections strictly coarser than that raster: geometry fine→coarse, inserting each raster ClipOut just before the first section coarser than it (alongside coverage ClipOuts). After ClipReset no raster ClipOut is re-emitted; instead a label is dropped when its anchor lies inside a finer raster's (or finer cell's) coverage. vector_cells_for returns rasters with scale. Fixes the coarse-ENC/middle-KAP/fine-ENC sea-only hole. Amends R16 — cost if wrong: a coarse label may overhang a raster's edge.
- Ruling R21: ENC cells must not all stay in memory (CLAUDE.md: caches bounded, large chart sets normal). EncChart keeps only metadata (name, scale, coverage, bounds); prepared cells load on demand from the .dpc into a bounded LRU (bytes-bounded, default 256 MiB, by estimated size); prepared() returns Result<Arc<PreparedCell>, ChartError>. Cost if wrong: re-reading .dpc (2–9 ms) on cache misses.
- Ruling R14 status: quilt scale (0.28 mm px at equator) vs builder true scale at px_per_mm differ (1.76× equator, 1.34× NY). Left as is in part 1; final review to decide on one shared display_scale() (changes PR 5 raster behaviour).
- Ruling R22: tile packs (MBTiles) are an underlay: never in clip_out and never cut vector charts; vector draws over them. Matches OpenCPN (packs outside reference family) — cost if wrong: a finer imagery pack is hidden under ENC fills.
  - Kept and extended 2026-12-21: packs draw under all official charts (ENC and KAP), by the user's choice; see 2026-12-21-what-shows-on-the-chart-design.md
- Ruling R23: scale-0 ENC cell treated as NO_SCALE (100M) in the builder too, matching quilt/render — "only the winner draws" is a Global Constraint; include in fix round 1. Also fix quilt.rs:18 doc (raster+vector quilting is Dhruva's decision; OpenCPN vector zoom-out ×4×mod vs ×mod here, plan-mandated).
- Ruling R24: vectorTile (and renderTileWithVectors) are async bridge calls (Future), not sync — a cache miss builds the tile and may read a cold cell from disk (0.5–5 ms here, more on a budget tablet), which must not run on the UI thread. Other S-52 getters stay sync. Amends the brief's 'sync methods' — cost if wrong: one more await in Task 12's tile provider. Fix before review via the Task 11 implementer.
- Ruling R25: the vector layer never stops drawing because many tiles are visible — the tile LRU capacity is max(256, 2 × visible tiles), which stays bounded by screen size. Fix before review. — cost if wrong: a little more memory on 4K screens.
- Ruling R26: depth fields show a "Not saved" hint while they differ from the engine's values; when not dirty they refresh on ChartsChanged; when dirty they are kept (user's typing wins until Save) — cost if wrong: a user who leaves without saving still loses edits, but is told.
- Ruling R27: Task 14 is split. Subagent does Step 1 (perf test), the CLAUDE.md note, the cheap Task 12 perf minors (RepaintBoundary/shouldRepaint, catch-all decode error cached as empty, label pass skips ClipOut replay, _symbols refresh on api change), and finds out why prepared/ stayed empty in the Task 12 Linux run. Steps 2 (Linux by eye) and 3 (tablet) need the user — asked after. — cost if wrong: perf fixes land without a tablet number; the tablet run measures them anyway.
- Ruling R28: line and symbol nominal pixel stays S-52's 0.32 mm (spec says S-52), not OpenCPN's ~1/6 mm — cost if wrong: charts look heavier than OpenCPN; one constant to change after the Linux check.
- Ruling R29: kLogicalPxPerMm = 96/25.4 (Flutter: "roughly 38 logical pixels per centimeter, or about 96 per inch", sky_engine window.dart:119), not 160/25.4 — everything in mm was 1.67× too big, SCAMIN scale too. — cost if wrong: charts too small on some screen; one constant.
- Ruling R30 (supersedes R28): nominal pixel follows OpenCPN — raster symbols at 1 bitmap px = 1 logical px; line width w = w logical px (min 1). — cost if wrong: smaller than S-52 0.32 mm; one constant.
- Ruling R31: text size follows OpenCPN: pt = 10 + min(20, body)/20*4, min 10 pt, px = pt × 96/72 logical px. — cost if wrong: text slightly off; formula in one place.
- Ruling R32: S52Settings gains show_names (AtoN text, default off) and show_light_descriptions (LIGHTS text, default off); engine filters (logic in Rust), serde(default) keeps stored settings. Settings section gets two switches.
- Ruling R33: labels de-cluttered across the whole screen in the Dart painter each frame (drop on overlap, first drawn wins, stable order); symbols never dropped. Display-only, so Dart is fine. Engine's per-tile de-overlap stays.
- Ruling R34 (amends R29): px_per_mm is per platform — Android 160/25.4, Linux 96/25.4 — chosen in one Dart function; all S-52 sizes stay in mm, so symbols/lines/text are the same physical size on both. — cost if wrong: sizes off on odd-density screens; a user scale can come later.
- Ruling R35 (amends R33): draw-list Text items carry an "important" flag (S-52 text group < 20); the Dart label pass runs two rounds across all tiles, important first, then the rest; tile order breaks ties. Format bump, fixture, both decoders, Rust painter updated. — cost if wrong: one byte per text item.
- Ruling R36: GPU speed approach — measure on the Linux desktop in profile mode (relative numbers only), then rasterize each vector tile's geometry once into a cached ui.Image (per tile, zoom, generation, colour mode, px_per_mm), bounded in bytes; labels and symbols stay live so screen-wide de-clutter keeps working. Retest on the Tab A8 when Test Lab quota resets. — cost if wrong: slight blur during pinch zoom until the new zoom's tiles render; a memory budget to tune.

Rulings of `2026-12-21-vector-hpgl-and-180.md` (HPGL line styles and patterns,
cells across 180°). The design is `specs/2026-12-21-vector-hpgl-and-180-design.md`.

- Ruling R37: the builder expands HPGL into ordinary `Line` and `Triangles` items (and `Symbol` items for bitmap patterns), in tile units, with colours as S-52 tokens. No draw-list format change, no Dart or bridge change; both painters draw it alike, and Night follows S-52 with no white. This departs from the first design's "the library is sent to the app once"; the user approved it on 2026-12-21. — cost if wrong: draw lists are bigger where there are patterns (bounded: 4096 repeats and 4096 pattern cells per feature per tile, none under 1 mm); sending the library once would need a format change and new Dart code. Amended (#22): bitmap pattern marks are their own item kind, `PatternMark` (kind 6, added under the same "DDL2" magic), not `Symbol`. Both painters draw them in list order with the areas and lines, so lines and contours lie on top, as in S-52 and OpenCPN; the app caches them in its tile images and never sends them to its label pass.
- Ruling R38: the tick side of an asymmetric line style (the T of ENTRES51, ADMARE01) falls inside the area. HPGL +y, turned with the line, lies to the right of travel; Dhruva rings run with the area on the right. OpenCPN assumes one fixed winding. Tests pin it on rings and on the reader's edge strokes. — cost if wrong: ticks point out of the area on every symbolised edge.
- Ruling R39: pattern rows are staggered only for patterns marked `S`, as OpenCPN's non-GL fill does (`s52plib.cpp:8669`). OpenCPN's GL shader staggers every pattern: the compiled AP fragment shader (`s52shaders.cpp:310-329`; the variant at 287-307 is `#if 0`) shifts alternate rows at 324-325 and never reads `staggerFactor`, which `s52plib.cpp:10002-10005` sets only for staggered patterns. Spacing type `V` is drawn as constant (OpenCPN never reads it). Complex-line repeats follow `RenderLC`. — cost if wrong: some patterns look a half-cell off from OpenCPN's GL view; one flag.
- Ruling R40: bitmap area patterns (eight, FOULAR01 among them) repeat at the bitmap size only, as OpenCPN does (`chartsymbols.cpp:572–578`, `s52plib.cpp:10224–10225`). The minimum distance applies only to vector patterns. A bitmap is drawn whole at each grid point inside the area, so a mark may overhang the area's edge by up to its own size; OpenCPN clips exactly to the area. A mark is cut at the tile's edge like the areas: every tile its bitmap touches lists it, at the same point, so the parts meet across tiles (#22; before, only the tile holding the pivot listed it, and the engine painter cut it at the seam). — cost if wrong: marks too close or too far apart, or a mark that pokes over an area's edge.
- Ruling R41: a pattern grid is fixed per feature, in one canonical world copy. A patterned area across 180° keeps one seamless lattice on both sides, and tiles line up. — cost if wrong: a seam or a shifted lattice at 180°.
- Ruling R42 (amends design decision 11): a cell 180° or more wide, or whose coverage wraps the world, still opens. It gets full-width bounds and empty coverage and is flagged `covers_nothing`: it cuts nothing (no raster mask, no coarser-cell cut) but is still drawn and still picked within its band. It is not refused. A single feature 180° or more wide is dropped with a warning naming the cell and the class, since it cannot be drawn without sweeping the world. Neither panics. — cost if wrong: a chart that OpenCPN would refuse is shown, and its band may overdraw coarser charts' detail; or one huge feature is missing.
- Ruling R43: complex-line thinning (Douglas-Peucker at 2 px) keeps only the end points; OpenCPN's `reduceLOD` also keeps point n−2 and only thins paths over 5 points. It has a work budget and falls back to the unthinned path. — cost if wrong: a repeat or two differs near the end of a line; a very long path draws more repeats than needed (still capped).
- Ruling R44: PLNRTE03 is a fill-only line style (a filled circle), so "every line style has a stroke" does not hold. Lines ignore `ST` opacity (draw-list lines have no alpha). — cost if wrong: a route mark looks solid where OpenCPN shades it.
- Ruling R45 (#30): an ENC edge that several line or area features use is stroked once, at the highest display priority of the features that stroke it; features of equal priority all draw it. This is OpenCPN's rule (`s57chart.cpp:729`, `s52plib.cpp:7881`, `:7955`; the skip at `:4804` and `:5839`). The reader marks shared edges in each `StrokePart` (VE id and point range); the builder picks the winner per cell and tile, after portrayal, so it follows the display category and the settings. One departure: only features drawn in the view count, SCAMIN included, so a hidden feature never takes an edge from a shown one (OpenCPN filters by category only, and an edge can vanish). CM93 keeps its own rule (bit 13). — cost if wrong: an outline missing or doubled along a shared edge; prepared cells grow 20–25% (strokes for every area with a shared edge; a NOAA harbour cell went from 2.1 to 2.5 MB), `PREPARED_VERSION` 9.
- Known limit: rings and closed lines under about 0.25 px across now draw as specks at low zoom (bounded, at most 16 points); before this work they were dropped.
- Known limit: a `covers_nothing` cell counts in `quilt.rs` as an overlapping neighbour of every chart in its latitude band, which can change zoom ranges (rare).
- Known limit: a feature that circles a pole is dropped, because its unwrapped ring spans 360°.
- Fixed (#23): OBSTRN CATOBS 6 portrayal emitted `AP(FOULAR01)` and its dotted edge twice: the lookup lists them after `CS(OBSTRN04)`, which returns them too. As OpenCPN does (`s52plib.cpp:7722`, `:9971`), nothing after a CS that returned rules is drawn.

## Deferred items

- Task 1: minor (deferred): no tests for nested groups / nA(m) / delimited I / Float(Some(n)) / Unsupported paths.
- Task 1: minor (deferred): truncated_is_corrupt len/2 cut may land on a record boundary if fixture changes.
- Task 1: minor (deferred): workspace Cargo.toml members spacing/order cosmetic.
- Task 1: minor (deferred): trailing bytes after last record (e.g. 0x1A) make whole file Corrupt — watch item.
- Task 1: minor (deferred): MAX_NESTING inserted between MAX_FORMATS doc comment and const — doc comments swapped.
- Task 2: minor (deferred): broken ring chain closed with a straight line; leftovers become extra exterior rings (geometry.rs:117,127) — consider dropping rings where at != start.
- Task 2: minor (deferred): area ORNT untested by unit tests (signed-area normalisation masks it).
- Task 2: minor (deferred): NALL=1 test writes UTF-8 not Latin-1.
- Task 3: minor (deferred): size+mtime stale check trusts same-size rewrite within mtime grain (FAT/exFAT 2 s) — document.
- Task 3: minor (deferred): vacuous edition comparison (want.edition = header.edition).
- Task 3: minor (deferred): lon_ranges duplicated from Bounds::lon_ranges.
- Task 3: minor (deferred): .dpc doesn't store canonical path; 64-bit hash collision trusted.
- Task 3: minor (deferred): whole-cell features pushed into all 4096 buckets.
- Task 3: minor (deferred): orphan .tmp / stale .dpc accumulate.
- Task 3: minor (deferred): postcard not self-describing — struct change without PREPARED_VERSION bump misdecodes; add golden test or comment.
- Task 4: minor (deferred): per-mode colour mapping under-tested (only DAY_BRIGHT DEPDW asserted); a Day/Dusk/Night table swap would pass — add one value per mode.
- Task 4: minor (deferred): atlas_png_decodes only checks Day != Night; Day/Dusk swap would pass.
- Task 4: minor (deferred): priority/category name mapping tested on 2 entries only.
- Task 4: minor (deferred): redundant unescape after decode (quick-xml 0.38).
- Task 5: minor (deferred): %d of -0.4 gives '-0'.
- Task 5: minor (deferred): split_top toggles quote on every apostrophe (no such data today).
- Task 5: minor (deferred): hjust/vjust/space not range-checked.
- Task 5: minor (deferred): lib.rs both pub mod instruction and re-exports.
- Task 5: minor (deferred): NEWOBJ01 referenced by SY/LC but no such symbol/pattern defined; no test for dangling names. Carry to Task 8: unknown symbol/pattern name → draw QUESMRK1, never panic.
- Task 6: minor (deferred): bad_attribute_values_never_panic uses one value for all attrs; SECTR2 1e39 overflows f32 → Unparsed arc → QUESMRK1; sweep >360° not normalised (Task 8 must expect or port normalises).
- Task 6: minor (deferred): unit names missing (_m, _nm, _mm, _deg) in obstrn.rs, wrecks.rs, lights.rs (CLAUDE.md rule) — final review should require fixing.
- Task 6: minor (deferred): contours() repeats csp::num logic.
- Task 6: minor (deferred): isolated_danger runs twice per promoted OBSTRN/WRECKS — watch in Task 14 timing.
- Task 6: minor (deferred): R6 test gaps (shallow obstruction hidden in Base with real context; DEPARE-line safety contour promotion); DEPCNT QUAPOS 1 solid line untested.
- Task 6: minor (deferred): no exact-match-vs-deeper safety contour test (e.g. 0/3/10, safety 3 → 3).
- Task 6b: minor (deferred): RESARE02 drops OP(6---) (no OP form in parser); LOWACC03 not in symbol library (check final review); TOPMAR01 untested on real data.
- Task 6b: minor (deferred): list-item comment claims equivalence with C atoi/strpbrk (not exact; port saner).
- Task 6b: minor (deferred): TOPMAR01 PreparedCell (indexed) path untested.
- Task 6b: minor (deferred): OP(6---) display priority dropped in RESARE02 (unverified draw-order effect).
- Task 7: minor (deferred): NaN/inf not rejected nor documented.
- Task 7: minor (deferred): encode panics on part > u32::MAX (undocumented).
- Task 7: minor (deferred): two LineKind types; add doc cross-ref.
- Task 7: minor (deferred): no test pinning kind/LineKind bytes; zero-count + trailing bytes; JSON writer {:?} floats; missing field docs.
- Task 8: minor (deferred): 64-unit buffer is 4 px; labels on opposite sides of a tile edge can overlap slightly.
- Task 8: minor (deferred): centroid precision on absolute world coords (subtract first vertex) — area symbols shift at z18+.
- Task 8: minor (deferred): no-gap test tolerance 0.5% too loose to catch a 1 px seam.
- Task 8: minor (deferred): pattern grid scans whole tile not ring bbox; LIGHTS reach widens query for all features; CellContext::new per tile build (carry to Task 11: cache it); M_COVR holes ignored; line exactly on a tile edge emitted by both tiles (dash phase).
- Task 8: minor (deferred): dash phase restarts at each tile edge.
- Task 9: minor (deferred): dash phase restarts per tile (Review Focus 1, visible only on dashed lines) — fixing needs a dash offset in the format; final review to decide.
- Task 9: minor (deferred): per-ClipOut full-tile masks, per-glyph recolour Vec, per-call colour table — watch in Task 14 timing.
- Task 9: minor (deferred): night AA blend of two night colours not proven < 180 (holds for real table).
- Task 9b: minor (deferred): capped-add ClipOut can over-cut one edge pixel on overlapping rings (note in comment); forced label with non-finite box still dropped (likely unreachable); rotation not normalised to 0..360; duplicate symbol names could disagree on V/R.
- Task 10: minor (deferred): M_COVR holes not handled.
- Task 10: minor (deferred): cold-cell duplicate loads (no in-flight guard); over-budget cell never kept; scan decodes every cell for metadata (cache a header); EncChart::open makes its own 256 MiB cache (doc as test-only); no test for .dpc corrupted after scan; per-miss allocations (coverage clones, canvas clone).
- Task 11: minor (deferred): item 2 tested only via rescan (add group/hide test); no test proves CellContext borrow; corrupt stored s52 only on stderr (safety-relevant: carry to final review — surface like anchor_restore_error); render_tile_with_vectors takes two snapshots; CacheKey raw px_per_mm bits; Library::builtin() first parse may block UI (warm in Engine::open).
- Task 13: minor (deferred): engine value with >2 decimals shows rounded and reads as "Not saved" (compare after rounding); hint shifts layout; error-box literals not in DhruvaSizes.
- Final: minor (deferred): no Night test for the Settings restore notice; notice doesn't say category/text changes won't last until depths saved; N failed cells → N refetch waves; strip/notice padding literals; group_covers ignores failed_cells.
