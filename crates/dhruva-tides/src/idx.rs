// SPDX-License-Identifier: GPL-3.0-or-later
//! HARMONIC/IDX reader. The format is the one OpenCPN reads in
//! `tcds_ascii_harmonic.cpp` (index lines, constituent tables, station
//! blocks). Every line is checked; a bad index line is reported and its
//! station dropped, the rest load. No code path indexes file data unchecked.

use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use dhruva_core::LatLon;

use crate::error::{Place, TideError};
use crate::station::{Constants, Offsets, StationDetail, StationKind, StationRecord, Units};
use crate::tables::{Constituent, Tables};
use crate::tcd::units_of;

/// Time offsets beyond this many minutes are nonsense (OpenCPN marks the
/// station unusable at 1000).
const MAX_TIME_OFF_MIN: i32 = 1000;
/// How many prefix matches a reference-name lookup looks at.
const PREFIX_SCAN: usize = 64;

/// Line reader over bytes that also hands out whitespace tokens.
#[derive(Clone)]
struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
    line: usize,
    /// Rest of the current line, for token reading.
    rest: &'a [u8],
}

impl<'a> Cursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Cursor {
            bytes,
            pos: 0,
            line: 0,
            rest: &[],
        }
    }

    /// Next raw line without its line end, and its 1-based number.
    fn next_line(&mut self) -> Option<(usize, &'a [u8])> {
        self.rest = &[];
        let tail = self.bytes.get(self.pos..).filter(|t| !t.is_empty())?;
        let (line, used) = match tail.iter().position(|&b| b == b'\n') {
            Some(i) => (tail.get(..i).unwrap_or(&[]), i + 1),
            None => (tail, tail.len()),
        };
        self.pos += used;
        self.line += 1;
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        Some((self.line, line))
    }

    /// Next line that is not a `#` comment and not blank.
    fn next_data_line(&mut self) -> Option<(usize, &'a [u8])> {
        loop {
            let (n, l) = self.next_line()?;
            if l.first() == Some(&b'#') || l.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            return Some((n, l));
        }
    }

    /// Next whitespace-separated token, across lines. Comment lines are skipped.
    fn next_token(&mut self) -> Option<&'a [u8]> {
        loop {
            let r = self.rest;
            let start = r.iter().position(|b| !b.is_ascii_whitespace());
            if let Some(s) = start {
                let r = r.get(s..).unwrap_or(&[]);
                let end = r
                    .iter()
                    .position(u8::is_ascii_whitespace)
                    .unwrap_or(r.len());
                self.rest = r.get(end..).unwrap_or(&[]);
                return r.get(..end);
            }
            let (_, l) = self.next_data_line()?;
            self.rest = l;
        }
    }

    fn end_tokens(&mut self) {
        self.rest = &[];
    }
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// Split the first whitespace token off `s`; returns it and what follows.
fn split_token(s: &str) -> Option<(&str, &str)> {
    let s = s.trim_start();
    if s.is_empty() {
        return None;
    }
    let end = s.find(char::is_whitespace).unwrap_or(s.len());
    Some((s.get(..end)?, s.get(end..)?))
}

fn finite(s: &str) -> Option<f64> {
    s.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// `[+-]hh:mm` as seconds, the sign applying to the whole value.
fn parse_hhmm(s: &str) -> Option<i32> {
    let (neg, body) = match s.strip_prefix('-') {
        Some(b) => (true, b),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let (h, m) = body.split_once(':')?;
    let digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    if !digits(h) || !digits(m) {
        return None;
    }
    let (h, m): (i32, i32) = (h.parse().ok()?, m.parse().ok()?);
    if h > 24 || m > 59 {
        return None;
    }
    let s = h * 3600 + m * 60;
    Some(if neg { -s } else { s })
}

fn norm_lon(lon: f64) -> f64 {
    if lon > 180.0 { lon - 360.0 } else { lon }
}

/// A station block of the HARMONIC file, constants left in the file.
struct Block {
    name: String,
    units: Units,
    datum: f64,
    meridian_s: i32,
    zone: String,
    /// Byte range of the constituent lines.
    span: (usize, usize),
}

/// Read `n` constituent lines (`name amplitude epoch`). Always consumes `n`
/// lines if the file has them; returns the first problem, if any.
fn read_constituents(cur: &mut Cursor, n: usize) -> (Constants, Option<(usize, String)>) {
    let mut c = Constants {
        amplitude: Vec::new(),
        phase_deg: Vec::new(),
    };
    let mut err = None;
    for _ in 0..n {
        let Some((ln, l)) = cur.next_data_line() else {
            if err.is_none() {
                err = Some((cur.line, "file ends inside a station block".to_string()));
            }
            break;
        };
        let s = text(l);
        let parsed = split_token(&s).and_then(|(_, r)| {
            let (a, r) = split_token(r)?;
            let (e, _) = split_token(r)?;
            Some((finite(a)?, finite(e)?))
        });
        match parsed {
            Some((a, e)) => {
                c.amplitude.push(a);
                c.phase_deg.push(e);
            }
            None => {
                if err.is_none() {
                    err = Some((
                        ln,
                        "bad constituent line, want name, amplitude, epoch".into(),
                    ));
                }
            }
        }
    }
    (c, err)
}

struct Harmonic {
    tables: Tables,
    /// Blocks by lower-case name, in file order.
    blocks: BTreeMap<String, Vec<usize>>,
    list: Vec<Block>,
    n_csts: usize,
}

fn fail(path: &Path, ln: usize, msg: impl Into<String>) -> TideError {
    TideError::format(path, Place::Line(ln), msg)
}

fn count_line(path: &Path, cur: &mut Cursor, what: &str, max: usize) -> Result<usize, TideError> {
    let (ln, l) = cur
        .next_data_line()
        .ok_or_else(|| TideError::format(path, Place::File, format!("file ends before {what}")))?;
    let s = text(l);
    let v = split_token(&s)
        .and_then(|(t, _)| t.parse::<usize>().ok())
        .filter(|&v| v >= 1 && v <= max)
        .ok_or_else(|| fail(path, ln, format!("bad {what}")))?;
    Ok(v)
}

fn number_token(path: &Path, cur: &mut Cursor, what: &str) -> Result<f32, TideError> {
    let t = cur
        .next_token()
        .ok_or_else(|| TideError::format(path, Place::File, format!("file ends in {what}")))?;
    let ln = cur.line;
    let v = finite(&text(t)).ok_or_else(|| fail(path, ln, format!("bad number in {what}")))?;
    Ok(v as f32)
}

fn read_table(
    path: &Path,
    cur: &mut Cursor,
    n_csts: usize,
    n_years: usize,
    what: &str,
) -> Result<Vec<Vec<f32>>, TideError> {
    let mut rows = Vec::new();
    for _ in 0..n_csts {
        cur.next_token()
            .ok_or_else(|| TideError::format(path, Place::File, format!("file ends in {what}")))?;
        let mut row = Vec::new();
        for _ in 0..n_years {
            row.push(number_token(path, cur, what)?);
        }
        rows.push(row);
    }
    Ok(rows)
}

fn read_harmonic(path: &Path, bytes: &[u8]) -> Result<(Harmonic, Vec<TideError>), TideError> {
    let mut cur = Cursor::new(bytes);
    let max = bytes.len();
    let n_csts = count_line(path, &mut cur, "number of constituents", max)?;
    let mut constituents = Vec::new();
    for _ in 0..n_csts {
        let (ln, l) = cur.next_data_line().ok_or_else(|| {
            TideError::format(path, Place::File, "file ends in the constituent speeds")
        })?;
        let s = text(l);
        let (name, speed) = split_token(&s)
            .and_then(|(n, r)| Some((n, finite(split_token(r)?.0)?)))
            .ok_or_else(|| fail(path, ln, "bad constituent speed line"))?;
        constituents.push(Constituent {
            name: name.to_string(),
            speed_deg_per_hr: speed,
        });
    }
    let (ln, l) = cur
        .next_data_line()
        .ok_or_else(|| TideError::format(path, Place::File, "file ends before the first year"))?;
    let first_year = split_token(&text(l))
        .and_then(|(t, _)| t.parse::<i32>().ok())
        .ok_or_else(|| fail(path, ln, "bad first year"))?;
    let n_epochs = count_line(path, &mut cur, "number of years", max)?;
    if n_csts.saturating_mul(n_epochs) > max {
        return Err(TideError::format(
            path,
            Place::File,
            "the tables are larger than the file",
        ));
    }
    let equilibrium = read_table(path, &mut cur, n_csts, n_epochs, "the equilibrium table")?;
    match cur.next_token() {
        Some(t) if t.starts_with(b"*END*") => {}
        _ => {
            return Err(fail(
                path,
                cur.line,
                "expected *END* after the equilibrium table",
            ));
        }
    }
    cur.end_tokens();
    let n_nodes = count_line(path, &mut cur, "number of node years", max)?;
    if n_csts.saturating_mul(n_nodes) > max {
        return Err(TideError::format(
            path,
            Place::File,
            "the tables are larger than the file",
        ));
    }
    let nodes = read_table(path, &mut cur, n_csts, n_nodes, "the node factor table")?;
    cur.end_tokens();
    // The marker after the node table, if present, is not a station.
    let save = cur.clone();
    match cur.next_data_line() {
        Some((_, l)) if l.trim_ascii().starts_with(b"*END*") => {}
        _ => cur = save,
    }
    let years = n_epochs.min(n_nodes);
    let trim = |rows: Vec<Vec<f32>>| -> Vec<Vec<f32>> {
        rows.into_iter()
            .map(|mut r| {
                r.truncate(years);
                r
            })
            .collect()
    };
    let tables = Tables {
        first_year,
        constituents,
        equilibrium_deg: trim(equilibrium),
        node_factor: trim(nodes),
    };

    let mut errs = Vec::new();
    let mut list = Vec::new();
    let mut blocks: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    while let Some((_, name_line)) = cur.next_data_line() {
        let name = text(name_line).trim().to_string();
        let Some((mln, m)) = cur.next_data_line() else {
            errs.push(TideError::format(
                path,
                Place::File,
                format!("file ends inside the block of \"{name}\""),
            ));
            break;
        };
        let Some((dln, d)) = cur.next_data_line() else {
            errs.push(TideError::format(
                path,
                Place::File,
                format!("file ends inside the block of \"{name}\""),
            ));
            break;
        };
        let start = cur.pos;
        let (_, cerr) = read_constituents(&mut cur, n_csts);
        let end = cur.pos;
        let ms = text(m);
        let meridian = split_token(&ms).and_then(|(t, r)| {
            let zone = split_token(r)
                .map(|(z, _)| z.strip_prefix(':').unwrap_or(z))
                .filter(|z| !z.is_empty())
                .unwrap_or("UTC");
            Some((parse_hhmm(t)?, zone.to_string()))
        });
        let ds = text(d);
        let datum = split_token(&ds).and_then(|(v, r)| {
            let units = units_of(split_token(r)?.0)?;
            Some((finite(v)?, units))
        });
        let problem = if let Some((ln, msg)) = cerr {
            Some((ln, msg))
        } else if meridian.is_none() {
            Some((
                mln,
                format!("bad time zone line in the block of \"{name}\""),
            ))
        } else if datum.is_none() {
            Some((
                dln,
                format!("bad datum or unknown unit in the block of \"{name}\""),
            ))
        } else {
            None
        };
        if let Some((ln, msg)) = problem {
            errs.push(fail(path, ln, msg));
            continue;
        }
        if let (Some((meridian_s, zone)), Some((datum, units))) = (meridian, datum) {
            blocks
                .entry(name.to_lowercase())
                .or_default()
                .push(list.len());
            list.push(Block {
                name: name.clone(),
                units,
                datum,
                meridian_s,
                zone,
                span: (start, end),
            });
        }
    }
    Ok((
        Harmonic {
            tables,
            blocks,
            list,
            n_csts,
        },
        errs,
    ))
}

/// Find an entry by name: exact match first, then a name that starts with
/// `key` (OpenCPN accepts a prefix). `ok` filters candidates.
fn lookup(
    map: &BTreeMap<String, Vec<usize>>,
    key: &str,
    ok: impl Fn(usize) -> bool,
) -> Option<usize> {
    if let Some(&i) = map.get(key).and_then(|v| v.iter().find(|&&i| ok(i))) {
        return Some(i);
    }
    map.range(key.to_string()..)
        .take_while(|(k, _)| k.starts_with(key))
        .take(PREFIX_SCAN)
        .flat_map(|(_, v)| v.iter())
        .find(|&&i| ok(i))
        .copied()
}

struct SubLine {
    offsets: Offsets,
    flood: Option<f64>,
    ebb: Option<f64>,
    ref_name: String,
    tz: Option<String>,
}

fn direction(v: i32) -> Option<f64> {
    (0..=360).contains(&v).then_some(f64::from(v))
}

/// The `&` or `^` line after a subordinate station line.
fn parse_offsets(line: &[u8]) -> Result<SubLine, String> {
    let s = text(line);
    let current = line.first() == Some(&b'^');
    let mut rest = s.get(1..).unwrap_or("");
    let mut tok = |what: &str| -> Result<&str, String> {
        let (t, r) = split_token(rest).ok_or_else(|| format!("offsets line is missing {what}"))?;
        rest = r;
        Ok(t)
    };
    fn int(t: &str, what: &str) -> Result<i32, String> {
        t.parse::<i32>()
            .map_err(|_| format!("bad {what} \"{t}\" in offsets line"))
    }
    fn num(t: &str, what: &str) -> Result<f64, String> {
        finite(t).ok_or_else(|| format!("bad {what} \"{t}\" in offsets line"))
    }
    let ht = int(tok("high time offset")?, "high time offset")?;
    let hm = num(tok("high multiplier")?, "high multiplier")?;
    let ha = num(tok("high add")?, "high add")?;
    let lt = int(tok("low time offset")?, "low time offset")?;
    let lm = num(tok("low multiplier")?, "low multiplier")?;
    let la = num(tok("low add")?, "low add")?;
    int(tok("station number")?, "station number")?;
    let (mut flood, mut ebb, mut tz) = (None, None, None);
    if current {
        flood = direction(int(tok("flood direction")?, "flood direction")?);
        ebb = direction(int(tok("ebb direction")?, "ebb direction")?);
        int(tok("reference file number")?, "reference file number")?;
    } else {
        let t = tok("reference file number")?;
        if t.parse::<i32>().is_err() {
            // Alternate form: a time zone name before the file number.
            tz = Some(t.strip_prefix(':').unwrap_or(t).to_string());
            int(tok("reference file number")?, "reference file number")?;
        }
    }
    let ref_name = rest.trim().to_string();
    if ref_name.is_empty() {
        return Err("offsets line has no reference station name".into());
    }
    if ht.abs() > MAX_TIME_OFF_MIN || lt.abs() > MAX_TIME_OFF_MIN {
        return Err(format!("time offset beyond {MAX_TIME_OFF_MIN} minutes"));
    }
    let mul = |m: f64| if m == 0.0 { 1.0 } else { m };
    Ok(SubLine {
        offsets: Offsets {
            reference: usize::MAX,
            high_time_min: ht,
            high_add: ha,
            high_mul: mul(hm),
            low_time_min: lt,
            low_add: la,
            low_mul: mul(lm),
        },
        flood,
        ebb,
        ref_name,
        tz,
    })
}

/// A station line: type letter, region, lon, lat, `hh:mm`, name.
fn parse_station_line(line: &[u8]) -> Result<(f64, f64, String), String> {
    let s = text(line);
    let rest = s.get(1..).unwrap_or("");
    let (_, rest) = split_token(rest).ok_or("missing region")?;
    let (lon, rest) = split_token(rest).ok_or("missing longitude")?;
    let (lat, rest) = split_token(rest).ok_or("missing latitude")?;
    let (zone, rest) = split_token(rest).ok_or("missing time zone offset")?;
    let lon = finite(lon).filter(|v| (-180.0..=360.0).contains(v));
    let lat = finite(lat).filter(|v| (-90.0..=90.0).contains(v));
    let (Some(lon), Some(lat)) = (lon, lat) else {
        return Err("bad longitude or latitude".into());
    };
    if parse_hhmm(zone).is_none() {
        return Err(format!("bad time zone offset \"{zone}\""));
    }
    let name = rest.trim().to_string();
    if name.is_empty() {
        return Err("missing station name".into());
    }
    Ok((norm_lon(lon), lat, name))
}

/// A HARMONIC file and its IDX index.
#[derive(Debug)]
pub struct IdxFile {
    harmonic: PathBuf,
    tables: Arc<Tables>,
    stations: Vec<StationRecord>,
    /// Byte range of the constituent lines of each reference station.
    spans: Vec<Option<(u64, u64)>>,
    n_csts: usize,
}

impl IdxFile {
    /// Open `idx` and the HARMONIC file next to it (same path without the
    /// extension). A problem with the whole file is `Err`; bad index lines and
    /// bad station blocks come back in the list and those stations are dropped.
    pub fn open(idx: &Path) -> Result<(IdxFile, Vec<TideError>), TideError> {
        let harmonic = idx.with_extension("");
        let name = idx
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        if harmonic == idx {
            return Err(TideError::format(
                idx,
                Place::File,
                "an index file name must end in .IDX",
            ));
        }
        let io = |file: &Path| {
            let file = file.to_path_buf();
            move |source| TideError::Io { file, source }
        };
        crate::file::check_file_size(idx)?;
        if harmonic.exists() {
            crate::file::check_file_size(&harmonic)?;
        }
        let hbytes = match std::fs::read(&harmonic) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(TideError::format(
                    idx,
                    Place::File,
                    format!("HARMONIC file not found for {name}"),
                ));
            }
            Err(e) => return Err(io(&harmonic)(e)),
        };
        let ibytes = std::fs::read(idx).map_err(io(idx))?;
        let (h, mut errs) = read_harmonic(&harmonic, &hbytes)?;
        let source = harmonic
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());

        let mut stations: Vec<StationRecord> = Vec::new();
        let mut spans = Vec::new();
        // Reference stations by lower-case IDX name and block name.
        let mut ref_names: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        // (station index, reference name, is current, zone name in the line)
        let mut pending: Vec<(usize, String, bool, Option<String>)> = Vec::new();

        let mut cur = Cursor::new(&ibytes);
        let mut xref_line = None;
        // After an info line, offsets lines with no station line are part of it.
        let mut after_info = false;
        while let Some((ln, line)) = cur.next_line() {
            let Some(&first) = line.first() else { continue };
            if first == b'#' || first <= b' ' {
                continue;
            }
            if xref_line.is_some() {
                if line.starts_with(b"*END*") {
                    xref_line = None;
                }
                continue;
            }
            if line.starts_with(b"XREF") {
                xref_line = Some(ln);
                continue;
            }
            if matches!(first, b'&' | b'^') && after_info {
                continue;
            }
            after_info = first == b'I';
            let (current, sub) = match first {
                b'T' => (false, false),
                b't' => (false, true),
                b'C' => (true, false),
                b'c' => (true, true),
                b'I' | b'H' | b'S' => continue,
                other => {
                    errs.push(fail(
                        idx,
                        ln,
                        format!("unknown line type \"{}\"", char::from(other)),
                    ));
                    continue;
                }
            };
            let (lon, lat, sname) = match parse_station_line(line) {
                Ok(v) => v,
                Err(m) => {
                    errs.push(fail(idx, ln, m));
                    if sub {
                        // Its offsets line belongs to it: skip, no second error.
                        let save = cur.clone();
                        if !matches!(cur.next_line(), Some((_, l)) if matches!(l.first(), Some(b'&' | b'^')))
                        {
                            cur = save;
                        }
                    }
                    continue;
                }
            };
            let record = stations.len();
            let pos = LatLon { lat, lon };
            if !sub {
                let key = sname.to_lowercase();
                let found = lookup(&h.blocks, &key, |i| {
                    h.list
                        .get(i)
                        .is_some_and(|b| b.units.is_current() == current)
                });
                let Some(b) = found.and_then(|i| h.list.get(i)) else {
                    errs.push(fail(
                        idx,
                        ln,
                        format!("no harmonic constants for \"{sname}\" in {source}"),
                    ));
                    continue;
                };
                let kind = if b.units.is_current() {
                    StationKind::Current
                } else {
                    StationKind::Tide
                };
                ref_names.entry(key).or_default().push(record);
                spans.push(Some((b.span.0 as u64, b.span.1 as u64)));
                stations.push(StationRecord {
                    record,
                    name: sname,
                    pos,
                    zone: b.zone.clone(),
                    kind,
                    units: b.units,
                    flood_dir_deg: None,
                    ebb_dir_deg: None,
                    data_source: source.clone(),
                    station_id: record.to_string(),
                    listed: true,
                    detail: StationDetail::Reference {
                        datum_offset: b.datum,
                        meridian_s: b.meridian_s,
                    },
                });
                continue;
            }
            // Subordinate: the next line holds the offsets.
            let save = cur.clone();
            let off_line = match cur.next_line() {
                Some((n, l)) if matches!(l.first(), Some(b'&' | b'^')) => (n, l),
                _ => {
                    cur = save;
                    errs.push(fail(idx, ln, "subordinate station has no offsets line"));
                    continue;
                }
            };
            let sl = match parse_offsets(off_line.1) {
                Ok(v) => v,
                Err(m) => {
                    errs.push(fail(idx, off_line.0, m));
                    continue;
                }
            };
            pending.push((record, sl.ref_name, current, sl.tz));
            spans.push(None);
            stations.push(StationRecord {
                record,
                name: sname,
                pos,
                zone: "UTC".to_string(),
                kind: if current {
                    StationKind::Current
                } else {
                    StationKind::Tide
                },
                units: if current { Units::Knots } else { Units::Metres },
                flood_dir_deg: sl.flood,
                ebb_dir_deg: sl.ebb,
                data_source: source.clone(),
                station_id: record.to_string(),
                listed: true,
                detail: StationDetail::Subordinate(sl.offsets),
            });
        }
        if let Some(ln) = xref_line {
            errs.push(fail(idx, ln, "XREF section has no *END*"));
        }
        // Hidden references, by block index.
        let mut hidden: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
        for (record, ref_name, current, tz) in pending {
            let key = ref_name.to_lowercase();
            let found = lookup(&ref_names, &key, |i| {
                stations.get(i).is_some_and(|s| {
                    matches!(s.detail, StationDetail::Reference { .. })
                        && (s.kind == StationKind::Current) == current
                })
            });
            let mut r = found.and_then(|i| stations.get(i).map(|s| (i, s.zone.clone(), s.units)));
            if r.is_none() {
                // The reference has a HARMONIC block but no IDX line (as
                // OpenCPN, which looks in the HARMONIC file): keep it as a
                // hidden reference station, placed at the first subordinate.
                let bi = lookup(&h.blocks, &key, |i| {
                    h.list
                        .get(i)
                        .is_some_and(|b| b.units.is_current() == current)
                });
                let blk = bi.and_then(|i| h.list.get(i).map(|b| (i, b)));
                let pos = stations.get(record).map(|s| s.pos);
                if let (Some((bi, b)), Some(pos)) = (blk, pos) {
                    let idx_of = *hidden.entry(bi).or_insert_with(|| {
                        let n = stations.len();
                        spans.push(Some((b.span.0 as u64, b.span.1 as u64)));
                        stations.push(StationRecord {
                            record: n,
                            name: b.name.clone(),
                            pos,
                            zone: b.zone.clone(),
                            kind: if b.units.is_current() {
                                StationKind::Current
                            } else {
                                StationKind::Tide
                            },
                            units: b.units,
                            flood_dir_deg: None,
                            ebb_dir_deg: None,
                            data_source: source.clone(),
                            station_id: n.to_string(),
                            listed: false,
                            detail: StationDetail::Reference {
                                datum_offset: b.datum,
                                meridian_s: b.meridian_s,
                            },
                        });
                        n
                    });
                    r = Some((idx_of, b.zone.clone(), b.units));
                }
            }
            if let Some(st) = stations.get_mut(record) {
                if let Some((i, zone, units)) = r {
                    st.zone = zone;
                    st.units = units;
                    if let StationDetail::Subordinate(o) = &mut st.detail {
                        o.reference = i;
                    }
                }
                if let Some(z) = tz.filter(|z| !z.is_empty()) {
                    st.zone = z;
                }
            }
        }
        if stations.is_empty() {
            return Err(TideError::format(
                idx,
                Place::File,
                format!("no usable stations ({} bad lines)", errs.len()),
            ));
        }
        Ok((
            IdxFile {
                harmonic,
                tables: Arc::new(h.tables),
                stations,
                spans,
                n_csts: h.n_csts,
            },
            errs,
        ))
    }

    pub fn stations(&self) -> &[StationRecord] {
        &self.stations
    }

    pub fn tables(&self) -> &Arc<Tables> {
        &self.tables
    }

    /// Harmonic constants of a reference station, read from the file again.
    pub fn constants(&self, record: usize) -> Result<Constants, TideError> {
        let station = self.stations.get(record).ok_or_else(|| {
            TideError::NotFound(format!("record {record} in {}", self.harmonic.display()))
        })?;
        let span = match (&station.detail, self.spans.get(record)) {
            (StationDetail::Reference { .. }, Some(Some(s))) => *s,
            _ => {
                return Err(TideError::InvalidInput(format!(
                    "record {record} in {} is a subordinate station and has no constants",
                    self.harmonic.display()
                )));
            }
        };
        let io = |source| TideError::Io {
            file: self.harmonic.clone(),
            source,
        };
        let mut f = std::fs::File::open(&self.harmonic).map_err(io)?;
        f.seek(SeekFrom::Start(span.0)).map_err(io)?;
        let mut buf = Vec::new();
        f.take(span.1.saturating_sub(span.0))
            .read_to_end(&mut buf)
            .map_err(io)?;
        let mut cur = Cursor::new(&buf);
        let (c, err) = read_constituents(&mut cur, self.n_csts);
        match err {
            None => Ok(c),
            Some((_, msg)) => Err(TideError::format(
                &self.harmonic,
                Place::File,
                format!("record {record}: {msg} (file changed since it was opened?)"),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hhmm_signs() {
        assert_eq!(parse_hhmm("-08:00"), Some(-28800));
        assert_eq!(parse_hhmm("-8:0"), Some(-28800));
        assert_eq!(parse_hhmm("09:00"), Some(32400));
        assert_eq!(parse_hhmm("+01:30"), Some(5400));
        assert_eq!(parse_hhmm("-00:30"), Some(-1800));
        assert_eq!(parse_hhmm("-03:30"), Some(-12600));
        assert_eq!(parse_hhmm("0:0"), Some(0));
        for bad in [
            "", "5", "a:b", "1:60", "99:00", "1:", ":1", "--1:00", "1:2:3",
        ] {
            assert_eq!(parse_hhmm(bad), None, "{bad}");
        }
    }

    #[test]
    fn cursor_lines_and_tokens() {
        let mut c = Cursor::new(b"a b\r\n\n# x\n c\nlast");
        assert_eq!(c.next_token(), Some(&b"a"[..]));
        assert_eq!(c.next_token(), Some(&b"b"[..]));
        assert_eq!(c.next_token(), Some(&b"c"[..]));
        assert_eq!(c.line, 4);
        assert_eq!(c.next_data_line().map(|l| l.0), Some(5));
        assert_eq!(c.next_data_line(), None);
    }
}
