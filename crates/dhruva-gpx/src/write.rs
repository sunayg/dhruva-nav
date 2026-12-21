// SPDX-License-Identifier: GPL-3.0-or-later
//! Streaming GPX 1.1 writer.
//!
//! The writer keeps no items in memory: each call writes at once, so a track
//! of millions of points uses constant memory. Pass a buffered writer
//! (`std::io::BufWriter`) when writing to a file; the writer does not add one.
//!
//! Order is the XSD's: marks, then routes, then tracks. A call out of order
//! returns an `io::Error`. A position that is not finite, or is out of range,
//! returns `InvalidInput` and writes nothing for that item, so the file stays
//! valid. Text that XML 1.0 cannot hold (control characters, U+FFFE, U+FFFF)
//! is dropped.

use crate::model::{GpxPoint, GpxRoute, GpxTrackHead};
use chrono::{DateTime, SecondsFormat, Utc};
use dhruva_core::LatLon;
use std::io::{self, Write};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Marks,
    Routes,
    Tracks,
}

pub struct GpxWriter<W: Write> {
    w: W,
    stage: Stage,
    /// Inside `begin_track` .. `end_track`.
    in_track: bool,
    /// The segment value of the open `<trkseg>`, if one is open.
    segment: Option<u32>,
}

fn bad(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, msg.to_string())
}

/// Whether XML 1.0 can hold this character.
fn xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r')
        || ('\u{20}'..='\u{D7FF}').contains(&c)
        || ('\u{E000}'..='\u{FFFD}').contains(&c)
        || c >= '\u{10000}'
}

/// Escape text for an element or a double-quoted attribute. Characters XML
/// cannot hold are dropped.
fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\r' => out.push_str("&#13;"),
            '\n' => out.push_str("&#10;"),
            '\t' => out.push_str("&#9;"),
            c if xml_char(c) => out.push(c),
            _ => {}
        }
    }
    out
}

fn check_pos(pos: LatLon, what: &str) -> io::Result<()> {
    if !pos.lat.is_finite() || !pos.lon.is_finite() {
        return Err(bad(&format!("{what}: the position is not a number")));
    }
    if !(-90.0..=90.0).contains(&pos.lat) {
        return Err(bad(&format!(
            "{what}: latitude {} is out of range",
            pos.lat
        )));
    }
    if !(-180.0..=180.0).contains(&pos.lon) {
        return Err(bad(&format!(
            "{what}: longitude {} is out of range",
            pos.lon
        )));
    }
    Ok(())
}

fn time_str(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::AutoSi, true)
}

impl<W: Write> GpxWriter<W> {
    /// Writes the XML declaration and the opening `<gpx>` tag.
    pub fn new(mut w: W, creator: &str) -> io::Result<Self> {
        write!(
            w,
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <gpx version=\"1.1\" creator=\"{}\" \
             xmlns=\"http://www.topografix.com/GPX/1/1\" \
             xmlns:opencpn=\"http://www.opencpn.org\">\n",
            esc(creator)
        )?;
        Ok(GpxWriter {
            w,
            stage: Stage::Marks,
            in_track: false,
            segment: None,
        })
    }

    fn open_check(&self, what: &str) -> io::Result<()> {
        if self.in_track {
            return Err(bad(&format!(
                "cannot write {what} inside a track: call end_track first"
            )));
        }
        Ok(())
    }

    /// One `<wpt>`, `<rtept>` or `<trkpt>`-like element with its children.
    fn point(&mut self, tag: &str, p: &GpxPoint) -> io::Result<()> {
        write!(
            self.w,
            "<{tag} lat=\"{:.8}\" lon=\"{:.8}\">",
            p.pos.lat, p.pos.lon
        )?;
        if let Some(t) = p.time {
            write!(self.w, "<time>{}</time>", time_str(t))?;
        }
        for (el, v) in [
            ("name", &p.name),
            ("cmt", &p.cmt),
            ("desc", &p.desc),
            ("sym", &p.sym),
        ] {
            if let Some(v) = v {
                write!(self.w, "<{el}>{}</{el}>", esc(v))?;
            }
        }
        self.guid(p.guid.as_deref())?;
        writeln!(self.w, "</{tag}>")
    }

    fn guid(&mut self, g: Option<&str>) -> io::Result<()> {
        if let Some(g) = g {
            write!(
                self.w,
                "<extensions><opencpn:guid>{}</opencpn:guid></extensions>",
                esc(g)
            )?;
        }
        Ok(())
    }

    pub fn waypoint(&mut self, p: &GpxPoint) -> io::Result<()> {
        self.open_check("a mark")?;
        if self.stage != Stage::Marks {
            return Err(bad("marks must be written before routes and tracks"));
        }
        check_pos(p.pos, "mark")?;
        self.point("wpt", p)
    }

    pub fn route(&mut self, r: &GpxRoute) -> io::Result<()> {
        self.open_check("a route")?;
        if self.stage == Stage::Tracks {
            return Err(bad("routes must be written before tracks"));
        }
        for (i, p) in r.points.iter().enumerate() {
            check_pos(p.pos, &format!("route point {}", i + 1))?;
        }
        self.stage = Stage::Routes;
        write!(self.w, "<rte>")?;
        if let Some(n) = &r.name {
            write!(self.w, "<name>{}</name>", esc(n))?;
        }
        self.guid(r.guid.as_deref())?;
        writeln!(self.w)?;
        for p in &r.points {
            self.point("rtept", p)?;
        }
        writeln!(self.w, "</rte>")
    }

    pub fn begin_track(&mut self, t: &GpxTrackHead) -> io::Result<()> {
        if self.in_track {
            return Err(bad("a track is already open: call end_track first"));
        }
        self.stage = Stage::Tracks;
        self.in_track = true;
        self.segment = None;
        write!(self.w, "<trk>")?;
        if let Some(n) = &t.name {
            write!(self.w, "<name>{}</name>", esc(n))?;
        }
        self.guid(t.guid.as_deref())?;
        writeln!(self.w)
    }

    /// A segment value different from the last one opens a new `<trkseg>`.
    pub fn track_point(
        &mut self,
        segment: u32,
        pos: LatLon,
        time: Option<DateTime<Utc>>,
    ) -> io::Result<()> {
        if !self.in_track {
            return Err(bad(
                "track points must go between begin_track and end_track",
            ));
        }
        check_pos(pos, "track point")?;
        if self.segment != Some(segment) {
            if self.segment.is_some() {
                writeln!(self.w, "</trkseg>")?;
            }
            writeln!(self.w, "<trkseg>")?;
            self.segment = Some(segment);
        }
        write!(
            self.w,
            "<trkpt lat=\"{:.8}\" lon=\"{:.8}\">",
            pos.lat, pos.lon
        )?;
        if let Some(t) = time {
            write!(self.w, "<time>{}</time>", time_str(t))?;
        }
        writeln!(self.w, "</trkpt>")
    }

    pub fn end_track(&mut self) -> io::Result<()> {
        if !self.in_track {
            return Err(bad("end_track without begin_track"));
        }
        if self.segment.take().is_some() {
            writeln!(self.w, "</trkseg>")?;
        }
        self.in_track = false;
        writeln!(self.w, "</trk>")
    }

    /// Writes the closing tag and gives the writer back (flush it yourself).
    pub fn finish(mut self) -> io::Result<W> {
        if self.in_track {
            return Err(bad("a track is still open: call end_track before finish"));
        }
        writeln!(self.w, "</gpx>")?;
        Ok(self.w)
    }
}
