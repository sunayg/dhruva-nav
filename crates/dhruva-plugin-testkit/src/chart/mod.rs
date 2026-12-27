// SPDX-License-Identifier: Apache-2.0 OR MIT
//! A fake `chart-query` service made from a small GeoJSON file (spec §7.5).
//!
//! # The file
//!
//! A GeoJSON `FeatureCollection`. Each feature has `properties.kind`:
//!
//! | `kind` | Geometry | More properties | Meaning |
//! |---|---|---|---|
//! | `coverage` | Polygon, MultiPolygon | `chart` (name), `finest` (whole number) | The area a vector chart covers. A larger `finest` is a finer chart (ENC above CM93). |
//! | `land` | Polygon, MultiPolygon | `chart` | Land in that chart. |
//! | `depth-area` | Polygon, MultiPolygon | `chart`, `depth_m` | Water in that chart whose shallowest depth is `depth_m`. Where a chart has no depth area, its water is deep. |
//! | `danger` | Point, MultiPoint | `chart`, `depth_m` | A rock, wreck or the like. At `depth_m` 0 or less it dries: it counts as land. |
//! | `base-land` | Polygon, MultiPolygon | none | The coast of the built-in base map. It counts only where no chart covers. |
//!
//! Coordinates are `[lon, lat]`. A polygon that crosses 180° may be cut there
//! in two, or may use longitudes past 180 (170 to 190); neighbouring
//! vertices must be less than 180° apart. Charts that touch must share their
//! corner coordinates exactly (lines less than 1e-11° apart count as one), or
//! the seam between them counts as an edge. The same goes for the parts of one
//! feature: a gap between them, however thin, keeps its edges.
//!
//! # What it answers
//!
//! The rules of `chart-query` in `reserved.wit`, all of them: worst class
//! first, great circles, clearance looked for beyond chart edges, each place
//! judged by the finest chart that covers it, the base map with a berth of
//! at least 2 nm, `unknown` never `clear`. See [`ChartSet::check_segment`]
//! for how the path is followed and why it cannot step over land, and
//! [`ChartSet::safety_mask`] for the mask.

mod geojson;
mod query;

use crate::chart::geom::{Member, Poly};
pub(crate) mod geom;
pub use query::CheckOptions;

/// The charts of one fake service. Make one with [`ChartSet::from_geojson`].
#[derive(Debug, Clone)]
pub struct ChartSet {
    pub(crate) arena: Vec<Poly>,
    /// Land of vector charts, and dangers that dry.
    pub(crate) land: Vec<Member>,
    /// Depth areas (`depth_m` is the area's shallowest depth).
    pub(crate) depth: Vec<Member>,
    /// Dangers under water (`depth_m` above 0).
    pub(crate) dangers: Vec<Member>,
    /// Base-map land at places no vector chart covers.
    pub(crate) base: Vec<Member>,
    /// Everywhere no vector chart covers.
    pub(crate) unknown: Member,
    /// Everywhere some vector chart covers.
    pub(crate) covered: Member,
    safety_depth_m: f64,
}

impl ChartSet {
    /// No charts at all: every place is uncharted.
    pub fn empty() -> ChartSet {
        ChartSet::build(Vec::new(), Vec::new(), Vec::new())
    }

    /// The chart's S-52 safety depth the fake reports (default 10 m).
    pub fn with_safety_depth_m(mut self, m: f64) -> ChartSet {
        self.safety_depth_m = m;
        self
    }

    pub fn safety_depth_m(&self) -> f64 {
        self.safety_depth_m
    }
}
