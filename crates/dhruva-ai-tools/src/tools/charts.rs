// SPDX-License-Identifier: GPL-3.0-or-later

//! Every depth and danger the charts have around a point.
//!
//! The list comes from the chart data itself ([`Reader::features_near`]),
//! so it does not depend on what is drawn. What is missing from it is said:
//! what was cut, which classes are left out, where no chart covers.
//!
//! [`Reader::features_near`]: crate::reader::Reader::features_near

use std::collections::BTreeMap;

use dhruva_engine::chart_features::{ChartFeature, ChartFeatures, Cover, FeatureDepth, Shallowest};
use dhruva_engine::{CellSummary, Prim};
use dhruva_plugin_protocol::HostError;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{
    Answer, Ctx, DEPTH_NOTE, FromFiles, Gaps, Point, Pos, ToolError, clean, degrees, from_files,
    gaps, json, pos, round,
};

const DEFAULT_RADIUS_NM: f64 = 0.25;
const MAX_RADIUS_NM: f64 = 2.0;
const MAX_OBJECTS: usize = 150;
/// The most bytes of JSON in an answer.
const MAX_BYTES: usize = 60 * 1024;
/// The characters kept of each object's text, tried in turn until the answer
/// fits. Only then are objects cut.
const TEXT_CHARS: [usize; 3] = [500, 160, 80];
/// The most charts of each kind that are named.
const MAX_CHARTS: usize = 20;
/// Attributes about where the data is from and how it is drawn, and those
/// with a field of their own.
const NOT_IN_TEXT: &[&str] = &[
    "DRVAL1", "DRVAL2", "NINFOM", "NOBJNM", "NTXTDS", "PICREP", "QUASOU", "RECDAT", "RECIND",
    "SCAMAX", "SCAMIN", "SORDAT", "SORIND", "VALDCO", "VALSOU", "WATLEV",
];
const HOW_READ: &str = "Every object of the listed classes in the circle, from the finest vector \
     chart at each place, the most dangerous first. An object of unknown depth may be shallower \
     than shallowest. depth_m is the least depth charted for the object, for an area its shallow \
     end (drval1_m); drval2_m is the deep end. Depths are in metres below chart datum, rounded \
     to the shallow side; a negative depth dries. position is the nearest part of the object. \
     bearing_deg is true, from the centre.";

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
    shape: &'static str,
    /// An index in `charts`.
    chart: usize,
    position: Pos,
    distance_nm: f64,
    bearing_deg: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    centre_inside: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    depth_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    depth: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    drval1_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    drval2_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    water_level: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sounding_quality: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    clearance_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    clearance: Option<&'static str>,
    #[serde(skip_serializing_if = "String::is_empty")]
    text_from_files: String,
}

#[derive(Serialize)]
struct Least {
    depth_m: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    depth: Option<String>,
    class: String,
    kind: String,
    position: Pos,
    distance_nm: f64,
    bearing_deg: Option<u16>,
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
struct Raster {
    #[serde(flatten)]
    name: FromFiles,
    scale: u32,
}

#[derive(Serialize)]
struct Around {
    source: &'static str,
    centre: Pos,
    radius_nm: f64,
    depths: &'static str,
    warnings: Vec<String>,
    /// Over every object found, also those not listed.
    shallowest: Option<Least>,
    depth_not_known_count: usize,
    objects_found: usize,
    objects_listed: usize,
    list_cut: bool,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    cut_by_class: BTreeMap<String, usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    shallowest_cut_m: Option<f64>,
    objects: Vec<Object>,
    charts: Vec<Chart>,
    charts_used: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    charts_not_read_here: Vec<FromFiles>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    raster_charts_here: Vec<Raster>,
    classes_left_out: BTreeMap<String, String>,
    #[serde(flatten)]
    gaps: Gaps,
    how_read: &'static str,
    note: &'static str,
}

/// A depth or a clearance in metres, down to a tenth: never deeper or higher
/// than charted. The small term only undoes the noise of 4.2 as a binary
/// number (it is a thousandth of a millimetre).
fn floor_dm(v: f64) -> f64 {
    // Not -0.0.
    (v * 10.0 + 1e-5).floor() / 10.0 + 0.0
}

/// What a depth means, where the number alone could mislead.
fn in_words(depth: FeatureDepth) -> Option<String> {
    match depth {
        FeatureDepth::NotKnown => Some("depth not known".into()),
        FeatureDepth::Known(d) if floor_dm(d) < 0.0 => {
            Some(format!("dries: {:.1} m above chart datum", -floor_dm(d)))
        }
        _ => None,
    }
}

fn distance(nm: f64) -> f64 {
    round(nm, 3)
}

fn object(f: &ChartFeature, text_chars: usize) -> Object {
    let o = &f.object;
    let words: Vec<String> = o
        .attributes
        .iter()
        .filter(|a| !NOT_IN_TEXT.contains(&a.acronym.as_str()))
        .map(|a| format!("{}: {}", a.name, a.value))
        .collect();
    let words = clean(&words.join("; "));
    Object {
        class: clean(&o.class),
        kind: clean(&o.class_name),
        shape: match o.prim {
            Prim::Point => "point",
            Prim::Line => "line",
            Prim::Area => "area",
        },
        chart: f.chart,
        position: pos(f.nearest),
        distance_nm: distance(f.distance_nm),
        bearing_deg: f.bearing_deg.map(degrees),
        centre_inside: (o.prim == Prim::Area).then_some(f.centre_inside),
        depth_m: match f.depth {
            FeatureDepth::Known(d) => Some(floor_dm(d)),
            _ => None,
        },
        depth: in_words(f.depth),
        drval1_m: f.drval1_m.map(floor_dm),
        drval2_m: f.drval2_m.map(floor_dm),
        water_level: f.water_level.as_deref().map(clean),
        sounding_quality: f.sounding_quality.as_deref().map(clean),
        clearance_m: f.clearance_m.map(floor_dm),
        clearance: (f.overhead && f.clearance_m.is_none()).then_some("clearance not known"),
        text_from_files: if words.chars().count() > text_chars {
            words.chars().take(text_chars).chain(['…']).collect()
        } else {
            words
        },
    }
}

fn least(s: &Shallowest) -> Least {
    Least {
        depth_m: floor_dm(s.depth_m),
        depth: in_words(FeatureDepth::Known(s.depth_m)),
        class: clean(&s.class),
        kind: clean(&s.class_name),
        position: pos(s.nearest),
        distance_nm: distance(s.distance_nm),
        bearing_deg: s.bearing_deg.map(degrees),
    }
}

fn chart(c: &CellSummary) -> Chart {
    Chart {
        name: from_files(&c.name),
        source_label: c.source_label.as_deref().map(from_files),
        edition: c.edition,
        update: c.update,
        issue_date: (!c.issue_date.is_empty()).then(|| from_files(&c.issue_date)),
        scale: c.scale,
        warning: c.warning.clone(),
    }
}

fn depths_line(f: &ChartFeatures) -> &'static str {
    match (f.cover, &f.shallowest) {
        (Cover::None, _) => "No vector chart covers this place. The depths are not known.",
        (_, Some(_)) => "Chart depths found.",
        (_, None) => "A vector chart covers this place but gives no depths. They are not known.",
    }
}

fn warnings(f: &ChartFeatures, gaps: &Gaps) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut say = |yes: bool, text: &str| {
        if yes {
            out.push(text.into());
        }
    };
    say(
        f.beyond_limit,
        "Charts beyond 85 degrees north or south are not read. That part is not known.",
    );
    say(
        f.cover == Cover::Part,
        "No vector chart covers part of the circle. Dangers there are not listed.",
    );
    say(
        f.depth_gap && f.shallowest.is_some(),
        "In part of the circle the chart gives no depth area. The depth there is not known.",
    );
    say(
        !f.failed.is_empty(),
        "Some charts here could not be read. Dangers on them are not listed. \
         A coarser chart may stand in for them.",
    );
    say(
        !gaps.missing_chart_folders.is_empty() || !gaps.skipped_charts.is_empty(),
        "Some chart folders or charts could not be read at all. They may cover this place.",
    );
    say(
        !f.rasters.is_empty(),
        "A raster chart covers this place too. It is a picture: its depths and dangers are \
         not listed. Look at it with chart_image.",
    );
    say(
        !f.cut.is_empty(),
        "The list was cut, the least dangerous first. Ask with a smaller radius for the rest.",
    );
    if f.depth_not_known > 0 {
        out.push(format!(
            "{} objects have no known depth. They may be shallower than shallowest.",
            f.depth_not_known
        ));
    }
    if f.unreadable > 0 {
        out.push(format!(
            "{} objects have no position that can be read. They are not listed.",
            f.unreadable
        ));
    }
    out
}

fn answer(ctx: &Ctx, args: &ChartAtArgs, f: &ChartFeatures, text_chars: usize) -> Around {
    let gaps = gaps(ctx.reader);
    Around {
        source: "The vector charts on this computer, read by Dhruva.",
        centre: Pos {
            lat_deg: args.point.lat_deg,
            lon_deg: args.point.lon_deg,
        },
        radius_nm: args.radius_nm.unwrap_or(DEFAULT_RADIUS_NM),
        depths: depths_line(f),
        warnings: warnings(f, &gaps),
        shallowest: f.shallowest.as_ref().map(least),
        depth_not_known_count: f.depth_not_known,
        objects_found: f.total,
        objects_listed: f.features.len(),
        list_cut: !f.cut.is_empty(),
        cut_by_class: f.cut.iter().map(|(c, n)| (clean(c), *n)).collect(),
        shallowest_cut_m: f.shallowest_cut_m.map(floor_dm),
        objects: f.features.iter().map(|o| object(o, text_chars)).collect(),
        charts: f.charts.iter().take(MAX_CHARTS).map(chart).collect(),
        charts_used: f.charts.len(),
        charts_not_read_here: f
            .failed
            .iter()
            .take(MAX_CHARTS)
            .map(|c| from_files(&c.name))
            .collect(),
        raster_charts_here: f
            .rasters
            .iter()
            .take(MAX_CHARTS)
            .map(|r| Raster {
                name: from_files(&r.name),
                scale: r.scale,
            })
            .collect(),
        classes_left_out: f
            .classes_left_out
            .iter()
            .map(|(c, n)| (clean(c), clean(n)))
            .collect(),
        gaps,
        how_read: HOW_READ,
        note: DEPTH_NOTE,
    }
}

pub fn chart_at(ctx: &Ctx, args: ChartAtArgs) -> Result<Answer, ToolError> {
    let centre = args.point.check("point")?;
    let radius_nm = args.radius_nm.unwrap_or(DEFAULT_RADIUS_NM);
    if !(radius_nm > 0.0 && radius_nm <= MAX_RADIUS_NM) {
        return Err(ToolError::BadInput(format!(
            "radius_nm must be above 0 and at most {MAX_RADIUS_NM}."
        )));
    }
    let mut found = ctx
        .reader
        .features_near(centre, radius_nm, MAX_OBJECTS)
        .map_err(|e| match e {
            HostError::Busy => ToolError::NotReady(
                "The charts are busy. Ask again in a few seconds. \
                 If it keeps happening, ask with a smaller radius."
                    .into(),
            ),
            e => e.into(),
        })?;
    let mut text = String::new();
    for chars in TEXT_CHARS {
        text = json(&answer(ctx, &args, &found, chars))?;
        if text.len() <= MAX_BYTES {
            return Ok(Answer::Text(text));
        }
    }
    // Still too long: the least dangerous go, and are counted.
    let chars = TEXT_CHARS[TEXT_CHARS.len() - 1];
    while text.len() > MAX_BYTES && !found.features.is_empty() {
        found.keep(found.features.len() * 9 / 10);
        text = json(&answer(ctx, &args, &found, chars))?;
    }
    Ok(Answer::Text(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depths_are_never_rounded_up() {
        for (charted, given) in [
            (4.2, 4.2),
            (4.29, 4.2),
            (4.2999, 4.2),
            (0.04, 0.0),
            (-0.04, -0.1),
            (-1.25, -1.3),
            (-1.2, -1.2),
            (f64::from(4.2_f32), 4.2),
            (16.1, 16.1),
        ] {
            assert_eq!(floor_dm(charted), given, "{charted}");
        }
        for tenths in -500..20_000 {
            let v = f64::from(tenths) / 10.0;
            assert_eq!(floor_dm(v), v);
        }
    }

    #[test]
    fn drying_and_unknown_depths_are_explained() {
        assert_eq!(
            in_words(FeatureDepth::Known(-1.25)).unwrap(),
            "dries: 1.3 m above chart datum"
        );
        assert_eq!(in_words(FeatureDepth::NotKnown).unwrap(), "depth not known");
        assert!(in_words(FeatureDepth::Known(0.0)).is_none());
        assert!(in_words(FeatureDepth::NotGiven).is_none());
    }
}
