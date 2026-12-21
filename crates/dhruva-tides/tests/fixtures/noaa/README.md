<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# NOAA reference predictions

Official NOAA CO-OPS predictions, fetched once on 2026-12-21 by `fetch.sh`
(dev-only; not run by CI, the tests or the app) from
`https://api.tidesandcurrents.noaa.gov/api/prod/datagetter`. Public domain
(NOAA); the tests compare Dhruva's predictions with them offline.

All times are UTC (`time_zone=gmt`). Heights are metres above MLLW;
currents are knots (`units=english`), positive flood.

| File | Station | What |
|---|---|---|
| `sf_9414290_hourly.json` | San Francisco 9414290 | hourly heights 2026-12-25 to 2027-01-08 |
| `battery_8518750_hourly.json` | The Battery 8518750 | hourly heights 2026-12-25 to 2027-01-08 |
| `sf_9414290_hilo.json` | San Francisco | high and low water, January 2027 |
| `battery_8518750_hilo.json` | The Battery | high and low water, January 2027 |
| `oyster_point_9414392_hilo.json` | Oyster Point Marina 9414392 (subordinate to San Francisco in XTide's file) | high and low water, January 2027 |
| `balboa_9812501_hilo.json` | Balboa, Panama 9812501 (a NOAA station in OpenCPN's TICON file) | high and low water, January 2027 |
| `balboa_9812501_datums.json` | Balboa 9812501 | NOAA datums in metres: MSL 0.0, MLLW −2.569 (metadata API, not datagetter) |
| `golden_gate_SFB1202_17_max_slack.json` | Golden Gate Bridge 0.88 nmi NE, bin 17 (21 ft) | max flood, max ebb, slack, 2027-01-01 to 2027-01-14 |

The exact request of each file is in `fetch.sh`.
