# Cleaner zoomed-out chart: design and plan

> **For agentic workers:** use superpowers:executing-plans, task by task. Read `CLAUDE.md` first.

**Goal:** a zoomed-out vector chart shows what matters most, with smaller symbols, and nothing is lost to a tap or a route check.

**Approved by Sunay on 2026-12-30** from pictures of the real chart: four importance groups, and all symbols smaller when zoomed out. S-52 ed. 6.1.1 §3.1.5 says symbols should never get smaller when zooming out. This is a chosen departure, as OpenCPN also makes some symbols half size.

**Architecture:** the rules live in `dhruva-s52`. `shown()` stays the one rule for what the chart holds and what a tap finds. A new step, `thin()`, runs only in `Builder::cell`, so only drawing is thinned. The symbol size goes into the draw list; the app and the Rust painter only apply it.

## Rules

### Importance groups
- Only CM93 objects are thinned. An ENC gives its own limits (SCAMIN), and what it marks to show always must show.
- The view scale (`view_scale`) decides. An object shows when the scale denominator is at or below its limit:

| Limit | Phone width | Objects |
|---|---|---|
| always | | Coast, land, depths, wrecks, rocks, obstructions, lights (range 10 nm or more, or not known), offshore platforms, isolated-danger marks, light vessels and floats, traffic lanes, fairways, leading lines, bridges, names |
| 650,000 | under about 23 nm | Buoys, beacons, lights under 10 nm, restricted areas, dangers deeper than 30 m |
| 160,000 | under about 6 nm | Special-purpose beacons, conspicuous landmarks, topmarks, fog signals, anchorages, pilot places, cables, pipes, caution areas, fish farms, light sector rings |
| 80,000 | under about 3 nm | Notices, other buildings, signal stations, town names, and symbols in the middle of areas |

- Any other sectored light above 160,000 shows a plain flare (`LIGHTS13`, 135 degrees) in place of its rings.
- A lighthouse is one mark (issue 309, approved by the owner on 2026-12-30): a light known to reach 10 nm or more, and the tower, landmark or building at the same point, always show, with the light's sector rings. Its tower takes 0.8; a light with no tower has a full-size flare in its ring. Its text, when light descriptions are on, is dropped only for a danger's symbol, a safety text or another major light's text, never for other marks or depth figures; it is placed before names, and its ring keeps its line width. A tap there opens the light, not the rock it stands on.
- An area that always shows keeps its middle symbol: a traffic lane is drawn by its arrow alone. Built-up areas lose theirs.
- An object of a class not known (`NEWOBJ`) always shows, as do `LOGPON`, `WATTUR`, `OILBAR` and `ICEARE`.
- **Detail "All" (`DisplayCategory::Other`) turns the groups off.** Least and Standard keep their meaning; the groups only take away more.

### Symbol size
- Every vector chart, ENC too. At a view scale above 160,000 a feature's symbols are drawn smaller about their own position: 0.5 for `WRECKS`, `OBSTRN`, `UWTROC`; 0.65 for the rest. At 160,000 or below they are full size.
- Never under 3 mm: the size is `max(want, 3.0 / longest side in mm of the feature's largest symbol)`, at most 1. The same in Day, Dusk and Night.
- `TOPMAR` and `DAYMAR` take 0.8, so they stay on their buoy.
- A feature whose symbols hold depth figures (names starting `SOUND`) stays full size, so the depth can be read.
- Soundings, texts, patterns, complex lines and plugin symbols do not change.

### What does not change
- A tap finds hidden objects too, with today's touch area.
- Route checks (`plugins/chart_query`) read the cells, never the draw list. Alarms read no chart objects.

## Constraints
- Failing test first. No unwrap or panic on bad input. SPDX header on new files.
- Builds only through `~/.local/bin/dhruva-build`, `JOBS=2`, one at a time, none in `/tmp`. Test only what changed.
- `flutter` is in `~/development/flutter/bin`. `flutter test -j 1`.
- No chart files or pictures of real charts in the repo. Leave `docs/store/` and `docs/superpowers/research/` alone.

## Review focus
- A wreck, rock or obstruction with no depth, a bad depth or a depth of 30 m or less is never hidden.
- An ENC object with no SCAMIN is never hidden.
- A hidden buoy still comes up on a tap.
- A light whose range is missing or not a number shows.
- A symbol is never under 3 mm unless it is already smaller at full size.

### Task 1: Importance groups
**Files:** create `crates/dhruva-s52/src/thin.rs`; modify `lib.rs`, `build.rs` (`Builder::cell` only); test `crates/dhruva-s52/tests/thin.rs`, and the existing chart-query tests in `dhruva-engine`.

**Produces:** `pub(crate) fn thin<'l>(shown: Shown<'l>, f: &Feature, source: CellSource, s: &S52Settings, scale: f64) -> Option<Shown<'l>>` and `pub(crate) fn show_from(f: &Feature) -> Option<f64>` (the limit; `None` is always).

- [ ] Tests, on hand-made CM93 and S-57 cells: one per table row on both sides of its limit; every line of the review focus but the last; `category: Other` shows everything; sectored light becomes a flare; `pick()` finds a notice, a buoy and a deep wreck whose tile no longer draws them.
- [ ] Engine test: a route check over a CM93 danger and a restricted area gives the same answer whatever tile was drawn, and still names one deeper than 30 m where it did before.
- [ ] Implement; `cargo test -p dhruva-s52`, clippy and fmt pass; commit.

### Task 2: Smaller symbols
**Files:** `drawlist.rs` (`DrawItem::Symbol` gains `size: f32`, written after the rotation; magic `DDL3`), `build.rs` (`symbol_label`, `symbol_box` takes the size), `paint.rs`, `thin.rs` (`pub(crate) fn symbol_size(class: &str, largest_mm: f64, has_depth: bool, scale: f64) -> f32`), every other maker of `DrawItem::Symbol` (size 1), `app/lib/map/vector/draw_list.dart` (`SymbolItem.size`, default 1), `vector_painter.dart` (`_Symbols.resolve`: `k` times size), draw-list fixtures.

- [ ] Tests: `symbol_size` at 160,000 and just above, for each factor, the 3 mm floor and depth figures; decoding refuses a size that is not finite or not in 0..=1 (0 excluded), in Rust and in Dart; the painted box in `paint.rs` and in the Dart painter is smaller and stays on the anchor; a pick at the same radius gives the same hits.
- [ ] Implement; the tests of `dhruva-s52`, the engine's `plugin_layers` and `plugin_field_render`, and the app's `draw_list`, `vector_*` and `wind_look` tests pass; commit.

### Task 3: After PR 266 merges
- [ ] Merge `origin/main`. `keep_clear` passes the symbol's size to `symbol_box`, so the holes in the wind colours follow the smaller symbols. Test: the hole of a shrunk wreck covers its sprite and is smaller than at full size.

### Task 4: Pictures
- [ ] Before and after pictures of the Mumbai views from the real app, by day and night.
