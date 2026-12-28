// SPDX-License-Identifier: GPL-3.0-or-later
//
// Ported from OpenCPN gui/src/cm93.cpp (commit bf400eb): GetNextAttr,
// translate_colmar and CreateS57Obj.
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

//! Feature attributes and the CM93 to S-57 class and attribute mapping.

use crate::{AttrType, Cm93Error, Dictionary};
use std::collections::BTreeMap;

/// A cursor over an attribute block. Every read is checked.
struct Cursor<'a> {
    block: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn short<T>() -> Result<T, Cm93Error> {
        Err(Cm93Error::Corrupt(
            "attribute value runs past the end of its block".into(),
        ))
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], Cm93Error> {
        let end = self.pos.checked_add(n).filter(|&e| e <= self.block.len());
        let Some(end) = end else {
            return Self::short();
        };
        let out = &self.block[self.pos..end];
        self.pos = end;
        Ok(out)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], Cm93Error> {
        let mut a = [0u8; N];
        a.copy_from_slice(self.take(N)?);
        Ok(a)
    }

    /// Bytes up to a zero, as Latin-1; the zero is consumed.
    fn string(&mut self) -> Result<String, Cm93Error> {
        let rest = &self.block[self.pos.min(self.block.len())..];
        let Some(len) = rest.iter().position(|&b| b == 0) else {
            return Self::short();
        };
        self.pos += len + 1;
        Ok(rest[..len].iter().map(|&b| char::from(b)).collect())
    }
}

/// `translate_colmar` (3106-3178): CM93's colour pattern number as an S-57
/// COLOUR list. Numbers outside the table are left as they are.
fn translate_colmar(v: &str) -> Option<&'static str> {
    Some(match v.parse::<i64>().ok()? {
        1 => "4",
        2 => "2",
        3 => "3",
        4 => "6",
        5 => "1",
        6 => "11",
        7 => "2,6",
        8 => "2,6,2",
        9 => "6,2",
        10 => "6,2,6",
        11 => "3,1",
        12 => "4,3,4",
        13 => "3,4,3",
        14 => "2,3,2",
        15 => "6,3,6",
        16 => "4,3",
        17 => "3,4",
        18 => "4,1",
        _ => return None,
    })
}

/// Decode a feature's attribute block (`GetNextAttr`, 2935-3006, and the
/// value reading in `CreateS57Obj`, 3236-3350).
///
/// `n_attrs` is the count byte that precedes the block in the file; the
/// block does not include it. Each attribute is a one-byte number, then a
/// value whose type the dictionary gives. Keys are S-57 names (`COLMAR`
/// is `COLOUR`); the CM93-only ones (`_wgsox`) keep their names.
///
/// An attribute number the dictionary does not know, or knows without a
/// type, ends the list (its length cannot be known): what was read is
/// kept. A value that runs past the end of the block is `Corrupt`. A block
/// that ends cleanly before `n_attrs` attributes are read keeps those it
/// has.
#[doc(hidden)]
pub fn attributes(
    n_attrs: u8,
    block: &[u8],
    dict: &Dictionary,
) -> Result<BTreeMap<String, String>, Cm93Error> {
    let mut out = BTreeMap::new();
    let mut c = Cursor { block, pos: 0 };
    for _ in 0..n_attrs {
        let Some(&id) = block.get(c.pos) else { break };
        c.pos += 1;
        let Some((name, ty)) = dict.attr(u16::from(id)) else {
            break;
        };
        let mut integer = false;
        let value = match ty {
            AttrType::Byte => {
                integer = true;
                c.take(1)?[0].to_string()
            }
            AttrType::Word => {
                let w = u16::from_le_bytes(c.array()?);
                (f64::from(w) / 10.0).to_string()
            }
            AttrType::Long => {
                integer = true;
                i32::from_le_bytes(c.array()?).to_string()
            }
            AttrType::Float => f32::from_le_bytes(c.array()?).to_string(),
            AttrType::String => c.string()?,
            AttrType::Complex => {
                c.take(3)?;
                c.string()?
            }
            AttrType::List => {
                let n = usize::from(c.take(1)?[0]);
                let items: Vec<String> = c.take(n)?.iter().map(u8::to_string).collect();
                items.join(",")
            }
            // Never seen in a dictionary (cm93.cpp:2948): two bytes.
            AttrType::I => {
                integer = true;
                u16::from_le_bytes(c.array()?).to_string()
            }
        };
        if name == "COLMAR" {
            let v = if integer {
                translate_colmar(&value).map_or(value, str::to_string)
            } else {
                value
            };
            out.insert("COLOUR".to_string(), v);
        } else {
            out.insert(name.to_string(), value);
        }
    }
    Ok(out)
}

/// Classes whose points take an OBJNAM from INFORM (3419-3447).
const AID_PREFIXES: [&str; 9] = [
    "LIT", "LIGHTS", "BCN", "_slgto", "_boygn", "_bcngn", "_extgn", "TOWERS", "BOY",
];

/// The S-57 class for a CM93 class (3214-3222).
fn class_rename(class: &str) -> &str {
    match class {
        "ITDARE" => "DEPARE",
        "_m_sor" => "M_COVR",
        "SPOGRD" => "DMPGRD",
        "FSHHAV" => "FSHFAC",
        "OFSPRD" => "CTNARE",
        other => other,
    }
}

/// Apply OpenCPN's class and attribute substitutions to one feature and
/// return its final class. `kind` is the geometry kind (`geom & 0x0F`):
/// the aid rule applies to points (1) only, as in OpenCPN.
#[doc(hidden)]
pub fn map_feature(class: &str, kind: u8, attrs: &mut BTreeMap<String, String>) -> String {
    let final_class = class_rename(class).to_string();

    // Not in OpenCPN: an intertidal area mostly has no depth, and the new
    // class no longer says that it dries. `WATLEV` 4 (covers and uncovers)
    // does, so the chart check never takes it for a depth nobody knows.
    if class == "ITDARE" {
        attrs
            .entry("WATLEV".to_string())
            .or_insert_with(|| "4".to_string());
    }

    // $SCODE II25 on an area outline is the background fill (3362-3368).
    if class == "$AREAS"
        && let Some(v) = attrs.get_mut("$SCODE")
        && v == "II25"
    {
        *v = "BACKGROUND".to_string();
    }

    // An aid with INFORM and no OBJNAM is labelled with its INFORM.
    if kind == 1
        && AID_PREFIXES.iter().any(|p| final_class.starts_with(p))
        && !attrs.contains_key("OBJNAM")
        && let Some(v) = attrs.remove("INFORM")
    {
        attrs.insert("OBJNAM".to_string(), v);
    }
    final_class
}

/// The year and `YYYYMMDD` date of a coverage feature's `RECDAT` (or
/// `_dgdat`), as OpenCPN reads them (3371-3388): text that is not a date
/// becomes 20000101. `None` when the feature has neither attribute.
#[doc(hidden)]
pub fn coverage_date(attrs: &BTreeMap<String, String>) -> Option<(u32, String)> {
    let text = attrs.get("RECDAT").or_else(|| attrs.get("_dgdat"))?;
    let digits = text
        .as_bytes()
        .get(..8)
        .filter(|d| d.iter().all(u8::is_ascii_digit));
    if let Some(d) = digits {
        let num = |r: std::ops::Range<usize>| -> u32 {
            d[r].iter().fold(0, |a, &b| a * 10 + u32::from(b - b'0'))
        };
        let (y, m, day) = (num(0..4), num(4..6), num(6..8));
        if (1..=12).contains(&m) && (1..=31).contains(&day) {
            // Only ASCII digits, so the slice is valid UTF-8.
            return Some((y, text[..8].to_string()));
        }
    }
    Some((2000, "20000101".to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn type_i_moves_two_bytes() {
        let d = Dictionary::from_parts(
            &[],
            &[
                (100, "WRKATT", AttrType::I),
                (1, "OBJNAM", AttrType::String),
            ],
        );
        // I: two bytes (258), then OBJNAM "x".
        let block = [100, 2, 1, 1, b'x', 0];
        let a = attributes(2, &block, &d).unwrap();
        assert_eq!(a.get("WRKATT").map(String::as_str), Some("258"));
        assert_eq!(a.get("OBJNAM").map(String::as_str), Some("x"));
        // Only one byte of the two.
        assert!(matches!(
            attributes(1, &[100, 2], &d),
            Err(Cm93Error::Corrupt(_))
        ));
    }
}
