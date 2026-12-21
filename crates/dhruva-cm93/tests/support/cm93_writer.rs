// SPDX-License-Identifier: GPL-3.0-or-later

//! Test-side CM93 v2 cell writer. It is the exact mirror of OpenCPN's
//! `Ingest_CM93_Cell` (`cm93.cpp:1653-1727`): the parser in `dhruva-cm93`
//! must read what this writes. Integer fields are little-endian, as on the
//! machines OpenCPN reads CM93 on; every byte is then run through the byte
//! table.
//!
//! Included by tests with `#[path = "support/cm93_writer.rs"] mod cm93_writer;`

#![allow(dead_code)]

use std::path::Path;

const CM93_RADIUS_M: f64 = 6_378_388.0; // cm93.h:104
/// Prolog (10 bytes) plus header (128 bytes).
const PROLOG_AND_HEADER: u16 = 138;

/// Bytes as stored in a cell file.
pub fn encode(bytes: &[u8]) -> Vec<u8> {
    let mut v = bytes.to_vec();
    dhruva_cm93::encode_in_place(&mut v);
    v
}

/// Cell size in 20-minute units for a level letter (the `dval` column).
fn dval(level: char) -> u32 {
    match level {
        'Z' => 120,
        'A' => 60,
        'B' => 30,
        'C' => 12,
        'D' => 3,
        _ => 1,
    }
}

fn mercator_y(lat_deg: f64) -> f64 {
    CM93_RADIUS_M
        * (std::f64::consts::FRAC_PI_4 + lat_deg.to_radians() / 2.0)
            .tan()
            .ln()
}

#[derive(Default)]
pub struct CellWriter {
    lon_min: f64,
    lat_min: f64,
    lon_max: f64,
    lat_max: f64,
    edges: Vec<Vec<(u16, u16)>>,
    records3d: Vec<Vec<(u16, u16, u16)>>,
    points2d: Vec<(u16, u16)>,
    /// Feature table bytes, already laid out.
    features: Vec<u8>,
    n_features: u16,
    /// Header totals: geometry references, related pointers, attribute bytes.
    n_geom_refs: i32,
    n_related: i32,
    attr_bytes: i32,
}

impl CellWriter {
    /// A cell of `level` ('Z', 'A'..'G') at CM93 cell index `cell_index`
    /// (`Get_CM93_CellIndex`, `cm93.cpp:1043-1087`).
    pub fn new(level: char, cell_index: i32) -> Self {
        // Get_CM93_Cell_Origin, cm93.cpp:1101-1111.
        let lon_min = f64::from(cell_index % 10000) / 3.0;
        let lat_min = f64::from(cell_index / 10000 - 270) / 3.0;
        let size = f64::from(dval(level)) / 3.0;
        CellWriter {
            lon_min,
            lat_min,
            lon_max: lon_min + size,
            lat_max: lat_min + size,
            ..Default::default()
        }
    }

    /// An edge (vector record). Returns its index for area/line objects.
    pub fn edge(&mut self, points: &[(u16, u16)]) -> u16 {
        self.edges.push(points.to_vec());
        (self.edges.len() - 1) as u16
    }

    /// A 2-D point record. Returns its index for point objects (geom 1).
    pub fn point2d(&mut self, x: u16, y: u16) -> u16 {
        self.points2d.push((x, y));
        (self.points2d.len() - 1) as u16
    }

    /// A 3-D point record (soundings). Returns its index for geom 8.
    pub fn record3d(&mut self, points: &[(u16, u16, u16)]) -> u16 {
        self.records3d.push(points.to_vec());
        (self.records3d.len() - 1) as u16
    }

    /// A feature, as `read_feature_record_table` reads it (cm93.cpp:1442-1651).
    ///
    /// `payload` is everything after the 4-byte head: for area and line
    /// (`geom_byte & 0xf` = 4, 2) a u16 count then that many u16 edge refs
    /// (low 13 bits the edge, top 3 the usage); for point (1) and 3-D point
    /// (8) one u16 index; then, if `0x10`, a u8 count and that many u16 object
    /// indices; then, if `0x20`, a u16. `attrs` is the attribute block, used
    /// only with `0x80`; the attribute count byte is written as 0 (use
    /// `object_n` to set it).
    pub fn object(&mut self, class_no: u8, geom_byte: u8, payload: &[u8], attrs: &[u8]) {
        self.object_n(class_no, geom_byte, payload, 0, attrs);
    }

    /// Like `object`, with the attribute count byte given.
    pub fn object_n(
        &mut self,
        class_no: u8,
        geom_byte: u8,
        payload: &[u8],
        n_attrs: u8,
        attrs: &[u8],
    ) {
        let has_attrs = geom_byte & 0x80 != 0;
        // The count includes its own 4 head bytes, and, with attributes,
        // the count byte (the parser subtracts 5 in all: cm93.cpp:1625).
        let total = 4 + payload.len() + if has_attrs { 1 + attrs.len() } else { 0 };
        let rd = |at: usize| -> Option<u16> {
            Some(u16::from_le_bytes([
                *payload.get(at)?,
                *payload.get(at + 1)?,
            ]))
        };
        // Totals the header needs.
        let mut at = 0;
        match geom_byte & 0x0f {
            4 | 2 => {
                let n = rd(0).unwrap_or(0);
                self.n_geom_refs += i32::from(n);
                at = 2 + 2 * usize::from(n);
            }
            1 | 8 => at = 2,
            _ => {}
        }
        if geom_byte & 0x10 != 0 {
            self.n_related += i32::from(payload.get(at).copied().unwrap_or(0));
        }
        if has_attrs {
            self.attr_bytes += attrs.len() as i32;
        }
        self.features.push(class_no);
        self.features.push(geom_byte);
        self.features
            .extend_from_slice(&(total as u16).to_le_bytes());
        self.features.extend_from_slice(payload);
        if has_attrs {
            self.features.push(n_attrs);
            self.features.extend_from_slice(attrs);
        }
        self.n_features += 1;
    }

    /// The decoded cell file: prolog, header, tables
    /// (`Ingest_CM93_Cell`, cm93.cpp:1653-1727).
    pub fn raw(&self) -> Vec<u8> {
        // Edge table, read by read_vector_record_table (cm93.cpp:1336-1383):
        // u16 count, then count (x, y) u16 pairs, per edge.
        let mut edge_t = Vec::new();
        let mut n_edge_points = 0i32;
        for e in &self.edges {
            edge_t.extend_from_slice(&(e.len() as u16).to_le_bytes());
            for &(x, y) in e {
                edge_t.extend_from_slice(&x.to_le_bytes());
                edge_t.extend_from_slice(&y.to_le_bytes());
            }
            n_edge_points += e.len() as i32;
        }
        // 3-D point table, read_3dpoint_table (cm93.cpp:1385-1415):
        // u16 count, then count (x, y, z) u16 triples, per record.
        let mut p3_t = Vec::new();
        let mut n_p3 = 0i32;
        for r in &self.records3d {
            p3_t.extend_from_slice(&(r.len() as u16).to_le_bytes());
            for &(x, y, z) in r {
                p3_t.extend_from_slice(&x.to_le_bytes());
                p3_t.extend_from_slice(&y.to_le_bytes());
                p3_t.extend_from_slice(&z.to_le_bytes());
            }
            n_p3 += r.len() as i32;
        }
        // 2-D point table, read_2dpoint_table (cm93.cpp:1417-1430):
        // (x, y) u16 pairs, no count (the header has it).
        let mut p2_t = Vec::new();
        for &(x, y) in &self.points2d {
            p2_t.extend_from_slice(&x.to_le_bytes());
            p2_t.extend_from_slice(&y.to_le_bytes());
        }
        // Feature table: self.features (read_feature_record_table, 1432-1651).

        let table1_len = (edge_t.len() + p3_t.len() + p2_t.len()) as i32;
        let table2_len = self.features.len() as i32;

        // Prolog, cm93.cpp:1681-1692: u16 + i32 + i32 sum to the file length.
        let mut out = Vec::new();
        out.extend_from_slice(&PROLOG_AND_HEADER.to_le_bytes());
        out.extend_from_slice(&table1_len.to_le_bytes());
        out.extend_from_slice(&table2_len.to_le_bytes());

        // Header, read_header_and_populate_cib (cm93.cpp:1235-1334), 128 bytes.
        let f64s = [
            self.lon_min,
            self.lat_min,
            self.lon_max,
            self.lat_max,
            CM93_RADIUS_M * self.lon_min.to_radians(), // easting_min
            mercator_y(self.lat_min),                  // northing_min
            CM93_RADIUS_M * self.lon_max.to_radians(), // easting_max
            mercator_y(self.lat_max),                  // northing_max
        ];
        for v in f64s {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&(self.edges.len() as u16).to_le_bytes()); // usn_vector_records
        out.extend_from_slice(&n_edge_points.to_le_bytes()); // n_vector_record_points
        out.extend_from_slice(&self.n_geom_refs.to_le_bytes()); // m_46
        out.extend_from_slice(&0i32.to_le_bytes()); // m_4a (m_46 + m_4a descriptors)
        out.extend_from_slice(&(self.records3d.len() as u16).to_le_bytes()); // usn_point3d_records
        out.extend_from_slice(&n_p3.to_le_bytes()); // m_50: 3-D points
        out.extend_from_slice(&0i32.to_le_bytes()); // m_54
        out.extend_from_slice(&(self.points2d.len() as u16).to_le_bytes()); // usn_point2d_records
        out.extend_from_slice(&0u16.to_le_bytes()); // m_5a
        out.extend_from_slice(&0u16.to_le_bytes()); // m_5c
        out.extend_from_slice(&self.n_features.to_le_bytes()); // usn_feature_records
        out.extend_from_slice(&0i32.to_le_bytes()); // m_60
        out.extend_from_slice(&0i32.to_le_bytes()); // m_64
        out.extend_from_slice(&0u16.to_le_bytes()); // m_68
        out.extend_from_slice(&0u16.to_le_bytes()); // m_6a
        out.extend_from_slice(&0u16.to_le_bytes()); // m_6c
        out.extend_from_slice(&self.n_related.to_le_bytes()); // m_nrelated_object_pointers
        out.extend_from_slice(&0i32.to_le_bytes()); // m_72
        out.extend_from_slice(&0u16.to_le_bytes()); // m_76
        out.extend_from_slice(&self.attr_bytes.to_le_bytes()); // m_78: attribute bytes
        out.extend_from_slice(&0i32.to_le_bytes()); // m_7c
        debug_assert_eq!(out.len(), PROLOG_AND_HEADER as usize);

        out.extend_from_slice(&edge_t);
        out.extend_from_slice(&p3_t);
        out.extend_from_slice(&p2_t);
        out.extend_from_slice(&self.features);
        out
    }

    /// The cell as stored in a file.
    pub fn bytes(&self) -> Vec<u8> {
        encode(&self.raw())
    }
}

/// Lay out `root/<block>/<L>/<name>` for each `(path, bytes)` (`path` is
/// `"<block>/<L>/<name>"`), and copy the made-up dictionary files from
/// `tests/data/dict/` into `root` when `dict`.
pub fn write_set(root: &Path, dict: bool, cells: &[(&str, Vec<u8>)]) {
    std::fs::create_dir_all(root).unwrap();
    for (rel, bytes) in cells {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }
    if dict {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/dict");
        for e in std::fs::read_dir(src).unwrap() {
            let e = e.unwrap();
            std::fs::copy(e.path(), root.join(e.file_name())).unwrap();
        }
    }
}
