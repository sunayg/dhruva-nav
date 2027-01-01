<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# dhruva-grib

GRIB1 and GRIB2 reader for Dhruva plugins. A plugin builds it in, so no
plugin needs another one to read a file. The app and the engine never link
it. `grids` (`src/grids.rs`) turns the fields into what the field store takes
and into a file a plugin can keep. It never panics on bad
input: a bad message is reported by number and the others still load.

## Packings

`grib::grib2::unpack::supported_packings()` lists the GRIB2 data
representation templates that `unpack` reads: 5.0 (simple), 5.2 and 5.3
(complex, with and without spatial differencing), 5.4 (IEEE), 5.40 (JPEG 2000)
and 5.42 (CCSDS). PNG (5.41) and spectral packings are named in the error and
not read.

## Decoder choice for 5.42 and 5.40 (Task A4)

The plugin runs as WebAssembly (`wasm32-wasip2`), so both decoders had to be
pure Rust with no C build, and their licences had to fit GPL-3.0-or-later.
Both checks were made on 2026-12-23 against crates.io, the crate sources and
real files; `cargo build --target wasm32-wasip2` is a CI step.

### CCSDS (5.42): `fieldglass-aec` 0.6.2, MIT OR Apache-2.0

- Pure Rust, `#![forbid(unsafe_code)]`, one
  dependency (`thiserror`), builds for `wasm32-wasip2`.
- Its test corpus is checked against libaec 1.1.7 byte for byte, and it takes
  the 5.42 `ccsdsFlags` octet as it is.
- `Params::max_samples(len)` gives the most values a stream of that length can
  hold. We refuse a damaged section 5 that promises more before allocating.
- Result on the fixtures: all 36 messages equal GDAL's values (below).
- Weak points: young (three releases) and few users. If it goes
  stale, `tensogram-szip` (ECMWF, Apache-2.0) has the same job and can replace
  it in `grib2/ccsds.rs` only.
- Looked at and not chosen: `rust-aec` 0.1.1 (MIT, "a subset", decoder only),
  `oxiarc-szip` 0.4.2 (Apache-2.0), `tensogram-szip` 0.24.0 (Apache-2.0,
  encoder and decoder, more than we need). libaec itself would be a C build.
  Porting libaec was therefore not needed.

### JPEG 2000 (5.40): `hayro-jpeg2000` 0.6.0, MIT OR Apache-2.0

- Pure Rust, `#![forbid(unsafe_code)]`, no dependencies once the default
  features are off. We use `default-features = false, features = ["std"]`:
  that drops the `image` and `moxcms` crates and the SIMD feature (whose
  `fearless_simd` dependency uses `unsafe`). Decoding is slower without SIMD;
  regional cuts are small.
- It is made for PDF images and its convenience output is 8-bit, but
  `Image::decode` returns each component as `f32` samples at the stream's own
  bit depth. We read those, check the image size and bit depth against section
  5, and refuse more than 24 bits (an `f32` is exact to 24). The values equal
  GDAL's (OpenJPEG) on every point we checked.
- Maintained (releases through 2026-12, tested on 20,000+ files by its author
  and against much of OpenJPEG's suite), and very widely downloaded.
- Not chosen: `jpeg2k` (a wrapper over the OpenJPEG C library) and `jpeg2000`
  (old OpenJPEG bindings): C code, no `wasm32-wasip2` build without wasi-sdk.
  `openjp2` (a Rust port of OpenJPEG) was not tried. The OpenJPEG port or a
  wasi-sdk build was not needed.

### Panics

Both decoders are called through `catch_unwind`, so a bug in a decoder on bad
data becomes an error for that message on native builds. On `wasm32-wasip2`
panics abort, so there the protection is the decoders' own checks and the
fuzz test (`damaged_codec_data_never_panics`).

### How the tests are checked

No `wgrib2` was available. GDAL 3.12 (g2clib with libaec and OpenJPEG) is an
independent decoder; its values at five points of all 36 messages of each
fixture are in `tests/grib2_codecs.rs`. The CCSDS and JPEG fixtures also agree
with each other at every point, and the values must lie inside physical limits.

## From messages to fields (Task A6)

`read_file(bytes)` opens the file, reads every message and returns the
sailing set as `Field`s (`src/fields.rs` has the rules in its module text):

- 10 m wind (u and v joined into one vector field), gust, MSL pressure, wave
  height, direction and period, rain rate, and the surface current. Anything
  else, and wind or current at other levels, is named in `not_shown`.
- Rows run south to north, columns west to east, longitudes in -180..180. A
  whole-world grid is rolled to start at -180; a grid that crosses 180° is
  split into two `Field`s.
- A grid that ends exactly on 180°E keeps +180 at its east edge (one `Field`,
  no zero-width piece).
- Of several runs or ensemble members of one quantity and level, the first
  in the file is shown and the others are named in `not_shown`, so u of one
  member is never joined to v of another.
- Rain totals become a rate in kg m-2 s-1 (see the module text). ECMWF's
  total precipitation (code 0.1.193, metres) is multiplied by 1000.
- Code 0.1.52 is a rate, except in a message with a time interval and
  statistical process 1 (accumulation; DWD ICON TOT_PREC), where it is a
  total in kg m-2.
- ECMWF GRIB1: 10u, 10v and the 10 m gust (table 128, codes 165, 166, 49) are
  written on the surface level and are read as 10 m values. Wave codes
  229, 230 and 232 are waves only in ECMWF's wave table 140.
- ECMWF's combined wave direction and period (codes 10.0.14 and 10.0.15) are
  read as wave direction and period; GDAL names them `WWSDIR` and `MWSPER`.

### Memory bounds

The plugin runs with a 256 MiB limit, and a tiny file can claim a huge grid
(a constant field has no data), so every size is checked before the
allocation it guards:

- `MAX_POINTS` (50 million, `src/lib.rs`) is the one limit on the points of
  a message, for GRIB1, GRIB2, regridding and field building.
- `MAX_TOTAL_VALUES` (24 million, `src/fields.rs`) is the most values one
  `read_file` call keeps, over all messages, steps and vector components. It
  is about 96 MB as `f32`; while a message is unpacked and cut, it exists
  twice, which leaves room for the file itself and the rest of the plugin.
  Rain counts twice (rates are built beside the totals). A message past the
  budget is in `skipped` with "file too large to show at once".
- The layout of a grid allocates nothing per column or row.
- Gaussian latitudes are computed once per N per `read_file` call, and N is
  limited to `MAX_GAUSSIAN_N` (8000).

### Fuzzing

`fuzz/` holds a `cargo-fuzz` target, `read_file`. It needs a nightly compiler,
so it is not a workspace member; CI runs it for 60 s. The stable stand-in is
the proptest `damaged_fixtures_never_panic` in `tests/fields.rs`.
