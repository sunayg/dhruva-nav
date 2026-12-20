// SPDX-License-Identifier: GPL-3.0-or-later

//! Test-support S-57 base cell writer. Writes one small cell with the same
//! DDR layout as NOAA cells: DSID/DSSI, DSPM, connected and isolated nodes,
//! edges and the features listed on [`write_cell`].
#![allow(dead_code)]

#[path = "iso8211_writer.rs"]
mod iso8211_writer;

use iso8211_writer::{DdrSpec, ascii_ut, b11, b12, b14, b24, write_iso8211};
use std::path::Path;

/// Cell-level values written to DSID, DSSI and DSPM.
#[derive(Clone, Debug)]
pub struct CellSpec {
    /// Written to DSNM as `<name>.000`.
    pub name: String,
    pub edition: u32,
    pub update: u32,
    pub compilation_scale: u32,
    pub comf: u32,
    pub somf: u32,
    /// Lexical level of national attributes (NATF): 1 Latin-1, 2 UCS-2.
    pub nall: u8,
    /// Added to every written (lat, lon), in degrees, to move the cell.
    pub shift_deg: (f64, f64),
    /// The DEPARE's DRVAL1 and DRVAL2, in metres.
    pub depare_m: (f64, f64),
    /// Write non-default pointer values: edge 1's VRPT pointers get
    /// ORNT 1, USAG 1, MASK 1, and DEPARE's first FSPT pointer gets MASK 1.
    pub marked_pointers: bool,
}

impl Default for CellSpec {
    fn default() -> Self {
        CellSpec {
            name: "DH5TEST1".into(),
            edition: 7,
            update: 0,
            compilation_scale: 22_000,
            comf: 10_000_000,
            somf: 10,
            nall: 1,
            shift_deg: (0.0, 0.0),
            depare_m: (0.0, 5.0),
            marked_pointers: false,
        }
    }
}

// Written geometry, as (lat, lon) in degrees.

/// The M_COVR square and DEPARE outer ring: SW, NW, NE, SE, SW (clockwise).
pub const SQUARE: [(f64, f64); 5] = [
    (40.0, -74.0),
    (40.1, -74.0),
    (40.1, -73.9),
    (40.0, -73.9),
    (40.0, -74.0),
];
/// The DEPARE hole (and LNDARE, reversed): one closed edge, counter-clockwise.
pub const HOLE: [(f64, f64); 5] = [
    (40.04, -73.96),
    (40.04, -73.94),
    (40.06, -73.94),
    (40.06, -73.96),
    (40.04, -73.96),
];
/// The DEPCNT edge as written, begin node to end node. The feature uses it
/// reversed (ORNT 2).
pub const CONTOUR: [(f64, f64); 4] = [
    (40.02, -73.98),
    (40.04, -73.985),
    (40.06, -73.975),
    (40.08, -73.98),
];
/// SOUNDG: (lat, lon, depth in metres).
pub const SOUNDINGS: [(f64, f64, f64); 3] = [
    (40.03, -73.97, 4.2),
    (40.05, -73.92, 7.5),
    (40.08, -73.91, 12.3),
];
pub const BUOY: (f64, f64) = (40.07, -73.95);
/// Object class code not in the catalogue.
pub const UNKNOWN_CLASS: u16 = 9999;
/// Attribute code not in the catalogue.
pub const UNKNOWN_ATTR: u16 = 9998;

const RCNM_DS: u8 = 10;
const RCNM_DP: u8 = 20;
const RCNM_FE: u8 = 100;
const RCNM_VI: u8 = 110;
const RCNM_VC: u8 = 120;
const RCNM_VE: u8 = 130;

const PRIM_POINT: u8 = 1;
const PRIM_LINE: u8 = 2;
const PRIM_AREA: u8 = 3;
const PRIM_NONE: u8 = 255;

fn ddr() -> Vec<DdrSpec> {
    vec![
        DdrSpec::new(
            "0001",
            "ISO/IEC 8211 Record Identifier",
            false,
            &[],
            "(b12)",
        ),
        DdrSpec::new(
            "DSID",
            "Data set identification field",
            false,
            &[
                "RCNM", "RCID", "EXPP", "INTU", "DSNM", "EDTN", "UPDN", "UADT", "ISDT", "STED",
                "PRSP", "PSDN", "PRED", "PROF", "AGEN", "COMT",
            ],
            "(b11,b14,2b11,3A,2A(8),R(4),b11,2A,b11,b12,A)",
        ),
        DdrSpec::new(
            "DSSI",
            "Data set structure information field",
            false,
            &[
                "DSTR", "AALL", "NALL", "NOMR", "NOCR", "NOGR", "NOLR", "NOIN", "NOCN", "NOED",
                "NOFA",
            ],
            "(3b11,8b14)",
        ),
        DdrSpec::new(
            "DSPM",
            "Data set parameter field",
            false,
            &[
                "RCNM", "RCID", "HDAT", "VDAT", "SDAT", "CSCL", "DUNI", "HUNI", "PUNI", "COUN",
                "COMF", "SOMF", "COMT",
            ],
            "(b11,b14,3b11,b14,4b11,2b14,A)",
        ),
        DdrSpec::new(
            "VRID",
            "Vector record identifier field",
            false,
            &["RCNM", "RCID", "RVER", "RUIN"],
            "(b11,b14,b12,b11)",
        ),
        DdrSpec::new(
            "ATTV",
            "Vector record attribute field",
            true,
            &["ATTL", "ATVL"],
            "(b12,A)",
        ),
        DdrSpec::new(
            "VRPT",
            "Vector record pointer field",
            true,
            &["NAME", "ORNT", "USAG", "TOPI", "MASK"],
            "(B(40),4b11)",
        ),
        DdrSpec::new(
            "SG2D",
            "2-D coordinate field",
            true,
            &["YCOO", "XCOO"],
            "(2b24)",
        ),
        DdrSpec::new(
            "SG3D",
            "3-D coordinate (sounding array) field",
            true,
            &["YCOO", "XCOO", "VE3D"],
            "(3b24)",
        ),
        DdrSpec::new(
            "FRID",
            "Feature record identifier field",
            false,
            &["RCNM", "RCID", "PRIM", "GRUP", "OBJL", "RVER", "RUIN"],
            "(b11,b14,2b11,2b12,b11)",
        ),
        DdrSpec::new(
            "FOID",
            "Feature object identifier field",
            false,
            &["AGEN", "FIDN", "FIDS"],
            "(b12,b14,b12)",
        ),
        DdrSpec::new(
            "ATTF",
            "Feature record attribute field",
            true,
            &["ATTL", "ATVL"],
            "(b12,A)",
        ),
        DdrSpec::new(
            "NATF",
            "Feature record national attribute field",
            true,
            &["ATTL", "ATVL"],
            "(b12,A)",
        ),
        DdrSpec::new(
            "FFPT",
            "Feature record to feature object pointer field",
            true,
            &["LNAM", "RIND", "COMT"],
            "(B(64),b11,A)",
        ),
        DdrSpec::new(
            "FSPT",
            "Feature record to spatial record pointer field",
            true,
            &["NAME", "ORNT", "USAG", "MASK"],
            "(B(40),3b11)",
        ),
    ]
}

type Rec = Vec<(String, Vec<u8>)>;

fn field(tag: &str, data: Vec<u8>) -> (String, Vec<u8>) {
    (tag.to_string(), data)
}

fn name(rcnm: u8, rcid: u32) -> Vec<u8> {
    let mut v = b11(rcnm);
    v.extend(b14(rcid));
    v
}

struct Writer<'a> {
    spec: &'a CellSpec,
    records: Vec<Rec>,
}

impl Writer<'_> {
    fn coord(&self, deg: f64) -> Vec<u8> {
        b24((deg * f64::from(self.spec.comf)).round() as i32)
    }

    fn sg2d(&self, pts: &[(f64, f64)]) -> Vec<u8> {
        let mut v = Vec::new();
        for &(lat, lon) in pts {
            v.extend(self.coord(lat + self.spec.shift_deg.0));
            v.extend(self.coord(lon + self.spec.shift_deg.1));
        }
        v
    }

    fn push(&mut self, fields: Vec<(String, Vec<u8>)>) {
        let id = self.records.len() as u16 + 1;
        let mut rec = vec![field("0001", b12(id))];
        rec.extend(fields);
        self.records.push(rec);
    }

    fn vrid(rcnm: u8, rcid: u32) -> (String, Vec<u8>) {
        let mut v = name(rcnm, rcid);
        v.extend(b12(1)); // RVER
        v.extend(b11(1)); // RUIN: insert
        field("VRID", v)
    }

    fn node(&mut self, rcnm: u8, rcid: u32, p: (f64, f64)) {
        let sg = self.sg2d(&[p]);
        self.push(vec![Self::vrid(rcnm, rcid), field("SG2D", sg)]);
    }

    /// An edge: VRPT to its nodes (given end node first, to check that
    /// TOPI and not the order decides), then its interior points.
    fn edge(&mut self, rcid: u32, begin: u32, end: u32, interior: &[(f64, f64)]) {
        let mut vrpt = Vec::new();
        for (node, topi) in [(end, 2u8), (begin, 1u8)] {
            vrpt.extend(name(RCNM_VC, node));
            let (ornt, usag, mask) = if self.spec.marked_pointers && rcid == 1 {
                (1, 1, 1)
            } else {
                (255, 255, 255)
            };
            vrpt.extend([ornt, usag, topi, mask]); // ORNT, USAG, TOPI, MASK
        }
        let mut fields = vec![Self::vrid(RCNM_VE, rcid), field("VRPT", vrpt)];
        if !interior.is_empty() {
            fields.push(field("SG2D", self.sg2d(interior)));
        }
        self.push(fields);
    }

    /// A feature record. `fspt` is (RCNM, RCID, ORNT, USAG) per pointer.
    fn feature(
        &mut self,
        rcid: u32,
        prim: u8,
        objl: u16,
        attrs: &[(u16, &str)],
        natf: &[(u16, &str)],
        fspt: &[(u8, u32, u8, u8)],
    ) {
        let mut frid = name(RCNM_FE, rcid);
        frid.extend(b11(prim));
        frid.extend(b11(if objl == 42 || objl == 71 { 1 } else { 2 })); // GRUP
        frid.extend(b12(objl));
        frid.extend(b12(1)); // RVER
        frid.extend(b11(1)); // RUIN
        let mut foid = b12(550);
        foid.extend(b14(rcid));
        foid.extend(b12(1));
        let mut fields = vec![field("FRID", frid), field("FOID", foid)];
        if !attrs.is_empty() {
            let mut v = Vec::new();
            for &(code, val) in attrs {
                v.extend(b12(code));
                v.extend(ascii_ut(val));
            }
            fields.push(field("ATTF", v));
        }
        if !natf.is_empty() {
            let mut v = Vec::new();
            for &(code, val) in natf {
                v.extend(b12(code));
                if self.spec.nall == 2 {
                    for u in val.encode_utf16().chain([0x1F]) {
                        v.extend(u.to_le_bytes());
                    }
                } else {
                    v.extend(ascii_ut(val));
                }
            }
            fields.push(field("NATF", v));
        }
        if !fspt.is_empty() {
            let mut v = Vec::new();
            for (i, &(rcnm, id, ornt, usag)) in fspt.iter().enumerate() {
                let mask = if self.spec.marked_pointers && rcid == 2 && i == 0 {
                    1
                } else {
                    255
                };
                v.extend(name(rcnm, id));
                v.extend([ornt, usag, mask]);
            }
            fields.push(field("FSPT", v));
        }
        self.push(fields);
    }
}

/// The bytes of the cell. Features (FRID RCID):
/// 1 `M_COVR` (CATCOV 1) over [`SQUARE`];
/// 2 `DEPARE` (DRVAL1, DRVAL2 from `spec.depare_m`; 0 and 5 by default): its hole listed first, then the square;
/// 3 `DEPCNT` (VALDCO 5): the [`CONTOUR`] edge reversed;
/// 4 `SOUNDG`: [`SOUNDINGS`];
/// 5 `LNDARE`: the hole edge reversed, as an exterior;
/// 6 `BOYLAT` (CATLAM 1, COLOUR 3, SCAMIN 22000, NATF NOBJNM "Bouée");
/// 7 `C_AGGR` with no geometry;
/// 8 class [`UNKNOWN_CLASS`] with attribute [`UNKNOWN_ATTR`] = "x", at the buoy.
pub fn cell_bytes(spec: &CellSpec) -> Vec<u8> {
    let mut w = Writer {
        spec,
        records: Vec::new(),
    };

    let mut dsid = name(RCNM_DS, 1);
    dsid.extend(b11(1)); // EXPP: new
    dsid.extend(b11(5)); // INTU
    dsid.extend(ascii_ut(&format!("{}.000", spec.name)));
    dsid.extend(ascii_ut(&spec.edition.to_string()));
    dsid.extend(ascii_ut(&spec.update.to_string()));
    dsid.extend(b"20261220"); // UADT
    dsid.extend(b"20261220"); // ISDT
    dsid.extend(b"03.1"); // STED
    dsid.extend(b11(1)); // PRSP: ENC
    dsid.extend(ascii_ut("")); // PSDN
    dsid.extend(ascii_ut("2.0")); // PRED
    dsid.extend(b11(1)); // PROF
    dsid.extend(b12(550)); // AGEN
    dsid.extend(ascii_ut("Dhruva test cell"));
    let mut dssi = b11(2); // DSTR: chain-node
    dssi.extend(b11(1)); // AALL
    dssi.extend(b11(spec.nall));
    for _ in 0..8 {
        dssi.extend(b14(0));
    }
    w.push(vec![field("DSID", dsid), field("DSSI", dssi)]);

    let mut dspm = name(RCNM_DP, 1);
    dspm.extend([2, 12, 23]); // HDAT WGS 84, VDAT, SDAT
    dspm.extend(b14(spec.compilation_scale));
    dspm.extend([1, 1, 1, 1]); // DUNI, HUNI, PUNI, COUN (lat/lon)
    dspm.extend(b14(spec.comf));
    dspm.extend(b14(spec.somf));
    dspm.extend(ascii_ut(""));
    w.push(vec![field("DSPM", dspm)]);

    // Isolated nodes: 1 the soundings, 2 the buoy.
    let mut sg3d = Vec::new();
    for &(lat, lon, depth) in &SOUNDINGS {
        sg3d.extend(w.coord(lat + spec.shift_deg.0));
        sg3d.extend(w.coord(lon + spec.shift_deg.1));
        sg3d.extend(b24((depth * f64::from(spec.somf)).round() as i32));
    }
    w.push(vec![Writer::vrid(RCNM_VI, 1), field("SG3D", sg3d)]);
    w.node(RCNM_VI, 2, BUOY);

    // Connected nodes: 1-4 the square's corners, 5 the hole's start,
    // 6 and 7 the contour's ends.
    for (i, &p) in SQUARE[..4].iter().enumerate() {
        w.node(RCNM_VC, i as u32 + 1, p);
    }
    w.node(RCNM_VC, 5, HOLE[0]);
    w.node(RCNM_VC, 6, CONTOUR[0]);
    w.node(RCNM_VC, 7, CONTOUR[3]);

    // Edges: 1-4 the square's sides, 5 the hole, 6 the contour.
    for i in 0..4u32 {
        w.edge(i + 1, i + 1, (i + 1) % 4 + 1, &[]);
    }
    w.edge(5, 5, 5, &HOLE[1..4]);
    w.edge(6, 6, 7, &CONTOUR[1..3]);

    let square: Vec<(u8, u32, u8, u8)> = (1..=4).map(|e| (RCNM_VE, e, 1, 1)).collect();
    w.feature(1, PRIM_AREA, 302, &[(18, "1")], &[], &square);
    let mut depare = vec![(RCNM_VE, 5, 1, 2)];
    depare.extend(&square);
    let (drval1, drval2) = (spec.depare_m.0.to_string(), spec.depare_m.1.to_string());
    w.feature(
        2,
        PRIM_AREA,
        42,
        &[(87, drval1.as_str()), (88, drval2.as_str())],
        &[],
        &depare,
    );
    w.feature(
        3,
        PRIM_LINE,
        43,
        &[(174, "5")],
        &[],
        &[(RCNM_VE, 6, 2, 255)],
    );
    w.feature(4, PRIM_POINT, 129, &[], &[], &[(RCNM_VI, 1, 255, 255)]);
    w.feature(5, PRIM_AREA, 71, &[], &[], &[(RCNM_VE, 5, 2, 1)]);
    w.feature(
        6,
        PRIM_POINT,
        17,
        &[(36, "1"), (75, "3"), (133, "22000")],
        &[(301, "Bouée")],
        &[(RCNM_VI, 2, 255, 255)],
    );
    w.feature(7, PRIM_NONE, 400, &[], &[], &[]);
    w.feature(
        8,
        PRIM_POINT,
        UNKNOWN_CLASS,
        &[(UNKNOWN_ATTR, "x")],
        &[],
        &[(RCNM_VI, 2, 255, 255)],
    );

    write_iso8211(&ddr(), &w.records)
}

/// Write the cell to `path`.
pub fn write_cell(path: &Path, spec: CellSpec) {
    std::fs::write(path, cell_bytes(&spec)).unwrap();
}
