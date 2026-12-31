// SPDX-License-Identifier: GPL-3.0-or-later

//! Counts what a CM93 set leaves unfilled in Dhruva: obstruction and wreck
//! areas no opaque area fill of any feature in the cell covers (holes), and
//! gaps with no danger. Reads only. Usage: `cm93-holes <CM93 root> <least|standard|all|vanish>`.

mod vanish;

use dhruva_cm93::{read_cell, read_cell_file, Dictionary, Level, ReadContext};
use dhruva_core::{norm_lon, rings_contain, Bounds, LatLon};
use dhruva_s52::{portray, CellContext, DisplayCategory, Instruction, Library, S52Settings};
use dhruva_s57::{Feature, Geometry, PreparedCell, Prim};
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

type Counts = BTreeMap<String, u64>;

/// Sample points per side of a danger's box.
const N: usize = 12;
/// Grid points per side of a cell, for the gaps.
const GRID: usize = 48;
/// The start of the key of a gap count.
const GAP: &str = "gap points: ";
/// "Shallow" danger and "deep enough" water, in metres: the default safety
/// contour.
const SAFETY_M: f64 = 3.0;

fn covers(f: &Feature, p: LatLon) -> bool {
    f.bounds.contains(p) && matches!(&f.geometry, Geometry::Area(r) if rings_contain(r, p))
}

/// The point at the fractions `y`, `x` of the box.
fn at(b: &Bounds, y: f64, x: f64) -> LatLon {
    let east = if b.east < b.west {
        b.east + 360.0
    } else {
        b.east
    };
    LatLon {
        lat: b.south + (b.north - b.south) * y,
        lon: norm_lon(b.west + (east - b.west) * x),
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
        if rings_contain(rings, p) {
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

/// One cell file of the set.
pub(crate) struct CellFile {
    path: PathBuf,
    level: Level,
    index: u32,
    sub: char,
}

/// The cell, prepared, so a context knows it is CM93, as in the app.
fn load(file: &CellFile, dict: &Dictionary) -> Option<PreparedCell> {
    let ctx = ReadContext {
        dict,
        level: file.level,
        cell_index: file.index,
        subcell: file.sub,
        set_id: "scan",
        offsets: &|_| (0.0, 0.0),
    };
    let bytes = read_cell_file(&file.path).ok()?;
    Some(PreparedCell::new(read_cell(&bytes, &ctx).ok()?.cell))
}

fn is_danger(class: &str) -> bool {
    matches!(class, "OBSTRN" | "WRECKS" | "UWTROC")
}

fn scan(file: &CellFile, dict: &Dictionary, st: &S52Settings) -> Counts {
    let mut c = Counts::new();
    let mut add = |k: String| *c.entry(k).or_default() += 1;
    let Some(prepared) = load(file, dict) else {
        add("cells that failed to load".into());
        return c;
    };
    let cell = &prepared.cell;
    add(format!("cells {}", file.level.letter()));
    let cx = CellContext::new(&prepared);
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
    for f in cell.features.iter().filter(|f| {
        f.class == "DEPARE"
            && matches!(f.geometry, Geometry::Area(_))
            && !f.attrs.contains_key("DRVAL1")
            && !f.attrs.contains_key("DRVAL2")
            && !drawn(f).is_empty()
    }) {
        let kind = match number(f, "WATLEV") {
            Some(4.0) => "WATLEV 4 (intertidal)",
            _ => "other",
        };
        add(format!("DEPARE drawn without DRVAL1 and DRVAL2, {kind}"));
    }
    for k in 0..GRID * GRID {
        let mid = |i: usize| (i as f64 + 0.5) / GRID as f64;
        let p = at(&cell.bounds, mid(k / GRID), mid(k % GRID));
        if !rings_contain(&cell.coverage, p) {
            continue;
        }
        add("grid points in coverage".into());
        let holding: Vec<&(&Feature, bool)> = areas.iter().filter(|(f, _)| covers(f, p)).collect();
        if holding.iter().any(|(_, fill)| *fill) {
            continue;
        }
        let classes: BTreeSet<&str> = holding
            .iter()
            .map(|(f, _)| f.class.as_str())
            .filter(|c| !c.starts_with("M_"))
            .collect();
        let classes = classes.into_iter().collect::<Vec<_>>().join(" ");
        let classes = if classes.is_empty() {
            "nothing charted"
        } else {
            &classes
        };
        add(format!("{GAP}{classes}"));
    }
    for (f, _) in &areas {
        if !is_danger(&f.class) {
            continue;
        }
        let (mut inside, mut bare) = (0, 0);
        // What lies under the area: [drying, water, cut out].
        let mut over = [0, 0, 0];
        // Points on land that reaches past the area's box: the area's fill
        // hides those.
        let mut hidden = 0;
        let within = |g: &Feature| {
            let (b, d) = (&g.bounds, &f.bounds);
            b.south >= d.south && b.north <= d.north && b.west >= d.west && b.east <= d.east
        };
        for k in 0..N * N {
            let mid = |i: usize| (i as f64 + 0.5) / N as f64;
            let p = at(&f.bounds, mid(k / N), mid(k % N));
            if covers(f, p) {
                inside += 1;
                hidden += usize::from(
                    areas
                        .iter()
                        .any(|(g, _)| g.class == "LNDARE" && !within(g) && covers(g, p)),
                );
                let depths: Vec<&Feature> = areas
                    .iter()
                    .map(|(g, _)| *g)
                    .filter(|g| matches!(g.class.as_str(), "DEPARE" | "DRGARE") && covers(g, p))
                    .collect();
                let dries = depths.iter().any(|g| {
                    number(g, "WATLEV") == Some(4.0) || number(g, "DRVAL1").is_some_and(|d| d < 0.0)
                });
                over[match (dries, depths.is_empty()) {
                    (true, _) => 0,
                    (false, false) => 1,
                    (false, true) => 2,
                }] += 1;
                bare += usize::from(!areas.iter().any(|(g, fill)| *fill && covers(g, p)));
            }
        }
        if f.prim == Prim::Area && inside > 0 {
            let most = (0..3).rev().max_by_key(|&i| over[i]).unwrap_or(2);
            let what = ["drying", "water", "cut out"][most];
            add(format!("danger areas over: {what}"));
            if hidden > 0 {
                add("danger areas partly over land that reaches past them".into());
            }
            if over[0] > 0 && most != 0 {
                add("danger areas partly, not mostly, over drying ground".into());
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
        eprintln!("usage: cm93-holes <CM93 root> <least|standard|all|vanish>");
        std::process::exit(2);
    };
    let root = Path::new(root);
    let dir = Dictionary::find(root, root.parent().unwrap_or(root)).expect("no CM93 dictionary");
    let dict = Dictionary::load(&dir).expect("CM93 dictionary");
    let category = match detail.as_str() {
        "all" => DisplayCategory::Other,
        "least" => DisplayCategory::Base,
        _ => DisplayCategory::Standard,
    };
    let st = S52Settings {
        category,
        ..S52Settings::default()
    };

    let mut files: Vec<CellFile> = Vec::new();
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
                files.push(CellFile {
                    path: f.path(),
                    level,
                    index: lat * 10_000 + lon,
                    sub,
                });
            }
        }
    }
    if detail == "vanish" {
        vanish::run(&files, &dict);
        return;
    }
    let total = files
        .par_iter()
        .map(|f| scan(f, &dict, &st))
        .reduce(Counts::new, |mut a, b| {
            for (k, v) in b {
                *a.entry(k).or_default() += v;
            }
            a
        });
    let (mut gaps, rest): (Vec<_>, Vec<_>) =
        total.into_iter().partition(|(k, _)| k.starts_with(GAP));
    // The gaps last, most first.
    gaps.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    for (k, v) in rest.into_iter().chain(gaps) {
        println!("{v:>9} {k}");
    }
}
