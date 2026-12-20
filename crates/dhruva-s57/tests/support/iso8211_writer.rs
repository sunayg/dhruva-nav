// SPDX-License-Identifier: GPL-3.0-or-later

//! Test-support ISO 8211 writer. General: any DDR fields, subfield formats and
//! repeating fields. Field data is given as ready-made bytes (no terminator).
#![allow(dead_code)]

pub const UT: u8 = 0x1F;
pub const FT: u8 = 0x1E;

/// One data descriptive field of the DDR.
#[derive(Clone, Debug)]
pub struct DdrSpec {
    pub tag: String,
    pub name: String,
    /// Written with a leading `*` in the array descriptor.
    pub repeating: bool,
    pub labels: Vec<String>,
    /// Format controls including the outer brackets, e.g. `(b11,2b24)`.
    pub format: String,
}

impl DdrSpec {
    pub fn new(tag: &str, name: &str, repeating: bool, labels: &[&str], format: &str) -> Self {
        DdrSpec {
            tag: tag.into(),
            name: name.into(),
            repeating,
            labels: labels.iter().map(|s| (*s).into()).collect(),
            format: format.into(),
        }
    }
}

pub fn b11(v: u8) -> Vec<u8> {
    vec![v]
}
pub fn b12(v: u16) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}
pub fn b22(v: i16) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}
pub fn b14(v: u32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}
pub fn b24(v: i32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}
/// Variable-length ASCII subfield: text then unit terminator.
pub fn ascii_ut(s: &str) -> Vec<u8> {
    let mut v = s.as_bytes().to_vec();
    v.push(UT);
    v
}

fn digits(n: usize) -> usize {
    n.to_string().len()
}

/// Build one record (the DDR when `ddr_record`): leader, directory, field area.
fn write_record(fields: &[(String, Vec<u8>)], ddr_record: bool) -> Vec<u8> {
    // Each field's bytes in the area end with a field terminator.
    let bodies: Vec<Vec<u8>> = fields
        .iter()
        .map(|(_, d)| {
            let mut b = d.clone();
            b.push(FT);
            b
        })
        .collect();
    let area_len: usize = bodies.iter().map(Vec::len).sum();
    let len_w = digits(bodies.iter().map(Vec::len).max().unwrap_or(0)).max(1);
    let pos_w = digits(area_len).max(1);
    let tag_w = 4;
    let entry = tag_w + len_w + pos_w;
    let base = 24 + entry * fields.len() + 1;
    let total = base + area_len;
    assert!(
        total <= 99_999,
        "record of {total} bytes does not fit the leader's 5-digit record length (max 99999)"
    );

    let mut out = Vec::with_capacity(total);
    out.extend(format!("{total:05}").bytes());
    out.push(b'3'); // interchange level
    out.push(if ddr_record { b'L' } else { b'D' });
    out.push(b'E'); // inline code extension
    out.push(b'1'); // version
    out.push(if ddr_record { b' ' } else { b'1' }); // application indicator
    out.extend(b"09"); // field control length
    out.extend(format!("{base:05}").bytes());
    out.extend(b" ! "); // extended character set indicator
    out.push(b'0' + len_w as u8);
    out.push(b'0' + pos_w as u8);
    out.push(b'0');
    out.push(b'0' + tag_w as u8);
    debug_assert_eq!(out.len(), 24);

    let mut pos = 0;
    for ((tag, _), body) in fields.iter().zip(&bodies) {
        out.extend(tag.bytes());
        out.extend(format!("{:0w$}", body.len(), w = len_w).bytes());
        out.extend(format!("{pos:0w$}", w = pos_w).bytes());
        pos += body.len();
    }
    out.push(FT);
    for b in bodies {
        out.extend(b);
    }
    out
}

/// Write a whole ISO 8211 file: the DDR (with its file control field `0000`)
/// and one data record per entry of `records`.
pub fn write_iso8211(ddr: &[DdrSpec], records: &[Vec<(String, Vec<u8>)>]) -> Vec<u8> {
    let mut ddr_fields: Vec<(String, Vec<u8>)> = vec![("0000".into(), b"0000;&   ".to_vec())];
    for s in ddr {
        let mut d = b"1100;&   ".to_vec();
        d.extend(s.name.bytes());
        d.push(UT);
        if s.repeating {
            d.push(b'*');
        }
        d.extend(s.labels.join("!").bytes());
        d.push(UT);
        d.extend(s.format.bytes());
        ddr_fields.push((s.tag.clone(), d));
    }
    let mut out = write_record(&ddr_fields, true);
    for r in records {
        out.extend(write_record(r, false));
    }
    out
}
