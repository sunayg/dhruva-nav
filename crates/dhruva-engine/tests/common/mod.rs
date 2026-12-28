// SPDX-License-Identifier: GPL-3.0-or-later
//! Helpers shared by integration tests: a hand-moved clock and an engine
//! opened on it.
#![allow(dead_code)]

pub mod timing;

use std::path::Path;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Duration, TimeZone, Utc};
use dhruva_core::LatLon;
use dhruva_engine::{Engine, EngineConfig, EngineEvent, FixSource, PositionFix};

/// A clock the test moves by hand.
#[derive(Clone)]
pub struct FakeClock(Arc<Mutex<DateTime<Utc>>>);

impl FakeClock {
    pub fn new() -> Self {
        Self::at(Utc.with_ymd_and_hms(2026, 12, 20, 2, 0, 0).unwrap())
    }
    pub fn at(t: DateTime<Utc>) -> Self {
        FakeClock(Arc::new(Mutex::new(t)))
    }
    pub fn now(&self) -> DateTime<Utc> {
        *self.0.lock().unwrap()
    }
    pub fn set(&self, t: DateTime<Utc>) {
        *self.0.lock().unwrap() = t;
    }
    pub fn advance(&self, s: i64) {
        *self.0.lock().unwrap() += Duration::seconds(s);
    }
}

pub fn config(dir: &Path, clock: &FakeClock) -> EngineConfig {
    let c = clock.clone();
    EngineConfig {
        data_dir: dir.join("data"),
        chart_dirs: vec![],
        clock: Some(Arc::new(move || c.now())),
        no_tick_thread: true,
        prepared_cache_bytes: None,
        // No background tide load: its `TidesChanged` would land among
        // the events a test counts.
        no_tides: true,
        storage_limited: false,
        plugin_launcher: None,
        plugins_disabled: false,
        plugin_copies: false,
        plugin_hooks: Default::default(),
        own_gps_portable: false,
        library_dirs: vec![],
        may_be_empty_dirs: vec![],
        free_bytes_for_tests: None,
        download_http_for_tests: false,
    }
}

/// Open, and wait for the background chart scan so its `ChartsChanged`
/// cannot land among the events a test counts.
pub fn open(cfg: EngineConfig) -> Engine {
    let e = Engine::open(cfg).unwrap();
    assert!(e.wait_for_first_chart_scan(std::time::Duration::from_secs(10)));
    e
}

pub fn fix_at(pos: LatLon, clock: &FakeClock) -> PositionFix {
    PositionFix {
        pos,
        sog_kn: Some(0.0),
        cog_deg: None,
        accuracy_m: Some(5.0),
        time: clock.now(),
        source: FixSource::Device,
    }
}

pub fn drain(rx: &Receiver<EngineEvent>) -> Vec<EngineEvent> {
    rx.try_iter().collect()
}

/// A data folder as the version before the safety store left it: the
/// tables at version 4, with `anchor` and `mob` (JSON text) in the main
/// file's settings, and no safety file. Returns the data folder
/// (`dir/data`, as `config` uses).
pub fn v4_folder(dir: &Path, anchor: Option<&str>, mob_json: Option<&str>) -> std::path::PathBuf {
    let data = dir.join("data");
    std::fs::create_dir_all(&data).unwrap();
    let store = dhruva_engine::Store::open(&data.join("dhruva.sqlite")).unwrap();
    if let Some(a) = anchor {
        store.set_setting("anchor", a).unwrap();
    }
    if let Some(m) = mob_json {
        store.set_setting("mob", m).unwrap();
    }
    data
}
