// SPDX-License-Identifier: GPL-3.0-or-later

//! ISO/IEC 8211 reader, as used by S-57 (Appendix B.1).
//!
//! A file is a data descriptive record (DDR) followed by data records. Each
//! record is a 24-byte leader, a directory (tag, length, position per field)
//! and a field area. Every length and position read from a file is checked
//! against the buffer before it is used, so bad input gives
//! [`S57Error::Corrupt`], never a panic.

use crate::S57Error;
use std::collections::HashMap;

/// Unit terminator (ends a variable-length subfield).
const UT: u8 = 0x1F;
/// Field terminator (ends a field).
const FT: u8 = 0x1E;
const LEADER_LEN: usize = 24;
/// Most subfield formats one field may expand to (guards `99999A` style input).
/// Deepest bracket nesting accepted in format controls.
const MAX_NESTING: usize = 8;
const MAX_FORMATS: usize = 4096;

/// How one subfield is stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SubfieldFormat {
    /// `A` (delimited, `None`) or `A(n)` (n bytes).
    Ascii(Option<usize>),
    /// `I(n)`: n ASCII digits; `0` means delimited (`I` with no width).
    Int(usize),
    /// `R(n)` (n bytes) or `R` (delimited, `None`): ASCII real number.
    Float(Option<usize>),
    /// `b1w` / `b2w`: little-endian integer of `bytes` bytes (1, 2 or 4);
    /// `b1w` is unsigned, `b2w` signed.
    Binary { signed: bool, bytes: usize },
    /// `B(n)`: n bits, stored in `ceil(n / 8)` bytes.
    BitString(usize),
}

/// One data descriptive field: its tag, name and subfield layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DdrField {
    pub tag: String,
    pub name: String,
    /// The array descriptor starts with `*`: the subfield group repeats.
    pub repeating: bool,
    /// Subfield label and format, in order, with repeat counts expanded.
    pub subfields: Vec<(String, SubfieldFormat)>,
}

/// A decoded subfield value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Int(i64),
    Float(f64),
    Text(String),
    Bytes(Vec<u8>),
}

/// One field of a data record, with its field terminator removed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub tag: String,
    pub data: Vec<u8>,
}

/// One data record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub fields: Vec<Field>,
}

/// A parsed file's data descriptive record.
#[derive(Clone, Debug)]
pub struct Iso8211 {
    pub fields: HashMap<String, DdrField>,
}

fn corrupt<T>(msg: impl Into<String>) -> Result<T, S57Error> {
    Err(S57Error::Corrupt(msg.into()))
}

/// A record split into its leader facts and raw fields.
struct RawRecord<'a> {
    leader_id: u8,
    /// Bytes from the start of the leader to the end of the record.
    len: usize,
    /// Field control length (DDR leader only).
    control_len: Option<usize>,
    fields: Vec<(String, &'a [u8])>,
}

/// Parse an all-digit ASCII number (at most 9 digits).
fn parse_digits(b: &[u8], what: &str) -> Result<usize, S57Error> {
    if b.is_empty() || b.len() > 9 || !b.iter().all(u8::is_ascii_digit) {
        return corrupt(format!("bad {what} in record leader"));
    }
    Ok(b.iter().fold(0, |n, d| n * 10 + usize::from(d - b'0')))
}

/// Split one record off the front of `buf`.
fn read_raw(buf: &[u8]) -> Result<RawRecord<'_>, S57Error> {
    if buf.len() < LEADER_LEN {
        return corrupt("truncated record leader");
    }
    let mut len = parse_digits(&buf[0..5], "record length")?;
    if len == 0 {
        // Length unknown (allowed by ISO 8211): the record runs to the end.
        len = buf.len();
    }
    if len < LEADER_LEN {
        return corrupt("record length shorter than its leader");
    }
    if len > buf.len() {
        return corrupt("record extends past the end of the file");
    }
    let rec = &buf[..len];
    let leader_id = rec[6];
    let base = parse_digits(&rec[12..17], "base address of field area")?;
    let len_w = parse_digits(&rec[20..21], "size of field length")?;
    let pos_w = parse_digits(&rec[21..22], "size of field position")?;
    let tag_w = parse_digits(&rec[23..24], "size of field tag")?;
    if len_w == 0 || pos_w == 0 || tag_w == 0 {
        return corrupt("zero-sized directory entry");
    }
    if base <= LEADER_LEN || base > len {
        return corrupt("base address of field area out of range");
    }
    let dir = &rec[LEADER_LEN..base];
    // `base > LEADER_LEN` so the directory has at least its terminator.
    if dir[dir.len() - 1] != FT {
        return corrupt("directory is not terminated");
    }
    let dir = &dir[..dir.len() - 1];
    let entry = tag_w + len_w + pos_w;
    if !dir.len().is_multiple_of(entry) {
        return corrupt("directory length is not a whole number of entries");
    }
    let area = &rec[base..];
    let mut fields = Vec::with_capacity(dir.len() / entry);
    for e in dir.chunks_exact(entry) {
        let tag_bytes = &e[..tag_w];
        if !tag_bytes.is_ascii() {
            return corrupt("non-ASCII field tag");
        }
        let tag = String::from_utf8_lossy(tag_bytes).into_owned();
        let flen = parse_digits(&e[tag_w..tag_w + len_w], "field length")?;
        let fpos = parse_digits(&e[tag_w + len_w..], "field position")?;
        let end = fpos
            .checked_add(flen)
            .filter(|&end| end <= area.len())
            .ok_or_else(|| S57Error::Corrupt(format!("field {tag} extends past its record")))?;
        fields.push((tag, &area[fpos..end]));
    }
    let control_len = if leader_id == b'L' {
        Some(parse_digits(&rec[10..12], "field control length")?)
    } else {
        None
    };
    Ok(RawRecord {
        leader_id,
        len,
        control_len,
        fields,
    })
}

fn strip_ft(d: &[u8]) -> &[u8] {
    d.strip_suffix(&[FT]).unwrap_or(d)
}

impl Iso8211 {
    /// Parse a whole file: the DDR and every data record.
    pub fn open(bytes: &[u8]) -> Result<(Iso8211, Vec<Record>), S57Error> {
        let first = read_raw(bytes)?;
        if first.leader_id != b'L' {
            return corrupt("file does not start with a data descriptive record");
        }
        let control_len = first.control_len.unwrap_or(0);
        let mut fields = HashMap::new();
        for (tag, data) in &first.fields {
            // Tag 0000 is the file control field: no subfields to read.
            if tag.bytes().all(|b| b == b'0') {
                continue;
            }
            let f = parse_ddr_field(tag, strip_ft(data), control_len)?;
            if fields.insert(tag.clone(), f).is_some() {
                return corrupt(format!("duplicate descriptive field {tag}"));
            }
        }

        let mut pos = first.len;
        let mut records = Vec::new();
        while pos < bytes.len() {
            let raw = read_raw(&bytes[pos..])?;
            if !matches!(raw.leader_id, b'D' | b'R') {
                return corrupt("unexpected record type in data records");
            }
            records.push(Record {
                fields: raw
                    .fields
                    .into_iter()
                    .map(|(tag, d)| Field {
                        tag,
                        data: strip_ft(d).to_vec(),
                    })
                    .collect(),
            });
            pos += raw.len;
        }
        Ok((Iso8211 { fields }, records))
    }
}

fn parse_ddr_field(tag: &str, data: &[u8], control_len: usize) -> Result<DdrField, S57Error> {
    if data.len() < control_len {
        return corrupt(format!("descriptive field {tag} shorter than its controls"));
    }
    let rest = &data[control_len..];
    let mut parts = rest.split(|&b| b == UT);
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    let name = text(parts.next().unwrap_or_default());
    let array = parts.next().unwrap_or_default();
    let format = parts.next().unwrap_or_default();

    if array.contains(&b'\\') {
        return Err(S57Error::Unsupported(format!(
            "multi-dimensional array descriptor in {tag}"
        )));
    }
    let repeating = array.starts_with(b"*");
    let array = array.strip_prefix(b"*").unwrap_or(array);
    let labels: Vec<String> = if array.is_empty() {
        Vec::new()
    } else {
        array.split(|&b| b == b'!').map(text).collect()
    };

    let formats = parse_formats(format)?;
    let subfields = if labels.is_empty() {
        formats.into_iter().map(|f| (String::new(), f)).collect()
    } else if labels.len() == formats.len() {
        labels.into_iter().zip(formats).collect()
    } else {
        return corrupt(format!(
            "{tag}: {} subfield labels but {} formats",
            labels.len(),
            formats.len()
        ));
    };
    Ok(DdrField {
        tag: tag.to_owned(),
        name,
        repeating,
        subfields,
    })
}

/// Parse format controls such as `(b11,b14,A,3A(2))`, expanding repeats.
fn parse_formats(s: &[u8]) -> Result<Vec<SubfieldFormat>, S57Error> {
    let s = s.trim_ascii();
    let inner = match s.strip_prefix(b"(") {
        Some(r) => r
            .strip_suffix(b")")
            .ok_or_else(|| S57Error::Corrupt("unbalanced format controls".into()))?,
        None => s,
    };
    let mut out = Vec::new();
    parse_format_list(inner, &mut out, 0)?;
    Ok(out)
}

fn parse_format_list(
    s: &[u8],
    out: &mut Vec<SubfieldFormat>,
    depth: usize,
) -> Result<(), S57Error> {
    if depth > MAX_NESTING {
        return corrupt("format controls nested too deeply");
    }
    if s.is_empty() {
        return Ok(());
    }
    // Split at top-level commas.
    let mut nest = 0usize;
    let mut start = 0;
    let mut items: Vec<&[u8]> = Vec::new();
    for (i, &c) in s.iter().enumerate() {
        match c {
            b'(' => nest += 1,
            b')' => {
                nest = nest
                    .checked_sub(1)
                    .ok_or_else(|| S57Error::Corrupt("unbalanced format controls".into()))?;
            }
            b',' if nest == 0 => {
                items.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    if nest != 0 {
        return corrupt("unbalanced format controls");
    }
    items.push(&s[start..]);

    for item in items {
        let item = item.trim_ascii();
        let digits = item.iter().take_while(|b| b.is_ascii_digit()).count();
        let count = if digits == 0 {
            1
        } else {
            parse_digits(&item[..digits], "format repeat count")
                .map_err(|_| S57Error::Corrupt("bad format repeat count".into()))?
        };
        let body = &item[digits..];
        let mut one = Vec::new();
        if body.starts_with(b"(") && body.ends_with(b")") {
            parse_format_list(&body[1..body.len() - 1], &mut one, depth + 1)?;
        } else {
            one.push(parse_one_format(body)?);
        }
        if one.is_empty() {
            continue;
        }
        if count.saturating_mul(one.len()) > MAX_FORMATS
            || out.len() + count * one.len() > MAX_FORMATS
        {
            return corrupt("format controls expand to too many subfields");
        }
        for _ in 0..count {
            out.extend(one.iter().cloned());
        }
    }
    Ok(())
}

/// `A`, `A(n)`, `I(n)`, `R`, `R(n)`, `B(n)`, `b11`..`b24`.
fn parse_one_format(b: &[u8]) -> Result<SubfieldFormat, S57Error> {
    let text = String::from_utf8_lossy(b).into_owned();
    let width = |rest: &[u8]| -> Result<Option<usize>, S57Error> {
        if rest.is_empty() {
            return Ok(None);
        }
        let n = rest
            .strip_prefix(b"(")
            .and_then(|r| r.strip_suffix(b")"))
            .ok_or_else(|| S57Error::Corrupt(format!("bad format control {text:?}")))?;
        parse_digits(n, "format width")
            .map(Some)
            .map_err(|_| S57Error::Corrupt(format!("bad format width in {text:?}")))
    };
    let Some((&kind, rest)) = b.split_first() else {
        return corrupt("empty format control");
    };
    match kind {
        b'A' => Ok(SubfieldFormat::Ascii(width(rest)?)),
        b'I' => Ok(SubfieldFormat::Int(width(rest)?.unwrap_or(0))),
        b'R' => Ok(SubfieldFormat::Float(width(rest)?)),
        b'B' => match width(rest)? {
            Some(n) if n > 0 => Ok(SubfieldFormat::BitString(n)),
            _ => corrupt(format!("bad bit string format {text:?}")),
        },
        b'b' => match rest {
            [kind @ (b'1' | b'2'), w @ (b'1' | b'2' | b'4')] => Ok(SubfieldFormat::Binary {
                signed: *kind == b'2',
                bytes: usize::from(w - b'0'),
            }),
            _ => Err(S57Error::Unsupported(format!("binary format {text:?}"))),
        },
        _ => Err(S57Error::Unsupported(format!("format control {text:?}"))),
    }
}

fn decode_text(b: &[u8]) -> String {
    match std::str::from_utf8(b) {
        Ok(s) => s.to_owned(),
        // Not UTF-8: read as ISO 8859-1.
        Err(_) => b.iter().map(|&c| char::from(c)).collect(),
    }
}

fn take<'a>(data: &'a [u8], pos: &mut usize, n: usize) -> Result<&'a [u8], S57Error> {
    let end = pos
        .checked_add(n)
        .filter(|&e| e <= data.len())
        .ok_or_else(|| S57Error::Corrupt("field data is truncated".into()))?;
    let s = &data[*pos..end];
    *pos = end;
    Ok(s)
}

/// Take a unit-terminated (or field-end-terminated) run; consumes the UT.
fn take_delimited<'a>(data: &'a [u8], pos: &mut usize) -> &'a [u8] {
    let rest = &data[*pos..];
    match rest.iter().position(|&b| b == UT) {
        Some(i) => {
            *pos += i + 1;
            &rest[..i]
        }
        None => {
            *pos = data.len();
            rest
        }
    }
}

fn read_value(data: &[u8], pos: &mut usize, fmt: &SubfieldFormat) -> Result<Value, S57Error> {
    match *fmt {
        SubfieldFormat::Ascii(None) => Ok(Value::Text(decode_text(take_delimited(data, pos)))),
        SubfieldFormat::Ascii(Some(n)) => Ok(Value::Text(decode_text(take(data, pos, n)?))),
        SubfieldFormat::Int(n) => {
            let raw = if n == 0 {
                take_delimited(data, pos)
            } else {
                take(data, pos, n)?
            };
            let s = decode_text(raw);
            s.trim()
                .parse::<i64>()
                .map(Value::Int)
                .map_err(|_| S57Error::Corrupt(format!("bad integer {s:?}")))
        }
        SubfieldFormat::Float(w) => {
            let raw = match w {
                None | Some(0) => take_delimited(data, pos),
                Some(n) => take(data, pos, n)?,
            };
            let s = decode_text(raw);
            s.trim()
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .map(Value::Float)
                .ok_or_else(|| S57Error::Corrupt(format!("bad real number {s:?}")))
        }
        SubfieldFormat::Binary { signed, bytes } => {
            if !(1..=4).contains(&bytes) {
                return Err(S57Error::Unsupported(format!("{bytes}-byte binary")));
            }
            let raw = take(data, pos, bytes)?;
            let mut v: u64 = 0;
            for (i, &b) in raw.iter().enumerate() {
                v |= u64::from(b) << (8 * i);
            }
            let bits = 8 * bytes as u32;
            let out = if signed && v >> (bits - 1) & 1 == 1 {
                v as i64 - (1i64 << bits)
            } else {
                v as i64
            };
            Ok(Value::Int(out))
        }
        SubfieldFormat::BitString(bits) => {
            Ok(Value::Bytes(take(data, pos, bits.div_ceil(8))?.to_vec()))
        }
    }
}

impl Field {
    /// Decode the field's data with its descriptive field. Returns one inner
    /// `Vec` per repetition of the subfield group (exactly one for a
    /// non-repeating field, extra data being an error; any number for a
    /// repeating one, none for an empty field).
    pub fn subfields(&self, ddr: &DdrField) -> Result<Vec<Vec<Value>>, S57Error> {
        let mut reps = Vec::new();
        if ddr.subfields.is_empty() {
            return Ok(reps);
        }
        let mut pos = 0;
        while pos < self.data.len() {
            let start = pos;
            let mut row = Vec::with_capacity(ddr.subfields.len());
            for (_, fmt) in &ddr.subfields {
                row.push(read_value(&self.data, &mut pos, fmt)?);
            }
            if pos == start {
                return corrupt(format!("field {} repetition has no data", self.tag));
            }
            reps.push(row);
            if !ddr.repeating {
                if pos < self.data.len() {
                    return corrupt(format!("field {} has data after its one row", self.tag));
                }
                break;
            }
        }
        Ok(reps)
    }
}
