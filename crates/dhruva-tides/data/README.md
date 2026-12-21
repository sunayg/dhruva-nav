<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Built-in tide data

Two harmonic constant files ship inside the app (design:
`docs/superpowers/specs/2026-12-21-tides-and-currents-design.md`). They are
embedded in the engine and written to `<data dir>/builtin-tides/` on start.
Dhruva does not change them. Newer releases are picked up by replacing the
file and updating this README.

## `xtide/harmonics-dwf-20251228-free.tcd`

- XTide's free harmonics set, release 2025-12-28, by David Flater: "All data
  for the US and associated locales available from the National Ocean
  Service web site as of 2025-12-21".
- From https://flaterco.com/files/xtide/harmonics-dwf-20251228-free.tar.xz
  (fetched 2026-12-21, sha256 of the archive
  `7639d4bb8311a66d75e1de45c69c908c46b26b24c6a305c0050b6cc16933f980`).
- sha256 of the file:
  `33f97cb73ac25a0fec273950c0b85ff55ddbe7edf4448e80ea8d5b3d59b0aeb1`.
- Licence: US government data, public domain; NOS asks for attribution.
  The notice and liability disclaimer that ship with the data are in
  `xtide/COPYING` (unchanged); the release notes in `xtide/ChangeLog`.
- Not official NOAA predictions: the data were processed by XTide's author
  and Dhruva computes its own predictions from them.

## `ticon/ticon-europe-global.tcd`

- OpenCPN's world tide file built from TICON (DGFI-TUM). 1690 records.
  OpenCPN compiled the TCD file; Dhruva ships it unchanged.
- From OpenCPN `master` at commit
  `6994b84716637769cdb9b2640cb3fffcefb07a63`, `data/tcdata/`; identical to
  the file in the OpenCPN 5.14.2 Debian/Ubuntu package
  (`/usr/share/opencpn/tcdata/`).
- sha256: `8d2e07bb9c0c57e2d46053aad21d8f66806ce2602e32f6b82c544cb43f8a06a4`.
- Licence: CC BY-SA 4.0 (https://creativecommons.org/licenses/by-sa/4.0/),
  DGFI-TUM (Deutsches Geodätisches
  Forschungsinstitut der Technischen Universität München), as Debian's
  copyright file for OpenCPN lists it. TICON-4 itself is CC BY 4.0
  (https://www.seanoe.org/data/00980/109129/).
- Caveat: TICON is built from GESLA sea-level records, some of them
  non-commercial; whether that carries over to the constants is not stated.
  The file also holds UK stations. See
  `docs/superpowers/specs/2026-12-21-opencpn-tides-and-data-notes.md` §5.
