// SPDX-License-Identifier: GPL-3.0-or-later

use crate::grib2::sections::Grib2Meta;

/// What a field measures, in the sailing set, or something else by name.
///
/// The mapping ignores the level: wind at 10 m and wind at 500 hPa both give
/// `WindU`, so callers pick the level they want from `product.level`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Quantity {
    WindU,
    WindV,
    Gust,
    PressureMsl,
    WaveHeight,
    WaveDirFrom,
    WavePeriod,
    RainRate,
    RainAccum,
    CurrentU,
    CurrentV,
    /// Not in the sailing set. The text names it, with its codes.
    Other(String),
}

/// Level type 101 in code table 4.5: mean sea level.
const MEAN_SEA_LEVEL: u8 = 101;

/// Map WMO codes (tables 4.2-0-x and 4.2-10-x) and the NCEP local parameters
/// to a [`Quantity`].
pub fn quantity(meta: &Grib2Meta) -> Quantity {
    let p = &meta.product;
    match (p.discipline, p.category, p.number) {
        (0, 2, 2) => Quantity::WindU,
        (0, 2, 3) => Quantity::WindV,
        (0, 2, 22) => Quantity::Gust,
        // PRMSL, and NCEP local MSLET (192) and MSLMA (198).
        (0, 3, 1) | (0, 3, 192) | (0, 3, 198) => Quantity::PressureMsl,
        // ECMWF writes MSL pressure as "pressure" on level type 101.
        (0, 3, 0) if p.level.kind == MEAN_SEA_LEVEL => Quantity::PressureMsl,
        (0, 1, 7) => Quantity::RainRate,
        (0, 1, 8) => Quantity::RainAccum,
        // Total precipitation rate (kg m-2 s-1) when instantaneous or
        // averaged; the same code in a template 4.8 or 4.11 message with
        // statistical process 1 (DWD ICON TOT_PREC) is an accumulation in
        // kg m-2.
        (0, 1, 52) if p.interval.is_some() && p.stat_process == Some(1) => Quantity::RainAccum,
        (0, 1, 52) => Quantity::RainRate,
        // HTSGW, DIRPW, PERPW: combined / primary wave fields.
        (10, 0, 3) => Quantity::WaveHeight,
        (10, 0, 10) => Quantity::WaveDirFrom,
        (10, 0, 11) => Quantity::WavePeriod,
        // Combined wind waves and swell: "mean wave direction" (14) and "mean
        // period" (15). ECMWF writes its wave direction and period this way
        // (checked with GDAL on the bosun ECMWF files: WWSDIR, MWSPER).
        (10, 0, 14) => Quantity::WaveDirFrom,
        (10, 0, 15) => Quantity::WavePeriod,
        (10, 1, 2) => Quantity::CurrentU,
        (10, 1, 3) => Quantity::CurrentV,
        // A GRIB1 parameter with no GRIB2 code here: category holds the
        // parameter table version.
        (255, t, n) => Quantity::Other(format!("GRIB1 parameter {n} (table {t})")),
        (d, c, n) => Quantity::Other(other_name(d, c, n)),
    }
}

fn other_name(d: u8, c: u8, n: u8) -> String {
    let name = match (d, c, n) {
        (0, 0, 0) => "Temperature",
        (0, 0, 6) => "Dew point temperature",
        (0, 1, 1) => "Relative humidity",
        (0, 1, 3) => "Precipitable water",
        (0, 2, 0) => "Wind direction",
        (0, 2, 1) => "Wind speed",
        (0, 3, 0) => "Pressure",
        (0, 3, 5) => "Geopotential height",
        (0, 6, 1) => "Total cloud cover",
        (0, 7, 6) => "CAPE",
        (10, 0, 4) => "Direction of wind waves",
        (10, 0, 5) => "Significant height of wind waves",
        (10, 0, 6) => "Mean period of wind waves",
        (10, 0, 7) => "Direction of swell waves",
        (10, 0, 8) => "Significant height of swell waves",
        (10, 0, 9) => "Mean period of swell waves",
        (10, 3, 0) => "Water temperature",
        _ => "parameter",
    };
    format!("{name} (discipline {d}, category {c}, number {n})")
}
