// SPDX-License-Identifier: GPL-3.0-or-later

//! Parsing a decoded cell: every table, and every count and index checked.

#[path = "support/cm93_writer.rs"]
mod cm93_writer;

use cm93_writer::CellWriter;
use dhruva_cm93::{Cm93Error, RawObject, parse};

fn le(v: &[u16]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

fn corrupt<T: std::fmt::Debug>(r: Result<T, Cm93Error>) {
    assert!(matches!(r, Err(Cm93Error::Corrupt(_))), "{r:?}");
}

/// Edges, a 2-D point, a 3-D record, and a point, a line and an area.
fn sample() -> CellWriter {
    let mut w = CellWriter::new('E', 2_850_300); // lat 5, lon 100
    let e0 = w.edge(&[(1, 2), (3, 4)]);
    let e1 = w.edge(&[(5, 6), (7, 8), (9, 10)]);
    let p = w.point2d(11, 12);
    w.record3d(&[(1, 2, 3), (4, 5, 6), (7, 8, 9)]);
    w.object(10, 1, &le(&[p]), &[]);
    w.object(20, 2, &le(&[1, e0]), &[]);
    w.object_n(30, 0x84, &le(&[2, e0 | (1 << 13), e1]), 2, &[9, 8, 7]);
    w
}

#[test]
fn prolog_length_must_match() {
    let raw = sample().raw();
    assert!(parse(&raw).is_ok());
    let mut longer = raw.clone();
    longer.push(0);
    corrupt(parse(&longer));
    let mut shorter = raw.clone();
    shorter.pop();
    corrupt(parse(&shorter));
    let mut off = raw.clone();
    off[2] = off[2].wrapping_add(1); // table 1 length one more
    corrupt(parse(&off));
    corrupt(parse(&[]));
    corrupt(parse(&raw[..5]));
}

#[test]
fn reads_every_table() {
    let c = parse(&sample().raw()).unwrap();
    assert_eq!(c.header.lat_min, 5.0);
    assert_eq!(c.header.lon_min, 100.0);
    assert!((c.header.lon_max - (100.0 + 1.0 / 3.0)).abs() < 1e-12);
    assert!((c.header.lat_max - (5.0 + 1.0 / 3.0)).abs() < 1e-12);
    assert!(c.header.easting_min < c.header.easting_max);
    assert!(c.header.northing_min < c.header.northing_max);
    assert_eq!(c.header.n_edges, 2);
    assert_eq!(c.header.n_edge_points, 5);
    assert_eq!(c.header.n_records3d, 1);
    assert_eq!(c.header.n_points3d, 3);
    assert_eq!(c.header.n_points2d, 1);
    assert_eq!(c.header.n_features, 3);
    assert_eq!(
        c.edges,
        vec![vec![(1, 2), (3, 4)], vec![(5, 6), (7, 8), (9, 10)]]
    );
    assert_eq!(c.points2d, vec![(11, 12)]);
    assert_eq!(c.points3d, vec![vec![(1, 2, 3), (4, 5, 6), (7, 8, 9)]]);
    assert_eq!(
        c.objects,
        vec![
            RawObject {
                class: 10,
                geom: 1,
                edges: vec![],
                point: Some(0),
                record3d: None,
                n_attrs: 0,
                attrs: vec![],
                raw_box: Some((11, 12, 11, 12)),
            },
            RawObject {
                class: 20,
                geom: 2,
                edges: vec![0],
                point: None,
                record3d: None,
                n_attrs: 0,
                attrs: vec![],
                raw_box: Some((1, 2, 3, 4)),
            },
            RawObject {
                class: 30,
                geom: 0x84,
                edges: vec![1 << 13, 1],
                point: None,
                record3d: None,
                n_attrs: 2,
                attrs: vec![9, 8, 7],
                raw_box: Some((1, 2, 9, 10)),
            },
        ]
    );
}

#[test]
fn two_3d_records_read_end_to_end() {
    let mut w = CellWriter::new('E', 2_850_300);
    w.record3d(&[(1, 1, 1), (2, 2, 2)]);
    w.record3d(&[(3, 3, 3), (4, 4, 4), (5, 5, 5)]);
    let p = w.point2d(7, 8);
    w.object(10, 8, &le(&[1]), &[]);
    w.object(11, 1, &le(&[p]), &[]);
    let c = parse(&w.raw()).unwrap();
    assert_eq!(
        c.points3d,
        vec![
            vec![(1, 1, 1), (2, 2, 2)],
            vec![(3, 3, 3), (4, 4, 4), (5, 5, 5)]
        ]
    );
    assert_eq!(c.points2d, vec![(7, 8)]);
    assert_eq!(c.objects[0].record3d, Some(1));
    assert_eq!(c.objects[0].raw_box, Some((3, 3, 5, 5)));
    assert_eq!(c.objects[1].point, Some(0));
}

#[test]
fn edge_index_equal_to_table_size_is_corrupt() {
    for bad in [2u16, 3, 0x1fff] {
        let mut w = CellWriter::new('E', 2_850_300);
        w.edge(&[(1, 1)]);
        w.edge(&[(2, 2)]);
        w.object(30, 4, &le(&[1, bad]), &[]);
        corrupt(parse(&w.raw()));
    }
    // The last valid index, with usage bits set, is fine.
    let mut w = CellWriter::new('E', 2_850_300);
    w.edge(&[(1, 1)]);
    w.edge(&[(2, 2)]);
    w.object(30, 4, &le(&[1, 1 | (7 << 13)]), &[]);
    assert!(parse(&w.raw()).is_ok());
}

#[test]
fn point_index_out_of_range_is_corrupt() {
    let mut w = CellWriter::new('E', 2_850_300);
    w.point2d(1, 1);
    w.object(10, 1, &le(&[1]), &[]); // table has 1 point: index 1 is out
    corrupt(parse(&w.raw()));
    let mut w = CellWriter::new('E', 2_850_300);
    w.record3d(&[(1, 1, 1)]);
    w.object(10, 8, &le(&[1]), &[]);
    corrupt(parse(&w.raw()));
    let mut w = CellWriter::new('E', 2_850_300);
    w.object(10, 1, &le(&[0]), &[]); // no 2-D points at all
    corrupt(parse(&w.raw()));
}

#[test]
fn related_index_equal_to_table_size_is_corrupt() {
    // geom 0x11: a point, then u8 count and u16 object indices.
    for (idx, ok) in [(1u16, true), (2, false)] {
        let mut w = CellWriter::new('E', 2_850_300);
        let p = w.point2d(1, 1);
        let mut payload = le(&[p]);
        payload.push(1);
        payload.extend(le(&[idx]));
        w.object(10, 0x11, &payload, &[]);
        w.object(11, 1, &le(&[p]), &[]);
        assert_eq!(parse(&w.raw()).is_ok(), ok, "index {idx}");
    }
}

#[test]
fn extra_u16_is_read_and_skipped() {
    let mut w = CellWriter::new('E', 2_850_300);
    let p = w.point2d(1, 1);
    let mut payload = le(&[p]);
    payload.extend(le(&[77])); // 0x20
    w.object(10, 0x21, &payload, &[]);
    w.object(11, 0x01, &le(&[p]), &[]);
    let c = parse(&w.raw()).unwrap();
    assert_eq!(c.objects.len(), 2);
    assert_eq!(c.objects[1].point, Some(0));
}

#[test]
fn geometry_kind_is_low_nibble() {
    let mut w = CellWriter::new('E', 2_850_300);
    let e = w.edge(&[(1, 1), (2, 2)]);
    w.object_n(30, 0x84, &le(&[1, e]), 1, &[5, 6]);
    let c = parse(&w.raw()).unwrap();
    let o = &c.objects[0];
    assert_eq!(o.geom & 0x0f, 4);
    assert_eq!(o.edges, vec![e]);
    assert_eq!((o.n_attrs, o.attrs.clone()), (1, vec![5, 6]));
    assert_eq!(o.class, 30);
}

/// Offset in `raw` of the first feature record.
fn features_at(raw: &[u8]) -> usize {
    let t1 = i32::from_le_bytes(raw[2..6].try_into().unwrap()) as usize;
    138 + t1
}

#[test]
fn attribute_length_cannot_wrap() {
    let mut w = CellWriter::new('E', 2_850_300);
    let e = w.edge(&[(1, 1)]);
    w.object_n(30, 0x84, &le(&[1, e]), 1, &[1, 2, 3]);
    let raw = w.raw();
    assert!(parse(&raw).is_ok());
    let at = features_at(&raw);
    // Count 2 + 2 (area refs) + 5 = 9 is the least: 8 and 0 must not wrap.
    for count in [0u16, 3, 8] {
        let mut bad = raw.clone();
        bad[at + 2..at + 4].copy_from_slice(&count.to_le_bytes());
        corrupt(parse(&bad));
    }
    // Exactly 9 means no attribute bytes.
    let mut zero = raw.clone();
    zero[at + 2..at + 4].copy_from_slice(&9u16.to_le_bytes());
    // The three attribute bytes are then left over, which is fine.
    // (The prolog still sums, since nothing was added or removed.)
    let c = parse(&zero).unwrap();
    assert!(c.objects[0].attrs.is_empty());
}

#[test]
fn attribute_bytes_past_the_end_are_corrupt() {
    let mut w = CellWriter::new('E', 2_850_300);
    let e = w.edge(&[(1, 1)]);
    w.object_n(30, 0x84, &le(&[1, e]), 1, &[1, 2, 3]);
    let raw = w.raw();
    let at = features_at(&raw);
    let mut bad = raw.clone();
    bad[at + 2..at + 4].copy_from_slice(&200u16.to_le_bytes());
    corrupt(parse(&bad));
}

/// Cut `raw` to `len` bytes and fix the prolog so it still adds up.
fn cut(raw: &[u8], len: usize) -> Vec<u8> {
    let mut v = raw[..len].to_vec();
    if len >= 10 {
        let w0 = 138.min(len) as u16;
        let t1 = (len - w0 as usize) as i32;
        v[0..2].copy_from_slice(&w0.to_le_bytes());
        v[2..6].copy_from_slice(&t1.to_le_bytes());
        v[6..10].copy_from_slice(&0i32.to_le_bytes());
    }
    v
}

#[test]
fn cut_at_every_table_boundary_is_corrupt() {
    let raw = sample().raw();
    let t1 = i32::from_le_bytes(raw[2..6].try_into().unwrap()) as usize;
    // Table starts: edges 138, 3-D, 2-D, features.
    let edges = 138;
    let p3 = edges + 2 + 8 + 2 + 12;
    let p2 = p3 + 2 + 18;
    let feats = 138 + t1;
    for at in [edges, p3, p2, feats] {
        corrupt(parse(&cut(&raw, at)));
    }
    // Every byte of the header, and of everything after it.
    for len in 0..raw.len() {
        let r = parse(&cut(&raw, len));
        assert!(r.is_err(), "cut at {len} parsed");
    }
    assert!(parse(&cut(&raw, raw.len())).is_ok());
}

fn xorshift(s: &mut u64) -> u64 {
    *s ^= *s << 13;
    *s ^= *s >> 7;
    *s ^= *s << 17;
    *s
}

#[test]
fn random_bytes_never_panic() {
    for seed in 1..=1000u64 {
        let mut s = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        let buf: Vec<u8> = (0..4096).map(|_| xorshift(&mut s) as u8).collect();
        let r = std::panic::catch_unwind(|| parse(&buf));
        assert!(r.is_ok(), "panic at seed {seed}");
        assert!(r.unwrap().is_err(), "seed {seed} parsed");
    }
}

#[test]
fn random_bytes_with_a_valid_prolog_never_panic() {
    for seed in 1..=1000u64 {
        let mut s = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        let mut buf: Vec<u8> = (0..4096).map(|_| xorshift(&mut s) as u8).collect();
        buf[0..2].copy_from_slice(&138u16.to_le_bytes());
        buf[2..6].copy_from_slice(&(4096i32 - 138).to_le_bytes());
        buf[6..10].copy_from_slice(&0i32.to_le_bytes());
        let r = std::panic::catch_unwind(|| parse(&buf));
        assert!(r.is_ok(), "panic at seed {seed}");
    }
}

#[test]
fn flipped_bytes_in_a_good_cell_never_panic() {
    let raw = sample().raw();
    let mut s = 12345u64;
    for _ in 0..3000 {
        let mut b = raw.clone();
        for _ in 0..=(xorshift(&mut s) % 3) {
            let i = 10 + (xorshift(&mut s) as usize) % (b.len() - 10);
            b[i] = xorshift(&mut s) as u8;
        }
        let r = std::panic::catch_unwind(|| parse(&b));
        assert!(r.is_ok());
    }
}

#[test]
fn many_refs_to_one_big_edge_stay_fast() {
    // 1 edge of 4000 points, 3000 area objects of 1000 refs each: 3 M refs,
    // 12 G point visits if each ref walked the points.
    let mut w = CellWriter::new('E', 2_850_300);
    let pts: Vec<(u16, u16)> = (0..4000).map(|i| (i, i)).collect();
    w.edge(&pts);
    let refs = vec![0u16; 1000];
    let mut payload = le(&[1000]);
    payload.extend(le(&refs));
    for _ in 0..3000 {
        w.object(30, 4, &payload, &[]);
    }
    let t = std::time::Instant::now();
    let c = parse(&w.raw()).unwrap();
    assert_eq!(c.objects.len(), 3000);
    assert!(t.elapsed().as_secs() < 5);
}
