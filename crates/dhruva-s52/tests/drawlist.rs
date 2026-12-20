// SPDX-License-Identifier: GPL-3.0-or-later

use dhruva_s52::drawlist::{DrawItem, DrawList, LineKind};
use std::path::PathBuf;

fn sample() -> DrawList {
    DrawList {
        items: vec![
            DrawItem::Triangles {
                colour: 3,
                alpha: 128,
                vertices: vec![[0.0, 0.0], [1024.0, 0.5], [4095.75, 2048.0]],
            },
            DrawItem::Line {
                colour: 7,
                width_px: 1.5,
                dash: LineKind::Dash,
                points: vec![[0.5, 0.5], [100.25, 200.75], [4096.0, 4096.0]],
            },
            DrawItem::Symbol {
                id: 42,
                at: [2048.0, 1024.5],
                rotation_deg: 90.0,
            },
            DrawItem::Text {
                text: "Île Ø".to_string(),
                at: [512.0, 256.0],
                offset_px: [-4.5, 8.0],
                size_px: 12.0,
                colour: 9,
                hjust: 1,
                vjust: 2,
            },
            DrawItem::ClipOut {
                rings: vec![
                    vec![[0.0, 0.0], [64.0, 0.0], [64.0, 64.0]],
                    vec![[128.0, 128.0], [192.0, 128.0], [192.0, 192.0]],
                ],
            },
            DrawItem::ClipReset,
        ],
    }
}

fn header(count: u32) -> Vec<u8> {
    let mut b = b"DDL1".to_vec();
    b.extend_from_slice(&count.to_le_bytes());
    b
}

#[test]
fn round_trip_every_kind() {
    let list = sample();
    assert_eq!(DrawList::decode(&list.encode()).unwrap(), list);
    let empty = DrawList { items: vec![] };
    assert_eq!(DrawList::decode(&empty.encode()).unwrap(), empty);
}

#[test]
fn clip_reset_is_one_byte() {
    let list = DrawList {
        items: vec![DrawItem::ClipReset],
    };
    let b = list.encode();
    let mut want = header(1);
    want.push(5);
    assert_eq!(b, want);
    assert_eq!(DrawList::decode(&b).unwrap(), list);
}

#[test]
fn decode_rejects_bad_magic() {
    let mut b = sample().encode();
    b[0] = b'X';
    assert!(DrawList::decode(&b).is_err());
    assert!(DrawList::decode(&[]).is_err());
}

#[test]
fn decode_rejects_truncated() {
    let b = sample().encode();
    for n in 0..b.len() {
        assert!(DrawList::decode(&b[..n]).is_err(), "prefix {n} accepted");
    }
}

#[test]
fn decode_rejects_trailing_bytes() {
    let mut b = sample().encode();
    b.push(0);
    assert!(DrawList::decode(&b).is_err());
}

#[test]
fn decode_rejects_unknown_kind_and_line_kind() {
    for kind in [6, 9, 255] {
        let mut b = header(1);
        b.push(kind);
        assert!(DrawList::decode(&b).is_err(), "kind {kind}");
    }
    // ClipReset has no fields: a byte after it is trailing.
    let mut b = header(1);
    b.extend_from_slice(&[5, 0]);
    assert!(DrawList::decode(&b).is_err());
    // Two items claimed, one ClipReset given.
    let mut b = header(2);
    b.push(5);
    assert!(DrawList::decode(&b).is_err());

    let mut b = header(1);
    b.push(1); // Line
    b.extend_from_slice(&0u16.to_le_bytes());
    b.extend_from_slice(&1.0f32.to_le_bytes());
    b.push(7); // bad dash
    b.extend_from_slice(&0u32.to_le_bytes());
    assert!(DrawList::decode(&b).is_err());
}

#[test]
fn decode_rejects_non_utf8_text() {
    let mut b = header(1);
    b.push(3);
    b.extend_from_slice(&2u32.to_le_bytes());
    b.extend_from_slice(&[0xff, 0xfe]);
    b.extend_from_slice(&[0; 4 * 5 + 2 + 2]);
    assert!(DrawList::decode(&b).is_err());
}

#[test]
fn huge_lengths_fail_fast_without_allocating() {
    // Item count.
    assert!(DrawList::decode(&header(u32::MAX)).is_err());
    // Vertex count.
    let mut b = header(1);
    b.push(0);
    b.extend_from_slice(&0u16.to_le_bytes());
    b.push(255);
    b.extend_from_slice(&u32::MAX.to_le_bytes());
    b.extend_from_slice(&[0; 16]);
    assert!(DrawList::decode(&b).is_err());
    // Ring count.
    let mut b = header(1);
    b.push(4);
    b.extend_from_slice(&u32::MAX.to_le_bytes());
    assert!(DrawList::decode(&b).is_err());
    // Ring length inside a ring list.
    let mut b = header(1);
    b.push(4);
    b.extend_from_slice(&1u32.to_le_bytes());
    b.extend_from_slice(&u32::MAX.to_le_bytes());
    assert!(DrawList::decode(&b).is_err());
    // String length.
    let mut b = header(1);
    b.push(3);
    b.extend_from_slice(&u32::MAX.to_le_bytes());
    assert!(DrawList::decode(&b).is_err());
}

#[test]
fn decode_rejects_partial_triangle() {
    let list = DrawList {
        items: vec![DrawItem::Triangles {
            colour: 1,
            alpha: 255,
            vertices: vec![[0.0, 0.0], [1.0, 0.0]],
        }],
    };
    assert!(DrawList::decode(&list.encode()).is_err());
}

#[test]
fn decode_rejects_non_finite_floats() {
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let list = DrawList {
            items: vec![DrawItem::Symbol {
                id: 1,
                at: [bad, 0.0],
                rotation_deg: 0.0,
            }],
        };
        assert!(DrawList::decode(&list.encode()).is_err());
    }
}

#[test]
fn large_claimed_counts_are_bounded() {
    // Claims 1M items with exactly enough bytes (5 each) to pass the length
    // check, but the first "item" is junk: must fail, not reserve gigabytes.
    let n = 1_000_000usize;
    let mut b = header(n as u32);
    b.extend(std::iter::repeat_n(9u8, n * 5));
    assert!(DrawList::decode(&b).is_err());
    // The same size of really valid empty ClipOuts decodes in full.
    let mut b = header(n as u32);
    for _ in 0..n {
        b.push(4);
        b.extend_from_slice(&0u32.to_le_bytes());
    }
    assert_eq!(DrawList::decode(&b).unwrap().items.len(), n);
}

fn pt(p: &[f32; 2]) -> String {
    format!("[{:?},{:?}]", p[0], p[1])
}

fn pts(v: &[[f32; 2]]) -> String {
    format!("[{}]", v.iter().map(pt).collect::<Vec<_>>().join(","))
}

fn jstr(t: &str) -> String {
    let mut o = String::from("\"");
    for c in t.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn json(list: &DrawList) -> String {
    let items: Vec<String> = list
        .items
        .iter()
        .map(|i| match i {
            DrawItem::Triangles {
                colour,
                alpha,
                vertices,
            } => format!(
                "{{\"kind\":\"triangles\",\"colour\":{colour},\"alpha\":{alpha},\"vertices\":{}}}",
                pts(vertices)
            ),
            DrawItem::Line {
                colour,
                width_px,
                dash,
                points,
            } => format!(
                "{{\"kind\":\"line\",\"colour\":{colour},\"width_px\":{width_px:?},\"dash\":\"{}\",\"points\":{}}}",
                match dash {
                    LineKind::Solid => "solid",
                    LineKind::Dash => "dash",
                    LineKind::Dot => "dot",
                },
                pts(points)
            ),
            DrawItem::Symbol {
                id,
                at,
                rotation_deg,
            } => format!(
                "{{\"kind\":\"symbol\",\"id\":{id},\"at\":{},\"rotation_deg\":{rotation_deg:?}}}",
                pt(at)
            ),
            DrawItem::Text {
                text,
                at,
                offset_px,
                size_px,
                colour,
                hjust,
                vjust,
            } => format!(
                "{{\"kind\":\"text\",\"text\":{},\"at\":{},\"offset_px\":{},\"size_px\":{size_px:?},\"colour\":{colour},\"hjust\":{hjust},\"vjust\":{vjust}}}",
                jstr(text),
                pt(at),
                pt(offset_px)
            ),
            DrawItem::ClipOut { rings } => format!(
                "{{\"kind\":\"clip_out\",\"rings\":[{}]}}",
                rings.iter().map(|r| pts(r)).collect::<Vec<_>>().join(",")
            ),
            DrawItem::ClipReset => "{\"kind\":\"clip_reset\"}".to_string(),
        })
        .collect();
    format!("{{\"items\":[{}]}}\n", items.join(","))
}

#[test]
fn writes_dart_fixture() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../app/test/fixtures");
    std::fs::create_dir_all(&dir).unwrap();
    let list = sample();
    for (name, bytes) in [
        ("draw_list_sample.bin", list.encode()),
        ("draw_list_sample.json", json(&list).into_bytes()),
    ] {
        let path = dir.join(name);
        match std::fs::read(&path) {
            Ok(old) => assert!(
                old == bytes,
                "{} differs from the draw list format: delete it and re-run this test",
                path.display()
            ),
            Err(_) => std::fs::write(&path, bytes).unwrap(),
        }
    }
}
