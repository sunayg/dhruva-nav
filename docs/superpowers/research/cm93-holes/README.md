# Counting the holes in CM93

CM93 cuts an obstruction's shape out of the water area around it. When
Dhruva does not fill the obstruction, a hole is left and the world map
shows through (issue 359). This tool counts those holes, and the other gaps,
over a whole CM93 set, with Dhruva's own reader and drawing rules. It only
reads.

```bash
cargo run --release --manifest-path docs/superpowers/research/cm93-holes/Cargo.toml -- "$DHRUVA_TEST_CM93" standard
```

Use `all` in place of `standard` for the detail All.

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
- `DEPARE drawn without DRVAL1 and DRVAL2`: depth areas drawn with no
  depth at all, split into intertidal (`WATLEV 4`) and other.

Dhruva also lays a "no data" grey (NODTA) under each CM93 cell. It is not
counted as a fill, so these counts show what would be grey.

## Counts on 2026-12-31 before the fix, a 2015 CM93 set

19,958 cells; 2 of them failed to load.

| | Standard | All |
|---|---|---|
| Obstruction areas left as holes | 110,037 | 7,688 |
| Wreck areas left as holes | 3,811 | 2,425 |
| All holes | 113,848 | 10,113 |
| Danger at 3 m or less, in water 3 m or deeper, nothing drawn | 3,168 | 0 |

With the fix, the rows of danger holes should all be 0.
