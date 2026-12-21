// SPDX-License-Identifier: GPL-3.0-or-later

//! S-57 object class and attribute codes, their acronyms, readable names
//! and the meanings of enumerated values, from OpenCPN's
//! `s57objectclasses.csv`, `s57attributes.csv` and `s57expectedinput.csv`
//! (see `data/NOTICE`), built into the binary.

use std::collections::HashMap;
use std::sync::OnceLock;

const OBJECT_CLASSES: &str = include_str!("../data/s57objectclasses.csv");
const ATTRIBUTES: &str = include_str!("../data/s57attributes.csv");
const EXPECTED_INPUT: &str = include_str!("../data/s57expectedinput.csv");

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
        .filter_map(row)
        .map(|(code, _, acronym, _)| (code, acronym))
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

/// One row of a catalogue CSV: code, name (second column), acronym
/// (third) and the fourth column. Header, blank and malformed lines give
/// None.
fn row(line: &'static str) -> Option<(u16, &'static str, &'static str, &'static str)> {
    let cols = split_csv(line.trim_end_matches('\r'));
    let code = cols.first()?.trim().parse().ok()?;
    let acronym = cols.get(2)?.trim();
    let name = cols.get(1)?.trim();
    let fourth = cols.get(3).map_or("", |s| s.trim());
    (!acronym.is_empty()).then_some((code, name, acronym, fourth))
}

/// An object class or attribute by acronym.
struct Entry {
    code: u16,
    name: &'static str,
    /// The attribute type (`E` enumerated, `L` list, `F` float, ...);
    /// empty for object classes.
    kind: &'static str,
}

fn by_acronym(csv: &'static str, with_kind: bool) -> HashMap<&'static str, Entry> {
    csv.lines()
        .filter_map(row)
        .map(|(code, name, acronym, fourth)| {
            let kind = if with_kind { fourth } else { "" };
            (acronym, Entry { code, name, kind })
        })
        .collect()
}

fn class_entries() -> &'static HashMap<&'static str, Entry> {
    static MAP: OnceLock<HashMap<&'static str, Entry>> = OnceLock::new();
    MAP.get_or_init(|| by_acronym(OBJECT_CLASSES, false))
}

fn attribute_entries() -> &'static HashMap<&'static str, Entry> {
    static MAP: OnceLock<HashMap<&'static str, Entry>> = OnceLock::new();
    MAP.get_or_init(|| by_acronym(ATTRIBUTES, true))
}

/// (attribute code, value ID) to its meaning.
fn meanings() -> &'static HashMap<(u16, u32), &'static str> {
    static MAP: OnceLock<HashMap<(u16, u32), &'static str>> = OnceLock::new();
    MAP.get_or_init(|| {
        EXPECTED_INPUT
            .lines()
            .filter_map(|line| {
                let cols = split_csv(line.trim_end_matches('\r'));
                let code = cols.first()?.trim().parse().ok()?;
                let id = cols.get(1)?.trim().parse().ok()?;
                let meaning = cols.get(2)?.trim();
                (!meaning.is_empty()).then_some(((code, id), meaning))
            })
            .collect()
    })
}

/// The readable name of an object class (`DEPARE` → `Depth area`).
pub fn object_class_name(acronym: &str) -> Option<&'static str> {
    class_entries().get(acronym).map(|e| e.name)
}

/// The readable name of an attribute (`DRVAL1` → `Depth range value 1`).
pub fn attribute_name(acronym: &str) -> Option<&'static str> {
    attribute_entries().get(acronym).map(|e| e.name)
}

/// The unit shown after a value of an attribute, if it has one.
fn unit(acronym: &str) -> Option<&'static str> {
    match acronym {
        "DRVAL1" | "DRVAL2" | "VALSOU" | "VALDCO" | "HEIGHT" | "VERCLR" | "VERCCL" | "VERCOP"
        | "HORCLR" | "HORLEN" | "HORWID" | "ELEVAT" => Some(" m"),
        "VALNMR" => Some(" nm"),
        "SIGPER" => Some(" s"),
        "ORIENT" | "SECTR1" | "SECTR2" => Some("°"),
        _ => None,
    }
}

/// A value of attribute `acronym` as a person reads it: an enumerated
/// (`E`) value by its meaning (`COLOUR` `3` → `red`), a list (`L`) item
/// by item, joined with ", " (`1,3` → `white, red`; an item without a
/// meaning stays as it is); a depth, height, distance, period or angle
/// with its unit (`VALSOU` `2.4` → `2.4 m`); anything else, and an empty
/// value, as it is.
pub fn describe_value(acronym: &str, raw: &str) -> String {
    let value = raw.trim();
    if value.is_empty() {
        return raw.to_string();
    }
    if let Some(u) = unit(acronym) {
        return format!("{value}{u}");
    }
    match attribute_entries().get(acronym) {
        Some(e) if matches!(e.kind, "E" | "L") => value
            .split(',')
            .map(|item| {
                let item = item.trim();
                item.parse::<u32>()
                    .ok()
                    .and_then(|id| meanings().get(&(e.code, id)).copied())
                    .unwrap_or(item)
            })
            .collect::<Vec<_>>()
            .join(", "),
        _ => raw.to_string(),
    }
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
