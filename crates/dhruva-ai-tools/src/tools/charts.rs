// SPDX-License-Identifier: GPL-3.0-or-later

//! What the charts hold around a point.
//!
//! [`Reader::objects_at`] looks round one spot, gives only the nearest depth
//! of each group of soundings and only the depth areas under the spot. So the
//! circle is covered by many small probes. That still samples the soundings
//! and depth areas, and the answer says so.
//!
//! [`Reader::objects_at`]: crate::reader::Reader::objects_at

use std::collections::BTreeSet;

use dhruva_core::{LatLon, destination, norm_lon};
use dhruva_engine::{CellSummary, ChartObject, ObjectsAt};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{
    Answer, Ctx, DEPTH_NOTE, FromFiles, Gaps, Point, Pos, ToolError, clean, depth_m, from_files,
    gaps, nm_to_m, pos, text,
};

const DEFAULT_RADIUS_NM: f64 = 0.25;
const MAX_RADIUS_NM: f64 = 2.0;
/// The zoom the probes look at: the closest, so no object is left out for
/// being small on the screen.
const ZOOM: u8 = 22;
/// Probes across the circle.
const GRID: i32 = 5;
/// The most objects one probe can return (`dhruva_s52::pick`).
const PICK_LIMIT: usize = 50;
/// How often a probe that hit the limit is split in four.
const SPLITS: u32 = 2;
const MAX_OBJECTS: usize = 200;
/// The Web Mercator limit.
const MAX_LAT: f64 = 85.0;
/// Pixels round the world at [`ZOOM`].
const WORLD_PX: f64 = 256.0 * (1u64 << ZOOM) as f64;
const EARTH_M: f64 = 40_075_016.686;

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChartAtArgs {
    /// The centre of the area to read.
    pub point: Point,
    /// Radius in nautical miles, above 0 and at most 2. Default 0.25.
    #[serde(default)]
    pub radius_nm: Option<f64>,
}

#[derive(Serialize)]
struct Object {
    class: String,
    kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    depth_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    drval1_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    drval2_m: Option<f64>,
    #[serde(skip_serializing_if = "String::is_empty")]
    text_from_files: String,
}

#[derive(Serialize)]
struct Chart {
    #[serde(flatten)]
    name: FromFiles,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_label: Option<FromFiles>,
    edition: u32,
    update: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    issue_date: Option<FromFiles>,
    scale: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    warning: Option<String>,
}

#[derive(Serialize)]
struct Around {
    source: &'static str,
    centre: Pos,
    radius_nm: f64,
    depths: &'static str,
    charts: Vec<Chart>,
    objects: Vec<Object>,
    list_cut: bool,
    some_spots_have_no_chart_data: bool,
    #[serde(flatten)]
    gaps: Gaps,
    how_read: &'static str,
    note: &'static str,
}

/// The classes an answer lists, the dangers first.
fn rank(class: &str) -> Option<u8> {
    Some(match class {
        "LNDARE" | "OBSTRN" | "WRECKS" | "UWTROC" | "UNSARE" | "OFSPLF" | "PILPNT" | "FSHFAC"
        | "MARCUL" => 0,
        "DEPARE" | "DRGARE" => 1,
        "SOUNDG" => 2,
        "RESARE" | "CTNARE" => 3,
        "LIGHTS" => 4,
        c if c.starts_with("BOY") || c.starts_with("BCN") => 4,
        _ => return None,
    })
}

/// A depth attribute in metres (`2.4 m`).
fn depth(o: &ChartObject, acronym: &str) -> Option<f64> {
    let value = &o.attributes.iter().find(|a| a.acronym == acronym)?.value;
    let number: f64 = value.split_whitespace().next()?.parse().ok()?;
    number.is_finite().then(|| depth_m(number))
}

fn object(o: &ChartObject) -> Object {
    let mut words: Vec<String> = o
        .attributes
        .iter()
        .filter(|a| !matches!(a.acronym.as_str(), "VALSOU" | "DRVAL1" | "DRVAL2"))
        .map(|a| format!("{}: {}", a.name, a.value))
        .collect();
    words.extend(o.text.clone());
    Object {
        class: clean(&o.class),
        kind: clean(&o.class_name),
        depth_m: depth(o, "VALSOU"),
        drval1_m: depth(o, "DRVAL1"),
        drval2_m: depth(o, "DRVAL2"),
        text_from_files: clean(&words.join("; ")),
    }
}

/// One look: at `at`, `radius_m` round it.
struct Probe {
    at: LatLon,
    radius_m: f64,
    splits: u32,
}

/// Probes whose circles cover the circle of `radius_m` round `centre`.
fn probes(centre: LatLon, radius_m: f64) -> Vec<Probe> {
    let side = 2.0 * radius_m / f64::from(GRID);
    let reach = side * std::f64::consts::FRAC_1_SQRT_2;
    let mut out = Vec::new();
    for row in -(GRID / 2)..=(GRID / 2) {
        for col in -(GRID / 2)..=(GRID / 2) {
            let (north, east) = (f64::from(row) * side, f64::from(col) * side);
            if north.hypot(east) - reach <= radius_m {
                out.push(Probe {
                    at: offset(centre, north, east),
                    radius_m: reach,
                    splits: 0,
                });
            }
        }
    }
    out
}

/// The point `north_m` and `east_m` from `from`.
fn offset(from: LatLon, north_m: f64, east_m: f64) -> LatLon {
    let dist_nm = north_m.hypot(east_m) / dhruva_core::M_PER_NM;
    let p = destination(from, east_m.atan2(north_m).to_degrees(), dist_nm);
    LatLon {
        lat: p.lat,
        lon: norm_lon(p.lon),
    }
}

fn radius_px(at: LatLon, radius_m: f64) -> f32 {
    let m_per_px = EARTH_M * at.lat.to_radians().cos() / WORLD_PX;
    (radius_m / m_per_px) as f32
}

pub fn chart_at(ctx: &Ctx, args: ChartAtArgs) -> Result<Answer, ToolError> {
    let centre = args.point.check("point")?;
    let radius_nm = args.radius_nm.unwrap_or(DEFAULT_RADIUS_NM);
    if !(radius_nm > 0.0 && radius_nm <= MAX_RADIUS_NM) {
        return Err(ToolError::BadInput(format!(
            "radius_nm must be above 0 and at most {MAX_RADIUS_NM}."
        )));
    }

    let mut todo = if centre.lat.abs() < MAX_LAT {
        probes(centre, nm_to_m(radius_nm))
    } else {
        Vec::new()
    };
    let mut uncharted = todo.is_empty();
    let mut cut = false;
    let mut seen = BTreeSet::new();
    let mut chart_keys = BTreeSet::new();
    let mut charts = Vec::new();
    let mut found: Vec<(u8, ChartObject)> = Vec::new();
    while let Some(p) = todo.pop() {
        let ObjectsAt { cell, objects, .. } =
            ctx.reader
                .objects_at(p.at, f64::from(ZOOM), radius_px(p.at, p.radius_m))?;
        if objects.len() >= PICK_LIMIT {
            if p.splits < SPLITS {
                // Four smaller circles that cover this one.
                let step = p.radius_m / 2.0;
                for (north, east) in [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
                    todo.push(Probe {
                        at: offset(p.at, north * step, east * step),
                        radius_m: p.radius_m * 0.75,
                        splits: p.splits + 1,
                    });
                }
            } else {
                cut = true;
            }
        }
        match cell {
            None => uncharted = true,
            Some(cell) => {
                if chart_keys.insert((cell.name.clone(), cell.edition, cell.update)) {
                    charts.push(chart(cell));
                }
            }
        }
        for o in objects {
            let Some(rank) = rank(&o.class) else {
                continue;
            };
            let key = format!("{}|{:?}|{:?}", o.class, o.attributes, o.text);
            if seen.insert(key) {
                found.push((rank, o));
            }
        }
    }

    // The dangers first, the shallowest first among the soundings.
    found.sort_by(|a, b| {
        let d = |o: &ChartObject| depth(o, "VALSOU").unwrap_or(f64::INFINITY);
        a.0.cmp(&b.0)
            .then_with(|| d(&a.1).total_cmp(&d(&b.1)))
            .then_with(|| a.1.class.cmp(&b.1.class))
    });
    cut |= found.len() > MAX_OBJECTS;
    let has_depths = found
        .iter()
        .any(|(_, o)| matches!(o.class.as_str(), "DEPARE" | "DRGARE" | "SOUNDG"));
    text(&Around {
        source: "The vector charts on this computer, read by Dhruva.",
        centre: pos(centre),
        radius_nm,
        depths: if has_depths {
            "Chart depths found."
        } else {
            "No chart with depths here"
        },
        charts,
        objects: found
            .iter()
            .take(MAX_OBJECTS)
            .map(|(_, o)| object(o))
            .collect(),
        list_cut: cut,
        some_spots_have_no_chart_data: uncharted,
        gaps: gaps(ctx.reader),
        how_read: "Read from spots spread over the circle. Soundings and depth areas are a \
                   sample: shallower water may lie between them. Objects alike in every way \
                   are listed once. Use check_route or chart_image before relying on a depth.",
        note: DEPTH_NOTE,
    })
}

fn chart(c: CellSummary) -> Chart {
    Chart {
        name: from_files(&c.name),
        source_label: c.source_label.as_deref().map(from_files),
        edition: c.edition,
        update: c.update,
        issue_date: (!c.issue_date.is_empty()).then(|| from_files(&c.issue_date)),
        scale: c.scale,
        warning: c.warning,
    }
}
