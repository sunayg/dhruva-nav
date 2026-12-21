// SPDX-License-Identifier: GPL-3.0-or-later
// Ported from OpenCPN s52plib.cpp (GPLv2+), Copyright (C) David S. Register

//! S-52 HPGL line styles and patterns, parsed once into strokes and fills.

/// One HPGL drawing in HPGL units (0.01 mm), y down, as written.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HpglDrawing {
    pub strokes: Vec<HpglStroke>,
    pub fills: Vec<HpglFill>,
}

/// A polyline. One point is a dot (`PD` with no arguments): drawn 1 px
/// long, screen-horizontal.
#[derive(Clone, Debug, PartialEq)]
pub struct HpglStroke {
    pub colour: usize,
    pub width_units: f32,
    pub points: Vec<[f32; 2]>,
}

/// A filled polygon (`PM0 … PM2; FP`, or a `CI` inside `PM`). `alpha` from `ST`.
#[derive(Clone, Debug, PartialEq)]
pub struct HpglFill {
    pub colour: usize,
    pub alpha: u8,
    pub ring: Vec<[f32; 2]>,
}

/// Most points one drawing may hold, strokes and fills together. The real
/// styles have under 200; this stops a hostile file from growing memory.
const MAX_POINTS: usize = 65_536;

/// Largest coordinate or radius taken (HPGL units); keeps every f32 finite.
const MAX_UNITS: f64 = 1.0e9;

/// Circle outline step, degrees (the design's "at most 10°").
const CIRCLE_STEP_DEG: f32 = 10.0;

/// The fill opacity before any `ST` (`s52plib.cpp` initialises it to 255).
const OPAQUE: u8 = 255;

impl HpglDrawing {
    /// Parses HPGL, a port of `RenderFromHPGL::Render`
    /// (`s52plib.cpp:12213-12339`) that records the drawing instead of
    /// painting it. `pens` are the colour reference's letters; an unknown
    /// letter, or no `SP` at all, is the first colour (`findColorNameInRef`,
    /// `s52plib.cpp:11928-11934`). Never panics; a bad command is logged and
    /// skipped; the output is bounded.
    pub fn parse(hpgl: &str, pens: &[char]) -> HpglDrawing {
        Self::parse_named(hpgl, pens, "")
    }

    /// As [`HpglDrawing::parse`]; `name` (a line style or pattern) is put
    /// in every warning.
    pub fn parse_named(hpgl: &str, pens: &[char], name: &str) -> HpglDrawing {
        Self::parse_counting(hpgl, pens, name).0
    }

    /// Parses and also returns how many warnings were logged.
    fn parse_counting(hpgl: &str, pens: &[char], name: &str) -> (HpglDrawing, usize) {
        let mut p = Parser {
            pens,
            name,
            warnings: 0,
            out: HpglDrawing::default(),
            pos: [0.0, 0.0],
            colour: 0,
            width_units: 1.0, // s52plib.cpp:12226
            alpha: OPAQUE,
            stroke: None,
            polygon: None,
            pending: None,
            points: 0,
        };
        for token in hpgl.split(';') {
            if p.points >= MAX_POINTS {
                p.warn(format_args!(
                    "more than {MAX_POINTS} points; the rest is dropped"
                ));
                break;
            }
            p.command(token.trim());
        }
        p.finish_stroke();
        (p.out, p.warnings)
    }

    /// Smallest box holding every point (circles included), or None if empty.
    pub fn bbox_units(&self) -> Option<[f32; 4]> {
        let mut pts = self
            .strokes
            .iter()
            .flat_map(|s| s.points.iter())
            .chain(self.fills.iter().flat_map(|f| f.ring.iter()));
        let first = pts.next()?;
        let mut b = [first[0], first[1], first[0], first[1]];
        for q in pts {
            b[0] = b[0].min(q[0]);
            b[1] = b[1].min(q[1]);
            b[2] = b[2].max(q[0]);
            b[3] = b[3].max(q[1]);
        }
        Some(b)
    }
}

/// "ACHMGDBCHBLK" → [('A',"CHMGD"),('B',"CHBLK")]; groups of 6 (a pen
/// letter and a colour token); a short tail is dropped.
pub fn parse_colour_ref(s: &str) -> Vec<(char, String)> {
    let chars: Vec<char> = s.chars().collect();
    chars
        .as_chunks::<6>()
        .0
        .iter()
        .map(|g| (g[0], g[1..].iter().collect()))
        .collect()
}

struct Parser<'a> {
    pens: &'a [char],
    name: &'a str,
    warnings: usize,
    out: HpglDrawing,
    /// The current point (`lineStart`).
    pos: [f32; 2],
    colour: usize,
    width_units: f32,
    alpha: u8,
    /// The polyline being drawn with `PD`.
    stroke: Option<Vec<[f32; 2]>>,
    /// Inside `PM0 … PM2`: the polygon so far.
    polygon: Option<Vec<[f32; 2]>>,
    /// A finished polygon (`PM2`) waiting for `FP`.
    pending: Option<Vec<[f32; 2]>>,
    points: usize,
}

impl Parser<'_> {
    fn warn(&mut self, msg: std::fmt::Arguments<'_>) {
        self.warnings += 1;
        log::warn!("HPGL {}: {msg}", self.name);
    }

    fn command(&mut self, token: &str) {
        if token.is_empty() {
            return;
        }
        // Two characters, however wide (a char boundary, never a byte index).
        let split = token.char_indices().nth(2).map_or(token.len(), |(i, _)| i);
        let (cmd, args) = token.split_at(split);
        let args = args.trim();

        if self.polygon.is_some() {
            // s52plib.cpp:12296-12330: inside PM only PD, CI and the closing
            // PM count; AA is not implemented; everything else is ignored.
            match cmd {
                "PD" => {
                    let pts = parse_points(args);
                    if let Some(poly) = self.polygon.as_mut() {
                        self.points += pts.len();
                        poly.extend(pts);
                    }
                }
                "CI" => match parse_num(args) {
                    Some(r) if r > 0.0 => {
                        let ring = circle(self.pos, r, false);
                        self.fill(ring);
                    }
                    _ => self.warn(format_args!("bad CI {args:?}")),
                },
                "PM" => self.polygon_ends(),
                "AA" => self.warn(format_args!("AA is not implemented")),
                _ => {}
            }
            return;
        }

        match cmd {
            "SP" => {
                self.finish_stroke();
                let letter = args.chars().next();
                self.colour = letter
                    .and_then(|c| self.pens.iter().position(|p| *p == c))
                    .unwrap_or(0);
            }
            "SW" => match parse_num(args) {
                Some(w) if w > 0.0 => {
                    self.finish_stroke();
                    self.width_units = w;
                }
                _ => self.warn(format_args!("bad SW {args:?}")),
            },
            "ST" => match parse_num(args) {
                // s52plib.cpp:12249-12251.
                Some(n) => self.alpha = ((4.0 - n) * 64.0).clamp(0.0, 255.0) as u8,
                None => self.warn(format_args!("bad ST {args:?}")),
            },
            "PU" => {
                self.finish_stroke();
                // Deliberate departure: several pairs are read and the last
                // wins (OpenCPN's ParsePoint reads one). No shipped HPGL has them.
                match parse_points(args).last() {
                    Some(p) => self.pos = *p,
                    None => self.warn(format_args!("bad PU {args:?}")),
                }
            }
            "PD" => {
                if args.is_empty() {
                    // Deliberate departure from s52plib.cpp:12265-12268: the dot is
                    // one point, not a 1-unit line; no shipped HPGL needs the difference.
                    // A dot (s52plib.cpp:12265-12267): one point, drawn 1 px
                    // long by the painter.
                    self.finish_stroke();
                    self.stroke = Some(vec![self.pos]);
                    self.points += 1;
                    self.finish_stroke();
                    return;
                }
                let pts = parse_points(args);
                if pts.is_empty() {
                    self.warn(format_args!("bad PD {args:?}"));
                    return;
                }
                self.points += pts.len();
                let stroke = self.stroke.get_or_insert_with(|| vec![self.pos]);
                stroke.extend_from_slice(&pts);
                if let Some(last) = pts.last() {
                    self.pos = *last;
                }
            }
            "CI" => {
                self.finish_stroke();
                match parse_num(args) {
                    Some(r) if r > 0.0 => {
                        let ring = circle(self.pos, r, true);
                        self.points += ring.len();
                        self.out.strokes.push(HpglStroke {
                            colour: self.colour,
                            width_units: self.width_units,
                            points: ring,
                        });
                    }
                    _ => self.warn(format_args!("bad CI {args:?}")),
                }
            }
            "PM" => {
                self.finish_stroke();
                if args == "0" {
                    // s52plib.cpp:12286-12290: the polygon starts at the
                    // current point.
                    self.pending = None;
                    self.polygon = Some(vec![self.pos]);
                }
            }
            "FP" => {
                self.finish_stroke();
                match self.pending.take() {
                    Some(ring) if ring.len() >= 3 => self.fill(ring),
                    // A PM body of only CI (PLNRTE03) leaves just the start
                    // point; its circle was filled already.
                    Some(_) => {}
                    None => self.warn(format_args!("FP with no polygon")),
                }
            }
            _ => {}
        }
    }

    /// `PM2`: the polygon is complete; the `FP` that follows fills it.
    /// OpenCPN reads the polygon only at `FP` (`s52plib.cpp:12333-12336`).
    /// A `PM0` with no `PM2` is never filled.
    fn polygon_ends(&mut self) {
        self.pending = self.polygon.take();
    }

    fn fill(&mut self, ring: Vec<[f32; 2]>) {
        self.points += ring.len();
        self.out.fills.push(HpglFill {
            colour: self.colour,
            alpha: self.alpha,
            ring,
        });
    }

    fn finish_stroke(&mut self) {
        if let Some(points) = self.stroke.take() {
            self.out.strokes.push(HpglStroke {
                colour: self.colour,
                width_units: self.width_units,
                points,
            });
        }
    }
}

/// Reads a finite number, clamped to ±[`MAX_UNITS`].
fn parse_num(s: &str) -> Option<f32> {
    let s = s.trim();
    let v = s
        .parse::<i64>()
        .map(|i| i as f64)
        .or_else(|_| s.parse::<f64>())
        .ok()?;
    v.is_finite().then(|| v.clamp(-MAX_UNITS, MAX_UNITS) as f32)
}

/// "x,y,x,y": the pairs that parse; an odd tail or a bad pair is dropped.
fn parse_points(args: &str) -> Vec<[f32; 2]> {
    let mut out = Vec::new();
    let mut it = args.split(',');
    while let (Some(x), Some(y)) = (it.next(), it.next()) {
        if let (Some(x), Some(y)) = (parse_num(x), parse_num(y)) {
            out.push([x, y]);
        }
    }
    out
}

/// A circle about `c` in steps of at most [`CIRCLE_STEP_DEG`]; `closed`
/// repeats the first point at the end.
fn circle(c: [f32; 2], r: f32, closed: bool) -> Vec<[f32; 2]> {
    let steps = (360.0 / CIRCLE_STEP_DEG).ceil() as usize;
    let mut pts: Vec<[f32; 2]> = (0..steps)
        .map(|i| {
            let a = (i as f32 * 360.0 / steps as f32).to_radians();
            [c[0] + r * a.cos(), c[1] + r * a.sin()]
        })
        .collect();
    if closed && let Some(first) = pts.first().copied() {
        pts.push(first);
    }
    pts
}

#[cfg(test)]
mod tests {
    use super::*;

    const PENS: [char; 2] = ['A', 'B'];

    fn finite(d: &HpglDrawing) -> bool {
        d.strokes
            .iter()
            .all(|s| s.width_units.is_finite() && s.points.iter().flatten().all(|v| v.is_finite()))
            && d.fills
                .iter()
                .all(|f| f.ring.iter().flatten().all(|v| v.is_finite()))
    }

    #[test]
    fn parses_lines_and_pens() {
        let d = HpglDrawing::parse("SPA;SW2;PU0,0;PD100,0,100,50;SPB;SW1;PU5,5;PD7,9;", &PENS);
        assert_eq!(d.strokes.len(), 2);
        assert_eq!(d.strokes[0].colour, 0);
        assert_eq!(d.strokes[0].width_units, 2.0);
        assert_eq!(
            d.strokes[0].points,
            vec![[0.0, 0.0], [100.0, 0.0], [100.0, 50.0]]
        );
        assert_eq!(d.strokes[1].colour, 1);
        assert_eq!(d.strokes[1].width_units, 1.0);
        assert_eq!(d.strokes[1].points, vec![[5.0, 5.0], [7.0, 9.0]]);
        assert_eq!(d.bbox_units(), Some([0.0, 0.0, 100.0, 50.0]));
    }

    #[test]
    fn pd_without_args_is_a_dot() {
        // DRGARE01's HPGL.
        let d = HpglDrawing::parse("SPD;SW1;PU1500,1300;PD;PU1700,1500;PD;", &['D']);
        assert_eq!(d.strokes.len(), 2);
        assert_eq!(d.strokes[0].points, vec![[1500.0, 1300.0]]);
        assert_eq!(d.strokes[1].points, vec![[1700.0, 1500.0]]);
    }

    #[test]
    fn backslash_pen() {
        // DIAMOND1: colour ref `\DEPCN`.
        let refs = parse_colour_ref("\\DEPCN");
        assert_eq!(refs, vec![('\\', "DEPCN".to_string())]);
        let pens: Vec<char> = refs.iter().map(|r| r.0).collect();
        let d = HpglDrawing::parse(
            "SP\\;SW1;PU1125,93;PD3375,4406;PU1125,4406;PD3375,93;",
            &pens,
        );
        assert_eq!(d.strokes.len(), 2);
        assert!(d.strokes.iter().all(|s| s.colour == 0));
    }

    #[test]
    fn circle_outline() {
        let d = HpglDrawing::parse("SPA;PU750,600;CI150;", &PENS);
        assert_eq!(d.strokes.len(), 1);
        let pts = &d.strokes[0].points;
        assert!(pts.len() >= 36);
        assert_eq!(pts.first(), pts.last(), "closed");
        for p in pts {
            let r = ((p[0] - 750.0).powi(2) + (p[1] - 600.0).powi(2)).sqrt();
            assert!((r - 150.0).abs() <= 1.0, "radius {r}");
        }
    }

    #[test]
    fn pm_fp_fills_with_alpha() {
        let d = HpglDrawing::parse("SPA;ST2;PU0,0;PM0;PD100,0,100,100,0,100;PM2;FP;", &PENS);
        assert_eq!(d.fills.len(), 1);
        assert_eq!(d.fills[0].alpha, 128);
        assert_eq!(d.fills[0].ring.len(), 4);
        // PLNRTE03: a circle inside PM, ST0 = opaque.
        let lib = crate::Library::builtin();
        let l = lib.line_style("PLNRTE03").expect("PLNRTE03");
        let d = HpglDrawing::parse(&l.hpgl, &['A']);
        assert!(!d.fills.is_empty());
        assert_eq!(d.fills[0].alpha, 255);
    }

    #[test]
    fn plnrte03_logs_no_warning() {
        // `PM0;CI86;PM2;FP`: the circle is filled inside PM; FP has nothing
        // more to fill and is not an error.
        let lib = crate::Library::builtin();
        let l = lib.line_style("PLNRTE03").expect("PLNRTE03");
        let (d, warnings) = HpglDrawing::parse_counting(&l.hpgl, &['A'], "PLNRTE03");
        assert_eq!(d.fills.len(), 1);
        assert_eq!(warnings, 0);
        // Every shipped style and pattern parses without a warning.
        for l in lib.line_styles() {
            let pens: Vec<char> = parse_colour_ref(&l.colour_ref)
                .iter()
                .map(|r| r.0)
                .collect();
            assert_eq!(
                HpglDrawing::parse_counting(&l.hpgl, &pens, &l.name).1,
                0,
                "{}",
                l.name
            );
        }
        for p in lib.patterns() {
            let pens: Vec<char> = parse_colour_ref(&p.colour_ref)
                .iter()
                .map(|r| r.0)
                .collect();
            assert_eq!(
                HpglDrawing::parse_counting(&p.hpgl, &pens, &p.name).1,
                0,
                "{}",
                p.name
            );
        }
    }

    #[test]
    fn unknown_pen_is_first_colour() {
        let d = HpglDrawing::parse("SPZ;PU0,0;PD5,5;", &PENS);
        assert_eq!(d.strokes[0].colour, 0);
        let d = HpglDrawing::parse("PU0,0;PD5,5;", &PENS);
        assert_eq!(d.strokes[0].colour, 0, "no SP");
    }

    #[test]
    fn colour_ref_groups() {
        assert_eq!(
            parse_colour_ref("ACHMGDBCHBLK"),
            vec![('A', "CHMGD".to_string()), ('B', "CHBLK".to_string())]
        );
        assert_eq!(parse_colour_ref("ACHMGDBCH").len(), 1);
        assert!(parse_colour_ref("").is_empty());
    }

    #[test]
    fn bad_hpgl_never_panics() {
        let many = "PD1,1;".repeat(10_000);
        let cases = [
            "PD1,",
            "PU,",
            "SW-5",
            "CI",
            "PM0;PD1,2",
            "FP",
            "PM0;CI",
            "PM2;PM2;FP",
            "CI99999999999999999999",
            "PU1e400,5;PD1,1",
            "PD1,2,3",
            "SP",
            ";;;",
            "Ünï;PD→,é;PU1,2;日本語;PD3,4",
            "S",
            "ST",
            "SWnan;PU0,0;PD1,1",
            many.as_str(),
        ];
        for c in cases {
            let d = HpglDrawing::parse(c, &PENS);
            assert!(finite(&d), "{c:?}");
            let _ = d.bbox_units();
        }
        // Bounded output.
        let d = HpglDrawing::parse(&"PU0,0;CI100;".repeat(100_000), &PENS);
        let n: usize = d.strokes.iter().map(|s| s.points.len()).sum();
        assert!(n <= MAX_POINTS + 64, "{n}");
    }
}
