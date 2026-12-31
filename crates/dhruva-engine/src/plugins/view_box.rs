// SPDX-License-Identifier: GPL-3.0-or-later

//! Whether a box of something on the chart touches the box of the view,
//! also across the date line.
//!
//! A box's longitudes run east from `west` to `east`; `west` is kept in
//! [-180, 180) and `east` may pass 180. A view is read the same way, so it
//! may be given a turn of the world away (a wrapped map), and an `east`
//! under `west` crosses the date line.

use dhruva_core::Bounds;

/// A box on the globe, in degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewBox {
    west: f64,
    south: f64,
    east: f64,
    north: f64,
}

impl ViewBox {
    /// `None` for a box that says nothing: a number that is not finite, or
    /// `south` over `north`.
    pub fn new(west: f64, south: f64, east: f64, north: f64) -> Option<ViewBox> {
        if ![west, south, east, north].iter().all(|v| v.is_finite()) || south > north {
            return None;
        }
        let width = if east < west {
            (east - west).rem_euclid(360.0)
        } else {
            (east - west).min(360.0)
        };
        let west = (west + 180.0).rem_euclid(360.0) - 180.0;
        Some(ViewBox {
            west,
            south,
            east: west + width,
            north,
        })
    }

    /// The box of a path of (lat, lon) points, each leg the short way
    /// round, as the tiles draw it. `None` for no points.
    pub fn around(points: impl IntoIterator<Item = (f64, f64)>) -> Option<ViewBox> {
        let mut points = points.into_iter();
        let (lat, lon) = points.next()?;
        let (mut south, mut north, mut west, mut east) = (lat, lat, lon, lon);
        let (mut shift, mut before) = (0.0, lon);
        for (lat, lon) in points {
            if lon - before > 180.0 {
                shift -= 360.0;
            } else if lon - before < -180.0 {
                shift += 360.0;
            }
            before = lon;
            south = south.min(lat);
            north = north.max(lat);
            west = west.min(lon + shift);
            east = east.max(lon + shift);
        }
        ViewBox::new(west, south, east.max(west), north)
    }

    /// The smallest box kept in this form that holds both (it may be wider
    /// than it need be).
    pub fn with(self, other: ViewBox) -> ViewBox {
        let west = self.west.min(other.west);
        let east = self.east.max(other.east).min(west + 360.0);
        ViewBox {
            west,
            south: self.south.min(other.south),
            east,
            north: self.north.max(other.north),
        }
    }

    /// The narrowest box that holds all of `boxes`, the widest gap between
    /// their longitudes left outside: `west > east` crosses the date line.
    /// `None` for no boxes.
    pub fn bounds(boxes: &[ViewBox]) -> Option<Bounds> {
        let mut by_west: Vec<&ViewBox> = boxes.iter().collect();
        by_west.sort_by(|a, b| a.west.total_cmp(&b.west));
        let south = boxes.iter().map(|b| b.south).reduce(f64::min)?;
        let north = boxes.iter().map(|b| b.north).reduce(f64::max)?;
        // How far east is covered before the first box: by those that run
        // over the date line.
        let mut reach = boxes.iter().map(|b| b.east).reduce(f64::max)? - 360.0;
        let (mut gap, mut west, mut east) = (0.0, -180.0, 180.0);
        for b in by_west {
            if b.west - reach > gap {
                (gap, west, east) = (b.west - reach, b.west, reach);
            }
            reach = reach.max(b.east);
        }
        if gap > 0.0 {
            // Back into [-180, 180], and east of `west` unless it crosses.
            if east < -180.0 || (east == -180.0 && west > -180.0) {
                east += 360.0;
            } else if east > 180.0 {
                east -= 360.0;
            }
        }
        Some(Bounds {
            south,
            west,
            north,
            east,
        })
    }

    /// Whether the two boxes share a point, an edge counting.
    pub fn touches(&self, other: &ViewBox) -> bool {
        self.south <= other.north
            && self.north >= other.south
            && [-360.0, 0.0, 360.0]
                .iter()
                .any(|turn| self.west + turn <= other.east && self.east + turn >= other.west)
    }
}

#[cfg(test)]
mod tests {
    use super::ViewBox;

    fn b(west: f64, east: f64) -> ViewBox {
        ViewBox::new(west, 0.0, east, 1.0).unwrap()
    }

    #[test]
    fn boxes_touch_across_the_date_line_and_round_the_world() {
        assert!(b(170.0, 190.0).touches(&b(-175.0, -174.0)));
        assert!(b(-175.0, -174.0).touches(&b(170.0, -170.0)));
        assert!(b(180.0, 180.0).touches(&b(-180.0, -179.0)));
        assert!(b(530.0, 540.0).touches(&b(175.0, 176.0)));
        assert!(b(-180.0, 180.0).touches(&b(12.0, 13.0)));
        assert!(!b(170.0, 179.0).touches(&b(-175.0, -174.0)));
        assert!(!b(0.0, 10.0).touches(&b(10.5, 11.0)));
    }

    #[test]
    fn the_box_round_two_holds_both() {
        for (one, two) in [
            (b(170.0, 190.0), b(-170.0, -160.0)),
            (b(10.0, 20.0), b(-20.0, -10.0)),
        ] {
            let all = one.with(two);
            assert!(all.touches(&one) && all.touches(&two));
            assert!(all.touches(&b(-165.0, -165.0)) || all.touches(&b(0.0, 0.0)));
        }
    }

    #[test]
    fn a_path_is_boxed_the_short_way_round() {
        let path = ViewBox::around([(0.0, 179.0), (1.0, -179.0)]).unwrap();
        assert!(path.touches(&b(180.0, 180.0)));
        assert!(!path.touches(&b(0.0, 1.0)));
        assert_eq!(ViewBox::around([]), None);
    }
}
