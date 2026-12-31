// SPDX-License-Identifier: GPL-3.0-or-later

//! The first start without chart groups, a saved folder order or charts
//! hidden in Settings: what they showed becomes switched-off charts.

mod common;

#[path = "../../dhruva-charts/tests/support/bsb_writer.rs"]
mod bsb_writer;
#[path = "../../dhruva-cm93/tests/support/cm93_writer.rs"]
mod cm93_writer;
#[path = "../../dhruva-s57/tests/support/s57_writer.rs"]
mod s57_writer;

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{FakeClock, config, fix_at, open};
use dhruva_charts::{ChartGroup, GroupElement};
use dhruva_cm93::{Level, cell_index, cell_rel_path};
use dhruva_core::{Bounds, ColourMode, LatLon, TileId, lonlat_to_world_px, tile_bounds};
use dhruva_engine::{AnchorState, ChartHereState, ChartNotice, Engine, OpenHooks, Store, ViewArea};
use dhruva_s52::LOGICAL_PX_PER_MM;
use s57_writer::BUOY;
use tempfile::TempDir;

use ChartNotice::{GroupCleared, OrderCleared};

const KEYS: [&str; 4] = [
    "chart_folder_order",
    "chart_group_active",
    "chart_groups_auto",
    "hidden_charts",
];
const WAIT: Duration = Duration::from_secs(10);

const HERE: LatLon = LatLon {
    lat: 40.03,
    lon: -73.98,
};

fn tile_at(p: LatLon, z: u8) -> TileId {
    let (x, y) = lonlat_to_world_px(p, z);
    TileId {
        z,
        x: (x / 256.0) as u32,
        y: (y / 256.0) as u32,
    }
}

fn solid_kap(path: &Path, scale: u32) {
    let tb = tile_bounds(tile_at(HERE, 15));
    let b = Bounds {
        south: tb.south - 0.2,
        west: tb.west - 0.2,
        north: tb.north + 0.2,
        east: tb.east + 0.2,
    };
    let refs = [
        (0.0, 0.0, b.north, b.west),
        (4.0, 0.0, b.north, b.east),
        (4.0, 4.0, b.south, b.east),
        (0.0, 4.0, b.south, b.west),
    ];
    bsb_writer::write_bsb(
        path,
        4,
        4,
        1,
        &[[0, 0, 0], [200, 20, 20]],
        &[1u8; 16],
        &refs,
        scale,
    );
}

fn write_pack(path: &Path, kind: &str) {
    let t = tile_at(HERE, 15);
    let db = rusqlite::Connection::open(path).unwrap();
    db.execute_batch(
        "CREATE TABLE metadata (name TEXT, value TEXT);
         CREATE TABLE tiles (zoom_level INTEGER, tile_column INTEGER, tile_row INTEGER, tile_data BLOB);",
    )
    .unwrap();
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(256, 256, image::Rgba([255, 0, 255, 255]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    db.execute(
        "INSERT INTO tiles VALUES (?1, ?2, ?3, ?4)",
        rusqlite::params![t.z, t.x, (1u32 << t.z) - 1 - t.y, png.into_inner()],
    )
    .unwrap();
    db.execute("INSERT INTO metadata VALUES ('type', ?1)", [kind])
        .unwrap();
}

fn le(v: &[u16]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

fn cm93_cell(index: u32) -> cm93_writer::CellWriter {
    let mut w = cm93_writer::CellWriter::new('E', index as i32);
    let (lo, hi) = (2000u16, 63000u16);
    let a = w.edge(&[(lo, lo), (lo, hi), (hi, hi)]);
    let b = w.edge(&[(hi, hi), (hi, lo), (lo, lo)]);
    let mut attrs = vec![12u8, 1, 6];
    attrs.extend(b"20150312\0");
    w.object_n(1, 4 | 0x80, &le(&[2, a, b]), 2, &attrs);
    let p = w.point2d(32000, 32000);
    w.object(6, 1, &le(&[p]), &[]);
    w
}

/// A CM93 set holding the cell around the ENC test cell's buoy.
fn write_cm93(set: &Path) {
    let index = cell_index(BUOY.0, BUOY.1, Level::E);
    let w = cm93_cell(index);
    let rel = cell_rel_path(index, Level::E, '0')
        .to_string_lossy()
        .into_owned();
    cm93_writer::write_set(set, false, &[(rel.as_str(), w.bytes())]);
    let dict = Path::new(env!("CARGO_MANIFEST_DIR")).join("../dhruva-cm93/tests/data/dict");
    for d in std::fs::read_dir(dict).unwrap() {
        let d = d.unwrap();
        std::fs::copy(d.path(), set.join(d.file_name())).unwrap();
    }
}

/// Where the buoy of the CM93 test cell is.
fn buoy_at() -> LatLon {
    use dhruva_cm93::{Dictionary, ReadContext};
    let dict_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../dhruva-cm93/tests/data/dict");
    let dict = Dictionary::load(&dict_dir).unwrap();
    let index = cell_index(BUOY.0, BUOY.1, Level::E);
    let off = |_: &str| (0.0, 0.0);
    let ctx = ReadContext {
        dict: &dict,
        level: Level::E,
        cell_index: index,
        subcell: '0',
        set_id: "x",
        offsets: &off,
    };
    let cell = dhruva_cm93::read_cell(&cm93_cell(index).raw(), &ctx).unwrap();
    let f = cell
        .cell
        .features
        .iter()
        .find(|f| f.class == "BOYLAT")
        .expect("buoy");
    match &f.geometry {
        dhruva_s57::Geometry::Point(p) => *p,
        other => panic!("buoy is {other:?}"),
    }
}

/// Chart folders `charts/<name>`, one chart folder each, and a data folder.
struct World {
    dir: TempDir,
    clock: FakeClock,
    dirs: Vec<PathBuf>,
}

/// The owner's charts: a CM93 set, two KAPs, a base-layer picture pack and
/// an overlay pack, each kind in a folder of its own.
struct Owner {
    w: World,
    cm93: PathBuf,
    /// Every other chart, in path order.
    others: Vec<PathBuf>,
}

impl World {
    fn new() -> World {
        World {
            dir: TempDir::new().unwrap(),
            clock: FakeClock::new(),
            dirs: Vec::new(),
        }
    }

    fn folder(&mut self, name: &str) -> PathBuf {
        let p = self.dir.path().join("charts").join(name);
        std::fs::create_dir_all(&p).unwrap();
        if !self.dirs.contains(&p) {
            self.dirs.push(p.clone());
        }
        p
    }

    fn kap(&mut self, folder: &str, file: &str) -> PathBuf {
        let p = self.folder(folder).join(file);
        solid_kap(&p, 50_000);
        p
    }

    fn store(&self) -> Store {
        let data = self.dir.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        Store::open(&data.join("dhruva.sqlite")).unwrap()
    }

    fn sql(&self) -> rusqlite::Connection {
        drop(self.store());
        rusqlite::Connection::open(self.dir.path().join("data/dhruva.sqlite")).unwrap()
    }

    fn setting(&self, key: &str) -> Option<String> {
        self.store().get_setting(key).unwrap()
    }

    fn set(&self, key: &str, value: &str) {
        self.store().set_setting(key, value).unwrap();
    }

    /// The old settings still saved.
    fn old_keys(&self) -> Vec<&'static str> {
        KEYS.into_iter()
            .filter(|k| self.setting(k).is_some())
            .collect()
    }

    /// Save the chart folders, as the old version had.
    fn seed_dirs(&self) {
        self.set("chart_dirs", &serde_json::to_string(&self.dirs).unwrap());
    }

    fn open(&self) -> Engine {
        open(config(self.dir.path(), &self.clock))
    }

    /// Make the clearing fail, as a full disk would.
    fn break_save(&self) {
        self.sql()
            .execute_batch(
                "CREATE TRIGGER no_tidy BEFORE DELETE ON settings
                 WHEN OLD.key IN ('chart_folder_order', 'chart_group_active',
                                  'chart_groups_auto', 'hidden_charts')
                 BEGIN SELECT RAISE(ABORT, 'disk full'); END;",
            )
            .unwrap();
    }

    fn mend_save(&self) {
        self.sql().execute_batch("DROP TRIGGER no_tidy;").unwrap();
    }
}

impl Owner {
    fn new() -> Owner {
        let mut w = World::new();
        let cm93_folder = w.folder("cm93");
        write_cm93(&cm93_folder.join("set"));
        let a = w.kap("kaps", "a.kap");
        let b = w.kap("kaps", "b.kap");
        let base = w.folder("base").join("base.mbtiles");
        write_pack(&base, "baselayer");
        let over = w.folder("over").join("over.mbtiles");
        write_pack(&over, "overlay");
        let mut others = vec![a, b, base, over];
        others.sort();
        w.seed_dirs();
        w.set(
            "chart_group_active",
            &format!("auto:{}", cm93_folder.display()),
        );
        // Top first, saved by a drag.
        let order: Vec<PathBuf> = ["over", "kaps", "cm93", "base"]
            .iter()
            .map(|n| w.dirs[0].parent().unwrap().join(n))
            .collect();
        w.set(
            "chart_folder_order",
            &serde_json::to_string(&order).unwrap(),
        );
        Owner {
            w,
            cm93: cm93_folder.join("set"),
            others,
        }
    }
}

/// The charts switched off, in path order.
fn off(w: &World) -> Vec<PathBuf> {
    w.setting("charts_off")
        .map(|j| serde_json::from_str(&j).unwrap())
        .unwrap_or_default()
}

fn notices(e: &Engine) -> Vec<ChartNotice> {
    std::iter::from_fn(|| e.take_chart_notice()).collect()
}

/// Where the buoy of the CM93 cell is, and the KAPs' and packs' middle.
fn places() -> [LatLon; 2] {
    [buoy_at(), HERE]
}

/// Every layer of the chart at several zooms, as drawn.
fn drawn(e: &Engine) -> Vec<String> {
    let mut out = vec![format!("{:?}", e.chart_bands())];
    for p in places() {
        for z in [8, 11, 13, 15, 16] {
            let t = tile_at(p, z);
            out.push(format!(
                "{:?}",
                (
                    e.render_tile(t.z, t.x, t.y, ColourMode::Day).unwrap(),
                    e.render_overlay_tile(t.z, t.x, t.y, ColourMode::Day)
                        .unwrap(),
                    e.vector_tile(t.z, t.x, t.y, LOGICAL_PX_PER_MM).unwrap(),
                )
            ));
        }
    }
    out
}

/// The state of each listed chart at `at`.
fn state(e: &Engine, path: &Path) -> Option<ChartHereState> {
    let t = tile_at(HERE, 15);
    e.charts_here(ViewArea {
        centre: HERE,
        bounds: tile_bounds(t),
        z: 15,
    })
    .into_iter()
    .find(|c| c.info.path == path)
    .map(|c| c.state)
}

#[test]
fn the_owners_group_and_order_become_switches_and_the_same_charts_show() {
    let o = Owner::new();
    // Before: the old state, kept by a save that fails.
    o.w.break_save();
    let e = o.w.open();
    let before = drawn(&e);
    let t = tile_at(buoy_at(), 15);
    assert!(
        e.vector_tile(t.z, t.x, t.y, LOGICAL_PX_PER_MM)
            .unwrap()
            .is_some(),
        "the CM93 set draws"
    );
    assert!(e.active_chart_group().is_some());
    assert!(notices(&e).is_empty());
    drop(e);
    o.w.mend_save();

    let e = o.w.open();
    assert_eq!(drawn(&e), before);
    assert_eq!(off(&o.w), o.others);
    assert!(o.w.old_keys().is_empty());
    assert_eq!(e.active_chart_group(), None);
    assert!(e.hidden_charts().is_empty());
    assert_eq!(notices(&e), [OrderCleared, GroupCleared]);
    assert_eq!(e.take_chart_notice(), None);
    assert_eq!(e.take_group_notice(), None);
    assert!(e.chart_errors().is_empty(), "{:?}", e.chart_errors());
    drop(e);

    let e = o.w.open();
    assert_eq!(drawn(&e), before);
    assert_eq!(off(&o.w), o.others);
    assert!(notices(&e).is_empty());
    assert_eq!(e.take_group_notice(), None);
    // The comparison can tell the difference: switched on, others show.
    for p in &o.others {
        e.set_chart_on(p, true).unwrap();
    }
    assert_ne!(drawn(&e), before);
    assert_eq!(state(&e, &o.cm93), Some(ChartHereState::On));
}

#[test]
fn a_failed_save_keeps_everything_and_the_next_start_does_it() {
    let o = Owner::new();
    o.w.set("chart_groups_auto", "true");
    o.w.set(
        "hidden_charts",
        &serde_json::to_string(&[&o.others[0]]).unwrap(),
    );
    o.w.break_save();
    let e = o.w.open();
    assert_eq!(o.w.old_keys(), KEYS);
    // All or none: the switches were not written either.
    assert_eq!(o.w.setting("charts_off"), None);
    assert!(notices(&e).is_empty());
    assert!(e.active_chart_group().is_some());
    assert_eq!(e.hidden_charts(), [o.others[0].clone()]);
    assert!(
        e.chart_errors()
            .iter()
            .any(|(_, why)| why.contains("could not save the chart settings")),
        "{:?}",
        e.chart_errors()
    );
    // A later scan in the same run tries again.
    o.w.mend_save();
    assert!(e.set_chart_dirs(o.w.dirs.clone()).is_empty());
    assert!(o.w.old_keys().is_empty());
    assert_eq!(off(&o.w), o.others);
    assert_eq!(notices(&e), [OrderCleared, GroupCleared]);
    drop(e);
    let e = o.w.open();
    assert!(notices(&e).is_empty());
    assert_eq!(off(&o.w), o.others);
}

#[test]
fn closed_before_the_scan_ends_the_group_holds_and_the_next_start_does_it() {
    let o = Owner::new();
    o.w.set("chart_groups_auto", "true");
    o.w.set("hidden_charts", "[]");
    let (entered_tx, entered) = mpsc::channel::<()>();
    let (release, release_rx) = mpsc::channel::<()>();
    let release_rx = Mutex::new(release_rx);
    let (done_tx, done) = mpsc::channel::<()>();
    /// Says so when the scan thread is gone and drops the hook.
    struct Gone(mpsc::Sender<()>);
    impl Drop for Gone {
        fn drop(&mut self) {
            let _ = self.0.send(());
        }
    }
    let gone = Gone(done_tx);
    let hooks = OpenHooks {
        before_chart_scan: Some(Arc::new(move || {
            let _ = &gone;
            let _ = entered_tx.send(());
            let _ = release_rx.lock().unwrap().recv();
        })),
        ..OpenHooks::default()
    };
    let e = Engine::open_with_hooks(config(o.w.dir.path(), &o.w.clock), hooks).unwrap();
    entered.recv_timeout(WAIT).unwrap();
    assert!(e.active_chart_group().is_some());
    drop(e);
    release.send(()).unwrap();
    // The engine and its scan thread have both let go of the hook.
    done.recv_timeout(WAIT).unwrap();
    assert_eq!(o.w.old_keys(), KEYS);
    assert_eq!(o.w.setting("charts_off"), None);

    let e = o.w.open();
    assert!(o.w.old_keys().is_empty());
    assert_eq!(off(&o.w), o.others);
    assert_eq!(notices(&e), [OrderCleared, GroupCleared]);
}

#[test]
fn a_saved_order_alone_is_cleared_and_said_once() {
    let mut w = World::new();
    w.kap("kaps", "a.kap");
    let over = w.folder("over");
    write_pack(&over.join("over.mbtiles"), "overlay");
    w.seed_dirs();
    let order = vec![w.dirs[0].clone(), over.clone()];
    w.set(
        "chart_folder_order",
        &serde_json::to_string(&order).unwrap(),
    );
    let e = w.open();
    assert_eq!(notices(&e), [OrderCleared]);
    assert_eq!(w.setting("chart_folder_order"), None);
    assert!(off(&w).is_empty());
    // The app's own order: the overlay pack on top.
    assert_eq!(e.chart_folder_order(), [over, w.dirs[0].clone()]);
    drop(e);
    assert!(notices(&w.open()).is_empty());
}

#[test]
fn a_hand_made_group_with_an_exclusion_draws_the_same_after() {
    let mut w = World::new();
    let a = w.kap("one", "a.kap");
    let b = w.kap("one", "b.kap");
    let c = w.kap("two", "c.kap");
    w.seed_dirs();
    let group = ChartGroup {
        id: "g1".into(),
        name: "Trip".into(),
        elements: vec![GroupElement {
            path: a.parent().unwrap().into(),
            excluded: vec![b.clone()],
        }],
    };
    w.store().save_chart_group(&group).unwrap();
    w.set("chart_group_active", "g1");
    w.break_save();
    let before = drawn(&w.open());
    w.mend_save();
    let e = w.open();
    assert_eq!(drawn(&e), before);
    assert_eq!(off(&w), [b, c]);
    assert_eq!(notices(&e), [GroupCleared]);
    // The group itself stays in the data file, unread.
    assert_eq!(w.store().list_chart_groups().unwrap(), [group]);
    drop(e);
    let e = w.open();
    assert_eq!(drawn(&e), before);
    assert!(notices(&e).is_empty());
}

#[test]
fn a_group_with_no_chart_left_switches_every_chart_off() {
    let mut w = World::new();
    let a = w.kap("one", "a.kap");
    w.seed_dirs();
    let group = ChartGroup {
        id: "g1".into(),
        name: "Gone".into(),
        elements: vec![GroupElement {
            path: w.dir.path().join("charts/nowhere"),
            excluded: vec![],
        }],
    };
    w.store().save_chart_group(&group).unwrap();
    w.set("chart_group_active", "g1");
    let e = w.open();
    assert_eq!(off(&w), std::slice::from_ref(&a));
    assert_eq!(notices(&e), [GroupCleared]);
    drop(e);
    let e = w.open();
    assert_eq!(off(&w), [a]);
    assert!(notices(&e).is_empty());
}

#[test]
fn an_unreadable_group_counts_as_none() {
    let mut w = World::new();
    w.kap("one", "a.kap");
    w.seed_dirs();
    w.set("chart_group_active", "no-such-group");
    let e = w.open();
    assert!(notices(&e).is_empty());
    assert!(off(&w).is_empty());
    assert!(w.old_keys().is_empty());
}

#[test]
fn no_group_and_no_order_says_nothing_and_writes_nothing() {
    let mut w = World::new();
    w.kap("one", "a.kap");
    w.seed_dirs();
    let e = w.open();
    assert!(notices(&e).is_empty());
    assert_eq!(w.setting("charts_off"), None);
    drop(e);
    assert!(notices(&w.open()).is_empty());
    assert_eq!(w.setting("charts_off"), None);
}

#[test]
fn hidden_charts_become_switched_off() {
    let mut w = World::new();
    let a = w.kap("one", "a.kap");
    let b = w.kap("one", "b.kap");
    w.seed_dirs();
    // One on a card that is out stays off too.
    let out = w.dir.path().join("card/c.kap");
    let mut hidden = vec![a.clone(), out.clone()];
    w.set("hidden_charts", &serde_json::to_string(&hidden).unwrap());
    w.set("charts_off", &serde_json::to_string(&[&b]).unwrap());
    let e = w.open();
    hidden.push(b);
    hidden.sort();
    assert_eq!(off(&w), hidden);
    assert!(notices(&e).is_empty());
    assert!(e.hidden_charts().is_empty());
    assert_eq!(state(&e, &a), Some(ChartHereState::Off));
    // And it can be brought back.
    e.set_chart_on(&a, true).unwrap();
    assert_eq!(state(&e, &a), Some(ChartHereState::On));
    drop(e);
    let e = w.open();
    assert_eq!(state(&e, &a), Some(ChartHereState::On));
}

#[test]
fn the_last_chart_in_view_goes_off() {
    let mut w = World::new();
    let a = w.kap("one", "a.kap");
    w.seed_dirs();
    let e = w.open();
    e.set_chart_on(&a, false).unwrap();
    assert_eq!(state(&e, &a), Some(ChartHereState::Off));
    e.set_chart_on(&a, true).unwrap();
    e.set_folder_on(a.parent().unwrap(), false).unwrap();
    assert_eq!(state(&e, &a), Some(ChartHereState::Off));
}

#[test]
fn a_new_file_in_a_folder_wholly_off_starts_off() {
    let mut w = World::new();
    let a = w.kap("off", "a.kap");
    let b = w.kap("part", "b.kap");
    w.kap("part", "c.kap");
    w.seed_dirs();
    let e = w.open();
    e.set_folder_on(a.parent().unwrap(), false).unwrap();
    e.set_chart_on(&b, false).unwrap();

    let new_off = w.kap("off", "new.kap");
    let new_part = w.kap("part", "new.kap");
    assert!(e.set_chart_dirs(w.dirs.clone()).is_empty());
    assert_eq!(state(&e, &new_off), Some(ChartHereState::Off));
    assert_eq!(state(&e, &new_part), Some(ChartHereState::On));
    assert_eq!(off(&w), [a.clone(), new_off.clone(), b.clone()]);
    drop(e);

    // Also one that arrived while the app was closed, against the saved
    // chart list.
    let later = w.kap("off", "later.kap");
    let e = w.open();
    assert_eq!(state(&e, &later), Some(ChartHereState::Off));
    drop(e);
    assert_eq!(off(&w), [a, later, new_off, b]);
}

#[test]
fn an_armed_anchor_watch_stays_armed_over_the_first_start() {
    let o = Owner::new();
    o.w.break_save();
    let e = o.w.open();
    e.set_boat_gps(true).unwrap();
    e.push_fix(fix_at(HERE, &o.w.clock));
    e.arm_anchor(None, 50.0).unwrap();
    let armed = e.anchor_config();
    drop(e);
    o.w.mend_save();

    let e = o.w.open();
    assert!(o.w.old_keys().is_empty());
    assert!(!matches!(e.anchor_state(), AnchorState::Disarmed));
    assert_eq!(e.anchor_config(), armed);
    assert_eq!(e.anchor_restore_error(), None);
}

/// A picked automatic group of the folder `card`, with the other old
/// settings saved too, and the folder then taken out. Returns the charts in
/// the card, outside it, and hidden outside it, and where the folder went.
fn group_on_a_card_that_is_out() -> (World, [PathBuf; 3], PathBuf) {
    let mut w = World::new();
    let a = w.kap("card", "a.kap");
    let b = w.kap("local", "b.kap");
    let h = w.kap("local", "h.kap");
    w.seed_dirs();
    let card = a.parent().unwrap().to_path_buf();
    w.set("chart_group_active", &format!("auto:{}", card.display()));
    w.set("chart_groups_auto", "true");
    w.set("hidden_charts", &serde_json::to_string(&[&h]).unwrap());
    w.set(
        "chart_folder_order",
        &serde_json::to_string(&w.dirs).unwrap(),
    );
    let out = w.dir.path().join("card-out");
    std::fs::rename(&card, &out).unwrap();
    (w, [a, b, h], out)
}

/// Everything as it was while the group waits.
fn waits(w: &World, e: &Engine, [_, b, h]: &[PathBuf; 3]) {
    assert_eq!(w.old_keys(), KEYS);
    assert_eq!(w.setting("charts_off"), None);
    assert!(notices(e).is_empty());
    assert_eq!(state(e, b), Some(ChartHereState::On));
    assert_eq!(state(e, h), Some(ChartHereState::Off));
}

/// The group applied and was cleared: the same charts show.
fn applied(w: &World, e: &Engine, [a, b, h]: &[PathBuf; 3]) {
    assert!(w.old_keys().is_empty());
    assert_eq!(off(w), [b.clone(), h.clone()]);
    assert_eq!(notices(e), [OrderCleared, GroupCleared]);
    assert_eq!(state(e, a), Some(ChartHereState::On));
    assert_eq!(state(e, b), Some(ChartHereState::Off));
}

#[test]
fn a_group_on_a_card_that_is_out_waits_and_applies_when_it_is_back() {
    let (w, charts, out) = group_on_a_card_that_is_out();
    let e = w.open();
    waits(&w, &e, &charts);
    // Another scan without the card changes nothing.
    e.set_chart_dirs(w.dirs.clone());
    waits(&w, &e, &charts);
    std::fs::rename(&out, charts[0].parent().unwrap()).unwrap();
    assert!(e.set_chart_dirs(w.dirs.clone()).is_empty());
    applied(&w, &e, &charts);
}

#[test]
fn a_group_waits_over_a_restart() {
    let (w, charts, out) = group_on_a_card_that_is_out();
    waits(&w, &w.open(), &charts);
    waits(&w, &w.open(), &charts);
    std::fs::rename(&out, charts[0].parent().unwrap()).unwrap();
    let e = w.open();
    applied(&w, &e, &charts);
}

#[test]
fn a_switch_tapped_while_a_group_waits_ends_the_wait() {
    let (w, charts, out) = group_on_a_card_that_is_out();
    let [a, b, h] = &charts;
    let e = w.open();
    // A chart hidden in Settings can be switched on.
    e.set_chart_on(h, true).unwrap();
    assert!(w.old_keys().is_empty());
    assert!(off(&w).is_empty());
    assert_eq!(notices(&e), [OrderCleared]);
    assert_eq!(state(&e, h), Some(ChartHereState::On));
    e.set_chart_on(b, false).unwrap();
    assert_eq!(off(&w), std::slice::from_ref(b));

    std::fs::rename(&out, a.parent().unwrap()).unwrap();
    assert!(e.set_chart_dirs(w.dirs.clone()).is_empty());
    for (p, s) in [
        (a, ChartHereState::On),
        (b, ChartHereState::Off),
        (h, ChartHereState::On),
    ] {
        assert_eq!(state(&e, p), Some(s), "{p:?}");
    }
    assert!(notices(&e).is_empty());
    drop(e);
    let e = w.open();
    assert_eq!(off(&w), std::slice::from_ref(b));
    assert!(notices(&e).is_empty());
}

#[test]
fn a_folder_switch_while_a_group_waits_keeps_hidden_charts_off() {
    let (w, charts, _out) = group_on_a_card_that_is_out();
    let [_, b, h] = &charts;
    let e = w.open();
    e.set_folder_on(b.parent().unwrap(), false).unwrap();
    assert!(w.old_keys().is_empty());
    assert_eq!(off(&w), [b.clone(), h.clone()]);
    assert_eq!(notices(&e), [OrderCleared]);
}

#[test]
fn a_chart_bad_for_one_scan_does_not_start_off() {
    let mut w = World::new();
    let a = w.kap("one", "a.kap");
    let b = w.kap("one", "b.kap");
    w.seed_dirs();
    let e = w.open();
    e.set_chart_on(&a, false).unwrap();
    let good = std::fs::read(&b).unwrap();
    std::fs::write(&b, "half a file").unwrap();
    assert!(!e.set_chart_dirs(w.dirs.clone()).is_empty());
    std::fs::write(&b, &good).unwrap();
    assert!(e.set_chart_dirs(w.dirs.clone()).is_empty());
    assert_eq!(state(&e, &b), Some(ChartHereState::On));
    assert_eq!(off(&w), [a]);
}

#[test]
fn a_chart_missing_from_one_scan_does_not_start_off() {
    let mut w = World::new();
    let a = w.kap("one", "a.kap");
    let b = w.kap("one", "b.kap");
    w.seed_dirs();
    let e = w.open();
    e.set_chart_on(&a, false).unwrap();
    let good = std::fs::read(&b).unwrap();
    std::fs::remove_file(&b).unwrap();
    assert!(e.set_chart_dirs(w.dirs.clone()).is_empty());
    std::fs::write(&b, &good).unwrap();
    assert!(e.set_chart_dirs(w.dirs.clone()).is_empty());
    assert_eq!(state(&e, &b), Some(ChartHereState::On));
    assert_eq!(off(&w), [a]);
}

#[test]
fn a_chart_bad_at_the_last_run_does_not_start_off() {
    let mut w = World::new();
    let a = w.kap("one", "a.kap");
    let b = w.kap("one", "b.kap");
    w.seed_dirs();
    let e = w.open();
    e.set_chart_on(&a, false).unwrap();
    let good = std::fs::read(&b).unwrap();
    std::fs::write(&b, "half a file").unwrap();
    assert!(!e.set_chart_dirs(w.dirs.clone()).is_empty());
    drop(e);
    std::fs::write(&b, &good).unwrap();
    let e = w.open();
    assert_eq!(state(&e, &b), Some(ChartHereState::On));
    assert_eq!(off(&w), [a]);
}

#[test]
fn a_switch_saved_while_a_scan_adds_new_files_keeps_them_off() {
    let mut w = World::new();
    let a = w.kap("off", "a.kap");
    let b = w.kap("part", "b.kap");
    w.seed_dirs();
    let e = Arc::new(w.open());
    e.set_folder_on(a.parent().unwrap(), false).unwrap();
    let new = w.kap("off", "new.kap");

    // The switch waits for the data file while the scan adds the new file.
    let sql = w.sql();
    sql.execute_batch("BEGIN IMMEDIATE").unwrap();
    let switch = std::thread::spawn({
        let e = e.clone();
        let b = b.clone();
        move || e.set_chart_on(&b, false).unwrap()
    });
    std::thread::sleep(Duration::from_millis(300));
    let scan = std::thread::spawn({
        let e = e.clone();
        move || e.rebuild_chart_list()
    });
    let until = std::time::Instant::now() + WAIT;
    while state(&e, &new).is_none() {
        assert!(
            std::time::Instant::now() < until,
            "the scan did not install"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    sql.execute_batch("COMMIT").unwrap();
    switch.join().unwrap();
    assert!(scan.join().unwrap().is_empty());
    assert_eq!(state(&e, &new), Some(ChartHereState::Off));
    assert_eq!(state(&e, &b), Some(ChartHereState::Off));
    assert_eq!(off(&w), [a, new, b]);
}

#[test]
fn unreadable_switches_are_not_tidied_over() {
    let mut w = World::new();
    let a = w.kap("one", "a.kap");
    w.seed_dirs();
    w.set("charts_off", "not json");
    w.set("hidden_charts", &serde_json::to_string(&[&a]).unwrap());
    let e = w.open();
    assert_eq!(w.setting("charts_off").as_deref(), Some("not json"));
    assert_eq!(w.old_keys(), ["hidden_charts"]);
    assert_eq!(state(&e, &a), Some(ChartHereState::Off));
    // A switch writes a fresh value, and the next scan tidies.
    let b = w.kap("one", "b.kap");
    e.set_chart_dirs(w.dirs.clone());
    assert_eq!(w.setting("charts_off").as_deref(), Some("not json"));
    e.set_chart_on(&b, false).unwrap();
    assert_eq!(off(&w), std::slice::from_ref(&b));
    e.set_chart_dirs(w.dirs.clone());
    assert!(w.old_keys().is_empty());
    assert_eq!(off(&w), [a, b]);
}

#[test]
fn unreadable_hidden_charts_are_kept() {
    let mut w = World::new();
    let a = w.kap("one", "a.kap");
    let b = w.kap("two", "b.kap");
    w.seed_dirs();
    let group = format!("auto:{}", a.parent().unwrap().display());
    w.set("chart_group_active", &group);
    w.set("hidden_charts", "not json");
    let e = w.open();
    assert_eq!(off(&w), [b]);
    assert_eq!(notices(&e), [GroupCleared]);
    assert_eq!(w.old_keys(), ["hidden_charts"]);
    drop(e);
    let e = w.open();
    assert!(notices(&e).is_empty());
    assert_eq!(w.setting("hidden_charts").as_deref(), Some("not json"));
}

#[test]
fn a_chart_here_says_how_many_its_folder_holds() {
    let mut w = World::new();
    // A listed folder with a folder per cell, as a NOAA set unpacks.
    let set = w.folder("noaa");
    for cell in ["one", "two"] {
        std::fs::create_dir_all(set.join(cell)).unwrap();
        solid_kap(&set.join(cell).join("a.kap"), 50_000);
    }
    w.kap("single", "b.kap");
    w.seed_dirs();
    let e = w.open();
    let here = e.charts_here(ViewArea {
        centre: HERE,
        bounds: tile_bounds(tile_at(HERE, 15)),
        z: 15,
    });
    assert_eq!(here.len(), 3);
    for c in here {
        let n = if c.folder == set { 2 } else { 1 };
        assert_eq!(c.folder_total, n, "{:?}", c.folder);
    }
}
