# Counting the holes in CM93

CM93 cuts an obstruction's shape out of the water area around it. When
Dhruva does not fill the obstruction, a hole is left and the world map
shows through (issue 359). This tool counts those holes over a whole CM93
set, with Dhruva's own reader and drawing rules. It only reads.

```bash
cargo run --release --manifest-path docs/superpowers/research/cm93-holes/Cargo.toml -- "$DHRUVA_TEST_CM93" standard
```

Use `all` in place of `standard` for the detail All.

An area counts as a hole when more than half of its sample points (a
12 × 12 grid over its box) lie under no opaque area fill of the same cell.
It looks at levels D to G, one cell at a time, with the default depth
settings (safety contour 3 m).

## Counts on 2026-12-31, a 2015 CM93 set

19,958 cells; 2 of them failed to load.

| | Standard | All |
|---|---|---|
| Obstruction areas left as holes | 110,037 | 7,688 |
| Wreck areas left as holes | 3,811 | 2,425 |
| All holes | 113,848 | 10,113 |
| Danger at 3 m or less, in water 3 m or deeper, nothing drawn | 3,168 | 0 |

After a fix, every row should be 0.
