#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Dev-only: fetch NOAA CO-OPS reference predictions once, to commit as test
# fixtures. Not run by CI, the tests or the app (the tests run offline on
# the committed files). See README.md beside this script.
set -eu
cd "$(dirname "$0")"
API="https://api.tidesandcurrents.noaa.gov/api/prod/datagetter"
COMMON="application=dhruva_tests&time_zone=gmt&format=json"

tide() { # station begin end interval out
  curl -sSf "$API?product=predictions&$COMMON&datum=MLLW&units=metric&station=$1&begin_date=$2&end_date=$3&interval=$4" -o "$5"
}
current() { # station bin begin end out
  curl -sSf "$API?product=currents_predictions&$COMMON&units=english&interval=MAX_SLACK&station=$1&bin=$2&begin_date=$3&end_date=$4" -o "$5"
}

# Hourly heights over two weeks spanning New Year.
tide 9414290 20261225 20270108 h sf_9414290_hourly.json
tide 8518750 20261225 20270108 h battery_8518750_hourly.json
# High and low water for a month.
tide 9414290 20270101 20270131 hilo sf_9414290_hilo.json
tide 8518750 20270101 20270131 hilo battery_8518750_hilo.json
# A subordinate tide station (offsets from San Francisco in XTide's file).
tide 9414392 20270101 20270131 hilo oyster_point_9414392_hilo.json
# A NOAA station inside OpenCPN's TICON file (Balboa, Panama; on MLLW there).
tide 9812501 20270101 20270131 hilo balboa_9812501_hilo.json
# Its datums (metric; MSL and MLLW), from the metadata API.
curl -sSf "https://api.tidesandcurrents.noaa.gov/mdapi/prod/webapi/stations/9812501/datums.json?units=metric" -o balboa_9812501_datums.json
# A reference (harmonic) current station: max flood, max ebb and slack.
current SFB1202 17 20270101 20270114 golden_gate_SFB1202_17_max_slack.json
