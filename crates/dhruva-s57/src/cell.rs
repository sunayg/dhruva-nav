// SPDX-License-Identifier: GPL-3.0-or-later

//! S-57 base cell (`.000`) reader: dataset parameters, vector records and
//! features with their geometry (IHO S-57 Edition 3.1, Part 3).
//!
//! Records are read in two passes, so their order in the file does not
//! matter. A feature that points at a missing or unusable vector record
//! keeps the rest of its geometry, and is dropped if none is left; the
//! cell still opens.

use crate::geometry::{self, NodeId, UsedEdge};
use crate::iso8211::{DdrField, Field, Iso8211, Record, Value};
use crate::{S57Error, catalogue};
use dhruva_core::{Bounds, LatLon};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

/// A feature's shape. Rings and line parts are lists of points; rings are
/// closed (last point = first).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Geometry {
    Point(LatLon),
    /// Soundings and their depths in metres.
    Soundings(Vec<(LatLon, f64)>),
    /// One or more line parts.
    Line(Vec<Vec<LatLon>>),
    /// Rings: first the outer ring (clockwise), then the holes
    /// (counter-clockwise).
    Area(Vec<Vec<LatLon>>),
}

/// S-57 geometric primitive of a feature.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Prim {
    Point,
    Line,
    Area,
}

/// One S-57 feature object.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Feature {
    /// Object class acronym (`DEPARE`), or its code as text if unknown.
    pub class: String,
    pub prim: Prim,
    /// Attribute acronym (`DRVAL1`, or the code as text if unknown) to value,
    /// national attributes (NATF) included.
    pub attrs: BTreeMap<String, String>,
    pub geometry: Geometry,
    pub bounds: Bounds,
    /// SCAMIN: the smallest scale (largest denominator) to show it at.
    pub scamin: Option<u32>,
}

/// A base cell.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct S57Cell {
    /// Dataset name without its extension (`US5NY1DE`).
    pub name: String,
    pub edition: u32,
    pub update: u32,
    /// Compilation scale denominator (DSPM CSCL).
    pub compilation_scale: u32,
    /// Outer rings of the `M_COVR` areas with `CATCOV=1`.
    pub coverage: Vec<Vec<LatLon>>,
    pub bounds: Bounds,
    pub features: Vec<Feature>,
}

const RCNM_FE: u8 = 100;
const RCNM_VI: u8 = 110;
const RCNM_VC: u8 = 120;
const RCNM_VE: u8 = 130;

fn corrupt(msg: impl Into<String>) -> S57Error {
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

/// A vector record as stored: coordinates still in file units.
#[derive(Default)]
struct RawVector {
    sg2d: Vec<(i64, i64)>,
    sg3d: Vec<(i64, i64, i64)>,
    /// Begin and end node (VRPT with TOPI 1 and 2) of an edge.
    begin: Option<NodeId>,
    end: Option<NodeId>,
}

/// A spatial pointer of a feature (FSPT).
struct Pointer {
    target: (u8, u32),
    reversed: bool,
    interior: bool,
}

struct RawFeature {
    prim: u8,
    objl: u16,
    attrs: Vec<(u16, String)>,
    pointers: Vec<Pointer>,
}

#[derive(Default)]
struct Raw {
    name: Option<String>,
    edition: u32,
    update: u32,
    nall: u8,
    cscl: u32,
    comf: Option<u32>,
    somf: Option<u32>,
    vectors: HashMap<(u8, u32), RawVector>,
    features: Vec<RawFeature>,
}

impl Raw {
    fn read(iso: &Iso8211, records: &[Record]) -> Result<Raw, S57Error> {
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
                }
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
                        let (rcnm, id) = name(&r, n)?;
                        if rcnm != RCNM_VC {
                            continue;
                        }
                        match int(&r, t)? {
                            1 => v.begin = Some(id),
                            2 => v.end = Some(id),
                            _ => {}
                        }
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
                            reversed: int(&r, o)? == 2,
                            interior: int(&r, u)? == 2,
                        });
                    }
                }
                _ => {}
            }
        }
        let (prim, objl) = feature.ok_or_else(|| corrupt("feature record without FRID"))?;
        self.features.push(RawFeature {
            prim,
            objl,
            attrs,
            pointers,
        });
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

/// An edge ready to use: its nodes and every point.
struct Edge {
    begin: NodeId,
    end: NodeId,
    points: Vec<LatLon>,
}

struct Builder<'a> {
    raw: &'a Raw,
    comf: f64,
    somf: f64,
    edges: HashMap<u32, Edge>,
}

impl Builder<'_> {
    fn latlon(&self, y: i64, x: i64) -> LatLon {
        LatLon {
            lat: y as f64 / self.comf,
            lon: x as f64 / self.comf,
        }
    }

    fn node_point(&self, rcnm: u8, id: u32) -> Option<LatLon> {
        let v = self.raw.vectors.get(&(rcnm, id))?;
        v.sg2d.first().map(|&(y, x)| self.latlon(y, x))
    }

    fn build_edges(&mut self) {
        for (&(rcnm, id), v) in &self.raw.vectors {
            if rcnm != RCNM_VE {
                continue;
            }
            let (Some(begin), Some(end)) = (v.begin, v.end) else {
                continue;
            };
            let (Some(b), Some(e)) = (
                self.node_point(RCNM_VC, begin),
                self.node_point(RCNM_VC, end),
            ) else {
                continue;
            };
            let mut points = Vec::with_capacity(v.sg2d.len() + 2);
            points.push(b);
            points.extend(v.sg2d.iter().map(|&(y, x)| self.latlon(y, x)));
            points.push(e);
            self.edges.insert(id, Edge { begin, end, points });
        }
    }

    fn used_edges(&self, f: &RawFeature) -> Vec<UsedEdge<'_>> {
        f.pointers
            .iter()
            .filter(|p| p.target.0 == RCNM_VE)
            .filter_map(|p| {
                let e = self.edges.get(&p.target.1)?;
                Some(UsedEdge {
                    begin: e.begin,
                    end: e.end,
                    points: &e.points,
                    reversed: p.reversed,
                    interior: p.interior,
                })
            })
            .collect()
    }

    fn point_geometry(&self, f: &RawFeature) -> Option<Geometry> {
        let mut first = None;
        let mut soundings = Vec::new();
        for p in &f.pointers {
            let (rcnm, id) = p.target;
            if rcnm != RCNM_VI && rcnm != RCNM_VC {
                continue;
            }
            let Some(v) = self.raw.vectors.get(&(rcnm, id)) else {
                continue;
            };
            for &(y, x, z) in &v.sg3d {
                soundings.push((self.latlon(y, x), z as f64 / self.somf));
            }
            if first.is_none() {
                first = v.sg2d.first().map(|&(y, x)| self.latlon(y, x));
            }
        }
        if !soundings.is_empty() {
            Some(Geometry::Soundings(soundings))
        } else {
            first.map(Geometry::Point)
        }
    }

    /// The feature, and its exterior rings if it is an area.
    fn feature(&self, f: &RawFeature) -> Option<(Feature, Vec<Vec<LatLon>>)> {
        let mut exteriors = Vec::new();
        let (prim, geometry) = match f.prim {
            1 => (Prim::Point, self.point_geometry(f)?),
            2 => {
                let parts = geometry::lines(&self.used_edges(f));
                (Prim::Line, Geometry::Line(parts))
            }
            3 => {
                let rings = geometry::rings(&self.used_edges(f));
                let mut out = Vec::with_capacity(rings.len());
                for r in rings {
                    if r.exterior {
                        exteriors.push(r.points.clone());
                    }
                    out.push(r.points);
                }
                (Prim::Area, Geometry::Area(out))
            }
            // 255: no geometry (collection objects such as C_AGGR).
            _ => return None,
        };
        let bounds = match &geometry {
            Geometry::Point(p) => geometry::bounds([p]),
            Geometry::Soundings(s) => geometry::bounds(s.iter().map(|(p, _)| p)),
            Geometry::Line(parts) | Geometry::Area(parts) => {
                geometry::bounds(parts.iter().flatten())
            }
        }?;
        let mut attrs = BTreeMap::new();
        for (code, value) in &f.attrs {
            if value.is_empty() {
                continue;
            }
            let key = catalogue::attribute(*code).map_or_else(|| code.to_string(), str::to_owned);
            attrs.insert(key, value.clone());
        }
        let scamin = attrs.get("SCAMIN").and_then(|s| s.trim().parse().ok());
        let class =
            catalogue::object_class(f.objl).map_or_else(|| f.objl.to_string(), str::to_owned);
        let feature = Feature {
            class,
            prim,
            attrs,
            geometry,
            bounds,
            scamin,
        };
        Some((feature, exteriors))
    }
}

impl S57Cell {
    /// Scale used for a cell whose compilation scale is 0 (not given): as
    /// a KAP without one, less detailed than any real chart.
    pub const NO_SCALE: u32 = 100_000_000;

    /// The scale (1:N) to compare this cell with other charts by: the
    /// compilation scale, or [`S57Cell::NO_SCALE`] if it is 0. Everything
    /// that ranks or clips charts by scale uses this, so they agree.
    pub fn scale(&self) -> u32 {
        if self.compilation_scale == 0 {
            Self::NO_SCALE
        } else {
            self.compilation_scale
        }
    }

    /// Read a base cell (`.000`). Update files are not applied.
    pub fn open(path: &Path) -> Result<S57Cell, S57Error> {
        let bytes = std::fs::read(path)?;
        let (iso, records) = Iso8211::open(&bytes)?;
        let raw = Raw::read(&iso, &records)?;
        let name = raw
            .name
            .clone()
            .ok_or_else(|| corrupt("not an S-57 cell: no DSID"))?;
        let (Some(comf), Some(somf)) = (raw.comf, raw.somf) else {
            return Err(corrupt("not an S-57 cell: no DSPM"));
        };
        if comf == 0 || somf == 0 {
            return Err(corrupt("DSPM COMF or SOMF is zero"));
        }
        let mut b = Builder {
            raw: &raw,
            comf: f64::from(comf),
            somf: f64::from(somf),
            edges: HashMap::new(),
        };
        b.build_edges();

        let mut features = Vec::with_capacity(raw.features.len());
        let mut coverage = Vec::new();
        for f in &raw.features {
            let Some((feature, exteriors)) = b.feature(f) else {
                continue;
            };
            if feature.class == "M_COVR"
                && feature.attrs.get("CATCOV").map(String::as_str) == Some("1")
            {
                coverage.extend(exteriors);
            }
            features.push(feature);
        }

        let bounds = match geometry::bounds(coverage.iter().flatten()) {
            Some(b) => b,
            None => features
                .iter()
                .map(|f| f.bounds)
                .reduce(|a, b| Bounds {
                    south: a.south.min(b.south),
                    west: a.west.min(b.west),
                    north: a.north.max(b.north),
                    east: a.east.max(b.east),
                })
                .ok_or_else(|| corrupt("cell has no features"))?,
        };

        Ok(S57Cell {
            name,
            edition: raw.edition,
            update: raw.update,
            compilation_scale: raw.cscl,
            coverage,
            bounds,
            features,
        })
    }
}
