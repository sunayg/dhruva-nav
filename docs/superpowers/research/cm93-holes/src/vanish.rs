// SPDX-License-Identifier: GPL-3.0-or-later

//! Do dangers vanish when zoomed in? For every danger area of levels D to F,
//! what each finer level shows at the same place.

use super::{covers, is_danger, load, number, CellFile, Counts, SAFETY_M};
use dhruva_cm93::{cell_index, Dictionary, Level};
use dhruva_core::{distance_nm, norm_lon, rings_contain, Bounds, LatLon, M_PER_NM};
use dhruva_s57::{Feature, Geometry, PreparedCell, Prim};
use rayon::prelude::*;
use std::collections::HashMap;
use std::rc::Rc;

/// Sample points per side of a danger's box.
const SAMPLES: usize = 6;
/// A point or line danger this near stands for the area.
const NEAR_M: f64 = 100.0;
/// Finer places (level and cell index) one task keeps.
const CACHED: usize = 48;
/// Examples printed.
const EXAMPLES: usize = 20;

#[derive(Clone, Copy, PartialEq)]
enum Class {
    Land,
    Drying,
    DangerArea,
    NearDanger,
    Shallow,
    Deep,
    Nothing,
}

type Index<'a> = HashMap<(Level, u32), Vec<&'a CellFile>>;
type Cache = HashMap<(Level, u32), Rc<Vec<PreparedCell>>>;

#[derive(Default)]
struct Found {
    counts: Counts,
    examples: Vec<String>,
}

impl Found {
    fn add(&mut self, key: String) {
        *self.counts.entry(key).or_default() += 1;
    }

    fn merge(mut self, other: Found) -> Found {
        for (k, v) in other.counts {
            *self.counts.entry(k).or_default() += v;
        }
        self.examples.extend(other.examples);
        self.examples.sort();
        self.examples.truncate(EXAMPLES);
        self
    }
}

pub(crate) fn run(files: &[CellFile], dict: &Dictionary) {
    let mut index = Index::new();
    for f in files {
        index.entry((f.level, f.index)).or_default().push(f);
    }
    for cells in index.values_mut() {
        cells.sort_by_key(|f| f.sub);
    }
    let found = files
        .par_iter()
        .filter(|f| matches!(f.level, Level::D | Level::E | Level::F))
        .map_init(Cache::new, |cache, f| coarse(f, &index, cache, dict))
        .reduce(Found::default, Found::merge);
    for (k, v) in &found.counts {
        println!("{v:>9} {k}");
    }
    if !found.examples.is_empty() {
        println!("\nexamples of DEEPER WATER at VALSOU <= {SAFETY_M} m (do not commit):");
        for e in &found.examples {
            println!("  {e}");
        }
    }
}

fn coarse(file: &CellFile, index: &Index, cache: &mut Cache, dict: &Dictionary) -> Found {
    let mut out = Found::default();
    let Some(cell) = load(file, dict) else {
        out.add("cells that failed to load".into());
        return out;
    };
    for f in &cell.cell.features {
        let Geometry::Area(rings) = &f.geometry else {
            continue;
        };
        if !is_danger(&f.class) {
            continue;
        }
        let points: Vec<LatLon> = samples(&f.bounds, SAMPLES)
            .into_iter()
            .filter(|p| rings_contain(rings, *p))
            .collect();
        if points.is_empty() {
            out.add("danger areas too thin to sample".into());
            continue;
        }
        for finer in [Level::E, Level::F, Level::G] {
            if finer > file.level {
                let date = &cell.cell.issue_date;
                pair(
                    &mut out, f, &points, file.level, date, finer, index, cache, dict,
                );
            }
        }
    }
    out
}

/// The `n` by `n` grid over a box.
fn samples(b: &Bounds, n: usize) -> Vec<LatLon> {
    let mid = |i: usize| (i as f64 + 0.5) / n as f64;
    (0..n * n)
        .map(|k| super::at(b, mid(k / n), mid(k % n)))
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn pair(
    out: &mut Found,
    danger: &Feature,
    points: &[LatLon],
    from: Level,
    from_date: &str,
    to: Level,
    index: &Index,
    cache: &mut Cache,
    dict: &Dictionary,
) {
    let mut n: Vec<Class> = Vec::new();
    // The shallowest DRVAL1 of the deep water found, for the examples.
    let mut deep_m = f64::INFINITY;
    // The latest edition date of the finer cells.
    let mut to_date = String::new();
    for &p in points {
        let key = (to, cell_index(p.lat, p.lon, to));
        if !index.contains_key(&key) {
            continue;
        }
        if cache.len() >= CACHED && !cache.contains_key(&key) {
            cache.clear();
        }
        let cells = cache
            .entry(key)
            .or_insert_with(|| Rc::new(index[&key].iter().filter_map(|f| load(f, dict)).collect()))
            .clone();
        let holding: Vec<&PreparedCell> = cells
            .iter()
            .filter(|c| rings_contain(&c.cell.coverage, p))
            .collect();
        if holding.is_empty() {
            continue;
        }
        for c in &holding {
            if c.cell.issue_date > to_date {
                to_date.clone_from(&c.cell.issue_date);
            }
        }
        let (class, depth) = classify(&holding, p);
        if class == Class::Deep {
            deep_m = deep_m.min(depth);
        }
        n.push(class);
    }
    if n.len() * 2 < points.len() {
        return;
    }
    let count = |c: Class| n.iter().filter(|x| **x == c).count();
    let hazard = count(Class::Land)
        + count(Class::Drying)
        + count(Class::DangerArea)
        + count(Class::NearDanger);
    let (shallow, deep, nothing) = (
        count(Class::Shallow),
        count(Class::Deep),
        count(Class::Nothing),
    );
    let verdict = if hazard * 2 >= n.len() {
        "covered"
    } else if nothing * 2 > n.len() - hazard {
        "gap"
    } else if shallow * 2 > shallow + deep {
        "shallow water, no danger"
    } else {
        "DEEPER WATER, no danger"
    };
    let levels = format!("{}->{}", from.letter(), to.letter());
    out.add(format!("{levels} {verdict}"));
    let Some(valsou) = number(danger, "VALSOU").filter(|d| *d <= SAFETY_M) else {
        return;
    };
    out.add(format!("{levels} {verdict} (VALSOU <= {SAFETY_M} m)"));
    out.add(format!(
        "dates (VALSOU <= {SAFETY_M} m): {verdict}: {}",
        compare(from_date, &to_date)
    ));
    if verdict == "DEEPER WATER, no danger" && out.examples.len() < EXAMPLES {
        let p = points[points.len() / 2];
        out.examples.push(format!(
            "{:.5} {:.5} {levels} VALSOU {valsou} finer DRVAL1 {deep_m} dates {from_date} -> {to_date}",
            p.lat, p.lon
        ));
    }
}

/// How the finer cell's edition date compares with the coarser one's, both
/// `YYYYMMDD`, empty when not given.
fn compare(coarse: &str, fine: &str) -> &'static str {
    let year = |d: &str| d.get(..4).and_then(|y| y.parse::<i32>().ok());
    match (year(coarse), year(fine)) {
        (Some(c), Some(f)) if f - c >= 2 => "finer chart 2 years or more newer",
        (Some(c), Some(f)) if c - f >= 2 => "finer chart 2 years or more OLDER",
        (Some(_), Some(_)) => "about the same date",
        _ => "date missing",
    }
}

/// What the finer cells holding `p` show there, the most telling first, and
/// the shallowest DRVAL1 of the water there.
fn classify(cells: &[&PreparedCell], p: LatLon) -> (Class, f64) {
    let dlat = NEAR_M / (60.0 * M_PER_NM);
    let dlon = dlat / p.lat.to_radians().cos().max(0.01);
    let near = Bounds {
        south: p.lat - dlat,
        west: norm_lon(p.lon - dlon),
        north: p.lat + dlat,
        east: norm_lon(p.lon + dlon),
    };
    let around: Vec<&Feature> = cells.iter().flat_map(|c| c.features_in(&near)).collect();
    let holding: Vec<&Feature> = around.iter().copied().filter(|f| covers(f, p)).collect();
    let water: Vec<f64> = holding
        .iter()
        .filter(|f| matches!(f.class.as_str(), "DEPARE" | "DRGARE"))
        .map(|f| number(f, "DRVAL1").unwrap_or(f64::NEG_INFINITY))
        .collect();
    let shallowest = water.iter().copied().fold(f64::INFINITY, f64::min);
    let dries = |f: &&Feature| {
        f.class == "DEPARE"
            && (number(f, "WATLEV") == Some(4.0) || number(f, "DRVAL1").is_some_and(|d| d < 0.0))
    };
    let class = if holding.iter().any(|f| f.class == "LNDARE") {
        Class::Land
    } else if holding.iter().any(dries) {
        Class::Drying
    } else if holding.iter().any(|f| is_danger(&f.class)) {
        Class::DangerArea
    } else if around
        .iter()
        .any(|f| is_danger(&f.class) && f.prim != Prim::Area && distance_m(f, p) <= NEAR_M)
    {
        Class::NearDanger
    } else if water.is_empty() {
        Class::Nothing
    } else if shallowest < SAFETY_M {
        Class::Shallow
    } else {
        Class::Deep
    };
    (class, shallowest)
}

/// Metres from `p` to a point or line feature.
fn distance_m(f: &Feature, p: LatLon) -> f64 {
    match &f.geometry {
        Geometry::Point(q) => distance_nm(p, *q) * M_PER_NM,
        Geometry::Line(parts) => {
            // Flat, in metres round `p`.
            let cos = p.lat.to_radians().cos();
            let flat = |q: LatLon| {
                (
                    norm_lon(q.lon - p.lon) * cos * 60.0 * M_PER_NM,
                    (q.lat - p.lat) * 60.0 * M_PER_NM,
                )
            };
            parts
                .iter()
                .flat_map(|l| l.windows(2))
                .map(|w| {
                    let (a, b) = (flat(w[0]), flat(w[1]));
                    let d = (b.0 - a.0, b.1 - a.1);
                    let len2 = d.0 * d.0 + d.1 * d.1;
                    let t = if len2 > 0.0 {
                        (-(a.0 * d.0 + a.1 * d.1) / len2).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    (a.0 + t * d.0).hypot(a.1 + t * d.1)
                })
                .fold(f64::INFINITY, f64::min)
        }
        _ => f64::INFINITY,
    }
}
