// SPDX-License-Identifier: GPL-3.0-or-later

//! S-52 symbology instruction strings (`SY(..);LS(..);TE(..)`) parsed into
//! drawing instructions.
//!
//! The forms found in `chartsymbols.xml` are:
//! `SY(name[,rot])`, `LS(SOLD|DASH|DOTT,width,colour)`, `LC(name)`,
//! `AC(colour[,transparency])`, `AP(name)`, `CS(procedure)`,
//! `AR(colour,width,from_deg,to_deg,radius_mm[,leg_mm])` (Dhruva's light
//! sector arc),
//! `TX(attr|'literal'|$VAR, hjust, vjust, space, 'chars', xoffs, yoffs,
//! colour, group)` and the same with `TE('format', 'attr,list', ...)`.
//! Anything else is [`Parsed::Unparsed`]; it never panics.

use dhruva_s57::Feature;

#[derive(Clone, Debug, PartialEq)]
pub enum Rotation {
    None,
    Degrees(f32),
    /// Degrees taken from a feature attribute (`SY(name,ORIENT)`).
    /// `portray` replaces this with `Degrees` (or `None` when the
    /// attribute is absent or not a number).
    Attribute(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    Solid,
    Dashed,
    Dotted,
}

/// One thing to draw.
#[derive(Clone, Debug, PartialEq)]
pub enum Instruction {
    Symbol {
        name: String,
        rotation: Rotation,
    },
    Line {
        style: LineKind,
        /// S-52 width units (one unit is [`crate::RASTER_MM_PER_PX`],
        /// one logical pixel), not pixels.
        width_units: f32,
        colour: String,
    },
    /// A complex line style (`LC`), by name.
    ComplexLine {
        style: String,
    },
    /// `transparency` is a percentage: 0 opaque; S-52's codes 1..=4 are
    /// 25, 50, 75, 100.
    AreaFill {
        colour: String,
        transparency: u8,
    },
    AreaPattern {
        name: String,
    },
    /// A light sector arc, written `AR(colour,width_units,from_deg,to_deg,
    /// radius_mm)` by the conditional procedures (a Dhruva form; not in
    /// `chartsymbols.xml`). `from_deg` and `to_deg` are the charted sector
    /// limits (S-57 SECTR1 and SECTR2): true bearings *from seaward*
    /// towards the light. The sector runs clockwise from `from_deg` to
    /// `to_deg`, and `to_deg > from_deg` (it may pass 360). Drawn around
    /// the light, the arc lies at those bearings plus 180 degrees.
    /// `radius_mm` is the arc's radius around the light. `leg_mm` is the
    /// length of the two sector leg lines (dashed, CHBLK, at the sector
    /// limits), 0 for none: OpenCPN's `CA(..)` carries the same length
    /// (`sector_radius`, 25 mm) and draws the legs as `LS(DASH,1,CHBLK)`.
    /// Written as an optional sixth `AR` argument (default 0).
    Arc {
        radius_mm: f32,
        from_deg: f32,
        to_deg: f32,
        colour: String,
        /// S-52 width units, as for `Line`.
        width_units: f32,
        leg_mm: f32,
    },
    /// `hjust`: 1 centre, 2 right, 3 left. `vjust`: 1 bottom, 2 centre,
    /// 3 top. `space`: 1 fit, 2 standard, 3 wrap. `body_pt` is the CHARS
    /// body size in points, as written; the builder works out the size
    /// drawn from it. `offset_body` is S-52's offset (x right, y down) in
    /// body sizes, as written. `group` is S-52's text group (the DISPLAY
    /// argument).
    Text {
        text: String,
        hjust: u8,
        vjust: u8,
        space: u8,
        body_pt: f32,
        colour: String,
        offset_body: [f32; 2],
        group: u32,
    },
}

/// One `;`-separated item of an instruction string.
#[derive(Clone, Debug, PartialEq)]
pub enum Parsed {
    /// Ready to draw.
    Instr(Instruction),
    /// Text that needs the feature's attributes: see [`TextSpec::resolve`].
    Text(TextSpec),
    /// A conditional symbology procedure to expand.
    Cs(String),
    /// Not understood; holds the item as written.
    Unparsed(String),
}

#[derive(Clone, Debug, PartialEq)]
enum TextSource {
    /// TX of an attribute value.
    Attr(String),
    /// TX of a quoted string.
    Literal(String),
    /// TE: printf-style format over attribute values.
    Format {
        pieces: Vec<Piece>,
        attrs: Vec<String>,
    },
}

#[derive(Clone, Debug, PartialEq)]
enum Piece {
    Lit(String),
    Conv(Conv),
}

#[derive(Clone, Debug, PartialEq)]
struct Conv {
    left: bool,
    zero: bool,
    plus: bool,
    space: bool,
    width: usize,
    precision: Option<usize>,
    kind: char,
}

/// A TX/TE instruction waiting for a feature.
#[derive(Clone, Debug, PartialEq)]
pub struct TextSpec {
    source: TextSource,
    hjust: u8,
    vjust: u8,
    space: u8,
    body_pt: f32,
    colour: String,
    offset_body: [f32; 2],
    group: u32,
}

impl TextSpec {
    /// The text instruction for `f`, or `None` when the attribute (or any
    /// attribute of a TE) is absent or empty, or a number cannot be read.
    pub fn resolve(&self, f: &Feature) -> Option<Instruction> {
        let attr = |name: &str| {
            f.attrs
                .get(name)
                .map(|v| v.trim())
                .filter(|v| !v.is_empty())
        };
        let text = match &self.source {
            TextSource::Literal(s) => s.clone(),
            TextSource::Attr(name) => attr(name)?.to_string(),
            TextSource::Format { pieces, attrs } => {
                let mut values = attrs.iter().map(|a| attr(a));
                let mut out = String::new();
                for piece in pieces {
                    match piece {
                        Piece::Lit(s) => out.push_str(s),
                        Piece::Conv(c) => out.push_str(&format_value(c, values.next()??)?),
                    }
                }
                out
            }
        };
        if text.trim().is_empty() {
            return None;
        }
        Some(Instruction::Text {
            text,
            hjust: self.hjust,
            vjust: self.vjust,
            space: self.space,
            body_pt: self.body_pt,
            colour: self.colour.clone(),
            offset_body: self.offset_body,
            group: self.group,
        })
    }
}

/// Parses an instruction string. Empty items are skipped.
pub fn parse(s: &str) -> Vec<Parsed> {
    let mut out = Vec::new();
    for item in split_top(s, ';').into_iter().map(str::trim) {
        if item.is_empty() {
            continue;
        }
        if let Some(p) = parse_item(item) {
            out.push(p);
        } else if let Some(fixed) = close_symbol(item) {
            // `SY(TOPSHP73;TE(..)` (a missing `)`) occurs in the file.
            out.extend(parse(&fixed));
        } else {
            out.push(Parsed::Unparsed(item.to_string()));
        }
    }
    out
}

/// For an `SY(name;next(..)` item missing its `)`: `SY(name);next(..)`.
fn close_symbol(item: &str) -> Option<String> {
    let rest = item.strip_prefix("SY(")?;
    let (name, tail) = rest.split_once(';')?;
    let name = symbol_name(name)?;
    Some(format!("SY({name});{tail}"))
}

/// Splits at `sep` outside quotes and parentheses.
fn split_top(s: &str, sep: char) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut depth, mut quoted, mut start) = (0usize, false, 0);
    for (i, c) in s.char_indices() {
        match c {
            '\'' => quoted = !quoted,
            '(' if !quoted => depth += 1,
            ')' if !quoted => depth = depth.saturating_sub(1),
            c if c == sep && !quoted && depth == 0 => {
                out.push(&s[start..i]);
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    out.push(&s[start..]);
    out
}

fn parse_item(item: &str) -> Option<Parsed> {
    let open = item.find('(')?;
    let name = item[..open].trim();
    let inner = item[open + 1..].trim_end().strip_suffix(')')?;
    if name == "CS" {
        // `CS(QUAPOS01;TX(..))` occurs in the file: the procedure is the
        // part before the first `;`, the rest is ignored.
        let proc = inner.split(';').next()?.trim();
        return word(proc).map(|p| Parsed::Cs(p.to_string()));
    }
    let args: Vec<&str> = split_top(inner, ',').into_iter().map(str::trim).collect();
    let instr = |i| Some(Parsed::Instr(i));
    match (name, args.as_slice()) {
        ("SY", [n]) => instr(Instruction::Symbol {
            name: symbol_name(n)?,
            rotation: Rotation::None,
        }),
        ("SY", [n, rot]) => {
            let rotation = match rot.parse::<f32>() {
                Ok(d) if d.is_finite() => Rotation::Degrees(d),
                _ => Rotation::Attribute(word(rot)?.to_string()),
            };
            instr(Instruction::Symbol {
                name: symbol_name(n)?,
                rotation,
            })
        }
        ("LS", [style, width, colour]) => instr(Instruction::Line {
            style: match *style {
                "SOLD" => LineKind::Solid,
                "DASH" => LineKind::Dashed,
                "DOTT" => LineKind::Dotted,
                _ => return None,
            },
            width_units: width
                .parse::<f32>()
                .ok()
                .filter(|w| w.is_finite() && *w >= 0.0)?,
            colour: word(colour)?.to_string(),
        }),
        ("LC", [n]) => instr(Instruction::ComplexLine {
            style: word(n)?.to_string(),
        }),
        ("AC", [c]) => instr(Instruction::AreaFill {
            colour: word(c)?.to_string(),
            transparency: 0,
        }),
        ("AC", [c, t]) => {
            let code: u8 = t.parse().ok().filter(|t| *t <= 4)?;
            instr(Instruction::AreaFill {
                colour: word(c)?.to_string(),
                transparency: code * 25,
            })
        }
        ("AR", [colour, width, from, to, radius, legs @ ..]) if legs.len() <= 1 => {
            let num = |s: &str| s.parse::<f32>().ok().filter(|v| v.is_finite());
            let non_negative = |s: &str| num(s).filter(|v| *v >= 0.0);
            let leg_mm = match legs {
                [leg] => non_negative(leg)?,
                _ => 0.0,
            };
            instr(Instruction::Arc {
                radius_mm: non_negative(radius)?,
                from_deg: num(from)?,
                to_deg: num(to)?,
                colour: word(colour)?.to_string(),
                width_units: non_negative(width)?,
                leg_mm,
            })
        }
        // AP has no rotation in S-52; a second argument is ignored.
        ("AP", [n]) | ("AP", [n, _]) => instr(Instruction::AreaPattern {
            name: word(n)?.to_string(),
        }),
        ("TX", [text, rest @ ..]) => {
            let source = if let Some(lit) = unquote(text) {
                TextSource::Literal(lit.to_string())
            } else {
                TextSource::Attr(word(text)?.to_string())
            };
            text_spec(source, rest).map(Parsed::Text)
        }
        ("TE", [fmt, attrs, rest @ ..]) => {
            let pieces = parse_format(unquote(fmt)?)?;
            let attrs: Vec<String> = unquote(attrs)?
                .split(',')
                .map(|a| a.trim().to_string())
                .collect();
            let convs = pieces
                .iter()
                .filter(|p| matches!(p, Piece::Conv(_)))
                .count();
            if attrs.iter().any(|a| a.is_empty()) || convs != attrs.len() {
                return None;
            }
            text_spec(TextSource::Format { pieces, attrs }, rest).map(Parsed::Text)
        }
        _ => None,
    }
}

/// The 8 arguments after the text: hjust, vjust, space, 'chars', xoffs,
/// yoffs, colour, group.
fn text_spec(source: TextSource, a: &[&str]) -> Option<TextSpec> {
    let [hjust, vjust, space, chars, xoffs, yoffs, colour, group] = a else {
        return None;
    };
    // CHARS "15110": style 1, weight 5, width 1, body size 10 (points).
    let chars = unquote(chars)?;
    // The file also has 4-digit "1508" (width omitted): body size 08. The
    // body size is always the trailing two digits.
    let size: f32 = (matches!(chars.len(), 4 | 5) && chars.bytes().all(|b| b.is_ascii_digit()))
        .then(|| chars[chars.len() - 2..].parse().ok())
        .flatten()?;
    let off = |s: &str| s.parse::<f32>().ok().filter(|v| v.is_finite());
    Some(TextSpec {
        source,
        hjust: var_num(hjust)?,
        vjust: var_num(vjust)?,
        space: var_num(space)?,
        body_pt: size,
        colour: word(colour)?.to_string(),
        offset_body: [off(xoffs)?, off(yoffs)?],
        group: group.parse().ok()?,
    })
}

/// A number, or `$NAME=number` (OpenCPN's user-text form).
fn var_num<T: std::str::FromStr>(s: &str) -> Option<T> {
    let v = match s.strip_prefix('$') {
        Some(rest) => rest.split_once('=')?.1,
        None => s,
    };
    v.trim().parse().ok()
}

/// A symbol name. The file has typos `SY(NEWOBJ 01)` and `SY(TOWERS74|;..`:
/// spaces inside and a trailing `|` are dropped.
fn symbol_name(s: &str) -> Option<String> {
    let clean: String = s.trim_end_matches(['|', ' ']).split_whitespace().collect();
    word(&clean).map(str::to_string)
}

/// A non-empty name of letters, digits, `_` or `$`.
fn word(s: &str) -> Option<&str> {
    let ok = !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$');
    ok.then_some(s)
}

fn unquote(s: &str) -> Option<&str> {
    s.strip_prefix('\'')?.strip_suffix('\'')
}

/// printf-style format: `%s`, `%d`/`%i`, `%f` with flags `-0+ `, width,
/// precision and `l`/`h` length modifiers; `%%` is a percent sign.
fn parse_format(fmt: &str) -> Option<Vec<Piece>> {
    let mut pieces = Vec::new();
    let mut lit = String::new();
    let mut it = fmt.chars().peekable();
    while let Some(c) = it.next() {
        if c != '%' {
            lit.push(c);
            continue;
        }
        if it.peek() == Some(&'%') {
            it.next();
            lit.push('%');
            continue;
        }
        let mut conv = Conv {
            left: false,
            zero: false,
            plus: false,
            space: false,
            width: 0,
            precision: None,
            kind: 's',
        };
        while let Some(&f) = it.peek() {
            match f {
                '-' => conv.left = true,
                '0' => conv.zero = true,
                '+' => conv.plus = true,
                ' ' => conv.space = true,
                _ => break,
            }
            it.next();
        }
        let mut num = String::new();
        while let Some(d) = it.next_if(char::is_ascii_digit) {
            num.push(d);
        }
        conv.width = if num.is_empty() {
            0
        } else {
            num.parse().ok().filter(|w| *w <= 99)?
        };
        if it.next_if_eq(&'.').is_some() {
            let mut p = String::new();
            while let Some(d) = it.next_if(char::is_ascii_digit) {
                p.push(d);
            }
            conv.precision = Some(if p.is_empty() {
                0
            } else {
                p.parse().ok().filter(|p| *p <= 20)?
            });
        }
        while it.next_if(|c| matches!(c, 'l' | 'h' | 'L')).is_some() {}
        conv.kind = match it.next()? {
            k @ ('s' | 'd' | 'f') => k,
            'i' => 'd',
            _ => return None,
        };
        if !lit.is_empty() {
            pieces.push(Piece::Lit(std::mem::take(&mut lit)));
        }
        pieces.push(Piece::Conv(conv));
    }
    if !lit.is_empty() {
        pieces.push(Piece::Lit(lit));
    }
    Some(pieces)
}

fn format_value(c: &Conv, value: &str) -> Option<String> {
    let (sign, body) = match c.kind {
        's' => {
            let s = match c.precision {
                Some(p) => value.chars().take(p).collect(),
                None => value.to_string(),
            };
            (String::new(), s)
        }
        kind => {
            let n: f64 = value.parse().ok().filter(|n: &f64| n.is_finite())?;
            let sign = if n < 0.0 {
                "-"
            } else if c.plus {
                "+"
            } else if c.space {
                " "
            } else {
                ""
            };
            let body = if kind == 'd' {
                format!("{}", n.abs().round())
            } else {
                format!("{:.*}", c.precision.unwrap_or(6), n.abs())
            };
            (sign.to_string(), body)
        }
    };
    let len = sign.chars().count() + body.chars().count();
    let pad = c.width.saturating_sub(len);
    Some(if c.left {
        format!("{sign}{body}{}", " ".repeat(pad))
    } else if c.zero && c.kind != 's' {
        format!("{sign}{}{body}", "0".repeat(pad))
    } else {
        format!("{}{sign}{body}", " ".repeat(pad))
    })
}
