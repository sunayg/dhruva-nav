// SPDX-License-Identifier: GPL-3.0-or-later

//! A chart that could not be read when the folders were scanned is never
//! taken as clear: not after a rescan, a restart or a rebuild of the list.

mod common;
#[path = "../../dhruva-s57/tests/support/s57_writer.rs"]
mod s57_writer;
#[path = "support/synth_charts.rs"]
mod synth;

use std::path::{Path, PathBuf};
use std::time::Duration;

use common::FakeClock;
use dhruva_engine::{AiDraft, AiDraftData, DraftSummary, Engine};
use dhruva_plugin_protocol::{ProposedData, RouteData, SegmentClass};
use s57_writer::{CellSpec, write_cell};
use synth::{opts, seg};
use tempfile::TempDir;

const NEAR: [(f64, f64); 2] = [(40.02, -73.96), (40.02, -73.93)];
/// One degree south: its own cell, nowhere near the others.
const FAR: [(f64, f64); 2] = [(39.02, -73.96), (39.02, -73.93)];
const SOME: &str = "Some charts could not be read.";
const NONE_CLEAR: &str = "Some charts could not be read. No leg is called clear.";

fn cell(charts: &Path, name: &str, scale: u32, north_deg: f64) -> PathBuf {
    let path = charts.join(format!("{name}.000"));
    write_cell(
        &path,
        CellSpec {
            name: name.into(),
            compilation_scale: scale,
            shift_deg: (north_deg, 0.0),
            depare_m: (10.0, 20.0),
            ..CellSpec::default()
        },
    );
    path
}

struct Rig {
    dir: TempDir,
    charts: PathBuf,
    fine: PathBuf,
}

impl Rig {
    /// A fine cell over a coarse one, and a cell far off: deep water all.
    fn new() -> Rig {
        let dir = TempDir::new().unwrap();
        let charts = dir.path().join("charts");
        std::fs::create_dir(&charts).unwrap();
        cell(&charts, "DH5COARS", 90_000, 0.0);
        let fine = cell(&charts, "DH5FINE1", 5_000, 0.0);
        cell(&charts, "DH5FARAW", 5_000, -1.0);
        Rig { dir, charts, fine }
    }

    /// A start of Dhruva: the saved chart folders, if any, are scanned.
    fn start(&self) -> Engine {
        let mut cfg = common::config(&self.dir.path().join("data"), &FakeClock::new());
        cfg.plugins_disabled = false;
        let e = common::open(cfg);
        assert!(e.wait_for_first_chart_scan(Duration::from_secs(30)));
        e
    }

    fn scan(&self, e: &Engine) {
        e.set_chart_dirs(vec![self.charts.clone()]);
    }

    fn damage_fine(&self) {
        std::fs::write(&self.fine, b"not a chart any more").unwrap();
    }
}

/// The class of the near leg and of the far one, the same through the
/// engine and through the service plugins use.
fn classes(e: &Engine) -> [SegmentClass; 2] {
    let legs = [seg(NEAR[0], NEAR[1]), seg(FAR[0], FAR[1])];
    let opts = opts(5.0, 0.0);
    let got = e.check_chart_segments(&legs, &opts).unwrap();
    let plugins = e.chart_query_for_tests().unwrap();
    assert_eq!(got, plugins.check_segments(&legs, &opts).unwrap());
    [got[0].class, got[1].class]
}

/// The note of a draft of a route along `leg`.
fn note(e: &Engine, leg: [(f64, f64); 2]) -> String {
    let at = |(lat_deg, lon_deg)| dhruva_plugin_protocol::LatLon { lat_deg, lon_deg };
    let d = e
        .add_ai_draft(&AiDraft {
            id: uuid::Uuid::new_v4(),
            app: uuid::Uuid::new_v4(),
            app_name: "Test app".into(),
            made: FakeClock::new().now(),
            what: AiDraftData::New(ProposedData::NewRoute(RouteData {
                name: "Water".into(),
                points: leg.map(at).to_vec(),
            })),
            note: None,
        })
        .unwrap();
    while e.check_ai_draft() {}
    DraftSummary::from(&e.draft(d.id).unwrap())
        .check_note()
        .unwrap()
}

use SegmentClass::{Clear, Unknown};

#[test]
fn a_damaged_cell_stays_unknown_after_rescans_and_restarts() {
    let r = Rig::new();
    let e = r.start();
    r.scan(&e);
    assert_eq!(classes(&e), [Clear, Clear]);
    r.damage_fine();
    // Twice: the place must outlast the list that no longer has the chart.
    for scan in 0..2 {
        r.scan(&e);
        assert_eq!(classes(&e), [Unknown, Clear], "rescan {scan}");
    }
    assert!(!e.chart_unread_everywhere());
    let near = note(&e, NEAR);
    assert!(near.contains("no chart depths"), "{near}");
    assert!(near.contains(SOME) && !near.contains(NONE_CLEAR), "{near}");
    assert!(!note(&e, FAR).contains("All legs are clear"));
    drop(e);
    for start in 0..2 {
        let e = r.start();
        assert_eq!(classes(&e), [Unknown, Clear], "start {start}");
    }
    let e = r.start();
    e.rebuild_chart_list();
    assert_eq!(classes(&e), [Unknown, Clear], "rebuilt");
}

/// Dhruva starts with the chart already damaged: the saved list shows it
/// and the scan that follows cannot open it.
#[test]
fn a_cell_damaged_while_dhruva_was_closed_is_unknown() {
    let r = Rig::new();
    let e = r.start();
    r.scan(&e);
    drop(e);
    r.damage_fine();
    let e = r.start();
    assert_eq!(classes(&e), [Unknown, Clear]);
}

/// A chart that never opened has no known place.
#[test]
fn a_chart_never_read_leaves_no_leg_clear() {
    let r = Rig::new();
    let e = r.start();
    std::fs::write(r.charts.join("DH5NEVER.000"), b"not a chart").unwrap();
    r.scan(&e);
    assert!(e.chart_unread_everywhere());
    assert_eq!(classes(&e), [Unknown, Unknown]);
    assert!(note(&e, FAR).contains(NONE_CLEAR));
    drop(e);
    let e = r.start();
    assert_eq!(classes(&e), [Unknown, Unknown], "restarted");
}

#[test]
fn a_bad_raster_chart_changes_nothing() {
    let r = Rig::new();
    let e = r.start();
    std::fs::write(r.charts.join("BAD.kap"), b"not a chart").unwrap();
    std::fs::write(r.charts.join("BAD.mbtiles"), b"not a chart").unwrap();
    r.scan(&e);
    assert!(!e.chart_unread_everywhere());
    assert_eq!(classes(&e), [Clear, Clear]);
}

/// A cell that reads without a damaged update is out of date: not clear.
#[test]
fn a_cell_with_a_damaged_update_is_unknown_where_it_lies() {
    let r = Rig::new();
    std::fs::write(r.charts.join("DH5FARAW.001"), b"not an update").unwrap();
    let e = r.start();
    r.scan(&e);
    assert!(!e.chart_unread_everywhere());
    assert_eq!(classes(&e), [Clear, Unknown]);
    drop(e);
    let e = r.start();
    assert_eq!(classes(&e), [Clear, Unknown], "restarted");
}

#[test]
fn a_cm93_set_that_cannot_be_opened_leaves_no_leg_clear() {
    let r = Rig::new();
    let cells = r.charts.join("cm93/00300000/E");
    std::fs::create_dir_all(&cells).unwrap();
    std::fs::write(cells.join("00300000.E"), b"a cell, with no dictionary").unwrap();
    let e = r.start();
    r.scan(&e);
    assert!(e.chart_unread_everywhere(), "{:?}", e.chart_errors());
    assert_eq!(classes(&e), [Unknown, Unknown]);
}
