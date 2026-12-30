// SPDX-License-Identifier: GPL-3.0-or-later

//! The S-52 presentation library, read from OpenCPN's `chartsymbols.xml`.

use std::collections::HashMap;
use std::sync::OnceLock;

use dhruva_core::ColourMode;
use dhruva_s57::Prim;
use quick_xml::events::Event;
use serde::{Deserialize, Serialize};

use crate::colours::ColourTables;
use crate::hpgl::{HpglDrawing, parse_colour_ref};
use crate::lift::{Kind, lift};

const CHARTSYMBOLS_XML: &[u8] = include_bytes!("../data/chartsymbols.xml");
const ATLAS_DAY: &[u8] = include_bytes!("../data/rastersymbols-day.png");
const ATLAS_DUSK: &[u8] = include_bytes!("../data/rastersymbols-dusk.png");
const ATLAS_DARK: &[u8] = include_bytes!("../data/rastersymbols-dark.png");

/// Millimetres per pixel of the raster symbol bitmaps: one logical pixel
/// (1/96 inch, as the app's [`crate::LOGICAL_PX_PER_MM`]). OpenCPN draws a
/// bitmap pixel for pixel on screen, times a user factor that defaults to
/// 1 (`s52plib.cpp` 3160-3206, 3276-3277), and draws an S-52 line width
/// `w` as `w` pixels (4371-4385, 5135-5151); Dhruva does the same (ruling
/// R30, which replaced S-52's 0.32 mm pitch). It stays in millimetres so a
/// draw list is still sized by `px_per_mm`. Every symbol, line width unit
/// and raster-only pattern is sized with it.
///
/// Left out on purpose: OpenCPN's switch to `w / 6` mm lines above 7 px
/// per mm (`s52plib.cpp` 4371-4385), and its buoys forced to about 4 mm
/// on screens under 200 mm wide (3175).
pub const RASTER_MM_PER_PX: f32 = 25.4 / 96.0;

/// Vector (HPGL) units are 0.01 mm.
const VECTOR_UNITS_PER_MM: f32 = 100.0;

/// The presentation library could not be read.
#[derive(Debug, thiserror::Error)]
pub enum S52Error {
    /// The XML is not well formed.
    #[error("chartsymbols XML: {0}")]
    Xml(String),
    /// The XML is well formed but not a usable presentation library.
    #[error("chartsymbols content: {0}")]
    Invalid(String),
}

fn invalid(msg: impl Into<String>) -> S52Error {
    S52Error::Invalid(msg.into())
}

/// Prefixes an error's message with where it happened.
fn context(at: &str, e: S52Error) -> S52Error {
    match e {
        S52Error::Xml(m) => S52Error::Xml(format!("{at}: {m}")),
        S52Error::Invalid(m) => S52Error::Invalid(format!("{at}: {m}")),
    }
}

/// S-52 look-up table a lookup belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LookupTable {
    /// Simplified point symbols ("Simplified").
    Simplified,
    /// Paper-chart point symbols ("Paper").
    PaperChart,
    /// Lines ("Lines").
    Lines,
    /// Areas with plain boundaries ("Plain").
    PlainBoundaries,
    /// Areas with symbolized boundaries ("Symbolized").
    SymbolizedBoundaries,
}

const TABLE_COUNT: usize = 5;

impl LookupTable {
    fn index(self) -> usize {
        match self {
            LookupTable::Simplified => 0,
            LookupTable::PaperChart => 1,
            LookupTable::Lines => 2,
            LookupTable::PlainBoundaries => 3,
            LookupTable::SymbolizedBoundaries => 4,
        }
    }

    fn from_xml(s: &str) -> Result<Self, S52Error> {
        Ok(match s {
            "Simplified" => LookupTable::Simplified,
            "Paper" => LookupTable::PaperChart,
            "Lines" => LookupTable::Lines,
            "Plain" => LookupTable::PlainBoundaries,
            "Symbolized" => LookupTable::SymbolizedBoundaries,
            _ => return Err(invalid(format!("unknown table-name {s:?}"))),
        })
    }
}

/// S-52 display category of a lookup, ordered from least to most detail.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum DisplayCategory {
    /// "Displaybase": always shown.
    Base,
    /// "Standard".
    Standard,
    /// "Other", and the mariner's categories.
    Other,
}

impl DisplayCategory {
    fn from_xml(s: &str) -> Result<Self, S52Error> {
        Ok(match s {
            "Displaybase" => DisplayCategory::Base,
            "Standard" => DisplayCategory::Standard,
            "Other" | "Mariners" | "MarinersStandard" | "MarinersOther" => DisplayCategory::Other,
            // 51 lookups (M_ACCY, BRIDGE, ...) have an empty category and an
            // empty instruction: they draw nothing, so the category is moot.
            "" => DisplayCategory::Other,
            _ => return Err(invalid(format!("unknown display-cat {s:?}"))),
        })
    }
}

/// S-52 display priority (0..=9) from its name in the XML.
fn priority_from_xml(s: &str) -> Result<u8, S52Error> {
    Ok(match s {
        "No data" => 0,
        "Group 1" => 1,
        "Area 1" => 2,
        "Area 2" => 3,
        "Point Symbol" => 4,
        "Line Symbol" => 5,
        "Area Symbol" => 6,
        "Routing" => 7,
        "Hazards" => 8,
        "Mariners" => 9,
        _ => return Err(invalid(format!("unknown disp-prio {s:?}"))),
    })
}

/// One S-52 look-up table entry.
#[derive(Clone, Debug, PartialEq)]
pub struct Lookup {
    /// S-57 object class acronym, e.g. `DEPARE`.
    pub class: String,
    pub prim: Prim,
    pub table: LookupTable,
    /// Attribute conditions in file order: (acronym, value). The value is
    /// kept as written: empty means "attribute present", `?` means
    /// "attribute has no value", and a list stays comma-separated.
    pub attr_match: Vec<(String, String)>,
    /// Symbology instruction string, e.g. `SY(ACHARE02);LS(DASH,2,CHMGF)`.
    pub instruction: String,
    /// Display priority 0..=9 (No data .. Mariners).
    pub priority: u8,
    /// `true` if drawn over radar ("On Top").
    pub radar: bool,
    pub category: DisplayCategory,
    /// Viewing group (the XML's `<comment>`).
    pub group: u32,
}

/// A point symbol in the raster atlas.
#[derive(Clone, Debug, PartialEq)]
pub struct SymbolDef {
    /// Index of this symbol in [`Library::symbols`].
    pub id: u16,
    /// x, y, width, height in atlas pixels. All zero if the symbol has no
    /// bitmap (a few vector-only sounding symbols).
    pub atlas_rect: [u16; 4],
    /// Pivot point in pixels from the rect's top-left corner.
    pub pivot: [i16; 2],
    /// Drawn width and height in millimetres: the bitmap at
    /// [`RASTER_MM_PER_PX`] a pixel, since the symbol is drawn from its
    /// bitmap. A symbol with no bitmap (it draws nothing) has its vector
    /// size.
    pub size_mm: [f32; 2],
    /// Whether the instruction's angle (fixed or `ORIENT`) turns it. True
    /// for `definition V`, which OpenCPN draws from the vector, turned
    /// (`s52plib.cpp` `RenderSY`, 3637-3644). False for `definition R`:
    /// OpenCPN's `RenderRasterSymbol` (3159-3600) never reads the angle.
    pub rotates: bool,
    /// The angle the bitmap is already drawn at, clockwise degrees, from
    /// `PRE_ROTATED` in this file (the light flares); 0 for every other
    /// symbol. The builder takes it off the instruction's angle.
    pub bitmap_angle_deg: f32,
}

/// Symbols whose atlas bitmap is drawn already turned, while their vector
/// points up (all four bitmaps are 22 × 22 px; the vectors about
/// 2.4-2.9 × 7-8 mm). Checked against the atlas pixels by
/// `flare_bitmaps_are_pre_rotated` in tests/library.rs: every coloured
/// pixel of LIGHTS11/12/13 lies right of and below the pivot (135°), and
/// of LIGHTDEF right of and above it (45°).
const PRE_ROTATED: [(&str, f32); 4] = [
    ("LIGHTS11", 135.0),
    ("LIGHTS12", 135.0),
    ("LIGHTS13", 135.0),
    ("LIGHTDEF", 45.0),
];

/// A complex line style (`LC`), vector only.
#[derive(Clone, Debug, PartialEq)]
pub struct LineStyleDef {
    pub name: String,
    /// Width and height of one repeat, in millimetres.
    pub size_mm: [f32; 2],
    /// Pivot and origin in HPGL units (0.01 mm), as in the XML.
    pub pivot: [i32; 2],
    pub origin: [i32; 2],
    /// The S-52 HPGL drawing commands.
    pub hpgl: String,
    /// Colour reference as written, e.g. `ACHMGD` (pen letter + token).
    pub colour_ref: String,
    /// Colour tokens of the reference, in order; a stroke's `colour`
    /// indexes this.
    pub colours: Vec<String>,
    /// The HPGL, parsed.
    pub drawing: HpglDrawing,
    /// Length of one repeat along the line, in millimetres.
    pub repeat_mm: f32,
}

/// An area fill pattern (`AP`).
#[derive(Clone, Debug, PartialEq)]
pub struct PatternDef {
    pub name: String,
    /// Width and height of one tile, in millimetres: the vector size, or
    /// the bitmap at [`RASTER_MM_PER_PX`] for a raster-only pattern.
    pub size_mm: [f32; 2],
    /// Pivot and origin in HPGL units (0.01 mm), as in the XML; zero for a
    /// raster-only pattern.
    pub pivot: [i32; 2],
    pub origin: [i32; 2],
    /// Minimum and maximum spacing between tiles, in millimetres (raster-only
    /// patterns: the bitmap's pixel distances at [`RASTER_MM_PER_PX`]).
    pub distance_mm: [f32; 2],
    /// `true` for a staggered fill (`filltype` S), `false` for linear (L).
    pub staggered: bool,
    /// `true` for constant spacing (`spacing` C), `false` for scale-dependent.
    pub constant_spacing: bool,
    /// HPGL drawing commands; empty for a raster-only pattern.
    pub hpgl: String,
    /// Colour reference as written, e.g. `ALANDF` or `\DEPCN`.
    pub colour_ref: String,
    /// Raster version in the atlas (x, y, width, height), if there is one.
    pub atlas_rect: Option<[u16; 4]>,
    /// Pivot of the raster version, from its top-left corner.
    pub atlas_pivot: Option<[i16; 2]>,
    /// Colour tokens of the reference, in order.
    pub colours: Vec<String>,
    /// The HPGL, parsed.
    pub drawing: HpglDrawing,
    /// One cell (box plus minimum distance) in millimetres.
    pub cell_mm: [f32; 2],
    /// Top-left of the box in HPGL units.
    pub box_min_units: [i32; 2],
    /// Symbol drawn in place of the vector, for a pattern with a bitmap.
    pub raster_symbol: Option<u16>,
}

/// The S-52 presentation library.
#[derive(Debug)]
pub struct Library {
    colours: ColourTables,
    lookups: HashMap<String, [Vec<Lookup>; TABLE_COUNT]>,
    lookup_counts: [usize; TABLE_COUNT],
    symbols: Vec<SymbolDef>,
    symbol_index: HashMap<String, usize>,
    line_styles: HashMap<String, LineStyleDef>,
    patterns: Vec<PatternDef>,
    pattern_index: HashMap<String, usize>,
    atlas: [&'static [u8]; 3],
}

impl Library {
    /// The library built into Dhruva, parsed on first use.
    pub fn builtin() -> &'static Library {
        static LIB: OnceLock<Library> = OnceLock::new();
        LIB.get_or_init(|| {
            Library::from_xml(CHARTSYMBOLS_XML)
                .expect("the embedded chartsymbols.xml is a valid S-52 library")
        })
    }

    /// Parses a `chartsymbols.xml` document. Atlas images are the embedded
    /// ones named by each colour table's `graphics-file`.
    pub fn from_xml(xml: &[u8]) -> Result<Library, S52Error> {
        let root = parse_tree(xml)?;
        if root.name != "chartsymbols" {
            return Err(invalid(format!("root element is <{}>", root.name)));
        }
        let (colours, atlas) = parse_colour_tables(root.child_req("color-tables")?)?;
        let (lookups, lookup_counts) = parse_lookups(root.child_req("lookups")?)?;
        let (mut symbols, symbol_index) = parse_symbols(root.child_req("symbols")?)?;
        let line_styles = parse_line_styles(root.child_req("line-styles")?)?;
        let (patterns, pattern_index) = parse_patterns(root.child_req("patterns")?, &mut symbols)?;
        Ok(Library {
            colours,
            lookups,
            lookup_counts,
            symbols,
            symbol_index,
            line_styles,
            patterns,
            pattern_index,
            atlas,
        })
    }

    /// RGBA of a colour token: Day uses DAY_BRIGHT, Dusk DUSK, Night NIGHT
    /// (with no white). An unknown token gives magenta.
    pub fn colour(&self, token: &str, mode: ColourMode) -> [u8; 4] {
        self.colours.colour(token, mode)
    }

    /// All colour tokens; a token's index is its colour id in draw lists.
    pub fn colour_tokens(&self) -> &[String] {
        self.colours.tokens()
    }

    /// The colour ids of water shallower than the safety depth (drying,
    /// very shallow and medium shallow), in that order.
    pub fn shallow_colour_ids(&self) -> Vec<u16> {
        ["DEPIT", "DEPVS", "DEPMS"]
            .iter()
            .filter_map(|t| self.colour_tokens().iter().position(|c| c == t))
            .filter_map(|i| u16::try_from(i).ok())
            .collect()
    }

    /// Lookups for an object class in one table, in file order.
    pub fn lookups(&self, class: &str, table: LookupTable) -> &[Lookup] {
        self.lookups
            .get(class)
            .map(|t| t[table.index()].as_slice())
            .unwrap_or(&[])
    }

    /// Every lookup of every class and table (order unspecified).
    pub fn all_lookups(&self) -> impl Iterator<Item = &Lookup> {
        self.lookups.values().flat_map(|t| t.iter().flatten())
    }

    /// Number of lookups in a table.
    pub fn lookup_count(&self, table: LookupTable) -> usize {
        self.lookup_counts[table.index()]
    }

    pub fn symbol(&self, name: &str) -> Option<&SymbolDef> {
        self.symbol_index.get(name).map(|&i| &self.symbols[i])
    }

    /// All symbols, indexed by [`SymbolDef::id`].
    pub fn symbols(&self) -> &[SymbolDef] {
        &self.symbols
    }

    /// The symbol atlas PNG for a colour mode.
    pub fn atlas_png(&self, mode: ColourMode) -> &'static [u8] {
        static DUSK: OnceLock<&'static [u8]> = OnceLock::new();
        static NIGHT: OnceLock<&'static [u8]> = OnceLock::new();
        // Dusk and Night marks are brightened (see `lift`); the embedded
        // files stay as they are. Made once, on first use.
        match mode {
            ColourMode::Day => self.atlas[0],
            ColourMode::Dusk => DUSK.get_or_init(|| lifted_atlas(self.atlas[1], mode)),
            ColourMode::Night => NIGHT.get_or_init(|| lifted_atlas(self.atlas[2], mode)),
        }
    }

    pub fn line_style(&self, name: &str) -> Option<&LineStyleDef> {
        self.line_styles.get(name)
    }

    /// All line styles (order unspecified).
    pub fn line_styles(&self) -> impl Iterator<Item = &LineStyleDef> {
        self.line_styles.values()
    }

    /// Number of distinct line styles.
    pub fn line_style_count(&self) -> usize {
        self.line_styles.len()
    }

    pub fn pattern(&self, name: &str) -> Option<&PatternDef> {
        self.pattern_index.get(name).map(|&i| &self.patterns[i])
    }

    /// All patterns.
    pub fn patterns(&self) -> &[PatternDef] {
        &self.patterns
    }
}

// ---------------------------------------------------------------------------
// A small element tree. The file is 2 MB and read once; a tree keeps the
// section parsers simple (HPGL, for one, sits inside <vector> for symbols
// but beside it for line styles and patterns).

#[derive(Debug, Default)]
struct Element {
    name: String,
    attrs: Vec<(String, String)>,
    text: String,
    children: Vec<Element>,
}

impl Element {
    fn child(&self, name: &str) -> Option<&Element> {
        self.children.iter().find(|c| c.name == name)
    }

    fn child_req(&self, name: &str) -> Result<&Element, S52Error> {
        self.child(name)
            .ok_or_else(|| invalid(format!("<{}> has no <{name}>", self.name)))
    }

    fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> + 'a {
        self.children.iter().filter(move |c| c.name == name)
    }

    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    fn attr_req(&self, name: &str) -> Result<&str, S52Error> {
        self.attr(name)
            .ok_or_else(|| invalid(format!("<{}> has no {name}=", self.name)))
    }

    fn attr_num<T: std::str::FromStr>(&self, name: &str) -> Result<T, S52Error> {
        let v = self.attr_req(name)?;
        v.trim().parse().map_err(|_| {
            invalid(format!(
                "<{}> {name}={v:?} is not a valid number",
                self.name
            ))
        })
    }

    /// Trimmed text of a required child element.
    fn text_of(&self, name: &str) -> Result<&str, S52Error> {
        Ok(self.child_req(name)?.text.trim())
    }

    /// Trimmed text of an optional child element ("" if absent).
    fn text_or_empty(&self, name: &str) -> &str {
        self.child(name).map(|c| c.text.trim()).unwrap_or("")
    }
}

fn xml_err(e: impl std::fmt::Display) -> S52Error {
    S52Error::Xml(e.to_string())
}

fn start_element(e: &quick_xml::events::BytesStart<'_>) -> Result<Element, S52Error> {
    let name = String::from_utf8(e.name().as_ref().to_vec()).map_err(xml_err)?;
    let mut attrs = Vec::new();
    for a in e.attributes() {
        let a = a.map_err(xml_err)?;
        let key = String::from_utf8(a.key.as_ref().to_vec()).map_err(xml_err)?;
        let value = a.unescape_value().map_err(xml_err)?.into_owned();
        attrs.push((key, value));
    }
    Ok(Element {
        name,
        attrs,
        ..Element::default()
    })
}

fn parse_tree(xml: &[u8]) -> Result<Element, S52Error> {
    let mut reader = quick_xml::Reader::from_reader(xml);
    reader.config_mut().check_end_names = true;
    let mut stack: Vec<Element> = Vec::new();
    let mut root: Option<Element> = None;
    let mut buf = Vec::new();
    loop {
        let event = reader.read_event_into(&mut buf).map_err(xml_err)?;
        match event {
            Event::Start(e) => stack.push(start_element(&e)?),
            Event::Empty(e) => {
                let el = start_element(&e)?;
                attach(&mut stack, &mut root, el)?;
            }
            Event::End(_) => {
                let el = stack
                    .pop()
                    .ok_or_else(|| S52Error::Xml("unmatched end tag".into()))?;
                attach(&mut stack, &mut root, el)?;
            }
            Event::Text(t) => {
                if let Some(top) = stack.last_mut() {
                    let s = t.decode().map_err(xml_err)?;
                    let s = quick_xml::escape::unescape(&s).map_err(xml_err)?;
                    top.text.push_str(&s);
                }
            }
            Event::CData(t) => {
                if let Some(top) = stack.last_mut() {
                    top.text.push_str(&t.decode().map_err(xml_err)?);
                }
            }
            Event::GeneralRef(r) => {
                if let Some(top) = stack.last_mut() {
                    let name = r.decode().map_err(xml_err)?;
                    let ch = match &*name {
                        "amp" => '&',
                        "lt" => '<',
                        "gt" => '>',
                        "quot" => '"',
                        "apos" => '\'',
                        _ => r
                            .resolve_char_ref()
                            .map_err(xml_err)?
                            .ok_or_else(|| S52Error::Xml(format!("unknown entity &{name};")))?,
                    };
                    top.text.push(ch);
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    if !stack.is_empty() {
        return Err(S52Error::Xml(format!(
            "document ends inside <{}>",
            stack.last().map(|e| e.name.as_str()).unwrap_or("")
        )));
    }
    root.ok_or_else(|| S52Error::Xml("no root element".into()))
}

fn attach(stack: &mut [Element], root: &mut Option<Element>, el: Element) -> Result<(), S52Error> {
    match stack.last_mut() {
        Some(parent) => parent.children.push(el),
        None if root.is_none() => *root = Some(el),
        None => return Err(S52Error::Xml("more than one root element".into())),
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Sections.

fn embedded_atlas(file: &str) -> Result<&'static [u8], S52Error> {
    Ok(match file {
        "rastersymbols-day.png" => ATLAS_DAY,
        "rastersymbols-dusk.png" => ATLAS_DUSK,
        "rastersymbols-dark.png" => ATLAS_DARK,
        _ => return Err(invalid(format!("unknown graphics-file {file:?}"))),
    })
}

/// A copy of an atlas PNG with its colours lifted for `mode`: same size,
/// alpha kept. If it cannot be decoded or encoded, the original is
/// returned.
fn lifted_atlas(src: &'static [u8], mode: ColourMode) -> &'static [u8] {
    match lift_png(src, mode) {
        Some(bytes) => Box::leak(bytes.into_boxed_slice()),
        None => {
            log::warn!("S-52 atlas could not be brightened for {mode:?}; using the original");
            src
        }
    }
}

fn lift_png(src: &[u8], mode: ColourMode) -> Option<Vec<u8>> {
    let mut pixmap = tiny_skia::Pixmap::decode_png(src).ok()?;
    let mut memo: HashMap<[u8; 3], [u8; 3]> = HashMap::new();
    for px in pixmap.pixels_mut() {
        let c = px.demultiply();
        if c.alpha() == 0 {
            continue;
        }
        let rgb = [c.red(), c.green(), c.blue()];
        let [r, g, b] = *memo
            .entry(rgb)
            .or_insert_with(|| lift(rgb, mode, Kind::Atlas, 1.0));
        *px = tiny_skia::ColorU8::from_rgba(r, g, b, c.alpha()).premultiply();
    }
    pixmap.encode_png().ok()
}

fn parse_colour_tables(tables: &Element) -> Result<(ColourTables, [&'static [u8]; 3]), S52Error> {
    let table = |name: &str| {
        tables
            .children_named("color-table")
            .find(|t| t.attr("name") == Some(name))
            .ok_or_else(|| invalid(format!("no colour table {name}")))
    };
    let read = |t: &Element| -> Result<Vec<(String, [u8; 3])>, S52Error> {
        t.children_named("color")
            .map(|c| {
                Ok((
                    c.attr_req("name")?.to_string(),
                    [c.attr_num("r")?, c.attr_num("g")?, c.attr_num("b")?],
                ))
            })
            .collect()
    };
    let atlas_of = |t: &Element| embedded_atlas(t.child_req("graphics-file")?.attr_req("name")?);

    let (day, dusk, night) = (table("DAY_BRIGHT")?, table("DUSK")?, table("NIGHT")?);
    let atlas = [atlas_of(day)?, atlas_of(dusk)?, atlas_of(night)?];
    let dusk_map: HashMap<_, _> = read(dusk)?.into_iter().collect();
    let night_map: HashMap<_, _> = read(night)?.into_iter().collect();
    let colours = ColourTables::new(read(day)?, &dusk_map, &night_map).map_err(invalid)?;
    Ok((colours, atlas))
}

type LookupMap = HashMap<String, [Vec<Lookup>; TABLE_COUNT]>;

fn parse_lookups(lookups: &Element) -> Result<(LookupMap, [usize; TABLE_COUNT]), S52Error> {
    let mut map: LookupMap = HashMap::new();
    let mut counts = [0; TABLE_COUNT];
    for l in lookups.children_named("lookup") {
        let lookup = parse_lookup(l)?;
        counts[lookup.table.index()] += 1;
        let slot = lookup.table.index();
        map.entry(lookup.class.clone()).or_default()[slot].push(lookup);
    }
    Ok((map, counts))
}

fn parse_lookup(l: &Element) -> Result<Lookup, S52Error> {
    let class = l.attr_req("name")?.to_string();
    let ctx = |e| context(&format!("lookup {class} (id {:?})", l.attr("id")), e);
    (|| {
        let prim = match l.text_of("type")? {
            "Point" => Prim::Point,
            "Line" => Prim::Line,
            "Area" => Prim::Area,
            other => return Err(invalid(format!("unknown type {other:?}"))),
        };
        let attr_match = l
            .children_named("attrib-code")
            .map(|a| {
                let code = a.text.trim();
                let (acronym, value) = code
                    .split_at_checked(6)
                    .ok_or_else(|| invalid(format!("attrib-code {code:?} is too short")))?;
                Ok((acronym.to_string(), value.to_string()))
            })
            .collect::<Result<_, S52Error>>()?;
        let group = l.text_of("comment")?;
        Ok(Lookup {
            class: class.clone(),
            prim,
            table: LookupTable::from_xml(l.text_of("table-name")?)?,
            attr_match,
            instruction: l.text_or_empty("instruction").to_string(),
            priority: priority_from_xml(l.text_of("disp-prio")?)?,
            radar: match l.text_of("radar-prio")? {
                "On Top" => true,
                "Suppressed" => false,
                other => return Err(invalid(format!("unknown radar-prio {other:?}"))),
            },
            category: DisplayCategory::from_xml(l.text_of("display-cat")?)?,
            group: group
                .parse()
                .map_err(|_| invalid(format!("comment {group:?} is not a viewing group")))?,
        })
    })()
    .map_err(ctx)
}

fn to_u16(v: i64, what: &str) -> Result<u16, S52Error> {
    u16::try_from(v).map_err(|_| invalid(format!("{what} {v} out of range")))
}

fn to_i16(v: i64, what: &str) -> Result<i16, S52Error> {
    i16::try_from(v).map_err(|_| invalid(format!("{what} {v} out of range")))
}

fn xy<T: std::str::FromStr>(e: &Element, child: &str) -> Result<[T; 2], S52Error> {
    let c = e.child_req(child)?;
    Ok([c.attr_num("x")?, c.attr_num("y")?])
}

/// Atlas rect and pivot (from the rect's top-left) of a `<bitmap>`.
fn bitmap_geometry(b: &Element) -> Result<([u16; 4], [i16; 2]), S52Error> {
    let [x, y]: [i64; 2] = xy(b, "graphics-location")?;
    let (w, h): (i64, i64) = (b.attr_num("width")?, b.attr_num("height")?);
    let [ox, oy]: [i64; 2] = xy(b, "origin")?;
    let [px, py]: [i64; 2] = match xy(b, "pivot")? {
        // Seven own-ship / ARPA marks (ARPONE01, PLNPOS02, ...) leave the
        // pivot unset as INT_MIN; use the bitmap's centre.
        [x, y] if x == i64::from(i32::MIN) || y == i64::from(i32::MIN) => [ox + w / 2, oy + h / 2],
        p => p,
    };
    Ok((
        [
            to_u16(x, "bitmap x")?,
            to_u16(y, "bitmap y")?,
            to_u16(w, "bitmap width")?,
            to_u16(h, "bitmap height")?,
        ],
        [to_i16(px - ox, "pivot x")?, to_i16(py - oy, "pivot y")?],
    ))
}

fn vector_size_mm(v: &Element) -> Result<[f32; 2], S52Error> {
    let (w, h): (f32, f32) = (v.attr_num("width")?, v.attr_num("height")?);
    Ok([w / VECTOR_UNITS_PER_MM, h / VECTOR_UNITS_PER_MM])
}

/// HPGL of a symbol (inside `<vector>`) or line style / pattern (beside it).
fn hpgl(e: &Element) -> String {
    e.child("HPGL")
        .or_else(|| e.child("vector").and_then(|v| v.child("HPGL")))
        .map(|h| h.text.trim().to_string())
        .unwrap_or_default()
}

/// Adds `item` under `name`; a later definition of the same name replaces
/// the earlier one but keeps its index, as OpenCPN's name maps do.
fn insert_named<T>(items: &mut Vec<T>, index: &mut HashMap<String, usize>, name: String, item: T) {
    match index.get(&name) {
        Some(&i) => items[i] = item,
        None => {
            index.insert(name, items.len());
            items.push(item);
        }
    }
}

fn parse_symbols(symbols: &Element) -> Result<(Vec<SymbolDef>, HashMap<String, usize>), S52Error> {
    let mut list = Vec::new();
    let mut index = HashMap::new();
    for s in symbols.children_named("symbol") {
        let name = s.text_of("name")?.to_string();
        let ctx = |e| context(&format!("symbol {name}"), e);
        let (atlas_rect, pivot) = match s.child("bitmap") {
            Some(b) => bitmap_geometry(b).map_err(ctx)?,
            None => ([0; 4], [0; 2]),
        };
        // Drawn from the bitmap, so sized from its pixels (OpenCPN draws a
        // bitmap from its own pixels, s52plib.cpp 3276-3277).
        let size_mm = match (atlas_rect[2] > 0 && atlas_rect[3] > 0, s.child("vector")) {
            (false, Some(v)) => vector_size_mm(v).map_err(ctx)?,
            _ => [
                f32::from(atlas_rect[2]) * RASTER_MM_PER_PX,
                f32::from(atlas_rect[3]) * RASTER_MM_PER_PX,
            ],
        };
        let rotates = s.text_or_empty("definition").trim() != "R";
        let bitmap_angle_deg = PRE_ROTATED
            .iter()
            .find(|(n, _)| *n == name)
            .map_or(0.0, |(_, a)| *a);
        let id = index.get(&name).copied().unwrap_or(list.len());
        let id = u16::try_from(id).map_err(|_| invalid("more than 65535 symbols"))?;
        let def = SymbolDef {
            id,
            atlas_rect,
            pivot,
            size_mm,
            rotates,
            bitmap_angle_deg,
        };
        insert_named(&mut list, &mut index, name, def);
    }
    Ok((list, index))
}

fn parse_line_styles(styles: &Element) -> Result<HashMap<String, LineStyleDef>, S52Error> {
    let mut map = HashMap::new();
    for l in styles.children_named("line-style") {
        let name = l.text_of("name")?.to_string();
        let ctx = |e| context(&format!("line style {name}"), e);
        let v = l.child_req("vector").map_err(ctx)?;
        let hpgl = hpgl(l);
        let colour_ref = l.text_or_empty("color-ref").to_string();
        let (pens, colours) = split_colour_ref(&colour_ref);
        // The repeat is the vector width plus origin x minus pivot x
        // (OpenCPN s52plib.cpp:5562-5565; chartsymbols.cpp:530-540).
        let size_mm = vector_size_mm(v).map_err(ctx)?;
        let pivot: [i32; 2] = xy(v, "pivot").map_err(ctx)?;
        let origin: [i32; 2] = xy(v, "origin").map_err(ctx)?;
        let repeat_units =
            (size_mm[0] * VECTOR_UNITS_PER_MM).round() + (origin[0] - pivot[0]) as f32;
        let def = LineStyleDef {
            name: name.clone(),
            size_mm,
            pivot,
            origin,
            drawing: HpglDrawing::parse_named(&hpgl, &pens, &name),
            hpgl,
            colour_ref,
            colours,
            repeat_mm: repeat_units / VECTOR_UNITS_PER_MM,
        };
        map.insert(name, def);
    }
    Ok(map)
}

/// Pen letters and colour tokens of a colour reference.
fn split_colour_ref(colour_ref: &str) -> (Vec<char>, Vec<String>) {
    parse_colour_ref(colour_ref).into_iter().unzip()
}

/// The pattern cell in millimetres and the box's top-left in HPGL units:
/// the box from origin to origin + size, grown to hold the pivot, plus the
/// minimum distance on both axes (OpenCPN `CreatePatternBufferSpec`,
/// s52plib.cpp:10209-10225).
fn pattern_cell(
    size_mm: [f32; 2],
    pivot: [i32; 2],
    origin: [i32; 2],
    min_mm: f32,
) -> ([f32; 2], [i32; 2]) {
    let size = size_mm.map(|v| (v * VECTOR_UNITS_PER_MM).round() as i32);
    let lo = [origin[0].min(pivot[0]), origin[1].min(pivot[1])];
    let hi = [
        (origin[0] + size[0]).max(pivot[0]),
        (origin[1] + size[1]).max(pivot[1]),
    ];
    let cell = [
        (hi[0] - lo[0]) as f32 / VECTOR_UNITS_PER_MM + min_mm,
        (hi[1] - lo[1]) as f32 / VECTOR_UNITS_PER_MM + min_mm,
    ];
    (cell, lo)
}

/// Parses `<patterns>`. A pattern with a bitmap gets a [`SymbolDef`]
/// appended to `symbols` (not named) and is drawn from it, as OpenCPN
/// prefers the bitmap (chartsymbols.cpp:322, 572) unless the pattern says
/// `<prefer-bitmap>no</prefer-bitmap>`.
fn parse_patterns(
    patterns: &Element,
    symbols: &mut Vec<SymbolDef>,
) -> Result<(Vec<PatternDef>, HashMap<String, usize>), S52Error> {
    let mut list = Vec::new();
    let mut index = HashMap::new();
    for p in patterns.children_named("pattern") {
        let name = p.text_of("name")?.to_string();
        let ctx = |e| context(&format!("pattern {name}"), e);
        let def = (|| {
            let (atlas_rect, atlas_pivot) = match p.child("bitmap") {
                Some(b) => {
                    let (r, pv) = bitmap_geometry(b)?;
                    (Some(r), Some(pv))
                }
                None => (None, None),
            };
            let distance = |e: &Element, units_per_mm: f32| -> Result<[f32; 2], S52Error> {
                let d = e.child_req("distance")?;
                let (min, max): (f32, f32) = (d.attr_num("min")?, d.attr_num("max")?);
                Ok([min / units_per_mm, max / units_per_mm])
            };
            // Five patterns (NODATA04, FOULAR01/02, CROSSX01/02) are raster
            // only: their size and spacing come from the bitmap in pixels.
            let (size_mm, pivot, origin, distance_mm) = match (p.child("vector"), p.child("bitmap"))
            {
                (Some(v), _) => (
                    vector_size_mm(v)?,
                    xy(v, "pivot")?,
                    xy(v, "origin")?,
                    distance(v, VECTOR_UNITS_PER_MM)?,
                ),
                (None, Some(b)) => {
                    let r = atlas_rect.unwrap_or_default();
                    (
                        [
                            f32::from(r[2]) * RASTER_MM_PER_PX,
                            f32::from(r[3]) * RASTER_MM_PER_PX,
                        ],
                        [0; 2],
                        [0; 2],
                        distance(b, 1.0 / RASTER_MM_PER_PX)?,
                    )
                }
                (None, None) => return Err(invalid("neither <vector> nor <bitmap>")),
            };
            let hpgl = hpgl(p);
            let colour_ref = p.text_or_empty("color-ref").to_string();
            let (pens, colours) = split_colour_ref(&colour_ref);
            let prefers_vector = matches!(p.text_or_empty("prefer-bitmap"), "no" | "false");
            let raster_symbol = match (atlas_rect, atlas_pivot) {
                (Some(rect), Some(pv)) if !prefers_vector => {
                    let id = u16::try_from(symbols.len())
                        .map_err(|_| invalid("more than 65535 symbols"))?;
                    symbols.push(SymbolDef {
                        id,
                        atlas_rect: rect,
                        pivot: pv,
                        size_mm: [
                            f32::from(rect[2]) * RASTER_MM_PER_PX,
                            f32::from(rect[3]) * RASTER_MM_PER_PX,
                        ],
                        rotates: false,
                        bitmap_angle_deg: 0.0,
                    });
                    Some(id)
                }
                _ => None,
            };
            // A pattern drawn from its bitmap steps by the bitmap size alone:
            // OpenCPN sets PADF='R' and the size to the bitmap
            // (chartsymbols.cpp:572-578) and adds the minimum distance only
            // in the vector branch (s52plib.cpp:10224-10225). The cell is
            // laid out from the bitmap's top-left (box_min 0,0); the symbol
            // keeps its own pivot.
            let (cell_mm, box_min_units) = match (raster_symbol, atlas_rect) {
                (Some(_), Some(r)) => (
                    [
                        f32::from(r[2]) * RASTER_MM_PER_PX,
                        f32::from(r[3]) * RASTER_MM_PER_PX,
                    ],
                    [0, 0],
                ),
                _ => pattern_cell(size_mm, pivot, origin, distance_mm[0]),
            };
            Ok(PatternDef {
                name: name.clone(),
                size_mm,
                pivot,
                origin,
                distance_mm,
                staggered: p.text_or_empty("filltype") == "S",
                constant_spacing: p.text_or_empty("spacing") != "V",
                drawing: HpglDrawing::parse_named(&hpgl, &pens, &name),
                hpgl,
                colour_ref,
                atlas_rect,
                atlas_pivot,
                colours,
                cell_mm,
                box_min_units,
                raster_symbol,
            })
        })()
        .map_err(ctx)?;
        insert_named(&mut list, &mut index, name, def);
    }
    Ok((list, index))
}
