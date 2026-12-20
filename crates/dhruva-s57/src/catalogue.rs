// SPDX-License-Identifier: GPL-3.0-or-later

//! S-57 object class and attribute codes and their acronyms, from OpenCPN's
//! `s57objectclasses.csv` and `s57attributes.csv` (see `data/NOTICE`),
//! built into the binary.

use std::collections::HashMap;
use std::sync::OnceLock;

const OBJECT_CLASSES: &str = include_str!("../data/s57objectclasses.csv");
const ATTRIBUTES: &str = include_str!("../data/s57attributes.csv");

/// Split one CSV line, honouring double quotes (`"Buoy, lateral"`).
fn split_csv(line: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut quoted = false;
    for (i, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ',' if !quoted => {
                out.push(line[start..i].trim_matches('"'));
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(line[start..].trim_matches('"'));
    out
}

/// Code (first column) to acronym (third column), skipping the header and
/// blank or malformed lines.
fn parse(csv: &'static str) -> HashMap<u16, &'static str> {
    csv.lines()
        .filter_map(|line| {
            let cols = split_csv(line.trim_end_matches('\r'));
            let code = cols.first()?.trim().parse().ok()?;
            let acronym = cols.get(2)?.trim();
            (!acronym.is_empty()).then_some((code, acronym))
        })
        .collect()
}

/// The acronym of an object class code (`42` → `DEPARE`).
pub fn object_class(code: u16) -> Option<&'static str> {
    static MAP: OnceLock<HashMap<u16, &'static str>> = OnceLock::new();
    MAP.get_or_init(|| parse(OBJECT_CLASSES))
        .get(&code)
        .copied()
}

/// The acronym of an attribute code (`87` → `DRVAL1`).
pub fn attribute(code: u16) -> Option<&'static str> {
    static MAP: OnceLock<HashMap<u16, &'static str>> = OnceLock::new();
    MAP.get_or_init(|| parse(ATTRIBUTES)).get(&code).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_codes() {
        assert_eq!(object_class(17), Some("BOYLAT"));
        assert_eq!(object_class(42), Some("DEPARE"));
        assert_eq!(object_class(302), Some("M_COVR"));
        assert_eq!(attribute(75), Some("COLOUR"));
        assert_eq!(attribute(133), Some("SCAMIN"));
        assert_eq!(attribute(301), Some("NOBJNM"));
        assert_eq!(object_class(9999), None);
    }
}
