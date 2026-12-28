// SPDX-License-Identifier: GPL-3.0-or-later

//! The chart check works with the plugin system off, and gives the same
//! answer as the `chart-query` service that plugins use.

mod common;
#[path = "../../dhruva-s57/tests/support/s57_writer.rs"]
mod s57_writer;
#[path = "support/synth_charts.rs"]
mod synth;

use std::path::Path;

use common::FakeClock;
use dhruva_engine::Engine;
use dhruva_plugin_protocol::{ChartSegment, SegmentClass};
use s57_writer::{CellSpec, write_cell};
use synth::{opts, seg};
use tempfile::TempDir;

/// An engine on its own data folder and the given chart folder.
fn engine(dir: &Path, charts: &Path, plugins_disabled: bool) -> Engine {
    let mut cfg = common::config(dir, &FakeClock::new());
    cfg.plugins_disabled = plugins_disabled;
    let e = common::open(cfg);
    let errs = e.set_chart_dirs(vec![charts.to_path_buf()]);
    assert!(errs.is_empty(), "{errs:?}");
    e
}

/// Across the test cell's land, its water, and open sea no chart covers.
fn legs() -> Vec<ChartSegment> {
    vec![
        seg((40.05, -73.97), (40.05, -73.93)),
        seg((40.02, -73.96), (40.02, -73.93)),
        seg((30.0, -40.0), (30.0, -39.9)),
    ]
}

#[test]
fn same_answer_as_the_plugin_service() {
    let dir = TempDir::new().unwrap();
    let charts = dir.path().join("charts");
    std::fs::create_dir(&charts).unwrap();
    write_cell(
        &charts.join("DH5TEST1.000"),
        CellSpec {
            depare_m: (10.0, 20.0),
            ..CellSpec::default()
        },
    );
    let on = engine(&dir.path().join("on"), &charts, false);
    let off = engine(&dir.path().join("off"), &charts, true);
    assert!(off.chart_query_for_tests().is_none(), "plugins are off");

    let (legs, opts) = (legs(), opts(5.0, 0.0));
    let got = off.check_chart_segments(&legs, &opts).unwrap();
    let plugins = on.chart_query_for_tests().unwrap();
    assert_eq!(got, plugins.check_segments(&legs, &opts).unwrap());
    // The charts were really read.
    let classes: Vec<_> = got.iter().map(|r| r.class).collect();
    assert_eq!(
        classes,
        [
            SegmentClass::Land,
            SegmentClass::Clear,
            SegmentClass::Unknown
        ]
    );
}

#[test]
fn no_charts_is_unknown_never_clear() {
    let dir = TempDir::new().unwrap();
    let mut cfg = common::config(dir.path(), &FakeClock::new());
    cfg.plugins_disabled = true;
    let e = common::open(cfg);
    let r = e.check_chart_segments(&legs(), &opts(5.0, 0.0)).unwrap();
    assert_eq!(r.len(), 3);
    assert!(r.iter().all(|s| s.class != SegmentClass::Clear), "{r:?}");
    // Open sea: the built-in base map has no depths.
    assert_eq!(r[2].class, SegmentClass::Unknown, "{r:?}");
}
