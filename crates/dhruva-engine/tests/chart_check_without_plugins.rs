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
use dhruva_engine::{AiDraft, AiDraftData, Engine};
use dhruva_plugin_protocol::{ChartSegment, ProposedData, RouteData, SegmentClass};
use s57_writer::{CellSpec, UpdateSpec, write_cell, write_update};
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

/// A finer cell over a coarser one, both with water deep enough.
fn two_cells(charts: &Path) {
    for (name, scale) in [("DH5COARS", 90_000), ("DH5FINE1", 5_000)] {
        write_cell(
            &charts.join(format!("{name}.000")),
            CellSpec {
                name: name.into(),
                compilation_scale: scale,
                depare_m: (10.0, 20.0),
                ..CellSpec::default()
            },
        );
    }
}

/// Its producer cancelled the finer cell (an update with edition 0): what it
/// and the coarser one say is not to be relied on.
#[test]
fn a_cancelled_cell_is_never_clear() {
    let water = [seg((40.02, -73.96), (40.02, -73.93))];
    let dir = TempDir::new().unwrap();
    let charts = dir.path().join("charts");
    std::fs::create_dir(&charts).unwrap();
    two_cells(&charts);
    write_update(
        &charts.join("DH5FINE1.001"),
        &UpdateSpec {
            name: "DH5FINE1".into(),
            edition: 0,
            update: 1,
            records: Vec::new(),
        },
    );
    let data = dir.path().join("data");
    // The second start takes the charts from the saved list.
    for start in ["scanned", "listed"] {
        let mut cfg = common::config(&data, &FakeClock::new());
        cfg.plugins_disabled = true;
        let e = common::open(cfg);
        e.set_chart_dirs(vec![charts.clone()]);
        let got = e.check_chart_segments(&water, &opts(5.0, 0.0)).unwrap();
        assert_eq!(got[0].class, SegmentClass::Unknown, "{start}: {got:?}");
    }
}

/// The finer cell is damaged, or gone, after the scan and before the check.
/// The coarser one says deep water: that must not be taken as clear.
#[test]
fn a_chart_that_cannot_be_read_is_never_clear() {
    let water = [seg((40.02, -73.96), (40.02, -73.93))];
    for (gone, restarted) in [(false, false), (true, true)] {
        let dir = TempDir::new().unwrap();
        let charts = dir.path().join("charts");
        std::fs::create_dir(&charts).unwrap();
        two_cells(&charts);
        let data = dir.path().join("data");
        if restarted {
            // The second start takes the charts from the saved list.
            drop(engine(&data, &charts, false));
        }
        let e = engine(&data, &charts, false);
        let fine = charts.join("DH5FINE1.000");
        if gone {
            std::fs::remove_file(&fine).unwrap();
        } else {
            std::fs::write(&fine, b"not a chart any more").unwrap();
        }
        let opts = opts(5.0, 0.0);
        let got = e.check_chart_segments(&water, &opts).unwrap();
        assert_eq!(got[0].class, SegmentClass::Unknown, "gone {gone}: {got:?}");
        let plugins = e.chart_query_for_tests().unwrap();
        let got = plugins.check_segments(&water, &opts).unwrap();
        assert_eq!(got[0].class, SegmentClass::Unknown, "plugins: {got:?}");
        let errors = e.chart_errors();
        assert!(
            errors.iter().any(|(p, _)| p.ends_with("DH5FINE1.000")),
            "{errors:?}"
        );
        // A draft says so too.
        let app = uuid::Uuid::new_v4();
        let at = |lat_deg, lon_deg| dhruva_plugin_protocol::LatLon { lat_deg, lon_deg };
        let d = e
            .add_ai_draft(&AiDraft {
                id: uuid::Uuid::new_v4(),
                app,
                app_name: "Test app".into(),
                made: FakeClock::new().now(),
                what: AiDraftData::New(ProposedData::NewRoute(RouteData {
                    name: "Water".into(),
                    points: vec![at(40.02, -73.96), at(40.02, -73.93)],
                })),
                note: None,
            })
            .unwrap();
        while e.check_ai_draft() {}
        let d = e.draft(d.id).unwrap();
        let note = dhruva_engine::DraftSummary::from(&d).check_note().unwrap();
        assert!(note.contains("no chart depths"), "{note}");
        assert!(note.contains("Some charts could not be read."), "{note}");
    }
}
