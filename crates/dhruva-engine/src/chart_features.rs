// SPDX-License-Identifier: GPL-3.0-or-later

//! Every charted depth and danger near a point.
//!
//! The features come from the chart cells themselves, not from what is
//! drawn: no display category, `SCAMIN` or symbol hides one. The chart rule
//! is that of `chart-query` ([`judge`]): the finest vector chart decides,
//! place by place. An area or a line counts when any part of it is in the
//! circle; each sounding of a group counts on its own.
//!
//! Nothing here leaves something out in silence. A list that was cut says
//! what was cut, a chart that failed is named, and a call that runs out of
//! time is `Busy`. Objects may be listed twice (two charts of the same scale
//! that overlap), never merged.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::{Duration, Instant};

use dhruva_core::{Bounds, LatLon, TileId, bearing_deg, distance_nm, norm_lon, unwrap_lons};
use dhruva_plugin_protocol::HostError;
use dhruva_s57::catalogue::{attribute_name, describe_value, object_class_name};
use dhruva_s57::{Feature, Geometry};

use crate::engine::{CellSummary, ChartObject, cell_summary, chart_object};
use crate::plugins::chart_query::geom::difference;
use crate::plugins::chart_query::geom::{
    BBox, DEG_M, M_PER_NM, Pt, Shapes, bbox_meets, bbox_of_rings, canon, drop_small, is_rect,
    normalize, pt_seg_m, rect, shape_area_m2, shapes_bbox, shapes_contain, union,
};
use crate::plugins::chart_query::tile::{
    SLIVER_M2, STRUCTURES, TILE_ZOOM, area_depth, clip_area, cut_line, extract, judge, num,
    rings_in_frame, structure_depth,
};
use crate::plugins::chart_query::{CellRef, ChartData, FailedChart, MAX_TILE_LAT, tile_range};

/// The largest circle that is read.
pub const MAX_RADIUS_NM: f64 = 5.0;
/// A point or line this close to the edge of a chart's part counts as in it,
/// so nothing on the seam of two charts is lost to rounding.
const SEAM_M: f64 = 1.0;
/// Depths under this, or under the user's safety depth if that is more, come
/// before land, structures and marks; the rest after them.
const SHALLOW_M: f64 = 10.0;
/// What a plain field says for a value the catalogue has no meaning for.
const NOT_KNOWN: &str = "not known";
/// The most items of a list value that are said.
const MAX_ITEMS: usize = 8;

const DANGERS: &[&str] = &["OBSTRN", "WRECKS", "UWTROC"];
/// Classes that are there to give a depth.
const DEPTHS: &[&str] = &["SOUNDG", "DEPARE", "DRGARE", "SWPARE", "UNSARE", "DEPCNT"];
/// Over the water, with a clearance under them.
const OVERHEAD: &[&str] = &["BRIDGE", "CBLOHD", "PIPOHD", "CONVYR"];
/// Marks, cables and pipelines on the seabed, and areas with rules or
/// something to know. Buoys and beacons are known by their first letters.
const OTHERS: &[&str] = &[
    "LIGHTS", "LITVES", "LITFLT", "CBLSUB", "PIPSOL", "CBLARE", "PIPARE", "RESARE", "CTNARE",
    "PRCARE", "ACHARE", "ACHBRT", "MIPARE", "MARCUL", "DMPGRD", "OSPARE", "ICNARE", "TSSLPT",
    "TSSRON", "TSSCRS", "TSSBND", "TSEZNE", "TSELNE", "ISTZNE", "DWRTPT", "DWRTCL", "TWRTPT",
    "RCTLPT", "RCRTCL", "RECTRC", "FAIRWY", "FERYRT", "SUBTLN", "SPLARE", "CTSARE", "BERTHS",
    "WATTUR", "TIDEWY", "SNDWAV", "WEDKLP", "LOGPON", "FSHGRD", "NEWOBJ",
];

/// How deep an object is, in metres below chart datum.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FeatureDepth {
    /// The least depth charted for it. Negative: it dries by that much.
    Known(f64),
    /// It should have a depth and the chart gives none.
    NotKnown,
    /// Not a thing with a depth (a buoy, a bridge, land).
    NotGiven,
}

/// How much of the circle vector charts cover.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cover {
    None,
    Part,
    Whole,
}

/// One object in the circle.
#[derive(Debug, Clone)]
pub struct ChartFeature {
    /// The class and the attributes, decoded.
    pub object: ChartObject,
    /// Its chart, an index in [`ChartFeatures::charts`].
    pub chart: usize,
    pub depth: FeatureDepth,
    /// `DRVAL1` and `DRVAL2`: the shallow and the deep end of an area.
    pub drval1_m: Option<f64>,
    pub drval2_m: Option<f64>,
    /// `WATLEV` in the catalogue's words, or "not known".
    pub water_level: Option<String>,
    /// `QUASOU` in the catalogue's words, or "not known".
    pub sounding_quality: Option<String>,
    /// Values with no meaning in the catalogue, as "name: value". The
    /// chart file's own text.
    pub unknown_values: Vec<String>,
    /// `depth` is what the rule for ground that covers and uncovers gives,
    /// not a height the chart states.
    pub dries_by_rule: bool,
    /// Something to sail under, and the least clearance charted for it.
    pub overhead: bool,
    pub clearance_m: Option<f64>,
    /// The nearest place of it that is in the circle.
    pub nearest: LatLon,
    pub distance_nm: f64,
    /// True bearing from the centre to `nearest`; `None` at the centre.
    pub bearing_deg: Option<f64>,
    /// The centre is inside this area.
    pub centre_inside: bool,
}

/// The least depth charted in the circle, wherever it comes from.
#[derive(Debug, Clone, PartialEq)]
pub struct Shallowest {
    pub depth_m: f64,
    /// As [`ChartFeature::dries_by_rule`].
    pub dries_by_rule: bool,
    pub class: String,
    pub class_name: String,
    pub nearest: LatLon,
    pub distance_nm: f64,
    pub bearing_deg: Option<f64>,
}

/// A raster chart that covers some of the circle. Its depths are not read.
#[derive(Debug, Clone, PartialEq)]
pub struct RasterHere {
    pub name: String,
    pub scale: u32,
}

/// The answer of [`features_near`].
#[derive(Debug, Clone)]
pub struct ChartFeatures {
    pub cover: Cover,
    /// Part of the circle lies beyond 85 degrees, which is not read.
    pub beyond_limit: bool,
    /// A vector chart covers a part of the circle and gives no depth area
    /// there.
    pub depth_gap: bool,
    /// Charts that could not be read here. What a coarser chart has there
    /// is listed instead, if there is one.
    pub failed: Vec<FailedChart>,
    pub rasters: Vec<RasterHere>,
    /// The vector charts used, the finest first.
    pub charts: Vec<CellSummary>,
    /// Over every object found, also those cut from `features`. It cannot
    /// count the `depth_not_known` ones.
    pub shallowest: Option<Shallowest>,
    /// How many objects should have a depth and have none.
    pub depth_not_known: usize,
    /// How many objects were found.
    pub total: usize,
    /// The objects, the most dangerous first.
    pub features: Vec<ChartFeature>,
    /// How many of each class were cut from `features`.
    pub cut: BTreeMap<String, usize>,
    pub shallowest_cut_m: Option<f64>,
    /// Classes in or near the circle that are not listed, with their names.
    pub classes_left_out: BTreeMap<String, String>,
    /// Objects whose position could not be read.
    pub unreadable: usize,
}

impl ChartFeatures {
    /// Keeps the `n` most dangerous objects and counts the others as cut.
    pub fn keep(&mut self, n: usize) {
        while self.features.len() > n {
            if let Some(f) = self.features.pop() {
                self.count_cut(class_of(&f.object.class), f.depth);
            }
        }
    }

    fn count_cut(&mut self, class: String, depth: FeatureDepth) {
        *self.cut.entry(class).or_default() += 1;
        if let FeatureDepth::Known(d) = depth {
            self.shallowest_cut_m = Some(self.shallowest_cut_m.map_or(d, |c| c.min(d)));
        }
    }
}

/// Inland charts write some classes in lower case.
fn class_of(class: &str) -> String {
    class.to_ascii_uppercase()
}

fn is_structure(class: &str) -> bool {
    STRUCTURES.contains(&class) || class.starts_with("BCN")
}

/// Data about the chart itself; its depth range is not a depth.
fn is_meta(class: &str) -> bool {
    class.starts_with("M_")
}

/// The name of `class` in the built-in catalogue. `None`: the class is a
/// word of a chart file or its dictionary.
pub fn class_kind(class: &str) -> Option<&'static str> {
    object_class_name(class)
        .or_else(|| object_class_name(&class.to_ascii_uppercase()))
        // Inland classes are written in lower case.
        .or_else(|| object_class_name(&class.to_ascii_lowercase()))
}

/// The depth of an area of water, by the chart check's rule: ground that
/// covers and uncovers dries, whatever depth it has or lacks.
fn area_rule_m(class: &str, f: &Feature) -> Option<f64> {
    (matches!(class, "DEPARE" | "DRGARE") && matches!(f.geometry, Geometry::Area(_)))
        .then(|| area_depth(f))
        .flatten()
}

/// The least depth the feature gives.
fn charted_depth(class: &str, f: &Feature) -> Option<f64> {
    if is_meta(class) {
        return None;
    }
    let contour = (class == "DEPCNT").then(|| num(f, "VALDCO")).flatten();
    [
        num(f, "VALSOU"),
        num(f, "DRVAL1"),
        area_rule_m(class, f),
        contour,
    ]
    .into_iter()
    .flatten()
    .min_by(f64::total_cmp)
}

fn is_listed(class: &str, f: &Feature) -> bool {
    DANGERS.contains(&class)
        || DEPTHS.contains(&class)
        || OVERHEAD.contains(&class)
        || OTHERS.contains(&class)
        || class == "LNDARE"
        || class.starts_with("BOY")
        || is_structure(class)
        || matches!(f.geometry, Geometry::Soundings(_))
        // A depth is never left out, whatever has it.
        || charted_depth(class, f).is_some()
        || (!is_meta(class) && num(f, "DRVAL2").is_some())
}

fn depth_of(class: &str, f: &Feature) -> FeatureDepth {
    match charted_depth(class, f) {
        Some(d) => FeatureDepth::Known(d),
        None if DANGERS.contains(&class)
            || DEPTHS.contains(&class)
            || (is_structure(class) && structure_depth(f).is_some())
            || (!is_meta(class) && num(f, "DRVAL2").is_some()) =>
        {
            FeatureDepth::NotKnown
        }
        None => FeatureDepth::NotGiven,
    }
}

/// The time a call has.
struct Clock(Instant);

impl Clock {
    fn check(&self) -> Result<(), HostError> {
        if Instant::now() >= self.0 {
            Err(HostError::Busy)
        } else {
            Ok(())
        }
    }
}

/// The circle, in longitudes round its centre: a chart across 180 degrees is
/// one piece here.
struct Circle {
    centre: LatLon,
    /// `[lon, lat]` of the centre.
    p: Pt,
    radius_nm: f64,
    /// A box round the circle with some room, cut at the latitude limit.
    w: BBox,
    bounds: Bounds,
}

impl Circle {
    /// `None` when no part of it is within the latitude limit.
    fn new(centre: LatLon, radius_nm: f64) -> Option<Circle> {
        let pad_deg = (radius_nm * 1.01 * M_PER_NM + 2.0) / DEG_M;
        let south = (centre.lat - pad_deg).max(-MAX_TILE_LAT);
        let north = (centre.lat + pad_deg).min(MAX_TILE_LAT);
        if south >= north {
            return None;
        }
        let ratio = pad_deg.to_radians().sin() / centre.lat.to_radians().cos().max(1e-9);
        let dlon = ratio.min(1.0).asin().to_degrees();
        let w = [centre.lon - dlon, south, centre.lon + dlon, north];
        Some(Circle {
            centre,
            p: [centre.lon, centre.lat],
            radius_nm,
            w,
            bounds: Bounds {
                south,
                west: norm_lon(w[0]),
                north,
                east: norm_lon(w[2]),
            },
        })
    }

    fn radius_m(&self) -> f64 {
        self.radius_nm * M_PER_NM
    }

    fn in_box(&self, q: Pt) -> bool {
        q[0] >= self.w[0] && q[0] <= self.w[2] && q[1] >= self.w[1] && q[1] <= self.w[3]
    }

    fn place(q: Pt) -> LatLon {
        LatLon {
            lat: q[1],
            lon: norm_lon(q[0]),
        }
    }
}

/// The nearest place found so far, with its true distance.
struct Nearest<'a> {
    circle: &'a Circle,
    best: Option<(f64, Pt)>,
}

impl<'a> Nearest<'a> {
    fn new(circle: &'a Circle) -> Nearest<'a> {
        Nearest { circle, best: None }
    }

    fn point(&mut self, q: Pt) {
        if !(q[0].is_finite() && q[1].is_finite()) {
            return;
        }
        let d = distance_nm(self.circle.centre, Circle::place(q));
        if self.best.is_none_or(|(b, _)| d < b) {
            self.best = Some((d, q));
        }
    }

    fn piece(&mut self, piece: &[Pt]) {
        match piece {
            [a, b] => self.point(nearest_on(self.circle.p, *a, *b)),
            _ => piece.iter().for_each(|q| self.point(*q)),
        }
    }

    /// Everything in `shapes`: the centre itself when it is inside.
    fn shapes(&mut self, shapes: &Shapes) {
        if shapes_contain(shapes, self.circle.p) {
            self.best = Some((0.0, self.circle.p));
            return;
        }
        for ring in shapes.iter().flatten() {
            for i in 0..ring.len() {
                self.piece(&[ring[i], ring[(i + 1) % ring.len()]]);
            }
        }
    }

    fn within(&self) -> Option<(f64, Pt)> {
        self.best.filter(|(d, _)| *d <= self.circle.radius_nm)
    }
}

/// The place on `a`-`b` nearest to `p`. East-west degrees are scaled at the
/// latitude halfway to the answer, found by going round a few times.
fn nearest_on(p: Pt, a: Pt, b: Pt) -> Pt {
    let mut q = p;
    for _ in 0..3 {
        let c = ((p[1] + q[1]) / 2.0).to_radians().cos();
        let (dx, dy) = ((b[0] - a[0]) * c, b[1] - a[1]);
        let l2 = dx * dx + dy * dy;
        let t = if l2 == 0.0 {
            0.0
        } else {
            (((p[0] - a[0]) * c * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0)
        };
        q = [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])];
    }
    q
}

/// The part of the circle's box one cell is judged by.
struct Part<'a> {
    circle: &'a Circle,
    f: &'a Shapes,
    fbox: BBox,
    full: bool,
}

impl Part<'_> {
    /// `q` is in the part, or on its seam.
    fn holds(&self, q: Pt) -> bool {
        self.full || shapes_contain(self.f, q) || self.edge_within(q, SEAM_M)
    }

    fn edge_within(&self, q: Pt, m: f64) -> bool {
        self.f.iter().flatten().any(|ring| {
            (0..ring.len()).any(|i| pt_seg_m(q, ring[i], ring[(i + 1) % ring.len()]) <= m)
        })
    }

    /// One point, moved to the circle's longitudes.
    fn point(&self, p: LatLon) -> Option<(f64, Pt)> {
        let mid = self.circle.p[0];
        let q = [p.lon + 360.0 * ((mid - p.lon) / 360.0).round(), p.lat];
        if !self.circle.in_box(q) {
            return None;
        }
        let mut near = Nearest::new(self.circle);
        near.point(q);
        near.within().filter(|_| self.holds(q))
    }

    /// The pieces of a line in the part. `seam`: also those on its edge.
    fn line(&self, near: &mut Nearest, pts: &[LatLon], seam: bool) {
        let Some(first) = pts.iter().find(|p| p.lon.is_finite()) else {
            return;
        };
        let un = unwrap_lons(pts, first.lon);
        let mid = self.circle.p[0];
        let base = 360.0 * ((mid - first.lon) / 360.0).round();
        // A long line may reach the circle a turn from where it starts.
        for turn in [base - 360.0, base, base + 360.0] {
            let moved: Vec<Pt> = un.iter().map(|p| [p.lon + turn, p.lat]).collect();
            for run in moved.split(|p| !(p[0].is_finite() && p[1].is_finite())) {
                cut_line(
                    run,
                    self.circle.w,
                    self.f,
                    self.full,
                    |q| {
                        if seam {
                            self.holds(q)
                        } else {
                            self.full || shapes_contain(self.f, q)
                        }
                    },
                    |piece| near.piece(piece),
                );
            }
        }
    }

    fn area(&self, near: &mut Nearest, rings: &[Vec<LatLon>]) {
        let framed = rings_in_frame(rings, self.circle.p[0]);
        let mut thin = true;
        if !framed.is_empty() {
            near.shapes(&clip_area(
                &framed,
                self.f,
                &self.fbox,
                self.circle.w,
                self.full,
            ));
            thin = canon(&framed).iter().map(|s| shape_area_m2(s)).sum::<f64>() < SLIVER_M2;
        }
        // Cutting drops what has no width, so the outline counts too.
        if near.best.is_none_or(|(d, _)| d > 0.0) {
            for ring in rings {
                self.line(near, ring, thin);
                if let (Some(a), Some(b)) = (ring.last(), ring.first())
                    && a != b
                {
                    self.line(near, &[*a, *b], thin);
                }
            }
        }
    }
}

/// One object found, before it is read in full.
struct Found<'a> {
    cell: usize,
    feature: &'a Feature,
    class: String,
    sounding: Option<f64>,
    depth: FeatureDepth,
    distance_nm: f64,
    at: Pt,
    inside: bool,
}

impl Found<'_> {
    /// The most dangerous first: a danger of unknown depth, an area of
    /// unknown depth, shallow water, land, what stands above the water,
    /// deeper dangers, marks and rules, deeper water.
    fn tier(&self, shallow_m: f64) -> u8 {
        let c = self.class.as_str();
        let area = DEPTHS.contains(&c) && self.sounding.is_none();
        match self.depth {
            FeatureDepth::NotKnown if area => 1,
            FeatureDepth::NotKnown => 0,
            FeatureDepth::Known(d) if d < shallow_m => 2,
            _ if c == "LNDARE" => 3,
            _ if is_structure(c) || OVERHEAD.contains(&c) => 4,
            FeatureDepth::Known(_) if DANGERS.contains(&c) => 5,
            FeatureDepth::NotGiven => 6,
            FeatureDepth::Known(_) => 7,
        }
    }

    fn order(&self, o: &Found, shallow_m: f64) -> Ordering {
        let depth = |f: &Found| match f.depth {
            FeatureDepth::Known(d) => d,
            _ => f64::NEG_INFINITY,
        };
        self.tier(shallow_m)
            .cmp(&o.tier(shallow_m))
            .then(depth(self).total_cmp(&depth(o)))
            .then(self.distance_nm.total_cmp(&o.distance_nm))
            .then_with(|| self.class.cmp(&o.class))
    }

    fn bearing(&self, centre: LatLon) -> Option<f64> {
        (self.distance_nm > 0.0).then(|| bearing_deg(centre, Circle::place(self.at)))
    }

    fn dries_by_rule(&self) -> bool {
        let rule = area_rule_m(&self.class, self.feature);
        num(self.feature, "WATLEV") == Some(4.0)
            && rule.is_some()
            && rule != num(self.feature, "DRVAL1")
            && self.depth == rule.map_or(FeatureDepth::NotKnown, FeatureDepth::Known)
    }

    fn read(&self, centre: LatLon, chart: usize) -> ChartFeature {
        let f = self.feature;
        let mut unknown_values = Vec::new();
        let mut words = |a: &str| {
            let value = f.attrs.get(a).filter(|v| !v.trim().is_empty())?;
            let mut said: Vec<String> = Vec::new();
            let mut unknown = false;
            for item in value.split(',').map(str::trim) {
                // An item with no meaning comes back as it is.
                let mut meaning = describe_value(a, item);
                if meaning == item {
                    meaning = NOT_KNOWN.into();
                    unknown = true;
                }
                if said.len() < MAX_ITEMS && !said.contains(&meaning) {
                    said.push(meaning);
                }
            }
            if unknown {
                unknown_values.push(format!("{}: {value}", attribute_name(a).unwrap_or(a)));
            }
            Some(said.join(", "))
        };
        let water_level = words("WATLEV");
        let sounding_quality = words("QUASOU");
        let overhead = OVERHEAD.contains(&self.class.as_str());
        ChartFeature {
            object: chart_object(f, self.sounding, None),
            chart,
            depth: self.depth,
            drval1_m: num(f, "DRVAL1"),
            drval2_m: num(f, "DRVAL2"),
            water_level,
            sounding_quality,
            unknown_values,
            dries_by_rule: self.dries_by_rule(),
            overhead,
            clearance_m: ["VERCLR", "VERCCL", "VERCSA"]
                .iter()
                .filter_map(|a| num(f, a))
                .min_by(f64::total_cmp),
            nearest: Circle::place(self.at),
            distance_nm: self.distance_nm,
            bearing_deg: self.bearing(centre),
            centre_inside: self.inside,
        }
    }
}

/// What one cell gives.
#[derive(Default)]
struct CellFound<'a> {
    found: Vec<Found<'a>>,
    left_out: BTreeSet<String>,
    unreadable: usize,
    gap: bool,
}

fn finite(p: &LatLon) -> bool {
    p.lat.is_finite() && p.lon.is_finite()
}

/// A ring with a corner that is no place, or so wide in longitude that
/// which side is inside can't be told.
fn unplaced(ring: &[LatLon]) -> bool {
    if !ring.iter().all(finite) {
        return true;
    }
    let Some(first) = ring.first() else {
        return false;
    };
    let lons = unwrap_lons(ring, first.lon);
    let west = lons.iter().map(|p| p.lon).fold(f64::INFINITY, f64::min);
    let east = lons.iter().map(|p| p.lon).fold(f64::NEG_INFINITY, f64::max);
    east - west >= 180.0
}

fn read_cell<'a>(
    idx: usize,
    cell: &'a CellRef,
    part: &Part,
    clock: &Clock,
) -> Result<CellFound<'a>, HostError> {
    let circle = part.circle;
    let mut out = CellFound::default();
    for feature in cell.cell.features_in(&circle.bounds) {
        clock.check()?;
        let class = class_of(&feature.class);
        if !is_listed(&class, feature) {
            out.left_out.insert(class);
            continue;
        }
        let depth = depth_of(&class, feature);
        let mut add = |hit: Option<(f64, Pt)>, sounding: Option<f64>, depth, area: bool| {
            if let Some((distance_nm, at)) = hit {
                out.found.push(Found {
                    cell: idx,
                    feature,
                    class: class.clone(),
                    sounding,
                    depth,
                    distance_nm,
                    at,
                    inside: area && distance_nm == 0.0,
                });
            }
        };
        match &feature.geometry {
            Geometry::Point(p) if finite(p) => add(part.point(*p), None, depth, false),
            Geometry::Soundings(s) => {
                for (i, (p, d)) in s.iter().enumerate() {
                    if i % 256 == 0 {
                        clock.check()?;
                    }
                    if d.is_finite() {
                        add(part.point(*p), Some(*d), FeatureDepth::Known(*d), false);
                    } else {
                        add(part.point(*p), None, FeatureDepth::NotKnown, false);
                    }
                }
                out.unreadable += s.iter().filter(|(p, _)| !finite(p)).count();
            }
            Geometry::Line(parts) if parts.iter().flatten().any(finite) => {
                let mut near = Nearest::new(circle);
                for l in parts {
                    clock.check()?;
                    part.line(&mut near, l, true);
                }
                add(near.within(), None, depth, false);
            }
            Geometry::Area(rings)
                if rings.iter().flatten().any(finite) && !rings.iter().any(|r| unplaced(r)) =>
            {
                let mut near = Nearest::new(circle);
                part.area(&mut near, rings);
                add(near.within(), None, depth, true);
            }
            _ => out.unreadable += 1,
        }
    }
    // Water in the part with no depth area, as `chart-query` finds it.
    clock.check()?;
    let charted = extract(cell, circle.p[0], &circle.bounds).charted;
    let charted = union(&charted.iter().collect::<Vec<_>>());
    let gap = drop_small(difference(part.f, &charted), SLIVER_M2);
    let mut near = Nearest::new(circle);
    near.shapes(&gap);
    out.gap = near.within().is_some();
    Ok(out)
}

/// Every charted depth and danger within `radius_nm` of `at` (at most
/// [`MAX_RADIUS_NM`]), at most `max` of them listed. Out of `time`: `Busy`.
pub fn features_near(
    data: &dyn ChartData,
    at: LatLon,
    radius_nm: f64,
    max: usize,
    time: Duration,
) -> Result<ChartFeatures, HostError> {
    if !(at.lat.is_finite() && at.lon.is_finite() && at.lat.abs() <= 90.0) {
        return Err(HostError::InvalidInput("not a position".into()));
    }
    if !(radius_nm > 0.0 && radius_nm <= MAX_RADIUS_NM) {
        return Err(HostError::InvalidInput(format!(
            "the radius must be above 0 and at most {MAX_RADIUS_NM} nm"
        )));
    }
    let clock = Clock(Instant::now() + time);
    clock.check()?;
    let at = LatLon {
        lat: at.lat,
        lon: norm_lon(at.lon),
    };
    let mut out = ChartFeatures {
        cover: Cover::None,
        beyond_limit: at.lat.abs() + radius_nm * M_PER_NM / DEG_M > MAX_TILE_LAT,
        depth_gap: false,
        failed: Vec::new(),
        rasters: Vec::new(),
        charts: Vec::new(),
        shallowest: None,
        depth_not_known: 0,
        total: 0,
        features: Vec::new(),
        cut: BTreeMap::new(),
        shallowest_cut_m: None,
        classes_left_out: BTreeMap::new(),
        unreadable: 0,
    };
    let Some(circle) = Circle::new(at, radius_nm) else {
        return Ok(out);
    };
    let generation = data.generation();

    let cells = load_cells(data, &circle, &clock, &mut out)?;
    let wrect = normalize(&[rect(circle.w)]);
    let late = || clock.check().is_err();
    let judged = catch_unwind(AssertUnwindSafe(|| {
        judge(&cells, circle.p[0], circle.w, &wrect, &late)
    }))
    .map_err(|_| HostError::Failed("the charts could not be read".into()))?;
    // Judging stops early when late: that part must not be used.
    clock.check()?;
    for &i in &judged.bad {
        add_failed(&mut out.failed, failed_cell(&cells[i]));
    }
    let meets = |s: &Shapes| {
        let mut near = Nearest::new(&circle);
        near.shapes(s);
        near.within().is_some()
    };
    out.cover = if !meets(&judged.covered) {
        Cover::None
    } else if meets(&judged.uncovered) || out.beyond_limit {
        Cover::Part
    } else {
        Cover::Whole
    };

    let mut found: Vec<Found> = Vec::new();
    // Cell index to index in `charts`.
    let mut charts: BTreeMap<usize, usize> = BTreeMap::new();
    for (idx, f) in &judged.parts {
        clock.check()?;
        let cell = &cells[*idx];
        let part = Part {
            circle: &circle,
            f,
            fbox: shapes_bbox(f),
            full: is_rect(f, circle.w),
        };
        if !(shapes_contain(f, circle.p)
            || part.edge_within(circle.p, circle.radius_m() + 2.0 * SEAM_M))
        {
            continue;
        }
        match catch_unwind(AssertUnwindSafe(|| read_cell(*idx, cell, &part, &clock))) {
            Ok(got) => {
                let got = got?;
                found.extend(got.found);
                out.unreadable += got.unreadable;
                out.depth_gap |= got.gap;
                for c in got.left_out {
                    let name = object_class_name(&c).unwrap_or(&c).to_string();
                    out.classes_left_out.insert(c, name);
                }
                charts.insert(*idx, out.charts.len());
                out.charts.push(cell_summary(&cell.cell.meta));
            }
            Err(_) => {
                add_failed(&mut out.failed, failed_cell(cell));
                out.depth_gap = true;
            }
        }
    }

    for r in data.rasters_in(&circle.bounds) {
        clock.check()?;
        let rings = rings_in_frame(&r.coverage, circle.p[0]);
        // One round the world has no ring to test: its box is here.
        if rings.is_empty()
            || (bbox_meets(&bbox_of_rings(&rings), &circle.w) && meets(&normalize(&rings)))
        {
            out.rasters.push(RasterHere {
                name: r.name,
                scale: r.scale,
            });
        }
    }

    let shallow_m = data.safety_depth_m().max(SHALLOW_M);
    found.sort_by(|a, b| a.order(b, shallow_m));
    out.total = found.len();
    out.depth_not_known = found
        .iter()
        .filter(|f| f.depth == FeatureDepth::NotKnown)
        .count();
    out.shallowest = found
        .iter()
        .filter_map(|f| match f.depth {
            FeatureDepth::Known(d) => Some((d, f)),
            _ => None,
        })
        .min_by(|(a, f), (b, g)| a.total_cmp(b).then(f.distance_nm.total_cmp(&g.distance_nm)))
        .map(|(depth_m, f)| Shallowest {
            depth_m,
            dries_by_rule: f.dries_by_rule(),
            class: f.class.clone(),
            class_name: object_class_name(&f.class).unwrap_or(&f.class).to_string(),
            nearest: Circle::place(f.at),
            distance_nm: f.distance_nm,
            bearing_deg: f.bearing(at),
        });
    for f in found.iter().skip(max) {
        out.count_cut(f.class.clone(), f.depth);
    }
    out.features = found
        .iter()
        .take(max)
        .map(|f| f.read(at, charts.get(&f.cell).copied().unwrap_or(0)))
        .collect();
    clock.check()?;
    // The charts changed meanwhile: this may be half of each.
    if data.generation() != generation {
        return Err(HostError::Busy);
    }
    Ok(out)
}

fn failed_cell(c: &CellRef) -> FailedChart {
    FailedChart {
        name: c.cell.meta.name.clone(),
        bounds: None,
    }
}

fn add_failed(failed: &mut Vec<FailedChart>, f: FailedChart) {
    if !failed.contains(&f) {
        failed.push(f);
    }
}

/// The cells of every tile the circle's box touches, each once.
fn load_cells(
    data: &dyn ChartData,
    circle: &Circle,
    clock: &Clock,
    out: &mut ChartFeatures,
) -> Result<Vec<CellRef>, HostError> {
    let mut cells: Vec<CellRef> = Vec::new();
    let mut seen = BTreeSet::new();
    // Wider than the box, so no edge of it is left out.
    let reach_m = circle.radius_m() * 1.03 + 10.0;
    for (x, y) in tile_range(circle.centre.lat, circle.centre.lon, reach_m)? {
        clock.check()?;
        let got = data.tile_cells(TileId { z: TILE_ZOOM, x, y });
        for f in got.failed {
            if f.bounds.is_none_or(|b| b.intersects(&circle.bounds)) {
                add_failed(&mut out.failed, f);
            }
        }
        for c in got.cells {
            let s = &c.cell.cell;
            // One file may be loaded anew for each tile, or lie in two
            // folders.
            let key = (
                c.name.clone(),
                c.rank,
                s.edition,
                s.update,
                s.features.len(),
                [s.bounds.south, s.bounds.west, s.bounds.north, s.bounds.east].map(f64::to_bits),
            );
            if !seen.insert(key) {
                continue;
            }
            if s.covers_nothing {
                // Too wide to say where it holds.
                if s.bounds.intersects(&circle.bounds) {
                    add_failed(&mut out.failed, failed_cell(&c));
                }
                continue;
            }
            cells.push(c);
        }
    }
    Ok(cells)
}
