// SPDX-License-Identifier: GPL-3.0-or-later

//! S-57 cell reader: a base cell (`.000`), with or without its update files,
//! read into dataset parameters and features with their geometry (IHO S-57
//! Edition 3.1, Part 3).
//!
//! Records are read in two passes, so their order in the file does not
//! matter. A feature that points at a missing or unusable vector record
//! keeps the rest of its geometry, and is dropped if none is left; the
//! cell still opens.

use crate::geometry::{self, NodeId, UsedEdge};
use crate::iso8211::Iso8211;
use crate::raw::{RCNM_VC, RCNM_VE, RCNM_VI, Raw, RawFeature, corrupt};
use crate::update::{self, UpdateIssue};
use crate::{S57Error, catalogue};
use dhruva_core::{Bounds, LatLon, norm_lon, rings_contain, unwrap_lons};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

/// A feature's shape. Rings and line parts are lists of points; rings are
/// closed (last point = first).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Geometry {
    Point(LatLon),
    /// Soundings and their depths in metres.
    Soundings(Vec<(LatLon, f64)>),
    /// One or more line parts.
    Line(Vec<Vec<LatLon>>),
    /// Rings: first the outer ring (clockwise), then the holes
    /// (counter-clockwise).
    Area(Vec<Vec<LatLon>>),
}

/// S-57 geometric primitive of a feature.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Prim {
    Point,
    Line,
    Area,
}

/// A run of points a line instruction strokes, and the QUAPOS of the
/// edges it was made from (S-57 keeps QUAPOS on edges).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StrokePart {
    pub points: Vec<LatLon>,
    pub quapos: Option<u8>,
    /// The edges in this part that other line or area features of the
    /// cell use too, in order. A shared edge is stroked once, by the
    /// feature with the highest display priority (as OpenCPN).
    pub shared: Vec<EdgeSpan>,
}

/// One shared edge of a [`StrokePart`]: its VE record id and the indexes
/// in `points` of its first and last point.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EdgeSpan {
    pub id: u32,
    pub first: u32,
    pub last: u32,
}

/// One S-57 feature object.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Feature {
    /// Object class acronym (`DEPARE`), or its code as text if unknown.
    pub class: String,
    pub prim: Prim,
    /// Attribute acronym (`DRVAL1`, or the code as text if unknown) to value,
    /// national attributes (NATF) included.
    pub attrs: BTreeMap<String, String>,
    pub geometry: Geometry,
    pub bounds: Bounds,
    /// SCAMIN: the smallest scale (largest denominator) to show it at.
    pub scamin: Option<u32>,
    /// The parts a line instruction strokes: edges in feature order,
    /// joined while they continue and have the same QUAPOS. An area leaves
    /// out its cell-limit edges (USAG 3) and masked edges (MASK 1). `None`
    /// when no edge was left out, no edge has QUAPOS and no edge is shared
    /// with another line or area: then the geometry is stroked.
    pub strokes: Option<Vec<StrokePart>>,
    /// Index into [`S57Cell::areas`] of the data area this feature is in.
    #[serde(default)]
    pub area: Option<u16>,
}

/// Where a cell came from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CellSource {
    #[default]
    S57,
    Cm93,
}

/// Rank scale of a CM93 cell: below every other chart.
pub const CM93_RANK: u32 = u32::MAX - 1;
/// Rank scale of a tile pack that cuts CM93: above CM93 only.
pub const PACK_OVER_CM93_RANK: u32 = u32::MAX - 2;

/// A data area of a cell (CM93): one patch of ground with its own position
/// offset.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CellArea {
    /// Stable key of the area, used to store its offset.
    pub key: String,
    /// Name shown to the user.
    pub label: String,
    /// The area's outer ring before any offset.
    pub ring_raw: Vec<LatLon>,
    pub mid_lat: f64,
    /// (east, north) offset in metres, as applied.
    pub offset_m: (f64, f64),
    /// The chart's own WGS 84 shift, if it has one, as the offset that
    /// applies it: ground metres (east, north), the same units and sign
    /// as `offset_m`.
    pub wgs_shift_m: Option<(f64, f64)>,
}

/// A cell: a base cell and the update files applied to it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct S57Cell {
    /// Dataset name without its extension (`US5NY1DE`).
    pub name: String,
    pub edition: u32,
    /// The last update applied (the base's UPDN if none was).
    pub update: u32,
    /// DSID ISDT of the base or of the last update applied, `YYYYMMDD`.
    pub issue_date: String,
    /// Compilation scale denominator (DSPM CSCL).
    pub compilation_scale: u32,
    /// Where the cell has data, as rings read even-odd: every ring (outer
    /// rings and holes) of the `M_COVR` areas with `CATCOV=1`, then every
    /// ring of each `M_COVR` area with `CATCOV=2` (no coverage) that lies
    /// inside the `CATCOV=1` rings (a point inside the area, even-odd over
    /// its own rings, is inside them). A `CATCOV=2` area beside the
    /// `CATCOV=1` areas, round them, or filling one of their holes is
    /// already uncovered and is left out: added, it would read as covered.
    /// Empty when the cell has no `CATCOV=1` area.
    pub coverage: Vec<Vec<LatLon>>,
    /// The cell is too wide to have a coverage ring (it spans 180° of
    /// longitude or more, or wraps the world): `coverage` is empty and
    /// `bounds` is the full-width band. It covers nothing for quilting and
    /// masking, but its objects are drawn and picked in the band.
    pub covers_nothing: bool,
    /// The box round the cell's data. `west` may be greater than `east`:
    /// the box then crosses 180°. A cell that `covers_nothing` has the
    /// full width, −180 to 180, within the latitudes of its data. Features
    /// 180° of longitude or wider are dropped when the cell is read.
    pub bounds: Bounds,
    pub features: Vec<Feature>,
    /// Update files that were not applied, and why.
    pub update_issues: Vec<UpdateIssue>,
    /// Where the cell was read from.
    #[serde(default)]
    pub source: CellSource,
    /// Data areas (CM93); empty for an S-57 cell.
    #[serde(default)]
    pub areas: Vec<CellArea>,
}

/// A feature whose longitude span (followed point to point) reaches this
/// many degrees is not drawn across the map. A cell whose coverage does is
/// opened as a cell that covers nothing (`S57Cell::covers_nothing`).
const MAX_SPAN_DEG: f64 = 180.0;

/// S-57 attribute code of QUAPOS (quality of position).
const QUAPOS: u16 = 402;

/// An edge ready to use: its nodes, every point and its QUAPOS.
struct Edge {
    begin: NodeId,
    end: NodeId,
    points: Vec<LatLon>,
    quapos: Option<u8>,
}

struct Builder<'a> {
    raw: &'a Raw,
    comf: f64,
    somf: f64,
    edges: HashMap<u32, Edge>,
    /// Edges that more than one line or area feature uses.
    shared: HashSet<u32>,
}

impl Builder<'_> {
    fn latlon(&self, y: i64, x: i64) -> LatLon {
        LatLon {
            lat: y as f64 / self.comf,
            lon: x as f64 / self.comf,
        }
    }

    fn node_point(&self, rcnm: u8, id: u32) -> Option<LatLon> {
        let v = self.raw.vectors.get(&(rcnm, id))?;
        v.sg2d.first().map(|&(y, x)| self.latlon(y, x))
    }

    fn build_edges(&mut self) {
        for (&(rcnm, id), v) in &self.raw.vectors {
            if rcnm != RCNM_VE {
                continue;
            }
            let (Some(begin), Some(end)) = (v.node(1), v.node(2)) else {
                continue;
            };
            let (Some(b), Some(e)) = (
                self.node_point(RCNM_VC, begin),
                self.node_point(RCNM_VC, end),
            ) else {
                continue;
            };
            let mut points = Vec::with_capacity(v.sg2d.len() + 2);
            points.push(b);
            points.extend(v.sg2d.iter().map(|&(y, x)| self.latlon(y, x)));
            points.push(e);
            let quapos = v
                .attrs
                .iter()
                .rev()
                .find(|(code, _)| *code == QUAPOS)
                .and_then(|(_, value)| value.trim().parse().ok());
            self.edges.insert(
                id,
                Edge {
                    begin,
                    end,
                    points,
                    quapos,
                },
            );
        }
    }

    /// Note the edges more than one line or area feature uses.
    fn find_shared(&mut self) {
        let mut seen: HashSet<u32> = HashSet::new();
        for f in self.raw.features.iter().flatten() {
            if f.prim != 2 && f.prim != 3 {
                continue;
            }
            let mut mine: Vec<u32> = f
                .pointers
                .iter()
                .filter(|p| p.target.0 == RCNM_VE)
                .map(|p| p.target.1)
                .collect();
            mine.sort_unstable();
            mine.dedup();
            for id in mine {
                if !seen.insert(id) {
                    self.shared.insert(id);
                }
            }
        }
    }

    /// The feature's edges in its order. For an area (`area`), cell-limit
    /// (USAG 3) and masked (MASK 1) edges are not stroked.
    fn used_edges(&self, f: &RawFeature, area: bool) -> Vec<UsedEdge<'_>> {
        f.pointers
            .iter()
            .filter(|p| p.target.0 == RCNM_VE)
            .filter_map(|p| {
                let e = self.edges.get(&p.target.1)?;
                Some(UsedEdge {
                    id: p.target.1,
                    shared: self.shared.contains(&p.target.1),
                    begin: e.begin,
                    end: e.end,
                    points: &e.points,
                    reversed: p.ornt == 2,
                    interior: p.usag == 2,
                    stroked: !(area && (p.usag == 3 || p.mask == 1)),
                    quapos: e.quapos,
                })
            })
            .collect()
    }

    fn point_geometry(&self, f: &RawFeature) -> Option<Geometry> {
        let mut first = None;
        let mut soundings = Vec::new();
        for p in &f.pointers {
            let (rcnm, id) = p.target;
            if rcnm != RCNM_VI && rcnm != RCNM_VC {
                continue;
            }
            let Some(v) = self.raw.vectors.get(&(rcnm, id)) else {
                continue;
            };
            for &(y, x, z) in &v.sg3d {
                soundings.push((self.latlon(y, x), z as f64 / self.somf));
            }
            if first.is_none() {
                first = v.sg2d.first().map(|&(y, x)| self.latlon(y, x));
            }
        }
        if !soundings.is_empty() {
            Some(Geometry::Soundings(soundings))
        } else {
            first.map(Geometry::Point)
        }
    }

    /// The feature, with its geometry.
    fn feature(&self, f: &RawFeature) -> Option<Feature> {
        let mut strokes = None;
        // Strokes only when they differ from the geometry (an edge left out
        // or one with QUAPOS) or an edge is shared.
        let mut strokes_of = |edges: &[UsedEdge]| {
            if edges
                .iter()
                .any(|e| !e.stroked || e.quapos.is_some() || e.shared)
            {
                strokes = Some(geometry::strokes(edges));
            }
        };
        let (prim, geometry) = match f.prim {
            1 => (Prim::Point, self.point_geometry(f)?),
            2 => {
                let edges = self.used_edges(f, false);
                strokes_of(&edges);
                (Prim::Line, Geometry::Line(geometry::lines(&edges)))
            }
            3 => {
                let edges = self.used_edges(f, true);
                strokes_of(&edges);
                let rings = geometry::rings(&edges);
                let out = rings.into_iter().map(|r| r.points).collect();
                (Prim::Area, Geometry::Area(out))
            }
            // 255: no geometry (collection objects such as C_AGGR).
            _ => return None,
        };
        let bounds = match &geometry {
            Geometry::Point(p) => geometry::bounds([p]),
            Geometry::Soundings(s) => geometry::bounds(s.iter().map(|(p, _)| p)),
            Geometry::Line(parts) | Geometry::Area(parts) => {
                geometry::bounds(parts.iter().flatten())
            }
        }?;
        let mut attrs = BTreeMap::new();
        for (code, value) in &f.attrs {
            if value.is_empty() {
                continue;
            }
            let key = catalogue::attribute(*code).map_or_else(|| code.to_string(), str::to_owned);
            attrs.insert(key, value.clone());
        }
        let scamin = attrs.get("SCAMIN").and_then(|s| s.trim().parse().ok());
        let class =
            catalogue::object_class(f.objl).map_or_else(|| f.objl.to_string(), str::to_owned);
        let feature = Feature {
            class,
            prim,
            attrs,
            geometry,
            bounds,
            scamin,
            strokes,
            area: None,
        };
        Some(feature)
    }
}

impl S57Cell {
    /// Scale used for a cell whose compilation scale is 0 (not given): as
    /// a KAP without one, less detailed than any real chart.
    pub const NO_SCALE: u32 = 100_000_000;

    /// The scale (1:N) to compare this cell with other charts by: the
    /// compilation scale, or [`S57Cell::NO_SCALE`] if it is 0. Everything
    /// that ranks or clips charts by scale uses this, so they agree.
    pub fn scale(&self) -> u32 {
        if self.compilation_scale == 0 {
            Self::NO_SCALE
        } else {
            self.compilation_scale
        }
    }

    /// The scale to rank this cell by against other charts: [`CM93_RANK`]
    /// for a CM93 cell, otherwise [`S57Cell::scale`].
    pub fn rank_scale(&self) -> u32 {
        match self.source {
            CellSource::Cm93 => CM93_RANK,
            CellSource::S57 => self.scale(),
        }
    }

    /// Read a base cell (`.000`). Update files are not applied.
    pub fn open(path: &Path) -> Result<S57Cell, S57Error> {
        Self::build(read_raw(path)?, Vec::new())
    }

    /// Read a base cell (`.000`) with its update files applied (see
    /// [`crate::update_files`]). An update file that cannot be applied
    /// stops the updates there and is listed in `update_issues`; the cell
    /// still opens with the updates before it. Only a bad base is an error.
    pub fn open_updated(base: &Path) -> Result<S57Cell, S57Error> {
        let mut raw = read_raw(base)?;
        let issues = update::apply_updates(&mut raw, base);
        Self::build(raw, issues)
    }

    fn build(raw: Raw, update_issues: Vec<UpdateIssue>) -> Result<S57Cell, S57Error> {
        let name = raw
            .name
            .clone()
            .ok_or_else(|| corrupt("not an S-57 cell: no DSID"))?;
        let (Some(comf), Some(somf)) = (raw.comf, raw.somf) else {
            return Err(corrupt("not an S-57 cell: no DSPM"));
        };
        if comf == 0 || somf == 0 {
            return Err(corrupt("DSPM COMF or SOMF is zero"));
        }
        let mut b = Builder {
            raw: &raw,
            comf: f64::from(comf),
            somf: f64::from(somf),
            edges: HashMap::new(),
            shared: HashSet::new(),
        };
        b.build_edges();
        b.find_shared();

        let mut features = Vec::with_capacity(raw.features.len());
        // Coverage 180° wide or more, or wrapping the world: the cell opens
        // but covers nothing, over the full width of its latitude band.
        let mut too_wide = false;
        let mut wide_lat: Option<(f64, f64)> = None;
        let mut coverage = Vec::new();
        let mut no_coverage = Vec::new();
        for f in raw.features.iter().flatten() {
            let Some(feature) = b.feature(f) else {
                continue;
            };
            let is_coverage = feature.class == "M_COVR"
                && feature.attrs.get("CATCOV").map(String::as_str) == Some("1");
            if feature.bounds.lon_span_deg() >= MAX_SPAN_DEG {
                if is_coverage {
                    too_wide = true;
                    wide_lat = Some(lat_range(wide_lat, &feature.bounds));
                }
                log::warn!(
                    "{name}: {} spans 180° or more of longitude; left out",
                    feature.class
                );
                continue;
            }
            if feature.class == "M_COVR" {
                match (
                    feature.attrs.get("CATCOV").map(String::as_str),
                    &feature.geometry,
                ) {
                    (Some("1"), Geometry::Area(rings)) => coverage.extend(rings.iter().cloned()),
                    (Some("2"), Geometry::Area(rings)) => no_coverage.push(rings.clone()),
                    _ => {}
                }
            }
            features.push(feature);
        }

        let mut coverage_bounds: Option<Bounds> = None;
        for ring in &coverage {
            let Some(first) = ring.first() else {
                continue;
            };
            let unwrapped = unwrap_lons(ring, first.lon);
            let end_lon = unwrapped.last().map_or(first.lon, |p| p.lon);
            if (end_lon - first.lon).abs() > MAX_SPAN_DEG {
                too_wide = true;
            }
            if let Some(rb) = geometry::bounds(ring.iter()) {
                wide_lat = Some(lat_range(wide_lat, &rb));
                coverage_bounds = Some(coverage_bounds.map_or(rb, |c| c.union(&rb)));
            }
        }
        if coverage_bounds.is_some_and(|c| c.lon_span_deg() >= MAX_SPAN_DEG) {
            too_wide = true;
        }
        let mut covers_nothing = too_wide;
        // Why, for the warning.
        let mut why = "coverage is 180° wide or more";
        let mut bounds = match coverage_bounds {
            Some(b) => b,
            None => {
                let b = features
                    .iter()
                    .map(|f| f.bounds)
                    .reduce(|a, b| a.union(&b))
                    .ok_or_else(|| corrupt("cell has no features"))?;
                // No coverage and features all round the world: the cell
                // covers nothing either.
                if b.lon_span_deg() >= MAX_SPAN_DEG {
                    covers_nothing = true;
                    why = "there is no coverage and the features span 180° or more";
                }
                b
            }
        };
        if covers_nothing {
            let (south, north) = wide_lat.unwrap_or((bounds.south, bounds.north));
            log::warn!("{name}: {why}; the cell covers nothing");
            bounds = Bounds {
                south,
                west: -180.0,
                north,
                east: 180.0,
            };
            coverage.clear();
            no_coverage.clear();
        }

        // Only CATCOV=2 areas inside the CATCOV=1 coverage cut it.
        let inside: Vec<Vec<Vec<LatLon>>> = no_coverage
            .into_iter()
            .filter(|area| inner_point(area).is_some_and(|p| rings_contain(&coverage, p)))
            .collect();
        coverage.extend(inside.into_iter().flatten());

        Ok(S57Cell {
            name,
            edition: raw.edition,
            update: raw.update,
            issue_date: raw.issue_date.clone(),
            compilation_scale: raw.cscl,
            coverage,
            covers_nothing,
            bounds,
            features,
            update_issues,
            source: CellSource::S57,
            areas: Vec::new(),
        })
    }
}

/// `lat` widened to hold the latitudes of `b`.
fn lat_range(lat: Option<(f64, f64)>, b: &Bounds) -> (f64, f64) {
    lat.map_or((b.south, b.north), |(s, n)| {
        (s.min(b.south), n.max(b.north))
    })
}

fn read_raw(path: &Path) -> Result<Raw, S57Error> {
    let bytes = std::fs::read(path)?;
    let (iso, records) = Iso8211::open(&bytes)?;
    Raw::read(&iso, &records)
}

/// A point inside the area `rings` (outer rings and holes, even-odd): the
/// middle of the widest stretch of the area's middle latitude that lies
/// inside it. None for an area with no such stretch.
fn inner_point(rings: &[Vec<LatLon>]) -> Option<LatLon> {
    // Follow the rings across 180°: every ring is unwrapped from the first
    // ring's first point.
    let reference = rings.iter().flatten().next()?.lon;
    let rings: Vec<Vec<LatLon>> = rings.iter().map(|r| unwrap_lons(r, reference)).collect();
    let (lo, hi) = rings
        .iter()
        .flatten()
        .fold((f64::MAX, f64::MIN), |(lo, hi), p| {
            (lo.min(p.lat), hi.max(p.lat))
        });
    let lat = (lo + hi) / 2.0;
    if !(lat.is_finite() && lo < hi) {
        return None;
    }
    let mut xs: Vec<f64> = Vec::new();
    for ring in &rings {
        let n = ring.len();
        xs.extend((0..n).filter_map(|i| {
            let (a, b) = (ring[i], ring[(i + 1) % n]);
            ((a.lat > lat) != (b.lat > lat))
                .then_some(a.lon + (lat - a.lat) / (b.lat - a.lat) * (b.lon - a.lon))
        }));
    }
    if xs.iter().any(|x| !x.is_finite()) {
        return None;
    }
    xs.sort_by(f64::total_cmp);
    // Even-odd: the stretches between crossings 1-2, 3-4, … are inside.
    xs.as_chunks::<2>()
        .0
        .iter()
        .filter(|[a, b]| b > a)
        .max_by(|[a0, a1], [b0, b1]| (a1 - a0).total_cmp(&(b1 - b0)))
        .map(|[a, b]| LatLon {
            lat,
            lon: norm_lon((a + b) / 2.0),
        })
}
