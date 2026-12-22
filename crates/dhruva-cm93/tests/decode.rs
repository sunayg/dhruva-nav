// SPDX-License-Identifier: GPL-3.0-or-later

#[path = "support/cm93_writer.rs"]
mod cm93_writer;

use cm93_writer::{CellWriter, encode};
use dhruva_cm93::{Cm93Error, DECODE, ENCODE, MAX_CELL_BYTES, read_cell_file};
use std::io::Write;

#[test]
fn decode_is_inverse_of_encode() {
    for b in 0..=255u8 {
        assert_eq!(DECODE[usize::from(ENCODE[usize::from(b)])], b);
    }
}

#[test]
fn table_matches_opencpn() {
    // Table_0 (cm93.cpp:507-531) XOR 8: entries 0, 1 and 255.
    assert_eq!(ENCODE[0], 0xCD ^ 8);
    assert_eq!(ENCODE[1], 0xEA ^ 8);
    assert_eq!(ENCODE[255], 0xE6 ^ 8);
    assert_eq!(DECODE[usize::from(ENCODE[0])], 0);
    assert_eq!(DECODE[0xCD ^ 8], 0);
}

#[test]
fn read_cell_decodes() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("cell");
    std::fs::write(&p, encode(b"hello")).unwrap();
    assert_eq!(read_cell_file(&p).unwrap(), b"hello");
}

fn xz_of(bytes: &[u8]) -> Vec<u8> {
    let mut w =
        lzma_rust2::XzWriter::new(Vec::new(), lzma_rust2::XzOptions::with_preset(1)).unwrap();
    w.write_all(bytes).unwrap();
    w.finish().unwrap()
}

#[test]
fn read_cell_refuses_oversize() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("big");
    let f = std::fs::File::create(&p).unwrap();
    f.set_len(17 << 20).unwrap();
    assert!(matches!(read_cell_file(&p), Err(Cm93Error::TooBig(_))));

    // An .xz that inflates past the cap: 17 MiB of zeros, packed by the `xz`
    // tool to under 3 KiB (a stored-only xz writer cannot make this file).
    let xz = dir.path().join("big.XZ");
    std::fs::write(&xz, include_bytes!("data/zeros_17mib.xz")).unwrap();
    assert!(std::fs::metadata(&xz).unwrap().len() < 4096);
    assert!(matches!(read_cell_file(&xz), Err(Cm93Error::TooBig(_))));

    // Exactly at the cap is fine.
    let ok = dir.path().join("ok");
    std::fs::File::create(&ok)
        .unwrap()
        .set_len(MAX_CELL_BYTES)
        .unwrap();
    assert_eq!(read_cell_file(&ok).unwrap().len() as u64, MAX_CELL_BYTES);
}

#[test]
fn read_cell_xz() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = CellWriter::new('G', 2_850_000 + 1000);
    w.point2d(10, 20);
    let bytes = w.bytes();
    let plain = dir.path().join("cell");
    let xz = dir.path().join("cell.xz");
    std::fs::write(&plain, &bytes).unwrap();
    std::fs::write(&xz, xz_of(&bytes)).unwrap();
    assert_eq!(
        read_cell_file(&xz).unwrap(),
        read_cell_file(&plain).unwrap()
    );
    assert_eq!(read_cell_file(&xz).unwrap(), w.raw());
}

#[test]
fn read_cell_bad_input_is_an_error_not_a_panic() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("nope");
    assert!(matches!(read_cell_file(&missing), Err(Cm93Error::Io(_))));
    let junk = dir.path().join("junk.xz");
    std::fs::write(&junk, b"not xz at all").unwrap();
    assert!(matches!(read_cell_file(&junk), Err(Cm93Error::Corrupt(_))));
}

#[test]
fn writer_prolog_sums_to_length_and_header_counts_match() {
    let mut w = CellWriter::new('E', 2_850_000 + 1000);
    let e0 = w.edge(&[(0, 0), (100, 0), (100, 100)]);
    let e1 = w.edge(&[(100, 100), (0, 0)]);
    let p = w.point2d(5, 6);
    w.point2d(7, 8);
    let s = w.record3d(&[(1, 2, 3), (4, 5, 6)]);
    let mut area = vec![2, 0];
    area.extend_from_slice(&e0.to_le_bytes());
    area.extend_from_slice(&(e1 | 0x2000).to_le_bytes());
    w.object(42, 4, &area, &[]);
    w.object_n(7, 0x81, &p.to_le_bytes(), 1, &[9, 9, 9]);
    w.object(129, 8, &s.to_le_bytes(), &[]);

    let raw = w.raw();
    let u16at = |o: usize| u16::from_le_bytes([raw[o], raw[o + 1]]);
    let i32at = |o: usize| i32::from_le_bytes(raw[o..o + 4].try_into().unwrap());
    // Prolog: u16 + i32 + i32 == file length.
    assert_eq!(
        i64::from(u16at(0)) + i64::from(i32at(2)) + i64::from(i32at(6)),
        raw.len() as i64
    );
    assert_eq!(u16at(0), 138);
    // Header at 10: counts at the offsets the parser reads.
    let h = 10;
    assert_eq!(u16at(h + 64), 2); // edges
    assert_eq!(i32at(h + 66), 5); // edge points
    assert_eq!(i32at(h + 70), 2); // area refs
    assert_eq!(u16at(h + 78), 1); // 3-D records
    assert_eq!(i32at(h + 80), 2); // 3-D points
    assert_eq!(u16at(h + 88), 2); // 2-D points
    assert_eq!(u16at(h + 94), 3); // features
    assert_eq!(i32at(h + 128 - 8), 3); // attribute bytes (m_78)
    // Stored bytes decode back to the raw cell.
    let mut stored = w.bytes();
    dhruva_cm93::decode_in_place(&mut stored);
    assert_eq!(stored, raw);
}

#[test]
fn write_set_lays_out_folders() {
    let dir = tempfile::tempdir().unwrap();
    let mut f = std::fs::File::create(dir.path().join("x")).unwrap();
    f.write_all(b"x").unwrap();
    cm93_writer::write_set(dir.path(), false, &[("0010/G/0123", vec![1, 2])]);
    assert!(dir.path().join("0010/G/0123").is_file());
}

#[test]
fn read_cell_xz_made_by_the_xz_tool() {
    // 100 KiB of zeros, LZMA-packed (not just stored): the size scan must
    // read real LZMA chunk headers.
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("z.xz");
    std::fs::write(&p, include_bytes!("data/zeros_100kib.xz")).unwrap();
    let got = read_cell_file(&p).unwrap();
    assert_eq!(got.len(), 102_400);
    assert!(got.iter().all(|&b| b == DECODE[0]));
}
