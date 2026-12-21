// SPDX-License-Identifier: GPL-3.0-or-later

//! Test-support S-57 writer. Writes one small base cell with the same DDR
//! layout as NOAA cells: DSID/DSSI, DSPM, connected and isolated nodes,
//! edges and the features listed on [`cell_bytes`]; and update files
//! (`.001`, …) for it with the DDR of a NOAA update file.
#![allow(dead_code)]

#[path = "iso8211_writer.rs"]
mod iso8211_writer;

use dhruva_core::norm_lon;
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
    /// The square side (edge 1-4) whose DEPARE pointer gets USAG 3: a
    /// cell-limit edge.
    pub cell_limit_edge: Option<u32>,
    /// Write the DEPARE without DRVAL1 and DRVAL2, so its lookup outlines
    /// it with `LS(SOLD,2,CHGRD)`.
    pub depare_no_depths: bool,
    /// Add feature 9, a `COALNE` along edges 2 and 3 (the square's north
    /// and east sides, NW to NE to SE).
    pub coastline: bool,
    /// (edge RCID, QUAPOS) written to those edges' ATTV.
    pub edge_quapos: Vec<(u32, u8)>,
    /// Give the `M_COVR` (CATCOV 1) a hole, [`COVER_HOLE`] (node 8,
    /// edge 7).
    pub coverage_hole: bool,
    /// Add feature 10, an `M_COVR` with CATCOV 2 over [`NO_COVERAGE`]
    /// (node 9, edge 8).
    pub no_coverage_area: bool,
    /// Add feature 11, an `M_COVR` with CATCOV 2 over [`BESIDE`], east of
    /// the square (node 10, edge 9).
    pub no_coverage_beside: bool,
    /// Add feature 12, an `M_COVR` with CATCOV 2 filling [`COVER_HOLE`]
    /// exactly (edge 7, shared with the hole). Needs `coverage_hole`.
    pub no_coverage_in_hole: bool,
    /// Add feature 13, an `M_COVR` with CATCOV 2 over [`AROUND`] with the
    /// square as its hole (node 11, edge 10; edges 1-4 shared).
    pub no_coverage_around: bool,
    /// Leave out feature 1, the CATCOV 1 `M_COVR`: the cell has no coverage.
    pub no_coverage: bool,
    /// Feature 1's ring is these (lat, lon) points (closed: last = first)
    /// on their own node 12 and edge 11, in place of the square. The
    /// DEPARE keeps the square.
    pub coverage_override: Option<Vec<(f64, f64)>>,
    /// Add feature 14, a `COALNE` along these (lat, lon) points on their
    /// own node 13, node 14 and edge 12.
    pub wide_line: Option<Vec<(f64, f64)>>,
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
            cell_limit_edge: None,
            depare_no_depths: false,
            coastline: false,
            edge_quapos: Vec::new(),
            coverage_hole: false,
            no_coverage_area: false,
            no_coverage_beside: false,
            no_coverage_in_hole: false,
            no_coverage_around: false,
            no_coverage: false,
            coverage_override: None,
            wide_line: None,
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
/// The hole of the `M_COVR` with `spec.coverage_hole`: one closed edge,
/// counter-clockwise.
pub const COVER_HOLE: [(f64, f64); 5] = [
    (40.01, -73.93),
    (40.01, -73.91),
    (40.03, -73.91),
    (40.03, -73.93),
    (40.01, -73.93),
];
/// The CATCOV 2 area of `spec.no_coverage_area`: one closed edge,
/// clockwise.
pub const NO_COVERAGE: [(f64, f64); 5] = [
    (40.07, -73.935),
    (40.09, -73.935),
    (40.09, -73.915),
    (40.07, -73.915),
    (40.07, -73.935),
];
/// The CATCOV 2 area of `spec.no_coverage_beside`, east of [`SQUARE`]:
/// one closed edge, clockwise.
pub const BESIDE: [(f64, f64); 5] = [
    (40.0, -73.9),
    (40.1, -73.9),
    (40.1, -73.8),
    (40.0, -73.8),
    (40.0, -73.9),
];
/// The outer ring of the CATCOV 2 area of `spec.no_coverage_around`,
/// round [`SQUARE`]: one closed edge, clockwise.
pub const AROUND: [(f64, f64); 5] = [
    (39.9, -74.1),
    (40.2, -74.1),
    (40.2, -73.8),
    (39.9, -73.8),
    (39.9, -74.1),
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
/// Attribute code of QUAPOS (quality of position).
pub const QUAPOS: u16 = 402;

// RCIDs of the base cell's records.

pub const M_COVR_RCID: u32 = 1;
pub const DEPARE_RCID: u32 = 2;
pub const DEPCNT_RCID: u32 = 3;
pub const SOUNDG_RCID: u32 = 4;
pub const LNDARE_RCID: u32 = 5;
pub const BOYLAT_RCID: u32 = 6;
pub const C_AGGR_RCID: u32 = 7;
pub const UNKNOWN_RCID: u32 = 8;
pub const COALNE_RCID: u32 = 9;
pub const NO_COVERAGE_RCID: u32 = 10;
pub const BESIDE_RCID: u32 = 11;
pub const IN_HOLE_RCID: u32 = 12;
pub const AROUND_RCID: u32 = 13;
pub const WIDE_LINE_RCID: u32 = 14;
/// The isolated node of the soundings.
pub const SOUNDINGS_NODE_RCID: u32 = 1;
/// The isolated node of the buoy (BOYLAT and the unknown-class feature).
pub const BUOY_NODE_RCID: u32 = 2;

pub const RCNM_DS: u8 = 10;
pub const RCNM_DP: u8 = 20;
pub const RCNM_FE: u8 = 100;
pub const RCNM_VI: u8 = 110;
pub const RCNM_VC: u8 = 120;
pub const RCNM_VE: u8 = 130;
pub const RCNM_VF: u8 = 140;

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
            v.extend(self.coord(norm_lon(lon + self.spec.shift_deg.1)));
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
        let mut fields = vec![Self::vrid(RCNM_VE, rcid)];
        for &(_, quapos) in self.spec.edge_quapos.iter().filter(|(e, _)| *e == rcid) {
            let mut attv = b12(QUAPOS);
            attv.extend(ascii_ut(&quapos.to_string()));
            fields.push(field("ATTV", attv));
        }
        fields.push(field("VRPT", vrpt));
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
/// 8 class [`UNKNOWN_CLASS`] with attribute [`UNKNOWN_ATTR`] = "x", at the buoy;
/// 9 `COALNE` along edges 2 and 3, only with `spec.coastline`;
/// 10 `M_COVR` (CATCOV 2) over [`NO_COVERAGE`], only with
/// `spec.no_coverage_area`; 11 `M_COVR` (CATCOV 2) over [`BESIDE`], only
/// with `spec.no_coverage_beside`; 12 `M_COVR` (CATCOV 2) over
/// [`COVER_HOLE`], only with `spec.no_coverage_in_hole`; 13 `M_COVR`
/// (CATCOV 2) over [`AROUND`] with the square as its hole, only with
/// `spec.no_coverage_around`; 14 `COALNE` over `spec.wide_line`, only with
/// it. With `spec.coverage_hole` feature 1 has the
/// hole [`COVER_HOLE`].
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
        sg3d.extend(w.coord(norm_lon(lon + spec.shift_deg.1)));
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
    if spec.coverage_hole {
        w.node(RCNM_VC, 8, COVER_HOLE[0]);
    }
    if spec.no_coverage_area {
        w.node(RCNM_VC, 9, NO_COVERAGE[0]);
    }
    if spec.no_coverage_beside {
        w.node(RCNM_VC, 10, BESIDE[0]);
    }
    if spec.no_coverage_around {
        w.node(RCNM_VC, 11, AROUND[0]);
    }
    if let Some(ring) = &spec.coverage_override {
        w.node(RCNM_VC, 12, ring[0]);
    }
    if let Some(line) = &spec.wide_line {
        w.node(RCNM_VC, 13, line[0]);
        w.node(RCNM_VC, 14, line[line.len() - 1]);
    }

    // Edges: 1-4 the square's sides, 5 the hole, 6 the contour.
    for i in 0..4u32 {
        w.edge(i + 1, i + 1, (i + 1) % 4 + 1, &[]);
    }
    w.edge(5, 5, 5, &HOLE[1..4]);
    w.edge(6, 6, 7, &CONTOUR[1..3]);
    if spec.coverage_hole {
        w.edge(7, 8, 8, &COVER_HOLE[1..4]);
    }
    if spec.no_coverage_area {
        w.edge(8, 9, 9, &NO_COVERAGE[1..4]);
    }
    if spec.no_coverage_beside {
        w.edge(9, 10, 10, &BESIDE[1..4]);
    }
    if spec.no_coverage_around {
        w.edge(10, 11, 11, &AROUND[1..4]);
    }
    if let Some(ring) = &spec.coverage_override {
        w.edge(11, 12, 12, &ring[1..ring.len().saturating_sub(1)]);
    }
    if let Some(line) = &spec.wide_line {
        w.edge(12, 13, 14, &line[1..line.len() - 1]);
    }

    let square: Vec<(u8, u32, u8, u8)> = (1..=4).map(|e| (RCNM_VE, e, 1, 1)).collect();
    let mut cover = square.clone();
    if spec.coverage_hole {
        cover.push((RCNM_VE, 7, 1, 2));
    }
    if spec.coverage_override.is_some() {
        cover = vec![(RCNM_VE, 11, 1, 1)];
        if spec.coverage_hole {
            cover.push((RCNM_VE, 7, 1, 2));
        }
    }
    if !spec.no_coverage {
        w.feature(1, PRIM_AREA, 302, &[(18, "1")], &[], &cover);
    }
    let mut depare = vec![(RCNM_VE, 5, 1, 2)];
    depare.extend(square.iter().map(|&(rcnm, e, ornt, usag)| {
        let usag = if spec.cell_limit_edge == Some(e) {
            3
        } else {
            usag
        };
        (rcnm, e, ornt, usag)
    }));
    let (drval1, drval2) = (spec.depare_m.0.to_string(), spec.depare_m.1.to_string());
    let depths = [(87, drval1.as_str()), (88, drval2.as_str())];
    let depths: &[(u16, &str)] = if spec.depare_no_depths { &[] } else { &depths };
    w.feature(2, PRIM_AREA, 42, depths, &[], &depare);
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
    if spec.coastline {
        w.feature(
            COALNE_RCID,
            PRIM_LINE,
            30,
            &[],
            &[],
            &[(RCNM_VE, 2, 1, 255), (RCNM_VE, 3, 1, 255)],
        );
    }
    if spec.wide_line.is_some() {
        w.feature(
            WIDE_LINE_RCID,
            PRIM_LINE,
            30,
            &[],
            &[],
            &[(RCNM_VE, 12, 1, 255)],
        );
    }
    if spec.no_coverage_area {
        w.feature(
            NO_COVERAGE_RCID,
            PRIM_AREA,
            302,
            &[(18, "2")],
            &[],
            &[(RCNM_VE, 8, 1, 1)],
        );
    }
    if spec.no_coverage_beside {
        w.feature(
            BESIDE_RCID,
            PRIM_AREA,
            302,
            &[(18, "2")],
            &[],
            &[(RCNM_VE, 9, 1, 1)],
        );
    }
    if spec.no_coverage_in_hole {
        w.feature(
            IN_HOLE_RCID,
            PRIM_AREA,
            302,
            &[(18, "2")],
            &[],
            &[(RCNM_VE, 7, 1, 1)],
        );
    }
    if spec.no_coverage_around {
        let mut around = vec![(RCNM_VE, 10, 1, 1)];
        around.extend(square.iter().map(|&(rcnm, e, ornt, _)| (rcnm, e, ornt, 2)));
        w.feature(AROUND_RCID, PRIM_AREA, 302, &[(18, "2")], &[], &around);
    }

    write_iso8211(&ddr(), &w.records)
}

/// Write the cell to `path`.
pub fn write_cell(path: &Path, spec: CellSpec) {
    std::fs::write(path, cell_bytes(&spec)).unwrap();
}

// Update files.

/// The DDR of an update file: the base's without DSPM, plus the update
/// control fields VRPC, SGCC, FFPC and FSPC.
fn update_ddr() -> Vec<DdrSpec> {
    let control = |tag: &str, name: &str, labels: &[&str]| {
        DdrSpec::new(tag, name, false, labels, "(b11,2b12)")
    };
    let mut out: Vec<DdrSpec> = ddr().into_iter().filter(|d| d.tag != "DSPM").collect();
    out.extend([
        control(
            "VRPC",
            "Vector record pointer control field",
            &["VPUI", "VPIX", "NVPT"],
        ),
        control(
            "SGCC",
            "Coordinate control field",
            &["CCUI", "CCIX", "CCNC"],
        ),
        control(
            "FFPC",
            "Feature record to feature object pointer control field",
            &["FFUI", "FFIX", "NFPT"],
        ),
        control(
            "FSPC",
            "Feature record to spatial record pointer control field",
            &["FSUI", "FSIX", "NSPT"],
        ),
    ]);
    out
}

/// An update file for the cell named `name`.
#[derive(Clone, Debug)]
pub struct UpdateSpec {
    /// Written to DSNM as `<name>.<update as 3 digits>`.
    pub name: String,
    pub edition: u32,
    pub update: u32,
    pub records: Vec<UpdateRecord>,
}

/// One record of an update file. RVER is the record's new version: the
/// base's records have version 1.
#[derive(Clone, Debug)]
pub enum UpdateRecord {
    /// Insert an isolated node with RCID `rcid` at `at` (lat, lon) and a
    /// point feature with RCID `rcid` on it.
    InsertPoint {
        rcid: u32,
        objl: u16,
        attrs: Vec<(u16, String)>,
        at: (f64, f64),
    },
    DeleteFeature {
        rcid: u32,
        rver: u16,
    },
    /// Modify a feature's attributes (ATTF rows). A value of `"\x7f"`
    /// deletes the attribute.
    ModifyAttrs {
        rcid: u32,
        rver: u16,
        set: Vec<(u16, String)>,
    },
    /// Move a node: replace its first coordinate (SGCC modify, index 1).
    MoveNode {
        rcnm: u8,
        rcid: u32,
        rver: u16,
        to: (f64, f64),
    },
    /// A record's fields as given (the `0001` field is added).
    Raw(Vec<(String, Vec<u8>)>),
}

/// ISDT written to an update file's DSID: `2027MMDD` with MMDD = 0100 +
/// the update number (update 1: `20270101`).
pub fn update_issue_date(update: u32) -> String {
    format!("2027{:04}", 100 + update)
}

/// A VRID or FRID-style key: `NAME` then RVER and RUIN.
pub fn vrid(rcnm: u8, rcid: u32, rver: u16, ruin: u8) -> (String, Vec<u8>) {
    let mut v = name(rcnm, rcid);
    v.extend(b12(rver));
    v.extend(b11(ruin));
    field("VRID", v)
}

/// FRID for an update. PRIM, GRUP and OBJL are only meaningful on insert.
pub fn frid(rcid: u32, prim: u8, objl: u16, rver: u16, ruin: u8) -> (String, Vec<u8>) {
    let mut v = name(RCNM_FE, rcid);
    v.extend(b11(prim));
    v.extend(b11(2)); // GRUP
    v.extend(b12(objl));
    v.extend(b12(rver));
    v.extend(b11(ruin));
    field("FRID", v)
}

/// A control field (VRPC, SGCC, FFPC, FSPC): instruction, 1-based index,
/// count.
pub fn control(tag: &str, ui: u8, ix: u16, n: u16) -> (String, Vec<u8>) {
    let mut v = b11(ui);
    v.extend(b12(ix));
    v.extend(b12(n));
    field(tag, v)
}

/// ATTF (or NATF, or ATTV) rows.
pub fn attf(tag: &str, rows: &[(u16, &str)]) -> (String, Vec<u8>) {
    let mut v = Vec::new();
    for &(code, val) in rows {
        v.extend(b12(code));
        v.extend(ascii_ut(val));
    }
    field(tag, v)
}

/// FSPT rows: (RCNM, RCID, ORNT, USAG, MASK).
pub fn fspt(rows: &[(u8, u32, u8, u8, u8)]) -> (String, Vec<u8>) {
    let mut v = Vec::new();
    for &(rcnm, id, ornt, usag, mask) in rows {
        v.extend(name(rcnm, id));
        v.extend([ornt, usag, mask]);
    }
    field("FSPT", v)
}

/// SG2D rows in degrees (lat, lon), at the base cell's default COMF.
pub fn sg2d(pts: &[(f64, f64)]) -> (String, Vec<u8>) {
    let comf = f64::from(CellSpec::default().comf);
    let mut v = Vec::new();
    for &(lat, lon) in pts {
        v.extend(b24((lat * comf).round() as i32));
        v.extend(b24((lon * comf).round() as i32));
    }
    field("SG2D", v)
}

pub fn update_bytes(spec: &UpdateSpec) -> Vec<u8> {
    let mut records: Vec<Rec> = Vec::new();
    let mut push = |fields: Vec<(String, Vec<u8>)>| {
        let id = records.len() as u16 + 1;
        let mut rec = vec![field("0001", b12(id))];
        rec.extend(fields);
        records.push(rec);
    };

    let mut dsid = name(RCNM_DS, 1);
    dsid.extend(b11(2)); // EXPP: revision
    dsid.extend(b11(5)); // INTU
    dsid.extend(ascii_ut(&format!("{}.{:03}", spec.name, spec.update)));
    dsid.extend(ascii_ut(&spec.edition.to_string()));
    dsid.extend(ascii_ut(&spec.update.to_string()));
    dsid.extend(b"20261220"); // UADT
    dsid.extend(update_issue_date(spec.update).bytes()); // ISDT
    dsid.extend(b"03.1"); // STED
    dsid.extend(b11(1)); // PRSP: ENC
    dsid.extend(ascii_ut("")); // PSDN
    dsid.extend(ascii_ut("2.0")); // PRED
    dsid.extend(b11(1)); // PROF
    dsid.extend(b12(550)); // AGEN
    dsid.extend(ascii_ut("Dhruva test update"));
    // DSSI is filled in below, once the records are counted.
    push(vec![field("DSID", dsid)]);

    for r in &spec.records {
        match r {
            UpdateRecord::InsertPoint {
                rcid,
                objl,
                attrs,
                at,
            } => {
                push(vec![vrid(RCNM_VI, *rcid, 1, 1), sg2d(&[*at])]);
                let rows: Vec<(u16, &str)> = attrs.iter().map(|(c, v)| (*c, v.as_str())).collect();
                let mut fields = vec![frid(*rcid, PRIM_POINT, *objl, 1, 1)];
                if !rows.is_empty() {
                    fields.push(attf("ATTF", &rows));
                }
                fields.push(fspt(&[(RCNM_VI, *rcid, 255, 255, 255)]));
                push(fields);
            }
            UpdateRecord::DeleteFeature { rcid, rver } => {
                push(vec![frid(*rcid, 0, 0, *rver, 2)]);
            }
            UpdateRecord::ModifyAttrs { rcid, rver, set } => {
                let rows: Vec<(u16, &str)> = set.iter().map(|(c, v)| (*c, v.as_str())).collect();
                push(vec![frid(*rcid, 0, 0, *rver, 3), attf("ATTF", &rows)]);
            }
            UpdateRecord::MoveNode {
                rcnm,
                rcid,
                rver,
                to,
            } => {
                push(vec![
                    vrid(*rcnm, *rcid, *rver, 3),
                    control("SGCC", 3, 1, 1),
                    sg2d(&[*to]),
                ]);
            }
            UpdateRecord::Raw(fields) => push(fields.clone()),
        }
    }
    let dssi = update_dssi(&records[1..]);
    records[0].push(field("DSSI", dssi));
    write_iso8211(&update_ddr(), &records)
}

/// The DSSI of an update file with `records`, its record counts true: all
/// feature records under NOGR, vector records by RCNM.
fn update_dssi(records: &[Rec]) -> Vec<u8> {
    let has = |rec: &Rec, tag: &str| rec.iter().find(|(t, _)| t == tag).map(|(_, d)| d.clone());
    let features = records.iter().filter(|r| has(r, "FRID").is_some()).count();
    let vectors = |rcnm: u8| {
        records
            .iter()
            .filter_map(|r| has(r, "VRID"))
            .filter(|d| d.first() == Some(&rcnm))
            .count()
    };
    let mut dssi = b11(2); // DSTR
    dssi.extend(b11(1)); // AALL
    dssi.extend(b11(1)); // NALL
    let n = |c: usize| b14(c as u32);
    dssi.extend(n(0)); // NOMR
    dssi.extend(n(0)); // NOCR
    dssi.extend(n(features)); // NOGR
    dssi.extend(n(0)); // NOLR
    dssi.extend(n(vectors(RCNM_VI))); // NOIN
    dssi.extend(n(vectors(RCNM_VC))); // NOCN
    dssi.extend(n(vectors(RCNM_VE))); // NOED
    dssi.extend(n(vectors(RCNM_VF))); // NOFA
    dssi
}

/// Write the update file to `path`.
pub fn write_update(path: &Path, spec: &UpdateSpec) {
    std::fs::write(path, update_bytes(spec)).unwrap();
}
