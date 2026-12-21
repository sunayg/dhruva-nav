// SPDX-License-Identifier: GPL-3.0-or-later
//! Writes one reference station of any tide file, and the years asked for,
//! as a HARMONIC/IDX pair that `IdxFile` reads. A dev tool (see
//! `examples/tcd_to_idx.rs`) for small test fixtures; the app does not use it.

use std::fmt::Write as _;
use std::ops::RangeInclusive;
use std::path::Path;

use crate::error::TideError;
use crate::file::DataFile;
use crate::station::{StationDetail, StationKind, Units};

fn unit_text(u: Units) -> &'static str {
    match u {
        Units::Feet => "feet",
        Units::Metres => "meters",
        Units::Knots => "knots",
        Units::KnotsSquared => "knots^2",
    }
}

/// `[-]hh:mm` of a number of seconds.
fn hhmm(s: i32) -> String {
    let a = s.unsigned_abs() / 60;
    format!(
        "{}{:02}:{:02}",
        if s < 0 { "-" } else { "" },
        a / 60,
        a % 60
    )
}

/// Write reference station `record` of `file` to `out` (the HARMONIC file)
/// and `out` + ".IDX" (the index). Only the years in `years` and only the
/// constituents with a non-zero amplitude are kept. Numbers are written so
/// that they read back exactly.
pub fn write_idx_pair(
    file: &DataFile,
    record: usize,
    years: RangeInclusive<i32>,
    out: &Path,
) -> Result<(), TideError> {
    let bad = |m: String| TideError::InvalidInput(m);
    let station = file
        .stations()
        .get(record)
        .ok_or_else(|| TideError::NotFound(format!("record {record}")))?;
    let StationDetail::Reference {
        datum_offset,
        meridian_s,
    } = station.detail
    else {
        return Err(bad(format!("{} is not a reference station", station.name)));
    };
    let tables = file.tables();
    let constants = file.constants(record)?;
    let (first, last) = (*years.start(), *years.end());
    if first > last || !tables.years().contains(&first) || !tables.years().contains(&last) {
        return Err(bad(format!(
            "years {first}..={last} are not all inside {}..={}",
            tables.years().start(),
            tables.years().end()
        )));
    }
    let keep: Vec<usize> = (0..tables.constituents.len())
        .filter(|&c| constants.amplitude.get(c).is_some_and(|a| *a != 0.0))
        .collect();
    if keep.is_empty() {
        return Err(bad(format!(
            "{} has no non-zero constituents",
            station.name
        )));
    }
    let table = |f: &dyn Fn(usize, i32) -> Result<f64, TideError>| -> Result<String, TideError> {
        let mut s = String::new();
        for &c in &keep {
            let name = &tables.constituents[c].name;
            let _ = writeln!(s, "{name}");
            let row: Result<Vec<String>, TideError> = (first..=last)
                .map(|y| Ok(format!("{}", f(c, y)? as f32)))
                .collect();
            let _ = writeln!(s, "{}", row?.join(" "));
        }
        Ok(s)
    };
    let n_years = last - first + 1;
    let mut h = String::new();
    let _ = writeln!(
        h,
        "# Written by dhruva-tides examples/tcd_to_idx from {}, station \"{}\".",
        station.data_source, station.name
    );
    let _ = writeln!(h, "# Number of constituents\n{}", keep.len());
    let _ = writeln!(h, "# Constituent speeds");
    for &c in &keep {
        let k = &tables.constituents[c];
        let _ = writeln!(h, "{} {}", k.name, k.speed_deg_per_hr);
    }
    let _ = writeln!(h, "# First year\n{first}\n# Number of years\n{n_years}");
    let _ = writeln!(h, "# Equilibrium arguments");
    h.push_str(&table(&|c, y| tables.equilibrium_deg(c, y))?);
    let _ = writeln!(h, "*END*\n# Node factors\n{n_years}");
    h.push_str(&table(&|c, y| tables.node_factor(c, y))?);
    let _ = writeln!(h, "*END*\n");
    let _ = writeln!(h, "# Stations");
    let _ = writeln!(h, "{}", station.name);
    let _ = writeln!(h, "{} :{}", hhmm(meridian_s), station.zone);
    let _ = writeln!(h, "{} {}", datum_offset, unit_text(station.units));
    for &c in &keep {
        let _ = writeln!(
            h,
            "{} {} {}",
            tables.constituents[c].name, constants.amplitude[c], constants.phase_deg[c]
        );
    }
    let letter = if station.kind == StationKind::Current {
        'C'
    } else {
        'T'
    };
    let idx = format!(
        "# Index written by dhruva-tides examples/tcd_to_idx.\n{letter}Dev:::: {} {} 0:00 {}\n",
        station.pos.lon, station.pos.lat, station.name
    );
    let io = |file: &Path, source| TideError::Io {
        file: file.to_path_buf(),
        source,
    };
    std::fs::write(out, h).map_err(|e| io(out, e))?;
    let mut idx_path = out.as_os_str().to_owned();
    idx_path.push(".IDX");
    let idx_path = std::path::PathBuf::from(idx_path);
    std::fs::write(&idx_path, idx).map_err(|e| io(&idx_path, e))
}
