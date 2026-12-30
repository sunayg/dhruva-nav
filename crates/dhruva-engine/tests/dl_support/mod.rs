// SPDX-License-Identifier: GPL-3.0-or-later
//! Fixtures shared by the download tests: fake free space, chart packs,
//! a source list, the test folder and event waits.
#![allow(dead_code)]

#[path = "../../../dhruva-charts/tests/support/bsb_writer.rs"]
mod bsb_writer;

use std::collections::HashMap;
use std::fs;
use std::io::{self, Cursor};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use crate::common::{FakeClock, config, open};
use dhruva_charts::ChartKind;
use dhruva_core::Bounds;
use dhruva_download::sources::{ArchiveKind, Format, Pack, Source, SourceList};
use dhruva_download::test_support::{Server, archives};
use dhruva_engine::downloads::{DownloadJob, JobPhase};
use dhruva_engine::{Engine, EngineConfig, EngineEvent};
use image::{ImageFormat, Rgba, RgbaImage};
use tempfile::TempDir;

pub const WAIT: Duration = Duration::from_secs(20);

// ---- Fake free space, per library folder (tests run in parallel) ----

pub static FREE: Mutex<Option<HashMap<PathBuf, u64>>> = Mutex::new(None);

pub fn fake_free(p: &Path) -> io::Result<u64> {
    let g = FREE.lock().unwrap();
    Ok(g.as_ref()
        .and_then(|m| m.get(p).copied())
        .unwrap_or(1 << 40))
}

pub fn set_free(lib: &Path, bytes: u64) {
    FREE.lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .insert(lib.to_path_buf(), bytes);
}

// ---- Fixtures ----

pub fn kap_bytes(dir: &Path, name: &str, west: f64) -> Vec<u8> {
    let b = Bounds {
        north: 16.0,
        south: 15.0,
        west,
        east: west + 1.0,
    };
    let (w, h) = (4.0, 4.0);
    let refs = vec![
        (0.0, 0.0, b.north, b.west),
        (w, 0.0, b.north, b.east),
        (w, h, b.south, b.east),
        (0.0, h, b.south, b.west),
    ];
    let p = dir.join(name);
    bsb_writer::write_bsb(
        &p,
        4,
        4,
        1,
        &[[0, 0, 0], [9, 9, 9]],
        &[1u8; 16],
        &refs,
        500_000,
    );
    fs::read(&p).unwrap()
}

pub fn mbtiles_bytes(dir: &Path) -> Vec<u8> {
    let p = dir.join("fixture.mbtiles");
    let db = rusqlite::Connection::open(&p).unwrap();
    db.execute_batch(
        "CREATE TABLE metadata (name TEXT, value TEXT);
         CREATE TABLE tiles (zoom_level INTEGER, tile_column INTEGER, tile_row INTEGER, tile_data BLOB);
         INSERT INTO metadata VALUES ('maxzoom', '0');",
    )
    .unwrap();
    let mut png = Cursor::new(Vec::new());
    RgbaImage::from_pixel(256, 256, Rgba([0, 90, 200, 255]))
        .write_to(&mut png, ImageFormat::Png)
        .unwrap();
    db.execute(
        "INSERT INTO tiles VALUES (0, 0, 0, ?1)",
        rusqlite::params![png.into_inner()],
    )
    .unwrap();
    drop(db);
    fs::read(&p).unwrap()
}

/// An OpenSeaMap-like KAP bundle: a top folder, two charts, info.txt and
/// a file that is not kept. Returns the archive and the kept bytes.
pub fn kap_bundle(dir: &Path, archive: ArchiveKind) -> (Vec<u8>, u64) {
    let a = kap_bytes(dir, "a.kap", 70.0);
    let b = kap_bytes(dir, "b.kap", 72.0);
    // Text that does not compress, so the archive is big enough to stop
    // part way.
    let info = archives::random_bytes(3, 20_000);
    let entries: Vec<(&str, &[u8])> = vec![
        ("OSM-Baltic/a.kap", &a),
        ("OSM-Baltic/sub/b.kap", &b),
        ("OSM-Baltic/info.txt", &info),
        ("OSM-Baltic/readme.html", b"<p>not kept</p>"),
    ];
    let kept = (a.len() + b.len() + info.len()) as u64;
    let bytes = match archive {
        ArchiveKind::SevenZ => archives::seven_z(&entries),
        ArchiveKind::Zip => archives::zip(&entries),
        ArchiveKind::None => unreachable!(),
    };
    (bytes, kept)
}

pub fn source(
    id: &str,
    format: Format,
    archive: ArchiveKind,
    keep: &[&str],
    packs: Vec<Pack>,
) -> Source {
    Source {
        id: id.into(),
        name: "OpenSeaMap raster charts".into(),
        publisher: "OpenSeaMap".into(),
        home: "https://www.openseamap.org".into(),
        format,
        archive,
        official: false,
        planning_only: true,
        licence: "Tiles CC BY-SA 2.0, data ODbL".into(),
        licence_url: "https://www.openstreetmap.org/copyright".into(),
        attribution: Some("© OpenStreetMap contributors, © OpenSeaMap".into()),
        warning: None,
        keep: keep.iter().map(|s| s.to_string()).collect(),
        max_ratio: 10,
        needs_reader: false,
        rename: vec![],
        packs,
    }
}

pub fn pack(id: &str, name: &str, url: String) -> Pack {
    Pack {
        id: id.into(),
        name: name.into(),
        title: None,
        url,
        bytes: 1,
        unpacked_bytes: 1,
        edition: Some("2026-05-25".into()),
        bbox_deg: None,
        bbox_approx: false,
        region: Some("osm-baltic".into()),
        kind: None,
    }
}

pub fn list(sources: Vec<Source>) -> SourceList {
    SourceList {
        schema: 1,
        list_version: 1,
        as_of: None,
        sources,
    }
}

pub struct Fx {
    pub dir: TempDir,
    pub clock: FakeClock,
    pub lib: PathBuf,
}

pub fn fx() -> Fx {
    let dir = TempDir::new().unwrap();
    let lib = dir.path().join("lib");
    Fx {
        dir,
        clock: FakeClock::new(),
        lib,
    }
}

impl Fx {
    pub fn cfg(&self) -> EngineConfig {
        let mut c = config(self.dir.path(), &self.clock);
        c.library_dirs = vec![self.lib.clone()];
        c.free_bytes_for_tests = Some(fake_free);
        c.download_http_for_tests = true;
        c
    }
    pub fn open(&self, l: &SourceList) -> Engine {
        let e = open(self.cfg());
        e.set_chart_sources_for_tests(Some(l.clone()));
        e
    }
    pub fn work_dirs(&self) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(&self.lib)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with('.'))
            .collect();
        v.sort();
        v
    }
}

/// Wait for a `Download` event of job `id` that matches `pred`; every event
/// seen goes into `seen`.
pub fn wait_job(
    rx: &Receiver<EngineEvent>,
    seen: &mut Vec<EngineEvent>,
    id: &str,
    what: &str,
    pred: impl Fn(&DownloadJob) -> bool,
) -> DownloadJob {
    wait_job_for(rx, seen, id, WAIT, pred).unwrap_or_else(|| panic!("no {what} for {id}: {seen:?}"))
}

pub fn wait_job_for(
    rx: &Receiver<EngineEvent>,
    seen: &mut Vec<EngineEvent>,
    id: &str,
    within: Duration,
    pred: impl Fn(&DownloadJob) -> bool,
) -> Option<DownloadJob> {
    let end = Instant::now() + within;
    loop {
        let left = end.checked_duration_since(Instant::now())?;
        let ev = rx.recv_timeout(left).ok()?;
        seen.push(ev.clone());
        if let EngineEvent::Download(j) = ev
            && j.id == id
            && pred(&j)
        {
            return Some(j);
        }
    }
}

pub fn is_done(j: &DownloadJob) -> bool {
    j.phase == JobPhase::Done
}

pub fn job(e: &Engine, id: &str) -> DownloadJob {
    e.downloads()
        .into_iter()
        .find(|j| j.id == id)
        .unwrap_or_else(|| panic!("no job {id}"))
}

pub fn record(dir: &Path) -> serde_json::Value {
    serde_json::from_slice(&fs::read(dir.join(".dhruva-import")).unwrap()).unwrap()
}

pub fn charts_under(e: &Engine, dir: &Path, kind: ChartKind) -> usize {
    e.charts()
        .iter()
        .filter(|c| c.kind == kind && c.path.starts_with(dir))
        .count()
}

/// The KAP 7z pack served by a fresh server.
pub fn kap_fixture(f: &Fx) -> (Server, SourceList, u64, u64) {
    let (bytes, kept) = kap_bundle(f.dir.path(), ArchiveKind::SevenZ);
    let len = bytes.len() as u64;
    let s = Server::start(vec![("/baltic.7z", bytes)]);
    let l = list(vec![source(
        "osm-kap",
        Format::Kap,
        ArchiveKind::SevenZ,
        &["*.kap", "info.txt"],
        vec![pack("baltic-kap", "Baltic", s.url("/baltic.7z"))],
    )]);
    (s, l, len, kept)
}

/// Open with a hook that holds each job at the start of its final move:
/// it says "reached", then waits for "go".
pub fn open_held(f: &Fx, l: &SourceList) -> (Engine, Receiver<()>, std::sync::mpsc::Sender<()>) {
    let (reached_tx, reached_rx) = std::sync::mpsc::channel::<()>();
    let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
    let go_rx = Mutex::new(go_rx);
    let reached_tx = Mutex::new(reached_tx);
    let hooks = dhruva_engine::OpenHooks {
        before_download_commit: Some(std::sync::Arc::new(move || {
            let _ = reached_tx.lock().unwrap().send(());
            let _ = go_rx.lock().unwrap().recv_timeout(WAIT);
        })),
        ..Default::default()
    };
    let e = Engine::open_with_hooks(f.cfg(), hooks).unwrap();
    assert!(e.wait_for_first_chart_scan(WAIT));
    e.set_chart_sources_for_tests(Some(l.clone()));
    (e, reached_rx, go_tx)
}
