// SPDX-License-Identifier: GPL-3.0-or-later

//! The GPX export reads the marks in pages, so what it holds in memory
//! stays small however many marks there are.

use dhruva_engine::{Engine, EngineConfig, ExportSelection};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use tempfile::TempDir;
use uuid::Uuid;

/// Counts the live heap bytes and their peak.
struct Counting;

static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(l) };
        if !p.is_null() {
            let now = LIVE.fetch_add(l.size(), Ordering::Relaxed) + l.size();
            PEAK.fetch_max(now, Ordering::Relaxed);
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) };
        LIVE.fetch_sub(l.size(), Ordering::Relaxed);
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, new: usize) -> *mut u8 {
        let q = unsafe { System.realloc(p, l, new) };
        if !q.is_null() {
            if new >= l.size() {
                let now = LIVE.fetch_add(new - l.size(), Ordering::Relaxed) + new - l.size();
                PEAK.fetch_max(now, Ordering::Relaxed);
            } else {
                LIVE.fetch_sub(l.size() - new, Ordering::Relaxed);
            }
        }
        q
    }
}

#[global_allocator]
static A: Counting = Counting;

#[test]
fn exporting_100k_marks_holds_only_a_page_of_them() {
    let dir = TempDir::new().unwrap();
    let cfg = EngineConfig {
        no_tick_thread: true,
        no_tides: true,
        storage_limited: false,
        plugin_launcher: None,
        plugins_disabled: false,
        plugin_copies: false,
        plugin_hooks: Default::default(),
        own_gps_portable: false,
        library_dirs: vec![],
        may_be_empty_dirs: vec![],
        ..EngineConfig::new(dir.path().join("data"), vec![])
    };
    let e = Engine::open(cfg).unwrap();
    assert!(e.wait_for_first_chart_scan(std::time::Duration::from_secs(10)));
    let db = dir.path().join("data").join("dhruva.sqlite");
    let c = rusqlite::Connection::open(&db).unwrap();
    c.execute_batch("BEGIN").unwrap();
    {
        let mut ins = c
            .prepare(
                "INSERT INTO waypoints (id, name, lat, lon, sym, note, created)
                 VALUES (?1, ?2, ?3, ?4, 'x', ?5, '2026-12-20T02:00:00Z')",
            )
            .unwrap();
        let note = "n".repeat(500);
        for i in 0..100_000usize {
            ins.execute(rusqlite::params![
                Uuid::new_v4().to_string(),
                format!("mark {i}"),
                10.0 + (i / 1000) as f64 * 0.01,
                70.0 + (i % 1000) as f64 * 0.01,
                note
            ])
            .unwrap();
        }
    }
    c.execute_batch("COMMIT").unwrap();
    drop(c);

    let out = dir.path().join("all.gpx");
    let before = LIVE.load(Ordering::Relaxed);
    PEAK.store(before, Ordering::Relaxed);
    let skipped = e.gpx_export(&ExportSelection::default(), &out).unwrap();
    let held = PEAK.load(Ordering::Relaxed).saturating_sub(before);
    assert_eq!(skipped, 0);
    // The file is written whole: 100k marks of about 600 bytes.
    assert!(std::fs::metadata(&out).unwrap().len() > 50_000_000);
    // All the marks together would be 60 MB or more in memory.
    assert!(
        held < 12 * 1024 * 1024,
        "the export held {held} bytes at its peak"
    );
}
