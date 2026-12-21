// SPDX-License-Identifier: GPL-3.0-or-later
//! Dev-only: write one station of a tide file, and the years asked for, as a
//! HARMONIC/IDX pair (`<out>` and `<out>.IDX`) for use as a small test
//! fixture. Not used by the app, CI or the tests' own data.
//!
//! cargo run -p dhruva-tides --example tcd_to_idx -- FILE STATION_ID FIRST_YEAR LAST_YEAR OUT

use std::path::Path;
use std::process::ExitCode;

use dhruva_tides::{StationDetail, open_data_file, write_idx_pair};

fn run(args: &[String]) -> Result<(), String> {
    let [file, id, first, last, out] = args else {
        return Err("want: FILE STATION_ID FIRST_YEAR LAST_YEAR OUT".into());
    };
    let first: i32 = first.parse().map_err(|_| format!("bad year {first}"))?;
    let last: i32 = last.parse().map_err(|_| format!("bad year {last}"))?;
    let (f, _) = open_data_file(Path::new(file)).map_err(|e| e.to_string())?;
    // An id can name two records (a reference and a subordinate): take the
    // reference one.
    let record = f
        .stations()
        .iter()
        .find(|s| s.station_id == *id && matches!(s.detail, StationDetail::Reference { .. }))
        .ok_or_else(|| format!("no reference station with id {id} in {file}"))?
        .record;
    write_idx_pair(&f, record, first..=last, Path::new(out)).map_err(|e| e.to_string())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("tcd_to_idx: {e}");
            ExitCode::FAILURE
        }
    }
}
