# Counting the holes in CM93

CM93 cuts an obstruction's shape out of the water area around it. When
Dhruva does not fill the obstruction, a hole is left and the world map
shows through (issue 359). This tool counts those holes, and the other gaps,
over a whole CM93 set, with Dhruva's own reader and drawing rules. It only
reads.

```bash
cargo run --release --manifest-path docs/superpowers/research/cm93-holes/Cargo.toml --bin cm93-holes -- "$DHRUVA_TEST_CM93" standard
```

Use `all` or `least` in place of `standard` for the details All and Least.

An area counts as a hole when more than half of its sample points (a
12 × 12 grid over its box) lie under no opaque area fill of the same cell.
It looks at levels D to G, one cell at a time, with the default depth
settings (safety contour 3 m).

## Other counts

- `gap points: <classes>`: gaps with no danger needed to explain them. A
  48 × 48 grid is laid over each cell; a point inside the coverage and
  under no opaque area fill at the chosen detail is counted under the
  classes of the areas that hold it (`M_` classes left out), or
  `nothing charted`. Most first. This tells why such gaps exist.
- `grid points in coverage`: how many grid points were looked at.
- `danger areas over: drying / water / cut out`: what lies under each
  obstruction, wreck or rock area in its own cell, by most of its sample
  points: ground that dries (`WATLEV 4`, or `DRVAL1` below 0), a depth
  area, or nothing (CM93 cut the area out).
- `danger areas partly over land that reaches past them` and `danger areas
  partly, not mostly, over drying ground`: where the area's fill may hide
  land or drying ground.
- `DEPARE drawn without DRVAL1 and DRVAL2`: depth areas drawn with no
  depth at all, split into intertidal (`WATLEV 4`) and other.

Dhruva also lays a "no data" grey (NODTA) under each CM93 cell. It is not
counted as a fill, so these counts show what would be grey.

## Do dangers vanish when zoomed in?

```bash
cargo run --release --manifest-path docs/superpowers/research/cm93-holes/Cargo.toml --bin cm93-holes -- "$DHRUVA_TEST_CM93" vanish
```

For every danger area of levels D, E and F, each finer level (E to G) is
looked at where the area is, on up to a 6 × 6 grid of points inside it.
A pair of levels is skipped when the finer cells cover under half of the
points. Each point is the first of: land, drying ground, a danger area,
near a point or line danger (within 100 m), water under 3 m (or with no
`DRVAL1`), water of 3 m or more, nothing filled. The verdict:

- `covered`: at least half the points are land, drying or a danger.
- `gap`: else, most of the rest have nothing filled.
- `shallow water, no danger`: else, most of the water left is under 3 m.
- `DEEPER WATER, no danger`: else.

Rows that start with `dates` compare the paper charts' dates (`_dgdat` of
the coverage areas), for dangers of 3 m or less. `RECDAT` is no use for
this: it is mostly the day the set was put together. `finer chart's nearest
danger` tells how far off the finer chart does show a danger.

Each count is by level pair, and again for dangers with `VALSOU` of 3 m or
less. Up to 20 places of the worst kind are printed. Keep them out of the
repository.

## Pictures

`cm93-view` draws a place as Dhruva does, 1280 × 900 at desktop density,
drawn 2x:

```bash
cargo run --release --manifest-path docs/superpowers/research/cm93-holes/Cargo.toml --bin cm93-view -- "$DHRUVA_TEST_CM93" <lat> <lon> <zoom> <standard|all> <day|dusk|night> out.png
```

It uses only what `main` had before the fix, so this folder copied into a
checkout of `main` draws the "before" picture.

## Counts on 2026-12-31 before the fix, a 2015 CM93 set

19,958 cells; 2 of them failed to load.

| | Standard | All |
|---|---|---|
| Obstruction areas left as holes | 110,037 | 7,688 |
| Wreck areas left as holes | 3,811 | 2,425 |
| All holes | 113,848 | 10,113 |
| Danger at 3 m or less, in water 3 m or deeper, nothing drawn | 3,168 | 0 |

With the fix, the rows of danger holes should all be 0.

## Counts on a full worldwide set, 2026-12-31

| | Before the fix | After |
|---|---|---|
| Danger areas that are holes, Standard | 113,848 | 0 |
| Danger areas that are holes, All | 10,113 | 0 |

After the fix about 64,000 of 14 million grid points still lie under no
opaque fill. 54,528 of them have nothing charted at all, and the rest only
areas such as fishing or cable areas. Dhruva shows these in the "no data"
grey.

Of the danger areas of 3 m or less that a finer chart also covers, 201 of
1,449 comparisons show water of 3 m or more there with no danger marked.
In 159 of the 201 the finer chart has some danger within 250 m, in 13 more
within 500 m, in 13 more within 1 km, and in 16 none within 1 km. By the
paper charts' dates the finer chart is newer in 84, older in 68 and about
the same in 49. What Dhruva does about them is in the CM93 design, section 6.
