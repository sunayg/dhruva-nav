// SPDX-License-Identifier: GPL-3.0-or-later

//! Counts the obstruction and wreck areas of a CM93 set that Dhruva leaves
//! as holes: no opaque area fill of any feature in the cell covers them.
//! Reads only. Usage: `cm93-holes <CM93 root> <standard|all>`.

use dhruva_cm93::{read_cell, read_cell_file, Dictionary, Level, ReadContext};
use dhruva_core::{Bounds, LatLon};
use dhruva_s52::{portray, CellContext, DisplayCategory, Instruction, Library, S52Settings};
use dhruva_s57::{Feature, Geometry};
use rayon::prelude::*;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

type Counts = BTreeMap<String, u64>;

/// Sample points per side of a danger's box.
const N: usize = 12;
/// "Shallow" danger and "deep enough" water, in metres: the default safety
/// contour.
const SAFETY_M: f64 = 3.0;

fn in_ring(ring: &[LatLon], p: LatLon) -> bool {
    let Some(mut j) = ring.last() else {
        return false;
    };
    let mut inside = false;
    for i in ring {
        if (i.lat > p.lat) != (j.lat > p.lat)
            && p.lon < (j.lon - i.lon) * (p.lat - i.lat) / (j.lat - i.lat) + i.lon
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn in_rings(rings: &[Vec<LatLon>], p: LatLon) -> bool {
    rings.iter().filter(|r| in_ring(r, p)).count() % 2 == 1
}

fn covers(f: &Feature, p: LatLon) -> bool {
    let b = &f.bounds;
    (b.south..=b.north).contains(&p.lat)
        && (b.west..=b.east).contains(&p.lon)
        && matches!(&f.geometry, Geometry::Area(r) if in_rings(r, p))
}

/// The point at the fractions `y`, `x` of the box.
fn at(b: &Bounds, y: f64, x: f64) -> LatLon {
    LatLon {
        lat: b.south + (b.north - b.south) * y,
        lon: b.west + (b.east - b.west) * x,
    }
}

fn number(f: &Feature, name: &str) -> Option<f64> {
    f.attrs.get(name).and_then(|v| v.parse().ok())
}

/// The water on a ring of 16 points round the danger's box: none charted,
/// deep (at least half of it `SAFETY_M` or deeper) or shallow.
fn water_round(f: &Feature, areas: &[(&Feature, bool)]) -> &'static str {
    let Geometry::Area(rings) = &f.geometry else {
        return "no depth round it";
    };
    let (mut any, mut deep) = (0, 0);
    for t in 0..16 {
        let a = f64::from(t) * std::f64::consts::TAU / 16.0;
        let p = at(&f.bounds, 0.5 + 0.72 * a.sin(), 0.5 + 0.72 * a.cos());
        if in_rings(rings, p) {
            continue;
        }
        if let Some((d, _)) = areas
            .iter()
            .find(|(g, _)| g.class == "DEPARE" && covers(g, p))
        {
            any += 1;
            deep += i32::from(number(d, "DRVAL1").unwrap_or(-1.0) >= SAFETY_M);
        }
    }
    match any {
        0 => "no depth round it",
        _ if deep * 2 >= any => "in water 3 m or deeper",
        _ => "in water under 3 m",
    }
}

fn scan(
    path: &Path,
    level: Level,
    index: u32,
    sub: char,
    dict: &Dictionary,
    st: &S52Settings,
) -> Counts {
    let mut c = Counts::new();
    let mut add = |k: String| *c.entry(k).or_default() += 1;
    let ctx = ReadContext {
        dict,
        level,
        cell_index: index,
        subcell: sub,
        set_id: "scan",
        offsets: &|_| (0.0, 0.0),
    };
    let Some(cell) = read_cell_file(path)
        .ok()
        .and_then(|b| read_cell(&b, &ctx).ok())
    else {
        add("cells that failed to load".into());
        return c;
    };
    let cell = cell.cell;
    add(format!("cells {}", level.letter()));
    let cx = CellContext::from_features(&cell.features);
    let drawn = |f: &Feature| portray(f, Library::builtin(), st, &cx);
    let areas: Vec<(&Feature, bool)> = cell
        .features
        .iter()
        .filter(|f| matches!(f.geometry, Geometry::Area(_)))
        .map(|f| {
            let opaque = |i: &Instruction| {
                matches!(
                    i,
                    Instruction::AreaFill {
                        transparency: 0,
                        ..
                    }
                )
            };
            (f, drawn(f).iter().any(|(i, _)| opaque(i)))
        })
        .collect();
    for (f, _) in &areas {
        if !["OBSTRN", "WRECKS", "UWTROC"].contains(&f.class.as_str()) {
            continue;
        }
        let (mut inside, mut bare) = (0, 0);
        for k in 0..N * N {
            let mid = |i: usize| (i as f64 + 0.5) / N as f64;
            let p = at(&f.bounds, mid(k / N), mid(k % N));
            if covers(f, p) {
                inside += 1;
                bare += usize::from(!areas.iter().any(|(g, fill)| *fill && covers(g, p)));
            }
        }
        let depth = number(f, "VALSOU");
        let hole = inside > 0 && bare * 2 > inside;
        let with = if f.attrs.contains_key("VALSOU") {
            "with depth"
        } else {
            "no depth"
        };
        let end = if hole { "HOLE" } else { "filled" };
        add(format!("{} {with} {end}", f.class));
        if hole {
            add("total HOLE".into());
            let water = water_round(f, &areas);
            if depth.is_some_and(|d| d <= SAFETY_M) {
                let seen = if drawn(f).is_empty() {
                    "NOTHING drawn"
                } else {
                    "something drawn"
                };
                add(format!("hole, danger 3 m or less, {water}, {seen}"));
            }
        }
    }
    c
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (Some(root), Some(detail)) = (args.get(1), args.get(2)) else {
        eprintln!("usage: cm93-holes <CM93 root> <standard|all>");
        std::process::exit(2);
    };
    let root = Path::new(root);
    let dir = Dictionary::find(root, root.parent().unwrap_or(root)).expect("no CM93 dictionary");
    let dict = Dictionary::load(&dir).expect("CM93 dictionary");
    let category = match detail.as_str() {
        "all" => DisplayCategory::Other,
        _ => DisplayCategory::Standard,
    };
    let st = S52Settings {
        category,
        ..S52Settings::default()
    };

    let mut files: Vec<(PathBuf, Level, u32, char)> = Vec::new();
    for block in std::fs::read_dir(root).expect("CM93 root").flatten() {
        let name = block.file_name().to_string_lossy().into_owned();
        if name.len() != 8 || !name.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        for level in [Level::D, Level::E, Level::F, Level::G] {
            let Ok(dir) = std::fs::read_dir(block.path().join(level.letter().to_string())) else {
                continue;
            };
            for f in dir.flatten() {
                let n = f.file_name().to_string_lossy().into_owned();
                let part = |r: std::ops::Range<usize>| n.get(r).and_then(|s| s.parse::<u32>().ok());
                let (10, Some(lat), Some(lon)) = (n.len(), part(1..4), part(4..8)) else {
                    continue;
                };
                let sub = n.chars().next().unwrap_or('0');
                files.push((f.path(), level, lat * 10_000 + lon, sub));
            }
        }
    }
    let total = files
        .par_iter()
        .map(|(p, l, i, s)| scan(p, *l, *i, *s, &dict, &st))
        .reduce(Counts::new, |mut a, b| {
            for (k, v) in b {
                *a.entry(k).or_default() += v;
            }
            a
        });
    for (k, v) in &total {
        println!("{v:>9} {k}");
    }
}
