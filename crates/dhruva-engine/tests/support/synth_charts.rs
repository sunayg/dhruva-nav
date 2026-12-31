// SPDX-License-Identifier: GPL-3.0-or-later

//! Charts built in memory for the `chart-query` tests: cells (ENC or CM93
//! like) made of rectangles, rocks and wrecks, and base-map land.
#![allow(dead_code)]

use dhruva_core::{Bounds, LatLon};
use dhruva_engine::plugins::chart_query::{CellRef, ChartData, cm93_rank, enc_rank};
use dhruva_plugin_protocol::{
    ChartOptions, ChartSegment, LatLon as PLatLon, MaskArea, SafetyGrid, SegmentClass,
    SegmentResult,
};
use dhruva_s57::{CellSource, Feature, Geometry, PreparedCell, Prim, S57Cell};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub fn ll(lat: f64, lon: f64) -> LatLon {
    LatLon { lat, lon }
}

pub fn pll(lat: f64, lon: f64) -> PLatLon {
    PLatLon {
        lat_deg: lat,
        lon_deg: lon,
    }
}

fn bounds_of(points: &[LatLon]) -> Bounds {
    let mut b = Bounds {
        south: f64::MAX,
        west: f64::MAX,
        north: f64::MIN,
        east: f64::MIN,
    };
    for p in points {
        b.south = b.south.min(p.lat);
        b.north = b.north.max(p.lat);
        b.west = b.west.min(p.lon);
        b.east = b.east.max(p.lon);
    }
    b
}

pub fn feature(class: &str, geometry: Geometry, attrs: &[(&str, &str)]) -> Feature {
    let (prim, points): (Prim, Vec<LatLon>) = match &geometry {
        Geometry::Point(p) => (Prim::Point, vec![*p]),
        Geometry::Soundings(s) => (Prim::Point, s.iter().map(|(p, _)| *p).collect()),
        Geometry::Line(l) => (Prim::Line, l.concat()),
        Geometry::Area(a) => (Prim::Area, a.concat()),
    };
    Feature {
        class: class.to_string(),
        prim,
        attrs: attrs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect::<BTreeMap<_, _>>(),
        bounds: bounds_of(&points),
        geometry,
        scamin: None,
        strokes: None,
        area: None,
    }
}

/// A closed rectangle ring `(south, west, north, east)`.
pub fn ring(s: f64, w: f64, n: f64, e: f64) -> Vec<LatLon> {
    vec![ll(s, w), ll(n, w), ll(n, e), ll(s, e), ll(s, w)]
}

pub fn area(class: &str, rings: Vec<Vec<LatLon>>, attrs: &[(&str, &str)]) -> Feature {
    feature(class, Geometry::Area(rings), attrs)
}

/// A depth area, shallowest depth `drval1` (negative: it dries).
pub fn depare(s: f64, w: f64, n: f64, e: f64, drval1: f64) -> Feature {
    area(
        "DEPARE",
        vec![ring(s, w, n, e)],
        &[("DRVAL1", &drval1.to_string()), ("DRVAL2", "100")],
    )
}

pub fn lndare(s: f64, w: f64, n: f64, e: f64) -> Feature {
    area("LNDARE", vec![ring(s, w, n, e)], &[])
}

pub fn rock(lat: f64, lon: f64, valsou: f64) -> Feature {
    feature(
        "UWTROC",
        Geometry::Point(ll(lat, lon)),
        &[("VALSOU", &valsou.to_string())],
    )
}

pub fn wreck(lat: f64, lon: f64, valsou: f64) -> Feature {
    feature(
        "WRECKS",
        Geometry::Point(ll(lat, lon)),
        &[("VALSOU", &valsou.to_string())],
    )
}

pub fn islet(lat: f64, lon: f64) -> Feature {
    feature("LNDARE", Geometry::Point(ll(lat, lon)), &[])
}

pub fn sounding(lat: f64, lon: f64, depth: f64) -> Feature {
    feature(
        "SOUNDG",
        Geometry::Soundings(vec![(ll(lat, lon), depth)]),
        &[],
    )
}

/// A cell covering `(south, west, north, east)`, compiled at 1:`scale`.
pub fn cell(
    name: &str,
    scale: u32,
    cover: (f64, f64, f64, f64),
    features: Vec<Feature>,
) -> CellRef {
    let r = ring(cover.0, cover.1, cover.2, cover.3);
    let c = PreparedCell::new(S57Cell {
        name: name.into(),
        edition: 1,
        update: 0,
        issue_date: String::new(),
        compilation_scale: scale,
        bounds: bounds_of(&r),
        coverage: vec![r],
        features,
        covers_nothing: false,
        update_issues: Vec::new(),
        source: CellSource::S57,
        areas: Vec::new(),
    });
    CellRef {
        name: name.into(),
        rank: enc_rank(scale),
        cell: Arc::new(c),
    }
}

/// A CM93-like cell at `level` (0 the coarsest).
pub fn cm93_cell(
    name: &str,
    level: u8,
    cover: (f64, f64, f64, f64),
    features: Vec<Feature>,
) -> CellRef {
    let mut c = cell(name, 0, cover, features);
    c.rank = cm93_rank(level);
    c
}

/// A cell whose water is all one depth area: `depare` over `cover`, plus
/// `more` features.
pub fn water_cell(
    name: &str,
    scale: u32,
    cover: (f64, f64, f64, f64),
    depth: f64,
    more: Vec<Feature>,
) -> CellRef {
    let mut f = vec![depare(cover.0, cover.1, cover.2, cover.3, depth)];
    f.extend(more);
    cell(name, scale, cover, f)
}

/// The charts of one test: cells, base-map land, a safety depth.
pub struct Synth {
    pub cells: Vec<CellRef>,
    pub base: Vec<Vec<Vec<LatLon>>>,
    pub generation: AtomicU64,
    pub safety: f64,
    /// Time every `cells_in` takes, to make a call slow.
    pub delay: Duration,
    /// Cells put on the charts after the start (move `generation` too).
    pub added: Mutex<Vec<CellRef>>,
    /// Run inside the next `cells_in`, once: something happens in the
    /// middle of a call.
    pub hook: Mutex<Option<Hook>>,
    /// Cells, by name, that cannot be read just now.
    pub broken: Mutex<Vec<String>>,
    failures: AtomicU64,
}

pub type Hook = Box<dyn FnOnce(&Synth) + Send>;

impl Synth {
    pub fn new(cells: Vec<CellRef>) -> Synth {
        Synth {
            cells,
            base: Vec::new(),
            generation: AtomicU64::new(1),
            safety: 5.0,
            delay: Duration::ZERO,
            added: Mutex::new(Vec::new()),
            hook: Mutex::new(None),
            broken: Mutex::new(Vec::new()),
            failures: AtomicU64::new(0),
        }
    }

    pub fn with_base(mut self, land: Vec<(f64, f64, f64, f64)>) -> Synth {
        self.base = land
            .into_iter()
            .map(|(s, w, n, e)| vec![ring(s, w, n, e)])
            .collect();
        self
    }

    pub fn arc(self) -> Arc<dyn ChartData> {
        Arc::new(self)
    }
}

impl ChartData for Synth {
    fn generation(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }

    fn cells_in(&self, b: &Bounds) -> Vec<CellRef> {
        if !self.delay.is_zero() {
            std::thread::sleep(self.delay);
        }
        let hook = self.hook.lock().unwrap().take();
        if let Some(hook) = hook {
            hook(self);
        }
        let added = self.added.lock().unwrap();
        let broken = self.broken.lock().unwrap();
        self.cells
            .iter()
            .chain(added.iter())
            .filter(|c| c.cell.cell.bounds.intersects(b))
            .filter(|c| {
                let bad = broken.contains(&c.name);
                if bad {
                    self.failures.fetch_add(1, Ordering::Relaxed);
                }
                !bad
            })
            .cloned()
            .collect()
    }

    fn load_failures(&self) -> u64 {
        self.failures.load(Ordering::Relaxed)
    }

    fn base_land(&self, b: &Bounds) -> Vec<Vec<Vec<LatLon>>> {
        self.base
            .iter()
            .filter(|p| bounds_of(&p.concat()).intersects(b))
            .cloned()
            .collect()
    }

    fn safety_depth_m(&self) -> f64 {
        self.safety
    }
}

pub fn opts(min_depth_m: f64, clearance_m: f64) -> ChartOptions {
    ChartOptions {
        min_depth_m,
        clearance_m,
    }
}

pub fn seg(a: (f64, f64), b: (f64, f64)) -> ChartSegment {
    ChartSegment {
        from: pll(a.0, a.1),
        to: pll(b.0, b.1),
    }
}

pub fn class_of(r: &SegmentResult) -> SegmentClass {
    r.class
}

/// The value of mask cell (`row`, `column`).
pub fn cell_value(g: &SafetyGrid, row: u32, col: u32) -> u8 {
    let i = (row as usize) * g.columns as usize + col as usize;
    (g.cells[i / 4] >> ((i % 4) * 2)) & 3
}

pub fn whole(area: (f64, f64, f64, f64)) -> MaskArea {
    MaskArea {
        south_deg: area.0,
        west_deg: area.1,
        north_deg: area.2,
        east_deg: area.3,
    }
}
