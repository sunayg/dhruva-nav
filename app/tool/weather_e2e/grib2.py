# SPDX-License-Identifier: GPL-3.0-or-later
"""A small GRIB2 writer for the stand-in forecast servers: regular lat/lon
grids, simple packing, with a bitmap where a value is missing. The section
layout is the one of real NOAA replies (dhruva-weather testdata/)."""

import struct
from datetime import timedelta

import numpy as np


def _sec(num, body):
    return struct.pack(">IB", len(body) + 5, num) + body


def _sm(v):
    """Sign and magnitude, 32 bits."""
    return struct.pack(">I", abs(v) | (0x80000000 if v < 0 else 0))


def message(run, hour, disc, cat, num, level, lats, lons, values, since=None):
    """One field. `lats` and `lons` ascend; `values` is [lat][lon], NaN for
    missing. `level` is (type, value). `since`: an accumulation from that
    forecast hour to `hour` (template 4.8)."""
    when = struct.pack(">HBBBBB", run.year, run.month, run.day, run.hour, 0, 0)
    s1 = struct.pack(">HHBBB", 7, 0, 2, 1, 1) + when + bytes([0, 1])
    step = round((lats[1] - lats[0]) * 1e6) if len(lats) > 1 else 250000
    s3 = (
        struct.pack(">BIBBH", 0, len(lats) * len(lons), 0, 0, 0)
        + bytes([6]) + bytes(15)
        + struct.pack(">IIII", len(lons), len(lats), 0, 0xFFFFFFFF)
        + _sm(round(lats[0] * 1e6)) + _sm(round(lons[0] % 360 * 1e6)) + b"\x30"
        + _sm(round(lats[-1] * 1e6)) + _sm(round(lons[-1] % 360 * 1e6))
        + _sm(step) + _sm(step) + b"\x40"
    )
    s4 = struct.pack(
        ">HHBBBBBHBBIBBIBBI", 0, 0 if since is None else 8, cat, num, 2, 0, 96, 0, 0,
        1, hour if since is None else since, level[0], 0, level[1], 255, 0, 0,
    )
    if since is not None:
        end = run + timedelta(hours=hour)
        s4 += struct.pack(">HBBBBB", end.year, end.month, end.day, end.hour, 0, 0)
        s4 += struct.pack(">BIBBBIBI", 1, 0, 1, 2, 1, hour - since, 255, 0)
    v = np.asarray(values, dtype=float).ravel()
    ok = ~np.isnan(v)
    have = v[ok]
    low = float(have.min()) if have.size else 0.0
    x = np.round((have - low) * 100).clip(0, 65535).astype(">u2")
    s5 = struct.pack(">IHfHHBB", have.size, 0, low * 100, 0, 2, 16, 0)
    s6 = b"\xff" if ok.all() else b"\x00" + np.packbits(ok).tobytes()
    body = b"".join(
        _sec(n, b) for n, b in ((1, s1), (3, s3), (4, s4), (5, s5), (6, s6), (7, x.tobytes()))
    )
    head = b"GRIB\0\0" + bytes([disc, 2]) + struct.pack(">Q", 16 + len(body) + 4)
    return head + body + b"7777"
