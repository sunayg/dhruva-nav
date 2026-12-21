// SPDX-License-Identifier: GPL-3.0-or-later
//! The streaming reader.
//!
//! How memory stays bounded on a hostile file:
//! - `quick-xml` buffers one whole event (a text node, a tag, a comment, a
//!   processing instruction, a CDATA block, a DOCTYPE) before it returns it,
//!   and `<` and `>` are legal inside most of those. [`Guard`] sits between
//!   the file and `quick-xml` and counts the bytes of each event: `read` resets
//!   the count after every event, and the count may not pass [`MAX_EVENT`].
//!   So one event is at most about 1 MiB plus one input chunk, even in a 1 GB
//!   text node, and the read stops at once (`TooLarge`).
//! - Text kept for a field is cut at `Limits::text_bytes` as it arrives.
//! - `Limits::file_bytes` caps the total bytes read, whatever the source.
//! - Depth is capped (`Limits::depth`) and element names at [`MAX_NAME`], so
//!   the element stack is small.
//! - Items go to the sink as soon as they end; only one route is held.
//! - Problems are capped at [`MAX_PROBLEMS`].

use crate::model::{
    GpxFileError, GpxPoint, GpxRoute, GpxSink, GpxTrackHead, Limits, Problem, ReadSummary, SinkStop,
};
use chrono::{DateTime, NaiveDateTime, Utc};
use dhruva_core::LatLon;
use quick_xml::Reader;
use quick_xml::escape::resolve_predefined_entity;
use quick_xml::events::{BytesStart, Event};
use std::cell::Cell;
use std::io::{self, BufRead, Read};
use std::path::Path;
use std::rc::Rc;

const OPENCPN_NS: &str = "http://www.opencpn.org";
/// Most bytes one XML event (text, tag, comment, CDATA, ...) may use.
const MAX_EVENT: usize = 1 << 20;
/// Longest element name.
const MAX_NAME: usize = 256;
/// Problems listed before the rest are summed up in one line.
const MAX_PROBLEMS: usize = 1000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Trip {
    None,
    FileBytes,
    LongEvent,
    Utf16,
}

/// Sits between the input and `quick-xml`: counts bytes, bounds the bytes of
/// one event, skips a UTF-8 BOM and spots UTF-16.
struct Guard<R: BufRead> {
    inner: R,
    total: u64,
    max_total: u64,
    /// Bytes consumed since `read` last reset it (after each event).
    event_bytes: Rc<Cell<usize>>,
    first: bool,
    trip: Rc<Cell<Trip>>,
}

impl<R: BufRead> Guard<R> {
    fn tripped_error() -> io::Error {
        io::Error::other("read stopped by a limit")
    }
}

impl<R: BufRead> Read for Guard<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let n = {
            let buf = self.fill_buf()?;
            let n = buf.len().min(out.len());
            out[..n].copy_from_slice(&buf[..n]);
            n
        };
        self.consume(n);
        Ok(n)
    }
}

impl<R: BufRead> BufRead for Guard<R> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        if self.trip.get() != Trip::None {
            return Err(Self::tripped_error());
        }
        if self.first {
            self.first = false;
            let head = self.inner.fill_buf()?;
            let utf16 = head.starts_with(&[0xFF, 0xFE])
                || head.starts_with(&[0xFE, 0xFF])
                || (head.len() >= 4 && head[0] == b'<' && head[1] == 0 && head[3] == 0)
                || (head.len() >= 4 && head[0] == 0 && head[1] == b'<' && head[2] == 0);
            if utf16 {
                self.trip.set(Trip::Utf16);
                return Err(Self::tripped_error());
            }
            if head.starts_with(&[0xEF, 0xBB, 0xBF]) {
                self.inner.consume(3);
                self.total += 3;
            }
        }
        self.inner.fill_buf()
    }

    fn consume(&mut self, n: usize) {
        if n == 0 {
            return;
        }
        self.inner.consume(n);
        self.total = self.total.saturating_add(n as u64);
        if self.total > self.max_total {
            self.trip.set(Trip::FileBytes);
        } else {
            let used = self.event_bytes.get().saturating_add(n);
            self.event_bytes.set(used);
            if used > MAX_EVENT {
                self.trip.set(Trip::LongEvent);
            }
        }
    }
}

/// Reads GPX from `r`, giving items to `sink` as they end.
pub fn read<R: BufRead>(
    r: R,
    limits: &Limits,
    sink: &mut impl GpxSink,
) -> Result<ReadSummary, GpxFileError> {
    let trip = Rc::new(Cell::new(Trip::None));
    let event_bytes = Rc::new(Cell::new(0usize));
    let guard = Guard {
        inner: r,
        total: 0,
        max_total: limits.file_bytes,
        event_bytes: event_bytes.clone(),
        first: true,
        trip: trip.clone(),
    };
    let mut reader = Reader::from_reader(guard);
    let mut p = Parser::new(limits, sink);
    let result = drive(&mut reader, &mut p, &trip, &event_bytes, limits);
    p.flush_problem_overflow();
    result
}

fn trip_error(trip: Trip, limits: &Limits) -> Option<GpxFileError> {
    match trip {
        Trip::None => None,
        Trip::FileBytes => Some(too_big_file(limits)),
        Trip::LongEvent => Some(GpxFileError::TooLarge(
            "a text, tag or comment is longer than 1 MiB".into(),
        )),
        Trip::Utf16 => Some(GpxFileError::Utf16),
    }
}

fn drive<R: BufRead, S: GpxSink>(
    reader: &mut Reader<Guard<R>>,
    p: &mut Parser<'_, S>,
    trip: &Cell<Trip>,
    event_bytes: &Cell<usize>,
    limits: &Limits,
) -> Result<ReadSummary, GpxFileError> {
    let mut buf = Vec::new();
    loop {
        buf.clear();
        event_bytes.set(0);
        let read = reader.read_event_into(&mut buf);
        if let Some(e) = trip_error(trip.get(), limits) {
            return Err(e);
        }
        let ev = match read {
            Ok(ev) => ev,
            Err(quick_xml::Error::Io(io)) => return Err(GpxFileError::Io(io.to_string())),
            Err(other) => return p.damaged(other.to_string()),
        };
        match p.event(ev) {
            Ok(Flow::Continue) => {}
            Ok(Flow::Done) => return Ok(ReadSummary { truncated: None }),
            Ok(Flow::Eof) => return p.at_eof(),
            Err(Stop::Fatal(e)) => return Err(e),
            Err(Stop::Damaged(msg)) => return p.damaged(msg),
        }
    }
}

fn too_big_file(limits: &Limits) -> GpxFileError {
    GpxFileError::TooLarge(format!(
        "the file is larger than {} bytes",
        limits.file_bytes
    ))
}

/// Opens `path`, checks its size against the limit, then reads it.
pub fn read_file(
    path: &Path,
    limits: &Limits,
    sink: &mut impl GpxSink,
) -> Result<ReadSummary, GpxFileError> {
    let file = std::fs::File::open(path).map_err(|e| GpxFileError::Io(e.to_string()))?;
    let len = file
        .metadata()
        .map_err(|e| GpxFileError::Io(e.to_string()))?
        .len();
    if len > limits.file_bytes {
        return Err(too_big_file(limits));
    }
    read(io::BufReader::with_capacity(64 * 1024, file), limits, sink)
}

enum Flow {
    Continue,
    Done,
    Eof,
}

enum Stop {
    /// The read fails.
    Fatal(GpxFileError),
    /// The XML is broken here. If items are complete, the file counts as cut.
    Damaged(String),
}

impl From<GpxFileError> for Stop {
    fn from(e: GpxFileError) -> Self {
        Stop::Fatal(e)
    }
}

fn from_sink(s: SinkStop) -> Stop {
    Stop::Fatal(GpxFileError::Stopped(s.0))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Name,
    Time,
    Sym,
    Desc,
    Cmt,
    Guid,
}

impl Field {
    fn word(self) -> &'static str {
        match self {
            Field::Name => "name",
            Field::Time => "time",
            Field::Sym => "symbol",
            Field::Desc => "description",
            Field::Cmt => "comment",
            Field::Guid => "guid",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PtKind {
    Mark,
    RoutePt,
    TrackPt,
}

struct Capture {
    field: Field,
    depth: usize,
    text: String,
    over: bool,
}

struct PointBuild {
    kind: PtKind,
    depth: usize,
    pos: Result<LatLon, String>,
    name: Option<String>,
    time_raw: Option<String>,
    sym: Option<String>,
    desc: Option<String>,
    cmt: Option<String>,
    guid: Option<String>,
}

struct RouteBuild {
    index: usize,
    name: Option<String>,
    guid: Option<String>,
    points: Vec<GpxPoint>,
    seen: usize,
    /// Bytes of point names and ids kept so far.
    text: usize,
    /// The text budget was passed and said so.
    over_budget: bool,
}

struct TrackBuild {
    index: usize,
    name: Option<String>,
    guid: Option<String>,
    started: bool,
    segments: u32,
    seen: usize,
}

struct Decl {
    depth: usize,
    prefix: String,
    opencpn: bool,
}

struct Parser<'a, S: GpxSink> {
    limits: &'a Limits,
    sink: &'a mut S,
    stack: Vec<String>,
    decls: Vec<Decl>,
    seen_root: bool,
    marks: usize,
    routes: usize,
    tracks: usize,
    track_points: usize,
    route: Option<RouteBuild>,
    track: Option<TrackBuild>,
    pt: Option<PointBuild>,
    cap: Option<Capture>,
    last_done: Option<String>,
    problems: usize,
    /// Dropped points among the problems past `MAX_PROBLEMS`.
    dropped_unlisted: usize,
}

/// A short, single-line copy of file text for a problem message.
fn short(s: &str) -> String {
    let mut out: String = s
        .chars()
        .take(40)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if s.chars().count() > 40 {
        out.push('…');
    }
    out
}

fn quoted(name: &Option<String>) -> String {
    match name {
        Some(n) => format!(" \"{}\"", short(n)),
        None => String::new(),
    }
}

fn parse_coord(raw: Option<&str>, what: &str, max: f64) -> Result<f64, String> {
    let Some(raw) = raw else {
        return Err(format!("{what} is missing"));
    };
    let Ok(v) = raw.trim().parse::<f64>() else {
        return Err(format!("{what} \"{}\" is not a number", short(raw)));
    };
    if !v.is_finite() {
        return Err(format!("{what} is not a number"));
    }
    if v < -max || v > max {
        return Err(format!("{what} {v} out of range"));
    }
    Ok(v)
}

fn parse_time(s: &str) -> Option<DateTime<Utc>> {
    let s = s.trim();
    if let Ok(d) = DateTime::parse_from_rfc3339(s) {
        return Some(d.with_timezone(&Utc));
    }
    NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f")
        .ok()
        .map(|n| n.and_utc())
}

fn non_empty(s: &str) -> Option<String> {
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_owned())
    }
}

impl<'a, S: GpxSink> Parser<'a, S> {
    fn new(limits: &'a Limits, sink: &'a mut S) -> Self {
        Parser {
            limits,
            sink,
            stack: Vec::new(),
            decls: Vec::new(),
            seen_root: false,
            marks: 0,
            routes: 0,
            tracks: 0,
            track_points: 0,
            route: None,
            track: None,
            pt: None,
            cap: None,
            last_done: None,
            problems: 0,
            dropped_unlisted: 0,
        }
    }

    fn name_at(&self, i: usize) -> &str {
        self.stack.get(i).map(String::as_str).unwrap_or("")
    }

    /// A note: something was cut or changed, and the item is kept.
    fn problem(&mut self, text: String) {
        self.problem_with(text, 0);
    }

    /// An item or point was dropped.
    fn dropped(&mut self, text: String) {
        self.problem_with(text, 1);
    }

    fn problem_with(&mut self, text: String, skipped: usize) {
        self.problems += 1;
        if self.problems <= MAX_PROBLEMS {
            self.sink.problem(Problem { text, skipped });
        } else {
            self.dropped_unlisted += skipped;
        }
    }

    /// One closing line saying how many problems were not listed.
    fn flush_problem_overflow(&mut self) {
        if self.problems > MAX_PROBLEMS {
            let left_out = self.problems - MAX_PROBLEMS;
            self.sink.problem(Problem {
                text: format!("{left_out} more problems not listed"),
                skipped: self.dropped_unlisted,
            });
        }
    }

    /// Where the current item is, for a problem message.
    fn label(&self) -> String {
        if let Some(pt) = &self.pt {
            return match pt.kind {
                PtKind::Mark => format!("mark {}{}", self.marks, quoted(&pt.name)),
                PtKind::RoutePt => {
                    let (name, seen) = self
                        .route
                        .as_ref()
                        .map(|r| (r.name.clone(), r.seen))
                        .unwrap_or((None, 0));
                    format!("route {}{}, point {}", self.routes, quoted(&name), seen)
                }
                PtKind::TrackPt => {
                    let (name, seen) = self
                        .track
                        .as_ref()
                        .map(|t| (t.name.clone(), t.seen))
                        .unwrap_or((None, 0));
                    format!("track {}{}, point {}", self.tracks, quoted(&name), seen)
                }
            };
        }
        if let Some(r) = &self.route {
            return format!("route {}{}", self.routes, quoted(&r.name));
        }
        if let Some(t) = &self.track {
            return format!("track {}{}", self.tracks, quoted(&t.name));
        }
        "file".into()
    }

    fn event(&mut self, ev: Event<'_>) -> Result<Flow, Stop> {
        match ev {
            Event::Start(e) => {
                self.start(&e)?;
                Ok(Flow::Continue)
            }
            Event::Empty(e) => {
                self.start(&e)?;
                self.end()?;
                Ok(self.after_end())
            }
            Event::End(_) => {
                self.end()?;
                Ok(self.after_end())
            }
            Event::Text(t) => {
                if self.stack.is_empty() {
                    if !t.iter().all(u8::is_ascii_whitespace) {
                        return Err(
                            GpxFileError::NotXml("text before the first element".into()).into()
                        );
                    }
                } else if self.capturing() {
                    let s = t
                        .decode()
                        .map_err(|e| Stop::Damaged(format!("bad text: {e}")))?;
                    self.push_text(&s);
                }
                Ok(Flow::Continue)
            }
            Event::CData(t) => {
                if self.stack.is_empty() {
                    return Err(GpxFileError::NotXml("text before the first element".into()).into());
                }
                if self.capturing() {
                    let s = t
                        .decode()
                        .map_err(|e| Stop::Damaged(format!("bad text: {e}")))?;
                    self.push_text(&s);
                }
                Ok(Flow::Continue)
            }
            Event::GeneralRef(r) => {
                if self.stack.is_empty() {
                    return Err(GpxFileError::NotXml("text before the first element".into()).into());
                }
                let mut tmp = [0u8; 4];
                let piece: String = match r.resolve_char_ref() {
                    Ok(Some(ch)) => ch.encode_utf8(&mut tmp).to_owned(),
                    Ok(None) => {
                        let name = r
                            .decode()
                            .map_err(|e| Stop::Damaged(format!("bad entity: {e}")))?;
                        match resolve_predefined_entity(&name) {
                            Some(s) => s.to_owned(),
                            None => {
                                return Err(GpxFileError::Malformed(format!(
                                    "unknown entity &{};",
                                    short(&name)
                                ))
                                .into());
                            }
                        }
                    }
                    Err(e) => {
                        return Err(GpxFileError::Malformed(format!(
                            "bad character reference: {e}"
                        ))
                        .into());
                    }
                };
                if self.capturing() {
                    self.push_text(&piece);
                }
                Ok(Flow::Continue)
            }
            Event::DocType(_) => Err(GpxFileError::Doctype.into()),
            Event::Decl(_) | Event::PI(_) | Event::Comment(_) => Ok(Flow::Continue),
            Event::Eof => Ok(Flow::Eof),
        }
    }

    fn after_end(&self) -> Flow {
        if self.seen_root && self.stack.is_empty() {
            Flow::Done
        } else {
            Flow::Continue
        }
    }

    fn capturing(&self) -> bool {
        self.cap
            .as_ref()
            .is_some_and(|c| c.depth == self.stack.len() && !c.over)
    }

    fn push_text(&mut self, s: &str) {
        let max = self.limits.text_bytes;
        let Some(cap) = self.cap.as_mut() else {
            return;
        };
        let room = max.saturating_sub(cap.text.len());
        if s.len() <= room {
            cap.text.push_str(s);
        } else {
            let mut cut = room;
            while cut > 0 && !s.is_char_boundary(cut) {
                cut -= 1;
            }
            cap.text.push_str(&s[..cut]);
            cap.over = true;
        }
    }

    fn is_opencpn(&self, prefix: &str) -> bool {
        match self.decls.iter().rev().find(|d| d.prefix == prefix) {
            Some(d) => d.opencpn,
            None => prefix == "opencpn",
        }
    }

    fn start(&mut self, e: &BytesStart<'_>) -> Result<(), Stop> {
        let depth = self.stack.len() + 1;
        if depth > self.limits.depth {
            return Err(GpxFileError::Malformed(format!(
                "elements are nested more than {} deep",
                self.limits.depth
            ))
            .into());
        }
        let qn = e.name();
        let (local, prefix) = qn.decompose();
        if local.as_ref().len() > MAX_NAME {
            return Err(Stop::Damaged("an element name is too long".into()));
        }
        let local = std::str::from_utf8(local.as_ref())
            .map_err(|_| Stop::Damaged("an element name is not UTF-8".into()))?
            .to_owned();
        let prefix = match prefix {
            Some(p) => std::str::from_utf8(p.as_ref())
                .map_err(|_| Stop::Damaged("an element name is not UTF-8".into()))?
                .to_owned(),
            None => String::new(),
        };

        let mut lat: Option<String> = None;
        let mut lon: Option<String> = None;
        let mut decls: Vec<Decl> = Vec::new();
        for a in e.attributes() {
            let a = a.map_err(|e| Stop::Damaged(format!("bad attribute: {e}")))?;
            let key = a.key.as_ref();
            let is_lat = key == b"lat";
            let is_lon = key == b"lon";
            let decl_prefix = if key == b"xmlns" {
                Some("")
            } else if key.starts_with(b"xmlns:") && key.len() <= MAX_NAME {
                std::str::from_utf8(&key[6..]).ok()
            } else {
                None
            };
            if !(is_lat || is_lon || decl_prefix.is_some()) {
                continue;
            }
            let value = a
                .unescape_value()
                .map_err(|e| GpxFileError::Malformed(format!("bad attribute value: {e}")))?;
            if is_lat {
                lat = Some(value.into_owned());
            } else if is_lon {
                lon = Some(value.into_owned());
            } else if let Some(p) = decl_prefix {
                decls.push(Decl {
                    depth,
                    prefix: p.to_owned(),
                    opencpn: value == OPENCPN_NS,
                });
            }
        }
        self.stack.push(local.clone());
        self.decls.extend(decls);
        let opencpn = self.is_opencpn(&prefix);

        match depth {
            1 => {
                if local != "gpx" {
                    return Err(GpxFileError::NotGpx.into());
                }
                self.seen_root = true;
            }
            2 => match local.as_str() {
                "wpt" => self.begin_mark(depth, lat, lon)?,
                "rte" => self.begin_route()?,
                "trk" => self.begin_track(),
                _ => {}
            },
            3 => {
                if self.name_at(1) == "rte" && local == "rtept" {
                    self.begin_route_point(depth, lat, lon)?;
                } else if self.name_at(1) == "trk"
                    && local == "trkseg"
                    && let Some(t) = self.track.as_mut()
                {
                    t.segments = t.segments.saturating_add(1);
                }
            }
            4 if self.name_at(1) == "trk" && self.name_at(2) == "trkseg" && local == "trkpt" => {
                self.begin_track_point(depth, lat, lon)?;
            }
            _ => {}
        }
        self.maybe_capture(&local, opencpn, depth);
        Ok(())
    }

    fn new_point(
        kind: PtKind,
        depth: usize,
        lat: Option<String>,
        lon: Option<String>,
    ) -> PointBuild {
        let pos = parse_coord(lat.as_deref(), "latitude", 90.0).and_then(|la| {
            parse_coord(lon.as_deref(), "longitude", 180.0).map(|lo| LatLon {
                lat: la,
                lon: if lo == 180.0 { -180.0 } else { lo },
            })
        });
        PointBuild {
            kind,
            depth,
            pos,
            name: None,
            time_raw: None,
            sym: None,
            desc: None,
            cmt: None,
            guid: None,
        }
    }

    fn begin_mark(
        &mut self,
        depth: usize,
        lat: Option<String>,
        lon: Option<String>,
    ) -> Result<(), Stop> {
        self.marks += 1;
        if self.marks > self.limits.marks {
            return Err(GpxFileError::TooLarge(format!(
                "the file has more than {} marks",
                self.limits.marks
            ))
            .into());
        }
        self.pt = Some(Self::new_point(PtKind::Mark, depth, lat, lon));
        Ok(())
    }

    fn begin_route(&mut self) -> Result<(), Stop> {
        self.routes += 1;
        if self.routes > self.limits.routes {
            return Err(GpxFileError::TooLarge(format!(
                "the file has more than {} routes",
                self.limits.routes
            ))
            .into());
        }
        self.route = Some(RouteBuild {
            index: self.routes - 1,
            name: None,
            guid: None,
            points: Vec::new(),
            seen: 0,
            text: 0,
            over_budget: false,
        });
        Ok(())
    }

    fn begin_route_point(
        &mut self,
        depth: usize,
        lat: Option<String>,
        lon: Option<String>,
    ) -> Result<(), Stop> {
        let limit = self.limits.route_points;
        let routes = self.routes;
        if let Some(r) = self.route.as_mut() {
            r.seen += 1;
            if r.seen > limit {
                return Err(GpxFileError::TooLarge(format!(
                    "route {routes} has more than {limit} points"
                ))
                .into());
            }
        }
        self.pt = Some(Self::new_point(PtKind::RoutePt, depth, lat, lon));
        Ok(())
    }

    fn begin_track(&mut self) {
        self.tracks += 1;
        self.track = Some(TrackBuild {
            index: self.tracks - 1,
            name: None,
            guid: None,
            started: false,
            segments: 0,
            seen: 0,
        });
    }

    fn begin_track_point(
        &mut self,
        depth: usize,
        lat: Option<String>,
        lon: Option<String>,
    ) -> Result<(), Stop> {
        self.track_points += 1;
        if self.track_points > self.limits.track_points {
            return Err(GpxFileError::TooLarge(format!(
                "the file has more than {} track points",
                self.limits.track_points
            ))
            .into());
        }
        if let Some(t) = self.track.as_mut() {
            t.seen += 1;
        }
        self.pt = Some(Self::new_point(PtKind::TrackPt, depth, lat, lon));
        Ok(())
    }

    /// Starts collecting text if this element is a field of the current item.
    fn maybe_capture(&mut self, local: &str, opencpn: bool, depth: usize) {
        if self.cap.is_some() {
            return;
        }
        let (holder_depth, is_point) = if let Some(pt) = &self.pt {
            (pt.depth, true)
        } else if self.route.is_some() || self.track.is_some() {
            (2, false)
        } else {
            return;
        };
        let route_pt = self
            .pt
            .as_ref()
            .is_some_and(|p| matches!(p.kind, PtKind::RoutePt));
        let field = if depth == holder_depth + 1 {
            match local {
                "name" => Some(Field::Name),
                "time" if is_point => Some(Field::Time),
                // Route points keep no symbol or note (they are dropped
                // later anyway), so they are never captured.
                "sym" if is_point && !route_pt => Some(Field::Sym),
                "desc" if is_point && !route_pt => Some(Field::Desc),
                "cmt" if is_point && !route_pt => Some(Field::Cmt),
                "guid" if opencpn => Some(Field::Guid),
                _ => None,
            }
        } else if depth == holder_depth + 2
            && local == "guid"
            && opencpn
            && self.name_at(depth - 2) == "extensions"
        {
            Some(Field::Guid)
        } else {
            None
        };
        if let Some(field) = field {
            self.cap = Some(Capture {
                field,
                depth,
                text: String::new(),
                over: false,
            });
        }
    }

    fn end(&mut self) -> Result<(), Stop> {
        let depth = self.stack.len();
        if depth == 0 {
            return Err(Stop::Damaged("an end tag with nothing open".into()));
        }
        if self.cap.as_ref().is_some_and(|c| c.depth == depth) {
            self.finish_field();
        }
        let local = self.name_at(depth - 1).to_owned();
        if self.pt.as_ref().is_some_and(|p| p.depth == depth) {
            self.finish_point()?;
        } else if depth == 2 && local == "rte" && self.route.is_some() {
            self.finish_route()?;
        } else if depth == 2 && local == "trk" && self.track.is_some() {
            self.finish_track()?;
        }
        self.stack.pop();
        while self.decls.last().is_some_and(|d| d.depth >= depth) {
            self.decls.pop();
        }
        Ok(())
    }

    fn finish_field(&mut self) {
        let Some(cap) = self.cap.take() else {
            return;
        };
        if cap.over {
            let msg = format!(
                "{}: {} is longer than {} bytes, cut",
                self.label(),
                cap.field.word(),
                self.limits.text_bytes
            );
            self.problem(msg);
        }
        let value = non_empty(&cap.text);
        if let Some(pt) = self.pt.as_mut() {
            match cap.field {
                Field::Name => pt.name = value,
                Field::Time => pt.time_raw = value,
                Field::Sym => pt.sym = value,
                Field::Desc => pt.desc = value,
                Field::Cmt => pt.cmt = value,
                Field::Guid => pt.guid = value,
            }
        } else if let Some(r) = self.route.as_mut() {
            match cap.field {
                Field::Name => r.name = value,
                Field::Guid => r.guid = value,
                _ => {}
            }
        } else if let Some(t) = self.track.as_mut() {
            if t.started {
                // The head was already given to the sink with the first point.
                if value.is_some() && matches!(cap.field, Field::Name | Field::Guid) {
                    let msg = format!(
                        "{}: {} comes after the first point and is ignored",
                        self.label(),
                        cap.field.word()
                    );
                    self.problem(msg);
                }
            } else {
                match cap.field {
                    Field::Name => t.name = value,
                    Field::Guid => t.guid = value,
                    _ => {}
                }
            }
        }
    }

    fn finish_point(&mut self) -> Result<(), Stop> {
        let label = self.label();
        let Some(pt) = self.pt.take() else {
            return Ok(());
        };
        let pos = match pt.pos {
            Ok(p) => p,
            Err(reason) => {
                self.dropped(format!("{label}: {reason}"));
                return Ok(());
            }
        };
        let time = match pt.time_raw.as_deref() {
            Some(raw) => {
                let t = parse_time(raw);
                if t.is_none() {
                    self.problem(format!(
                        "{label}: time \"{}\" not understood, dropped",
                        short(raw)
                    ));
                }
                t
            }
            None => None,
        };
        match pt.kind {
            PtKind::Mark => {
                let p = GpxPoint {
                    pos,
                    name: pt.name,
                    time,
                    sym: pt.sym,
                    desc: pt.desc,
                    cmt: pt.cmt,
                    guid: pt.guid,
                };
                self.sink.waypoint(self.marks - 1, p).map_err(from_sink)?;
                self.last_done = Some(format!("mark {}", self.marks));
            }
            PtKind::RoutePt => {
                let budget = self.limits.route_text_bytes;
                let label = self.label();
                let mut note = None;
                if let Some(r) = self.route.as_mut() {
                    let (mut name, mut guid) = (pt.name, pt.guid);
                    let len =
                        name.as_ref().map_or(0, String::len) + guid.as_ref().map_or(0, String::len);
                    if r.text + len > budget {
                        name = None;
                        guid = None;
                        if !r.over_budget {
                            r.over_budget = true;
                            note = Some(format!(
                                "{label}: too much text in point names, later names dropped"
                            ));
                        }
                    } else {
                        r.text += len;
                    }
                    r.points.push(GpxPoint {
                        pos,
                        name,
                        time,
                        sym: None,
                        desc: None,
                        cmt: None,
                        guid,
                    });
                }
                if let Some(n) = note {
                    self.problem(n);
                }
            }
            PtKind::TrackPt => {
                self.ensure_track_started()?;
                let segment = self
                    .track
                    .as_ref()
                    .map_or(0, |t| t.segments.saturating_sub(1));
                self.sink
                    .track_point(segment, pos, time)
                    .map_err(from_sink)?;
            }
        }
        Ok(())
    }

    fn ensure_track_started(&mut self) -> Result<(), Stop> {
        if let Some(t) = self.track.as_mut()
            && !t.started
        {
            t.started = true;
            let head = GpxTrackHead {
                name: t.name.clone(),
                guid: t.guid.clone(),
            };
            let index = t.index;
            self.sink.track_start(index, head).map_err(from_sink)?;
        }
        Ok(())
    }

    fn finish_route(&mut self) -> Result<(), Stop> {
        if let Some(r) = self.route.take() {
            let route = GpxRoute {
                name: r.name,
                guid: r.guid,
                points: r.points,
            };
            self.sink.route(r.index, route).map_err(from_sink)?;
            self.last_done = Some(format!("route {}", self.routes));
        }
        Ok(())
    }

    fn finish_track(&mut self) -> Result<(), Stop> {
        self.ensure_track_started()?;
        self.track = None;
        self.sink.track_end().map_err(from_sink)?;
        self.last_done = Some(format!("track {}", self.tracks));
        Ok(())
    }

    fn at_eof(&mut self) -> Result<ReadSummary, GpxFileError> {
        if !self.seen_root {
            return Err(GpxFileError::NotXml("the file has no XML element".into()));
        }
        self.damaged("the file ends inside an element".into())
    }

    /// The XML broke. Complete items before the break are kept and the file
    /// counts as cut; if there are none, the whole file fails.
    fn damaged(&mut self, msg: String) -> Result<ReadSummary, GpxFileError> {
        if !self.seen_root {
            return Err(GpxFileError::NotXml(msg));
        }
        let in_track = self.track.as_ref().is_some_and(|t| t.started);
        if in_track {
            let n = self.tracks;
            self.track = None;
            self.sink
                .track_end()
                .map_err(|s| GpxFileError::Stopped(s.0))?;
            return Ok(ReadSummary {
                truncated: Some(format!("file ends early in track {n}")),
            });
        }
        match &self.last_done {
            Some(done) => Ok(ReadSummary {
                truncated: Some(format!("file ends early after {done}")),
            }),
            None => Err(GpxFileError::Malformed(msg)),
        }
    }
}
