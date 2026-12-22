// SPDX-License-Identifier: GPL-3.0-or-later
// Ported from OpenCPN gui/src/cm93.cpp (cm93_dictionary::LoadDictionary):
//
// Copyright (C) 2010 by David S. Register
//
// This program is free software; you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation; either version 2 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program; if not, see <https://www.gnu.org/licenses/>.

use crate::Cm93Error;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

/// How an attribute's value is stored in a cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttrType {
    Byte,
    Word,
    Long,
    Float,
    String,
    Complex,
    List,
    I,
}

/// Largest dictionary file read. The real files are well under 100 KiB.
const MAX_DICT_BYTES: u64 = 4 << 20;

/// Class and attribute names for a CM93 set.
#[derive(Debug)]
pub struct Dictionary {
    classes: HashMap<u16, String>,
    attrs: HashMap<u16, (String, AttrType)>,
}

/// The file in `dir` whose name equals `name` ignoring ASCII case.
fn find_file(dir: &Path, name: &str) -> Option<PathBuf> {
    let mut hits: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(name))
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    hits.sort();
    hits.into_iter().next()
}

fn read_text(path: &Path) -> Result<String, Cm93Error> {
    use std::io::Read;
    let f = std::fs::File::open(path)?;
    let mut buf = Vec::new();
    f.take(MAX_DICT_BYTES + 1).read_to_end(&mut buf)?;
    if buf.len() as u64 > MAX_DICT_BYTES {
        return Err(Cm93Error::TooBig(MAX_DICT_BYTES + 1));
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

fn attr_type(name: &str) -> Option<AttrType> {
    match name {
        "aFLOAT" => Some(AttrType::Float),
        "aBYTE" => Some(AttrType::Byte),
        "aSTRING" => Some(AttrType::String),
        "aCMPLX" => Some(AttrType::Complex),
        "aLIST" => Some(AttrType::List),
        "aWORD10" => Some(AttrType::Word),
        "aLONG" => Some(AttrType::Long),
        _ => None,
    }
}

impl Dictionary {
    /// Load the dictionary files that sit directly in `dir`.
    ///
    /// Like OpenCPN, `ATTRLUT.DIC` is read first; `CM93ATTR.DIC` is used
    /// only when it is absent. `CM93OBJ.DIC` is always needed. File names
    /// match ignoring case.
    pub fn load(dir: &Path) -> Result<Dictionary, Cm93Error> {
        let missing = |name: &str| {
            Cm93Error::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("{name} not found"),
            ))
        };
        let obj = find_file(dir, "CM93OBJ.DIC").ok_or_else(|| missing("CM93OBJ.DIC"))?;
        let classes = parse_classes(&read_text(&obj)?)?;

        // cm93.cpp:662-: ATTRLUT.DIC (type in the 6th field); 800-: CM93ATTR.DIC
        // (type in the 3rd field).
        let attrs = if let Some(p) = find_file(dir, "ATTRLUT.DIC") {
            parse_attrs(&read_text(&p)?, 5, 6)?
        } else if let Some(p) = find_file(dir, "CM93ATTR.DIC") {
            parse_attrs(&read_text(&p)?, 2, 3)?
        } else {
            return Err(missing("CM93ATTR.DIC"));
        };
        Ok(Dictionary { classes, attrs })
    }

    /// The first folder from `start` up to and including `stop` where
    /// [`Dictionary::load`] works. Nothing is searched above `stop`, and
    /// nothing at all when `start` is not under `stop`.
    pub fn find(start: &Path, stop: &Path) -> Option<PathBuf> {
        // `..` could climb past `stop` while still passing `starts_with`.
        let has_parent_dir = |p: &Path| p.components().any(|c| c == Component::ParentDir);
        if has_parent_dir(start) || has_parent_dir(stop) || !start.starts_with(stop) {
            return None;
        }
        let mut cur = start;
        loop {
            if Dictionary::load(cur).is_ok() {
                return Some(cur.to_path_buf());
            }
            if cur == stop {
                return None;
            }
            cur = cur.parent()?;
        }
    }

    /// A dictionary from lists, for tests of code that reads a `Dictionary`.
    #[cfg(test)]
    pub(crate) fn from_parts(
        classes: &[(u16, &str)],
        attrs: &[(u16, &str, AttrType)],
    ) -> Dictionary {
        Dictionary {
            classes: classes.iter().map(|&(n, s)| (n, s.to_string())).collect(),
            attrs: attrs
                .iter()
                .map(|&(n, s, t)| (n, (s.to_string(), t)))
                .collect(),
        }
    }

    /// The S-57-style acronym of a class number.
    pub fn class(&self, n: u16) -> Option<&str> {
        self.classes.get(&n).map(String::as_str)
    }

    /// The acronym and value type of an attribute number. An attribute
    /// whose type name is not known has no entry, as OpenCPN ignores it.
    pub fn attr(&self, n: u16) -> Option<(&str, AttrType)> {
        self.attrs.get(&n).map(|(s, t)| (s.as_str(), *t))
    }
}

/// `NAME|number|geometry|...`, one class per line.
fn parse_classes(text: &str) -> Result<HashMap<u16, String>, Cm93Error> {
    let mut out = HashMap::new();
    for line in text.lines() {
        let mut f = line.split('|');
        let (Some(name), Some(num)) = (f.next(), f.next()) else {
            continue;
        };
        let (name, Ok(num)) = (name.trim(), num.trim().parse::<u16>()) else {
            continue;
        };
        if name.is_empty() {
            continue;
        }
        out.insert(num, name.to_string());
    }
    if out.is_empty() {
        return Err(Cm93Error::Corrupt("CM93OBJ.DIC has no usable line".into()));
    }
    Ok(out)
}

/// `NAME|number|...|aTYPE`, with the type at field `type_idx`. Lines need
/// at least `min_fields` fields; lines starting with `;` are comments.
fn parse_attrs(
    text: &str,
    type_idx: usize,
    min_fields: usize,
) -> Result<HashMap<u16, (String, AttrType)>, Cm93Error> {
    let mut out = HashMap::new();
    let mut usable = false;
    for line in text.lines() {
        if line.starts_with(';') {
            continue;
        }
        let f: Vec<&str> = line.split('|').collect();
        if f.len() < min_fields {
            continue;
        }
        let name = f[0].trim();
        let Ok(num) = f[1].trim().parse::<u16>() else {
            continue;
        };
        if name.is_empty() {
            continue;
        }
        usable = true;
        if let Some(t) = attr_type(f[type_idx].trim()) {
            out.insert(num, (name.to_string(), t));
        }
    }
    if !usable {
        return Err(Cm93Error::Corrupt(
            "attribute dictionary has no usable line".into(),
        ));
    }
    Ok(out)
}
