// SPDX-License-Identifier: GPL-3.0-or-later

//! The records of an S-57 cell as stored, read from ISO 8211 with their
//! versions, pointers and masks kept whole. [`crate::cell`] builds features
//! from them.

// Versions, masks and the feature index are kept for applying updates; the
// reader does not read them yet.
#![allow(dead_code)]

use crate::S57Error;
use crate::iso8211::{DdrField, Field, Iso8211, Record, Value};
use std::collections::HashMap;

const RCNM_FE: u8 = 100;
pub(crate) const RCNM_VI: u8 = 110;
pub(crate) const RCNM_VC: u8 = 120;
pub(crate) const RCNM_VE: u8 = 130;

pub(crate) fn corrupt(msg: impl Into<String>) -> S57Error {
    S57Error::Corrupt(msg.into())
}

/// Index of a subfield by its label.
fn col(ddr: &DdrField, label: &str) -> Result<usize, S57Error> {
    ddr.subfields
        .iter()
        .position(|(l, _)| l == label)
        .ok_or_else(|| corrupt(format!("{} has no {label} subfield", ddr.tag)))
}

fn int(row: &[Value], i: usize) -> Result<i64, S57Error> {
    match row.get(i) {
        Some(Value::Int(v)) => Ok(*v),
        Some(Value::Text(s)) => s
            .trim()
            .parse()
            .map_err(|_| corrupt(format!("expected a number, found {s:?}"))),
        Some(Value::Float(f)) if f.fract() == 0.0 => Ok(*f as i64),
        other => Err(corrupt(format!("expected a number, found {other:?}"))),
    }
}

fn int_as<T: TryFrom<i64>>(row: &[Value], i: usize) -> Result<T, S57Error> {
    let v = int(row, i)?;
    T::try_from(v).map_err(|_| corrupt(format!("value {v} out of range")))
}

fn text(row: &[Value], i: usize) -> Result<String, S57Error> {
    match row.get(i) {
        Some(Value::Text(s)) => Ok(s.clone()),
        Some(Value::Int(v)) => Ok(v.to_string()),
        Some(Value::Float(f)) => Ok(f.to_string()),
        other => Err(corrupt(format!("expected text, found {other:?}"))),
    }
}

/// A `NAME` (`B(40)`): record name and record id.
fn name(row: &[Value], i: usize) -> Result<(u8, u32), S57Error> {
    let Some(Value::Bytes(b)) = row.get(i) else {
        return Err(corrupt("bad record pointer"));
    };
    match (b.first(), b.get(1..5)) {
        (Some(&rcnm), Some(id)) => Ok((rcnm, u32::from_le_bytes([id[0], id[1], id[2], id[3]]))),
        _ => Err(corrupt("short record pointer")),
    }
}

/// The DDR description of `field` and its decoded rows.
fn decode<'a>(
    iso: &'a Iso8211,
    field: &Field,
) -> Result<(&'a DdrField, Vec<Vec<Value>>), S57Error> {
    let ddr = iso
        .fields
        .get(&field.tag)
        .ok_or_else(|| corrupt(format!("field {} is not described", field.tag)))?;
    Ok((ddr, field.subfields(ddr)?))
}

/// The one row of a non-repeating field.
fn one_row<'a>(iso: &'a Iso8211, field: &Field) -> Result<(&'a DdrField, Vec<Value>), S57Error> {
    let (ddr, rows) = decode(iso, field)?;
    let row = rows
        .into_iter()
        .next()
        .ok_or_else(|| corrupt(format!("field {} is empty", field.tag)))?;
    Ok((ddr, row))
}

/// A numeric subfield that older files may lack: `default` if it is not
/// described.
fn opt_int_as<T: TryFrom<i64>>(
    ddr: &DdrField,
    row: &[Value],
    label: &str,
    default: T,
) -> Result<T, S57Error> {
    match col(ddr, label) {
        Ok(i) => int_as(row, i),
        Err(_) => Ok(default),
    }
}

/// A vector record as stored: coordinates still in file units.
#[derive(Debug, Default)]
pub(crate) struct RawVector {
    /// RVER: the record's version.
    pub rver: u16,
    /// ATTV: attribute code and value.
    pub attrs: Vec<(u16, String)>,
    pub sg2d: Vec<(i64, i64)>,
    pub sg3d: Vec<(i64, i64, i64)>,
    /// VRPT, in file order. An edge's begin and end node have TOPI 1 and 2.
    pub pointers: Vec<VectorPointer>,
}

/// A pointer of a vector record (VRPT).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct VectorPointer {
    pub target: (u8, u32),
    pub ornt: u8,
    pub usag: u8,
    pub topi: u8,
    pub mask: u8,
}

impl RawVector {
    /// The node (a connected node pointed at with this TOPI) of an edge:
    /// 1 begin, 2 end. The last such pointer wins.
    pub fn node(&self, topi: u8) -> Option<u32> {
        self.pointers
            .iter()
            .rev()
            .find(|p| p.topi == topi && p.target.0 == RCNM_VC)
            .map(|p| p.target.1)
    }
}

/// A spatial pointer of a feature (FSPT).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Pointer {
    pub target: (u8, u32),
    pub ornt: u8,
    pub usag: u8,
    pub mask: u8,
}

#[derive(Debug)]
pub(crate) struct RawFeature {
    pub rcid: u32,
    /// RVER: the record's version.
    pub rver: u16,
    pub prim: u8,
    pub objl: u16,
    pub attrs: Vec<(u16, String)>,
    pub pointers: Vec<Pointer>,
}

/// What the reader needs of a cell, with the records kept whole.
#[derive(Default)]
pub(crate) struct Raw {
    pub name: Option<String>,
    pub edition: u32,
    pub update: u32,
    /// DSID ISDT: issue date, `YYYYMMDD`.
    pub issue_date: String,
    pub nall: u8,
    pub cscl: u32,
    pub comf: Option<u32>,
    pub somf: Option<u32>,
    pub vectors: HashMap<(u8, u32), RawVector>,
    /// In file order. A deleted feature becomes `None`, so order is kept.
    pub features: Vec<Option<RawFeature>>,
    /// RCID to index in `features`.
    pub feature_index: HashMap<u32, usize>,
}

impl Raw {
    pub fn read(iso: &Iso8211, records: &[Record]) -> Result<Raw, S57Error> {
        let mut raw = Raw::default();
        // DSSI comes before the features that need its lexical level.
        for rec in records {
            for f in &rec.fields {
                match f.tag.as_str() {
                    "DSID" => raw.read_dsid(iso, f)?,
                    "DSSI" => {
                        let (ddr, row) = one_row(iso, f)?;
                        raw.nall = int_as(&row, col(ddr, "NALL")?)?;
                    }
                    "DSPM" => raw.read_dspm(iso, f)?,
                    _ => {}
                }
            }
        }
        for rec in records {
            if rec.fields.iter().any(|f| f.tag == "VRID") {
                raw.read_vector(iso, rec)?;
            } else if rec.fields.iter().any(|f| f.tag == "FRID") {
                raw.read_feature(iso, rec)?;
            }
        }
        Ok(raw)
    }

    fn read_dsid(&mut self, iso: &Iso8211, f: &Field) -> Result<(), S57Error> {
        let (ddr, row) = one_row(iso, f)?;
        let num = |label: &str| -> Result<u32, S57Error> {
            let s = text(&row, col(ddr, label)?)?;
            s.trim()
                .parse()
                .map_err(|_| corrupt(format!("DSID {label} is not a number: {s:?}")))
        };
        let dsnm = text(&row, col(ddr, "DSNM")?)?;
        let stem = match dsnm.rsplit_once('.') {
            Some((stem, _)) => stem,
            None => &dsnm,
        };
        self.name = Some(stem.trim().to_owned());
        self.issue_date = match col(ddr, "ISDT") {
            Ok(i) => text(&row, i)?.trim().to_owned(),
            Err(_) => String::new(),
        };
        self.edition = num("EDTN")?;
        self.update = num("UPDN")?;
        Ok(())
    }

    fn read_dspm(&mut self, iso: &Iso8211, f: &Field) -> Result<(), S57Error> {
        let (ddr, row) = one_row(iso, f)?;
        self.cscl = int_as(&row, col(ddr, "CSCL")?)?;
        self.comf = Some(int_as(&row, col(ddr, "COMF")?)?);
        self.somf = Some(int_as(&row, col(ddr, "SOMF")?)?);
        Ok(())
    }

    fn read_vector(&mut self, iso: &Iso8211, rec: &Record) -> Result<(), S57Error> {
        let mut key = None;
        let mut v = RawVector::default();
        for f in &rec.fields {
            match f.tag.as_str() {
                "VRID" => {
                    let (ddr, row) = one_row(iso, f)?;
                    key = Some((
                        int_as(&row, col(ddr, "RCNM")?)?,
                        int_as(&row, col(ddr, "RCID")?)?,
                    ));
                    v.rver = opt_int_as(ddr, &row, "RVER", 0)?;
                }
                "ATTV" => v.attrs.extend(attributes(iso, f)?),
                "SG2D" => {
                    let (ddr, rows) = decode(iso, f)?;
                    let (y, x) = (col(ddr, "YCOO")?, col(ddr, "XCOO")?);
                    for r in rows {
                        v.sg2d.push((int(&r, y)?, int(&r, x)?));
                    }
                }
                "SG3D" => {
                    let (ddr, rows) = decode(iso, f)?;
                    let (y, x, z) = (col(ddr, "YCOO")?, col(ddr, "XCOO")?, col(ddr, "VE3D")?);
                    for r in rows {
                        v.sg3d.push((int(&r, y)?, int(&r, x)?, int(&r, z)?));
                    }
                }
                "VRPT" => {
                    let (ddr, rows) = decode(iso, f)?;
                    let (n, t) = (col(ddr, "NAME")?, col(ddr, "TOPI")?);
                    for r in rows {
                        v.pointers.push(VectorPointer {
                            target: name(&r, n)?,
                            ornt: opt_int_as(ddr, &r, "ORNT", 255)?,
                            usag: opt_int_as(ddr, &r, "USAG", 255)?,
                            topi: int_as(&r, t)?,
                            mask: opt_int_as(ddr, &r, "MASK", 255)?,
                        });
                    }
                }
                _ => {}
            }
        }
        let key = key.ok_or_else(|| corrupt("vector record without VRID"))?;
        self.vectors.insert(key, v);
        Ok(())
    }

    fn read_feature(&mut self, iso: &Iso8211, rec: &Record) -> Result<(), S57Error> {
        let mut feature = None;
        let mut attrs = Vec::new();
        let mut pointers = Vec::new();
        for f in &rec.fields {
            match f.tag.as_str() {
                "FRID" => {
                    let (ddr, row) = one_row(iso, f)?;
                    let rcnm: u8 = int_as(&row, col(ddr, "RCNM")?)?;
                    if rcnm != RCNM_FE {
                        return Err(corrupt(format!("FRID with record name {rcnm}")));
                    }
                    feature = Some((
                        int_as(&row, col(ddr, "RCID")?)?,
                        opt_int_as(ddr, &row, "RVER", 0)?,
                        int_as(&row, col(ddr, "PRIM")?)?,
                        int_as(&row, col(ddr, "OBJL")?)?,
                    ));
                }
                "ATTF" => attrs.extend(attributes(iso, f)?),
                // National attributes only add names and notes: one that
                // cannot be read is left out rather than losing the cell.
                "NATF" => {
                    let natf = if self.nall == 2 {
                        Ok(ucs2_attributes(&f.data))
                    } else {
                        attributes(iso, f)
                    };
                    attrs.extend(natf.unwrap_or_default());
                }
                "FSPT" => {
                    let (ddr, rows) = decode(iso, f)?;
                    let (n, o, u) = (col(ddr, "NAME")?, col(ddr, "ORNT")?, col(ddr, "USAG")?);
                    for r in rows {
                        pointers.push(Pointer {
                            target: name(&r, n)?,
                            ornt: int_as(&r, o)?,
                            usag: int_as(&r, u)?,
                            mask: opt_int_as(ddr, &r, "MASK", 255)?,
                        });
                    }
                }
                _ => {}
            }
        }
        let (rcid, rver, prim, objl) =
            feature.ok_or_else(|| corrupt("feature record without FRID"))?;
        self.feature_index.insert(rcid, self.features.len());
        self.features.push(Some(RawFeature {
            rcid,
            rver,
            prim,
            objl,
            attrs,
            pointers,
        }));
        Ok(())
    }
}

/// ATTF (or a Latin-1 NATF): attribute code and value per row.
fn attributes(iso: &Iso8211, f: &Field) -> Result<Vec<(u16, String)>, S57Error> {
    let (ddr, rows) = decode(iso, f)?;
    let (l, v) = (col(ddr, "ATTL")?, col(ddr, "ATVL")?);
    rows.iter()
        .map(|r| Ok((int_as(r, l)?, text(r, v)?)))
        .collect()
}

/// NATF at lexical level 2: each value is UCS-2 (little-endian) ending in
/// a 0x001F unit, which the generic ISO 8211 decoder cannot split.
fn ucs2_attributes(data: &[u8]) -> Vec<(u16, String)> {
    let mut out = Vec::new();
    let mut units = data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| u16::from_le_bytes(c));
    // ATTL is a 2-byte integer: one unit.
    while let Some(code) = units.next() {
        let mut s = Vec::new();
        for u in units.by_ref() {
            if u == 0x1F || u == 0x1E {
                break;
            }
            s.push(u);
        }
        out.push((code, String::from_utf16_lossy(&s)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::iso8211::Iso8211;
    use crate::raw_test_writer as s57_writer;
    use s57_writer::{CellSpec, cell_bytes};

    fn raw() -> Raw {
        raw_of(CellSpec::default())
    }

    fn raw_of(spec: CellSpec) -> Raw {
        let bytes = cell_bytes(&spec);
        let (iso, records) = Iso8211::open(&bytes).unwrap();
        Raw::read(&iso, &records).unwrap()
    }

    fn feature(raw: &Raw, rcid: u32) -> &RawFeature {
        let i = raw.feature_index[&rcid];
        raw.features[i].as_ref().unwrap()
    }

    #[test]
    fn keeps_rver_and_rcid() {
        let raw = raw();
        assert_eq!(raw.features.len(), 8);
        for (i, f) in raw.features.iter().enumerate() {
            let f = f.as_ref().unwrap();
            assert_eq!(f.rcid, i as u32 + 1);
            assert_eq!(f.rver, 1);
            assert_eq!(raw.feature_index[&f.rcid], i);
        }
        assert_eq!(feature(&raw, 2).objl, 42);
        assert_eq!(raw.vectors[&(130, 6)].rver, 1);
        assert_eq!(raw.vectors[&(110, 1)].rver, 1);
    }

    #[test]
    fn keeps_all_vector_pointers_with_mask() {
        let raw = raw();
        let e = &raw.vectors[&(130, 1)];
        // Written end node first.
        assert_eq!(
            e.pointers,
            vec![
                VectorPointer {
                    target: (120, 2),
                    ornt: 255,
                    usag: 255,
                    topi: 2,
                    mask: 255
                },
                VectorPointer {
                    target: (120, 1),
                    ornt: 255,
                    usag: 255,
                    topi: 1,
                    mask: 255
                },
            ]
        );
    }

    #[test]
    fn keeps_fspt_usag_and_mask() {
        let raw = raw();
        let depare = feature(&raw, 2);
        assert_eq!(
            depare.pointers[0],
            Pointer {
                target: (130, 5),
                ornt: 1,
                usag: 2,
                mask: 255
            }
        );
        assert_eq!(depare.pointers.len(), 5);
        assert_eq!(feature(&raw, 5).pointers[0].ornt, 2);
        assert_eq!(feature(&raw, 3).pointers[0].usag, 255);
    }

    #[test]
    fn keeps_dsid_issue_date() {
        assert_eq!(raw().issue_date, "20261220");
    }

    #[test]
    fn keeps_non_default_pointer_values() {
        let raw = raw_of(CellSpec {
            marked_pointers: true,
            ..CellSpec::default()
        });
        let p = &raw.vectors[&(130, 1)].pointers;
        assert!(p.iter().all(|p| (p.ornt, p.usag, p.mask) == (1, 1, 1)));
        assert_eq!(p[0].topi, 2);
        assert_eq!(p[1].topi, 1);
        let other = &raw.vectors[&(130, 2)].pointers;
        assert!(other.iter().all(|p| p.mask == 255));
        let depare = feature(&raw, 2);
        assert_eq!(depare.pointers[0].mask, 1);
        assert_eq!(depare.pointers[1].mask, 255);
    }
}
