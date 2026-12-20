// SPDX-License-Identifier: GPL-3.0-or-later

//! Choosing the S-52 look-up table entry for a feature and turning its
//! instruction string into drawing instructions.

use crate::instruction::{self, Instruction, Parsed, Rotation};
use crate::{Library, Lookup, LookupTable, S52Settings};
use dhruva_core::Bounds;
use dhruva_s57::{Feature, PreparedCell, Prim};

/// What conditional symbology procedures may need beyond the feature
/// itself: the other features of its cell, through a spatial query.
/// Task 6 adds what the procedures use (e.g. the depth of the enclosing
/// DEPARE); today it only gives access to the cell.
#[derive(Clone, Copy, Default)]
pub struct CellContext<'a> {
    cell: Option<&'a PreparedCell>,
}

impl<'a> CellContext<'a> {
    pub fn new(cell: &'a PreparedCell) -> CellContext<'a> {
        CellContext { cell: Some(cell) }
    }

    /// A context with no cell (features built by hand in tests).
    pub fn empty() -> CellContext<'static> {
        CellContext { cell: None }
    }

    pub fn cell(&self) -> Option<&'a PreparedCell> {
        self.cell
    }

    /// The cell's features whose bounds intersect `b`, in file order.
    pub fn features_in(&self, b: &Bounds) -> Vec<&'a Feature> {
        self.cell
            .map(|c| c.features_in(b).collect())
            .unwrap_or_default()
    }
}

/// The instruction strings for a conditional symbology procedure. Until
/// Task 6 every procedure yields a question-mark symbol.
pub fn conditional(_name: &str, _f: &Feature, _s: &S52Settings, _ctx: &CellContext) -> Vec<String> {
    vec![QUESTION_MARK.to_string()]
}

const QUESTION_MARK: &str = "SY(QUESMRK1)";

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
/// - `$SCODE...` and lower-case acronyms (`catlam7`, in OpenCPN's own
///   lower-case pseudo classes): never match an S-57 feature, since
///   features have neither; malformed ones (`COLOUR2.3.2`) match nothing.
///
/// An empty or whitespace attribute value counts as absent.
fn condition_holds(f: &Feature, acronym: &str, value: &str) -> bool {
    if acronym.starts_with('$') {
        return false;
    }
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

/// What to draw for a feature, each with its display priority (0..=9).
/// Nothing for a feature with no lookup or whose category is above
/// `s.category`; no text when `!s.text`. Instructions that cannot be
/// parsed become `SY(QUESMRK1)`.
pub fn portray(
    f: &Feature,
    lib: &Library,
    s: &S52Settings,
    ctx: &CellContext,
) -> Vec<(Instruction, u8)> {
    let Some(l) = select_lookup(f, lib) else {
        return Vec::new();
    };
    if l.category > s.category {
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
                for text in conditional(&name, f, s, ctx) {
                    // A procedure's own CS results are not expanded again.
                    for q in instruction::parse(&text) {
                        add(q, &mut out);
                    }
                }
            }
            other => add(other, &mut out),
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
