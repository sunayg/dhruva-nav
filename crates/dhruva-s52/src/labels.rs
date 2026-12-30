// SPDX-License-Identifier: GPL-3.0-or-later

//! Label placement: point symbols and texts are placed one by one. A
//! forced label is always placed; the builder forces every symbol (ruling
//! R17), so only a text whose box overlaps a box already placed is
//! dropped (a major light's text only for a danger or another text). Placed symbols
//! still reserve their boxes.
//!
//! Boxes are in tile units. A label's own boxes never collide with each
//! other, nor with other labels of the same feature (a buoy's name may
//! touch the buoy).

use std::collections::HashMap;

/// An axis-aligned box in tile units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rect {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

impl Rect {
    fn overlaps(&self, o: &Rect) -> bool {
        self.x0 < o.x1 && o.x0 < self.x1 && self.y0 < o.y1 && o.y0 < self.y1
    }

    fn finite(&self) -> bool {
        [self.x0, self.y0, self.x1, self.y1]
            .iter()
            .all(|v| v.is_finite())
    }
}

/// What a label is dropped for when it would overlap it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum GivesWay {
    /// A symbol: always placed.
    Never,
    /// The text of a major light: placed over marks and depth figures, not
    /// over a danger or a text.
    ToDangers,
    /// Any other text.
    ToAll,
}

/// Side of a grid bucket, in tile units.
const BUCKET: f64 = 512.0;
/// Buckets a box may span on each axis before it is put in one big list
/// (guards against huge boxes).
const MAX_SPAN: i64 = 32;

/// The boxes placed so far, in a coarse grid for quick search.
#[derive(Default)]
pub(crate) struct Placer {
    /// The box, its owner, and whether a major light's text gives way to it.
    placed: Vec<(Rect, u64, bool)>,
    grid: HashMap<(i64, i64), Vec<usize>>,
    big: Vec<usize>,
}

impl Placer {
    fn span(r: &Rect) -> Option<(i64, i64, i64, i64)> {
        let b = |v: f64| (v / BUCKET).floor() as i64;
        let s = (b(r.x0), b(r.y0), b(r.x1), b(r.y1));
        (s.2 - s.0 <= MAX_SPAN && s.3 - s.1 <= MAX_SPAN).then_some(s)
    }

    fn collides(&self, r: &Rect, owner: u64, solid_only: bool) -> bool {
        let hit = |i: &usize| {
            let (p, o, solid) = &self.placed[*i];
            *o != owner && (*solid || !solid_only) && p.overlaps(r)
        };
        if self.big.iter().any(hit) {
            return true;
        }
        match Self::span(r) {
            Some((x0, y0, x1, y1)) => (x0..=x1).any(|x| {
                (y0..=y1).any(|y| self.grid.get(&(x, y)).is_some_and(|v| v.iter().any(hit)))
            }),
            None => (0..self.placed.len()).any(|i| hit(&i)),
        }
    }

    fn add(&mut self, r: Rect, owner: u64, solid: bool) {
        let i = self.placed.len();
        self.placed.push((r, owner, solid));
        match Self::span(&r) {
            Some((x0, y0, x1, y1)) => {
                for x in x0..=x1 {
                    for y in y0..=y1 {
                        self.grid.entry((x, y)).or_default().push(i);
                    }
                }
            }
            None => self.big.push(i),
        }
    }

    /// Places a label made of `boxes` for feature `owner`. Returns false
    /// (and places nothing) when a box overlaps one of another feature that
    /// `gives_way` counts. `danger`: it is a wreck's, rock's or
    /// obstruction's symbol. A box that is not finite is never placed.
    pub fn place(&mut self, boxes: &[Rect], owner: u64, gives_way: GivesWay, danger: bool) -> bool {
        if boxes.iter().any(|r| !r.finite()) {
            return false;
        }
        let blocked = match gives_way {
            GivesWay::Never => false,
            GivesWay::ToDangers => boxes.iter().any(|r| self.collides(r, owner, true)),
            GivesWay::ToAll => boxes.iter().any(|r| self.collides(r, owner, false)),
        };
        if blocked {
            return false;
        }
        for r in boxes {
            self.add(*r, owner, gives_way != GivesWay::Never || danger);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: f64, y: f64) -> Rect {
        Rect {
            x0: x,
            y0: y,
            x1: x + 10.0,
            y1: y + 10.0,
        }
    }

    #[test]
    fn second_overlapping_box_is_dropped() {
        let mut p = Placer::default();
        assert!(p.place(&[r(0.0, 0.0)], 1, GivesWay::ToAll, false));
        assert!(!p.place(&[r(5.0, 5.0)], 2, GivesWay::ToAll, false));
        // Touching is not overlapping.
        assert!(p.place(&[r(10.0, 0.0)], 3, GivesWay::ToAll, false));
        // Same feature: allowed.
        assert!(p.place(&[r(-2.0, 2.0)], 1, GivesWay::ToAll, false));
        // Forced: always.
        assert!(p.place(&[r(1.0, 1.0)], 4, GivesWay::Never, false));
        // Across buckets.
        assert!(p.place(&[r(1000.0, 1000.0)], 5, GivesWay::ToAll, false));
        assert!(!p.place(&[r(1005.0, 995.0)], 6, GivesWay::ToAll, false));
        // A huge box.
        let huge = Rect {
            x0: -1e9,
            y0: -1e9,
            x1: 1e9,
            y1: 1e9,
        };
        assert!(!p.place(&[huge], 7, GivesWay::ToAll, false));
        assert!(!p.place(&[r(f64::NAN, 0.0)], 8, GivesWay::Never, false));
    }

    #[test]
    fn a_major_lights_text_gives_way_to_dangers_and_texts() {
        let mut p = Placer::default();
        assert!(p.place(&[r(0.0, 0.0)], 1, GivesWay::Never, false));
        assert!(p.place(&[r(5.0, 5.0)], 2, GivesWay::ToDangers, false));
        // Not over a rock.
        assert!(p.place(&[r(100.0, 0.0)], 5, GivesWay::Never, true));
        assert!(!p.place(&[r(105.0, 5.0)], 6, GivesWay::ToDangers, false));
        // Not over another text, a major light's or not.
        assert!(!p.place(&[r(12.0, 12.0)], 3, GivesWay::ToDangers, false));
        assert!(!p.place(&[r(12.0, 12.0)], 4, GivesWay::ToAll, false));
    }
}
