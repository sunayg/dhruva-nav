// SPDX-License-Identifier: GPL-3.0-or-later

//! A chart that could not be read when the folders were scanned is never
//! taken as clear: not after a rescan, a restart or a rebuild of the list.

#[path = "../../dhruva-charts/tests/support/bsb_writer.rs"]
mod bsb_writer;
mod common;
#[path = "../../dhruva-s57/tests/support/s57_writer.rs"]
mod s57_writer;
#[path = "support/synth_charts.rs"]
mod synth;

use std::path::{Path, PathBuf};
use std::time::Duration;

use common::FakeClock;
use dhruva_engine::{AiDraft, AiDraftData, DraftSummary, Engine, EngineConfig};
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
        self.start_with(|_| {})
    }

    fn start_with(&self, set: impl FnOnce(&mut EngineConfig)) -> Engine {
        let mut cfg = common::config(&self.dir.path().join("data"), &FakeClock::new());
        cfg.plugins_disabled = false;
        set(&mut cfg);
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
    // Starts as a chart does, and is cut short.
    std::fs::write(r.charts.join("DH5NEVER.000"), b"00120 ").unwrap();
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

/// The fine cell alone in a folder of its own, as on a memory card.
fn with_card(r: &Rig) -> PathBuf {
    let card = r.dir.path().join("card");
    std::fs::create_dir(&card).unwrap();
    std::fs::rename(&r.fine, card.join("DH5FINE1.000")).unwrap();
    card
}

#[test]
fn a_missing_chart_folder_is_unknown_where_its_charts_lay() {
    // Gone, or an empty mount point.
    for empty in [false, true] {
        let r = Rig::new();
        let card = with_card(&r);
        let e = r.start();
        e.set_chart_dirs(vec![r.charts.clone(), card.clone()]);
        assert_eq!(classes(&e), [Clear, Clear]);
        let aside = r.dir.path().join("aside");
        std::fs::rename(&card, &aside).unwrap();
        if empty {
            std::fs::create_dir(&card).unwrap();
        }
        // Twice: the place must outlast the list that no longer has them.
        for scan in 0..2 {
            e.set_chart_dirs(vec![r.charts.clone(), card.clone()]);
            assert_eq!(classes(&e), [Unknown, Clear], "{empty} rescan {scan}");
        }
        assert!(!e.chart_unread_everywhere());
        drop(e);
        let e = r.start();
        assert_eq!(classes(&e), [Unknown, Clear], "{empty} restarted");
        e.rebuild_chart_list();
        assert_eq!(classes(&e), [Unknown, Clear], "{empty} rebuilt");
        if empty {
            std::fs::remove_dir(&card).unwrap();
        }
        std::fs::rename(&aside, &card).unwrap();
        e.rebuild_chart_list();
        assert_eq!(classes(&e), [Clear, Clear], "{empty} back");
    }
}

/// Nothing is known of a folder that was never read.
#[test]
fn a_chart_folder_never_read_leaves_no_leg_clear() {
    let r = Rig::new();
    let e = r.start();
    e.set_chart_dirs(vec![r.charts.clone(), r.dir.path().join("never")]);
    assert!(e.chart_unread_everywhere());
    assert_eq!(classes(&e), [Unknown, Unknown]);
    drop(e);
    let e = r.start();
    assert_eq!(classes(&e), [Unknown, Unknown], "restarted");
}

#[test]
fn a_missing_folder_of_raster_charts_changes_nothing() {
    let r = Rig::new();
    let rasters = r.dir.path().join("rasters");
    std::fs::create_dir(&rasters).unwrap();
    let black_and_red = [[0, 0, 0], [200, 20, 20]];
    let refs = [
        (0.0, 0.0, 40.1, -74.0),
        (4.0, 0.0, 40.1, -73.9),
        (4.0, 4.0, 40.0, -73.9),
        (0.0, 4.0, 40.0, -74.0),
    ];
    let kap = rasters.join("a.kap");
    bsb_writer::write_bsb(&kap, 4, 4, 1, &black_and_red, &[1u8; 16], &refs, 20_000);
    let e = r.start();
    let dirs = vec![r.charts.clone(), rasters.clone()];
    e.set_chart_dirs(dirs.clone());
    std::fs::remove_dir_all(&rasters).unwrap();
    for scan in 0..2 {
        e.set_chart_dirs(dirs.clone());
        assert!(!e.chart_unread_everywhere(), "rescan {scan}");
        assert_eq!(classes(&e), [Clear, Clear], "rescan {scan}");
    }
    drop(e);
    let e = r.start();
    assert_eq!(classes(&e), [Clear, Clear], "restarted");
}

/// An app's Charts folder on a card, in and empty, then taken out: it held
/// no depths, so none are missing.
#[test]
fn a_library_folder_read_empty_is_not_unread_when_it_is_out() {
    let r = Rig::new();
    let card = r.dir.path().join("card");
    std::fs::create_dir(&card).unwrap();
    let e = r.start_with(|cfg| cfg.library_dirs = vec![card.clone()]);
    r.scan(&e);
    assert_eq!(classes(&e), [Clear, Clear]);
    std::fs::remove_dir(&card).unwrap();
    e.set_library_dirs(Vec::new(), true);
    assert_eq!(classes(&e), [Clear, Clear]);
    drop(e);
    // And it stays known after a restart.
    let e = r.start();
    assert_eq!(classes(&e), [Clear, Clear], "restarted");
}

/// With reading limited by the platform, a folder that shows no chart is
/// one Dhruva has no access to: its charts are unread where they lay.
#[test]
fn a_folder_with_no_access_is_unknown_where_its_charts_lay() {
    let r = Rig::new();
    let card = with_card(&r);
    let limited = |cfg: &mut EngineConfig| cfg.storage_limited = true;
    let e = r.start_with(limited);
    e.set_chart_dirs(vec![r.charts.clone(), card.clone()]);
    assert_eq!(classes(&e), [Clear, Clear]);
    // The folder can be listed, and shows no chart.
    std::fs::remove_file(card.join("DH5FINE1.000")).unwrap();
    std::fs::write(card.join("readme.txt"), b"not a chart").unwrap();
    // Twice: the place must outlast the list that no longer has them.
    for scan in 0..2 {
        e.set_chart_dirs(vec![r.charts.clone(), card.clone()]);
        assert_eq!(classes(&e), [Unknown, Clear], "rescan {scan}");
    }
    drop(e);
    let e = r.start_with(limited);
    assert_eq!(classes(&e), [Unknown, Clear], "restarted");
}

/// Said of a folder whose charts' places are not known, and of one where
/// they are.
const TOLD: &str = "Route checks can't say clear until this folder is back or removed.";
const TOLD_THERE: &str =
    "Route checks can't say clear where its charts lay until this folder is back or removed.";

fn told(e: &Engine) -> Vec<PathBuf> {
    let all = e.chart_errors().into_iter();
    all.filter(|(_, m)| m.ends_with(TOLD) || m.ends_with(TOLD_THERE))
        .map(|(p, _)| p)
        .collect()
}

#[test]
fn missing_empty_and_never_read_folders_are_told_to_people() {
    let r = Rig::new();
    let card = with_card(&r);
    let never = r.dir.path().join("never");
    let own = r.dir.path().join("own");
    std::fs::create_dir(&own).unwrap();
    let e = r.start_with(|cfg| cfg.library_dirs = vec![own.clone()]);
    let dirs = vec![r.charts.clone(), card.clone(), never.clone()];
    e.set_chart_dirs(dirs.clone());
    // The app's own empty Charts folder is fine.
    assert_eq!(
        told(&e),
        std::slice::from_ref(&never),
        "{:?}",
        e.chart_errors()
    );
    // The card is out: its mount point is left, empty.
    std::fs::remove_file(card.join("DH5FINE1.000")).unwrap();
    for scan in 0..2 {
        let returned = e.set_chart_dirs(dirs.clone());
        assert_eq!(told(&e), [never.clone(), card.clone()], "rescan {scan}");
        assert_eq!(returned, e.chart_errors());
        // Where the card's charts lay is known, the other's is not.
        assert!(said(&e, &card).ends_with(TOLD_THERE), "{}", said(&e, &card));
        assert!(said(&e, &never).ends_with(TOLD), "{}", said(&e, &never));
    }
    drop(e);
    let e = r.start();
    assert_eq!(told(&e), [never, card], "restarted");
}

fn said(e: &Engine, folder: &Path) -> String {
    let all = e.chart_errors().into_iter();
    all.filter(|(p, _)| p == folder).map(|(_, m)| m).collect()
}

/// A person can't remove the app's own Charts folder on a card.
#[test]
fn a_card_folder_that_is_out_is_not_to_be_removed() {
    let r = Rig::new();
    let card = with_card(&r);
    let e = r.start_with(|cfg| cfg.library_dirs = vec![card.clone()]);
    r.scan(&e);
    std::fs::remove_dir_all(&card).unwrap();
    e.set_library_dirs(Vec::new(), true);
    let message = said(&e, &card);
    let end = "put the card back in. Route checks can't say clear where its charts lay \
               until this folder is back.";
    assert!(message.ends_with(end), "{message}");
    drop(e);
    let e = r.start();
    let message = said(&e, &card);
    assert!(message.ends_with(end), "restarted: {message}");
}

/// A file named like a cell that was never a chart takes nothing from the
/// route checks.
#[test]
fn a_file_that_is_not_s57_is_no_unread_chart() {
    let r = Rig::new();
    let e = r.start();
    let other = r.charts.join("BACKUP.000");
    std::fs::write(&other, b"the first part of some split archive").unwrap();
    r.scan(&e);
    assert!(e.chart_errors().iter().any(|(p, _)| *p == other));
    assert!(!e.chart_unread_everywhere());
    assert_eq!(classes(&e), [Clear, Clear]);
    let said = note(&e, FAR);
    assert!(!said.contains(SOME), "{said}");
    drop(e);
    let e = r.start();
    assert_eq!(classes(&e), [Clear, Clear], "restarted");
}

/// An encrypted S-63 cell and a broken download start like no S-57 file,
/// but carry a cell's name: they are charts that could not be read.
#[test]
fn a_cell_name_with_no_leader_is_an_unread_chart() {
    for name in ["GB5X01SW.000", "gb5x01sw.000"] {
        let r = Rig::new();
        let e = r.start();
        r.scan(&e);
        assert_eq!(classes(&e), [Clear, Clear]);
        let bytes: Vec<u8> = (0..4096u32).map(|i| (i * 167 % 251) as u8 + 1).collect();
        std::fs::write(r.charts.join(name), bytes).unwrap();
        // Readable charts, one of them coarser, lie under both legs.
        r.scan(&e);
        assert!(e.chart_unread_everywhere(), "{name}");
        assert_eq!(classes(&e), [Unknown, Unknown], "{name}");
    }
}

/// A broken copy of a chart may be empty: it still counts.
#[test]
fn an_empty_cell_file_is_an_unread_chart() {
    let r = Rig::new();
    let e = r.start();
    std::fs::write(r.charts.join("DH5EMPTY.000"), b"").unwrap();
    r.scan(&e);
    assert!(e.chart_unread_everywhere());
}
