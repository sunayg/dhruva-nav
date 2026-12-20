// SPDX-License-Identifier: GPL-3.0-or-later

#[path = "support/iso8211_writer.rs"]
mod iso8211_writer;

use dhruva_s57::{Iso8211, S57Error, SubfieldFormat, Value};
use iso8211_writer::{DdrSpec, UT, ascii_ut, b11, b22, b24, write_iso8211};

fn ddr() -> Vec<DdrSpec> {
    vec![
        DdrSpec::new("0001", "Record identifier", false, &[], "(I(5))"),
        DdrSpec::new(
            "FRID",
            "Feature record identifier",
            false,
            &["RCNM", "RCID", "NAME", "SCALE", "DEPTH", "FLAGS"],
            "(b11,b22,A(3),I(4),R,B(12))",
        ),
        DdrSpec::new("SG2D", "2D coordinate", true, &["YCOO", "XCOO"], "(2b24)"),
        DdrSpec::new("ATTF", "Attributes", true, &["ATTL", "ATVL"], "(b22,A)"),
    ]
}

fn frid(id: i16, name: &str) -> Vec<u8> {
    let mut d = b11(100);
    d.extend(b22(id));
    d.extend(name.as_bytes());
    d.extend(b"0042");
    d.extend(ascii_ut("12.5")); // R with no width: delimited
    d.extend([0xAB, 0xC0]);
    d
}

fn two_record_file() -> Vec<u8> {
    let recs = vec![
        vec![
            ("0001".to_string(), b"00001".to_vec()),
            ("FRID".to_string(), frid(7, "abc")),
        ],
        vec![
            ("0001".to_string(), b"00002".to_vec()),
            ("FRID".to_string(), frid(8, "xyz")),
        ],
    ];
    write_iso8211(&ddr(), &recs)
}

#[test]
fn reads_ddr_and_two_records() {
    let bytes = two_record_file();
    let (iso, records) = Iso8211::open(&bytes).unwrap();

    let mut tags: Vec<_> = iso.fields.keys().cloned().collect();
    tags.sort();
    assert_eq!(tags, ["0001", "ATTF", "FRID", "SG2D"]);
    let f = &iso.fields["FRID"];
    assert_eq!(f.name, "Feature record identifier");
    assert_eq!(
        f.subfields,
        vec![
            (
                "RCNM".to_string(),
                SubfieldFormat::Binary {
                    signed: false,
                    bytes: 1
                }
            ),
            (
                "RCID".to_string(),
                SubfieldFormat::Binary {
                    signed: true,
                    bytes: 2
                }
            ),
            ("NAME".to_string(), SubfieldFormat::Ascii(Some(3))),
            ("SCALE".to_string(), SubfieldFormat::Int(4)),
            ("DEPTH".to_string(), SubfieldFormat::Float(None)),
            ("FLAGS".to_string(), SubfieldFormat::BitString(12)),
        ]
    );
    assert_eq!(
        iso.fields["0001"].subfields,
        vec![(String::new(), SubfieldFormat::Int(5))]
    );

    assert_eq!(records.len(), 2);
    assert_eq!(records[1].fields[0].tag, "0001");
    let vals = records[1].fields[1].subfields(f).unwrap();
    assert_eq!(vals.len(), 1);
    assert_eq!(
        vals[0],
        vec![
            Value::Int(100),
            Value::Int(8),
            Value::Text("xyz".into()),
            Value::Int(42),
            Value::Float(12.5),
            Value::Bytes(vec![0xAB, 0xC0]),
        ]
    );
    let id = records[0].fields[0].subfields(&iso.fields["0001"]).unwrap();
    assert_eq!(id, vec![vec![Value::Int(1)]]);
}

#[test]
fn repeating_binary_subfields() {
    let mut d = Vec::new();
    for (y, x) in [(10, -20), (30, 40), (-50, 123_456_789)] {
        d.extend(b24(y));
        d.extend(b24(x));
    }
    let bytes = write_iso8211(&ddr(), &[vec![("SG2D".to_string(), d)]]);
    let (iso, records) = Iso8211::open(&bytes).unwrap();
    let reps = records[0].fields[0].subfields(&iso.fields["SG2D"]).unwrap();
    assert_eq!(
        reps,
        vec![
            vec![Value::Int(10), Value::Int(-20)],
            vec![Value::Int(30), Value::Int(40)],
            vec![Value::Int(-50), Value::Int(123_456_789)],
        ]
    );
}

#[test]
fn unit_and_field_terminators() {
    let mut d = Vec::new();
    d.extend(b22(1));
    d.extend(ascii_ut("first"));
    d.extend(b22(2));
    d.extend(ascii_ut("")); // empty value
    d.extend(b22(3));
    d.extend(ascii_ut("a,b;c"));
    let last = [b22(9), b"last".to_vec()].concat();
    let recs = vec![
        vec![("ATTF".to_string(), d)],
        vec![("ATTF".to_string(), last.clone())],
    ];
    let bytes = write_iso8211(&ddr(), &recs);
    assert!(bytes.contains(&UT));
    let (iso, records) = Iso8211::open(&bytes).unwrap();
    // The field terminator is not part of the field data.
    assert_eq!(records[1].fields[0].data, last);
    let reps = records[0].fields[0].subfields(&iso.fields["ATTF"]).unwrap();
    assert_eq!(
        reps,
        vec![
            vec![Value::Int(1), Value::Text("first".into())],
            vec![Value::Int(2), Value::Text(String::new())],
            vec![Value::Int(3), Value::Text("a,b;c".into())],
        ]
    );
    // Last subfield ended by the field terminator alone (no unit terminator).
    let reps = records[1].fields[0].subfields(&iso.fields["ATTF"]).unwrap();
    assert_eq!(reps, vec![vec![Value::Int(9), Value::Text("last".into())]]);
}

#[test]
fn truncated_is_corrupt() {
    let bytes = two_record_file();
    for cut in [bytes.len() / 2, bytes.len() - 1, 30, 23, 10, 0] {
        let r = Iso8211::open(&bytes[..cut]);
        assert!(matches!(r, Err(S57Error::Corrupt(_))), "cut {cut}: {r:?}");
    }
}

#[test]
fn garbage_is_corrupt() {
    let mut s: u64 = 0x9E37_79B9_7F4A_7C15;
    for _ in 0..20 {
        let bytes: Vec<u8> = (0..4096)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 7;
                s ^= s << 17;
                (s >> 24) as u8
            })
            .collect();
        assert!(matches!(Iso8211::open(&bytes), Err(S57Error::Corrupt(_))));
    }
}

#[test]
fn damaged_bytes_do_not_panic() {
    let good = two_record_file();
    for i in 0..good.len() {
        for v in [0u8, 0xFF, b'9', b'*'] {
            let mut b = good.clone();
            b[i] = v;
            if let Ok((iso, recs)) = Iso8211::open(&b) {
                for r in &recs {
                    for f in &r.fields {
                        if let Some(d) = iso.fields.get(&f.tag) {
                            let _ = f.subfields(d);
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn deeply_nested_format_is_corrupt() {
    let depth = 10_000;
    let format = format!("{}A{}", "(".repeat(depth), ")".repeat(depth));
    let ddr = vec![DdrSpec::new("DEEP", "Deep", false, &["X"], &format)];
    let bytes = write_iso8211(&ddr, &[]);
    assert!(matches!(Iso8211::open(&bytes), Err(S57Error::Corrupt(_))));
}

fn single_row_ddr() -> Vec<DdrSpec> {
    vec![DdrSpec::new(
        "PAIR",
        "Pair",
        false,
        &["A", "B"],
        "(b22,b22)",
    )]
}

#[test]
fn non_repeating_field_gives_one_row() {
    let d = [b22(1), b22(2)].concat();
    let bytes = write_iso8211(&single_row_ddr(), &[vec![("PAIR".to_string(), d)]]);
    let (iso, records) = Iso8211::open(&bytes).unwrap();
    assert!(!iso.fields["PAIR"].repeating);
    let rows = records[0].fields[0].subfields(&iso.fields["PAIR"]).unwrap();
    assert_eq!(rows, vec![vec![Value::Int(1), Value::Int(2)]]);
}

#[test]
fn non_repeating_field_with_extra_data_is_corrupt() {
    let d = [b22(1), b22(2), b22(3), b22(4)].concat();
    let bytes = write_iso8211(&single_row_ddr(), &[vec![("PAIR".to_string(), d)]]);
    let (iso, records) = Iso8211::open(&bytes).unwrap();
    let r = records[0].fields[0].subfields(&iso.fields["PAIR"]);
    assert!(matches!(r, Err(S57Error::Corrupt(_))));
}
