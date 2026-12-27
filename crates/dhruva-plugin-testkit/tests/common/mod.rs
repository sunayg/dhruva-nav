// SPDX-License-Identifier: Apache-2.0 OR MIT
#![allow(dead_code)]
//! Helpers for the kit's tests.

use dhruva_plugin_host::testkit::LatLon;
use dhruva_plugin_testkit::chart_query::{CheckOptions, Segment};
use dhruva_plugin_testkit::{Kit, KitBuilder};
use serde_json::{Value, json};
use std::path::PathBuf;

/// The bytes of a built test plugin (`scripts/build-plugins.sh`).
pub fn plugin(name: &str) -> KitBuilder {
    let path: PathBuf = [
        env!("CARGO_MANIFEST_DIR"),
        "..",
        "..",
        "target",
        "plugins",
        &format!("{name}.wasm"),
    ]
    .iter()
    .collect();
    let wasm = Kit::read_wasm(&path)
        .unwrap_or_else(|e| panic!("{e} (run scripts/build-plugins.sh first)"));
    Kit::builder(wasm)
}

pub fn ll(lat_deg: f64, lon_deg: f64) -> LatLon {
    LatLon { lat_deg, lon_deg }
}

pub fn seg(from: (f64, f64), to: (f64, f64)) -> Segment {
    Segment {
        from: ll(from.0, from.1),
        to: ll(to.0, to.1),
    }
}

pub fn opts(min_depth_m: f64, clearance_m: f64) -> CheckOptions {
    CheckOptions {
        min_depth_m,
        clearance_m,
    }
}

/// A closed rectangle ring `[lon, lat]`.
pub fn rect(lon0: f64, lat0: f64, lon1: f64, lat1: f64) -> Value {
    json!([[
        [lon0, lat0],
        [lon1, lat0],
        [lon1, lat1],
        [lon0, lat1],
        [lon0, lat0]
    ]])
}

pub fn polygon(coords: Value) -> Value {
    json!({"type": "Polygon", "coordinates": coords})
}

pub fn feature(props: Value, geometry: Value) -> Value {
    json!({"type": "Feature", "properties": props, "geometry": geometry})
}

pub fn coverage(chart: &str, finest: i64, lon0: f64, lat0: f64, lon1: f64, lat1: f64) -> Value {
    feature(
        json!({"kind": "coverage", "chart": chart, "finest": finest}),
        polygon(rect(lon0, lat0, lon1, lat1)),
    )
}

pub fn land(chart: &str, lon0: f64, lat0: f64, lon1: f64, lat1: f64) -> Value {
    feature(
        json!({"kind": "land", "chart": chart}),
        polygon(rect(lon0, lat0, lon1, lat1)),
    )
}

pub fn depth_area(chart: &str, depth_m: f64, lon0: f64, lat0: f64, lon1: f64, lat1: f64) -> Value {
    feature(
        json!({"kind": "depth-area", "chart": chart, "depth_m": depth_m}),
        polygon(rect(lon0, lat0, lon1, lat1)),
    )
}

pub fn danger(chart: &str, depth_m: f64, lon: f64, lat: f64) -> Value {
    feature(
        json!({"kind": "danger", "chart": chart, "depth_m": depth_m}),
        json!({"type": "Point", "coordinates": [lon, lat]}),
    )
}

pub fn base_land(lon0: f64, lat0: f64, lon1: f64, lat1: f64) -> Value {
    feature(
        json!({"kind": "base-land"}),
        polygon(rect(lon0, lat0, lon1, lat1)),
    )
}

pub fn collection(features: Vec<Value>) -> String {
    json!({"type": "FeatureCollection", "features": features}).to_string()
}
