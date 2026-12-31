// SPDX-License-Identifier: GPL-3.0-or-later

//! Choosing the S-52 look-up table entry for a feature and turning its
//! instruction string into drawing instructions.

use crate::colours::DANGER_EDGE;
use crate::csp::{self, conditional};
use crate::instruction::{self, Instruction, LineKind, Parsed, Rotation};
use crate::{DisplayCategory, Library, Lookup, LookupTable, S52Settings};
use dhruva_core::{Bounds, LatLon, rings_contain};
use dhruva_s57::{CellSource, Feature, Geometry, PreparedCell, Prim, depth_contours};
use std::borrow::Cow;

/// What conditional symbology procedures need beyond the feature itself:
/// the other features of its cell (for the depth area around a danger)
/// and the cell's depth contour values (for choosing the safety contour).
#[derive(Clone, Default)]
pub struct CellContext<'a> {
    source: Source<'a>,
    /// Every DEPCNT VALDCO of the cell, sorted, without repeats. Borrowed
    /// from a prepared cell (made once per cell, so a context per tile
    /// costs nothing), owned for a plain list of features.
    contours_m: Cow<'a, [f64]>,
}

#[derive(Clone, Copy, Default)]
enum Source<'a> {
    #[default]
    None,
    Cell(&'a PreparedCell),
    /// Features without a spatial index (tests, small sets).
    Slice(&'a [Feature]),
}

impl<'a> CellContext<'a> {
    pub fn new(cell: &'a PreparedCell) -> CellContext<'a> {
        CellContext {
            source: Source::Cell(cell),
            contours_m: Cow::Borrowed(cell.depth_contours_m()),
        }
    }

    /// A context over a plain list of features, searched one by one.
    pub fn from_features(features: &'a [Feature]) -> CellContext<'a> {
        CellContext {
            source: Source::Slice(features),
            contours_m: Cow::Owned(depth_contours(features)),
        }
    }

    /// A context with no cell (features built by hand in tests). Nothing
    /// is around a feature and the cell has no contours.
    pub fn empty() -> CellContext<'static> {
        CellContext::default()
    }

    pub fn cell(&self) -> Option<&'a PreparedCell> {
        match self.source {
            Source::Cell(c) => Some(c),
            _ => None,
        }
    }

    /// Whether `f` is an obstruction, wreck or rock area of a CM93 cell.
    /// CM93 cuts its shape out of the depth area round it, so it is always
    /// shown and always filled: else a gap is left (issue 359).
    pub(crate) fn is_cm93_danger_area(&self, f: &Feature) -> bool {
        f.prim == Prim::Area
            && is_danger(&f.class)
            && self
                .cell()
                .is_some_and(|c| c.cell.source == CellSource::Cm93)
    }

    /// Whether `f` is a drying flat of a CM93 cell: its `ITDARE`, a depth
    /// area with `WATLEV` 4 (S-57's own depth areas have no `WATLEV`),
    /// mostly with no depth at all (issue 362).
    pub(crate) fn is_cm93_drying_flat(&self, f: &Feature) -> bool {
        f.class == "DEPARE"
            && f.prim == Prim::Area
            && csp::covers_and_uncovers(f)
            && self
                .cell()
                .is_some_and(|c| c.cell.source == CellSource::Cm93)
    }

    /// The cell's features whose bounds intersect `b`, in file order.
    pub fn features_in(&self, b: &Bounds) -> Vec<&'a Feature> {
        match self.source {
            Source::None => Vec::new(),
            Source::Cell(c) => c.features_in(b).collect(),
            Source::Slice(s) => s.iter().filter(|f| f.bounds.intersects(b)).collect(),
        }
    }

    /// The contour drawn as the safety contour: the cell's contour at the
    /// safety depth, else its shallowest contour deeper than it (S-52
    /// DEPCNT02), whatever `s.deep_m` is. None when the cell has no such
    /// contour. Chosen on each call, so a new setting applies at once.
    ///
    /// OpenCPN's `s57chart::SetSafetyContour` also drops a contour deeper
    /// than the deep contour; S-52 does not, and neither does this.
    pub fn safety_contour_m(&self, s: &S52Settings) -> Option<f64> {
        self.contours_m.iter().copied().find(|v| *v >= s.safety_m)
    }

    /// The first depth area (DEPARE or DRGARE area, in file order) that
    /// contains `p` (OpenCPN's `s57chart::GetAssociatedObjects`).
    pub fn depth_area_at(&self, p: LatLon) -> Option<&'a Feature> {
        let b = Bounds {
            south: p.lat,
            west: p.lon,
            north: p.lat,
            east: p.lon,
        };
        self.features_in(&b).into_iter().find(|f| {
            matches!(f.class.as_str(), "DEPARE" | "DRGARE")
                && f.prim == Prim::Area
                && matches!(&f.geometry, Geometry::Area(rings) if rings_contain(rings, p))
        })
    }
}

/// The display priority of the depth areas (S-52 "Group 1").
const DEPTH_AREA_PRIORITY: u8 = 1;

pub(crate) fn is_opaque_fill(i: &Instruction) -> bool {
    matches!(
        i,
        Instruction::AreaFill {
            transparency: 0,
            ..
        }
    )
}

pub(crate) fn is_danger(class: &str) -> bool {
    matches!(class, "WRECKS" | "OBSTRN" | "UWTROC")
}

fn table_for(prim: Prim) -> LookupTable {
    match prim {
        Prim::Area => LookupTable::PlainBoundaries,
        Prim::Point => LookupTable::Simplified,
        Prim::Line => LookupTable::Lines,
    }
}

/// Whether one lookup condition `(acronym, value)` holds for `f`.
///
/// The library keeps an `attrib-code` as its first six characters (the
/// attribute acronym) and the rest (the value). Forms in the file:
/// - `CATLAM1`, `DRVAL10`: the attribute equals the number or text.
/// - `COLOUR3,4,3`: a list; the feature's list must equal it as a whole,
///   same order ("3" does not match "3,4,3" nor the reverse). Numbers
///   compare as numbers ("1" equals "1.0"), anything else as text.
/// - `ORIENT` (bare acronym): the attribute is present with some value.
/// - `DRVAL1?`: the attribute is absent or empty.
/// - `$SCODE...` (OpenCPN's `$AREAS`, `$LINES` pseudo classes, whose CM93
///   features carry a `$SCODE` attribute) match like any other attribute.
///   Lower-case acronyms (`catlam7`, in OpenCPN's own lower-case pseudo
///   classes) match a feature that has that attribute, which an S-57
///   feature never does; malformed ones (`COLOUR2.3.2`) match nothing.
///
/// An empty or whitespace attribute value counts as absent.
fn condition_holds(f: &Feature, acronym: &str, value: &str) -> bool {
    let have = f
        .attrs
        .get(acronym)
        .map(|v| v.trim())
        .filter(|v| !v.is_empty());
    match (value, have) {
        ("?", have) => have.is_none(),
        ("", have) => have.is_some(),
        (_, None) => false,
        (want, Some(have)) => lists_equal(want, have),
    }
}

fn lists_equal(a: &str, b: &str) -> bool {
    let mut a = a.split(',');
    let mut b = b.split(',');
    loop {
        match (a.next(), b.next()) {
            (None, None) => return true,
            (Some(x), Some(y)) if item_equal(x.trim(), y.trim()) => {}
            _ => return false,
        }
    }
}

fn item_equal(x: &str, y: &str) -> bool {
    match (x.parse::<f64>(), y.parse::<f64>()) {
        (Ok(x), Ok(y)) => x == y,
        _ => x == y,
    }
}

/// The lookup for a feature: among those of its class whose conditions all
/// hold, the one with most conditions; ties go to the earlier in the file.
/// A lookup without conditions always holds, so the first of those is the
/// fallback.
pub fn select_lookup<'l>(f: &Feature, lib: &'l Library) -> Option<&'l Lookup> {
    let mut best: Option<&Lookup> = None;
    for l in lib.lookups(&f.class, table_for(f.prim)) {
        if l.prim != f.prim || !l.attr_match.iter().all(|(a, v)| condition_holds(f, a, v)) {
            continue;
        }
        if best.is_none_or(|b| l.attr_match.len() > b.attr_match.len()) {
            best = Some(l);
        }
    }
    best
}

/// [`select_lookup`], but two CM93 areas take a plain lookup (one with no
/// conditions): a danger area with none of its own (a rock area) that of an
/// obstruction, and a drying flat that of a depth area, not the "no depth"
/// one.
pub(crate) fn lookup_for<'l>(
    f: &Feature,
    lib: &'l Library,
    ctx: &CellContext,
) -> Option<&'l Lookup> {
    let plain = |class: &str| {
        lib.lookups(class, table_for(Prim::Area))
            .iter()
            .find(|l| l.prim == Prim::Area && l.attr_match.is_empty())
    };
    if ctx.is_cm93_drying_flat(f) {
        return plain("DEPARE");
    }
    select_lookup(f, lib).or_else(|| {
        ctx.is_cm93_danger_area(f)
            .then(|| plain("OBSTRN"))
            .flatten()
    })
}

/// What to draw for a feature, each with its display priority (0..=9).
/// Nothing for a feature with no lookup or whose category is above
/// `s.category`, unless a conditional procedure moves it to the base
/// category (an isolated danger, the safety contour) or it is a sounding
/// and `s.show_soundings`; no text when
/// `!s.text`. Instructions that cannot be parsed become `SY(QUESMRK1)`.
pub fn portray(
    f: &Feature,
    lib: &Library,
    s: &S52Settings,
    ctx: &CellContext,
) -> Vec<(Instruction, u8)> {
    match lookup_for(f, lib, ctx) {
        Some(l) => portray_lookup(f, l, s, ctx),
        None => Vec::new(),
    }
}

/// Whether `f` is moved to the DISPLAYBASE category: a CM93 danger area
/// ([`CellContext::is_cm93_danger_area`]), an area of group 1, or one a
/// conditional procedure of lookup `l` moves there (ruling R6). The library
/// puts dredged and unsurveyed areas in Standard, but they are cut out of
/// the depth areas: hidden, they would leave a hole.
fn promoted(f: &Feature, l: &Lookup, s: &S52Settings, ctx: &CellContext) -> bool {
    ctx.is_cm93_danger_area(f)
        || is_group_1_area(f)
        || instruction::parse(&l.instruction)
            .iter()
            .any(|p| matches!(p, Parsed::Cs(name) if csp::promoted_to_base(name, f, s, ctx)))
}

/// S-52 group 1: the area objects that fill the chart's background.
const GROUP_1: [&str; 7] = [
    "DEPARE", "DRGARE", "LNDARE", "UNSARE", "PONTON", "FLODOC", "HULKES",
];

/// DEPARE lines are contours, not group 1.
fn is_group_1_area(f: &Feature) -> bool {
    f.prim == Prim::Area && GROUP_1.contains(&f.class.as_str())
}

/// Whether SCAMIN may never hide `f`, drawn by lookup `l`. S-52 says SCAMIN
/// does not apply to Display Base, group 1 or meta objects (OpenCPN,
/// `s52plib.cpp`, checks the lookup's category and group-1 priority). A
/// feature a conditional procedure moves to Display Base (an isolated
/// danger, the safety contour: rulings R6, R7c) is exempt too.
pub fn scamin_exempt(f: &Feature, l: &Lookup, s: &S52Settings, ctx: &CellContext) -> bool {
    l.category == DisplayCategory::Base
        || l.priority == 1
        || f.class.starts_with("M_")
        // Group 1 areas among them; DEPARE lines are contours, which SCAMIN
        // thins (the safety contour excepted).
        || promoted(f, l, s, ctx)
}

/// [`portray`] with the lookup already chosen ([`select_lookup`]).
pub fn portray_lookup(
    f: &Feature,
    l: &Lookup,
    s: &S52Settings,
    ctx: &CellContext,
) -> Vec<(Instruction, u8)> {
    // The depth numbers switch shows soundings, and only them, below All.
    let asked = s.show_soundings && f.class == "SOUNDG";
    if l.category > s.category && !asked && !promoted(f, l, s, ctx) {
        return Vec::new();
    }
    let mut out = Vec::new();
    let add = |p: Parsed, out: &mut Vec<(Instruction, u8)>| match p {
        Parsed::Instr(i) => out.push((resolve_rotation(i, f), l.priority)),
        Parsed::Text(t) => {
            if s.text {
                out.extend(t.resolve(f).map(|i| (i, l.priority)));
            }
        }
        _ => out.push((question_mark(), l.priority)),
    };
    for p in instruction::parse(&l.instruction) {
        match p {
            Parsed::Cs(name) => {
                let results = conditional(&name, f, s, ctx);
                let stop = !results.is_empty();
                for text in results {
                    // A procedure's own CS results are not expanded again.
                    for q in instruction::parse(&text) {
                        add(q, &mut out);
                    }
                }
                // As OpenCPN: once a CS returns rules, the rest of the
                // lookup is not drawn (s52plib.cpp:7722, :9971 at commit
                // 2a3f08c2). Only OBSTRN's CATOBS 6 lookups have rules
                // after a CS, and OBSTRN04 returns the same ones, so
                // drawing them would double the pattern and the edge.
                if stop {
                    break;
                }
            }
            other => add(other, &mut out),
        }
    }
    if ctx.is_cm93_danger_area(f) {
        // One opaque fill, chosen here, in place of any the lookup or its
        // procedure gave, just above the depth areas: what lies on the
        // danger's area stays visible.
        out.retain(|(i, _)| !is_opaque_fill(i));
        let fill = Instruction::AreaFill {
            colour: csp::cm93_danger_fill(f, s, ctx).to_string(),
            transparency: 0,
        };
        out.insert(0, (fill, DEPTH_AREA_PRIORITY));
        for (i, _) in &mut out {
            if let Instruction::Line {
                style: LineKind::Dotted,
                colour,
                ..
            } = i
            {
                *colour = DANGER_EDGE.to_string();
            }
        }
    }
    out
}

fn question_mark() -> Instruction {
    Instruction::Symbol {
        name: "QUESMRK1".to_string(),
        rotation: Rotation::None,
    }
}

/// `SY(name,ORIENT)`: read the angle from the feature.
fn resolve_rotation(i: Instruction, f: &Feature) -> Instruction {
    match i {
        Instruction::Symbol {
            name,
            rotation: Rotation::Attribute(a),
        } => {
            let rotation = f
                .attrs
                .get(&a)
                .and_then(|v| v.trim().parse::<f32>().ok())
                .filter(|d| d.is_finite())
                .map_or(Rotation::None, Rotation::Degrees);
            Instruction::Symbol { name, rotation }
        }
        other => other,
    }
}
